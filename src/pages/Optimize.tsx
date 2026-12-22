import { AppWindow, CircleAlert, CircleCheck, Cpu, FolderOpen, Gauge, HardDrive, Info, RotateCcw, Rocket, Sparkles, TriangleAlert, Wifi } from "lucide-react";
import { useState } from "react";
import { create } from "zustand";
import { CardTitle, Confirm, Glass, Skeleton, Switch } from "../components/ui";
import { bytes } from "../lib/format";
import { errorMessage, invoke } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { Finding, OptimizeStorage, OptimizeWindows } from "../lib/types";

type Area = "storage" | "windows" | "network" | "parts";
const AREAS: Area[] = ["storage", "windows", "network", "parts"];

interface Scan {
  storage: OptimizeStorage | null;
  windows: OptimizeWindows | null;
  network: Finding[] | null;
  parts: Finding[] | null;
  chosen: string[];
  running: Record<Area, boolean>;
  failed: Partial<Record<Area, string>>;
  at: number | null;
  run: (areas?: Area[]) => Promise<void>;
  choose: (id: string) => void;
}

const IDLE = { storage: false, windows: false, network: false, parts: false };

/** Conservé quand on change de page ; relu seulement à la demande. */
const useScan = create<Scan>((set, get) => ({
  storage: null,
  windows: null,
  network: null,
  parts: null,
  chosen: [],
  running: IDLE,
  failed: {},
  at: null,
  run: async (areas = AREAS) => {
    const todo = areas.filter((a) => !get().running[a]);
    set((s) => ({ running: { ...s.running, ...Object.fromEntries(todo.map((a) => [a, true])) }, failed: { ...s.failed, ...Object.fromEntries(todo.map((a) => [a, undefined])) } }));
    await Promise.all(
      todo.map(async (a) => {
        try {
          const r = await invoke<never>(`optimize_${a}`);
          set({ [a]: r } as Partial<Scan>);
          if (a === "storage") set({ chosen: (r as OptimizeStorage).items.filter((i) => i.selected).map((i) => i.id) });
        } catch (e) {
          set((s) => ({ failed: { ...s.failed, [a]: errorMessage(e) } }));
        } finally {
          set((s) => ({ running: { ...s.running, [a]: false } }));
        }
      }),
    );
    set({ at: Date.now() });
  },
  choose: (id) => set((s) => ({ chosen: s.chosen.includes(id) ? s.chosen.filter((x) => x !== id) : [...s.chosen, id] })),
}));

const ICONS = { ok: CircleCheck, info: Info, advice: TriangleAlert, alert: CircleAlert };
const COLORS = { ok: "var(--pos)", info: "var(--text-2)", advice: "var(--warn)", alert: "var(--neg)" };
const RANK = { alert: 0, advice: 1, info: 2, ok: 3 };

const openPage = (url: string) => invoke("optimize_open", { url }).catch(useApp.getState().fail);

type Ask = { text: React.ReactNode; run: () => void; danger: boolean };

/** Les guillemets et le deux-points ne passent pas seuls à la ligne. */
const tidy = (t: string) => t.replace(/« /g, "«\u00a0").replace(/ ([»:;?!])/g, "\u00a0$1");

function Line({ f, busy, onFix }: { f: Finding; busy: boolean; onFix: (f: Finding) => void }) {
  const Icon = ICONS[f.state];
  return (
    <div className="opti-line">
      <Icon size={17} style={{ color: COLORS[f.state], opacity: f.state === "info" ? 0.55 : 1 }} />
      <div className="opti-text">
        <div className="opti-title">
          <span>{tidy(f.title)}</span>
          {f.value && <span className="badge num">{f.value}</span>}
        </div>
        {f.detail && <div className="faint">{tidy(f.detail)}</div>}
      </div>
      {f.fix && (
        <button className={`btn sm ${f.state === "info" ? "" : "primary"}`} disabled={busy} onClick={() => onFix(f)}>
          {busy ? "Un instant…" : f.fix.label}
        </button>
      )}
      {f.link && (
        <button className="btn sm" onClick={() => openPage(f.link![1])}>
          {f.link[0]}
        </button>
      )}
    </div>
  );
}

function Lines({ list, ...rest }: { list: Finding[]; busy: string | null; onFix: (f: Finding) => void }) {
  const { busy, onFix } = rest;
  return (
    <>
      {[...list].sort((a, b) => RANK[a.state] - RANK[b.state]).map((f) => (
        <Line key={f.id} f={f} busy={busy === f.id} onFix={onFix} />
      ))}
    </>
  );
}

/** Contenu d'une carte : attente, erreur ou résultat. */
function Body({ area, children }: { area: Area; children: React.ReactNode }) {
  const loading = useScan((s) => s.running[area] && !s[area]);
  const failed = useScan((s) => s.failed[area]);
  if (loading) return <div style={{ display: "grid", gap: 10 }}>{[0, 1, 2].map((i) => <Skeleton key={i} h={44} r={12} />)}</div>;
  if (failed) return <div className="faint" style={{ fontSize: "0.86rem" }}>Analyse impossible : {failed}</div>;
  return <>{children}</>;
}

export default function Optimize() {
  const { toast, fail } = useApp();
  const s = useScan();
  const [busy, setBusy] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const scanning = AREAS.some((a) => s.running[a]);
  const started = scanning || s.at != null;

  const act = async (id: string, area: Area, job: () => Promise<unknown>, done?: string) => {
    setBusy(id);
    try {
      const r = await job();
      toast(done ?? String(r), "ok");
      await s.run([area]);
    } catch (e) {
      fail(e);
    } finally {
      setBusy(null);
    }
  };

  const fix = (area: Area) => (f: Finding) => {
    const run = () => act(f.id, area, () => invoke<string>("optimize_fix", { id: f.fix!.id })).then(() => (area === "network" ? s.run(["windows"]) : undefined));
    if (f.fix!.confirm) setAsk({ text: f.fix!.confirm, run, danger: false });
    else run();
  };

  const items = s.storage?.items ?? [];
  const chosen = items.filter((i) => s.chosen.includes(i.id));
  const total = chosen.reduce((n, i) => n + i.bytes, 0);
  const clean = () => {
    const run = () =>
      act("clean", "storage", async () => {
        const r = await invoke<{ freed: number; kept: number; skipped: string[] }>("optimize_clean", { ids: chosen.map((i) => i.id) });
        const left = r.skipped.length ? ` Laissé de côté, car ouvert : ${r.skipped.join(", ")}.` : r.kept ? " Les fichiers encore utilisés ont été laissés." : "";
        return `${bytes(r.freed)} libérés.${left}`;
      });
    setAsk({
      text: <>Supprimer définitivement {bytes(total)} : {chosen.map((i) => i.label.replace(/^./, (c) => c.toLowerCase())).join(", ")} ?</>,
      run,
      danger: chosen.some((i) => i.id === "bin"),
    });
  };

  const startup = s.windows?.startup ?? [];
  const toggle = (id: string, on: boolean) => act(id, "windows", () => invoke("optimize_startup", { id, on }), on ? "Se lancera avec Windows" : "Ne se lancera plus avec Windows");

  const found = [...(s.windows?.findings ?? []), ...(s.network ?? []), ...(s.parts ?? [])].filter((f) => f.state === "advice" || f.state === "alert").length;
  const reclaim = items.filter((i) => i.selected).reduce((n, i) => n + i.bytes, 0);

  return (
    <div>
      <div className="page-head">
        <div>
          <h1>Optimisation</h1>
          <div className="sub">
            {scanning ? "Analyse en cours…" : s.at ? (
              <>{found === 0 ? "Aucun point à améliorer" : found === 1 ? "1 point à améliorer" : `${found} points à améliorer`}{reclaim > 0 && ` · ${bytes(reclaim)} à libérer`}</>
            ) : "Windows, connexion, composants et espace disque"}
          </div>
        </div>
        <button className="btn primary" onClick={() => s.run()} disabled={scanning || busy != null}>
          <Sparkles size={15} /> {scanning ? "Analyse…" : s.at ? "Relancer l'analyse" : "Analyser mon PC"}
        </button>
      </div>

      {!started ? (
        <Glass>
          <div className="opti-start">
            <Gauge size={34} />
            <h2>Voir ce qui ralentit ce PC</h2>
            <p>
              L'analyse prend une vingtaine de secondes et ne modifie rien. Chaque point est expliqué, et rien ne change sans votre clic.
            </p>
            <p className="faint">
              Pour mesurer la connexion, Pulse contacte les serveurs publics de Cloudflare, Google et Quad9. Aucune de vos données n'est envoyée.
            </p>
          </div>
        </Glass>
      ) : (
        <div className="grid cols-2 opti-grid">
          <Glass>
            <CardTitle
              icon={<HardDrive size={15} />}
              right={items.length > 0 && <button className="btn sm primary" disabled={!chosen.length || busy != null || s.running.storage} onClick={clean}>{busy === "clean" ? "Nettoyage…" : `Nettoyer ${bytes(total)}`}</button>}
            >
              Stockage
            </CardTitle>
            <Body area="storage">
              {s.storage?.disks.map((d) => {
                const free = d.available / d.total;
                return (
                  <div key={d.mount} className="opti-disk">
                    <span>{d.mount.replace(/\\$/, "")}</span>
                    <div className="bar" style={{ flex: 1 }}><i style={{ width: `${(1 - free) * 100}%`, background: free < 0.1 ? "var(--neg)" : undefined }} /></div>
                    <span className="num faint">{bytes(d.available)} libres</span>
                  </div>
                );
              })}
              {items.length === 0 && <div className="faint opti-none">Rien d'important à nettoyer.</div>}
              {items.map((i) => (
                <label key={i.id} className={`opti-line pick ${i.busy ? "off" : ""}`}>
                  <input type="checkbox" checked={s.chosen.includes(i.id)} disabled={!!i.busy} onChange={() => s.choose(i.id)} />
                  <div className="opti-text">
                    <div className="opti-title"><span>{i.label}</span></div>
                    <div className="faint">{i.busy ? `Fermez d'abord ${i.busy}, puis relancez l'analyse.` : i.detail}</div>
                  </div>
                  <span className="num opti-size">{bytes(i.bytes)}</span>
                </label>
              ))}
              {!!s.storage?.big.length && (
                <>
                  <div className="opti-sub">Vos plus gros fichiers <span className="faint">Pulse ne les supprime jamais lui-même</span></div>
                  {s.storage.big.map((b) => (
                    <div key={b.path} className="opti-line small">
                      <div className="opti-text">
                        <div className="ellipsis">{b.name}</div>
                        <div className="faint">{b.folder}</div>
                      </div>
                      <span className="num opti-size">{bytes(b.bytes)}</span>
                      <button className="btn ghost sm icon-btn" aria-label={`Montrer ${b.name} dans son dossier`} onClick={() => invoke("optimize_reveal", { path: b.path }).catch(fail)}><FolderOpen size={14} /></button>
                    </div>
                  ))}
                </>
              )}
              <div className="opti-foot">
                <span className="faint">Restes de mises à jour de Windows</span>
                <button className="btn ghost sm" onClick={() => openPage("ms-settings:storagesense")}>Ouvrir l'assistant de stockage</button>
              </div>
            </Body>
          </Glass>

          <div className="opti-col">
            <Glass delay={0.04}>
              <CardTitle icon={<Wifi size={15} />}>Connexion</CardTitle>
              <Body area="network"><Lines list={s.network ?? []} busy={busy} onFix={fix("network")} /></Body>
            </Glass>
            <Glass delay={0.06}>
              <CardTitle icon={<Cpu size={15} />}>Composants</CardTitle>
              <Body area="parts"><Lines list={s.parts ?? []} busy={busy} onFix={fix("parts")} /></Body>
            </Glass>
          </div>

          <Glass delay={0.08}>
            <CardTitle icon={<AppWindow size={15} />}>Windows</CardTitle>
            <Body area="windows">
              <Lines list={s.windows?.findings ?? []} busy={busy} onFix={fix("windows")} />
              {!!s.windows?.undo.length && (
                <>
                  <div className="opti-sub">Modifié par Pulse</div>
                  {s.windows.undo.map((u) => (
                    <div key={u.id} className="opti-line small">
                      <div className="opti-text">{u.label}</div>
                      <button className="btn sm ghost" disabled={busy != null} onClick={() => act(`undo:${u.id}`, "windows", () => invoke("optimize_undo", { id: u.id }), "Remis comme avant").then(() => (u.id === "dns" ? s.run(["network"]) : undefined))}>
                        <RotateCcw size={13} /> Remettre comme avant
                      </button>
                    </div>
                  ))}
                </>
              )}
            </Body>
          </Glass>

          <Glass delay={0.1}>
            <CardTitle icon={<Rocket size={15} />} right={<button className="btn ghost sm" onClick={() => openPage("ms-settings:startupapps")}>Voir dans Windows</button>}>
              Applications au démarrage
            </CardTitle>
            <Body area="windows">
              <div className="faint opti-none">Moins il y en a, plus Windows démarre vite. Éteindre une ligne ne désinstalle rien : l'application s'ouvrira quand vous la lancerez.</div>
              {startup.map((a) => (
                <div key={a.id} className="opti-line small">
                  <div className="opti-text">
                    <div className="ellipsis">{a.title}</div>
                    {!a.editable && <div className="faint">Installée pour tout le PC : se règle dans Windows</div>}
                  </div>
                  {a.editable ? <Switch on={a.on} onChange={(on) => busy == null && toggle(a.id, on)} label={a.title} /> : <span className="faint">{a.on ? "Activée" : "Désactivée"}</span>}
                </div>
              ))}
              {startup.length === 0 && <div className="faint opti-none">Aucune application trouvée.</div>}
            </Body>
          </Glass>
        </div>
      )}
      <Confirm open={ask != null} text={ask?.text} danger={ask?.danger ?? false} onCancel={() => setAsk(null)} onConfirm={() => { ask?.run(); setAsk(null); }} />
    </div>
  );
}
