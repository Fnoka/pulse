import { useEffect, useRef } from "react";

/**
 * Curseur fluide : rendu image par image (requestAnimationFrame) sans re-rendu React.
 * - `read` : source lue à chaque image (ex. position de lecture extrapolée) ;
 * - `value` : valeur cible, vers laquelle l'affichage glisse en douceur ;
 * - pendant le glisser, le curseur suit la souris instantanément.
 */
export function SmoothSlider({
  min,
  max,
  value,
  read,
  live = false,
  step = 1,
  keyStep,
  disabled = false,
  smoothing = 0.12,
  label,
  onInput,
  onCommit,
  onFrame,
}: {
  min: number;
  max: number;
  value?: number;
  read?: () => number;
  /** Garder l'animation active en continu (lecture en cours). */
  live?: boolean;
  step?: number;
  keyStep?: number;
  disabled?: boolean;
  /** Constante de temps du lissage en secondes (0 = aucun). */
  smoothing?: number;
  label: string;
  onInput?: (v: number) => void;
  onCommit?: (v: number) => void;
  onFrame?: (v: number) => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const shown = useRef<number | null>(null);
  const drag = useRef<number | null>(null);
  const raf = useRef<number>(0);
  const last = useRef(0);
  const props = useRef({ min, max, value, read, live, smoothing, onFrame });
  props.current = { min, max, value, read, live, smoothing, onFrame };

  const target = () => {
    const p = props.current;
    if (drag.current != null) return drag.current;
    return p.read ? p.read() : p.value ?? p.min;
  };

  const paint = (v: number) => {
    const p = props.current;
    const span = p.max - p.min || 1;
    const f = Math.min(1, Math.max(0, (v - p.min) / span));
    root.current?.style.setProperty("--p", f.toFixed(5));
    root.current?.setAttribute("aria-valuenow", String(Math.round(v)));
    p.onFrame?.(v);
  };

  const tick = (t: number) => {
    raf.current = 0;
    const dt = last.current ? Math.min(0.1, (t - last.current) / 1000) : 0.016;
    last.current = t;
    const p = props.current;
    const goal = target();
    let cur = shown.current ?? goal;
    const span = p.max - p.min || 1;
    if (drag.current != null || p.smoothing <= 0) cur = goal;
    else {
      cur += (goal - cur) * (1 - Math.exp(-dt / p.smoothing));
      if (Math.abs(goal - cur) < span * 0.0005) cur = goal;
    }
    shown.current = cur;
    paint(cur);
    if (p.live || cur !== goal || drag.current != null) raf.current = requestAnimationFrame(tick);
    else last.current = 0;
  };

  const kick = () => {
    if (!raf.current) raf.current = requestAnimationFrame(tick);
  };

  useEffect(() => {
    kick();
  });
  useEffect(() => () => cancelAnimationFrame(raf.current), []);

  const fromPointer = (clientX: number) => {
    const r = root.current!.getBoundingClientRect();
    const f = Math.min(1, Math.max(0, (clientX - r.left) / r.width));
    const raw = min + f * (max - min);
    return Math.round(raw / step) * step;
  };

  const set = (v: number) => {
    drag.current = Math.min(max, Math.max(min, v));
    onInput?.(drag.current);
    kick();
  };

  const release = () => {
    if (drag.current == null) return;
    const v = drag.current;
    shown.current = v;
    drag.current = null;
    onCommit?.(v);
    kick();
  };

  return (
    <div
      ref={root}
      className={`sl${disabled ? " disabled" : ""}`}
      role="slider"
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-disabled={disabled}
      tabIndex={disabled ? -1 : 0}
      onPointerDown={(e) => {
        if (disabled || e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        e.currentTarget.classList.add("dragging");
        set(fromPointer(e.clientX));
      }}
      onPointerMove={(e) => {
        if (drag.current != null) set(fromPointer(e.clientX));
      }}
      onPointerUp={(e) => {
        e.currentTarget.classList.remove("dragging");
        release();
      }}
      onPointerCancel={(e) => {
        e.currentTarget.classList.remove("dragging");
        release();
      }}
      onKeyDown={(e) => {
        if (disabled) return;
        const k = keyStep ?? step;
        const cur = drag.current ?? shown.current ?? target();
        const next =
          e.key === "ArrowRight" || e.key === "ArrowUp" ? cur + k
          : e.key === "ArrowLeft" || e.key === "ArrowDown" ? cur - k
          : e.key === "Home" ? min
          : e.key === "End" ? max
          : null;
        if (next == null) return;
        e.preventDefault();
        set(next);
      }}
      onKeyUp={() => release()}
    >
      <div className="sl-track">
        <div className="sl-fill" />
      </div>
      <div className="sl-thumb" />
    </div>
  );
}
