import Card from "../../components/Card";
import UsageBar from "../../components/UsageBar";
import Badge from "../../components/Badge";
import { formatBytes, percentOf, toneFor } from "../../lib/format";

// Au-delà de ~85 % de remplissage, un SSD a moins de blocs libres pour
// répartir ses écritures et Windows manque de place pour ses mises à jour.
const VOLUME_TONE = { warn: 85, danger: 92 };

export default function VolumesCard({ volumes, error }) {
  return (
    <Card title="Volumes" subtitle="Espace occupé par lecteur">
      {error && <p className="error">{error}</p>}
      <div className="stack">
        {(volumes ?? []).map((v) => {
          const used = v.totalSpace - v.availableSpace;
          const pct = percentOf(used, v.totalSpace);
          return (
            <div key={v.mountPoint} className="volume">
              <div className="volume__title">
                <strong>{v.mountPoint}</strong>
                {v.name && <span className="muted">{v.name}</span>}
                <Badge>{v.kind}</Badge>
                {v.isRemovable && <Badge>Amovible</Badge>}
              </div>
              <UsageBar
                detail={`${formatBytes(v.availableSpace)} libres sur ${formatBytes(v.totalSpace)}`}
                percent={pct}
                tone={toneFor(pct, VOLUME_TONE)}
              />
            </div>
          );
        })}
      </div>
    </Card>
  );
}
