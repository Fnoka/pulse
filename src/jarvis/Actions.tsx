import { Check, Trash2, Undo2, X } from "lucide-react";
import type { JarvisAnswer, JarvisCard } from "../lib/types";

/** Fiches à valider : ce qui va changer, ligne par ligne. Rien n'est écrit avant le clic. */
export function ActionCards({ answer, onConfirm, onDrop }: { answer: JarvisAnswer; onConfirm: (id?: string) => void; onDrop: () => void }) {
  const { actions, exclusive } = answer;
  // Plusieurs actions demandées ensemble : un seul bouton pour tout faire.
  const together = actions.length > 1 && !exclusive;
  const danger = actions.some((a) => a.danger);
  return (
    <div className="jv-cards">
      {actions.map((c: JarvisCard) => (
        <div key={c.id} className={`jv-card ${c.danger ? "danger" : ""}`}>
          <div className="jv-card-body">
            <div className="jv-card-title">{c.title}</div>
            <dl>
              {c.lines.map((l) => (
                <div key={l.label} className={l.label === "Attention" ? "warn" : ""}>
                  <dt>{l.label}</dt>
                  <dd>{l.value}</dd>
                </div>
              ))}
            </dl>
          </div>
          {!together && (
            <button type="button" className={`btn sm ${c.danger ? "danger" : "primary"}`} onClick={() => onConfirm(c.id)}>
              {c.danger ? <Trash2 size={13} /> : <Check size={13} />} {c.button}
            </button>
          )}
        </div>
      ))}
      <div className="jv-cards-foot">
        <span className="faint">{danger || exclusive ? "Un clic est nécessaire pour confirmer." : "Vous pouvez aussi répondre « oui »."}</span>
        <button type="button" className="btn sm ghost" onClick={onDrop}>
          <X size={13} /> Ne rien faire
        </button>
        {together && (
          <button type="button" className={`btn sm ${danger ? "danger" : "primary"}`} onClick={() => onConfirm()}>
            <Check size={13} /> Tout confirmer
          </button>
        )}
      </div>
    </div>
  );
}

export function UndoButton({ onUndo }: { onUndo: () => void }) {
  return (
    <button type="button" className="btn sm" onClick={onUndo}>
      <Undo2 size={13} /> Annuler
    </button>
  );
}
