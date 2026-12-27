//! Linux: a virtual mic named MicMic, made with PipeWire (through pipewire-pulse) or
//! PulseAudio, so no driver is needed. A null sink takes what micmic plays, and a
//! source remapped from its monitor is the mic call apps pick: "MicMic".
//!
//! Both are made with `pactl` when micmic starts and the output is automatic. They stay
//! until the sound server restarts (or `pactl unload-module`), and a later start reuses
//! them. micmic sets `PULSE_SINK`, so its own default output plays into the sink.
//!
//! Not yet checked on a Linux machine.

use std::process::Command;

const SINK: &str = "micmic_sink";
const SOURCE: &str = "micmic";

fn pactl(args: &[&str]) -> Option<String> {
    Command::new("pactl")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Does a `pactl list short ...` listing hold an object with this name?
fn listed(list: &str, name: &str) -> bool {
    list.lines().any(|l| l.split('\t').nth(1) == Some(name))
}

/// The `pactl` calls still needed given the sinks and sources listed now, each with
/// what to say when it fails.
fn needed(sinks: &str, sources: &str) -> Vec<(Vec<String>, &'static str)> {
    let module = |kind: &str, args: &[&str]| {
        let mut a = vec!["load-module".to_string(), kind.into()];
        a.extend(args.iter().map(|s| s.to_string()));
        a.push("channel_map=mono".into());
        a
    };
    let mut calls = Vec::new();
    if !listed(sinks, SINK) {
        let name = format!("sink_name={SINK}");
        let args = [&*name, "sink_properties=device.description=MicMic-internal"];
        calls.push((
            module("module-null-sink", &args),
            "could not create the MicMic output",
        ));
    }
    if !listed(sources, SOURCE) {
        let master = format!("master={SINK}.monitor");
        let name = format!("source_name={SOURCE}");
        let args = [&*master, &*name, "source_properties=device.description=MicMic"];
        calls.push((
            module("module-remap-source", &args),
            "could not create the MicMic mic",
        ));
    }
    calls
}

/// Make sure MicMic exists. Call before any other thread starts (it sets an env var).
pub fn ensure() -> Result<(), String> {
    if crate::simulated().is_some() {
        return Ok(());
    }
    let sinks = pactl(&["list", "short", "sinks"])
        .ok_or("pactl not found: install pipewire-pulse or pulseaudio-utils to get the MicMic mic")?;
    let sources = pactl(&["list", "short", "sources"]).unwrap_or_default();
    for (args, failed) in needed(&sinks, &sources) {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        pactl(&args).ok_or(failed)?;
    }
    // SAFETY: called from main before the web, audio and spectrum threads exist.
    unsafe { std::env::set_var("PULSE_SINK", SINK) };
    Ok(())
}

/// The output to open when MicMic was made here: the sound server's own device, which
/// plays into `PULSE_SINK`.
pub fn output<T>(outs: &[(String, T)]) -> Option<&(String, T)> {
    let find = |w: &str| outs.iter().find(|(n, _)| n.to_lowercase().contains(w));
    find("pipewire")
        .or_else(|| find("pulse"))
        .or_else(|| find("default"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_are_matched_by_name_column() {
        let list = "1\tmicmic_sink\tmodule-null-sink.c\ts16le 1ch 48000Hz\tIDLE\n";
        assert!(listed(list, "micmic_sink"));
        assert!(!listed(list, "micmic"));
    }

    #[test]
    fn a_first_run_makes_both_and_a_later_one_nothing() {
        let kinds = |sinks, sources| -> Vec<String> {
            needed(sinks, sources).iter().map(|c| c.0[1].clone()).collect()
        };
        let sink = "1\tmicmic_sink\tmodule-null-sink.c\n";
        let source = "2\tmicmic\tmodule-remap-source.c\n";
        assert_eq!(kinds("", ""), ["module-null-sink", "module-remap-source"]);
        assert_eq!(kinds(sink, ""), ["module-remap-source"]);
        assert!(kinds(sink, source).is_empty());
        let first = &needed("", "")[1].0;
        assert!(first.contains(&"master=micmic_sink.monitor".to_string()));
        assert!(first.contains(&"source_name=micmic".to_string()));
    }

    #[test]
    fn the_sound_server_device_is_chosen() {
        let outs: Vec<(String, ())> = ["hw:CARD=PCH", "default", "pipewire"]
            .iter()
            .map(|n| (n.to_string(), ()))
            .collect();
        assert_eq!(output(&outs).map(|o| o.0.as_str()), Some("pipewire"));
    }
}
