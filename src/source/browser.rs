use std::{
    collections::{HashSet, VecDeque},
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use async_channel::Sender;
use futures_util::StreamExt;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_tungstenite::accept_async;
use tracing::{info, warn};

use crate::event::{Event, EventType};

const DEDUPLICATION_WINDOW: Duration = Duration::from_millis(1500);
const MAX_RECENT_MESSAGES: usize = 2048;

struct RecentMessage {
    seen_at: Instant,
    id: String,
    fingerprint: String,
}

#[derive(Default)]
struct MessageDeduplicator {
    recent: VecDeque<RecentMessage>,
    ids: HashSet<String>,
    fingerprints: HashSet<String>,
}

impl MessageDeduplicator {
    fn accept(&mut self, event: &Event) -> bool {
        self.accept_at(event, Instant::now())
    }

    fn accept_at(&mut self, event: &Event, now: Instant) -> bool {
        if event.event_type != EventType::Danmaku {
            return true;
        }

        while self.recent.front().is_some_and(|message| {
            now.duration_since(message.seen_at) >= DEDUPLICATION_WINDOW
                || self.recent.len() >= MAX_RECENT_MESSAGES
        }) {
            let Some(message) = self.recent.pop_front() else {
                break;
            };
            self.ids.remove(&message.id);
            self.fingerprints.remove(&message.fingerprint);
        }

        let identity = event
            .user_id
            .map(|user_id| user_id.to_string())
            .or_else(|| event.user_name.clone())
            .unwrap_or_default();
        let fingerprint = format!("{}\0{}\0{}", event.room_id, identity, event.content);
        if self.ids.contains(&event.id) || self.fingerprints.contains(&fingerprint) {
            return false;
        }

        self.ids.insert(event.id.clone());
        self.fingerprints.insert(fingerprint.clone());
        self.recent.push_back(RecentMessage {
            seen_at: now,
            id: event.id.clone(),
            fingerprint,
        });
        true
    }
}

#[derive(Clone)]
struct MessageRecorder {
    file: Arc<Mutex<File>>,
    path: PathBuf,
}

impl MessageRecorder {
    fn create(path: PathBuf) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&path)
            .with_context(|| format!("failed to reset message log {}", path.display()))?;
        Ok(Self {
            file: Arc::new(Mutex::new(file)),
            path,
        })
    }

    fn record(&self, raw: &str) {
        let Ok(mut file) = self.file.lock() else {
            warn!(path = %self.path.display(), "message log lock was poisoned");
            return;
        };
        if let Err(error) = writeln!(file, "{raw}").and_then(|_| file.flush()) {
            warn!(%error, path = %self.path.display(), "failed to write message log");
        }
    }
}

/// Receives messages extracted by the companion Firefox extension.
async fn run(
    sender: Sender<Event>,
    recorder: MessageRecorder,
    deduplicator: Arc<Mutex<MessageDeduplicator>>,
) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 17321))
        .await
        .context("failed to bind Firefox extension bridge on 127.0.0.1:17321")?;
    info!(
        address = "127.0.0.1:17321",
        "Firefox extension bridge listening"
    );
    loop {
        let (stream, peer) = listener.accept().await?;
        if !peer.ip().is_loopback() {
            warn!(%peer, "rejected non-loopback extension connection");
            continue;
        }
        let sender = sender.clone();
        let recorder = recorder.clone();
        let deduplicator = Arc::clone(&deduplicator);
        tokio::spawn(async move {
            let mut socket = match accept_async(stream).await {
                Ok(socket) => socket,
                Err(error) => {
                    warn!(%error, "Firefox extension WebSocket handshake failed");
                    return;
                }
            };
            info!(%peer, "Firefox extension connected");
            while let Some(frame) = socket.next().await {
                let Ok(frame) = frame else { break };
                if !frame.is_text() {
                    continue;
                }
                let raw = frame.to_text().unwrap_or_default();
                match event_from_json(raw) {
                    Some(event) => {
                        let accepted = match deduplicator.lock() {
                            Ok(mut deduplicator) => deduplicator.accept(&event),
                            Err(_) => {
                                warn!("message deduplication lock was poisoned");
                                true
                            }
                        };
                        if !accepted {
                            continue;
                        }
                        recorder.record(raw);
                        let _ = sender.send(event).await;
                    }
                    None => warn!("ignored invalid Firefox extension message"),
                }
            }
            info!(%peer, "Firefox extension disconnected");
        });
    }
}

pub fn run_forever(sender: Sender<Event>, message_log_path: impl AsRef<Path>) -> Result<()> {
    let recorder = MessageRecorder::create(message_log_path.as_ref().to_path_buf())?;
    let deduplicator = Arc::new(Mutex::new(MessageDeduplicator::default()));
    info!(path = %recorder.path.display(), "browser message log reset");
    std::thread::Builder::new()
        .name("bilioverlay-browser-bridge".into())
        .spawn(move || {
            loop {
                let result = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(anyhow::Error::from)
                    .and_then(|runtime| {
                        runtime.block_on(run(
                            sender.clone(),
                            recorder.clone(),
                            Arc::clone(&deduplicator),
                        ))
                    });
                if let Err(error) = result {
                    warn!(%error, "Firefox extension bridge stopped; retrying");
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
            }
        })
        .context("failed to start Firefox extension bridge thread")?;
    Ok(())
}

fn event_from_json(raw: &str) -> Option<Event> {
    let value: Value = serde_json::from_str(raw).ok()?;
    if value.get("type")?.as_str()? == "connected" {
        let room_id = value.get("room_id").and_then(Value::as_u64).unwrap_or(0);
        return Some(Event::new(
            EventType::Connection,
            room_id,
            None,
            None,
            "Firefox 扩展已连接，正在读取直播弹幕",
        ));
    }
    if value.get("type")?.as_str()? != "danmaku" {
        return None;
    }
    let room_id = value.get("room_id")?.as_u64()?;
    let content = value.get("content")?.as_str()?.trim();
    if room_id == 0 || content.is_empty() {
        return None;
    }
    let mut event = Event::new(
        EventType::Danmaku,
        room_id,
        value.get("user_id").and_then(Value::as_u64),
        value
            .get("user_name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        content,
    );
    event.id = value
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or(event.id);
    Some(event)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{Duration, SystemTime},
    };

    use crate::event::Event;

    use super::{DEDUPLICATION_WINDOW, MessageDeduplicator, MessageRecorder};

    #[test]
    fn resets_previous_messages_and_records_new_ones() {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "bilioverlay-message-recorder-{}-{unique}.jsonl",
            std::process::id()
        ));
        fs::write(&path, "old message\n").unwrap();

        let recorder = MessageRecorder::create(path.clone()).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "");

        recorder.record(r#"{"type":"danmaku","content":"hello"}"#);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "{\"type\":\"danmaku\",\"content\":\"hello\"}\n"
        );

        fs::remove_file(path).unwrap();
    }

    #[test]
    fn deduplicates_ids_and_content_across_connections() {
        let mut deduplicator = MessageDeduplicator::default();
        let now = std::time::Instant::now();
        let mut first = Event::danmaku(1, None, "alice", "hello");
        first.id = "first".into();
        assert!(deduplicator.accept_at(&first, now));

        let exact_duplicate = first.clone();
        assert!(!deduplicator.accept_at(&exact_duplicate, now));

        let mut same_content = first.clone();
        same_content.id = "second".into();
        assert!(!deduplicator.accept_at(&same_content, now));
        assert!(deduplicator.accept_at(
            &same_content,
            now + DEDUPLICATION_WINDOW + Duration::from_millis(1)
        ));
    }
}
