// Runs with Node's built-in test runner (`npm test`); no extra packages.
// Text contrast (WCAG 2.2 AA, 4.5:1 for normal text) for the colours in the
// stylesheets, in the light and the dark theme. The colours are read from the
// CSS, so a change there that makes text hard to read fails here.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const css = (name: string) => readFileSync(new URL(`../src/${name}`, import.meta.url), "utf8");
const sheets = [
  "styles.css",
  "calendar.css",
  "blocking.css",
  "intercept.css",
  "settings.css",
  "hours-editor.css",
];
const all = sheets.map((name) => [name, css(name)] as const);

type Theme = "light" | "dark";

/** Custom properties set on :root, with the dark theme's on top for "dark". */
function rootVars(theme: Theme): Map<string, string> {
  const vars = new Map<string, string>();
  const take = (block: string) => {
    for (const m of block.matchAll(/(--[\w-]+):\s*([^;]+);/g)) vars.set(m[1], m[2].trim());
  };
  for (const [, text] of all) {
    const dark = /@media \(prefers-color-scheme: dark\) \{\s*:root \{([^}]*)\}/.exec(text);
    const light = text.replace(/@media[^{]*\{\s*:root \{[^}]*\}\s*\}/g, "");
    for (const m of light.matchAll(/^:root \{([^}]*)\}/gm)) take(m[1]);
    if (theme === "dark" && dark) take(dark[1]);
  }
  return vars;
}

/** A colour from a value, following var() references. */
function resolve(value: string, vars: Map<string, string>): string {
  const ref = /^var\((--[\w-]+)\)$/.exec(value);
  if (ref) {
    const next = vars.get(ref[1]);
    assert.ok(next, `${ref[1]} is set`);
    return resolve(next, vars);
  }
  assert.match(value, /^#[0-9a-f]{6}$/i, `a plain colour: ${value}`);
  return value;
}

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

// Text colour, background, and where the pair is seen.
const PAIRS: [string, string, string][] = [
  ...["--fg", "--muted", "--accent-text", "--rest-text"].flatMap((fg) =>
    ["--bg", "--card"].map((bg): [string, string, string] => [fg, bg, "text"]),
  ),
  ["#ffffff", "--accent-fill", "primary button while focusing"],
  ["#ffffff", "--rest-fill", "primary button on a break"],
  ["#ffffff", "--muted-fill", "primary button when idle or paused"],
  ...["busy", "exam", "deadline", "holiday", "other"].map((cat): [string, string, string] => [
    "--on-cat",
    `--cat-${cat}`,
    "calendar event",
  ]),
];

for (const theme of ["light", "dark"] as Theme[]) {
  test(`text is at least 4.5:1 in the ${theme} theme`, () => {
    const vars = rootVars(theme);
    const color = (v: string) => resolve(v.startsWith("--") ? `var(${v})` : v, vars);
    const low = PAIRS.map(([fg, bg, where]) => ({
      fg,
      bg,
      where,
      ratio: contrast(color(fg), color(bg)),
    }))
      .filter((p) => p.ratio < 4.5)
      .map((p) => `${p.fg} on ${p.bg} (${p.where}): ${p.ratio.toFixed(2)}`);
    assert.deepEqual(low, []);
  });
}

test("text uses the reading shades, not the colours for marks", () => {
  // --accent, --rest and --phase are for the ring, bars and dots; text in
  // those colours takes --accent-text, --rest-text or --phase-text.
  for (const [name, text] of all) {
    const bad = [...text.matchAll(/(?<![\w-])color:\s*var\(--(accent|rest|phase)\)/g)];
    assert.deepEqual(
      bad.map((m) => m[0]),
      [],
      name,
    );
  }
});

test("white text sits only on the button fills", () => {
  const styles = css("styles.css");
  assert.match(
    styles,
    /button\.primary \{\s*background: var\(--phase-fill\);\s*border-color: var\(--phase-fill\);\s*color: #fff;/,
  );
  assert.match(css("calendar.css"), /button\.ev:not\(\.free\) \{[^}]*color: var\(--on-cat\);/);
  for (const [name, text] of all) {
    for (const m of text.matchAll(/([^{}]+)\{([^}]*)\}/g)) {
      const body = m[2];
      const fill = /(?<![\w-])background: var\(--(accent|rest|phase)\);/.exec(body);
      if (fill && /\.primary/.test(m[1]))
        assert.fail(`${name} ${m[1].trim()}: use --${fill[1]}-fill`);
    }
  }
});

test("each place that sets the state colour sets its fill and text too", () => {
  for (const [name, text] of all) {
    for (const m of text.matchAll(/([^{}]+)\{([^}]*)\}/g)) {
      const body = m[2];
      if (!/--phase:/.test(body)) continue;
      const where = `${name} ${m[1].trim()}`;
      assert.match(body, /--phase-fill:/, where);
      assert.match(body, /--phase-text:/, where);
    }
  }
});

for (const theme of ["light", "dark"] as Theme[]) {
  test(`field edges and an off switch are at least 3:1 in the ${theme} theme`, () => {
    const vars = rootVars(theme);
    const border = resolve("var(--border)", vars);
    for (const bg of ["--bg", "--card"]) {
      const ratio = contrast(border, resolve(`var(${bg})`, vars));
      assert.ok(ratio >= 3, `--border on ${bg}: ${ratio.toFixed(2)}`);
    }
    // The switch's white knob on its off track.
    assert.ok(contrast("#ffffff", border) >= 3, "knob on --border");
  });
}

test("every field you type in or choose from has the --border edge", () => {
  // Buttons and dividers keep --track; their text or layout already shows them.
  const field = /\b(input|select|textarea)\b|\.wheel\b|\.early-input\b/;
  const fields: string[] = [];
  for (const [name, text] of all) {
    for (const m of text.matchAll(/([^{}]+)\{([^}]*)\}/g)) {
      const where = `${name} ${m[1].trim()}`;
      const edge = /(?<![\w-])border: 1px solid var\(--([\w-]+)\);/.exec(m[2]);
      if (!edge || !field.test(m[1])) continue;
      fields.push(where);
      assert.equal(edge[1], "border", where);
    }
  }
  assert.ok(fields.length >= 10, `found ${fields.length} field rules`);
  assert.match(css("styles.css"), /input\.switch \{[^}]*background: var\(--border\);/);
});
