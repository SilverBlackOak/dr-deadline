# Dr. Deadline

A desktop pet for Windows who gets impatient while Claude Code works. He walks along your taskbar, checks his stopwatch
after 30 seconds, runs to the working line after 1 minute with a megaphone, and brings out the whip and the coffee cannon
after 2 minutes. It is only a show: he never changes what Claude does.

You need Windows 10 or 11 (64-bit) and the Claude desktop app.

## Install

1. Download `Dr-Deadline-setup.exe` from the [Releases page](https://github.com/SilverBlackOak/dr-deadline/releases) and run it. It needs no administrator rights, and he
   does not start with Windows. Windows may warn about an unknown publisher, because the installer is not signed.
   Leave your Windows protection switched on. If Microsoft WebView2 is missing, the installer downloads it.
2. Open the Claude app and start any Code session. Then open PowerShell and paste these lines one at a time.

   Find Claude (prints a path ending in `claude.exe`):

   ```powershell
   $c = @((Get-Process claude -ErrorAction SilentlyContinue | Where-Object Path -like '*claude-code*').Path; (Get-ChildItem "$env:LOCALAPPDATA\Claude-Data\*\claude-code\*\*\claude.exe" -ErrorAction SilentlyContinue).FullName) | Where-Object { $_ } | Select-Object -First 1; $c
   ```

   Find the plugin that was installed with him (prints a folder and `True`):

   ```powershell
   $p = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Dr. Deadline').InstallLocation.Trim('"') + '\plugin'; $p; Test-Path $p
   ```

   Add it and switch it on:

   ```powershell
   & $c plugin marketplace add $p --scope user
   ```

   ```powershell
   & $c plugin install punisher-signals@ai-punisher --scope user
   ```
3. Start **Dr. Deadline** from the Start menu, and start a new Claude session.

## What the plugin sends

A state (such as "working"), a session ID and the time, only to Dr. Deadline on the same PC. Never your messages, files or
folder names. It is on for every folder you use with Claude Code on that PC, and works only with sessions that run there,
not cloud sessions. Claude may warn that a plugin can approve or rewrite tool calls. This one does not: see
[`plugin/hooks/register.ts`](plugin/hooks/register.ts).

## Use

Click his icon near the clock. **Preview** plays an animation, **Pretend Claude is working** sends him to whip, **Tool**
picks his tool, and there are switches for speech bubbles and standing still. **Quit** closes him.

## Test list for two monitors

- [ ] He walks from one screen to the other and back, and you can drag him to both.
- [ ] With Claude on monitor 1, and then on monitor 2, the whip lands on the working line.
- [ ] With different display scaling per monitor, he looks sharp and the whip still lands on the line.
- [ ] It works with the second monitor to the left of the main one.
- [ ] It works with the second monitor above the main one. He does not walk up there by himself, but you can drag him,
      and he runs there if Claude is there.
- [ ] Unplug a monitor while he is on it: he comes back to the other one.
- [ ] Clicks right beside him reach the window underneath.
- [ ] Quit makes him disappear.

## Remove

Paste the "Find Claude" line, then:

```powershell
& $c plugin uninstall punisher-signals@ai-punisher --scope user
```

```powershell
& $c plugin marketplace remove ai-punisher
```

Then choose Quit, and uninstall Dr. Deadline in Windows Settings, Apps.

## Not tested yet

Two monitors, display scaling other than 100 %, and PCs without WebView2. Reports are welcome in Issues.

## Build it yourself

With Rust and the Microsoft C++ Build Tools, in `app`: `cargo test --release`, then `cargo build --release`.
The installer is made with the Tauri command-line tool: `tauri build --config installer/tauri.installer.json`.
Rust puts your user folder's path into the program, so use `--remap-path-prefix` before sharing a build.