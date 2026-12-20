import { AnimatePresence, motion, type HTMLMotionProps } from "framer-motion";
import { AlertTriangle, ArrowDownRight, ArrowUpRight, CheckCircle2, Info, Minus, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useApp } from "../lib/store";

/* ---------- Carte en verre avec apparition progressive ---------- */
export function Glass({
  className = "",
  delay = 0,
  hover = false,
  children,
  ...rest
}: { className?: string; delay?: number; hover?: boolean; children?: ReactNode } & HTMLMotionProps<"div">) {
  return (
    <motion.div
      className={`glass card ${hover ? "hoverable" : ""} ${className}`}
      initial={{ opacity: 0, y: 14, filter: "blur(6px)" }}
      animate={{ opacity: 1, y: 0, filter: "blur(0px)" }}
      transition={{ duration: 0.55, delay, ease: [0.22, 1, 0.36, 1] }}
      {...rest}
    >
      {children}
    </motion.div>
  );
}

export function CardTitle({ icon, children, right }: { icon?: ReactNode; children: ReactNode; right?: ReactNode }) {
  return (
    <div className="card-title">
      {icon}
      <span>{children}</span>
      <span className="spacer" />
      {right}
    </div>
  );
}

/* ---------- Contrôle segmenté ----------
   La pastille est positionnée par mesure (pas de layoutId) : les animations
   de mise en page partagées bloquaient les transitions de page. */
export function Seg<T extends string>({
  value,
  options,
  onChange,
}: {
  value: T;
  options: { value: T; label: ReactNode }[];
  onChange: (v: T) => void;
}) {
  const wrap = useRef<HTMLDivElement>(null);
  const [pill, setPill] = useState<{ left: number; width: number } | null>(null);
  const [animate, setAnimate] = useState(false);
  useLayoutEffect(() => {
    const measure = () => {
      const el = wrap.current?.querySelector<HTMLButtonElement>("button.on");
      if (el) setPill({ left: el.offsetLeft, width: el.offsetWidth });
    };
    measure();
    const ro = new ResizeObserver(measure);
    if (wrap.current) ro.observe(wrap.current);
    return () => ro.disconnect();
  }, [value, options.length]);
  useEffect(() => {
    const t = window.setTimeout(() => setAnimate(true), 50);
    return () => window.clearTimeout(t);
  }, []);
  return (
    <div className="seg" role="tablist" ref={wrap}>
      {pill && (
        <i
          className="seg-pill"
          style={{
            left: pill.left,
            width: pill.width,
            top: 3,
            bottom: 3,
            transition: animate ? "left 380ms var(--ease), width 380ms var(--ease)" : "none",
          }}
        />
      )}
      {options.map((o) => (
        <button key={o.value} className={o.value === value ? "on" : ""} onClick={() => onChange(o.value)} role="tab" aria-selected={o.value === value}>
          <span>{o.label}</span>
        </button>
      ))}
    </div>
  );
}

export function Switch({ on, onChange, label }: { on: boolean; onChange: (v: boolean) => void; label?: string }) {
  return <button className={`switch ${on ? "on" : ""}`} onClick={() => onChange(!on)} role="switch" aria-checked={on} aria-label={label} />;
}

export function Range({
  value,
  min,
  max,
  step = 1,
  onChange,
  onCommit,
}: {
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange: (v: number) => void;
  onCommit?: (v: number) => void;
}) {
  const p = ((value - min) / (max - min)) * 100;
  return (
    <input
      type="range"
      className="range"
      min={min}
      max={max}
      step={step}
      value={value}
      style={{ ["--p" as string]: `${p}%` }}
      onChange={(e) => onChange(Number(e.target.value))}
      onMouseUp={(e) => onCommit?.(Number((e.target as HTMLInputElement).value))}
      onKeyUp={(e) => onCommit?.(Number((e.target as HTMLInputElement).value))}
    />
  );
}

/* ---------- Nombre animé ---------- */
export function AnimatedNumber({ value, format }: { value: number | null | undefined; format: (v: number) => string }) {
  const motionMode = useApp((s) => s.ui.motion);
  const [shown, setShown] = useState<number | null>(value ?? null);
  const from = useRef<number | null>(value ?? null);
  useEffect(() => {
    if (value == null) {
      setShown(null);
      from.current = null;
      return;
    }
    const start = from.current ?? 0;
    if (motionMode === "off" || start === value) {
      setShown(value);
      from.current = value;
      return;
    }
    const dur = motionMode === "reduced" ? 250 : 750;
    const t0 = performance.now();
    let raf = 0;
    const tick = (t: number) => {
      const k = Math.min(1, (t - t0) / dur);
      const e = 1 - Math.pow(2, -10 * k);
      setShown(start + (value - start) * (k === 1 ? 1 : e));
      if (k < 1) raf = requestAnimationFrame(tick);
      else from.current = value;
    };
    raf = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(raf);
      from.current = value;
    };
  }, [value, motionMode]);
  return <span className="num">{shown == null ? "—" : format(shown)}</span>;
}

export function Delta({ value, invert = false, suffix = "" }: { value: number | null; invert?: boolean; suffix?: string }) {
  if (value == null || !Number.isFinite(value)) return null;
  const good = invert ? value < 0 : value > 0;
  const cls = Math.abs(value) < 0.05 ? "flat" : good ? "up" : "down";
  const Icon = Math.abs(value) < 0.05 ? Minus : value > 0 ? ArrowUpRight : ArrowDownRight;
  return (
    <span className={`delta ${cls}`}>
      <Icon size={12} strokeWidth={2.4} />
      {Math.abs(value).toLocaleString("fr-FR", { maximumFractionDigits: 1 })} %{suffix}
    </span>
  );
}

/* ---------- Infobulle ---------- */
export function Tip({ label, side = "top", children }: { label: ReactNode; side?: "top" | "right" | "bottom"; children: ReactNode }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const show = () => {
    const r = ref.current?.getBoundingClientRect();
    if (!r) return;
    if (side === "right") setPos({ x: r.right + 12, y: r.top + r.height / 2 });
    else if (side === "bottom") setPos({ x: r.left + r.width / 2, y: r.bottom + 8 });
    else setPos({ x: r.left + r.width / 2, y: r.top - 8 });
  };
  const transform = side === "right" ? "translate(0,-50%)" : side === "bottom" ? "translate(-50%,0)" : "translate(-50%,-100%)";
  return (
    <span ref={ref} onMouseEnter={show} onMouseLeave={() => setPos(null)} onMouseDown={() => setPos(null)} style={{ display: "inline-flex" }}>
      {children}
      {createPortal(
        <AnimatePresence>
          {pos && (
            <div style={{ position: "fixed", left: pos.x, top: pos.y, transform, zIndex: 1000, pointerEvents: "none" }}>
              <motion.div
                className="tip"
                style={{ position: "relative" }}
                initial={{ opacity: 0, scale: 0.96 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0, scale: 0.96 }}
                transition={{ duration: 0.14 }}
              >
                {label}
              </motion.div>
            </div>
          )}
        </AnimatePresence>,
        document.body,
      )}
    </span>
  );
}

/* ---------- Modale ---------- */
export function Modal({ open, onClose, title, children, width }: { open: boolean; onClose: () => void; title: ReactNode; children: ReactNode; width?: number }) {
  useEffect(() => {
    if (!open) return;
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [open, onClose]);
  return createPortal(
    <AnimatePresence>
      {open && (
        <motion.div className="overlay" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.2 }} onMouseDown={onClose}>
          <motion.div
            className="glass modal"
            style={width ? { width: `min(${width}px, calc(100vw - 2rem))` } : undefined}
            initial={{ opacity: 0, y: 18, scale: 0.97 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 10, scale: 0.98 }}
            transition={{ duration: 0.32, ease: [0.22, 1, 0.36, 1] }}
            onMouseDown={(e) => e.stopPropagation()}
            role="dialog"
            aria-modal="true"
          >
            <h2>
              {title}
              <button className="btn ghost sm icon-btn" onClick={onClose} aria-label="Fermer">
                <X size={16} />
              </button>
            </h2>
            {children}
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>,
    document.body,
  );
}

export function Confirm({ open, text, onCancel, onConfirm, danger = true }: { open: boolean; text: ReactNode; onCancel: () => void; onConfirm: () => void; danger?: boolean }) {
  return (
    <Modal open={open} onClose={onCancel} title="Confirmer" width={420}>
      <p className="muted" style={{ margin: 0, lineHeight: 1.5 }}>
        {text}
      </p>
      <div className="actions">
        <button className="btn" onClick={onCancel}>
          Annuler
        </button>
        <button className={`btn ${danger ? "danger" : "primary"}`} onClick={onConfirm}>
          Confirmer
        </button>
      </div>
    </Modal>
  );
}

/* ---------- Divers ---------- */
export function Empty({ icon, title, children, action }: { icon: ReactNode; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="empty">
      <div className="ico">{icon}</div>
      <h3>{title}</h3>
      {children && <div style={{ maxWidth: 420, lineHeight: 1.5 }}>{children}</div>}
      {action && <div style={{ marginTop: "0.6rem" }}>{action}</div>}
    </div>
  );
}

export function Skeleton({ h = 16, w = "100%", r }: { h?: number | string; w?: number | string; r?: number }) {
  return <div className="skeleton" style={{ height: h, width: w, borderRadius: r }} />;
}

export function Banner({ kind = "info", children }: { kind?: "info" | "warn" | "err" | "demo"; children: ReactNode }) {
  const Icon = kind === "info" ? Info : AlertTriangle;
  return (
    <div className={`banner ${kind}`}>
      <Icon size={16} />
      <div>{children}</div>
    </div>
  );
}

export function Toasts() {
  const toasts = useApp((s) => s.toasts);
  return (
    <div className="toasts">
      <AnimatePresence>
        {toasts.map((t) => (
          <motion.div
            key={t.id}
            layout
            className={`glass toast ${t.kind}`}
            initial={{ opacity: 0, x: 30, scale: 0.96 }}
            animate={{ opacity: 1, x: 0, scale: 1 }}
            exit={{ opacity: 0, x: 30, scale: 0.96 }}
            transition={{ duration: 0.3, ease: [0.22, 1, 0.36, 1] }}
          >
            {t.kind === "err" ? <AlertTriangle size={16} /> : t.kind === "ok" ? <CheckCircle2 size={16} /> : <Info size={16} />}
            <span>{t.text}</span>
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}

/** Mesure la largeur disponible d'un élément (pour les graphiques SVG). */
export function useWidth<T extends HTMLElement>(): [React.RefObject<T>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setW(el.clientWidth);
    const ro = new ResizeObserver(([e]) => setW(Math.round(e.contentRect.width)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}

export function Pending({ children = "En attente d'intégration" }: { children?: ReactNode }) {
  return <span className="badge pending">{children}</span>;
}
