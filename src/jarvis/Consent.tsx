import { ChevronDown, Globe, Send, X } from "lucide-react";
import { useState } from "react";
import type { ClaudeDraft } from "../lib/types";

export interface Choice {
  on: boolean;
  removed: number[];
}

const usd = (v: number) => `${v.toLocaleString("fr-FR", { minimumFractionDigits: 2, maximumFractionDigits: 2 })} $`;

/** Accord avant envoi : le texte exact, dont chaque ligne peut être retirée. */
export function Consent({ draft, onSend, onDrop }: { draft: ClaudeDraft; onSend: (c: Choice[], web: boolean) => void; onDrop: () => void }) {
  const [choices, setChoices] = useState<Choice[]>(() => draft.items.map((i) => ({ on: i.on, removed: [] })));
  const [web, setWeb] = useState(draft.web);
  const [rules, setRules] = useState(false);
  const edit = (i: number, f: (c: Choice) => Choice) => setChoices((all) => all.map((c, j) => (i === j ? f(c) : c)));
  const nothing = choices.every((c, i) => !c.on || c.removed.length === draft.items[i].lines.length);

  return (
    <div className="jv-consent">
      <div className="jv-consent-title">{draft.followUp ? "Claude a besoin d'une donnée de plus" : "Voici exactement ce qui partirait chez Claude"}</div>
      <div className="jv-consent-hint">
        {draft.followUp ? "Elle a été lue sur ce PC et n'est pas encore partie. " : ""}
        {draft.items.length > 0 && "Cliquez sur une ligne pour la retirer."}
      </div>
      {!draft.followUp && <div className="jv-sent">Question : {draft.question}</div>}
      {draft.items.map((item, i) => (
        <div key={i} className={`jv-item ${choices[i].on ? "" : "off"}`}>
          <label>
            <input type="checkbox" checked={choices[i].on} onChange={(e) => edit(i, (c) => ({ ...c, on: e.target.checked }))} />
            {item.title}
          </label>
          {item.lines.map((l, n) => {
            const removed = choices[i].removed.includes(n);
            return (
              <button
                key={n}
                type="button"
                className={removed ? "removed" : ""}
                disabled={!choices[i].on}
                aria-pressed={!removed}
                onClick={() => edit(i, (c) => ({ ...c, removed: removed ? c.removed.filter((x) => x !== n) : [...c.removed, n] }))}
              >
                {l}
              </button>
            );
          })}
        </div>
      ))}
      {!draft.followUp && (
        <>
          <label className="jv-web">
            <input type="checkbox" checked={web} onChange={(e) => setWeb(e.target.checked)} />
            <Globe size={13} /> Laisser Claude chercher sur internet
            {web && !nothing && draft.items.some((x, i) => choices[i].on && !/^(Notes de mise à jour|Contexte)/.test(x.title)) && (
              <span className="jv-warn">Avec vos données jointes, une recherche pourrait en révéler une partie.</span>
            )}
          </label>
          <button type="button" className="jv-toggle" onClick={() => setRules(!rules)} aria-expanded={rules}>
            <ChevronDown size={13} style={{ transform: rules ? "rotate(180deg)" : undefined }} /> Consignes générales jointes
          </button>
          {rules && <div className="jv-sent">{draft.system}{"\n\n"}S'y ajoute la description des consultations que Claude peut demander (finances, ventes, agenda…), sans aucune donnée.</div>}
        </>
      )}
      <div className="jv-consent-foot">
        <span className="faint">
          Environ {usd(draft.estimate)}, reste {usd(draft.remaining)} ce mois-ci. Anthropic conserve les échanges 30 jours.
        </span>
        {draft.followUp ? (
          <button type="button" className="btn sm" onClick={() => onSend(draft.items.map(() => ({ on: false, removed: [] })), web)}>
            Refuser
          </button>
        ) : (
          <button type="button" className="btn sm" onClick={onDrop}>
            <X size={13} /> Annuler
          </button>
        )}
        <button type="button" className="btn primary sm" disabled={draft.followUp && nothing} onClick={() => onSend(choices, web)}>
          <Send size={13} /> Envoyer
        </button>
      </div>
    </div>
  );
}
