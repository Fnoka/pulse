// Lance l'application Windows réelle, la pilote comme un utilisateur et signale toute fermeture inattendue.
// Usage : node pilote.mjs <pulse.exe>
import { spawn } from "node:child_process";
import { openSync } from "node:fs";
import { chromium } from "playwright-core";

const [exe] = process.argv.slice(2);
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
await step("cinq réglages de voix d'affilée", async () => { await Promise.all([0.8, 0.9, 1, 1.1, 1.2].map((speed) => voice({ speed }))); await wait(8000); });
const friends = async () => JSON.parse(await call("friends_state"));
const online = async () => {
  for (let i = 0; i < 40; i++) {
    if ((await friends()).online) return `connecté en ${i / 2} s environ`;
    await wait(500);
  }
  throw new Error("pas de connexion au serveur des messages");
};
await step("messages, activation et connexion au vrai serveur", async () => { await call("friends_configure", { name: "Essai", aloud: false }); return online(); });
await step("messages, code", async () => {
  const code = await call("friends_invite");
  if (!/^"[0-9A-Z]{4}(-[0-9A-Z]{4}){3}"$/.test(code) || (await friends()).invites.length !== 1) throw new Error("pas de code : " + code);
  return "code créé";
});
for (const n of ["Business", "Finances", "Agenda", "Messages", "PC", "Média", "Accueil", "Paramètres"]) await step(`page ${n}`, async () => { await go(n); await wait(1200); });
for (const question of ["éteins la musique", "ouvre calculator", "va sur youtube", "ouvre un truc inconnu", "j'ai des messages ?", "envoie à Sam : j'arrive", "mets le thème clair", "combien j'ai dépensé ce mois-ci"]) await step(`Jarvis : ${question}`, () => call("jarvis_ask", { question }));
for (let i = 1; i <= 4; i++) {
  await step(`fermeture ${i}`, quit);
  await step(`relance ${i}`, async () => { await start(); await wait(9000); });
}
// L'identité vient du coffre-fort de Windows.
await step("messages, reconnexion après relance", online);
await step("messages, tout quitter", async () => {
  await call("friends_quit");
  const s = await friends();
  if (s.config.enabled || s.invites.length) throw new Error("il reste quelque chose : " + JSON.stringify(s));
  return "effacé, ici et sur le serveur";
});
await step("attente finale", () => wait(8000));
if (!crashed) child.kill();
process.exit(crashed ? 1 : failed ? 2 : 0);
