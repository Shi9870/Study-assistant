// Alert sounds synthesized with Web Audio: no audio files, no dependencies.
// Preferences are UI-only and kept in localStorage (no personal data).

export type Cue = "focusEnd" | "breakEnd" | "interrupted";

type Prefs = { enabled: boolean; volume: number };
const KEY = "sound-prefs";

// [frequency Hz, start offset s, duration s]
const CUES: Record<Cue, [number, number, number][]> = {
  focusEnd: [
    [784, 0, 0.5],
    [523, 0.28, 0.8],
  ], // G5 -> C5: time to rest
  breakEnd: [
    [523, 0, 0.35],
    [659, 0.18, 0.35],
    [784, 0.36, 0.9],
  ], // C5 E5 G5: back to work
  interrupted: [[330, 0, 0.7]],
};

let ctx: AudioContext | null = null;

export function loadPrefs(): Prefs {
  try {
    const p = JSON.parse(localStorage.getItem(KEY) ?? "");
    if (typeof p.enabled === "boolean" && typeof p.volume === "number") return p;
  } catch {
    /* fall through to defaults */
  }
  return { enabled: true, volume: 0.6 };
}

export function savePrefs(p: Prefs) {
  localStorage.setItem(KEY, JSON.stringify(p));
}

/** Browsers only allow audio after a user gesture; call this from any click. */
export function unlock() {
  ctx ??= new AudioContext();
  if (ctx.state === "suspended") void ctx.resume();
}

export function play(cue: Cue, prefs: Prefs = loadPrefs()) {
  if (!prefs.enabled || prefs.volume <= 0) return;
  unlock();
  const ac = ctx!;
  const t0 = ac.currentTime + 0.02;
  for (const [freq, offset, dur] of CUES[cue]) {
    const osc = ac.createOscillator();
    const gain = ac.createGain();
    osc.type = "sine";
    osc.frequency.value = freq;
    const start = t0 + offset;
    gain.gain.setValueAtTime(0.0001, start);
    gain.gain.exponentialRampToValueAtTime(0.4 * prefs.volume, start + 0.02);
    gain.gain.exponentialRampToValueAtTime(0.0001, start + dur);
    osc.connect(gain).connect(ac.destination);
    osc.start(start);
    osc.stop(start + dur + 0.05);
  }
}
