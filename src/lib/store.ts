import { create } from "zustand";
import { invoke, listen, errorMessage } from "./ipc";
import type { MediaState, PageId, SettingsTab, Snapshot, UpdateStatus } from "./types";

export type WidgetId = "revenue" | "expenses" | "balance" | "savings" | "agenda" | "pc" | "media";
export type MotionMode = "full" | "reduced" | "off";

export interface UiSettings {
  theme: "dark" | "light";
  glass: number; // 0..100
  accent: string;
  scale: number; // 0.85..1.2
  motion: MotionMode;
  refreshMs: number;
  businessRefreshMin: number;
  notifications: boolean;
  closeToTray: boolean;
  userName: string;
  widgets: { id: WidgetId; visible: boolean }[];
  navOrder: PageId[];
  businessDemo: boolean;
  autoUpdate: boolean;
  gameMode: boolean;
}

export const ACCENTS: { id: string; label: string; hex: string }[] = [
  { id: "periwinkle", label: "Pervenche", hex: "#a5b0ff" },
  { id: "ice", label: "Glacier", hex: "#8fd8ff" },
  { id: "mint", label: "Menthe", hex: "#7ee2b8" },
  { id: "amber", label: "Ambre", hex: "#ffc978" },
  { id: "rose", label: "Rose", hex: "#ff9ec4" },
  { id: "silver", label: "Argent", hex: "#d9dbe2" },
];

export const DEFAULT_WIDGETS: UiSettings["widgets"] = [
  { id: "revenue", visible: true },
  { id: "expenses", visible: true },
  { id: "balance", visible: true },
  { id: "savings", visible: true },
  { id: "agenda", visible: true },
  { id: "pc", visible: true },
  { id: "media", visible: true },
];
export const DEFAULT_NAV: PageId[] = ["home", "business", "finances", "agenda", "friends", "pc", "media"];

export const DEFAULT_UI: UiSettings = {
  theme: "dark",
  glass: 60,
  accent: "#a5b0ff",
  scale: 1,
  motion: "full",
  refreshMs: 1000,
  businessRefreshMin: 5,
  notifications: true,
  closeToTray: true,
  userName: "",
  widgets: DEFAULT_WIDGETS,
  navOrder: DEFAULT_NAV,
  businessDemo: false,
  autoUpdate: true,
  gameMode: true,
};

function hexToRgb(hex: string): string {
  const h = hex.replace("#", "");
  const n = parseInt(h.length === 3 ? h.split("").map((c) => c + c).join("") : h, 16);
  return `${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}`;
}

export function applyUi(s: UiSettings) {
  const r = document.documentElement;
  r.dataset.theme = s.theme;
  const prefersReduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  r.dataset.motion = s.motion === "full" && prefersReduced ? "reduced" : s.motion;
  r.style.setProperty("--accent", s.accent);
  r.style.setProperty("--accent-rgb", hexToRgb(s.accent));
  r.style.setProperty("--glass", String((s.glass / 100) * 1.6));
  r.style.setProperty("--scale", String(s.scale));
}

/** Fusionne des réglages enregistrés avec les valeurs par défaut (tolère les anciennes versions). */
function normalize(raw: Partial<UiSettings> | null): UiSettings {
  const s = { ...DEFAULT_UI, ...(raw ?? {}) } as UiSettings;
  const known = new Set(DEFAULT_WIDGETS.map((w) => w.id));
  const widgets = (s.widgets ?? []).filter((w) => known.has(w.id));
  for (const w of DEFAULT_WIDGETS) if (!widgets.find((x) => x.id === w.id)) widgets.push(w);
  s.widgets = widgets;
  const nav = (s.navOrder ?? []).filter((p) => DEFAULT_NAV.includes(p));
  // Une nouvelle page prend sa place habituelle, sans déranger l'ordre choisi.
  DEFAULT_NAV.forEach((p, i) => {
    if (!nav.includes(p)) nav.splice(i === 0 ? 0 : nav.indexOf(DEFAULT_NAV[i - 1]) + 1, 0, p);
  });
  s.navOrder = nav;
  return s;
}

interface Toast {
  id: number;
  kind: "ok" | "err" | "info";
  text: string;
}

interface AppStore {
  ready: boolean;
  page: PageId;
  /** Page quittée pour les Paramètres, où ramène la flèche. */
  lastPage: PageId;
  settingsTab: SettingsTab;
  ui: UiSettings;
  toasts: Toast[];
  setPage: (p: PageId) => void;
  setSettingsTab: (t: SettingsTab) => void;
  load: () => Promise<void>;
  updateUi: (patch: Partial<UiSettings>) => void;
  toast: (text: string, kind?: Toast["kind"]) => void;
  fail: (e: unknown) => void;
}

let saveTimer: number | undefined;
let toastId = 0;

export const useApp = create<AppStore>((set, get) => ({
  ready: false,
  page: "home",
  lastPage: "home",
  settingsTab: "look",
  ui: DEFAULT_UI,
  toasts: [],
  setPage: (page) => set((s) => ({ page, lastPage: page === "settings" && s.page !== "settings" ? s.page : s.lastPage })),
  setSettingsTab: (settingsTab) => set({ settingsTab }),
  load: async () => {
    try {
      const raw = await invoke<Partial<UiSettings> | null>("settings_get", { key: "ui" });
      const ui = normalize(raw);
      applyUi(ui);
      set({ ui, ready: true });
    } catch {
      applyUi(DEFAULT_UI);
      set({ ready: true });
    }
  },
  updateUi: (patch) => {
    const ui = { ...get().ui, ...patch };
    applyUi(ui);
    set({ ui });
    window.clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => {
      invoke("settings_set", { key: "ui", value: ui }).catch((e) => get().fail(e));
    }, 300);
  },
  toast: (text, kind = "info") => {
    const id = ++toastId;
    set({ toasts: [...get().toasts, { id, kind, text }] });
    window.setTimeout(() => set({ toasts: get().toasts.filter((t) => t.id !== id) }), kind === "err" ? 6000 : 3200);
  },
  fail: (e) => get().toast(errorMessage(e), "err"),
}));

// ---------------- Données en direct (PC + média) ----------------

const HISTORY = 90;
export interface HistoryPoint {
  ts: number;
  cpu: number;
  ram: number;
  gpu: number | null;
  rx: number;
  tx: number;
}

interface LiveStore {
  snapshot: Snapshot | null;
  history: HistoryPoint[];
  media: MediaState | null;
  update: UpdateStatus | null;
  /** Personne ne voit Pulse (réduit, rangé, ou recouvert par un jeu) : rien n'est redessiné. */
  asleep: boolean;
  started: boolean;
  start: () => void;
}

/** Comble les mesures espacées prises sans être vu, pour que la courbe garde son rythme. */
function fill(points: HistoryPoint[], step: number): HistoryPoint[] {
  const out: HistoryPoint[] = [];
  for (const b of points) {
    const a = out[out.length - 1];
    const n = a ? Math.round((b.ts - a.ts) / step) : 0;
    if (a && n > 1 && b.ts - a.ts <= 5000) {
      for (let i = 1; i < n; i++) {
        const mix = (x: number, y: number) => x + ((y - x) * i) / n;
        out.push({ ts: mix(a.ts, b.ts), cpu: mix(a.cpu, b.cpu), ram: mix(a.ram, b.ram), gpu: a.gpu == null || b.gpu == null ? null : mix(a.gpu, b.gpu), rx: mix(a.rx, b.rx), tx: mix(a.tx, b.tx) });
      }
    }
    out.push(b);
  }
  return out;
}

export const useLive = create<LiveStore>((set, get) => ({
  snapshot: null,
  history: [],
  media: null,
  update: null,
  asleep: false,
  started: false,
  start: () => {
    if (get().started) return;
    set({ started: true });
    // Reçu pendant le sommeil, montré d'un coup au réveil.
    let late: { points: HistoryPoint[]; snapshot?: Snapshot; media?: MediaState } = { points: [] };
    const sleep = (asleep: boolean) => {
      if (asleep === get().asleep) return;
      document.documentElement.toggleAttribute("data-asleep", asleep);
      if (asleep) return set({ asleep });
      const all = fill([...get().history, ...late.points], useApp.getState().ui.refreshMs);
      set({ asleep, history: all.slice(-HISTORY), snapshot: late.snapshot ?? get().snapshot, media: late.media ?? get().media });
      late = { points: [] };
    };
    const push = (s: Snapshot) => {
      const g = s.gpus[0];
      const point: HistoryPoint = {
        ts: s.ts,
        cpu: s.cpu.usage,
        ram: s.memory.usage,
        gpu: g?.usage ?? null,
        rx: s.network.rxPerSec,
        tx: s.network.txPerSec,
      };
      if (get().asleep) {
        late.snapshot = s;
        late.points = [...late.points.slice(1 - HISTORY), point];
        return;
      }
      const h = get().history;
      const next = h.length >= HISTORY ? [...h.slice(h.length - HISTORY + 1), point] : [...h, point];
      set({ snapshot: s, history: next });
    };
    invoke<Snapshot | null>("system_snapshot").then((s) => s && push(s)).catch(() => {});
    listen<Snapshot>("system://snapshot", push);
    invoke<MediaState>("media_state").then((m) => set({ media: m })).catch(() => {});
    listen<MediaState>("media://state", (m) => (get().asleep ? void (late.media = m) : set({ media: m })));
    listen<boolean>("window://asleep", sleep).then(() => invoke<boolean | null>("window_asleep").then((a) => sleep(!!a)).catch(() => {}));
    invoke<UpdateStatus | null>("updater_status").then((u) => set({ update: u })).catch(() => {});
    listen<UpdateStatus>("update://status", (u) => set({ update: u }));
  },
}));

export async function mediaCommand(command: import("./types").MediaCommand) {
  try {
    await invoke("media_command", { command });
  } catch (e) {
    useApp.getState().fail(e);
  }
}
