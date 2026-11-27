import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useCommand } from "../../hooks/useCommand";
import Badge from "../../components/Badge";
import UsageBar from "../../components/UsageBar";
import { formatBytes, formatPercent, percentOf, toneFor } from "../../lib/format";

const REFRESH = 2000;

function displayName(name) {
  return name.replace(/\.exe$/i, "");
}

export default function RunningTab() {
  const { data, error, reload } = useCommand("get_processes", { interval: REFRESH });
  const [query, setQuery] = useState("");
  const [sortBy, setSortBy] = useState("memory"); // "memory" | "cpu"
  const [confirming, setConfirming] = useState(null); // nom du groupe en attente de confirmation
  const [busy, setBusy] = useState(null);
  const [message, setMessage] = useState(null);

  // useMemo : on ne refiltre/retrie que si les données, la recherche ou le tri changent.
  const groups = useMemo(() => {
    if (!data) return [];
    const q = query.trim().toLowerCase();
    return data.groups
      .filter((g) => !q || g.name.toLowerCase().includes(q))
      .sort((a, b) => (sortBy === "cpu" ? b.cpu - a.cpu : b.memory - a.memory));
  }, [data, query, sortBy]);

  async function close(group) {
    setBusy(group.name);
    setConfirming(null);
    try {
      const res = await invoke("kill_processes", { pids: group.pids });
      setMessage({
        tone: res.failed ? "warn" : "ok",
        text: res.failed
          ? `${displayName(group.name)} : ${res.closed} fermé(s), ${res.failed} refusé(s). Essaie en administrateur.`
          : `${displayName(group.name)} fermé (${res.closed} processus).`,
      });
    } catch (err) {
      setMessage({ tone: "danger", text: String(err) });
    } finally {
      setBusy(null);
      reload();
    }
  }

  // La barre de mémoire est relative au plus gros consommateur : le n°1 a une
  // barre pleine, les autres se comparent à lui d'un coup d'œil.
  const maxMemory = data ? Math.max(...data.groups.map((g) => g.memory), 1) : 1;

  if (error && !data) return <p className="error">{error}</p>;

  return (
    <div className="stack">
      <div className="toolbar">
        <input
          className="input"
          placeholder="Rechercher un programme…"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <div className="segmented segmented--small">
          {[
            ["memory", "Mémoire"],
            ["cpu", "CPU"],
          ].map(([id, label]) => (
            <button
              key={id}
              className={`segmented__item ${sortBy === id ? "is-active" : ""}`}
              onClick={() => setSortBy(id)}
            >
              {label}
            </button>
          ))}
        </div>
        {data && (
          <span className="muted toolbar__info">
            {data.processCount} processus · RAM {formatBytes(data.usedMemory)} / {formatBytes(data.totalMemory)}
          </span>
        )}
      </div>

      {message && (
        <p className={`flash tone-${message.tone}`} onClick={() => setMessage(null)}>
          {message.text}
        </p>
      )}

      <div className="table">
        <div className="table__head">
          <span>Programme</span>
          <span className="num">CPU</span>
          <span>Mémoire</span>
          <span />
        </div>

        {groups.map((g) => {
          const memPct = data ? percentOf(g.memory, data.totalMemory) : 0;
          return (
            <div className="table__row" key={g.name}>
              <span className="proc" title={g.exe ?? g.name}>
                <strong>{displayName(g.name)}</strong>
                {g.count > 1 && <span className="muted">×{g.count}</span>}
              </span>
              <span className="num">{formatPercent(g.cpu)}</span>
              <span className="mem">
                <span className="mem__value">{formatBytes(g.memory)}</span>
                {/* Couleur selon la part de la RAM totale : orange au-delà de 10 %, rouge au-delà de 20 %. */}
                <UsageBar
                  compact
                  percent={percentOf(g.memory, maxMemory)}
                  tone={toneFor(memPct, { warn: 10, danger: 20 })}
                />
              </span>
              <span className="actions">
                {g.protected ? (
                  <Badge>Système</Badge>
                ) : confirming === g.name ? (
                  <>
                    <button className="btn btn--danger btn--small" onClick={() => close(g)}>
                      Confirmer
                    </button>
                    <button className="btn btn--ghost btn--small" onClick={() => setConfirming(null)}>
                      Annuler
                    </button>
                  </>
                ) : (
                  <button
                    className="btn btn--ghost btn--small"
                    disabled={busy === g.name}
                    onClick={() => setConfirming(g.name)}
                    title="Fermeture forcée : les modifications non enregistrées seront perdues"
                  >
                    {busy === g.name ? "Fermeture…" : "Terminer"}
                  </button>
                )}
              </span>
            </div>
          );
        })}
      </div>

      <p className="hint">
        « Terminer » force la fermeture, comme « Fin de tâche » : enregistre ton travail avant.
        La mémoire affichée est l'espace de travail du processus, elle peut différer de
        quelques % du Gestionnaire des tâches.
      </p>
    </div>
  );
}
