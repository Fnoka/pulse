import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";

/** Vrai dans l'application de bureau ; faux dans un simple navigateur (aperçu de développement). */
export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

type PreviewModule = typeof import("./preview");
let preview: Promise<PreviewModule> | null = null;
const loadPreview = () => (preview ??= import("./preview"));

/**
 * Appel d'une commande du backend Rust.
 * Hors de l'application (navigateur), un module d'aperçu clairement signalé répond à la place :
 * il ne s'exécute jamais dans le logiciel installé.
 */
export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) return tauriInvoke<T>(cmd, args);
  const p = await loadPreview();
  return p.previewInvoke<T>(cmd, args);
}

export async function listen<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  if (isTauri) return tauriListen<T>(event, (e) => handler(e.payload));
  const p = await loadPreview();
  return p.previewListen<T>(event, handler);
}

export function errorMessage(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  try {
    return JSON.stringify(e);
  } catch {
    return "Erreur inconnue";
  }
}

export async function openExternal(url: string) {
  if (isTauri) {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
  } else {
    window.open(url, "_blank", "noopener");
  }
}

export async function pickFile(filters: { name: string; extensions: string[] }[]): Promise<string | null> {
  if (!isTauri) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, filters });
  return typeof r === "string" ? r : null;
}

export async function pickSavePath(defaultPath: string, filters: { name: string; extensions: string[] }[]): Promise<string | null> {
  if (!isTauri) return null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return (await save({ defaultPath, filters })) ?? null;
}
