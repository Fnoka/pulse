import { create } from "zustand";
import { invoke, listen } from "./ipc";
import { useApp } from "./store";
import type { FriendsStatus } from "./types";

interface Store {
  status: FriendsStatus | null;
  /** Conversation ouverte ; gardée quand on change de page. */
  open: string | null;
  setOpen: (id: string | null) => void;
  load: () => Promise<void>;
  start: () => void;
}

let started = false;
let pending = 0;

export const useFriends = create<Store>((set, get) => ({
  status: null,
  open: null,
  setOpen: (open) => set({ open }),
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
    listen<{ id: string; name: string; text: string }>("friends://news", (n) => useApp.getState().toast(`${n.name} : ${n.text}`, "info"));
  },
}));

/** Messages non lus et demandes à confirmer. */
export const waitingFor = (s: FriendsStatus | null) => (s?.config.enabled ? s.friends.reduce((n, f) => n + f.unread + (f.state === "asking" ? 1 : 0), 0) : 0);

/** « 2 messages de Sam et Léa », ou rien. */
export function newsLine(s: FriendsStatus | null): string | null {
  if (!s?.config.enabled) return null;
  const asking = s.friends.filter((f) => f.state === "asking");
  if (asking.length) return asking.length === 1 ? `${asking[0].name} veut vous ajouter à ses amis` : `${asking.length} demandes d'amis à confirmer`;
  const from = s.friends.filter((f) => f.unread > 0);
  const n = from.reduce((t, f) => t + f.unread, 0);
  if (!n) return null;
  const names = from.map((f) => f.name);
  return `${n > 1 ? `${n} messages` : "1 message"} de ${names.length > 1 ? `${names.slice(0, -1).join(", ")} et ${names[names.length - 1]}` : names[0]}`;
}
