#![windows_subsystem = "windows"]
mod art;
mod brain;
mod finder;
mod geometry;
mod listener;
mod tracker;

use art::Art;
use brain::{Anim, Brain, Go, In, Speech};
use geometry::{bubble, monitor_at, run_to, stand, walk, zoom, Monitor, Rect};
use std::io::Write;
use std::sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{tray::TrayIconBuilder, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tracker::{End, Stage, Tracker, View};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;

const WALK: f64 = 90.0; // pixels per second at 100 %
const RUN: f64 = 900.0;
const BUBBLE: f64 = 44.0; // room for a bubble above and below him, in art pixels
const ONTO: f64 = 8.0; // how far into the working text the whip or coffee lands, at 100 %
const CRACK_MS: u64 = 220;

struct Shared {
    tracker: Mutex<Tracker>, epoch: Instant, scan: AtomicBool, pretend: Mutex<Option<Stage>>, still: AtomicBool, bubbles: AtomicBool, quit: AtomicBool,
    tool: Mutex<Option<Anim>>, preview: Mutex<Option<Anim>>, end: Mutex<Option<End>>, goal: Mutex<Option<Goal>>, pos: Mutex<(f64, f64)>,
}
#[derive(Clone, Copy)]
struct Goal { rect: Rect, fallback: bool }

impl Shared {
    fn now(&self) -> u64 { self.epoch.elapsed().as_millis() as u64 }
    fn view(&self) -> View {
        if let Some(s) = *self.pretend.lock().unwrap() { return View::Working(s) }
        self.tracker.lock().unwrap().view(self.now())
    }
}

fn arg(name: &str) -> Option<String> {
    let p = format!("--{name}");
    std::env::args().find_map(|a| if a == p { Some(String::new()) } else { a.strip_prefix(&format!("{p}=")).map(String::from) })
}

fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
        let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut x, mut y) = (96, 96);
        if GetMonitorInfoW(m, &mut i).as_bool() {
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let r = |r: RECT| Rect { l: r.left as f64, t: r.top as f64, r: r.right as f64, b: r.bottom as f64 };
            (*(p.0 as *mut Vec<Monitor>)).push(Monitor { full: r(i.rcMonitor), work: r(i.rcWork), scale: x as f64 / 96.0 });
        }
        true.into()
    }
    let mut v = Vec::new();
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize)); }
    v
}

/// Click-through on: every click falls to whatever is underneath. Off: he catches the mouse.
fn set_click_through(h: HWND, on: bool) {
    unsafe {
        let bits = (WS_EX_TRANSPARENT | WS_EX_LAYERED).0 as isize;
        let s = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, if on { s | bits } else { s & !bits });
    }
}

fn scan_loop(s: Arc<Shared>, verbose: bool) {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let mut finder = None;
    let mut misses = 0;
    while !s.quit.load(Relaxed) {
        // The line is needed from the 1 minute stage. Looking starts at 30 s, so the first run is prompt.
        let wanted = |s: &Shared| matches!(s.view(), View::Working(g) if g >= Stage::Restless) && !s.still.load(Relaxed);
        let (scan, active) = (s.scan.load(Relaxed), wanted(&s));
        if !scan || !active { finder = None } // let go of UI Automation completely
        let mut goal = None;
        if active {
            let t = Instant::now();
            let wins = finder::claude_windows();
            let mut lines = Vec::new();
            if scan {
                if finder.is_none() { finder = finder::Finder::new().ok(); }
                if let Some(f) = &finder { for (h, _) in &wins { lines.extend(f.lines(*h).unwrap_or_default()); } }
            }
            let (x, y) = *s.pos.lock().unwrap();
            let d = |r: &Rect| (r.r - x).powi(2) + (r.t - y).powi(2);
            goal = lines.iter().copied().min_by(|a, b| d(a).total_cmp(&d(b))).map(|rect| Goal { rect, fallback: false });
            misses = if goal.is_some() { 0 } else { misses + 1 };
            // One miss is often just the row being replaced: keep the last place. Then use the lower part of the window.
            if misses == 1 { goal = *s.goal.lock().unwrap() }
            if goal.is_none() { goal = wins.first().map(|(_, rect)| Goal { rect: *rect, fallback: true }); }
            if verbose { say(&format!("scan windows={} lines={} ms={}", wins.len(), lines.len(), t.elapsed().as_millis())); }
        }
        *s.goal.lock().unwrap() = goal;
        for _ in 0..10 { // 2.5 s, but react to a menu change sooner
            if s.quit.load(Relaxed) || s.scan.load(Relaxed) != scan || wanted(&s) != active { break }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn wall() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }
fn say(m: &str) { let _ = writeln!(std::io::stdout(), "{m}"); let _ = std::io::stdout().flush(); }

fn move_loop(win: WebviewWindow, hwnd: isize, s: Arc<Shared>, art: Art, phrases: Vec<(String, Vec<String>)>, verbose: bool) {
    let h = HWND(hwnd as _);
    let mut mons = monitors();
    let Some(first) = mons.first().copied() else { return };
    let (mut x, mut y, mut dir) = (first.work.l + 200.0 * first.scale, first.work.b, 1.0);
    let (mut brain, mut speech) = (Brain::new(art.lengths(), wall()), Speech::new(phrases, wall() ^ 0x9e37_79b9));
    let (mut anim, mut anim_from, mut frame) = (Anim::Idle, 0u64, 0usize);
    let (mut through, mut was_down, mut grab, mut there) = (true, false, None::<(f64, f64)>, false);
    let (mut last, mut mons_at, mut said, mut placed) = (Instant::now(), Instant::now(), Instant::now(), (0, 0, 0, 0));
    let (mut drawn, mut crack_until, mut was_view, mut last_plan) = (String::new(), 0u64, View::Idle, None);
    while !s.quit.load(Relaxed) {
        let dt = last.elapsed().as_secs_f64().min(0.1);
        last = Instant::now();
        let now = s.now();
        if mons_at.elapsed().as_secs() >= 2 { let m = monitors(); if !m.is_empty() { mons = m } mons_at = Instant::now(); }
        let mon = monitor_at(&mons, x, y - 1.0).unwrap_or(first);
        let (scale, k) = (mon.scale, zoom(mon.scale));
        let (half, tall) = (art.half * k, art.tall * k);

        // Mouse: only his visible pixels catch it.
        let mut p = POINT::default();
        let have_cursor = unsafe { GetCursorPos(&mut p).is_ok() };
        let (cx, cy) = (p.x as f64, p.y as f64);
        let over = have_cursor && art.hit(anim, frame, dir, (cx + 0.5 - x) / k, (cy + 0.5 - y) / k);
        let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0;
        if down && !was_down && over && !through { grab = Some((cx - x, cy - y)); }
        if !down { grab = None }
        was_down = down;
        // Never start catching the mouse while a button is already held (a drag in another app).
        let want = !(over && (!down || !through)) && grab.is_none();
        if want != through { set_click_through(h, want); through = want; }

        let view = s.view();
        if view != was_view {
            if verbose { say(&format!("view wall={} {view:?}", wall())); }
            if view == View::Working(Stage::Calm) { speech.calm(); }
            was_view = view;
        }
        let goal = if matches!(view, View::Working(g) if g >= Stage::Megaphone) { *s.goal.lock().unwrap() } else { None };
        let preview = s.preview.lock().unwrap().take();
        let plan = brain.step(now, &In {
            view, end: s.end.lock().unwrap().take(), preview, line: goal.is_some(), there, still: s.still.load(Relaxed), held: grab.is_some(),
            floor: (y - mon.work.b).abs() < 1.0, tool: *s.tool.lock().unwrap(),
        });
        if verbose && last_plan != Some(plan) { say(&format!("plan wall={} {plan:?}", wall())); }
        last_plan = Some(plan);
        if preview.is_some() { dir = if x < (mon.work.l + mon.work.r) / 2.0 { 1.0 } else { -1.0 }; } // towards the roomy side

        there = false;
        if let Some((gx, gy)) = grab { (x, y) = (cx - gx, cy - gy); }
        else { match (plan.go, goal) {
            (Go::Line, Some(g)) => {
                let line = if g.fallback { let (mx, my) = ((g.rect.l + g.rect.r) / 2.0, g.rect.b - 140.0 * scale); Rect { l: mx, r: mx, t: my, b: my } } else { g.rect };
                let tm = monitor_at(&mons, line.r, line.t).unwrap_or(mon);
                let tip = art.strip(plan.tool).tip;
                let onto = if plan.tool.hits() { (ONTO * tm.scale).min((line.r - line.l) / 2.0) } else { -6.0 * tm.scale };
                let tk = zoom(tm.scale);
                let (tx, ty, face) = stand(&line, tip.reach * tk, tip.up * tk, onto, art.half * tk, art.tall * tk, &tm);
                // A small shift, such as a scrolling chat, is followed without breaking off.
                let near = (tx - x).hypot(ty - y) < 40.0 * scale && plan.anim != Anim::Run;
                let ox = x;
                (x, y, there) = run_to(x, y, tx, ty, RUN * scale * dt);
                there |= near;
                dir = if there || (tx - ox).abs() < 1.0 { face } else { (tx - ox).signum() };
            }
            (Go::Wander, _) => (x, y, dir) = walk(x, y, dir, half, WALK * scale * dt, &mons),
            _ => {}
        } }

        if plan.anim != anim || preview.is_some() { anim = plan.anim; anim_from = now; }
        let (f, next) = art.frame(anim, now - anim_from);
        let strip = art.strip(anim);
        if anim.hits() && f == strip.tip.frame && (f != frame || strip.ms.len() == 1) {
            crack_until = now + CRACK_MS;
            if verbose { say(&format!("crack at {:.0},{:.0} line={:?}", x + dir * strip.tip.reach * k, y - strip.tip.up * k, goal.map(|g| g.rect))); }
        }
        frame = f;
        if !anim.hits() { crack_until = 0 }

        // The window is centred on his body, with room for a bubble above and below.
        let (hw, up, tall_w) = (art.half_window() * k, (BUBBLE + art.feet) * k, (2.0 * BUBBLE + art.h as f64) * k);
        let at = ((x - hw).round() as i32, (y - up).round() as i32, (2.0 * hw) as i32, tall_w as i32);
        let text = speech.step(now, plan.mood, s.bubbles.load(Relaxed)).map(String::from);
        let bub = text.and_then(|t| {
            let (l, r) = ((x - hw).max(mon.full.l), (x + hw).min(mon.full.r));
            let (top, foot) = (y - (art.feet - strip.top.min(art.feet - art.tall)) * k, y + (art.h as f64 - art.feet) * k);
            let above = Rect { l, r, t: top - BUBBLE * k, b: top };
            let below = Rect { l, r, t: foot, b: foot + BUBBLE * k };
            let line = goal.filter(|g| !g.fallback).map(|g| g.rect);
            let above_him = bubble(above, below, line.as_ref(), &mon)?;
            Some(serde_json::json!({ "text": t, "l": l - (x - hw), "r": r - (x - hw), "x": hw, "y": if above_him { top } else { foot } - (y - up), "up": above_him, "u": scale }))
        });
        let crack = (now < crack_until).then(|| [hw + dir * strip.tip.reach * k, up - strip.tip.up * k]);
        // Sent only when the picture changes, so standing still costs almost nothing.
        let msg = serde_json::json!({ "row": strip.row, "f": frame, "w": art.w, "h": art.h, "cx": art.cx, "feet": art.feet, "x": hw, "y": up, "k": k, "dir": dir, "crack": crack, "b": bub }).to_string();
        if msg != drawn { let _ = win.eval(format!("window.draw&&draw({msg})")); drawn = msg; }
        if at != placed {
            unsafe { let _ = SetWindowPos(h, None, at.0, at.1, at.2, at.3, SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS); }
            placed = at;
            *s.pos.lock().unwrap() = (x, y);
        }
        if verbose && said.elapsed().as_millis() >= 500 {
            let front = unsafe { GetForegroundWindow() } == h;
            say(&format!("t={:.1} anim={} feet={x:.0},{y:.0} dir={dir} window={at:?} scale={scale} focused={front} there={there}", now as f64 / 1000.0, anim.name()));
            said = Instant::now();
        }
        let close = have_cursor && (cx - x).abs() < hw * 1.5 && (cy - (y - tall / 2.0)).abs() < tall * 1.5;
        let ms = if grab.is_some() || (plan.go == Go::Line && !there) { 8 } else if close { 12 } else if plan.go == Go::Wander { 30 } else { next.clamp(5, 60) };
        std::thread::sleep(Duration::from_millis(ms));
    }
}

fn main() {
    unsafe {
        // The same name as the walking square: only one of the two can run, as they share the signal file.
        let m = CreateMutexW(None, true, w!("Local\\ai-punisher-walking-square"));
        if m.is_err() || GetLastError() == ERROR_ALREADY_EXISTS { return }
    }
    let verbose = arg("verbose").is_some();
    let art = tauri::image::Image::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/deadline-sheet.png"))).map_err(|e| e.to_string()).and_then(|i| {
        let alpha: Vec<u8> = i.rgba().iter().skip(3).step_by(4).copied().collect();
        Art::new(include_str!(concat!(env!("OUT_DIR"), "/deadline-sheet.json")), &alpha, i.width() as usize)
    }).expect("the art does not fit");
    let phrases = art::phrases(include_str!(concat!(env!("OUT_DIR"), "/phrases.json"))).unwrap_or_default();
    let pretend = arg("pretend").map(|v| match v.as_str() { "calm" => Stage::Calm, "restless" => Stage::Restless, "megaphone" => Stage::Megaphone, _ => Stage::Whip });
    let s = Arc::new(Shared {
        tracker: Mutex::default(), epoch: Instant::now(), scan: AtomicBool::new(arg("no-scan").is_none()), pretend: Mutex::new(pretend),
        still: AtomicBool::new(arg("still").is_some()), bubbles: AtomicBool::new(arg("no-bubbles").is_none()), quit: AtomicBool::new(false),
        tool: Mutex::new(arg("tool").and_then(|t| Anim::by_name(&t))), preview: Mutex::new(arg("preview").and_then(|t| Anim::by_name(&t))),
        end: Mutex::new(None), goal: Mutex::new(None), pos: Mutex::new((0.0, 0.0)),
    });

    let ls = s.clone();
    let file = listener::start(move |sig| {
        if verbose { say(&format!("signal {:?} wall={} late_ms={}", sig.state, wall(), wall().saturating_sub(sig.at))); }
        let end = ls.tracker.lock().unwrap().signal(&sig.session, sig.state, sig.at, ls.now());
        if end.is_some() { *ls.end.lock().unwrap() = end }
    }, move |code| if verbose { say(&format!("refused {code}")) });
    let tip = if file.is_ok() { "Dr. Deadline" } else { "Dr. Deadline: cannot hear Claude Code" };
    if let (true, Err(e)) = (verbose, &file) { say(&format!("listener failed: {e}")); }

    let app = tauri::Builder::default().setup({
        let s = s.clone();
        move |app| {
            let data = std::env::current_exe()?.with_file_name("webview-data");
            let win = WebviewWindowBuilder::new(app, "pet", WebviewUrl::App("index.html".into()))
                .title("Dr. Deadline").inner_size(100.0, 100.0).decorations(false).transparent(true).shadow(false)
                .always_on_top(true).skip_taskbar(true).resizable(false).focused(false).focusable(false).visible(false)
                .data_directory(data).build()?;
            let h = HWND(win.hwnd()?.0 as _);
            unsafe {
                let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0 as isize;
                SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_APPWINDOW.0 as isize));
                // The page needs no input; disabling it means a click can never move keyboard focus into it.
                let mut c = GetWindow(h, GW_CHILD).ok();
                while let Some(k) = c { let _ = EnableWindow(k, false); c = GetWindow(k, GW_HWNDNEXT).ok(); }
                set_click_through(h, true);
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }

            let picked = *s.tool.lock().unwrap();
            let mut tools = vec![CheckMenuItem::with_id(app, "tool:", "Automatic", true, picked.is_none(), None::<&str>)?];
            for a in Anim::TOOLS { tools.push(CheckMenuItem::with_id(app, format!("tool:{}", a.name()), a.label(), true, picked == Some(a), None::<&str>)?); }
            let refs: Vec<&dyn IsMenuItem<_>> = tools.iter().map(|t| t as _).collect();
            let tool_menu = Submenu::with_items(app, "Tool", true, &refs)?;
            let mut shows = vec![];
            for a in Anim::ALL { shows.push(MenuItem::with_id(app, format!("show:{}", a.name()), a.label(), true, None::<&str>)?); }
            let refs: Vec<&dyn IsMenuItem<_>> = shows.iter().map(|t| t as _).collect();
            let show_menu = Submenu::with_items(app, "Preview", true, &refs)?;
            let bubbles = CheckMenuItem::with_id(app, "bubbles", "Speech bubbles", true, s.bubbles.load(Relaxed), None::<&str>)?;
            let still = CheckMenuItem::with_id(app, "still", "Stand still", true, s.still.load(Relaxed), None::<&str>)?;
            let scan = CheckMenuItem::with_id(app, "scan", "Look for Claude's working line", true, s.scan.load(Relaxed), None::<&str>)?;
            let pretend = CheckMenuItem::with_id(app, "pretend", "Pretend Claude is working", true, s.pretend.lock().unwrap().is_some(), None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let (line1, line2) = (PredefinedMenuItem::separator(app)?, PredefinedMenuItem::separator(app)?);
            let menu = Menu::with_items(app, &[&tool_menu, &show_menu, &bubbles, &still, &line1, &scan, &pretend, &line2, &quit])?;
            let sm = s.clone();
            TrayIconBuilder::new().icon(app.default_window_icon().unwrap().clone()).tooltip(tip).menu(&menu)
                .on_menu_event(move |app, e| match e.id().as_ref() {
                    "bubbles" => { sm.bubbles.fetch_xor(true, Relaxed); }
                    "still" => { sm.still.fetch_xor(true, Relaxed); }
                    "scan" => { sm.scan.fetch_xor(true, Relaxed); }
                    "pretend" => { let mut p = sm.pretend.lock().unwrap(); *p = if p.is_some() { None } else { Some(Stage::Whip) }; }
                    "quit" => app.exit(0),
                    id => if let Some(t) = id.strip_prefix("tool:") {
                        *sm.tool.lock().unwrap() = Anim::by_name(t);
                        for i in &tools { let _ = i.set_checked(i.id().as_ref() == id); } // exactly one stays ticked
                    } else if let Some(a) = id.strip_prefix("show:") { *sm.preview.lock().unwrap() = Anim::by_name(a); }
                }).build(app)?;

            let hwnd = h.0 as isize;
            let (a, b) = (s.clone(), s.clone());
            std::thread::spawn(move || move_loop(win, hwnd, a, art, phrases, verbose));
            std::thread::spawn(move || scan_loop(b, verbose));
            // Only for tests: he normally stays until Quit.
            if let Some(life) = arg("exit-after").and_then(|v| v.parse().ok()) {
                let handle = app.handle().clone();
                std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(life)); handle.exit(0); });
            }
            Ok(())
        }
    }).build(tauri::generate_context!()).expect("could not start");
    app.run(move |_, e| if let tauri::RunEvent::Exit = e {
        s.quit.store(true, Relaxed);
        if let Ok(f) = &file { let _ = std::fs::remove_file(f); }
    });
}
