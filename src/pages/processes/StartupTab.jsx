import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useCommand } from "../../hooks/useCommand";
import Badge from "../../components/Badge";
import Toggle from "../../components/Toggle";
import { formatBytes } from "../../lib/format";

export default function StartupTab() {
  const { data, error, loading, reload } = useCommand("get_startup_items");
  const [rowErrors, setRowErrors] = useState({});
  const [pending, setPending] = useState(null);

  const keyOf = (item) => `${item.source}/${item.name}`;

  async function toggle(item, enabled) {
    const key = keyOf(item);
    setPending(key);
    setRowErrors((e) => ({ ...e, [key]: null }));
    try {
      await invoke("set_startup_enabled", { source: item.source, name: item.name, enabled });
      reload(); // on relit le registre : l'interface affiche l'état réel, pas une supposition
    } catch (err) {
      setRowErrors((e) => ({ ...e, [key]: String(err) }));
    } finally {
      setPending(null);
    }
  }

  if (error) return <p className="error">{error}</p>;
  if (!data && loading) return <p className="muted">Lecture des programmes au démarrage…</p>;

  // Les programmes actifs en premier, puis ceux qui consomment le plus.
  const items = [...(data ?? [])].sort(
    (a, b) => Number(b.enabled) - Number(a.enabled) || (b.memory ?? 0) - (a.memory ?? 0),
  );
  const activeCount = items.filter((i) => i.enabled).length;

  return (
    <div className="stack">
      <p className="notice notice--info">
        Désactiver un programme l'empêche de se lancer au <strong>prochain</strong> démarrage, sans
        rien supprimer. Il ne se ferme pas maintenant : utilise l'onglet « En cours » pour ça. C'est
        le même réglage que le Gestionnaire des tâches.
      </p>

      <div className="toolbar">
        <span className="muted">
          {activeCount} actif(s) sur {items.length}
        </span>
        <button className="btn btn--ghost btn--small" onClick={reload}>
          Actualiser
        </button>
      </div>

      <div className="table table--startup">
        {items.map((item) => {
          const key = keyOf(item);
          return (
            <div className={`table__row ${item.enabled ? "" : "is-off"}`} key={key}>
              <Toggle
                checked={item.enabled}
                disabled={pending === key}
                onChange={(v) => toggle(item, v)}
                label={item.enabled ? "Désactiver au démarrage" : "Activer au démarrage"}
              />
              <span className="startup__main">
                <span className="startup__title">
                  <strong>{item.name.replace(/\.lnk$/i, "")}</strong>
                  <Badge>{item.sourceLabel}</Badge>
                  {item.needsAdmin && <Badge tone="warn">Admin</Badge>}
                </span>
                <span className="startup__cmd" title={item.command}>
                  {item.command}
                </span>
                {rowErrors[key] && <span className="error">{rowErrors[key]}</span>}
              </span>
              <span className="startup__impact">
                {item.memory ? (
                  <>
                    <strong>{formatBytes(item.memory)}</strong>
                    <span className="muted">en ce moment</span>
                  </>
                ) : (
                  <span className="muted">Non détecté</span>
                )}
              </span>
            </div>
          );
        })}
      </div>

      <p className="hint">
        Pas encore listés ici : les applis du Microsoft Store et les tâches planifiées lancées à
        l'ouverture de session.
      </p>
    </div>
  );
}
