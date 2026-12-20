const nf = (opts: Intl.NumberFormatOptions) => new Intl.NumberFormat("fr-FR", opts);

export function money(value: number | null | undefined, currency = "EUR", compact = false): string {
  if (value == null || Number.isNaN(value)) return "—";
  try {
    return nf({
      style: "currency",
      currency,
      maximumFractionDigits: compact || Math.abs(value) >= 10000 ? 0 : 2,
      minimumFractionDigits: compact || Math.abs(value) >= 10000 ? 0 : 2,
      notation: compact && Math.abs(value) >= 100000 ? "compact" : "standard",
    }).format(value);
  } catch {
    return `${value.toFixed(2)} ${currency}`;
  }
}
export const cents = (c: number | null | undefined, currency = "EUR", compact = false) =>
  c == null ? "—" : money(c / 100, currency, compact);

export function int(value: number | null | undefined): string {
  if (value == null || Number.isNaN(value)) return "—";
  return nf({ maximumFractionDigits: 0 }).format(value);
}
export function pct(value: number | null | undefined, digits = 1): string {
  if (value == null || Number.isNaN(value)) return "—";
  return `${nf({ maximumFractionDigits: digits, minimumFractionDigits: digits }).format(value)} %`;
}
/** ShopifyQL renvoie les taux soit en fraction (0.021) soit en pourcentage (2.1). */
export function ratePct(v: number | null | undefined): number | null {
  if (v == null) return null;
  return v <= 1 ? v * 100 : v;
}

export function bytes(b: number | null | undefined, digits = 1): string {
  if (b == null) return "—";
  const u = ["o", "Ko", "Mo", "Go", "To"];
  let i = 0;
  let v = b;
  while (v >= 1024 && i < u.length - 1) {
    v /= 1024;
    i++;
  }
  return `${nf({ maximumFractionDigits: i >= 3 ? digits : 0 }).format(v)} ${u[i]}`;
}
export function speed(bps: number | null | undefined): string {
  if (bps == null) return "—";
  const bits = bps * 8;
  if (bits >= 1e9) return `${nf({ maximumFractionDigits: 2 }).format(bits / 1e9)} Gb/s`;
  if (bits >= 1e6) return `${nf({ maximumFractionDigits: 1 }).format(bits / 1e6)} Mb/s`;
  if (bits >= 1e3) return `${nf({ maximumFractionDigits: 0 }).format(bits / 1e3)} kb/s`;
  return `${nf({ maximumFractionDigits: 0 }).format(bits)} b/s`;
}
export function duration(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d} j ${h} h ${String(m).padStart(2, "0")}`;
  if (h > 0) return `${h} h ${String(m).padStart(2, "0")} min`;
  return `${m} min`;
}
export function clock(ms: number | null | undefined): string {
  if (ms == null || ms < 0) return "0:00";
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}` : `${m}:${String(r).padStart(2, "0")}`;
}
export function delta(cur: number | null | undefined, prev: number | null | undefined): number | null {
  if (cur == null || prev == null) return null;
  if (prev === 0) return cur === 0 ? 0 : null;
  return ((cur - prev) / Math.abs(prev)) * 100;
}

export const pad = (n: number) => String(n).padStart(2, "0");
export const ymd = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
export const ym = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}`;
export const hm = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
export const localIso = (d: Date) => `${ymd(d)}T${hm(d)}`;
export function parseLocal(s: string): Date {
  const [date, time = "00:00"] = s.split("T");
  const [y, m, d] = date.split("-").map(Number);
  const [hh, mm] = time.split(":").map(Number);
  return new Date(y, m - 1, d, hh || 0, mm || 0);
}
export function monthLabel(ymStr: string, short = false): string {
  const [y, m] = ymStr.split("-").map(Number);
  return new Date(y, m - 1, 1).toLocaleDateString("fr-FR", short ? { month: "short" } : { month: "long", year: "numeric" });
}
export const capitalize = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
