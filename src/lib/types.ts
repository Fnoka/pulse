/** Sous-catégories des Paramètres, affichées dans la barre latérale. */
export type SettingsTab = "look" | "home" | "jarvis" | "voice" | "links" | "system" | "updates" | "data" | "about";
export type PageId = "home" | "business" | "finances" | "agenda" | "friends" | "pc" | "media" | "settings";

export interface CpuInfo {
  name: string;
  usage: number;
  perCore: number[];
  frequencyMhz: number | null;
  baseMhz: number | null;
  physicalCores: number | null;
  logicalCores: number;
}
export interface MemoryInfo {
  total: number;
  used: number;
  available: number;
  usage: number;
}
export interface GpuInfo {
  name: string;
  usage: number | null;
  temperatureC: number | null;
  vramUsed: number | null;
  vramTotal: number | null;
  coreMhz: number | null;
  memoryMhz: number | null;
}
export interface DiskInfo {
  name: string;
  mount: string;
  kind: string;
  fileSystem: string;
  total: number;
  available: number;
  used: number;
  removable: boolean;
}
export interface Snapshot {
  ts: number;
  hostname: string;
  os: string;
  cpu: CpuInfo;
  memory: MemoryInfo;
  gpus: GpuInfo[];
  disks: DiskInfo[];
  network: { rxPerSec: number; txPerSec: number; totalRx: number; totalTx: number };
  uptimeSecs: number;
}

export interface AppUsage {
  id: string;
  name: string;
  processes: number;
  cpu: number;
  memory: number;
  gpu: number | null;
  closable: boolean;
}
export interface AppsReport {
  cpu: AppUsage[];
  memory: AppUsage[];
  gpu: AppUsage[];
}
export interface GameSession {
  id: string;
  path: string;
  name: string;
  startedAt: number;
  durationSecs: number;
  cpuAvg: number | null;
  gpuAvg: number | null;
  gpuTempMax: number | null;
  ramMax: number | null;
  vramMax: number | null;
}
export interface GamesReport {
  enabled: boolean;
  active: GameSession | null;
  sessions: GameSession[];
  weekSecs: number;
  ignored: number;
}

export interface JarvisBlock {
  title: string;
  headline: string;
  lines: { label: string; value: string }[];
  alerts: string[];
  excerpt: string | null;
  link: string | null;
}
/** Action proposée par Jarvis, à valider. */
export interface JarvisCard {
  id: string;
  title: string;
  lines: { label: string; value: string }[];
  /** suppression : un clic est exigé */
  danger: boolean;
  button: string;
}
export interface JarvisAnswer {
  text: string;
  /** ai : rédigé par l'IA locale et vérifié ; pulse : écrit par Pulse ; claude : renfort */
  by: "ai" | "pulse" | "claude";
  note: string | null;
  blocks: JarvisBlock[];
  /** la question dépasse l'IA locale */
  suggest: boolean;
  sources: { title: string; url: string }[];
  /** dollars */
  cost: number | null;
  actions: JarvisCard[];
  /** une seule fiche est à choisir */
  exclusive: boolean;
  /** action déjà faite, annulable */
  undo: string | null;
  /** à dire à voix haute, si différent du texte affiché */
  aloud?: string | null;
  /** un ordre vient d'être exécuté : la phrase ne doit pas être rejouée */
  done?: boolean;
  /** phrase non comprise */
  lost?: boolean;
  /** au revoir : l'appel se termine une fois la réponse dite */
  hangUp?: boolean;
}
/** Ce qui partirait chez Claude, montré avant chaque envoi. */
export interface ClaudeDraft {
  id: string;
  question: string;
  system: string;
  items: { title: string; lines: string[]; on: boolean }[];
  web: boolean;
  followUp: boolean;
  estimate: number;
  remaining: number;
}
export interface JarvisStatus {
  config: { enabled: boolean; shortcut: string; model: string };
  /** actualité, météo, Wikipédia */
  outside: { enabled: boolean; place: { name: string; region: string } | null };
  claude: { config: { enabled: boolean; cap: number }; hasKey: boolean; spent: number };
  shortcutError: string | null;
  version: string | null;
  models: { name: string; size: number; tools: boolean; thinking: boolean }[];
  used: string | null;
  suggested: { name: string; hint: string }[];
}

export interface VoiceConfig {
  enabled: boolean;
  /** écoute continue de « OK Jarvis » */
  wake: boolean;
  wakeInGame: boolean;
  mic: string;
  reply: boolean;
  /** voix ElevenLabs */
  voiceId: string;
  voiceName: string;
  /** modèle rapide plutôt que le plus naturel */
  fast: boolean;
  /** respirations, pauses et ton (modèle naturel) */
  expressive: boolean;
  speed: number;
  volume: number;
  duck: boolean;
}
export interface VoiceStatus {
  config: VoiceConfig;
  installed: boolean;
  installing: boolean;
  bytes: number;
  mics: { id: string; name: string }[];
  hasKey: boolean;
  wakeOn: boolean;
  wakeError: string | null;
}

export interface MediaSession {
  id: string;
  appName: string;
  title: string;
  playing: boolean;
}
export interface MediaState {
  supported: boolean;
  active: boolean;
  sessionId: string;
  appId: string;
  appName: string;
  title: string;
  artist: string;
  album: string;
  status: "playing" | "paused" | "stopped" | "changing" | "closed" | "unknown" | "";
  positionMs: number | null;
  durationMs: number | null;
  positionUpdatedAt: number | null;
  canPlay: boolean;
  canPause: boolean;
  canNext: boolean;
  canPrevious: boolean;
  canSeek: boolean;
  thumbnail: string | null;
  volume: number | null;
  muted: boolean | null;
  volumeScope: "app" | "system" | null;
  sessions: MediaSession[];
  error: string | null;
}

export type MediaCommand =
  | { type: "playPause" }
  | { type: "play" }
  | { type: "pause" }
  | { type: "next" }
  | { type: "previous" }
  | { type: "seek"; positionMs: number }
  | { type: "setVolume"; value: number }
  | { type: "toggleMute" }
  | { type: "selectSession"; id: string | null }
  | { type: "refresh" };

export type TxKind = "income" | "expense" | "saving";
export interface Transaction {
  id: string;
  kind: TxKind;
  amountCents: number;
  category: string;
  description: string;
  date: string;
  source: string;
}
export interface FinanceSummary {
  month: string;
  currency: string;
  hasData: boolean;
  transactionCount: number;
  balanceCents: number;
  savingsCents: number;
  netWorthCents: number;
  monthIncomeCents: number;
  monthExpenseCents: number;
  monthSavingCents: number;
  prevMonthIncomeCents: number;
  prevMonthExpenseCents: number;
  budgetTotalCents: number;
  budgetRemainingCents: number | null;
  byCategory: { category: string; amountCents: number; prevAmountCents: number }[];
  budgets: { category: string; limitCents: number; spentCents: number }[];
  series: {
    month: string;
    incomeCents: number;
    expenseCents: number;
    savingCents: number;
    balanceCents: number;
    savingsCents: number;
    netWorthCents: number;
  }[];
}
export interface FinanceOpening {
  balanceCents: number;
  savingsCents: number;
  currency: string;
}

export interface CalEvent {
  id: string;
  title: string;
  description: string;
  category: string;
  start: string; // YYYY-MM-DDTHH:MM
  end: string;
  allDay: boolean;
  reminderMinutes: number | null;
  source: string;
}
export type EventInput = Omit<CalEvent, "id" | "source">;

export interface ShopifyConfig {
  shopDomain: string;
  authMode: "client_credentials" | "access_token";
  clientId?: string | null;
  shopName?: string | null;
  currency?: string | null;
  scopes: string[];
  connectedAt?: string | null;
}
export interface Kpi {
  value: number | null;
  prev: number | null;
  derived?: boolean;
}
export interface ShopifyReport {
  range: { from: string; to: string; prevFrom: string; prevTo: string; granularity: string };
  currency: string | null;
  shopName: string | null;
  source: "shopifyql" | "orders" | "demo";
  kpis: Record<
    | "revenue"
    | "orders"
    | "aov"
    | "itemsSold"
    | "refunds"
    | "sessions"
    | "visitors"
    | "addToCart"
    | "reachedCheckout"
    | "completedCheckout"
    | "conversionRate"
    | "abandoned",
    Kpi
  >;
  revenueSeries: { t: string; revenue: number; orders: number; prevRevenue: number | null; prevOrders?: number | null }[];
  visitorSeries: { t: string; sessions: number; visitors: number }[];
  topProducts: { title: string; revenue: number; quantity: number }[];
  errors: Record<string, string>;
  fetchedAt: string;
}

export interface UpdateStatus {
  state: "idle" | "checking" | "uptodate" | "downloading" | "ready" | "installing" | "error";
  currentVersion: string;
  availableVersion: string | null;
  notes: string | null;
  progress: number | null;
  lastCheck: string | null;
  error: string | null;
  installAt: number | null;
  postponed: boolean;
}

export interface GoogleConfig {
  connected: boolean;
  calendarName: string | null;
  lastSync: string | null;
  eventCount: number;
  error: string | null;
}

export interface LauncherConfig {
  browser: string;
  sites: { name: string; url: string }[];
}
export interface LauncherStatus {
  config: LauncherConfig;
  browsers: { id: string; name: string }[];
  apps: number;
  games: number;
}

export interface Friend {
  id: string;
  name: string;
  /** waiting : il doit confirmer · asking : à moi de confirmer · gone : plus reliés */
  state: "waiting" | "asking" | "friend" | "gone";
  last: string | null;
  lastMine: boolean;
  at: number;
  unread: number;
}
export interface FriendMessage {
  id: string;
  mine: boolean;
  text: string;
  at: number;
  state: "waiting" | "sent" | "delivered" | "failed";
  seen: boolean;
}
export interface FriendsStatus {
  config: { enabled: boolean; name: string; aloud: boolean };
  /** le serveur existe pour cette version */
  available: boolean;
  online: boolean;
  friends: Friend[];
  invites: { code: string; until: number }[];
}
