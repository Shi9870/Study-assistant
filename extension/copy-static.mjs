// Copies public/ (manifest, html) into build/ so build/ can be loaded unpacked.
import { cpSync, mkdirSync } from "node:fs";
mkdirSync("build", { recursive: true });
cpSync("public", "build", { recursive: true });
