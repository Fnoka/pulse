import { Activity, ArrowUp, ChevronDown, ExternalLink, Eraser, Square, TriangleAlert } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { errorMessage, invoke, listen, openExternal } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { JarvisAnswer, JarvisBlock } from "../lib/types";

interface Exchange {
  id: number;
  question: string;
  answer?: JarvisAnswer;
  error?: string;
}

const IDEAS = ["L'actu de mes stats", "Combien en restaurants ce mois-ci ?", "Qu'est-ce que j'ai demain ?"];
const GAME_IDEAS = ["Derniers buffs et nerfs", "État du PC", "L'actu de mes stats"];

function Data({ block }: { block: JarvisBlock }) {
  return (
    <div className="jv-block">
      <div className="jv-block-title">{block.title}</div>
      {block.alerts.map((a) => (
        <div key={a} className="jv-alert">
          <TriangleAlert size={13} /> <span>{a}</span>
        </div>
      ))}
      {block.lines.length > 0 && (
        <dl>
          {block.lines.map((l, i) => (
            <div key={i}>
              <dt>{l.label}</dt>
              <dd className="num">{l.value}</dd>
            </div>
          ))}
        </dl>
      )}
      {block.excerpt && <pre>{block.excerpt}</pre>}
      {block.link && (
        <button className="btn ghost sm" onClick={() => openExternal(block.link!).catch(() => {})}>
          <ExternalLink size={13} /> Lire sur Steam
        </button>
      )}
    </div>
  );
}

function Reply({ x, last }: { x: Exchange; last: boolean }) {
  const a = x.answer;
  // Les notes d'un jeu et les réponses sans IA montrent leurs données d'emblée.
  const [open, setOpen] = useState(() => !!a && last && a.blocks.some((b) => b.excerpt));
  if (x.error) return <div className="jv-answer jv-error">{x.error}</div>;
  if (!a) return null;
  const useful = a.blocks.filter((b) => b.lines.length || b.excerpt || b.alerts.length);
  return (
    <div className="jv-answer">
      {a.text.split("\n").filter(Boolean).map((p, i) => <p key={i}>{p}</p>)}
      {a.note && <div className="jv-note">{a.note}</div>}
      {useful.length > 0 && (
        <button className="jv-toggle" onClick={() => setOpen(!open)} aria-expanded={open}>
          <ChevronDown size={13} style={{ transform: open ? "rotate(180deg)" : undefined }} />
          {open ? "Masquer les données" : "Voir les données utilisées"}
        </button>
      )}
      {open && useful.map((b, i) => <Data key={i} block={b} />)}
    </div>
  );
}

export function Bar() {
  const load = useApp((s) => s.load);
  const [text, setText] = useState("");
  const [talk, setTalk] = useState<Exchange[]>([]);
  const [step, setStep] = useState<string | null>(null);
  const [game, setGame] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const nextId = useRef(0);
  const busy = step != null;

  const refresh = useCallback(() => {
    load(); // couleurs et thème choisis dans Pulse
    invoke<{ game: string | null } | null>("jarvis_context").then((c) => setGame(c?.game ?? null)).catch(() => {});
    input.current?.focus();
    input.current?.select();
  }, [load]);

  useEffect(() => {
    refresh();
    const offs = [
      listen<{ fresh: boolean }>("jarvis://opened", ({ fresh }) => {
        if (fresh) setTalk([]);
        refresh();
      }),
      listen<string>("jarvis://step", (s) => setStep((cur) => (cur == null ? cur : s))),
    ];
    return () => offs.forEach((o) => o.then((off) => off()));
  }, [refresh]);

  // La fenêtre suit la hauteur du contenu.
  useLayoutEffect(() => {
    const el = panel.current;
    if (!el) return;
    const send = () => invoke("jarvis_resize", { height: Math.ceil(el.offsetHeight) + 32 }).catch(() => {});
    send();
    const ro = new ResizeObserver(send);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    // Début de la dernière réponse visible, même si elle est longue.
    scroll.current?.querySelector(".jv-turn:last-child")?.scrollIntoView({ block: "start" });
  }, [talk]);

  const ask = async (q: string) => {
    const question = q.trim();
    if (!question || busy) return;
    const id = nextId.current++;
    setText("");
    setTalk((t) => [...t.slice(-5), { id, question }]);
    setStep("Un instant…");
    const finish = (patch: Partial<Exchange> | null) =>
      setTalk((t) => (patch ? t.map((x) => (x.id === id ? { ...x, ...patch } : x)) : t.filter((x) => x.id !== id)));
    try {
      const answer = await invoke<JarvisAnswer | null>("jarvis_ask", { question });
      finish(answer ? { answer } : null);
      if (!answer) setText(question);
    } catch (e) {
      finish({ error: errorMessage(e) });
    } finally {
      setStep(null);
      input.current?.focus();
    }
  };

  const reset = () => {
    invoke("jarvis_reset").catch(() => {});
    setTalk([]);
    input.current?.focus();
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      invoke(busy ? "jarvis_cancel" : "jarvis_hide").catch(() => {});
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [busy]);

  return (
    <div className="jv-wrap">
      <div className="jv" ref={panel}>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            ask(text);
          }}
        >
          <span className={`jv-logo ${busy ? "busy" : ""}`}>
            <Activity size={19} strokeWidth={2.3} />
          </span>
          <input
            ref={input}
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={game ? `Une question pendant ${game} ?` : "Demandez à Jarvis…"}
            aria-label="Question pour Jarvis"
            maxLength={500}
            spellCheck={false}
            autoComplete="off"
          />
          {talk.length > 0 && !busy && (
            <button type="button" className="btn ghost sm icon-btn" onClick={reset} aria-label="Nouvelle conversation" title="Nouvelle conversation">
              <Eraser size={15} />
            </button>
          )}
          {busy ? (
            <button type="button" className="btn sm icon-btn" onClick={() => invoke("jarvis_cancel").catch(() => {})} aria-label="Arrêter">
              <Square size={12} fill="currentColor" />
            </button>
          ) : (
            <button type="submit" className="btn primary sm icon-btn" disabled={!text.trim()} aria-label="Envoyer">
              <ArrowUp size={15} />
            </button>
          )}
        </form>

        {talk.length === 0 && !busy && (
          <div className="jv-ideas">
            {(game ? GAME_IDEAS : IDEAS).map((i) => (
              <button key={i} className="btn ghost sm" onClick={() => ask(i)}>
                {i}
              </button>
            ))}
          </div>
        )}

        {talk.length > 0 && (
          <div className="jv-talk" ref={scroll} aria-live="polite">
            {talk.map((x, i) => (
              <div key={x.id} className="jv-turn">
                <div className="jv-question">{x.question}</div>
                {x.answer || x.error ? <Reply x={x} last={i === talk.length - 1} /> : <div className="jv-step">{step}</div>}
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
