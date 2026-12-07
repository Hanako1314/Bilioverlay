use std::cell::Cell;
use std::rc::Rc;

use gtk4::GestureDrag;
use gtk4::{
    Align, Application, ApplicationWindow, Box, Button, Label, Orientation, Stack, gdk, prelude::*,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::config::OverlayConfig;
use crate::event::{Event, EventType};

const OVERLAY_NAMESPACE: &str = "bili-danmaku-overlay";
const STYLES: &str = include_str!("../assets/style.css");

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayMode {
    #[default]
    Expanded,
    Compact,
    Hidden,
}

pub struct OverlayController {
    mode: OverlayMode,
}

#[derive(Clone)]
pub struct OverlayHandle {
    window: ApplicationWindow,
    stack: Stack,
    mode: Rc<Cell<OverlayMode>>,
    click_through: bool,
    expanded_input_width: i32,
    expanded_input_height: i32,
    feed: Box,
    status: Label,
    font_size: i32,
    message_lifetime: u64,
}

impl OverlayHandle {
    pub fn window(&self) -> &ApplicationWindow {
        &self.window
    }

    pub fn mode(&self) -> OverlayMode {
        self.mode.get()
    }

    pub fn set_mode(&self, mode: OverlayMode) {
        self.mode.set(mode);
        self.stack.set_visible_child_name(mode_name(mode));
        let (width, height) = match mode {
            OverlayMode::Expanded => (self.expanded_input_width, self.expanded_input_height),
            OverlayMode::Compact | OverlayMode::Hidden => (180, 48),
        };
        apply_input_region(&self.window, width, height, self.click_through);
    }

    pub fn toggle(&self) {
        let next_mode = match self.mode() {
            OverlayMode::Expanded => OverlayMode::Compact,
            OverlayMode::Compact | OverlayMode::Hidden => OverlayMode::Expanded,
        };
        self.set_mode(next_mode);
    }

    pub fn append_event(&self, event: &Event) {
        if event.event_type == EventType::Connection {
            self.status.set_text(&event.content);
            return;
        }
        let text = match event.event_type {
            EventType::Danmaku => {
                let sender = event
                    .user_name
                    .clone()
                    .or_else(|| event.user_id.map(|user_id| format!("UID {user_id}")));
                match sender {
                    Some(sender) => format!("{sender}：{}", event.content),
                    None => event.content.clone(),
                }
            }
            event_type => {
                let username = event.user_name.as_deref().unwrap_or("匿名");
                let kind = match event_type {
                    EventType::SuperChat => "[SC] ",
                    EventType::Gift => "[礼物] ",
                    EventType::UserEnter => "[进入] ",
                    EventType::Follow => "[关注] ",
                    EventType::System | EventType::Connection | EventType::Danmaku => "",
                };
                format!("{kind}{username}：{}", event.content)
            }
        };
        let label = Label::new(Some(&text));
        label.add_css_class("danmaku-message");
        label.set_halign(Align::Start);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        label.set_max_width_chars(100);
        let attributes = gtk4::pango::AttrList::new();
        attributes.insert(gtk4::pango::AttrSize::new(
            self.font_size.max(8) * gtk4::pango::SCALE,
        ));
        label.set_attributes(Some(&attributes));
        if let Some(color) = event.color.as_deref().filter(|color| {
            color.len() == 7
                && color.starts_with('#')
                && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
        }) {
            label.set_markup(&format!(
                "<span foreground=\"{color}\">{}</span>",
                glib::markup_escape_text(&text)
            ));
        }
        self.feed.append(&label);
        let expired_label = label.clone();
        glib::timeout_add_local_once(
            std::time::Duration::from_secs(self.message_lifetime.max(1)),
            move || {
                if let Some(parent) = expired_label
                    .parent()
                    .and_then(|p| p.downcast::<Box>().ok())
                {
                    parent.remove(&expired_label);
                }
            },
        );
        while self.feed.observe_children().n_items() > 8 {
            if let Some(child) = self.feed.first_child() {
                self.feed.remove(&child);
            } else {
                break;
            }
        }
    }

    pub fn set_status(&self, value: &str) {
        self.status.set_text(value);
    }
}

impl OverlayController {
    pub fn new(mode: OverlayMode) -> Self {
        Self { mode }
    }

    pub fn mode(&self) -> OverlayMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: OverlayMode) {
        self.mode = mode;
    }

    pub fn toggle(&mut self) {
        self.mode = match self.mode {
            OverlayMode::Expanded => OverlayMode::Compact,
            OverlayMode::Compact | OverlayMode::Hidden => OverlayMode::Expanded,
        };
    }
}

pub fn install_styles() {
    let Some(display) = gdk::Display::default() else {
        warn!("cannot install overlay styles without a GDK display");
        return;
    };

    let provider = gtk4::CssProvider::new();
    provider.load_from_data(STYLES);
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

pub fn build_overlay_window(
    application: &Application,
    config: &OverlayConfig,
    mode: OverlayMode,
) -> OverlayHandle {
    let window = ApplicationWindow::builder()
        .application(application)
        .title("BiliOverlay")
        .default_width(config.width)
        .default_height(config.height)
        .decorated(false)
        .resizable(false)
        .build();

    window.add_css_class("overlay-window");
    window.init_layer_shell();
    window.set_namespace(Some(OVERLAY_NAMESPACE));
    window.set_layer(Layer::Overlay);
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Left, true);
    window.set_anchor(Edge::Right, false);
    window.set_anchor(Edge::Bottom, false);
    window.set_exclusive_zone(0);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_opacity(config.opacity.clamp(0.1, 1.0));
    window.set_margin(Edge::Left, config.x_offset);
    window.set_margin(Edge::Top, config.y_offset);

    let root = Box::builder()
        .orientation(Orientation::Vertical)
        .width_request(config.width)
        .height_request(config.height)
        .halign(Align::Fill)
        .valign(Align::Start)
        .build();
    root.add_css_class("overlay-root");

    let stack = Stack::builder().hexpand(true).vexpand(true).build();
    let (expanded, status, feed) = build_expanded_panel(config, mode);
    let compact = build_mini_panel("展开弹幕", "compact-control");
    let hidden = build_mini_panel("显示弹幕", "hidden-control");
    stack.add_named(&expanded, Some("expanded"));
    stack.add_named(&compact, Some("compact"));
    stack.add_named(&hidden, Some("hidden"));
    stack.set_visible_child_name(mode_name(mode));
    root.append(&stack);
    window.set_child(Some(&root));

    let compact_button = first_button(&compact);
    let hidden_button = first_button(&hidden);
    let mode_cell = Rc::new(Cell::new(mode));
    let controls = expanded
        .first_child()
        .and_then(|header| header.last_child())
        .and_then(|child| child.downcast::<Box>().ok());
    let collapse_button = controls
        .as_ref()
        .and_then(|row| row.first_child())
        .and_then(|child| child.downcast::<Button>().ok());
    let hide_button = controls
        .as_ref()
        .and_then(|row| row.last_child())
        .and_then(|child| child.downcast::<Button>().ok());

    let click_through = config.click_through;
    let expanded_input_width = config.width + 48;
    // The panel has 16 px top padding and a roughly 44 px header.
    // Restrict pointer input to this strip so the danmaku area passes clicks through.
    let expanded_input_height = 76;

    if let Some(button) = collapse_button {
        let stack = stack.clone();
        let window = window.clone();
        let mode_cell = Rc::clone(&mode_cell);
        button.connect_clicked(move |_| {
            mode_cell.set(OverlayMode::Compact);
            stack.set_visible_child_name("compact");
            apply_input_region(&window, 180, 48, click_through);
        });
    }
    if let Some(button) = hide_button {
        let stack = stack.clone();
        let window = window.clone();
        let mode_cell = Rc::clone(&mode_cell);
        button.connect_clicked(move |_| {
            mode_cell.set(OverlayMode::Hidden);
            stack.set_visible_child_name("hidden");
            apply_input_region(&window, 180, 48, click_through);
        });
    }
    {
        let stack = stack.clone();
        let window = window.clone();
        let mode_cell = Rc::clone(&mode_cell);
        compact_button.connect_clicked(move |_| {
            mode_cell.set(OverlayMode::Expanded);
            stack.set_visible_child_name("expanded");
            apply_input_region(
                &window,
                expanded_input_width,
                expanded_input_height,
                click_through,
            );
        });
    }
    {
        let stack = stack.clone();
        let window = window.clone();
        let mode_cell = Rc::clone(&mode_cell);
        hidden_button.connect_clicked(move |_| {
            mode_cell.set(OverlayMode::Expanded);
            stack.set_visible_child_name("expanded");
            apply_input_region(
                &window,
                expanded_input_width,
                expanded_input_height,
                click_through,
            );
        });
    }
    let initial_region = if mode == OverlayMode::Expanded {
        (expanded_input_width, expanded_input_height)
    } else {
        (180, 48)
    };
    window.connect_map(move |window| {
        apply_input_region(window, initial_region.0, initial_region.1, click_through)
    });

    let drag = GestureDrag::new();
    let position_x = Rc::new(Cell::new(config.x_offset));
    let position_y = Rc::new(Cell::new(config.y_offset));
    let drag_origin_x = Rc::new(Cell::new(config.x_offset));
    let drag_origin_y = Rc::new(Cell::new(config.y_offset));

    {
        let window = window.clone();
        let position_x = Rc::clone(&position_x);
        let position_y = Rc::clone(&position_y);
        let drag_origin_x = Rc::clone(&drag_origin_x);
        let drag_origin_y = Rc::clone(&drag_origin_y);
        drag.connect_drag_begin(move |_, _, _| {
            drag_origin_x.set(position_x.get());
            drag_origin_y.set(position_y.get());
            window.set_cursor_from_name(Some("grabbing"));
        });
    }

    {
        let window = window.clone();
        let position_x = Rc::clone(&position_x);
        let position_y = Rc::clone(&position_y);
        let drag_origin_x = Rc::clone(&drag_origin_x);
        let drag_origin_y = Rc::clone(&drag_origin_y);
        drag.connect_drag_update(move |_, offset_x, offset_y| {
            let x = drag_origin_x.get() + offset_x.round() as i32;
            let y = drag_origin_y.get() + offset_y.round() as i32;
            position_x.set(x);
            position_y.set(y);
            window.set_margin(Edge::Left, x);
            window.set_margin(Edge::Top, y);
        });
    }

    let weak_window = window.downgrade();
    drag.connect_drag_end(move |_, _, _| {
        if let Some(window) = weak_window.upgrade() {
            window.set_cursor_from_name(Some("grab"));
        }
    });
    expanded
        .first_child()
        .expect("expanded panel header")
        .add_controller(drag);

    OverlayHandle {
        window,
        stack,
        mode: mode_cell,
        click_through,
        expanded_input_width,
        expanded_input_height,
        feed,
        status,
        font_size: config.font_size,
        message_lifetime: config.message_lifetime_seconds,
    }
}

fn mode_name(mode: OverlayMode) -> &'static str {
    match mode {
        OverlayMode::Expanded => "expanded",
        OverlayMode::Compact => "compact",
        OverlayMode::Hidden => "hidden",
    }
}

fn first_button(panel: &Box) -> Button {
    panel
        .first_child()
        .and_then(|child| child.downcast::<Button>().ok())
        .expect("mini panel must contain a button")
}

fn build_expanded_panel(config: &OverlayConfig, mode: OverlayMode) -> (Box, Label, Box) {
    let panel = Box::builder()
        .orientation(Orientation::Vertical)
        .halign(Align::Start)
        .valign(Align::Start)
        .build();
    panel.add_css_class("expanded-panel");

    let header = Box::builder()
        .orientation(Orientation::Horizontal)
        .halign(Align::Fill)
        .build();
    header.add_css_class("stage-banner");
    header.set_cursor_from_name(Some("grab"));
    let title = Label::new(Some("BiliOverlay"));
    title.add_css_class("stage-title");
    title.set_hexpand(true);
    title.set_halign(Align::Start);
    header.append(&title);

    let controls = Box::builder().orientation(Orientation::Horizontal).build();
    let collapse = Button::with_label("收起");
    collapse.add_css_class("overlay-button");
    let hide = Button::with_label("隐藏");
    hide.add_css_class("overlay-button");
    controls.append(&collapse);
    controls.append(&hide);
    header.append(&controls);
    panel.append(&header);

    let status = Label::new(Some(&format!(
        "niri overlay layer active · {:?} · {} tracks",
        mode, config.track_count
    )));
    status.add_css_class("stage-status");
    status.set_halign(Align::Start);
    panel.append(&status);

    let feed = Box::builder()
        .orientation(Orientation::Vertical)
        .spacing(3)
        .hexpand(true)
        .halign(Align::Fill)
        .build();
    feed.add_css_class("danmaku-feed");
    panel.append(&feed);
    (panel, status, feed)
}

fn build_mini_panel(label: &str, css_class: &str) -> Box {
    let panel = Box::builder()
        .orientation(Orientation::Horizontal)
        .halign(Align::Start)
        .valign(Align::Start)
        .build();
    panel.add_css_class(css_class);
    let button = Button::with_label(label);
    button.add_css_class("overlay-button");
    panel.append(&button);
    panel
}

fn apply_input_region(window: &ApplicationWindow, width: i32, height: i32, click_through: bool) {
    let Some(surface) = window.surface() else {
        return;
    };
    if !click_through {
        surface.set_input_region(None);
        return;
    }
    let rectangle = gtk4::cairo::RectangleInt::new(0, 0, width, height);
    let region = gtk4::cairo::Region::create_rectangle(&rectangle);
    surface.set_input_region(Some(&region));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggles_between_expanded_and_compact() {
        let mut overlay = OverlayController::new(OverlayMode::Expanded);
        overlay.toggle();
        assert_eq!(overlay.mode(), OverlayMode::Compact);
        overlay.toggle();
        assert_eq!(overlay.mode(), OverlayMode::Expanded);
    }
}
