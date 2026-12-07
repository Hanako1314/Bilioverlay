use std::{future::Future, pin::Pin};

use anyhow::Result;
use async_channel::Sender;

use crate::event::Event;

pub mod bilibili;
pub mod browser;
pub mod mock;

pub type SourceFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;

pub trait MessageSource: Send + Sync {
    fn name(&self) -> &'static str;
    fn run<'a>(&'a self, sender: Sender<Event>) -> SourceFuture<'a>;
}
