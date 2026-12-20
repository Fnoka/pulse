import type { ReactNode } from "react";
import { AnimatedNumber, Delta, Glass, Tip } from "./ui";
import { delta } from "../lib/format";
import { Info } from "lucide-react";

export function KpiCard({
  label,
  icon,
  value,
  prev,
  format,
  invert,
  foot,
  hint,
  delay = 0,
  loading,
}: {
  label: string;
  icon?: ReactNode;
  value: number | null | undefined;
  prev?: number | null;
  format: (v: number) => string;
  invert?: boolean;
  foot?: ReactNode;
  hint?: string;
  delay?: number;
  loading?: boolean;
}) {
  const d = prev !== undefined ? delta(value, prev) : null;
  return (
    <Glass className="kpi" hover delay={delay}>
      <div className="label">
        {icon}
        {label}
        {hint && (
          <Tip label={<span style={{ whiteSpace: "normal", display: "block", maxWidth: 260 }}>{hint}</span>}>
            <Info size={13} style={{ opacity: 0.6 }} />
          </Tip>
        )}
      </div>
      <div className={`value ${value == null && !loading ? "na" : ""}`}>
        {loading && value == null ? <div className="skeleton" style={{ height: 28, width: "60%" }} /> : value == null ? "—" : <AnimatedNumber value={value} format={format} />}
      </div>
      <div className="foot">
        {d != null && <Delta value={d} invert={invert} />}
        {foot}
      </div>
    </Glass>
  );
}
