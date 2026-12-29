// F9: one screen per code in errors.json, with its buttons.
import { h } from '../dom.js';
import { t } from '../i18n.js';
import { app, call, go, isSetup, seq, step } from '../app.js';
import { btn, card, copy, foot, grow, header, leaveSetup, page, setupWay, titleRow, tuneWay } from '../ui.js';

const IT_NOTE = 'Please install VB-Cable (vb-audio.com) on this computer. It needs administrator rights.';
const PACTL = 'sudo apt install pulseaudio-utils';

// Buttons whose label alone says what happens (goto is null).
const ACTIONS = {
  'Open sound settings': () => call('open_sound_settings'),
  'Open the file': () => call('config_open'),
  'Open the folder': () => call('config_open'),
  'Open download page': () => call('driver_page'),
  'Show the log': () => call('show_log'),
  'Show details': () => call('show_log'),
  'Copy note for IT': () => copy(t(IT_NOTE)),
  'Copy command': () => copy(PACTL),
  'Open system settings': () => call('permission_request'),
  'Open Login Items': () => call('open_login_items'),
};

async function driverOk() {
  const r = await call('setup_check');
  return r?.items.filter((i) => i.id === 'driver').every((i) => i.status === 'ok');
}

// What a button does before (or instead of) going to `goto`. Returning false stays.
const BEFORE = {
  'E2:Back up and start fresh': () => seq(['config_reset']),
  'E3:Stop it and continue': () => seq(['stop_other']),
  'E4:Check again': driverOk,
  'E5:Try again': () => seq(['driver_install']),
  'E6:Try again': () => seq(['driver_install']),
  'E7:Try again': () => seq(['driver_install']),
  'E8:Install again': () => seq(['driver_install']),
  'E9:Try again': () => seq(['driver_install']),
  'E10:Check again': driverOk,
  'E11:Try again': () => seq(['driver_install']),
  // A failed room recording leaves no room to record a line over.
  'T3:Start over': () => seq(['tune_room']),
  'T4:Record again': () => seq(['tune_room']),
  'T4:Skip tuning': async () => {
    if ((await call('tune_cancel')) === undefined) return false;
    app.tune = null;
    return true;
  },
  'T3:Record the line again': async () => {
    if ((await call('tune_state')) === undefined) return false;
    if (app.tune.phase !== 'level') return seq(['tune_line', { index: app.tune.current }]);
    go('Room');
    return false;
  },
  'T5:Apply without listening': () => seq(['tune_apply', { which: app.picked || app.tune?.picked || 'normal' }]),
  // After setup there is no "Starting" to go to, so the retry happens here.
  'F1:Try again': () => isSetup() || seq(['save']),
  'F2:Try again': () => isSetup() || seq(['save']),
  'F3:Try again': () => isSetup() || seq(['save']),
  // The virtual mic's name differs by system: let the core pick it.
  'F4:Use MicMic': () => seq(['select_output', { value: 'auto' }], ['save']),
  'F5:Unmute': () => seq(['set_mute', { on: false }]),
  'F6:Try again': () => isSetup() || seq(['save']),
  'F7:Restart micmic': () => seq(['save']),
  'F8:Try again': () => seq(['login_set', { on: true }]),
  'F8:Finish without it': () => seq(['login_set', { on: false }]),
  'F9:Check again': () => seq(['login_set', { on: true }]),
  'F9:Finish without it': () => seq(['login_set', { on: false }]),
};

const STEP_OF = { Welcome: 'system', Permission: 'permission', Setup: 'mic' };

async function to(name) {
  if (!isSetup()) {
    // On Home itself "go Home" would do nothing: open the mic picker, or run the check.
    if (['Main', 'Problem'].includes(app.route.name)) {
      const picker = name === 'Setup' && document.querySelector('#app details.dd');
      if (picker) {
        picker.open = true;
        return picker.querySelector('button')?.focus();
      }
      if (name === 'Welcome') return go('Check');
    }
    // After setup there is no wizard to return to: tuning screens stay, the rest is Home.
    return go(['Level', 'Room', 'Tune', 'Compare', 'Saved', 'AskAI', 'Check'].includes(name) ? name : 'Main');
  }
  if (STEP_OF[name]) return step(STEP_OF[name]);
  if (name === 'InstallMac' || name === 'InstallWin') return step('driver');
  return go(name);
}

async function press(e, b) {
  const before = BEFORE[`${e.code}:${b.label}`];
  if (before && !(await before())) return;
  // Onboarding is only finished by "Starting", so "Finish without it" goes through it.
  if (b.goto) return to(b.goto === 'Ready' && isSetup() ? 'Starting' : b.goto);
  if (!before) await ACTIONS[b.label]?.();
}

export function errorButtons(e, onHome) {
  const all = [...e.others, e.primary];
  return all.map((b) => btn(app.local.copied && b.label.startsWith('Copy') ? t('Copied') : t(b.label), () => press(e, b),
    b === e.primary && !(onHome && !b.goto) ? 'go' : ''));
}

function view(e) {
  const tuning = String(e.stage).startsWith('t');
  const color = e.severity === 'bad' ? 'bad' : 'warn';
  const alert = card({ role: 'alert', style: `border-color:var(--${color});padding:28px` },
    h('span', { class: `mono ${color}`, style: 'font-weight:600' }, `${t(color === 'bad' ? 'BLOCKED' : 'CHECK THIS')} · ${e.code}`),
    h('p', { class: 'big' }, t(e.why)),
    h('ol', { style: 'margin:0;padding-left:20px' }, e.fixes.map((f) => h('li', { style: 'margin:6px 0' }, t(f)))),
    app.errorDetail && h('span', { class: 'mono dim' }, app.errorDetail));
  const bar = foot(isSetup() ? leaveSetup() : btn(`← ${t('Home')}`, () => go('Main')), grow(), errorButtons(e));
  if (tuning) {
    return page(header(), titleRow(t('Tune my voice')), tuneWay(Number(String(e.stage)[1])),
      h('h2', { style: 'font:600 20px/1.3 var(--title);color:var(--ink)', tabindex: '-1' }, t(e.title)), alert, bar);
  }
  return page(header(), isSetup() && setupWay([1, 2, 3, 4, 5][e.stage]), h('h1', { tabindex: '-1' }, t(e.title)), alert, bar);
}

export function errorScreen(e) {
  return {
    view: () => view(e),
    // "This page checks again by itself."
    async tick() {
      if (e.code !== 'E1' || Date.now() - (app.local.at || 0) < 2000) return;
      app.local.at = Date.now();
      if (app.state.mics.some((m) => m.present)) to('Welcome');
    },
  };
}
