//! Caches : repérage, mesure et vidage.
//!
//! Un cache, c'est une copie locale de quelque chose qu'un programme sait
//! recréer (pages web déjà visitées, shaders déjà compilés, paquets déjà
//! téléchargés...). Le vider est sans danger pour tes données ; le coût est
//! seulement que le programme sera un peu plus lent la prochaine fois, le
//! temps de reconstruire ce dont il a besoin.
//!
//! Choix important : ici on supprime DIRECTEMENT, sans quarantaine. Mettre
//! 10 Go de cache de côté pendant 30 jours ne libérerait rien pendant 30
//! jours, alors que ces fichiers se recréent tout seuls.
//!
//! Sécurité :
//! - on ne vide que le CONTENU des dossiers listés, jamais le dossier lui-même ;
//! - la liste est fixée dans le code (pas de chemins venant de l'interface) ;
//! - les fichiers verrouillés par un programme ouvert sont simplement ignorés.

use crate::quarantine::force_remove;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub struct Target {
    pub id: String,
    pub label: String,
    pub category: &'static str,
    pub description: String,
    pub paths: Vec<PathBuf>,
    pub admin: bool,
    pub exes: Vec<String>, // processus qui utilisent ce cache (minuscules)
    pub caution: Option<String>,
    pub location: String, // dossier affiché dans l'interface, pour savoir d'où ça vient
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheInfo {
    pub id: String,
    pub label: String,
    pub category: &'static str,
    pub description: String,
    pub paths: Vec<String>,
    pub size: u64,
    pub file_count: u64,
    pub admin: bool,
    pub running: bool,
    pub caution: Option<String>,
    pub location: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanResult {
    pub id: String,
    pub label: String,
    pub freed: u64,
    pub skipped: u64, // éléments impossibles à supprimer (verrouillés ou droits insuffisants)
}

fn var(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).map(PathBuf::from)
}

// ---------- Liste des caches connus ----------

#[allow(clippy::too_many_arguments)]
fn target(
    id: &str,
    label: &str,
    category: &'static str,
    description: &str,
    paths: Vec<Option<PathBuf>>,
    admin: bool,
    exes: &[&str],
    caution: Option<&str>,
) -> Target {
    let paths: Vec<PathBuf> = paths.into_iter().flatten().collect();
    Target {
        id: id.into(),
        label: label.into(),
        category,
        description: description.into(),
        location: paths.first().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        paths,
        admin,
        exes: exes.iter().map(|e| e.to_lowercase()).collect(),
        caution: caution.map(Into::into),
    }
}

fn static_targets() -> Vec<Target> {
    let local = var("LOCALAPPDATA");
    let roaming = var("APPDATA");
    let home = var("USERPROFILE");
    let windir = var("SystemRoot");
    let progdata = var("ProgramData");
    let j = |base: &Option<PathBuf>, sub: &str| base.as_ref().map(|b| b.join(sub));

    vec![
        // --- Windows ---
        target("win_temp_user", "Fichiers temporaires (utilisateur)", "Windows",
            "Laissés par les installeurs et les programmes. Ceux en cours d'utilisation sont ignorés.",
            vec![var("TEMP")], false, &[], None),
        target("win_temp_system", "Fichiers temporaires (Windows)", "Windows",
            "Fichiers temporaires du système.",
            vec![j(&windir, "Temp")], true, &[], None),
        target("win_crashdumps", "Rapports de plantage", "Windows",
            "Copies mémoire créées quand un programme plante. Utiles seulement pour un développeur qui débogue.",
            vec![j(&local, "CrashDumps"),
                 j(&progdata, r"Microsoft\Windows\WER\ReportArchive"),
                 j(&progdata, r"Microsoft\Windows\WER\ReportQueue")], false, &[], None),
        target("win_update", "Téléchargements Windows Update", "Windows",
            "Fichiers de mises à jour déjà installées. Windows retélécharge ce dont il a besoin.",
            vec![j(&windir, r"SoftwareDistribution\Download")], true, &[],
            Some("Ne pas vider pendant qu'une mise à jour s'installe.")),
        target("win_delivery", "Optimisation de la distribution", "Windows",
            "Morceaux de mises à jour gardés pour les partager avec d'autres PC.",
            vec![j(&windir, r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache")],
            true, &[], None),
        target("gpu_shaders", "Caches de shaders (carte graphique)", "Windows",
            "Effets graphiques précompilés. Les jeux les recompilent : premier lancement un peu plus lent, parfois quelques saccades.",
            vec![j(&local, "D3DSCache"), j(&local, r"NVIDIA\DXCache"), j(&local, r"NVIDIA\GLCache"),
                 j(&local, r"AMD\DxCache"), j(&home, r"AppData\LocalLow\Intel\ShaderCache")], false, &[], None),
        // --- Développement ---
        target("dev_npm", "npm", "Développement",
            "Paquets déjà téléchargés par npm. Retéléchargés au prochain « npm install » qui en a besoin.",
            vec![j(&local, "npm-cache")], false, &[], None),
        target("dev_cargo", "Cargo (Rust)", "Développement",
            "Bibliothèques Rust téléchargées. Retéléchargées à la prochaine compilation qui en a besoin.",
            vec![j(&home, r".cargo\registry\cache"), j(&home, r".cargo\registry\src")], false, &["cargo.exe"],
            Some("La prochaine compilation de tes projets Rust sera plus longue.")),
        target("dev_pip", "pip (Python)", "Développement", "Paquets Python déjà téléchargés.",
            vec![j(&local, r"pip\Cache")], false, &[], None),
        target("dev_yarn", "Yarn", "Développement", "Paquets déjà téléchargés par Yarn.",
            vec![j(&local, r"Yarn\Cache")], false, &[], None),
        target("dev_gradle", "Gradle", "Développement", "Dépendances Java/Android téléchargées.",
            vec![j(&home, r".gradle\caches")], false, &[], None),
        // --- Création ---
        target("adobe_media", "Adobe Media Cache", "Création",
            "Fichiers audio et vidéo préparés par Premiere Pro et After Effects. Recréés à l'ouverture des projets.",
            vec![j(&roaming, r"Adobe\Common\Media Cache Files"), j(&roaming, r"Adobe\Common\Media Cache"),
                 j(&roaming, r"Adobe\Common\Peak Files")], false,
            &["adobe premiere pro.exe", "afterfx.exe", "adobe media encoder.exe"],
            Some("Ferme Premiere et After Effects avant.")),
        // --- Applications ---
        target("app_spotify", "Spotify", "Applications et jeux",
            "Musique mise en cache pour la lecture. Les titres téléchargés hors-ligne seront à retélécharger.",
            vec![j(&local, r"Spotify\Storage"), j(&local, r"Spotify\Data")], false, &["spotify.exe"], None),
        target("app_steam_web", "Steam (pages web)", "Applications et jeux",
            "Cache du magasin et de la communauté Steam.",
            vec![j(&local, r"Steam\htmlcache")], false, &["steam.exe", "steamwebhelper.exe"], None),
    ]
}

// ---------- Détection automatique ----------

/// Sous-dossiers de cache d'un profil Chromium / Electron.
const CHROMIUM_CACHE_DIRS: &[&str] = &["Cache", "Code Cache", "GPUCache", "DawnCache", "DawnGraphiteCache", "DawnWebGPUCache", "CachedData"];
/// Caches au niveau « User Data » (partagés entre profils).
const CHROMIUM_SHARED_DIRS: &[&str] = &["ShaderCache", "GrShaderCache", "GraphiteDawnCache"];

/// Le nom d'exécutable ne correspond pas toujours au nom du dossier.
fn exe_for(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "edge" => "msedge.exe".into(),
        "brave-browser" => "brave.exe".into(),
        "opera stable" => "opera.exe".into(),
        other => format!("{other}.exe"),
    }
}

fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.is_dir() && !m.file_type().is_symlink()).unwrap_or(false)
}

/// Visite les sous-dossiers jusqu'à `depth` niveaux, sans suivre les liens.
fn walk_dirs(root: &Path, depth: u32, skip: &[&str], out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let Ok(rd) = fs::read_dir(root) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if skip.contains(&name.as_str()) || !is_real_dir(&path) {
            continue;
        }
        out.push(path.clone());
        walk_dirs(&path, depth - 1, skip, out);
    }
}

/// Vrais navigateurs, reconnus au nom de leur dossier. Tout le reste qui a la
/// même structure est un programme qui embarque Chromium sans être un
/// navigateur : jeu RPG Maker, launcher, client Steam...
fn browser_name(folder: &str) -> Option<&'static str> {
    match folder.to_lowercase().as_str() {
        "chrome" => Some("Google Chrome"),
        "edge" => Some("Microsoft Edge"),
        "brave-browser" => Some("Brave"),
        "vivaldi" => Some("Vivaldi"),
        "chromium" => Some("Chromium"),
        "dia" => Some("Dia"),
        "arc" => Some("Arc"),
        "opera stable" | "opera gx stable" => Some("Opera"),
        "yandexbrowser" => Some("Yandex"),
        _ => None,
    }
}

/// Programmes basés sur Chromium (navigateurs, applis WebView2, jeux et
/// launchers qui embarquent un navigateur), reconnus à leur STRUCTURE plutôt
/// qu'à une liste figée : un dossier avec un fichier « Local State » et un
/// profil « Default ».
fn discover_chromium(own_dir: Option<&Path>) -> Vec<Target> {
    let Some(local) = var("LOCALAPPDATA") else { return Vec::new() };

    // (dossier de base, chemins trouvés dessous). Les applis du Microsoft Store
    // rangent leurs données dans Packages\<appli>\LocalCache\Local : on les
    // parcourt à part, sinon il faudrait descendre trop profond partout.
    let mut bases: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    let mut found = Vec::new();
    walk_dirs(&local, 4, &["packages", "temp", "npm-cache", "pip"], &mut found);
    bases.push((local.clone(), found));
    if let Ok(rd) = fs::read_dir(local.join("Packages")) {
        for pkg in rd.flatten() {
            let base = pkg.path().join(r"LocalCache\Local");
            let mut found = Vec::new();
            walk_dirs(&base, 3, &[], &mut found);
            bases.push((base, found));
        }
    }

    let mut targets = Vec::new();
    for (base, dirs) in bases {
        for dir in dirs {
            if !(dir.join("Local State").is_file() && dir.join("Default").is_dir()) {
                continue;
            }
            if own_dir.is_some_and(|own| dir.starts_with(own)) {
                continue; // les fichiers de l'Optimiseur lui-même
            }
            let rel: Vec<String> = dir
                .strip_prefix(&base)
                .unwrap_or(&dir)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .filter(|c| c != "User Data" && c != "EBWebView")
                .collect();
            let first = rel.first().cloned().unwrap_or_else(|| "Application inconnue".into());
            let last = rel.last().cloned().unwrap_or_default();

            let (label, category, description, exe) = match browser_name(&last) {
                Some(name) => (
                    name.to_string(),
                    "Navigateurs",
                    "Pages, images et scripts déjà chargés. Historique, mots de passe et cookies ne sont pas touchés.",
                    exe_for(&last),
                ),
                None => (
                    first.clone(),
                    "Applications et jeux",
                    "Cache web intégré : ce programme embarque un moteur de navigateur (Chromium). Tes sauvegardes et réglages ne sont pas touchés.",
                    exe_for(&first),
                ),
            };

            // Profils : « Default », « Profile 1 », « Profile 2 »...
            let mut paths: Vec<PathBuf> = CHROMIUM_SHARED_DIRS.iter().map(|d| dir.join(d)).collect();
            if let Ok(rd) = fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n == "Default" || n.starts_with("Profile ") {
                        paths.extend(CHROMIUM_CACHE_DIRS.iter().map(|c| e.path().join(c)));
                    }
                }
            }

            targets.push(Target {
                id: format!("chromium:{}", dir.to_string_lossy()),
                label,
                category,
                description: description.into(),
                location: dir.to_string_lossy().into_owned(),
                paths,
                admin: false,
                exes: vec![exe],
                caution: None,
            });
        }
    }

    // Firefox a sa propre structure : Profiles\<nom>\cache2
    let ff = local.join(r"Mozilla\Firefox\Profiles");
    if let Ok(rd) = fs::read_dir(&ff) {
        let paths: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("cache2")).collect();
        if !paths.is_empty() {
            targets.push(Target {
                id: "browser:firefox".into(),
                label: "Firefox".into(),
                category: "Navigateurs",
                description: "Pages, images et scripts déjà chargés. Historique, mots de passe et cookies ne sont pas touchés.".into(),
                location: ff.to_string_lossy().into_owned(),
                paths,
                admin: false,
                exes: vec!["firefox.exe".into()],
                caution: None,
            });
        }
    }
    targets
}

/// Applications Electron (Discord, Signal, VS Code, Figma, Claude...), reconnues
/// à leurs dossiers « Code Cache » + « GPUCache » dans AppData\Roaming.
fn discover_electron() -> Vec<Target> {
    let Some(roaming) = var("APPDATA") else { return Vec::new() };
    let mut dirs = Vec::new();
    walk_dirs(&roaming, 2, &["microsoft", "adobe"], &mut dirs);

    dirs.into_iter()
        .filter(|d| d.join("Code Cache").is_dir() && d.join("GPUCache").is_dir())
        .map(|dir| {
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Target {
                id: format!("app:{}", dir.to_string_lossy()),
                label: name.clone(),
                category: "Applications et jeux",
                description: "Cache web de l'application (elle embarque son propre navigateur). Tes messages et réglages ne sont pas touchés.".into(),
                location: dir.to_string_lossy().into_owned(),
                paths: CHROMIUM_CACHE_DIRS.iter().map(|c| dir.join(c)).collect(),
                admin: false,
                exes: vec![exe_for(&name)],
                caution: None,
            }
        })
        .collect()
}

pub fn all_targets(own_dir: Option<&Path>) -> Vec<Target> {
    let mut targets = static_targets();
    let static_paths: Vec<PathBuf> = targets.iter().flat_map(|t| t.paths.clone()).collect();
    let static_labels: Vec<String> = targets.iter().map(|t| t.label.to_lowercase()).collect();

    for mut t in discover_chromium(own_dir).into_iter().chain(discover_electron()) {
        // Doublon avec un cache déjà listé (ex. Steam htmlcache) : on ne compte pas deux fois.
        let overlaps = t.paths.iter().any(|p| static_paths.iter().any(|s| p.starts_with(s) || s.starts_with(p)))
            || static_paths.iter().any(|s| s.starts_with(&t.location) || Path::new(&t.location).starts_with(s));
        if overlaps {
            continue;
        }
        // Même nom qu'une entrée existante (ex. Spotify) : on précise.
        if static_labels.contains(&t.label.to_lowercase()) {
            t.label = format!("{} (cache web)", t.label);
        }
        targets.push(t);
    }
    targets
}

// ---------- Mesure et nettoyage ----------

/// (taille, nombre de fichiers), sans suivre les liens.
pub fn measure(path: &Path) -> (u64, u64) {
    let Ok(meta) = fs::symlink_metadata(path) else { return (0, 0) };
    if meta.file_type().is_symlink() {
        return (0, 0);
    }
    if !meta.is_dir() {
        return (meta.len(), 1);
    }
    fs::read_dir(path)
        .map(|rd| {
            rd.flatten().map(|e| measure(&e.path())).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
        })
        .unwrap_or((0, 0))
}

pub fn scan(targets: Vec<Target>, running: &HashSet<String>) -> Vec<CacheInfo> {
    // Chaque cache est mesuré en parallèle sur un cœur différent.
    let mut infos: Vec<CacheInfo> = targets
        .into_par_iter()
        .filter_map(|t| {
            let existing: Vec<&PathBuf> = t.paths.iter().filter(|p| is_real_dir(p)).collect();
            if existing.is_empty() {
                return None; // ce programme n'est pas installé : on ne l'affiche pas
            }
            let (size, file_count) = existing.iter().map(|p| measure(p)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
            Some(CacheInfo {
                running: t.exes.iter().any(|e| running.contains(e)),
                paths: existing.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
                id: t.id,
                label: t.label,
                category: t.category,
                description: t.description,
                size,
                file_count,
                admin: t.admin,
                caution: t.caution,
                location: t.location,
            })
        })
        .filter(|i| i.size > 0)
        .collect();
    infos.sort_by(|a, b| b.size.cmp(&a.size));
    infos
}

/// Vide le contenu de chaque dossier du cache. Le dossier lui-même reste en place.
pub fn clean(target: &Target) -> CleanResult {
    let mut before = 0;
    let mut after = 0;
    let mut skipped = 0;

    for root in &target.paths {
        if !is_real_dir(root) {
            continue;
        }
        before += measure(root).0;
        if let Ok(rd) = fs::read_dir(root) {
            for entry in rd.flatten() {
                if force_remove(&entry.path()).is_err() {
                    skipped += 1; // verrouillé par un programme ouvert, ou droits insuffisants
                }
            }
        }
        after += measure(root).0;
    }
    CleanResult {
        id: target.id.clone(),
        label: target.label.clone(),
        freed: before.saturating_sub(after),
        skipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_empties_content_but_keeps_folder() {
        let root = std::env::temp_dir().join("optimiseur_cache_test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Cache/sub")).unwrap();
        fs::write(root.join("Cache/a.bin"), vec![0u8; 100]).unwrap();
        fs::write(root.join("Cache/sub/b.bin"), vec![0u8; 50]).unwrap();

        let t = Target {
            id: "t".into(), label: "Test".into(), category: "Test", description: String::new(),
            paths: vec![root.join("Cache"), root.join("Absent")],
            admin: false, exes: vec!["test.exe".into()], caution: None, location: String::new(),
        };
        let running: HashSet<String> = ["test.exe".to_string()].into();
        let info = scan(vec![t], &running);
        assert_eq!(info[0].size, 150);
        assert_eq!(info[0].file_count, 2);
        assert!(info[0].running);
        assert_eq!(info[0].paths.len(), 1); // le dossier absent n'est pas listé

        let t = Target {
            id: "t".into(), label: "Test".into(), category: "Test", description: String::new(),
            paths: vec![root.join("Cache")], admin: false, exes: vec![], caution: None, location: String::new(),
        };
        let r = clean(&t);
        assert_eq!(r.freed, 150);
        assert_eq!(r.skipped, 0);
        assert!(root.join("Cache").is_dir()); // le dossier reste
        assert_eq!(fs::read_dir(root.join("Cache")).unwrap().count(), 0); // mais il est vide
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn browser_names() {
        assert_eq!(browser_name("Chrome"), Some("Google Chrome"));
        assert_eq!(browser_name("rmmz-game"), None);
    }

    #[test]
    fn exe_mapping() {
        assert_eq!(exe_for("Edge"), "msedge.exe");
        assert_eq!(exe_for("discord"), "discord.exe");
    }
}
