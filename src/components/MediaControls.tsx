import { motion } from "framer-motion";
import { Music2, Pause, Play, SkipBack, SkipForward, Volume1, Volume2, VolumeX } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { clock } from "../lib/format";
import { mediaCommand, useLive } from "../lib/store";
import { SmoothSlider } from "./SmoothSlider";

export function Artwork({ src, size, radius = 16 }: { src: string | null; size: number; radius?: number }) {
  return (
    <div
      style={{
        width: size,
        height: size,
        borderRadius: radius,
        flexShrink: 0,
        overflow: "hidden",
        display: "grid",
        placeItems: "center",
        background: "linear-gradient(145deg, rgba(255,255,255,0.12), rgba(255,255,255,0.03))",
        border: "1px solid var(--line-strong)",
        boxShadow: "0 18px 40px -18px rgba(0,0,0,0.8)",
      }}
    >
      {src ? (
        <motion.img
          key={src.slice(-40)}
          src={src}
          alt=""
          initial={{ opacity: 0, scale: 1.06 }}
          animate={{ opacity: 1, scale: 1 }}
          transition={{ duration: 0.5 }}
          style={{ width: "100%", height: "100%", objectFit: "cover" }}
        />
      ) : (
        <Music2 size={size * 0.34} strokeWidth={1.5} style={{ opacity: 0.45 }} />
      )}
    </div>
  );
}

export function Transport({ size = "md" }: { size?: "sm" | "md" | "lg" }) {
  const m = useLive((s) => s.media);
  const playing = m?.status === "playing";
  const dims = size === "lg" ? { main: 64, side: 46, icon: 26 } : size === "sm" ? { main: 40, side: 32, icon: 17 } : { main: 50, side: 38, icon: 20 };
  const disabled = !m?.active;
  const btn = (w: number) => ({
    width: w,
    height: w,
    borderRadius: "50%",
    display: "grid",
    placeItems: "center",
    border: "1px solid var(--line-strong)",
    background: "var(--surface)",
    color: "var(--text)",
  }) as const;
  return (
    <div className="row" style={{ gap: size === "lg" ? 18 : 10, justifyContent: "center" }}>
      <motion.button whileTap={{ scale: 0.9 }} style={btn(dims.side)} disabled={disabled || !m?.canPrevious} onClick={() => mediaCommand({ type: "previous" })} aria-label="Précédent" className="btn" >
        <SkipBack size={dims.icon * 0.8} fill="currentColor" />
      </motion.button>
      <motion.button
        whileTap={{ scale: 0.92 }}
        whileHover={{ scale: 1.04 }}
        className="btn primary"
        style={{ ...btn(dims.main), background: "linear-gradient(180deg, #fff, #dfe1e8)", color: "#0b0c10", border: 0, boxShadow: "0 10px 30px -10px rgba(255,255,255,0.45)" }}
        disabled={disabled || (playing ? !m?.canPause : !m?.canPlay)}
        onClick={() => mediaCommand({ type: "playPause" })}
        aria-label={playing ? "Pause" : "Lecture"}
      >
        {playing ? <Pause size={dims.icon} fill="currentColor" /> : <Play size={dims.icon} fill="currentColor" style={{ marginLeft: 2 }} />}
      </motion.button>
      <motion.button whileTap={{ scale: 0.9 }} style={btn(dims.side)} disabled={disabled || !m?.canNext} onClick={() => mediaCommand({ type: "next" })} aria-label="Suivant" className="btn">
        <SkipForward size={dims.icon * 0.8} fill="currentColor" />
      </motion.button>
    </div>
  );
}

/**
 * Horloge de lecture locale : avance en continu et ne se recale sur Windows
 * que si l'écart devient réel (seek, changement de piste), pour éviter les à-coups.
 */
function useMediaClock() {
  const m = useLive((s) => s.media);
  const clock = useRef({ base: 0, at: performance.now(), rate: 0, key: "", hold: null as null | { target: number; at: number; until: number } });

  const now = () => {
    const c = clock.current;
    return c.base + (performance.now() - c.at) * c.rate;
  };

  useEffect(() => {
    if (!m?.active || m.positionMs == null) return;
    const c = clock.current;
    const playing = m.status === "playing";
    const age = playing && m.positionUpdatedAt ? Math.max(0, Date.now() - m.positionUpdatedAt) : 0;
    let server = m.positionMs + age;
    if (m.durationMs) server = Math.min(server, m.durationMs);
    const key = `${m.sessionId}|${m.title}|${m.artist}`;
    const predicted = now();
    const t = performance.now();
    if (c.hold && t < c.hold.until) {
      const expected = c.hold.target + (playing ? t - c.hold.at : 0);
      if (Math.abs(server - expected) > 2000) {
        // Windows n'a pas encore pris en compte le déplacement : on garde la position demandée.
        c.rate = playing ? 1 : 0;
        return;
      }
    }
    c.hold = null;
    const jump = key !== c.key || Math.abs(server - predicted) > 1500 || (c.rate === 0) !== !playing;
    c.key = key;
    if (jump || !playing) {
      c.base = server;
    } else {
      // Petit écart : on se rapproche sans saut visible.
      c.base = predicted + (server - predicted) * 0.25;
    }
    c.at = t;
    c.rate = playing ? 1 : 0;
  }, [m?.active, m?.positionMs, m?.positionUpdatedAt, m?.status, m?.sessionId, m?.title, m?.artist, m?.durationMs]);

  const seek = (v: number) => {
    const c = clock.current;
    c.base = v;
    c.at = performance.now();
    c.hold = { target: v, at: c.at, until: c.at + 2500 };
  };

  const read = () => {
    const d = m?.durationMs ?? Infinity;
    return Math.max(0, Math.min(d, now()));
  };
  return { read, seek };
}

export function Progress() {
  const m = useLive((s) => s.media);
  const { read, seek } = useMediaClock();
  const elapsed = useRef<HTMLSpanElement>(null);
  const lastSec = useRef(-1);
  if (!m?.active || m.durationMs == null || m.durationMs <= 0) {
    return <div className="faint" style={{ fontSize: "0.76rem", textAlign: "center" }}>{m?.active ? "Progression non fournie par cette application" : ""}</div>;
  }
  return (
    <div>
      <SmoothSlider
        label="Position de lecture"
        min={0}
        max={m.durationMs}
        step={250}
        keyStep={5000}
        read={read}
        live={m.status === "playing"}
        smoothing={0.18}
        disabled={!m.canSeek}
        onFrame={(v) => {
          const sec = Math.floor(v / 1000);
          if (sec !== lastSec.current && elapsed.current) {
            lastSec.current = sec;
            elapsed.current.textContent = clock(v);
          }
        }}
        onCommit={(v) => {
          seek(v);
          mediaCommand({ type: "seek", positionMs: Math.round(v) });
        }}
      />
      <div className="row num faint" style={{ justifyContent: "space-between", fontSize: "0.74rem" }}>
        <span ref={elapsed}>{clock(read())}</span>
        <span>{clock(m.durationMs)}</span>
      </div>
    </div>
  );
}

export function VolumeControl() {
  const m = useLive((s) => s.media);
  const [local, setLocal] = useState<number | null>(null);
  const label = useRef<HTMLSpanElement>(null);
  const sendTimer = useRef<number>();
  const lastSent = useRef(0);
  const releaseTimer = useRef<number>();
  useEffect(() => () => {
    window.clearTimeout(sendTimer.current);
    window.clearTimeout(releaseTimer.current);
  }, []);
  // On garde la valeur choisie jusqu'à ce que Windows la confirme (évite le retour en arrière).
  useEffect(() => {
    if (local != null && m?.volume != null && Math.abs(m.volume - local) < 0.015) setLocal(null);
  }, [m?.volume, local]);
  if (m?.volume == null) return null;
  const v = local ?? m.volume;
  const Icon = m.muted || v === 0 ? VolumeX : v < 0.5 ? Volume1 : Volume2;

  const send = (n: number) => {
    window.clearTimeout(sendTimer.current);
    const go = () => {
      lastSent.current = performance.now();
      mediaCommand({ type: "setVolume", value: n });
    };
    const since = performance.now() - lastSent.current;
    if (since > 50) go();
    else sendTimer.current = window.setTimeout(go, 50 - since);
  };

  return (
    <div className="row" style={{ gap: 10 }}>
      <button className="btn ghost sm icon-btn" onClick={() => mediaCommand({ type: "toggleMute" })} aria-label={m.muted ? "Réactiver le son" : "Couper le son"}>
        <Icon size={17} />
      </button>
      <div style={{ flex: 1 }}>
        <SmoothSlider
          label="Volume"
          min={0}
          max={100}
          step={1}
          keyStep={2}
          value={v * 100}
          smoothing={0.1}
          onFrame={(x) => {
            if (label.current) label.current.textContent = String(Math.round(x));
          }}
          onInput={(n) => {
            window.clearTimeout(releaseTimer.current);
            setLocal(n / 100);
            send(n / 100);
          }}
          onCommit={(n) => {
            setLocal(n / 100);
            send(n / 100);
            releaseTimer.current = window.setTimeout(() => setLocal(null), 2500);
          }}
        />
      </div>
      <span ref={label} className="num faint" style={{ width: 34, textAlign: "right", fontSize: "0.78rem" }}>
        {Math.round(v * 100)}
      </span>
    </div>
  );
}
