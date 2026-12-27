//! The sprite sheet: frame layout, timings, and which pixels are really him.
use crate::brain::Anim;
use serde_json::Value;

pub struct Strip { pub row: usize, pub ms: Vec<u64>, pub top: f64, pub tip: Tip }
/// The farthest pixel in front of him: how far forward, how high above the feet, and in which frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip { pub reach: f64, pub up: f64, pub frame: usize }

pub struct Art {
    pub w: usize, pub h: usize,
    pub cx: f64, pub feet: f64, // body centre and feet line inside a frame
    pub half: f64, pub tall: f64, // his size when just standing or walking
    pub strips: Vec<Strip>, // in the order of Anim::ALL
    solid: Vec<bool>, sheet_w: usize,
}

fn num(v: &Value, names: &[&str]) -> Option<f64> { names.iter().find_map(|n| v.get(n)?.as_f64()) }

impl Art {
    /// `alpha` is one byte per pixel of the sheet.
    pub fn new(json: &str, alpha: &[u8], sheet_w: usize) -> Result<Self, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let need = |n: &[&str]| num(&v, n).ok_or(format!("{} is missing", n[0]));
        let (w, h) = (need(&["frameWidth"])? as usize, need(&["frameHeight"])? as usize);
        let (cx, feet) = (need(&["bodyCenterX"])?.floor(), need(&["feetY"])?.floor());
        let solid: Vec<bool> = alpha.iter().map(|a| *a >= 64).collect();
        let anims = v.get("animations").ok_or("animations is missing")?;
        let mut art = Self { w, h, cx, feet, half: 0.0, tall: 0.0, strips: vec![], solid, sheet_w };
        for a in Anim::ALL {
            let s = anims.get(a.name()).ok_or(format!("{} is missing", a.name()))?;
            let row = num(s, &["row"]).ok_or("row is missing")? as usize;
            let frames = num(s, &["frames"]).ok_or("frames is missing")? as usize;
            let ms = vec![num(s, &["frameMs"]).ok_or("frameMs is missing")? as u64; frames];
            if ms.is_empty() || ms.contains(&0) || frames * w > sheet_w || (row + 1) * h * sheet_w > art.solid.len() { return Err(format!("{} does not fit the sheet", a.name())) }
            art.strips.push(Strip { row, ms, top: 0.0, tip: Tip { reach: 0.0, up: 0.0, frame: 0 } });
            let (top, tip, half) = art.measure(art.strips.len() - 1);
            let s = art.strips.last_mut().unwrap();
            (s.top, s.tip) = (top, tip);
            if matches!(a, Anim::Idle | Anim::Walk) { art.half = art.half.max(half); art.tall = art.tall.max(feet - top); }
        }
        Ok(art)
    }
    fn pixel(&self, strip: usize, frame: usize, x: i64, y: i64) -> bool {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 { return false }
        self.solid[(self.strips[strip].row * self.h + y as usize) * self.sheet_w + frame * self.w + x as usize]
    }
    fn measure(&self, strip: usize) -> (f64, Tip, f64) {
        let (mut top, mut half) = (self.feet, 1.0f64);
        let mut tip = Tip { reach: 0.0, up: 0.0, frame: 0 };
        for f in 0..self.strips[strip].ms.len() {
            for x in 0..self.w as i64 {
                let ys: Vec<i64> = (0..self.h as i64).filter(|y| self.pixel(strip, f, x, *y)).collect();
                let (Some(first), Some(last)) = (ys.first(), ys.last()) else { continue };
                top = top.min(*first as f64);
                half = half.max(self.cx - x as f64).max(x as f64 + 1.0 - self.cx);
                let reach = x as f64 + 0.5 - self.cx;
                if reach > tip.reach { tip = Tip { reach, up: self.feet - (first + last + 1) as f64 / 2.0, frame: f }; }
            }
        }
        (top, tip, half)
    }
    pub fn strip(&self, a: Anim) -> &Strip { &self.strips[a as usize] }
    pub fn lengths(&self) -> [u64; 9] { std::array::from_fn(|i| self.strips[i].ms.iter().sum()) }
    /// The frame to show after `ms`, and how long until the next one.
    pub fn frame(&self, a: Anim, ms: u64) -> (usize, u64) {
        let t = &self.strip(a).ms;
        let mut left = ms % t.iter().sum::<u64>();
        for (i, d) in t.iter().enumerate() { if left < *d { return (i, d - left) } left -= d; }
        (0, 1)
    }
    /// Is this point, in art pixels from his feet, a visible pixel? `dir` is -1 when he faces left.
    pub fn hit(&self, a: Anim, frame: usize, dir: f64, dx: f64, dy: f64) -> bool {
        self.pixel(a as usize, frame, (self.cx + dx * dir).floor() as i64, (self.feet + dy).floor() as i64)
    }
    /// Half the window's width: room for the longest reach either way, plus the crack mark.
    pub fn half_window(&self) -> f64 { self.cx.max(self.w as f64 - self.cx) + 8.0 }
}

/// Groups of phrases by situation.
pub fn phrases(json: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(v.as_object().ok_or("phrases is not an object")?.iter()
        .filter_map(|(k, v)| Some((k.clone(), v.as_array()?.iter().filter_map(|p| p.as_str().map(String::from)).collect()))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/deadline-sheet.json"));
    fn art() -> Art {
        let i = tauri::image::Image::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/deadline-sheet.png"))).unwrap();
        Art::new(JSON, &i.rgba().iter().skip(3).step_by(4).copied().collect::<Vec<_>>(), i.width() as usize).unwrap()
    }
    #[test] fn the_built_in_sheet_fits_the_agreed_layout() {
        let a = art();
        assert_eq!((a.w, a.h, a.strips.len()), (104, 80, 9));
        assert!(a.half > 4.0 && a.half <= 52.0 && a.tall > 30.0 && a.tall <= 80.0, "half {} tall {}", a.half, a.tall);
        for x in Anim::ALL { let s = a.strip(x); println!("{:10} frames={} ms={:?} tip={:?}", x.name(), s.ms.len(), s.ms, s.tip); }
        for x in [Anim::Whip, Anim::Coffee] { assert!(a.strip(x).tip.reach > a.half); }
    }
    #[test] fn frames_follow_their_timings() {
        let a = art();
        let ms = a.strip(Anim::Whip).ms.clone();
        assert_eq!(a.frame(Anim::Whip, 0), (0, ms[0]));
        assert_eq!(a.frame(Anim::Whip, ms[0]).0, 1 % ms.len());
        assert_eq!(a.frame(Anim::Whip, ms.iter().sum()).0, 0);
    }
    #[test] fn only_visible_pixels_catch_the_mouse_and_mirroring_moves_them() {
        let a = art();
        let t = a.strip(Anim::Whip).tip;
        assert!(!a.hit(Anim::Idle, 0, 1.0, 0.0, -79.9 + (80.0 - a.feet)));
        assert!(!a.hit(Anim::Idle, 0, 1.0, 500.0, -10.0));
        let ys = |dir: f64, x: f64| (0..80).filter(|y| a.hit(Anim::Whip, t.frame, dir, x, *y as f64 + 0.5 - a.feet)).count();
        assert!(ys(1.0, t.reach) > 0);
        assert_eq!(ys(1.0, t.reach), ys(-1.0, -t.reach));
        assert_eq!(ys(-1.0, t.reach), (0..80).filter(|y| a.hit(Anim::Whip, t.frame, 1.0, -t.reach, *y as f64 + 0.5 - a.feet)).count());
    }
    #[test] fn a_bad_sheet_is_refused_not_a_crash() {
        assert!(Art::new("{}", &[], 0).is_err());
        assert!(Art::new(JSON, &[255; 10], 10).is_err());
    }
    #[test] fn every_situation_has_phrases() {
        let p = phrases(include_str!(concat!(env!("OUT_DIR"), "/phrases.json"))).unwrap();
        for k in ["stopwatch", "megaphone", "airhorn", "whip", "coffee", "started", "finished", "waiting", "failed"] {
            assert!(p.iter().any(|(n, v)| n == k && !v.is_empty()), "no phrases for {k}");
        }
    }
}
