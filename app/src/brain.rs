//! Decides what he does. Time and the outside world are passed in, so it can be tested.
use crate::tracker::{End, Stage, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anim { Idle, Walk, Run, Stopwatch, Megaphone, Whip, Airhorn, Coffee, Celebrate }
use Anim::*;
impl Anim {
    pub const ALL: [Anim; 9] = [Idle, Walk, Run, Stopwatch, Megaphone, Whip, Airhorn, Coffee, Celebrate];
    pub const TOOLS: [Anim; 5] = [Whip, Megaphone, Airhorn, Stopwatch, Coffee];
    pub fn name(self) -> &'static str { ["idle", "walk", "run", "stopwatch", "megaphone", "whip", "airhorn", "coffee", "celebrate"][self as usize] }
    pub fn label(self) -> &'static str { ["Idle", "Walk", "Run", "Stopwatch", "Megaphone", "Whip", "Air horn", "Coffee cannon", "Celebrate"][self as usize] }
    pub fn by_name(n: &str) -> Option<Self> { Self::ALL.into_iter().find(|a| a.name() == n) }
    /// These touch the line and leave a mark. The others stop just short of it.
    pub fn hits(self) -> bool { matches!(self, Whip | Coffee) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Go { Stay, Wander, Line }

#[derive(Clone, Copy)]
pub struct In {
    pub view: View, pub end: Option<End>, pub preview: Option<Anim>,
    pub line: bool,  // there is somewhere to run to
    pub there: bool, // and he has arrived
    pub still: bool, pub held: bool, pub floor: bool,
    pub tool: Option<Anim>, // None: automatic
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan { pub anim: Anim, pub go: Go, pub tool: Anim, pub mood: &'static str }

const REST_MS: u64 = 1800;
const UPSET_MS: u64 = 3000;

pub struct Brain {
    len: [u64; 9], // one round of each animation
    show: Option<(Anim, u64)>,
    after: Option<(End, u64)>,
    burst: Option<u64>, turn: usize, stage: Stage,
    was: View, fresh: bool, // fresh: this turn has only just begun, with no wait for permission yet
    walking: bool, switch: u64, seed: u64,
}

impl Brain {
    pub fn new(len: [u64; 9], seed: u64) -> Self {
        Self { len, show: None, after: None, burst: None, turn: 0, stage: Stage::Calm, was: View::Idle, fresh: false, walking: false, switch: 0, seed: seed | 1 }
    }
    fn random(&mut self, below: u64) -> u64 {
        self.seed ^= self.seed << 13; self.seed ^= self.seed >> 7; self.seed ^= self.seed << 17;
        self.seed % below
    }
    /// At least two rounds, and long enough to be seen.
    fn rounds(&self, a: Anim) -> u64 { let l = self.len[a as usize].max(1); l * 2400u64.div_ceil(l).max(2) }

    fn tool(&self, stage: Stage, pick: Option<Anim>) -> Anim {
        pick.unwrap_or(match (stage, self.turn % 2) { (Stage::Whip, 0) => Whip, (Stage::Whip, _) => Coffee, (_, 0) => Megaphone, _ => Airhorn })
    }

    pub fn step(&mut self, now: u64, i: &In) -> Plan {
        if i.view != self.was { self.fresh = self.was == View::Idle && i.view == View::Working(Stage::Calm); self.was = i.view; }
        if let Some(a) = i.preview { self.show = Some((a, now + self.rounds(a))); }
        if let Some(e) = i.end { self.after = Some((e, now + if e == End::Good { self.rounds(Celebrate) } else { UPSET_MS })); }
        if i.view != View::Idle || self.after.is_some_and(|a| now >= a.1) { self.after = None }
        if self.show.is_some_and(|s| now >= s.1) { self.show = None }

        let stay = |anim, mood| Plan { anim, go: Go::Stay, tool: anim, mood };
        if i.held { self.burst = None; return stay(Idle, "") }
        if let Some((a, _)) = self.show { self.burst = None; return stay(a, if a == Celebrate { "finished" } else { a.name() }) }
        let stage = match i.view {
            View::Paused => { self.burst = None; return stay(Idle, "waiting") }
            View::Idle => match self.after {
                Some((End::Good, _)) => return stay(Celebrate, "finished"),
                Some((End::Bad, _)) => return stay(Idle, "failed"),
                None => return self.wander(now, i),
            },
            View::Working(Stage::Calm) => { let p = self.wander(now, i); return Plan { mood: if self.fresh { "started" } else { "" }, ..p } }
            View::Working(Stage::Restless) => { self.turn = 0; return stay(Stopwatch, "stopwatch") }
            View::Working(s) => s,
        };
        if stage != self.stage { (self.stage, self.turn, self.burst) = (stage, 0, None); } // each stage opens with its main tool
        // Nowhere to run to, or told to stand still: keep time where he is.
        if !i.line || i.still { self.burst = None; return stay(Stopwatch, "stopwatch") }
        if let Some(from) = self.burst {
            let tool = self.tool(stage, i.tool);
            if now >= from + self.rounds(tool) + REST_MS { self.burst = None; self.turn += 1; }
        }
        let tool = self.tool(stage, i.tool);
        if !i.there { self.burst = None; return Plan { anim: Run, go: Go::Line, tool, mood: "" } }
        let from = *self.burst.get_or_insert(now);
        Plan { anim: if now < from + self.rounds(tool) { tool } else { Idle }, go: Go::Line, tool, mood: tool.name() }
    }

    fn wander(&mut self, now: u64, i: &In) -> Plan {
        (self.burst, self.turn, self.stage) = (None, 0, Stage::Calm);
        if i.still { return Plan { anim: Idle, go: Go::Stay, tool: Idle, mood: "" } }
        if !i.floor { return Plan { anim: Run, go: Go::Wander, tool: Idle, mood: "" } }
        if now >= self.switch {
            self.walking = !self.walking;
            self.switch = now + if self.walking { 8000 + self.random(8000) } else { 2500 + self.random(3500) };
        }
        if self.walking { Plan { anim: Walk, go: Go::Wander, tool: Idle, mood: "" } } else { Plan { anim: Idle, go: Go::Stay, tool: Idle, mood: "" } }
    }
}

/// Chooses when to talk. A new situation gets a phrase at once; the same one again only after a long pause.
struct Bag { mood: String, all: Vec<String>, left: Vec<usize>, said: Option<u64> }
pub struct Speech { bags: Vec<Bag>, last: String, group: String, said: Option<u64>, until: u64, text: String, seed: u64 }
const AGAIN_MS: u64 = 60_000;
const GAP_MS: u64 = 6_000;

impl Speech {
    pub fn new(phrases: Vec<(String, Vec<String>)>, seed: u64) -> Self {
        Self { bags: phrases.into_iter().filter(|p| !p.1.is_empty()).map(|(mood, all)| Bag { mood, all, left: vec![], said: None }).collect(), last: String::new(), group: String::new(), said: None, until: 0, text: String::new(), seed: seed | 1 }
    }
    /// The phrase to show now, if any.
    pub fn step(&mut self, now: u64, mood: &str, on: bool) -> Option<&str> {
        // Tools that alternate at one stage count as one situation.
        let group = match mood { "megaphone" | "airhorn" => "loud", "whip" | "coffee" => "hit", m => m };
        if !on { self.until = 0; self.group = group.into(); return None }
        if group != self.group && !group.is_empty() { // running over between tools does not end a situation
            let ends = matches!(group, "finished" | "failed" | "waiting");
            if ends || self.said.is_none_or(|s| now >= s + GAP_MS) { self.group = group.into(); self.say(now, mood); }
        } else if !group.is_empty() && self.said.is_none_or(|s| now >= s + AGAIN_MS) { self.say(now, mood); }
        if now < self.until { Some(&self.text) } else { None }
    }
    /// Work is over and he is just walking about: the next turn starts afresh.
    pub fn calm(&mut self) { self.group.clear(); }
    fn say(&mut self, now: u64, mood: &str) {
        let Some(Bag { all, left, said, .. }) = self.bags.iter_mut().find(|b| b.mood == mood) else { return };
        // Many short turns in a row must not bring the same words each time.
        if said.is_some_and(|s| now < s + AGAIN_MS) { return }
        *said = Some(now);
        // Every phrase once before any comes back, and never the same one twice running.
        if left.is_empty() { *left = (0..all.len()).collect(); }
        self.seed ^= self.seed << 13; self.seed ^= self.seed >> 7; self.seed ^= self.seed << 17;
        let mut n = (self.seed % left.len() as u64) as usize;
        if all[left[n]] == self.last && left.len() > 1 { n = (n + 1) % left.len(); }
        self.text = all[left.swap_remove(n)].clone();
        self.last = self.text.clone();
        self.said = Some(now);
        self.until = now + (1800 + 60 * self.text.chars().count() as u64).min(5000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn brain() -> Brain { Brain::new([600; 9], 7) }
    fn at(s: Stage) -> In { In { view: View::Working(s), end: None, preview: None, line: true, there: true, still: false, held: false, floor: true, tool: None } }
    fn idle() -> In { In { view: View::Idle, ..at(Stage::Calm) } }
    /// Every tool shown at the line within a minute.
    fn tools(b: &mut Brain, i: In) -> Vec<Anim> {
        let mut v = vec![];
        for t in (0..60_000).step_by(50) { let a = b.step(t, &i).anim; if a != Idle && v.last() != Some(&a) { v.push(a) } }
        v
    }
    #[test] fn each_stage_has_its_tools() {
        assert_eq!(brain().step(0, &at(Stage::Restless)), Plan { anim: Stopwatch, go: Go::Stay, tool: Stopwatch, mood: "stopwatch" });
        assert_eq!(tools(&mut brain(), at(Stage::Megaphone))[..4], [Megaphone, Airhorn, Megaphone, Airhorn]);
        assert_eq!(tools(&mut brain(), at(Stage::Whip))[..4], [Whip, Coffee, Whip, Coffee]);
    }
    #[test] fn the_whip_comes_first_at_two_minutes() {
        for left_off in (0..12_000).step_by(700) {
            let mut b = brain();
            for t in (0..left_off).step_by(50) { b.step(t, &at(Stage::Megaphone)); }
            assert_eq!(b.step(left_off, &at(Stage::Whip)).anim, Whip, "after {left_off} ms");
        }
    }
    #[test] fn the_opening_words_come_only_at_a_real_start() {
        let mut b = brain();
        b.step(0, &idle());
        assert_eq!(b.step(1, &at(Stage::Calm)).mood, "started");
        b.step(2, &In { view: View::Paused, ..idle() });
        assert_eq!(b.step(3, &at(Stage::Calm)).mood, "");
    }
    #[test] fn a_picked_tool_is_used_at_both_later_stages() {
        for tool in Anim::TOOLS { for s in [Stage::Megaphone, Stage::Whip] {
            assert_eq!(tools(&mut brain(), In { tool: Some(tool), ..at(s) }), [tool]);
        } }
        assert_eq!(brain().step(0, &In { tool: Some(Whip), ..at(Stage::Restless) }).anim, Stopwatch);
    }
    #[test] fn he_runs_first_and_rests_between_bursts() {
        let mut b = brain();
        let far = In { there: false, ..at(Stage::Whip) };
        assert_eq!(b.step(0, &far), Plan { anim: Run, go: Go::Line, tool: Whip, mood: "" });
        assert_eq!(b.step(100, &at(Stage::Whip)).anim, Whip);
        assert_eq!(b.step(2499, &at(Stage::Whip)).anim, Whip); // four whole rounds of 600 ms
        assert_eq!(b.step(2500, &at(Stage::Whip)).anim, Idle);
        assert_eq!(b.step(4300, &at(Stage::Whip)).anim, Coffee);
    }
    #[test] fn waiting_stands_and_says_so() {
        assert_eq!(brain().step(0, &In { view: View::Paused, ..at(Stage::Whip) }), Plan { anim: Idle, go: Go::Stay, tool: Idle, mood: "waiting" });
    }
    #[test] fn success_is_celebrated_then_he_moves_on() {
        let mut b = brain();
        assert_eq!(b.step(0, &In { end: Some(End::Good), ..idle() }).anim, Celebrate);
        assert_eq!(b.step(2399, &idle()).anim, Celebrate);
        assert_ne!(b.step(2400, &idle()).anim, Celebrate);
    }
    #[test] fn failure_is_a_short_quiet_stop() {
        let mut b = brain();
        for t in [0, 2999] { let p = b.step(t, &In { end: (t == 0).then_some(End::Bad), ..idle() }); assert_eq!((p.anim, p.go, p.mood), (Idle, Go::Stay, "failed")); }
        assert_eq!(b.step(3000, &idle()).mood, "");
    }
    #[test] fn new_work_cuts_the_celebration_short() {
        let mut b = brain();
        b.step(0, &In { end: Some(End::Good), ..idle() });
        b.step(100, &at(Stage::Calm));
        assert_ne!(b.step(200, &idle()).anim, Celebrate);
    }
    #[test] fn wandering_mixes_walking_and_standing() {
        let mut b = brain();
        let (mut walk, mut stand) = (0, 0);
        for t in (0..120_000).step_by(100) { match b.step(t, &idle()).anim { Walk => walk += 1, Idle => stand += 1, a => panic!("{a:?}") } }
        assert!(walk > stand && stand > 100);
    }
    #[test] fn standing_still_never_moves_him() {
        for v in [View::Idle, View::Paused, View::Working(Stage::Calm), View::Working(Stage::Restless), View::Working(Stage::Whip)] {
            assert_eq!(brain().step(0, &In { view: v, still: true, ..idle() }).go, Go::Stay);
        }
    }
    #[test] fn no_window_to_aim_at_means_no_whipping() {
        assert_eq!(brain().step(0, &In { line: false, ..at(Stage::Whip) }).anim, Stopwatch);
    }
    #[test] fn a_preview_plays_whole_rounds_then_stops() {
        let mut b = brain();
        for a in Anim::ALL {
            assert_eq!(b.step(0, &In { preview: Some(a), ..idle() }), Plan { anim: a, go: Go::Stay, tool: a, mood: if a == Celebrate { "finished" } else { a.name() } });
            assert_eq!(b.show.unwrap().1 % 600, 0);
        }
        b.step(2400, &idle()); assert!(b.show.is_none());
    }
    #[test] fn dragging_wins() { assert_eq!(brain().step(0, &In { held: true, ..at(Stage::Whip) }).go, Go::Stay); }

    fn speech() -> Speech { Speech::new(["whip", "coffee", "finished", "stopwatch"].iter().map(|k| (k.to_string(), (0..3).map(|n| format!("{k}{n}")).collect())).collect(), 9) }
    #[test] fn phrases_are_brief_and_not_repeated_constantly() {
        let (mut s, mut seen, mut shown, mut was) = (speech(), vec![], 0, false);
        for t in (0..120_000).step_by(100) {
            let mood = ["whip", "", "coffee", ""][(t / 2000 % 4) as usize];
            let now = s.step(t, mood, true).map(String::from);
            if now.is_some() { shown += 1; if !was { seen.push(now.clone().unwrap()) } }
            was = now.is_some();
        }
        assert!((2..=4).contains(&seen.len()), "{seen:?}");
        assert!(shown < 200, "shown {shown} of 1200");
        assert!(seen.windows(2).all(|w| w[0] != w[1]));
    }
    #[test] fn short_turns_in_a_row_do_not_repeat_the_same_words() {
        let mut s = speech();
        let mut n = 0;
        for turn in 0..6u64 { s.calm(); if s.step(turn * 10_000, "finished", true).is_some() { n += 1 } s.calm(); s.step(turn * 10_000 + 8000, "", true); }
        assert_eq!(n, 1);
    }
    #[test] fn the_end_is_always_announced_and_off_means_off() {
        let mut s = speech();
        assert!(s.step(0, "whip", true).is_some());
        assert!(s.step(100, "finished", true).unwrap().starts_with("finished"));
        assert!(s.step(200, "finished", false).is_none());
        assert!(s.step(300, "unknown", true).is_none());
    }
}
