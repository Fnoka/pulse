import { Activity, ArrowUp, ChevronDown, ExternalLink, Eraser, Mic, Sparkles, Square, TriangleAlert, VolumeX } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { errorMessage, invoke, listen, openExternal } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { ClaudeDraft, JarvisAnswer, JarvisBlock } from "../lib/types";
import { ActionCards, UndoButton } from "./Actions";
import { Consent, type Choice } from "./Consent";

interface Exchange {
  id: number;
  question: string;
  answer?: JarvisAnswer;
  error?: string;
  /** envoi à Claude en attente d'accord */
  draft?: ClaudeDraft;
  /** question posée à la voix : la réponse est lue */
  voice?: boolean;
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

function Reply({ x, last, onClaude, onConfirm, onDrop, onUndo }: { x: Exchange; last: boolean; onClaude?: () => void; onConfirm: (id?: string) => void; onDrop: () => void; onUndo: () => void }) {
  const a = x.answer;
  // Les notes d'un jeu et les réponses sans IA montrent leurs données d'emblée.
  const [open, setOpen] = useState(() => !!a && last && a.blocks.some((b) => b.excerpt));
  if (!a) return x.error ? <div className="jv-answer jv-error">{x.error}</div> : null;
  const useful = a.blocks.filter((b) => b.lines.length || b.excerpt || b.alerts.length);
  return (
    <div className="jv-answer">
      {a.text.split("\n").filter(Boolean).map((p, i) => <p key={i}>{p}</p>)}
      {a.sources.length > 0 && (
        <div className="jv-links">
          {a.sources.map((s) => (
            <button key={s.url} className="btn ghost sm" title={s.url} onClick={() => openExternal(s.url).catch(() => {})}>
              <ExternalLink size={12} /> <span className="ellipsis">{s.title}</span>
            </button>
          ))}
        </div>
      )}
      {a.note && <div className="jv-note">{a.note}</div>}
      {a.by === "claude" && a.cost != null && (
        <div className="jv-note">
          Réponse de Claude, {a.cost.toLocaleString("fr-FR", { minimumFractionDigits: 2, maximumFractionDigits: 3 })} $
        </div>
      )}
      {x.error && <div className="jv-error">{x.error}</div>}
      {a.actions.length > 0 && <ActionCards answer={a} onConfirm={onConfirm} onDrop={onDrop} />}
      {a.undo && last && (
        <div style={{ marginTop: 6 }}>
          <UndoButton onUndo={onUndo} />
        </div>
      )}
      {(useful.length > 0 || onClaude) && (
        <div className="jv-actions">
          {useful.length > 0 && (
            <button className="jv-toggle" onClick={() => setOpen(!open)} aria-expanded={open}>
              <ChevronDown size={13} style={{ transform: open ? "rotate(180deg)" : undefined }} />
              {open ? "Masquer les données" : "Voir les données utilisées"}
            </button>
          )}
          {onClaude && (
            <button className={`btn sm ${a.suggest ? "primary" : "ghost"}`} onClick={onClaude}>
              <Sparkles size={13} /> Demander à Claude
            </button>
          )}
        </div>
      )}
      {open && useful.map((b, i) => <Data key={i} block={b} />)}
    </div>
  );
}

/** Réponse à un ordre, et non à une question : Claude n'a rien à y ajouter. */
const isAction = (a?: JarvisAnswer) => !!a && a.by === "pulse" && !a.suggest && a.blocks.length === 0;

/** Barres qui suivent le niveau du micro. */
function Meter({ level }: { level: number }) {
  return (
    <span className="jv-meter" aria-hidden>
      {[0.45, 0.8, 1, 0.7, 0.4].map((k, i) => (
        <i key={i} style={{ height: `${Math.max(14, Math.min(100, level * 130 * k))}%` }} />
      ))}
    </span>
  );
}

/** Ce que Jarvis dit : sa réponse, et ce qu'il attend. Claude ne part jamais sans un clic. */
function aloud(a: JarvisAnswer, claude: boolean) {
  if (a.actions.length) {
    // La fiche est lue, pour pouvoir répondre « oui » sans regarder l'écran.
    const read = a.exclusive ? "" : a.actions.map((c) => `${c.title} : ${c.lines.map((l) => (l.label === "Attention" ? `attention, ${l.value}` : l.value)).join(", ")}.`).join(" ");
    return `${a.text} ${read} ${a.exclusive || a.actions.some((c) => c.danger) ? "Cliquez pour confirmer." : "Je le fais ?"}`;
  }
  return a.suggest && claude && !a.text.includes("Claude") ? `${a.text} Je peux demander à Claude : il me faut alors votre clic.` : a.text;
}

export function Bar() {
  const load = useApp((s) => s.load);
  const [text, setText] = useState("");
  const [talk, setTalk] = useState<Exchange[]>([]);
  const [step, setStep] = useState<string | null>(null);
  const [game, setGame] = useState<string | null>(null);
  const [claude, setClaude] = useState(false);
  /** Voix : écoute en cours, compréhension, lecture, ou message à afficher. */
  const [voice, setVoice] = useState<{ state: "listening" | "understanding" | "speaking" | "error" | "idle"; level: number; text?: string }>({ state: "idle", level: 0 });
  /** Question entendue pendant qu'une autre était en cours. */
  const [queued, setQueued] = useState<string | null>(null);
  const [hovered, setHovered] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const nextId = useRef(0);
  const busy = step != null;
  /** Échange dont Claude prépare la réponse. */
  const [waiting, setWaiting] = useState<number | null>(null);

  const refresh = useCallback(() => {
    load(); // couleurs et thème choisis dans Pulse
    invoke<{ game: string | null; claude: boolean } | null>("jarvis_context")
      .then((c) => {
        setGame(c?.game ?? null);
        setClaude(!!c?.claude);
      })
      .catch(() => {});
    input.current?.focus();
    input.current?.select();
  }, [load]);

  /** Récupère la question comprise ; une seule fois, même si la barre vient d'être créée. */
  const take = useCallback(() => {
    invoke<string | null>("voice_take").then((q) => q && setQueued(q)).catch(() => {});
  }, []);

  useEffect(() => {
    refresh();
    take();
    const offs = [
      listen<{ state: string; detail: unknown }>("voice://state", ({ state, detail }) => {
        if (state === "listening") setVoice({ state, level: Number(detail) || 0 });
        else if (state === "understanding" || state === "speaking") setVoice({ state, level: 0 });
        else if (state === "error" || state === "warning") setVoice((v) => ({ state: state === "error" ? "error" : v.state, level: 0, text: String(detail) }));
        else setVoice({ state: "idle", level: 0 });
        if (state === "heard") take();
      }),
      listen<{ fresh: boolean; voice?: boolean }>("jarvis://opened", ({ fresh, voice }) => {
        if (fresh) setTalk([]);
        if (!voice) setVoice((v) => (v.state === "error" ? { state: "idle", level: 0 } : v));
        refresh();
      }),
      listen<string>("jarvis://changed", (t) => t === "ui" && load()),
      listen<string>("jarvis://step", (s) => setStep((cur) => (cur == null ? cur : s))),
    ];
    return () => offs.forEach((o) => o.then((off) => off()));
  }, [refresh, take, load]);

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
    // Début de la dernière réponse (ou de la demande d'accord) visible, même si elle est longue.
    const turn = scroll.current?.querySelector(".jv-turn:last-child");
    (turn?.querySelector(".jv-consent") ?? turn)?.scrollIntoView({ block: "start" });
  }, [talk]);

  const patch = (id: number, p: Partial<Exchange>) => setTalk((t) => t.map((x) => (x.id === id ? { ...x, ...p } : x)));
  const pending = talk.find((x) => x.draft);
  const cards = talk.find((x) => x.answer?.actions.length);

  /** Remplace la réponse affichée ; seule la dernière action reste annulable. */
  const settle = (id: number, text: string, undo: string | null) =>
    setTalk((t) => t.map((x) => (x.answer ? { ...x, error: x.id === id ? undefined : x.error, answer: { ...x.answer, ...(x.id === id ? { text, actions: [], note: null } : {}), undo: x.id === id ? undo : null } } : x)));

  const dropCards = () => {
    if (!cards) return;
    settle(cards.id, "Très bien, je ne touche à rien.", null);
    invoke("jarvis_action_drop").catch(() => {});
    input.current?.focus();
  };
  const confirm = async (x: Exchange, id?: string) => {
    if (busy) return;
    hush();
    try {
      const r = await invoke<{ text: string; undo: string | null }>("jarvis_action_confirm", { id: id ?? null });
      settle(x.id, r.text, r.undo);
      if (x.voice) say(r.text);
    } catch (e) {
      settle(x.id, "Rien n'a été modifié.", null);
      patch(x.id, { error: errorMessage(e) });
    }
    input.current?.focus();
  };
  const undo = async (x: Exchange) => {
    try {
      settle(x.id, await invoke<string>("jarvis_action_undo", { id: x.answer?.undo }), null);
    } catch (e) {
      patch(x.id, { error: errorMessage(e) });
    }
    input.current?.focus();
  };

  /** Renonce à l'envoi affiché. */
  const dropDraft = () => {
    if (!pending) return;
    patch(pending.id, { draft: undefined });
    invoke("jarvis_claude_drop").catch(() => {});
    input.current?.focus();
  };

  /** Prépare l'envoi : rien ne part tant que l'accord n'est pas donné. */
  const prepare = async (x: Exchange) => {
    if (busy) return;
    dropDraft();
    try {
      const draft = await invoke<ClaudeDraft>("jarvis_claude_draft", { question: x.question });
      patch(x.id, { draft, error: undefined });
    } catch (e) {
      patch(x.id, { error: errorMessage(e) });
    }
  };

  const send = async (x: Exchange, choices: Choice[], web: boolean) => {
    if (!x.draft || busy) return;
    patch(x.id, { draft: undefined, error: undefined });
    setStep("Claude réfléchit…");
    setWaiting(x.id);
    try {
      const r = await invoke<{ answer?: JarvisAnswer; draft?: ClaudeDraft } | null>("jarvis_claude_send", { id: x.draft.id, choices, web });
      if (r?.answer) patch(x.id, { answer: r.answer });
      else if (r?.draft) patch(x.id, { draft: r.draft });
      if (x.voice && r) say(r.answer ? r.answer.text : "Claude a besoin d'une donnée de plus. J'attends votre accord à l'écran.");
    } catch (e) {
      patch(x.id, { error: errorMessage(e) });
    } finally {
      setStep(null);
      setWaiting(null);
      input.current?.focus();
    }
  };

  /** Lecture à voix haute ; une erreur s'affiche sans gêner la réponse écrite. */
  const say = (t: string) => {
    invoke("voice_speak", { text: t }).catch((e) => setVoice({ state: "error", level: 0, text: errorMessage(e) }));
  };
  const hush = () => {
    if (voice.state === "speaking") invoke("voice_stop").catch(() => {});
  };

  const ask = async (q: string, spoken = false) => {
    const question = q.trim();
    if (!question || busy) return;
    const id = nextId.current++;
    setText("");
    dropDraft();
    if (!spoken) hush();
    setVoice((v) => (v.state === "speaking" ? v : { state: "idle", level: 0 }));
    // Les fiches encore affichées ne valent plus que pour cette réponse.
    setTalk((t) => [...t.slice(-5).map((x) => (x.answer?.actions.length ? { ...x, answer: { ...x.answer, actions: [] } } : x)), { id, question, voice: spoken }]);
    setStep("Un instant…");
    const finish = (p: Partial<Exchange> | null) => (p ? patch(id, p) : setTalk((t) => t.filter((x) => x.id !== id)));
    try {
      const answer = await invoke<JarvisAnswer | null>("jarvis_ask", { question });
      finish(answer ? { answer } : null);
      if (!answer) setText(question);
      else if (spoken) say(aloud(answer, claude));
    } catch (e) {
      finish({ error: errorMessage(e) });
      if (spoken) say("Je n'ai pas réussi à répondre. Le détail est à l'écran.");
    } finally {
      setStep(null);
      input.current?.focus();
    }
  };

  // Question entendue : posée dès que Jarvis est libre (la précédente est abandonnée).
  useEffect(() => {
    if (!queued) return;
    if (busy) {
      invoke("jarvis_cancel").catch(() => {});
      return;
    }
    setQueued(null);
    ask(queued, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [queued, busy]);

  // Affichée pour la voix, donc sans la main : la barre se retire seule une fois l'échange fini.
  useEffect(() => {
    if (busy || pending || cards || hovered || (voice.state !== "idle" && voice.state !== "error")) return;
    const id = window.setTimeout(() => {
      if (!document.hasFocus()) invoke("jarvis_hide").catch(() => {});
    }, 12_000);
    return () => window.clearTimeout(id);
  }, [busy, pending, cards, hovered, voice.state, talk]);

  const reset = () => {
    hush();
    invoke("jarvis_reset").catch(() => {});
    setTalk([]);
    input.current?.focus();
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      if (voice.state === "speaking") invoke("voice_stop").catch(() => {});
      else if (!busy && pending) dropDraft();
      else if (!busy && cards) dropCards();
      else invoke(busy ? "jarvis_cancel" : "jarvis_hide").catch(() => {});
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [busy, pending, cards, voice.state]);

  const listening = voice.state === "listening" || voice.state === "understanding";

  return (
    <div className="jv-wrap" onMouseEnter={() => setHovered(true)} onMouseLeave={() => setHovered(false)}>
      <div className="jv" ref={panel}>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            ask(text);
          }}
        >
          <span className={`jv-logo ${busy || voice.state === "understanding" ? "busy" : ""}`}>
            {voice.state === "listening" ? <Mic size={19} strokeWidth={2.3} /> : <Activity size={19} strokeWidth={2.3} />}
          </span>
          <input
            ref={input}
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={voice.state === "listening" ? "Je vous écoute…" : voice.state === "understanding" ? "Je comprends…" : game ? `Une question pendant ${game} ?` : "Demandez à Jarvis…"}
            aria-label="Question pour Jarvis"
            maxLength={500}
            spellCheck={false}
            autoComplete="off"
          />
          {voice.state === "listening" && <Meter level={voice.level} />}
          {voice.state === "speaking" && (
            <button type="button" className="btn sm" onClick={hush} title="Échap">
              <VolumeX size={14} /> Couper la voix
            </button>
          )}
          {talk.length > 0 && !busy && !listening && voice.state !== "speaking" && (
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

        {voice.text && <div className="jv-heard">{voice.text}</div>}

        {talk.length === 0 && !busy && !listening && (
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
                {(x.answer || x.error) && (
                  <Reply
                    key={x.answer?.by}
                    x={x}
                    last={i === talk.length - 1}
                    onConfirm={(id) => confirm(x, id)}
                    onDrop={dropCards}
                    onUndo={() => undo(x)}
                    onClaude={claude && !busy && !x.draft && i === talk.length - 1 && x.answer?.by !== "claude" && !isAction(x.answer) ? () => prepare(x) : undefined}
                  />
                )}
                {x.draft && <Consent key={x.draft.id} draft={x.draft} onSend={(c, web) => send(x, c, web)} onDrop={dropDraft} />}
                {(waiting === x.id || (!x.answer && !x.error && !x.draft)) && <div className="jv-step">{step}</div>}
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
