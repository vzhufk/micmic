// F8: onboarding.
import { h } from '../dom.js';
import { t } from '../i18n.js';
import { setupText } from '../core.js';
import { app, call, fail, go, step, stepScreen } from '../app.js';
import { btn, card, copy, dim, flag, foot, grow, header, leaveSetup, link, mark, meter, page, quit, row, setupPage, setupWay, sw } from '../ui.js';

const isDriver = (i) => i.id === 'driver';

async function check() {
  const local = app.local;
  local.checked = Date.now();
  const r = await call('setup_check');
  if (r && local === app.local) { local.items = r.items; app.render(); }
  return r?.items;
}

// Settings and other copies are only worth a row when something is wrong.
const quiet = (i) => (i.id === 'config' || i.id === 'running') && i.status === 'ok';
const items = (list) => card({ style: 'gap:0' }, list.filter((i) => !quiet(i)).map((i) =>
  row(...setupText(i), mark(i.status))));

// The meters are not open before the permission step, so it is not a to-do yet.
const beforeAsking = (i) => (i.id === 'permission' && i.status !== 'ok' ? { ...i, status: 'wait', note: 'Asked in a later step' } : i);

const Language = {
  view() {
    const st = app.state;
    return page(header(), setupWay(0), h('h1', { tabindex: '-1' }, t('Choose your language')),
      h('p', { class: 'dim' }, t("Picked from your computer's language. You can change it later in Settings.")),
      h('div', { class: 'langs', role: 'radiogroup', 'aria-label': t('Language') }, st.languages.map((x) =>
        h('label', null,
          h('input', { type: 'radio', name: 'lang', checked: x.code === st.language, onchange: () => call('set_language', { code: x.code }) }),
          flag(x.code),
          h('span', null, h('b', null, x.name), st.language_auto && x.code === st.language && h('small', null, t('From your computer')))))),
      foot(grow(), btn(t('Continue'), () => step('system'), 'go')));
  },
};

const Welcome = {
  enter: check,
  async tick() {
    if (Date.now() - app.local.checked > 2000) await check();
  },
  view() {
    const list = app.local.items;
    const driverOk = list?.filter(isDriver).every((i) => i.status === 'ok');
    const next = async () => {
      if (driverOk) return step('permission');
      if (app.state.os !== 'linux') return step('driver');
      if ((await call('driver_install')) !== undefined) step('permission');
    };
    return setupPage(1, t("Let's check your computer"),
      list ? items(list.map(beforeAsking)) : card({ role: 'status' }, h('div', { class: 'row' }, mark('busy'), t('Checking…'))),
      foot(link(`← ${t('Back')}`, 'Language'), grow(), btn(t('Check again'), check),
        btn(t('Continue'), next, 'go', { disabled: !list })));
  },
};

async function install() {
  const local = app.local;
  local.busy = true;
  app.render();
  const r = await call('driver_install');
  local.busy = false;
  if (r === undefined || local !== app.local) return;
  const list = await check();
  if (list) {
    if (list.filter(isDriver).every((i) => i.status === 'ok')) step('permission');
    else go('Restart');
  }
}

async function recheck() {
  const list = await check();
  if (!list) return;
  if (list.filter(isDriver).every((i) => i.status === 'ok')) step('permission');
  else { app.local.notYet = true; app.render(); }
}

function installView(name, note, button, extra) {
  return setupPage(2, t('Install the virtual mic'),
    card({ style: 'gap:0' }, row(name, t(note), mark(app.local.busy ? 'busy' : 'todo'),
      btn(t(button), install, 'go', { disabled: app.local.busy }))),
    extra,
    app.local.notYet && h('p', { class: 'warn', role: 'status' }, t('The virtual mic is still not there.')),
    foot(link(`← ${t('Back')}`, 'Welcome'), grow(), btn(t('Check again'), recheck)));
}

const InstallMac = {
  view: () => installView('BlackHole', 'A free audio driver. micmic names it MicMic for your call apps. Your Mac asks for your password.', 'Install BlackHole',
    card({}, h('h2', null, t('No Homebrew, or you prefer to do it yourself?')),
      h('p', null, t('Download BlackHole 2ch, run its installer, then press Check again.')),
      h('div', { class: 'row' }, btn(t('Open download page'), () => call('driver_page')),
        h('span', { class: 'mono dim' }, 'brew install --cask blackhole-2ch')))),
};

const InstallWin = {
  view: () => installView('VB-Cable', 'A free-to-use audio driver from VB-Audio. Its own window opens: click Install Driver. Windows asks for administrator rights.', 'Install VB-Cable',
    card({}, h('h2', null, t('Or with PowerShell')),
      h('div', { class: 'code' }, 'PS> micmic virtual-mic'),
      h('p', { class: 'dim' }, t('The button opens PowerShell and runs this for you.')),
      h('div', { class: 'row' }, btn(t('Run in PowerShell'), install, 'sel', { disabled: app.local.busy }),
        btn(app.local.copied ? t('Copied') : t('Copy command'), () => copy('micmic virtual-mic'))))),
};

const Permission = {
  enter: check,
  // Refused access only shows as silence: still unheard a while after asking is E12.
  async tick() {
    const local = app.local;
    if (Date.now() - local.checked < 1000) return;
    const list = await check();
    const heard = list?.find((i) => i.id === 'permission')?.status === 'ok';
    if (local === app.local && !heard && local.asked && Date.now() - local.asked > 10000) fail({ code: 'E12' });
  },
  view() {
    const list = app.local.items || [];
    const perm = list.find((i) => i.id === 'permission');
    const shown = list.filter((i) => isDriver(i) || i === perm);
    const asks = (i) => (i === perm && i.status !== 'ok' && !app.local.asked ? { ...i, note: 'Your computer asks once. Audio stays on this computer.' } : i);
    return setupPage(3, t('Allow the microphone'),
      card({ style: 'gap:0' }, shown.map((i) => row(...setupText(asks(i)), mark(i.status),
        i === perm && i.status !== 'ok' && btn(t('Allow microphone'), async () => {
          if ((await call('permission_request')) !== undefined) { app.local.asked = Date.now(); check(); }
        }, 'go')))),
      foot(leaveSetup(), grow(), btn(t('Open system settings'), () => call('open_sound_settings')),
        btn(t('Continue'), () => step('mic'), 'go')));
  },
};

const Restart = {
  view: () => setupPage(2, t('Restart to finish'),
    card({ style: 'border-color:var(--warn);padding:28px' },
      h('div', { class: 'big warn' }, mark('todo'), ` ${t('The driver is installed but not listed yet')}`),
      h('p', { class: 'dim' }, t('Restart the computer. micmic opens this setup again where you left it.'))),
    foot(grow(), btn(t('Later'), () => step('permission')), btn(t('Restart now'), () => call('restart_computer'), 'go'))),
};

const Setup = {
  // Bars that stay empty: no access (E12) or a silent mic (E13).
  async tick() {
    const local = app.local;
    const present = app.state.mics.filter((m) => m.present);
    if (!present.length || present.some((m) => m.level_db > -90)) { local.quiet = null; return; }
    local.quiet ??= Date.now();
    if (Date.now() - local.quiet < 8000) return;
    local.quiet = Date.now();
    const list = await check();
    if (list && local === app.local) fail({ code: list.find((i) => i.id === 'permission')?.status === 'ok' ? 'E13' : 'E12' });
  },
  view() {
    const st = app.state;
    const present = st.mics.filter((m) => m.present);
    const chosen = st.mic === 'auto' || st.mic === 'mix' ? st.active_mic : st.mic;
    return setupPage(3, t('Say something. Which bar moves most?'),
      card({ style: 'gap:0' }, present.map((m) =>
        h('label', { class: 'line', style: 'min-height:72px;cursor:pointer', 'data-key': m.name },
          h('input', { type: 'radio', name: 'first', checked: m.name === chosen, onchange: () => call('select_mic', { value: m.name }) }),
          h('span', { style: 'flex:0 1 auto;min-width:140px;max-width:40%', class: 'cut' }, h('b', null, m.name)),
          h('span', { class: 'grow' }, meter(m.level_db, m.name)))),
        h('div', { class: 'line', style: 'min-height:72px' },
          btn([h('span', { class: 'amb', 'aria-hidden': 'true', style: 'font-size:20px;line-height:1' }, '+'), h('b', null, t('Mixed mic…')), dim(t('Use several mics together'))],
            () => go('SetupMix'), '', { style: 'flex:1;gap:10px' }))),
      foot(link(`← ${t('Back')}`, 'Permission'), grow(),
        btn(`${chosen ? t('Use {mic}', { mic: chosen }) : t('Continue')} →`, () => step('tune'), 'go', { disabled: !present.length })));
  },
};

const STAGES = [
  ['Level check', 'Talk as on a call. micmic tells you if the mic is too quiet or too loud.', 'a few seconds'],
  ['Record', '3 seconds of silence for the room, then five short lines, one at a time. You can re-record any.', 'about 1 min'],
  ['What I hear', 'micmic measures noise, tone, sharp "s" sounds and pops, and says it in plain words.', 'a few seconds'],
  ['Proposal', 'Listen to now and proposed at the same loudness. Apply it, or keep what you have. Undo any time.', 'your pace'],
];

const TuneOffer = {
  view: () => setupPage(4, t('Tune it to your voice?'),
    card({ style: 'border-color:var(--acc);gap:0' },
      h('div', { class: 'big', style: 'padding-bottom:12px' }, t('How it works · about two minutes')),
      h('ol', { style: 'list-style:none;margin:0;padding:0' }, STAGES.map(([title, note, time], i) =>
        h('li', { class: 'line', style: 'min-height:64px' },
          h('span', { class: 'mono amb', style: 'width:24px;font-size:16px' }, i + 1),
          h('span', { class: 'grow' }, h('b', null, t(title)), h('br'), dim(t(note))),
          h('span', { class: 'mono dim' }, t(time)))))),
    h('p', { class: 'dim' }, t('Use a quiet room and, if you can, headphones. Recordings stay on this computer. You can do this later from Home.')),
    foot(grow(), btn(t('Skip for now'), () => step('login')), btn(t('Build personalized profile'), () => go('Level'), 'go'))),
};

const Login = {
  view() {
    const on = app.local.on ?? true;
    const finish = async () => { if ((await call('login_set', { on })) !== undefined) go('Starting'); };
    return setupPage(5, t('Start with your computer?'),
      card({ style: 'gap:0' }, h('div', { class: 'line', style: 'min-height:64px;border:0' },
        h('span', { class: 'grow' }, h('b', null, t('Start at login')), h('br'), dim(t('micmic works in the background, ready for every call'))),
        sw('', on, (v) => { app.local.on = v; app.render(); }, t('Start at login')))),
      foot(grow(), btn(t('Finish'), finish, 'go')));
  },
};

const Starting = {
  async enter() {
    const local = app.local;
    const r = await call('setup_finish');
    if (!r || local !== app.local) return;
    if (r.heard) go('Ready');
    else fail({ code: app.errors.some((e) => e.code === app.state.problem?.code) ? app.state.problem.code : 'F6' });
  },
  view: () => setupPage(5, t('Starting micmic'),
    card({ role: 'status', style: 'gap:0' },
      row(t('Settings saved'), '', mark('ok')),
      row(t('Start at login'), app.state.login ? '' : t('Off'), mark('ok')),
      row(t('Checking that callers can hear you'), t('Up to 8 seconds'), mark('busy'))),
    foot(grow(), btn(t('Continue'), () => go('Ready'), 'go', { disabled: true }))),
};

const COLORS = ['acc', 'good', 'warn', 'bad', 'low', 'ink'];
const Ready = {
  view() {
    const [main] = setupPage(6, t("You're set"),
      card({ style: 'border-color:var(--good);padding:28px' },
        h('div', { class: 'big good' }, mark('ok'), ` ${t('micmic is on air')}`),
        h('p', { role: 'status' }, t('In your call app pick the microphone'), ' ', h('b', null, 'MicMic'), '.'),
        h('p', { class: 'dim' }, t('Turn off noise suppression and automatic volume there. micmic does both.'))),
      foot(grow(), btn(t('Go to Home'), () => go('Main'), 'go')));
    main.setAttribute('style', 'position:relative');
    main.prepend(h('div', { class: 'confetti', 'aria-hidden': 'true' }, Array.from({ length: 36 }, (_, i) =>
      h('i', { style: `left:${(i * 37) % 100}%;width:${7 + (i % 4)}px;height:${10 + (i % 7)}px;background:var(--${COLORS[i % 6]});animation-duration:${3 + ((i * 7) % 25) / 10}s;animation-delay:-${((i * 3) % 50) / 10}s` }))));
    return [main];
  },
};

const NotFinished = {
  view: () => setupPage(Math.max(0, ['language', 'system', 'driver', 'permission', 'mic', 'tune', 'login'].indexOf(app.state.setup.step) - 1), t("Setup isn't finished"),
    card({}, h('p', { class: 'big' }, t('Nothing is lost.')),
      h('p', { class: 'dim' }, t("micmic opens this setup again next time, at the step you left. Callers can't use it until it is done."))),
    foot(btn(t('Quit'), quit), grow(), btn(t('Back to setup'), () => go(stepScreen(app.state.setup.step)), 'go'))),
};

export default { Language, Welcome, InstallMac, InstallWin, Permission, Restart, Setup, TuneOffer, Login, Starting, Ready, NotFinished };
