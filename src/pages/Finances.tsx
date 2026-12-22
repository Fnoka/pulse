import {
  ChevronLeft,
  ChevronRight,
  FileUp,
  Landmark,
  LineChart,
  PieChart,
  PiggyBank,
  Plus,
  Receipt,
  Search,
  Settings2,
  Target,
  Trash2,
  TrendingDown,
  TrendingUp,
  Wallet,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { AreaChart, Bars, Donut, Legend } from "../components/charts";
import { KpiCard } from "../components/Kpi";
import { Banner, CardTitle, Confirm, Empty, Glass, Modal, Seg, Switch, Tip } from "../components/ui";
import { notify, useAsync, useFinanceSummary, useTopic } from "../hooks/data";
import { EXPENSE_CATEGORIES, INCOME_CATEGORIES, SAVING_CATEGORY, category } from "../lib/catalog";
import { capitalize, cents, money, monthLabel, ym, ymd } from "../lib/format";
import { invoke, isTauri, pickFile } from "../lib/ipc";
import { useApp } from "../lib/store";
import type { FinanceOpening, Transaction, TxKind } from "../lib/types";

function shiftMonth(m: string, d: number) {
  const [y, mo] = m.split("-").map(Number);
  return ym(new Date(y, mo - 1 + d, 1));
}
const toCents = (s: string) => Math.round(parseFloat(s.replace(/\s/g, "").replace(",", ".")) * 100);
const fromCents = (c: number) => (c / 100).toFixed(2).replace(".", ",");

/* ---------- Ajout / modification d'une transaction ---------- */
function TxModal({ open, onClose, tx }: { open: boolean; onClose: () => void; tx: Transaction | null }) {
  const fail = useApp((s) => s.fail);
  const toast = useApp((s) => s.toast);
  const [kind, setKind] = useState<TxKind>("expense");
  const [amount, setAmount] = useState("");
  const [cat, setCat] = useState("alimentation");
  const [desc, setDesc] = useState("");
  const [date, setDate] = useState(ymd(new Date()));
  const [withdraw, setWithdraw] = useState(false);

  useEffect(() => {
    if (!open) return;
    if (tx) {
      setKind(tx.kind);
      setAmount(fromCents(Math.abs(tx.amountCents)));
      setWithdraw(tx.kind === "saving" && tx.amountCents < 0);
      setCat(tx.category);
      setDesc(tx.description);
      setDate(tx.date);
    } else {
      setKind("expense");
      setAmount("");
      setCat("alimentation");
      setDesc("");
      setDate(ymd(new Date()));
      setWithdraw(false);
    }
  }, [open, tx]);

  const cats = kind === "expense" ? EXPENSE_CATEGORIES : kind === "income" ? INCOME_CATEGORIES : [SAVING_CATEGORY];
  const changeKind = (k: TxKind) => {
    setKind(k);
    setCat(k === "expense" ? "alimentation" : k === "income" ? "salaire" : "epargne");
  };
  const valid = !Number.isNaN(toCents(amount)) && toCents(amount) > 0 && !!date;

  const save = async () => {
    const c = toCents(amount);
    const input = { kind, amountCents: kind === "saving" && withdraw ? -c : c, category: cat, description: desc, date };
    try {
      if (tx) await invoke("finance_update", { id: tx.id, input });
      else await invoke("finance_add", { input });
      toast(tx ? "Transaction modifiée" : "Transaction ajoutée", "ok");
      notify("finance");
      onClose();
    } catch (e) {
      fail(e);
    }
  };

  return (
    <Modal open={open} onClose={onClose} title={tx ? "Modifier la transaction" : "Nouvelle transaction"}>
      <div style={{ marginBottom: "1rem" }}>
        <Seg
          value={kind}
          onChange={changeKind}
          options={[
            { value: "expense", label: "Dépense" },
            { value: "income", label: "Revenu" },
            { value: "saving", label: "Épargne" },
          ]}
        />
      </div>
      <div className="form-grid">
        <label className="field">
          <span>Montant (€)</span>
          <input className="input num" inputMode="decimal" placeholder="0,00" value={amount} onChange={(e) => setAmount(e.target.value)} autoFocus />
        </label>
        <label className="field">
          <span>Date</span>
          <input className="input" type="date" value={date} onChange={(e) => setDate(e.target.value)} />
        </label>
        {kind === "saving" ? (
          <div className="field full">
            <span>Sens</span>
            <Seg value={withdraw ? "out" : "in"} onChange={(v) => setWithdraw(v === "out")} options={[{ value: "in", label: "Versement vers l'épargne" }, { value: "out", label: "Retrait de l'épargne" }]} />
          </div>
        ) : (
          <div className="field full">
            <span>Catégorie</span>
            <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
              {cats.map((c) => {
                const Icon = c.icon;
                const on = cat === c.id;
                return (
                  <button
                    key={c.id}
                    className="btn sm"
                    onClick={() => setCat(c.id)}
                    style={on ? { borderColor: c.color, background: `color-mix(in srgb, ${c.color} 18%, transparent)` } : undefined}
                  >
                    <Icon size={14} style={{ color: c.color }} />
                    {c.label}
                  </button>
                );
              })}
            </div>
          </div>
        )}
        <label className="field full">
          <span>Description</span>
          <input className="input" placeholder="Facultatif" value={desc} onChange={(e) => setDesc(e.target.value)} onKeyDown={(e) => e.key === "Enter" && valid && save()} />
        </label>
      </div>
      <div className="actions">
        <button className="btn" onClick={onClose}>
          Annuler
        </button>
        <button className="btn primary" disabled={!valid} onClick={save}>
          {tx ? "Enregistrer" : "Ajouter"}
        </button>
      </div>
    </Modal>
  );
}

/* ---------- Soldes de départ ---------- */
function OpeningModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const fail = useApp((s) => s.fail);
  const [bal, setBal] = useState("");
  const [sav, setSav] = useState("");
  useEffect(() => {
    if (!open) return;
    invoke<FinanceOpening>("finance_get_opening")
      .then((o) => {
        setBal(fromCents(o.balanceCents));
        setSav(fromCents(o.savingsCents));
      })
      .catch(fail);
  }, [open, fail]);
  const save = async () => {
    try {
      await invoke("finance_set_opening", { value: { balanceCents: toCents(bal || "0"), savingsCents: toCents(sav || "0"), currency: "EUR" } });
      notify("finance");
      onClose();
    } catch (e) {
      fail(e);
    }
  };
  return (
    <Modal open={open} onClose={onClose} title="Soldes de départ" width={480}>
      <p className="muted" style={{ marginTop: 0, fontSize: "0.86rem", lineHeight: 1.5 }}>
        Indiquez vos soldes <strong>avant</strong> la première transaction saisie. Pulse calcule ensuite le solde et l'épargne à partir de vos mouvements.
      </p>
      <div className="form-grid">
        <label className="field">
          <span>Solde du compte courant (€)</span>
          <input className="input num" inputMode="decimal" value={bal} onChange={(e) => setBal(e.target.value)} />
        </label>
        <label className="field">
          <span>Épargne (€)</span>
          <input className="input num" inputMode="decimal" value={sav} onChange={(e) => setSav(e.target.value)} />
        </label>
      </div>
      <div className="actions">
        <button className="btn" onClick={onClose}>
          Annuler
        </button>
        <button className="btn primary" onClick={save}>
          Enregistrer
        </button>
      </div>
    </Modal>
  );
}

/* ---------- Budgets ---------- */
function BudgetModal({ open, onClose, current }: { open: boolean; onClose: () => void; current: { category: string; limitCents: number }[] }) {
  const fail = useApp((s) => s.fail);
  const [vals, setVals] = useState<Record<string, string>>({});
  useEffect(() => {
    if (open) setVals(Object.fromEntries(current.map((b) => [b.category, fromCents(b.limitCents)])));
  }, [open, current]);
  const save = async () => {
    try {
      for (const c of EXPENSE_CATEGORIES) {
        const raw = vals[c.id] ?? "";
        const v = raw.trim() ? toCents(raw) : 0;
        const before = current.find((b) => b.category === c.id)?.limitCents ?? 0;
        if (!Number.isNaN(v) && v !== before) await invoke("finance_set_budget", { category: c.id, limitCents: v });
      }
      notify("finance");
      onClose();
    } catch (e) {
      fail(e);
    }
  };
  return (
    <Modal open={open} onClose={onClose} title="Budgets mensuels" width={520}>
      <p className="muted" style={{ marginTop: 0, fontSize: "0.85rem" }}>Laissez vide pour ne pas suivre une catégorie.</p>
      <div className="grid" style={{ gap: 8 }}>
        {EXPENSE_CATEGORIES.map((c) => {
          const Icon = c.icon;
          return (
            <div key={c.id} className="row" style={{ gap: 10 }}>
              <div className="chip-ico" style={{ background: `color-mix(in srgb, ${c.color} 14%, transparent)`, color: c.color, width: "2rem", height: "2rem" }}>
                <Icon size={15} />
              </div>
              <span style={{ flex: 1, fontSize: "0.9rem" }}>{c.label}</span>
              <input className="input num" style={{ width: 130, textAlign: "right" }} inputMode="decimal" placeholder="—" value={vals[c.id] ?? ""} onChange={(e) => setVals({ ...vals, [c.id]: e.target.value })} />
              <span className="faint">€</span>
            </div>
          );
        })}
      </div>
      <div className="actions">
        <button className="btn" onClick={onClose}>
          Annuler
        </button>
        <button className="btn primary" onClick={save}>
          Enregistrer
        </button>
      </div>
    </Modal>
  );
}

/* ---------- Import CSV ---------- */
type ColKey = "date" | "desc" | "amount" | "debit" | "credit" | "ref" | "cat" | "sub";
interface CsvMap extends Record<ColKey, number> {
  mode: "single" | "split";
  skipInternal: boolean;
}

/** Devine les colonnes à partir des en-têtes (formats des banques françaises). */
function guessColumns(headers: string[]): CsvMap {
  const n = headers.map((h) => h.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").trim());
  const find = (test: (h: string) => boolean) => n.findIndex(test);
  const date = find((h) => /date/.test(h) && !/valeur/.test(h));
  const desc = find((h) => /libelle|description|label|intitule|operation/.test(h) && !/date|type|pointage/.test(h));
  const amount = find((h) => /^(montant|amount|somme)/.test(h) || (/montant/.test(h) && !/date/.test(h)));
  const debit = find((h) => /debit/.test(h) && !/date/.test(h));
  const credit = find((h) => /credit/.test(h) && !/date/.test(h));
  const ref = find((h) => /^reference|^ref\b|numero d.operation/.test(h));
  const sub = find((h) => /sous.?categorie/.test(h));
  const cat = find((h) => /categorie/.test(h) && !/sous/.test(h));
  return {
    date: Math.max(0, date),
    desc: Math.max(0, desc),
    amount: Math.max(0, amount),
    debit,
    credit,
    ref,
    cat,
    sub,
    mode: debit >= 0 && credit >= 0 ? "split" : "single",
    skipInternal: true,
  };
}

function CsvModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const fail = useApp((s) => s.fail);
  const toast = useApp((s) => s.toast);
  const [path, setPath] = useState<string | null>(null);
  const [pv, setPv] = useState<{ headers: string[]; rows: string[][]; delimiter: string } | null>(null);
  const [map, setMap] = useState<CsvMap>(guessColumns([]));
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!open) {
      setPath(null);
      setPv(null);
    }
  }, [open]);
  const choose = async () => {
    const p = await pickFile([{ name: "Relevé CSV", extensions: ["csv", "txt"] }]);
    if (!p) return;
    try {
      const r = await invoke<{ headers: string[]; rows: string[][]; delimiter: string }>("finance_csv_preview", { path: p });
      setPath(p);
      setPv(r);
      setMap(guessColumns(r.headers));
    } catch (e) {
      fail(e);
    }
  };
  const opt = (v: number) => (v >= 0 ? v : null);
  const run = async () => {
    if (!path) return;
    setBusy(true);
    try {
      const r = await invoke<{ imported: number; duplicates: number; invalid: number; internalSkipped: number }>("finance_csv_import", {
        path,
        mapping: {
          dateCol: map.date,
          descriptionCol: map.desc,
          amountCol: map.mode === "single" ? map.amount : null,
          debitCol: map.mode === "split" ? opt(map.debit) : null,
          creditCol: map.mode === "split" ? opt(map.credit) : null,
          referenceCol: opt(map.ref),
          categoryCol: opt(map.cat),
          subcategoryCol: opt(map.sub),
          skipInternal: map.skipInternal,
          defaultExpenseCategory: "autres",
          defaultIncomeCategory: "autres-revenus",
        },
      });
      const parts = [`${r.imported} transaction(s) importée(s)`];
      if (r.duplicates) parts.push(`${r.duplicates} déjà présente(s)`);
      if (r.internalSkipped) parts.push(`${r.internalSkipped} virement(s) interne(s) ignoré(s)`);
      if (r.invalid) parts.push(`${r.invalid} ligne(s) illisible(s)`);
      toast(parts.join(" · "), r.imported === 0 && r.invalid > 0 ? "err" : "ok");
      notify("finance");
      if (r.imported > 0 || r.duplicates > 0) onClose();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };
  const Col = ({ label, k, optional }: { label: string; k: ColKey; optional?: boolean }) => (
    <label className="field">
      <span>{label}</span>
      <select className="input" value={map[k]} onChange={(e) => setMap({ ...map, [k]: Number(e.target.value) })}>
        {optional && <option value={-1}>— Aucune —</option>}
        {pv?.headers.map((h, i) => (
          <option key={i} value={i}>
            {h || `Colonne ${i + 1}`}
          </option>
        ))}
      </select>
    </label>
  );
  const highlight = new Set([map.date, map.desc, ...(map.mode === "single" ? [map.amount] : [map.debit, map.credit])].filter((x) => x >= 0));
  return (
    <Modal open={open} onClose={onClose} title="Importer un relevé CSV" width={780}>
      {!isTauri && <Banner kind="warn">L'import de fichiers est disponible dans l'application de bureau.</Banner>}
      {!pv ? (
        <Empty icon={<FileUp size={20} />} title="Choisissez un export CSV de votre banque" action={<button className="btn primary" onClick={choose}>Parcourir…</button>}>
          Formats français acceptés : séparateur « ; », dates JJ/MM/AAAA, montants « 1 234,56 », colonnes Débit / Crédit. Les catégories de votre banque sont reprises automatiquement et les opérations déjà importées sont ignorées.
        </Empty>
      ) : (
        <>
          <div className="form-grid" style={{ gridTemplateColumns: "repeat(3, 1fr)" }}>
            <Col label="Date" k="date" />
            <Col label="Libellé" k="desc" />
            <div className="field">
              <span>Montants</span>
              <Seg value={map.mode} onChange={(v) => setMap({ ...map, mode: v })} options={[{ value: "single", label: "Une colonne" }, { value: "split", label: "Débit / Crédit" }]} />
            </div>
            {map.mode === "single" ? (
              <Col label="Montant (négatif = dépense)" k="amount" />
            ) : (
              <>
                <Col label="Débit" k="debit" optional />
                <Col label="Crédit" k="credit" optional />
              </>
            )}
            <Col label="Référence (facultatif)" k="ref" optional />
            <Col label="Catégorie de la banque" k="cat" optional />
            <Col label="Sous-catégorie" k="sub" optional />
          </div>
          <div className="row" style={{ justifyContent: "space-between", marginTop: "0.9rem" }}>
            <div>
              <div style={{ fontSize: "0.86rem", fontWeight: 550 }}>Ignorer les virements internes</div>
              <div className="faint" style={{ fontSize: "0.75rem" }}>Mouvements entre vos propres comptes, marqués comme tels par la banque</div>
            </div>
            <Switch on={map.skipInternal} onChange={(v) => setMap({ ...map, skipInternal: v })} />
          </div>
          <div style={{ marginTop: "1rem", overflow: "auto", maxHeight: 220, border: "1px solid var(--line)", borderRadius: 12 }}>
            <table style={{ width: "100%", borderCollapse: "collapse", fontSize: "0.76rem" }}>
              <thead>
                <tr>
                  {pv.headers.map((h, i) => (
                    <th key={i} style={{ textAlign: "left", padding: "6px 10px", borderBottom: "1px solid var(--line)", color: highlight.has(i) ? "var(--accent)" : "var(--text-2)", fontWeight: 560, whiteSpace: "nowrap" }}>
                      {h}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {pv.rows.map((r, i) => (
                  <tr key={i}>
                    {r.map((c, j) => (
                      <td key={j} style={{ padding: "5px 10px", borderBottom: "1px solid var(--line)", whiteSpace: "nowrap", opacity: highlight.has(j) ? 1 : 0.55 }}>
                        {c}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="actions">
            <button className="btn" onClick={choose}>
              Autre fichier
            </button>
            <button className="btn primary" onClick={run} disabled={busy}>
              {busy ? "Import…" : "Importer"}
            </button>
          </div>
        </>
      )}
    </Modal>
  );
}

/* ---------- Page ---------- */
export default function Finances() {
  const fail = useApp((s) => s.fail);
  const [month, setMonth] = useState(ym(new Date()));
  const { data: f, loading } = useFinanceSummary(month);
  const [kindFilter, setKindFilter] = useState<"" | TxKind>("");
  const [search, setSearch] = useState("");
  const txs = useAsync(() => invoke<Transaction[]>("finance_list", { filter: { month, kind: kindFilter || null, search: search || null } }), [month, kindFilter, search]);
  useTopic("finance", txs.reload);
  const [txModal, setTxModal] = useState<{ open: boolean; tx: Transaction | null }>({ open: false, tx: null });
  const [opening, setOpening] = useState(false);
  const [budgets, setBudgets] = useState(false);
  const [csv, setCsv] = useState(false);
  const [del, setDel] = useState<Transaction | null>(null);

  const cur = f?.currency ?? "EUR";
  const m = (c: number) => cents(c, cur);
  const isCurrentMonth = month === ym(new Date());

  // Recharge la liste à chaque modification.
  const reloadAll = () => {
    notify("finance");
    txs.reload();
  };
  useEffect(() => {
    txs.reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [f]);

  const remove = async () => {
    if (!del) return;
    try {
      await invoke("finance_delete", { id: del.id });
      setDel(null);
      reloadAll();
    } catch (e) {
      fail(e);
    }
  };

  const catItems = useMemo(() => (f?.byCategory ?? []).map((c) => ({ label: category(c.category).label, value: c.amountCents / 100, color: category(c.category).color })), [f]);

  return (
    <div>
      <div className="page-head">
        <div>
          <h1>Finances</h1>
          <div className="sub">Chaque euro à sa place, chaque mois sous contrôle.</div>
        </div>
        <div className="row" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
          <div className="row glass" style={{ padding: "3px", borderRadius: 13, gap: 2 }}>
            <button className="btn ghost sm icon-btn" onClick={() => setMonth(shiftMonth(month, -1))} aria-label="Mois précédent">
              <ChevronLeft size={16} />
            </button>
            <span style={{ minWidth: 130, textAlign: "center", fontSize: "0.86rem", fontWeight: 560 }}>{capitalize(monthLabel(month))}</span>
            <button className="btn ghost sm icon-btn" onClick={() => setMonth(shiftMonth(month, 1))} aria-label="Mois suivant">
              <ChevronRight size={16} />
            </button>
          </div>
          <Tip label="Soldes de départ">
            <button className="btn icon-btn" onClick={() => setOpening(true)} aria-label="Soldes de départ">
              <Settings2 size={16} />
            </button>
          </Tip>
          <button className="btn" onClick={() => setCsv(true)}>
            <FileUp size={15} /> Importer CSV
          </button>
          <button className="btn primary" onClick={() => setTxModal({ open: true, tx: null })}>
            <Plus size={16} /> Transaction
          </button>
        </div>
      </div>

      {f && !f.hasData && (
        <div style={{ marginBottom: "1rem" }}>
          <Banner>
            <strong>Commencez en deux minutes.</strong> Renseignez vos{" "}
            <a className="link" onClick={() => setOpening(true)}>soldes de départ</a>, puis ajoutez vos revenus et dépenses ou{" "}
            <a className="link" onClick={() => setCsv(true)}>importez un relevé CSV</a>. Aucune connexion bancaire n'est nécessaire.
          </Banner>
        </div>
      )}

      <div className="kpis" style={{ marginBottom: "1rem" }}>
        <KpiCard label="Solde bancaire" icon={<Landmark size={14} />} value={f ? f.balanceCents / 100 : null} format={(v) => money(v, cur)} foot="aujourd'hui" loading={loading} />
        <KpiCard label="Revenus du mois" icon={<TrendingUp size={14} />} value={f ? f.monthIncomeCents / 100 : null} prev={f ? f.prevMonthIncomeCents / 100 : null} format={(v) => money(v, cur)} foot="vs mois précédent" loading={loading} delay={0.03} />
        <KpiCard label="Dépenses du mois" icon={<TrendingDown size={14} />} value={f ? f.monthExpenseCents / 100 : null} prev={f ? f.prevMonthExpenseCents / 100 : null} invert format={(v) => money(v, cur)} foot="vs mois précédent" loading={loading} delay={0.06} />
        <KpiCard label="Épargne totale" icon={<PiggyBank size={14} />} value={f ? f.savingsCents / 100 : null} format={(v) => money(v, cur)} foot={f && f.monthSavingCents !== 0 ? `${f.monthSavingCents > 0 ? "+" : ""}${m(f.monthSavingCents)} ce mois` : undefined} loading={loading} delay={0.09} />
        <KpiCard
          label="Budget restant"
          icon={<Target size={14} />}
          value={f?.budgetRemainingCents != null ? f.budgetRemainingCents / 100 : null}
          format={(v) => money(v, cur)}
          foot={f?.budgetTotalCents ? `sur ${m(f.budgetTotalCents)}` : <a className="link" onClick={() => setBudgets(true)}>Définir des budgets</a>}
          loading={loading}
          delay={0.12}
        />
        <KpiCard label="Patrimoine" icon={<Wallet size={14} />} value={f ? f.netWorthCents / 100 : null} prev={f?.series.at(-2)?.netWorthCents != null ? f.series.at(-2)!.netWorthCents / 100 : null} format={(v) => money(v, cur)} foot="solde + épargne" loading={loading} delay={0.15} />
      </div>

      <div className="grid cols-3" style={{ marginBottom: "1rem" }}>
        <Glass className="span-2" delay={0.1}>
          <CardTitle icon={<LineChart size={15} />} right={<Legend items={[{ name: "Patrimoine", color: "var(--accent)" }, { name: "Solde", color: "var(--cat-1)" }, { name: "Épargne", color: "var(--cat-3)" }]} />}>
            Évolution du patrimoine
          </CardTitle>
          <AreaChart
            height={240}
            format={(v) => money(v, cur, true)}
            xFormat={(l) => monthLabel(l, true)}
            xTicks={12}
            series={[
              { key: "nw", name: "Patrimoine", color: "var(--accent)" },
              { key: "bal", name: "Solde", color: "var(--cat-1)", fill: false },
              { key: "sav", name: "Épargne", color: "var(--cat-3)", fill: false },
            ]}
            data={(f?.series ?? []).map((s) => ({ label: s.month, values: { nw: s.netWorthCents / 100, bal: s.balanceCents / 100, sav: s.savingsCents / 100 } }))}
            min={Math.min(0, ...(f?.series ?? []).map((s) => Math.min(s.balanceCents, s.savingsCents) / 100))}
          />
        </Glass>
        <Glass delay={0.14}>
          <CardTitle icon={<PieChart size={15} />}>Répartition des dépenses</CardTitle>
          {catItems.length === 0 ? (
            <div className="faint" style={{ textAlign: "center", padding: "3rem 0", fontSize: "0.86rem" }}>Aucune dépense ce mois-ci</div>
          ) : (
            <div className="row" style={{ gap: "1.1rem" }}>
              <Donut items={catItems} size={148} thickness={14} format={(v) => money(v, cur)} center={<div><div className="faint" style={{ fontSize: "0.7rem" }}>Total</div><div className="num" style={{ fontWeight: 620 }}>{m(f!.monthExpenseCents)}</div></div>} />
              <div className="grid" style={{ gap: 6, flex: 1, minWidth: 0 }}>
                {f!.byCategory.slice(0, 7).map((c) => {
                  const cat = category(c.category);
                  const d = c.prevAmountCents ? ((c.amountCents - c.prevAmountCents) / c.prevAmountCents) * 100 : null;
                  return (
                    <div key={c.category} className="row" style={{ gap: 7, fontSize: "0.78rem" }}>
                      <i style={{ width: 8, height: 8, borderRadius: 2, background: cat.color, flexShrink: 0 }} />
                      <span className="ellipsis muted" style={{ flex: 1 }}>{cat.label}</span>
                      <span className="num">{m(c.amountCents)}</span>
                      {d != null && (
                        <Tip label="vs mois précédent">
                          <span className="num faint" style={{ fontSize: "0.7rem", width: 38, textAlign: "right" }}>
                            {d > 0 ? "+" : ""}
                            {d.toFixed(0)}%
                          </span>
                        </Tip>
                      )}
                    </div>
                  );
                })}
              </div>
            </div>
          )}
        </Glass>
        <Glass className="span-2" delay={0.16}>
          <CardTitle icon={<Receipt size={15} />} right={<Legend items={[{ name: "Revenus", color: "var(--cat-1)" }, { name: "Dépenses", color: "var(--cat-2)" }]} />}>
            Revenus et dépenses par mois
          </CardTitle>
          <Bars
            height={220}
            format={(v) => money(v, cur, true)}
            xFormat={(l) => monthLabel(l, true)}
            series={[
              { key: "inc", name: "Revenus", color: "var(--cat-1)" },
              { key: "exp", name: "Dépenses", color: "var(--cat-2)" },
            ]}
            data={(f?.series ?? []).map((s) => ({ label: s.month, values: { inc: s.incomeCents / 100, exp: s.expenseCents / 100 } }))}
          />
        </Glass>
        <Glass delay={0.18}>
          <CardTitle
            icon={<Target size={15} />}
            right={
              <button className="btn ghost sm" onClick={() => setBudgets(true)}>
                Modifier
              </button>
            }
          >
            Budgets par catégorie
          </CardTitle>
          {!f?.budgets.length ? (
            <Empty icon={<Target size={18} />} title="Aucun budget" action={<button className="btn sm" onClick={() => setBudgets(true)}>Définir des budgets</button>}>
              Fixez un plafond mensuel par catégorie pour suivre vos dépenses.
            </Empty>
          ) : (
            <div className="grid" style={{ gap: 13 }}>
              {f.budgets.map((b) => {
                const c = category(b.category);
                const p = (b.spentCents / b.limitCents) * 100;
                return (
                  <div key={b.category}>
                    <div className="row" style={{ justifyContent: "space-between", fontSize: "0.82rem", marginBottom: 5 }}>
                      <span className="row" style={{ gap: 7 }}>
                        <c.icon size={14} style={{ color: c.color }} />
                        {c.label}
                      </span>
                      <span className="num">
                        {m(b.spentCents)} <span className="faint">/ {m(b.limitCents)}</span>
                      </span>
                    </div>
                    <div className={`bar ${p > 100 ? "over" : p > 85 ? "warn" : ""}`}>
                      <i style={{ width: `${Math.min(100, p)}%` }} />
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </Glass>
      </div>

      <Glass delay={0.2}>
        <CardTitle
          icon={<Receipt size={15} />}
          right={
            <div className="row">
              <div style={{ position: "relative" }}>
                <Search size={14} style={{ position: "absolute", left: 10, top: 10, opacity: 0.5 }} />
                <input className="input" style={{ height: "2.1rem", paddingLeft: 30, width: 200 }} placeholder="Rechercher" value={search} onChange={(e) => setSearch(e.target.value)} />
              </div>
              <Seg
                value={kindFilter}
                onChange={setKindFilter}
                options={[
                  { value: "", label: "Tout" },
                  { value: "expense", label: "Dépenses" },
                  { value: "income", label: "Revenus" },
                  { value: "saving", label: "Épargne" },
                ]}
              />
            </div>
          }
        >
          Transactions · {capitalize(monthLabel(month))}
        </CardTitle>
        {txs.data && txs.data.length === 0 ? (
          <Empty icon={<Receipt size={18} />} title="Aucune transaction" action={<button className="btn sm primary" onClick={() => setTxModal({ open: true, tx: null })}><Plus size={14} /> Ajouter</button>}>
            {isCurrentMonth ? "Ajoutez votre première transaction du mois." : "Rien d'enregistré pour ce mois."}
          </Empty>
        ) : (
          <div className="list">
            {(txs.data ?? []).map((t) => {
              const c = category(t.category);
              const sign = t.kind === "income" ? "+" : t.kind === "expense" ? "−" : t.amountCents < 0 ? "↩" : "→";
              return (
                <div key={t.id} className="list-item" style={{ cursor: "pointer" }} onClick={() => setTxModal({ open: true, tx: t })}>
                  <div className="chip-ico" style={{ background: `color-mix(in srgb, ${c.color} 14%, transparent)`, color: c.color }}>
                    <c.icon size={16} />
                  </div>
                  <div style={{ flex: 1, minWidth: 0 }}>
                    <div className="ellipsis" style={{ fontWeight: 550, fontSize: "0.9rem" }}>
                      {t.description || c.label}
                    </div>
                    <div className="faint" style={{ fontSize: "0.75rem" }}>
                      {c.label} · {new Date(`${t.date}T00:00`).toLocaleDateString("fr-FR", { day: "numeric", month: "short" })}
                      {t.source === "csv" && " · importé"}
                    </div>
                  </div>
                  <div className="num" style={{ fontWeight: 620, color: t.kind === "income" ? "var(--pos)" : undefined }}>
                    {sign} {m(Math.abs(t.amountCents))}
                  </div>
                  <button
                    className="btn ghost sm icon-btn"
                    aria-label="Supprimer"
                    onClick={(e) => {
                      e.stopPropagation();
                      setDel(t);
                    }}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              );
            })}
          </div>
        )}
      </Glass>

      <TxModal open={txModal.open} tx={txModal.tx} onClose={() => { setTxModal({ open: false, tx: null }); txs.reload(); }} />
      <OpeningModal open={opening} onClose={() => setOpening(false)} />
      <BudgetModal open={budgets} onClose={() => setBudgets(false)} current={f?.budgets ?? []} />
      <CsvModal open={csv} onClose={() => { setCsv(false); txs.reload(); }} />
      <Confirm open={!!del} text={<>Supprimer « {del?.description || (del && category(del.category).label)} » ({del && m(del.amountCents)}) ? Cette action est définitive.</>} onCancel={() => setDel(null)} onConfirm={remove} />
    </div>
  );
}
