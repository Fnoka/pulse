// Lance l'application Windows réelle, la pilote comme un utilisateur et signale toute fermeture inattendue.
// Usage : node pilote.mjs <pulse.exe>
import { execFileSync, spawn } from "node:child_process";
import { openSync } from "node:fs";
import { chromium } from "playwright-core";

const [exe] = process.argv.slice(2);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let page, browser, child, ended = null, crashed = false, failed = 0;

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
      browser = await chromium.connectOverCDP("http://127.0.0.1:9222");
      page = browser.contexts().flatMap((c) => c.pages()).find((p) => p.url().startsWith("http") && !p.url().includes("jarvis"));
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
await step("OK Jarvis activé", async () => { await voice({ wake: true }); await wait(8000); const s = JSON.parse(await call("voice_status")); return `à l'écoute : ${s.wakeOn}, ${s.wakeError ?? "aucune erreur"}`; });
await step("lire une phrase", () => call("voice_speak", { text: "Bonjour. Ceci est un essai de la voix." }));
await step("lecture", () => wait(6000));
await step("cinq réglages de voix d'affilée", async () => { await Promise.all([0.8, 0.9, 1, 1.1, 1.2].map((speed) => voice({ speed }))); await wait(8000); });

// Un appel avec Jarvis. La carte son virtuelle renvoie au micro tout ce qui est joué, voix de Jarvis comprise.
if (process.env.PULSE_VOIX) {
  const ps = (...a) => execFileSync("powershell", ["-NoProfile", ...a], { encoding: "utf8" });
  const play = (name) => new Promise((r) => spawn("powershell", ["-NoProfile", "-Command", `(New-Object Media.SoundPlayer '${process.cwd()}\\questions\\${name}.wav').PlaySync()`]).on("exit", r));
  let photos = 0;
  const look = (photo) => {
    const out = ps("-File", ".github\\essai\\fenetre.ps1", ...(photo ? ["-photo"] : [])).split(/\r?\n/);
    if (photo) console.log(out.filter((l) => l.startsWith("PHOTO|")).map((l) => l.replace("PHOTO", `PHOTO${photos}`)).join("\n")), photos++;
    return JSON.parse(out[0]);
  };
  const state = async () => JSON.parse(await call("voice_call_state"));
  let bar;
  const until = async (what, job, ms = 15000) => {
    const end = Date.now() + ms;
    for (;;) {
      const r = await job();
      if (r) return r;
      if (Date.now() > end) throw new Error("rien au bout de " + ms / 1000 + " s : " + what);
      await wait(150);
    }
  };
  const talk = () => bar.locator(".jv-turn").evaluateAll((l) => l.map((x) => [x.querySelector(".jv-question")?.textContent, x.querySelector(".jv-answer p")?.textContent].join(" -> ")));
  const answer = (word) => until(word, async () => (await talk()).at(-1)?.includes(word));
  const silent = () => until("silence", async () => !(await bar.locator("text=/Jarvis parle/").count()) && !(await bar.locator('[placeholder="Jarvis parle…"]').count()));
  const expect = (ok, what, seen) => {
    if (!ok) throw new Error(what + " : " + JSON.stringify(seen));
    return JSON.stringify(seen);
  };

  await step("appel, voix d'essai", async () => {
    await voice({ wake: false, volume: 0.35, fast: true });
    await call("voice_key", { key: "sk_essai" });
    return call("voice_choose", { id: "AAAAAAAAAAAAAAAAAAAA" });
  });
  await step("appel, une dépense à retrouver", async () => {
    await call("jarvis_ask", { question: "ajoute une dépense de 74,50 euros au restaurant" });
    return call("jarvis_action_confirm", { id: null });
  });
  await step("appel, ouvrir la barre", async () => {
    await call("jarvis_open");
    bar = await until("fenêtre de Jarvis", () => browser.contexts().flatMap((c) => c.pages()).find((p) => p.url().includes("jarvis")));
    bar.setDefaultTimeout(10000);
    bar.on("pageerror", (e) => console.log("  erreur dans la barre :", e.message));
    await wait(1500);
    const f = look(true);
    return expect(f.visible && f.active, "barre pas au premier plan", f);
  });
  await step("appel, décrocher", async () => {
    await bar.click('[aria-label="Appeler Jarvis"]');
    // La souris pilotée resterait posée sur la barre, qui attendrait alors qu'on s'en serve.
    await bar.mouse.move(-50, -50);
    await until("micro ouvert", async () => {
      const why = await bar.locator(".jv-heard").textContent({ timeout: 50 }).catch(() => null);
      if (why) throw new Error("message affiché : " + why);
      return (await state())?.live;
    });
    await wait(4000);
    return JSON.stringify(await state());
  });
  await step("appel, question", async () => { await play("restaurants"); await answer("74,50"); await wait(1500); await silent(); await wait(2500); return (await talk()).join(" | "); });
  await step("appel, il ne s'est pas répondu à lui-même", async () => expect((await talk()).length === 1, "questions en trop", await talk()));
  await step("appel, barre rangée en pastille", async () => {
    spawn("notepad.exe");
    await until("pastille", async () => (await bar.locator(".jv-pill").count()) === 1);
    await wait(1500);
    const f = look(true);
    return expect(f.visible && !f.active && f.l < 500 && f.h < 100 && f.y < 60, "pastille", f);
  });
  await step("appel, suite de la conversation", async () => { await play("transports"); await answer("transport"); const f = look(true); await silent(); return expect(f.visible && !f.active && f.l > 600, "barre agrandie", f); });
  await step("appel, la pastille revient seule", async () => { await until("pastille", async () => (await bar.locator(".jv-pill").count()) === 1, 20000); await wait(400); const f = look(); return expect(f.visible && f.l < 500, "pastille", f); });
  await step("appel, agrandir puis Échap", async () => {
    await call("jarvis_open");
    await until("barre", async () => (await bar.locator("form").count()) === 1);
    await wait(800);
    const big = look();
    await bar.keyboard.press("Escape");
    await until("pastille", async () => (await bar.locator(".jv-pill").count()) === 1);
    await wait(800);
    const small = look();
    return expect(big.active && big.l > 600 && small.visible && !small.active && small.l < 500, "Échap", { big, small });
  });
  await step("appel, micro coupé", async () => {
    await call("jarvis_open");
    await wait(800);
    const n = (await talk()).length;
    await call("voice_call_mute", { muted: true });
    await play("restaurants");
    await wait(2500);
    await call("voice_call_mute", { muted: false });
    const m = await talk();
    await bar.keyboard.press("Escape");
    return expect(n === 2 && m.length === n, "il écoutait encore", m);
  });
  await step("appel, au revoir", async () => { await play("adieu"); await until("raccroché", async () => !(await state())); await until("barre retirée", () => !look().visible, 9000); return JSON.stringify(look()); });
  await step("croix de la barre", async () => {
    await call("jarvis_open");
    await wait(1500);
    const before = look();
    await bar.click('[aria-label="Fermer"]');
    await wait(800);
    const after = look();
    return expect(before.visible && !after.visible, "la croix ne ferme pas", { before, after });
  });
  await step("appel par un ordre, puis croix", async () => {
    const said = await call("jarvis_ask", { question: "on s'appelle ?" });
    await until("micro ouvert", async () => (await state())?.live);
    await call("jarvis_open");
    await wait(1200);
    await bar.click('[aria-label="Fermer"]');
    await wait(1200);
    const f = look();
    return expect(!(await state()) && !f.visible, "la croix ne raccroche pas", f) + " " + said.slice(0, 120);
  });
  await step("nouveautés, déjà vues sur une installation neuve", async () => expect((await call("settings_get", { key: "app.newsSeen" })) === JSON.stringify((await call("app_info").then(JSON.parse)).version), "version vue", await call("settings_get", { key: "app.newsSeen" })));
}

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
for (const question of ["éteins la musique", "ouvre calculator", "va sur youtube", "ouvre un truc inconnu", "j'ai des messages ?", "envoie à Sam : j'arrive", "mets le thème clair", "combien j'ai dépensé ce mois-ci", "quelles sont les actualités ?", "parle-moi du premier", "l'actualité mondiale", "quel temps fait-il ?", "à Lyon", "et demain ?", "c'est qui Clint Eastwood ?"]) await step(`Jarvis : ${question}`, () => call("jarvis_ask", { question }));
for (let i = 1; i <= 4; i++) {
  await step(`fermeture ${i}`, quit);
  await step(`relance ${i}`, async () => { await start(); await wait(9000); });
}
await step("nouveautés, après une mise à jour", async () => {
  // Comme si la version d'avant venait d'être remplacée.
  await call("settings_set", { key: "app.newsSeen", value: "1.3.1" });
  await quit();
  await start();
  await page.waitForSelector(".news", { timeout: 20000 });
  const title = await page.locator(".news h3").allTextContents();
  await page.click("text=Compris");
  await wait(600);
  const seen = await call("settings_get", { key: "app.newsSeen" });
  const now = JSON.stringify(JSON.parse(await call("app_info")).version);
  if (seen !== now || (await page.locator(".news").count())) throw new Error("fenêtre ou version vue : " + seen);
  return title.join(" | ");
});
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
