import { CalendarSync, ExternalLink, Link2, RefreshCw, Unlink } from "lucide-react";
import { useEffect, useState } from "react";
import { notify } from "../hooks/data";
import { errorMessage, invoke, isTauri, listen, openExternal } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { GoogleConfig } from "../lib/types";
import { Banner, Confirm } from "./ui";

export function useGoogle() {
  const [cfg, setCfg] = useState<GoogleConfig | null>(null);
  useEffect(() => {
    invoke<GoogleConfig>("google_status").then(setCfg).catch(() => {});
    let off: (() => void) | undefined;
    listen<GoogleConfig>("google://status", (c) => {
      setCfg(c);
      notify("agenda");
    }).then((u) => (off = u));
    return () => off?.();
  }, []);
  return [cfg, setCfg] as const;
}

const since = (iso: string | null) => (iso ? new Date(iso).toLocaleString("fr-FR", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" }) : "—");

/** Connexion de Google Agenda par son adresse secrète iCal (lecture seule, synchronisée toutes les 15 min). */
export function GoogleCalendarConnect() {
  const { toast } = useApp();
  const [cfg, setCfg] = useGoogle();
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [confirm, setConfirm] = useState(false);

  const connect = async () => {
    setBusy(true);
    setErr(null);
    try {
      const c = await invoke<GoogleConfig>("google_connect", { url });
      setCfg(c);
      setUrl("");
      notify("agenda");
      toast(`Google Agenda connecté · ${c.eventCount} événement(s)`, "ok");
    } catch (e) {
      setErr(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  const sync = async () => {
    setBusy(true);
    try {
      const c = await invoke<GoogleConfig>("google_sync");
      setCfg(c);
      notify("agenda");
    } catch (e) {
      toast(errorMessage(e), "err");
    } finally {
      setBusy(false);
    }
  };
  const disconnect = async () => {
    setConfirm(false);
    try {
      await invoke("google_disconnect");
      setCfg({ connected: false, calendarName: null, lastSync: null, eventCount: 0, error: null });
      notify("agenda");
      toast("Google Agenda déconnecté", "ok");
    } catch (e) {
      toast(errorMessage(e), "err");
    }
  };

  if (cfg?.connected) {
    return (
      <div>
        <div className="row" style={{ gap: 10, marginBottom: 8 }}>
          <span className="badge ok live">
            <span className="dot" /> Connecté
          </span>
          <span className="ellipsis" style={{ fontWeight: 560, fontSize: "0.88rem" }}>
            {cfg.calendarName ?? "Google Agenda"}
          </span>
        </div>
        <div className="faint" style={{ fontSize: "0.78rem", lineHeight: 1.5 }}>
          {cfg.eventCount} événement(s) · synchronisé le {since(cfg.lastSync)}
          <br />
          Lecture seule : modifiez ces événements dans Google Agenda.
        </div>
        {cfg.error && (
          <div style={{ marginTop: 8 }}>
            <Banner kind="err">{cfg.error}</Banner>
          </div>
        )}
        <div className="row" style={{ marginTop: 10 }}>
          <button className="btn sm" onClick={sync} disabled={busy}>
            <RefreshCw size={13} className={busy ? "spin" : ""} /> Synchroniser
          </button>
          <button className="btn sm ghost danger" onClick={() => setConfirm(true)}>
            <Unlink size={13} /> Déconnecter
          </button>
        </div>
        <Confirm open={confirm} text="Déconnecter Google Agenda ? Les événements Google disparaîtront de Pulse (rien n'est supprimé dans Google)." onCancel={() => setConfirm(false)} onConfirm={disconnect} />
      </div>
    );
  }

  return (
    <div>
      <ol style={{ margin: "0 0 0.7rem", paddingLeft: "1.1rem", fontSize: "0.79rem", lineHeight: 1.6, color: "var(--text-2)" }}>
        <li>
          Ouvrez les <a className="link" onClick={() => openExternal("https://calendar.google.com/calendar/r/settings")}>paramètres de Google Agenda <ExternalLink size={10} /></a> et cliquez sur votre agenda à gauche.
        </li>
        <li>Section « Intégrer l'agenda » : copiez l'<strong>adresse secrète au format iCal</strong>.</li>
        <li>Collez-la ci-dessous.</li>
      </ol>
      <div className="row" style={{ flexWrap: "wrap" }}>
        <input className="input" style={{ flex: "1 1 180px", minWidth: 0, height: "2.2rem" }} placeholder="https://calendar.google.com/calendar/ical/…/basic.ics" value={url} onChange={(e) => setUrl(e.target.value)} spellCheck={false} onKeyDown={(e) => e.key === "Enter" && url && connect()} />
        <button className="btn sm primary" onClick={connect} disabled={busy || !url || !isTauri}>
          {busy ? <RefreshCw size={13} className="spin" /> : <Link2 size={13} />} Connecter
        </button>
      </div>
      {err && (
        <div style={{ marginTop: 8 }}>
          <Banner kind="err">{err}</Banner>
        </div>
      )}
      <div className="faint row" style={{ fontSize: "0.72rem", marginTop: 8, gap: 6 }}>
        <CalendarSync size={12} /> Synchronisation automatique toutes les 15 min · adresse chiffrée dans Windows
      </div>
    </div>
  );
}
