//! `micmic autostart on|off`: start `micmic run --background` when you log in.
//!
//! - macOS: a launchd agent, `~/Library/LaunchAgents/<LABEL>.plist`, loaded at once
//!   and restarted only after a crash (`micmic stop` exits with 0 and stays stopped).
//!   Crashes go to `micmic.log` in the config folder.
//! - Windows: the `micmic` value under `HKCU\...\CurrentVersion\Run`.
//! - Linux: `~/.config/autostart/micmic.desktop` (XDG autostart, read by GNOME, KDE
//!   and most desktops). Bare window managers ignore it; `caveat` says so.

use crate::engine::Res;
use crate::service;
use crate::store::Store;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "macos", windows))]
use std::process::Command;

/// Name of the login item on every system.
pub const LABEL: &str = "io.github.micmic";
/// What runs at login: the saved setup, in the background (never to speakers).
pub const ARGS: [&str; 2] = ["run", "--background"];

/// `on`: add the login item and make sure micmic runs now; `off`: remove it (a
/// running micmic keeps running); `None`: say whether it is there.
pub fn autostart(store: &Store, on: Option<bool>) -> Res<()> {
    let exe = std::env::current_exe()?;
    match on {
        None => {
            refresh_say(store);
            println!("Start at login: {}", report(&state()?, installed()?.as_deref()));
        }
        Some(true) => {
            turn_on(store)?;
            match caveat() {
                Some((why, fix)) => println!("Start at login: entry written, but {why}. To fix: {fix}."),
                None => println!(
                    "Start at login: on. micmic runs `{} {}` when you log in.",
                    exe.display(),
                    ARGS.join(" ")
                ),
            }
            match service::start(store) {
                Ok(s) => println!("{}", service::line(&s)),
                Err(e) => println!("It did not start now: {e}"),
            }
            if cfg!(target_os = "macos") {
                println!("If callers hear nothing, check System Settings > Privacy & Security > Microphone.");
            }
            println!("Turn it off: micmic autostart off");
        }
        Some(false) => {
            println!("Start at login: off.");
            if turn_off(store)? {
                println!("micmic keeps running until you log out; `micmic stop` stops it now.");
            }
        }
    }
    Ok(())
}

/// Add the login item (and load it where the system can; it does not print).
/// Writing it anew also brings an item left by an older micmic up to date.
pub fn turn_on(store: &Store) -> Res<()> {
    add(&std::env::current_exe()?, store)?;
    #[cfg(windows)]
    enable()?;
    match state()? {
        Login::Broken(why) => Err(why.into()),
        _ => Ok(()),
    }
}

/// Will micmic really start at the next login?
#[derive(Debug, PartialEq, Clone)]
pub enum Login {
    Off,
    On,
    /// There is a login item, but it will not start micmic: why.
    Broken(String),
}

pub fn state() -> Res<Login> {
    let item = installed()?;
    let disabled = match &item {
        Some(t) => disabled(t)?,
        None => false,
    };
    Ok(judge(item.as_deref(), disabled, |p| p.is_file()))
}

/// `state` of the login item's text; `disabled`: the system has it switched off.
fn judge(item: Option<&str>, disabled: bool, exists: impl Fn(&Path) -> bool) -> Login {
    let Some(item) = item else {
        return Login::Off;
    };
    if disabled {
        return Login::Broken(
            "it is switched off in the system's startup apps (on Windows: Task Manager > Startup apps). \
             `micmic autostart on` switches it on."
                .into(),
        );
    }
    match target(item) {
        None => Login::Broken("the login item is damaged. `micmic autostart on` rewrites it.".into()),
        Some(p) if !exists(&p) => Login::Broken(format!(
            "it starts {}, which is not there any more. `micmic autostart on` fixes it.",
            p.display()
        )),
        // Windows documents this limit for a Run value.
        Some(_) if item.starts_with('"') && item.chars().count() > 260 => Login::Broken(
            "the command is over 260 characters, more than Windows runs at login. \
             Move micmic to a shorter folder, then `micmic autostart on`."
                .into(),
        ),
        Some(_) => Login::On,
    }
}

/// `XDG_CURRENT_DESKTOP` names of desktops that run `~/.config/autostart`.
const XDG_DESKTOPS: [&str; 13] = [
    "gnome",
    "kde",
    "xfce",
    "x-cinnamon",
    "cinnamon",
    "mate",
    "lxqt",
    "lxde",
    "budgie",
    "pantheon",
    "unity",
    "cosmic",
    "deepin",
];

/// Why an XDG autostart entry may be ignored here, and the line that works instead;
/// `None` when something runs it. `desktop`: `XDG_CURRENT_DESKTOP`; `by_systemd`:
/// systemd runs autostart entries in this session (some window manager setups do).
fn unread(desktop: &str, by_systemd: bool, exe: &Path) -> Option<(String, String)> {
    let known = desktop
        .split(':')
        .any(|d| XDG_DESKTOPS.contains(&d.to_ascii_lowercase().as_str()));
    if known || by_systemd {
        return None;
    }
    let name = if desktop.is_empty() {
        "this window manager"
    } else {
        desktop
    };
    let run = format!("\"{}\" {}", exe.display(), ARGS.join(" "));
    Some((
        format!("{name} may not run autostart entries, so micmic may not start after a reboot"),
        format!("add `exec {run}` to its config (Hyprland: `exec-once = {run}`)"),
    ))
}

/// Linux: `unread` for this session. Nothing elsewhere, on a simulated computer, or
/// in unit tests (their results must not depend on the desktop they run on).
pub fn caveat() -> Option<(String, String)> {
    if cfg!(test) || !cfg!(target_os = "linux") || crate::simulated().is_some() {
        return None;
    }
    let by_systemd = std::process::Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", "xdg-desktop-autostart.target"])
        .status()
        .is_ok_and(|s| s.success());
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    unread(&desktop, by_systemd, &std::env::current_exe().ok()?)
}

/// The program a login item starts: a plist, a desktop entry or a Run value.
fn target(item: &str) -> Option<PathBuf> {
    if let Some((_, args)) = item.split_once("<array>") {
        let (_, rest) = args.split_once("<string>")?;
        let (path, _) = rest.split_once("</string>")?;
        let path = path
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&amp;", "&");
        return Some(path.into());
    }
    let quoted = item.lines().find_map(|l| l.strip_prefix("Exec=\""));
    if let Some(exec) = quoted {
        let mut path = String::new();
        let mut chars = exec.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(path.into()),
                '\\' => path.push(chars.next()?),
                c => path.push(c),
            }
        }
        return None;
    }
    let (path, _) = item.strip_prefix('"')?.split_once('"')?;
    Some(path.into())
}

/// One line for `micmic autostart` and `micmic status`; `item`: the login item's text.
pub fn report(state: &Login, item: Option<&str>) -> String {
    match state {
        Login::Off => "off (`micmic autostart on`)".into(),
        Login::On => {
            let on = match item.and_then(target) {
                Some(p) => format!("on, it starts {}", p.display()),
                None => "on".into(),
            };
            match caveat() {
                Some((why, fix)) => format!("{on}, but {why}. To fix: {fix}"),
                None => on,
            }
        }
        Login::Broken(why) => format!("will NOT start: {why}"),
    }
}

/// Should the installed login item (`have`, its text) be written again as `want`
/// (what this micmic writes)? Only when it differs and names this same program
/// (`exe`, as it appears in the text): an item of an older micmic at this path (for
/// example v1.0.0's, which kept a stopped micmic alive) is replaced, while a copy of
/// micmic elsewhere (a build folder) never takes the login item over.
pub fn stale(have: &str, want: &str, exe: &str) -> bool {
    have != want && have.contains(exe)
}

/// Bring an installed login item up to date (`stale`), and reload it where it is
/// loaded (macOS stops the old job first). True when it was rewritten.
pub fn refresh(store: &Store) -> Res<bool> {
    let exe = std::env::current_exe()?;
    let Some(have) = installed()? else {
        return Ok(false);
    };
    let (want, named) = item(&exe, store);
    let off_here = !cfg!(any(target_os = "macos", windows)) && desktop_disabled(&have);
    if off_here || !stale(&have, &want, &named) {
        return Ok(false);
    }
    rewrite(&exe, store)?;
    Ok(true)
}

/// `refresh`, saying so when it did something.
pub fn refresh_say(store: &Store) {
    match refresh(store) {
        Ok(true) => service::note("Updated the start-at-login item to this micmic."),
        Ok(false) => {}
        Err(e) => service::note(&format!("Could not update the start-at-login item: {e}")),
    }
}

/// Remove the login item; a running micmic keeps running. True when one runs.
pub fn turn_off(store: &Store) -> Res<bool> {
    let running = service::is_running(store);
    remove(running)?;
    Ok(running)
}

#[cfg_attr(windows, allow(dead_code))]
fn home() -> Res<PathBuf> {
    if let Some(d) = crate::simulated() {
        return Ok(d);
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".into())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The launchd agent for macOS.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn plist(exe: &Path, log: &Path) -> String {
    let args: String = std::iter::once(exe.to_string_lossy().into_owned())
        .chain(ARGS.iter().map(|a| a.to_string()))
        .map(|a| format!("    <string>{}</string>\n", xml(&a)))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ThrottleInterval</key>
  <integer>10</integer>
  <key>ProcessType</key>
  <string>Interactive</string>
  <key>StandardOutPath</key>
  <string>/dev/null</string>
  <key>StandardErrorPath</key>
  <string>{}</string>
</dict>
</plist>
"#,
        xml(&log.to_string_lossy())
    )
}

/// The XDG autostart entry for Linux.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
pub fn desktop(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=micmic\nComment=Voice tuning for the MicMic virtual mic\n{} {}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        desktop_exec(exe),
        ARGS.join(" ")
    )
}

/// `Exec="PATH"` with the Exec quoting: \ " ` $ escaped.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
fn desktop_exec(exe: &Path) -> String {
    let mut path = String::new();
    for ch in exe.to_string_lossy().chars() {
        if matches!(ch, '\\' | '"' | '`' | '$') {
            path.push('\\');
        }
        path.push(ch);
    }
    format!("Exec=\"{path}\"")
}

/// Is a Linux autostart entry switched off (desktops do it in the file itself)?
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
fn desktop_disabled(entry: &str) -> bool {
    entry
        .lines()
        .map(|l| l.replace(' ', ""))
        .any(|l| l == "Hidden=true" || l == "X-GNOME-Autostart-enabled=false")
}

/// Task Manager and Settings keep a startup app's switch in `StartupApproved\Run`,
/// next to the Run key (not documented by Microsoft): an odd first byte is off.
#[cfg_attr(not(windows), allow(dead_code))]
fn approved_off(data: &[u8]) -> bool {
    data.first().is_some_and(|b| b & 1 == 1)
}

/// The text of a REG_SZ value's bytes.
#[cfg_attr(not(windows), allow(dead_code))]
fn utf16(data: &[u8]) -> String {
    let wide: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&wide)
}

/// The value of the Windows Run entry.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn windows_command(exe: &Path) -> String {
    format!("\"{}\" {}", exe.display(), ARGS.join(" "))
}

#[cfg(target_os = "macos")]
fn run(cmd: &mut Command) -> Res<bool> {
    if let Some(dir) = crate::simulated() {
        return pretend_launchctl(&dir, cmd);
    }
    let out = cmd.output()?;
    Ok(out.status.success())
}

/// `launchctl` of a simulated computer: note the call in `system.log`; the file
/// `loaded` there says whether the agent is loaded.
#[cfg(target_os = "macos")]
fn pretend_launchctl(dir: &Path, cmd: &Command) -> Res<bool> {
    use std::io::Write;
    let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy()).collect();
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("system.log"))?;
    writeln!(log, "launchctl {}", args.join(" "))?;
    let loaded = dir.join("loaded");
    Ok(match args.first().map(|a| a.as_ref()) {
        Some("print") => loaded.exists(),
        Some("bootstrap") => std::fs::write(loaded, "").is_ok(),
        Some("bootout") => std::fs::remove_file(loaded).is_ok(),
        _ => false,
    })
}

#[cfg(target_os = "macos")]
fn agent_path() -> Res<PathBuf> {
    Ok(home()?
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

#[cfg(target_os = "macos")]
fn domain() -> Res<String> {
    let out = Command::new("id").arg("-u").output()?;
    Ok(format!("gui/{}", String::from_utf8_lossy(&out.stdout).trim()))
}

#[cfg(target_os = "macos")]
fn add(exe: &Path, store: &Store) -> Res<()> {
    let path = agent_path()?;
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    std::fs::create_dir_all(store.dir())?;
    std::fs::write(&path, plist(exe, &store.dir().join(service::LOG_FILE)))?;
    let d = domain()?;
    // A background run may be this agent: stop it cleanly, or bootout would kill it
    // and its fresh status would make the reloaded agent think one still runs.
    if service::status(store).is_some_and(|s| s.background) {
        service::stop(store)?;
    }
    // Reload, so a changed plist (a new path after reinstalling) takes effect.
    let _ = run(Command::new("launchctl").args(["bootout", &format!("{d}/{LABEL}")]));
    if !bootstrap(&d, &path) {
        return Err(format!(
            "launchctl could not load {}; it will still start at the next login",
            path.display()
        )
        .into());
    }
    Ok(())
}

/// Remove the agent. `running`: leave the loaded job alone (bootout would stop it);
/// it is gone at the next login.
#[cfg(target_os = "macos")]
fn remove(running: bool) -> Res<()> {
    if !running {
        let _ = run(Command::new("launchctl").args(["bootout", &format!("{}/{LABEL}", domain()?)]));
    }
    let path = agent_path()?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn disabled(_: &str) -> Res<bool> {
    Ok(false)
}

/// The text of the installed item, `None` when there is none.
#[cfg_attr(windows, allow(dead_code))]
fn read_item(path: &Path) -> Res<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(target_os = "macos")]
fn installed() -> Res<Option<String>> {
    read_item(&agent_path()?)
}

/// What this micmic writes, and how its path appears in it.
#[cfg(target_os = "macos")]
fn item(exe: &Path, store: &Store) -> (String, String) {
    (
        plist(exe, &store.dir().join(service::LOG_FILE)),
        format!("<string>{}</string>", xml(&exe.to_string_lossy())),
    )
}

/// Write the agent anew. If the old one is loaded it is stopped (a background run
/// that obeys `micmic stop` cleanly; an older one, which may ignore it, by bootout)
/// and the new one loaded, which starts it.
#[cfg(target_os = "macos")]
fn rewrite(exe: &Path, store: &Store) -> Res<()> {
    let d = domain()?;
    let job = format!("{d}/{LABEL}");
    let loaded = run(Command::new("launchctl").args(["print", &job]))?;
    if loaded {
        if service::status(store).is_some_and(|s| s.background) {
            let _ = service::stop(store);
        }
        let _ = run(Command::new("launchctl").args(["bootout", &job]));
    }
    let path = agent_path()?;
    std::fs::write(&path, item(exe, store).0)?;
    if loaded && !bootstrap(&d, &path) {
        return Err(format!("launchctl could not load {}", path.display()).into());
    }
    Ok(())
}

/// Load the agent. launchd often refuses (error 5) right after a `bootout` while it
/// is still tearing the old job down, so try a few times.
#[cfg(target_os = "macos")]
fn bootstrap(domain: &str, path: &Path) -> bool {
    for i in 0..8 {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(250 * i));
        }
        if run(Command::new("launchctl").args(["bootstrap", domain]).arg(path)).unwrap_or(false) {
            return true;
        }
    }
    false
}

/// Start the installed launchd agent now (loading it first if it is not). False
/// when there is none or launchd refused, so the caller starts micmic itself.
#[cfg(target_os = "macos")]
pub fn kickstart() -> bool {
    // A simulated launchd runs nothing: the caller starts micmic itself.
    if crate::simulated().is_some() {
        return false;
    }
    let (Ok(path), Ok(d)) = (agent_path(), domain()) else {
        return false;
    };
    if !path.exists() {
        return false;
    }
    run(Command::new("launchctl").args(["kickstart", &format!("{d}/{LABEL}")])).unwrap_or(false)
        || bootstrap(&d, &path)
}

/// Only macOS has a login item that can be started now.
#[cfg(not(target_os = "macos"))]
pub fn kickstart() -> bool {
    false
}

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const APPROVED_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// The file standing in for the `micmic` value of `key` on a simulated computer.
#[cfg(windows)]
fn pretend_key(key: &str) -> Option<PathBuf> {
    crate::simulated().map(|d| d.join(format!("registry-{}", key.replace('\\', "-"))))
}

/// `reg add` or `reg delete` on the `micmic` value of a key under HKCU.
#[cfg(windows)]
fn reg(verb: &str, key: &str, rest: &[&str]) -> Res<()> {
    if let Some(file) = pretend_key(key) {
        match (verb, rest.last()) {
            ("add", Some(data)) => {
                let bytes: Vec<u8> = data.encode_utf16().flat_map(u16::to_le_bytes).collect();
                std::fs::write(file, bytes)?;
            }
            _ => std::fs::remove_file(file)?,
        }
        return Ok(());
    }
    let out = Command::new("reg")
        .arg(verb)
        .arg(format!(r"HKCU\{key}"))
        .args(["/v", "micmic", "/f"])
        .args(rest)
        .output()?;
    if out.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(format!("reg {verb} failed: {}", why.trim()).into())
}

/// The bytes of the `micmic` value of a key under HKCU, `None` when there is none.
/// Read through the API: `reg query` prints in the console's code page, which
/// garbles a path with non-ASCII letters.
#[cfg(windows)]
fn reg_read(key: &str, types: u32) -> Res<Option<Vec<u8>>> {
    if let Some(file) = pretend_key(key) {
        return Ok(std::fs::read(file).ok());
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: isize,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut u8,
            len: *mut u32,
        ) -> i32;
    }
    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const NOT_FOUND: i32 = 2;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, name) = (wide(key), wide("micmic"));
    let mut data = vec![0u8; 4096];
    let mut len = data.len() as u32;
    // SAFETY: both strings end in NUL and `len` is the size of `data`.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            types,
            std::ptr::null_mut(),
            data.as_mut_ptr(),
            &mut len,
        )
    };
    match code {
        0 => {
            data.truncate(len as usize);
            Ok(Some(data))
        }
        NOT_FOUND => Ok(None),
        e => Err(format!("could not read the registry (error {e})").into()),
    }
}

#[cfg(windows)]
fn add(exe: &Path, _: &Store) -> Res<()> {
    reg("add", RUN_KEY, &["/t", "REG_SZ", "/d", &windows_command(exe)])
}

#[cfg(windows)]
fn remove(_running: bool) -> Res<()> {
    if installed()?.is_some() {
        reg("delete", RUN_KEY, &[])?;
    }
    Ok(())
}

#[cfg(windows)]
fn disabled(_: &str) -> Res<bool> {
    const RRF_RT_REG_BINARY: u32 = 0x08;
    Ok(reg_read(APPROVED_KEY, RRF_RT_REG_BINARY)?.is_some_and(|d| approved_off(&d)))
}

/// Undo a switch-off in Task Manager (no value means on). Only `turn_on` does it.
#[cfg(windows)]
fn enable() -> Res<()> {
    if disabled("")? {
        reg("delete", APPROVED_KEY, &[])?;
    }
    Ok(())
}

#[cfg(windows)]
fn installed() -> Res<Option<String>> {
    const RRF_RT_REG_SZ: u32 = 0x02;
    Ok(reg_read(RUN_KEY, RRF_RT_REG_SZ)?.map(|d| utf16(&d)))
}

#[cfg(windows)]
fn item(exe: &Path, _: &Store) -> (String, String) {
    (windows_command(exe), format!("\"{}\"", exe.display()))
}

/// The Run key is read at login only: writing it is all.
#[cfg(windows)]
fn rewrite(exe: &Path, store: &Store) -> Res<()> {
    add(exe, store)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn desktop_path() -> Res<PathBuf> {
    if let Some(d) = crate::simulated() {
        return Ok(d.join("autostart").join("micmic.desktop"));
    }
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(d) => PathBuf::from(d),
        None => home()?.join(".config"),
    };
    Ok(base.join("autostart").join("micmic.desktop"))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn add(exe: &Path, _: &Store) -> Res<()> {
    let path = desktop_path()?;
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    std::fs::write(path, desktop(exe))?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn remove(_running: bool) -> Res<()> {
    let path = desktop_path()?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn disabled(entry: &str) -> Res<bool> {
    Ok(desktop_disabled(entry))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn installed() -> Res<Option<String>> {
    read_item(&desktop_path()?)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn item(exe: &Path, _: &Store) -> (String, String) {
    (desktop(exe), desktop_exec(exe))
}

/// The entry is read at login only: writing it is all.
#[cfg(not(any(target_os = "macos", windows)))]
fn rewrite(exe: &Path, store: &Store) -> Res<()> {
    add(exe, store)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_items_run_micmic_in_the_background() {
        let exe = Path::new("/opt/a & b/micmic");
        let p = plist(exe, Path::new("/cfg/micmic.log"));
        assert!(p.contains("<string>/opt/a &amp; b/micmic</string>"));
        assert!(p.contains("<string>run</string>\n    <string>--background</string>\n  </array>"));
        assert!(!p.contains("--out"), "the saved setup decides the output");
        // Restarted after a crash only: `micmic stop` exits with 0 and stays stopped.
        assert!(p.contains(
            "<key>KeepAlive</key>\n  <dict>\n    <key>SuccessfulExit</key>\n    <false/>\n  </dict>"
        ));
        assert!(p.contains(LABEL) && p.contains("<string>/cfg/micmic.log</string>"));
        let d = desktop(Path::new("/home/x/my $bin/micmic"));
        assert!(d.contains(r#"Exec="/home/x/my \$bin/micmic" run --background"#));
        assert_eq!(
            windows_command(Path::new(r"C:\Users\x\micmic.exe")),
            r#""C:\Users\x\micmic.exe" run --background"#
        );
    }

    #[test]
    fn an_older_login_item_of_this_micmic_is_brought_up_to_date() {
        let exe = Path::new("/home/x/.cargo/bin/micmic");
        let log = Path::new("/cfg/micmic.log");
        let want = plist(exe, log);
        let named = format!("<string>{}</string>", xml(&exe.to_string_lossy()));
        assert!(!stale(&want, &want, &named), "already current");
        // v1.0.0: kept alive always, and ran `run --out auto --quiet`.
        let old = want
            .replace(
                "<string>--background</string>",
                "<string>--out</string>\n    <string>auto</string>\n    <string>--quiet</string>",
            )
            .replace(
                "<dict>\n    <key>SuccessfulExit</key>\n    <false/>\n  </dict>",
                "<true/>",
            );
        assert!(stale(&old, &want, &named));
        // Another copy of micmic (a build folder) leaves the installed one alone.
        let other = plist(Path::new("/src/micmic/target/release/micmic"), log);
        assert!(!stale(
            &want,
            &other,
            &format!("<string>{}</string>", "/src/micmic/target/release/micmic")
        ));
        // Linux and Windows the same way.
        let d = desktop(exe);
        assert!(stale(
            &d.replace("--background", "--out auto --quiet"),
            &d,
            &desktop_exec(exe)
        ));
        assert!(!stale(&d, &d, &desktop_exec(exe)));
        let w = windows_command(Path::new(r"C:\x\micmic.exe"));
        let have = w.replace("--background", "--out auto --quiet");
        assert!(stale(&have, &w, r#""C:\x\micmic.exe""#));
    }

    #[test]
    fn says_whether_it_will_really_start() {
        // The program is found again in all three formats.
        for exe in [r"C:\Users\Zoë\a & b\micmic.exe", "/opt/a \"$<b>\"/micmic"] {
            let exe = Path::new(exe);
            for item in [plist(exe, Path::new("/log")), desktop(exe)] {
                assert_eq!(target(&item).as_deref(), Some(exe), "{item}");
            }
        }
        let exe = Path::new(r"C:\Users\Zoë\micmic.exe");
        let item = windows_command(exe);
        assert_eq!(target(&item).as_deref(), Some(exe));
        assert_eq!(judge(None, false, |_| true), Login::Off);
        assert_eq!(judge(Some(&item), false, |p| p == exe), Login::On);
        let broken =
            |l: Login, why: &str| assert!(matches!(&l, Login::Broken(w) if w.contains(why)), "{l:?}");
        broken(judge(Some(&item), true, |_| true), "switched off");
        broken(judge(Some(&item), false, |_| false), "not there any more");
        broken(judge(Some("micmic run"), false, |_| true), "damaged");
        let long = windows_command(Path::new(&format!(r"C:\{}\micmic.exe", "a".repeat(260))));
        broken(judge(Some(&long), false, |_| true), "260");
    }

    #[test]
    fn a_window_manager_that_ignores_autostart_is_named_with_the_fix() {
        let exe = Path::new("/home/x/.local/bin/micmic");
        for desktop in [
            "GNOME",
            "ubuntu:GNOME",
            "KDE",
            "XFCE",
            "X-Cinnamon",
            "Budgie:GNOME",
        ] {
            assert_eq!(unread(desktop, false, exe), None, "{desktop}");
        }
        // A window manager whose setup has systemd run the entries.
        assert_eq!(unread("sway", true, exe), None);
        let (why, fix) = unread("sway", false, exe).unwrap();
        assert!(why.starts_with("sway may not run"), "{why}");
        assert!(
            fix.contains(r#"`exec "/home/x/.local/bin/micmic" run --background`"#),
            "{fix}"
        );
        assert!(
            unread("", false, exe)
                .unwrap()
                .0
                .starts_with("this window manager")
        );
    }

    #[test]
    fn switched_off_items_and_registry_text() {
        assert!(!approved_off(&[2, 0, 0, 0]));
        assert!(!approved_off(&[6, 0]));
        assert!(approved_off(&[3, 0, 0, 0]));
        assert!(!approved_off(&[]));
        let d = desktop(Path::new("/x/micmic"));
        assert!(!desktop_disabled(&d));
        assert!(desktop_disabled(&format!("{d}Hidden=true\n")));
        assert!(desktop_disabled(&d.replace("enabled=true", "enabled=false")));
        let bytes: Vec<u8> = "Zoë\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(utf16(&bytes), "Zoë");
    }
}
