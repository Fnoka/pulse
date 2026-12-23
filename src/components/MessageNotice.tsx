import { AnimatePresence, motion } from "framer-motion";
import { Check, Reply, Send, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { invoke } from "../lib/ipc";
import { person, sentAt, useFriends } from "../lib/friends";
import { useApp } from "../lib/store";
import type { FriendMessage } from "../lib/types";

/**
 * « Vous avez reçu un message » : en haut de Pulse, dès l'ouverture, jusqu'à ce qu'il soit lu.
 * La croix le range sans le marquer comme lu : la pastille reste, et il revient au prochain lancement.
 */
export function MessageNotice() {
  const { fail, toast, setPage } = useApp();
  const page = useApp((s) => s.page);
  const from = useFriends((s) => person(s.status));
  const [list, setList] = useState<FriendMessage[]>([]);
  const [hidden, setHidden] = useState("");
  const [answer, setAnswer] = useState<string | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const unread = from?.unread ?? 0;

  useEffect(() => {
    if (!from || !unread) return setList([]);
    let live = true;
    invoke<FriendMessage[]>("friends_messages", { id: from.id })
      .then((l) => live && setList((l ?? []).filter((m) => !m.mine && !m.seen)))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [from?.id, unread, from?.at]);
  useEffect(() => {
    if (answer !== null) field.current?.focus();
  }, [answer !== null]);

  const asking = from?.state === "asking";
  const last = asking ? `demande ${from.id}` : list[list.length - 1]?.id;
  const open = !!from && !!last && last !== hidden && page !== "friends";

  const read = async () => {
    if (!from) return;
    await invoke("friends_read", { id: from.id }).catch(fail);
    setAnswer(null);
  };
  const send = async () => {
    const text = answer?.trim();
    if (!from || !text) return;
    try {
      await invoke("friends_send", { id: from.id, text });
      await read();
      toast(`Réponse envoyée à ${from.name}`, "ok");
    } catch (e) {
      fail(e);
    }
  };

  return (
    <AnimatePresence>
      {open && (
        <motion.section
          className="glass notice"
          role="alertdialog"
          aria-label={asking ? "Demande à confirmer" : "Vous avez reçu un message"}
          initial={{ opacity: 0, y: -40, scale: 0.97 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: -30, scale: 0.98 }}
          transition={{ duration: 0.45, ease: [0.22, 1, 0.36, 1] }}
        >
          <header>
            <span className="fr-face">{from.name.charAt(0).toUpperCase()}</span>
            <div>
              <strong>{asking ? "Relier vos deux Pulse ?" : list.length > 1 ? `Vous avez reçu ${list.length} messages` : "Vous avez reçu un message"}</strong>
              <span className="faint ellipsis" style={{ fontSize: "0.82rem" }}>{asking ? `${from.name} a tapé votre code` : list.length > 1 ? `De ${from.name}` : `De ${from.name}, ${sentAt(list[0].at)}`}</span>
            </div>
            <button className="btn ghost sm icon-btn" onClick={() => setHidden(last)} aria-label="Plus tard"><X size={16} /></button>
          </header>
          {!asking && (
            <div className="notice-text">
              {list.map((m) => (
                <p key={m.id}>
                  {list.length > 1 && <small>{sentAt(m.at).replace(/^./, (c) => c.toUpperCase())}</small>}
                  {m.text}
                </p>
              ))}
            </div>
          )}
          {asking ? (
            <footer>
              <button className="btn primary" onClick={() => setPage("friends")}>Voir</button>
            </footer>
          ) : answer === null ? (
            <footer>
              <button className="btn" onClick={() => setAnswer("")}><Reply size={15} /> Répondre</button>
              <button className="btn primary" onClick={read}><Check size={15} /> J'ai lu</button>
            </footer>
          ) : (
            <form className="fr-write" onSubmit={(e) => { e.preventDefault(); send(); }}>
              <textarea
                ref={field}
                className="input"
                rows={1}
                maxLength={2000}
                value={answer}
                onChange={(e) => setAnswer(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") setAnswer(null);
                  if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                    e.preventDefault();
                    send();
                  }
                }}
                placeholder={`Répondre à ${from.name}`}
                aria-label={`Réponse pour ${from.name}`}
              />
              <button className="btn primary icon-btn" disabled={!answer.trim()} aria-label="Envoyer"><Send size={16} /></button>
            </form>
          )}
        </motion.section>
      )}
    </AnimatePresence>
  );
}
