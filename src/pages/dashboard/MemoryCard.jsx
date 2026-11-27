import Card from "../../components/Card";
import RingGauge from "../../components/RingGauge";
import UsageBar from "../../components/UsageBar";
import { formatBytes, formatPercent, percentOf, toneFor } from "../../lib/format";

export default function MemoryCard({ live, error }) {
  const ramPct = live ? percentOf(live.usedMemory, live.totalMemory) : 0;
  const swapPct = live ? percentOf(live.usedSwap, live.totalSwap) : 0;

  return (
    <Card title="Mémoire vive" subtitle={live ? `${formatBytes(live.totalMemory)} au total` : null}>
      {error ? (
        <p className="error">{error}</p>
      ) : (
        <div className="split">
          <RingGauge
            value={ramPct}
            tone={toneFor(ramPct, { warn: 75, danger: 90 })}
            label={formatPercent(ramPct)}
            sublabel={live ? formatBytes(live.usedMemory) : null}
          />
          <div className="stack">
            <UsageBar
              label="Fichier d'échange"
              detail={live ? `${formatBytes(live.usedSwap)} / ${formatBytes(live.totalSwap)}` : null}
              percent={swapPct}
              tone={toneFor(swapPct, { warn: 40, danger: 70 })}
            />
            {/* Le fichier d'échange, c'est de la « RAM de secours » sur le disque,
                bien plus lente. S'il est très utilisé, c'est que la RAM déborde. */}
            <p className="hint">
              Si le fichier d'échange se remplit, la RAM déborde sur le disque et tout ralentit.
            </p>
          </div>
        </div>
      )}
    </Card>
  );
}
