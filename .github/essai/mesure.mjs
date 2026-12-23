// Ce que Pulse coûte au processeur, au repos et pendant une partie : node mesure.mjs <pulse.exe> <nom>
// Sans carte graphique sur cette machine, le dessin de l'écran se fait au processeur : il est compté aussi.
import { execFileSync, spawn } from "node:child_process";
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright-core");

const [exe, label] = process.argv.slice(2);
const GAME = "C:\\jeux\\steamapps\\common\\Jeu d'essai\\jeu.exe";
const SECONDS = 25;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const ps = (script) => execFileSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" }).trim();
/** Pulse et ses processus d'affichage : [secondes de processeur, Mo de mémoire]. */
const usage = (pid) =>
  JSON.parse(
    ps(`$tous = Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId; $ids = @(${pid}); do { $n = $ids.Count; $ids = @($ids + ($tous | Where-Object { $ids -contains $_.ParentProcessId }).ProcessId | Sort-Object -Unique) } while ($ids.Count -gt $n); $p = Get-Process -Id $ids -ErrorAction SilentlyContinue; ConvertTo-Json @(($p | ForEach-Object { $_.TotalProcessorTime.TotalSeconds } | Measure-Object -Sum).Sum, (($p | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB)) -Compress`),
  );

const app = spawn(exe, [], { stdio: "ignore" });
let page;
for (let i = 0; i < 60 && !page; i++) {
  await wait(500);
  try {
    const b = await chromium.connectOverCDP("http://127.0.0.1:9222");
    page = b.contexts().flatMap((c) => c.pages()).find((p) => p.url().startsWith("http") && !p.url().includes("jarvis"));
  } catch {}
}
if (!page) throw new Error("fenêtre introuvable");
const call = (cmd, args) => page.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a), [cmd, args]);

async function measure(name) {
  const [a, t] = [usage(app.pid), Date.now()];
  await wait(SECONDS * 1000);
  const [b, s] = [usage(app.pid), (Date.now() - t) / 1000];
  console.log(`MESURE | ${label} | ${name} | ${(((b[0] - a[0]) / s) * 100).toFixed(1)} % d'un cœur | ${b[1].toFixed(0)} Mo`);
}
async function play(name) {
  const game = spawn(GAME, [], { stdio: "ignore" });
  let seen = null;
  for (let i = 0; i < 40 && !seen; i++) {
    await wait(1000);
    seen = (await call("games_state")).active;
  }
  console.log(seen ? `partie reconnue : ${seen.name}` : "ÉCHEC : partie non reconnue");
  await wait(4000);
  const asleep = () => call("window_asleep").catch(() => "sans objet");
  const during = await asleep();
  await measure(name);
  game.kill();
  await wait(6000);
  console.log(`endormi pendant la partie : ${during} · après : ${await asleep()}`);
}

await wait(20000);
await measure("accueil, sans jeu");
await play("accueil, pendant une partie");
const voice = await call("voice_status");
await call("voice_configure", { value: { ...voice.config, wake: true } });
await wait(9000);
console.log("écoute active :", JSON.stringify(await call("voice_status")).slice(0, 700));
await play("OK Jarvis actif, pendant une partie");
await call("app_quit").catch(() => {});
await wait(3000);
app.kill();
process.exit(0);
