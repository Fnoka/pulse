import { DndContext, PointerSensor, closestCenter, useSensor, useSensors, type DragEndEvent } from "@dnd-kit/core";
import { SortableContext, arrayMove, useSortable, verticalListSortingStrategy } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { Bell, CloudDownload, Database, Download, Eye, EyeOff, GripVertical, Info, Landmark, Link2, Monitor, Palette, Plug, Power, RotateCcw, Store, Upload, Cpu, Music2, LayoutGrid } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { GoogleCalendarConnect } from "../components/GoogleCalendar";
import { PAGES, SETTINGS_TABS } from "../components/Shell";
import { JarvisSettings } from "../components/JarvisSettings";
import { VoiceSettings } from "../components/VoiceSettings";
import { CardTitle, Confirm, Glass, Pending, Range, Seg, Switch } from "../components/ui";
import { notify, useShopifyStatus } from "../hooks/data";
import { errorMessage, invoke, isTauri, pickFile, pickSavePath } from "../lib/ipc";
import { ACCENTS, DEFAULT_UI, useApp, useLive, type UiSettings } from "../lib/store";
import type { PageId } from "../lib/types";

function Row({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="row" style={{ justifyContent: "space-between", padding: "0.75rem 0", borderBottom: "1px solid var(--line)", gap: "1.5rem" }}>
      <div style={{ minWidth: 0 }}>
        <div style={{ fontWeight: 550, fontSize: "0.9rem" }}>{label}</div>
        {hint && <div className="faint" style={{ fontSize: "0.77rem", marginTop: 2, lineHeight: 1.45 }}>{hint}</div>}
      </div>
      <div style={{ flexShrink: 0 }}>{children}</div>
    </div>
  );
}

const WIDGET_LABELS: Record<string, string> = {
  revenue: "Chiffre d'affaires du mois",
  expenses: "Dépenses du mois",
  balance: "Solde bancaire",
  savings: "Épargne",
  agenda: "Prochains événements",
  pc: "Performances du PC",
  media: "Musique en lecture",
};

function SortRow({ id, children }: { id: string; children: ReactNode }) {
  const { attributes, listeners, setNodeRef, transform, transition } = useSortable({ id });
  return (
    <div ref={setNodeRef} className="list-item" style={{ transform: CSS.Transform.toString(transform), transition, background: "var(--surface)", marginBottom: 4, border: "1px solid var(--line)" }}>
      <button className="btn ghost sm icon-btn" style={{ cursor: "grab" }} {...attributes} {...listeners} aria-label="Déplacer">
        <GripVertical size={14} />
      </button>
      {children}
    </div>
  );
}

function Status({ ok, warn, children }: { ok?: boolean; warn?: boolean; children: ReactNode }) {
  return <span className={`badge ${ok ? "ok" : warn ? "warn" : ""}`}>{children}</span>;
}

export default function Settings() {
  const { ui, updateUi, toast, fail, setPage, settingsTab: tab } = useApp();
  const snap = useLive((s) => s.snapshot);
  const media = useLive((s) => s.media);
  const upd = useLive((s) => s.update);
  const shop = useShopifyStatus();
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const [info, setInfo] = useState<Record<string, string> | null>(null);
  const [glass, setGlass] = useState(ui.glass);
  const [scale, setScale] = useState(ui.scale);
  const [confirm, setConfirm] = useState<null | "shopify" | "finances" | "imported" | "agenda" | "games" | "ui">(null);
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 3 } }));

  useEffect(() => {
    invoke<Record<string, string>>("app_info").then(setInfo).catch(() => {});
    if (isTauri) {
      import("@tauri-apps/plugin-autostart").then(({ isEnabled }) => isEnabled().then(setAutostart)).catch(() => setAutostart(null));
    }
  }, []);

  const toggleAutostart = async (v: boolean) => {
    try {
      const m = await import("@tauri-apps/plugin-autostart");
      if (v) await m.enable();
      else await m.disable();
      setAutostart(await m.isEnabled());
      toast(v ? "Pulse s'ouvrira avec Windows" : "Démarrage automatique désactivé", "ok");
    } catch (e) {
      fail(e);
    }
  };

  const testNotification = async () => {
    if (!isTauri) return;
    try {
      const n = await import("@tauri-apps/plugin-notification");
      let ok = await n.isPermissionGranted();
      if (!ok) ok = (await n.requestPermission()) === "granted";
      if (ok) n.sendNotification({ title: "Pulse", body: "Les notifications fonctionnent." });
      else toast("Notifications refusées par Windows", "err");
    } catch (e) {
      fail(e);
    }
  };

  const exportData = async () => {
    const p = await pickSavePath(`pulse-sauvegarde-${new Date().toISOString().slice(0, 10)}.json`, [{ name: "Sauvegarde Pulse", extensions: ["json"] }]);
    if (!p) return;
    try {
      await invoke("data_export", { path: p });
      toast("Sauvegarde enregistrée", "ok");
    } catch (e) {
      fail(e);
    }
  };
  const importData = async () => {
    const p = await pickFile([{ name: "Sauvegarde Pulse", extensions: ["json"] }]);
    if (!p) return;
    try {
      const r = await invoke<{ transactions: number; events: number }>("data_import", { path: p });
      notify("finance");
      notify("agenda");
      await useApp.getState().load();
      toast(`Restauration : ${r.transactions} transaction(s), ${r.events} événement(s)`, "ok");
    } catch (e) {
      toast(errorMessage(e), "err");
    }
  };

  const runConfirm = async () => {
    const what = confirm;
    setConfirm(null);
    try {
      if (what === "shopify") {
        await invoke("shopify_disconnect");
        notify("shopify");
        toast("Shopify déconnecté et identifiants supprimés", "ok");
      } else if (what === "imported") {
        const n = await invoke<number>("finance_delete_imported");
        notify("finance");
        toast(`${n} transaction(s) importée(s) supprimée(s)`, "ok");
      } else if (what === "games") {
        await invoke("data_reset", { scope: what });
        toast("Sessions de jeu effacées", "ok");
      } else if (what === "finances" || what === "agenda") {
        await invoke("data_reset", { scope: what });
        notify(what === "finances" ? "finance" : "agenda");
        toast("Données supprimées", "ok");
      } else if (what === "ui") {
        updateUi({ ...DEFAULT_UI });
        setGlass(DEFAULT_UI.glass);
        setScale(DEFAULT_UI.scale);
      }
    } catch (e) {
      fail(e);
    }
  };

  const onWidgetsDrag = (e: DragEndEvent) => {
    if (!e.over || e.active.id === e.over.id) return;
    const from = ui.widgets.findIndex((w) => w.id === e.active.id);
    const to = ui.widgets.findIndex((w) => w.id === e.over!.id);
    updateUi({ widgets: arrayMove(ui.widgets, from, to) });
  };
  const onNavDrag = (e: DragEndEvent) => {
    if (!e.over || e.active.id === e.over.id) return;
    const from = ui.navOrder.indexOf(e.active.id as PageId);
    const to = ui.navOrder.indexOf(e.over.id as PageId);
    updateUi({ navOrder: arrayMove(ui.navOrder, from, to) });
  };

  const set = <K extends keyof UiSettings>(k: K) => (v: UiSettings[K]) => updateUi({ [k]: v } as Partial<UiSettings>);

  return (
    <div>
      <div className="page-head">
        <div>
          <h1>{SETTINGS_TABS[tab].label}</h1>
          <div className="sub">{SETTINGS_TABS[tab].hint}</div>
        </div>
      </div>

      <div key={tab} className="grid settings-body">
        {tab === "look" && (
          <>
            <Glass>
              <CardTitle icon={<Palette size={15} />}>Apparence</CardTitle>
              <Row label="Thème">
                <Seg value={ui.theme} onChange={set("theme")} options={[{ value: "dark", label: "Sombre" }, { value: "light", label: "Clair" }]} />
              </Row>
              <Row label="Intensité des effets de verre" hint="Flou, transparence et reflets">
                <div style={{ width: 200 }}>
                  <Range value={glass} min={0} max={100} onChange={(v) => { setGlass(v); document.documentElement.style.setProperty("--glass", String((v / 100) * 1.6)); }} onCommit={(v) => updateUi({ glass: v })} />
                </div>
              </Row>
              <Row label="Couleur d'accentuation">
                <div className="row" style={{ gap: 8 }}>
                  {ACCENTS.map((a) => (
                    <button
                      key={a.id}
                      title={a.label}
                      aria-label={a.label}
                      onClick={() => updateUi({ accent: a.hex })}
                      style={{ width: 24, height: 24, borderRadius: "50%", border: ui.accent === a.hex ? "2px solid var(--text)" : "2px solid transparent", background: a.hex, boxShadow: `0 0 0 3px ${ui.accent === a.hex ? "rgba(127,127,127,0.25)" : "transparent"}, 0 4px 12px -4px ${a.hex}` }}
                    />
                  ))}
                </div>
              </Row>
              <Row label="Taille de l'interface" hint={`${Math.round(scale * 100)} %`}>
                <div style={{ width: 200 }}>
                  <Range value={scale * 100} min={85} max={120} step={5} onChange={(v) => setScale(v / 100)} onCommit={(v) => updateUi({ scale: v / 100 })} />
                </div>
              </Row>
              <Row label="Animations" hint="« Réduites » garde les fondus mais supprime les mouvements">
                <Seg value={ui.motion} onChange={set("motion")} options={[{ value: "full", label: "Activées" }, { value: "reduced", label: "Réduites" }, { value: "off", label: "Désactivées" }]} />
              </Row>
              <Row label="Prénom affiché" hint="Pour le message de bienvenue">
                <input className="input" style={{ width: 200 }} value={ui.userName} placeholder="Facultatif" onChange={(e) => updateUi({ userName: e.target.value })} />
              </Row>
              <div className="row" style={{ justifyContent: "flex-end", paddingTop: "0.8rem" }}>
                <button className="btn sm ghost" onClick={() => setConfirm("ui")}>
                  <RotateCcw size={13} /> Réinitialiser l'apparence et la disposition
                </button>
              </div>
            </Glass>
          </>
        )}
        {tab === "home" && (
          <>
            <Glass>
              <CardTitle icon={<LayoutGrid size={15} />}>Cartes de l'accueil</CardTitle>
              <DndContext sensors={sensors} collisionDetection={closestCenter} onDragEnd={onWidgetsDrag}>
                <SortableContext items={ui.widgets.map((w) => w.id)} strategy={verticalListSortingStrategy}>
                  {ui.widgets.map((w) => (
                    <SortRow key={w.id} id={w.id}>
                      <span style={{ flex: 1, fontSize: "0.88rem", opacity: w.visible ? 1 : 0.5 }}>{WIDGET_LABELS[w.id]}</span>
                      <button className="btn ghost sm icon-btn" onClick={() => updateUi({ widgets: ui.widgets.map((x) => (x.id === w.id ? { ...x, visible: !x.visible } : x)) })} aria-label={w.visible ? "Masquer" : "Afficher"}>
                        {w.visible ? <Eye size={15} /> : <EyeOff size={15} />}
                      </button>
                    </SortRow>
                  ))}
                </SortableContext>
              </DndContext>
            </Glass>
            <Glass delay={0.05}>
              <CardTitle icon={<Monitor size={15} />}>Ordre de la navigation</CardTitle>
              <DndContext sensors={sensors} collisionDetection={closestCenter} onDragEnd={onNavDrag}>
                <SortableContext items={ui.navOrder} strategy={verticalListSortingStrategy}>
                  {ui.navOrder.map((p) => {
                    const Icon = PAGES[p].icon;
                    return (
                      <SortRow key={p} id={p}>
                        <Icon size={16} style={{ opacity: 0.7 }} />
                        <span style={{ flex: 1, fontSize: "0.88rem" }}>{PAGES[p].label}</span>
                      </SortRow>
                    );
                  })}
                </SortableContext>
              </DndContext>
              <div className="faint" style={{ fontSize: "0.75rem", marginTop: 6 }}>Paramètres reste en bas de la barre. Raccourcis : <kbd>Ctrl</kbd> + <kbd>1</kbd>…<kbd>7</kbd>.</div>
            </Glass>
          </>
        )}
        {tab === "jarvis" && <JarvisSettings />}
        {tab === "voice" && <VoiceSettings />}
        {tab === "links" && (
          <>
            <Glass>
              <CardTitle icon={<Plug size={15} />}>Connexions et intégrations</CardTitle>
              <Row label="Shopify" hint={shop.data?.connected ? `${shop.data.config?.shopName ?? ""} · ${shop.data.config?.shopDomain} · scopes : ${shop.data.config?.scopes.join(", ") || "—"}` : "Statistiques de votre boutique"}>
                {shop.data?.connected ? (
                  <div className="row">
                    <Status ok>
                      <Store size={12} /> Connecté
                    </Status>
                    <button className="btn sm danger" onClick={() => setConfirm("shopify")}>
                      Déconnecter
                    </button>
                  </div>
                ) : (
                  <button className="btn sm" onClick={() => setPage("business")}>
                    <Link2 size={13} /> Connecter
                  </button>
                )}
              </Row>
              <Row label="Banque" hint="Saisie manuelle et import CSV disponibles. Connexion bancaire directe (agrégateur agréé DSP2) prévue.">
                <div className="row">
                  <Status>
                    <Landmark size={12} /> CSV
                  </Status>
                  <Pending />
                </div>
              </Row>
              <div style={{ padding: "0.75rem 0", borderBottom: "1px solid var(--line)" }}>
                <div style={{ fontWeight: 550, fontSize: "0.9rem", marginBottom: 8 }}>Google Agenda</div>
                <GoogleCalendarConnect />
              </div>
              <Row label="Capteurs matériels" hint={snap?.sensors.message ?? "—"}>
                <Status ok={snap?.sensors.source === "librehardwaremonitor"} warn={snap?.sensors.source !== "librehardwaremonitor"}>
                  <Cpu size={12} /> {snap ? (snap.sensors.source === "librehardwaremonitor" ? "LibreHardwareMonitor" : "Partiels") : "…"}
                </Status>
              </Row>
              <Row label="Sessions multimédias" hint={media?.error ?? (media?.supported ? `${media.sessions.length} session(s) détectée(s)` : "—")}>
                <Status ok={!!media?.supported} warn={media != null && !media.supported}>
                  <Music2 size={12} /> {media?.supported ? "Actif" : "Indisponible"}
                </Status>
              </Row>
            </Glass>
          </>
        )}
        {tab === "system" && (
          <>
            <Glass>
              <CardTitle icon={<Power size={15} />}>Système</CardTitle>
              <Row label="Démarrer avec Windows" hint="Pulse s'ouvre au premier plan à l'ouverture de session">
                {autostart == null ? <span className="faint">—</span> : <Switch on={autostart} onChange={toggleAutostart} />}
              </Row>
              <Row label="Fermer dans la zone de notification" hint="La croix masque la fenêtre ; « Quitter » depuis l'icône ferme Pulse">
                <Switch on={ui.closeToTray} onChange={set("closeToTray")} />
              </Row>
              <Row label="Actualisation des statistiques PC">
                <Seg
                  value={String(ui.refreshMs)}
                  onChange={(v) => updateUi({ refreshMs: Number(v) })}
                  options={[
                    { value: "500", label: "0,5 s" },
                    { value: "1000", label: "1 s" },
                    { value: "2000", label: "2 s" },
                    { value: "5000", label: "5 s" },
                  ]}
                />
              </Row>
              <Row label="Actualisation Shopify">
                <Seg
                  value={String(ui.businessRefreshMin)}
                  onChange={(v) => updateUi({ businessRefreshMin: Number(v) })}
                  options={[
                    { value: "1", label: "1 min" },
                    { value: "5", label: "5 min" },
                    { value: "15", label: "15 min" },
                    { value: "60", label: "1 h" },
                  ]}
                />
              </Row>
              <Row label="Mode jeu" hint="Repère les jeux en plein écran, mesure la partie et reporte les mises à jour automatiques">
                <Switch on={ui.gameMode} onChange={set("gameMode")} />
              </Row>
              <Row label="Notifications" hint="Rappels de l'agenda, bilan des parties, mises à jour">
                <div className="row">
                  <button className="btn sm ghost" onClick={testNotification} disabled={!isTauri}>
                    <Bell size={13} /> Tester
                  </button>
                  <Switch on={ui.notifications} onChange={set("notifications")} />
                </div>
              </Row>
            </Glass>
          </>
        )}
        {tab === "updates" && (
          <>
            <Glass>
              <CardTitle icon={<CloudDownload size={15} />}>Mises à jour</CardTitle>
              <Row
                label={`Version ${upd?.currentVersion ?? info?.version ?? "—"}`}
                hint={
                  !upd
                    ? "Disponible dans l'application de bureau"
                    : upd.state === "checking"
                      ? "Recherche en cours…"
                      : upd.state === "downloading"
                        ? `Téléchargement de la version ${upd.availableVersion} (${Math.round((upd.progress ?? 0) * 100)} %)`
                        : upd.state === "ready"
                          ? `Version ${upd.availableVersion} prête${upd.postponed ? " — elle s'installera quand Pulse sera réduit ou fermé" : ""}`
                          : upd.state === "installing"
                            ? "Installation…"
                            : upd.state === "error"
                              ? `Échec de la vérification : ${upd.error}`
                              : upd.lastCheck
                                ? `À jour · vérifié à ${new Date(upd.lastCheck).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" })}`
                                : "Première vérification quelques secondes après le lancement"
                }
              >
                {upd?.state === "ready" ? (
                  <button className="btn sm primary" onClick={() => invoke("updater_install_now").catch(fail)}>
                    Redémarrer et installer
                  </button>
                ) : (
                  <button className="btn sm" disabled={!isTauri || upd?.state === "checking" || upd?.state === "downloading"} onClick={() => invoke("updater_check").catch(fail)}>
                    Rechercher
                  </button>
                )}
              </Row>
              <Row label="Mises à jour automatiques" hint="Téléchargement en arrière-plan, installation signée et vérifiée, redémarrage automatique (immédiat si Pulse est réduit dans la zone de notification)">
                <Switch on={ui.autoUpdate} onChange={set("autoUpdate")} />
              </Row>
            </Glass>
          </>
        )}
        {tab === "data" && (
          <>
            <Glass>
              <CardTitle icon={<Database size={15} />}>Données et sauvegardes</CardTitle>
              <div className="faint" style={{ fontSize: "0.8rem", lineHeight: 1.5, marginBottom: 6 }}>
                Toutes vos données restent sur ce PC{info?.dataDir ? <> dans <code style={{ userSelect: "text" }}>{info.dataDir}</code></> : null}. Les jetons Shopify sont dans le Gestionnaire d'identification Windows et ne sont jamais exportés.
              </div>
              <Row label="Sauvegarde" hint="Exporter ou restaurer finances, agenda et préférences (JSON)">
                <div className="row">
                  <button className="btn sm" onClick={exportData} disabled={!isTauri}>
                    <Download size={13} /> Exporter
                  </button>
                  <button className="btn sm" onClick={importData} disabled={!isTauri}>
                    <Upload size={13} /> Restaurer
                  </button>
                </div>
              </Row>
              <Row label="Annuler les imports CSV" hint="Supprime uniquement les transactions venant de relevés importés">
                <button className="btn sm danger" onClick={() => setConfirm("imported")}>
                  Supprimer
                </button>
              </Row>
              <Row label="Effacer les finances">
                <button className="btn sm danger" onClick={() => setConfirm("finances")}>
                  Effacer
                </button>
              </Row>
              <Row label="Effacer l'agenda">
                <button className="btn sm danger" onClick={() => setConfirm("agenda")}>
                  Effacer
                </button>
              </Row>
              <Row label="Effacer les sessions de jeu">
                <button className="btn sm danger" onClick={() => setConfirm("games")}>
                  Effacer
                </button>
              </Row>
            </Glass>
          </>
        )}
        {tab === "about" && (
          <>
            <Glass>
              <CardTitle icon={<Info size={15} />}>À propos</CardTitle>
              <div className="grid" style={{ gridTemplateColumns: "1fr 1fr", gap: 10, fontSize: "0.84rem" }}>
                <div><div className="faint" style={{ fontSize: "0.72rem" }}>Version</div>{info?.version ?? "—"}</div>
                <div><div className="faint" style={{ fontSize: "0.72rem" }}>Moteur</div>Tauri {info?.tauri ?? "—"}</div>
                <div><div className="faint" style={{ fontSize: "0.72rem" }}>Plateforme</div>{info ? `${info.platform} ${info.arch}` : "—"}</div>
                <div><div className="faint" style={{ fontSize: "0.72rem" }}>API Shopify</div>{info?.shopifyApiVersion ?? "—"}</div>
              </div>
            </Glass>
          </>
        )}
      </div>

      <Confirm
        open={confirm != null}
        text={
          confirm === "shopify"
            ? "Déconnecter Shopify ? Les identifiants seront supprimés du Gestionnaire d'identification Windows."
            : confirm === "finances"
              ? "Effacer toutes les transactions, budgets et soldes de départ ? Pensez à exporter une sauvegarde avant."
              : confirm === "imported"
                ? "Supprimer toutes les transactions importées depuis des fichiers CSV ? Vos saisies manuelles sont conservées."
                : confirm === "agenda"
                ? "Effacer tous les événements de l'agenda ?"
                : confirm === "games"
                ? "Effacer tout l'historique du mode jeu ?"
                : "Revenir à l'apparence et à la disposition par défaut ?"
        }
        danger={confirm !== "ui"}
        onCancel={() => setConfirm(null)}
        onConfirm={runConfirm}
      />
    </div>
  );
}
