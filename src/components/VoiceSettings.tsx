import { AudioLines, CloudUpload, Download, Mic, Square, Trash2, Volume2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage, invoke, listen, openExternal } from "../lib/ipc";
import { bytes } from "../lib/format";
import { useApp } from "../lib/store";
import type { VoiceConfig, VoiceStatus } from "../lib/types";
import { Row } from "./JarvisSettings";
import { Banner, CardTitle, Confirm, Glass, Range, Switch } from "./ui";

const field = { height: "1.95rem", padding: "0 0.6rem", fontSize: "0.8rem" } as const;
/** Voix locales ; le numéro est celui du modèle. Femmes : de la plus grave à la plus aiguë. */
const VOICES: { id: number; label: string }[] = [
  { id: 6, label: "Voix A, homme (par défaut)" },
  { id: 7, label: "Voix B, homme" },
  { id: 9, label: "Voix C, homme" },
  { id: 8, label: "Voix D, homme" },
  { id: 5, label: "Voix E, homme" },
  { id: 2, label: "Voix F, femme" },
  { id: 4, label: "Voix G, femme" },
  { id: 0, label: "Voix H, femme" },
  { id: 3, label: "Voix I, femme" },
  { id: 1, label: "Voix J, femme" },
];

/** Réglages de la voix : micro, réponse vocale, musique, voix en ligne. */
export function VoiceSettings() {
  const { fail, toast } = useApp();
  const userName = useApp((a) => a.ui.userName).trim();
  const [s, setS] = useState<VoiceStatus | null>(null);
  const [install, setInstall] = useState<{ progress: number; unpacking?: boolean } | null>(null);
  const [speaking, setSpeaking] = useState(false);
  const [mic, setMic] = useState<{ level: number } | { ok: boolean; text: string } | null>(null);
  const [speed, setSpeed] = useState(1);
  const [volume, setVolume] = useState(0.9);
  const [remove, setRemove] = useState(false);
  const [key, setKey] = useState("");
  const [voices, setVoices] = useState<{ id: string; name: string }[]>([]);

  const load = useCallback(async () => {
    const r = await invoke<VoiceStatus | null>("voice_status").catch(() => null);
    if (!r) return;
    setS(r);
    setSpeed(r.config.speed);
    setVolume(r.config.volume);
    if (r.onlineKey) invoke<{ id: string; name: string }[]>("voice_online_voices").then((v) => setVoices(v ?? [])).catch(() => {});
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
        if (e.state === "warning") toast(String(e.detail), "err");
      }),
    ];
    return () => offs.forEach((o) => o.then((f) => f()));
  }, [load, toast]);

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
      toast("La voix de Jarvis est installée", "ok");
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
    try {
      await invoke("voice_online_key", { key: value });
      setKey("");
      setVoices([]);
      if (value) toast("Clé ElevenLabs valide et enregistrée", "ok");
      load();
    } catch (e) {
      fail(e);
    }
  };
  const busy = install != null || s.installing;
  const recording = mic != null && "level" in mic;

  return (
    <>
      {!s.installed && (
        <Glass>
          <CardTitle icon={<Download size={15} />}>Installer la voix</CardTitle>
          <div className="muted" style={{ fontSize: "0.86rem", lineHeight: 1.55, marginBottom: 14 }}>
            Jarvis comprend et parle sur ce PC, sans envoyer votre voix. Il faut télécharger {bytes(s.bytes, 0)} une seule fois, puis la connexion ne sert plus.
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
          <Switch on={c.wake} onChange={(v) => (s.installed ? change({ wake: v }) : toast("Installez d'abord la voix", "info"))} label="Mot d'activation" />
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
        <CardTitle icon={<Volume2 size={15} />}>Réponse vocale</CardTitle>
        <Row label="Répondre à voix haute" hint="Seulement aux questions posées à la voix. Le texte s'affiche toujours. Échap coupe la voix ; pendant une partie, utilisez le raccourci de Jarvis. Pendant qu'il parle, il n'écoute pas « OK Jarvis »">
          <Switch on={c.reply} onChange={(reply) => change({ reply })} label="Répondre à voix haute" />
        </Row>
        <Row label="Message de bienvenue" hint={`Au lancement de Pulse : « Bonjour${userName ? ` ${userName}` : ""}, bienvenue. »${userName ? "" : " Ajoutez votre prénom dans Apparence pour qu'il le dise"}`}>
          <div className="row">
            <button className="btn sm ghost" onClick={() => invoke("voice_welcome", { test: true }).catch(fail)} disabled={!s.installed && !c.online}><Volume2 size={13} /> Écouter</button>
            <Switch on={c.welcome} onChange={(welcome) => change({ welcome })} label="Message de bienvenue" />
          </div>
        </Row>
        <Row label="Voix">
          <select className="input" style={{ ...field, width: 240 }} value={c.voice} onChange={(e) => change({ voice: Number(e.target.value) })} aria-label="Voix">
            {VOICES.map((v) => <option key={v.id} value={v.id}>{v.label}</option>)}
          </select>
        </Row>
        <Row label="Vitesse" hint={`${Math.round(speed * 100)} %`}>
          <div style={{ width: 200 }}><Range value={speed * 100} min={70} max={140} step={5} onChange={(v) => setSpeed(v / 100)} onCommit={(v) => change({ speed: v / 100 })} /></div>
        </Row>
        <Row label="Volume" hint={`${Math.round(volume * 100)} %`}>
          <div style={{ width: 200 }}><Range value={volume * 100} min={10} max={100} step={5} onChange={(v) => setVolume(v / 100)} onCommit={(v) => change({ volume: v / 100 })} /></div>
        </Row>
        <Row label="Baisser la musique" hint="Musique et vidéos, pendant qu'il écoute ou parle. Le son d'un jeu ne change pas">
          <Switch on={c.duck} onChange={(duck) => change({ duck })} label="Baisser la musique" />
        </Row>
        <Row label="Essai de la voix" hint="Avec les réglages ci-dessus">
          <button className="btn sm" onClick={speak} disabled={!s.installed && !c.online}>{speaking ? <><Square size={11} fill="currentColor" /> Arrêter</> : <><Volume2 size={13} /> Écouter</>}</button>
        </Row>
        {s.installed && (
          <Row label="Modèles installés" hint={`Environ ${bytes(780 * 1024 ** 2, 0)} sur le disque`}>
            <button className="btn sm danger" onClick={() => setRemove(true)}><Trash2 size={13} /> Supprimer</button>
          </Row>
        )}
      </Glass>

      <Glass delay={0.12}>
        <CardTitle icon={<CloudUpload size={15} />}>Voix en ligne (facultative)</CardTitle>
        <Row label="Utiliser ElevenLabs" hint={<span>Plus naturelle, mais <strong style={{ color: "var(--warn)" }}>le texte lu part chez ElevenLabs, montants et événements compris</strong>. Votre voix, elle, reste sur ce PC. Sans connexion, la voix locale prend le relais</span>}>
          <Switch on={c.online} onChange={(online) => (s.onlineKey ? change({ online, onlineVoice: c.onlineVoice || voices[0]?.id || "" }) : toast("Enregistrez d'abord votre clé ElevenLabs", "info"))} label="Utiliser ElevenLabs" />
        </Row>
        <Row label="Clé ElevenLabs" hint={s.onlineKey ? "Rangée dans le coffre-fort de Windows" : <button className="link" onClick={() => openExternal("https://elevenlabs.io/app/settings/api-keys").catch(() => {})}>Créer une clé</button>}>
          {s.onlineKey ? (
            <button className="btn sm danger" onClick={() => saveKey(null)}><Trash2 size={13} /> Supprimer</button>
          ) : (
            <form className="row" onSubmit={(e) => { e.preventDefault(); if (key.trim()) saveKey(key); }}>
              <input className="input" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} placeholder="sk_…" aria-label="Clé ElevenLabs" style={{ ...field, width: 150 }} />
              <button className="btn sm" disabled={!key.trim()}>Enregistrer</button>
            </form>
          )}
        </Row>
        {s.onlineKey && (
          <Row label="Voix en ligne" hint="Celles de votre compte ElevenLabs">
            <select className="input" style={{ ...field, width: 240 }} value={c.onlineVoice} onChange={(e) => change({ onlineVoice: e.target.value })} aria-label="Voix en ligne">
              {!voices.some((v) => v.id === c.onlineVoice) && <option value={c.onlineVoice}>{voices.length ? "Choisir…" : "Chargement…"}</option>}
              {voices.map((v) => <option key={v.id} value={v.id}>{v.name}</option>)}
            </select>
          </Row>
        )}
      </Glass>

      <Confirm open={remove} text="Supprimer les modèles de voix de ce PC ? Il faudra les télécharger à nouveau pour parler à Jarvis." onCancel={() => setRemove(false)} onConfirm={() => { setRemove(false); invoke("voice_uninstall").then(load).catch(fail); }} />
    </>
  );
}
