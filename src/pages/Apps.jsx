import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useCommand } from "../hooks/useCommand";
import Badge from "../components/Badge";
import ClockSpinner from "../components/ClockSpinner";
import TrashIcon from "../components/TrashIcon";
import { formatBytes } from "../lib/format";

const rtf = new Intl.RelativeTimeFormat("fr", { numeric: "auto" });

// « il y a 3 mois », « hier »... à partir d'une date en secondes.
function relTime(secs) {
  if (!secs) return null;
  const diffDays = Math.round((secs * 1000 - Date.now()) / 86_400_000);
  if (Math.abs(diffDays) < 1) return "aujourd'hui";
  if (Math.abs(diffDays) < 31) return rtf.format(diffDays, "day");
  if (Math.abs(diffDays) < 365) return rtf.format(Math.round(diffDays / 30), "month");
  return rtf.format(Math.round(diffDays / 365), "year");
}

// « 2025-05-18 » → « 18/05/2025 », et « ? » si la date est absente ou illisible.
function formatDate(iso) {
  const d = iso ? new Date(iso) : null;
  return d && !Number.isNaN(d.getTime()) ? d.toLocaleDateString("fr-FR") : "?";
}

const SORTS = {
  size: { label: "Taille", fn: (a, b) => b.size - a.size },
  forgotten: {
    label: "Moins utilisés",
    // Jamais vus d'abord ? Non : « inconnu » ne veut pas dire « jamais utilisé ».
    // On met les dates connues les plus anciennes en premier, les inconnus à la fin.
    fn: (a, b) => (a.lastUsed ?? Infinity) - (b.lastUsed ?? Infinity),
  },
  name: { label: "Nom", fn: (a, b) => a.name.localeCompare(b.name, "fr") },
  recent: { label: "Installés récemment", fn: (a, b) => (b.installDate ?? "").localeCompare(a.installDate ?? "") },
};

export default function Apps() {
  const apps = useCommand("get_installed_apps");
  const [sizes, setSizes] = useState(null);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState("size");
  const [flow, setFlow] = useState(null); // désinstallation en cours (une à la fois)
  const [confirming, setConfirming] = useState(null); // appli Store ou entrée fantôme en attente de confirmation
  const [onlyBroken, setOnlyBroken] = useState(false);
  const panelRef = useRef(null);

  // Le panneau de suivi est en haut de la page : quand une désinstallation
  // démarre depuis le bas de la liste, on y fait défiler la vue.
  const flowAppId = flow?.app.id;
  useEffect(() => {
    if (flowAppId) panelRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
  }, [flowAppId]);

  // Une fois la liste affichée, on lance la mesure des tailles réelles (plus lente).
  useEffect(() => {
    if (!apps.data) return;
    setSizes(null);
    invoke("get_app_sizes").then(setSizes).catch(() => setSizes({}));
  }, [apps.data]);

  // Pendant que l'assistant est ouvert, on demande toutes les 2 s à Rust si le
  // logiciel est toujours dans le registre. Dès qu'il n'y est plus, la
  // désinstallation est terminée et le bouton des restes s'active.
  const waitingId = flow?.step === "waiting" && !flow.uninstalled ? flow.app.id : null;
  useEffect(() => {
    if (!waitingId) return;
    const update = (patch) => setFlow((f) => (f && f.app.id === waitingId ? { ...f, ...patch } : f));
    const poll = setInterval(async () => {
      try {
        if (!(await invoke("is_app_installed", { id: waitingId }))) update({ uninstalled: true });
      } catch {
        // une vérification ratée n'est pas grave : la suivante arrive dans 2 s
      }
    }, 2000);
    // Filet de sécurité : certains désinstalleurs oublient d'effacer leur fiche.
    const slow = setTimeout(() => update({ slow: true }), 20000);
    return () => {
      clearInterval(poll);
      clearTimeout(slow);
    };
  }, [waitingId]);

  const list = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (apps.data ?? [])
      .map((a) => {
        const measured = sizes?.[a.id];
        return { ...a, size: measured ?? a.size, measured: measured != null };
      })
      .filter((a) => !onlyBroken || a.broken)
      .filter((a) => !q || a.name.toLowerCase().includes(q) || a.publisher?.toLowerCase().includes(q))
      .sort(SORTS[sort].fn);
  }, [apps.data, sizes, query, sort, onlyBroken]);

  const brokenCount = (apps.data ?? []).filter((a) => a.broken).length;
  // Plus aucune entrée fantôme (toutes nettoyées) : on retire le filtre.
  useEffect(() => {
    if (onlyBroken && apps.data && brokenCount === 0) setOnlyBroken(false);
  }, [onlyBroken, apps.data, brokenCount]);

  const total = list.reduce((s, a) => s + a.size, 0);
  const busy = !!flow && !["done", "error", "still", "leftovers"].includes(flow.step);

  // ---------- Parcours de désinstallation ----------

  async function startUninstall(app) {
    setFlow({ app, step: "launching" });
    try {
      await invoke("uninstall_app", { id: app.id });
      // Store : la suppression est déjà faite. Programme classique : un assistant s'est ouvert.
      if (app.source === "store") await checkLeftovers(app);
      else setFlow({ app, step: "waiting" });
    } catch (err) {
      setFlow({ app, step: "error", message: String(err) });
    }
  }

  // `extra` : infos gardées tout au long du parcours (mode, note de sauvegarde).
  async function checkLeftovers(app, extra = {}) {
    setFlow({ app, ...extra, step: "checking" });
    try {
      const report = await invoke("find_app_leftovers", { id: app.id });
      if (report.stillInstalled) {
        setFlow({ app, ...extra, step: "still" });
      } else {
        // Les correspondances sûres sont cochées d'office, les « noms proches » non.
        const selected = new Set(report.leftovers.filter((l) => l.confidence === "high").map((l) => l.path));
        setFlow({ app, ...extra, step: "leftovers", leftovers: report.leftovers, selected });
        apps.reload();
      }
    } catch (err) {
      setFlow({ app, ...extra, step: "error", message: String(err) });
    }
  }

  // Entrée fantôme : pas d'assistant à lancer. Rust sauvegarde la fiche du
  // registre puis la supprime ; on enchaîne directement sur les restes.
  async function cleanBrokenEntry(app) {
    const extra = { mode: "broken" };
    setFlow({ app, ...extra, step: "launching" });
    try {
      const note = await invoke("remove_broken_entry", { id: app.id });
      await checkLeftovers(app, { ...extra, note });
    } catch (err) {
      setFlow({ app, ...extra, step: "error", message: String(err) });
    }
  }

  async function quarantineLeftovers() {
    const paths = [...flow.selected];
    setFlow({ ...flow, step: "cleaning" });
    const results = await invoke("quarantine_leftovers", { paths });
    const ok = results.filter((r) => r.ok);
    const failed = results.filter((r) => !r.ok);
    setFlow({
      ...flow,
      step: "done",
      message:
        `${ok.length} dossier(s) mis en quarantaine (${formatBytes(ok.reduce((s, r) => s + r.size, 0))}).` +
        (failed.length ? ` ${failed.length} refusé(s) : ${failed.map((f) => f.error).join(" · ")}` : ""),
    });
  }

  function toggleLeftover(path) {
    const selected = new Set(flow.selected);
    selected.has(path) ? selected.delete(path) : selected.add(path);
    setFlow({ ...flow, selected });
  }

  return (
    <div className="page">
      <header className="page__header">
        <div>
          <h1>Logiciels</h1>
          <p className="muted">Désinstallation par l'assistant officiel, puis recherche des restes.</p>
        </div>
        <button className="btn" onClick={apps.reload} disabled={apps.loading}>
          {apps.loading ? "Lecture…" : "Actualiser"}
        </button>
      </header>

      {flow && (
        <div ref={panelRef} className="uninstall-anchor">
        <UninstallPanel
          flow={flow}
          setFlow={setFlow}
          onStart={startUninstall}
          onDone={(app) => checkLeftovers(app, { mode: flow.mode })}
          onQuarantine={quarantineLeftovers}
          onToggle={toggleLeftover}
        />
        </div>
      )}

      <div className="toolbar" style={{ marginBottom: 16 }}>
        <input className="input" placeholder="Rechercher un logiciel ou un éditeur…" value={query} onChange={(e) => setQuery(e.target.value)} />
        <div className="segmented segmented--small">
          {Object.entries(SORTS).map(([id, s]) => (
            <button key={id} className={`segmented__item ${sort === id ? "is-active" : ""}`} onClick={() => setSort(id)}>
              {s.label}
            </button>
          ))}
        </div>
        {brokenCount > 0 && (
          <button
            className={`btn btn--small ${onlyBroken ? "" : "btn--ghost"}`}
            title="Logiciels listés par Windows dont le désinstalleur a disparu"
            onClick={() => setOnlyBroken((v) => !v)}
          >
            Entrées fantômes ({brokenCount})
          </button>
        )}
        <span className="muted toolbar__info">
          {list.length} logiciels · {formatBytes(total)}
          {apps.data && !sizes && (
            <span className="measuring">
              <ClockSpinner label="Mesure des tailles en cours" />
              mesure des tailles…
            </span>
          )}
        </span>
      </div>

      {apps.error && <p className="error">{apps.error}</p>}
      {!apps.data && apps.loading && <p className="muted">Lecture des logiciels installés…</p>}

      <div className="table table--apps">
        <div className="table__head">
          <span>Logiciel</span>
          <span className="num">Taille</span>
          <span>Dernière utilisation</span>
          <span>Installé le</span>
          <span />
        </div>
        {list.map((a) => (
          <div className="table__row" key={a.id}>
            <span className="startup__main">
              <span className="startup__title">
                <strong>{a.name}</strong>
                {a.source === "store" && <Badge>Store</Badge>}
                {a.running && <Badge tone="warn">Ouvert</Badge>}
                {a.broken && <Badge tone="danger">Désinstalleur introuvable</Badge>}
              </span>
              <span className="hint">{[a.publisher, a.version].filter(Boolean).join(" · ")}</span>
            </span>
            {/* Pendant la mesure, les tailles provisoires sont estompées. */}
            <span
              className={`num ${!sizes && apps.data ? "is-provisional" : ""}`}
              title={a.measured ? "Taille mesurée sur le disque" : "Taille déclarée par l'installeur"}
            >
              {a.size ? `${a.measured ? "" : "≈ "}${formatBytes(a.size)}` : sizes ? "?" : "…"}
            </span>
            <span className={a.lastUsed ? "" : "muted"} title={a.runCount ? `${a.runCount} lancement(s) enregistré(s)` : undefined}>
              {relTime(a.lastUsed) ?? "Inconnue"}
            </span>
            <span className="muted">{formatDate(a.installDate)}</span>
            <span className="actions">
              {confirming === a.id ? (
                <>
                  {/* Confirmation demandée dans deux cas : appli Store (Windows supprime tout
                      immédiatement, sans assistant ni retour arrière) et entrée fantôme
                      (modification du registre, sauvegardée en .reg). */}
                  <button
                    className="btn btn--danger btn--small"
                    onClick={() => { setConfirming(null); a.broken ? cleanBrokenEntry(a) : startUninstall(a); }}
                  >
                    {a.broken ? "Nettoyer" : "Supprimer"}
                  </button>
                  <button className="btn--link" onClick={() => setConfirming(null)}>Annuler</button>
                </>
              ) : (
                <button
                  className="btn btn--ghost btn--small"
                  disabled={busy}
                  title={
                    a.broken
                      ? "Retire l'entrée de la liste Windows (sauvegarde .reg), puis cherche les restes"
                      : a.source === "store"
                        ? "Supprime l'appli et ses données, sans retour arrière"
                        : "Ouvre l'assistant de désinstallation"
                  }
                  onClick={() => (a.broken || a.source === "store" ? setConfirming(a.id) : startUninstall(a))}
                >
                  {a.broken ? "Nettoyer l'entrée" : "Désinstaller"}
                </button>
              )}
            </span>
          </div>
        ))}
      </div>

      <p className="hint" style={{ marginTop: 12 }}>
        « Dernière utilisation » vient de l'historique Windows des lancements (menu Démarrer,
        Explorateur, raccourcis). Un jeu lancé depuis Steam ou un launcher n'y apparaît pas : il
        reste « Inconnue », ce qui ne veut pas dire qu'il n'a jamais servi.
      </p>
      <p className="hint" style={{ marginTop: 8 }}>
        « Désinstalleur introuvable » : Windows liste encore le logiciel, mais le programme de
        désinstallation a disparu (dossier supprimé à la main, désinstallation interrompue).
        « Nettoyer l'entrée » sauvegarde la fiche du registre dans un fichier .reg (double-clic
        dessus pour l'annuler), la supprime, puis cherche les restes.
      </p>
    </div>
  );
}

function UninstallPanel({ flow, setFlow, onStart, onDone, onQuarantine, onToggle }) {
  const { app, step } = flow;
  const close = () => setFlow(null);
  const broken = flow.mode === "broken";
  const gone = broken ? `L'entrée de ${app.name} est retirée de Windows` : `${app.name} est désinstallé`;

  return (
    <div className="card uninstall-panel">
      <div className="card__header">
        <h2 className="card__title">{broken ? "Nettoyer" : "Désinstaller"} {app.name}</h2>
        {["done", "error", "still", "leftovers"].includes(step) && (
          <button className="btn btn--ghost btn--small" onClick={close}>Fermer</button>
        )}
      </div>

      {step === "launching" && (
        <p className="muted">{broken ? "Sauvegarde et suppression de l'entrée…" : "Lancement…"}</p>
      )}
      {flow.note && step !== "launching" && <p className="hint" style={{ marginBottom: 10 }}>{flow.note}</p>}
      {step === "waiting" && (
        <>
          {flow.uninstalled && (
            <p className="flash tone-ok">Désinstallation confirmée : {app.name} n'est plus enregistré dans Windows.</p>
          )}
          <div className="toolbar">
            <button className="btn btn--danger btn--icon" disabled={!flow.uninstalled} onClick={() => onDone(app)}>
              {flow.uninstalled ? <TrashIcon /> : <ClockSpinner label="Désinstallation en cours" />}
              {flow.uninstalled ? "Chercher et supprimer les restes" : "Désinstallation en cours…"}
            </button>
            <button className="btn--link" onClick={close}>Annuler</button>
          </div>
          {flow.slow && !flow.uninstalled && (
            <button className="btn--link hint" onClick={() => onDone(app)}>
              L'assistant est fermé mais rien ne bouge ? Vérifier maintenant
            </button>
          )}
        </>
      )}
      {step === "checking" && <p className="muted">Vérification et recherche des restes…</p>}
      {step === "still" && (
        <>
          <p className="notice">{app.name} est toujours installé : l'assistant a peut-être été annulé, ou n'est pas encore terminé.</p>
          <div className="toolbar" style={{ marginTop: 10 }}>
            <button className="btn" onClick={() => onDone(app)}>Revérifier</button>
          </div>
        </>
      )}
      {(step === "leftovers" || step === "cleaning") && (
        flow.leftovers.length === 0 ? (
          <p className="flash tone-ok">{gone}, et aucun reste n'a été trouvé.</p>
        ) : (
          <>
            <p>
              {gone}. Ces dossiers portent encore son nom. Ceux marqués « sûr »
              sont cochés ; vérifie les « à vérifier » avant de les cocher. Tout part en quarantaine,
              donc récupérable.
            </p>
            <div className="stack" style={{ margin: "12px 0" }}>
              {flow.leftovers.map((l) => (
                <label key={l.path} className="leftover">
                  <input type="checkbox" checked={flow.selected.has(l.path)} onChange={() => onToggle(l.path)} />
                  <span className="startup__main">
                    <span className="startup__title">
                      <Badge tone={l.confidence === "high" ? "ok" : "warn"}>{l.confidence === "high" ? "Sûr" : "À vérifier"}</Badge>
                      <span className="hint">{l.reason}</span>
                    </span>
                    <span className="startup__cmd">{l.path}</span>
                  </span>
                  <span className="num">{formatBytes(l.size)}</span>
                </label>
              ))}
            </div>
            <button className="btn btn--danger btn--icon" disabled={flow.selected.size === 0 || step === "cleaning"} onClick={onQuarantine}>
              <TrashIcon />
              {step === "cleaning" ? "Mise en quarantaine…" : `Mettre en quarantaine (${flow.selected.size})`}
            </button>
          </>
        )
      )}
      {step === "done" && <p className="flash tone-ok">{flow.message}</p>}
      {step === "error" && <p className="error">{flow.message}</p>}
    </div>
  );
}
