import {
  BadgeEuro,
  CircleSlash,
  ExternalLink,
  Eye,
  KeyRound,
  Link2,
  Package,
  Percent,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  ShoppingBag,
  ShoppingCart,
  Store,
  Users,
} from "lucide-react";
import { useState } from "react";
import { AreaChart, Bars, Donut, Legend } from "../components/charts";
import { KpiCard } from "../components/Kpi";
import { Banner, CardTitle, Glass, Seg, Switch } from "../components/ui";
import { notify, useShopifyReport, useShopifyStatus } from "../hooks/data";
import { int, money, pct, ratePct, ymd } from "../lib/format";
import { errorMessage, invoke, openExternal } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { ShopifyReport } from "../lib/types";

type Period = "today" | "7d" | "30d" | "month" | "year" | "custom";
const PERIODS: { value: Period; label: string }[] = [
  { value: "today", label: "Aujourd'hui" },
  { value: "7d", label: "7 jours" },
  { value: "30d", label: "30 jours" },
  { value: "month", label: "Ce mois-ci" },
  { value: "year", label: "Année" },
  { value: "custom", label: "Personnalisée" },
];

function tLabel(t: string, grain: string) {
  if (!t) return "";
  if (grain === "hour") return `${t.slice(11, 13) || "00"} h`;
  const d = new Date(t.length <= 10 ? `${t}T00:00:00` : t);
  if (Number.isNaN(d.getTime())) return t;
  if (grain === "month") return d.toLocaleDateString("fr-FR", { month: "short" });
  return d.toLocaleDateString("fr-FR", { day: "numeric", month: "short" });
}

/* ---------------- Connexion ---------------- */
function ConnectPanel() {
  const { toast, updateUi } = useApp();
  const demo = useApp((s) => s.ui.businessDemo);
  const [mode, setMode] = useState<"client_credentials" | "access_token">("client_credentials");
  const [shop, setShop] = useState("");
  const [clientId, setClientId] = useState("");
  const [secret, setSecret] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const submit = async () => {
    setBusy(true);
    setErr(null);
    try {
      await invoke("shopify_connect", {
        input: { shopDomain: shop, authMode: mode, clientId: clientId || null, clientSecret: secret || null, accessToken: token || null },
      });
      setSecret("");
      setToken("");
      toast("Boutique Shopify connectée", "ok");
      updateUi({ businessDemo: false });
      notify("shopify");
    } catch (e) {
      setErr(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="grid cols-2" style={{ alignItems: "start" }}>
      <Glass>
        <div className="row" style={{ gap: 12, marginBottom: "1rem" }}>
          <div className="chip-ico" style={{ background: "rgba(149,191,71,0.14)", color: "#95bf47" }}>
            <Store size={18} />
          </div>
          <div>
            <div style={{ fontWeight: 620, fontSize: "1.05rem" }}>Connecter votre boutique Shopify</div>
            <div className="faint" style={{ fontSize: "0.8rem" }}>Les identifiants sont chiffrés dans le Gestionnaire d'identification Windows.</div>
          </div>
        </div>
        <div style={{ marginBottom: "1rem" }}>
          <Seg
            value={mode}
            onChange={setMode}
            options={[
              { value: "client_credentials", label: "App Dev Dashboard (recommandé)" },
              { value: "access_token", label: "Jeton existant (shpat_)" },
            ]}
          />
        </div>
        <div className="grid" style={{ gap: "0.85rem" }}>
          <label className="field">
            <span>Adresse de la boutique</span>
            <input className="input" placeholder="ma-boutique.myshopify.com" value={shop} onChange={(e) => setShop(e.target.value)} spellCheck={false} />
          </label>
          {mode === "client_credentials" ? (
            <>
              <label className="field">
                <span>Client ID</span>
                <input className="input" value={clientId} onChange={(e) => setClientId(e.target.value)} spellCheck={false} autoComplete="off" />
              </label>
              <label className="field">
                <span>Secret client</span>
                <input className="input" type="password" value={secret} onChange={(e) => setSecret(e.target.value)} autoComplete="off" />
              </label>
            </>
          ) : (
            <label className="field">
              <span>Jeton d'accès Admin API</span>
              <input className="input" type="password" placeholder="shpat_…" value={token} onChange={(e) => setToken(e.target.value)} autoComplete="off" />
            </label>
          )}
          {err && <Banner kind="err">{err}</Banner>}
          <div className="row" style={{ justifyContent: "space-between", marginTop: 4 }}>
            <span className="faint row" style={{ fontSize: "0.76rem", gap: 6 }}>
              <ShieldCheck size={14} /> Connexion directe à l'API officielle, sans serveur tiers
            </span>
            <button className="btn primary" disabled={busy || !shop || (mode === "client_credentials" ? !clientId || !secret : !token)} onClick={submit}>
              <Link2 size={15} />
              {busy ? "Vérification…" : "Connecter"}
            </button>
          </div>
        </div>
      </Glass>

      <Glass delay={0.08}>
        <CardTitle icon={<KeyRound size={15} />}>Créer l'accès en 5 étapes</CardTitle>
        <ol style={{ margin: 0, paddingLeft: "1.2rem", lineHeight: 1.65, fontSize: "0.88rem", color: "var(--text-2)" }}>
          <li>
            Ouvrez le <a className="link" onClick={() => openExternal("https://dev.shopify.com/dashboard")}>Dev Dashboard Shopify <ExternalLink size={11} /></a> avec le compte propriétaire de la boutique et créez une app.
          </li>
          <li>
            Dans la configuration, ajoutez les scopes <code>read_orders</code>, <code>read_products</code> et <code>read_reports</code>.
          </li>
          <li>
            Pour les visiteurs, paniers et conversion (ShopifyQL), demandez l'<strong>accès de niveau 2 aux données clients protégées</strong>.
          </li>
          <li>Publiez une version, puis installez l'app sur votre boutique.</li>
          <li>Copiez le Client ID et le secret ici. Pulse renouvelle seul le jeton (valable 24 h).</li>
        </ol>
        <div className="banner" style={{ marginTop: "1rem" }}>
          <Eye size={16} />
          <div>
            Sans ShopifyQL, Pulse calcule CA, commandes, panier moyen et meilleurs produits directement depuis vos commandes (60 derniers jours sans le scope <code>read_all_orders</code>).
          </div>
        </div>
        <div className="row" style={{ justifyContent: "space-between", marginTop: "1rem", paddingTop: "0.9rem", borderTop: "1px solid var(--line)" }}>
          <div>
            <div style={{ fontWeight: 560, fontSize: "0.88rem" }}>Aperçu de démonstration</div>
            <div className="faint" style={{ fontSize: "0.76rem" }}>Données fictives, clairement signalées</div>
          </div>
          <Switch on={demo} onChange={(v) => updateUi({ businessDemo: v })} label="Aperçu de démonstration" />
        </div>
      </Glass>
    </div>
  );
}

/* ---------------- Tableau de bord ---------------- */
function Dashboard({ report, loading, error, reload, period }: { report: ShopifyReport | null; loading: boolean; error: string | null; reload: () => void; period: Period }) {
  const cur = report?.currency ?? "EUR";
  const m = (v: number) => money(v, cur);
  const mc = (v: number) => money(v, cur, true);
  const k = report?.kpis;
  const grain = report?.range.granularity ?? "day";
  const prevLabel = period === "today" ? "vs hier" : period === "year" ? "vs année précédente" : period === "month" ? "vs mois précédent" : "vs période précédente";
  const cr = ratePct(k?.conversionRate.value);
  const crPrev = ratePct(k?.conversionRate.prev);

  const top = report?.topProducts ?? [];
  const topTotal = top.reduce((a, p) => a + p.revenue, 0);
  const shareItems = top.slice(0, 5).map((p, i) => ({ label: p.title, value: p.revenue, color: `var(--cat-${i + 1})` }));
  const rest = topTotal - shareItems.reduce((a, b) => a + b.value, 0);
  if (rest > 0.5) shareItems.push({ label: "Autres produits", value: rest, color: "var(--cat-other)" });

  return (
    <>
      {error && !report && <Banner kind="err">{error}</Banner>}
      {report?.source === "demo" && (
        <Banner kind="demo">
          <strong>Données de démonstration.</strong> Ces chiffres sont fictifs et servent uniquement à prévisualiser la section. Connectez Shopify pour afficher vos vraies données.
        </Banner>
      )}
      {report?.source === "orders" && (
        <Banner kind="warn">
          <strong>Mode commandes.</strong> {report.errors.analytics ?? "ShopifyQL indisponible."} Les chiffres de ventes sont calculés à partir de vos commandes.
        </Banner>
      )}
      {report?.errors.sessions && <Banner kind="warn">{report.errors.sessions}</Banner>}
      {report?.errors.sales && <Banner kind="err">{report.errors.sales}</Banner>}
      {(error || report?.errors.sales || report?.errors.sessions || report?.source !== "shopifyql") && <div style={{ height: "1rem" }} />}

      <div className="kpis" style={{ marginBottom: "1rem" }}>
        <KpiCard label="Chiffre d'affaires" icon={<BadgeEuro size={14} />} value={k?.revenue.value} prev={k?.revenue.prev} format={m} foot={prevLabel} loading={loading} />
        <KpiCard label="Commandes" icon={<ShoppingBag size={14} />} value={k?.orders.value} prev={k?.orders.prev} format={int} foot={prevLabel} loading={loading} delay={0.03} />
        <KpiCard label="Panier moyen" icon={<ShoppingCart size={14} />} value={k?.aov.value} prev={k?.aov.prev} format={m} loading={loading} delay={0.06} />
        <KpiCard label="Taux de conversion" icon={<Percent size={14} />} value={cr} prev={crPrev} format={(v) => pct(v, 2)} loading={loading} delay={0.09} />
        <KpiCard label="Visiteurs (sessions)" icon={<Users size={14} />} value={k?.sessions.value} prev={k?.sessions.prev} format={int} loading={loading} delay={0.12} />
        <KpiCard label="Visiteurs uniques" icon={<Users size={14} />} value={k?.visitors.value} prev={k?.visitors.prev} format={int} loading={loading} delay={0.15} />
        <KpiCard label="Ajouts au panier" icon={<ShoppingCart size={14} />} value={k?.addToCart.value} prev={k?.addToCart.prev} format={int} hint="Sessions avec au moins un ajout au panier." loading={loading} delay={0.18} />
        <KpiCard
          label="Paniers abandonnés"
          icon={<CircleSlash size={14} />}
          value={k?.abandoned.value}
          prev={k?.abandoned.prev}
          invert
          format={int}
          hint="Calcul : sessions avec ajout au panier − sessions ayant finalisé un achat."
          loading={loading}
          delay={0.21}
        />
        <KpiCard label="Produits vendus" icon={<Package size={14} />} value={k?.itemsSold.value} prev={k?.itemsSold.prev} format={int} loading={loading} delay={0.24} />
        <KpiCard
          label="Remboursements"
          icon={<RotateCcw size={14} />}
          value={k?.refunds.value != null ? Math.abs(k.refunds.value) : null}
          prev={k?.refunds.prev != null ? Math.abs(k.refunds.prev) : null}
          invert
          format={m}
          loading={loading}
          delay={0.27}
        />
      </div>

      <div className="grid cols-3">
        <Glass className="span-2" delay={0.1}>
          <CardTitle
            icon={<BadgeEuro size={15} />}
            right={
              <Legend
                items={[
                  { name: "Période", color: "var(--accent)" },
                  { name: "Précédente", color: "var(--context)", dashed: true },
                ]}
              />
            }
          >
            Évolution du chiffre d'affaires
          </CardTitle>
          <AreaChart
            height={250}
            format={mc}
            xFormat={(l) => tLabel(l, grain)}
            series={[
              { key: "prev", name: "Précédente", color: "var(--context)", dashed: true },
              { key: "cur", name: "Période", color: "var(--accent)" },
            ]}
            data={(report?.revenueSeries ?? []).map((p) => ({ label: p.t, values: { cur: p.revenue, prev: p.prevRevenue } }))}
          />
        </Glass>
        <Glass delay={0.14}>
          <CardTitle icon={<Package size={15} />}>Répartition des ventes</CardTitle>
          {shareItems.length === 0 ? (
            <div className="faint" style={{ fontSize: "0.85rem", padding: "2rem 0", textAlign: "center" }}>
              {loading ? "Chargement…" : "Aucune vente sur la période"}
            </div>
          ) : (
            <div className="row" style={{ gap: "1.2rem", alignItems: "center" }}>
              <Donut items={shareItems} size={150} thickness={14} format={m} center={<div><div className="faint" style={{ fontSize: "0.7rem" }}>Top produits</div><div className="num" style={{ fontWeight: 620 }}>{mc(topTotal)}</div></div>} />
              <div className="grid" style={{ gap: 7, flex: 1, minWidth: 0 }}>
                {shareItems.map((s) => (
                  <div key={s.label} className="row" style={{ gap: 8, fontSize: "0.78rem" }}>
                    <i style={{ width: 8, height: 8, borderRadius: 2, background: s.color, flexShrink: 0 }} />
                    <span className="ellipsis muted" style={{ flex: 1 }}>{s.label}</span>
                    <span className="num">{topTotal ? ((s.value / topTotal) * 100).toFixed(0) : 0} %</span>
                  </div>
                ))}
              </div>
            </div>
          )}
        </Glass>

        <Glass delay={0.16}>
          <CardTitle icon={<ShoppingBag size={15} />}>Évolution des commandes</CardTitle>
          <Bars height={210} format={int} xFormat={(l) => tLabel(l, grain)} series={[{ key: "o", name: "Commandes", color: "var(--accent)" }]} data={(report?.revenueSeries ?? []).slice(-16).map((p) => ({ label: p.t, values: { o: p.orders } }))} />
        </Glass>
        <Glass delay={0.18}>
          <CardTitle icon={<Users size={15} />} right={<Legend items={[{ name: "Sessions", color: "var(--cat-1)" }, { name: "Uniques", color: "var(--cat-2)" }]} />}>
            Visiteurs
          </CardTitle>
          {(report?.visitorSeries.length ?? 0) === 0 ? (
            <div className="faint" style={{ fontSize: "0.85rem", padding: "2.5rem 0", textAlign: "center" }}>
              {report?.errors.sessions ? "Nécessite l'accès ShopifyQL" : loading ? "Chargement…" : "Aucune donnée"}
            </div>
          ) : (
            <AreaChart
              height={210}
              format={int}
              xFormat={(l) => tLabel(l, grain)}
              series={[
                { key: "s", name: "Sessions", color: "var(--cat-1)" },
                { key: "v", name: "Visiteurs uniques", color: "var(--cat-2)", fill: false },
              ]}
              data={report!.visitorSeries.map((p) => ({ label: p.t, values: { s: p.sessions, v: p.visitors } }))}
            />
          )}
        </Glass>
        <Glass delay={0.2}>
          <CardTitle icon={<Package size={15} />}>Meilleurs produits</CardTitle>
          {top.length === 0 ? (
            <div className="faint" style={{ fontSize: "0.85rem", padding: "2rem 0", textAlign: "center" }}>{loading ? "Chargement…" : "Aucune vente"}</div>
          ) : (
            <div className="grid" style={{ gap: 12 }}>
              {top.slice(0, 6).map((p, i) => (
                <div key={p.title}>
                  <div className="row" style={{ justifyContent: "space-between", fontSize: "0.82rem", marginBottom: 5, gap: 10 }}>
                    <span className="ellipsis">
                      <span className="faint num" style={{ marginRight: 8 }}>{i + 1}</span>
                      {p.title}
                    </span>
                    <span className="num" style={{ fontWeight: 600, flexShrink: 0 }}>{mc(p.revenue)}</span>
                  </div>
                  <div className="bar" style={{ height: 5 }}>
                    <i style={{ width: `${(p.revenue / (top[0].revenue || 1)) * 100}%` }} />
                  </div>
                  <div className="faint" style={{ fontSize: "0.72rem", marginTop: 3 }}>{int(p.quantity)} vendus</div>
                </div>
              ))}
            </div>
          )}
        </Glass>
      </div>
      <div className="row faint" style={{ justifyContent: "flex-end", fontSize: "0.74rem", marginTop: "1rem", gap: 8 }}>
        {report && report.source !== "demo" && <>Source : {report.source === "shopifyql" ? "ShopifyQL (API Admin)" : "commandes (API Admin)"} · mis à jour à {new Date(report.fetchedAt).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" })}</>}
        <button className="btn ghost sm" onClick={reload} disabled={loading}>
          <RefreshCw size={13} className={loading ? "spin" : ""} /> Actualiser
        </button>
      </div>
    </>
  );
}

export default function Business() {
  const status = useShopifyStatus();
  const demo = useApp((s) => s.ui.businessDemo);
  const updateUi = useApp((s) => s.updateUi);
  const [period, setPeriod] = useState<Period>("30d");
  const today = new Date();
  const [from, setFrom] = useState(ymd(new Date(today.getFullYear(), today.getMonth(), 1)));
  const [to, setTo] = useState(ymd(today));
  const connected = !!status.data?.connected;
  const rep = useShopifyReport(period, period === "custom" ? from : undefined, period === "custom" ? to : undefined, connected);
  const cfg = status.data?.config;
  const showDash = connected || demo;

  return (
    <div>
      <div className="page-head">
        <div>
          <h1>Business</h1>
          <div className="sub row" style={{ gap: 8 }}>
            {connected ? (
              <>
                <span className="badge ok live">
                  <span className="dot" /> Connecté
                </span>
                {cfg?.shopName ?? cfg?.shopDomain}
              </>
            ) : demo ? (
              <>
                <span className="badge demo">Démonstration</span> Shopify non connecté
              </>
            ) : (
              "Votre activité e-commerce Shopify"
            )}
          </div>
        </div>
        {showDash && (
          <div className="row" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
            {period === "custom" && (
              <>
                <input type="date" className="input" style={{ height: "2.2rem" }} value={from} max={to} onChange={(e) => setFrom(e.target.value)} />
                <span className="faint">→</span>
                <input type="date" className="input" style={{ height: "2.2rem" }} value={to} min={from} max={ymd(today)} onChange={(e) => setTo(e.target.value)} />
              </>
            )}
            <Seg value={period} onChange={setPeriod} options={PERIODS} />
            {demo && !connected && (
              <button className="btn sm" onClick={() => updateUi({ businessDemo: false })}>
                Quitter la démo
              </button>
            )}
          </div>
        )}
      </div>
      {status.loading && !status.data ? null : showDash ? (
        <Dashboard report={rep.data} loading={rep.loading} error={rep.error} reload={rep.reload} period={period} />
      ) : (
        <ConnectPanel />
      )}
    </div>
  );
}
