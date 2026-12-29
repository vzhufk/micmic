// F4: the sound editor. Every change sends the whole settings back to the core.
import { h, s } from '../dom.js';
import { t } from '../i18n.js';
import { app, call, go } from '../app.js';
import { btn, card, foot, grow, header, hearSwitch, page, slider } from '../ui.js';

const LO = 50;
const SPAN = Math.log(12000 / LO);
const X = (hz) => (800 * Math.log(hz / LO)) / SPAN;
const Y = (db) => 95 - db * 6;
const hzAt = (x) => Math.min(16000, Math.max(40, LO * Math.exp((x / 800) * SPAN)));
const dbAt = (y) => Math.round(Math.min(12, Math.max(-12, (95 - y) / 6)) * 2) / 2;
const fmtHz = (hz) => (hz >= 1000 ? `${(hz / 1000).toFixed(1)} kHz` : `${Math.round(hz)} Hz`);
const signed = (db) => `${db > 0 ? '+' : ''}${db.toFixed(1)} dB`;

const layer = () => app.route.arg || 'mix';

let sending = false;
let pending = null;
async function send() {
  if (sending) return;
  sending = true;
  while (pending) {
    const args = pending;
    pending = null;
    const r = await call('sound_set', args);
    // Keep the newer local edit if one arrived meanwhile.
    if (r && !pending && app.route.name === 'Sound' && args.layer === layer()) app.local.sound = r;
  }
  sending = false;
  app.render();
}

function edit(f) {
  const snd = app.local.sound;
  f(snd.settings, snd);
  pending = { layer: layer(), settings: structuredClone(snd.settings) };
  app.render();
  send();
}

function setBand(i, hz, db) {
  edit((set, snd) => {
    snd.bands[i] = { hz, db };
    set.eq[i] = { on: true, kind: 'peak', freq_hz: Math.round(hz), gain_db: db, q: set.eq[i]?.q || 1 };
    app.local.band = i;
  });
}

/** Smooth path through the points (Catmull-Rom). */
export function curve(pts) {
  if (pts.length < 2) return '';
  const all = [[0, pts[0][1]], ...pts, [800, pts.at(-1)[1]]];
  let d = `M${all[0]}`;
  for (let i = 0; i < all.length - 1; i++) {
    const [a, b, c, e] = [all[i - 1] || all[i], all[i], all[i + 1], all[i + 2] || all[i + 1]];
    d += `C${b[0] + (c[0] - a[0]) / 6},${b[1] + (c[1] - a[1]) / 6} ${c[0] - (e[0] - b[0]) / 6},${c[1] - (e[1] - b[1]) / 6} ${c}`;
  }
  return d;
}

const REGIONS = [[150, 'boom'], [350, 'thick'], [700, 'boxy'], [1500, 'nasal'], [6000, 'muffled consonants'], [Infinity, 'dull top']];
const TOP = { boom: 'thin', thick: 'thin', boxy: 'hollow', nasal: 'distant', 'muffled consonants': 'muffled consonants', 'dull top': 'dull top' };
const regionAt = (i) => REGIONS.find(([hz]) => hzAt(((i + 0.5) / 24) * 800) < hz)[1];

function hints(avg, ghost) {
  const diff = avg.map((v, i) => v - ghost[i]);
  const hi = diff.indexOf(Math.max(...diff));
  const lo = diff.indexOf(Math.min(...diff));
  const label = (i, text, fill) => s('text', {
    x: Math.min(700, Math.max(100, ((i + 0.5) * 800) / 24)), y: 14, 'text-anchor': 'middle', fill, 'font-size': 14, 'font-weight': 600,
  }, text);
  return [
    diff[hi] > 0.1 && label(hi, `▼ ${t('Cut here')} · ${t(regionAt(hi))}`, 'var(--warn)'),
    diff[lo] < -0.1 && label(lo, `▲ ${t('Boost here')} · ${t(TOP[regionAt(lo)])}`, 'var(--acc)'),
  ];
}

function eq() {
  const snd = app.local.sound;
  const live = app.local.live || snd.ghost.map(() => 0);
  const bars = snd.ghost.map((g, i) => {
    const x = 8 + i * 33.25;
    const hgt = Math.max(0, Math.min(1, live[i])) * 165;
    const gh = g * 165;
    return [
      s('rect', { x, y: 190 - hgt, width: 19, height: hgt, rx: 2, fill: 'var(--acc)', opacity: '.38' }),
      s('rect', { x, y: 190 - hgt, width: 19, height: Math.max(0, hgt - gh > 12 ? hgt - gh : 0), rx: 2, fill: 'var(--warn)' }),
      s('rect', { x: x + 0.75, y: 190 - gh + 0.75, width: 17.5, height: Math.max(0, gh - 1.5), rx: 1.5, fill: 'none', stroke: 'var(--ink)', 'stroke-opacity': '.6' }),
    ];
  });
  const at = (e) => {
    const r = e.currentTarget.ownerSVGElement.getBoundingClientRect();
    return [((e.clientX - r.left) / r.width) * 800, ((e.clientY - r.top) / r.height) * 190];
  };
  const points = snd.bands.map((b, i) => s('circle', {
    class: 'eqp', cx: X(b.hz), cy: Y(b.db), r: 10, fill: 'var(--card)', stroke: 'var(--acc)', 'stroke-width': 3, tabindex: 0,
    role: 'slider', 'aria-label': t('Band {n}, {hz}', { n: i + 1, hz: fmtHz(b.hz) }),
    'aria-valuenow': b.db, 'aria-valuemin': -12, 'aria-valuemax': 12, 'aria-valuetext': `${fmtHz(b.hz)}, ${signed(b.db)}`,
    style: 'cursor:grab',
    onfocus: () => { app.local.band = i; },
    onpointerdown: (e) => { e.currentTarget.setPointerCapture(e.pointerId); e.currentTarget.focus(); app.local.drag = i; e.preventDefault(); },
    onpointermove: (e) => {
      if (app.local.drag !== i) return;
      const [x, y] = at(e);
      setBand(i, hzAt(x), dbAt(y));
    },
    onpointerup: () => { app.local.drag = null; },
    onpointercancel: () => { app.local.drag = null; },
    onkeydown: (e) => {
      const move = { ArrowUp: [1, 0.5], ArrowDown: [1, -0.5], ArrowRight: [2 ** (1 / 12), 0], ArrowLeft: [2 ** (-1 / 12), 0] }[e.key];
      if (!move) return;
      e.preventDefault();
      setBand(i, Math.min(16000, Math.max(40, b.hz * move[0])), Math.min(12, Math.max(-12, b.db + move[1])));
    },
  }));
  return s('svg', { class: 'eq', viewBox: '0 0 800 190', role: 'group', 'aria-label': t('Equaliser with eight bands'), style: 'width:100%;height:auto;overflow:visible' },
    s('path', { d: 'M0 47H800M0 95H800M0 142H800', stroke: 'var(--line)', fill: 'none' }),
    s('g', null, bars),
    s('g', null, hints(app.local.avg || live, snd.ghost)),
    s('path', { d: curve(snd.bands.map((b) => [X(b.hz), Y(b.db)]).sort((a, b) => a[0] - b[0])), fill: 'none', stroke: 'var(--acc)', 'stroke-width': 3 }),
    points);
}

const lead = (title, note, width = 200) => h('span', { style: `flex:0 1 auto;min-width:${width}px;max-width:40%` },
  note ? [h('b', null, title), h('br'), h('span', { class: 'dim' }, note)] : title);

function knob(label, note, value, min, max, text, set, width = 200) {
  return h('label', { class: 'line', style: note ? 'min-height:64px' : null },
    lead(label, note, width),
    slider(value, min, max, set, { 'aria-label': label, 'aria-valuetext': text }),
    h('span', { class: 'mono dim', style: 'width:64px;text-align:right' }, text));
}

const MODES = [['off', 'Off', 'Off'], ['spectral', 'Gentle', 'Gentle: steady hiss'], ['rnnoise', 'Strong', 'Strong: fans, keyboard']];

function view() {
  const snd = app.local.sound;
  const title = app.route.arg ? `${t('Sound')} · ${app.route.arg}` : t('Sound');
  const head = [header(), h('div', { class: 'row' },
    btn(`← ${app.route.arg ? t('Back') : t('Home')}`, () => go(app.route.arg ? 'Mix' : 'Main')),
    h('h1', { class: 'grow', tabindex: '-1' }, title), hearSwitch())];
  if (!snd) return page(head, h('p', { class: 'dim', role: 'status' }, t('Loading…')));
  const set = snd.settings;
  const i = app.local.band ?? 0;
  const band = snd.bands[i];
  const ess = set.deess.on ? Math.round(Math.min(100, Math.max(1, (-4 - set.deess.thresh_db) * 4))) : 0;
  const essName = ess === 0 ? t('off') : ess < 34 ? t('light') : ess < 67 ? t('medium') : t('strong');
  const pop = set.depop.on ? Math.round(set.depop.max_db) : 0;
  const signedInt = (v, unit) => `${v > 0 ? '+' : ''}${Math.round(v)} ${unit}`;
  const mode = MODES.find((m) => m[0] === set.denoise.mode) || MODES[0];
  return page(head,
    card({},
      h('div', { class: 'row legend' },
        h('h2', { class: 'grow', style: 'flex:1 1 260px' }, t('Equaliser · talk, then drag points until the bars fill the ghosts')),
        h('span', { class: 'mono dim' }, t('keys: Tab, then ↑↓ level, ←→ pitch')),
        h('span', { class: 'mono amb' }, `▮ ${t('you, live')}`),
        h('span', { class: 'mono dim' }, `▯ ${t('ghost: clear speech')}`),
        band && h('span', { class: 'mono dim' }, `${t('band {n}', { n: i + 1 })} · ${fmtHz(band.hz)} · ${signed(band.db)}`)),
      eq(),
      h('div', { class: 'axis mono', 'aria-hidden': 'true' }, ['50 Hz', '200', '800', '3k', '12k'].map((a) => h('span', null, a)))),
    card({ style: 'gap:0' },
      h('h2', { style: 'padding-bottom:12px' }, t('Noise cancelling')),
      h('div', { class: 'line', style: 'min-height:64px' },
        lead(t('Mode'), t(mode[2])),
        h('div', { class: 'seg', role: 'radiogroup', 'aria-label': t('Noise cancelling') }, MODES.map(([value, label]) =>
          h('label', null,
            h('input', { type: 'radio', name: 'nc', checked: set.denoise.mode === value, onchange: () => edit((x) => { x.denoise.mode = value; }) }),
            h('span', null, t(label)))))),
      knob(t('Amount'), t('Lower if your voice sounds watery'), Math.round(set.denoise.amount), 0, 100,
        `${Math.round(set.denoise.amount)} %`, (v) => edit((x) => { x.denoise.amount = v; })),
      knob(t('Quieten pauses'), t('Turns down the room between words'), Math.round(set.gate_depth_db), 0, 40,
        `${Math.round(set.gate_depth_db)} dB`, (v) => edit((x) => { x.gate_depth_db = v; }))),
    card({ style: 'gap:0' },
      h('h2', { style: 'padding-bottom:12px' }, t('Dynamics and clean-up')),
      knob(t('Input gain'), null, Math.round(set.input_gain_db), -24, 24, signedInt(set.input_gain_db, 'dB'), (v) => edit((x) => { x.input_gain_db = v; }), 130),
      knob(t('Auto level'), null, Math.round(set.target_db), -30, -10, `${Math.round(set.target_db)} dB`, (v) => edit((x) => { x.target_db = v; }), 130),
      knob(t('Compressor'), null, Math.round(set.comp_ratio * 2), 2, 16, `${Math.round(set.comp_ratio * 2) / 2}:1`, (v) => edit((x) => { x.comp_ratio = v / 2; }), 130),
      knob(t('De-esser'), null, ess, 0, 100, essName, (v) => edit((x) => {
        x.deess.on = v > 0;
        if (v > 0) x.deess.thresh_db = -4 - v / 4;
      }), 130),
      knob(t('De-popper'), null, pop, 0, 24, pop ? `${pop} dB` : t('off'), (v) => edit((x) => {
        x.depop.on = v > 0;
        if (v > 0) x.depop.max_db = v;
      }), 130),
      knob(t('Output level'), null, Math.round(set.output_gain_db), -24, 12, signedInt(set.output_gain_db, 'dB'), (v) => edit((x) => { x.output_gain_db = v; }), 130)),
    card({ style: 'gap:0' },
      h('h2', { style: 'padding-bottom:12px' }, t('Voice effects')),
      knob(t('Pitch'), null, Math.round(set.fx.pitch_st), -12, 12, signedInt(set.fx.pitch_st, 'st'), (v) => edit((x) => { x.fx.pitch_st = v; }), 130),
      knob(t('Voice size'), null, Math.round(set.fx.formant_st), -6, 6, signedInt(set.fx.formant_st, 'st'), (v) => edit((x) => { x.fx.formant_st = v; }), 130),
      knob(t('Reverb'), null, Math.round(set.fx.reverb_pct), 0, 100, `${Math.round(set.fx.reverb_pct)} %`, (v) => edit((x) => { x.fx.reverb_pct = v; }), 130),
      knob(t('Echo'), null, Math.round(set.fx.echo_pct), 0, 100, `${Math.round(set.fx.echo_pct)} %`, (v) => edit((x) => { x.fx.echo_pct = v; }), 130),
      knob(t('Echo time'), null, Math.round(set.fx.echo_ms), 20, 1000, `${Math.round(set.fx.echo_ms)} ms`, (v) => edit((x) => { x.fx.echo_ms = v; }), 130)),
    app.local.naming && card({},
      h('label', { style: 'display:flex;flex-direction:column;gap:6px' }, h('span', { class: 'dim' }, t('Name')),
        h('input', { class: 'field', value: app.local.name ?? t('My voice'), maxlength: 60, oninput: (e) => { app.local.name = e.target.value; } })),
      h('div', { class: 'row' }, btn(t('Save profile'), async () => {
        const args = { name: (app.local.name ?? t('My voice')).trim(), layer: layer() };
        if ((await call('profile_save', args)) !== undefined) go('Main');
      }, 'go'))),
    foot(grow(),
      btn(t('Reset'), async () => {
        const r = await call('sound_reset', { layer: layer() });
        if (r) { app.local.sound = r; app.render(); }
      }),
      btn(t('Save as profile'), () => { app.local.naming = true; app.render(); }, 'go')));
}

export const Sound = {
  view,
  async enter() {
    const local = app.local;
    const r = await call('sound_get', { layer: layer() });
    if (r && local === app.local) app.local.sound = r;
  },
  async tick() {
    const local = app.local;
    const live = await call('spectrum');
    if (!live || local !== app.local) return;
    local.live = live;
    local.avg = local.avg ? local.avg.map((v, i) => v * 0.95 + live[i] * 0.05) : live;
  },
};
