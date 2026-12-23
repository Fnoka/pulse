/**
 * APERÇU NAVIGATEUR UNIQUEMENT.
 * Ce module simule le backend quand l'interface est ouverte dans un navigateur
 * (développement de l'UI). Il n'est jamais chargé dans l'application de bureau,
 * où toutes les données viennent du backend Rust. Un bandeau le signale à l'écran.
 */
import type { FriendMessage, FriendsStatus, AppUsage, CalEvent, GameSession, MediaState, Snapshot, Transaction } from "./types";
import { localIso, ymd } from "./format";

const mem: Record<string, unknown> = {};
const txs: Transaction[] = [];
const events: CalEvent[] = [];
let seeded = false;

function seed() {
  if (seeded) return;
  seeded = true;
  const now = new Date();
  const cats = ["alimentation", "transport", "loisirs", "abonnements", "achats", "logement", "restaurants"];
  let id = 0;
  for (let m = 0; m < 8; m++) {
    const base = new Date(now.getFullYear(), now.getMonth() - m, 1);
    txs.push({ id: String(id++), kind: "income", amountCents: 245000, category: "salaire", description: "Salaire", date: ymd(new Date(base.getFullYear(), base.getMonth(), 1)), source: "manual" });
    txs.push({ id: String(id++), kind: "expense", amountCents: 72000, category: "logement", description: "Loyer", date: ymd(new Date(base.getFullYear(), base.getMonth(), 3)), source: "manual" });
    txs.push({ id: String(id++), kind: "saving", amountCents: 30000, category: "epargne", description: "Virement Livret A", date: ymd(new Date(base.getFullYear(), base.getMonth(), 5)), source: "manual" });
    for (let i = 0; i < 9; i++) {
      const day = Math.min(28, 2 + i * 3);
      if (m === 0 && day > now.getDate()) continue;
      txs.push({ id: String(id++), kind: "expense", amountCents: 1500 + ((i * 3779 + m * 911) % 9000), category: cats[(i + m) % cats.length], description: ["Courses", "Essence", "Cinéma", "Spotify", "Vêtements", "Électricité", "Restaurant"][(i + m) % 7], date: ymd(new Date(base.getFullYear(), base.getMonth(), day)), source: "manual" });
    }
  }
  const t = (d: number, h: number, mi = 0) => {
    const x = new Date(now.getFullYear(), now.getMonth(), now.getDate() + d, h, mi);
    return localIso(x);
  };
  events.push(
    { id: "e1", title: "Point fournisseur", description: "", category: "business", start: t(0, 14), end: t(0, 15), allDay: false, reminderMinutes: 15, source: "local" },
    { id: "e2", title: "Salle de sport", description: "", category: "sante", start: t(0, 18, 30), end: t(0, 19, 45), allDay: false, reminderMinutes: 30, source: "local" },
    { id: "e3", title: "Dîner avec Léa", description: "", category: "social", start: t(1, 20), end: t(1, 22), allDay: false, reminderMinutes: 60, source: "local" },
    { id: "e4", title: "Shooting produits", description: "", category: "business", start: t(2, 10), end: t(2, 12), allDay: false, reminderMinutes: null, source: "local" },
    { id: "e5", title: "Déclaration TVA", description: "", category: "important", start: t(4, 9), end: t(4, 10), allDay: false, reminderMinutes: 1440, source: "local" },
  );
}

let cpu = 18;
function snapshot(): Snapshot {
  cpu = Math.max(3, Math.min(96, cpu + (Math.random() - 0.5) * 14));
  const t = Date.now() / 1000;
  return {
    ts: Date.now(),
    hostname: "APERÇU",
    os: "Windows 11 Pro 24H2",
    cpu: { name: "AMD Ryzen 7 7800X3D 8-Core Processor", usage: cpu, perCore: Array.from({ length: 16 }, (_, i) => Math.max(0, Math.min(100, cpu + Math.sin(t + i) * 20))), frequencyMhz: 4700 + Math.round(Math.sin(t) * 300), baseMhz: 4200, physicalCores: 8, logicalCores: 16 },
    memory: { total: 32 * 1024 ** 3, used: 14.2 * 1024 ** 3, available: 17.8 * 1024 ** 3, usage: 44.4 },
    gpus: [{ name: "NVIDIA GeForce RTX 4070 SUPER", usage: 25 + Math.sin(t / 3) * 20, temperatureC: 48 + Math.sin(t / 5) * 4, vramUsed: 3.4 * 1024 ** 3, vramTotal: 12 * 1024 ** 3, coreMhz: 2475, memoryMhz: 10501 }],
    disks: [
      { name: "Windows", mount: "C:\\", kind: "SSD", fileSystem: "NTFS", total: 1000 * 1e9, available: 412 * 1e9, used: 588 * 1e9, removable: false },
      { name: "Data", mount: "D:\\", kind: "HDD", fileSystem: "NTFS", total: 2000 * 1e9, available: 1270 * 1e9, used: 730 * 1e9, removable: false },
    ],
    network: { rxPerSec: Math.max(0, 2.4e6 + Math.sin(t) * 2e6), txPerSec: Math.max(0, 3e5 + Math.cos(t) * 2e5), totalRx: 48e9, totalTx: 6e9 },
    uptimeSecs: 3 * 3600 + 1200 + Math.floor(t % 1000),
  };
}

const media: MediaState = {
  supported: true, active: true, sessionId: "Spotify.exe", appId: "Spotify.exe", appName: "Spotify",
  title: "Titre en lecture", artist: "Artiste", album: "Album", status: "playing",
  positionMs: 62000, durationMs: 214000, positionUpdatedAt: Date.now(),
  canPlay: true, canPause: true, canNext: true, canPrevious: true, canSeek: true,
  thumbnail: null, volume: 0.62, muted: false, volumeScope: "app",
  sessions: [{ id: "Spotify.exe", appName: "Spotify", title: "Titre en lecture", playing: true }, { id: "Brave", appName: "Brave", title: "Vidéo YouTube", playing: false }],
  error: null,
};

function summary(month: string) {
  seed();
  const [y, m] = month.split("-").map(Number);
  const ymOf = (d: string) => d.slice(0, 7);
  const sum = (k: string, mm: string) => txs.filter((t) => t.kind === k && ymOf(t.date) === mm).reduce((a, t) => a + t.amountCents, 0);
  const series = Array.from({ length: 12 }, (_, i) => {
    const d = new Date(y, m - 1 - (11 - i), 1);
    const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`;
    return { month: key, incomeCents: sum("income", key), expenseCents: sum("expense", key), savingCents: sum("saving", key), balanceCents: 0, savingsCents: 0, netWorthCents: 0 };
  });
  let bal = 120000, sav = 800000;
  for (const s of series) { bal += s.incomeCents - s.expenseCents - s.savingCents; sav += s.savingCents; s.balanceCents = bal; s.savingsCents = sav; s.netWorthCents = bal + sav; }
  const prev = series[10].month;
  const byCat: Record<string, number> = {};
  txs.filter((t) => t.kind === "expense" && ymOf(t.date) === month).forEach((t) => (byCat[t.category] = (byCat[t.category] ?? 0) + t.amountCents));
  const prevCat: Record<string, number> = {};
  txs.filter((t) => t.kind === "expense" && ymOf(t.date) === prev).forEach((t) => (prevCat[t.category] = (prevCat[t.category] ?? 0) + t.amountCents));
  const budgets = [{ category: "alimentation", limitCents: 40000 }, { category: "loisirs", limitCents: 15000 }, { category: "transport", limitCents: 12000 }, { category: "achats", limitCents: 10000 }];
  const exp = sum("expense", month);
  return {
    month, currency: "EUR", hasData: true, transactionCount: txs.length,
    balanceCents: bal, savingsCents: sav, netWorthCents: bal + sav,
    monthIncomeCents: sum("income", month), monthExpenseCents: exp, monthSavingCents: sum("saving", month),
    prevMonthIncomeCents: sum("income", prev), prevMonthExpenseCents: sum("expense", prev),
    budgetTotalCents: 160000, budgetRemainingCents: 160000 - exp,
    byCategory: Object.entries(byCat).sort((a, b) => b[1] - a[1]).map(([category, amountCents]) => ({ category, amountCents, prevAmountCents: prevCat[category] ?? 0 })),
    budgets: budgets.map((b) => ({ ...b, spentCents: byCat[b.category] ?? 0 })),
    series,
  };
}

const G = 1024 ** 3;
let apps: AppUsage[] = [
  { id: "chrome", name: "Google Chrome", processes: 34, cpu: 6.4, memory: 3.1 * G, gpu: 4.2, closable: true },
  { id: "game", name: "Hades II", processes: 1, cpu: 21.8, memory: 2.4 * G, gpu: 71, closable: true },
  { id: "discord", name: "Discord", processes: 6, cpu: 1.2, memory: 0.6 * G, gpu: 0.8, closable: true },
  { id: "svc", name: "Services Windows", processes: 81, cpu: 0.9, memory: 1.1 * G, gpu: null, closable: false },
  { id: "pulse", name: "Pulse", processes: 7, cpu: 0.7, memory: 0.4 * G, gpu: 1.9, closable: false },
  { id: "spotify", name: "Spotify", processes: 5, cpu: 0.4, memory: 0.5 * G, gpu: 0.2, closable: true },
];
let asked = "";
const game = (id: string, name: string, hoursAgo: number, secs: number, gpu: number, gt: number, cpuAvg: number): GameSession => ({
  id, name, path: `C:\\${name}.exe`, startedAt: Date.now() - hoursAgo * 3_600_000, durationSecs: secs, gpuAvg: gpu, gpuTempMax: gt, cpuAvg, ramMax: 17.4 * G, vramMax: 6.2 * G,
});
let games: GameSession[] = [
  game("g1", "Hades II", 5, 5040, 72, 66, 31),
  game("g2", "Cyberpunk 2077", 27, 9360, 97, 81, 58),
  game("g3", "Rocket League", 52, 2700, 48, 61, 24),
  game("g4", "Hades II", 76, 3900, 70, 65, 30),
];
let ignoredGames = 0;

// ?sansamis : première visite · ?relier : pas encore relié · sinon, un message reçu dans la nuit.
const frAgo = (min: number) => Date.now() - min * 60_000;
const frIs = (k: string) => new URLSearchParams(location.search).has(k);
const frNight = new Date(new Date().setHours(0, 0, 0, 0)).getTime() - 19 * 60_000;
const fr: FriendsStatus = {
  config: { enabled: !frIs("sansamis"), name: "Léa", aloud: false }, available: true, online: true, invites: [],
  friends: frIs("sansamis") || frIs("relier") ? [] : [{ id: "s", name: "Sam", state: "friend", last: "Bonne nuit ! Le colis arrive demain matin, tu peux l'ouvrir sans moi.", lastMine: false, at: frNight, unread: 1 }],
};
const frMsg = (id: string, mine: boolean, text: string, at: number, seen = true): FriendMessage => ({ id, mine, text, at, state: "delivered", seen });
const frTalk: Record<string, FriendMessage[]> = {
  s: [
    frMsg("1", true, "Salut ! C'est bon, tu as Pulse ?", frAgo(3000)),
    frMsg("2", false, "Oui, installé 👌", frAgo(2990)),
    frMsg("3", true, "Parfait. Je file dormir, laisse-moi un message si besoin.", frNight - 3_600_000),
    frMsg("4", false, "Bonne nuit ! Le colis arrive demain matin, tu peux l'ouvrir sans moi.", frNight, false),
  ],
};
const frRead = (id: string) => { frTalk[id]?.forEach((m) => (m.seen = true)); fr.friends.forEach((f) => { if (f.id === id && f.unread) { f.unread = 0; tellFriends(); } }); };
const tellFriends = () => (window as any).__emit?.("friends://changed", null);

export async function previewInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  seed();
  await new Promise((r) => setTimeout(r, 120));
  const a = (args ?? {}) as Record<string, any>;
  switch (cmd) {
    // « ?nouveautes=1.2.0 » imite une mise à jour depuis cette version.
    case "settings_get": return (mem[a.key] ?? (a.key === "app.newsSeen" ? new URLSearchParams(location.search).get("nouveautes") : null)) as T;
    case "settings_set": mem[a.key] = a.value; return null as T;
    case "system_snapshot": return snapshot() as T;
    case "voice_status": return {
      config: (mem.voice ??= { enabled: true, wake: false, wakeInGame: true, mic: "", reply: true, voiceId: "", voiceName: "", fast: false, expressive: true, speed: 1, volume: 0.9, duck: true }),
      installed: !new URLSearchParams(location.search).has("sansvoix"), installing: false, bytes: 488251891, mics: [{ id: "a", name: "Micro (USB)" }], hasKey: !!mem.voiceKey, wakeOn: !!(mem.voice as any).wake, wakeError: null,
    } as T;
    case "voice_configure": mem.voice = a.value; return null as T;
    case "voice_test_mic": await new Promise((r) => setTimeout(r, 1200)); return "Jarvis, donne-moi l'actu de mes stats." as T;
    case "voice_key": mem.voiceKey = a.key; return null as T;
    case "voice_choose": await new Promise((r) => setTimeout(r, 600)); Object.assign(mem.voice as object, { voiceId: a.id, voiceName: "Voix d'exemple" }); return "Voix d'exemple" as T;
    case "voice_take": { const q = (window as any).__heard ?? null; (window as any).__heard = null; return q as T; }
    case "jarvis_rest":
      if (mem.call) (window as any).__emit("jarvis://tuck", null);
      return null as T;
    case "voice_call_state": return (mem.call ?? null) as T;
    case "voice_call_start":
      mem.call = { since: Date.now() - 151_000, live: true, muted: false };
      (window as any).__emit("voice://call", { call: mem.call, error: null });
      return null as T;
    case "voice_call_mute":
      mem.call = { ...(mem.call as object), muted: a.muted };
      (window as any).__emit("voice://call", { call: mem.call, error: null });
      return null as T;
    case "voice_call_stop":
      mem.call = null;
      (window as any).__emit("voice://call", { call: null, error: null });
      return null as T;
    case "jarvis_context": return { game: new URLSearchParams(location.search).has("jeu") ? "Marvel Rivals" : null, claude: true } as T;
    case "jarvis_status": return {
      config: (mem.jarvis ??= { enabled: true, shortcut: "Alt+J", model: "" }), shortcutError: null, version: "0.9.2",
      outside: (mem.outside ??= { enabled: true, place: null }),
      claude: (mem.claude ??= { config: { enabled: false, cap: 5 }, hasKey: false, spent: 0.42 }),
      models: [{ name: "qwen3:8b", size: 5.2e9, tools: true, thinking: true }], used: "qwen3:8b",
      suggested: [{ name: "qwen3:8b", hint: "5,2 Go, le plus fiable" }, { name: "qwen3:4b", hint: "2,5 Go, plus rapide et plus léger" }],
    } as T;
    case "jarvis_claude_key": mem.claude = { config: { enabled: false, cap: 5 }, hasKey: !!a.key, spent: 0.42 }; return null as T;
    case "jarvis_claude_configure": (mem.claude as any).config = a.value; return null as T;
    case "jarvis_claude_test": return "Claude Opus 5.6" as T;
    case "jarvis_claude_draft": return {
      id: "d1", question: a.question, system: "Tu es Jarvis, l'assistant de Pulse…", web: false, followUp: false, estimate: 0.03, remaining: 4.58,
      items: [
        { title: "Finances, ce mois-ci", on: true, lines: ["Ce mois-ci : 1 078,59 € de dépenses et 2 450,00 € de revenus.", "- Dépenses « Restaurants » : 74,50 €", "- Dépenses « Abonnements » : 96,00 €", "- Solde actuel : 8 517,61 €"] },
        { title: "Échange précédent", on: false, lines: ["Question : Combien en restaurants ?", "Réponse : 74,50 €"] },
      ],
    } as T;
    case "jarvis_claude_send": {
      await new Promise((r) => setTimeout(r, 800));
      if (a.id === "d1") return { draft: { id: "d2", question: "", system: "", web: false, followUp: true, estimate: 0.03, remaining: 4.55, items: [{ title: "Finances, cette année", on: true, lines: ["Cette année : 13 420,00 € de dépenses.", "- Dépenses « Abonnements » : 1 152,00 €"] }] } } as T;
      return { answer: { text: "Commencez par les abonnements : 96,00 € par mois, 1 152,00 € cette année. C'est la dépense la plus facile à réduire, car elle repart toute seule chaque mois, sans vous demander votre avis.", by: "claude", note: null, blocks: [], actions: [], exclusive: false, undo: null, suggest: false, sources: [{ title: "Exemple de source", url: "https://example.com" }], cost: 0.041 } } as T;
    }
    case "jarvis_action_confirm": return { text: "C'est noté.", undo: "u2" } as T;
    case "jarvis_action_undo": return "C'est annulé." as T;
    case "jarvis_configure": mem.jarvis = a.value; return null as T;
    case "jarvis_outside_configure": {
      const old = mem.outside as any;
      return (mem.outside = { enabled: a.enabled, place: a.city == null ? old?.place ?? null : a.city ? { name: a.city, region: "Auvergne-Rhône-Alpes, France" } : null }) as T;
    }
    case "jarvis_test":
      await new Promise((r) => setTimeout(r, 900));
      return { model: "qwen3:8b", loadSeconds: 4.2, seconds: 1.8, gpu: 1, answer: "74,50 €", ok: true } as T;
    case "jarvis_ask": {
      await new Promise((r) => setTimeout(r, 700));
      const block = (title: string, lines: [string, string][], more = {}) => ({ title, headline: "", lines: lines.map(([label, value]) => ({ label, value })), alerts: [], excerpt: null, link: null, ...more });
      const base = { suggest: false, sources: [], cost: null, actions: [], exclusive: false, undo: null };
      const card = (title: string, lines: [string, string][], button: string, danger = false) => ({ id: title + lines[0][1], title, lines: lines.map(([label, value]) => ({ label, value })), button, danger });
      if (/actualit/i.test(a.question))
        return { ...base, by: "pulse", note: null, text: "À la une : Une trêve de Noël en discussion en Ukraine. Verglas : quatre départements en vigilance jaune. Les Françaises championnes d'Europe de handball.",
          sources: [{ title: "franceinfo : Une trêve de Noël en discussion en Ukraine", url: "https://www.franceinfo.fr/a" }, { title: "franceinfo : Verglas : quatre départements en vigilance jaune", url: "https://www.franceinfo.fr/b" }],
          blocks: [block("Actualité à la une", [], { excerpt: "1. Une trêve de Noël en discussion en Ukraine\nLes négociations reprennent lundi, avec un échange de prisonniers au programme.\n\n2. Verglas : quatre départements en vigilance jaune\nPrudence sur les routes du quart nord-est." })] } as T;
      if (/th[eè]me/i.test(a.question)) return { ...base, by: "pulse", note: null, blocks: [], text: "C'est fait.", undo: "u1" } as T;
      if (/supprime/i.test(a.question))
        return { ...base, by: "pulse", note: null, blocks: [], text: "J'en vois plusieurs. Laquelle je supprime ?", exclusive: true, actions: [
          card("Dépense", [["Montant", "32 €"], ["Libellé", "Sushi Shop"], ["Date", "dimanche 20 décembre"]], "Supprimer", true),
          card("Dépense", [["Montant", "42,50 €"], ["Libellé", "Sushi Léon"], ["Date", "mercredi 2 décembre"]], "Supprimer", true),
        ] } as T;
      if (/ajoute/i.test(a.question))
        return { ...base, by: "pulse", note: null, blocks: [], text: "25 € en restaurants, hier. Je note ?", actions: [card("Nouvelle dépense", [["Montant", "25 €"], ["Catégorie", "Restaurants"], ["Date", "lundi 21 décembre"]], "Ajouter")] } as T;
      if (/buff|nerf/i.test(a.question))
        return { ...base,
          text: "Oui, ça parle de « Hela » dans « Version 5.5 Patch Notes », du 18 décembre.", by: "pulse",
          note: "Sans l'IA pendant la partie.",
          blocks: [block("Notes de mise à jour, Marvel Rivals", [], { excerpt: "Hela\n- Damage reduced from 75 to 70.\n- Range increased to 40m.", link: "https://store.steampowered.com/" })],
        } as T;
      if (/restaurant/i.test(a.question))
        return { ...base, text: "74,50 €. Le budget est dépassé de 14,50 €.", by: "ai", note: null, blocks: [block("Finances, ce mois-ci", [["Dépensé", "74,50 €"], ["Le mois dernier à la même date", "50,00 €"], ["Écart", "+24,50 € (+49,0 %)"], ["20 décembre, Sushi", "32,00 €"]], { alerts: ["Le budget Restaurants est dépassé de 14,50 €."] })] } as T;
      if (/conomiser/i.test(a.question))
        return { ...base, suggest: true, text: "Là, ça me dépasse. Je demande à Claude ?", by: "pulse", note: null, blocks: [] } as T;
      return { ...base, text: "1 240,50 € de ventes et 1 078,59 € de dépenses ce mois-ci. Deux commandes de plus depuis hier, et les restos débordent un peu.", by: "ai", note: null, blocks: [block("Résumé", [["Chiffre d'affaires du mois", "1 240,50 €"], ["Commandes du mois", "18"], ["Dépenses du mois", "1 078,59 €"], ["PC", "processeur à 12 %, carte graphique à 4 %, mémoire à 44 %"]], { alerts: ["Budget Restaurants dépassé : 74,50 € sur 60,00 €."] })] } as T;
    }
    case "friends_state": return structuredClone(fr) as T;
    case "friends_configure": fr.config = { enabled: true, name: a.name, aloud: a.aloud }; tellFriends(); return null as T;
    case "friends_invite": fr.invites.unshift({ code: "7K2M-Q9XT-4HBN-WZ6R", until: Date.now() + 86_400_000 }); tellFriends(); return fr.invites[0].code as T;
    case "friends_uninvite": fr.invites = []; tellFriends(); return null as T;
    case "friends_join": return "Sam" as T;
    case "friends_answer": fr.friends = fr.friends.flatMap((f) => (f.id !== a.id ? [f] : a.accept ? [{ ...f, state: "friend" as const }] : [])); tellFriends(); return null as T;
    case "friends_messages": return [...(frTalk[a.id] ?? [])] as T;
    case "friends_read":
    case "friends_viewing": if (a.id) frRead(a.id); return null as T;
    case "friends_send": (frTalk[a.id] ??= []).push({ id: String(Date.now()), mine: true, text: a.text, at: Date.now(), state: "sent", seen: true }); tellFriends(); return null as T;
    case "launcher_status": return { config: (mem.web ??= { browser: "", sites: [{ name: "Ma boutique", url: "https://admin.shopify.com/store/exemple" }] }), browsers: [{ id: "chrome", name: "Google Chrome" }, { id: "firefox", name: "Mozilla Firefox" }], apps: 87, games: 6 } as T;
    case "launcher_configure": mem.web = a.value; return null as T;
    case "apps_top": {
      const top = (f: (x: AppUsage) => number) => [...apps].filter((x) => f(x) > 0).sort((x, y) => f(y) - f(x)).slice(0, 5);
      return { cpu: top((x) => x.cpu), memory: top((x) => x.memory), gpu: top((x) => x.gpu ?? 0) } as T;
    }
    case "app_close": {
      await new Promise((r) => setTimeout(r, 900));
      if (a.id === "discord" && !a.force && asked !== a.id) { asked = a.id; return true as T; }
      apps = apps.filter((x) => x.id !== a.id);
      return false as T;
    }
    case "games_state": {
      const active = new URLSearchParams(location.search).has("jeu") ? game("live", "Hades II", 0.4, 1440, 74, 64, 33) : null;
      return { enabled: true, active, sessions: games, weekSecs: games.reduce((n, g) => n + g.durationSecs, 0), ignored: ignoredGames } as T;
    }
    case "game_delete": games = games.filter((g) => g.id !== a.id); return null as T;
    case "game_ignore": games = games.filter((g) => g.path !== a.path); ignoredGames++; return null as T;
    case "game_ignored_reset": ignoredGames = 0; return null as T;
    case "media_state": return media as T;
    case "media_command": return null as T;
    case "finance_summary": return summary(a.month ?? new Date().toISOString().slice(0, 7)) as T;
    case "finance_list": return txs.filter((t) => !a.filter?.month || t.date.startsWith(a.filter.month)).sort((x, y) => y.date.localeCompare(x.date)) as T;
    case "finance_get_opening": return { balanceCents: 120000, savingsCents: 800000, currency: "EUR" } as T;
    case "agenda_upcoming": return events.slice(0, a.limit ?? 5) as T;
    case "agenda_list": return events.filter((e) => e.start < a.to && e.end >= a.from) as T;
    case "updater_status": return { state: "uptodate", currentVersion: "1.4.0", availableVersion: null, notes: null, progress: null, lastCheck: new Date().toISOString(), error: null, installAt: null, postponed: false } as T;
    case "shopify_status": return { connected: false } as T;
    case "app_info": return { version: "0.1.0", name: "Pulse", dataDir: "%APPDATA%\\app.pulse.dashboard", tauri: "2", platform: "aperçu", arch: "", shopifyApiVersion: "2026-10" } as T;
    default: return null as T;
  }
}

export async function previewListen<T>(event: string, handler: (p: T) => void) {
  if (event === "system://snapshot") {
    const id = window.setInterval(() => handler(snapshot() as T), 1000);
    return () => window.clearInterval(id);
  }
  // Essais : window.__emit(nom, données) imite un événement du backend.
  const all = ((window as any).__listeners ??= {}) as Record<string, ((p: unknown) => void)[]>;
  (all[event] ??= []).push(handler as (p: unknown) => void);
  (window as any).__emit = (e: string, p: unknown) => (all[e] ?? []).forEach((f) => f(p));
  return () => {
    all[event] = (all[event] ?? []).filter((f) => f !== handler);
  };
}
