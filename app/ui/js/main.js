// Boot, routing, drawing and polling.
import { morph, h } from './dom.js';
import { t } from './i18n.js';
import { app, call, go, stepScreen } from './app.js';
import { btn } from './ui.js';
import { Main, Problem } from './screens/home.js';
import { Mix, SetupMix } from './screens/mix.js';
import { Sound } from './screens/sound.js';
import { NewProfile, Settings, Check } from './screens/manage.js';
import setup from './screens/setup.js';
import tuning from './screens/tuning.js';
import { errorScreen } from './screens/errors.js';

const SCREENS = { Main, Problem, Mix, SetupMix, Sound, NewProfile, Settings, Check, ...setup, ...tuning };
const root = document.getElementById('app');
const query = new URLSearchParams(location.search);
if (['light', 'dark'].includes(query.get('theme'))) root.dataset.theme = query.get('theme');

// Errors an onboarding step raises by itself (flow.json); the core reports them in `state.problem`.
const RAISES = { Welcome: ['E1', 'E2', 'E3', 'E10', 'E11'], Setup: ['E12', 'E13', 'E14'] };

const screen = () => SCREENS[app.route.name] || Main;
let drawn = null;

app.render = () => {
  if (!app.state) return;
  const toast = app.toast && h('div', { class: 'card toast', role: 'alert', style: 'border-color:var(--bad)' },
    h('div', { class: 'row' }, h('span', { class: 'grow' }, app.toast), btn(t('Close'), () => { app.toast = null; app.render(); })));
  const nodes = screen().view();
  morph(root, [...nodes, toast || h('div', { hidden: true })]);
  const key = location.hash;
  if (drawn !== key) {
    drawn = key;
    scrollTo(0, 0);
    root.querySelector('h1[tabindex]')?.focus({ preventScroll: true });
  }
};

function route() {
  const [name, arg] = location.hash.replace(/^#\//, '').split('/');
  app.route = { name: SCREENS[name] ? name : 'Main', arg: arg ? decodeURIComponent(arg) : null };
  app.local = {};
  app.toast = null;
  app.render();
  screen().enter?.();
}

async function poll() {
  try {
    await tick();
  } finally {
    setTimeout(poll, document.hidden ? 500 : 100);
  }
}

async function tick() {
  const s = await call('state');
  if (s) {
    const code = s.problem?.code;
    if (!s.setup.done && RAISES[app.route.name]?.includes(code)) {
      app.errorDetail = s.problem.detail;
      go(app.errors.find((e) => e.code === code).screen);
    }
    await screen().tick?.();
    app.render();
  }
}

async function start() {
  app.errors = await (await fetch('errors.json')).json();
  for (const e of app.errors) SCREENS[e.screen] = errorScreen(e);
  addEventListener('hashchange', route);
  await call('state');
  if (!window.__TAURI__) app.ai = (await import('./mock.js')).demoAnswer();
  const want = query.get('screen');
  if (!location.hash) {
    const first = want || (app.state && !app.state.setup.done ? stepScreen(app.state.setup.step) : 'Main');
    history.replaceState(null, '', `#/${first}`);
  }
  route();
  if (!query.has('still')) poll();
  else setTimeout(async () => { await screen().tick?.(); app.render(); }, 200);
}

start();
