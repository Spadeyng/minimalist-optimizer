//! Point d'entrée Rust de l'app : c'est ici qu'on déclare toutes les
//! commandes que le front peut appeler avec `invoke("nom_de_la_commande")`.
//!
//! Chaque commande est un « guichet » fin : elle récupère ce dont elle a
//! besoin (l'état partagé, les paramètres) et délègue le vrai travail aux
//! modules (system_info, battery, disk_health).

mod apps;
mod battery;
mod caches;
mod disk_health;
mod disk_scan;
mod duplicates;
mod processes;
mod quarantine;
mod startup;
mod system_info;

use std::sync::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sysinfo::{
    CpuRefreshKind, MemoryRefreshKind, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System,
};
use tauri::{AppHandle, Emitter, Manager, State};

/// État partagé entre tous les appels.
/// Le `Mutex` est un verrou : si deux appels arrivent en même temps, le
/// second attend que le premier ait fini avant de toucher au `System`.
struct Monitor(Mutex<System>);

// ---------- Analyse de l'espace disque ----------

/// État de l'analyse, dans un `Arc` (compteur de références partagé) pour
/// pouvoir le passer au fil de calcul qui tourne en arrière-plan.
#[derive(Default)]
struct ScanInner {
    /// Résultat de la dernière analyse, gardé en mémoire pour naviguer dedans.
    result: Mutex<Option<ScanResult>>,
    /// Progression de l'analyse en cours (None = aucune analyse en cours).
    running: Mutex<Option<Arc<disk_scan::Progress>>>,
}
#[derive(Default)]
struct Scanner(Arc<ScanInner>);

struct ScanResult {
    root_path: PathBuf,
    root: disk_scan::DirNode,
    summary: ScanSummary,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ScanSummary {
    root_path: String,
    total_size: u64,
    file_count: u64,
    dir_count: u64,
    error_count: u64,
    duration_ms: u64,
    cancelled: bool,
    /// Vrai si un élément a été restauré depuis l'analyse : la carte ne le montre pas encore.
    stale: bool,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ScanProgress {
    files: u64,
    dirs: u64,
    bytes: u64,
    errors: u64,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanRoot {
    label: String,
    path: String,
}

#[tauri::command]
fn get_system_overview(monitor: State<Monitor>) -> Result<system_info::SystemOverview, String> {
    let sys = monitor.0.lock().map_err(|e| e.to_string())?;
    Ok(system_info::overview(&sys))
}

#[tauri::command]
fn get_live_stats(monitor: State<Monitor>) -> Result<system_info::LiveStats, String> {
    let mut sys = monitor.0.lock().map_err(|e| e.to_string())?;
    Ok(system_info::live_stats(&mut sys))
}

/// `async` + `spawn_blocking` : la lecture batterie et surtout PowerShell
/// peuvent prendre 1 à 2 s. On les envoie sur un fil d'exécution à part pour
/// que l'interface reste fluide pendant ce temps.
#[tauri::command]
async fn get_battery_info() -> Result<Vec<battery::BatteryInfo>, String> {
    tauri::async_runtime::spawn_blocking(battery::batteries)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_disk_health() -> Result<disk_health::DiskHealthReport, String> {
    tauri::async_runtime::spawn_blocking(disk_health::report)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_processes(monitor: State<Monitor>) -> Result<processes::ProcessSnapshot, String> {
    let mut sys = monitor.0.lock().map_err(|e| e.to_string())?;
    Ok(processes::snapshot(&mut sys))
}

#[tauri::command]
fn kill_processes(monitor: State<Monitor>, pids: Vec<u32>) -> Result<processes::KillResult, String> {
    let mut sys = monitor.0.lock().map_err(|e| e.to_string())?;
    processes::kill(&mut sys, &pids)
}

/// Liste des programmes au démarrage, enrichie avec la RAM qu'ils utilisent
/// en ce moment s'ils tournent (= leur « coût » réel).
#[tauri::command]
fn get_startup_items(monitor: State<Monitor>) -> Result<Vec<startup::StartupItem>, String> {
    let mut items = startup::list();

    let mut sys = monitor.0.lock().map_err(|e| e.to_string())?;
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    // Table « nom d'exe → RAM totale » pour retrouver chaque programme en un coup.
    let mut memory_by_exe: HashMap<String, u64> = HashMap::new();
    for p in sys.processes().values() {
        let name = p.name().to_string_lossy().to_lowercase();
        *memory_by_exe.entry(name).or_default() += p.memory();
    }

    for item in &mut items {
        // 1er essai : l'exe de la ligne de commande.
        // 2e essai : le nom de l'entrée + ".exe". Utile pour les lanceurs :
        // Discord démarre via « Update.exe », mais le processus qui tourne
        // s'appelle « Discord.exe ». Pareil pour un raccourci « Spotify.lnk ».
        let by_name = format!(
            "{}.exe",
            item.name.trim_end_matches(".lnk").trim_end_matches(".LNK").to_lowercase()
        );
        item.memory = item
            .exe_name
            .as_ref()
            .and_then(|exe| memory_by_exe.get(exe))
            .or_else(|| memory_by_exe.get(&by_name))
            .copied();
    }
    Ok(items)
}

#[tauri::command]
fn set_startup_enabled(source: String, name: String, enabled: bool) -> Result<(), String> {
    startup::set_enabled(&source, &name, enabled)
}

/// Emplacements proposés dans la liste déroulante : dossiers perso + lecteurs.
#[tauri::command]
fn get_scan_roots() -> Vec<ScanRoot> {
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home = PathBuf::from(home);
        roots.push(ScanRoot { label: "Dossier utilisateur".into(), path: home.to_string_lossy().into_owned() });
        roots.push(ScanRoot { label: "Téléchargements".into(), path: home.join("Downloads").to_string_lossy().into_owned() });
    }
    if let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() {
        for d in disks.iter() {
            let mount = d.mount_point().to_string_lossy().into_owned();
            roots.push(ScanRoot { label: format!("Lecteur {mount}"), path: mount });
        }
    }
    roots
}

#[tauri::command]
async fn start_scan(app: AppHandle, scanner: State<'_, Scanner>, path: String) -> Result<ScanSummary, String> {
    let root_path = PathBuf::from(&path);
    if !root_path.is_dir() {
        return Err(format!("Dossier introuvable : {path}"));
    }

    let inner = scanner.0.clone();
    let progress = Arc::new(disk_scan::Progress::default());
    {
        let mut running = inner.running.lock().map_err(|e| e.to_string())?;
        if running.is_some() {
            return Err("Une analyse est déjà en cours.".into());
        }
        *running = Some(progress.clone());
    }

    // Fil séparé qui envoie la progression à l'interface 5 fois par seconde.
    // Le front l'écoute avec `listen("scan-progress", ...)`.
    let done = Arc::new(AtomicBool::new(false));
    {
        let (progress, done, app) = (progress.clone(), done.clone(), app.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                let _ = app.emit("scan-progress", ScanProgress {
                    files: progress.files.load(Ordering::Relaxed),
                    dirs: progress.dirs.load(Ordering::Relaxed),
                    bytes: progress.bytes.load(Ordering::Relaxed),
                    errors: progress.errors.load(Ordering::Relaxed),
                });
                std::thread::sleep(Duration::from_millis(200));
            }
        });
    }

    let started = Instant::now();
    let (scan_path, scan_progress) = (root_path.clone(), progress.clone());
    let outcome =
        tauri::async_runtime::spawn_blocking(move || disk_scan::scan(&scan_path, &scan_progress)).await;

    // Qu'il y ait eu une erreur ou non, on marque l'analyse comme terminée,
    // sinon plus aucune analyse ne pourrait être lancée.
    done.store(true, Ordering::Relaxed);
    if let Ok(mut running) = inner.running.lock() {
        *running = None;
    }
    let root = outcome.map_err(|e| e.to_string())?;

    let summary = ScanSummary {
        root_path: path,
        total_size: root.size,
        file_count: root.file_count,
        dir_count: progress.dirs.load(Ordering::Relaxed),
        error_count: progress.errors.load(Ordering::Relaxed),
        duration_ms: started.elapsed().as_millis() as u64,
        cancelled: progress.cancel.load(Ordering::Relaxed),
        stale: false,
    };
    *inner.result.lock().map_err(|e| e.to_string())? =
        Some(ScanResult { root_path, root, summary: summary.clone() });
    Ok(summary)
}

#[tauri::command]
fn cancel_scan(scanner: State<Scanner>) {
    if let Ok(running) = scanner.0.running.lock() {
        if let Some(progress) = running.as_ref() {
            // Chaque dossier vérifie ce drapeau avant d'être lu : l'arrêt est quasi immédiat.
            progress.cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// Résumé de la dernière analyse, pour la réafficher quand on revient sur la page.
#[tauri::command]
fn get_last_scan(scanner: State<Scanner>) -> Option<ScanSummary> {
    let result = scanner.0.result.lock().ok()?;
    result.as_ref().map(|r| r.summary.clone())
}

/// Contenu d'un dossier de la dernière analyse. `segments` = chemin depuis la
/// racine analysée, ex. ["AppData", "Local"].
#[tauri::command]
fn get_folder(scanner: State<Scanner>, segments: Vec<String>) -> Result<disk_scan::FolderView, String> {
    let result = scanner.0.result.lock().map_err(|e| e.to_string())?;
    let result = result.as_ref().ok_or("Aucune analyse disponible.")?;
    disk_scan::folder_view(&result.root, &result.root_path, segments)
        .ok_or_else(|| "Dossier introuvable dans l'analyse.".to_string())
}

// ---------- Quarantaine ----------

#[tauri::command]
fn quarantine_list(store: State<quarantine::Store>) -> quarantine::QuarantineView {
    store.view()
}

/// Mise en quarantaine de chemins quelconques (servira aux Caches, Doublons...).
#[tauri::command]
fn quarantine_paths(store: State<quarantine::Store>, paths: Vec<String>) -> Vec<quarantine::ItemResult> {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    store.add(&paths, &store.guard())
}

/// Mise en quarantaine depuis la page Espace disque : on reconstitue le chemin
/// à partir de l'analyse, puis on met l'arbre à jour sans tout réanalyser.
#[tauri::command]
fn quarantine_from_scan(
    scanner: State<Scanner>,
    store: State<quarantine::Store>,
    segments: Vec<String>,
    name: String,
) -> Result<u64, String> {
    let mut result = scanner.0.result.lock().map_err(|e| e.to_string())?;
    let result = result.as_mut().ok_or("Aucune analyse disponible.")?;

    let path = segments.iter().fold(result.root_path.clone(), |p, s| p.join(s)).join(&name);
    let outcome = store.add(&[path], &store.guard()).pop().ok_or("Aucun résultat")?;
    if !outcome.ok {
        return Err(outcome.error.unwrap_or_else(|| "Échec".into()));
    }
    disk_scan::remove_entry(&mut result.root, &segments, &name);
    result.summary.total_size = result.root.size;
    result.summary.file_count = result.root.file_count;
    Ok(outcome.size)
}

#[tauri::command]
fn quarantine_restore(scanner: State<Scanner>, store: State<quarantine::Store>, id: String) -> Result<(), String> {
    store.restore(&id)?;
    // L'élément restauré n'existe pas dans l'arbre en mémoire (on l'avait retiré).
    // Plutôt que de deviner où le réinsérer, on signale que l'analyse est à refaire.
    if let Ok(mut result) = scanner.0.result.lock() {
        if let Some(result) = result.as_mut() {
            result.summary.stale = true;
        }
    }
    Ok(())
}

/// Suppression définitive. Renvoie le nombre d'octets libérés.
#[tauri::command]
fn quarantine_delete(store: State<quarantine::Store>, ids: Vec<String>) -> Result<u64, String> {
    store.delete(&ids)
}

#[tauri::command]
fn quarantine_set_retention(store: State<quarantine::Store>, days: u32) -> Result<(), String> {
    store.set_retention(days)
}

// ---------- Caches ----------

/// Noms (en minuscules) des programmes en cours, pour signaler les caches
/// dont le programme est ouvert (ses fichiers seront verrouillés).
fn running_exes(monitor: &Monitor) -> Result<std::collections::HashSet<String>, String> {
    let mut sys = monitor.0.lock().map_err(|e| e.to_string())?;
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    Ok(sys.processes().values().map(|p| p.name().to_string_lossy().to_lowercase()).collect())
}

#[tauri::command]
async fn get_caches(app: AppHandle, monitor: State<'_, Monitor>) -> Result<Vec<caches::CacheInfo>, String> {
    let running = running_exes(&monitor)?;
    let own_dir = app.path().app_local_data_dir().ok();
    tauri::async_runtime::spawn_blocking(move || caches::scan(caches::all_targets(own_dir.as_deref()), &running))
        .await
        .map_err(|e| e.to_string())
}

/// On ne reçoit que des identifiants depuis l'interface, jamais des chemins :
/// les dossiers à vider viennent toujours de la liste définie côté Rust.
#[tauri::command]
async fn clean_caches(app: AppHandle, ids: Vec<String>) -> Result<Vec<caches::CleanResult>, String> {
    use rayon::prelude::*;
    let own_dir = app.path().app_local_data_dir().ok();
    tauri::async_runtime::spawn_blocking(move || {
        caches::all_targets(own_dir.as_deref())
            .par_iter()
            .filter(|t| ids.contains(&t.id))
            .map(caches::clean)
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

// ---------- Logiciels ----------

/// Dernière liste de logiciels, gardée pour mesurer les tailles et retrouver
/// les infos d'un logiciel après sa désinstallation (pour chercher ses restes).
#[derive(Default)]
struct AppsState(Mutex<Vec<apps::AppEntry>>);

#[tauri::command]
async fn get_installed_apps(monitor: State<'_, Monitor>, state: State<'_, AppsState>) -> Result<Vec<apps::AppEntry>, String> {
    // Chemins des programmes en cours, pour le badge « Ouvert ».
    let running: Vec<String> = {
        let mut sys = monitor.0.lock().map_err(|e| e.to_string())?;
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        sys.processes().values().filter_map(|p| p.exe()).map(|e| e.to_string_lossy().to_lowercase()).collect()
    };

    let list = tauri::async_runtime::spawn_blocking(move || {
        let mut list = apps::registry_apps();
        list.extend(apps::store_apps());
        apps::enrich(&mut list, &apps::user_assist(), &running);
        list.sort_by_key(|a| a.name.to_lowercase());
        list
    })
    .await
    .map_err(|e| e.to_string())?;

    *state.0.lock().map_err(|e| e.to_string())? = list.clone();
    Ok(list)
}

/// Mesure la taille réelle de chaque logiciel (plus lent : lancé après l'affichage de la liste).
#[tauri::command]
async fn get_app_sizes(state: State<'_, AppsState>) -> Result<HashMap<String, u64>, String> {
    use rayon::prelude::*;
    let list = state.0.lock().map_err(|e| e.to_string())?.clone();
    tauri::async_runtime::spawn_blocking(move || {
        list.par_iter()
            .filter(|a| !apps::is_shared_parent(a, &list))
            .filter_map(|a| apps::real_size(a).map(|s| (a.id.clone(), s)))
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn uninstall_app(id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || apps::uninstall(&id))
        .await
        .map_err(|e| e.to_string())?
}

/// Interrogé toutes les 2 s par l'interface pendant que l'assistant de
/// désinstallation est ouvert.
#[tauri::command]
async fn is_app_installed(id: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || apps::is_installed(&id))
        .await
        .map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LeftoverReport {
    still_installed: bool,
    leftovers: Vec<apps::Leftover>,
}

/// Après la désinstallation : le logiciel a-t-il bien disparu ? Si oui, que reste-t-il ?
#[tauri::command]
async fn find_app_leftovers(state: State<'_, AppsState>, id: String) -> Result<LeftoverReport, String> {
    let target = state
        .0
        .lock()
        .map_err(|e| e.to_string())?
        .iter()
        .find(|a| a.id == id)
        .cloned()
        .ok_or("Logiciel inconnu : actualise la liste.")?;

    tauri::async_runtime::spawn_blocking(move || {
        // Liste fraîche : ce qui est ENCORE installé maintenant.
        let mut current = apps::registry_apps();
        current.extend(apps::store_apps());
        if current.iter().any(|a| a.id == target.id) {
            return LeftoverReport { still_installed: true, leftovers: Vec::new() };
        }
        let other_names: Vec<String> = current.iter().map(|a| apps::name_core(&a.name)).collect();
        let query = apps::LeftoverQuery {
            name: &target.name,
            publisher: target.publisher.as_deref(),
            install_location: target.install_location.as_deref(),
        };
        LeftoverReport {
            still_installed: false,
            leftovers: apps::find_leftovers(&query, &apps::leftover_roots(), &other_names),
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Entrée fantôme : le logiciel est listé mais son désinstalleur a disparu.
/// On sauvegarde sa fiche (.reg, dans le dossier de données de l'app) puis on
/// la supprime. L'interface enchaîne ensuite sur la recherche des restes.
#[tauri::command]
async fn remove_broken_entry(app: AppHandle, id: String) -> Result<String, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("registry-backups");
    tauri::async_runtime::spawn_blocking(move || apps::remove_broken_entry(&id, &dir))
        .await
        .map_err(|e| e.to_string())?
}

/// Les restes passent par la quarantaine (récupérables 30 jours), avec des
/// garde-fous adaptés : un sous-dossier de Program Files est autorisé ici.
#[tauri::command]
fn quarantine_leftovers(store: State<quarantine::Store>, paths: Vec<String>) -> Vec<quarantine::ItemResult> {
    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    store.add(&paths, &store.leftovers_guard())
}

// ---------- Doublons ----------

#[derive(Default)]
struct DupState {
    running: Mutex<Option<Arc<duplicates::Progress>>>,
    report: Mutex<Option<duplicates::DupReport>>,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct DupProgress {
    phase: u8,
    files: u64,
    candidates: u64,
    bytes_to_hash: u64,
    bytes_hashed: u64,
}

#[tauri::command]
async fn start_duplicates(app: AppHandle, state: State<'_, DupState>, path: String) -> Result<duplicates::DupReport, String> {
    let root = PathBuf::from(&path);
    if !root.is_dir() {
        return Err(format!("Dossier introuvable : {path}"));
    }
    let progress = Arc::new(duplicates::Progress::default());
    {
        let mut running = state.running.lock().map_err(|e| e.to_string())?;
        if running.is_some() {
            return Err("Une recherche est déjà en cours.".into());
        }
        *running = Some(progress.clone());
    }

    let done = Arc::new(AtomicBool::new(false));
    {
        let (progress, done, app) = (progress.clone(), done.clone(), app.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                let _ = app.emit("dup-progress", DupProgress {
                    phase: progress.phase.load(Ordering::Relaxed),
                    files: progress.files.load(Ordering::Relaxed),
                    candidates: progress.candidates.load(Ordering::Relaxed),
                    bytes_to_hash: progress.bytes_to_hash.load(Ordering::Relaxed),
                    bytes_hashed: progress.bytes_hashed.load(Ordering::Relaxed),
                });
                std::thread::sleep(Duration::from_millis(200));
            }
        });
    }

    let started = Instant::now();
    let (r, p) = (root.clone(), progress.clone());
    let outcome = tauri::async_runtime::spawn_blocking(move || duplicates::find(&r, &p)).await;
    done.store(true, Ordering::Relaxed);
    if let Ok(mut running) = state.running.lock() {
        *running = None;
    }
    let groups = outcome.map_err(|e| e.to_string())?;

    let report = duplicates::DupReport {
        root: path,
        files_scanned: progress.files.load(Ordering::Relaxed),
        duration_ms: started.elapsed().as_millis() as u64,
        cancelled: progress.cancel.load(Ordering::Relaxed),
        errors: progress.errors.load(Ordering::Relaxed),
        groups,
    };
    *state.report.lock().map_err(|e| e.to_string())? = Some(report.clone());
    Ok(report)
}

#[tauri::command]
fn cancel_duplicates(state: State<DupState>) {
    if let Ok(running) = state.running.lock() {
        if let Some(p) = running.as_ref() {
            p.cancel.store(true, Ordering::Relaxed);
        }
    }
}

#[tauri::command]
fn get_last_duplicates(state: State<DupState>) -> Option<duplicates::DupReport> {
    state.report.lock().ok()?.clone()
}

#[derive(serde::Deserialize)]
struct DupRemoval {
    remove: String,
    keep: String,
}

/// Met en quarantaine les copies choisies. Pour chaque fichier retiré, on
/// reçoit aussi la copie GARDÉE, et Rust vérifie qu'elle existe toujours :
/// impossible de retirer la dernière copie d'un fichier, même en cas de bug
/// dans l'interface.
#[tauri::command]
fn quarantine_duplicates(
    store: State<quarantine::Store>,
    state: State<DupState>,
    items: Vec<DupRemoval>,
) -> Vec<quarantine::ItemResult> {
    let guard = store.guard();
    let mut results = Vec::new();
    for item in items {
        let (remove, keep) = (PathBuf::from(&item.remove), PathBuf::from(&item.keep));
        if let Err(e) = duplicates::safe_to_remove(&remove, &keep) {
            results.push(quarantine::ItemResult { path: item.remove, ok: false, error: Some(e), size: 0 });
            continue;
        }
        results.extend(store.add(&[remove], &guard));
    }

    // On retire de la liste en mémoire ce qui est parti, et les groupes devenus uniques.
    if let Ok(mut report) = state.report.lock() {
        if let Some(report) = report.as_mut() {
            for g in &mut report.groups {
                g.files.retain(|f| !results.iter().any(|r| r.ok && r.path == f.path));
            }
            report.groups.retain(|g| g.files.len() > 1);
        }
    }
    results
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // On charge la liste des CPU et la mémoire une première fois au démarrage,
    // pour que le premier calcul d'usage CPU ait une mesure de référence.
    let system = System::new_with_specifics(
        RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::everything())
            .with_memory(MemoryRefreshKind::everything()),
    )
    .expect("Impossible de lire les infos système");

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Monitor(Mutex::new(system)))
        .manage(Scanner::default())
        .manage(AppsState::default())
        .manage(DupState::default())
        .setup(|app| {
            // Dossier de données de l'app : %LOCALAPPDATA%\com.alex.optimiseur
            let base = app.path().app_local_data_dir()?;
            let store = quarantine::Store::new(base);
            // Au lancement, on supprime définitivement ce qui a dépassé la durée de conservation.
            if let Err(e) = store.purge_expired() {
                eprintln!("Purge de la quarantaine incomplète : {e}");
            }
            app.manage(store);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_system_overview,
            get_live_stats,
            get_battery_info,
            get_disk_health,
            get_processes,
            kill_processes,
            get_startup_items,
            set_startup_enabled,
            get_scan_roots,
            start_scan,
            cancel_scan,
            get_last_scan,
            get_folder,
            quarantine_list,
            quarantine_paths,
            quarantine_from_scan,
            quarantine_restore,
            quarantine_delete,
            quarantine_set_retention,
            get_caches,
            clean_caches,
            get_installed_apps,
            get_app_sizes,
            uninstall_app,
            is_app_installed,
            find_app_leftovers,
            remove_broken_entry,
            quarantine_leftovers,
            start_duplicates,
            cancel_duplicates,
            get_last_duplicates,
            quarantine_duplicates
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
