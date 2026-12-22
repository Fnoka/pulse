import { Check, Trash2, Undo2 } from "lucide-react";
import type { JarvisAnswer, JarvisCard } from "../lib/types";

/** Fiches à valider : ce qui va changer, sur une ligne. Rien n'est écrit avant le clic. */
export function ActionCards({ answer, onConfirm, onDrop }: { answer: JarvisAnswer; onConfirm: (id?: string) => void; onDrop: () => void }) {
  const { actions, exclusive } = answer;
  // Plusieurs actions demandées ensemble : un seul bouton pour tout faire.
  const together = actions.length > 1 && !exclusive;
  const danger = actions.some((a) => a.danger);
  const no = (
    <button type="button" className="btn sm ghost" onClick={onDrop}>
      Non
    </button>
  );
  return (
    <div className="jv-cards">
      {actions.map((c: JarvisCard) => (
        <div key={c.id} className={`jv-card ${c.danger ? "danger" : ""}`}>
          <div className="jv-card-body">
            {c.lines.length === 0 && c.title}
            {c.lines.filter((l) => l.label !== "Attention").map((l) => <span key={l.label} title={l.label}>{l.value}</span>)}
            {c.lines.filter((l) => l.label === "Attention").map((l) => <span key={l.label} className="warn">{l.value}</span>)}
          </div>
          {!together && !exclusive && no}
          {!together && (
            <button type="button" className={`btn sm ${c.danger ? "danger" : "primary"}`} onClick={() => onConfirm(c.id)}>
              {c.danger ? <Trash2 size={13} /> : <Check size={13} />} {c.button}
            </button>
          )}
        </div>
      ))}
      {(together || exclusive) && (
        <div className="jv-cards-foot">
          {no}
          {together && (
            <button type="button" className={`btn sm ${danger ? "danger" : "primary"}`} onClick={() => onConfirm()}>
              <Check size={13} /> Tout faire
            </button>
          )}
        </div>
      )}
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
