import { Sparkles } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { invoke } from "../lib/ipc";
import { useFriends, waitingFor } from "../lib/friends";
import { since, useNews, type Release } from "../lib/news";
import { useLive } from "../lib/store";
import { Modal } from "./ui";

const SEEN = "app.newsSeen";
const day = (d: string) => new Date(`${d}T12:00`).toLocaleDateString("fr-FR", { day: "numeric", month: "long", year: "numeric" });

/** Nouveautés, une fois après chaque mise à jour, ou à la demande depuis les Paramètres. */
export function WhatsNew({ ready }: { ready: boolean }) {
  const { shown, show } = useNews();
  const current = useLive((s) => s.update?.currentVersion);
  const messages = useFriends((s) => waitingFor(s.status));
  const [fresh, setFresh] = useState<Release[]>([]);
  const asked = useRef(false);

  useEffect(() => {
    if (!current || asked.current) return;
    asked.current = true;
    invoke<string | null>("settings_get", { key: SEEN })
      .then((seen) => seen && setFresh(since(seen, current)))
      .catch(() => {});
  }, [current]);

  // Un message reçu passe en premier.
  useEffect(() => {
    if (!ready || !fresh.length || messages || shown) return;
    const id = window.setTimeout(() => {
      show(fresh);
      setFresh([]);
      invoke("settings_set", { key: SEEN, value: current }).catch(() => {});
    }, 700);
    return () => window.clearTimeout(id);
  }, [ready, fresh, messages, shown, show, current]);

  // La fenêtre se referme avec son contenu encore affiché.
  const last = useRef<Release[]>([]);
  if (shown) last.current = shown;
  const list = last.current;
  return (
    <Modal open={!!shown} onClose={() => show(null)} title={<span className="row" style={{ gap: 9 }}><Sparkles size={17} style={{ color: "var(--accent)" }} /> {list.length > 1 ? "Nouveautés de Pulse" : `Nouveautés de la ${list[0]?.version}`}</span>} width={600}>
      <div className="news">
        {list.map((r) => (
          <section key={r.version}>
            <h3>
              {r.title}
              <small className="num">{list.length > 1 ? `${r.version}, ${day(r.date)}` : day(r.date)}</small>
            </h3>
            <ul>
              {r.points.map((p) => <li key={p}>{p}</li>)}
            </ul>
          </section>
        ))}
      </div>
      <div className="actions">
        <button className="btn primary" onClick={() => show(null)} autoFocus>Compris</button>
      </div>
    </Modal>
  );
}
