use std::collections::HashSet;

use crate::{
    config::FilterConfig,
    event::{Event, EventType},
};

pub struct MessageFilter {
    config: FilterConfig,
    blocked_users: HashSet<u64>,
}

impl MessageFilter {
    pub fn new(config: FilterConfig) -> Self {
        let blocked_users = config.blocked_users.iter().copied().collect();
        Self {
            config,
            blocked_users,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn allows(&self, event: &Event) -> bool {
        if !self.config.enabled {
            return true;
        }
        if event
            .user_id
            .is_some_and(|user_id| self.blocked_users.contains(&user_id))
        {
            return false;
        }
        if event.content.chars().count() > self.config.max_message_length {
            return false;
        }
        if self
            .config
            .blocked_keywords
            .iter()
            .any(|keyword| event.content.contains(keyword))
        {
            return false;
        }

        match event.event_type {
            EventType::Danmaku => self.config.show_danmaku,
            EventType::SuperChat => self.config.show_super_chat,
            EventType::Gift => self.config.show_gift,
            EventType::UserEnter => self.config.show_user_enter,
            EventType::System | EventType::Connection => self.config.show_system,
            EventType::Follow => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_configured_keyword() {
        let config = FilterConfig {
            blocked_keywords: vec!["blocked".into()],
            ..FilterConfig::default()
        };
        let filter = MessageFilter::new(config);
        let event = Event::danmaku(1, Some(2), "tester", "this is blocked");

        assert!(!filter.allows(&event));
    }
}
