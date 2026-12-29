// F5, F10, F11: new profile, settings, check.
import { h } from '../dom.js';
import { t } from '../i18n.js';
import { tc } from '../core.js';
import { app, call, go, isSetup, step } from '../app.js';
import { btn, card, dim, dropdown, flag, foot, grow, header, link, mark, page, row, slider, sw, titleRow, speakerWarning } from '../ui.js';
import { profileName } from './home.js';

function newProfileView() {
  const st = app.state;
  const l = app.local;
  l.from ??= 'current';
  const builtins = st.profiles.filter((p) => p.kind === 'builtin');
  l.builtin ??= builtins[0]?.id;
  const current = st.profiles.find((p) => p.id === st.profile);
  const name = l.name ?? t('My calls');
  const choice = (value, title, note, extra) => h('label', { class: 'line', style: 'min-height:64px;cursor:pointer' },
    h('input', { type: 'radio', name: 'from', checked: l.from === value, onchange: () => { l.from = value; app.render(); } }),
    h('span', { class: 'grow' }, h('b', null, title), h('br'), dim(note)), extra);
  const create = async () => {
    const from = l.from === 'builtin' ? l.builtin : l.from;
    if ((await call('profile_new', { name: name.trim(), from })) !== undefined) go('Sound');
  };
  return page(header(), titleRow(t('New profile')),
    card({}, h('label', { style: 'display:flex;flex-direction:column;gap:6px' }, h('span', { class: 'dim' }, t('Name')),
      h('input', { class: 'field', value: name, maxlength: 60, oninput: (e) => { l.name = e.target.value; app.render(); } }))),
    card({ style: 'gap:0' },
      h('h2', { style: 'padding-bottom:12px' }, t('Start from')),
      choice('current', t('Copy of {name}', { name: current ? profileName(current) : '' }), t('Start from what you use now')),
      choice('flat', t('Flat'), t('Everything off, shape it yourself')),
      choice('builtin', t('From a built-in'), t('Pick one, then change it'),
        l.from === 'builtin' && h('select', { class: 'btn', 'aria-label': t('From a built-in'), value: l.builtin, onchange: (e) => { l.builtin = e.target.value; } },
          builtins.map((p) => h('option', { value: p.id }, profileName(p)))))),
    foot(link(t('Cancel'), 'Main'), grow(), btn(t('Create and edit'), create, 'go', { disabled: !name.trim() })));
}

async function exportProfile() {
  const r = await call('profile_export_file');
  if (!r) return;
  app.local.note = t('Exported {file}', { file: r.filename });
  app.render();
}

async function importProfile(e) {
  const file = e.target.files[0];
  e.target.value = '';
  if (!file) return;
  if ((await call('profile_import', { json: (await file.text()).slice(0, 70000) })) !== undefined) {
    app.local.note = t('Profile imported.');
    app.render();
  }
}

// Deleting takes two clicks: the first turns the row into a question.
function ownProfiles() {
  const mine = app.state.profiles.filter((p) => p.kind === 'user' || p.kind === 'adaptive');
  const ask = (id) => { app.local.doomed = id; app.render(); };
  const remove = async (id) => { if ((await call('profile_delete', { id })) !== undefined) ask(null); };
  return mine.map((p) => (app.local.doomed === p.id
    ? row(profileName(p), t('Delete {name}? This cannot be undone.', { name: profileName(p) }), null,
      btn(t('Cancel'), () => ask(null)), btn(t('Delete'), () => remove(p.id), 'stop'))
    : row(profileName(p), '', null, btn(t('Delete'), () => ask(p.id)))));
}

function settingsView() {
  const st = app.state;
  const lang = st.languages.find((x) => x.code === st.language) || st.languages[0];
  const line = (title, note, ...tail) => row(title, note, null, ...tail);
  const section = (title, ...lines) => card({ style: 'gap:0' }, h('h2', { style: 'padding-bottom:12px' }, title), lines);
  return page(header(), titleRow(t('Settings')),
    section(t('Listening'), line(t('Listening device'), speakerWarning() || t('Used by Hear myself'),
      dropdown(h('span', { class: 'grow' }, st.phones || t('System default')), [
        ...[...st.headphones, ...st.speakers].map((p) => ({ label: p, sel: p === st.phones, pick: () => call('select_phones', { value: p }) })),
      ], { style: 'flex:0 1 260px' })),
      line(t('Hearing volume'), t('Only for your ears. Callers are not affected.'),
        slider(Math.round(st.hear_db), -30, 0, (db) => call('set_hear_level', { db }), { 'aria-label': t('Hearing volume'), 'aria-valuetext': `${Math.round(st.hear_db)} dB` }),
        h('span', { class: 'mono dim', style: 'width:64px;text-align:right' }, `${Math.round(st.hear_db)} dB`))),
    section(t('Profiles'),
      line(t('Import a profile'), t('Add one from a file'),
        h('input', { type: 'file', id: 'import', accept: '.json,application/json', hidden: true, onchange: importProfile }),
        btn(t('Import…'), () => document.getElementById('import').click())),
      line(t('Export current profile'), t('Save it as a file to share'), btn(t('Export…'), exportProfile)),
      app.local.note && h('span', { class: 'good', role: 'status' }, app.local.note),
      ownProfiles()),
    section(t('App'),
      line(t('Language'), t('Follows your computer until you pick one'),
        dropdown([flag(lang.code), h('span', { class: 'grow' }, lang.name)], [
          !st.language_auto && { label: t('Follow my computer'), pick: () => call('set_language', { code: null }) },
          ...st.languages.map((x) => ({ label: [flag(x.code), x.name], sel: x.code === st.language, pick: () => call('set_language', { code: x.code }) })),
        ], { style: 'flex:none;width:220px', 'aria-label': `${t('Language')}: ${lang.name}` })),
      line(t('Start at login'), t('Keeps working after a restart'), sw('', st.login, (on) => call('login_set', { on }), t('Start at login'))),
      line(t('Dynamic adjustment'), t('Suggests small tone and level tweaks as you talk. No audio is saved or sent.'),
        sw('', st.adaptive, (on) => call('adaptive_set', { on }), t('Dynamic adjustment'))),
      line(t('Check my setup'), t('Looks for problems and says how to fix them'), link(t('Open'), 'Check')),
      line(t('Setup'), t('Go through the first-time steps again. Your profiles and settings are kept.'),
        btn(t('Restart onboarding process'), () => step('language'))),
      line(t('Terminal'), t('Every setting also works from the command line'), h('span', { class: 'mono dim' }, 'micmic show'))),
    foot(grow(), link(t('Done'), 'Main', 'go')));
}

async function runCheck() {
  const local = app.local;
  local.report = null;
  app.render();
  const r = await call('check');
  if (r) { local.report = r; app.render(); }
}

function checkView() {
  const r = app.local.report;
  return page(header(), titleRow(t('Check')),
    !r && card({ role: 'status' }, h('div', { class: 'row' }, mark('busy'), t('Checking…'))),
    r?.problems.map((p) => card({ style: 'border-color:var(--warn)' },
      h('div', { class: 'row' },
        h('div', { class: 'grow' }, h('div', { class: 'big warn' }, mark('todo'), ` ${tc(p.title)}`), h('p', { class: 'dim' }, tc(p.note))),
        p.action && btn(t(p.action_label), async () => { if ((await call(p.action, p.action === 'login_set' ? { on: true } : undefined)) !== undefined) runCheck(); }, 'go')))),
    r && card({ style: 'gap:0' },
      h('h2', { style: 'padding-bottom:12px' }, r.problems.length ? t('Everything else is fine') : t('Everything is fine')),
      r.fine.map((f) => h('div', { class: 'line' }, mark('ok'), h('span', { class: 'grow' }, tc(f.title)), h('span', { class: 'mono dim' }, tc(f.note))))),
    card({}, h('h2', null, t('Same thing in a terminal')), h('div', { class: 'mono' }, '$ micmic check')),
    // During setup there is no Home button: go back to the screen that asked for the check.
    foot(isSetup() && btn(`← ${t('Back')}`, () => history.back()), grow(), btn(t('Run again'), runCheck, 'go', { disabled: !r })));
}

export const NewProfile = { view: newProfileView };
export const Settings = { view: settingsView };
export const Check = { view: checkView, enter: runCheck };
