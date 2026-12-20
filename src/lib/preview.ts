/**
 * APERÇU NAVIGATEUR UNIQUEMENT.
 * Ce module simule le backend quand l'interface est ouverte dans un navigateur
 * (développement de l'UI). Il n'est jamais chargé dans l'application de bureau,
 * où toutes les données viennent du backend Rust. Un bandeau le signale à l'écran.
 */
import type { CalEvent, MediaState, Snapshot, Transaction } from "./types";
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
    cpu: { name: "AMD Ryzen 7 7800X3D 8-Core Processor", usage: cpu, perCore: Array.from({ length: 16 }, (_, i) => Math.max(0, Math.min(100, cpu + Math.sin(t + i) * 20))), frequencyMhz: 4700 + Math.round(Math.sin(t) * 300), baseMhz: 4200, temperatureC: 52 + cpu / 6, physicalCores: 8, logicalCores: 16 },
    memory: { total: 32 * 1024 ** 3, used: 14.2 * 1024 ** 3, available: 17.8 * 1024 ** 3, usage: 44.4 },
    gpus: [{ name: "NVIDIA GeForce RTX 4070 SUPER", usage: 25 + Math.sin(t / 3) * 20, temperatureC: 48 + Math.sin(t / 5) * 4, vramUsed: 3.4 * 1024 ** 3, vramTotal: 12 * 1024 ** 3, coreMhz: 2475, memoryMhz: 10501 }],
    disks: [
      { name: "Windows", mount: "C:\\", kind: "SSD", fileSystem: "NTFS", total: 1000 * 1e9, available: 412 * 1e9, used: 588 * 1e9, removable: false },
      { name: "Data", mount: "D:\\", kind: "HDD", fileSystem: "NTFS", total: 2000 * 1e9, available: 1270 * 1e9, used: 730 * 1e9, removable: false },
    ],
    diskTemps: [{ name: "Samsung SSD 980 PRO 1TB", temperatureC: 41 }],
    network: { rxPerSec: Math.max(0, 2.4e6 + Math.sin(t) * 2e6), txPerSec: Math.max(0, 3e5 + Math.cos(t) * 2e5), totalRx: 48e9, totalTx: 6e9 },
    uptimeSecs: 3 * 3600 + 1200 + Math.floor(t % 1000),
    sensors: { source: "librehardwaremonitor", message: "Aperçu navigateur" },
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

export async function previewInvoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  seed();
  await new Promise((r) => setTimeout(r, 120));
  const a = (args ?? {}) as Record<string, any>;
  switch (cmd) {
    case "settings_get": return (mem[a.key] ?? null) as T;
    case "settings_set": mem[a.key] = a.value; return null as T;
    case "system_snapshot": return snapshot() as T;
    case "media_state": return media as T;
    case "media_command": return null as T;
    case "finance_summary": return summary(a.month ?? new Date().toISOString().slice(0, 7)) as T;
    case "finance_list": return txs.filter((t) => !a.filter?.month || t.date.startsWith(a.filter.month)).sort((x, y) => y.date.localeCompare(x.date)) as T;
    case "finance_get_opening": return { balanceCents: 120000, savingsCents: 800000, currency: "EUR" } as T;
    case "agenda_upcoming": return events.slice(0, a.limit ?? 5) as T;
    case "agenda_list": return events.filter((e) => e.start < a.to && e.end >= a.from) as T;
    case "updater_status": return { state: "uptodate", currentVersion: "0.2.0", availableVersion: null, notes: null, progress: null, lastCheck: new Date().toISOString(), error: null, installAt: null, postponed: false } as T;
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
  return () => {};
}
