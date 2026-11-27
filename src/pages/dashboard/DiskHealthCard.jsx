import Card from "../../components/Card";
import Badge from "../../components/Badge";
import StatList from "../../components/StatList";
import UsageBar from "../../components/UsageBar";
import { formatBytes, formatNumber, toneFor } from "../../lib/format";

const HEALTH = {
  Healthy: { label: "Bon état", tone: "ok" },
  Warning: { label: "Attention", tone: "warn" },
  Unhealthy: { label: "Critique", tone: "danger" },
};

export default function DiskHealthCard({ report, error, loading, onReload }) {
  const reloadBtn = (
    <button className="btn btn--ghost" onClick={onReload} disabled={loading}>
      {loading ? "Lecture…" : "Relire"}
    </button>
  );

  return (
    <Card title="Santé des disques" subtitle="Données SMART" action={reloadBtn}>
      {error && <p className="error">{error}</p>}
      {!report && !error && <p className="muted">Lecture des disques…</p>}

      {report && !report.isAdmin && (
        <p className="notice">
          Usure, température et heures d'utilisation demandent les droits administrateur.
          Lance l'app en tant qu'administrateur pour les voir.
        </p>
      )}

      <div className="stack">
        {report?.disks.map((d, i) => {
          const health = HEALTH[d.healthStatus] ?? { label: d.healthStatus || "Inconnu", tone: "neutral" };
          return (
            <div key={i} className="disk">
              <div className="volume__title">
                <strong>{d.name}</strong>
                <Badge tone={health.tone}>{health.label}</Badge>
              </div>
              <div className="disk__meta">
                {[d.busType, d.mediaType, d.size ? formatBytes(d.size) : null]
                  .filter((x) => x && x !== "Unspecified")
                  .map((x) => (
                    <Badge key={x}>{x}</Badge>
                  ))}
              </div>

              {/* `wear` = part de l'endurance d'écriture déjà consommée.
                  0 % = neuf. Certains disques ne la remontent pas (0 ou null). */}
              {/* Un disque qui ne gère pas ce compteur renvoie souvent 0 % au lieu de « rien ».
                  Sans heures d'utilisation à côté, on considère que l'info n'est pas fiable. */}
              {d.wear != null && (d.wear > 0 || d.powerOnHours != null) ? (
                <UsageBar
                  label="Usure"
                  detail={`${d.wear} % consommés`}
                  percent={d.wear}
                  tone={toneFor(d.wear, { warn: 50, danger: 80 })}
                />
              ) : (
                report.isAdmin && <p className="hint">Usure non remontée par ce disque.</p>
              )}
              {report.isAdmin && (
                <StatList
                  items={[
                    ["Température", d.temperature ? `${d.temperature} °C` : null],
                    [
                      "Heures d'utilisation",
                      d.powerOnHours != null
                        ? `${formatNumber(d.powerOnHours)} h (${formatNumber(d.powerOnHours / 24)} j)`
                        : null,
                    ],
                    ["Erreurs lecture / écriture", d.readErrorsTotal != null ? `${d.readErrorsTotal} / ${d.writeErrorsTotal ?? "?"}` : null],
                  ]}
                />
              )}
            </div>
          );
        })}
      </div>
    </Card>
  );
}
