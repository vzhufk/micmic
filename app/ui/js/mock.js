// A pretend core for opening screens in a plain browser:
//   ?screen=Name&theme=light|dark&lang=xx&os=macos|windows|linux&problem=E1&fail=command:CODE
// Device names are made up.
const q = new URLSearchParams(location.search);
const want = q.get('screen') || '';

const LANGS = [['en', 'English'], ['uk', 'Українська'], ['ro', 'Română'], ['de', 'Deutsch'], ['fr', 'Français'], ['es', 'Español'],
  ['it', 'Italiano'], ['pt', 'Português'], ['pl', 'Polski'], ['nl', 'Nederlands'], ['cs', 'Čeština']];
const system = () => (LANGS.find(([c]) => navigator.language.startsWith(c)) || LANGS[0])[0];

const ONBOARDING = {
  Language: 'language', Welcome: 'system', InstallMac: 'driver', InstallWin: 'driver', Restart: 'driver', Permission: 'permission',
  Setup: 'mic', SetupMix: 'mic', TuneOffer: 'tune', Login: 'login', Starting: 'login', Ready: 'done', NotFinished: 'mic',
};

// Error screens that belong to onboarding, and to tuning.
const SETUP_ERRORS = ['ENoMic', 'EConfig', 'ERunning', 'ENoBrew', 'EBrewFail', 'ECreate', 'EAdmin', 'ENoCable', 'ERename', 'EPactl', 'EPactlFail',
  'EDenied', 'ESilent', 'EGone', 'ESave', 'ENoStart', 'EWaiting', 'EOutput', 'EMuted', 'EHearsNothing', 'EStale', 'ELoginFail', 'ELoginOff'];
for (const name of SETUP_ERRORS) ONBOARDING[name] = 'mic';

const profile = (id, name, note, kind, best_fit = false) => ({ id, name, note, kind, best_fit });
const BUILTINS = [['Bluetooth headset', 'For narrow headsets'], ['Bright and crisp', 'For muffled voices'], ['Deep-voice tamer', 'Less boom'],
  ['Echoey room', 'Shorter tails'], ['Headset boom', 'Fewer pops'], ['High-voice smoother', 'Softer top'], ['Laptop-mic rescue', 'Less hollow'],
  ['Neutral', 'Light touch'], ['Noisy room', 'Strong clean-up'], ['Podcast', 'Even and bright'], ['Soft-voice lift', 'For quiet speakers'],
  ['Steady level', 'No jumps'], ['Thin-voice fill', 'More body']];

const mic = (name, in_mix, gain_db, delay_ms) => ({ name, present: true, in_mix, gain_db, delay_ms, level_db: -24, peak_db: -10 });

const state = {
  os: q.get('os') || (want === 'InstallWin' ? 'windows' : 'macos'),
  version: '0.0.0-mock',
  language: q.get('lang') || system(),
  languages: LANGS.map(([code, name]) => ({ code, name, flag: code })),
  language_auto: !q.get('lang'),
  setup: { done: !(want in ONBOARDING), step: ONBOARDING[want] || 'done' },
  air: 'on',
  problem: null,
  muted: false,
  mics: [mic('Desk mic', true, 0, 4), mic('Headset', true, -6, 0), mic('Webcam mic', true, -10, 12), mic('Laptop mic', false, 0, 0)],
  mic: 'auto',
  active_mic: 'Desk mic',
  mix_name: 'Desk setup',
  profiles: [
    profile('raw', 'Raw mic', 'No processing', 'raw'),
    profile('builtin:warm-broadcast', 'Warm broadcast', 'Fuller chest, radio style', 'builtin', true),
    profile('builtin:clear-for-calls', 'Clear for calls', 'Cuts through a call', 'builtin', true),
    profile('user:my-own', 'My own', 'Yours', 'user'),
    profile('adaptive', 'Adaptive', 'Adjusts as you talk', 'adaptive'),
    ...BUILTINS.map(([n, note]) => profile(`builtin:${n.toLowerCase().replaceAll(' ', '-')}`, n, note, 'builtin')),
  ],
  profile: 'builtin:warm-broadcast',
  outputs: ['MicMic'],
  output: 'MicMic',
  headphones: ['Headphones', 'Headset'],
  speakers: ['Speakers'],
  phones: null,
  hear: false,
  hear_db: 0,
  dirty: false,
  level_db: -22,
  login: true,
  adaptive: false,
};
// The driver is missing on the screens that come before, or complain about, its install.
state.installed = !['Language', 'Welcome', 'InstallMac', 'InstallWin', 'ENoBrew', 'EPactl'].includes(want);
let saved = structuredClone(state);

if (want === 'ENoMic') Object.assign(state, { active_mic: null, level_db: -100, mics: [] });
const problem = q.get('problem') || (want === 'Problem' ? 'E1' : null);
if (problem) {
  state.problem = { code: problem, detail: 'simulated' };
  state.air = 'waiting';
  if (problem === 'E1') Object.assign(state, { active_mic: null, level_db: -100, mics: [] });
}

const SETTINGS = {
  target_db: -18, gate_depth_db: 12, comp_ratio: 3, hpf_hz: 80,
  eq: [[80, -8], [160, 0], [260, -1.5], [550, 0], [900, 0.5], [1800, 2], [4200, 3], [8500, 1]]
    .map(([freq_hz, gain_db]) => ({ on: true, kind: 'peak', freq_hz, gain_db, q: 1 })),
  deess: { on: true, freq_hz: 6500, thresh_db: -12, max_db: 6 },
  denoise: { mode: 'rnnoise', amount: 70 },
  input_gain_db: 0,
  output_gain_db: 0,
  depop: { on: false, thresh_db: -8, max_db: 12 },
  fx: { pitch_st: 0, formant_st: 0, reverb_pct: 0, echo_pct: 0, echo_ms: 250 },
};
let settings = structuredClone(SETTINGS);
const GHOST = [0.2, 0.34, 0.48, 0.62, 0.69, 0.72, 0.74, 0.74, 0.74, 0.76, 0.74, 0.7, 0.66, 0.62, 0.61, 0.62, 0.65, 0.66, 0.63, 0.56, 0.48, 0.39, 0.3, 0.23];
const EXCESS = [-0.06, -0.06, -0.08, 0, 0, 0.1, 0.27, 0.19, 0.11, 0.01, -0.02, -0.09, -0.1, -0.1, -0.14, -0.2, -0.27, -0.25, -0.29, -0.22, -0.1, -0.08, -0.07, -0.03];
const sound = () => ({ settings: structuredClone(settings), bands: settings.eq.map((b) => ({ hz: b.freq_hz, db: b.gain_db })), ghost: GHOST });

const LINES = [
  ['The birch canoe slid on the smooth planks. Glue the sheet to the dark blue background.', 'vowels and tone'],
  ['She sells six fresh sea shells; it\'s so simple, she says.', '"s" sounds'],
  ['Bob bought a big blue pot, and Peter packed the pepper.', '"p" and "b" · stops by itself when you pause. Any language works.'],
  ['My mum makes lemon jam on Monday mornings.', '"m" and "n"'],
  ['Tell me how your week has been, in your own words.', 'free talk'],
];
const EXTRA_LINE = ['Sister Susie sits and sews soft silk sashes.', 'clearly, not softer than usual'];

let tune = null;
let until = 0;
function makeTune(phase) {
  const done = ['takecheck', 'extra', 'measuring', 'findings', 'proposal', 'applied'].includes(phase);
  return {
    phase,
    level: { db: -22, peak: -9, verdict: 'good' },
    room: { recording: false, seconds_left: 0 },
    lines: LINES.map(([text, hint], i) => ({ text, hint, status: done || (phase === 'lines' && i < 2) ? 'done' : 'todo', seconds: 5.1 - i * 0.4, db: -22 - i, problem: null })),
    current: phase === 'lines' ? 2 : 0,
    issues: [
      { mark: 'todo', title: 'Noise in the quiet start', note: 'Stay silent for the first 3 seconds.', value: '0.8 s of sound' },
      { mark: 'info', title: 'Your voice is a bit quiet', note: "Raise the mic's input level. That sounds cleaner than boosting it later.", value: '-31 dBFS' },
    ],
    extra: [
      { title: '"s", "sh" and "z" sounds', why: 'not sure yet', on: true },
      { title: 'Pops from "p" and "b"', why: 'not sure yet', on: true },
      { title: 'Vowels and overall tone', why: 'clear', on: false },
      { title: '"m", "n" and "ng" sounds', why: 'clear', on: false },
      { title: 'Free talk', why: 'optional', on: false },
    ],
    progress: [
      { title: 'Finding speech and room tone', status: 'ok', note: 'done' },
      { title: 'Trying every profile, yours too', status: 'ok', note: '16 of 16' },
      { title: 'Trying small fixes, one at a time', status: phase === 'measuring' ? 'wait' : 'ok', note: '3 kept' },
      { title: 'Keeping only what really helps', status: phase === 'measuring' ? 'todo' : 'ok', note: '' },
    ],
    stats: { pitch_hz: 118, snr_db: 24, level_db: -22, peak_db: -6 },
    findings: [['OK', 'Level: -22 dBFS while talking, peaks -6 dBFS.'], ['INFO', 'Some background noise: voice 24 dB above the room.'],
      ['FIX', 'Mains hum at 50 Hz in the pauses.'], ['FIX', 'Thick in the low mids.'], ['FIX', 'Muffled in the consonants.'], ['OK', '"s" sounds are comfortable.']]
      .map(([tag, text]) => ({ tag, text })),
    options: [
      { id: 'keep', title: 'Keep what I have now', note: 'Your current settings, nothing changes' },
      { id: 'gentle', title: 'Proposed, gentle', note: 'About half of the changes' },
      { id: 'normal', title: 'Proposed, normal', note: 'Recommended: all the changes below' },
      { id: 'strong', title: 'Proposed, strong', note: 'The same changes, pushed further' },
    ],
    picked: 'normal',
    fixes: [['Notch out the 50 Hz hum', 'hum gone'], ['Cut 2.5 dB at 250 Hz', 'less thick'], ['Lift 3 dB at 3.5 kHz', 'clearer consonants'], ['Noise removal a step stronger', 'room −8 dB']]
      .map(([text, effect]) => ({ text, effect })),
    score_before: 6.8,
    score_after: 2.1,
    start_from: 'Warm broadcast',
    curve_now: [-9, 4, 5, -1, -3, -3, 0, 0, 1, -5, -6],
    curve_proposed: [-12, -5, -1, 0, -1, 0, 1, 5, 6, 1, -1],
  };
}
const PHASE_OF = {
  Level: 'level', Room: 'level', Tune: 'lines', Takecheck: 'takecheck', Extra: 'extra', Measure: 'measuring',
  Findings: 'findings', Compare: 'proposal', Saved: 'applied', AskAI: 'proposal', AICommands: 'proposal', AIProfile: 'proposal',
};
if (PHASE_OF[want]) tune = makeTune(PHASE_OF[want]);

const PROFILE_JSON = '{"format": "micmic-profile", "version": 1, "name": "Calm and clear", "voice": {"hpf_hz": 100}}';
const answer = (text) => {
  const prof = text.includes('micmic-profile');
  if (!prof && !/micmic\s+set/.test(text)) throw { code: 'T6', detail: '' };
  const rows = prof ? [['Low cut', '80 Hz', '100 Hz'], ['EQ at 300 Hz', '0 dB', '-2 dB'], ['EQ at 3.5 kHz', '0 dB', '+3 dB']]
    : [['Low cut', '80 Hz', '90 Hz'], ['Compressor ratio', '3.0', '2.5'], ['Presence', '0 dB', '+2 dB'], ['De-esser threshold', '-12 dB', '-14 dB']];
  return { kind: prof ? 'profile' : 'commands', read: rows.length, changes: rows.map(([label, now, suggested]) => ({ label, now, suggested })) };
};

/** Fill the AI screens when opened directly. */
export const demoAnswer = () => {
  if (want !== 'AICommands' && want !== 'AIProfile') return null;
  const text = want === 'AIProfile' ? PROFILE_JSON : 'micmic set hpf_hz=90 comp_ratio=2.5\nmicmic set macros.presence.gain_db=2\nmicmic set deess.thresh_db=-14';
  return { ...answer(text), text };
};

const checkItems = () => {
  const { installed, permitted } = state;
  const item = (id, status, title, note) => ({ id, status, title, note });
  return [
    item('os', 'ok', 'System', state.os),
    state.mics.length ? item('mic', 'ok', 'Microphone', `${state.mics.length} found`) : item('mic', 'bad', 'Microphone', 'No microphone found'),
    item('headphones', 'ok', 'Headphones', state.headphones[0]),
    item('config', 'ok', 'Settings', 'Readable'),
    item('running', 'ok', 'Other micmic', 'None in the way'),
    installed ? item('driver', 'ok', 'Virtual mic', 'Installed') : item('driver', 'todo', 'Virtual mic', 'brew install --cask blackhole-2ch'),
    permitted ? item('permission', 'ok', 'Microphone access', 'Allowed') : item('permission', 'todo', 'Microphone access', 'Not heard yet'),
  ];
};

const report = () => ({
  problems: [{ title: 'Headset mic is quiet', note: 'Move it closer to your mouth or raise its input level.', action: 'open_sound_settings', action_label: 'Open sound settings' }],
  fine: [['Virtual mic installed', 'MicMic'], ['Microphone permission', 'given'], ['Running in the background', '2 h 14 min'], ['Starts at login', 'on'], ['Audio gaps', '0']]
    .map(([title, note]) => ({ title, note })),
});

const view = () => {
  const s = structuredClone(state);
  const now = Date.now() / 400;
  s.mics.forEach((m, i) => { m.level_db = Math.round(-26 + 6 * Math.sin(now + i * 2) - i * 3); });
  if (s.mics.length) s.level_db = s.mics[0].level_db + 2;
  return s;
};

const draft = (change) => {
  Object.assign(state, change);
  state.dirty = true;
  return view();
};

const COMMANDS = {
  state: view,
  select_mic: ({ value }) => draft({ mic: value, active_mic: value === 'auto' || value === 'mix' ? 'Desk mic' : value }),
  select_profile: ({ value }) => draft({ profile: value }),
  select_output: ({ value }) => draft({ output: value === 'auto' ? 'MicMic' : value }),
  select_phones: ({ value }) => draft({ phones: value }),
  set_mute: ({ on }) => { state.muted = on; if (!on && state.problem?.code === 'F5') state.problem = null; return view(); },
  set_hear: ({ on }) => { state.hear = on; return view(); },
  set_hear_level: ({ db }) => { state.hear_db = db; return view(); },
  save: () => { state.dirty = false; saved = structuredClone(state); return view(); },
  discard: () => { Object.assign(state, structuredClone(saved), { dirty: false }); return view(); },
  start: () => { state.air = 'on'; return view(); },
  mix_set: ({ name, mics }) => {
    mics.forEach((m) => Object.assign(state.mics.find((x) => x.name === m.name) || {}, m));
    return draft({ mix_name: name });
  },
  sound_get: sound,
  sound_set: ({ settings: next }) => { settings = structuredClone(next); state.dirty = true; return sound(); },
  sound_reset: () => { settings = structuredClone(SETTINGS); return sound(); },
  spectrum: () => {
    const now = Date.now() / 300;
    return GHOST.map((g, i) => Math.max(0, Math.min(1, g + EXCESS[i] + 0.03 * Math.sin(now + i))));
  },
  profile_new: ({ name }) => COMMANDS.profile_save({ name }),
  profile_save: ({ name, layer = 'mix' }) => {
    const id = `user:${name.toLowerCase().replace(/[^a-z0-9]+/g, '-')}`;
    state.profiles = [...state.profiles.filter((p) => p.id !== id), profile(id, name, 'Yours', 'user')];
    return draft(layer === 'mix' ? { profile: id } : {});
  },
  profile_import: ({ json }) => COMMANDS.profile_save({ name: String(JSON.parse(json).name || 'Imported') }),
  profile_delete: ({ id }) => {
    state.profiles = state.profiles.filter((p) => p.id !== id);
    return draft(state.profile === id ? { profile: '' } : {});
  },
  profile_export: () => ({ filename: 'profile.json', json: PROFILE_JSON }),
  profile_export_file: () => ({ filename: 'Downloads/profile.json', json: PROFILE_JSON }),
  setup_check: () => ({ items: checkItems() }),
  setup_goto: ({ step }) => { state.setup.step = step; if (step === 'done') state.setup.done = true; if (step === 'language') state.setup.done = false; return view(); },
  driver_install: () => { state.installed = true; return null; },
  driver_page: () => null,
  permission_request: () => { state.permitted = true; return null; },
  open_sound_settings: () => null,
  open_login_items: () => null,
  restart_computer: () => null,
  stop_other: () => null,
  config_reset: () => null,
  config_open: () => null,
  show_log: () => null,
  login_set: ({ on }) => { state.login = on; return view(); },
  adaptive_set: ({ on }) => { state.adaptive = on; return view(); },
  setup_finish: () => {
    // Stays on "Starting" when that screen was asked for.
    if (want === 'Starting') return new Promise(() => {});
    state.setup = { done: true, step: 'done' };
    return { heard: true };
  },
  set_language: ({ code }) => { state.language = code || system(); state.language_auto = !code; return view(); },
  check: report,
  tune_start: () => (tune = makeTune('level')),
  tune_state: () => {
    tune ||= makeTune('level');
    if (tune.phase === 'room' && until) {
      tune.room.seconds_left = Math.max(0, (until - Date.now()) / 1000);
      tune.room.recording = tune.room.seconds_left > 0;
      if (!tune.room.recording) until = 0;
    }
    const rec = tune.lines.findIndex((l) => l.status === 'recording');
    if (rec >= 0) tune.lines[rec].seconds = Math.min(2.5, 2.5 - (until - Date.now()) / 1000);
    if (rec >= 0 && Date.now() > until) {
      tune.lines[rec].status = 'done';
      tune.current = Math.min(tune.lines.length - 1, rec + 1);
      until = 0;
    }
    if (tune.phase === 'measuring' && until && Date.now() > until) { tune = makeTune('findings'); until = 0; }
    return structuredClone(tune);
  },
  tune_room: () => {
    tune ||= makeTune('level');
    tune.phase = 'room';
    until = Date.now() + 3000;
    tune.room = { recording: true, seconds_left: 3 };
    return structuredClone(tune);
  },
  tune_line: ({ index }) => {
    // A second call on the recording line stops it.
    if (tune.lines[index].status === 'recording') { until = 0; return structuredClone(tune); }
    tune.phase = 'lines';
    tune.current = index;
    Object.assign(tune.lines[index], { status: 'recording', problem: null });
    until = Date.now() + 2500;
    return structuredClone(tune);
  },
  tune_continue: () => {
    if (tune.phase === 'takecheck') { tune = makeTune('measuring'); until = Date.now() + 2500; }
    else if (tune.phase === 'findings') tune.phase = 'proposal';
    return structuredClone(tune);
  },
  tune_extra: ({ picked }) => {
    if (!picked.length) { tune.phase = 'findings'; return structuredClone(tune); }
    tune.lines = [{ text: EXTRA_LINE[0], hint: EXTRA_LINE[1], status: 'recording', seconds: 3, db: -22, problem: null }];
    tune.current = 0;
    until = Date.now() + 2500;
    tune.phase = 'lines';
    return structuredClone(tune);
  },
  tune_analyse: () => { tune = makeTune('measuring'); until = Date.now() + 2500; return structuredClone(tune); },
  tune_play: () => null,
  tune_apply: ({ which }) => { tune ||= makeTune('proposal'); tune.phase = 'applied'; tune.picked = which; return structuredClone(tune); },
  tune_name: ({ name }) => COMMANDS.profile_save({ name }),
  tune_undo: () => { tune.phase = 'proposal'; return structuredClone(tune); },
  tune_cancel: () => { tune = null; return view(); },
  ai_prompt: () => ({ text: 'I use micmic, a voice processor between my microphone and my call apps.\nPlease suggest settings that make my voice clear and pleasant on calls…\n\n## What the take measured\npitch 118 Hz · voice 24 dB over the room · level -22 dBFS …\n\nAnswer with micmic set lines, or one micmic profile JSON.' }),
  ai_read: ({ text }) => answer(text),
};

export async function mock(name, args) {
  const [command, code] = (q.get('fail') || '').split(':');
  if (command === name) throw { code, detail: 'simulated' };
  if (!COMMANDS[name]) throw { code: 'E_OTHER', detail: `unknown command ${name}` };
  return structuredClone(await COMMANDS[name](args));
}
