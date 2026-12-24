//! Device names, lookup and listing.

use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{Device, Host};

/// The virtual mic micmic is meant to feed (see `scripts/` and `linux_mic.rs`).
pub const MICMIC: &str = "MicMic";
/// The name of the virtual mic micmic makes on macOS (`mac_mic`).
#[cfg(target_os = "macos")]
pub const VIRTUAL_DEVICE: &str = "MicMic Virtual Device";

const VIRTUAL: [&str; 10] = [
    "teams audio",
    "zoomaudio",
    "soundflower",
    "micmic",
    "blackhole",
    "cable",
    "vb-audio",
    "loopback",
    "voicemeeter",
    "aggregate",
];

pub fn name_of(d: &Device) -> String {
    d.description()
        .map(|x| plain(x.to_string()))
        .unwrap_or_else(|_| "?".into())
}

/// cpal adds "via Aggregate" to aggregate devices; ours goes by the name call apps show.
fn plain(name: String) -> String {
    match name.strip_suffix(" via Aggregate") {
        Some(n) if n.starts_with(MICMIC) => n.into(),
        _ => name,
    }
}

pub fn is_virtual(name: &str) -> bool {
    let n = name.to_lowercase();
    VIRTUAL.iter().any(|v| n.contains(v))
}

/// Virtual devices that call apps can pick as a microphone. The rest of `VIRTUAL`
/// (Teams, Zoom, aggregate devices) are skipped as mics but never fed.
const CABLES: [&str; 6] = [
    "micmic",
    "blackhole",
    "cable",
    "vb-audio",
    "soundflower",
    "voicemeeter",
];

/// A virtual cable a call app can pick as its microphone (the other end of it).
pub fn is_cable(name: &str) -> bool {
    let n = name.to_lowercase();
    CABLES.iter().any(|c| n.contains(c))
}

/// The output "Automatic" uses: a device named MicMic, else the first virtual cable
/// that works as a mic.
pub fn auto_output<T>(outs: &[(String, T)]) -> Option<&(String, T)> {
    let n = MICMIC.to_lowercase();
    outs.iter()
        .find(|(name, _)| name.to_lowercase() == n)
        .or_else(|| outs.iter().find(|(name, _)| name.to_lowercase().contains(&n)))
        .or_else(|| outs.iter().find(|(name, _)| is_cable(name)))
}

/// Parts of output names that are speakers, or may be: they feed back into the live mics.
const LOUD: [&str; 4] = ["speaker", "built-in output", "hdmi", "displayport"];
/// Generic Linux outputs (ALSA and sound-server defaults): whatever the system plays
/// to, often speakers. Matched as the whole name or its start before ':'.
const GENERIC: [&str; 4] = ["default", "sysdefault", "pulse", "pipewire"];

/// Outputs to listen on yourself: not virtual, not a speaker or screen (they feed
/// back into the live mics), not a generic system output that may be speakers.
pub fn headphones(outs: &[String]) -> Vec<String> {
    outs.iter()
        .filter(|n| {
            let l = n.to_lowercase();
            let head = l.split(':').next().unwrap_or_default().trim();
            !is_virtual(n) && !LOUD.iter().any(|x| l.contains(x)) && !GENERIC.contains(&head)
        })
        .cloned()
        .collect()
}

pub fn inputs(host: &Host) -> Vec<(String, Device)> {
    host.input_devices()
        .map(|it| it.map(|d| (name_of(&d), d)).collect())
        .unwrap_or_default()
}

pub fn outputs(host: &Host) -> Vec<(String, Device)> {
    host.output_devices()
        .map(|it| it.map(|d| (name_of(&d), d)).collect())
        .unwrap_or_default()
}

/// Exact name first, then a case-insensitive substring.
pub fn find<'a>(list: &'a [(String, Device)], query: &str) -> Option<&'a (String, Device)> {
    if query.is_empty() {
        return None;
    }
    list.iter().find(|(n, _)| n == query).or_else(|| {
        let q = query.to_lowercase();
        list.iter().find(|(n, _)| n.to_lowercase().contains(&q))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_aggregate_goes_by_its_own_name() {
        let p = |n: &str| plain(n.into());
        assert_eq!(p("MicMic Virtual Device via Aggregate"), "MicMic Virtual Device");
        assert_eq!(p("Studio via Aggregate"), "Studio via Aggregate");
    }

    #[test]
    fn automatic_output_prefers_micmic() {
        let outs = |names: &[&str]| names.iter().map(|n| (n.to_string(), ())).collect::<Vec<_>>();
        let pick = |o: &[(String, ())]| auto_output(o).map(|x| x.0.clone());
        let o = outs(&["Speakers", "BlackHole 2ch", "MicMic"]);
        assert_eq!(pick(&o).as_deref(), Some("MicMic"));
        let o = outs(&["Speakers", "BlackHole 2ch"]);
        assert_eq!(pick(&o).as_deref(), Some("BlackHole 2ch"));
        assert_eq!(pick(&outs(&["Speakers"])), None);
        // Call apps' own devices are not a mic anyone can pick.
        let o = outs(&["Speakers", "Microsoft Teams Audio", "ZoomAudioDevice"]);
        assert_eq!(pick(&o), None);
        let o = outs(&["Microsoft Teams Audio", "CABLE Input (VB-Audio Virtual Cable)"]);
        assert_eq!(pick(&o).as_deref(), Some("CABLE Input (VB-Audio Virtual Cable)"));
        // Our own virtual mic is never offered as a mic to read from.
        assert!(is_virtual("MicMic"));
    }

    #[test]
    fn cables_for_callers_and_headphones_for_you() {
        assert!(is_cable("BlackHole 2ch") && is_cable("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(!is_cable("Microsoft Teams Audio") && !is_cable("Aggregate Device"));
        assert!(!is_cable("External Headphones"));
        let outs: Vec<String> = [
            "External Headphones",
            "Laptop Speakers",
            "BlackHole 2ch",
            "USB Headset",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(headphones(&outs), ["External Headphones", "USB Headset"]);
        let loud: Vec<String> = [
            "Built-in Output",
            "LG UltraFine (HDMI)",
            "DELL U2720Q DisplayPort",
            "default",
            "sysdefault:CARD=PCH",
            "pulse",
            "PipeWire",
            "Aggregate Device",
            "Headphones (Realtek Audio)",
            "Default Headset",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            headphones(&loud),
            ["Headphones (Realtek Audio)", "Default Headset"],
            "only a whole generic name is left out"
        );
    }
}
