import { motion } from "framer-motion";
import { AudioLines, Info, ListMusic, MonitorPlay, RefreshCw } from "lucide-react";
import { Artwork, Progress, Transport, VolumeControl } from "../components/MediaControls";
import { Banner, CardTitle, Empty, Glass } from "../components/ui";
import { mediaCommand, useLive } from "../lib/store";

const STATUS: Record<string, string> = {
  playing: "Lecture en cours",
  paused: "En pause",
  stopped: "Arrêté",
  changing: "Changement…",
  closed: "Fermé",
  unknown: "Inconnu",
};

export default function Media() {
  const m = useLive((s) => s.media);

  return (
    <div>
      <div className="page-head">
        <div>
          <h1>Média</h1>
          <div className="sub">Sessions multimédias Windows : Spotify, YouTube dans Brave, Chrome ou Edge, et lecteurs compatibles</div>
        </div>
        <button className="btn" onClick={() => mediaCommand({ type: "refresh" })}>
          <RefreshCw size={15} /> Redétecter
        </button>
      </div>

      {m && !m.supported ? (
        <Banner kind="warn">{m.error ?? "Contrôle multimédia indisponible."}</Banner>
      ) : (
        <div style={{ display: "grid", gridTemplateColumns: "minmax(0, 1fr) 320px", gap: "1rem", alignItems: "start" }}>
          <Glass style={{ padding: 0, overflow: "hidden", minHeight: 460 }}>
            {/* fond ambiant tiré de la pochette */}
            {m?.thumbnail && (
              <motion.div
                key={m.thumbnail.slice(-32)}
                initial={{ opacity: 0 }}
                animate={{ opacity: 0.55 }}
                transition={{ duration: 0.8 }}
                style={{ position: "absolute", inset: -60, backgroundImage: `url(${m.thumbnail})`, backgroundSize: "cover", backgroundPosition: "center", filter: "blur(70px) saturate(140%)", zIndex: -1 }}
              />
            )}
            {!m?.active ? (
              <div style={{ padding: "4rem 1rem" }}>
                <Empty icon={<AudioLines size={20} />} title="Aucune lecture détectée">
                  Lancez une musique dans Spotify ou une vidéo YouTube : elle apparaîtra ici automatiquement. Les navigateurs doivent laisser actives les « commandes multimédias » (activées par défaut dans Brave, Chrome et Edge).
                </Empty>
              </div>
            ) : (
              <div style={{ display: "flex", gap: "2.2rem", padding: "2.4rem", alignItems: "center", flexWrap: "wrap" }}>
                <motion.div initial={{ scale: 0.94, opacity: 0 }} animate={{ scale: m.status === "playing" ? 1 : 0.96, opacity: 1 }} transition={{ type: "spring", stiffness: 200, damping: 22 }}>
                  <Artwork src={m.thumbnail} size={260} radius={22} />
                </motion.div>
                <div style={{ flex: 1, minWidth: 280 }}>
                  <div className="row" style={{ gap: 8, marginBottom: 14 }}>
                    <span className="badge">
                      <MonitorPlay size={12} /> {m.appName}
                    </span>
                    <span className={`badge ${m.status === "playing" ? "ok live" : ""}`}>
                      {m.status === "playing" && <span className="dot" />}
                      {STATUS[m.status] ?? m.status}
                    </span>
                  </div>
                  <motion.div key={m.title} initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.4 }}>
                    <div style={{ fontSize: "2rem", fontWeight: 650, letterSpacing: "-0.03em", lineHeight: 1.15 }}>{m.title || "Sans titre"}</div>
                    <div className="muted" style={{ fontSize: "1.05rem", marginTop: 6 }}>{m.artist || "Artiste inconnu"}</div>
                    {m.album && <div className="faint" style={{ fontSize: "0.88rem", marginTop: 2 }}>{m.album}</div>}
                  </motion.div>
                  <div style={{ margin: "1.6rem 0 1.2rem" }}>
                    <Progress />
                  </div>
                  <Transport size="lg" />
                  <div style={{ marginTop: "1.6rem", maxWidth: 380 }}>
                    <VolumeControl />
                    {m.volumeScope && (
                      <div className="faint" style={{ fontSize: "0.74rem", marginTop: 4, paddingLeft: 44 }}>
                        {m.volumeScope === "app" ? `Volume de ${m.appName} (mélangeur Windows)` : "Volume général de Windows (application non trouvée dans le mélangeur)"}
                      </div>
                    )}
                  </div>
                </div>
              </div>
            )}
          </Glass>

          <div className="grid" style={{ gap: "1rem" }}>
            <Glass delay={0.08}>
              <CardTitle icon={<ListMusic size={15} />}>Sessions actives</CardTitle>
              {!m?.sessions.length ? (
                <div className="faint" style={{ fontSize: "0.84rem" }}>Aucune session multimédia ouverte.</div>
              ) : (
                <div className="list">
                  <button className="list-item" style={{ background: "transparent", border: 0, textAlign: "left", cursor: "pointer", color: "inherit" }} onClick={() => mediaCommand({ type: "selectSession", id: null })}>
                    <div className="chip-ico" style={{ background: "rgba(127,127,127,0.1)" }}>
                      <AudioLines size={15} />
                    </div>
                    <div style={{ flex: 1 }}>
                      <div style={{ fontWeight: 560, fontSize: "0.88rem" }}>Automatique</div>
                      <div className="faint" style={{ fontSize: "0.74rem" }}>Session choisie par Windows</div>
                    </div>
                  </button>
                  {m.sessions.map((s) => (
                    <button
                      key={s.id}
                      className="list-item"
                      style={{ background: s.id === m.sessionId ? "rgba(var(--accent-rgb),0.1)" : "transparent", border: 0, textAlign: "left", cursor: "pointer", color: "inherit" }}
                      onClick={() => mediaCommand({ type: "selectSession", id: s.id })}
                    >
                      <div className="chip-ico" style={{ background: "rgba(127,127,127,0.1)" }}>
                        <MonitorPlay size={15} />
                      </div>
                      <div style={{ flex: 1, minWidth: 0 }}>
                        <div className="ellipsis" style={{ fontWeight: 560, fontSize: "0.88rem" }}>{s.appName}</div>
                        <div className="faint ellipsis" style={{ fontSize: "0.74rem" }}>{s.title || "—"}</div>
                      </div>
                      {s.playing && <span className="badge ok live"><span className="dot" /></span>}
                    </button>
                  ))}
                </div>
              )}
            </Glass>
            <Glass delay={0.12}>
              <CardTitle icon={<Info size={15} />}>Comment ça marche</CardTitle>
              <div className="faint" style={{ fontSize: "0.8rem", lineHeight: 1.55 }}>
                Pulse utilise l'API Windows <em>Global System Media Transport Controls</em>, la même que le panneau multimédia du système. Les commandes agissent directement sur l'application, sans simuler de touches. Le volume passe par le mélangeur audio Windows.
              </div>
            </Glass>
          </div>
        </div>
      )}
    </div>
  );
}
