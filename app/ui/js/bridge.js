// The only file that knows about Tauri. Without it, commands go to the mock.
const tauri = window.__TAURI__;

export async function invoke(name, args = {}) {
  if (tauri) return tauri.core.invoke(name, args);
  const { mock } = await import('./mock.js');
  return mock(name, args);
}

export function closeWindow() {
  // The window's close button only hides it to the tray, so "Quit" has its own command.
  if (tauri) tauri.core.invoke('quit');
  else window.close();
}
