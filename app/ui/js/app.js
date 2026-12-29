// Shared context: the last state from the core, the route, and command calls.
// The UI keeps no business state; `local` is per screen and dies on navigation.
import { invoke } from './bridge.js';
import { load } from './i18n.js';

export const app = {
  state: null,
  tune: null,
  errors: [],
  route: { name: 'Main', arg: null },
  local: {},
  toast: null,
  render: () => {},
};

export function go(name, arg) {
  const hash = `#/${name}${arg ? `/${encodeURIComponent(arg)}` : ''}`;
  if (location.hash === hash) dispatchEvent(new Event('hashchange'));
  else location.hash = hash;
}

async function take(r) {
  if (r && r.languages) {
    app.state = r;
    await load(r.language);
  } else if (r && r.phase) app.tune = r;
}

export function fail(e) {
  const code = e?.code || 'E_OTHER';
  const known = app.errors.find((x) => x.code === code);
  // Without any state (say, a broken settings file) there is still a screen to draw.
  app.state ??= {
    os: '', language: 'en', languages: [{ code: 'en', name: 'English' }], setup: { done: false, step: 'language' },
    air: 'off', mics: [], profiles: [], outputs: [], headphones: [], speakers: [],
  };
  if (known) {
    app.errorDetail = e.detail || '';
    if (app.route.name === known.screen) app.render();
    else go(known.screen);
  } else {
    app.toast = String(e?.detail ?? e?.message ?? e);
    app.render();
  }
}

/** Runs a command; on failure shows the error and returns undefined. */
export async function call(name, args) {
  try {
    const r = await invoke(name, args);
    await take(r);
    app.render();
    return r === undefined ? null : r;
  } catch (e) {
    fail(e);
    return undefined;
  }
}

/** Calls commands in turn and stops at the first failure. */
export async function seq(...calls) {
  for (const [name, args] of calls) if ((await call(name, args)) === undefined) return false;
  return true;
}

export const isSetup = () => !!app.state && !app.state.setup.done;

export const STEP_SCREEN = {
  language: 'Language', system: 'Welcome', driver: 'driver', permission: 'Permission',
  mic: 'Setup', tune: 'TuneOffer', login: 'Login', done: 'Main',
};
export function stepScreen(step) {
  const name = STEP_SCREEN[step] || 'Main';
  if (name !== 'driver') return name;
  return { macos: 'InstallMac', windows: 'InstallWin' }[app.state.os] || 'Welcome';
}

/** Records the onboarding step in the core and shows its screen. */
export async function step(name) {
  if ((await call('setup_goto', { step: name })) !== undefined) go(stepScreen(name));
}
