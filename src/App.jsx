import { useState } from "react";
import Dashboard from "./pages/Dashboard";
import Processes from "./pages/Processes";
import DiskSpace from "./pages/DiskSpace";
import Quarantine from "./pages/Quarantine";
import Caches from "./pages/Caches";
import Apps from "./pages/Apps";
import Duplicates from "./pages/Duplicates";
import "./App.css";

// La navigation est déjà prête pour les prochaines features.
// `ready: false` = entrée visible mais désactivée, en attendant d'être codée.
const NAV = [
  { id: "dashboard", label: "Tableau de bord", ready: true },
  { id: "processes", label: "Processus", ready: true },
  { id: "space", label: "Espace disque", ready: true },
  { id: "caches", label: "Caches", ready: true },
  { id: "duplicates", label: "Doublons", ready: true },
  { id: "apps", label: "Logiciels", ready: true },
  { id: "quarantine", label: "Quarantaine", ready: true },
];

const PAGES = {
  dashboard: Dashboard,
  processes: Processes,
  space: DiskSpace,
  quarantine: Quarantine,
  caches: Caches,
  apps: Apps,
  duplicates: Duplicates,
};

export default function App() {
  const [page, setPage] = useState("dashboard");
  const Page = PAGES[page];

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <span className="brand__dot" />
          Optimiseur PC
        </div>
        <nav className="nav">
          {NAV.map((item) => (
            <button
              key={item.id}
              className={`nav__item ${page === item.id ? "is-active" : ""}`}
              disabled={!item.ready}
              onClick={() => setPage(item.id)}
            >
              {item.label}
              {!item.ready && <span className="nav__soon">bientôt</span>}
            </button>
          ))}
        </nav>
      </aside>
      <main className="content">
        <Page />
      </main>
    </div>
  );
}
