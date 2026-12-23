import { AudioLines, Download, Mic, Phone, Square, Trash2, Volume2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage, invoke, listen, openExternal } from "../lib/ipc";
import { bytes } from "../lib/format";
import { useApp } from "../lib/store";
import type { VoiceConfig, VoiceStatus } from "../lib/types";
import { Row } from "./JarvisSettings";
import { Banner, CardTitle, Confirm, Glass, Range, Seg, Switch } from "./ui";

const field = { height: "1.95rem", padding: "0 0.6rem", fontSize: "0.8rem" } as const;
/** Réglages de la voix : micro, mot d'activation, et voix ElevenLabs choisie par son identifiant. */
export function VoiceSettings() {
  const { fail, toast } = useApp();
  const [s, setS] = useState<VoiceStatus | null>(null);
  const [install, setInstall] = useState<{ progress: number; unpacking?: boolean } | null>(null);
  const [speaking, setSpeaking] = useState(false);
  const [mic, setMic] = useState<{ level: number } | { ok: boolean; text: string } | null>(null);
  const [speed, setSpeed] = useState(1);
  const [volume, setVolume] = useState(0.9);
  const [remove, setRemove] = useState(false);
  const [key, setKey] = useState("");
  const [voiceId, setVoiceId] = useState("");
  const [saving, setSaving] = useState<"key" | "voice" | null>(null);

  const load = useCallback(async () => {
    const r = await invoke<VoiceStatus | null>("voice_status").catch(() => null);
    if (!r) return;
    setS(r);
    setSpeed(r.config.speed);
    setVolume(r.config.volume);
  }, []);
  useEffect(() => {
    load();
    const offs = [
      listen<{ progress: number; unpacking?: boolean }>("voice://install", setInstall),
      listen<number>("voice://level", (level) => setMic((m) => (m && "level" in m ? { level } : m))),
      listen<string>("jarvis://changed", (t) => t === "voice" && load()),
      listen<{ state: string; detail: unknown }>("voice://state", (e) => {
        if (e.state === "speaking") setSpeaking(true);
        if (e.state === "idle") setSpeaking(false);
      }),
    ];
    return () => offs.forEach((o) => o.then((f) => f()));
  }, [load]);

  // L'écoute continue démarre ou s'arrête quelques secondes après un changement.
  const wake = s?.config.wake;
  useEffect(() => {
    if (!wake) return;
    const id = window.setInterval(() => {
      invoke<VoiceStatus | null>("voice_status")
        .then((r) => r && setS((cur) => cur && { ...cur, wakeOn: r.wakeOn, wakeError: r.wakeError }))
        .catch(() => {});
    }, 2500);
    return () => window.clearInterval(id);
  }, [wake]);

  if (!s) return null;
  const c = s.config;
  const change = async (patch: Partial<VoiceConfig>) => {
    const config = { ...c, ...patch };
    try {
      await invoke("voice_configure", { value: config });
      setS({ ...s, config });
    } catch (e) {
      fail(e);
      load();
    }
  };
  const download = async () => {
    setInstall({ progress: 0 });
    try {
      await invoke("voice_install");
      toast("La reconnaissance vocale est installée", "ok");
    } catch (e) {
      fail(e);
    } finally {
      setInstall(null);
      load();
    }
  };
  const speak = async () => {
    if (speaking) return void invoke("voice_stop").catch(() => {});
    try {
      await invoke("voice_test_speak");
    } catch (e) {
      fail(e);
    }
  };
  const testMic = async () => {
    setMic({ level: 0 });
    try {
      setMic({ ok: true, text: `J'ai compris : « ${await invoke<string>("voice_test_mic")} »` });
    } catch (e) {
      setMic({ ok: false, text: errorMessage(e) });
    }
  };
  const saveKey = async (value: string | null) => {
    setSaving("key");
    try {
      await invoke("voice_key", { key: value });
      setKey("");
      if (value) toast("Clé ElevenLabs enregistrée", "ok");
      load();
    } catch (e) {
      fail(e);
    } finally {
      setSaving(null);
    }
  };
  const chooseVoice = async () => {
    setSaving("voice");
    try {
      const name = await invoke<string>("voice_choose", { id: voiceId });
      setVoiceId("");
      toast(name ? `Jarvis parle avec la voix ${name}` : "Jarvis parle avec cette voix", "ok");
      load();
    } catch (e) {
      fail(e);
    } finally {
      setSaving(null);
    }
  };
  const busy = install != null || s.installing;
  const ready = s.hasKey && !!c.voiceId;
  const recording = mic != null && "level" in mic;

  return (
    <>
      {!s.installed && (
        <Glass>
          <CardTitle icon={<Download size={15} />}>Installer la reconnaissance vocale</CardTitle>
          <div className="muted" style={{ fontSize: "0.86rem", lineHeight: 1.55, marginBottom: 14 }}>
            Pour vous comprendre, Jarvis écoute sur ce PC, sans envoyer votre voix. Il faut télécharger {bytes(s.bytes, 0)}, une seule fois.
          </div>
          {busy ? (
            <>
              <div className="bar" style={{ height: 6 }}>
                <i style={{ width: `${(install?.progress ?? 0) * 100}%` }} />
              </div>
              <div className="faint num" style={{ fontSize: "0.78rem", marginTop: 8 }}>
                {install?.unpacking ? "Installation, une minute environ…" : `Téléchargement : ${Math.round((install?.progress ?? 0) * 100)} %`}
              </div>
            </>
          ) : (
            <button className="btn primary sm" onClick={download}>
              <Download size={13} /> Télécharger et installer
            </button>
          )}
        </Glass>
      )}

      <Glass delay={0.04}>
        <CardTitle icon={<Mic size={15} />}>Parler à Jarvis</CardTitle>
        <Row label="Commande vocale" hint="Maintenez le raccourci de Jarvis pour parler, relâchez pour envoyer. Un appui court ouvre la barre">
          <Switch on={c.enabled} onChange={(enabled) => change({ enabled })} label="Commande vocale" />
        </Row>
        <Row label="Appel" hint="Une vraie conversation : il écoute, répond, et réécoute jusqu'à ce que vous raccrochiez. Aussi avec le bouton téléphone de sa barre, ou en disant « on s'appelle ». Chaque réponse lue utilise vos crédits ElevenLabs">
          <button className="btn sm" disabled={!s.installed || !c.enabled} onClick={() => invoke("jarvis_open").then(() => invoke("voice_call_start")).catch(fail)}><Phone size={13} /> Appeler</button>
        </Row>
        <Row label="Micro" hint="Le son reste en mémoire le temps d'être compris, puis il est effacé. Rien n'est enregistré">
          <select className="input" style={{ ...field, width: 240 }} value={s.mics.some((m) => m.id === c.mic) ? c.mic : ""} onChange={(e) => change({ mic: e.target.value })} aria-label="Micro">
            <option value="">Micro par défaut de Windows</option>
            {s.mics.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
          </select>
        </Row>
        <Row label="Essai du micro" hint={recording ? "Parlez pendant 5 secondes…" : "Dites une phrase et vérifiez ce que Jarvis comprend"}>
          {recording ? (
            <div className="bar" style={{ width: 150, height: 8 }}><i style={{ width: `${Math.max(3, mic.level * 100)}%`, transition: "width 80ms linear" }} /></div>
          ) : (
            <button className="btn sm" onClick={testMic} disabled={!s.installed}><Mic size={13} /> Tester</button>
          )}
        </Row>
        {mic && "text" in mic && <div style={{ marginTop: 10 }}><Banner kind={mic.ok ? "info" : "err"}>{mic.text}</Banner></div>}
        {s.installed && (
          <Row label="Reconnaissance vocale" hint={`Installée sur ce PC, environ ${bytes(640 * 1024 ** 2, 0)}`}>
            <button className="btn sm danger" onClick={() => setRemove(true)}><Trash2 size={13} /> Supprimer</button>
          </Row>
        )}
      </Glass>

      <Glass delay={0.06}>
        <CardTitle
          icon={<AudioLines size={15} />}
          right={c.enabled && c.wake && s.installed && <span className={`badge ${s.wakeOn ? "ok" : "warn"}`}>{s.wakeOn ? "À l'écoute" : "En attente"}</span>}
        >
          Mot d'activation
        </CardTitle>
        <Row
          label="Dire « OK Jarvis »"
          hint="Puis votre question, d'une traite ou après une courte pause. Le micro reste ouvert : Windows affiche son icône près de l'horloge. Tout est traité sur ce PC, et ce qui ne suit pas « OK Jarvis » est oublié aussitôt"
        >
          <Switch on={c.wake} onChange={(v) => (s.installed ? change({ wake: v }) : toast("Installez d'abord la reconnaissance vocale", "info"))} label="Mot d'activation" />
        </Row>
        {c.wake && (
          <Row label="Aussi pendant une partie" hint="Utilise un peu le processeur quand vous parlez, jamais la carte graphique">
            <Switch on={c.wakeInGame} onChange={(wakeInGame) => change({ wakeInGame })} label="Aussi pendant une partie" />
          </Row>
        )}
        {c.wake && !c.enabled && <div style={{ marginTop: 10 }}><Banner kind="warn">Activez la commande vocale ci-dessus pour que Jarvis vous écoute.</Banner></div>}
        {c.wake && s.wakeError && <div style={{ marginTop: 10 }}><Banner kind="err">{s.wakeError}</Banner></div>}
        {c.wake && (
          <div className="faint" style={{ fontSize: "0.77rem", lineHeight: 1.5, marginTop: 10 }}>
            Si quelqu'un parle sur vos haut-parleurs (vidéo, chanson), il faudra parfois répéter ; au casque, non. Occupe environ 800 Mo de mémoire vive. Avec un casque Bluetooth, un micro ouvert en permanence dégrade souvent le son : choisissez plutôt un autre micro.
          </div>
        )}
      </Glass>

      <Glass delay={0.08}>
        <CardTitle icon={<Volume2 size={15} />}>Voix de Jarvis</CardTitle>
        <Row label="Répondre à voix haute" hint="Seulement aux questions posées à la voix. Le texte s'affiche toujours. Échap coupe la voix ; pendant une partie, utilisez le raccourci de Jarvis">
          <Switch on={c.reply} onChange={(reply) => change({ reply })} label="Répondre à voix haute" />
        </Row>
        <Row label="Clé ElevenLabs" hint={s.hasKey ? "Rangée dans le coffre-fort de Windows" : <>Elle commence par « sk_ ». <button className="link" onClick={() => openExternal("https://elevenlabs.io/app/api/api-keys").catch(() => {})}>Créer une clé</button></>}>
          {s.hasKey ? (
            <button className="btn sm danger" onClick={() => saveKey(null)}><Trash2 size={13} /> Supprimer</button>
          ) : (
            <form className="row" onSubmit={(e) => { e.preventDefault(); if (key.trim()) saveKey(key); }}>
              <input className="input" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} placeholder="sk_…" aria-label="Clé ElevenLabs" style={{ ...field, width: 190 }} />
              <button className="btn sm" disabled={!key.trim() || saving != null}>{saving === "key" ? "Vérification…" : "Enregistrer"}</button>
            </form>
          )}
        </Row>
        <Row label="Voix" hint={c.voiceId ? <><strong>{c.voiceName || "Voix choisie"}</strong> · <span className="num">{c.voiceId}</span></> : "Collez son identifiant : sur ElevenLabs, menu de la voix, puis « Copy voice ID »"}>
          <form className="row" onSubmit={(e) => { e.preventDefault(); if (voiceId.trim()) chooseVoice(); }}>
            <input className="input" autoComplete="off" spellCheck={false} value={voiceId} onChange={(e) => setVoiceId(e.target.value)} placeholder={c.voiceId ? "Autre identifiant" : "Identifiant de la voix"} aria-label="Identifiant de la voix" disabled={!s.hasKey} style={{ ...field, width: 190 }} />
            <button className="btn sm" disabled={!s.hasKey || !voiceId.trim() || saving != null}>{saving === "voice" ? "Essai…" : "Utiliser"}</button>
          </form>
        </Row>
        <Row label="Rendu" hint={c.fast ? "Eleven Flash v2.5 : répond plus vite, deux fois moins de crédits, sans expressions" : "Eleven v4 : le plus naturel. La vitesse est celle de la voix"}>
          <Seg value={c.fast ? "fast" : "best"} onChange={(v) => change({ fast: v === "fast" })} options={[{ value: "best", label: "Naturel" }, { value: "fast", label: "Rapide" }]} />
        </Row>
        {!c.fast && (
          <Row label="Expressions" hint="Respirations, soupirs, voix plus grave ou plus aiguë selon ce qu'il annonce">
            <Switch on={c.expressive} onChange={(expressive) => change({ expressive })} label="Expressions" />
          </Row>
        )}
        {c.fast && (
          <Row label="Vitesse" hint={`${Math.round(speed * 100)} %`}>
            <div style={{ width: 200 }}><Range value={speed * 100} min={70} max={120} step={5} onChange={(v) => setSpeed(v / 100)} onCommit={(v) => change({ speed: v / 100 })} /></div>
          </Row>
        )}
        <Row label="Volume" hint={`${Math.round(volume * 100)} %`}>
          <div style={{ width: 200 }}><Range value={volume * 100} min={10} max={100} step={5} onChange={(v) => setVolume(v / 100)} onCommit={(v) => change({ volume: v / 100 })} /></div>
        </Row>
        <Row label="Baisser la musique" hint="Musique et vidéos, pendant qu'il écoute ou parle. Le son d'un jeu ne change pas">
          <Switch on={c.duck} onChange={(duck) => change({ duck })} label="Baisser la musique" />
        </Row>
        <Row label="Essai de la voix" hint="Lit une phrase courte avec ces réglages">
          <button className="btn sm" onClick={speak} disabled={!ready}>{speaking ? <><Square size={11} fill="currentColor" /> Arrêter</> : <><Volume2 size={13} /> Écouter</>}</button>
        </Row>
        {c.reply && !ready && (
          <div style={{ marginTop: 10 }}><Banner kind="warn">{s.hasKey ? "Choisissez une voix : en attendant, Jarvis répond seulement par écrit." : "Ajoutez votre clé, puis une voix : en attendant, Jarvis répond seulement par écrit."}</Banner></div>
        )}
        <div className="faint" style={{ fontSize: "0.77rem", lineHeight: 1.5, marginTop: 10 }}>
          Le texte lu part chez ElevenLabs, <strong style={{ color: "var(--warn)" }}>montants et événements compris</strong>, et utilise vos crédits. Votre propre voix reste sur ce PC. Sans internet, Jarvis répond par écrit.
        </div>
      </Glass>

      <Confirm open={remove} text="Supprimer la reconnaissance vocale de ce PC ? Il faudra la télécharger à nouveau pour parler à Jarvis." onCancel={() => setRemove(false)} onConfirm={() => { setRemove(false); invoke("voice_uninstall").then(load).catch(fail); }} />
    </>
  );
}
