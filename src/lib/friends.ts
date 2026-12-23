import { create } from "zustand";
import { invoke, listen } from "./ipc";
import { useApp } from "./store";
import type { FriendsStatus } from "./types";

interface Store {
  status: FriendsStatus | null;
  load: () => Promise<void>;
  start: () => void;
}

let started = false;
let pending = 0;

export const useFriends = create<Store>((set, get) => ({
  status: null,
  load: async () => {
    const status = await invoke<FriendsStatus | null>("friends_state").catch(() => null);
    if (status) set({ status });
  },
  start: () => {
    if (started) return;
    started = true;
    get().load();
    listen("friends://changed", () => {
      // Plusieurs changements d'affilée : une seule lecture.
      window.clearTimeout(pending);
      pending = window.setTimeout(() => get().load(), 40);
    });
    listen<string>("friends://linked", (name) => useApp.getState().toast(`Votre Pulse est relié à celui de ${name}`, "ok"));
  },
}));

/** L'autre Pulse : il n'y en a qu'un. À défaut, celui avec qui on n'est plus relié. */
export const person = (s: FriendsStatus | null) => (s?.config.enabled ? s.friends.find((f) => f.state !== "gone") ?? s.friends[0] : undefined);

/** Messages non lus, et demande à confirmer. */
export function waitingFor(s: FriendsStatus | null): number {
  const p = person(s);
  return p ? p.unread + (p.state === "asking" ? 1 : 0) : 0;
}

const hour = (t: number) => new Date(t).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });
/** « à 08:12 », « hier à 23:41 », « le 21 décembre à 23:41 ». */
export function sentAt(t: number): string {
  const days = Math.round((new Date(new Date().toDateString()).getTime() - new Date(new Date(t).toDateString()).getTime()) / 86_400_000);
  return `${days === 0 ? "" : days === 1 ? "hier " : `le ${new Date(t).toLocaleDateString("fr-FR", { day: "numeric", month: "long" })} `}à ${hour(t)}`;
}
