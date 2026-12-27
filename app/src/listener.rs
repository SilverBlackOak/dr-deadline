//! Receives signals from the Claude Code plugin on 127.0.0.1. Windows picks a free port on every run, so a busy
//! port cannot happen. The port and a fresh secret go into a file only this Windows user can read.
//! Request bodies are never printed or stored.
use crate::tracker::State;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{atomic::{AtomicUsize, Ordering::SeqCst}, Arc};
use std::time::{Duration, Instant};
use windows::core::{Error, Result as WinResult, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, GENERIC_WRITE, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows::Win32::Security::{GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::{CreateDirectoryW, CreateFileW, WriteFile, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const MAX_HEAD: usize = 4096;
const MAX_BODY: usize = 512;
const MAX_CONNECTIONS: usize = 16;

#[derive(Debug, PartialEq)]
pub struct Signal { pub state: State, pub session: String, pub at: u64 }

fn same(a: &[u8], b: &[u8]) -> bool { a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0 }

/// Checks the request line and headers. Gives the body length, or the status to refuse with.
fn check_head(head: &str, port: u16, secret: &str) -> Result<usize, u16> {
    let mut lines = head.split("\r\n");
    let (mut host, mut key, mut len) = (None, None, None);
    let first = lines.next().unwrap_or("");
    for l in lines.filter(|l| !l.is_empty()) {
        let (k, v) = l.split_once(':').ok_or(400u16)?;
        let v = v.trim();
        match k.to_ascii_lowercase().as_str() {
            "origin" | "sec-fetch-site" => return Err(403), // only web pages send these
            "transfer-encoding" => return Err(400),
            "host" => host = Some(v),
            "x-punisher-key" => key = Some(v),
            "content-length" => { if len.is_some() { return Err(400) } len = Some(v.parse::<usize>().map_err(|_| 400u16)?) }
            _ => {}
        }
    }
    if host != Some(format!("127.0.0.1:{port}").as_str()) { return Err(403) }
    if !same(key.unwrap_or("").as_bytes(), secret.as_bytes()) { return Err(403) }
    if first != "POST /signal HTTP/1.1" { return Err(404) }
    match len { None => Err(411), Some(n) if n > MAX_BODY => Err(413), Some(n) => Ok(n) }
}

fn parse_body(b: &[u8]) -> Option<Signal> {
    let v: serde_json::Value = serde_json::from_slice(b).ok()?;
    let session = v.get("session")?.as_str()?;
    if session.is_empty() || session.len() > 80 || !session.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { return None }
    let at = v.get("at")?;
    Some(Signal { state: State::parse(v.get("state")?.as_str()?)?, session: session.into(), at: at.as_u64().or_else(|| at.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))? })
}

fn read_signal(s: &mut TcpStream, port: u16, secret: &str) -> Result<Signal, u16> {
    let end = Instant::now() + Duration::from_millis(1000); // for the whole request, however slowly it drips in
    let mut buf = Vec::new();
    let mut more = |buf: &mut Vec<u8>| -> Result<(), u16> {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || s.set_read_timeout(Some(left)).is_err() { return Err(408) }
        let mut b = [0u8; 1024];
        match s.read(&mut b) { Ok(0) => Err(400), Ok(n) => { buf.extend_from_slice(&b[..n]); Ok(()) } Err(_) => Err(408) }
    };
    let head = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break i }
        if buf.len() > MAX_HEAD { return Err(431) }
        more(&mut buf)?;
    };
    let need = check_head(std::str::from_utf8(&buf[..head]).map_err(|_| 400u16)?, port, secret)?;
    while buf.len() < head + 4 + need { more(&mut buf)?; }
    parse_body(&buf[head + 4..head + 4 + need]).ok_or(400)
}

/// Serves until the process ends. `on_signal` gets accepted signals, `on_refused` a status code only.
fn serve(l: TcpListener, port: u16, secret: String, on_signal: impl Fn(Signal) + Send + Sync + 'static, on_refused: impl Fn(u16) + Send + Sync + 'static) {
    let shared = Arc::new((secret, on_signal, on_refused, AtomicUsize::new(0)));
    std::thread::spawn(move || for c in l.incoming() {
        let Ok(mut c) = c else { std::thread::sleep(Duration::from_millis(50)); continue };
        if shared.3.load(SeqCst) >= MAX_CONNECTIONS { continue } // dropped: closes the connection
        shared.3.fetch_add(1, SeqCst);
        let s = shared.clone();
        std::thread::spawn(move || {
            let _ = c.set_write_timeout(Some(Duration::from_millis(500)));
            let code = match read_signal(&mut c, port, &s.0) { Ok(sig) => { (s.1)(sig); 204 } Err(code) => { (s.2)(code); code } };
            let _ = c.write_all(format!("HTTP/1.1 {code} -\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes());
            s.3.fetch_sub(1, SeqCst);
        });
    });
}

fn secret() -> WinResult<String> {
    let mut b = [0u8; 32];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG).ok()? };
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Full access for the current Windows user and nobody else, with inheritance cut off.
fn only_me() -> WinResult<PSECURITY_DESCRIPTOR> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let mut buf = [0u64; 32];
        let mut n = 0;
        let got = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as _), 256, &mut n);
        let _ = CloseHandle(token);
        got?;
        let mut sid = PWSTR::null();
        ConvertSidToStringSidW((*(buf.as_ptr() as *const TOKEN_USER)).User.Sid, &mut sid)?;
        let sddl = HSTRING::from(format!("D:P(A;OICI;FA;;;{})", sid.to_string().unwrap_or_default()));
        LocalFree(Some(HLOCAL(sid.0 as _)));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None)?;
        Ok(sd)
    }
}

fn write_private(dir: &PathBuf, name: &str, text: &str) -> WinResult<PathBuf> {
    unsafe {
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: only_me()?.0, bInheritHandle: BOOL(0) };
        let _ = CreateDirectoryW(&HSTRING::from(dir.as_path()), Some(&sa)); // may exist already
        // Written under another name first, so the plugin never reads half a file.
        let (tmp, path) = (dir.join(format!("{name}.new")), dir.join(name));
        let _ = std::fs::remove_file(&tmp);
        let h = CreateFileW(&HSTRING::from(tmp.as_path()), GENERIC_WRITE.0, FILE_SHARE_READ, Some(&sa), CREATE_NEW, FILE_ATTRIBUTE_NORMAL, None)?;
        let r = WriteFile(h, Some(text.as_bytes()), None, None);
        let _ = CloseHandle(h);
        r?;
        std::fs::rename(&tmp, &path).map_err(|_| Error::from_win32())?;
        Ok(path)
    }
}

/// Starts listening and gives the path of the file to delete on exit.
pub fn start(on_signal: impl Fn(Signal) + Send + Sync + 'static, on_refused: impl Fn(u16) + Send + Sync + 'static) -> Result<PathBuf, String> {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let secret = secret().map_err(|e| e.to_string())?;
    let dir = PathBuf::from(std::env::var_os("USERPROFILE").ok_or("no user folder")?).join(".ai-punisher");
    let file = write_private(&dir, "signal.json", &format!("{{\"port\":{port},\"secret\":\"{secret}\"}}")).map_err(|e| e.to_string())?;
    serve(l, port, secret, on_signal, on_refused);
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn server() -> (u16, mpsc::Receiver<Signal>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        serve(l, port, "s3cret".into(), move |s| { let _ = tx.lock().unwrap().send(s); }, |_| {});
        (port, rx)
    }
    fn raw(port: u16, req: &str) -> u16 {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(req.as_bytes()).unwrap();
        let mut s = String::new();
        let _ = c.read_to_string(&mut s);
        s.split(' ').nth(1).and_then(|x| x.parse().ok()).unwrap_or(0)
    }
    const OK: &str = r#"{"state":"started","session":"abc-1","at":5}"#;
    fn post(port: u16, key: &str, extra: &str, body: &str) -> u16 {
        raw(port, &format!("POST /signal HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Punisher-Key: {key}\r\n{extra}Content-Length: {}\r\n\r\n{body}", body.len()))
    }
    #[test] fn a_good_signal_is_taken() {
        let (p, rx) = server();
        assert_eq!(post(p, "s3cret", "", OK), 204);
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), Signal { state: State::Started, session: "abc-1".into(), at: 5 });
    }
    #[test] fn bad_requests_are_refused_and_change_nothing() {
        let (p, rx) = server();
        assert_eq!(post(p, "wrong", "", OK), 403);
        assert_eq!(post(p, "", "", OK), 403);
        assert_eq!(post(p, "s3cret", "Origin: https://example.com\r\n", OK), 403);
        assert_eq!(post(p, "s3cret", "origin: null\r\n", OK), 403);
        assert_eq!(post(p, "s3cret", "", &"x".repeat(MAX_BODY + 1)), 413);
        assert_eq!(post(p, "s3cret", "", "not json"), 400);
        assert_eq!(post(p, "s3cret", "", r#"{"state":"explode","session":"a","at":1}"#), 400);
        assert_eq!(post(p, "s3cret", "", r#"{"state":"started","session":"a b/..","at":1}"#), 400);
        assert_eq!(post(p, "s3cret", "Transfer-Encoding: chunked\r\n", OK), 400);
        assert_eq!(raw(p, &format!("GET /signal HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nX-Punisher-Key: s3cret\r\n\r\n")), 404);
        assert_eq!(raw(p, &format!("POST /signal HTTP/1.1\r\nHost: evil.example:{p}\r\nX-Punisher-Key: s3cret\r\nContent-Length: {}\r\n\r\n{OK}", OK.len())), 403);
        assert_eq!(raw(p, &format!("POST /signal HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nX-Punisher-Key: s3cret\r\n\r\n")), 411);
        assert!(rx.try_recv().is_err());
        assert_eq!(post(p, "s3cret", "", OK), 204); // still serving
    }
    #[test] fn a_stalled_request_is_dropped_and_blocks_nobody() {
        let (p, _rx) = server();
        let t = Instant::now();
        let slow = std::thread::spawn(move || raw(p, "POST /signal HTTP/1.1\r\n"));
        assert_eq!(post(p, "s3cret", "", OK), 204);
        assert!(t.elapsed() < Duration::from_millis(700));
        assert_eq!(slow.join().unwrap(), 408);
    }
    #[test] fn secrets_differ_each_run() { let (a, b) = (secret().unwrap(), secret().unwrap()); assert_eq!(a.len(), 64); assert_ne!(a, b); }
    #[test] fn the_file_is_private_to_this_user() {
        let dir = std::env::temp_dir().join(format!("punisher-test-{}", std::process::id()));
        let f = write_private(&dir, "signal.json", "{}").unwrap();
        let out = std::process::Command::new("icacls").arg(&f).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(text.matches(":(").count(), 1, "more than one entry: {text}");
        assert!(text.to_lowercase().contains(&std::env::var("USERNAME").unwrap().to_lowercase()));
    }
}
