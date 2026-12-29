// F1, F2: Home (Main) and its problem state.
import { h } from '../dom.js';
import { t } from '../i18n.js';
import { app, call, go, seq } from '../app.js';
import { btn, card, dim, dropdown, foot, grow, header, hearSwitch, icon, link, mark, meter, page } from '../ui.js';
import { errorButtons } from './errors.js';

const micLabel = (st) => {
  if (st.mic === 'auto') return st.active_mic ? t('Automatic · now {mic}', { mic: st.active_mic }) : t('Automatic');
  if (st.mic === 'mix') return st.mix_name || t('Mixed mic');
  return st.mic;
};

function inputCard(st) {
  const present = st.mics.filter((m) => m.present);
  const inMix = st.mics.filter((m) => m.in_mix).length;
  const items = [
    { label: t('Automatic · picks the clearest'), sel: st.mic === 'auto', pick: () => call('select_mic', { value: 'auto' }) },
    ...present.map((m) => ({ label: m.name, sel: st.mic === m.name, pick: () => call('select_mic', { value: m.name }) })),
    inMix > 1
      ? { label: t('{name} · mix of {n} mics', { name: st.mix_name, n: inMix }), sel: st.mic === 'mix', pick: () => call('select_mic', { value: 'mix' }) }
      : null,
    { label: inMix > 1 ? t('Edit mixed mic…') : t('+ Create mixed mic…'), pick: () => go('Mix'), style: 'color:var(--acc);border-color:var(--acc)' },
  ];
  return card({},
    h('h2', null, t('Input mic')),
    h('div', { class: 'row' },
      dropdown(h('span', { class: 'grow' }, micLabel(st)), items),
      btn([icon('muted'), st.muted ? t('Unmute') : t('Mute')], () => call('set_mute', { on: !st.muted }),
        st.muted ? 'sel' : '', { 'aria-pressed': String(st.muted) })),
    meter(st.muted ? null : st.level_db, t('your mic')));
}

function noMicCard(st) {
  return card({ role: 'alert', style: 'border-color:var(--bad)' },
    h('h2', { style: 'color:var(--bad)' }, mark('bad'), ` ${t('Input mic · no microphone found')}`),
    h('div', { class: 'row' },
      h('div', { class: 'dd' }, h('button', { class: 'btn', style: 'width:100%;justify-content:flex-start;font-size:16px', disabled: true }, t('Plug in a microphone'))),
      h('button', { class: 'btn', disabled: true }, icon('muted'), t('Mute'))),
    meter(null, t('your mic')),
    h('div', { class: 'row' }, grow(), btn(t('Open sound settings'), () => call('open_sound_settings'))));
}

function problemCard(problem) {
  const e = app.errors.find((x) => x.code === problem.code);
  // Muted is a state, not a fault: one line, and Unmute is already under the mic.
  if (problem.code === 'F5' && e) {
    return card({ role: 'alert', class: 'notice', style: 'border-color:var(--warn)' },
      mark('todo'), h('b', { class: 'warn' }, t(e.title)), dim(t(e.why)));
  }
  const color = !e || e.severity === 'bad' ? 'bad' : 'warn';
  return card({ role: 'alert', style: `border-color:var(--${color})` },
    h('div', { class: `big ${color}` }, mark(color === 'bad' ? 'bad' : 'todo'), ` ${e ? t(e.title) : t('Something went wrong')}`),
    h('p', { class: 'dim' }, e ? t(e.why) : problem.detail),
    e && h('ul', { style: 'margin:0;padding-left:20px' }, e.fixes.map((f) => h('li', null, t(f)))),
    e && h('div', { class: 'row' }, grow(), errorButtons(e, true)));
}

export function profileMark(p) {
  if (p.best_fit) return h('span', { class: 'mk amb', role: 'img', 'aria-label': t('Best fit'), title: t('Best fit') }, '★');
  if (p.kind === 'user' || p.kind === 'adaptive') {
    return h('span', { class: 'mk', role: 'img', 'aria-label': t('Personalized'), title: t('Personalized') }, icon('person', 16));
  }
  return h('span', { class: 'mk' });
}

export const profileName = (p) => (p.kind === 'user' ? p.name : t(p.name));

function profileCard(st) {
  return card({ style: 'border-color:var(--acc)' },
    h('div', { class: 'row' }, h('h2', { class: 'grow' }, `${t('Profile')} · ${st.profiles.length}`)),
    h('div', { class: 'vlist', role: 'radiogroup', 'aria-label': t('Profile') }, st.profiles.map((p) =>
      h('label', { class: 'opt', 'data-key': p.id },
        h('input', { type: 'radio', name: 'profile', checked: p.id === st.profile, onchange: () => call('select_profile', { value: p.id }) }),
        h('span', { title: profileName(p) }, profileName(p)),
        h('span', { class: 'dim' }, t(p.note)),
        profileMark(p)))),
    h('div', { class: 'row' },
      btn([icon('mic'), t('Build personalized profile')], () => go('Level'), 'sel'),
      link(t('+ New profile'), 'NewProfile'),
      grow(),
      link(t('Edit profile'), 'Sound')));
}

function outputCard(st) {
  return card({},
    h('h2', null, t('Output')),
    h('div', { class: 'row' },
      dropdown(h('span', { class: 'grow' }, st.output || t('None')),
        st.outputs.map((o) => ({ label: o, sel: o === st.output, pick: () => call('select_output', { value: o }) })),
        { style: 'flex:1 1 280px' }),
      hearSwitch()),
    h('span', { class: 'dim' }, `${t('In your call app pick the microphone')} `,
      h('b', { style: 'color:var(--ink)' }, 'MicMic')));
}

function view() {
  const st = app.state;
  const p = st.problem;
  // E14 (the chosen mic is gone) keeps the picker and Mute: another mic may be there.
  const noMic = p && (p.code === 'E1' || !st.mics.some((m) => m.present));
  return page(
    header(),
    h('h1', { class: 'sr', tabindex: '-1' }, t('Home')),
    p && !noMic && problemCard(p),
    noMic ? noMicCard(st) : inputCard(st),
    profileCard(st),
    outputCard(st),
    foot(
      h('span', { class: 'dim grow', role: 'status' }, st.dirty ? t('Callers keep the old settings until you save.') : dim(t('Settings are saved.'))),
      grow(),
      btn(t('Discard'), () => call('discard'), '', { disabled: !st.dirty }),
      btn(t('Save settings'), () => seq(['save']), 'go', { style: 'min-width:200px', disabled: !st.dirty })));
}

export const Main = { view };
export const Problem = { view };
