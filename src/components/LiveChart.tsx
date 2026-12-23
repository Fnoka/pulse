import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useApp, useLive, type HistoryPoint } from "../lib/store";
import { niceMax, type Series } from "./charts";
import { useWidth } from "./ui";

/* ============================================================
   Courbe en direct, à défilement continu.

   La courbe est dessinée une fois dans un repère de temps fixe, puis tout le calque glisse vers
   la gauche à vitesse constante (animation de `transform`, prise en charge par la carte graphique),
   d'un demi-pixel à la fois : redessiner l'écran entre deux ne montrerait rien de plus.
   Une nouvelle mesure ne fait qu'ajouter un point à droite, hors du cadre : rien de ce qui est
   visible n'est redessiné autrement, donc rien ne saute.

   Contrepartie : la courbe a environ deux mesures de retard sur les chiffres affichés, le temps
   que la forme du dernier segment soit définitive.
   ============================================================ */

/** Nombre de mesures visibles (l'historique en garde quelques-unes de plus, hors cadre). */
const VISIBLE = 84;
const RUN_MS = 30 * 60_000;
const TICK_STEPS = [1, 2, 5, 10, 15, 20, 30, 60, 120, 300, 600, 900, 1800].map((s) => s * 1000);

type Values = (h: HistoryPoint) => Record<string, number | null>;
interface Knot {
  t: number;
  v: number;
  /** pente, en valeur par milliseconde */
  m: number;
}

/** Morceaux continus de la courbe, en interpolation monotone (ne dépasse jamais les mesures). */
function pieces(points: { t: number; v: number | null }[], gap: number): Knot[][] {
  const out: Knot[][] = [];
  let cur: Knot[] = [];
  for (const { t, v } of points) {
    const prev = cur[cur.length - 1];
    // Trou dans les mesures (Pulse caché, PC en veille) : on ne relie pas les deux bords.
    if (v == null || !Number.isFinite(v) || (prev && t - prev.t > gap)) {
      if (cur.length) out.push(cur);
      cur = [];
    }
    if (v != null && Number.isFinite(v) && !(cur.length && t <= cur[cur.length - 1].t)) cur.push({ t, v, m: 0 });
  }
  if (cur.length) out.push(cur);
  for (const k of out) {
    const n = k.length;
    if (n < 2) continue;
    const s = k.slice(1).map((b, i) => (b.v - k[i].v) / (b.t - k[i].t));
    k[0].m = s[0];
    k[n - 1].m = s[n - 2];
    // Moyenne harmonique : chaque pente ne dépend que de ses deux voisins, le passé ne bouge donc plus.
    for (let i = 1; i < n - 1; i++) k[i].m = s[i - 1] * s[i] <= 0 ? 0 : (2 * s[i - 1] * s[i]) / (s[i - 1] + s[i]);
  }
  return out;
}

function valueAt(all: Knot[][], t: number): number | null {
  for (const k of all) {
    if (t < k[0].t || t > k[k.length - 1].t) continue;
    const i = Math.max(1, k.findIndex((p) => p.t >= t));
    const [a, b] = [k[i - 1], k[i]];
    if (!b) return a.v;
    const h = b.t - a.t;
    const u = (t - a.t) / h;
    return (2 * u ** 3 - 3 * u ** 2 + 1) * a.v + (u ** 3 - 2 * u ** 2 + u) * h * a.m + (3 * u ** 2 - 2 * u ** 3) * b.v + (u ** 3 - u ** 2) * h * b.m;
  }
  return null;
}

/** Cadence réelle des mesures ; ignore les petites variations pour garder une vitesse constante. */
function useInterval(points: HistoryPoint[]): number {
  const configured = useApp((s) => s.ui.refreshMs);
  const used = useRef(configured);
  const last = useRef(configured);
  if (last.current !== configured) used.current = last.current = configured;
  const d = points.slice(-9).map((p, i, a) => (i ? p.ts - a[i - 1].ts : 0)).slice(1).sort((a, b) => a - b);
  if (d.length >= 5) {
    const median = d[Math.floor(d.length / 2)];
    if (Math.abs(median - used.current) / used.current > 0.25) used.current = Math.max(100, median);
  }
  return used.current;
}

/** Valeur qui rejoint sa cible en douceur (échelle verticale). */
function useEased(target: number, enabled: boolean, ms = 600): number {
  const [value, setValue] = useState(target);
  const now = useRef(target);
  useEffect(() => {
    const from = now.current;
    if (from === target) return;
    if (!enabled) {
      now.current = target;
      setValue(target);
      return;
    }
    const t0 = performance.now();
    let raf = requestAnimationFrame(function step(t) {
      const k = Math.min(1, Math.max(0, (t - t0) / ms));
      now.current = k === 1 ? target : from + (target - from) * (1 - (1 - k) ** 3);
      setValue(now.current);
      if (k < 1) raf = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(raf);
  }, [target, enabled, ms]);
  return value;
}

export function LiveChart({
  points,
  values,
  series,
  height = 130,
  format = (v) => String(Math.round(v)),
  max,
  showAxis = true,
}: {
  points: HistoryPoint[];
  /** À définir hors du composant (référence stable). */
  values: Values;
  series: Series[];
  height?: number;
  format?: (v: number) => string;
  max?: number;
  showAxis?: boolean;
}) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const uid = useId().replace(/:/g, "");
  useApp((s) => s.ui.motion); // redessine quand le réglage change
  const moving = document.documentElement.dataset.motion === "full";

  const padL = showAxis ? 46 : 0;
  const padR = showAxis ? 6 : 0;
  const padT = showAxis ? 8 : 3;
  const padB = showAxis ? 24 : 2;
  const w = Math.max(10, width - padL - padR);
  const h = height - padT - padB;

  const interval = useInterval(points);
  const span = VISIBLE * interval;
  const delay = moving ? interval * 2 + Math.max(500, interval * 0.4) : 0;
  const k = w / span; // pixels par milliseconde
  const lastTs = points[points.length - 1]?.ts ?? 0;

  // ---------- Défilement ----------
  const curve = useRef<HTMLDivElement>(null);
  const labels = useRef<HTMLDivElement>(null);
  const run = useRef<{ wall: number; anims: Animation[] } | null>(null);
  /** Origine du repère de temps ; renouvelée à chaque relance pour garder de petites coordonnées. */
  const [base, setBase] = useState(() => Date.now());
  useLayoutEffect(() => {
    const layers = [curve.current, labels.current].filter((l): l is HTMLDivElement => l != null);
    if (!width || !moving) return;
    const wall = Date.now();
    const at = (t: number) => `translate3d(${-(t - delay - span - base) * k}px,0,0)`;
    const steps = Math.max(1, Math.ceil(RUN_MS * k * 2 * window.devicePixelRatio));
    const anims = layers.map((l) => l.animate([{ transform: at(wall) }, { transform: at(wall + RUN_MS) }], { duration: RUN_MS, easing: `steps(${steps})`, fill: "both" }));
    // Même départ pour la courbe et les heures.
    const start = document.timeline.currentTime;
    if (start != null) anims.forEach((a) => (a.startTime = start));
    run.current = { wall, anims };
    anims[0].onfinish = () => setBase(Date.now());
    return () => {
      run.current = null;
      anims.forEach((a) => {
        a.onfinish = null;
        a.cancel();
      });
    };
  }, [width, moving, delay, span, base, k]);
  // Personne ne regarde : la courbe s'arrête, puis se recale au réveil.
  const asleep = useLive((s) => s.asleep);
  const slept = useRef(false);
  useEffect(() => {
    if (asleep) run.current?.anims.forEach((a) => a.pause());
    else if (slept.current) setBase(Date.now());
    slept.current = asleep;
  }, [asleep]);
  // Sortie de veille ou changement d'heure : on se recale sur l'horloge.
  useEffect(() => {
    const r = run.current;
    const played = r?.anims[0]?.currentTime;
    if (r && typeof played === "number" && Math.abs(Date.now() - r.wall - played) > 400) setBase(Date.now());
  }, [lastTs]);
  const still = moving ? undefined : { transform: `translate3d(${-(lastTs - span - base) * k}px,0,0)` };

  // ---------- Courbes ----------
  const keys = series.map((s) => s.key).join("|");
  const curves = useMemo(() => {
    const gap = Math.max(5 * interval, 5000);
    const rows = points.map((p) => ({ t: p.ts, v: values(p) }));
    return Object.fromEntries(keys.split("|").map((key) => [key, pieces(rows.map((r) => ({ t: r.t, v: r.v[key] })), gap)]));
  }, [points, values, keys, interval]);

  const target = useMemo(() => {
    if (max != null) return max;
    let m = 0;
    for (const list of Object.values(curves)) for (const c of list) for (const p of c) m = Math.max(m, p.v);
    return niceMax(m * 1.08);
  }, [curves, max]);
  const yMax = useEased(target, moving);
  const y = (v: number) => padT + h - (Math.max(0, Math.min(yMax, v)) / yMax) * h;
  const x = (t: number) => (t - base) * k;

  const draw = (list: Knot[][]) => {
    let line = "";
    let area = "";
    const bottom = (padT + h).toFixed(1);
    for (const c of list) {
      let d = `M${x(c[0].t).toFixed(2)},${y(c[0].v).toFixed(2)}`;
      for (let i = 1; i < c.length; i++) {
        const [a, b] = [c[i - 1], c[i]];
        const third = (b.t - a.t) / 3;
        d += `C${x(a.t + third).toFixed(2)},${y(a.v + a.m * third).toFixed(2)} ${x(b.t - third).toFixed(2)},${y(b.v - b.m * third).toFixed(2)} ${x(b.t).toFixed(2)},${y(b.v).toFixed(2)}`;
      }
      line += d;
      if (c.length > 1) area += `${d}V${bottom}H${x(c[0].t).toFixed(2)}Z`;
    }
    return { line, area };
  };

  // Heures rondes, qui défilent avec la courbe.
  const step = TICK_STEPS.find((s) => s * k >= 105) ?? TICK_STEPS[TICK_STEPS.length - 1];
  const ticks: number[] = [];
  if (showAxis && lastTs) for (let t = Math.ceil((lastTs - span - delay - step) / step) * step; t <= lastTs + step; t += step) ticks.push(t);

  // ---------- Survol : la courbe défile sous le curseur ----------
  const [cursor, setCursor] = useState<number | null>(null);
  const [, refresh] = useState(0);
  useEffect(() => {
    if (cursor == null || !moving) return;
    let raf = requestAnimationFrame(function loop() {
      refresh((n) => (n + 1) % 1e6);
      raf = requestAnimationFrame(loop);
    });
    return () => cancelAnimationFrame(raf);
  }, [cursor, moving]);
  const right = moving ? Date.now() - delay : lastTs;
  const hoverT = cursor == null ? null : right - span + cursor / k;
  const near = hoverT == null ? null : points.reduce<HistoryPoint | null>((best, p) => (!best || Math.abs(p.ts - hoverT) < Math.abs(best.ts - hoverT) ? p : best), null);
  const hover = hoverT != null && near && Math.abs(near.ts - hoverT) <= interval * 1.5 ? { t: hoverT, point: near, v: values(near) } : null;

  const time = (t: number) => new Date(t).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const grid = [0, 0.25, 0.5, 0.75, 1];

  return (
    <div className="chart live" ref={ref} style={{ height }}>
      {width > 0 && (
        <>
          {showAxis && (
            <svg width={width} height={height} style={{ position: "absolute", inset: 0 }}>
              {grid.map((g, i) => {
                const gy = padT + h - g * h;
                return (
                  <g key={g}>
                    <line className="grid-line" x1={padL} x2={padL + w} y1={gy} y2={gy} strokeDasharray={i === 0 ? undefined : "2 4"} />
                    <text className="axis" x={padL - 8} y={gy + 3.5} textAnchor="end">
                      {format(target * g)}
                    </text>
                  </g>
                );
              })}
            </svg>
          )}
          <div className="live-clip" style={{ left: padL, width: w, height }}>
            <div className="live-layer" ref={curve} style={still}>
              <svg width={1} height={height}>
                <defs>
                  {series.map((s) => (
                    <linearGradient key={s.key} id={`lv-${uid}-${s.key}`} gradientUnits="userSpaceOnUse" x1="0" x2="0" y1={padT} y2={padT + h}>
                      <stop offset="0" style={{ stopColor: s.color, stopOpacity: 0.36 }} />
                      <stop offset="1" style={{ stopColor: s.color, stopOpacity: 0.02 }} />
                    </linearGradient>
                  ))}
                </defs>
                {series.map((s) => {
                  const { line, area } = draw(curves[s.key] ?? []);
                  return (
                    <g key={s.key}>
                      {s.fill !== false && <path d={area} fill={`url(#lv-${uid}-${s.key})`} />}
                      <path d={line} fill="none" style={{ stroke: s.color }} strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
                    </g>
                  );
                })}
              </svg>
            </div>
          </div>
          {showAxis && (
            <div className="live-clip live-times" style={{ left: padL, width: w, height }}>
              <div className="live-layer" ref={labels} style={still}>
                <svg width={1} height={height}>
                  {ticks.map((t) => (
                    <text key={t} className="axis" x={x(t)} y={height - 6} textAnchor="middle">
                      {time(t)}
                    </text>
                  ))}
                </svg>
              </div>
            </div>
          )}
          {hover && cursor != null && (
            <svg width={width} height={height} style={{ position: "absolute", inset: 0, pointerEvents: "none" }}>
              <line x1={padL + cursor} x2={padL + cursor} y1={padT} y2={padT + h} stroke="var(--line-strong)" />
              {series.map((s) => {
                const v = valueAt(curves[s.key] ?? [], hover.t);
                return v == null ? null : <circle key={s.key} cx={padL + cursor} cy={y(v)} r={4.5} style={{ fill: s.color }} stroke="var(--surface-solid)" strokeWidth={2} />;
              })}
            </svg>
          )}
          {showAxis && (
            <div
              style={{ position: "absolute", left: padL, top: padT, width: w, height: h }}
              onMouseMove={(e) => setCursor(Math.max(0, Math.min(w, e.clientX - e.currentTarget.getBoundingClientRect().left)))}
              onMouseLeave={() => setCursor(null)}
            />
          )}
        </>
      )}
      {hover && cursor != null && (
        <div className="chart-tip" style={{ left: padL + cursor, top: padT + 4 }}>
          <div className="t">{time(hover.point.ts)}</div>
          {series.map((s) => (
            <div key={s.key} className="row" style={{ gap: 8 }}>
              <i style={{ width: 8, height: 8, borderRadius: 2, background: s.color }} />
              <span style={{ opacity: 0.75 }}>{s.name}</span>
              <span className="num" style={{ marginLeft: "auto", fontWeight: 600 }}>{hover.v[s.key] == null ? "—" : format(hover.v[s.key] as number)}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
