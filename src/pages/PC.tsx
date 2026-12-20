import { Clock, Cpu, ExternalLink, Gauge, HardDrive, MemoryStick, MonitorSmartphone, Network, Thermometer } from "lucide-react";
import { AreaChart, Legend, Ring } from "../components/charts";
import { Banner, CardTitle, Glass, Tip } from "../components/ui";
import { bytes, duration, speed } from "../lib/format";
import { openExternal } from "../lib/ipc";
import { useLive } from "../lib/store";

function Stat({ label, value, hint }: { label: string; value: React.ReactNode; hint?: string }) {
  const content = (
    <div>
      <div className="faint" style={{ fontSize: "0.72rem", fontWeight: 550 }}>{label}</div>
      <div className="num" style={{ fontSize: "1.02rem", fontWeight: 600, marginTop: 2 }}>{value}</div>
    </div>
  );
  return hint ? <Tip label={<span style={{ whiteSpace: "normal", display: "block", maxWidth: 260 }}>{hint}</span>}>{content}</Tip> : content;
}

const temp = (c: number | null | undefined) =>
  c == null ? <span className="faint" style={{ fontWeight: 450, fontSize: "0.85rem" }}>indisponible</span> : (
    <span style={{ color: c >= 85 ? "var(--neg)" : c >= 72 ? "var(--warn)" : undefined }}>{c.toFixed(0)} °C</span>
  );

function RingValue({ v, label }: { v: number | null; label: string }) {
  return (
    <div>
      <div className="num" style={{ fontSize: "1.35rem", fontWeight: 640, letterSpacing: "-0.02em" }}>{v == null ? "—" : `${v.toFixed(0)}%`}</div>
      <div className="faint" style={{ fontSize: "0.66rem", marginTop: -2 }}>{label}</div>
    </div>
  );
}

export default function PC() {
  const s = useLive((st) => st.snapshot);
  const hist = useLive((st) => st.history);
  const tLabel = (ts: string) => new Date(Number(ts)).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  const tempHint = "Températures fournies par LibreHardwareMonitor (CPU, disques) et par le pilote graphique via Windows (GPU).";

  if (!s) {
    return (
      <div>
        <div className="page-head">
          <div>
            <h1>PC</h1>
            <div className="sub">Connexion aux capteurs…</div>
          </div>
        </div>
        <div className="grid cols-2">
          {[0, 1, 2, 3].map((i) => (
            <div key={i} className="glass card skeleton" style={{ height: 260 }} />
          ))}
        </div>
      </div>
    );
  }

  const g = s.gpus;
  return (
    <div>
      <div className="page-head">
        <div>
          <h1>PC</h1>
          <div className="sub row" style={{ gap: 10 }}>
            <span className="badge ok live">
              <span className="dot" /> Temps réel
            </span>
            <span>{s.hostname}</span>
            <span className="faint">·</span>
            <span>{s.os}</span>
          </div>
        </div>
        <div className="row glass" style={{ padding: "0.55rem 0.9rem", borderRadius: 14, gap: 8, fontSize: "0.85rem" }}>
          <Clock size={15} style={{ opacity: 0.7 }} />
          <span className="muted">Allumé depuis</span>
          <span className="num" style={{ fontWeight: 600 }}>{duration(s.uptimeSecs)}</span>
        </div>
      </div>

      {s.sensors.source !== "librehardwaremonitor" && (
        <div style={{ marginBottom: "1rem" }}>
          <Banner kind="warn">
            <strong>Températures CPU et disques indisponibles.</strong> {s.sensors.message}{" "}
            {s.sensors.source === "none" && (
              <a className="link" onClick={() => openExternal("https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases")}>
                Télécharger LibreHardwareMonitor <ExternalLink size={11} />
              </a>
            )}
          </Banner>
        </div>
      )}

      <div className="grid cols-2">
        {/* CPU */}
        <Glass>
          <CardTitle icon={<Cpu size={15} />}>Processeur</CardTitle>
          <div className="row" style={{ gap: "1.3rem", alignItems: "center" }}>
            <Ring value={s.cpu.usage} size={104} stroke={8}>
              <RingValue v={s.cpu.usage} label="utilisation" />
            </Ring>
            <div style={{ flex: 1, minWidth: 0 }}>
              <div className="ellipsis" style={{ fontWeight: 600, marginBottom: 10 }}>{s.cpu.name}</div>
              <div className="grid" style={{ gridTemplateColumns: "repeat(3, 1fr)", gap: 10 }}>
                <Stat label="Fréquence" value={s.cpu.frequencyMhz ? `${(s.cpu.frequencyMhz / 1000).toFixed(2)} GHz` : <span className="faint">—</span>} hint="Fréquence effective calculée par Windows (compteur « % Processor Performance »)." />
                <Stat label="Température" value={temp(s.cpu.temperatureC)} hint={tempHint} />
                <Stat label="Cœurs / threads" value={`${s.cpu.physicalCores ?? "?"} / ${s.cpu.logicalCores}`} />
              </div>
            </div>
          </div>
          <div style={{ display: "grid", gridTemplateColumns: `repeat(${Math.min(16, s.cpu.perCore.length)}, 1fr)`, gap: 3, marginTop: 14, height: 34, alignItems: "end" }}>
            {s.cpu.perCore.slice(0, 32).map((c, i) => (
              <Tip key={i} label={`Thread ${i + 1} : ${c.toFixed(0)} %`}>
                <div style={{ width: "100%", height: 34, display: "flex", alignItems: "flex-end", background: "rgba(127,127,127,0.1)", borderRadius: 4, overflow: "hidden" }}>
                  <div style={{ width: "100%", height: `${Math.max(3, c)}%`, background: "linear-gradient(180deg, var(--accent), rgba(var(--accent-rgb),0.45))", borderRadius: "4px 4px 0 0", transition: "height 600ms cubic-bezier(.22,1,.36,1)" }} />
                </div>
              </Tip>
            ))}
          </div>
          <div style={{ marginTop: 14 }}>
            <AreaChart height={130} max={100} format={(v) => `${v.toFixed(0)}%`} xFormat={tLabel} xTicks={4} series={[{ key: "cpu", name: "CPU", color: "var(--accent)" }]} data={hist.map((h) => ({ label: String(h.ts), values: { cpu: h.cpu } }))} />
          </div>
        </Glass>

        {/* RAM */}
        <Glass delay={0.05}>
          <CardTitle icon={<MemoryStick size={15} />}>Mémoire vive</CardTitle>
          <div className="row" style={{ gap: "1.3rem", alignItems: "center" }}>
            <Ring value={s.memory.usage} size={104} stroke={8}>
              <RingValue v={s.memory.usage} label="utilisée" />
            </Ring>
            <div className="grid" style={{ gridTemplateColumns: "repeat(3, 1fr)", gap: 10, flex: 1 }}>
              <Stat label="Totale" value={bytes(s.memory.total)} />
              <Stat label="Utilisée" value={bytes(s.memory.used)} />
              <Stat label="Disponible" value={bytes(s.memory.available)} />
            </div>
          </div>
          <div style={{ marginTop: 14 + 48 }}>
            <AreaChart height={130} max={100} format={(v) => `${v.toFixed(0)}%`} xFormat={tLabel} xTicks={4} series={[{ key: "ram", name: "RAM", color: "var(--accent)" }]} data={hist.map((h) => ({ label: String(h.ts), values: { ram: h.ram } }))} />
          </div>
        </Glass>

        {/* GPU */}
        {g.length === 0 ? (
          <Glass delay={0.1}>
            <CardTitle icon={<MonitorSmartphone size={15} />}>Carte graphique</CardTitle>
            <div className="faint" style={{ fontSize: "0.86rem" }}>Aucune carte graphique détectée via DXGI.</div>
          </Glass>
        ) : (
          g.map((gpu, i) => (
            <Glass key={gpu.name + i} delay={0.1}>
              <CardTitle icon={<MonitorSmartphone size={15} />}>Carte graphique{g.length > 1 ? ` ${i + 1}` : ""}</CardTitle>
              <div className="row" style={{ gap: "1.3rem", alignItems: "center" }}>
                <Ring value={gpu.usage} size={104} stroke={8}>
                  <RingValue v={gpu.usage} label="utilisation" />
                </Ring>
                <div style={{ flex: 1, minWidth: 0 }}>
                  <div className="ellipsis" style={{ fontWeight: 600, marginBottom: 10 }}>{gpu.name}</div>
                  <div className="grid" style={{ gridTemplateColumns: "repeat(3, 1fr)", gap: 10 }}>
                    <Stat label="Température" value={temp(gpu.temperatureC)} hint={tempHint} />
                    <Stat label="Fréquence cœur" value={gpu.coreMhz ? `${gpu.coreMhz} MHz` : <span className="faint">—</span>} />
                    <Stat label="Fréquence mémoire" value={gpu.memoryMhz ? `${gpu.memoryMhz} MHz` : <span className="faint">—</span>} />
                  </div>
                </div>
              </div>
              <div style={{ marginTop: 16 }}>
                <div className="row" style={{ justifyContent: "space-between", fontSize: "0.8rem", marginBottom: 6 }}>
                  <span className="muted">Mémoire vidéo</span>
                  <span className="num">
                    {bytes(gpu.vramUsed)} <span className="faint">/ {bytes(gpu.vramTotal)}</span>
                  </span>
                </div>
                <div className="bar">
                  <i style={{ width: `${gpu.vramUsed != null && gpu.vramTotal ? (gpu.vramUsed / gpu.vramTotal) * 100 : 0}%` }} />
                </div>
              </div>
              {i === 0 && (
                <div style={{ marginTop: 14 }}>
                  <AreaChart height={110} max={100} format={(v) => `${v.toFixed(0)}%`} xFormat={tLabel} xTicks={4} series={[{ key: "gpu", name: "GPU", color: "var(--accent)" }]} data={hist.map((h) => ({ label: String(h.ts), values: { gpu: h.gpu } }))} />
                </div>
              )}
            </Glass>
          ))
        )}

        {/* Réseau */}
        <Glass delay={0.15}>
          <CardTitle icon={<Network size={15} />} right={<Legend items={[{ name: "Réception", color: "var(--cat-1)" }, { name: "Envoi", color: "var(--cat-2)" }]} />}>
            Réseau
          </CardTitle>
          <div className="grid" style={{ gridTemplateColumns: "repeat(4, 1fr)", gap: 10 }}>
            <Stat label="Réception" value={speed(s.network.rxPerSec)} />
            <Stat label="Envoi" value={speed(s.network.txPerSec)} />
            <Stat label="Reçu (session)" value={bytes(s.network.totalRx)} />
            <Stat label="Envoyé (session)" value={bytes(s.network.totalTx)} />
          </div>
          <div style={{ marginTop: 14 }}>
            <AreaChart
              height={150}
              format={(v) => speed(v)}
              xFormat={tLabel}
              xTicks={4}
              series={[
                { key: "rx", name: "Réception", color: "var(--cat-1)" },
                { key: "tx", name: "Envoi", color: "var(--cat-2)", fill: false },
              ]}
              data={hist.map((h) => ({ label: String(h.ts), values: { rx: h.rx, tx: h.tx } }))}
            />
          </div>
        </Glass>

        {/* Stockage */}
        <Glass className="span-2" delay={0.2}>
          <CardTitle icon={<HardDrive size={15} />}>Stockage</CardTitle>
          <div className="grid" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(260px, 1fr))", gap: "1rem" }}>
            {s.disks.map((d) => {
              const p = (d.used / d.total) * 100;
              return (
                <div key={d.mount} className="glass" style={{ padding: "0.9rem 1rem", borderRadius: 16 }}>
                  <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
                    <div className="row" style={{ gap: 8 }}>
                      <HardDrive size={16} style={{ opacity: 0.7 }} />
                      <span style={{ fontWeight: 600 }}>{d.mount.replace(/\\$/, "")}</span>
                      <span className="faint ellipsis" style={{ fontSize: "0.8rem", maxWidth: 120 }}>{d.name}</span>
                    </div>
                    <span className="badge">{d.kind === "SSD" ? "SSD" : d.kind === "HDD" ? "HDD" : d.removable ? "Amovible" : "Disque"}</span>
                  </div>
                  <div className={`bar ${p > 92 ? "over" : p > 80 ? "warn" : ""}`}>
                    <i style={{ width: `${p}%` }} />
                  </div>
                  <div className="row num" style={{ justifyContent: "space-between", fontSize: "0.78rem", marginTop: 7 }}>
                    <span>{bytes(d.used)} utilisés</span>
                    <span className="faint">{bytes(d.available)} libres / {bytes(d.total)}</span>
                  </div>
                </div>
              );
            })}
          </div>
          <div style={{ marginTop: "1rem", paddingTop: "0.9rem", borderTop: "1px solid var(--line)" }}>
            <div className="row" style={{ gap: 8, fontSize: "0.8rem", marginBottom: 8 }}>
              <Thermometer size={14} style={{ opacity: 0.7 }} />
              <span className="muted">Températures des disques physiques</span>
            </div>
            {s.diskTemps.length === 0 ? (
              <div className="faint" style={{ fontSize: "0.8rem" }}>Indisponibles sans LibreHardwareMonitor.</div>
            ) : (
              <div className="row" style={{ flexWrap: "wrap", gap: 8 }}>
                {s.diskTemps.map((t) => (
                  <span key={t.name} className="badge" style={{ height: "1.7rem", fontSize: "0.76rem" }}>
                    <Gauge size={12} /> {t.name} · <span className="num">{t.temperatureC.toFixed(0)} °C</span>
                  </span>
                ))}
              </div>
            )}
          </div>
        </Glass>
      </div>
    </div>
  );
}
