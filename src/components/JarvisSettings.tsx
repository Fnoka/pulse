import { Activity, AppWindow, CircleCheck, Download, Globe, Plus, RefreshCw, Sparkles, Trash2, Wand2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { errorMessage, invoke, isTauri, listen, openExternal } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { JarvisStatus, LauncherConfig, LauncherStatus } from "../lib/types";
import { Banner, CardTitle, Glass, Switch } from "./ui";

interface TestResult {
  model: string;
  loadSeconds: number;
  seconds: number;
  gpu: number | null;
  answer: string | null;
  ok: boolean;
}

export function Row({ label, hint, children }: { label: string; hint?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="row" style={{ justifyContent: "space-between", padding: "0.75rem 0", borderBottom: "1px solid var(--line)", gap: "1rem" }}>
      <div style={{ minWidth: 0 }}>
        <div style={{ fontSize: "0.88rem", fontWeight: 540 }}>{label}</div>
        {hint && <div className="faint" style={{ fontSize: "0.76rem", marginTop: 2, lineHeight: 1.45 }}>{hint}</div>}
      </div>
      <div style={{ flexShrink: 0 }}>{children}</div>
    </div>
  );
}

const pretty = (s: string) => s.replace(/Key(?=[A-Z]$)/, "").replace(/Digit(?=\d$)/, "").replace("Control", "Ctrl").replace("Shift", "Maj").replace("Space", "Espace").split("+").join(" + ");

/** Combinaison pressée, au format attendu par Tauri. Au moins Ctrl, Alt ou Windows. */
function combo(e: KeyboardEvent): string | null {
  if (["Control", "Alt", "Shift", "Meta", "AltGraph"].includes(e.key)) return null;
  if (!e.ctrlKey && !e.altKey && !e.metaKey && !/^F\d+$/.test(e.code)) return null;
  // La touche telle qu'elle est écrite sur le clavier (AZERTY compris), sinon sa position.
  const letter = /^[a-z]$/i.test(e.key) ? `Key${e.key.toUpperCase()}` : e.code;
  return [e.ctrlKey && "Control", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super", letter].filter(Boolean).join("+");
}

function Shortcut({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const [listening, setListening] = useState(false);
  useEffect(() => {
    if (!listening) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") return setListening(false);
      const c = combo(e);
      if (!c) return;
      setListening(false);
      onChange(c);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [listening, onChange]);
  return (
    <button className="btn sm num" onClick={() => setListening(!listening)} style={{ minWidth: 110 }}>
      {listening ? "Appuyez sur les touches…" : pretty(value)}
    </button>
  );
}

/** Actualité, météo, Wikipédia : Pulse va les chercher lui-même, sans Claude. */
function Outside({ value, onChange }: { value: JarvisStatus["outside"]; onChange: () => void }) {
  const { toast, fail } = useApp();
  const [city, setCity] = useState(value.place?.name ?? "");
  const [busy, setBusy] = useState(false);
  const save = async (enabled: boolean, city: string | null) => {
    setBusy(true);
    try {
      const c = await invoke<JarvisStatus["outside"]>("jarvis_outside_configure", { enabled, city });
      if (city != null) {
        setCity(c.place?.name ?? "");
        toast(c.place ? `Météo de ${c.place.name}` : "Ville oubliée", "ok");
      }
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
      onChange();
    }
  };
  return (
    <Glass delay={0.02}>
      <CardTitle icon={<Globe size={15} />}>Le monde extérieur</CardTitle>
      <Row label="Actualité, météo et Wikipédia" hint="Sans Claude et sans compte. Seul le sujet de votre question part, comme un nom ou une ville. Vos données restent sur ce PC">
        <Switch on={value.enabled} onChange={(v) => save(v, null)} label="Actualité, météo et Wikipédia" />
      </Row>
      {value.enabled && (
        <Row label="Votre ville" hint={value.place ? [value.place.name, value.place.region].filter(Boolean).join(", ") : "Pour la météo. Sinon, Jarvis vous la demandera la première fois"}>
          <form className="row" onSubmit={(e) => { e.preventDefault(); save(true, city); }}>
            <input className="input" style={{ width: 170, height: "1.95rem", fontSize: "0.8rem" }} value={city} onChange={(e) => setCity(e.target.value)} placeholder="Lyon" aria-label="Votre ville" maxLength={60} />
            <button className="btn sm" disabled={busy || city.trim() === (value.place?.name ?? "")}>Enregistrer</button>
          </form>
        </Row>
      )}
    </Glass>
  );
}

/** Ouverture d'applications, de jeux et de sites. */
function Launcher() {
  const { toast, fail } = useApp();
  const [s, setS] = useState<LauncherStatus | null>(null);
  const [site, setSite] = useState({ name: "", url: "" });
  const [reading, setReading] = useState(false);
  const load = useCallback(() => invoke<LauncherStatus>("launcher_status").then(setS).catch(fail), [fail]);
  useEffect(() => {
    load();
  }, [load]);
  if (!s) return null;

  const save = async (config: LauncherConfig) => {
    try {
      await invoke("launcher_configure", { value: config });
      await load();
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };
  const add = async () => {
    if (await save({ ...s.config, sites: [...s.config.sites, site] })) {
      toast(`Dites « ouvre ${site.name.trim()} »`, "ok");
      setSite({ name: "", url: "" });
    }
  };
  const refresh = async () => {
    setReading(true);
    await invoke("launcher_refresh").catch(fail);
    await load();
    setReading(false);
  };

  return (
    <Glass delay={0.05}>
      <CardTitle icon={<AppWindow size={15} />}>Applications, jeux et sites</CardTitle>
      <Row label="Navigateur" hint="Celui que Jarvis utilise pour ouvrir un site">
        <select className="input" style={{ width: 200, height: "1.95rem", padding: "0 0.6rem", fontSize: "0.8rem" }} value={s.browsers.some((b) => b.id === s.config.browser) ? s.config.browser : ""} onChange={(e) => save({ ...s.config, browser: e.target.value })} aria-label="Navigateur">
          <option value="">Celui de Windows</option>
          {s.browsers.map((b) => <option key={b.id} value={b.id}>{b.name}</option>)}
        </select>
      </Row>
      <Row label="Applications connues" hint={s.apps ? `${s.apps} trouvées sur ce PC, dont ${s.games} ${s.games > 1 ? "jeux" : "jeu"} Steam` : "La liste se remplit peu après le démarrage de Pulse"}>
        <button className="btn sm" onClick={refresh} disabled={reading}><RefreshCw size={13} /> {reading ? "Lecture…" : "Actualiser"}</button>
      </Row>
      {s.config.sites.map((x, i) => (
        <Row key={x.name + i} label={x.name} hint={x.url}>
          <button className="btn ghost sm icon-btn" aria-label={`Retirer ${x.name}`} onClick={() => save({ ...s.config, sites: s.config.sites.filter((_, k) => k !== i) })}><Trash2 size={13} /></button>
        </Row>
      ))}
      <form className="row" style={{ gap: 8, marginTop: 12 }} onSubmit={(e) => { e.preventDefault(); add(); }}>
        <input className="input" style={{ width: 170, height: "1.95rem", fontSize: "0.8rem" }} placeholder="Nom, ex. ma boutique" value={site.name} onChange={(e) => setSite({ ...site, name: e.target.value })} aria-label="Nom du site" />
        <input className="input" style={{ flex: 1, height: "1.95rem", fontSize: "0.8rem" }} placeholder="Adresse, ex. maboutique.fr" value={site.url} onChange={(e) => setSite({ ...site, url: e.target.value })} aria-label="Adresse du site" />
        <button className="btn sm" disabled={!site.name.trim() || !site.url.trim()}><Plus size={13} /> Ajouter</button>
      </form>
      <div className="faint" style={{ fontSize: "0.77rem", lineHeight: 1.5, marginTop: 10 }}>
        Les sites courants sont déjà connus. Pour un nom inconnu, Jarvis ouvre une recherche.
      </div>
    </Glass>
  );
}

const usd = (v: number) => `${v.toLocaleString("fr-FR", { minimumFractionDigits: 2, maximumFractionDigits: 2 })} $`;

/** Claude en renfort : clé, activation, plafond, test. */
function ClaudeRows({ status, onChange }: { status: JarvisStatus; onChange: () => void }) {
  const { toast, fail } = useApp();
  const { config, hasKey, spent } = status.claude;
  const [key, setKey] = useState("");
  const [test, setTest] = useState<{ ok: boolean; text: string } | "running" | null>(null);

  const run = async (cmd: string, args: Record<string, unknown>, done?: string) => {
    try {
      await invoke(cmd, args);
      if (done) toast(done, "ok");
      onChange();
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };
  const check = async () => {
    setTest("running");
    try {
      setTest({ ok: true, text: `Clé valide, ${await invoke<string>("jarvis_claude_test")} est accessible. Aucune donnée n'a été envoyée.` });
    } catch (e) {
      setTest({ ok: false, text: errorMessage(e) });
    }
  };
  const save = async () => {
    const ok = await run("jarvis_claude_key", { key });
    setKey("");
    if (ok) check();
  };

  return (
    <Glass delay={0.05}>
      <CardTitle icon={<Sparkles size={15} />}>Claude en renfort</CardTitle>
      <Row label="Activer Claude" hint="Pour les questions difficiles. Avant chaque envoi, vous voyez le texte exact et pouvez en retirer des lignes">
        <Switch on={config.enabled} onChange={(enabled) => (hasKey ? run("jarvis_claude_configure", { value: { ...config, enabled } }) : toast("Enregistrez d'abord votre clé Claude", "info"))} label="Claude en renfort" />
      </Row>
      <Row
        label="Clé Claude"
        hint={hasKey ? "Rangée dans le coffre-fort de Windows" : <>L'API se paie à part d'un abonnement Claude. <button className="link" onClick={() => openExternal("https://platform.claude.com/settings/keys").catch(() => {})}>Créer une clé</button></>}
      >
        {hasKey ? (
          <div className="row">
            <button className="btn sm" onClick={check} disabled={test === "running"}><CircleCheck size={13} /> {test === "running" ? "Test…" : "Tester"}</button>
            <button className="btn sm danger icon-btn" onClick={() => { setTest(null); run("jarvis_claude_key", { key: null }, "Clé supprimée"); }} aria-label="Supprimer la clé"><Trash2 size={13} /></button>
          </div>
        ) : (
          <form className="row" onSubmit={(e) => { e.preventDefault(); if (key.trim()) save(); }}>
            <input className="input" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} placeholder="sk-ant-…" aria-label="Clé Claude" style={{ width: 150, height: "1.95rem", fontSize: "0.8rem" }} />
            <button className="btn sm" disabled={!key.trim()}>Enregistrer</button>
          </form>
        )}
      </Row>
      {test && test !== "running" && <div style={{ marginTop: 10 }}><Banner kind={test.ok ? "info" : "err"}>{test.text}</Banner></div>}
      {hasKey && (
        <Row label="Plafond mensuel" hint={`${usd(spent)} dépensés ce mois-ci. Au plafond, Jarvis cesse d'appeler Claude`}>
          <select className="input" style={{ width: 90, height: "1.95rem", padding: "0 0.6rem", fontSize: "0.8rem" }} value={config.cap} onChange={(e) => run("jarvis_claude_configure", { value: { ...config, cap: Number(e.target.value) } })} aria-label="Plafond mensuel">
            {[...new Set([1, 2, 5, 10, 20, 50, config.cap])].sort((a, b) => a - b).map((c) => <option key={c} value={c}>{c} $</option>)}
          </select>
        </Row>
      )}
    </Glass>
  );
}

/** Réglages de Jarvis : raccourci, modèle local, test. */
export function JarvisSettings() {
  const { toast, fail } = useApp();
  const [s, setS] = useState<JarvisStatus | null>(null);
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<TestResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pull, setPull] = useState<{ model: string; progress: number } | null>(null);

  const load = useCallback(() => invoke<JarvisStatus | null>("jarvis_status").then((r) => r && setS(r)).catch(() => {}), []);
  useEffect(() => {
    load();
    const off = listen<{ model: string; progress: number }>("jarvis://pull", setPull);
    return () => {
      off.then((f) => f());
    };
  }, [load]);

  const change = async (patch: Partial<JarvisStatus["config"]>) => {
    if (!s) return;
    try {
      await invoke("jarvis_configure", { value: { ...s.config, ...patch } });
      setS({ ...s, config: { ...s.config, ...patch }, shortcutError: null });
      if ("model" in patch) setResult(null);
    } catch (e) {
      fail(e);
    }
    load();
  };

  const test = async () => {
    setTesting(true);
    setResult(null);
    setError(null);
    try {
      setResult(await invoke<TestResult>("jarvis_test"));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setTesting(false);
      load();
    }
  };

  const download = async (model: string) => {
    setPull({ model, progress: 0 });
    try {
      await invoke("jarvis_pull", { model });
      toast(`${model} est installé`, "ok");
    } catch (e) {
      fail(e);
    } finally {
      setPull(null);
      load();
    }
  };

  if (!s) return null;
  const usable = s.models.filter((m) => m.tools);
  const missing = s.suggested.filter((x) => !s.models.some((m) => m.name === x.name));
  const chosen = usable.some((m) => m.name === s.config.model) ? s.config.model : "";

  return (
    <>
    <Glass>
      <CardTitle icon={<Activity size={15} />} right={<button className="btn ghost sm" disabled={!isTauri || !s.config.enabled} onClick={() => invoke("jarvis_open").catch(fail)}>Ouvrir la barre</button>}>
        Assistant
      </CardTitle>
      <Row label="Assistant activé" hint="Il lit vos données pour répondre, et ne modifie rien sans votre accord">
        <Switch on={s.config.enabled} onChange={(v) => change({ enabled: v })} label="Assistant activé" />
      </Row>
      <Row label="Raccourci" hint={s.shortcutError ? <span style={{ color: "var(--warn)" }}>{s.shortcutError}</span> : "Appui court : ouvre la barre. Appui maintenu : parler à Jarvis"}>
        <Shortcut value={s.config.shortcut} onChange={(shortcut) => change({ shortcut })} />
      </Row>
      <Row label="IA locale (Ollama)" hint={s.version ? `Version ${s.version}. Vos données restent sur ce PC.` : "Ollama ne répond pas : ouvrez l'application Ollama, puis actualisez"}>
        {s.version ? <span className="badge ok">Connectée</span> : (
          <div className="row">
            <button className="btn ghost sm" onClick={() => openExternal("https://ollama.com/download").catch(() => {})}>Installer</button>
            <button className="btn sm" onClick={load}><RefreshCw size={13} /> Actualiser</button>
          </div>
        )}
      </Row>
      {s.version && (
        <Row label="Modèle" hint={s.used ? (chosen ? "Choisi par vous" : `Choix automatique : ${s.used}`) : "Aucun modèle compatible : téléchargez-en un ci-dessous"}>
          <select className="input" style={{ width: 200, height: "1.95rem", padding: "0 0.6rem", fontSize: "0.8rem" }} value={chosen} onChange={(e) => change({ model: e.target.value })} disabled={!usable.length} aria-label="Modèle">
            <option value="">Automatique</option>
            {usable.map((m) => (
              <option key={m.name} value={m.name}>{m.name} ({(m.size / 1e9).toLocaleString("fr-FR", { maximumFractionDigits: 1 })} Go)</option>
            ))}
          </select>
        </Row>
      )}
      {s.version && missing.map((m) => (
        <Row key={m.name} label={m.name} hint={pull?.model === m.name ? (
          <span className="bar" style={{ display: "block", width: 220, height: 4, marginTop: 6 }}><i style={{ width: `${pull.progress * 100}%` }} /></span>
        ) : `Modèle conseillé : ${m.hint}`}>
          <button className="btn sm" disabled={pull != null} onClick={() => download(m.name)}>
            <Download size={13} /> {pull?.model === m.name ? `${Math.round(pull.progress * 100)} %` : "Télécharger"}
          </button>
        </Row>
      ))}
      {s.version && (
        <Row label="Test de connexion" hint="Pose une question d'essai à l'IA locale et vérifie sa réponse">
          <button className="btn sm" onClick={test} disabled={testing || !s.used}>
            <CircleCheck size={13} /> {testing ? "Test en cours…" : "Tester"}
          </button>
        </Row>
      )}
      {error && <div style={{ marginTop: 10 }}><Banner kind="err">{error}</Banner></div>}
      {result && (
        <div style={{ marginTop: 10 }}>
          <Banner kind={result.ok && (result.gpu ?? 1) > 0.98 ? "info" : "warn"}>
            {result.ok ? `${result.model} a répondu juste en ${result.seconds.toLocaleString("fr-FR", { maximumFractionDigits: 1 })} s (chargement : ${result.loadSeconds.toLocaleString("fr-FR", { maximumFractionDigits: 1 })} s). ` : `${result.model} fonctionne, mais sa réponse d'essai n'était pas fiable. Essayez un autre modèle. `}
            {result.gpu != null && (result.gpu > 0.98 ? "Il tient entièrement sur la carte graphique." : `Seulement ${Math.round(result.gpu * 100)} % tient sur la carte graphique : un modèle plus petit sera plus rapide.`)}
          </Banner>
        </div>
      )}
    </Glass>
    <Outside value={s.outside} onChange={load} />
    <Glass delay={0.04}>
      <CardTitle icon={<Wand2 size={15} />}>Ce que vous pouvez lui demander</CardTitle>
      <div className="grid" style={{ gridTemplateColumns: "1fr 1fr", gap: "10px 22px", fontSize: "0.82rem", lineHeight: 1.5 }}>
        {[
          ["Actualité", "Quelles sont les actualités ? Parle-moi du premier"],
          ["Météo", "Il va pleuvoir demain ?"],
          ["Culture générale", "C'est qui Clint Eastwood ?"],
          ["Finances", "Ajoute une dépense de 25 € au restaurant hier"],
          ["Agenda", "Ajoute un rendez-vous dentiste demain à 15 h"],
          ["Modifier", "Décale le dentiste à vendredi 16 h"],
          ["Supprimer", "Supprime la dépense Sushi"],
          ["Budgets", "Mets le budget restaurants à 150 €"],
          ["Réglages", "Mets le thème clair, désactive les notifications"],
          ["Musique", "Éteins la musique, c'est trop fort"],
          ["Applications et jeux", "Ouvre Discord, lance Rocket League"],
          ["Internet", "Va sur YouTube, cherche une recette sur internet"],
          ["Revenir en arrière", "Annule"],
        ].map(([k, v]) => (
          <div key={k}>
            <div className="faint" style={{ fontSize: "0.72rem" }}>{k}</div>« {v} »
          </div>
        ))}
      </div>
      <div className="faint" style={{ fontSize: "0.77rem", lineHeight: 1.5, marginTop: 12 }}>
        Ce sont des exemples : dites-le avec vos mots. Vos données ne changent qu'après votre validation, et une suppression demande toujours un clic. L'IA ne peut rien valider elle-même. Les événements de Google Agenda se modifient dans Google Agenda.
      </div>
    </Glass>
    <Launcher />
    <ClaudeRows status={s} onChange={load} />
    </>
  );
}
