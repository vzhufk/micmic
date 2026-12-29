// Markup shared by the screens, copied from docs/gui/design/.
import { h, s } from './dom.js';
import { t } from './i18n.js';
import { app, call, go, isSetup } from './app.js';
import { closeWindow } from './bridge.js';

const PATHS = {
  mic: 'M12 3a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3',
  gear: 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M19 5l-2 2M7 17l-2 2',
  down: 'M6 9l6 6 6-6',
  muted: 'M3 3l18 18M9 9v2a3 3 0 0 0 4.5 2.6M15 10V6a3 3 0 0 0-5.7-1.3M5 11a7 7 0 0 0 11 5.7M19 11a7 7 0 0 1-.6 2.8M12 18v3',
  person: 'M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM4 21c0-4 4-6 8-6s8 2 8 6',
  again: 'M4 12a8 8 0 1 0 2.5-5.8M4 4v5h5',
  pen: 'M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4',
  info: 'M12 11v7M12 6v.5',
  spark: 'M12 3l2 6 6 2-6 2-2 6-2-6-6-2 6-2z',
  mix: 'M6 4v3c0 4 6 4 6 8v5M18 4v3c0 4-6 4-6 8',
};
export const icon = (name, size = 18) => s('svg', {
  'aria-hidden': 'true', width: size, height: size, viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor',
  'stroke-width': '1.8', 'stroke-linecap': 'round', 'stroke-linejoin': 'round',
}, s('path', { d: PATHS[name] }));

export const btn = (label, onclick, cls = '', attrs = {}) =>
  h('button', { type: 'button', class: `btn ${cls}`.trim(), onclick, ...attrs }, label);
export const link = (label, to, cls = '') => btn(label, () => go(to), cls);
export const grow = () => h('span', { class: 'grow' });
export const foot = (...kids) => h('div', { class: 'row foot' }, kids);
export const card = (attrs, ...kids) => h('section', { ...attrs, class: `card ${attrs?.class || ''}`.trim() }, kids);
export const dim = (text) => h('span', { class: 'dim' }, text);

export const page = (...kids) => [h('main', { class: 'main' },
  h('div', { style: 'max-width:1040px;margin:0 auto;width:100%' },
    h('div', { style: 'display:flex;flex-direction:column;gap:16px' }, kids)))];

export function statusPill() {
  const st = app.state;
  if (isSetup()) return h('span', { class: 'pill dim' }, t('Setting up'));
  const [cls, text] = st.muted ? ['warn', 'Muted']
    : { on: ['good', 'On air'], waiting: ['warn', 'Waiting'], off: ['dim', 'Off air'] }[st.air] || ['dim', 'Off air'];
  return h('span', { class: `pill ${cls}`, role: 'status' }, h('span', { class: 'dot' }), t(text));
}

export const brand = () => h('div', { class: 'brand' }, h('span', { class: 'amb' }, icon('mic', 22)), 'micmic');

export const header = () => h('header', { class: 'row' },
  h('div', { class: 'grow' }, brand()),
  statusPill(),
  !isSetup() && btn([icon('gear'), t('Settings')], () => go('Settings')));

export const titleRow = (title, back = () => go('Main'), ...more) => h('div', { class: 'row' },
  !isSetup() && btn(`← ${t('Home')}`, back),
  h('h1', { class: 'grow', tabindex: '-1' }, title), more);

function way(names, now) {
  return h('ol', { class: 'way' }, names.map((n, i) =>
    h('li', { class: i < now ? 'done' : i === now ? 'now' : '', 'aria-current': i === now && 'step' },
      h('b', null, i < now ? '✓' : i + 1), h('span', null, t(n)))));
}
export const setupWay = (now) => way(['Language', 'System check', 'Virtual mic', 'Your mic', 'Tune', 'Start at login'], now);
export const tuneWay = (now) => way(['Level', 'Record', 'What I hear', 'Proposal'], now);

export const setupPage = (now, title, ...kids) =>
  page(header(), setupWay(now), h('h1', { tabindex: '-1' }, title), kids);

const MARKS = {
  ok: ['m-ok', '✓', 'Done'], todo: ['m-todo', '!', 'Needs attention'], bad: ['m-bad', '✗', 'Failed'],
  info: ['m-info', null, 'For information'], wait: ['m-wait', '', 'Waiting'], busy: ['m-busy spin', '', 'In progress'],
};
export function mark(kind) {
  const [cls, ch, label] = MARKS[kind] || MARKS.wait;
  return h('span', { class: `mark ${cls}`, role: 'img', 'aria-label': t(label) }, ch === null ? icon('info', 14) : ch);
}

export const row = (title, note, lead, ...tail) => h('div', { class: 'line', style: 'min-height:64px' },
  lead, h('span', { class: 'grow' }, h('b', null, title), h('br'), dim(note)), tail);

export function meter(db, name) {
  const on = db == null ? 0 : Math.max(0, Math.min(32, Math.round(((db + 60) / 60) * 32)));
  const verdict = db == null || on === 0 ? 'no signal' : db < -42 ? 'level low' : db > -6 ? 'level loud' : 'level good';
  const label = `${name ? `${name}: ` : ''}${t(verdict)}, ${t('normal is -42 to -6 dBFS')}`;
  return h('div', { style: 'display:flex;flex-direction:column;gap:6px' },
    h('div', { class: 'meter', role: 'img', 'aria-label': label },
      Array.from({ length: 32 }, (_, i) => h('i', { style: i < on && 'background:var(--acc)' }))),
    h('div', { class: 'range', 'aria-hidden': 'true' },
      h('i', { class: 'lo', style: 'width:30%' }), h('i', { class: 'ok', style: 'width:60%' }), h('i', { class: 'hi', style: 'width:10%' })),
    h('div', { class: 'scale mono', 'aria-hidden': 'true' },
      h('span', { style: 'left:0;transform:none' }, '-60'), h('span', { style: 'left:30%' }, '-42'),
      h('span', { style: 'left:90%' }, '-6'), h('span', { style: 'left:100%;transform:translateX(-100%)' }, '0')));
}

export const sw = (label, checked, onchange, aria) => h('label', { class: 'sw' }, label,
  h('input', { type: 'checkbox', role: 'switch', checked: !!checked, 'aria-label': aria, onchange: (e) => onchange(e.target.checked) }));

export const slider = (value, min, max, oninput, attrs = {}) => h('input', {
  type: 'range', min, max, step: 1, value, oninput: (e) => oninput(Number(e.target.value)),
  style: `flex:1;min-width:0;--p:${((value - min) / (max - min)) * 100}%`, ...attrs,
});

/** A <details> menu; picking an item closes it. */
export function dropdown(summary, items, attrs = {}) {
  const close = (e) => {
    const d = e.currentTarget.closest('details');
    d.open = false;
    d.firstElementChild.focus();
  };
  return h('details', { class: 'dd', ...attrs },
    h('summary', { class: 'btn', 'aria-label': attrs['aria-label'] }, summary, icon('down', 16)),
    h('div', { class: 'menu' }, items.map((it) => it && btn(it.label, (e) => { close(e); it.pick(); },
      it.sel ? 'sel' : '', { style: it.style, 'aria-current': it.sel && 'true' }))));
}

export const speakerWarning = () => app.state.speakers?.includes(app.state.phones)
  && h('small', { class: 'warn', role: 'status' }, t('Speakers can feed back into your mic.'));
export const hearSwitch = () => h('span', { class: 'hear' },
  sw(t('Hear myself'), app.state.hear, (on) => call('set_hear', { on })), speakerWarning());
export const flag = (code) => h('img', { class: 'flag', src: `flags/${code.replace(/[^a-z]/g, '')}.svg`, alt: '' });

export async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    app.local.copied = text;
  } catch {
    app.toast = t('Copying failed. Select the text and copy it by hand.');
  }
  app.render();
}

export const leaveSetup = () => btn(t('Leave setup'), () => go('NotFinished'));
export const quit = () => closeWindow();

// Colours of the pasted or copied text: commands, the prompt and profile JSON.
const TOKEN = /(##)([^\n]*)|("(?:[^"\\\n]|\\.)*")(?=\s*:)|("(?:[^"\\\n]|\\.)*"|micmic profile JSON)|\b(micmic)\b|\b(set)(?= )|([{}\[\],:=])|(?<![\w.])(-?\d+(?:\.\d+)?(?: ?(?:dBFS|dB|Hz)\b)?)/g;
export function highlight(text) {
  const number = text.trimStart().startsWith('{') ? 'warn' : 'good';
  const out = [];
  let at = 0;
  const put = (cls, part) => out.push(h('span', { class: cls }, part));
  for (const m of text.matchAll(TOKEN)) {
    const [all, hash, heading, key, str, name, set, punct, num] = m;
    out.push(text.slice(at, m.index));
    at = m.index + all.length;
    if (hash) { put('low', hash); put('amb', heading); }
    else put(key || name ? 'amb' : str ? 'good' : set ? 'low' : punct ? 'dim' : num ? number : '', all);
  }
  out.push(text.slice(at));
  return out;
}
