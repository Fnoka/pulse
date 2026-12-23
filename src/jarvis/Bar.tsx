import { Activity, ArrowUp, AudioLines, ChevronDown, ExternalLink, Eraser, Mic, Phone, Sparkles, Square, TriangleAlert, VolumeX, X } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { errorMessage, invoke, listen, openExternal } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { ClaudeDraft, JarvisAnswer, JarvisBlock } from "../lib/types";
import { ActionCards, UndoButton } from "./Actions";
import { CallControls, CallPill, type CallState } from "./CallPill";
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

/** Bloc des messages reçus, écrit par Pulse. */
const MESSAGES = "Messages non lus";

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
  // Sans IA pour les résumer, les notes d'un jeu sont la réponse : elles s'affichent d'emblée.
  const [open, setOpen] = useState(() => !!a && last && a.by === "pulse" && a.blocks.some((b) => b.excerpt || b.title === MESSAGES));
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
              Détails
            </button>
          )}
          {onClaude && (
            <button className={a.suggest ? "btn sm primary" : "jv-toggle"} onClick={onClaude} aria-label="Demander à Claude">
              <Sparkles size={13} /> {a.suggest ? "Demander à Claude" : "Claude"}
            </button>
          )}
        </div>
      )}
      {open && useful.map((b, i) => <Data key={i} block={b} />)}
    </div>
  );
}

/** Réponse à un ordre, et non à une question : Claude n'a rien à y ajouter. Les messages reçus ne le regardent pas. */
const isAction = (a?: JarvisAnswer) => !!a && a.by === "pulse" && !a.suggest && (a.blocks.length === 0 || a.blocks[0].title === MESSAGES);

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
  if (a.aloud) return a.aloud;
  // La phrase dit déjà tout ce qui va changer : on peut répondre « oui » sans regarder l'écran.
  if (a.actions.length) return a.actions.some((c) => c.danger) && !a.exclusive ? `${a.text} Il me faut un clic.` : a.text;
  return a.suggest && claude && !a.text.includes("Claude") ? `${a.text} Claude saura peut-être, d'un clic.` : a.text;
}

/** Question comprise. `follows` : dite dans la foulée de la précédente, avant toute réponse. */
interface Heard {
  text: string;
  follows: boolean;
}

const LINK = /^(à|au|aux|avec|ce|cet|cette|ces|dans|de|des|du|d['’]|en|entre|est|et|hier|demain|il|elle|je|j['’]|l['’]|la|le|les|ma|mes|mon|ou|par|pour|puis|que|qu['’]|qui|sans|si|sur|un|une|vers|votre|vos|plutôt|mais)(?=[\s'’\p{L}]|$)/iu;
/** « Combien j'ai dépensé. » puis « En restaurants ? » : une seule question, coupée par une pause. */
const join = (a: string, b: string) => `${a.replace(/[\s.,!?…]+$/, "")} ${LINK.test(b) ? b.charAt(0).toLowerCase() + b.slice(1) : b}`;

/** En appel, la barre se range d'elle-même après ce délai sans rien de nouveau. */
const TUCK_AFTER = 7_000;
/** En appel, « je ne sais pas faire » n'est dit qu'une fois dans ce délai : on parle peut-être à quelqu'un d'autre. */
const LOST_EVERY = 90_000;

export function Bar() {
  const load = useApp((s) => s.load);
  const [text, setText] = useState("");
  const [talk, setTalk] = useState<Exchange[]>([]);
  const [step, setStep] = useState<string | null>(null);
  const [game, setGame] = useState<string | null>(null);
  const [claude, setClaude] = useState(false);
  /** Voix : écoute en cours, compréhension, lecture, ou message à afficher. */
  const [voice, setVoice] = useState<{ state: "listening" | "understanding" | "speaking" | "error" | "idle"; level: number; text?: string }>({ state: "idle", level: 0 });
  /** Question entendue, peut-être pendant qu'une autre était en cours. */
  const [queued, setQueued] = useState<Heard | null>(null);
  /** Appel en cours, et barre réduite en pastille. */
  const [call, setCall] = useState<CallState | null>(null);
  const [pill, setPill] = useState(false);
  /** Dernière question posée : `done` si un ordre a déjà été exécuté. */
  const last = useRef<{ id: number; question: string; done: boolean } | null>(null);
  const inCall = useRef(false);
  inCall.current = !!call;
  const lostAt = useRef(0);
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
    invoke<Heard | null>("voice_take").then((q) => q && setQueued(q)).catch(() => {});
  }, []);

  useEffect(() => {
    refresh();
    take();
    invoke<CallState | null>("voice_call_state").then(setCall).catch(() => {});
    const offs = [
      listen<{ call: CallState | null; error: string | null }>("voice://call", ({ call, error }) => {
        setCall(call);
        if (call) return;
        // Raccroché : la pastille disparaît. Une panne, elle, doit s'afficher.
        setVoice(error ? { state: "error", level: 0, text: error } : { state: "idle", level: 0 });
        setPill((p) => {
          if (p && !error) invoke("jarvis_hide").catch(() => {});
          return false;
        });
        // La barre dépliée laisse le temps de lire, puis se retire si on ne s'en sert pas.
        if (!error) window.setTimeout(() => !inCall.current && invoke("jarvis_rest").catch(() => {}), 2500);
      }),
      listen("jarvis://tuck", () => {
        flushSync(() => setPill(true));
        invoke("jarvis_resize", { height: 0, pill: true }).catch(() => {});
      }),
      listen<{ state: string; detail: unknown }>("voice://state", ({ state, detail }) => {
        // En appel, le micro reste ouvert : un message affiché ne doit pas disparaître aussitôt.
        if (state === "listening") setVoice((v) => ({ state, level: Number(detail) || 0, text: inCall.current ? v.text : undefined }));
        else if (state === "understanding" || state === "speaking") setVoice({ state, level: 0 });
        else if (state === "error") setVoice({ state, level: 0, text: String(detail) });
        else setVoice({ state: "idle", level: 0 });
        if (state === "heard") take();
      }),
      listen<{ fresh: boolean; voice?: boolean }>("jarvis://opened", ({ fresh, voice }) => {
        if (fresh) setTalk([]);
        if (!voice) {
          setVoice((v) => (v.state === "error" ? { state: "idle", level: 0 } : v));
          setPill(false);
        }
        refresh();
      }),
      listen<string>("jarvis://changed", (t) => t === "ui" && load()),
      listen<string>("jarvis://step", (s) => setStep((cur) => (cur == null ? cur : s))),
    ];
    return () => offs.forEach((o) => o.then((off) => off()));
  }, [refresh, take, load]);

  // La fenêtre suit la hauteur du contenu.
  const small = pill && !!call;
  useLayoutEffect(() => {
    const el = panel.current;
    if (small) invoke("jarvis_resize", { height: 0, pill: true }).catch(() => {});
    if (!el || small) return;
    const send = () => invoke("jarvis_resize", { height: Math.ceil(el.offsetHeight) + 32, pill: false }).catch(() => {});
    send();
    const ro = new ResizeObserver(send);
    ro.observe(el);
    return () => ro.disconnect();
  }, [small]);

  useEffect(() => {
    // Début de la dernière réponse (ou de la demande d'accord) visible, même si elle est longue.
    const turn = scroll.current?.querySelector(".jv-turn:last-child");
    (turn?.querySelector(".jv-consent") ?? turn)?.scrollIntoView({ block: "start" });
  }, [talk, small]);
  // La fenêtre change de taille sous la souris : elle a pu la quitter sans que rien ne le dise.
  useEffect(() => setHovered(false), [small]);

  const patch = (id: number, p: Partial<Exchange>) => setTalk((t) => t.map((x) => (x.id === id ? { ...x, ...p } : x)));
  const pending = talk.find((x) => x.draft);
  const cards = talk.find((x) => x.answer?.actions.length);

  /** Remplace la réponse affichée ; seule la dernière action reste annulable. */
  const settle = (id: number, text: string, undo: string | null) =>
    setTalk((t) => t.map((x) => (x.answer ? { ...x, error: x.id === id ? undefined : x.error, answer: { ...x.answer, ...(x.id === id ? { text, actions: [], note: null } : {}), undo: x.id === id ? undo : null } } : x)));

  const dropCards = () => {
    if (!cards) return;
    settle(cards.id, "D'accord, je ne touche à rien.", null);
    invoke("jarvis_action_drop").catch(() => {});
    input.current?.focus();
  };
  const confirm = async (x: Exchange, id?: string) => {
    if (busy) return;
    hush();
    try {
      const r = await invoke<{ text: string; undo: string | null }>("jarvis_action_confirm", { id: id ?? null });
      settle(x.id, r.text, r.undo);
      if (last.current?.id === x.id) last.current.done = true;
      if (x.voice || call) say(r.text);
    } catch (e) {
      settle(x.id, "Je n'ai rien changé.", null);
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
      if ((x.voice || call) && r) say(r.answer ? r.answer.text : "Claude veut une donnée de plus, regardez l'écran.");
    } catch (e) {
      patch(x.id, { error: errorMessage(e) });
    } finally {
      setStep(null);
      setWaiting(null);
      input.current?.focus();
    }
  };

  /** Lecture à voix haute ; une erreur s'affiche sans gêner la réponse écrite. */
  const say = (t: string) =>
    invoke("voice_speak", { text: t }).catch((e) => {
      setVoice({ state: "error", level: 0, text: errorMessage(e) });
      setPill(false);
    });
  const hush = () => {
    if (voice.state === "speaking") invoke("voice_stop").catch(() => {});
  };

  const ask = async (q: string, spoken = false) => {
    const question = q.trim();
    if (!question || busy) return;
    const id = nextId.current++;
    // En appel, une question tapée reçoit aussi une réponse à voix haute.
    const loud = spoken || !!call;
    last.current = { id, question, done: false };
    setText("");
    dropDraft();
    if (!spoken) hush();
    setVoice((v) => (v.state === "speaking" ? v : { state: "idle", level: 0 }));
    // Les fiches encore affichées ne valent plus que pour cette réponse.
    setTalk((t) => [...t.slice(-5).map((x) => (x.answer?.actions.length ? { ...x, answer: { ...x.answer, actions: [] } } : x)), { id, question, voice: loud }]);
    setStep("Un instant…");
    const finish = (p: Partial<Exchange> | null) => (p ? patch(id, p) : setTalk((t) => t.filter((x) => x.id !== id)));
    try {
      const answer = await invoke<JarvisAnswer | null>("jarvis_ask", { question });
      if (answer?.lost && call && spoken) {
        const again = Date.now() - lostAt.current < LOST_EVERY;
        lostAt.current = Date.now();
        if (again) return finish(null);
      }
      finish(answer ? { answer } : null);
      if (answer) setPill(false);
      // Un clic est nécessaire : la barre se montre, même par-dessus un jeu.
      if (call && answer?.actions.some((c) => c.danger || answer.exclusive)) invoke("jarvis_reveal").catch(() => {});
      if (answer && last.current?.id === id) last.current.done = !!answer.done;
      if (!answer) {
        if (!spoken) setText(question);
      } else if (loud) {
        const said = say(aloud(answer, claude));
        // « Au revoir » : on raccroche une fois la politesse rendue.
        if (answer.hangUp) said.then(() => invoke("voice_call_stop")).catch(() => {});
      }
    } catch (e) {
      finish({ error: errorMessage(e) });
      setPill(false);
      if (loud) say("Petit souci, regardez l'écran.");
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
    const before = last.current;
    if (queued.follows && before && !before.done) {
      // La phrase continuait : on reprend la question en entier.
      setTalk((t) => t.filter((x) => x.id !== before.id));
      ask(join(before.question, queued.text), true);
    } else ask(queued.text, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [queued, busy]);

  // Affichée pour la voix, donc sans la main : la barre se retire seule une fois l'échange fini.
  useEffect(() => {
    // En appel, il écoute sans arrêt : seule sa voix retient la barre.
    if (busy || pending || cards || hovered || small || (call ? voice.state === "speaking" : voice.state !== "idle" && voice.state !== "error")) return;
    const id = window.setTimeout(() => invoke("jarvis_rest").catch(() => {}), call ? TUCK_AFTER : 12_000);
    return () => window.clearTimeout(id);
  }, [busy, pending, cards, hovered, voice.state, talk, small, !!call]);

  const startCall = async () => {
    setVoice({ state: "idle", level: 0 });
    try {
      await invoke("voice_call_start");
    } catch (e) {
      setVoice({ state: "error", level: 0, text: errorMessage(e) });
    }
    input.current?.focus();
  };
  /** La croix ferme tout, micro compris. */
  const close = () => {
    hush();
    if (busy) invoke("jarvis_cancel").catch(() => {});
    if (call) invoke("voice_call_stop").catch(() => {});
    invoke("jarvis_hide").catch(() => {});
  };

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
      else invoke(busy ? "jarvis_cancel" : call ? "jarvis_tuck" : "jarvis_hide").catch(() => {});
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [busy, pending, cards, voice.state, !!call]);

  const listening = !call && (voice.state === "listening" || voice.state === "understanding");
  const speaking = voice.state === "speaking";
  const status = !call
    ? voice.state === "listening" ? "Je vous écoute…" : voice.state === "understanding" ? "Je comprends…" : game ? `Une question pendant ${game} ?` : "Demandez à Jarvis…"
    : !call.live ? "Connexion…" : busy ? "Un instant…" : speaking ? "Jarvis parle…" : call.muted ? "Micro coupé" : "Je vous écoute…";
  const meter = voice.state === "listening" && !busy && !call?.muted && <Meter level={voice.level} />;

  if (small)
    return (
      <div className="jv-wrap">
        <CallPill call={call} status={status} active={busy || speaking}>{meter}</CallPill>
      </div>
    );

  return (
    <div className="jv-wrap" onMouseMove={() => setHovered(true)} onMouseLeave={() => setHovered(false)}>
      <div className="jv" ref={panel}>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            ask(text);
          }}
        >
          <span className={`jv-logo ${busy || voice.state === "understanding" || (call && speaking) ? "busy" : ""}`}>
            {call ? <AudioLines size={19} strokeWidth={2.3} /> : voice.state === "listening" ? <Mic size={19} strokeWidth={2.3} /> : <Activity size={19} strokeWidth={2.3} />}
          </span>
          <input
            ref={input}
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={status}
            aria-label="Question pour Jarvis"
            maxLength={500}
            spellCheck={false}
            autoComplete="off"
          />
          {meter}
          {speaking && (
            <button type="button" className="btn sm" onClick={hush} title="Échap">
              <VolumeX size={14} /> Couper la voix
            </button>
          )}
          {talk.length > 0 && !busy && !listening && !call && !speaking && (
            <button type="button" className="btn ghost sm icon-btn" onClick={reset} aria-label="Nouvelle conversation" title="Nouvelle conversation">
              <Eraser size={15} />
            </button>
          )}
          {busy ? (
            <button type="button" className="btn sm icon-btn" onClick={() => invoke("jarvis_cancel").catch(() => {})} aria-label="Arrêter">
              <Square size={12} fill="currentColor" />
            </button>
          ) : text.trim() || listening ? (
            <button type="submit" className="btn primary sm icon-btn" disabled={!text.trim()} aria-label="Envoyer">
              <ArrowUp size={15} />
            </button>
          ) : (
            !call && (
              <button type="button" className="btn primary sm icon-btn" onClick={startCall} aria-label="Appeler Jarvis" title="Appeler Jarvis">
                <Phone size={14} />
              </button>
            )
          )}
          {call && <CallControls call={call} />}
          <button type="button" className="btn ghost sm icon-btn jv-close" onClick={close} aria-label="Fermer" title={call ? "Raccrocher et fermer" : "Fermer"}>
            <X size={16} />
          </button>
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
