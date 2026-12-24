//! `micmic autostart on|off`: start `micmic run --background` when you log in.
//!
//! - macOS: a launchd agent, `~/Library/LaunchAgents/<LABEL>.plist`, loaded at once
//!   and restarted only after a crash (`micmic stop` exits with 0 and stays stopped).
//!   Crashes go to `micmic.log` in the config folder.
//! - Windows: the `micmic` value under `HKCU\...\CurrentVersion\Run`.
//! - Linux: `~/.config/autostart/micmic.desktop` (XDG autostart, read by GNOME, KDE
//!   and most desktops).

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
            println!("Start at login: {}", if is_on()? { "on" } else { "off" });
        }
        Some(true) => {
            turn_on(store)?;
            println!(
                "Start at login: on. micmic runs `{} {}` when you log in.",
                exe.display(),
                ARGS.join(" ")
            );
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
    add(&std::env::current_exe()?, store)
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
    if !stale(&have, &want, &named) {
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

/// The data of the `micmic` value in what `reg query` printed.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn reg_value(out: &str) -> Option<String> {
    out.lines()
        .map(str::trim)
        .find(|l| l.starts_with("micmic"))
        .and_then(|l| l.split_once("REG_SZ"))
        .map(|(_, v)| v.trim().to_string())
}

/// The value of the Windows Run entry.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn windows_command(exe: &Path) -> String {
    format!("\"{}\" {}", exe.display(), ARGS.join(" "))
}

#[cfg(any(target_os = "macos", windows))]
fn run(cmd: &mut Command) -> Res<bool> {
    let out = cmd.output()?;
    Ok(out.status.success())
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
pub fn is_on() -> Res<bool> {
    Ok(agent_path()?.exists())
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
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn add(exe: &Path, _: &Store) -> Res<()> {
    let ok = run(Command::new("reg").args([
        "add",
        RUN_KEY,
        "/v",
        "micmic",
        "/t",
        "REG_SZ",
        "/d",
        &windows_command(exe),
        "/f",
    ]))?;
    if ok { Ok(()) } else { Err("reg add failed".into()) }
}

#[cfg(windows)]
fn remove(_running: bool) -> Res<()> {
    if is_on()? {
        run(Command::new("reg").args(["delete", RUN_KEY, "/v", "micmic", "/f"]))?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn is_on() -> Res<bool> {
    run(Command::new("reg").args(["query", RUN_KEY, "/v", "micmic"]))
}

#[cfg(windows)]
fn installed() -> Res<Option<String>> {
    let out = Command::new("reg")
        .args(["query", RUN_KEY, "/v", "micmic"])
        .output()?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(reg_value(&String::from_utf8_lossy(&out.stdout)))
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
pub fn is_on() -> Res<bool> {
    Ok(desktop_path()?.exists())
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
        let query = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    micmic    REG_SZ    \"C:\\x\\micmic.exe\" run --out auto --quiet\r\n\r\n";
        let have = reg_value(query).unwrap();
        assert_eq!(have, r#""C:\x\micmic.exe" run --out auto --quiet"#);
        assert!(stale(&have, &w, r#""C:\x\micmic.exe""#));
        assert_eq!(reg_value("ERROR: not found"), None);
    }
}
