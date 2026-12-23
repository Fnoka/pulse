import { DndContext, PointerSensor, closestCenter, useSensor, useSensors, type DragEndEvent } from "@dnd-kit/core";
import { SortableContext, arrayMove, rectSortingStrategy, useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { motion } from "framer-motion";
import { ArrowRight, CalendarDays, Check, Cpu, Eye, EyeOff, GripVertical, Landmark, LayoutGrid, MessagesSquare, Music2, PiggyBank, Receipt, TrendingUp } from "lucide-react";
import type { ReactNode } from "react";
import { useState } from "react";
import { Sparkline } from "../components/charts";
import { LiveChart } from "../components/LiveChart";
import { Artwork, Transport } from "../components/MediaControls";
import { AnimatedNumber, Delta, Tip } from "../components/ui";
import { useFinanceSummary, useNow, useShopifyReport, useShopifyStatus, useUpcoming } from "../hooks/data";
import { dailyQuote, eventColor } from "../lib/catalog";
import { capitalize, delta, money, parseLocal } from "../lib/format";
import { newsLine, useFriends } from "../lib/friends";
import { useApp, useLive, type HistoryPoint, type WidgetId } from "../lib/store";

const WIDGET_META: Record<WidgetId, { label: string; wide?: boolean; tall?: boolean }> = {
  revenue: { label: "Chiffre d'affaires du mois" },
  expenses: { label: "Dépenses du mois" },
  balance: { label: "Solde bancaire" },
  savings: { label: "Épargne" },
  agenda: { label: "Prochains événements", wide: true, tall: true },
  pc: { label: "Performances du PC", wide: true },
  media: { label: "En lecture", wide: true },
};

function greeting(h: number) {
  if (h >= 5 && h < 12) return "Bonjour";
  if (h >= 12 && h < 18) return "Bon après-midi";
  if (h >= 18 && h < 22) return "Bonsoir";
  return "Bonne nuit";
}

function Hero() {
  const now = useNow(1000);
  const name = useApp((s) => s.ui.userName);
  const date = capitalize(now.toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long", year: "numeric" }));
  const time = now.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });
  const secs = String(now.getSeconds()).padStart(2, "0");
  const item = (d: number) => ({
    initial: { opacity: 0, y: 16, filter: "blur(10px)" },
    animate: { opacity: 1, y: 0, filter: "blur(0px)" },
    transition: { duration: 0.8, delay: d, ease: [0.22, 1, 0.36, 1] as const },
  });
  return (
    <section style={{ display: "flex", alignItems: "flex-end", justifyContent: "space-between", gap: "2rem", margin: "1.2rem 0 2rem", flexWrap: "wrap" }}>
      <div style={{ minWidth: 0 }}>
        <motion.div {...item(0)} className="muted" style={{ fontSize: "0.92rem", fontWeight: 520 }}>
          {date}
        </motion.div>
        <motion.h1 {...item(0.08)} style={{ fontSize: "2.9rem", fontWeight: 640, letterSpacing: "-0.04em", margin: "0.35rem 0 0.6rem", lineHeight: 1.05 }}>
          {greeting(now.getHours())}
          {name ? `, ${name}` : ""}.
        </motion.h1>
        <motion.p {...item(0.18)} style={{ margin: 0, fontSize: "1.02rem", color: "var(--text-2)", maxWidth: 620, lineHeight: 1.5 }}>
          « {dailyQuote(now)} »
        </motion.p>
      </div>
      <motion.div {...item(0.12)} className="num" style={{ textAlign: "right", lineHeight: 1 }}>
        <span style={{ fontSize: "4.6rem", fontWeight: 250, letterSpacing: "-0.05em" }}>{time}</span>
        <span style={{ fontSize: "1.5rem", fontWeight: 350, color: "var(--text-3)", marginLeft: 6 }}>{secs}</span>
      </motion.div>
    </section>
  );
}

function Tile({ title, icon, onOpen, children }: { title: string; icon: ReactNode; onOpen?: () => void; children: ReactNode }) {
  return (
    <>
      <div className="card-title">
        {icon}
        <span>{title}</span>
        <span className="spacer" />
        {onOpen && (
          <button className="btn ghost sm icon-btn" onClick={onOpen} aria-label={`Ouvrir ${title}`}>
            <ArrowRight size={15} />
          </button>
        )}
      </div>
      {children}
    </>
  );
}

const big: React.CSSProperties = { fontSize: "1.95rem", fontWeight: 630, letterSpacing: "-0.03em", lineHeight: 1.1 };

function RevenueWidget() {
  const go = useApp((s) => s.setPage);
  const demo = useApp((s) => s.ui.businessDemo);
  const status = useShopifyStatus();
  const connected = !!status.data?.connected;
  const rep = useShopifyReport("month", undefined, undefined, connected);
  const r = rep.data;
  const k = r?.kpis.revenue;
  return (
    <Tile title="Chiffre d'affaires du mois" icon={<TrendingUp size={15} />} onOpen={() => go("business")}>
      {!connected && !demo ? (
        <div>
          <div className="faint" style={{ fontSize: "0.85rem", lineHeight: 1.5, marginBottom: 10 }}>Boutique Shopify non connectée.</div>
          <button className="btn sm" onClick={() => go("business")}>
            Connecter Shopify
          </button>
        </div>
      ) : (
        <>
          <div style={big}>{k?.value != null ? <AnimatedNumber value={k.value} format={(v) => money(v, r?.currency ?? "EUR")} /> : rep.loading ? <div className="skeleton" style={{ height: 30, width: "70%" }} /> : "—"}</div>
          <div className="row" style={{ marginTop: 8, fontSize: "0.76rem", color: "var(--text-3)" }}>
            <Delta value={delta(k?.value, k?.prev)} />
            <span>vs mois précédent</span>
            {r?.source === "demo" && <span className="badge demo">Démo</span>}
          </div>
          {rep.error && <div className="faint" style={{ fontSize: "0.75rem", marginTop: 6 }}>{rep.error}</div>}
        </>
      )}
    </Tile>
  );
}

function FinanceWidget({ kind }: { kind: "expenses" | "balance" | "savings" }) {
  const go = useApp((s) => s.setPage);
  const { data: f, loading } = useFinanceSummary();
  const cur = f?.currency ?? "EUR";
  const meta = {
    expenses: { title: "Dépenses du mois", icon: <Receipt size={15} />, v: f?.monthExpenseCents, prev: f?.prevMonthExpenseCents, invert: true, series: f?.series.map((s) => s.expenseCents) },
    balance: { title: "Solde bancaire", icon: <Landmark size={15} />, v: f?.balanceCents, prev: f?.series.at(-2)?.balanceCents, invert: false, series: f?.series.map((s) => s.balanceCents) },
    savings: { title: "Épargne", icon: <PiggyBank size={15} />, v: f?.savingsCents, prev: f?.series.at(-2)?.savingsCents, invert: false, series: f?.series.map((s) => s.savingsCents) },
  }[kind];
  return (
    <Tile title={meta.title} icon={meta.icon} onOpen={() => go("finances")}>
      {f && !f.hasData ? (
        <div>
          <div className="faint" style={{ fontSize: "0.85rem", lineHeight: 1.5, marginBottom: 10 }}>Aucune donnée saisie pour l'instant.</div>
          <button className="btn sm" onClick={() => go("finances")}>
            Configurer
          </button>
        </div>
      ) : (
        <>
          <div style={big}>{meta.v != null ? <AnimatedNumber value={meta.v / 100} format={(v) => money(v, cur)} /> : loading ? <div className="skeleton" style={{ height: 30, width: "70%" }} /> : "—"}</div>
          <div className="row" style={{ marginTop: 8, fontSize: "0.76rem", color: "var(--text-3)" }}>
            <Delta value={delta(meta.v, meta.prev)} invert={meta.invert} />
            <span>{kind === "expenses" ? "vs mois précédent" : "sur 1 mois"}</span>
          </div>
          {meta.series && meta.series.some((x) => x !== 0) && (
            <div style={{ marginTop: 12 }}>
              <Sparkline values={meta.series.map((x) => x / 100)} height={34} />
            </div>
          )}
        </>
      )}
    </Tile>
  );
}

function AgendaWidget() {
  const go = useApp((s) => s.setPage);
  const { data, loading } = useUpcoming(6);
  return (
    <Tile title="Prochains événements" icon={<CalendarDays size={15} />} onOpen={() => go("agenda")}>
      {loading && !data ? (
        <div className="grid" style={{ gap: 10 }}>
          {[0, 1, 2].map((i) => (
            <div key={i} className="skeleton" style={{ height: 38 }} />
          ))}
        </div>
      ) : !data?.length ? (
        <div className="faint" style={{ fontSize: "0.85rem", padding: "0.6rem 0" }}>
          Rien de prévu. <a className="link" onClick={() => go("agenda")}>Ajouter un événement</a>
        </div>
      ) : (
        <div className="list">
          {data.map((e) => {
            const s = parseLocal(e.start);
            const today = new Date();
            const isToday = s.toDateString() === today.toDateString();
            const tomorrow = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1).toDateString() === s.toDateString();
            const day = isToday ? "Aujourd'hui" : tomorrow ? "Demain" : capitalize(s.toLocaleDateString("fr-FR", { weekday: "short", day: "numeric", month: "short" }));
            return (
              <div key={e.id} className="list-item" style={{ padding: "0.55rem 0.3rem" }}>
                <i style={{ width: 4, alignSelf: "stretch", borderRadius: 4, background: eventColor(e.category) }} />
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div className="ellipsis" style={{ fontWeight: 560, fontSize: "0.9rem" }}>
                    {e.title}
                  </div>
                  <div className="faint" style={{ fontSize: "0.76rem" }}>
                    {day} · {e.allDay ? "Toute la journée" : `${e.start.slice(11)} – ${e.end.slice(11)}`}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </Tile>
  );
}

function Meter({ label, value, sub }: { label: string; value: number | null; sub?: string }) {
  const v = value == null ? null : Math.max(0, Math.min(100, value));
  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", fontSize: "0.8rem", marginBottom: 6 }}>
        <span className="muted">{label}</span>
        <span className="num" style={{ fontWeight: 600 }}>
          {v == null ? "—" : `${v.toFixed(0)} %`}
          {sub && <span className="faint" style={{ fontWeight: 450, marginLeft: 6 }}>{sub}</span>}
        </span>
      </div>
      <div className={`bar ${v != null && v > 90 ? "over" : v != null && v > 75 ? "warn" : ""}`}>
        <i style={{ width: `${v ?? 0}%` }} />
      </div>
    </div>
  );
}

const cpuUsage = (h: HistoryPoint) => ({ cpu: h.cpu });
const CPU_SERIES = [{ key: "cpu", name: "CPU", color: "var(--accent)" }];

function PcWidget() {
  const go = useApp((s) => s.setPage);
  const s = useLive((st) => st.snapshot);
  const hist = useLive((st) => st.history);
  const g = s?.gpus[0];
  const t = (c: number | null | undefined) => (c == null ? undefined : `${c.toFixed(0)} °C`);
  return (
    <Tile title="Performances du PC" icon={<Cpu size={15} />} onOpen={() => go("pc")}>
      {!s ? (
        <div className="grid" style={{ gap: 12 }}>
          {[0, 1, 2].map((i) => (
            <div key={i} className="skeleton" style={{ height: 22 }} />
          ))}
        </div>
      ) : (
        <div className="grid" style={{ gridTemplateColumns: "1fr 1fr", gap: "1.2rem", alignItems: "center" }}>
          <div className="grid" style={{ gap: 14 }}>
            <Meter label="Processeur" value={s.cpu.usage} />
            <Meter label="Mémoire" value={s.memory.usage} />
            <Meter label="Carte graphique" value={g?.usage ?? null} sub={t(g?.temperatureC)} />
          </div>
          <div>
            <div className="faint" style={{ fontSize: "0.74rem", marginBottom: 4 }}>CPU · dernières mesures</div>
            <LiveChart points={hist} values={cpuUsage} max={100} height={86} showAxis={false} series={CPU_SERIES} />
          </div>
        </div>
      )}
    </Tile>
  );
}

function MediaWidget() {
  const go = useApp((s) => s.setPage);
  const m = useLive((s) => s.media);
  return (
    <Tile title="En lecture" icon={<Music2 size={15} />} onOpen={() => go("media")}>
      {!m?.supported ? (
        <div className="faint" style={{ fontSize: "0.85rem" }}>{m?.error ?? "Chargement…"}</div>
      ) : !m.active ? (
        <div className="faint" style={{ fontSize: "0.85rem", padding: "0.4rem 0" }}>
          Aucune lecture en cours. Lancez Spotify ou une vidéo YouTube.
        </div>
      ) : (
        <div className="row" style={{ gap: "1rem" }}>
          <Artwork src={m.thumbnail} size={78} radius={14} />
          <div style={{ minWidth: 0, flex: 1 }}>
            <div className="ellipsis" style={{ fontWeight: 600, fontSize: "1rem" }}>
              {m.title || "Sans titre"}
            </div>
            <div className="ellipsis muted" style={{ fontSize: "0.84rem" }}>
              {m.artist || "—"}
            </div>
            <div className="badge" style={{ marginTop: 6 }}>
              {m.appName}
            </div>
          </div>
          <Transport size="sm" />
        </div>
      )}
    </Tile>
  );
}

const RENDER: Record<WidgetId, () => JSX.Element> = {
  revenue: RevenueWidget,
  expenses: () => <FinanceWidget kind="expenses" />,
  balance: () => <FinanceWidget kind="balance" />,
  savings: () => <FinanceWidget kind="savings" />,
  agenda: AgendaWidget,
  pc: PcWidget,
  media: MediaWidget,
};

function SortableWidget({ id, index, edit, visible, onToggle }: { id: WidgetId; index: number; edit: boolean; visible: boolean; onToggle: () => void }) {
  const { attributes, listeners, setNodeRef, transform, transition, isDragging } = useSortable({ id, disabled: !edit });
  const W = RENDER[id];
  const { wide, tall } = WIDGET_META[id];
  return (
    <motion.div
      ref={setNodeRef}
      className={`glass card ${edit ? "" : "hoverable"}`}
      style={{
        gridColumn: wide ? "span 2" : undefined,
        gridRow: tall ? "span 2" : undefined,
        transform: CSS.Transform.toString(transform),
        transition,
        zIndex: isDragging ? 10 : undefined,
        opacity: visible ? 1 : 0.4,
        outline: edit ? "1px dashed var(--line-strong)" : undefined,
        outlineOffset: 3,
      }}
      initial={{ opacity: 0, y: 18, filter: "blur(8px)" }}
      animate={{ opacity: visible ? 1 : 0.4, y: 0, filter: "blur(0px)" }}
      transition={{ duration: 0.6, delay: 0.25 + index * 0.06, ease: [0.22, 1, 0.36, 1] }}
    >
      {edit && (
        <div className="row" style={{ position: "absolute", top: 10, right: 10, zIndex: 3, gap: 4 }}>
          <Tip label={visible ? "Masquer" : "Afficher"}>
            <button className="btn sm icon-btn" onClick={onToggle} aria-label={visible ? "Masquer" : "Afficher"}>
              {visible ? <Eye size={14} /> : <EyeOff size={14} />}
            </button>
          </Tip>
          <button className="btn sm icon-btn" style={{ cursor: "grab" }} {...attributes} {...listeners} aria-label="Déplacer">
            <GripVertical size={14} />
          </button>
        </div>
      )}
      <div style={{ pointerEvents: edit ? "none" : undefined }}>
        <W />
      </div>
    </motion.div>
  );
}

/** Message d'un ami ou demande à confirmer : visible dès l'ouverture de Pulse. */
function News() {
  const line = useFriends((s) => newsLine(s.status));
  const setPage = useApp((s) => s.setPage);
  if (!line) return null;
  return (
    <button className="news-bar" onClick={() => setPage("friends")}>
      <MessagesSquare size={17} /> <span>{line}</span> <ArrowRight size={16} />
    </button>
  );
}

export default function Home() {
  const widgets = useApp((s) => s.ui.widgets);
  const updateUi = useApp((s) => s.updateUi);
  const [edit, setEdit] = useState(false);
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 4 } }));
  const list = edit ? widgets : widgets.filter((w) => w.visible);

  const onDragEnd = (e: DragEndEvent) => {
    if (!e.over || e.active.id === e.over.id) return;
    const from = widgets.findIndex((w) => w.id === e.active.id);
    const to = widgets.findIndex((w) => w.id === e.over!.id);
    updateUi({ widgets: arrayMove(widgets, from, to) });
  };

  return (
    <div>
      <Hero />
      <News />
      <div className="row" style={{ justifyContent: "space-between", marginBottom: "0.9rem" }}>
        <div className="muted" style={{ fontSize: "0.82rem", fontWeight: 550, letterSpacing: "0.04em", textTransform: "uppercase" }}>
          Vue d'ensemble
        </div>
        <button className={`btn sm ${edit ? "primary" : ""}`} onClick={() => setEdit(!edit)}>
          {edit ? <Check size={14} /> : <LayoutGrid size={14} />}
          {edit ? "Terminer" : "Personnaliser"}
        </button>
      </div>
      {edit && (
        <div className="faint" style={{ fontSize: "0.8rem", marginBottom: "0.8rem" }}>
          Glissez les cartes pour les réorganiser, utilisez l'œil pour les masquer.
        </div>
      )}
      <DndContext sensors={sensors} collisionDetection={closestCenter} onDragEnd={onDragEnd}>
        <SortableContext items={list.map((w) => w.id)} strategy={rectSortingStrategy}>
          <div className="grid cols-4" style={{ gridAutoFlow: "dense" }}>
            {list.map((w, i) => (
              <SortableWidget
                key={w.id}
                id={w.id}
                index={i}
                edit={edit}
                visible={w.visible}
                onToggle={() => updateUi({ widgets: widgets.map((x) => (x.id === w.id ? { ...x, visible: !x.visible } : x)) })}
              />
            ))}
          </div>
        </SortableContext>
      </DndContext>
      {!edit && list.length === 0 && (
        <div className="faint" style={{ textAlign: "center", padding: "2rem" }}>
          Tous les widgets sont masqués. Cliquez sur « Personnaliser » pour en réafficher.
        </div>
      )}
    </div>
  );
}

