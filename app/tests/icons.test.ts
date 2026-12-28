// Runs with Node's built-in test runner (`npm test`); no extra packages.
// The app icons are generated from app-icon.svg (`npm run tauri icon app-icon.svg`,
// keeping only the files already in src-tauri/icons). These tests catch a missing
// size, a file left from Tauri's default icon, or icons made from another source.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { inflateSync } from "node:zlib";

const icons = new URL("../src-tauri/icons/", import.meta.url);
const read = (name: string) => readFileSync(new URL(name, icons));

/** Width and height from a PNG's IHDR chunk. */
function pngSize(png: Buffer): [number, number] {
  assert.equal(png.toString("latin1", 1, 4), "PNG");
  return [png.readUInt32BE(16), png.readUInt32BE(20)];
}

/**
 * The top-left pixel of an 8-bit RGB or RGBA PNG as "#RRGGBB" plus its alpha.
 * Every PNG filter leaves the first pixel as stored, since it has no left or
 * upper neighbour.
 */
function firstPixel(png: Buffer): { rgb: string; alpha: number } {
  const depth = png[24];
  const colorType = png[25];
  assert.equal(depth, 8);
  assert.ok(colorType === 2 || colorType === 6, `color type ${colorType}`);
  const parts: Buffer[] = [];
  for (let at = 8; at < png.length;) {
    const length = png.readUInt32BE(at);
    if (png.toString("latin1", at + 4, at + 8) === "IDAT") {
      parts.push(png.subarray(at + 8, at + 8 + length));
    }
    at += 12 + length;
  }
  const raw = inflateSync(Buffer.concat(parts));
  const hex = [raw[1], raw[2], raw[3]].map((v) => v.toString(16).padStart(2, "0")).join("");
  return { rgb: `#${hex.toUpperCase()}`, alpha: colorType === 6 ? raw[4] : 255 };
}

/** The sizes in an .ico, from its directory (0 means 256). */
function icoSizes(ico: Buffer): number[] {
  assert.equal(ico.readUInt16LE(2), 1, "an icon, not a cursor");
  return Array.from({ length: ico.readUInt16LE(4) }, (_, i) => ico[6 + 16 * i] || 256);
}

test("every icon the bundle lists is there", () => {
  const conf = JSON.parse(
    readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"),
  );
  for (const path of conf.bundle.icon as string[]) {
    assert.ok(existsSync(new URL(`../src-tauri/${path}`, import.meta.url)), path);
  }
});

test("each PNG is as large as its name says", () => {
  const named: [string, number][] = [
    ["32x32.png", 32],
    ["128x128.png", 128],
    ["128x128@2x.png", 256],
    ["icon.png", 512],
    ["Square30x30Logo.png", 30],
    ["Square44x44Logo.png", 44],
    ["Square71x71Logo.png", 71],
    ["Square89x89Logo.png", 89],
    ["Square107x107Logo.png", 107],
    ["Square142x142Logo.png", 142],
    ["Square150x150Logo.png", 150],
    ["Square284x284Logo.png", 284],
    ["Square310x310Logo.png", 310],
    ["StoreLogo.png", 50],
  ];
  for (const [name, size] of named) assert.deepEqual(pngSize(read(name)), [size, size], name);
});

test("the Windows icon holds every size from the tray to the installer", () => {
  assert.deepEqual(icoSizes(read("icon.ico")), [16, 24, 32, 48, 64, 256]);
});

test("the icons are made from app-icon.svg", () => {
  const svg = readFileSync(new URL("../app-icon.svg", import.meta.url), "utf8");
  // The square background, the SVG's first shape.
  const background = /<rect width="1254" height="1254" fill="(#[0-9A-F]{6})"\/>/.exec(svg)?.[1];
  assert.ok(background, "app-icon.svg starts with its background square");
  for (const name of ["32x32.png", "128x128.png", "128x128@2x.png", "icon.png", "StoreLogo.png"]) {
    assert.deepEqual(firstPixel(read(name)), { rgb: background, alpha: 255 }, name);
  }
});
