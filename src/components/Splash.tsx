import { useEffect, useMemo, useState, type CSSProperties } from "react";
import { isTauri } from "../lib/ipc";

/**
 * Animation de lancement : un trait de lumière traverse l'écran comme un électrocardiogramme,
 * dessine le battement du logo, puis un second battement ouvre l'application.
 *
 * Toute la chronologie est en CSS (section « Lancement » de global.css) et la fin n'utilise que
 * opacity / transform : elle reste fluide pendant que React monte l'interface en dessous.
 * Les durées ci-dessous doivent rester accordées à celles du CSS.
 */
const REVEAL_MS = { full: 3650, reduced: 1400 };
const FADE_MS = { full: 1150, reduced: 400 };
const SKIP_MS = 260;

/** wait : fenêtre pas encore affichée · play : animation · reveal : l'app apparaît dessous · done : retirée */
export type IntroPhase = "wait" | "play" | "reveal" | "done";

/** Se résout quand la fenêtre est réellement affichée (Pulse peut démarrer caché après une mise à jour). */
async function whenWindowShown(signal: AbortSignal): Promise<void> {
  if (!isTauri) return;
  const [{ getCurrentWindow }, { listen }] = await Promise.all([import("@tauri-apps/api/window"), import("@tauri-apps/api/event")]);
  let shown = () => {};
  const event = new Promise<void>((resolve) => (shown = resolve));
  // L'écoute démarre avant la vérification, pour ne pas rater un affichage entre les deux.
  const unlisten = await listen("window://shown", () => shown());
  signal.addEventListener("abort", () => shown());
  try {
    if (!(await getCurrentWindow().isVisible())) await event;
  } finally {
    unlisten();
  }
}

export function useIntro(ready: boolean) {
  const [phase, setPhase] = useState<IntroPhase>("wait");
  const [skipped, setSkipped] = useState(false);

  useEffect(() => {
    if (!ready) return;
    const abort = new AbortController();
    whenWindowShown(abort.signal)
      .catch(() => {}) // au moindre doute, on affiche l'application
      .then(() => {
        if (abort.signal.aborted) return;
        setPhase(document.documentElement.dataset.motion === "off" ? "done" : "play");
      });
    return () => abort.abort();
  }, [ready]);

  useEffect(() => {
    const mode = document.documentElement.dataset.motion === "reduced" ? "reduced" : "full";
    if (phase === "play") {
      const id = window.setTimeout(() => setPhase("reveal"), REVEAL_MS[mode]);
      const skip = () => {
        setSkipped(true);
        setPhase("reveal");
      };
      const onKey = (e: KeyboardEvent) => {
        if (e.key === "Escape" || e.key === "Enter" || e.key === " ") skip();
      };
      window.addEventListener("pointerdown", skip);
      window.addEventListener("keydown", onKey);
      return () => {
        window.clearTimeout(id);
        window.removeEventListener("pointerdown", skip);
        window.removeEventListener("keydown", onKey);
      };
    }
    if (phase === "reveal") {
      const id = window.setTimeout(() => setPhase("done"), skipped ? SKIP_MS : FADE_MS[mode]);
      return () => window.clearTimeout(id);
    }
  }, [phase, skipped]);

  return { phase, skipped };
}

// Tracé du logo (scripts/icon.svg), dans ses coordonnées d'origine.
const BEAT = "L380 548 L440 410 L520 690 L590 470 L630 548";
const GLYPH = `M190 548 ${BEAT} L834 548`;
const SCALE = 0.34; // pixels par unité du logo
const VIEW = { viewBox: "0 380 1024 340", width: 1024 * SCALE, height: 340 * SCALE };

/** Comète : traits superposés [longueur, épaisseur, opacité, couleur], plus légers à redessiner qu'un flou. */
const COMET: [number, number, number, string][] = [
  [0.085, 7, 0.3, "var(--accent)"],
  [0.06, 8, 0.4, "var(--accent)"],
  [0.038, 9, 0.6, "var(--accent)"],
  [0.02, 10, 0.75, "#fff"],
  [0.006, 58, 0.07, "var(--accent)"],
  [0.006, 40, 0.1, "var(--accent)"],
  [0.005, 25, 0.22, "var(--accent)"],
  [0.004, 13, 1, "#fff"],
];

export function Splash({ phase, skipped }: { phase: IntroPhase; skipped: boolean }) {
  // Le trait part d'un bord de la fenêtre et sort par l'autre, quelle que soit sa largeur.
  const trace = useMemo(() => {
    const half = window.innerWidth / 2 / SCALE + 320;
    return { d: `M${512 - half} 548 ${BEAT} L${512 + half} 548`, x1: 512 - half, x2: 512 + half };
  }, []);
  if (phase === "done") return null;
  return (
    <div className={`splash ${phase} ${skipped ? "skipped" : ""}`} role="status" aria-label="Chargement de Pulse">
      <div className="splash-veil" />
      {phase !== "wait" && (
        <div className="splash-stage">
          <i className="splash-halo" />
          <i className="splash-ring one" />
          <i className="splash-ring two" />
          <div className="splash-mark">
            <svg className="splash-trace" {...VIEW} aria-hidden>
              <defs>
                <linearGradient id="splash-line" gradientUnits="userSpaceOnUse" x1={trace.x1} x2={trace.x2} y1="0" y2="0">
                  <stop offset="0.08" stopColor="var(--accent)" stopOpacity="0" />
                  <stop offset="0.42" stopColor="var(--accent)" stopOpacity="0.75" />
                  <stop offset="0.58" stopColor="var(--accent)" stopOpacity="0.75" />
                  <stop offset="0.92" stopColor="var(--accent)" stopOpacity="0" />
                </linearGradient>
              </defs>
              <path className="trail" d={trace.d} pathLength={1} stroke="url(#splash-line)" />
              {COMET.map(([len, width, opacity, stroke], i) => (
                <path key={i} className="comet" d={trace.d} pathLength={1} style={{ "--len": `${len}px`, stroke, strokeWidth: width, strokeOpacity: opacity } as CSSProperties} />
              ))}
            </svg>
            <svg className="splash-glow" {...VIEW} aria-hidden>
              <path d={GLYPH} />
            </svg>
            <svg className="splash-glyph" {...VIEW} aria-hidden>
              <defs>
                <linearGradient id="splash-glyph" gradientUnits="userSpaceOnUse" x1="170" x2="854" y1="0" y2="0">
                  <stop offset="0" stopColor="var(--accent)" stopOpacity="0.15" />
                  <stop offset="0.35" stopColor="color-mix(in srgb, var(--accent) 22%, white)" />
                  <stop offset="0.7" stopColor="white" />
                  <stop offset="1" stopColor="var(--accent)" stopOpacity="0.15" />
                </linearGradient>
              </defs>
              <path d={GLYPH} stroke="url(#splash-glyph)" />
            </svg>
          </div>
          <div className="splash-word" aria-hidden>
            {[..."PULSE"].map((c, i) => (
              <span key={i} style={{ animationDelay: `${1500 + i * 100}ms` }}>
                {c}
              </span>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
