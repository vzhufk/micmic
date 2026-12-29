// F6, F7: guided tuning and the AI second opinion.
import { h, s } from '../dom.js';
import { t } from '../i18n.js';
import { tc } from '../core.js';
import { app, call, fail, go, isSetup, step } from '../app.js';
import { btn, card, copy, dim, foot, grow, header, highlight, icon, mark, meter, page, titleRow, tuneWay } from '../ui.js';
import { curve } from './sound.js';

const PHASE = {
  level: 'Level', room: 'Room', lines: 'Tune', takecheck: 'Takecheck', extra: 'Extra',
  measuring: 'Measure', findings: 'Findings', proposal: 'Compare', applied: 'Saved',
};
const follow = () => go(PHASE[app.tune.phase]);

async function then(name, args) {
  if ((await call(name, args)) !== undefined) follow();
}

async function leave() {
  if ((await call('tune_cancel')) === undefined) return;
  app.tune = null;
  go(isSetup() ? 'TuneOffer' : 'Main');
}

const tunePage = (title, now, ...kids) => page(header(), titleRow(title, leave), now != null && tuneWay(now), kids);
const waiting = () => tunePage(t('Tune my voice'), null, h('p', { class: 'dim', role: 'status' }, t('Loading…')));

/** A screen of a running tuning: polls it, and shows its errors. */
function screen(view, enter) {
  return {
    view: () => (app.tune ? view(app.tune) : waiting()),
    async enter() {
      if (!app.tune && (await call('tune_state')) === undefined) return;
      await enter?.(app.tune);
    },
    tick: () => call('tune_state'),
  };
}

const big = (text) => h('div', { class: 'big' }, text);

const Level = {
  async enter() {
    // Coming back from the room keeps the take; arriving any other way starts over.
    if (app.tune?.phase !== 'level' && !(app.route.arg === 'back' && app.tune)) await call('tune_start');
  },
  tick: () => call('tune_state'),
  view() {
    const tn = app.tune;
    if (!tn) return waiting();
    const v = tn.level.verdict;
    const code = { low: 'T1', loud: 'T2' }[v];
    const tip = (title, text) => card({ style: 'flex:1 1 200px' }, h('h2', null, t(title)), h('p', null, t(text)));
    return tunePage(t('Tune my voice'), 0,
      card({ style: 'gap:20px;padding:32px' },
        big(t('Talk as you do on calls, at your usual distance from the mic.')),
        meter(tn.level.db, t('your mic')),
        h('div', { class: 'row', role: 'status' },
          h('span', { class: `big grow ${v === 'good' ? 'good' : 'warn'}` }, mark(v === 'good' ? 'ok' : 'todo'),
            ` ${t({ good: 'Good', low: 'Too quiet', loud: 'Too loud' }[v])}`),
          h('span', { class: 'mono dim' }, `${Math.round(tn.level.db)} dBFS · ${t('peak')} ${Math.round(tn.level.peak)}`))),
      h('div', { class: 'row', style: 'align-items:stretch' },
        tip('Too quiet?', "Move closer, or raise the mic's input level."),
        tip('Too loud?', 'Lower the input level. Clipping cannot be undone later.'),
        tip('Headphones', 'Use them when you listen back. Nothing plays while recording.')),
      h('p', { class: 'dim' }, t('About two minutes. Nothing changes until you press Apply.')),
      foot(grow(), btn(t('Undo last tuning'), () => call('tune_undo')),
        btn(t('Sounds good'), () => (code ? fail({ code }) : go('Room')), 'go')));
  },
};

const ring = (percent, text, size) => h('div', {
  style: `flex:none;width:${size}px;height:${size}px;border-radius:99px;background:conic-gradient(var(--acc) 0 ${percent}%,var(--raise) 0);display:flex;align-items:center;justify-content:center`,
}, h('div', { style: `width:${size - 12}px;height:${size - 12}px;border-radius:99px;background:var(--card);display:flex;align-items:center;justify-content:center;font:700 40px var(--title)` }, text));

const Room = screen((tn) => tunePage(t('Tune my voice'), 1,
  card({ style: 'align-items:center;text-align:center;padding:48px;gap:20px' },
    ring(((3 - tn.room.seconds_left) / 3) * 100, tn.room.recording ? Math.ceil(tn.room.seconds_left) : '✓', 140),
    h('div', { class: 'big', role: 'status' }, tn.room.recording ? t('First the room: stay silent') : t('Room recorded')),
    h('p', { class: 'dim' }, t('No talking, typing or clicks. It records 3 seconds by itself.')),
    h('div', { style: 'align-self:stretch;text-align:left' }, meter(tn.level.db, t('room')))),
  foot(btn(`← ${t('Back')}`, () => go('Level', 'back')), grow(),
    btn(t('Record again'), () => call('tune_room')),
    btn(`${t('Next: read lines')} →`, () => go('Tune'), 'go', { disabled: tn.room.recording }))),
// Records by itself only for a new take: coming back keeps the recorded lines.
(tn) => tn.phase === 'level' && call('tune_room'));

const Tune = screen((tn) => {
  const n = tn.lines.length;
  const i = Math.min(n - 1, app.local.line ?? tn.current);
  const line = tn.lines[i];
  const rec = tn.lines.some((l) => l.status === 'recording');
  const live = line.status === 'recording';
  const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
  const done = tn.lines.filter((l) => l.status === 'done');
  const move = (d) => { app.local.line = i + d; app.render(); };
  const record = (index) => { app.local.line = null; call('tune_line', { index }); };
  return tunePage(t('Tune my voice'), 1,
    card({ style: 'align-items:center;text-align:center;padding:32px 48px;gap:16px' },
      h('div', { class: 'row', style: 'align-self:stretch;justify-content:space-between;flex-wrap:nowrap' },
        btn(`← ${t('Previous line')}`, () => move(-1), '', { disabled: i === 0 || rec }),
        ring((done.length / n) * 100, i + 1, 110),
        btn(`${t('Next line')} →`, () => move(1), '', { disabled: i >= n - 1 || rec })),
      h('span', { class: 'mono dim', role: 'status' }, t('line {n} of {all}', { n: i + 1, all: n })),
      live && h('div', { class: 'rec', role: 'timer' }, h('span', { class: 'dot' }), h('b', null, clock(line.seconds || 0)), h('span', null, t('recording…'))),
      big(line.text),
      h('p', { class: 'dim' }, t(line.hint)),
      line.problem && h('p', { class: 'warn' }, tc(line.problem)),
      h('div', { style: 'align-self:stretch;text-align:left' }, meter(tn.level.db, t('your mic'))),
      // The same command stops the line being recorded.
      btn(live ? ['■ ', t('Stop')] : line.status === 'done' ? t('Record again') : t('Start line'), () => record(i), live ? 'stop' : 'go', { style: 'min-width:220px', disabled: rec && !live }),
      done.length > 0 && h('div', { style: 'align-self:stretch;text-align:left;border-top:1px solid var(--line);padding-top:16px' },
        h('h2', { style: 'padding-bottom:8px' }, t('Recorded')),
        tn.lines.map((l, k) => l.status === 'done' && h('div', { class: 'line', style: 'min-height:56px', 'data-key': k },
          mark(l.problem ? 'todo' : 'ok'),
          h('span', { class: 'dim cut', style: 'flex:1' }, l.text),
          h('span', { class: `mono ${l.problem ? 'warn' : 'good'}` }, `${l.seconds.toFixed(1)} s · ${Math.round(l.db)} dBFS`),
          btn(icon('again'), () => record(k), '', { 'aria-label': t('Re-record this line'), title: t('Re-record'), style: 'width:44px;padding:0', disabled: rec }))))),
    foot(btn(`← ${t('Back')}`, () => go('Room')), grow(),
      btn(`${t('Finish recording')} →`, () => then('tune_analyse'), '', { disabled: rec || !done.length })));
});

const Takecheck = screen((tn) => tunePage(t('Take check'), 1,
  card({ style: 'align-items:center;text-align:center;padding:32px 28px 12px;gap:12px' },
    h('span', { 'aria-hidden': 'true', style: 'width:72px;height:72px;border-radius:99px;border:3px solid var(--warn);background:var(--soft);color:var(--warn);display:flex;align-items:center;justify-content:center;font:700 34px var(--body)' }, '!'),
    h('div', { class: 'big', style: 'font-size:24px' }, t("Let's record that again")),
    h('p', { class: 'dim' }, t('This take would not give a good result.')),
    h('div', { style: 'align-self:stretch;text-align:left;margin-top:12px' }, tn.issues.map((x) =>
      h('div', { class: 'line', style: 'min-height:72px;gap:16px' }, mark(x.mark),
        h('span', { class: 'grow' }, h('b', null, tc(x.title)), h('br'), dim(tc(x.note))),
        h('span', { class: `mono ${x.mark === 'todo' ? 'warn' : 'dim'}` }, x.value))))),
  foot(grow(), btn(t('Continue anyway'), () => then('tune_continue')), btn(t('Record again'), () => then('tune_room'), 'go'))));

const Extra = screen((tn) => {
  app.local.picked ??= tn.extra.map((x) => x.on);
  const picked = app.local.picked;
  const idx = picked.flatMap((on, i) => (on ? [i] : []));
  return tunePage(t('A few more sounds'), 1,
    card({ style: 'gap:0' },
      h('h2', { style: 'padding-bottom:12px' }, t('Two short lines each make the profile more exact.')),
      tn.extra.map((x, i) => h('label', { class: 'line', style: 'cursor:pointer' },
        h('input', { type: 'checkbox', checked: !!picked[i], onchange: (e) => { picked[i] = e.target.checked; app.render(); } }),
        h('span', { class: 'grow' }, t(x.title)),
        h('span', { class: `mono ${x.on ? 'warn' : 'dim'}` }, t(x.why))))),
    foot(grow(), btn(t('Skip'), () => then('tune_extra', { picked: [] })),
      btn(t('Record {n} short lines', { n: idx.length * 2 }), () => then('tune_extra', { picked: idx }), 'go', { disabled: !idx.length })));
});

const Measure = screen((tn) => tunePage(t('Tune my voice'), 2,
  card({ role: 'status', style: 'gap:0' },
    h('h2', { style: 'padding-bottom:12px' }, t('Measuring, a few seconds. All on this computer.')),
    tn.progress.map((p) => h('div', { class: 'line' },
      mark({ ok: 'ok', wait: 'busy' }[p.status] || 'wait'),
      h('span', { class: 'grow' }, t(p.title)), h('span', { class: 'mono dim' }, tc(p.note))))),
  foot(grow(), btn(`${t('Next')} →`, follow, 'go', { disabled: tn.phase === 'measuring' }))));

const Findings = screen((tn) => {
  const stat = (title, value, note) => card({ style: 'flex:1 1 150px;gap:4px' }, h('h2', null, t(title)), big(value), h('span', { class: 'mono dim' }, t(note)));
  const st = tn.stats;
  return tunePage(t('Tune my voice'), 2,
    h('div', { class: 'row', style: 'align-items:stretch' },
      stat('Your pitch', `${Math.round(st.pitch_hz)} Hz`, 'median'),
      stat('Voice over room', `${Math.round(st.snr_db)} dB`, 'noise'),
      stat('Level', `${Math.round(st.level_db)} dBFS`, 'talking'),
      stat('Peaks', `${Math.round(st.peak_db)} dBFS`, 'headroom')),
    card({ style: 'gap:0' }, h('h2', { style: 'padding-bottom:12px' }, t('What I hear')),
      tn.findings.map((f) => h('div', { class: 'line', style: 'min-height:52px' },
        mark({ OK: 'ok', INFO: 'info', FIX: 'todo' }[f.tag]), h('span', { class: 'grow' }, tc(f.text))))),
    foot(grow(), btn(t('Record more sounds'), () => go('Extra')), btn(t('Record again'), () => then('tune_room')),
      btn(`${t('See the proposal')} →`, () => then('tune_continue'), 'go')));
});

function toneCurve(now, proposed) {
  const d = (v) => curve(v.map((db, i) => [(i / Math.max(1, v.length - 1)) * 800, 95 - db * 6]));
  return s('svg', { viewBox: '0 0 800 190', preserveAspectRatio: 'none', role: 'img', 'aria-label': t('Tone curve: now dashed, proposed solid'), style: 'width:100%;height:130px' },
    s('path', { d: 'M0 47H800M0 95H800M0 142H800', stroke: 'var(--line)', fill: 'none' }),
    s('path', { d: d(now), fill: 'none', stroke: 'var(--dim)', 'stroke-width': 2, 'stroke-dasharray': '6 6' }),
    s('path', { d: d(proposed), fill: 'none', stroke: 'var(--acc)', 'stroke-width': 3 }));
}

// The design's wording for the options the core offers.
const OPTIONS = { gentle: 'Proposed · gentle', normal: 'Proposed · normal', strong: 'Proposed · strong' };
const titleOf = (o) => tc(OPTIONS[o.id] && o.title.startsWith('Proposed') ? OPTIONS[o.id] : o.title);

function choices(options, picked) {
  app.picked = picked;
  return h('div', { role: 'radiogroup', 'aria-label': t('What to apply') }, options.map((o) =>
    h('div', { class: 'line', style: 'min-height:64px', 'data-key': o.id },
      h('label', { class: 'row grow', style: 'gap:12px;cursor:pointer' },
        h('input', { type: 'radio', name: 'pick', checked: o.id === picked, onchange: () => { app.local.pick = o.id; app.render(); } }),
        h('span', null, h('b', null, titleOf(o)), h('br'), dim(tc(o.note)))),
      btn(`▶ ${t('Play')}`, () => call('tune_play', { which: o.id }), '', { 'aria-label': `${t('Play')} ${titleOf(o)}` }))));
}

const pickedOf = (tn, fallback) => app.local.pick || fallback || tn.picked || 'normal';

const Compare = screen((tn) => {
  const picked = pickedOf(tn);
  return tunePage(t('Tune my voice'), 3,
    card({},
      h('div', { class: 'row' }, h('h2', { class: 'grow' }, t('Same excerpt, same loudness')),
        h('span', { class: 'mono dim' }, `┄ ${t('now')}`), h('span', { class: 'mono amb' }, `━ ${t('proposed')}`)),
      toneCurve(tn.curve_now, tn.curve_proposed),
      h('p', { class: 'dim' }, t('Pick one to apply. Play each to compare.')),
      choices(tn.options.filter((o) => o.id !== 'ai'), picked)),
    card({ style: 'gap:0' },
      h('div', { class: 'row', style: 'padding-bottom:12px' },
        h('h2', { class: 'grow' }, t('Start from “{name}”, then fix in chain order', { name: tc(tn.start_from) })),
        h('span', { class: 'mono' }, `${t('score')} ${tn.score_before.toFixed(1)} → `, h('b', { class: 'good' }, tn.score_after.toFixed(1)), ` · ${t('lower is better')}`)),
      tn.fixes.map((f, i) => h('div', { class: 'line' }, h('span', { class: 'mono amb', style: 'width:16px' }, i + 1),
        h('span', { class: 'grow' }, tc(f.text)), h('span', { class: 'mono dim' }, tc(f.effect))))),
    app.local.details && card({ style: 'gap:0' }, h('h2', { style: 'padding-bottom:12px' }, t('What I hear')),
      tn.findings.map((f) => h('div', { class: 'line' }, mark({ OK: 'ok', INFO: 'info', FIX: 'todo' }[f.tag]), h('span', { class: 'grow' }, tc(f.text))))),
    card({ style: 'border:1.5px dashed var(--acc)' },
      h('div', { class: 'row' }, h('span', { class: 'amb' }, icon('spark', 26)),
        h('div', { class: 'grow' }, big(t('Want a second opinion?')), dim(t('Ask your own AI assistant, then paste its answer back.'))),
        btn(`${t('Ask an AI')} →`, () => go('AskAI'), 'sel'))),
    foot(btn(`← ${t('Back')}`, () => go('Findings')), grow(),
      btn(t('Details'), () => { app.local.details = !app.local.details; app.render(); }, '', { 'aria-expanded': String(!!app.local.details) }),
      btn(t('Apply'), () => then('tune_apply', { which: picked }), 'go')));
});

const Saved = screen(() => {
  const name = app.local.name ?? t('My voice');
  const done = async () => {
    if ((await call('tune_cancel')) === undefined) return;
    app.tune = null;
    if (isSetup()) step('login');
    else go('Main');
  };
  return tunePage(t('Your enhanced profile'), null,
    card({ style: 'border-color:var(--good);padding:28px' },
      h('div', { class: 'big good', role: 'status' }, `✓ ${app.local.saved ? t('Profile saved.') : t('Applied. Callers hear it now.')}`),
      h('label', { style: 'display:flex;flex-direction:column;gap:6px' }, h('span', { class: 'dim' }, t('Name your enhanced profile')),
        h('input', { class: 'field', value: name, maxlength: 60, oninput: (e) => { app.local.name = e.target.value; app.local.saved = false; app.render(); } })),
      h('div', { class: 'row' },
        btn(t('Save profile'), async () => {
          if ((await call('tune_name', { name: name.trim() })) !== undefined) { app.local.saved = true; app.render(); }
        }, 'go', { disabled: !name.trim() }),
        app.tune?.picked !== 'keep' && btn(t('Undo'), async () => { if ((await call('tune_undo')) !== undefined && (await call('tune_cancel')) !== undefined) { app.tune = null; go(isSetup() ? 'TuneOffer' : 'Main'); } }))),
    card({}, h('h2', null, t('One more thing')),
      h('p', null, t('Turn off noise suppression and automatic volume in your call app. micmic does both, and doing it twice causes artefacts.'))),
    foot(grow(), btn(t('Done'), done, 'go')));
});

const AskAI = screen(() => {
  const prompt = app.local.prompt || '';
  return tunePage(t('Ask an AI'), 3,
    card({},
      h('div', { class: 'row' }, h('h2', { class: 'grow' }, `1 · ${t('Copy the prompt into your AI assistant')}`),
        btn(app.local.copied ? t('Copied') : t('Copy prompt'), () => copy(prompt), 'go', { disabled: !prompt })),
      h('div', { class: 'code', tabindex: 0 }, highlight(prompt)),
      h('span', { class: 'dim' }, t('Settings and measured numbers only. No audio leaves this computer.'))),
    card({},
      h('h2', null, `2 · ${t('Paste the answer: commands or a profile')}`),
      h('div', { class: 'paste' },
        h('div', { class: 'code', 'aria-hidden': 'true' }, highlight(app.local.answer ?? app.ai?.text ?? ''), '\n'),
        h('textarea', { class: 'code', 'aria-label': t('The AI answer'), spellcheck: 'false', value: app.local.answer ?? app.ai?.text ?? '',
          oninput: (e) => { app.local.answer = e.target.value; app.render(); },
          onscroll: (e) => { e.target.previousSibling.scrollTop = e.target.scrollTop; } })),
      h('span', { class: 'dim' }, t('micmic reads the settings from it. It never runs what you paste.'))),
    foot(btn(`← ${t('Back')}`, () => go('Compare')), grow(),
      btn(`${t('Check answer')} →`, async () => {
        const text = app.local.answer ?? app.ai?.text ?? '';
        const r = await call('ai_read', { text });
        if (!r) return;
        app.ai = { ...r, text };
        go(r.kind === 'profile' ? 'AIProfile' : 'AICommands');
      }, 'go')));
}, async () => {
  const local = app.local;
  const r = await call('ai_prompt');
  if (r) { local.prompt = r.text; app.render(); }
});

function profileTitle(text) {
  try {
    return String(JSON.parse(text.slice(text.indexOf('{'), text.lastIndexOf('}') + 1)).name || '');
  } catch {
    return '';
  }
}

const answer = (kind) => screen((tn) => {
  const ai = app.ai;
  if (!ai) return tunePage(t('The AI answer'), 3, foot(grow(), btn(t('Paste again'), () => go('AskAI'), 'go')));
  const picked = pickedOf(tn, 'ai');
  const profile = kind === 'profile';
  const options = [
    { id: 'keep', title: 'Keep what I have now', note: 'Your current settings, nothing changes' },
    { id: 'normal', title: "micmic's proposal", note: 'Worked out from your take, without the AI' },
    { id: 'ai', title: profile ? 'AI profile' : 'AI commands', note: 'The changes listed above' },
  ];
  return tunePage(t('The AI answer'), 3,
    card({ style: 'border-color:var(--good)' },
      h('div', { class: 'big good' }, mark('ok'), ` ${profile
        ? t('Read as a profile: “{name}”', { name: profileTitle(ai.text) })
        : t('Read as commands · {n} settings', { n: ai.changes.length })}`),
      profile
        ? h('div', { class: 'code' }, highlight(ai.text.slice(0, 600)))
        : h('span', { class: 'dim' }, t('Unknown settings are skipped, and values are kept inside their limits.'))),
    card({ style: 'gap:0' }, h('h2', { style: 'padding-bottom:12px' }, t('What would change · now → suggested')),
      ai.changes.map((c) => h('div', { class: 'line' }, h('span', { class: 'grow' }, t(c.label)),
        h('span', { class: 'mono dim' }, c.now), h('span', { class: 'mono dim' }, '→'),
        h('span', { class: 'mono amb', style: 'width:90px' }, c.suggested)))),
    card({}, h('h2', null, t('Listen first · same excerpt, same loudness')),
      h('p', { class: 'dim' }, t('Pick one to apply. Play each to compare.')), choices(options, picked)),
    foot(btn(`← ${t('Back')}`, () => go('AskAI')), grow(),
      btn(t('Save as profile'), async () => {
        if (profile) {
          if ((await call('profile_import', { json: ai.text })) !== undefined) go('Main');
        } else then('tune_apply', { which: 'ai' });
      }),
      btn(t('Apply'), () => then('tune_apply', { which: picked }), 'go')));
});

export default {
  Level, Room, Tune, Takecheck, Extra, Measure, Findings, Compare, Saved, AskAI,
  AICommands: answer('commands'), AIProfile: answer('profile'),
};
