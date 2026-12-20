import { AnimatePresence, MotionConfig, motion } from "framer-motion";
import { lazy, Suspense, useEffect } from "react";
import { Sidebar, TitleBar } from "./components/Shell";
import { Toasts } from "./components/ui";
import { UpdateToast } from "./components/UpdateToast";
import { isTauri } from "./lib/ipc";
import { useApp, useLive } from "./lib/store";
import type { PageId } from "./lib/types";
import Home from "./pages/Home";

const Business = lazy(() => import("./pages/Business"));
const Finances = lazy(() => import("./pages/Finances"));
const Agenda = lazy(() => import("./pages/Agenda"));
const PC = lazy(() => import("./pages/PC"));
const Media = lazy(() => import("./pages/Media"));
const Settings = lazy(() => import("./pages/Settings"));

const VIEWS: Record<PageId, React.ComponentType> = {
  home: Home,
  business: Business,
  finances: Finances,
  agenda: Agenda,
  pc: PC,
  media: Media,
  settings: Settings,
};

export default function App() {
  const { ready, page, load } = useApp();
  const motionMode = useApp((s) => s.ui.motion);
  const start = useLive((s) => s.start);

  useEffect(() => {
    load();
    start();
  }, [load, start]);

  // Raccourcis clavier : Ctrl+1…7 pour naviguer.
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
      <div className="ambient">
        <i />
        <i />
        <i />
        <div className="grain" />
      </div>
      {ready && (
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
      <Toasts />
      <UpdateToast />
      {!isTauri && (
        <div className="preview-banner">
          <span className="badge demo">Aperçu navigateur — données simulées, hors application</span>
        </div>
      )}
    </MotionConfig>
  );
}
