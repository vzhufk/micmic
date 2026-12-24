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

/// Make sure MicMic exists. Call before any other thread starts (it sets an env var).
pub fn ensure() -> Result<(), String> {
    let sinks = pactl(&["list", "short", "sinks"])
        .ok_or("pactl not found: install pipewire-pulse or pulseaudio-utils to get the MicMic mic")?;
    if !listed(&sinks, SINK) {
        pactl(&[
            "load-module",
            "module-null-sink",
            &format!("sink_name={SINK}"),
            "sink_properties=device.description=MicMic-output",
            "channel_map=mono",
        ])
        .ok_or("could not create the MicMic output")?;
    }
    let sources = pactl(&["list", "short", "sources"]).unwrap_or_default();
    if !listed(&sources, SOURCE) {
        pactl(&[
            "load-module",
            "module-remap-source",
            &format!("master={SINK}.monitor"),
            &format!("source_name={SOURCE}"),
            "source_properties=device.description=MicMic",
            "channel_map=mono",
        ])
        .ok_or("could not create the MicMic mic")?;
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
    fn the_sound_server_device_is_chosen() {
        let outs: Vec<(String, ())> = ["hw:CARD=PCH", "default", "pipewire"]
            .iter()
            .map(|n| (n.to_string(), ()))
            .collect();
        assert_eq!(output(&outs).map(|o| o.0.as_str()), Some("pipewire"));
    }
}
