import { useCallback, useEffect, useRef, useState } from "react";
import { invoke, errorMessage } from "../lib/ipc";
import { demoReport } from "../lib/demo";
import { useApp, useLive } from "../lib/store";
import type { CalEvent, FinanceSummary, ShopifyConfig, ShopifyReport } from "../lib/types";

export function useAsync<T>(fn: () => Promise<T>, deps: unknown[]) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const seq = useRef(0);
  const run = useCallback(async () => {
    const id = ++seq.current;
    setLoading(true);
    try {
      const r = await fn();
      if (id === seq.current) {
        setData(r);
        setError(null);
      }
    } catch (e) {
      if (id === seq.current) setError(errorMessage(e));
    } finally {
      if (id === seq.current) setLoading(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  useEffect(() => {
    run();
  }, [run]);
  return { data, error, loading, reload: run, setData };
}

/** Bus très simple pour prévenir les autres vues qu'une donnée a changé. */
type Topic = "finance" | "agenda" | "shopify";
const subs: Record<Topic, Set<() => void>> = { finance: new Set(), agenda: new Set(), shopify: new Set() };
export const notify = (t: Topic) => subs[t].forEach((f) => f());
function useTopic(t: Topic, f: () => void) {
  useEffect(() => {
    subs[t].add(f);
    return () => {
      subs[t].delete(f);
    };
  }, [t, f]);
}

export function useFinanceSummary(month?: string) {
  const r = useAsync(() => invoke<FinanceSummary>("finance_summary", { month: month ?? null }), [month]);
  useTopic("finance", r.reload);
  return r;
}

export function useUpcoming(limit = 5) {
  const r = useAsync(() => invoke<CalEvent[]>("agenda_upcoming", { limit }), [limit]);
  useTopic("agenda", r.reload);
  useEffect(() => {
    const id = window.setInterval(r.reload, 60_000);
    return () => window.clearInterval(id);
  }, [r.reload]);
  return r;
}

export function useShopifyStatus() {
  const r = useAsync(() => invoke<{ connected: boolean; config?: ShopifyConfig }>("shopify_status"), []);
  useTopic("shopify", r.reload);
  return r;
}

export function useShopifyReport(period: string, from?: string, to?: string, enabled = true) {
  const demo = useApp((s) => s.ui.businessDemo);
  const refreshMin = useApp((s) => s.ui.businessRefreshMin);
  const r = useAsync<ShopifyReport | null>(async () => {
    if (!enabled) return demo ? demoReport(period) : null;
    return invoke<ShopifyReport>("shopify_report", { input: { period, from: from ?? null, to: to ?? null } });
  }, [period, from, to, enabled, demo]);
  useTopic("shopify", r.reload);
  useEffect(() => {
    if (!enabled) return;
    const id = window.setInterval(r.reload, Math.max(1, refreshMin) * 60_000);
    return () => window.clearInterval(id);
  }, [r.reload, enabled, refreshMin]);
  return r;
}

/** Position de lecture extrapolée localement entre deux mises à jour du backend. */
export function useMediaPosition(): number | null {
  const media = useLive((s) => s.media);
  const [, force] = useState(0);
  useEffect(() => {
    if (media?.status !== "playing") return;
    const id = window.setInterval(() => force((n) => n + 1), 500);
    return () => window.clearInterval(id);
  }, [media?.status]);
  if (!media || media.positionMs == null) return null;
  let pos = media.positionMs;
  if (media.status === "playing" && media.positionUpdatedAt) pos += Date.now() - media.positionUpdatedAt;
  if (media.durationMs != null) pos = Math.min(pos, media.durationMs);
  return Math.max(0, pos);
}

export function useNow(intervalMs = 1000) {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const id = window.setInterval(() => setNow(new Date()), intervalMs);
    return () => window.clearInterval(id);
  }, [intervalMs]);
  return now;
}
