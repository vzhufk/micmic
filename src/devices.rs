//! Device names, lookup and listing.

use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{Device, DeviceType, Host, InterfaceType};

/// The virtual mic micmic is meant to feed (see `scripts/` and `linux_mic.rs`).
pub const MICMIC: &str = "MicMic";
/// The name of the virtual mic micmic makes on macOS (`mac_mic`).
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

/// The system's audio (in the end-to-end tests, the simulated one).
pub fn host() -> Host {
    #[cfg(debug_assertions)]
    if let Some(h) = crate::sim::host() {
        return h;
    }
    cpal::default_host()
}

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

/// Apps that clean a mic and offer the result as another one. They stay usable as
/// mics; this only tells them apart from hardware.
const SOFTWARE_MICS: [&str; 5] = ["nvidia broadcast", "rtx voice", "sonar", "krisp", "voicemod"];

pub fn is_software_mic(name: &str) -> bool {
    let n = name.to_lowercase();
    SOFTWARE_MICS.iter().any(|s| n.contains(s))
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

/// The BlackHole builds `mac_mic` wraps in `VIRTUAL_DEVICE`, in the order it tries them.
const WRAPPED: [&str; 2] = ["BlackHole 2ch", "BlackHole 16ch"];

/// The BlackHole that `VIRTUAL_DEVICE` stands for, when that device is there.
pub fn wrapped(names: &[String]) -> Option<&'static str> {
    let has = |w: &str| names.iter().any(|n| n == w);
    WRAPPED.into_iter().find(|w| has(VIRTUAL_DEVICE) && has(w))
}

/// The microphone to pick in a call app when micmic plays to `output`; every screen
/// and message names it through here. `names`: the devices there are.
pub fn call_mic(output: &str, names: &[String]) -> String {
    if !is_virtual(output) {
        // Linux plays to the sound server, which routes to the MicMic it made.
        return MICMIC.into();
    }
    if wrapped(names) == Some(output) {
        return VIRTUAL_DEVICE.into();
    }
    let l = output.to_lowercase();
    if !(l.contains("cable") || l.contains("voicemeeter")) || !output.contains("Input") {
        return output.into();
    }
    // VB-Cable's recording end, renamed by `micmic virtual-mic`.
    if let Some(driver) = output.strip_prefix("CABLE Input") {
        let renamed = format!("{MICMIC}{driver}");
        if names.contains(&renamed) {
            return renamed;
        }
    }
    output.replacen("Input", "Output", 1)
}

/// Every device name, inputs and outputs (for `call_mic`).
pub fn names(host: &Host) -> Vec<String> {
    let all = inputs(host).into_iter().chain(outputs(host));
    all.map(|(n, _)| n).collect()
}

/// Parts of output names that are speakers, or may be: they feed back into the live mics.
/// Systems translate device names, so "speaker" is listed in other languages too.
const LOUD: &[&str] = &[
    "speaker",
    "built-in output",
    "hdmi",
    "displayport",
    "lautsprecher",
    "haut-parleur",
    "altavoc",
    "altavoz",
    "altifalante",
    "alto-falante",
    "altoparlant",
    "luidspreker",
    "högtalare",
    "højtt",
    "højtal",
    "høyttal",
    "kaiutin",
    "kaiutti",
    "głośnik",
    "reproduktor",
    "hangszóró",
    "difuzo",
    "zvučni",
    "zvočni",
    "hoparlör",
    "ηχεί",
    "динамик",
    "динаміки",
    "колонк",
    "гучномов",
    "високоговорител",
    "тонколон",
    "スピーカ",
    "扬声器",
    "揚聲器",
    "喇叭",
    "스피커",
    "مكبر",
    "רמקול",
];
/// Generic Linux outputs (ALSA and sound-server defaults): whatever the system plays
/// to, often speakers. Matched as the whole name or its start before ':'.
const GENERIC: [&str; 4] = ["default", "sysdefault", "pulse", "pipewire"];

/// Outputs to listen on yourself: not virtual, not a speaker or screen (they feed
/// back into the live mics), not a generic system output that may be speakers.
/// `worn` names (see `worn`) are listed whatever they are called, after the others.
pub fn headphones(outs: &[String], worn: &[String]) -> Vec<String> {
    let named = |n: &String| {
        let l = n.to_lowercase();
        let head = l.split(':').next().unwrap_or_default().trim();
        !LOUD.iter().any(|x| l.contains(x)) && !GENERIC.contains(&head)
    };
    let real = outs.iter().filter(|n| !is_virtual(n));
    let sure = real.clone().filter(|n| named(n));
    let other = real.filter(|n| !named(n) && worn.contains(n));
    sure.chain(other).cloned().collect()
}

/// The real outputs that are not `headphones`: listening there can feed back.
pub fn speakers(outs: &[String], headphones: &[String]) -> Vec<String> {
    outs.iter()
        .filter(|n| !is_virtual(n) && !headphones.contains(n))
        .cloned()
        .collect()
}

/// Windows calls most USB and Bluetooth headsets "Speakers (...)", so there the
/// device's kind and connection count too, not only its name.
pub fn worn(outs: &[(String, Device)]) -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    outs.iter()
        .filter(|(_, d)| {
            d.description()
                .is_ok_and(|x| may_be_worn(x.device_type(), x.interface_type()))
        })
        .map(|(n, _)| n.clone())
        .collect()
}

fn may_be_worn(kind: DeviceType, link: InterfaceType) -> bool {
    matches!(
        kind,
        DeviceType::Headphones | DeviceType::Headset | DeviceType::Handset
    ) || matches!(link, InterfaceType::Usb | InterfaceType::Bluetooth)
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

/// The output the system plays to, by name.
pub fn default_output(host: &Host) -> Option<String> {
    host.default_output_device().map(|d| name_of(&d))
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
    fn software_mics_are_told_apart_but_still_read() {
        for n in [
            "Microphone (NVIDIA Broadcast)",
            "SteelSeries Sonar - Microphone (SteelSeries Sonar Virtual Audio Device)",
            "krisp microphone",
        ] {
            assert!(is_software_mic(n) && !is_virtual(n), "{n}");
        }
        assert!(!is_software_mic("Microphone (USB Audio Device)"));
    }

    #[test]
    fn the_mic_to_pick_has_one_name() {
        let call = |out: &str, names: &[&str]| {
            call_mic(out, &names.iter().map(|n| n.to_string()).collect::<Vec<_>>())
        };
        // macOS: BlackHole and the device micmic made over it are one mic to pick.
        let mac = ["BlackHole 2ch", "BlackHole 16ch", VIRTUAL_DEVICE];
        assert_eq!(call("BlackHole 2ch", &mac), VIRTUAL_DEVICE);
        assert_eq!(call(VIRTUAL_DEVICE, &mac), VIRTUAL_DEVICE);
        assert_eq!(call("BlackHole 16ch", &mac), "BlackHole 16ch");
        assert_eq!(call("BlackHole 2ch", &["BlackHole 2ch"]), "BlackHole 2ch");
        // Windows: the recording end, under the name it has now.
        let input = "CABLE Input (VB-Audio Virtual Cable)";
        assert_eq!(call(input, &[input]), "CABLE Output (VB-Audio Virtual Cable)");
        let renamed = "MicMic (VB-Audio Virtual Cable)";
        assert_eq!(call(input, &[input, renamed]), renamed);
        // Linux: whatever the sound server's device is called.
        assert_eq!(call("pipewire", &[]), "MicMic");
    }

    #[test]
    fn speakers_in_other_languages_are_not_headphones() {
        let outs: Vec<String> = [
            "Lautsprecher (Realtek Audio)",
            "Динамики (Realtek Audio)",
            "Haut-parleurs (Realtek Audio)",
            "Altavoces (Realtek Audio)",
            "Alto-falantes (Realtek Audio)",
            "Głośniki (Realtek Audio)",
            "MacBook Pro-Lautsprecher",
            "扬声器 (Realtek Audio)",
            "スピーカー (Realtek Audio)",
            "Hoparlör (Realtek Audio)",
            "Kopfhörer (Realtek Audio)",
            "Наушники (Realtek Audio)",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            headphones(&outs, &[]),
            ["Kopfhörer (Realtek Audio)", "Наушники (Realtek Audio)"]
        );
    }

    #[test]
    fn a_windows_usb_headset_named_speakers_is_listed_last() {
        let outs = [
            "Speakers (USB Audio Device)",
            "Speakers (Realtek Audio)",
            "Headphones (Realtek Audio)",
            "CABLE Input (VB-Audio Virtual Cable)",
        ]
        .map(String::from);
        let worn = [outs[0].clone(), outs[3].clone()];
        assert_eq!(
            headphones(&outs, &worn),
            ["Headphones (Realtek Audio)", "Speakers (USB Audio Device)"]
        );
        assert!(may_be_worn(DeviceType::Speaker, InterfaceType::Usb));
        assert!(!may_be_worn(DeviceType::Speaker, InterfaceType::BuiltIn));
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
        assert_eq!(headphones(&outs, &[]), ["External Headphones", "USB Headset"]);
        let loud = speakers(&outs, &headphones(&outs, &[]));
        assert!(loud.iter().all(|n| !is_virtual(n) && !n.contains("Head")));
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
            headphones(&loud, &[]),
            ["Headphones (Realtek Audio)", "Default Headset"],
            "only a whole generic name is left out"
        );
    }
}
