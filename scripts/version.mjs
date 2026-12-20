// Change la version de Pulse partout (package.json, Cargo.toml, tauri.conf.json).
// Utilisation : node scripts/version.mjs 0.3.0
import { readFileSync, writeFileSync } from "node:fs";

const v = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(v ?? "")) {
  console.error("Usage : node scripts/version.mjs X.Y.Z");
  process.exit(1);
}
const json = (p, f) => {
  const o = JSON.parse(readFileSync(p, "utf8"));
  f(o);
  writeFileSync(p, JSON.stringify(o, null, 2) + "\n");
};
json("package.json", (o) => (o.version = v));
json("src-tauri/tauri.conf.json", (o) => (o.version = v));
const cargo = readFileSync("src-tauri/Cargo.toml", "utf8").replace(/^version = ".*"$/m, `version = "${v}"`);
writeFileSync("src-tauri/Cargo.toml", cargo);
console.log(`Version ${v} appliquée.`);
