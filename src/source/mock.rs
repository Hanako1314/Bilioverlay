use std::time::Duration;

use async_channel::Sender;

use crate::event::Event;

use super::{MessageSource, SourceFuture};

pub struct MockSource {
    room_id: u64,
    interval: Duration,
}

impl MockSource {
    pub fn new(room_id: u64, interval: Duration) -> Self {
        Self { room_id, interval }
    }
}

impl MessageSource for MockSource {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn run<'a>(&'a self, sender: Sender<Event>) -> SourceFuture<'a> {
        Box::pin(async move {
            let mut sequence = 1_u64;
            loop {
                sender
                    .send(Event::danmaku(
                        self.room_id,
                        Some(sequence),
                        format!("测试用户{sequence}"),
                        format!("测试弹幕 {sequence}"),
                    ))
                    .await?;
                sequence += 1;
                tokio::time::sleep(self.interval).await;
            }
        })
    }
}
