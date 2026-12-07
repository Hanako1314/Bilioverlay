use std::collections::VecDeque;

use crate::event::Event;

pub struct TrackAllocator {
    tracks: Vec<Option<Event>>,
    queue: VecDeque<Event>,
    max_queue: usize,
}

impl TrackAllocator {
    pub fn new(track_count: usize, max_queue: usize) -> Self {
        Self {
            tracks: vec![None; track_count.max(1)],
            queue: VecDeque::new(),
            max_queue,
        }
    }

    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn push(&mut self, event: Event) -> Option<usize> {
        if let Some(index) = self.tracks.iter().position(Option::is_none) {
            self.tracks[index] = Some(event);
            return Some(index);
        }

        if self.queue.len() >= self.max_queue {
            self.queue.pop_front();
        }
        self.queue.push_back(event);
        None
    }

    pub fn release(&mut self, track_index: usize) -> Option<&Event> {
        let track = self.tracks.get_mut(track_index)?;
        *track = self.queue.pop_front();
        track.as_ref()
    }
}
