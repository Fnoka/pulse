/**
 * Données de DÉMONSTRATION pour la section Business.
 * Utilisées uniquement quand l'utilisateur active « Aperçu de démonstration » ;
 * l'interface affiche alors un bandeau explicite « Données fictives ».
 */
import type { ShopifyReport } from "./types";
import { ymd } from "./format";

function rand(seed: number) {
  let s = seed;
  return () => {
    s = (s * 16807) % 2147483647;
    return (s - 1) / 2147483646;
  };
}

export function demoReport(period: string): ShopifyReport {
  const r = rand(42 + period.length * 7);
  const today = new Date();
  const days = period === "today" ? 24 : period === "7d" ? 7 : period === "30d" ? 30 : period === "month" ? today.getDate() : 12;
  const grain = period === "today" ? "hour" : period === "year" ? "month" : "day";
  const scale = grain === "hour" ? 0.06 : grain === "month" ? 28 : 1;
  const revenueSeries = Array.from({ length: days }, (_, i) => {
    const base = 820 + Math.sin(i / 2.3) * 180 + r() * 260;
    const prev = 740 + Math.cos(i / 2.1) * 160 + r() * 220;
    let t: string;
    if (grain === "hour") t = `${ymd(today)}T${String(i).padStart(2, "0")}:00:00`;
    else if (grain === "month") t = `${today.getFullYear()}-${String(i + 1).padStart(2, "0")}-01`;
    else {
      const d = new Date(today);
      d.setDate(today.getDate() - (days - 1 - i));
      t = ymd(d);
    }
    const revenue = Math.round(base * scale * 100) / 100;
    return { t, revenue, orders: Math.round((revenue / 46) * (0.9 + r() * 0.2)), prevRevenue: Math.round(prev * scale * 100) / 100, prevOrders: null };
  });
  const visitorSeries = revenueSeries.map((p) => ({ t: p.t, sessions: Math.round(p.revenue / 1.9), visitors: Math.round(p.revenue / 2.4) }));
  const sum = (k: "revenue" | "prevRevenue" | "orders") => revenueSeries.reduce((a, p) => a + (p[k] ?? 0), 0);
  const rev = sum("revenue");
  const prevRev = sum("prevRevenue");
  const orders = sum("orders");
  const sessions = visitorSeries.reduce((a, p) => a + p.sessions, 0);
  const visitors = visitorSeries.reduce((a, p) => a + p.visitors, 0);
  const atc = Math.round(sessions * 0.084);
  const done = Math.round(sessions * 0.024);
  const k = (value: number, prev: number) => ({ value, prev });
  return {
    range: { from: revenueSeries[0].t.slice(0, 10), to: ymd(today), prevFrom: "", prevTo: "", granularity: grain },
    currency: "EUR",
    shopName: "Boutique de démonstration",
    source: "demo",
    kpis: {
      revenue: k(rev, prevRev),
      orders: k(orders, Math.round(orders * 0.91)),
      aov: k(rev / Math.max(1, orders), (prevRev / Math.max(1, orders * 0.91))),
      itemsSold: k(Math.round(orders * 1.6), Math.round(orders * 1.5)),
      refunds: k(-Math.round(rev * 0.021), -Math.round(prevRev * 0.026)),
      sessions: k(sessions, Math.round(sessions * 0.94)),
      visitors: k(visitors, Math.round(visitors * 0.96)),
      addToCart: k(atc, Math.round(atc * 0.9)),
      reachedCheckout: k(Math.round(sessions * 0.041), Math.round(sessions * 0.038)),
      completedCheckout: k(done, Math.round(done * 0.92)),
      conversionRate: k(0.024, 0.0221),
      abandoned: { value: atc - done, prev: Math.round(atc * 0.9 - done * 0.92), derived: true },
    },
    revenueSeries,
    visitorSeries,
    topProducts: [
      { title: "Sweat oversize — Noir", revenue: rev * 0.24, quantity: Math.round(orders * 0.3) },
      { title: "T-shirt essentiel — Blanc", revenue: rev * 0.18, quantity: Math.round(orders * 0.42) },
      { title: "Casquette brodée", revenue: rev * 0.12, quantity: Math.round(orders * 0.22) },
      { title: "Pantalon cargo — Sable", revenue: rev * 0.11, quantity: Math.round(orders * 0.12) },
      { title: "Tote bag recyclé", revenue: rev * 0.07, quantity: Math.round(orders * 0.18) },
      { title: "Chaussettes (x3)", revenue: rev * 0.05, quantity: Math.round(orders * 0.2) },
    ],
    errors: {},
    fetchedAt: new Date().toISOString(),
  };
}
