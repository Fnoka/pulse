import { AnimatePresence, motion } from "framer-motion";
import { Bell, CalendarClock, ChevronLeft, ChevronRight, ExternalLink, Plus, RefreshCcw, Trash2 } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { GoogleCalendarConnect } from "../components/GoogleCalendar";
import { CardTitle, Confirm, Glass, Modal, Seg, Switch } from "../components/ui";
import { notify, useAsync, useNow, useUpcoming } from "../hooks/data";
import { EVENT_CATEGORIES, GOOGLE_CATEGORY, eventColor } from "../lib/catalog";
import { capitalize, hm, localIso, parseLocal, ymd } from "../lib/format";
import { invoke, openExternal } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { CalEvent, EventInput } from "../lib/types";

type View = "month" | "week" | "day";
const DAYS = ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"];
const HOUR_H = 52;

const startOfWeek = (d: Date) => {
  const x = new Date(d.getFullYear(), d.getMonth(), d.getDate());
  x.setDate(x.getDate() - ((x.getDay() + 6) % 7));
  return x;
};
const addDays = (d: Date, n: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
const sameDay = (a: Date, b: Date) => a.toDateString() === b.toDateString();

function rangeFor(view: View, cursor: Date): [Date, Date] {
  if (view === "day") return [new Date(cursor.getFullYear(), cursor.getMonth(), cursor.getDate()), addDays(cursor, 1)];
  if (view === "week") {
    const s = startOfWeek(cursor);
    return [s, addDays(s, 7)];
  }
  const first = new Date(cursor.getFullYear(), cursor.getMonth(), 1);
  const s = startOfWeek(first);
  return [s, addDays(s, 42)];
}

const REMINDERS: { value: string; label: string }[] = [
  { value: "", label: "Aucun rappel" },
  { value: "0", label: "À l'heure de l'événement" },
  { value: "5", label: "5 minutes avant" },
  { value: "10", label: "10 minutes avant" },
  { value: "15", label: "15 minutes avant" },
  { value: "30", label: "30 minutes avant" },
  { value: "60", label: "1 heure avant" },
  { value: "1440", label: "1 jour avant" },
];

/* ---------- Modale événement ---------- */
function EventModal({ state, onClose }: { state: { open: boolean; event: CalEvent | null; start?: Date }; onClose: () => void }) {
  const { fail, toast } = useApp();
  const [f, setF] = useState<EventInput>({ title: "", description: "", category: "perso", start: "", end: "", allDay: false, reminderMinutes: 15 });
  const [confirm, setConfirm] = useState(false);
  useEffect(() => {
    if (!state.open) return;
    if (state.event) {
      const { title, description, category, start, end, allDay, reminderMinutes } = state.event;
      setF({ title, description, category, start, end, allDay, reminderMinutes });
    } else {
      const s = state.start ?? new Date();
      const base = new Date(s);
      if (!state.start) base.setMinutes(0, 0, 0), base.setHours(base.getHours() + 1);
      const e = new Date(base.getTime() + 60 * 60000);
      setF({ title: "", description: "", category: "perso", start: localIso(base), end: localIso(e), allDay: false, reminderMinutes: 15 });
    }
  }, [state]);

  const date = f.start.slice(0, 10);
  const setDate = (d: string) => setF({ ...f, start: `${d}T${f.start.slice(11)}`, end: `${d}T${f.end.slice(11)}` });
  const setTime = (which: "start" | "end", t: string) => {
    const next = { ...f, [which]: `${(which === "start" ? f.start : f.end).slice(0, 10)}T${t}` };
    if (which === "start" && next.end <= next.start) {
      const s = parseLocal(next.start);
      next.end = localIso(new Date(s.getTime() + 60 * 60000));
    }
    setF(next);
  };
  const valid = f.title.trim() && f.end >= f.start;

  const save = async () => {
    const input: EventInput = f.allDay ? { ...f, start: `${date}T00:00`, end: `${f.end.slice(0, 10)}T23:59` } : f;
    try {
      if (state.event) await invoke("agenda_update", { id: state.event.id, input });
      else await invoke("agenda_create", { input });
      toast(state.event ? "Événement modifié" : "Événement créé", "ok");
      notify("agenda");
      onClose();
    } catch (e) {
      fail(e);
    }
  };
  const remove = async () => {
    if (!state.event) return;
    try {
      await invoke("agenda_delete", { id: state.event.id });
      setConfirm(false);
      notify("agenda");
      onClose();
    } catch (e) {
      fail(e);
    }
  };

  if (state.event?.source === "google") {
    const e = state.event;
    const s = parseLocal(e.start);
    const en = parseLocal(e.end);
    return (
      <Modal open={state.open} onClose={onClose} title={e.title} width={480}>
        <div className="row" style={{ gap: 8, marginBottom: 12 }}>
          <i style={{ width: 9, height: 9, borderRadius: 3, background: GOOGLE_CATEGORY.color }} />
          <span className="muted" style={{ fontSize: "0.85rem" }}>Google Agenda · lecture seule</span>
        </div>
        <div style={{ fontSize: "0.95rem", fontWeight: 560 }}>
          {capitalize(s.toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long", year: "numeric" }))}
        </div>
        <div className="muted num" style={{ marginTop: 2 }}>
          {e.allDay ? (e.start.slice(0, 10) === e.end.slice(0, 10) ? "Toute la journée" : `Jusqu'au ${en.toLocaleDateString("fr-FR", { day: "numeric", month: "long" })}`) : `${hm(s)} – ${hm(en)}`}
        </div>
        {e.description && <p className="muted" style={{ whiteSpace: "pre-wrap", fontSize: "0.86rem", lineHeight: 1.5, marginBottom: 0 }}>{e.description}</p>}
        <div className="actions">
          <button className="btn" onClick={() => openExternal(`https://calendar.google.com/calendar/r/day/${e.start.slice(0, 10).replace(/-/g, "/")}`)}>
            <ExternalLink size={14} /> Ouvrir dans Google Agenda
          </button>
          <button className="btn primary" onClick={onClose}>
            Fermer
          </button>
        </div>
      </Modal>
    );
  }

  return (
    <>
      <Modal open={state.open} onClose={onClose} title={state.event ? "Modifier l'événement" : "Nouvel événement"}>
        <div className="form-grid">
          <label className="field full">
            <span>Titre</span>
            <input className="input" autoFocus value={f.title} onChange={(e) => setF({ ...f, title: e.target.value })} onKeyDown={(e) => e.key === "Enter" && valid && save()} placeholder="Ex. Rendez-vous client" />
          </label>
          <label className="field">
            <span>Date</span>
            <input className="input" type="date" value={date} onChange={(e) => setDate(e.target.value)} />
          </label>
          <div className="field">
            <span>Toute la journée</span>
            <div style={{ height: "2.45rem", display: "flex", alignItems: "center" }}>
              <Switch on={f.allDay} onChange={(v) => setF({ ...f, allDay: v })} />
            </div>
          </div>
          {!f.allDay && (
            <>
              <label className="field">
                <span>Début</span>
                <input className="input" type="time" value={f.start.slice(11)} onChange={(e) => setTime("start", e.target.value)} />
              </label>
              <label className="field">
                <span>Fin</span>
                <input className="input" type="time" value={f.end.slice(11)} onChange={(e) => setTime("end", e.target.value)} />
              </label>
            </>
          )}
          <div className="field full">
            <span>Catégorie</span>
            <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
              {EVENT_CATEGORIES.map((c) => (
                <button key={c.id} className="btn sm" onClick={() => setF({ ...f, category: c.id })} style={f.category === c.id ? { borderColor: c.color, background: `color-mix(in srgb, ${c.color} 18%, transparent)` } : undefined}>
                  <i style={{ width: 8, height: 8, borderRadius: "50%", background: c.color }} />
                  {c.label}
                </button>
              ))}
            </div>
          </div>
          <label className="field full">
            <span>Rappel</span>
            <select className="input" value={f.reminderMinutes == null ? "" : String(f.reminderMinutes)} onChange={(e) => setF({ ...f, reminderMinutes: e.target.value === "" ? null : Number(e.target.value) })}>
              {REMINDERS.map((r) => (
                <option key={r.value} value={r.value}>
                  {r.label}
                </option>
              ))}
            </select>
          </label>
          <label className="field full">
            <span>Description</span>
            <textarea className="input" value={f.description} onChange={(e) => setF({ ...f, description: e.target.value })} placeholder="Facultatif" />
          </label>
        </div>
        <div className="actions" style={{ justifyContent: "space-between" }}>
          <div>
            {state.event && (
              <button className="btn danger" onClick={() => setConfirm(true)}>
                <Trash2 size={14} /> Supprimer
              </button>
            )}
          </div>
          <div className="row">
            <button className="btn" onClick={onClose}>
              Annuler
            </button>
            <button className="btn primary" disabled={!valid} onClick={save}>
              {state.event ? "Enregistrer" : "Créer"}
            </button>
          </div>
        </div>
      </Modal>
      <Confirm open={confirm} text={`Supprimer « ${f.title} » ?`} onCancel={() => setConfirm(false)} onConfirm={remove} />
    </>
  );
}

/* ---------- Vue mois ---------- */
function MonthView({ cursor, events, onDay, onEvent }: { cursor: Date; events: CalEvent[]; onDay: (d: Date) => void; onEvent: (e: CalEvent) => void }) {
  const [s] = rangeFor("month", cursor);
  const today = new Date();
  const days = Array.from({ length: 42 }, (_, i) => addDays(s, i));
  return (
    <div>
      <div style={{ display: "grid", gridTemplateColumns: "repeat(7, 1fr)", marginBottom: 6 }}>
        {DAYS.map((d) => (
          <div key={d} className="faint" style={{ fontSize: "0.74rem", fontWeight: 600, padding: "0 8px", letterSpacing: "0.04em" }}>
            {d.toUpperCase()}
          </div>
        ))}
      </div>
      <div style={{ display: "grid", gridTemplateColumns: "repeat(7, 1fr)", gridAutoRows: "minmax(96px, 1fr)", gap: 4 }}>
        {days.map((d) => {
          const inMonth = d.getMonth() === cursor.getMonth();
          const isToday = sameDay(d, today);
          const key = ymd(d);
          const evs = events.filter((e) => e.start.slice(0, 10) <= key && e.end.slice(0, 10) >= key);
          return (
            <div
              key={key}
              onDoubleClick={() => onDay(d)}
              onClick={() => onDay(d)}
              style={{
                borderRadius: 12,
                padding: 6,
                border: `1px solid ${isToday ? "rgba(var(--accent-rgb),0.55)" : "var(--line)"}`,
                background: isToday ? "rgba(var(--accent-rgb),0.08)" : inMonth ? "rgba(127,127,127,0.04)" : "transparent",
                opacity: inMonth ? 1 : 0.45,
                cursor: "pointer",
                overflow: "hidden",
                transition: "background 160ms",
              }}
              className="cal-cell"
            >
              <div className="num" style={{ fontSize: "0.8rem", fontWeight: isToday ? 700 : 520, marginBottom: 4, display: "flex", justifyContent: "space-between" }}>
                <span
                  style={
                    isToday
                      ? { background: "var(--accent)", color: "#0a0b10", borderRadius: 7, padding: "1px 7px" }
                      : { padding: "1px 4px" }
                  }
                >
                  {d.getDate()}
                </span>
              </div>
              <div className="grid" style={{ gap: 3 }}>
                {evs.slice(0, 3).map((e) => (
                  <button
                    key={e.id}
                    onClick={(ev) => {
                      ev.stopPropagation();
                      onEvent(e);
                    }}
                    className="ellipsis"
                    style={{
                      textAlign: "left",
                      border: 0,
                      borderRadius: 6,
                      padding: "2px 6px",
                      fontSize: "0.72rem",
                      fontWeight: 550,
                      background: `color-mix(in srgb, ${eventColor(e.category)} 22%, transparent)`,
                      borderLeft: `3px solid ${eventColor(e.category)}`,
                      color: "var(--text)",
                    }}
                  >
                    {!e.allDay && <span className="num faint" style={{ marginRight: 4 }}>{e.start.slice(11)}</span>}
                    {e.title}
                  </button>
                ))}
                {evs.length > 3 && <span className="faint" style={{ fontSize: "0.7rem", paddingLeft: 4 }}>+{evs.length - 3} autres</span>}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

/* ---------- Vues semaine / jour ---------- */
function TimeGrid({ days, events, onSlot, onEvent }: { days: Date[]; events: CalEvent[]; onSlot: (d: Date) => void; onEvent: (e: CalEvent) => void }) {
  const now = useNow(30_000);
  const scroller = useRef<HTMLDivElement>(null);
  useEffect(() => {
    scroller.current?.scrollTo({ top: HOUR_H * 7.5 });
  }, []);
  const hours = Array.from({ length: 24 }, (_, i) => i);
  return (
    <div>
      <div style={{ display: "grid", gridTemplateColumns: `52px repeat(${days.length}, 1fr)`, marginBottom: 6 }}>
        <div />
        {days.map((d) => {
          const t = sameDay(d, now);
          const allDay = events.filter((e) => e.allDay && e.start.slice(0, 10) <= ymd(d) && e.end.slice(0, 10) >= ymd(d));
          return (
            <div key={ymd(d)} style={{ padding: "0 6px" }}>
              <div className="faint" style={{ fontSize: "0.72rem", fontWeight: 600 }}>{capitalize(d.toLocaleDateString("fr-FR", { weekday: "short" }))}</div>
              <div className="num" style={{ fontSize: "1.3rem", fontWeight: t ? 700 : 520, color: t ? "var(--accent)" : undefined }}>{d.getDate()}</div>
              {allDay.map((e) => (
                <button key={e.id} className="ellipsis" onClick={() => onEvent(e)} style={{ display: "block", width: "100%", textAlign: "left", border: 0, borderRadius: 6, padding: "2px 6px", fontSize: "0.72rem", marginTop: 2, background: `color-mix(in srgb, ${eventColor(e.category)} 25%, transparent)`, color: "var(--text)" }}>
                  {e.title}
                </button>
              ))}
            </div>
          );
        })}
      </div>
      <div ref={scroller} style={{ height: "calc(100vh - 290px)", minHeight: 380, overflowY: "auto", position: "relative", borderTop: "1px solid var(--line)" }}>
        <div style={{ display: "grid", gridTemplateColumns: `52px repeat(${days.length}, 1fr)`, position: "relative", height: HOUR_H * 24 }}>
          <div>
            {hours.map((h) => (
              <div key={h} className="faint num" style={{ height: HOUR_H, fontSize: "0.7rem", textAlign: "right", paddingRight: 8, transform: "translateY(-6px)" }}>
                {h === 0 ? "" : `${String(h).padStart(2, "0")}:00`}
              </div>
            ))}
          </div>
          {days.map((d) => {
            const key = ymd(d);
            const evs = events.filter((e) => !e.allDay && e.start.slice(0, 10) <= key && e.end.slice(0, 10) >= key);
            return (
              <div key={key} style={{ position: "relative", borderLeft: "1px solid var(--line)" }}>
                {hours.map((h) => (
                  <div
                    key={h}
                    onClick={() => onSlot(new Date(d.getFullYear(), d.getMonth(), d.getDate(), h))}
                    style={{ height: HOUR_H, borderBottom: "1px solid var(--line)", cursor: "pointer" }}
                    className="slot"
                  />
                ))}
                {evs.map((e) => {
                  const s = parseLocal(e.start);
                  const en = parseLocal(e.end);
                  const dayStart = new Date(d.getFullYear(), d.getMonth(), d.getDate());
                  const top = Math.max(0, (s.getTime() - dayStart.getTime()) / 3600000) * HOUR_H;
                  const bottom = Math.min(24, (en.getTime() - dayStart.getTime()) / 3600000) * HOUR_H;
                  const c = eventColor(e.category);
                  return (
                    <motion.button
                      key={e.id}
                      initial={{ opacity: 0, scale: 0.97 }}
                      animate={{ opacity: 1, scale: 1 }}
                      onClick={() => onEvent(e)}
                      style={{
                        position: "absolute",
                        left: 4,
                        right: 4,
                        top: top + 1,
                        height: Math.max(22, bottom - top - 2),
                        border: 0,
                        borderLeft: `3px solid ${c}`,
                        borderRadius: 8,
                        padding: "4px 7px",
                        textAlign: "left",
                        background: `color-mix(in srgb, ${c} 22%, rgba(20,21,26,0.4))`,
                        backdropFilter: "blur(8px)",
                        color: "var(--text)",
                        overflow: "hidden",
                        fontSize: "0.76rem",
                      }}
                    >
                      <div style={{ fontWeight: 600 }} className="ellipsis">{e.title}</div>
                      <div className="faint num" style={{ fontSize: "0.7rem" }}>{hm(s)} – {hm(en)}</div>
                    </motion.button>
                  );
                })}
                {sameDay(d, now) && (
                  <div style={{ position: "absolute", left: 0, right: 0, top: (now.getHours() + now.getMinutes() / 60) * HOUR_H, height: 2, background: "var(--accent)", boxShadow: "0 0 10px rgba(var(--accent-rgb),0.8)", pointerEvents: "none" }}>
                    <i style={{ position: "absolute", left: -4, top: -3, width: 8, height: 8, borderRadius: "50%", background: "var(--accent)" }} />
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

export default function Agenda() {
  const [view, setView] = useState<View>("month");
  const [cursor, setCursor] = useState(new Date());
  const [modal, setModal] = useState<{ open: boolean; event: CalEvent | null; start?: Date }>({ open: false, event: null });
  const [from, to] = rangeFor(view, cursor);
  const evs = useAsync(() => invoke<CalEvent[]>("agenda_list", { from: localIso(from), to: localIso(to) }), [from.getTime(), to.getTime()]);
  const upcoming = useUpcoming(6);
  useEffect(() => {
    const reload = () => evs.reload();
    reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [upcoming.data]);

  const move = (d: number) => {
    if (view === "month") setCursor(new Date(cursor.getFullYear(), cursor.getMonth() + d, 1));
    else setCursor(addDays(cursor, view === "week" ? 7 * d : d));
  };
  const title = useMemo(() => {
    if (view === "month") return capitalize(cursor.toLocaleDateString("fr-FR", { month: "long", year: "numeric" }));
    if (view === "day") return capitalize(cursor.toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long", year: "numeric" }));
    const s = startOfWeek(cursor);
    const e = addDays(s, 6);
    return `${s.getDate()} ${s.toLocaleDateString("fr-FR", { month: "short" })} – ${e.getDate()} ${e.toLocaleDateString("fr-FR", { month: "short", year: "numeric" })}`;
  }, [view, cursor]);

  const events = evs.data ?? [];

  return (
    <div>
      <div className="page-head">
        <div>
          <h1>Agenda</h1>
          <div className="sub">{title}</div>
        </div>
        <div className="row" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
          <div className="row glass" style={{ padding: 3, borderRadius: 13, gap: 2 }}>
            <button className="btn ghost sm icon-btn" onClick={() => move(-1)} aria-label="Précédent">
              <ChevronLeft size={16} />
            </button>
            <button className="btn ghost sm" onClick={() => setCursor(new Date())}>
              Aujourd'hui
            </button>
            <button className="btn ghost sm icon-btn" onClick={() => move(1)} aria-label="Suivant">
              <ChevronRight size={16} />
            </button>
          </div>
          <Seg value={view} onChange={setView} options={[{ value: "month", label: "Mois" }, { value: "week", label: "Semaine" }, { value: "day", label: "Jour" }]} />
          <button className="btn primary" onClick={() => setModal({ open: true, event: null })}>
            <Plus size={16} /> Événement
          </button>
        </div>
      </div>

      <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) 290px", gap: "1rem", alignItems: "start" }}>
        <Glass style={{ padding: "1rem" }}>
          <AnimatePresence mode="wait">
            <motion.div key={`${view}-${ymd(from)}`} initial={{ opacity: 0, x: 10 }} animate={{ opacity: 1, x: 0 }} exit={{ opacity: 0, x: -10 }} transition={{ duration: 0.22 }}>
              {view === "month" ? (
                <MonthView
                  cursor={cursor}
                  events={events}
                  onDay={(d) => {
                    setCursor(d);
                    setView("day");
                  }}
                  onEvent={(e) => setModal({ open: true, event: e })}
                />
              ) : (
                <TimeGrid
                  days={view === "week" ? Array.from({ length: 7 }, (_, i) => addDays(startOfWeek(cursor), i)) : [cursor]}
                  events={events}
                  onSlot={(d) => setModal({ open: true, event: null, start: d })}
                  onEvent={(e) => setModal({ open: true, event: e })}
                />
              )}
            </motion.div>
          </AnimatePresence>
        </Glass>

        <div className="grid" style={{ gap: "1rem", minWidth: 0 }}>
          <Glass delay={0.08}>
            <CardTitle icon={<CalendarClock size={15} />}>À venir</CardTitle>
            {!upcoming.data?.length ? (
              <div className="faint" style={{ fontSize: "0.85rem" }}>Aucun événement à venir.</div>
            ) : (
              <div className="list">
                {upcoming.data.map((e) => {
                  const s = parseLocal(e.start);
                  return (
                    <div key={e.id} className="list-item" style={{ cursor: "pointer", padding: "0.5rem 0.3rem" }} onClick={() => setModal({ open: true, event: e })}>
                      <div style={{ width: 40, textAlign: "center", flexShrink: 0 }}>
                        <div className="faint" style={{ fontSize: "0.66rem", fontWeight: 600 }}>{s.toLocaleDateString("fr-FR", { month: "short" }).toUpperCase()}</div>
                        <div className="num" style={{ fontSize: "1.15rem", fontWeight: 620 }}>{s.getDate()}</div>
                      </div>
                      <div style={{ minWidth: 0, flex: 1 }}>
                        <div className="ellipsis" style={{ fontSize: "0.86rem", fontWeight: 560 }}>
                          <i style={{ display: "inline-block", width: 7, height: 7, borderRadius: "50%", background: eventColor(e.category), marginRight: 6 }} />
                          {e.title}
                        </div>
                        <div className="faint row" style={{ fontSize: "0.74rem", gap: 6 }}>
                          {e.allDay ? "Toute la journée" : `${e.start.slice(11)} – ${e.end.slice(11)}`}
                          {e.reminderMinutes != null && <Bell size={11} />}
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </Glass>
          <Glass delay={0.12}>
            <CardTitle icon={<span style={{ width: 15 }} />}>Catégories</CardTitle>
            <div className="grid" style={{ gap: 8 }}>
              {[...EVENT_CATEGORIES, GOOGLE_CATEGORY].map((c) => (
                <div key={c.id} className="row" style={{ fontSize: "0.84rem", gap: 8 }}>
                  <i style={{ width: 9, height: 9, borderRadius: 3, background: c.color }} />
                  {c.label}
                </div>
              ))}
            </div>
          </Glass>
          <Glass delay={0.16}>
            <CardTitle icon={<RefreshCcw size={15} />}>Google Agenda</CardTitle>
            <GoogleCalendarConnect />
          </Glass>
        </div>
      </div>

      <EventModal state={modal} onClose={() => setModal({ open: false, event: null })} />
    </div>
  );
}
