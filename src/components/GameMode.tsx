import { EyeOff, Gamepad2, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { invoke, listen } from "../lib/ipc";
import { bytes, capitalize, duration, hm } from "../lib/format";
import { useApp } from "../lib/store";
import type { GameSession, GamesReport } from "../lib/types";
import { CardTitle, Confirm, Empty, Glass, Skeleton, Tip } from "./ui";

const REFRESH_MS = 3000;

function when(ms: number) {
  const d = new Date(ms);
  const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(ms).setHours(0, 0, 0, 0)) / 86_400_000);
  const day = days === 0 ? "aujourd'hui" : days === 1 ? "hier" : d.toLocaleDateString("fr-FR", { weekday: "short", day: "numeric", month: "short" });
  return `${capitalize(day)} à ${hm(d)}`;
}

function Figure({ label, value, hot }: { label: string; value: string; hot?: boolean }) {
  return (
    <div>
      <div className="faint" style={{ fontSize: "0.72rem", fontWeight: 550 }}>{label}</div>
      <div className="num" style={{ fontSize: "1.02rem", fontWeight: 600, marginTop: 2, color: hot ? "var(--warn)" : undefined }}>{value}</div>
    </div>
  );
}

const percent = (v: number | null) => (v == null ? "—" : `${v.toFixed(0)} %`);
const degrees = (v: number | null) => (v == null ? "—" : `${v.toFixed(0)} °C`);

/** Session de jeu en cours, bilan de la dernière et historique. */
export function GameMode({ delay = 0 }: { delay?: number }) {
  const { toast, fail } = useApp();
  const enabled = useApp((s) => s.ui.gameMode);
  const updateUi = useApp((s) => s.updateUi);
  const [data, setData] = useState<GamesReport | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [ask, setAsk] = useState<{ kind: "delete" | "ignore"; session: GameSession } | null>(null);

  const load = useCallback(() => {
    invoke<GamesReport | null>("games_state").then((r) => r && setData(r)).catch(() => {});
  }, []);
  useEffect(() => {
    load();
    const id = window.setInterval(load, REFRESH_MS);
    let unlisten: (() => void) | undefined;
    let disposed = false;
    listen("game://ended", () => {
      setSelected(null);
      load();
    }).then((u) => (disposed ? u() : (unlisten = u)));
    return () => {
      disposed = true;
      window.clearInterval(id);
      unlisten?.();
    };
  }, [load, enabled]);

  const confirm = async () => {
    if (!ask) return;
    const { kind, session } = ask;
    setAsk(null);
    try {
      if (kind === "delete") await invoke("game_delete", { id: session.id });
      else await invoke("game_ignore", { path: session.path });
      toast(kind === "delete" ? "Session supprimée" : `${session.name} ne sera plus considéré comme un jeu`, "ok");
      setSelected(null);
      load();
    } catch (e) {
      fail(e);
    }
  };
  const resetIgnored = () => {
    invoke("game_ignored_reset").then(load).catch(fail);
  };

  const active = data?.active ?? null;
  const all = [...(active ? [active] : []), ...(data?.sessions ?? [])];
  const shown = all.find((s) => s.id === selected) ?? all[0];
  const live = !!active && shown?.id === active.id;

  return (
    <Glass delay={delay}>
      <CardTitle
        icon={<Gamepad2 size={15} />}
        right={data && data.weekSecs >= 60 && <span className="faint num" style={{ fontSize: "0.76rem", fontWeight: 500 }}>{duration(data.weekSecs)} sur 7 jours</span>}
      >
        Mode jeu
      </CardTitle>

      {!data ? (
        <Skeleton h={200} r={14} />
      ) : !shown ? (
        <Empty
          icon={<Gamepad2 size={20} />}
          title={enabled ? "Aucune partie enregistrée" : "Mode jeu désactivé"}
          action={!enabled && <button className="btn sm" onClick={() => updateUi({ gameMode: true })}>Activer</button>}
        >
          {enabled ? "Lancez un jeu en plein écran : Pulse mesure la partie et vous donne le bilan quand vous le quittez." : "Pulse n'enregistre pas vos parties."}
        </Empty>
      ) : (
        <>
          <div className="row" style={{ alignItems: "flex-start", marginBottom: 14 }}>
            <div style={{ flex: 1, minWidth: 0 }}>
              <div className="ellipsis" style={{ fontSize: "1.25rem", fontWeight: 630, letterSpacing: "-0.02em" }}>{shown.name}</div>
              <div className="row faint" style={{ gap: 8, fontSize: "0.8rem", marginTop: 3 }}>
                {live ? (
                  <>
                    <i className="dot live" /> Partie en cours, commencée à {hm(new Date(shown.startedAt))}
                  </>
                ) : (
                  when(shown.startedAt)
                )}
              </div>
            </div>
            <Tip label="Ce n'est pas un jeu">
              <button className="btn ghost sm icon-btn" onClick={() => setAsk({ kind: "ignore", session: shown })} aria-label="Ce n'est pas un jeu">
                <EyeOff size={14} />
              </button>
            </Tip>
            {!live && (
              <Tip label="Supprimer la session">
                <button className="btn ghost sm icon-btn" onClick={() => setAsk({ kind: "delete", session: shown })} aria-label="Supprimer la session">
                  <Trash2 size={14} />
                </button>
              </Tip>
            )}
          </div>
          <div className="grid" style={{ gridTemplateColumns: "repeat(4, 1fr)", gap: "12px 10px" }}>
            <Figure label="Durée" value={duration(shown.durationSecs)} />
            <Figure label="Graphique moyen" value={percent(shown.gpuAvg)} />
            <Figure label="Graphique max" value={degrees(shown.gpuTempMax)} hot={(shown.gpuTempMax ?? 0) >= 80} />
            <Figure label="Mémoire vidéo max" value={bytes(shown.vramMax)} />
            <span />
            <Figure label="Processeur moyen" value={percent(shown.cpuAvg)} />
            <Figure label="Processeur max" value={degrees(shown.cpuTempMax)} hot={(shown.cpuTempMax ?? 0) >= 85} />
            <Figure label="Mémoire vive max" value={bytes(shown.ramMax)} />
          </div>
          {all.length > 1 && (
            <div className="game-list">
              {all.map((s) => (
                <button key={s.id} className={s.id === shown.id ? "on" : ""} onClick={() => setSelected(s.id)}>
                  <span className="ellipsis" style={{ flex: 1, fontWeight: 540 }}>{s.name}</span>
                  <span className="faint">{active?.id === s.id ? "En cours" : when(s.startedAt)}</span>
                  <span className="num" style={{ minWidth: 76, textAlign: "right" }}>{duration(s.durationSecs)}</span>
                </button>
              ))}
            </div>
          )}
        </>
      )}

      {data && data.ignored > 0 && (
        <div className="row faint" style={{ fontSize: "0.76rem", marginTop: 12, justifyContent: "space-between" }}>
          <span>{data.ignored === 1 ? "1 application écartée" : `${data.ignored} applications écartées`} de la détection</span>
          <button className="btn ghost sm" onClick={resetIgnored}>Réinitialiser</button>
        </div>
      )}
      <Confirm
        open={ask != null}
        text={
          ask?.kind === "ignore"
            ? `Ne plus considérer ${ask.session.name} comme un jeu ? Toutes ses sessions seront effacées.`
            : `Supprimer cette session de ${ask?.session.name ?? ""} ?`
        }
        onCancel={() => setAsk(null)}
        onConfirm={confirm}
      />
    </Glass>
  );
}
