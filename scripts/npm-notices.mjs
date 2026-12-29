// Appends the licence texts of the npm packages built into the app (not the
// development tools) to the third-party notices that cargo-about wrote for
// the Rust crates. Used by .github/workflows/release.yml:
//   node scripts/npm-notices.mjs <notices file>
import { appendFileSync, readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../", import.meta.url));

/**
 * Packages from package-lock.json that end up in the app or the extension:
 * installed under node_modules, not a workspace link, not needed only for
 * development. Sorted by path.
 * @param {{ packages: Record<string, { version?: string, license?: string, link?: boolean, dev?: boolean, devOptional?: boolean }> }} lock
 */
export function shippedPackages(lock) {
  return Object.entries(lock.packages)
    .filter(([path, p]) => path.startsWith("node_modules/") && !p.link && !p.dev && !p.devOptional)
    .map(([path, p]) => ({
      path,
      name: path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length),
      version: p.version ?? "",
      license: p.license ?? "",
    }))
    .sort((a, b) => a.path.localeCompare(b.path));
}

/** The licence and notice files a package ships, by name. */
export function licenceFiles(dir) {
  return readdirSync(dir)
    .filter((f) => /^(licen[cs]e|copying|notice)/i.test(f))
    .sort();
}

/** The text appended to the notices file. */
export function noticesText(root = repo) {
  const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
  const parts = [
    "",
    "================================================================================",
    "npm packages built into the app",
    "================================================================================",
    "",
  ];
  for (const p of shippedPackages(lock)) {
    const dir = join(root, p.path);
    const files = licenceFiles(dir);
    if (files.length === 0) throw new Error(`${p.name} ships no licence file`);
    parts.push(
      "--------------------------------------------------------------------------------",
      `${p.name} ${p.version} (${p.license})`,
      "",
    );
    for (const file of files) {
      parts.push(`${file}:`, "", readFileSync(join(dir, file), "utf8").trimEnd(), "");
    }
  }
  return parts.join("\n") + "\n";
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const target = process.argv[2];
  if (!target) throw new Error("usage: node scripts/npm-notices.mjs <notices file>");
  appendFileSync(target, noticesText());
}
