import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useCommand } from "../hooks/useCommand";
import Badge from "../components/Badge";
import { formatBytes, formatNumber } from "../lib/format";

const CATEGORY_ORDER = ["Navigateurs", "Applications et jeux", "Windows", "Développement", "Création"];

// « Sûr » = rien à vérifier : programme fermé, pas besoin d'admin, aucune mise en garde.
const isSafe = (c) => !c.running && !c.admin && !c.caution;

export default function Caches() {
  const { data, error, loading, reload } = useCommand("get_caches");
  const [selected, setSelected] = useState(() => new Set());
  const [confirming, setConfirming] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [results, setResults] = useState(null);

  const caches = data ?? [];
  const groups = useMemo(() => {
    const map = new Map(CATEGORY_ORDER.map((c) => [c, []]));
    for (const c of caches) {
      if (!map.has(c.category)) map.set(c.category, []);
      map.get(c.category).push(c);
    }
    return [...map.entries()].filter(([, items]) => items.length > 0);
  }, [caches]);

  const total = caches.reduce((sum, c) => sum + c.size, 0);
  const selectedSize = caches.filter((c) => selected.has(c.id)).reduce((sum, c) => sum + c.size, 0);

  // Un Set est un objet : React ne voit un changement que si on en crée un nouveau.
  function toggle(id) {
    setSelected((prev) => {
      const next = new Set(prev);
      next.has(id) ? next.delete(id) : next.add(id);
      return next;
    });
  }

  async function clean() {
    setConfirming(false);
    setCleaning(true);
    try {
      const res = await invoke("clean_caches", { ids: [...selected] });
      setResults(res);
      setSelected(new Set());
    } catch (err) {
      setResults([{ id: "err", label: String(err), freed: 0, skipped: 0 }]);
    } finally {
      setCleaning(false);
      reload(); // on remesure pour afficher l'état réel
    }
  }

  const freedTotal = results?.reduce((s, r) => s + r.freed, 0) ?? 0;
  const skippedTotal = results?.reduce((s, r) => s + r.skipped, 0) ?? 0;

  return (
    <div className="page">
      <header className="page__header">
        <div>
          <h1>Caches</h1>
          <p className="muted">Fichiers que les programmes savent recréer tout seuls.</p>
        </div>
        <button className="btn" onClick={reload} disabled={loading || cleaning}>
          {loading ? "Mesure…" : "Remesurer"}
        </button>
      </header>

      <p className="notice notice--info">
        Les caches sont supprimés <strong>directement</strong>, sans passer par la quarantaine : les
        garder 30 jours de côté ne libérerait rien, et les programmes les reconstruisent au besoin.
        Seule conséquence : un premier lancement un peu plus lent. Tes données (historique, mots de
        passe, messages, projets) ne sont jamais touchées.
      </p>

      <div className="toolbar" style={{ margin: "16px 0" }}>
        <span>
          <strong>{formatBytes(total)}</strong> <span className="muted">de caches trouvés</span>
        </span>
        <button className="btn btn--ghost btn--small" onClick={() => setSelected(new Set(caches.filter(isSafe).map((c) => c.id)))}>
          Sélectionner les sûrs
        </button>
        <button className="btn btn--ghost btn--small" onClick={() => setSelected(new Set())}>
          Tout désélectionner
        </button>
        <span className="toolbar__info" />
        {confirming ? (
          <>
            <span className="muted">Vider {formatBytes(selectedSize)} ?</span>
            <button className="btn btn--danger btn--small" onClick={clean}>Confirmer</button>
            <button className="btn btn--ghost btn--small" onClick={() => setConfirming(false)}>Annuler</button>
          </>
        ) : (
          <button className="btn btn--primary" disabled={selected.size === 0 || cleaning} onClick={() => setConfirming(true)}>
            {cleaning ? "Nettoyage…" : `Vider la sélection (${formatBytes(selectedSize)})`}
          </button>
        )}
      </div>

      {results && (
        <div className={`flash tone-${skippedTotal ? "warn" : "ok"}`} onClick={() => setResults(null)} style={{ marginBottom: 16 }}>
          <strong>{formatBytes(freedTotal)} libérés.</strong>
          {skippedTotal > 0 &&
            ` ${formatNumber(skippedTotal)} élément(s) ignoré(s) car utilisés par un programme ouvert ou réservés à l'administrateur.`}
          <ul className="results">
            {results.map((r) => (
              <li key={r.id}>
                {r.label} : {formatBytes(r.freed)}
                {r.skipped > 0 && <span className="muted"> ({r.skipped} ignoré(s))</span>}
              </li>
            ))}
          </ul>
        </div>
      )}

      {error && <p className="error">{error}</p>}
      {!data && loading && <p className="muted">Mesure des caches en cours…</p>}

      <div className="stack">
        {groups.map(([category, items]) => (
          <section key={category} className="cache-group">
            <h2 className="cache-group__title">
              {category}
              <span className="muted">{formatBytes(items.reduce((s, c) => s + c.size, 0))}</span>
            </h2>
            <div className="table">
              {items.map((c) => (
                <label key={c.id} className={`table__row cache-row ${selected.has(c.id) ? "is-selected" : ""}`}>
                  <input type="checkbox" checked={selected.has(c.id)} onChange={() => toggle(c.id)} />
                  <span className="startup__main">
                    <span className="startup__title">
                      <strong>{c.label}</strong>
                      {c.running && <Badge tone="warn">Ouvert</Badge>}
                      {c.admin && <Badge tone="warn">Admin</Badge>}
                    </span>
                    <span className="hint">{c.description}</span>
                    {/* Le dossier d'origine : on sait toujours d'où vient chaque ligne. */}
                    <span className="startup__cmd" title={c.paths.join("\n")}>{c.location}</span>
                    {c.caution && <span className="hint cache-row__caution">{c.caution}</span>}
                    {c.running && (
                      <span className="hint cache-row__caution">
                        Programme ouvert : ferme-le d'abord, sinon une partie du cache sera ignorée.
                      </span>
                    )}
                  </span>
                  <span className="cache-row__size">
                    <strong>{formatBytes(c.size)}</strong>
                    <span className="muted">{formatNumber(c.fileCount)} fichiers</span>
                  </span>
                </label>
              ))}
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}
