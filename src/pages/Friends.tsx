import { Check, CheckCheck, Clock, Copy, Lock, MessagesSquare, Send, Settings2, TriangleAlert, Users, X } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Confirm, Glass, Modal, Switch } from "../components/ui";
import { invoke, listen } from "../lib/ipc";
import { person, useFriends } from "../lib/friends";
import { useApp } from "../lib/store";
import type { Friend, FriendMessage, FriendsStatus } from "../lib/types";

const MAX = 2000;
const day = (t: number) => {
  const d = new Date(t);
  const today = new Date();
  const days = Math.round((new Date(today.toDateString()).getTime() - new Date(d.toDateString()).getTime()) / 86_400_000);
  if (days === 0) return "Aujourd'hui";
  if (days === 1) return "Hier";
  const s = d.toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long", year: d.getFullYear() === today.getFullYear() ? undefined : "numeric" });
  return s.charAt(0).toUpperCase() + s.slice(1);
};
const hour = (t: number) => new Date(t).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });

/** Première visite : rien n'est connecté tant qu'un nom n'est pas choisi. */
function Welcome({ status }: { status: FriendsStatus }) {
  const { fail } = useApp();
  const known = useApp((s) => s.ui.userName);
  const [name, setName] = useState(known);
  const [busy, setBusy] = useState(false);
  const go = async () => {
    setBusy(true);
    await invoke("friends_configure", { name, aloud: false }).catch(fail);
    await useFriends.getState().load();
    setBusy(false);
  };
  return (
    <Glass>
      <div className="fr-welcome">
        <MessagesSquare size={34} />
        <h2>Relier deux Pulse</h2>
        <p>Laissez un message à l'autre personne : il s'affiche en haut de son Pulse, tout de suite ou dès qu'elle l'ouvrira.</p>
        <ul>
          <li><Lock size={14} /> Les messages sont chiffrés entre vos deux PC : le serveur ne peut pas les lire.</li>
          <li><Users size={14} /> Vous êtes deux, et personne d'autre ne peut vous écrire.</li>
          <li><Check size={14} /> Vos finances, votre agenda et votre PC ne sont jamais partagés.</li>
        </ul>
        {status.available ? (
          <form className="row" onSubmit={(e) => { e.preventDefault(); if (name.trim()) go(); }}>
            <input className="input" value={name} onChange={(e) => setName(e.target.value)} maxLength={30} placeholder="Votre nom" aria-label="Le nom que verra l'autre personne" />
            <button className="btn primary" disabled={!name.trim() || busy}>{busy ? "Un instant…" : "Commencer"}</button>
          </form>
        ) : (
          <div className="faint">Le serveur des messages n'est pas encore ouvert.</div>
        )}
      </div>
    </Glass>
  );
}

/** Un code à donner d'un côté, à taper de l'autre. */
function Pair({ status }: { status: FriendsStatus }) {
  const { fail, toast } = useApp();
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const mine = status.invites[0]?.code;
  const run = async (job: () => Promise<unknown>) => {
    setBusy(true);
    await job().catch(fail);
    setBusy(false);
  };
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(mine);
      toast("Code copié", "ok");
    } catch {
      toast("Sélectionnez le code, puis Ctrl + C", "info");
    }
  };
  return (
    <div className="fr-pair">
      <Glass>
        <div className="fr-codes">
          <h3>Sur un des deux PC</h3>
          <p className="muted">Créez un code et envoyez-le à l'autre personne. Il sert une seule fois, pendant 24 heures.</p>
          {mine ? (
            <div className="fr-code">
              <span className="num">{mine}</span>
              <button className="btn sm" onClick={copy}><Copy size={13} /> Copier</button>
              <button className="btn ghost sm icon-btn" aria-label="Annuler ce code" disabled={busy} onClick={() => run(() => invoke("friends_uninvite", { code: mine }))}><X size={14} /></button>
            </div>
          ) : (
            <button className="btn primary" disabled={busy || !status.online} onClick={() => run(() => invoke("friends_invite"))}>Créer un code</button>
          )}
        </div>
      </Glass>
      <Glass delay={0.04}>
        <form className="fr-codes" onSubmit={(e) => { e.preventDefault(); if (code.trim()) run(() => invoke("friends_join", { code })); }}>
          <h3>Sur l'autre PC</h3>
          <p className="muted">Tapez ou collez le code reçu. Le premier PC devra ensuite confirmer.</p>
          <input className="input num" autoComplete="off" spellCheck={false} value={code} onChange={(e) => setCode(e.target.value.toUpperCase())} placeholder="ABCD-EFGH-JKMN-PQRS" aria-label="Code reçu" />
          <button className="btn primary" disabled={busy || !code.trim() || !status.online}>{busy ? "Vérification…" : "Relier"}</button>
        </form>
      </Glass>
    </div>
  );
}

function Options({ open, onClose, status }: { open: boolean; onClose: () => void; status: FriendsStatus }) {
  const { fail, toast } = useApp();
  const [name, setName] = useState(status.config.name);
  const [quit, setQuit] = useState(false);
  useEffect(() => {
    if (open) setName(status.config.name);
  }, [open, status.config.name]);
  const save = (n: string, aloud: boolean) => invoke("friends_configure", { name: n, aloud }).then(() => useFriends.getState().load()).catch(fail);
  const leave = async () => {
    setQuit(false);
    try {
      await invoke("friends_quit");
      await useFriends.getState().load();
      toast("Messages arrêtés et effacés", "ok");
      onClose();
    } catch (e) {
      fail(e);
    }
  };
  return (
    <>
      <Modal open={open && !quit} onClose={onClose} title="Réglages des messages" width={460}>
        <div className="field">
          <label htmlFor="fr-name">Votre nom</label>
          <form className="row" onSubmit={(e) => { e.preventDefault(); if (name.trim()) save(name, status.config.aloud).then(() => toast("Il sera visible avec votre prochain message", "ok")); }}>
            <input id="fr-name" className="input" style={{ flex: 1 }} value={name} maxLength={30} onChange={(e) => setName(e.target.value)} />
            <button className="btn" disabled={!name.trim() || name.trim() === status.config.name}>Changer</button>
          </form>
        </div>
        <div className="row" style={{ justifyContent: "space-between", gap: 14, margin: "1rem 0" }}>
          <div>
            <div style={{ fontWeight: 540 }}>Jarvis peut lire mes messages à voix haute</div>
            <div className="faint" style={{ fontSize: "0.78rem", lineHeight: 1.45, marginTop: 2 }}>Leur texte part alors chez ElevenLabs. Sinon, il dit seulement combien vous en avez.</div>
          </div>
          <Switch on={status.config.aloud} onChange={(v) => save(status.config.name, v)} label="Lire les messages à voix haute" />
        </div>
        <button className="btn danger" onClick={() => setQuit(true)}>Arrêter et tout effacer</button>
      </Modal>
      <Confirm open={quit} text="Effacer la conversation et délier les deux Pulse, ici et sur le serveur ? Il faudra un nouveau code pour les relier." onCancel={() => setQuit(false)} onConfirm={leave} />
    </>
  );
}

const STATES = {
  waiting: { icon: Clock, label: "Partira dès que possible" },
  sent: { icon: Check, label: "Envoyé" },
  delivered: { icon: CheckCheck, label: "Arrivé sur son PC" },
  failed: { icon: TriangleAlert, label: "Pas envoyé" },
};

function Talk({ friend }: { friend: Friend }) {
  const { fail } = useApp();
  const [list, setList] = useState<FriendMessage[] | null>(null);
  const [text, setText] = useState("");
  const [remove, setRemove] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const load = useCallback(() => invoke<FriendMessage[]>("friends_messages", { id: friend.id }).then((l) => setList(l ?? [])).catch(fail), [friend.id, fail]);

  useEffect(() => {
    setList(null);
    setText("");
    load();
    const off = listen("friends://changed", load);
    return () => {
      off.then((f) => f());
    };
  }, [load]);

  // Lus quand la conversation est à l'écran, et la fenêtre devant.
  useEffect(() => {
    const see = () => document.hasFocus() && invoke("friends_viewing", { id: friend.id }).catch(() => {});
    see();
    window.addEventListener("focus", see);
    return () => {
      window.removeEventListener("focus", see);
      invoke("friends_viewing", { id: null }).catch(() => {});
    };
  }, [friend.id]);

  // Prêt à écrire dès l'ouverture, et dès que l'amitié est confirmée.
  useEffect(() => {
    field.current?.focus();
  }, [friend.id, friend.state]);

  const count = list?.length ?? 0;
  useLayoutEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [count, friend.id]);

  const send = async () => {
    const t = text.trim();
    if (!t) return;
    setText("");
    try {
      await invoke("friends_send", { id: friend.id, text: t });
      load();
    } catch (e) {
      setText(t);
      fail(e);
    }
  };
  const answer = (accept: boolean) => invoke("friends_answer", { id: friend.id, accept }).catch(fail);

  return (
    <>
      <div className="fr-head">
        <span className="fr-face">{friend.name.charAt(0).toUpperCase()}</span>
        <strong className="ellipsis">{friend.name}</strong>
        {friend.state !== "asking" && <button className="btn ghost sm" onClick={() => setRemove(true)}>{friend.state === "gone" ? "Effacer et relier à nouveau" : friend.state === "friend" ? "Délier" : "Annuler"}</button>}
      </div>
      <div className="fr-messages" ref={box}>
        {friend.state === "asking" && (
          <div className="fr-ask">
            <div><strong>{friend.name}</strong> a tapé votre code et veut relier son Pulse au vôtre.</div>
            <div className="row">
              <button className="btn sm" onClick={() => answer(false)}>Refuser</button>
              <button className="btn sm primary" onClick={() => answer(true)}><Check size={13} /> Accepter</button>
            </div>
          </div>
        )}
        {friend.state === "waiting" && <div className="fr-note">{friend.name} doit maintenant confirmer dans son Pulse.</div>}
        {friend.state === "friend" && list?.length === 0 && <div className="fr-note"><Lock size={13} /> Seuls {friend.name} et vous pouvez lire ces messages.</div>}
        {list?.map((m, i) => {
          const before = list[i - 1];
          const newDay = !before || new Date(before.at).toDateString() !== new Date(m.at).toDateString();
          const follows = !newDay && before.mine === m.mine && m.at - before.at < 5 * 60_000;
          const S = STATES[m.state];
          return (
            <div key={(m.mine ? "a" : "b") + m.id}>
              {newDay && <div className="fr-day">{day(m.at)}</div>}
              <div className={`fr-line ${m.mine ? "mine" : ""} ${follows ? "follows" : ""}`}>
                <div className="fr-bubble">{m.text}</div>
                <span className="fr-time num" title={m.mine ? S.label : undefined}>
                  {hour(m.at)} {m.mine && <S.icon size={12} aria-label={S.label} style={{ color: m.state === "failed" ? "var(--neg)" : m.state === "delivered" ? "var(--accent)" : undefined }} />}
                </span>
              </div>
            </div>
          );
        })}
        {friend.state === "gone" && <div className="fr-note">Vos deux Pulse ne sont plus reliés.</div>}
      </div>
      {friend.state === "friend" && (
        <form className="fr-write" onSubmit={(e) => { e.preventDefault(); send(); }}>
          <textarea
            ref={field}
            className="input"
            rows={1}
            maxLength={MAX}
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                send();
              }
            }}
            placeholder={`Écrire à ${friend.name}`}
            aria-label={`Message pour ${friend.name}`}
          />
          <button className="btn primary icon-btn" disabled={!text.trim()} aria-label="Envoyer"><Send size={16} /></button>
        </form>
      )}
      <Confirm
        open={remove}
        text={friend.state === "gone" ? `Effacer la conversation avec ${friend.name} ?` : `Délier votre Pulse de celui de ${friend.name} ? La conversation sera effacée de ce PC.`}
        onCancel={() => setRemove(false)}
        onConfirm={() => {
          setRemove(false);
          invoke("friends_remove", { id: friend.id }).catch(fail);
        }}
      />
    </>
  );
}

export default function Friends() {
  const status = useFriends((s) => s.status);
  const [options, setOptions] = useState(false);
  if (!status) return null;
  const on = status.config.enabled;
  const other = person(status);

  return (
    <div>
      <div className="page-head">
        <div>
          <h1>Messages</h1>
          <div className="sub">
            {!on ? "Entre vos deux Pulse" : status.online ? <><i className="fr-dot on" /> Connecté</> : <><i className="fr-dot" /> Hors ligne : vos messages partiront dès que possible</>}
          </div>
        </div>
        {on && <button className="btn icon-btn" onClick={() => setOptions(true)} aria-label="Réglages des messages"><Settings2 size={16} /></button>}
      </div>
      {!on ? (
        <Welcome status={status} />
      ) : other ? (
        <Glass>
          <div className="fr-talk"><Talk key={other.id} friend={other} /></div>
        </Glass>
      ) : (
        <Pair status={status} />
      )}
      <Options open={options} onClose={() => setOptions(false)} status={status} />
    </div>
  );
}
