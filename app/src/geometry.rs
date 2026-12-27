//! Movement in physical pixels. Monitors may sit at negative coordinates.
//! He is placed by his feet: x is the centre of his body, y is the line he stands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub l: f64, pub t: f64, pub r: f64, pub b: f64 }

impl Rect {
    fn dist2(&self, x: f64, y: f64) -> f64 {
        let dx = (self.l - x).max(x - self.r).max(0.0);
        let dy = (self.t - y).max(y - self.b).max(0.0);
        dx * dx + dy * dy
    }
    pub fn overlaps(&self, o: &Rect) -> bool { self.l < o.r && o.l < self.r && self.t < o.b && o.t < self.b }
}

#[derive(Clone, Copy, Debug)]
pub struct Monitor { pub full: Rect, pub work: Rect, pub scale: f64 }

/// The monitor holding the point, or the nearest one.
pub fn monitor_at(mons: &[Monitor], x: f64, y: f64) -> Option<Monitor> {
    mons.iter().copied().min_by(|a, b| a.full.dist2(x, y).total_cmp(&b.full.dist2(x, y)))
}

/// Screen pixels per art pixel: twice the size at 100 %, and always a whole number so the art stays sharp.
pub fn zoom(scale: f64) -> f64 { (2.0 * scale).round().max(1.0) }

fn has_neighbour(mons: &[Monitor], m: &Monitor, dir: f64) -> bool {
    mons.iter().any(|o| {
        let touches = if dir > 0.0 { (o.full.l - m.full.r).abs() < 2.0 } else { (o.full.r - m.full.l).abs() < 2.0 };
        touches && o.full.t < m.full.b && o.full.b > m.full.t
    })
}

/// One walking step along the floor (top of the taskbar). Crosses to a touching monitor, else turns round.
pub fn walk(x: f64, y: f64, dir: f64, half: f64, dist: f64, mons: &[Monitor]) -> (f64, f64, f64) {
    let Some(m) = monitor_at(mons, x, y - 1.0) else { return (x, y, dir) };
    let (mut nx, mut nd) = (x + dir * dist, dir);
    if dir > 0.0 && nx + half > m.work.r && !has_neighbour(mons, &m, dir) { nx = m.work.r - half; nd = -1.0; }
    if dir < 0.0 && nx - half < m.work.l && !has_neighbour(mons, &m, dir) { nx = m.work.l + half; nd = 1.0; }
    let ny = y + (m.work.b - y).clamp(-dist * 6.0, dist * 6.0);
    (nx, ny, nd)
}

/// One running step to a target; true once there.
pub fn run_to(x: f64, y: f64, tx: f64, ty: f64, dist: f64) -> (f64, f64, bool) {
    let d = ((tx - x).powi(2) + (ty - y).powi(2)).sqrt();
    if d <= dist { (tx, ty, true) } else { (x + (tx - x) / d * dist, y + (ty - y) / d * dist, false) }
}

/// Where to stand, and which way to face, so a tool reaching `reach` forward and `up` above the feet ends `onto`
/// pixels inside the line (negative: that far short of it). Prefers the right side, where the line has no text.
pub fn stand(line: &Rect, reach: f64, up: f64, onto: f64, half: f64, tall: f64, m: &Monitor) -> (f64, f64, f64) {
    let (right, left) = (line.r - onto + reach, line.l + onto - reach);
    let (x, dir) = if right + half <= m.work.r { (right, -1.0) }
        else if left - half >= m.work.l { (left, 1.0) }
        else { (m.work.r - half, -1.0) };
    let y = ((line.t + line.b) / 2.0 + up).max(m.work.t + tall).min(m.work.b);
    (x.min(m.work.r - half).max(m.work.l + half), y, dir)
}

/// Picks the place for a bubble: above him, else below, else nowhere. Never on the line, never off the screen.
pub fn bubble(above: Rect, below: Rect, line: Option<&Rect>, m: &Monitor) -> Option<bool> {
    let ok = |r: &Rect| r.t >= m.full.t && r.b <= m.full.b && !line.is_some_and(|l| l.overlaps(r));
    if ok(&above) { Some(true) } else if ok(&below) { Some(false) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mon(l: f64, t: f64, r: f64, b: f64) -> Monitor {
        Monitor { full: Rect { l, t, r, b }, work: Rect { l, t, r, b: b - 40.0 }, scale: 1.0 }
    }
    fn go(mut x: f64, mut y: f64, mut d: f64, n: usize, m: &[Monitor]) -> (f64, f64, f64) {
        for _ in 0..n { (x, y, d) = walk(x, y, d, 48.0, 4.0, m); }
        (x, y, d)
    }
    #[test] fn turns_at_the_edges_of_one_monitor() {
        let m = [mon(0.0, 0.0, 1000.0, 800.0)];
        let (mut x, mut y, mut d, mut turns) = (48.0, 760.0, 1.0, 0);
        for _ in 0..2000 { let o = d; (x, y, d) = walk(x, y, d, 48.0, 4.0, &m); if o != d { turns += 1 } assert!(x >= 48.0 && x <= 952.0); assert_eq!(y, 760.0); }
        assert!(turns >= 6);
    }
    #[test] fn crosses_to_a_monitor_at_negative_x_and_finds_its_floor() {
        let m = [mon(0.0, 0.0, 1000.0, 800.0), mon(-1920.0, -200.0, 0.0, 880.0)];
        let (x, y, d) = go(58.0, 760.0, -1.0, 100, &m);
        assert!(x < -300.0); assert_eq!(y, 840.0); assert_eq!(d, -1.0);
        assert_eq!(go(58.0, 760.0, -1.0, 490, &m).2, 1.0); // turned at the far left
    }
    #[test] fn does_not_cross_to_a_monitor_that_only_sits_above() {
        let m = [mon(0.0, 0.0, 1000.0, 800.0), mon(1000.0, -1080.0, 2000.0, 0.0)];
        assert_eq!(go(948.0, 760.0, 1.0, 5, &m).2, -1.0);
    }
    #[test] fn drops_to_the_floor_and_recovers_from_off_screen() {
        let m = [mon(0.0, 0.0, 1000.0, 800.0)];
        assert_eq!(go(300.0, -500.0, 1.0, 100, &m).1, 760.0);
        assert!(go(5000.0, 100.0, 1.0, 3, &m).0 <= 952.0);
    }
    #[test] fn runs_to_a_target_without_overshoot() {
        let (mut x, mut y, mut done, mut n) = (0.0, 0.0, false, 0);
        while !done { (x, y, done) = run_to(x, y, -300.0, 400.0, 30.0); n += 1; assert!(n < 50); }
        assert_eq!((x, y), (-300.0, 400.0));
    }
    #[test] fn zoom_is_whole_at_every_windows_scaling() {
        for (s, z) in [(1.0, 2.0), (1.25, 3.0), (1.5, 3.0), (1.75, 4.0), (2.0, 4.0), (2.25, 5.0), (3.0, 6.0)] { assert_eq!(zoom(s), z); }
    }
    #[test] fn the_tip_lands_on_the_line_from_either_side() {
        let m = mon(0.0, 0.0, 1000.0, 800.0);
        let line = Rect { l: 300.0, t: 400.0, r: 380.0, b: 420.0 };
        let (x, y, d) = stand(&line, 100.0, 60.0, 6.0, 40.0, 120.0, &m);
        assert_eq!((x + d * 100.0, y - 60.0, d), (374.0, 410.0, -1.0));
        let line = Rect { l: 880.0, t: 400.0, r: 960.0, b: 420.0 };
        let (x, y, d) = stand(&line, 100.0, 60.0, 6.0, 40.0, 120.0, &m);
        assert_eq!((x + d * 100.0, y - 60.0, d), (886.0, 410.0, 1.0));
    }
    #[test] fn he_stays_on_screen_when_the_line_is_in_a_corner() {
        for (l, t) in [(0.0, 0.0), (990.0, 0.0), (0.0, 790.0), (990.0, 790.0), (-50.0, 400.0)] {
            for m in [mon(0.0, 0.0, 1000.0, 800.0), mon(0.0, 0.0, 150.0, 800.0)] {
                let (x, y, _) = stand(&Rect { l, t, r: l + 80.0, b: t + 20.0 }, 100.0, 60.0, 6.0, 40.0, 120.0, &m);
                assert!(x - 40.0 >= m.work.l && x + 40.0 <= m.work.r && y - 120.0 >= m.work.t && y <= m.work.b, "{l},{t} -> {x},{y}");
            }
        }
    }
    #[test] fn a_bubble_avoids_the_line_and_the_screen_edge() {
        let m = mon(0.0, 0.0, 1000.0, 800.0);
        let r = |t: f64| Rect { l: 100.0, t, r: 300.0, b: t + 70.0 };
        let line = Rect { l: 150.0, t: 220.0, r: 230.0, b: 240.0 };
        assert_eq!(bubble(r(200.0), r(400.0), None, &m), Some(true));
        assert_eq!(bubble(r(200.0), r(400.0), Some(&line), &m), Some(false));
        assert_eq!(bubble(r(-10.0), r(400.0), None, &m), Some(false));
        assert_eq!(bubble(r(200.0), r(760.0), Some(&line), &m), None);
    }
}
