//! Every setting the CLI can change, with its range and what it does. Printed by
//! `micmic options` and put into the doctor's AI prompt, so both stay in step.

/// (key, range, meaning). Keys are dotted paths into a layer's settings.
pub const VOICE: &[(&str, &str, &str)] = &[
    (
        "input_gain_db",
        "-24..24 dB",
        "Mic sensitivity: gain before everything else, noise included. Aim for speech peaks around -12 to -6 dBFS. It cannot undo a mic that clips.",
    ),
    (
        "hpf_hz",
        "20..300 Hz",
        "Removes rumble below this frequency: desk bumps, traffic, air conditioning, the boom of a close mic. 80-100 suits most voices; higher sounds thinner.",
    ),
    (
        "depop.on",
        "true|false",
        "De-popper: turns the lows down only during 'p' and 'b' air blasts.",
    ),
    (
        "depop.thresh_db",
        "-30..0 dB",
        "Share of energy under 100 Hz that counts as a blast. Lower acts more often and can thin a deep voice.",
    ),
    ("depop.max_db", "0..24 dB", "Most it turns a blast down."),
    (
        "denoise.mode",
        "off|rnnoise|spectral",
        "Noise suppression. rnnoise: learned, removes most noise (fans, keyboard). spectral: gentle, for steady hiss and hum.",
    ),
    (
        "denoise.amount",
        "0..100 %",
        "How much noise the suppressor takes out. Lower keeps some room sound and avoids a watery voice.",
    ),
    (
        "gate_margin_db",
        "0..30 dB",
        "How far above the room noise a sound must be to count as speech. Higher quiets more between words but can swallow soft word endings.",
    ),
    (
        "min_speech_db",
        "-80..-20 dBFS",
        "Anything quieter never counts as speech. Stops the auto-level boosting an idle mic.",
    ),
    (
        "gate_depth_db",
        "0..40 dB",
        "How far pauses are turned down. 10-15 hides room noise; 30+ is close to a hard gate and can sound choppy.",
    ),
    (
        "expander_ratio",
        "1..20",
        "How quickly sound below the speech threshold fades. 1 = off, 2-4 gentle, 10 acts like a gate.",
    ),
    (
        "target_db",
        "-40..-6 dBFS",
        "Speech level the auto-level aims at (average while you talk). -20 suits calls and games, whose apps level again; -16 matches podcast loudness (AES TD1008); below -26 is quieter than phone level (ITU-T P.56).",
    ),
    (
        "max_gain_db",
        "0..40 dB",
        "Most the auto-level may lift a quiet voice. More reaches soft speech and far mics, but also lifts room noise. 0 = never lift.",
    ),
    (
        "max_cut_db",
        "0..30 dB",
        "Most the auto-level may turn a loud voice down (close mic, shouting, mic gain set high). 0 = never turn down. It cannot undo a mic that clips: lower the mic's input volume in system settings for that.",
    ),
    (
        "comp_thresh_db",
        "-40..0 dBFS",
        "Level where the compressor starts turning loud parts down. Lower evens out more.",
    ),
    (
        "comp_ratio",
        "1..20",
        "How hard loud parts are turned down. 2-3 natural; 6+ squashed but very even.",
    ),
    (
        "comp_knee_db",
        "0..12 dB",
        "How gradually compression starts. Wider is softer.",
    ),
    (
        "comp_attack_ms",
        "1..100 ms",
        "How fast the compressor reacts. Very fast dulls consonants; 5-15 suits speech.",
    ),
    (
        "comp_release_ms",
        "20..1000 ms",
        "How fast it lets go. Short can pump; 100-250 suits speech.",
    ),
    (
        "macros.warmth.gain_db",
        "-12..12 dB",
        "Warmth (~180 Hz): chest and body. Up sounds fuller and closer; too much is boomy.",
    ),
    (
        "macros.mud.gain_db",
        "-12..12 dB",
        "Mud (~300 Hz): low-mid thickness that clouds voices in small rooms. Cutting it is the quickest way to sound clearer.",
    ),
    (
        "macros.boxy.gain_db",
        "-12..12 dB",
        "Boxiness (~550 Hz): the cardboard-box sound of a small room or cheap mic. Cut to sound more open.",
    ),
    (
        "macros.nasal.gain_db",
        "-12..12 dB",
        "Nasal (~1 kHz): honk and telephone quality. Cut if you sound pinched.",
    ),
    (
        "macros.presence.gain_db",
        "-12..12 dB",
        "Presence (~3.5 kHz): consonants and intelligibility. Up is more forward; too much is harsh.",
    ),
    (
        "macros.air.gain_db",
        "-12..12 dB",
        "Air (~10 kHz shelf): brightness and breath. Many call apps cut above 8 kHz.",
    ),
    (
        "macros.<name>.freq_hz",
        "40..16000 Hz",
        "Move an emphasis control's centre, e.g. warmth lower for a deep voice.",
    ),
    (
        "eq.<0-7>.on",
        "true|false",
        "Eight free EQ bands, off by default. Set on, kind, freq_hz, gain_db, q.",
    ),
    (
        "eq.<0-7>.kind",
        "peak|low_shelf|high_shelf|high_pass|low_pass|notch",
        "Band shape.",
    ),
    ("eq.<0-7>.freq_hz", "20..20000 Hz", "Band centre or corner."),
    ("eq.<0-7>.gain_db", "-24..18 dB", "Band gain (peak and shelves)."),
    (
        "eq.<0-7>.q",
        "0.1..30",
        "Band width: higher is narrower. 1 is broad, 10+ surgical.",
    ),
    (
        "deess.on",
        "true|false",
        "De-esser: turns harsh 's' and 'sh' down only when they happen.",
    ),
    (
        "deess.freq_hz",
        "3000..12000 Hz",
        "Where sibilance sits, usually 5-8 kHz.",
    ),
    (
        "deess.thresh_db",
        "-40..0 dB",
        "How easily it acts. Too low makes you sound lispy.",
    ),
    (
        "deess.max_db",
        "0..20 dB",
        "Most it turns sibilance down. 6-8 tames most voices.",
    ),
    (
        "fx.pitch_st",
        "-12..12 semitones",
        "Voice effect: pitch up or down. 0 = off. Adds about 20 ms of delay.",
    ),
    (
        "fx.formant_st",
        "-6..6 semitones",
        "Voice effect: voice size. Down sounds bigger, up smaller. 0 = off.",
    ),
    ("fx.reverb_pct", "0..100 %", "Voice effect: room reverb. 0 = off."),
    ("fx.echo_pct", "0..100 %", "Voice effect: echo loudness. 0 = off."),
    ("fx.echo_ms", "20..1000 ms", "Time between echoes."),
    (
        "output_gain_db",
        "-24..12 dB",
        "Final volume after all processing; the limiter still holds the ceiling.",
    ),
    (
        "ceiling_db",
        "-12..0 dBFS",
        "Highest peak allowed out. -1.5 is safe for calls.",
    ),
];

/// Keys of `micmic setup` (mixing and devices).
pub const SETUP: &[(&str, &str, &str)] = &[
    (
        "mode",
        "auto|fixed|overlay",
        "auto: use the clearest mic. fixed: always the mic named by `fixed`. overlay: sum the mics with their delay and gain.",
    ),
    ("fixed", "mic name", "The mic used in fixed mode."),
    ("mics", "A,B", "The mics micmic reads, by name or part of it."),
    (
        "monitor_db",
        "-30..0 dB",
        "How loud you hear yourself on headphones. Callers are not affected.",
    ),
    (
        "out",
        "output name|auto",
        "Where the voice goes. auto: the MicMic virtual mic, or another virtual cable.",
    ),
];

/// Keys of `micmic setup --mic NAME`.
pub const MIC: &[(&str, &str, &str)] = &[
    (
        "on",
        "true|false",
        "In the mix: auto mode only picks mics that are on; overlay only sums them.",
    ),
    ("gain_db", "-30..10 dB", "Level of this mic in overlay mode."),
    (
        "delay_ms",
        "0..250 ms",
        "Delay of this mic in overlay mode, to line up mics at different distances.",
    ),
    (
        "notches.<0-1>.on",
        "true|false",
        "Two notch filters on this mic before mixing, for hum or a whine.",
    ),
    (
        "notches.<0-1>.freq_hz",
        "20..20000 Hz",
        "Notch frequency, e.g. 50 or 60 for mains hum.",
    ),
    ("notches.<0-1>.q", "0.3..30", "Notch width: higher is narrower."),
];

/// `micmic adaptive`: not keys for `set`, but settings all the same.
pub const ADAPTIVE: &[(&str, &str, &str)] = &[
    (
        "adaptive",
        "on|off",
        "Off by default. On: the background run measures your voice (numbers only, no audio kept) and suggests a profile named Adaptive. `micmic adaptive on`.",
    ),
    (
        "adaptive use",
        "suggest|always",
        "suggest (default): applied only by `micmic adaptive accept`. always: followed in small steps while the layer uses that profile.",
    ),
];

/// The voice chain in signal order, one line.
pub const CHAIN: &str = "input gain -> high-pass (hpf_hz) -> de-popper (depop) -> noise suppression (denoise) -> EQ cuts -> expander (gate_*, expander_ratio) -> auto-level (target_db, max_gain_db, max_cut_db) -> compressor (comp_*) -> EQ boosts (macros, eq) -> de-esser (deess) -> effects (fx) -> output level (output_gain_db) -> limiter (ceiling_db)";

/// The rows whose key or meaning has `filter` (any case); all without one.
pub fn matching<'a>(
    rows: &[(&'a str, &'a str, &'a str)],
    filter: Option<&str>,
) -> Vec<(&'a str, &'a str, &'a str)> {
    let q = filter.unwrap_or_default().to_lowercase();
    rows.iter()
        .filter(|r| r.0.to_lowercase().contains(&q) || r.2.to_lowercase().contains(&q))
        .copied()
        .collect()
}

/// A table for the terminal: key, range, meaning. A range too long for its column
/// puts the meaning on the next line.
pub fn table(rows: &[(&str, &str, &str)]) -> String {
    const MAX_RANGE: usize = 24;
    let w = rows.iter().map(|r| r.0.len()).max().unwrap_or(0);
    let wr = rows
        .iter()
        .map(|r| r.1.len())
        .filter(|n| *n <= MAX_RANGE)
        .max()
        .unwrap_or(0);
    rows.iter()
        .map(|(k, r, m)| {
            if r.len() <= MAX_RANGE {
                format!("  {k:<w$}  {r:<wr$}  {m}\n")
            } else {
                format!("  {k:<w$}  {r}\n  {:w$}  {:wr$}  {m}\n", "", "")
            }
        })
        .collect()
}
