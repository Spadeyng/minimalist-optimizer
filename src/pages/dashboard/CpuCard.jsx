import Card from "../../components/Card";
import RingGauge from "../../components/RingGauge";
import { formatNumber, formatPercent, toneFor } from "../../lib/format";

const CPU_TONE = { warn: 60, danger: 85 };

export default function CpuCard({ live, overview, error }) {
  const usage = live?.cpuUsage ?? 0;
  const ghz = live ? live.cpuFrequencyMhz / 1000 : null;

  return (
    <Card title="Processeur" subtitle={overview?.cpuBrand}>
      {error ? (
        <p className="error">{error}</p>
      ) : (
        <div className="split">
          <RingGauge
            value={usage}
            tone={toneFor(usage, CPU_TONE)}
            label={formatPercent(usage)}
            sublabel={ghz ? `${formatNumber(ghz, 2)} GHz` : null}
          />
          {/* Une mini-barre verticale par cœur logique : on voit tout de suite
              si un seul cœur est saturé (appli mono-thread) ou tous. */}
          <div className="cores" title="Usage par cœur logique">
            {(live?.cpuPerCore ?? []).map((value, i) => (
              <div key={i} className="cores__bar">
                <div className={`cores__fill tone-${toneFor(value, CPU_TONE)}`} style={{ height: `${value}%` }} />
              </div>
            ))}
          </div>
        </div>
      )}
    </Card>
  );
}
