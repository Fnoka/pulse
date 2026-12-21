import { Layers, X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { invoke } from "../lib/ipc";
import { bytes, pct } from "../lib/format";
import { useApp, useLive } from "../lib/store";
import type { AppsReport, AppUsage } from "../lib/types";
import { CardTitle, Confirm, Glass, Seg, Skeleton } from "./ui";

type Sort = keyof AppsReport;
const REFRESH_MS = 3000;

/** Les cinq applications les plus gourmandes, avec fermeture (d'abord normale, puis forcée si besoin). */
export function TopApps({ delay = 0 }: { delay?: number }) {
  const { toast, fail } = useApp();
  const memTotal = useLive((s) => s.snapshot?.memory.total ?? 0);
  const [sort, setSort] = useState<Sort>("cpu");
  const [report, setReport] = useState<AppsReport | null>(null);
  const [failed, setFailed] = useState(false);
  const [ask, setAsk] = useState<{ app: AppUsage; force: boolean } | null>(null);
  const [closing, setClosing] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const r = await invoke<AppsReport | null>("apps_top");
      if (r) setReport(r);
      setFailed(false);
    } catch {
      setFailed(true);
    }
  }, []);

  useEffect(() => {
    let stop = false;
    let id = 0;
    // Mesure suivante seulement une fois la précédente terminée.
    const loop = async () => {
      await load();
      if (!stop) id = window.setTimeout(loop, REFRESH_MS);
    };
    loop();
    return () => {
      stop = true;
      window.clearTimeout(id);
    };
  }, [load]);

  const close = async () => {
    if (!ask) return;
    const { app, force } = ask;
    setAsk(null);
    setClosing(app.id);
    try {
      const stillOpen = await invoke<boolean>("app_close", { id: app.id, force });
      if (!stillOpen) toast(`${app.name} est fermé`, "ok");
      else if (force) toast(`${app.name} n'a pas pu être arrêté complètement`, "err");
      else setAsk({ app, force: true });
      load();
    } catch (e) {
      fail(e);
    } finally {
      setClosing(null);
    }
  };

  const list = report?.[sort] ?? [];
  const share = (a: AppUsage) => (sort === "cpu" ? a.cpu : sort === "gpu" ? (a.gpu ?? 0) : memTotal ? (a.memory / memTotal) * 100 : 0);
  // Les barres se comparent entre elles : la première occupe toute la largeur.
  const max = Math.max(...list.map(share), 0.01);

  return (
    <Glass delay={delay}>
      <CardTitle
        icon={<Layers size={15} />}
        right={
          <Seg
            value={sort}
            onChange={setSort}
            options={[
              { value: "cpu", label: "Processeur" },
              { value: "memory", label: "Mémoire" },
              { value: "gpu", label: "Graphique" },
            ]}
          />
        }
      >
        Applications gourmandes
      </CardTitle>
      <div style={{ display: "flex", flexDirection: "column", gap: 4, minHeight: 236 }}>
        {!report && !failed && [0, 1, 2, 3, 4].map((i) => <Skeleton key={i} h={42} r={12} />)}
        {failed && !report && <div className="faint" style={{ fontSize: "0.86rem" }}>Impossible de lire les applications ouvertes.</div>}
        {report && list.length === 0 && (
          <div className="faint" style={{ fontSize: "0.86rem" }}>{sort === "gpu" ? "Aucune application n'utilise la carte graphique en ce moment." : "Rien à signaler."}</div>
        )}
        {list.map((a) => (
          <div key={a.id} className="app-row">
            <div style={{ flex: 1, minWidth: 0 }}>
              <div className="row" style={{ justifyContent: "space-between", fontSize: "0.86rem", marginBottom: 6 }}>
                <span className="ellipsis">
                  <span style={{ fontWeight: 560 }}>{a.name}</span>
                  {a.processes > 1 && <span className="faint" style={{ fontSize: "0.74rem", marginLeft: 8 }}>{a.processes} processus</span>}
                </span>
                <span className="num" style={{ fontWeight: 600, whiteSpace: "nowrap" }}>{sort === "memory" ? bytes(a.memory) : pct(share(a), share(a) < 10 ? 1 : 0)}</span>
              </div>
              <div className="bar" style={{ height: 4 }}>
                <i style={{ width: `${(share(a) / max) * 100}%` }} />
              </div>
            </div>
            <button
              className="btn ghost sm icon-btn"
              style={{ visibility: a.closable ? "visible" : "hidden" }}
              disabled={closing != null}
              onClick={() => setAsk({ app: a, force: false })}
              aria-label={`Fermer ${a.name}`}
            >
              <X size={14} className={closing === a.id ? "spin" : ""} />
            </button>
          </div>
        ))}
      </div>
      <Confirm
        open={ask != null}
        text={
          ask?.force
            ? `${ask.app.name} tourne encore. Il attend peut-être une réponse de votre part, ou reste actif près de l'horloge. Forcer l'arrêt ? Le travail non enregistré sera perdu.`
            : `Fermer ${ask?.app.name ?? ""} ? C'est comme cliquer sur la croix de toutes ses fenêtres : l'application peut encore proposer d'enregistrer votre travail.`
        }
        danger={!!ask?.force}
        onCancel={() => setAsk(null)}
        onConfirm={close}
      />
    </Glass>
  );
}
