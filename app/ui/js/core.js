// Sentences from the core arrive in English, some with numbers or names in them.
// Each template here is also a key of the string tables.
import { t } from './i18n.js';

const NUMBERS = ['n', 'db', 'hz', 'a', 'b', 'peak', 'min'];
// Specific templates come before the ones that would also match them.
const PATTERNS = [
  '{what}. Fix: {how}',
  '{n} found', '{n} connected', 'not connected: {names}', 'will NOT start: {why}', 'unreadable: {why}', 'waiting for devices: {names}',
  'plays to {name}, which callers do not get', 'pick "{name}" in your call app', 'gaps: {a}, skips: {b} since start',
  '{n} of {all}', '{n} kept',
  'There was sound during the quiet start ({n} s of it). Stay silent for the first seconds: no talking, typing or clicks.',
  'The mic clipped {n} times: its input level is too high. Lower it in your system sound settings; clipping cannot be undone afterwards.',
  'Peaks reach {db} dBFS. A slightly lower input level leaves headroom for laughs and loud words.',
  'Very quiet ({db} dBFS while talking). Move closer to the mic or raise its input level in your system sound settings.',
  'A bit quiet ({db} dBFS while talking). Raising the mic\'s input level gives a cleaner result than boosting here.',
  'Very quiet: hardly any voice reached the mic (peaks {db} dBFS). Check it is not muted, move closer or raise its input level in your system sound settings.',
  'Only {n} s of talking found; at least {min} s are needed. Read every line, in your normal call voice.',
  'Very noisy: your voice is only {db} dB above the room. Fixing the noise itself (fan, window, distance to the mic) helps far more than any setting.',
  'Level: {db} dBFS while talking, peaks {peak} dBFS.', 'Quiet background: voice {db} dB above the room.',
  'Some background noise: voice {db} dB above the room.', 'Noisy background: voice only {db} dB above the room.',
  'Mains hum at {hz} Hz in the pauses.', 'A steady whine at {hz} Hz in the pauses.', 'Sounds {word} ({region}, {db} dB against typical speech).',
  'Pops from "p" and "b" ({n} a minute). Turn the mic slightly away from your mouth.',
  'Low cut at {hz} Hz', 'Notch out {hz} Hz', 'Noise suppression on ({n} %)', 'Stronger noise suppression ({n} %)', 'De-esser at {hz} Hz',
  'De-esser a little stronger ({db} dB)', 'Hear speech down to {db} dB',
  'room {a} -> {b} dB below the voice', '"s" peaks {a} -> {b} dB', 'pops {a} -> {b} a minute',
  'body (chest) {a} -> {b} dB', 'low-mid thickness {a} -> {b} dB', 'boxiness {a} -> {b} dB', 'around 1 kHz {a} -> {b} dB',
  'presence (consonants) {a} -> {b} dB', 'air (breath, sparkle) {a} -> {b} dB',
  'Warmth {db} dB', 'Mud {db} dB', 'Boxiness {db} dB', 'Nasal {db} dB', 'Presence {db} dB', 'Air {db} dB',
].map((key) => {
  const names = [];
  const source = key.split(/\{(\w+)\}/).map((part, i) => {
    if (i % 2 === 0) return part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    names.push(part);
    return NUMBERS.includes(part) ? '([-+]?\\d+(?:\\.\\d+)?)' : '(.+?)';
  }).join('');
  return [key, new RegExp(`^${source}$`), names];
});

export function tc(text) {
  if (!text) return '';
  const exact = t(text);
  if (exact !== text) return exact;
  for (const [key, re, names] of PATTERNS) {
    const m = text.match(re);
    if (m) return t(key, Object.fromEntries(names.map((n, i) => [n, tc(m[i + 1])])));
  }
  return text;
}

const TITLES = {
  os: 'Operating system', mic: 'Microphones', headphones: 'Headphones', config: 'Settings', running: 'Other micmic',
  driver: 'Virtual mic', permission: 'Microphone permission',
};
const SYSTEMS = { macos: 'macOS, supported', windows: 'Windows, supported', linux: 'Linux, supported' };

/** Title and note of a `setup_check` item, by its id. */
export function setupText(i) {
  // A device name and a file error stay as they are.
  const raw = (i.id === 'headphones' && i.status === 'ok') || (i.id === 'config' && i.status === 'bad');
  // The core's note for a missing driver is a shell command; a window says it in words.
  const driver = i.id === 'driver' && (i.status === 'ok'
    ? i.note === 'Installed' && 'MicMic is ready'
    : 'Not installed yet. Call apps need it to hear you through micmic.');
  const note = driver ? t(driver) : i.id === 'os' && SYSTEMS[i.note] ? t(SYSTEMS[i.note]) : raw ? i.note : tc(i.note);
  return [t(TITLES[i.id] || i.title), note];
}
