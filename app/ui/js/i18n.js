// One string table per language. Keys are the English text; {x} is filled in.
let table = {};
let code = 'en';

export async function load(lang) {
  if (lang === code && Object.keys(table).length) return;
  try {
    table = await (await fetch(`i18n/${lang.replace(/[^a-z]/g, '')}.json`)).json();
  } catch {
    table = {};
  }
  code = lang;
  document.documentElement.lang = lang;
}

export function t(text, vars) {
  let s = table[text] ?? text ?? '';
  if (vars) for (const [k, v] of Object.entries(vars)) s = s.replaceAll(`{${k}}`, () => v);
  return s;
}
