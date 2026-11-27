import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useCommand } from "../hooks/useCommand";
import Badge from "../components/Badge";
import { formatBytes } from "../lib/format";

const RETENTION_CHOICES = [7, 14, 30, 60, 90];

function formatDate(secs) {
  return new Date(secs * 1000).toLocaleDateString("fr-FR", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
}

export default function Quarantine() {
  const { data, error, reload } = useCommand("quarantine_list");
  const [busy, setBusy] = useState(null);
  const [confirmAll, setConfirmAll] = useState(false);
  const [confirmId, setConfirmId] = useState(null);
  const [message, setMessage] = useState(null);

  // Petit utilitaire : lance une action, affiche le résultat, puis relit la liste.
  async function run(key, action, success) {
    setBusy(key);
    try {
      const result = await action();
      setMessage({ tone: "ok", text: success(result) });
    } catch (err) {
      setMessage({ tone: "danger", text: String(err) });
    } finally {
      setBusy(null);
      setConfirmAll(false);
      setConfirmId(null);
      reload();
    }
  }

  const restore = (e) =>
    run(e.id, () => invoke("quarantine_restore", { id: e.id }), () => `${e.name} restauré à son emplacement d'origine.`);

  const destroy = (ids) =>
    run(ids.length > 1 ? "all" : ids[0], () => invoke("quarantine_delete", { ids }), (freed) => `${formatBytes(freed)} libérés définitivement.`);

  const setRetention = (days) =>
    run("retention", () => invoke("quarantine_set_retention", { days }), () => `Conservation réglée sur ${days} jours.`);

  if (error) return <div className="page"><p className="error">{error}</p></div>;
  const entries = data?.entries ?? [];

  return (
    <div className="page">
      <header className="page__header">
        <div>
          <h1>Quarantaine</h1>
          <p className="muted">Les éléments retirés attendent ici avant d'être supprimés pour de bon.</p>
        </div>
      </header>

      <div className="grid grid--3">
        <div className="card stat-card">
          <span className="muted">Espace récupérable</span>
          <strong>{formatBytes(data?.totalSize ?? 0)}</strong>
          <span className="hint">Libéré uniquement à la suppression définitive.</span>
        </div>
        <div className="card stat-card">
          <span className="muted">Éléments</span>
          <strong>{entries.length}</strong>
        </div>
        <div className="card stat-card">
          <span className="muted">Suppression automatique après</span>
          <select
            className="input"
            value={data?.retentionDays ?? 30}
            onChange={(e) => setRetention(Number(e.target.value))}
            disabled={busy === "retention"}
          >
            {RETENTION_CHOICES.map((d) => (
              <option key={d} value={d}>{d} jours</option>
            ))}
          </select>
        </div>
      </div>

      {message && (
        <p className={`flash tone-${message.tone}`} onClick={() => setMessage(null)} style={{ marginTop: 16 }}>
          {message.text}
        </p>
      )}

      <div className="toolbar" style={{ margin: "20px 0 12px" }}>
        <h2 className="card__title">Contenu</h2>
        <span className="toolbar__info" />
        {entries.length > 0 &&
          (confirmAll ? (
            <>
              <span className="muted">Tout supprimer définitivement ? Impossible à annuler.</span>
              <button className="btn btn--danger btn--small" onClick={() => destroy(entries.map((e) => e.id))} disabled={busy === "all"}>
                {busy === "all" ? "Suppression…" : "Oui, vider"}
              </button>
              <button className="btn btn--ghost btn--small" onClick={() => setConfirmAll(false)}>Annuler</button>
            </>
          ) : (
            <button className="btn btn--ghost btn--small" onClick={() => setConfirmAll(true)}>
              Vider la quarantaine
            </button>
          ))}
      </div>

      {entries.length === 0 ? (
        <div className="empty">
          <p>La quarantaine est vide.</p>
          <p className="hint">Les fichiers mis en quarantaine depuis l'Espace disque apparaîtront ici.</p>
        </div>
      ) : (
        <div className="table table--quarantine">
          {entries.map((e) => (
            <div className="table__row" key={e.id}>
              <span className="startup__main">
                <span className="startup__title">
                  <strong>{e.name}</strong>
                  <Badge>{e.isDir ? "Dossier" : "Fichier"}</Badge>
                  <Badge tone={e.daysLeft <= 3 ? "warn" : "neutral"}>
                    {e.daysLeft > 0 ? `Supprimé dans ${e.daysLeft} j` : "Supprimé au prochain lancement"}
                  </Badge>
                </span>
                <span className="startup__cmd" title={e.originalPath}>
                  {e.originalPath}
                </span>
              </span>
              <span className="num">{formatBytes(e.size)}</span>
              <span className="muted q-date">{formatDate(e.quarantinedAt)}</span>
              <span className="actions">
                {confirmId === e.id ? (
                  <>
                    <button className="btn btn--danger btn--small" onClick={() => destroy([e.id])} disabled={busy === e.id}>
                      Supprimer
                    </button>
                    <button className="btn btn--ghost btn--small" onClick={() => setConfirmId(null)}>Annuler</button>
                  </>
                ) : (
                  <>
                    <button className="btn btn--ghost btn--small" onClick={() => revealItemInDir(e.storedPath)} title="Voir le fichier en quarantaine">
                      Voir
                    </button>
                    <button className="btn btn--ghost btn--small" onClick={() => restore(e)} disabled={busy === e.id}>
                      Restaurer
                    </button>
                    <button className="btn btn--ghost btn--small" onClick={() => setConfirmId(e.id)} title="Suppression définitive">
                      Supprimer
                    </button>
                  </>
                )}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
