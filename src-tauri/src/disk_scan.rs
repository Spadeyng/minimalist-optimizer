//! Analyse de l'espace disque : parcourt un dossier (ou un lecteur entier),
//! calcule la taille de chaque dossier, puis sert les résultats niveau par
//! niveau à l'interface (la treemap affiche un dossier à la fois).
//!
//! Trois choix importants :
//!
//! 1. Parcours en parallèle (rayon) : chaque sous-dossier est traité par le
//!    premier cœur CPU libre. Sur un SSD, lire le disque n'est pas le goulot,
//!    c'est le nombre d'appels système : les répartir sur plusieurs cœurs va
//!    nettement plus vite.
//!
//! 2. On ne garde pas chaque fichier en mémoire. Un disque système compte
//!    souvent plus d'un million de fichiers. On garde seulement les fichiers
//!    d'au moins 1 Mo ; les plus petits sont additionnés par dossier dans
//!    une case « petits fichiers ». La place disque est presque toujours
//!    dans les gros fichiers, et l'app reste légère.
//!
//! 3. On ne suit pas les raccourcis de dossiers (liens symboliques et
//!    « jonctions » Windows, comme `C:\Users\Alex\Application Data`).
//!    Sinon un même dossier serait compté deux fois, voire en boucle.

use rayon::prelude::*;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// En dessous de cette taille, un fichier est rangé dans « petits fichiers ».
const BIG_FILE_THRESHOLD: u64 = 1024 * 1024;
/// Nombre max de cases renvoyées pour un dossier ; le reste est regroupé.
const MAX_ENTRIES: usize = 60;

pub struct DirNode {
    pub name: String,
    pub size: u64,
    pub file_count: u64,
    pub dirs: Vec<DirNode>,
    pub big_files: Vec<(String, u64)>,
    pub small_size: u64,
    pub small_count: u64,
}

/// Compteurs partagés entre tous les fils de calcul, lus par le fil qui
/// envoie la progression à l'interface. « Atomic » = modifiables par
/// plusieurs fils en même temps sans verrou ni valeur corrompue.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub dirs: AtomicU64,
    pub bytes: AtomicU64,
    pub errors: AtomicU64,
    pub cancel: AtomicBool,
}

/// Taille réellement occupée sur le disque.
/// Cas piège : les fichiers OneDrive « disponibles en ligne uniquement »
/// annoncent leur taille complète, mais n'occupent rien en local. On les
/// repère grâce à leurs attributs et on les compte à 0.
#[cfg(windows)]
fn disk_size(meta: &fs::Metadata) -> u64 {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x4_0000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    let cloud = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    if meta.file_attributes() & cloud != 0 {
        0
    } else {
        meta.len()
    }
}

#[cfg(not(windows))]
fn disk_size(meta: &fs::Metadata) -> u64 {
    meta.len()
}

pub fn scan(path: &Path, progress: &Progress) -> DirNode {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned()); // "C:\" n'a pas de file_name

    let mut node = DirNode {
        name,
        size: 0,
        file_count: 0,
        dirs: Vec::new(),
        big_files: Vec::new(),
        small_size: 0,
        small_count: 0,
    };

    if progress.cancel.load(Ordering::Relaxed) {
        return node;
    }
    progress.dirs.fetch_add(1, Ordering::Relaxed);

    let entries = match fs::read_dir(path) {
        Ok(e) => e,
        Err(_) => {
            // Souvent : dossier système réservé à l'admin ou à Windows lui-même.
            progress.errors.fetch_add(1, Ordering::Relaxed);
            return node;
        }
    };

    let mut subdirs: Vec<PathBuf> = Vec::new();

    for entry in entries.flatten() {
        // Sous Windows, file_type() et metadata() d'une entrée de dossier sont
        // déjà fournis par l'énumération : aucun appel disque supplémentaire.
        let Ok(file_type) = entry.file_type() else { continue };

        if file_type.is_symlink() {
            continue; // lien ou jonction : on ne suit pas (voir l'en-tête)
        }
        if file_type.is_dir() {
            subdirs.push(entry.path());
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            progress.errors.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        let size = disk_size(&meta);
        node.size += size;
        node.file_count += 1;
        progress.files.fetch_add(1, Ordering::Relaxed);
        progress.bytes.fetch_add(size, Ordering::Relaxed);

        if size >= BIG_FILE_THRESHOLD {
            node.big_files.push((entry.file_name().to_string_lossy().into_owned(), size));
        } else {
            node.small_size += size;
            node.small_count += 1;
        }
    }

    // Le parallélisme est ici : chaque sous-dossier devient une tâche que
    // rayon distribue aux cœurs disponibles, récursivement.
    node.dirs = subdirs.par_iter().map(|p| scan(p, progress)).collect();

    for d in &node.dirs {
        node.size += d.size;
        node.file_count += d.file_count;
    }
    node
}

// ---------- Ce qu'on renvoie à l'interface ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub kind: &'static str, // "dir" | "file" | "small" | "other"
    pub file_count: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    pub segments: Vec<String>, // chemin depuis la racine analysée (fil d'Ariane)
    pub full_path: String,
    pub size: u64,
    pub file_count: u64,
    pub entries: Vec<Entry>,
}

/// Descend dans l'arbre en suivant les noms de dossiers `segments`.
pub fn find<'a>(root: &'a DirNode, segments: &[String]) -> Option<&'a DirNode> {
    let mut node = root;
    for seg in segments {
        node = node.dirs.iter().find(|d| &d.name == seg)?;
    }
    Some(node)
}

pub fn folder_view(root: &DirNode, root_path: &Path, segments: Vec<String>) -> Option<FolderView> {
    let node = find(root, &segments)?;

    let mut entries: Vec<Entry> = node
        .dirs
        .iter()
        .map(|d| Entry { name: d.name.clone(), size: d.size, kind: "dir", file_count: d.file_count })
        .chain(
            node.big_files
                .iter()
                .map(|(n, s)| Entry { name: n.clone(), size: *s, kind: "file", file_count: 1 }),
        )
        .collect();

    if node.small_count > 0 {
        entries.push(Entry {
            name: format!("{} petits fichiers", node.small_count),
            size: node.small_size,
            kind: "small",
            file_count: node.small_count,
        });
    }

    entries.retain(|e| e.size > 0);
    entries.sort_by(|a, b| b.size.cmp(&a.size));

    // Au-delà de MAX_ENTRIES, les cases deviendraient trop petites pour être
    // lisibles : on regroupe le reste dans une seule case « autres ».
    if entries.len() > MAX_ENTRIES {
        let rest = entries.split_off(MAX_ENTRIES - 1);
        entries.push(Entry {
            name: format!("{} autres éléments", rest.len()),
            size: rest.iter().map(|e| e.size).sum(),
            kind: "other",
            file_count: rest.iter().map(|e| e.file_count).sum(),
        });
    }

    let full_path = segments.iter().fold(root_path.to_path_buf(), |p, s| p.join(s));

    Some(FolderView {
        full_path: full_path.to_string_lossy().into_owned(),
        segments,
        size: node.size,
        file_count: node.file_count,
        entries,
    })
}

/// Retire un élément de l'arbre déjà analysé (après une mise en quarantaine),
/// et soustrait sa taille de tous les dossiers parents. Ça évite de relancer
/// une analyse complète pour voir le résultat.
pub fn remove_entry(node: &mut DirNode, segments: &[String], name: &str) -> Option<u64> {
    let (size, files) = if let Some((first, rest)) = segments.split_first() {
        let child = node.dirs.iter_mut().find(|d| &d.name == first)?;
        let before = (child.size, child.file_count);
        remove_entry(child, rest, name)?;
        (before.0 - child.size, before.1 - child.file_count)
    } else if let Some(i) = node.dirs.iter().position(|d| d.name == name) {
        let d = node.dirs.remove(i);
        (d.size, d.file_count)
    } else if let Some(i) = node.big_files.iter().position(|(n, _)| n == name) {
        let (_, s) = node.big_files.remove(i);
        (s, 1)
    } else {
        return None;
    };
    node.size -= size;
    node.file_count -= files;
    Some(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_and_views_a_temp_tree() {
        let base = std::env::temp_dir().join("optimiseur_scan_test");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("videos/vacances")).unwrap();
        fs::write(base.join("videos/vacances/film.mp4"), vec![0u8; 3 * 1024 * 1024]).unwrap();
        fs::write(base.join("notes.txt"), b"hello").unwrap();
        fs::write(base.join("gros.iso"), vec![0u8; 2 * 1024 * 1024]).unwrap();

        let progress = Progress::default();
        let root = scan(&base, &progress);
        assert_eq!(root.file_count, 3);
        assert_eq!(root.size, 5 * 1024 * 1024 + 5);

        let view = folder_view(&root, &base, vec![]).unwrap();
        assert_eq!(view.entries[0].name, "videos"); // le plus gros en premier
        assert_eq!(view.entries[1].name, "gros.iso");
        assert_eq!(view.entries[2].kind, "small");

        let deep = folder_view(&root, &base, vec!["videos".into(), "vacances".into()]).unwrap();
        assert_eq!(deep.entries[0].name, "film.mp4");
        assert!(folder_view(&root, &base, vec!["inexistant".into()]).is_none());

        let mut root = root;
        assert_eq!(remove_entry(&mut root, &["videos".into()], "vacances"), Some(3 * 1024 * 1024));
        assert_eq!(root.size, 2 * 1024 * 1024 + 5);
        assert_eq!(root.file_count, 2);
        fs::remove_dir_all(&base).unwrap();
    }
}
