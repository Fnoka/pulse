import { useId, useMemo, useState, type ReactNode } from "react";
import { useWidth } from "./ui";

/* ============================================================
   Graphiques SVG légers (sans dépendance).
   Traits fins de 2 px, extrémités arrondies, grille discrète,
   info-bulle au survol par défaut, une seule échelle verticale.
   ============================================================ */

type Pt = [number, number];

/** Courbe monotone (Fritsch–Carlson) : lisse sans dépasser les données. */
function monotonePath(pts: Pt[]): string {
  const n = pts.length;
  if (n === 0) return "";
  if (n === 1) return `M${pts[0][0]},${pts[0][1]}`;
  const dx: number[] = [];
  const m: number[] = [];
  for (let i = 0; i < n - 1; i++) {
    dx[i] = pts[i + 1][0] - pts[i][0];
    m[i] = (pts[i + 1][1] - pts[i][1]) / (dx[i] || 1);
  }
  const t: number[] = [m[0]];
  for (let i = 1; i < n - 1; i++) t[i] = m[i - 1] * m[i] <= 0 ? 0 : (m[i - 1] + m[i]) / 2;
  t[n - 1] = m[n - 2];
  for (let i = 0; i < n - 1; i++) {
    if (m[i] === 0) {
      t[i] = 0;
      t[i + 1] = 0;
    } else {
      const a = t[i] / m[i];
      const b = t[i + 1] / m[i];
      const s = a * a + b * b;
      if (s > 9) {
        const k = 3 / Math.sqrt(s);
        t[i] = k * a * m[i];
        t[i + 1] = k * b * m[i];
      }
    }
  }
  let d = `M${pts[0][0].toFixed(1)},${pts[0][1].toFixed(1)}`;
  for (let i = 0; i < n - 1; i++) {
    const h = dx[i] / 3;
    d += `C${(pts[i][0] + h).toFixed(1)},${(pts[i][1] + h * t[i]).toFixed(1)} ${(pts[i + 1][0] - h).toFixed(1)},${(pts[i + 1][1] - h * t[i + 1]).toFixed(1)} ${pts[i + 1][0].toFixed(1)},${pts[i + 1][1].toFixed(1)}`;
  }
  return d;
}

export function niceMax(v: number): number {
  if (v <= 0) return 1;
  const e = Math.pow(10, Math.floor(Math.log10(v)));
  const f = v / e;
  const n = f <= 1 ? 1 : f <= 2 ? 2 : f <= 2.5 ? 2.5 : f <= 5 ? 5 : 10;
  return n * e;
}

export interface Series {
  key: string;
  name: string;
  color: string;
  dashed?: boolean;
  fill?: boolean;
}

export function AreaChart({
  data,
  series,
  height = 220,
  format = (v) => String(Math.round(v)),
  xFormat = (l) => l,
  max,
  min = 0,
  showAxis = true,
  xTicks = 6,
}: {
  data: { label: string; values: Record<string, number | null> }[];
  series: Series[];
  height?: number;
  format?: (v: number) => string;
  xFormat?: (label: string) => string;
  max?: number;
  min?: number;
  showAxis?: boolean;
  xTicks?: number;
}) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  const uid = useId().replace(/:/g, "");
  const padL = showAxis ? 46 : 2;
  const padR = 6;
  const padT = 8;
  const padB = showAxis ? 24 : 2;
  const w = Math.max(10, width - padL - padR);
  const h = height - padT - padB;

  const yMax = useMemo(() => {
    if (max != null) return max;
    let m = 0;
    for (const d of data) for (const s of series) m = Math.max(m, d.values[s.key] ?? 0);
    return niceMax(m * 1.08);
  }, [data, series, max]);

  const x = (i: number) => padL + (data.length <= 1 ? w / 2 : (i / (data.length - 1)) * w);
  const y = (v: number) => padT + h - ((v - min) / (yMax - min || 1)) * h;

  const paths = series.map((s) => {
    const pts: Pt[] = [];
    data.forEach((d, i) => {
      const v = d.values[s.key];
      if (v != null && Number.isFinite(v)) pts.push([x(i), y(Math.max(min, Math.min(yMax, v)))]);
    });
    const line = monotonePath(pts);
    const area = pts.length > 1 ? `${line}L${pts[pts.length - 1][0].toFixed(1)},${padT + h}L${pts[0][0].toFixed(1)},${padT + h}Z` : "";
    return { s, line, area, pts };
  });

  const ticks = [0, 0.25, 0.5, 0.75, 1].map((k) => min + (yMax - min) * k);
  const step = Math.max(1, Math.ceil(data.length / xTicks));

  const onMove = (e: React.MouseEvent<SVGRectElement>) => {
    const r = (e.currentTarget as SVGRectElement).getBoundingClientRect();
    const px = e.clientX - r.left;
    const i = data.length <= 1 ? 0 : Math.round((px / r.width) * (data.length - 1));
    setHover(Math.max(0, Math.min(data.length - 1, i)));
  };

  return (
    <div className="chart" ref={ref} style={{ height }}>
      {width > 0 && (
        <svg width={width} height={height}>
          <defs>
            {series.map((s) => (
              <linearGradient key={s.key} id={`g-${uid}-${s.key}`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" style={{ stopColor: s.color, stopOpacity: 0.28 }} />
                <stop offset="1" style={{ stopColor: s.color, stopOpacity: 0 }} />
              </linearGradient>
            ))}
          </defs>
          {showAxis &&
            ticks.map((t, i) => (
              <g key={i}>
                <line className="grid-line" x1={padL} x2={padL + w} y1={y(t)} y2={y(t)} strokeDasharray={i === 0 ? undefined : "2 4"} />
                <text className="axis" x={padL - 8} y={y(t) + 3.5} textAnchor="end">
                  {format(t)}
                </text>
              </g>
            ))}
          {showAxis &&
            data.map((d, i) =>
              (i % step === 0 && data.length - 1 - i >= step / 2) || i === data.length - 1 ? (
                <text key={i} className="axis" x={x(i)} y={height - 6} textAnchor={i === 0 ? "start" : i === data.length - 1 ? "end" : "middle"}>
                  {xFormat(d.label)}
                </text>
              ) : null,
            )}
          {paths.map(({ s, area }) => s.fill !== false && !s.dashed && area && <path key={`a-${s.key}`} className="path" d={area} fill={`url(#g-${uid}-${s.key})`} />)}
          {paths.map(({ s, line }) => (
            <path
              key={`l-${s.key}`}
              className="path"
              d={line}
              fill="none"
              style={{ stroke: s.color }}
              strokeWidth={2}
              strokeLinecap="round"
              strokeLinejoin="round"
              strokeDasharray={s.dashed ? "4 5" : undefined}
            />
          ))}
          {hover != null && data[hover] && (
            <g pointerEvents="none">
              <line x1={x(hover)} x2={x(hover)} y1={padT} y2={padT + h} stroke="var(--line-strong)" />
              {series.map((s) => {
                const v = data[hover].values[s.key];
                if (v == null) return null;
                return <circle key={s.key} cx={x(hover)} cy={y(Math.min(yMax, v))} r={4.5} style={{ fill: s.color }} stroke="var(--surface-solid)" strokeWidth={2} />;
              })}
            </g>
          )}
          <rect x={padL} y={padT} width={w} height={h} fill="transparent" onMouseMove={onMove} onMouseLeave={() => setHover(null)} />
        </svg>
      )}
      {hover != null && data[hover] && (
        <div className="chart-tip" style={{ left: x(hover), top: padT + 4 }}>
          <div className="t">{xFormat(data[hover].label)}</div>
          {series.map((s) => (
            <div key={s.key} className="row" style={{ gap: 8 }}>
              <i style={{ width: 8, height: 8, borderRadius: 2, background: s.color, opacity: s.dashed ? 0.6 : 1 }} />
              <span style={{ opacity: 0.75 }}>{s.name}</span>
              <span className="num" style={{ marginLeft: "auto", fontWeight: 600 }}>
                {data[hover].values[s.key] == null ? "—" : format(data[hover].values[s.key] as number)}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function Legend({ items }: { items: { name: string; color: string; dashed?: boolean }[] }) {
  return (
    <div className="legend">
      {items.map((i) => (
        <span key={i.name}>
          <i style={{ background: i.dashed ? `repeating-linear-gradient(90deg, ${i.color} 0 4px, transparent 4px 7px)` : i.color }} />
          {i.name}
        </span>
      ))}
    </div>
  );
}

/** Barres groupées, extrémités arrondies de 4 px ancrées sur la ligne de base. */
export function Bars({
  data,
  series,
  height = 200,
  format = (v) => String(Math.round(v)),
  xFormat = (l) => l,
}: {
  data: { label: string; values: Record<string, number> }[];
  series: Series[];
  height?: number;
  format?: (v: number) => string;
  xFormat?: (l: string) => string;
}) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  const padL = 46;
  const padB = 24;
  const padT = 8;
  const w = Math.max(10, width - padL - 4);
  const h = height - padT - padB;
  let m = 0;
  for (const d of data) for (const s of series) m = Math.max(m, d.values[s.key] ?? 0);
  const yMax = niceMax(m * 1.05);
  const y = (v: number) => padT + h - (v / yMax) * h;
  const group = w / Math.max(1, data.length);
  const barW = Math.max(3, Math.min(18, (group * 0.62 - (series.length - 1) * 2) / series.length));
  const ticks = [0, 0.5, 1].map((k) => yMax * k);

  const bar = (x0: number, v: number) => {
    const top = y(v);
    const base = padT + h;
    const hh = base - top;
    if (hh <= 0.5) return "";
    const r = Math.min(4, barW / 2, hh);
    return `M${x0},${base}V${top + r}Q${x0},${top} ${x0 + r},${top}H${x0 + barW - r}Q${x0 + barW},${top} ${x0 + barW},${top + r}V${base}Z`;
  };

  return (
    <div className="chart" ref={ref} style={{ height }}>
      {width > 0 && (
        <svg width={width} height={height}>
          {ticks.map((t, i) => (
            <g key={i}>
              <line className="grid-line" x1={padL} x2={padL + w} y1={y(t)} y2={y(t)} strokeDasharray={i === 0 ? undefined : "2 4"} />
              <text className="axis" x={padL - 8} y={y(t) + 3.5} textAnchor="end">
                {format(t)}
              </text>
            </g>
          ))}
          {data.map((d, i) => {
            const gx = padL + i * group + (group - (barW * series.length + 2 * (series.length - 1))) / 2;
            return (
              <g key={i} opacity={hover == null || hover === i ? 1 : 0.45} style={{ transition: "opacity 160ms" }}>
                {series.map((s, j) => (
                  <path key={s.key} d={bar(gx + j * (barW + 2), d.values[s.key] ?? 0)} style={{ fill: s.color }} />
                ))}
                <text className="axis" x={padL + i * group + group / 2} y={height - 6} textAnchor="middle">
                  {xFormat(d.label)}
                </text>
                <rect x={padL + i * group} y={padT} width={group} height={h} fill="transparent" onMouseEnter={() => setHover(i)} onMouseLeave={() => setHover(null)} />
              </g>
            );
          })}
        </svg>
      )}
      {hover != null && data[hover] && (
        <div className="chart-tip" style={{ left: padL + hover * group + group / 2, top: padT + 4 }}>
          <div className="t">{xFormat(data[hover].label)}</div>
          {series.map((s) => (
            <div key={s.key} className="row" style={{ gap: 8 }}>
              <i style={{ width: 8, height: 8, borderRadius: 2, background: s.color }} />
              <span style={{ opacity: 0.75 }}>{s.name}</span>
              <span className="num" style={{ marginLeft: "auto", fontWeight: 600 }}>
                {format(data[hover].values[s.key] ?? 0)}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** Anneau de répartition ; séparation de 2 px entre segments. */
export function Donut({
  items,
  size = 180,
  thickness = 16,
  center,
  format = (v) => String(v),
}: {
  items: { label: string; value: number; color: string }[];
  size?: number;
  thickness?: number;
  center?: ReactNode;
  format?: (v: number) => string;
}) {
  const [hover, setHover] = useState<number | null>(null);
  const total = items.reduce((a, b) => a + Math.max(0, b.value), 0);
  const r = (size - thickness) / 2;
  const c = 2 * Math.PI * r;
  const gap = items.length > 1 ? 2 : 0;
  let acc = 0;
  return (
    <div style={{ position: "relative", width: size, height: size, flexShrink: 0 }}>
      <svg width={size} height={size} style={{ transform: "rotate(-90deg)" }}>
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="rgba(127,127,127,0.12)" strokeWidth={thickness} />
        {total > 0 &&
          items.map((it, i) => {
            const len = (Math.max(0, it.value) / total) * c;
            const dash = Math.max(0, len - gap);
            const el = (
              <circle
                key={it.label}
                cx={size / 2}
                cy={size / 2}
                r={r}
                fill="none"
                style={{ stroke: it.color, transition: "stroke-width 200ms, opacity 200ms" }}
                strokeWidth={hover === i ? thickness + 4 : thickness}
                strokeDasharray={`${dash} ${c - dash}`}
                strokeDashoffset={-acc}
                opacity={hover == null || hover === i ? 1 : 0.4}
                onMouseEnter={() => setHover(i)}
                onMouseLeave={() => setHover(null)}
              />
            );
            acc += len;
            return el;
          })}
      </svg>
      <div style={{ position: "absolute", inset: 0, display: "grid", placeItems: "center", textAlign: "center", pointerEvents: "none" }}>
        {hover != null && items[hover] ? (
          <div>
            <div className="faint" style={{ fontSize: "0.72rem" }}>
              {items[hover].label}
            </div>
            <div className="num" style={{ fontWeight: 620, fontSize: "1.05rem" }}>
              {format(items[hover].value)}
            </div>
            <div className="faint num" style={{ fontSize: "0.72rem" }}>
              {((items[hover].value / total) * 100).toFixed(0)} %
            </div>
          </div>
        ) : (
          center
        )}
      </div>
    </div>
  );
}

/** Jauge circulaire 0–100. */
export function Ring({ value, size = 92, stroke = 7, children, color = "var(--accent)" }: { value: number | null; size?: number; stroke?: number; children?: ReactNode; color?: string }) {
  const r = (size - stroke) / 2;
  const c = 2 * Math.PI * r;
  const v = value == null ? 0 : Math.max(0, Math.min(100, value));
  return (
    <div style={{ position: "relative", width: size, height: size, flexShrink: 0 }}>
      {/* overflow visible : sinon la lueur est coupée net aux bords du SVG et dessine un carré. */}
      <svg width={size} height={size} style={{ transform: "rotate(-90deg)", overflow: "visible" }}>
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="rgba(127,127,127,0.15)" strokeWidth={stroke} />
        <circle
          cx={size / 2}
          cy={size / 2}
          r={r}
          fill="none"
          style={{ stroke: color, transition: "stroke-dashoffset 700ms cubic-bezier(.22,1,.36,1)", filter: `drop-shadow(0 0 6px rgba(var(--accent-rgb),0.45))` }}
          strokeWidth={stroke}
          strokeLinecap="round"
          strokeDasharray={c}
          strokeDashoffset={c - (v / 100) * c}
        />
      </svg>
      <div style={{ position: "absolute", inset: 0, display: "grid", placeItems: "center", textAlign: "center" }}>{children}</div>
    </div>
  );
}

/** Mini-courbe pour les tuiles (pas d'axes). */
export function Sparkline({ values, max, height = 36, color = "var(--accent)" }: { values: number[]; max?: number; height?: number; color?: string }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const uid = useId().replace(/:/g, "");
  // Un solde peut être négatif : l'échelle descend alors sous zéro, sans sortir de la carte.
  const lo = Math.min(0, ...values);
  const hi = Math.max(max ?? 0, max == null ? Math.max(...values) : 0, lo + 1);
  const pts: Pt[] = values.map((v, i) => [values.length <= 1 ? 0 : (i / (values.length - 1)) * width, height - 2 - ((Math.min(v, hi) - lo) / (hi - lo)) * (height - 4)]);
  const line = monotonePath(pts);
  const area = pts.length > 1 ? `${line}L${width},${height}L0,${height}Z` : "";
  return (
    <div ref={ref} style={{ height, width: "100%" }}>
      {width > 0 && (
        <svg width={width} height={height} style={{ display: "block", overflow: "visible" }}>
          <defs>
            <linearGradient id={`sp-${uid}`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" style={{ stopColor: color, stopOpacity: 0.25 }} />
              <stop offset="1" style={{ stopColor: color, stopOpacity: 0 }} />
            </linearGradient>
          </defs>
          <path d={area} fill={`url(#sp-${uid})`} />
          <path d={line} fill="none" style={{ stroke: color }} strokeWidth={2} strokeLinecap="round" />
        </svg>
      )}
    </div>
  );
}
