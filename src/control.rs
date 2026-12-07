use std::{
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::FileTypeExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlCommand {
    Show,
    Compact,
    Hide,
    Toggle,
    Status,
    Pause,
    Resume,
}

impl ControlCommand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Compact => "compact",
            Self::Hide => "hide",
            Self::Toggle => "toggle",
            Self::Status => "status",
            Self::Pause => "pause",
            Self::Resume => "resume",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim() {
            "show" => Self::Show,
            "compact" => Self::Compact,
            "hide" => Self::Hide,
            "toggle" => Self::Toggle,
            "status" => Self::Status,
            "pause" => Self::Pause,
            "resume" => Self::Resume,
            _ => return None,
        })
    }
}

pub struct ControlRequest {
    pub command: ControlCommand,
    pub response: Sender<String>,
}

pub struct ControlServer {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl ControlServer {
    pub fn start(path: impl Into<PathBuf>) -> Result<(Self, Receiver<ControlRequest>)> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        remove_stale_socket(&path)?;

        let listener = UnixListener::bind(&path)
            .with_context(|| format!("failed to bind control socket {}", path.display()))?;
        listener
            .set_nonblocking(true)
            .context("failed to set control socket nonblocking")?;

        let (request_tx, request_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_path = path.clone();
        let join = thread::Builder::new()
            .name("bilioverlay-control".into())
            .spawn(move || control_loop(listener, request_tx, thread_stop, thread_path))
            .context("failed to start control socket thread")?;

        Ok((
            Self {
                path,
                stop,
                join: Some(join),
            },
            request_rx,
        ))
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn remove_stale_socket(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let metadata = std::fs::symlink_metadata(path)
        .with_context(|| format!("failed to inspect {}", path.display()))?;
    if !metadata.file_type().is_socket() {
        bail!(
            "control socket path exists and is not a socket: {}",
            path.display()
        );
    }
    if UnixStream::connect(path).is_ok() {
        bail!(
            "another BiliOverlay instance is already using {}",
            path.display()
        );
    }
    std::fs::remove_file(path)
        .with_context(|| format!("failed to remove stale socket {}", path.display()))?;
    Ok(())
}

fn control_loop(
    listener: UnixListener,
    request_tx: Sender<ControlRequest>,
    stop: Arc<AtomicBool>,
    path: PathBuf,
) {
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => handle_client(stream, &request_tx),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(40));
            }
            Err(error) => {
                tracing::warn!(%error, "control socket accept failed");
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
    let _ = std::fs::remove_file(path);
}

fn handle_client(mut stream: UnixStream, request_tx: &Sender<ControlRequest>) {
    let mut line = String::new();
    let command = {
        let mut reader = BufReader::new(&mut stream);
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => match ControlCommand::parse(&line) {
                Some(command) => command,
                None => {
                    let _ = stream.write_all(b"error: unknown command\n");
                    return;
                }
            },
        }
    };

    let (response_tx, response_rx) = mpsc::channel();
    if request_tx
        .send(ControlRequest {
            command,
            response: response_tx,
        })
        .is_err()
    {
        let _ = stream.write_all(b"error: application is stopping\n");
        return;
    }

    let response = response_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|_| "error: application did not respond\n".into());
    let _ = stream.write_all(response.as_bytes());
}
