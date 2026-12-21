import { motion } from "framer-motion";
import { Activity, Briefcase, CalendarDays, Cpu, Home, Minus, Music2, Settings, Square, Wallet, X } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useRef } from "react";
import { isTauri } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { PageId } from "../lib/types";
import { Tip } from "./ui";

export const PAGES: Record<PageId, { label: string; icon: LucideIcon }> = {
  home: { label: "Accueil", icon: Home },
  business: { label: "Business", icon: Briefcase },
  finances: { label: "Finances", icon: Wallet },
  agenda: { label: "Agenda", icon: CalendarDays },
  pc: { label: "PC", icon: Cpu },
  media: { label: "Média", icon: Music2 },
  settings: { label: "Paramètres", icon: Settings },
};

async function win() {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow();
}

export function TitleBar() {
  return (
    <div className="titlebar" data-tauri-drag-region>
      <div className="brand" data-tauri-drag-region>
        <Activity size={14} strokeWidth={2.4} style={{ color: "var(--accent)" }} />
        PULSE
      </div>
      <div className="drag" data-tauri-drag-region />
      {isTauri && (
        <>
          <button className="winbtn" aria-label="Réduire" onClick={async () => (await win()).minimize()}>
            <Minus size={15} />
          </button>
          <button className="winbtn" aria-label="Agrandir" onClick={async () => (await win()).toggleMaximize()}>
            <Square size={12} />
          </button>
          <button className="winbtn close" aria-label="Fermer" onClick={async () => (await win()).close()}>
            <X size={16} />
          </button>
        </>
      )}
    </div>
  );
}

function NavButton({ id, active, onClick }: { id: PageId; active: boolean; onClick: () => void }) {
  const { label, icon: Icon } = PAGES[id];
  return (
    <Tip label={label} side="right">
      <button className={`nav-item ${active ? "active" : ""}`} onClick={onClick} aria-label={label} aria-current={active ? "page" : undefined}>
        {active && (
          <>
            <motion.i className="nav-pill" layoutId="nav-pill" transition={{ type: "spring", stiffness: 420, damping: 34 }} />
            <motion.i className="nav-dot" layoutId="nav-dot" transition={{ type: "spring", stiffness: 420, damping: 34 }} />
          </>
        )}
        <motion.span whileHover={{ scale: 1.08 }} transition={{ type: "spring", stiffness: 500, damping: 25 }} style={{ display: "grid", zIndex: 1 }}>
          <Icon size={20} strokeWidth={1.8} />
        </motion.span>
      </button>
    </Tip>
  );
}

export function Sidebar() {
  const page = useApp((s) => s.page);
  const setPage = useApp((s) => s.setPage);
  const order = useApp((s) => s.ui.navOrder);
  const ref = useRef<HTMLElement>(null);
  const raf = useRef(0);
  // Halo lumineux qui suit la souris, limité à la barre latérale.
  const onMove = (e: React.MouseEvent) => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const x = e.clientX - r.left;
    const y = e.clientY - r.top;
    cancelAnimationFrame(raf.current);
    raf.current = requestAnimationFrame(() => {
      el.style.setProperty("--mx", `${x}px`);
      el.style.setProperty("--my", `${y}px`);
      el.style.setProperty("--glow", "1");
    });
  };
  const onLeave = () => {
    cancelAnimationFrame(raf.current);
    ref.current?.style.setProperty("--glow", "0");
  };
  return (
    <motion.nav
      ref={ref}
      className="glass sidebar"
      onMouseMove={onMove}
      onMouseLeave={onLeave}
      initial={{ opacity: 0, x: -16 }}
      animate={{ opacity: 1, x: 0 }}
      transition={{ duration: 0.6, ease: [0.22, 1, 0.36, 1] }}
    >
      <i className="sidebar-glow" aria-hidden />
      <i className="sidebar-rim" aria-hidden />
      {order.map((id) => (
        <NavButton key={id} id={id} active={page === id} onClick={() => setPage(id)} />
      ))}
      <div className="sep" />
      <NavButton id="settings" active={page === "settings"} onClick={() => setPage("settings")} />
    </motion.nav>
  );
}
