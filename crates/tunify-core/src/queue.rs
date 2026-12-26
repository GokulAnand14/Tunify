use std::collections::HashSet;

use rand::seq::SliceRandom;

use crate::models::{RepeatMode, Track};

#[derive(Debug, Clone, Default)]
pub struct QueueManager {
    tracks: Vec<Track>,
    play_order: Vec<usize>,
    order_pos: Option<usize>,
    repeat: RepeatMode,
    shuffle: bool,
}

impl QueueManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn current_index(&self) -> Option<usize> {
        self.order_pos
            .and_then(|pos| self.play_order.get(pos).copied())
    }

    pub fn current_track(&self) -> Option<&Track> {
        self.current_index().and_then(|idx| self.tracks.get(idx))
    }

    pub fn set_queue(&mut self, tracks: Vec<Track>, start_index: usize) -> Option<&Track> {
        let target_id = tracks.get(start_index).map(|t| t.id.clone());
        let mut seen = HashSet::with_capacity(tracks.len());
        let mut deduped = Vec::with_capacity(tracks.len());
        for track in tracks {
            if seen.insert(track.id.clone()) {
                deduped.push(track);
            }
        }
        self.tracks = deduped;
        if self.tracks.is_empty() {
            self.play_order.clear();
            self.order_pos = None;
            return None;
        }
        let clamped = target_id
            .and_then(|id| self.tracks.iter().position(|t| t.id == id))
            .unwrap_or_else(|| start_index.min(self.tracks.len() - 1));
        self.rebuild_order(Some(clamped));
        self.order_pos = Some(0);
        if !self.shuffle {
            self.order_pos = Some(clamped);
        }
        self.current_track()
    }

    pub fn enqueue(&mut self, track: Track) {
        if self.tracks.iter().any(|t| t.id == track.id) {
            return;
        }
        let new_idx = self.tracks.len();
        self.tracks.push(track);
        self.play_order.push(new_idx);
        if self.order_pos.is_none() {
            self.order_pos = Some(0);
        }
    }

    pub fn enqueue_next(&mut self, track: Track) {
        if self.tracks.is_empty() || self.order_pos.is_none() {
            self.enqueue(track);
            return;
        }
        if let Some(existing_idx) = self.tracks.iter().position(|t| t.id == track.id) {
            if Some(existing_idx) == self.current_index() {
                return;
            }
            if let Some(old_order_pos) = self.play_order.iter().position(|&idx| idx == existing_idx)
            {
                let cur_order_pos = self.order_pos.unwrap_or(0);
                self.play_order.remove(old_order_pos);
                let adjusted_cur = if old_order_pos < cur_order_pos {
                    cur_order_pos - 1
                } else {
                    cur_order_pos
                };
                self.order_pos = Some(adjusted_cur);
                let insert_pos = (adjusted_cur + 1).min(self.play_order.len());
                self.play_order.insert(insert_pos, existing_idx);
            }
            return;
        }
        let new_idx = self.tracks.len();
        self.tracks.push(track);
        let insert_pos = (self.order_pos.unwrap_or(0) + 1).min(self.play_order.len());
        self.play_order.insert(insert_pos, new_idx);
    }

    pub fn jump_to(&mut self, queue_index: usize) -> Option<&Track> {
        if queue_index >= self.tracks.len() {
            return None;
        }
        let pos = self.play_order.iter().position(|&idx| idx == queue_index)?;
        self.order_pos = Some(pos);
        self.current_track()
    }

    pub fn remove_at(&mut self, queue_index: usize) -> bool {
        if queue_index >= self.tracks.len() {
            return false;
        }
        let current_idx = self.current_index();
        self.tracks.remove(queue_index);

        let mut new_order = Vec::with_capacity(self.tracks.len());
        for &idx in &self.play_order {
            if idx == queue_index {
                continue;
            }
            new_order.push(if idx > queue_index { idx - 1 } else { idx });
        }
        self.play_order = new_order;

        if self.tracks.is_empty() {
            self.order_pos = None;
            return true;
        }

        self.order_pos = match current_idx {
            Some(cur) if cur == queue_index => {
                let prev_pos = self.order_pos.unwrap_or(0);
                if prev_pos < self.play_order.len() {
                    Some(prev_pos)
                } else if self.repeat == RepeatMode::All {
                    Some(0)
                } else {
                    None
                }
            }
            Some(cur) => {
                let adjusted = if cur > queue_index { cur - 1 } else { cur };
                self.play_order.iter().position(|&idx| idx == adjusted)
            }
            None => None,
        };
        true
    }

    pub fn move_track(&mut self, from: usize, to: usize) -> bool {
        let len = self.tracks.len();
        if from >= len || to >= len || from == to {
            return false;
        }
        let item = self.tracks.remove(from);
        self.tracks.insert(to, item);

        for slot in &mut self.play_order {
            let idx = *slot;
            *slot = if idx == from {
                to
            } else if from < to && idx > from && idx <= to {
                idx - 1
            } else if from > to && idx >= to && idx < from {
                idx + 1
            } else {
                idx
            };
        }
        true
    }

    pub fn restore(
        &mut self,
        tracks: Vec<Track>,
        current_index: Option<usize>,
        shuffle: bool,
        repeat: RepeatMode,
    ) {
        let mut seen = HashSet::with_capacity(tracks.len());
        let mut deduped = Vec::with_capacity(tracks.len());
        for track in tracks {
            if seen.insert(track.id.clone()) {
                deduped.push(track);
            }
        }
        self.tracks = deduped;
        self.shuffle = shuffle;
        self.repeat = repeat;

        if self.tracks.is_empty() {
            self.play_order.clear();
            self.order_pos = None;
            return;
        }

        let target = current_index.map(|i| i.min(self.tracks.len() - 1));
        self.rebuild_order(target);
        self.order_pos = target.and_then(|c| self.play_order.iter().position(|&i| i == c));
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
        self.play_order.clear();
        self.order_pos = None;
    }

    pub fn next(&mut self, manual_skip: bool) -> Option<&Track> {
        if self.tracks.is_empty() {
            return None;
        }
        if !manual_skip && self.repeat == RepeatMode::One {
            return self.current_track();
        }
        let pos = self.order_pos.unwrap_or(0);
        if pos + 1 < self.play_order.len() {
            self.order_pos = Some(pos + 1);
            return self.current_track();
        }
        match self.repeat {
            RepeatMode::All => {
                self.order_pos = Some(0);
                self.current_track()
            }
            RepeatMode::Off | RepeatMode::One => {
                if manual_skip {
                    None
                } else {
                    self.order_pos = None;
                    None
                }
            }
        }
    }

    pub fn previous(&mut self) -> Option<&Track> {
        if self.tracks.is_empty() {
            return None;
        }
        let pos = self.order_pos?;
        if pos > 0 {
            self.order_pos = Some(pos - 1);
            return self.current_track();
        }
        if self.repeat == RepeatMode::All {
            self.order_pos = Some(self.play_order.len() - 1);
            return self.current_track();
        }
        self.current_track()
    }

    pub fn toggle_shuffle(&mut self) -> bool {
        self.shuffle = !self.shuffle;
        let current = self.current_index();
        self.rebuild_order(current);
        if let Some(cur) = current {
            self.order_pos = self.play_order.iter().position(|&i| i == cur);
        }
        self.shuffle
    }

    pub fn set_repeat(&mut self, repeat: RepeatMode) {
        self.repeat = repeat;
    }

    pub fn cycle_repeat(&mut self) -> RepeatMode {
        self.repeat = match self.repeat {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        };
        self.repeat
    }

    fn rebuild_order(&mut self, anchor: Option<usize>) {
        let len = self.tracks.len();
        if len == 0 {
            self.play_order.clear();
            self.order_pos = None;
            return;
        }
        if !self.shuffle {
            self.play_order = (0..len).collect();
            return;
        }
        let mut rest: Vec<usize> = (0..len).filter(|&i| Some(i) != anchor).collect();
        let mut rng = rand::rng();
        rest.shuffle(&mut rng);
        self.play_order.clear();
        if let Some(idx) = anchor.filter(|&i| i < len) {
            self.play_order.push(idx);
        }
        self.play_order.extend(rest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ArtistRef, TrackSource};

    fn make_track(id: &str) -> Track {
        Track {
            id: id.to_string(),
            title: format!("Track {id}"),
            artists: vec![ArtistRef {
                id: None,
                name: "Artist".to_string(),
            }],
            album: None,
            duration_secs: 180,
            thumbnail_url: None,
            source: TrackSource::YtMusic,
        }
    }

    #[test]
    fn queue_next_respects_repeat_modes() {
        let mut q = QueueManager::new();
        q.set_queue(vec![make_track("a"), make_track("b")], 0);
        assert_eq!(q.current_track().map(|t| t.id.as_str()), Some("a"));

        q.set_repeat(RepeatMode::One);
        assert_eq!(q.next(false).map(|t| t.id.as_str()), Some("a"));
        assert_eq!(q.next(true).map(|t| t.id.as_str()), Some("b"));

        q.set_repeat(RepeatMode::All);
        assert_eq!(q.next(false).map(|t| t.id.as_str()), Some("a"));

        q.set_repeat(RepeatMode::Off);
        assert_eq!(q.next(false).map(|t| t.id.as_str()), Some("b"));
        assert!(q.next(false).is_none());
    }

    #[test]
    fn shuffle_preserves_current_track_at_front() {
        let mut q = QueueManager::new();
        let tracks = ["a", "b", "c", "d", "e"]
            .into_iter()
            .map(make_track)
            .collect();
        q.set_queue(tracks, 2);
        assert_eq!(q.current_track().map(|t| t.id.as_str()), Some("c"));

        assert!(q.toggle_shuffle());
        assert_eq!(q.current_track().map(|t| t.id.as_str()), Some("c"));
        assert_eq!(q.order_pos, Some(0));
    }

    #[test]
    fn remove_at_adjusts_current_index() {
        let mut q = QueueManager::new();
        q.set_queue(vec![make_track("a"), make_track("b"), make_track("c")], 2);
        assert!(q.remove_at(0));
        assert_eq!(q.current_track().map(|t| t.id.as_str()), Some("c"));
        assert_eq!(q.current_index(), Some(1));
    }

    #[test]
    fn queue_deduplicates_tracks_and_moves_play_next() {
        let mut q = QueueManager::new();
        q.set_queue(
            vec![
                make_track("a"),
                make_track("b"),
                make_track("a"),
                make_track("c"),
            ],
            2,
        );
        assert_eq!(q.tracks().len(), 3);
        assert_eq!(q.current_track().map(|t| t.id.as_str()), Some("a"));

        q.enqueue(make_track("b"));
        assert_eq!(q.tracks().len(), 3);

        q.enqueue_next(make_track("c"));
        assert_eq!(q.tracks().len(), 3);
        assert_eq!(q.next(true).map(|t| t.id.as_str()), Some("c"));
    }

    #[test]
    fn move_track_updates_play_order_and_preserves_current() {
        let mut q = QueueManager::new();
        q.set_queue(vec![make_track("a"), make_track("b"), make_track("c")], 1);
        assert_eq!(q.current_track().map(|t| t.id.as_str()), Some("b"));

        assert!(q.move_track(1, 0));
        assert_eq!(q.tracks()[0].id, "b");
        assert_eq!(q.tracks()[1].id, "a");
        assert_eq!(q.current_track().map(|t| t.id.as_str()), Some("b"));
        assert_eq!(q.current_index(), Some(0));

        assert!(q.move_track(2, 0));
        assert_eq!(q.tracks()[0].id, "c");
        assert_eq!(q.tracks()[1].id, "b");
        assert_eq!(q.current_index(), Some(1));
    }

    #[test]
    fn restore_recovers_queue_position_and_modes() {
        let mut q = QueueManager::new();
        q.restore(
            vec![make_track("a"), make_track("b"), make_track("c")],
            Some(2),
            true,
            RepeatMode::All,
        );
        assert_eq!(q.current_track().map(|t| t.id.as_str()), Some("c"));
        assert!(q.shuffle());
        assert_eq!(q.repeat(), RepeatMode::All);
    }

    #[test]
    fn removing_last_playing_track_respects_repeat_mode() {
        let mut q = QueueManager::new();
        q.set_queue(vec![make_track("a"), make_track("b")], 1);
        q.set_repeat(RepeatMode::Off);
        assert!(q.remove_at(1));
        assert!(q.current_track().is_none());

        let mut q_all = QueueManager::new();
        q_all.set_queue(vec![make_track("a"), make_track("b")], 1);
        q_all.set_repeat(RepeatMode::All);
        assert!(q_all.remove_at(1));
        assert_eq!(q_all.current_track().map(|t| t.id.as_str()), Some("a"));

        let mut q_mid = QueueManager::new();
        q_mid.set_queue(vec![make_track("a"), make_track("b"), make_track("c")], 1);
        q_mid.set_repeat(RepeatMode::Off);
        assert!(q_mid.remove_at(1));
        assert_eq!(q_mid.current_track().map(|t| t.id.as_str()), Some("c"));
    }
}
