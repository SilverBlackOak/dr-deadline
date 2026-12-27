//! Which sessions are working, for how long, and which stage that means. Time is passed in, so it can be tested.
use std::collections::HashMap;

/// A working session repeats itself every 15 s. After this long in silence its end signal must have been lost.
pub const SILENCE_MS: u64 = 50_000;
const MAX_SESSIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State { Started, Working, Waiting, Resumed, Finished, Failed, Interrupted, Ended }

impl State {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "started" => Self::Started, "working" => Self::Working, "waiting" => Self::Waiting, "resumed" => Self::Resumed,
            "finished" => Self::Finished, "failed" => Self::Failed, "interrupted" => Self::Interrupted, "ended" => Self::Ended,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Stage { Calm, Restless, Megaphone, Whip }

impl Stage {
    pub fn at(ms: u64) -> Self {
        match ms { 0..=29_999 => Self::Calm, 30_000..=59_999 => Self::Restless, 60_000..=119_999 => Self::Megaphone, _ => Self::Whip }
    }
}

struct Session { since: u64, worked: u64, waiting: bool, heard: u64, sent_at: u64 }
impl Session {
    fn worked(&self, now: u64) -> u64 { self.worked + if self.waiting { 0 } else { now.saturating_sub(self.since) } }
    fn set_waiting(&mut self, w: bool, now: u64) {
        if w != self.waiting { self.worked = self.worked(now); self.since = now; self.waiting = w; }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum View { Idle, Paused, Working(Stage) }

/// How the last piece of work ended, once nothing else is open.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum End { Good, Bad }

#[derive(Default)]
pub struct Tracker { open: HashMap<String, Session>, closed: HashMap<String, (u64, u64)> } // closed: (sent_at, heard)

impl Tracker {
    /// `sent_at` is the sender's clock and only orders one session's signals; `now` is ours and does the timing.
    pub fn signal(&mut self, id: &str, state: State, sent_at: u64, now: u64) -> Option<End> {
        use State::*;
        self.prune(now);
        let newest = self.open.get(id).map(|s| s.sent_at).max(self.closed.get(id).map(|c| c.0)).unwrap_or(0);
        if sent_at < newest { return None }
        match state {
            Finished | Failed | Interrupted | Ended => {
                let was_open = self.open.remove(id).is_some();
                self.closed.insert(id.into(), (sent_at, now));
                if was_open && self.open.is_empty() && state != Ended { return Some(if state == Finished { End::Good } else { End::Bad }) }
            }
            Started | Working | Waiting | Resumed => {
                if state == Started { self.open.remove(id); }
                if !self.open.contains_key(id) && self.open.len() >= MAX_SESSIONS { return None }
                // Not Started and unknown: the pet was opened in the middle of a turn, so count from here.
                let s = self.open.entry(id.into()).or_insert(Session { since: now, worked: 0, waiting: false, heard: now, sent_at });
                (s.heard, s.sent_at) = (now, sent_at);
                s.set_waiting(state == Waiting, now);
            }
        }
        None
    }
    fn prune(&mut self, now: u64) {
        self.open.retain(|_, s| now.saturating_sub(s.heard) < SILENCE_MS);
        self.closed.retain(|_, c| now.saturating_sub(c.1) < SILENCE_MS);
    }
    /// Follows the session that has worked longest. Sessions waiting for the person count only when nothing else works.
    pub fn view(&mut self, now: u64) -> View {
        self.prune(now);
        match self.open.values().filter(|s| !s.waiting).map(|s| s.worked(now)).max() {
            Some(ms) => View::Working(Stage::at(ms)),
            None if self.open.is_empty() => View::Idle,
            None => View::Paused,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Stage::*, State::*, View::*, *};
    /// Repeats a state every 15 s, as the plugin does.
    fn beat(t: &mut Tracker, id: &str, s: State, from: u64, to: u64) { let mut n = from; while n <= to { t.signal(id, s, n, n); n += 15_000; } }

    #[test] fn stages_come_at_30_60_and_120_seconds() {
        let mut t = Tracker::default();
        assert_eq!(t.view(0), Idle);
        t.signal("a", Started, 0, 0);
        let mut prev = 0;
        for (now, want) in [(0, Calm), (29_999, Calm), (30_000, Restless), (59_999, Restless), (60_000, Megaphone), (119_999, Megaphone), (120_000, Whip)] {
            beat(&mut t, "a", State::Working, prev, now); prev = now;
            assert_eq!(t.view(now), View::Working(want), "at {now}");
        }
        t.signal("a", Finished, 121_000, 121_000);
        assert_eq!(t.view(121_000), Idle);
    }
    #[test] fn every_kind_of_end_stops_it() {
        for end in [Finished, Failed, Interrupted, Ended] {
            let mut t = Tracker::default();
            t.signal("a", Started, 0, 0); t.signal("a", end, 1, 1);
            assert_eq!(t.view(2), Idle);
        }
    }
    #[test] fn says_how_the_last_work_ended_once() {
        for (state, want) in [(Finished, Some(End::Good)), (Failed, Some(End::Bad)), (Interrupted, Some(End::Bad)), (Ended, None)] {
            let mut t = Tracker::default();
            assert_eq!(t.signal("a", Started, 0, 0), None); t.signal("b", Started, 0, 0);
            assert_eq!(t.signal("b", Finished, 1, 1), None); // a is still working
            assert_eq!(t.signal("a", state, 2, 2), want);
            assert_eq!(t.signal("a", state, 3, 3), None);
        }
    }
    #[test] fn a_new_turn_starts_from_zero() {
        let mut t = Tracker::default();
        t.signal("a", Started, 0, 0); beat(&mut t, "a", State::Working, 15_000, 90_000);
        t.signal("a", Finished, 91_000, 91_000); t.signal("a", Started, 92_000, 92_000);
        assert_eq!(t.view(93_000), View::Working(Calm));
    }
    #[test] fn follows_the_longest_running_session() {
        let mut t = Tracker::default();
        t.signal("old", Started, 0, 0); beat(&mut t, "old", State::Working, 15_000, 120_000);
        t.signal("new", Started, 100_000, 100_000);
        assert_eq!(t.view(121_000), View::Working(Whip));
        t.signal("old", Finished, 122_000, 122_000);
        assert_eq!(t.view(131_000), View::Working(Restless));
    }
    #[test] fn a_permission_wait_does_not_count() {
        let mut t = Tracker::default();
        t.signal("a", Started, 0, 0); t.signal("a", Waiting, 20_000, 20_000);
        assert_eq!(t.view(21_000), Paused);
        beat(&mut t, "a", Waiting, 35_000, 320_000);
        assert_eq!(t.view(320_000), Paused);
        t.signal("a", Resumed, 320_000, 320_000);
        assert_eq!(t.view(329_000), View::Working(Calm));     // 29 s of work
        assert_eq!(t.view(331_000), View::Working(Restless)); // 31 s
    }
    #[test] fn a_waiting_session_does_not_hide_a_working_one() {
        let mut t = Tracker::default();
        t.signal("a", Started, 0, 0); t.signal("a", Waiting, 10, 10); t.signal("b", Started, 20, 20);
        assert_eq!(t.view(30), View::Working(Calm));
    }
    #[test] fn a_lost_end_signal_clears_itself() {
        let mut t = Tracker::default();
        t.signal("a", Started, 0, 0);
        assert_ne!(t.view(SILENCE_MS - 1), Idle);
        assert_eq!(t.view(SILENCE_MS), Idle);
    }
    #[test] fn long_real_work_is_not_cut_off() {
        let mut t = Tracker::default();
        t.signal("a", Started, 0, 0); beat(&mut t, "a", State::Working, 15_000, 3 * 3_600_000);
        assert_eq!(t.view(3 * 3_600_000), View::Working(Whip));
    }
    #[test] fn one_or_two_lost_repeats_are_forgiven() {
        let mut t = Tracker::default();
        t.signal("a", Started, 0, 0); t.signal("a", State::Working, 45_000, 45_000);
        assert_eq!(t.view(61_000), View::Working(Megaphone));
    }
    #[test] fn a_late_repeat_does_not_reopen_a_finished_turn() {
        let mut t = Tracker::default();
        t.signal("a", Started, 0, 0); t.signal("a", Finished, 20_000, 20_000); t.signal("a", State::Working, 15_000, 20_100);
        assert_eq!(t.view(20_200), Idle);
    }
    #[test] fn joining_in_the_middle_counts_from_then() {
        let mut t = Tracker::default();
        t.signal("a", State::Working, 500_000, 500_000);
        assert_eq!(t.view(531_000), View::Working(Restless));
    }
    #[test] fn a_flood_of_sessions_is_capped() {
        let mut t = Tracker::default();
        for i in 0..500 { t.signal(&i.to_string(), Started, 0, 0); }
        assert_eq!(t.open.len(), MAX_SESSIONS);
    }
}
