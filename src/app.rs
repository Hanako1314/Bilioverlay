use std::{
    cell::Cell,
    collections::VecDeque,
    rc::Rc,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};

use anyhow::Result;
use glib::ControlFlow;
use gtk4::Application as GtkApplication;
use gtk4::prelude::*;
use tracing::{info, warn};

use crate::{
    config::Config,
    control::{ControlCommand, ControlServer},
    event::{Event, EventType},
    filter::MessageFilter,
    overlay::{OverlayController, OverlayMode, build_overlay_window, install_styles},
    source::browser,
    tracks::TrackAllocator,
};

pub struct Application {
    config: Config,
    overlay: OverlayController,
    filter: MessageFilter,
    tracks: TrackAllocator,
}

impl Application {
    pub fn new(config: Config) -> Self {
        let overlay = OverlayController::new(config.overlay.mode);
        let filter = MessageFilter::new(config.filter.clone());
        let tracks = TrackAllocator::new(config.overlay.track_count, 100);
        Self {
            config,
            overlay,
            filter,
            tracks,
        }
    }

    pub fn run(self) -> Result<()> {
        let socket_path = self.config.socket_path()?;
        let (control_server, control_rx) = ControlServer::start(&socket_path)?;
        let (event_tx, event_rx) = async_channel::bounded::<Event>(512);
        let message_log_path = socket_path.with_file_name("bilioverlay-messages.jsonl");
        browser::run_forever(event_tx, &message_log_path)?;

        let application = GtkApplication::builder()
            .application_id("io.github.bilioverlay.BiliOverlay")
            .build();
        let overlay_config = self.config.overlay.clone();
        let overlay_mode = self.overlay.mode();
        let room_id = self.config.room.room_id;
        let filter = Rc::new(std::cell::RefCell::new(self.filter));
        let filter_config = self.config.filter.clone();
        let control_rx = Rc::new(std::cell::RefCell::new(control_rx));
        let event_rx = Rc::new(event_rx);

        info!(
            socket = %socket_path.display(),
            message_log = %message_log_path.display(),
            room_id = self.config.room.room_id,
            mode = ?overlay_mode,
            tracks = self.tracks.track_count(),
            filter_enabled = filter.borrow().is_enabled(),
            "starting BiliOverlay GTK layer-shell application"
        );

        application.connect_activate(move |application| {
            install_styles();
            let overlay = build_overlay_window(application, &overlay_config, overlay_mode);
            overlay.set_status(if room_id == 0 {
                "等待 Firefox 扩展连接：打开 B 站直播页并启用 BiliOverlay 扩展"
            } else {
                "等待 Firefox 扩展连接：打开配置的 B 站直播间"
            });
            overlay.window().present();

            let paused = Rc::new(Cell::new(false));
            let receiver = Rc::clone(&control_rx);
            let overlay_for_commands = overlay.clone();
            let paused_for_commands = Rc::clone(&paused);
            glib::timeout_add_local(Duration::from_millis(40), move || {
                loop {
                    let request = match receiver.borrow().try_recv() {
                        Ok(request) => request,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return ControlFlow::Break,
                    };
                    let response = match request.command {
                        ControlCommand::Show => {
                            overlay_for_commands.set_mode(OverlayMode::Expanded);
                            "ok mode=expanded\n".to_string()
                        }
                        ControlCommand::Compact => {
                            overlay_for_commands.set_mode(OverlayMode::Compact);
                            "ok mode=compact\n".to_string()
                        }
                        ControlCommand::Hide => {
                            overlay_for_commands.set_mode(OverlayMode::Hidden);
                            "ok mode=hidden\n".to_string()
                        }
                        ControlCommand::Toggle => {
                            overlay_for_commands.toggle();
                            format!("ok mode={:?}\n", overlay_for_commands.mode()).to_lowercase()
                        }
                        ControlCommand::Status => format!(
                            "ok mode={:?} paused={}\n",
                            overlay_for_commands.mode(),
                            paused_for_commands.get()
                        )
                        .to_lowercase(),
                        ControlCommand::Pause => {
                            paused_for_commands.set(true);
                            overlay_for_commands.set_status("已暂停显示 · 仍保持连接");
                            "ok paused=true\n".to_string()
                        }
                        ControlCommand::Resume => {
                            paused_for_commands.set(false);
                            overlay_for_commands.set_status("已恢复显示");
                            "ok paused=false\n".to_string()
                        }
                    };
                    if request.response.send(response).is_err() {
                        warn!("control client disconnected before receiving response");
                    }
                }
                ControlFlow::Continue
            });

            let events = Rc::clone(&event_rx);
            let filter = Rc::clone(&filter);
            let overlay_for_events = overlay.clone();
            let paused = Rc::clone(&paused);
            let max_rate = filter_config.max_messages_per_second.max(1);
            let mut shown_at = VecDeque::<Instant>::new();
            glib::timeout_add_local(Duration::from_millis(40), move || {
                for _ in 0..128 {
                    let event = match events.try_recv() {
                        Ok(event) => event,
                        Err(async_channel::TryRecvError::Empty) => break,
                        Err(async_channel::TryRecvError::Closed) => return ControlFlow::Break,
                    };
                    if event.event_type == EventType::Connection {
                        overlay_for_events.set_status(&event.content);
                        continue;
                    }
                    if paused.get() || !filter.borrow().allows(&event) {
                        continue;
                    }
                    let now = Instant::now();
                    while shown_at
                        .front()
                        .is_some_and(|time| now.duration_since(*time) >= Duration::from_secs(1))
                    {
                        shown_at.pop_front();
                    }
                    if shown_at.len() >= max_rate {
                        continue;
                    }
                    shown_at.push_back(now);
                    overlay_for_events.append_event(&event);
                }
                ControlFlow::Continue
            });
        });
        application.run();
        drop(control_server);
        Ok(())
    }
}
