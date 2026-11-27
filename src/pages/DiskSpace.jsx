import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useCommand } from "../hooks/useCommand";
import Treemap from "../components/Treemap";
import UsageBar from "../components/UsageBar";
import { formatBytes, formatNumber, formatPercent, percentOf } from "../lib/format";

function joinPath(base, name) {
  return base.endsWith("\\") || base.endsWith("/") ? base + name : `${base}\\${name}`;
}

export default function DiskSpace() {
  const roots = useCommand("get_scan_roots");
  const [rootPath, setRootPath] = useState("");
  const [scanning, setScanning] = useState(false);
  const [progress, setProgress] = useState(null);
  const [summary, setSummary] = useState(null);
  const [view, setView] = useState(null); // contenu du dossier affiché
  const [error, setError] = useState(null);
  const [confirming, setConfirming] = useState(null); // nom de l'élément en attente de confirmation
  const [message, setMessage] = useState(null);

  // Sélection par défaut : le dossier utilisateur.
  useEffect(() => {
    if (!rootPath && roots.data?.length) setRootPath(roots.data[0].path);
  }, [roots.data, rootPath]);

  // En revenant sur la page, on réaffiche la dernière analyse (elle est
  // gardée en mémoire côté Rust tant que l'app est ouverte).
  useEffect(() => {
    invoke("get_last_scan").then((last) => {
      if (last) {
        setSummary(last);
        setRootPath(last.rootPath);
        openFolder([]);
      }
    });
  }, []);

  async function openFolder(segments) {
    try {
      setView(await invoke("get_folder", { segments }));
      setError(null);
    } catch (err) {
      setError(String(err));
    }
  }

  async function startScan() {
    setScanning(true);
    setError(null);
    setProgress(null);
    setView(null);
    // On s'abonne aux messages de progression envoyés par Rust pendant l'analyse.
    const unlisten = await listen("scan-progress", (event) => setProgress(event.payload));
    try {
      const result = await invoke("start_scan", { path: rootPath });
      setSummary(result);
      await openFolder([]);
    } catch (err) {
      setError(String(err));
    } finally {
      unlisten(); // toujours se désabonner, sinon les écouteurs s'accumulent
      setScanning(false);
    }
  }

  async function quarantine(name) {
    setConfirming(null);
    try {
      const size = await invoke("quarantine_from_scan", { segments: view.segments, name });
      setMessage({
        tone: "ok",
        text: `${name} mis en quarantaine (${formatBytes(size)}). L'espace sera libéré à la suppression définitive, depuis la page Quarantaine.`,
      });
      await openFolder(view.segments); // l'arbre a été mis à jour côté Rust
      setSummary(await invoke("get_last_scan"));
    } catch (err) {
      setMessage({ tone: "danger", text: String(err) });
    }
  }

  const segments = view?.segments ?? [];
  const goUp = (depth) => openFolder(segments.slice(0, depth));

  return (
    <div className="page page--full">
      <header className="page__header">
        <div>
          <h1>Espace disque</h1>
          <p className="muted">Chaque boîte a une surface proportionnelle à la place occupée.</p>
        </div>
      </header>

      <div className="toolbar">
        <select
          className="input"
          value={rootPath}
          onChange={(e) => setRootPath(e.target.value)}
          disabled={scanning}
        >
          {roots.data?.map((r) => (
            <option key={r.path} value={r.path}>
              {r.label} ({r.path})
            </option>
          ))}
        </select>
        {scanning ? (
          <button className="btn" onClick={() => invoke("cancel_scan")}>
            Annuler
          </button>
        ) : (
          <button className="btn btn--primary" onClick={startScan} disabled={!rootPath}>
            Analyser
          </button>
        )}
        {summary && !scanning && (
          <span className="muted toolbar__info">
            {formatBytes(summary.totalSize)} · {formatNumber(summary.fileCount)} fichiers · {formatNumber(summary.durationMs / 1000, 1)} s
            {summary.errorCount > 0 && ` · ${formatNumber(summary.errorCount)} dossiers inaccessibles`}
            {summary.cancelled && " · analyse interrompue (résultats partiels)"}
          </span>
        )}
      </div>

      {error && <p className="error">{error}</p>}
      {message && (
        <p className={`flash tone-${message.tone}`} onClick={() => setMessage(null)}>
          {message.text}
        </p>
      )}

      {scanning && (
        <div className="scan-progress">
          <div className="scan-progress__bar" />
          <p>
            Analyse en cours… {formatNumber(progress?.files ?? 0)} fichiers,{" "}
            {formatNumber(progress?.dirs ?? 0)} dossiers, {formatBytes(progress?.bytes ?? 0)}
          </p>
        </div>
      )}

      {summary?.stale && !scanning && (
        <p className="notice">
          Un élément a été restauré depuis la quarantaine après cette analyse : il n'apparaît pas
          encore sur la carte. Relance l'analyse pour la mettre à jour.
        </p>
      )}

      {summary?.errorCount > 0 && !scanning && (
        <p className="hint">
          Certains dossiers système sont réservés à l'administrateur ou à Windows : leur taille
          n'est pas comptée. Lance l'app en administrateur pour un total plus complet.
        </p>
      )}

      {view && !scanning && (
        <>
          <nav className="crumbs">
            <button onClick={() => goUp(0)}>{summary?.rootPath}</button>
            {segments.map((seg, i) => (
              <span key={i}>
                <span className="crumbs__sep">›</span>
                <button onClick={() => goUp(i + 1)}>{seg}</button>
              </span>
            ))}
            <span className="crumbs__spacer" />
            <button className="btn btn--ghost btn--small" onClick={() => revealItemInDir(view.fullPath)}>
              Ouvrir dans l'Explorateur
            </button>
          </nav>

          <div className="space-layout">
            <Treemap
              entries={view.entries}
              onOpen={(name) => openFolder([...segments, name])}
              onReveal={(name) => revealItemInDir(joinPath(view.fullPath, name))}
            />

            <div className="space-list">
              <div className="space-list__total">
                <strong>{formatBytes(view.size)}</strong>
                <span className="muted">{formatNumber(view.fileCount)} fichiers</span>
              </div>
              {view.entries.map((e) => {
                const pct = percentOf(e.size, view.size);
                const canQuarantine = e.kind === "dir" || e.kind === "file";
                return (
                  <div key={e.name} className={`space-item kind-${e.kind}`}>
                    <button
                      className="space-item__open"
                      disabled={e.kind !== "dir"}
                      onClick={() => openFolder([...segments, e.name])}
                    >
                      <UsageBar label={e.name} detail={`${formatBytes(e.size)} · ${formatPercent(pct)}`} percent={pct} />
                    </button>
                    {canQuarantine &&
                      (confirming === e.name ? (
                        <div className="space-item__confirm">
                          <button className="btn btn--danger btn--small" onClick={() => quarantine(e.name)}>
                            Mettre en quarantaine
                          </button>
                          <button className="btn btn--ghost btn--small" onClick={() => setConfirming(null)}>
                            Annuler
                          </button>
                        </div>
                      ) : (
                        <button
                          className="space-item__action"
                          title="Mettre en quarantaine"
                          onClick={() => setConfirming(e.name)}
                        >
                          Retirer
                        </button>
                      ))}
                  </div>
                );
              })}
            </div>
          </div>
        </>
      )}

      {!view && !scanning && !summary && (
        <div className="empty">
          <p>Choisis un emplacement puis lance l'analyse.</p>
          <p className="hint">
            Le dossier utilisateur prend quelques secondes. Un lecteur entier peut prendre une
            à deux minutes selon le nombre de fichiers.
          </p>
        </div>
      )}
    </div>
  );
}
