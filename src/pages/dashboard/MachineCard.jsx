import Card from "../../components/Card";
import StatList from "../../components/StatList";
import { formatDuration } from "../../lib/format";

export default function MachineCard({ overview: o, error }) {
  const model = [o?.machineVendor, o?.machineModel].filter(Boolean).join(" ");
  const cores = o
    ? `${o.physicalCores ?? "?"} physiques, ${o.logicalCores} logiques`
    : null;

  return (
    <Card title="Machine" subtitle={o?.hostName}>
      {error ? (
        <p className="error">{error}</p>
      ) : (
        <StatList
          items={[
            ["Modèle", model || null],
            ["Système", o?.osName],
            ["Architecture", o?.cpuArch],
            ["Cœurs", cores],
            ["Allumé depuis", o ? formatDuration(o.uptimeSecs) : null],
          ]}
        />
      )}
    </Card>
  );
}
