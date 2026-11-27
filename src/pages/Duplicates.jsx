import { useEffect, useMemo, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { useCommand } from "../hooks/useCommand";
import TrashIcon from "../components/TrashIcon";
import { formatBytes, formatNumber } from "../lib/format";

const TABS = [
  { id: "images", label: "Images" },
  { id: "videos", label: "Vidéos" },
  { id: "documents", label: "Documents" },
];
const PAGE = 60; // groupes affichés à la fois, pour garder l'interface fluide

/**
 * Quelle copie garder par défaut ? On pénalise ce qui ressemble à une copie
 * accidentelle : un fichier dans Téléchargements, un nom en « (1) » ou « - Copie ».
 * À égalité, on garde la plus ancienne (probablement l'originale).
 */
function defaultKeep(files) {
  const penalty = (f) => {
    const p = f.path.toLowerCase();
    let score = 0;
    if (p.includes("\\downloads\\") || p.includes("\\téléchargements\\")) score += 2;
    if (/\(\d+\)|copie|copy/i.test(f.name)) score += 2;
    return score;
  };
  return [...files].sort((a, b) => penalty(a) - penalty(b) || a.modified - b.modified || a.path.length - b.path.length)[0].path;
}

// Un fichier rangé dans un projet (site, appli, maquette) est souvent un doublon
// VOULU : le projet en a besoin à cet endroit. On ne le coche pas par défaut.
const inProject = (path) => /\\(src|assets|public|static|res|resources)\\/i.test(path);

const PHASES = { 1: "Recherche des fichiers", 2: "Comparaison rapide", 3: "Vérification complète" };

export default function Duplicates() {
  const roots = useCommand("get_scan_roots");
  const [rootPath, setRootPath] = useState("");
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState(null);
  const [report, setReport] = useState(null);
  const [tab, setTab] = useState("images");
  const [choices, setChoices] = useState({}); // groupe → { keep, spare: Set des copies qu'on garde aussi }
  const [shown, setShown] = useState(PAGE);
  const [message, setMessage] = useState(null);
  const [confirming, setConfirming] = useState(false);

  useEffect(() => {
    if (!rootPath && roots.data?.length) setRootPath(roots.data[0].path);
  }, [roots.data, rootPath]);

  useEffect(() => {
    invoke("get_last_duplicates").then((r) => r && loadReport(r));
  }, []);

  function loadReport(r) {
    setReport(r);
    setRootPath(r.root);
    setChoices(
      Object.fromEntries(
        r.groups.map((g) => {
          const keep = defaultKeep(g.files);
          const spare = new Set(g.files.filter((f) => f.path !== keep && inProject(f.path)).map((f) => f.path));
          return [g.id, { keep, spare }];
        }),
      ),
    );
  }

  async function start() {
    setRunning(true);
    setMessage(null);
    setProgress(null);
    const unlisten = await listen("dup-progress", (e) => setProgress(e.payload));
    try {
      loadReport(await invoke("start_duplicates", { path: rootPath }));
      setShown(PAGE);
    } catch (err) {
      setMessage({ tone: "danger", text: String(err) });
    } finally {
      unlisten();
      setRunning(false);
    }
  }

  // Fichiers à retirer d'un groupe = tous, sauf celui gardé et ceux épargnés.
  const toRemove = (g) => {
    const c = choices[g.id];
    return c ? g.files.filter((f) => f.path !== c.keep && !c.spare.has(f.path)) : [];
  };

  const stats = useMemo(() => {
    const s = Object.fromEntries(TABS.map((t) => [t.id, { groups: 0, wasted: 0 }]));
    for (const g of report?.groups ?? []) {
      s[g.category].groups += 1;
      s[g.category].wasted += g.size * (g.files.length - 1);
    }
    return s;
  }, [report]);

  const groups = (report?.groups ?? []).filter((g) => g.category === tab);
  const selection = groups.flatMap((g) => toRemove(g).map((f) => ({ remove: f.path, keep: choices[g.id].keep, size: g.size })));
  const selectionSize = selection.reduce((s, i) => s + i.size, 0);

  function setKeep(g, path) {
    setChoices((c) => ({ ...c, [g.id]: { keep: path, spare: new Set([...c[g.id].spare].filter((p) => p !== path)) } }));
  }
  function toggleSpare(g, path) {
    setChoices((c) => {
      const spare = new Set(c[g.id].spare);
      spare.has(path) ? spare.delete(path) : spare.add(path);
      return { ...c, [g.id]: { ...c[g.id], spare } };
    });
  }

  async function quarantine() {
    setConfirming(false);
    const results = await invoke("quarantine_duplicates", {
      items: selection.map(({ remove, keep }) => ({ remove, keep })),
    });
    const ok = results.filter((r) => r.ok);
    const failed = results.filter((r) => !r.ok);
    setMessage({
      tone: failed.length ? "warn" : "ok",
      text:
        `${ok.length} doublon(s) mis en quarantaine (${formatBytes(ok.reduce((s, r) => s + r.size, 0))}).` +
        (failed.length ? ` ${failed.length} ignoré(s) : ${[...new Set(failed.map((f) => f.error))].join(" · ")}` : ""),
    });
    const fresh = await invoke("get_last_duplicates");
    if (fresh) loadReport(fresh);
  }

  const pct = progress?.bytesToHash ? Math.min(100, (progress.bytesHashed / progress.bytesToHash) * 100) : null;

  return (
    <div className="page">
      <header className="page__header">
        <div>
          <h1>Doublons</h1>
          <p className="muted">Fichiers au contenu strictement identique, octet pour octet.</p>
        </div>
      </header>

      <div className="toolbar" style={{ marginBottom: 16 }}>
        <select className="input" value={rootPath} onChange={(e) => setRootPath(e.target.value)} disabled={running}>
          {roots.data?.map((r) => (
            <option key={r.path} value={r.path}>{r.label} ({r.path})</option>
          ))}
        </select>
        {running ? (
          <button className="btn" onClick={() => invoke("cancel_duplicates")}>Annuler</button>
        ) : (
          <button className="btn btn--primary" onClick={start} disabled={!rootPath}>Rechercher</button>
        )}
        {report && !running && (
          <span className="muted toolbar__info">
            {formatNumber(report.filesScanned)} fichiers comparés en {formatNumber(report.durationMs / 1000, 1)} s
            {report.cancelled && " · recherche interrompue (résultats partiels)"}
          </span>
        )}
      </div>

      {running && (
        <div className="scan-progress" style={{ marginBottom: 16 }}>
          {pct == null ? (
            <div className="scan-progress__bar" />
          ) : (
            <div className="usage__track"><div className="usage__fill tone-neutral" style={{ width: `${pct}%` }} /></div>
          )}
          <p>
            {PHASES[progress?.phase] ?? "Démarrage"}…{" "}
            {progress?.phase === 1 && `${formatNumber(progress.files)} fichiers trouvés`}
            {progress?.phase === 2 && `${formatNumber(progress.candidates)} fichiers de même taille à comparer`}
            {progress?.phase === 3 && `${formatBytes(progress.bytesHashed)} / ${formatBytes(progress.bytesToHash)} lus`}
          </p>
        </div>
      )}

      {message && (
        <p className={`flash tone-${message.tone}`} onClick={() => setMessage(null)} style={{ marginBottom: 16 }}>
          {message.text}
        </p>
      )}

      {report && !running && (
        <>
          <div className="segmented" role="tablist">
            {TABS.map((t) => (
              <button
                key={t.id}
                role="tab"
                aria-selected={tab === t.id}
                className={`segmented__item ${tab === t.id ? "is-active" : ""}`}
                onClick={() => { setTab(t.id); setShown(PAGE); setConfirming(false); }}
              >
                {t.label} <span className="muted">· {stats[t.id].groups} · {formatBytes(stats[t.id].wasted)}</span>
              </button>
            ))}
          </div>

          {groups.length === 0 ? (
            <div className="empty"><p>Aucun doublon dans cette catégorie.</p></div>
          ) : (
            <>
              <p className="hint" style={{ marginBottom: 12 }}>
                Pour chaque groupe, la copie <strong>gardée</strong> est présélectionnée (de préférence
                hors Téléchargements, sans « (1) » ni « Copie » dans le nom, la plus ancienne). Les
                autres partent en quarantaine. Décoche « Retirer » pour garder plusieurs copies. Les fichiers rangés dans un projet
                (dossiers assets, src, public…) ne sont pas cochés : le projet en a souvent besoin.
              </p>
              <div className="stack">
                {groups.slice(0, shown).map((g) => (
                  <DupGroupCard key={g.id} group={g} choice={choices[g.id]} onKeep={setKeep} onSpare={toggleSpare} />
                ))}
              </div>
              {groups.length > shown && (
                <button className="btn" style={{ marginTop: 12 }} onClick={() => setShown((n) => n + PAGE)}>
                  Afficher {Math.min(PAGE, groups.length - shown)} groupes de plus
                </button>
              )}

              <div className="dup-actions">
                <span>
                  <strong>{selection.length}</strong> copie(s) à retirer dans cet onglet ·{" "}
                  <strong>{formatBytes(selectionSize)}</strong>
                </span>
                {confirming ? (
                  <>
                    <span className="muted">Mettre en quarantaine ?</span>
                    <button className="btn btn--danger btn--icon" onClick={quarantine}><TrashIcon />Confirmer</button>
                    <button className="btn--link" onClick={() => setConfirming(false)}>Annuler</button>
                  </>
                ) : (
                  <button className="btn btn--danger btn--icon" disabled={selection.length === 0} onClick={() => setConfirming(true)}>
                    <TrashIcon />
                    Retirer les doublons
                  </button>
                )}
              </div>
            </>
          )}
        </>
      )}

      {!report && !running && (
        <div className="empty">
          <p>Choisis un emplacement puis lance la recherche.</p>
          <p className="hint">AppData, Program Files et Windows sont toujours ignorés : leurs « doublons » sont voulus.</p>
        </div>
      )}
    </div>
  );
}

function DupGroupCard({ group: g, choice, onKeep, onSpare }) {
  const [broken, setBroken] = useState(false);
  if (!choice) return null;
  // L'en-tête montre la copie gardée : c'est elle qui « représente » le groupe.
  const first = g.files.find((f) => f.path === choice.keep) ?? g.files[0];
  return (
    <section className="card dup-group">
      <header className="dup-group__head">
        {g.category === "images" && !broken ? (
          // Aperçu via le protocole « asset » de Tauri : l'interface n'a pas accès
          // au disque, Rust lui sert le fichier (limité au dossier utilisateur).
          <img className="dup-thumb" src={convertFileSrc(first.path)} alt="" loading="lazy" onError={() => setBroken(true)} />
        ) : (
          <span className="dup-thumb dup-thumb--ext">{first.name.split(".").pop()?.toUpperCase()}</span>
        )}
        <div className="startup__main">
          <strong>{first.name}</strong>
          <span className="hint">
            {g.files.length} copies de {formatBytes(g.size)} · {formatBytes(g.size * (g.files.length - 1))} récupérables
          </span>
        </div>
      </header>
      <div className="dup-files">
        {g.files.map((f) => {
          const kept = choice.keep === f.path;
          const spared = choice.spare.has(f.path);
          return (
            <div key={f.path} className={`dup-file ${kept ? "is-kept" : spared ? "" : "is-removed"}`}>
              <label className="dup-file__keep" title="Garder cette copie">
                <input type="radio" name={`keep-${g.id}`} checked={kept} onChange={() => onKeep(g, f.path)} />
                Garder
              </label>
              <span className="startup__main">
                <span className="startup__title">
                  {f.name}
                  {inProject(f.path) && <span className="badge tone-warn" title="Dans un dossier de projet : souvent un doublon voulu">Projet</span>}
                </span>
                <span className="startup__cmd" title={f.folder}>{f.folder}</span>
              </span>
              <span className="muted q-date">{new Date(f.modified * 1000).toLocaleDateString("fr-FR")}</span>
              {kept ? (
                <span className="badge tone-ok">Gardé</span>
              ) : (
                <label className="dup-file__remove">
                  <input type="checkbox" checked={!spared} onChange={() => onSpare(g, f.path)} />
                  Retirer
                </label>
              )}
              <button className="btn--link" onClick={() => revealItemInDir(f.path)}>Voir</button>
            </div>
          );
        })}
      </div>
    </section>
  );
}
