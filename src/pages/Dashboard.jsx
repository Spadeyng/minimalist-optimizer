import { useCommand } from "../hooks/useCommand";
import CpuCard from "./dashboard/CpuCard";
import MemoryCard from "./dashboard/MemoryCard";
import MachineCard from "./dashboard/MachineCard";
import VolumesCard from "./dashboard/VolumesCard";
import DiskHealthCard from "./dashboard/DiskHealthCard";
import BatteryCard from "./dashboard/BatteryCard";

// Chaque type de donnée a son propre rythme de rafraîchissement :
// pas la peine d'interroger la batterie toutes les secondes, ni de relancer
// PowerShell (lent) en boucle pour la santé des disques.
const LIVE_INTERVAL = 1500; // CPU et RAM
const BATTERY_INTERVAL = 30000;

export default function Dashboard() {
  const overview = useCommand("get_system_overview");
  const live = useCommand("get_live_stats", { interval: LIVE_INTERVAL });
  const battery = useCommand("get_battery_info", { interval: BATTERY_INTERVAL });
  const diskHealth = useCommand("get_disk_health");

  return (
    <div className="page">
      <header className="page__header">
        <div>
          <h1>Tableau de bord</h1>
          <p className="muted">État de la machine en temps réel.</p>
        </div>
        <button className="btn" onClick={overview.reload}>
          Actualiser
        </button>
      </header>

      <div className="grid">
        <CpuCard live={live.data} overview={overview.data} error={live.error} />
        <MemoryCard live={live.data} error={live.error} />
        <MachineCard overview={overview.data} error={overview.error} />
        <VolumesCard volumes={overview.data?.volumes} error={overview.error} />
        <DiskHealthCard
          report={diskHealth.data}
          error={diskHealth.error}
          loading={diskHealth.loading}
          onReload={diskHealth.reload}
        />
        <BatteryCard batteries={battery.data} error={battery.error} />
      </div>
    </div>
  );
}
