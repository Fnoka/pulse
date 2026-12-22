// Lance l'application Windows réelle, la pilote comme un utilisateur et signale toute fermeture inattendue.
// Usage : node pilote.mjs <pulse.exe> [ancienne]
import { spawn } from "node:child_process";
import { openSync } from "node:fs";
import { chromium } from "playwright-core";

const [exe, mode] = process.argv.slice(2);
const old = mode === "ancienne";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let page, child, ended = null, crashed = false, failed = 0;

async function start() {
  ended = null;
  const err = openSync("err.txt", "a");
  child = spawn(exe, [], { stdio: ["ignore", err, err], env: { ...process.env, RUST_BACKTRACE: "1" } });
  child.on("exit", (code, signal) => (ended = code === null ? signal : "0x" + (code >>> 0).toString(16)));
  page = null;
  let last = "";
  for (let i = 0; i < 40 && !page && ended === null; i++) {
    await wait(500);
    try {
      const b = await chromium.connectOverCDP("http://127.0.0.1:9222");
      page = b.contexts().flatMap((c) => c.pages()).find((p) => p.url().startsWith("http") && !p.url().includes("jarvis"));
    } catch (e) {
      last = e.message;
    }
  }
  if (ended !== null) throw new Error("fermée dès le lancement : " + ended);
  if (!page) throw new Error("fenêtre introuvable : " + last);
  page.setDefaultTimeout(15000);
  page.on("pageerror", (e) => console.log("  erreur d'écran :", e.message));
}

async function step(name, job) {
  if (crashed) return;
  const t = Date.now();
  let note = "";
  try {
    note = (await job()) ?? "";
  } catch (e) {
    note = "ÉCHEC : " + e.message.split("\n")[0];
    failed++;
  }
  await wait(500);
  crashed = ended !== null;
  console.log(`${crashed ? `PLANTAGE ${ended}` : "ok"} | ${name} | ${Date.now() - t} ms | ${String(note).slice(0, 500)}`);
}
const call = (cmd, args) => page.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a).then((r) => JSON.stringify(r) ?? "null", (e) => "refusé : " + e), [cmd, args]);
const go = (n) => page.click(`nav button[aria-label="${n}"]`);
const voice = async (patch) => call("voice_configure", { value: { ...JSON.parse(await call("voice_status")).config, ...patch } });
const quit = async () => {
  await call("app_quit").catch(() => {});
  for (let i = 0; i < 20 && ended === null; i++) await wait(250);
  const code = ended;
  if (ended === null) child.kill();
  await wait(1500);
  ended = null;
  return "fermeture demandée : " + code;
};

await step("premier lancement", async () => { await start(); await wait(18000); });
if (!page) process.exit(2); // rien à piloter : l'essai ne vaut rien
await step("voix, état", () => call("voice_status"));
await step("prénom", async () => { const ui = JSON.parse(await call("settings_get", { key: "ui" })) ?? {}; return call("settings_set", { key: "ui", value: { ...ui, userName: "Léa" } }); });
await step("OK Jarvis activé", async () => { const r = await voice({ wake: true }); await wait(8000); return r + " " + (await call("voice_status")); });
await step("lire une phrase", () => call("voice_speak", { text: "Bonjour. Ceci est un essai de la voix." }));
await step("lecture", () => wait(6000));
if (old) await step("trois accueils à la fois", () => page.evaluate(() => Promise.all([1, 2, 3].map(() => window.__TAURI_INTERNALS__.invoke("voice_welcome", { test: true }).catch(String))).then(String)));
await step("cinq réglages de voix d'affilée", async () => { await Promise.all([0.8, 0.9, 1, 1.1, 1.2].map((speed) => voice({ speed }))); await wait(8000); });
if (old) {
  await step("analyse pendant l'accueil", () => page.evaluate(() => Promise.all(["optimize_windows", "optimize_parts", "optimize_network", "optimize_storage", "voice_welcome"].map((c) => window.__TAURI_INTERNALS__.invoke(c, { test: true }).then(() => "bien", String))).then(String)));
}
for (const n of ["Business", "Finances", "Agenda", "PC", "Média", "Accueil", "Paramètres"]) await step(`page ${n}`, async () => { await go(n); await wait(1200); });
for (const question of ["éteins la musique", "ouvre calculator", "va sur youtube", "ouvre un truc inconnu", "mets le thème clair", "combien j'ai dépensé ce mois-ci"]) await step(`Jarvis : ${question}`, () => call("jarvis_ask", { question }));
for (let i = 1; i <= 4; i++) {
  await step(`fermeture ${i}`, quit);
  await step(`relance ${i}`, async () => { await start(); await wait(9000); });
}
await step("attente finale", () => wait(8000));
if (!crashed) child.kill();
process.exit(crashed ? 1 : failed ? 2 : 0);
