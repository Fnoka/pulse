import { AudioLines, ChevronDown, Mic, MicOff, PhoneOff } from "lucide-react";
import { useEffect, useState } from "react";
import { invoke } from "../lib/ipc";

export interface CallState {
  /** début, en millisecondes */
  since: number;
  /** le micro est ouvert, tout est prêt */
  live: boolean;
  muted: boolean;
}

/** Durée de l'appel : « 2:31 ». */
function Clock({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, []);
  const s = Math.max(0, Math.floor((now - since) / 1000));
  const two = (n: number) => String(n).padStart(2, "0");
  return <span className="jv-clock num">{s >= 3600 ? `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}` : Math.floor(s / 60)}:{two(s % 60)}</span>;
}

/** Durée, micro et raccrocher : les mêmes boutons dans la barre et dans la pastille. */
export function CallControls({ call }: { call: CallState }) {
  return (
    <>
      <Clock since={call.since} />
      <button
        type="button"
        className={`btn sm icon-btn ${call.muted ? "jv-muted" : "ghost"}`}
        onClick={() => invoke("voice_call_mute", { muted: !call.muted }).catch(() => {})}
        aria-label={call.muted ? "Réactiver le micro" : "Couper le micro"}
        title={call.muted ? "Réactiver le micro" : "Couper le micro"}
      >
        {call.muted ? <MicOff size={15} /> : <Mic size={15} />}
      </button>
      <button type="button" className="btn sm icon-btn jv-hang" onClick={() => invoke("voice_call_stop").catch(() => {})} aria-label="Raccrocher" title="Raccrocher">
        <PhoneOff size={15} />
      </button>
    </>
  );
}

/** Appel en cours, barre rangée : une petite pastille en haut de l'écran, à déplacer où l'on veut. */
export function CallPill({ call, status, active, children }: { call: CallState; status: string; active: boolean; children?: React.ReactNode }) {
  return (
    <div className="jv jv-pill" data-tauri-drag-region>
      <span className={`jv-logo ${active ? "busy" : ""}`} data-tauri-drag-region>
        <AudioLines size={17} strokeWidth={2.3} />
      </span>
      <span className="jv-status ellipsis" data-tauri-drag-region>{status}</span>
      {children}
      <button type="button" className="btn ghost sm icon-btn" onClick={() => invoke("jarvis_open").catch(() => {})} aria-label="Agrandir" title="Agrandir">
        <ChevronDown size={15} />
      </button>
      <CallControls call={call} />
    </div>
  );
}
