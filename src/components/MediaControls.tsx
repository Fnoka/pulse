import { motion } from "framer-motion";
import { Music2, Pause, Play, SkipBack, SkipForward, Volume1, Volume2, VolumeX } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useMediaPosition } from "../hooks/data";
import { clock } from "../lib/format";
import { mediaCommand, useLive } from "../lib/store";
import { Range } from "./ui";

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

export function Progress() {
  const m = useLive((s) => s.media);
  const pos = useMediaPosition();
  const [drag, setDrag] = useState<number | null>(null);
  if (!m?.active || m.durationMs == null || m.durationMs <= 0) {
    return <div className="faint" style={{ fontSize: "0.76rem", textAlign: "center" }}>{m?.active ? "Progression non fournie par cette application" : ""}</div>;
  }
  const shown = drag ?? pos ?? 0;
  return (
    <div>
      {m.canSeek ? (
        <Range
          value={shown}
          min={0}
          max={m.durationMs}
          step={1000}
          onChange={(v) => setDrag(v)}
          onCommit={(v) => {
            mediaCommand({ type: "seek", positionMs: v });
            window.setTimeout(() => setDrag(null), 800);
          }}
        />
      ) : (
        <div className="bar" style={{ margin: "8px 0" }}>
          <i style={{ width: `${(shown / m.durationMs) * 100}%`, background: "var(--text)" }} />
        </div>
      )}
      <div className="row num faint" style={{ justifyContent: "space-between", fontSize: "0.74rem" }}>
        <span>{clock(shown)}</span>
        <span>{clock(m.durationMs)}</span>
      </div>
    </div>
  );
}

export function VolumeControl() {
  const m = useLive((s) => s.media);
  const [local, setLocal] = useState<number | null>(null);
  const timer = useRef<number>();
  useEffect(() => () => window.clearTimeout(timer.current), []);
  if (m?.volume == null) return null;
  const v = local ?? m.volume;
  const Icon = m.muted || v === 0 ? VolumeX : v < 0.5 ? Volume1 : Volume2;
  return (
    <div className="row" style={{ gap: 10 }}>
      <button className="btn ghost sm icon-btn" onClick={() => mediaCommand({ type: "toggleMute" })} aria-label={m.muted ? "Réactiver le son" : "Couper le son"}>
        <Icon size={17} />
      </button>
      <div style={{ flex: 1 }}>
        <Range
          value={Math.round(v * 100)}
          min={0}
          max={100}
          onChange={(n) => {
            setLocal(n / 100);
            window.clearTimeout(timer.current);
            timer.current = window.setTimeout(() => mediaCommand({ type: "setVolume", value: n / 100 }), 60);
          }}
          onCommit={() => window.setTimeout(() => setLocal(null), 600)}
        />
      </div>
      <span className="num faint" style={{ width: 34, textAlign: "right", fontSize: "0.78rem" }}>
        {Math.round(v * 100)}
      </span>
    </div>
  );
}
