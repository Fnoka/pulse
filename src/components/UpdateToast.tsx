import { AnimatePresence, motion } from "framer-motion";
import { Download, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { invoke } from "../lib/ipc";
import { useApp, useLive } from "../lib/store";

/** Bandeau discret : téléchargement puis compte à rebours avant l'installation automatique. */
export function UpdateToast() {
  const u = useLive((s) => s.update);
  const fail = useApp((s) => s.fail);
  const [now, setNow] = useState(Date.now());
  const show = !!u && (u.state === "downloading" || u.state === "installing" || (u.state === "ready" && !u.postponed));
  useEffect(() => {
    if (!show) return;
    const id = window.setInterval(() => setNow(Date.now()), 500);
    return () => window.clearInterval(id);
  }, [show]);
  const secs = u?.installAt ? Math.max(0, Math.ceil((u.installAt - now) / 1000)) : null;
  return (
    <AnimatePresence>
      {show && u && (
        <motion.div
          className="glass floating"
          style={{ position: "fixed", left: "50%", top: 52, zIndex: 800, padding: "0.6rem 0.7rem 0.6rem 1rem", borderRadius: 16, display: "flex", alignItems: "center", gap: 12, minWidth: 380, background: "color-mix(in srgb, var(--surface-solid) 85%, transparent)" }}
          initial={{ opacity: 0, y: -16, x: "-50%" }}
          animate={{ opacity: 1, y: 0, x: "-50%" }}
          exit={{ opacity: 0, y: -16, x: "-50%" }}
          transition={{ duration: 0.35, ease: [0.22, 1, 0.36, 1] }}
        >
          {u.state === "downloading" ? <Download size={16} style={{ color: "var(--accent)" }} /> : <RefreshCw size={16} className={u.state === "installing" ? "spin" : ""} style={{ color: "var(--accent)" }} />}
          <div style={{ flex: 1, fontSize: "0.84rem" }}>
            {u.state === "downloading" && (
              <>
                <div>Téléchargement de Pulse {u.availableVersion}…</div>
                <div className="bar" style={{ height: 4, marginTop: 6 }}>
                  <i style={{ width: `${Math.round((u.progress ?? 0) * 100)}%` }} />
                </div>
              </>
            )}
            {u.state === "ready" && (
              <>
                <strong>Pulse {u.availableVersion}</strong> est prêt.{" "}
                <span className="muted">{secs != null && secs > 0 ? `Redémarrage automatique dans ${secs} s.` : "Installation…"}</span>
              </>
            )}
            {u.state === "installing" && <>Installation de Pulse {u.availableVersion}…</>}
          </div>
          {u.state === "ready" && (
            <>
              <button className="btn sm ghost" onClick={() => invoke("updater_postpone").catch(fail)}>
                Plus tard
              </button>
              <button className="btn sm primary" onClick={() => invoke("updater_install_now").catch(fail)}>
                Redémarrer
              </button>
            </>
          )}
        </motion.div>
      )}
    </AnimatePresence>
  );
}
