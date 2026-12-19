//! Playback *state*: queue, position, shuffle, repeat, volume. It decides what
//! should be playing; `audio.rs` makes the sound. Demo songs have no file, so
//! for those `tick` still advances a simulated clock.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Repeat {
    Off,
    All,
    One,
}

pub struct Player {
    pub queue: Vec<usize>,
    pub pos: usize,
    pub playing: bool,
    pub elapsed: f32,
    pub volume: f32,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Bumped whenever the audio engine must (re)load the current track:
    /// a new song was chosen, or the current one restarts.
    pub load_id: u64,
    /// A seek the audio engine has not applied yet (seconds).
    pub pending_seek: Option<f32>,
    /// Songs added with "Play next" that sit right after the current one.
    /// They play in order even when shuffle is on.
    pinned: usize,
    rng: u64,
}

impl Player {
    pub fn new() -> Self {
        Self {
            queue: Vec::new(),
            pos: 0,
            playing: false,
            elapsed: 0.0,
            volume: 0.7,
            muted: false,
            shuffle: false,
            repeat: Repeat::Off,
            load_id: 0,
            pending_seek: None,
            pinned: 0,
            rng: 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn current(&self) -> Option<usize> {
        self.queue.get(self.pos).copied()
    }

    pub fn play_list(&mut self, ids: Vec<usize>, start: usize) {
        if ids.is_empty() {
            return;
        }
        self.pos = start.min(ids.len() - 1);
        self.queue = ids;
        self.pinned = 0;
        self.elapsed = 0.0;
        self.playing = true;
        self.pending_seek = None;
        self.load_id += 1;
    }

    /// Put `ids` right after the current song (after earlier "play next"
    /// songs, so they play in the order they were added). With nothing
    /// playing, they start playing.
    pub fn play_next(&mut self, ids: &[usize]) {
        if ids.is_empty() {
            return;
        }
        if self.queue.is_empty() {
            self.play_list(ids.to_vec(), 0);
            return;
        }
        let at = (self.pos + 1 + self.pinned).min(self.queue.len());
        self.queue.splice(at..at, ids.iter().copied());
        self.pinned += ids.len();
    }

    /// Add `ids` to the end of the queue. With nothing queued, they are
    /// queued paused (the user asked to queue, not to play).
    pub fn add_to_queue(&mut self, ids: &[usize]) {
        if ids.is_empty() {
            return;
        }
        let was_empty = self.queue.is_empty();
        self.queue.extend_from_slice(ids);
        if was_empty {
            self.pos = 0;
            self.elapsed = 0.0;
            self.pending_seek = None;
            self.load_id += 1;
        }
    }

    /// Play the song at queue position `pos` (from the queue view).
    pub fn jump_to(&mut self, pos: usize) {
        if pos >= self.queue.len() {
            return;
        }
        // Skipping over "play next" songs uses them up.
        self.pinned = self.pinned.saturating_sub(pos.saturating_sub(self.pos));
        if pos <= self.pos {
            self.pinned = 0;
        }
        self.pos = pos;
        self.elapsed = 0.0;
        self.pending_seek = None;
        self.playing = true;
        self.load_id += 1;
    }

    /// Take queue position `pos` out of the queue (not the current song).
    pub fn remove_at(&mut self, pos: usize) {
        if pos >= self.queue.len() || pos == self.pos {
            return;
        }
        self.queue.remove(pos);
        if pos < self.pos {
            self.pos -= 1;
        } else if pos <= self.pos + self.pinned {
            self.pinned -= 1;
        }
    }

    /// Remove several upcoming songs (by queue position) at once.
    pub fn remove_positions(&mut self, positions: &[usize]) {
        let mut ps: Vec<usize> = positions.to_vec();
        ps.sort_unstable();
        ps.dedup();
        for p in ps.into_iter().rev() {
            self.remove_at(p);
        }
    }

    /// Move the upcoming songs at `positions` together to the gap before
    /// position `gap` (dragged in the queue), keeping their order.
    pub fn move_block(&mut self, positions: &[usize], gap: usize) {
        let ps: Vec<usize> = positions.iter().copied().filter(|&p| p > self.pos && p < self.queue.len()).collect();
        if ps.is_empty() {
            return;
        }
        let gap = gap.clamp(self.pos + 1, self.queue.len());
        move_rows(&mut self.queue, &ps, gap);
        // A manual order beats "play next" bookkeeping.
        self.pinned = 0;
    }

    /// Move the song at `from` to `to` (both upcoming positions).
    pub fn move_item(&mut self, from: usize, to: usize) {
        let n = self.queue.len();
        if from >= n || to >= n || from == to || from <= self.pos || to <= self.pos {
            return;
        }
        let id = self.queue.remove(from);
        self.queue.insert(to, id);
        // A manual order beats "play next" bookkeeping.
        self.pinned = 0;
    }

    /// Remove every copy of song `id` (it left the library). If it was
    /// playing, the next song takes its place.
    pub fn remove_track(&mut self, id: usize) {
        if !self.queue.contains(&id) {
            return;
        }
        let current_gone = self.current() == Some(id);
        let mut p = 0;
        let mut new_pos = self.pos;
        self.queue.retain(|&t| {
            let keep = t != id;
            if !keep && p < self.pos {
                new_pos -= 1;
            }
            p += 1;
            keep
        });
        self.pos = new_pos;
        self.pinned = self.pinned.min(self.queue.len().saturating_sub(self.pos + 1));
        if self.queue.is_empty() {
            self.clear();
        } else if current_gone {
            if self.pos >= self.queue.len() {
                self.pos = 0;
                self.playing = false;
            }
            self.elapsed = 0.0;
            self.pending_seek = None;
            self.load_id += 1;
        }
    }

    /// Drop everything after the current song.
    pub fn clear_upcoming(&mut self) {
        self.queue.truncate(self.pos + 1);
        self.pinned = 0;
    }

    /// How many "play next" songs follow the current one.
    pub fn pinned(&self) -> usize {
        self.pinned
    }

    /// Queue positions after the current song.
    pub fn upcoming(&self) -> std::ops::Range<usize> {
        (self.pos + 1).min(self.queue.len())..self.queue.len()
    }

    /// Forget the queue and stop (used when the library is replaced).
    pub fn clear(&mut self) {
        self.queue.clear();
        self.pinned = 0;
        self.pos = 0;
        self.elapsed = 0.0;
        self.playing = false;
        self.pending_seek = None;
        self.load_id += 1;
    }

    /// Jump within the current track.
    pub fn seek(&mut self, secs: f32) {
        if self.current().is_some() {
            self.elapsed = secs.max(0.0);
            self.pending_seek = Some(self.elapsed);
        }
    }

    /// The current track played to its end (called by the audio engine, or by
    /// `tick` for demo songs).
    pub fn on_ended(&mut self) {
        if self.repeat == Repeat::One {
            self.elapsed = 0.0;
            self.pending_seek = None;
            self.load_id += 1;
        } else {
            self.next();
        }
    }

    pub fn toggle(&mut self) {
        if self.current().is_some() {
            self.playing = !self.playing;
        }
    }

    pub fn cycle_repeat(&mut self) {
        self.repeat = match self.repeat {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
    }

    fn rand(&mut self) -> u64 {
        // xorshift64: good enough for picking a "random" next track.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    pub fn next(&mut self) {
        let n = self.queue.len();
        if n == 0 {
            return;
        }
        self.elapsed = 0.0;
        self.pending_seek = None;
        self.load_id += 1;
        if self.pinned > 0 && self.pos + 1 < n {
            self.pinned -= 1;
            self.pos += 1;
        } else if self.shuffle && n > 1 {
            self.pinned = 0;
            let mut p = (self.rand() % n as u64) as usize;
            if p == self.pos {
                p = (p + 1) % n;
            }
            self.pos = p;
        } else if self.pos + 1 < n {
            self.pos += 1;
        } else if self.repeat == Repeat::All {
            self.pos = 0;
        } else {
            // End of the queue: rewind and stop.
            self.pos = 0;
            self.playing = false;
        }
    }

    pub fn prev(&mut self) {
        if self.elapsed > 3.0 || self.pos == 0 {
            self.seek(0.0);
        } else {
            self.pos -= 1;
            self.pinned = 0;
            self.elapsed = 0.0;
            self.pending_seek = None;
            self.load_id += 1;
        }
    }

    /// Advance the simulated clock (demo songs only). `duration` is the
    /// current track length.
    pub fn tick(&mut self, dt: f32, duration: f32) {
        if !self.playing || self.current().is_none() {
            return;
        }
        self.elapsed += dt;
        if self.elapsed >= duration {
            self.on_ended();
        }
    }

    pub fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }
}

/// Move the items at `rows` together to the gap before index `gap`,
/// keeping their order (the rest keep theirs too).
pub fn move_rows<T>(v: &mut Vec<T>, rows: &[usize], gap: usize) {
    let mut rows: Vec<usize> = rows.iter().copied().filter(|&r| r < v.len()).collect();
    rows.sort_unstable();
    rows.dedup();
    if rows.is_empty() {
        return;
    }
    let gap = gap.min(v.len());
    // Moved items in front of the gap make it shift down.
    let before = rows.iter().filter(|&&r| r < gap).count();
    let mut moving = Vec::with_capacity(rows.len());
    for &r in rows.iter().rev() {
        moving.push(v.remove(r));
    }
    moving.reverse();
    let at = gap - before;
    for (k, item) in moving.into_iter().enumerate() {
        v.insert(at + k, item);
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn rows_move_together_and_keep_their_order() {
        let mut v: Vec<char> = "abcdef".chars().collect();
        move_rows(&mut v, &[1, 3], 6); // b, d to the end
        assert_eq!(v.iter().collect::<String>(), "acefbd");
        let mut v: Vec<char> = "abcdef".chars().collect();
        move_rows(&mut v, &[4, 5], 1); // e, f after a
        assert_eq!(v.iter().collect::<String>(), "aefbcd");
        let mut v: Vec<char> = "abcdef".chars().collect();
        move_rows(&mut v, &[2], 2); // dropped where it was
        assert_eq!(v.iter().collect::<String>(), "abcdef");
        move_rows(&mut v, &[0, 9], 3); // out-of-range rows are ignored
        assert_eq!(v.iter().collect::<String>(), "bcadef");
    }

    #[test]
    fn queue_blocks_move_only_after_the_playing_song() {
        let mut p = Player::new();
        p.play_list(vec![10, 11, 12, 13, 14], 1);
        p.move_block(&[0, 3, 4], 2); // 0 is behind the playing song: ignored
        assert_eq!(p.queue, vec![10, 11, 13, 14, 12]);
        assert_eq!(p.current(), Some(11));
        p.remove_positions(&[2, 4, 0]);
        assert_eq!(p.queue, vec![11, 14]);
        assert_eq!(p.current(), Some(11));
    }

    use super::*;

    fn loaded(n: usize) -> Player {
        let mut p = Player::new();
        p.play_list((0..n).collect(), 0);
        p
    }

    #[test]
    fn next_walks_the_queue_then_stops() {
        let mut p = loaded(3);
        p.next();
        p.next();
        assert_eq!(p.pos, 2);
        assert!(p.playing);
        p.next(); // past the end, repeat off
        assert_eq!(p.pos, 0);
        assert!(!p.playing);
    }

    #[test]
    fn repeat_all_wraps_and_keeps_playing() {
        let mut p = loaded(2);
        p.repeat = Repeat::All;
        p.next();
        p.next();
        assert_eq!(p.pos, 0);
        assert!(p.playing);
    }

    #[test]
    fn prev_restarts_track_after_three_seconds() {
        let mut p = loaded(3);
        p.next();
        p.elapsed = 10.0;
        p.prev();
        assert_eq!(p.pos, 1); // restarted, did not go back
        assert_eq!(p.elapsed, 0.0);
        p.prev();
        assert_eq!(p.pos, 0);
    }

    #[test]
    fn tick_advances_and_rolls_over_to_next_track() {
        let mut p = loaded(2);
        p.tick(10.0, 30.0);
        assert!((p.elapsed - 10.0).abs() < 1e-4);
        p.tick(25.0, 30.0);
        assert_eq!(p.pos, 1);
        assert_eq!(p.elapsed, 0.0);
    }

    #[test]
    fn repeat_one_loops_same_track() {
        let mut p = loaded(2);
        p.repeat = Repeat::One;
        p.tick(31.0, 30.0);
        assert_eq!(p.pos, 0);
        assert_eq!(p.elapsed, 0.0);
    }

    #[test]
    fn paused_player_does_not_advance() {
        let mut p = loaded(2);
        p.playing = false;
        p.tick(5.0, 30.0);
        assert_eq!(p.elapsed, 0.0);
    }

    #[test]
    fn shuffle_never_repeats_current_track() {
        let mut p = loaded(5);
        p.shuffle = true;
        for _ in 0..200 {
            let before = p.pos;
            p.next();
            assert_ne!(p.pos, before);
        }
    }

    #[test]
    fn choosing_or_skipping_songs_asks_the_engine_to_reload() {
        let mut p = Player::new();
        let a = p.load_id;
        p.play_list(vec![0, 1, 2], 1);
        assert!(p.load_id > a);
        let b = p.load_id;
        p.next();
        assert!(p.load_id > b);
        let c = p.load_id;
        p.elapsed = 1.0;
        p.prev(); // under 3s in: goes back a track
        assert!(p.load_id > c);
        assert_eq!(p.pos, 1);
    }

    #[test]
    fn restarting_the_song_is_a_seek_not_a_reload() {
        let mut p = loaded(3);
        p.next();
        p.elapsed = 10.0;
        let id = p.load_id;
        p.prev();
        assert_eq!(p.load_id, id);
        assert_eq!(p.pending_seek, Some(0.0));
        assert_eq!(p.elapsed, 0.0);
    }

    #[test]
    fn seek_updates_elapsed_and_is_queued_for_the_engine() {
        let mut p = loaded(1);
        p.seek(42.5);
        assert_eq!(p.elapsed, 42.5);
        assert_eq!(p.pending_seek, Some(42.5));
        p.seek(-5.0);
        assert_eq!(p.elapsed, 0.0);
        let mut empty = Player::new();
        empty.seek(3.0);
        assert_eq!(empty.pending_seek, None);
    }

    #[test]
    fn on_ended_follows_repeat_mode() {
        let mut p = loaded(2);
        p.repeat = Repeat::One;
        let id = p.load_id;
        p.on_ended();
        assert_eq!(p.pos, 0);
        assert!(p.load_id > id, "repeat-one reloads the same song");
        p.repeat = Repeat::Off;
        p.on_ended();
        assert_eq!(p.pos, 1);
    }

    #[test]
    fn clear_stops_and_empties_the_queue() {
        let mut p = loaded(3);
        p.next();
        p.clear();
        assert!(p.queue.is_empty());
        assert!(p.current().is_none());
        assert!(!p.playing);
    }

    #[test]
    fn play_next_goes_right_after_the_current_song_in_order() {
        let mut p = loaded(3); // [0 1 2], playing 0
        p.play_next(&[7]);
        p.play_next(&[8, 9]);
        assert_eq!(p.queue, vec![0, 7, 8, 9, 1, 2]);
        // Even with shuffle on, "play next" songs come first.
        p.shuffle = true;
        p.next();
        assert_eq!(p.current(), Some(7));
        p.next();
        p.next();
        assert_eq!(p.current(), Some(9));
    }

    #[test]
    fn add_to_queue_appends_and_starts_paused_when_empty() {
        let mut p = Player::new();
        p.add_to_queue(&[4, 5]);
        assert_eq!(p.current(), Some(4));
        assert!(!p.playing);
        p.add_to_queue(&[6]);
        assert_eq!(p.queue, vec![4, 5, 6]);
        let mut q = Player::new();
        q.play_next(&[3]);
        assert!(q.playing, "play next with nothing queued just plays");
    }

    #[test]
    fn queue_edits_keep_the_current_song() {
        let mut p = loaded(5); // [0 1 2 3 4]
        p.jump_to(2);
        assert_eq!(p.current(), Some(2));
        p.remove_at(0);
        assert_eq!(p.queue, vec![1, 2, 3, 4]);
        assert_eq!(p.current(), Some(2));
        p.remove_at(p.pos); // can't remove the current song this way
        assert_eq!(p.queue.len(), 4);
        p.move_item(3, 2);
        assert_eq!(p.queue, vec![1, 2, 4, 3]);
        assert_eq!(p.upcoming(), 2..4);
    }

    #[test]
    fn removing_the_playing_song_moves_on() {
        let mut p = Player::new();
        p.play_list(vec![0, 1, 0, 2], 1); // playing 1
        p.remove_track(0);
        assert_eq!(p.queue, vec![1, 2]);
        assert_eq!(p.current(), Some(1));
        let id = p.load_id;
        p.remove_track(1);
        assert_eq!(p.current(), Some(2));
        assert!(p.load_id > id);
        p.remove_track(2);
        assert!(p.queue.is_empty());
        assert!(!p.playing);
    }

    #[test]
    fn empty_queue_is_safe() {
        let mut p = Player::new();
        p.next();
        p.prev();
        p.toggle();
        p.tick(1.0, 0.0);
        assert!(p.current().is_none());
        assert!(!p.playing);
    }
}
