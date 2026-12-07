use std::{fs, path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use async_channel::Sender;
use byteorder::{BigEndian, ByteOrder};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::time::{Instant, interval_at, sleep};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{info, warn};

use crate::event::{Event, EventType};

use super::{MessageSource, SourceFuture};

pub struct BilibiliSource {
    pub room_id: u64,
    pub cookie_file: PathBuf,
}

impl BilibiliSource {
    pub fn new(room_id: u64, cookie_file: PathBuf) -> Self {
        Self {
            room_id,
            cookie_file,
        }
    }
}

impl MessageSource for BilibiliSource {
    fn name(&self) -> &'static str {
        "bilibili"
    }

    fn run<'a>(&'a self, sender: Sender<Event>) -> SourceFuture<'a> {
        Box::pin(async move {
            if self.room_id == 0 {
                bail!("room_id is 0; set [room].room_id in ~/.config/bilioverlay/config.toml");
            }
            let mut backoff = Duration::from_secs(2);
            loop {
                let result = async {
                    let client = build_client(&self.cookie_file)?;
                    connect_and_receive(&client, self.room_id, &sender).await
                }
                .await;
                match result {
                    Ok(()) => {
                        warn!(room_id = self.room_id, "Bilibili connection ended");
                        let _ = sender
                            .send(Event::new(
                                EventType::Connection,
                                self.room_id,
                                None,
                                None,
                                "连接已断开，正在重连…",
                            ))
                            .await;
                    }
                    Err(error) => {
                        warn!(room_id = self.room_id, %error, "Bilibili connection failed");
                        let message = if format!("{error}").contains("code=-352") {
                            format!(
                                "B站风控(-352)：请配置本机 Cookie 文件 {}",
                                self.cookie_file.display()
                            )
                        } else {
                            format!("连接失败，正在重连：{error}")
                        };
                        let _ = sender
                            .send(Event::new(
                                EventType::Connection,
                                self.room_id,
                                None,
                                None,
                                message,
                            ))
                            .await;
                    }
                }
                sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(60));
            }
        })
    }
}

fn build_client(cookie_file: &PathBuf) -> Result<reqwest::Client> {
    let cookie = match fs::read_to_string(cookie_file) {
        Ok(value) if !value.trim().is_empty() => Some(value.trim().to_owned()),
        Ok(_) => None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(error)
                .with_context(|| format!("failed to read cookie file {}", cookie_file.display()));
        }
    };
    tracing::info!(
        cookie_loaded = cookie.is_some(),
        "Bilibili request session initialized"
    );
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (X11; Linux x86_64; rv:161.0) Gecko/20100101 Firefox/161.0")
        .default_headers({
            let mut headers = reqwest::header::HeaderMap::new();
            headers.insert(
                reqwest::header::ACCEPT,
                "application/json, text/plain, */*".parse()?,
            );
            headers.insert(
                reqwest::header::ACCEPT_LANGUAGE,
                "zh-CN,zh;q=0.9,en;q=0.8".parse()?,
            );
            headers.insert("sec-fetch-dest", "empty".parse()?);
            headers.insert("sec-fetch-mode", "cors".parse()?);
            headers.insert("sec-fetch-site", "same-site".parse()?);
            if let Some(cookie) = cookie.as_deref() {
                headers.insert(
                    reqwest::header::COOKIE,
                    cookie
                        .parse()
                        .context("cookie file must contain a valid Cookie header value")?,
                );
            }
            headers
        })
        .build()?;
    drop(cookie);
    Ok(client)
}

async fn connect_and_receive(
    client: &reqwest::Client,
    requested_room: u64,
    sender: &Sender<Event>,
) -> Result<()> {
    let init: Value = client
        .get("https://api.live.bilibili.com/room/v1/Room/room_init")
        .query(&[("id", requested_room)])
        .header(
            "Referer",
            format!("https://live.bilibili.com/{requested_room}"),
        )
        .header("Origin", "https://live.bilibili.com")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    ensure_api_success("room_init", &init)?;
    let room_id = init
        .pointer("/data/room_id")
        .and_then(Value::as_u64)
        .unwrap_or(requested_room);
    let info: Value = client
        .get("https://api.live.bilibili.com/room/v1/Danmu/getConf")
        .query(&[("room_id", room_id)])
        .query(&[("platform", "pc"), ("player", "web")])
        .header("Referer", format!("https://live.bilibili.com/{room_id}"))
        .header("Origin", "https://live.bilibili.com")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    ensure_api_success("getConf", &info)?;
    let data = info
        .get("data")
        .filter(|data| !data.is_null())
        .context("Bilibili getConf response has no data; check room number or try again later")?;
    let token = data
        .get("token")
        .and_then(Value::as_str)
        .context("Bilibili response has no danmaku token")?;
    let host = data
        .get("host_server_list")
        .or_else(|| data.get("host_list"))
        .or_else(|| data.get("host"))
        .and_then(Value::as_array)
        .and_then(|hosts| {
            hosts
                .iter()
                .find(|h| h.get("wss_port").and_then(Value::as_u64).unwrap_or(0) > 0)
        })
        .context("Bilibili response has no WebSocket host")?;
    let hostname = host
        .get("host")
        .and_then(Value::as_str)
        .context("Bilibili WebSocket host is invalid")?;
    let port = host
        .get("wss_port")
        .and_then(Value::as_u64)
        .context("Bilibili WebSocket port is invalid")?;
    let url = format!("wss://{hostname}:{port}/sub");
    let (mut socket, _) = connect_async(&url)
        .await
        .context("WebSocket handshake failed")?;
    socket.send(Message::Binary(packet(7, 1, &json!({
        "uid": 0, "roomid": room_id, "protover": 3, "platform": "web", "type": 2, "key": token
    }).to_string())?.into())).await?;
    info!(
        room_id,
        "Bilibili WebSocket transport established; waiting for authentication"
    );
    let heartbeat_period = Duration::from_secs(30);
    let mut heartbeat = interval_at(Instant::now() + heartbeat_period, heartbeat_period);
    let mut authenticated = false;
    loop {
        tokio::select! {
            _ = heartbeat.tick(), if authenticated => socket.send(Message::Binary(packet(2, 1, "")?.into())).await?,
            frame = socket.next() => {
                let Some(frame) = frame else { bail!("WebSocket closed by server") };
                let frame = frame?;
                match frame {
                    Message::Binary(bytes) => {
                        for (operation, body) in decode_packets(&bytes)? {
                            if operation == 5 {
                                for event in decode_command(room_id, &body) {
                                    let _ = sender.send(event).await;
                                }
                            } else if operation == 8 {
                                let reply: Value = serde_json::from_slice(&body)
                                    .context("invalid Bilibili WebSocket authentication response")?;
                                let code = reply.get("code").and_then(Value::as_i64).unwrap_or(-1);
                                if code != 0 {
                                    bail!("Bilibili WebSocket authentication rejected code={code}");
                                }
                                authenticated = true;
                                info!(room_id, "connected to Bilibili live danmaku");
                                let _ = sender.send(Event::new(
                                    EventType::Connection, room_id, None, None, "已连接到直播间"
                                )).await;
                            }
                        }
                    }
                    Message::Close(_) => bail!("WebSocket closed by server"),
                    _ => {}
                }
            }
        }
    }
}

fn ensure_api_success(endpoint: &str, response: &Value) -> Result<()> {
    let code = response.get("code").and_then(Value::as_i64).unwrap_or(0);
    if code == 0 {
        return Ok(());
    }
    let message = response
        .get("message")
        .or_else(|| response.get("msg"))
        .and_then(Value::as_str)
        .unwrap_or("unknown error");
    bail!("Bilibili API {endpoint} error code={code}: {message}");
}

fn packet(operation: u32, version: u16, body: &str) -> Result<Vec<u8>> {
    let body = body.as_bytes();
    let mut packet = vec![0; 16 + body.len()];
    let packet_len = packet.len() as u32;
    BigEndian::write_u32(&mut packet[0..4], packet_len);
    BigEndian::write_u16(&mut packet[4..6], 16);
    BigEndian::write_u16(&mut packet[6..8], version);
    BigEndian::write_u32(&mut packet[8..12], operation);
    BigEndian::write_u32(&mut packet[12..16], 1);
    packet[16..].copy_from_slice(body);
    Ok(packet)
}

fn decode_packets(bytes: &[u8]) -> Result<Vec<(u32, Vec<u8>)>> {
    let mut output = Vec::new();
    let mut offset = 0;
    while offset + 16 <= bytes.len() {
        let length = BigEndian::read_u32(&bytes[offset..offset + 4]) as usize;
        let header = BigEndian::read_u16(&bytes[offset + 4..offset + 6]) as usize;
        let version = BigEndian::read_u16(&bytes[offset + 6..offset + 8]);
        let operation = BigEndian::read_u32(&bytes[offset + 8..offset + 12]);
        if length < header || offset + length > bytes.len() {
            bail!("invalid Bilibili packet length");
        }
        let body = &bytes[offset + header..offset + length];
        match version {
            2 => {
                let mut decoder = flate2::read::ZlibDecoder::new(body);
                let mut inflated = Vec::new();
                std::io::Read::read_to_end(&mut decoder, &mut inflated)?;
                output.extend(decode_packets(&inflated)?);
            }
            3 => {
                let mut decoder = brotli::Decompressor::new(body, 4096);
                let mut inflated = Vec::new();
                std::io::Read::read_to_end(&mut decoder, &mut inflated)?;
                output.extend(decode_packets(&inflated)?);
            }
            _ => output.push((operation, body.to_vec())),
        }
        offset += length;
    }
    if offset != bytes.len() {
        bail!("trailing bytes in Bilibili packet");
    }
    Ok(output)
}

fn decode_command(room_id: u64, body: &[u8]) -> Vec<Event> {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    let command = value
        .get("cmd")
        .and_then(Value::as_str)
        .unwrap_or("")
        .split('.')
        .next()
        .unwrap_or("");
    let data = value.get("data").unwrap_or(&Value::Null);
    let (event_type, user_id, user_name, content, color) = match command {
        "DANMU_MSG" => {
            let info = value.get("info").and_then(Value::as_array);
            let user = info.and_then(|v| v.get(2)).and_then(Value::as_array);
            let content = info
                .and_then(|v| v.get(1))
                .and_then(Value::as_str)
                .unwrap_or("");
            let color = info
                .and_then(|v| v.first())
                .and_then(Value::as_array)
                .and_then(|v| v.get(3))
                .and_then(Value::as_u64)
                .map(|v| format!("#{v:06x}"));
            (
                EventType::Danmaku,
                user.and_then(|v| v.first()).and_then(Value::as_u64),
                user.and_then(|v| v.get(1)).and_then(Value::as_str),
                content.to_owned(),
                color,
            )
        }
        "SUPER_CHAT_MESSAGE" => (
            EventType::SuperChat,
            data.get("uid").and_then(Value::as_u64),
            data.get("uname").and_then(Value::as_str),
            data.get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            data.get("background_color")
                .and_then(Value::as_str)
                .map(str::to_owned),
        ),
        "SEND_GIFT" => (
            EventType::Gift,
            data.get("uid").and_then(Value::as_u64),
            data.get("uname").and_then(Value::as_str),
            format!(
                "送出 {} ×{}",
                data.get("giftName")
                    .and_then(Value::as_str)
                    .unwrap_or("礼物"),
                data.get("num").and_then(Value::as_u64).unwrap_or(1)
            ),
            None,
        ),
        "INTERACT_WORD" => (
            EventType::UserEnter,
            data.get("uid").and_then(Value::as_u64),
            data.get("uname").and_then(Value::as_str),
            "进入直播间".to_owned(),
            None,
        ),
        _ => return Vec::new(),
    };
    let mut event = Event::new(
        event_type,
        room_id,
        user_id,
        user_name.map(str::to_owned),
        content,
    );
    event.color = color;
    event.metadata = data.clone();
    vec![event]
}
