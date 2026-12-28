// The only file that knows about Tauri. Without it, commands go to the mock.
const tauri = window.__TAURI__;

export async function invoke(name, args = {}) {
  if (tauri) return tauri.core.invoke(name, args);
  const { mock } = await import('./mock.js');
  return mock(name, args);
}

export function closeWindow() {
  if (tauri?.window) tauri.window.getCurrentWindow().close();
  else window.close();
}
