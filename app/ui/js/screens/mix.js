// F3: the mixed mic. Changes go to the core's draft so Hear myself follows them;
// Cancel puts the opening values back.
import { h } from '../dom.js';
import { t } from '../i18n.js';
import { app, call, go, isSetup, seq, step } from '../app.js';
import { btn, card, foot, grow, header, hearSwitch, icon, meter, page, slider, sw } from '../ui.js';

const pick = (m) => ({ name: m.name, in_mix: m.in_mix, gain_db: m.gain_db, delay_ms: m.delay_ms });

function draft() {
  app.local.mix ??= { name: app.state.mix_name, mics: app.state.mics.slice(0, 8).map(pick) };
  app.local.before ??= structuredClone(app.local.mix);
  return app.local.mix;
}

let sending = false;
let again = false;
async function send() {
  again = true;
  if (sending) return;
  sending = true;
  while (again) {
    again = false;
    await call('mix_set', structuredClone(app.local.mix ?? app.local.sent));
  }
  sending = false;
}
function change(f) {
  f();
  app.local.sent = app.local.mix;
  app.render();
  send();
}

function micCard(m, live) {
  const on = sw(t('In the mix'), m.in_mix, (v) => change(() => { m.in_mix = v; }), t('{mic} in the mix', { mic: m.name }));
  const head = h('div', { class: 'row' }, h('div', { class: 'big grow cut', title: m.name }, m.name), on);
  if (!live?.present) return card({ 'data-key': m.name, style: 'padding:12px 20px' }, head, h('span', { class: 'dim' }, t('Not connected')));
  if (!m.in_mix) return card({ 'data-key': m.name, style: 'padding:12px 20px' }, head);
  const knob = (label, key, min, max, unit) => h('div', { style: 'flex:1 1 320px' },
    h('label', { style: 'display:flex;align-items:center;gap:12px;min-height:44px' },
      h('span', { style: 'min-width:56px', class: 'dim' }, t(label)),
      slider(Math.round(m[key]), min, max, (v) => change(() => { m[key] = v; })),
      h('span', { class: 'mono', style: 'width:70px;text-align:right' }, `${Math.round(m[key])} ${unit}`)));
  return card({ 'data-key': m.name }, head, meter(live.level_db, m.name),
    h('div', { class: 'row', style: 'gap:24px' },
      knob('Gain', 'gain_db', -30, 10, 'dB'), knob('Delay', 'delay_ms', 0, 250, 'ms'),
      !isSetup() && btn(t('Edit sound'), () => go('Sound', m.name))));
}

function view() {
  const st = app.state;
  const d = draft();
  const on = d.mics.filter((m) => m.in_mix).length;
  const cancel = async () => {
    if ((await call('mix_set', app.local.before)) !== undefined) go(isSetup() ? 'Setup' : 'Main');
  };
  const use = async () => {
    if (!(await seq(['mix_set', d], ['select_mic', { value: 'mix' }]))) return;
    if (isSetup()) step('tune');
    else if (await seq(['save'])) go('Main');
  };
  return page(
    header(),
    h('div', { class: 'row' },
      !isSetup() && btn(`← ${t('Home')}`, cancel),
      h('h1', { class: 'grow', tabindex: '-1' },
        h('label', { class: 'title' },
          h('input', { 'aria-label': t('Mixed mic name'), value: d.name, maxlength: 60, onchange: (e) => change(() => { d.name = e.target.value; }), oninput: (e) => { d.name = e.target.value; } }),
          icon('pen', 16)))),
    h('p', { class: 'dim' }, t('Mics switched on play together. Delay the closer ones until they stop sounding like an echo.')),
    card({ class: 'merged', 'aria-label': t('Merged result') },
      h('div', { class: 'row' },
        h('span', { class: 'amb' }, icon('mix', 26)),
        h('div', { class: 'grow' }, h('div', { class: 'big amb' }, t('Merged result')),
          h('span', { class: 'dim' }, t('{n} mics together, this is what callers hear', { n: on }))),
        hearSwitch()),
      meter(on ? st.level_db : null, t('mix')),
      h('span', { class: 'dim' }, t('One good mic usually sounds best. Compare with Hear myself.'))),
    h('div', { class: 'divide' }, h('h2', null, t('Mics going in · {n} of {all} on', { n: on, all: d.mics.length }))),
    d.mics.map((m) => micCard(m, st.mics.find((x) => x.name === m.name))),
    h('span', { class: 'dim' }, t('Every connected mic gets a row here, up to 8.')),
    foot(btn(isSetup() ? `← ${t('Back')}` : t('Cancel'), cancel), grow(),
      btn(isSetup() ? `${t('Use this mix')} →` : t('Save and use'), use, 'go', { disabled: on === 0 })));
}

export const Mix = { view };
export const SetupMix = { view };
