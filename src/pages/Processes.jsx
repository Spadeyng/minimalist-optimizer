import { useState } from "react";
import RunningTab from "./processes/RunningTab";
import StartupTab from "./processes/StartupTab";

const TABS = [
  { id: "running", label: "En cours" },
  { id: "startup", label: "Au démarrage" },
];

export default function Processes() {
  const [tab, setTab] = useState("running");

  return (
    <div className="page">
      <header className="page__header">
        <div>
          <h1>Processus</h1>
          <p className="muted">Ce qui tourne maintenant, et ce qui se lance avec Windows.</p>
        </div>
      </header>

      <div className="segmented" role="tablist">
        {TABS.map((t) => (
          <button
            key={t.id}
            role="tab"
            aria-selected={tab === t.id}
            className={`segmented__item ${tab === t.id ? "is-active" : ""}`}
            onClick={() => setTab(t.id)}
          >
            {t.label}
          </button>
        ))}
      </div>

      {/* Un seul onglet monté à la fois : l'onglet caché arrête ses rafraîchissements. */}
      {tab === "running" ? <RunningTab /> : <StartupTab />}
    </div>
  );
}
