import { AnimatePresence, MotionConfig, motion } from "framer-motion";
import { lazy, Suspense, useEffect } from "react";
import { Sidebar, TitleBar } from "./components/Shell";
import { Splash, useIntro } from "./components/Splash";
import { MessageNotice } from "./components/MessageNotice";
import { Toasts } from "./components/ui";
import { UpdateToast } from "./components/UpdateToast";
import { WhatsNew } from "./components/WhatsNew";
import { notify } from "./hooks/data";
import { isTauri, listen } from "./lib/ipc";
import { useFriends } from "./lib/friends";
import { useApp, useLive } from "./lib/store";
import type { PageId } from "./lib/types";
import Home from "./pages/Home";

const loaders = {
  business: () => import("./pages/Business"),
  finances: () => import("./pages/Finances"),
  agenda: () => import("./pages/Agenda"),
  friends: () => import("./pages/Friends"),
  pc: () => import("./pages/PC"),
  media: () => import("./pages/Media"),
  settings: () => import("./pages/Settings"),
};
const Business = lazy(loaders.business);
const Finances = lazy(loaders.finances);
const Agenda = lazy(loaders.agenda);
const Friends = lazy(loaders.friends);
const PC = lazy(loaders.pc);
const Media = lazy(loaders.media);
const Settings = lazy(loaders.settings);

const VIEWS: Record<PageId, React.ComponentType> = {
  home: Home,
  business: Business,
  finances: Finances,
  agenda: Agenda,
  friends: Friends,
  pc: PC,
  media: Media,
  settings: Settings,
};

export default function App() {
  const { ready, page, load } = useApp();
  const motionMode = useApp((s) => s.ui.motion);
  const start = useLive((s) => s.start);
  const startFriends = useFriends((s) => s.start);
  const intro = useIntro(ready);
  // L'interface est montée quand l'animation de lancement s'ouvre : ses entrées en cascade s'enchaînent.
  const shown = intro.phase === "reveal" || intro.phase === "done";

  useEffect(() => {
    load();
    start();
    startFriends();
  }, [load, start, startFriends]);

  // Jarvis a modifié quelque chose : les pages ouvertes se mettent à jour.
  useEffect(() => {
    const offs = [
      listen<string>("jarvis://changed", (topic) => {
        if (topic === "ui") useApp.getState().load();
        else if (topic === "finance" || topic === "agenda") notify(topic);
      }),
      listen<PageId>("jarvis://page", (p) => useApp.getState().setPage(p)),
    ];
    return () => offs.forEach((o) => o.then((off) => off()));
  }, []);

  // Une fois l'application affichée, les autres pages sont préchargées : la navigation est immédiate.
  useEffect(() => {
    if (intro.phase === "done") Object.values(loaders).forEach((f) => f().catch(() => {}));
  }, [intro.phase]);

  // Raccourcis clavier : Ctrl+1…8 pour naviguer.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.altKey || e.shiftKey) return;
      const order = [...useApp.getState().ui.navOrder, "settings" as PageId];
      const i = Number(e.key) - 1;
      if (i >= 0 && i < order.length) {
        e.preventDefault();
        useApp.getState().setPage(order[i]);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const View = VIEWS[page];
  const reduced = motionMode !== "full";

  return (
    <MotionConfig reducedMotion={reduced ? "always" : "never"}>
      {/* Fond flouté et animé, coûteux : absent tant que l'écran de lancement le recouvre. */}
      {shown && (
        <div className="ambient">
          <i />
          <i />
          <i />
          <div className="grain" />
        </div>
      )}
      {shown && (
        <div className="app">
          <TitleBar />
          <Sidebar />
          <main className="main">
            <AnimatePresence mode="wait">
              <motion.div
                key={page}
                className="page"
                initial={{ opacity: 0, y: reduced ? 0 : 12, filter: reduced ? "none" : "blur(8px)" }}
                animate={{ opacity: 1, y: 0, filter: "blur(0px)" }}
                exit={{ opacity: 0, y: reduced ? 0 : -8, filter: reduced ? "none" : "blur(6px)" }}
                transition={{ duration: motionMode === "off" ? 0 : 0.32, ease: [0.22, 1, 0.36, 1] }}
              >
                <Suspense fallback={null}>
                  <View />
                </Suspense>
              </motion.div>
            </AnimatePresence>
          </main>
        </div>
      )}
      {shown && <MessageNotice />}
      <WhatsNew ready={intro.phase === "done"} />
      <Toasts />
      <UpdateToast />
      <Splash {...intro} />
      {!isTauri && (
        <div className="preview-banner">
          <span className="badge demo">Aperçu navigateur — données simulées, hors application</span>
        </div>
      )}
    </MotionConfig>
  );
}
