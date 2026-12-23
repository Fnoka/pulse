/// <reference types="vite/client" />
import { create } from "zustand";
import file from "../../NOUVEAUTES.md?raw";

export interface Release {
  version: string;
  date: string;
  title: string;
  points: string[];
}

/** Nouveautés de chaque version, la plus récente en premier. Écrites dans NOUVEAUTES.md. */
export const RELEASES: Release[] = file
  .split(/^## /m)
  .slice(1)
  .map((part) => {
    const [head, ...lines] = part.split("\n");
    const [version, date, title] = head.split("|").map((x) => x.trim());
    return { version, date, title, points: lines.filter((l) => l.startsWith("- ")).map((l) => l.slice(2).trim()) };
  });

/** Compare deux numéros de version : négatif si `a` est plus ancienne. */
function compare(a: string, b: string) {
  const [x, y] = [a, b].map((v) => v.split(".").map(Number));
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}

/** Versions sorties après `seen`, jusqu'à celle installée. */
export const since = (seen: string, current: string) => RELEASES.filter((r) => compare(r.version, seen) > 0 && compare(r.version, current) <= 0);

interface Store {
  /** nouveautés affichées ; `null` : fenêtre fermée */
  shown: Release[] | null;
  show: (list: Release[] | null) => void;
}
export const useNews = create<Store>((set) => ({ shown: null, show: (shown) => set({ shown }) }));
