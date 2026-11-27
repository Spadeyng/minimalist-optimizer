import Card from "../../components/Card";
import RingGauge from "../../components/RingGauge";
import StatList from "../../components/StatList";
import UsageBar from "../../components/UsageBar";
import { formatNumber, formatPercent, toneFor } from "../../lib/format";

function formatMinutes(min) {
  if (min == null) return null;
  const h = Math.floor(min / 60);
  const m = Math.round(min % 60);
  return h > 0 ? `${h} h ${m} min` : `${m} min`;
}

export default function BatteryCard({ batteries, error }) {
  const b = batteries?.[0];

  return (
    <Card title="Batterie" subtitle={b ? [b.vendor, b.model].filter(Boolean).join(" ") : null}>
      {error && <p className="error">{error}</p>}
      {batteries && batteries.length === 0 && <p className="muted">Aucune batterie détectée.</p>}

      {b && (
        <div className="split">
          <RingGauge
            value={b.chargePercent}
            tone={toneFor(b.chargePercent, { warn: 30, danger: 15, higherIsWorse: false })}
            label={formatPercent(b.chargePercent)}
            sublabel={b.state}
          />
          <div className="stack">
            {/* Santé = capacité actuelle / capacité d'origine.
                Sous ~80 %, l'autonomie baisse nettement. */}
            <UsageBar
              label={`Santé ${formatPercent(b.healthPercent)}`}
              detail={`${formatNumber(b.energyFullWh, 1)} Wh sur ${formatNumber(b.energyFullDesignWh, 1)} Wh d'origine`}
              percent={b.healthPercent}
              tone={toneFor(b.healthPercent, { warn: 80, danger: 60, higherIsWorse: false })}
            />
            <StatList
              items={[
                ["Cycles", b.cycleCount != null ? formatNumber(b.cycleCount) : null],
                ["Autonomie restante", formatMinutes(b.minutesToEmpty)],
                ["Charge complète dans", formatMinutes(b.minutesToFull)],
              ].filter(([, v]) => v != null)}
            />
          </div>
        </div>
      )}
    </Card>
  );
}
