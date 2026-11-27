//! Quarantaine : la « corbeille » de l'Optimiseur.
//!
//! Principe : au lieu de supprimer, on DÉPLACE le fichier ou le dossier dans
//! un dossier tampon. Après X jours (30 par défaut), il est supprimé pour de
//! bon. D'ici là, on peut le restaurer à son emplacement d'origine.
//!
//! Pourquoi c'est instantané même pour 50 Go : sur un même disque, déplacer
//! ne copie aucune donnée. Windows modifie seulement l'entrée « ce fichier
//! se trouve dans tel dossier » de son index (comme changer l'étiquette d'un
//! carton sans le déplacer). C'est pour ça que la quarantaine est toujours
//! sur le MÊME disque que le fichier.
//!
//! Conséquence à bien comprendre : tant qu'un fichier est en quarantaine,
//! il occupe toujours de la place. L'espace n'est libéré qu'à la suppression
//! définitive.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const DAY_SECS: u64 = 86_400;

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub original_path: String,
    pub stored_path: String,
    pub size: u64,
    pub is_dir: bool,
    pub quarantined_at: u64, // secondes depuis 1970
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Index {
    retention_days: u32,
    entries: Vec<Entry>,
}

impl Default for Index {
    fn default() -> Self {
        Index { retention_days: 30, entries: Vec::new() }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryView {
    #[serde(flatten)]
    pub entry: Entry,
    pub days_left: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarantineView {
    pub retention_days: u32,
    pub total_size: u64,
    pub entries: Vec<EntryView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemResult {
    pub path: String,
    pub ok: bool,
    pub error: Option<String>,
    pub size: u64,
}

// ---------- Garde-fous ----------

/// Chemins interdits. Deux niveaux :
/// - `trees` : interdit ET tout ce qu'il contient (Windows, Program Files...).
///   Un logiciel se désinstalle, il ne se supprime pas à la main.
/// - `exact` : le dossier lui-même est interdit, mais son contenu est permis.
///   Ex. on peut mettre en quarantaine un fichier de Téléchargements, mais
///   pas le dossier Téléchargements lui-même (Windows en a besoin).
/// Et dans les deux cas, on refuse un dossier qui CONTIENT un chemin interdit
/// (mettre `C:\Users` en quarantaine emporterait tout ton profil).
pub struct Guard {
    pub trees: Vec<PathBuf>,
    pub exact: Vec<PathBuf>,
}

/// Forme comparable d'un chemin : minuscules, séparateurs unifiés, sans
/// barre finale. Windows ne distingue pas majuscules et minuscules.
fn norm(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/").to_lowercase();
    s.trim_end_matches('/').to_string()
}

/// `inner` est-il `outer` ou à l'intérieur ? On teste « outer/ » et pas juste
/// « outer », sinon `C:/Program Files Perso` serait vu comme dans `C:/Program Files`.
fn is_within(inner: &str, outer: &str) -> bool {
    inner == outer || inner.starts_with(&format!("{outer}/"))
}

const SYSTEM_NAMES: &[&str] = &[
    "pagefile.sys",
    "hiberfil.sys",
    "swapfile.sys",
    "$recycle.bin",
    "system volume information",
];

impl Guard {
    pub fn from_env(quarantine_dirs: Vec<PathBuf>) -> Guard {
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let mut trees: Vec<PathBuf> = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
            .iter()
            .filter_map(|k| var(k))
            .collect();
        trees.extend(quarantine_dirs);

        let mut exact: Vec<PathBuf> = ["ProgramData", "APPDATA", "LOCALAPPDATA", "USERPROFILE"]
            .iter()
            .filter_map(|k| var(k))
            .collect();
        if let Some(home) = var("USERPROFILE") {
            for sub in ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music", "AppData", "OneDrive"] {
                exact.push(home.join(sub));
            }
        }
        Guard { trees, exact }
    }

    /// Variante pour les restes d'un logiciel désinstallé : un dossier vide
    /// abandonné dans Program Files peut partir (mais pas Program Files
    /// lui-même, ni « Common Files », partagé entre plusieurs logiciels).
    pub fn for_leftovers(quarantine_dirs: Vec<PathBuf>) -> Guard {
        let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let mut guard = Guard::from_env(quarantine_dirs);
        let program_dirs: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
            .iter()
            .filter_map(|k| var(k))
            .collect();
        guard.trees.retain(|t| !program_dirs.contains(t));
        for dir in program_dirs {
            guard.trees.push(dir.join("Common Files"));
            guard.exact.push(dir);
        }
        guard
    }

    pub fn check(&self, path: &Path) -> Result<(), String> {
        let p = norm(path);

        if path.parent().is_none() || p.ends_with(':') {
            return Err("Impossible de mettre un lecteur entier en quarantaine.".into());
        }
        let name = p.rsplit('/').next().unwrap_or_default();
        if SYSTEM_NAMES.contains(&name) {
            return Err(format!("{name} est géré par Windows."));
        }
        for t in &self.trees {
            let t = norm(t);
            if is_within(&p, &t) {
                return Err("Emplacement système protégé (Windows ou Program Files). Pour un logiciel, passe par la désinstallation.".into());
            }
            if is_within(&t, &p) {
                return Err("Ce dossier contient un emplacement système protégé.".into());
            }
        }
        for e in &self.exact {
            let e = norm(e);
            if p == e {
                return Err("Ce dossier est utilisé par Windows : tu peux vider son contenu, pas le déplacer.".into());
            }
            if is_within(&e, &p) {
                return Err("Ce dossier contient un dossier important de Windows.".into());
            }
        }
        Ok(())
    }
}

// ---------- Outils fichiers ----------

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn new_id() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{nanos:x}{:04x}", COUNTER.fetch_add(1, Ordering::Relaxed) & 0xffff)
}

/// Taille totale d'un fichier ou d'un dossier (sans suivre les liens).
fn size_of(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    fs::read_dir(path)
        .map(|rd| rd.flatten().map(|e| size_of(&e.path())).sum())
        .unwrap_or(0)
}

/// Supprime pour de bon, y compris les fichiers en lecture seule
/// (Windows refuse de les effacer tant que l'attribut est là).
pub fn force_remove(path: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        for entry in fs::read_dir(path)?.flatten() {
            force_remove(&entry.path())?;
        }
        fs::remove_dir(path)
    } else {
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
        fs::remove_file(path)
    }
}

fn friendly(err: std::io::Error) -> String {
    // 32 = ERROR_SHARING_VIOLATION, 5 = ERROR_ACCESS_DENIED (codes Windows)
    match err.raw_os_error() {
        Some(32) => "Fichier ouvert dans un programme : ferme-le puis réessaie.".into(),
        Some(5) => "Accès refusé : droits administrateur nécessaires, ou fichier en cours d'utilisation.".into(),
        Some(17) => "Le fichier est sur un autre disque que la quarantaine.".into(), // ERROR_NOT_SAME_DEVICE
        _ => err.to_string(),
    }
}

/// Lettre de lecteur d'un chemin (« c: »), ou None hors Windows.
fn volume_of(path: &Path) -> Option<String> {
    match path.components().next() {
        Some(Component::Prefix(p)) => Some(p.as_os_str().to_string_lossy().to_lowercase()),
        _ => None,
    }
}

// ---------- La quarantaine ----------

pub struct Store {
    /// Dossier de l'app (%LOCALAPPDATA%\com.alex.optimiseur) : index + quarantaine du disque système.
    base: PathBuf,
    /// Un seul accès à l'index à la fois, pour ne jamais écrire deux versions en même temps.
    lock: Mutex<()>,
}

impl Store {
    pub fn new(base: PathBuf) -> Store {
        Store { base, lock: Mutex::new(()) }
    }

    fn index_path(&self) -> PathBuf {
        self.base.join("quarantine.json")
    }

    /// Le dossier de quarantaine à utiliser pour un fichier donné : toujours
    /// sur le même disque que lui, pour que le déplacement soit instantané.
    fn dir_for(&self, path: &Path) -> PathBuf {
        let main = self.base.join("Quarantaine");
        match (volume_of(path), volume_of(&self.base)) {
            (Some(v), Some(base_v)) if v != base_v => PathBuf::from(format!("{v}\\")).join(".optimiseur-quarantaine"),
            _ => main,
        }
    }

    pub fn guard(&self) -> Guard {
        Guard::from_env(vec![self.base.join("Quarantaine")])
    }

    pub fn leftovers_guard(&self) -> Guard {
        Guard::for_leftovers(vec![self.base.join("Quarantaine")])
    }

    fn load(&self) -> Index {
        fs::read_to_string(self.index_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Écriture « atomique » : on écrit un fichier temporaire puis on le
    /// renomme. Si l'app plante au milieu, l'ancien index reste intact au
    /// lieu d'un fichier à moitié écrit.
    fn save(&self, index: &Index) -> Result<(), String> {
        fs::create_dir_all(&self.base).map_err(friendly)?;
        let tmp = self.base.join("quarantine.json.tmp");
        let json = serde_json::to_string_pretty(index).map_err(|e| e.to_string())?;
        fs::write(&tmp, json).map_err(friendly)?;
        fs::rename(&tmp, self.index_path()).map_err(friendly)
    }

    pub fn add(&self, paths: &[PathBuf], guard: &Guard) -> Vec<ItemResult> {
        let _lock = self.lock.lock();
        let mut index = self.load();
        let mut results = Vec::new();

        for path in paths {
            let mut result = ItemResult { path: path.to_string_lossy().into_owned(), ok: false, error: None, size: 0 };
            match self.add_one(path, guard) {
                Ok(entry) => {
                    result.ok = true;
                    result.size = entry.size;
                    index.entries.push(entry);
                }
                Err(e) => result.error = Some(e),
            }
            results.push(result);
        }
        if let Err(e) = self.save(&index) {
            // Cas très improbable, mais on ne le cache pas : les fichiers sont
            // déplacés mais l'index n'a pas pu être écrit.
            for r in results.iter_mut().filter(|r| r.ok) {
                r.error = Some(format!("Déplacé, mais index non enregistré : {e}"));
            }
        }
        results
    }

    fn add_one(&self, path: &Path, guard: &Guard) -> Result<Entry, String> {
        guard.check(path)?;
        let meta = fs::symlink_metadata(path).map_err(|_| "Introuvable (déjà supprimé ?)".to_string())?;
        let name = path.file_name().ok_or("Chemin invalide")?.to_string_lossy().into_owned();
        let size = size_of(path);

        // Chaque élément a son propre sous-dossier : deux fichiers « photo.jpg »
        // venant de dossiers différents ne se marchent pas dessus.
        let id = new_id();
        let slot = self.dir_for(path).join(&id);
        fs::create_dir_all(&slot).map_err(friendly)?;
        let stored = slot.join(&name);

        if let Err(e) = fs::rename(path, &stored) {
            let _ = fs::remove_dir(&slot); // on ne laisse pas de dossier vide derrière
            return Err(friendly(e));
        }

        Ok(Entry {
            id,
            name,
            original_path: path.to_string_lossy().into_owned(),
            stored_path: stored.to_string_lossy().into_owned(),
            size,
            is_dir: meta.is_dir(),
            quarantined_at: now(),
        })
    }

    pub fn view(&self) -> QuarantineView {
        let _lock = self.lock.lock();
        let index = self.load();
        let now = now();
        let retention = u64::from(index.retention_days) * DAY_SECS;
        let mut entries: Vec<EntryView> = index
            .entries
            .into_iter()
            .map(|entry| {
                let expires = entry.quarantined_at + retention;
                let days_left = expires.saturating_sub(now).div_ceil(DAY_SECS) as u32;
                EntryView { entry, days_left }
            })
            .collect();
        entries.sort_by(|a, b| b.entry.quarantined_at.cmp(&a.entry.quarantined_at));
        QuarantineView {
            retention_days: index.retention_days,
            total_size: entries.iter().map(|e| e.entry.size).sum(),
            entries,
        }
    }

    pub fn restore(&self, id: &str) -> Result<(), String> {
        let _lock = self.lock.lock();
        let mut index = self.load();
        let pos = index.entries.iter().position(|e| e.id == id).ok_or("Élément introuvable dans la quarantaine.")?;
        let entry = &index.entries[pos];
        let original = PathBuf::from(&entry.original_path);
        let stored = PathBuf::from(&entry.stored_path);

        if original.exists() {
            return Err("Un fichier du même nom existe déjà à l'emplacement d'origine. Renomme-le d'abord.".into());
        }
        if let Some(parent) = original.parent() {
            fs::create_dir_all(parent).map_err(friendly)?; // le dossier d'origine a pu être supprimé depuis
        }
        fs::rename(&stored, &original).map_err(friendly)?;
        if let Some(slot) = stored.parent() {
            let _ = fs::remove_dir(slot);
        }
        index.entries.remove(pos);
        self.save(&index)
    }

    pub fn delete(&self, ids: &[String]) -> Result<u64, String> {
        let _lock = self.lock.lock();
        let mut index = self.load();
        let mut freed = 0;
        let mut errors = Vec::new();

        index.entries.retain(|e| {
            if !ids.contains(&e.id) {
                return true; // on garde
            }
            let stored = PathBuf::from(&e.stored_path);
            let slot = stored.parent().map(Path::to_path_buf).unwrap_or(stored.clone());
            match force_remove(&slot) {
                Ok(()) => {
                    freed += e.size;
                    false
                }
                // Déjà disparu (supprimé à la main) : on nettoie juste l'index.
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
                Err(err) => {
                    errors.push(format!("{} : {}", e.name, friendly(err)));
                    true
                }
            }
        });
        self.save(&index)?;
        if errors.is_empty() { Ok(freed) } else { Err(errors.join("\n")) }
    }

    /// Supprime ce qui a dépassé la durée de conservation. Appelé au démarrage de l'app.
    pub fn purge_expired(&self) -> Result<u64, String> {
        let expired: Vec<String> = {
            let index = self.load();
            let limit = u64::from(index.retention_days) * DAY_SECS;
            let now = now();
            index.entries.iter().filter(|e| e.quarantined_at + limit <= now).map(|e| e.id.clone()).collect()
        };
        if expired.is_empty() { Ok(0) } else { self.delete(&expired) }
    }

    pub fn set_retention(&self, days: u32) -> Result<(), String> {
        if !(1..=365).contains(&days) {
            return Err("Durée invalide (1 à 365 jours).".into());
        }
        let _lock = self.lock.lock();
        let mut index = self.load();
        index.retention_days = days;
        self.save(&index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("optimiseur_q_{name}"));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn guard_rules() {
        let g = Guard {
            trees: vec![PathBuf::from("C:\\Windows"), PathBuf::from("C:\\Program Files")],
            exact: vec![PathBuf::from("C:\\Users\\Alex"), PathBuf::from("C:\\Users\\Alex\\Downloads")],
        };
        assert!(g.check(Path::new("C:\\Windows\\System32\\x.dll")).is_err());
        assert!(g.check(Path::new("c:\\program files\\App")).is_err()); // casse ignorée
        assert!(g.check(Path::new("C:\\Program Files Perso\\a.txt")).is_ok()); // pas un faux positif
        assert!(g.check(Path::new("C:\\Users\\Alex\\Downloads")).is_err()); // le dossier lui-même
        assert!(g.check(Path::new("C:\\Users\\Alex\\Downloads\\film.mkv")).is_ok()); // son contenu
        assert!(g.check(Path::new("C:\\Users")).is_err()); // contient le profil
        assert!(g.check(Path::new("C:\\Users\\Alex\\x\\pagefile.sys")).is_err());
    }

    #[test]
    fn add_restore_delete_cycle() {
        let base = temp("base");
        let work = temp("work");
        fs::create_dir_all(work.join("dossier/sous")).unwrap();
        fs::write(work.join("dossier/sous/a.bin"), vec![1u8; 1000]).unwrap();
        fs::write(work.join("b.txt"), b"hello").unwrap();

        let store = Store::new(base.clone());
        let guard = Guard { trees: vec![], exact: vec![] };

        let res = store.add(&[work.join("dossier"), work.join("b.txt"), work.join("absent")], &guard);
        assert!(res[0].ok && res[1].ok && !res[2].ok);
        assert_eq!(res[0].size, 1000);
        assert!(!work.join("dossier").exists());

        let view = store.view();
        assert_eq!(view.entries.len(), 2);
        assert_eq!(view.total_size, 1005);
        assert_eq!(view.entries[0].days_left, 30);

        // Restauration du dossier
        let id = view.entries.iter().find(|e| e.entry.name == "dossier").unwrap().entry.id.clone();
        store.restore(&id).unwrap();
        assert!(work.join("dossier/sous/a.bin").exists());

        // Suppression définitive du fichier, même en lecture seule
        let id = store.view().entries[0].entry.id.clone();
        let stored = PathBuf::from(&store.view().entries[0].entry.stored_path);
        let mut perms = fs::metadata(&stored).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&stored, perms).unwrap();
        assert_eq!(store.delete(&[id]).unwrap(), 5);
        assert!(store.view().entries.is_empty());

        // Expiration
        store.add(&[work.join("dossier")], &guard);
        store.set_retention(1).unwrap();
        let mut idx = store.load();
        idx.entries[0].quarantined_at -= 2 * DAY_SECS;
        store.save(&idx).unwrap();
        assert_eq!(store.purge_expired().unwrap(), 1000);
        assert!(store.view().entries.is_empty());

        fs::remove_dir_all(&base).unwrap();
        fs::remove_dir_all(&work).unwrap();
    }
}
