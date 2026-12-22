// Pilote l'application Windows réelle comme un utilisateur, et signale toute fermeture inattendue.
import { chromium } from "playwright-core";
import { execSync } from "node:child_process";

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const alive = () => execSync('tasklist /FI "IMAGENAME eq pulse.exe" /NH').toString().toLowerCase().includes("pulse.exe");
let page, last = "";
for (let i = 0; i < 25 && !page; i++) {
  await wait(1000);
  try {
    const b = await chromium.connectOverCDP("http://127.0.0.1:9222");
    page = b.contexts().flatMap((c) => c.pages()).find((p) => !p.url().includes("jarvis"));
    if (!page) last = "connecté, pages : " + b.contexts().flatMap((c) => c.pages()).map((p) => p.url()).join(" ");
  } catch (e) {
    last = e.message;
  }
}
if (!page) {
  console.log(last);
  console.log(await fetch("http://127.0.0.1:9222/json").then((r) => r.text(), String));
  console.log(execSync(`powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \\"Name='msedgewebview2.exe'\\" | Select-Object -First 1 -ExpandProperty CommandLine"`).toString());
}
if (!page) throw new Error("Fenêtre introuvable, application " + (alive() ? "ouverte" : "FERMÉE"));
page.setDefaultTimeout(15000);
page.on("pageerror", (e) => console.log("  erreur d'écran :", e.message));
page.on("console", (m) => m.type() === "error" && console.log("  console :", m.text().slice(0, 300)));

let crashed = false;
async function step(name, job) {
  if (crashed) return;
  const t = Date.now();
  let note = "";
  try {
    note = (await job()) ?? "";
  } catch (e) {
    note = "ÉCHEC : " + e.message.split("\n")[0];
  }
  await wait(700);
  crashed = !alive();
  console.log(`${crashed ? "PLANTAGE" : "ok"} | ${name} | ${Date.now() - t} ms | ${String(note).slice(0, 1500)}`);
}
const call = (cmd, args) => page.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a).then((r) => JSON.stringify(r) ?? "null", (e) => "refusé : " + e), [cmd, args]);
const go = (n) => page.click(`nav button[aria-label="${n}"]`);

await step("lancement, 20 s", () => wait(20000));
for (const a of ["windows", "parts", "network", "storage"]) await step(`analyse ${a}`, () => call(`optimize_${a}`));
await step("page Optimisation, analyse complète", async () => {
  await go("Optimisation");
  await page.click('button:has-text("Analyser mon PC")');
  await page.waitForSelector('button:has-text("Relancer")', { timeout: 120000 });
  return (await page.innerText("main, .main, body")).replace(/\s+/g, " ");
});
await step("nettoyage", () => call("optimize_clean", { ids: ["temp", "crash", "chrome", "edge", "firefox", "discord", "shaders", "bin"] }));
await step("trois analyses à la fois", () => page.evaluate(() => Promise.all([1, 2, 3].flatMap(() => ["windows", "parts", "network", "storage"].map((a) => window.__TAURI_INTERNALS__.invoke(`optimize_${a}`).catch(String)))).then((r) => r.length)));
await step("voix, état", () => call("voice_status"));
await step("bienvenue", () => call("voice_welcome", { test: true }));
await step("voix : cinq réglages d'affilée", () => page.evaluate(async () => {
  const i = window.__TAURI_INTERNALS__.invoke;
  const { config } = await i("voice_status");
  await Promise.all([0.8, 0.9, 1.0, 1.1, 1.2].map((speed) => i("voice_configure", { value: { ...config, speed } })));
  await Promise.all([1, 2, 3].map(() => i("voice_welcome", { test: true }).catch(String)));
  await new Promise((r) => setTimeout(r, 15000));
}));
for (const n of ["Accueil", "Finances", "Agenda", "PC", "Média", "Paramètres"]) await step(`page ${n}`, async () => { await go(n); await wait(1500); });
await step("Jarvis", () => call("jarvis_ask", { question: "ouvre la calculatrice" }));
await step("attente finale", () => wait(10000));
process.exit(crashed ? 1 : 0);
