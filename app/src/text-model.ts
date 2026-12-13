// The app's one rule for text the user types, the same as the backend's
// `clean_text` (calendar_store.rs), so the window can say at once what the
// app would say. The app checks again and has the last word.
//
// Both sides run the cases in tests/fixtures/clean-text.json.

/**
 * What no stored text keeps: control characters (Unicode Cc, line breaks
 * included, as Rust's `char::is_control`) and the bidirectional embedding,
 * override and isolate marks.
 */
const STRIPPED = /[\p{Cc}\u{202A}-\u{202E}\u{2066}-\u{2069}]/gu;
/**
 * Spaces at either end, as Rust's `str::trim` (Unicode White_Space). Not
 * `String.prototype.trim`, which also drops U+FEFF where Rust keeps it.
 */
const EDGE_SPACE = /^\p{White_Space}+|\p{White_Space}+$/gu;

/**
 * Length in Unicode code points: what the app counts. Not what a reader
 * sees as one character (👍🏽 is 2), and not `.length` (UTF-16 units: 🍅 is 2).
 */
export const textLength = (s: string): number => [...s].length;

/** The text as the app would store it, or null if over `max` code points. */
export function cleanText(s: string, max: number): string | null {
  const cleaned = s.replace(STRIPPED, "").replace(EDGE_SPACE, "");
  return textLength(cleaned) <= max ? cleaned : null;
}

/** A required field: cleaned and 1 to `max` code points. */
export function requiredText(
  s: string,
  max: number,
): { ok: string } | { error: "empty" | "tooLong" } {
  const cleaned = cleanText(s, max);
  if (cleaned === null) return { error: "tooLong" };
  return cleaned === "" ? { error: "empty" } : { ok: cleaned };
}
