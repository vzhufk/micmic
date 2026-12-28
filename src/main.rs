//! The `micmic` command line: parsing, printing and keys over the core (`lib.rs`).

mod cli;
mod doctor_cli;
mod home;
mod keys;
mod plain;
mod ui;
mod wizard;

use clap::{Parser, Subcommand};
use engine::{MAX_MICS, MicCfg, Res, Shared};
#[cfg(target_os = "macos")]
use micmic::mac_mic;
// The core's modules, so the terminal modules can name them as `crate::...`.
#[cfg(target_os = "linux")]
use micmic::linux_mic;
use micmic::simulated;
use micmic::supervisor::{
    Hooks, mic_devs, mtime, name_old_mics, real_inputs, reselect, settle_mics, supervise,
};
use micmic::{
    adaptive, analyze, autostart, check, devices, doctor, draft, dsp, engine, options, profile, service,
    store, take, text, win_mic,
};
use std::io::{IsTerminal, Write};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use store::Store;

use devices::{find, inputs, is_virtual, outputs};

/// Pick the clearest of several mics, level and clean the voice, send it to a virtual mic.
///
/// Start with `micmic` alone in a terminal: tune your voice, pick the profile, mic
/// and output, save & run in the background, start at login. The commands below do
/// the same one step at a time.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// For screen readers: numbered menus and plain lines, nothing redrawn, levels
    /// in words. Setting MICMIC_PLAIN=1 does the same every time.
    #[arg(long, global = true)]
    plain: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// List audio devices; virtual cables are marked.
    Devices,
    /// Run: read the mics, tune the voice, send it to the virtual mic. Ctrl-C stops.
    /// For every day, `micmic start` runs it in the background.
    Run {
        /// Mic names (substring match). Repeat or comma-separate. Default: the saved
        /// selection, or every real input device the first time.
        #[arg(long, short, value_delimiter = ',')]
        mics: Vec<String>,
        /// Output device (substring). Default: the saved one, or the MicMic virtual mic.
        #[arg(long, short)]
        out: Option<String>,
        /// Use this profile on the mixed mic (name or id) before starting.
        #[arg(long, short)]
        profile: Option<String>,
        /// Start with the output silent; `micmic unmute` turns it on.
        #[arg(long)]
        muted: bool,
        /// No live level line.
        #[arg(long, short)]
        quiet: bool,
        /// Run without a terminal (what `micmic start` and start at login use): no
        /// keys, no meter, messages to micmic.log in the config folder, never to
        /// speakers or headphones. Only one micmic feeds the virtual mic.
        #[arg(long)]
        background: bool,
    },
    /// Run micmic in the background with the saved setup (if it is not running yet).
    Start,
    /// Stop the micmic that runs in the background (or in another terminal).
    Stop,
    /// Is micmic running, with what output, mic and profile. Exit code 0 when it
    /// runs, 3 when it does not.
    Status,
    /// Is everything in place: virtual mic, mic, start at login, the running micmic.
    /// Changes nothing; exit code 1 when something fails.
    Check,
    /// Show the setup and the voice settings of the mixed mic, or of one mic.
    Show {
        /// A mic's own settings instead of the mixed mic's.
        #[arg(long, short)]
        mic: Option<String>,
        /// Also list EQ bands that are off and unmoved emphasis centres.
        #[arg(long)]
        all: bool,
    },
    /// Change voice settings: KEY=VALUE ... (keys: `micmic options`). Applies live.
    Set {
        /// Change this mic's own settings instead of the mixed mic's.
        #[arg(long, short)]
        mic: Option<String>,
        #[arg(required = true, value_name = "KEY=VALUE")]
        pairs: Vec<String>,
    },
    /// Change mixing and devices: mics=A,B mode=auto|fixed|overlay fixed=MIC out=NAME|auto.
    /// With --mic: that mic's on, gain_db, delay_ms, notches. No pairs: show them.
    Setup {
        #[arg(long, short)]
        mic: Option<String>,
        #[arg(value_name = "KEY=VALUE")]
        pairs: Vec<String>,
    },
    /// Every setting, its range and what it changes.
    Options {
        /// Only settings whose name or description has this, e.g. `deess` or `hum`.
        filter: Option<String>,
    },
    /// Silence the output of a running micmic (the mics keep being measured).
    Mute,
    /// Turn the output of a running micmic back on.
    Unmute,
    /// Hear the mics without any processing, to compare (settings are kept). No
    /// argument switches; Enter in the `micmic run` window does the same.
    Bypass {
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
    },
    /// Start micmic in the background when you log in (`run --background`), or stop
    /// doing so. `on` also starts it now. No argument says whether it is on.
    Autostart {
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
    },
    /// Windows: name VB-Cable's mic "MicMic" and disable its unused 16-channel
    /// device. Windows asks for administrator rights.
    VirtualMic {
        /// Give the devices their own names back and enable them.
        #[arg(long)]
        undo: bool,
        /// Set when micmic has already asked for administrator rights.
        #[arg(long, hide = true)]
        elevated: bool,
    },
    /// Profiles: named voice settings you can switch between and share.
    Profile {
        #[command(subcommand)]
        cmd: cli::ProfileCmd,
    },
    /// Learn from your calls and suggest a better profile (off until `adaptive on`).
    Adaptive {
        #[command(subcommand)]
        cmd: adaptive::AdaptiveCmd,
    },
    /// Guided tuning: check your level, read lines one at a time, hear the tested proposal
    /// against what goes out now, apply it (or copy a prompt for any AI chat).
    Doctor {
        /// Tune only this mic's own settings (asks when not given).
        #[arg(long, short)]
        mic: Option<String>,
        /// Headphones to listen on (default: the system output).
        #[arg(long)]
        phones: Option<String>,
        /// Put back what the last applied proposal replaced.
        #[arg(long)]
        undo: bool,
    },
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn real_main() -> Res<()> {
    let _ = service::SAY.set(keys::say);
    let host = devices::host();
    let store = Store::default_location();
    let Cli { plain, cmd } = Cli::parse();
    plain::init(plain);
    // Before anything lists devices: make the virtual mic (it may offer an install,
    // so before a screen takes over the terminal).
    #[cfg(target_os = "macos")]
    {
        let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
        let wants_mic = match &cmd {
            None => terminal,
            Some(Cmd::Run { .. } | Cmd::Start) => true,
            _ => false,
        };
        if wants_mic && let Err(e) = mac_mic::ensure(terminal) {
            service::note(&e);
        }
    }
    let Some(cmd) = cmd else {
        // Plain menus are lines in and lines out, so they need no terminal.
        if plain::on() || (std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
            return home::run(&host, &store);
        }
        use clap::CommandFactory;
        Cli::command().print_help()?;
        println!();
        return Ok(());
    };
    match cmd {
        Cmd::Devices => {
            let tag = |n: &str| if is_virtual(n) { "   [virtual]" } else { "" };
            println!("Inputs:");
            for (n, _) in inputs(&host) {
                let software = if devices::is_software_mic(&n) {
                    "   [software, already processed]"
                } else {
                    ""
                };
                println!("  {n}{}{software}", tag(&n));
            }
            println!("Outputs:");
            for (n, _) in outputs(&host) {
                println!("  {n}{}", tag(&n));
            }
            Ok(())
        }
        Cmd::Show { mic, all } => {
            // Only looks: a mic not set up yet is shown, not written to config.json.
            let mut c = store.load_control();
            if let Some(q) = &mic {
                add_mic(&host, &mut c, q);
            }
            cli::show(&store, &c, mic.as_deref(), all)
        }
        Cmd::Set { mic, pairs } => {
            known_mic(&host, &store, mic.as_deref())?;
            cli::set(&store, mic.as_deref(), &pairs)
        }
        Cmd::Setup { mic, pairs } => {
            known_mic(&host, &store, mic.as_deref())?;
            cli::setup(&host, &store, mic.as_deref(), &pairs)
        }
        Cmd::Options { filter } => cli::options(filter.as_deref()),
        Cmd::Mute => cli::mute(&store, true),
        Cmd::Unmute => cli::mute(&store, false),
        Cmd::Bypass { state } => cli::bypass(&store, state.map(|s| s == "on")),
        Cmd::Start => service::start_cmd(&store),
        Cmd::Stop => service::stop_cmd(&store),
        Cmd::Status => {
            if !service::status_cmd(&store) {
                std::process::exit(3);
            }
            Ok(())
        }
        Cmd::Check => check::cmd(&host, &store),
        Cmd::Autostart { state } => autostart::autostart(&store, state.map(|s| s == "on")),
        Cmd::VirtualMic { undo, elevated } => win_mic::run(undo, elevated),
        Cmd::Profile { cmd } => {
            if let cli::ProfileCmd::Use { mic, .. } | cli::ProfileCmd::Save { mic, .. } = &cmd {
                known_mic(&host, &store, mic.as_deref())?;
            }
            cli::profile(&store, cmd)
        }
        Cmd::Adaptive { cmd } => adaptive::run(&store, cmd),
        Cmd::Doctor { undo: true, .. } => doctor_cli::undo_cmd(&store),
        Cmd::Doctor { mic, phones, .. } => doctor_cli::run(
            &host,
            &store,
            doctor_cli::Opts {
                mic: mic.as_deref(),
                phones: phones.as_deref(),
            },
        ),
        Cmd::Run {
            mics,
            out,
            profile,
            muted,
            quiet,
            background,
        } => {
            if background {
                #[cfg(windows)]
                leave_own_console();
                service::log_to_file(&store);
            }
            let mut control = match store.read_control() {
                Ok(c) => c,
                // At login: run with the defaults (nothing is saved over the file).
                Err(e) if background => {
                    service::note(&e);
                    engine::Control::default()
                }
                Err(e) => return Err(e.into()),
            };
            if let Some(q) = profile {
                let id = cli::resolve(&store, &q)?;
                store.load(&id)?.apply(&mut control);
                control.profile = id;
            }
            if !mics.is_empty() {
                let ins = inputs(&host);
                let mut names = Vec::new();
                for q in &mics {
                    let (n, _) =
                        find(&ins, q).ok_or_else(|| format!("no mic matches {q:?}; run `micmic devices`"))?;
                    if !names.contains(n) {
                        names.push(n.clone());
                    }
                }
                // v0.1 listed matched mics in device order; name old settings the same way.
                let in_device_order: Vec<String> = ins
                    .iter()
                    .map(|(n, _)| n.clone())
                    .filter(|n| names.contains(n))
                    .collect();
                name_old_mics(&mut control.mics, &in_device_order);
                control.mics = reselect(&control.mics, &names);
            } else {
                settle_mics(&mut control, &real_inputs(&host));
            }
            // A virtual cable is saved as the output; headphones or speakers are for
            // this run only (listening to yourself), so a plain `micmic run` goes
            // back to the virtual mic.
            let mut monitor = None;
            if let Some(q) = &out {
                if q == "auto" {
                    control.out = String::new();
                } else {
                    let outs = outputs(&host);
                    let name = find(&outs, q)
                        .ok_or_else(|| format!("no output matches {q:?}; see `micmic devices`"))?
                        .0
                        .clone();
                    // Only a cable call apps can pick is saved (an aggregate device
                    // may hold speakers, so it is for this run only too).
                    if devices::is_cable(&name) {
                        control.out = name;
                    } else {
                        monitor = Some(name);
                    }
                }
            }
            if background && let Some(m) = monitor.take() {
                service::note(&format!(
                    "Not playing to {m}: a background run feeds the virtual mic only."
                ));
            }
            let feeds = background || service::feeds_callers(&control.out, monitor.is_some());
            let now = service::now();
            if let Err(e) = service::may_run(service::status(&store).as_ref(), now, std::process::id(), feeds)
            {
                if background {
                    // Nothing to do; exit 0 so start at login does not try again.
                    service::note(&e);
                    std::process::exit(0);
                }
                return Err(e.into());
            }
            control.fixed = control.fixed.min(control.mics.len().saturating_sub(1));
            // Only `--muted` changes it: a plain run (or the one at login) keeps what
            // `micmic mute` saved.
            if muted {
                control.muted = true;
            }
            if let Err(e) = store.save_control(&control) {
                service::note(&e);
            }
            if background && let Some(why) = service::background_out(&control.out) {
                service::note(&why);
                control.out.clear();
            }
            if let Some(m) = &monitor {
                control.out = m.clone();
            }

            let tty_in = std::io::stdin().is_terminal();
            let tty_out = std::io::stdout().is_terminal();
            // In a terminal: the panel, redrawn in place. Else (or --quiet) lines.
            let quiet = quiet || plain::on();
            let panel = !background && !quiet && tty_in && tty_out;
            // What to say before running: printed, or on the panel (which shows
            // where the sound goes on its own), or to the log.
            let mut notice = Vec::new();
            #[cfg(target_os = "linux")]
            if control.out.is_empty() {
                match linux_mic::ensure() {
                    Ok(()) => {
                        micmic::supervisor::LINUX_MICMIC.store(true, std::sync::atomic::Ordering::Relaxed)
                    }
                    Err(e) => notice.push(e.to_string()),
                }
            }
            if !panel {
                if let Some(m) = &monitor {
                    notice.push(format!(
                        "Playing to {m} for this run only, to hear yourself: callers do not get this.\n\
                         `micmic run` alone sends to the virtual mic again."
                    ));
                } else if !service::feeds_callers(&control.out, false) {
                    notice.push(format!(
                        "Output {:?} is not a virtual mic: you hear yourself and callers get nothing.\n\
                         Send to the virtual mic: micmic run --out auto",
                        control.out
                    ));
                }
            }
            let notice = notice.join("\n");
            if !panel && !notice.is_empty() {
                service::note(&notice);
            }
            let playing = !control.muted;
            let shared = Shared::new(control, playing);
            if !background && !panel && feeds {
                println!(
                    "Pick \"MicMic\" (or your virtual cable) as the microphone in your call app.\n\
                     Change settings live from another terminal: `micmic set`, `micmic profile use`. Ctrl-C stops.\n\
                     Every day: `micmic start` runs it in the background instead."
                );
            }
            let live = Arc::new(service::Live {
                monitor: std::sync::Mutex::new(monitor),
                ..Default::default()
            });
            if panel {
                let (keys, l, s) = (store.clone(), live.clone(), shared.clone());
                std::thread::spawn(move || home::run_panel(keys, l, s, notice));
            } else if !background && tty_in {
                let (keys, l) = (store.clone(), live.clone());
                std::thread::spawn(move || cli::live_keys(keys, l));
            }
            if background {
                adaptive::spawn(store.clone(), shared.clone());
            }
            let meter = !panel && !quiet && !background && tty_out;
            supervise(
                &host,
                &shared,
                &store,
                &live,
                Hooks {
                    meter: meter.then_some(print_meter as fn(&Shared)),
                    on_exit: home::restore,
                },
                background,
            )
        }
    }
}

/// Windows opens a console window for micmic when it starts at login (the Run key),
/// and closing that window would end it. Detach when no other process shares the
/// console; a terminal the run was typed in is left alone.
#[cfg(windows)]
fn leave_own_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleProcessList(ids: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }
    let mut ids = [0u32; 2];
    // SAFETY: `ids` holds the two entries asked for.
    unsafe {
        if GetConsoleProcessList(ids.as_mut_ptr(), 2) == 1 {
            FreeConsole();
        }
    }
}

/// One line, rewritten in place: which mic is in use, its level, the output level.
fn print_meter(shared: &Shared) {
    let Ok(s) = shared.snapshot.read() else { return };
    let Some(m) = s.mics.get(s.active) else { return };
    let mut name: String = m.name.chars().take(28).collect();
    if s.blend {
        name = "overlay".into();
    }
    let muted = if shared.playback.load(Ordering::Relaxed) {
        ""
    } else {
        "  MUTED"
    };
    let bypass = if shared.control().bypass {
        "  BYPASS: raw mic"
    } else {
        ""
    };
    print!(
        "\r\x1b[2K{name}: {:>4.0} dBFS, {:>3.0} dB above noise -> out {:>4.0} dBFS{muted}{bypass}",
        m.level_db.max(-99.0),
        m.snr_db,
        s.chain.level_db.max(-99.0),
    );
    let _ = std::io::stdout().flush();
}

/// Make `--mic NAME` work for any connected mic: settle the mics, and add a connected
/// mic that is not chosen yet, out of the mix, so its own settings can be tuned.
fn known_mic(host: &cpal::Host, store: &Store, mic: Option<&str>) -> Res<()> {
    let Some(q) = mic else { return Ok(()) };
    let mut c = store.load_control();
    let (changed, added) = add_mic(host, &mut c, q);
    if let Some(name) = added {
        eprintln!("Added {name} to micmic, out of the mix (`micmic setup mics=...` mixes it).");
    }
    if changed {
        store.save_control(&c)?;
    }
    Ok(())
}

/// Settle the mics of `c` and add the connected mic `q` names, if it is not set up.
/// Returns whether `c` changed, and the mic added.
fn add_mic(host: &cpal::Host, c: &mut engine::Control, q: &str) -> (bool, Option<String>) {
    let real = real_inputs(host);
    let changed = settle_mics(c, &real);
    if cli::layer(c, Some(q)).is_err() && c.mics.len() < MAX_MICS {
        let ql = q.to_lowercase();
        let hits: Vec<&String> = match real.iter().find(|n| n.as_str() == q) {
            Some(n) => vec![n],
            None => real.iter().filter(|n| n.to_lowercase().contains(&ql)).collect(),
        };
        if let [name] = hits[..] {
            c.mics.push(MicCfg {
                name: name.clone(),
                on: false,
                ..Default::default()
            });
            return (true, Some(name.clone()));
        }
    }
    (changed, None)
}
