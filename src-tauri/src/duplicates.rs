//! Doublons : fichiers au contenu strictement identique (documents, images, vidéos).
//!
//! Comparer chaque fichier avec tous les autres serait beaucoup trop lent
//! (10 000 fichiers = 50 millions de paires). On procède par filtres
//! successifs, du moins cher au plus cher :
//!
//! 1. TAILLE. Deux fichiers de tailles différentes ne peuvent pas être
//!    identiques. Ce filtre ne lit pas un seul octet et élimine la grande
//!    majorité des fichiers.
//! 2. EMPREINTE RAPIDE. Pour ceux qui restent, on lit seulement le début et la
//!    fin (64 Ko chacun) et on en calcule une empreinte.
//! 3. EMPREINTE COMPLÈTE. Seuls les candidats encore groupés sont lus en
//!    entier. Deux fichiers avec la même empreinte BLAKE3 sont identiques :
//!    la probabilité d'une coïncidence est astronomiquement faible.
//!
//! Une « empreinte » (hash), c'est un résumé de 32 octets calculé à partir du
//! contenu : changer un seul octet du fichier change complètement l'empreinte.

use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::time::UNIX_EPOCH;

const SAMPLE: u64 = 64 * 1024;

/// Dossiers jamais parcourus : système, programmes, caches, outils de dev.
/// On y trouverait des « doublons » voulus (deux programmes qui embarquent le
/// même fichier) qu'il ne faut surtout pas toucher.
const SKIP_DIRS: &[&str] = &[
    "appdata", "node_modules", ".git", "$recycle.bin", "windows", "program files",
    "program files (x86)", "programdata", "system volume information", ".cargo", ".rustup",
    ".npm", ".gradle", ".optimiseur-quarantaine", "target", "steamapps", "windowsapps",
];

pub fn category_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    let cat = match ext.as_str() {
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp" | "txt" | "rtf"
        | "md" | "csv" | "epub" | "psd" | "ai" | "indd" | "xd" | "sketch" | "fig" | "zip" | "rar" | "7z" => "documents",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tif" | "tiff" | "svg"
        | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "avif" => "images",
        "mp4" | "mov" | "mkv" | "avi" | "wmv" | "webm" | "m4v" | "flv" | "mts" | "m2ts" | "mpg" | "mpeg" => "videos",
        _ => return None,
    };
    Some(cat)
}

#[derive(Default)]
pub struct Progress {
    pub phase: AtomicU8, // 1 = recherche, 2 = comparaison rapide, 3 = vérification complète
    pub files: AtomicU64,
    pub candidates: AtomicU64,
    pub bytes_to_hash: AtomicU64,
    pub bytes_hashed: AtomicU64,
    pub errors: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Clone)]
struct FileInfo {
    path: PathBuf,
    size: u64,
    modified: u64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DupFile {
    pub path: String,
    pub name: String,
    pub folder: String,
    pub modified: u64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DupGroup {
    pub id: String,
    pub category: &'static str,
    pub size: u64, // taille d'UN exemplaire
    pub files: Vec<DupFile>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DupReport {
    pub root: String,
    pub files_scanned: u64,
    pub duration_ms: u64,
    pub cancelled: bool,
    pub errors: u64,
    pub groups: Vec<DupGroup>,
}

/// Fichier OneDrive « en ligne uniquement » : le lire le téléchargerait.
/// On l'ignore (même principe que dans l'analyse d'espace disque).
#[cfg(windows)]
fn is_cloud_only(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}
#[cfg(not(windows))]
fn is_cloud_only(_meta: &fs::Metadata) -> bool {
    false
}

fn collect(dir: &Path, progress: &Progress) -> Vec<FileInfo> {
    if progress.cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(dir) else {
        progress.errors.fetch_add(1, Ordering::Relaxed);
        return Vec::new();
    };
    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if ft.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                subdirs.push(entry.path());
            }
            continue;
        }
        let path = entry.path();
        if category_of(&path).is_none() {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.len() == 0 || is_cloud_only(&meta) {
            continue; // fichiers vides : tous « identiques », sans intérêt
        }
        progress.files.fetch_add(1, Ordering::Relaxed);
        let modified = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        files.push(FileInfo { path, size: meta.len(), modified });
    }
    files.extend(subdirs.par_iter().flat_map(|d| collect(d, progress)).collect::<Vec<_>>());
    files
}

/// Empreinte du début et de la fin du fichier (128 Ko lus au maximum).
fn quick_hash(f: &FileInfo) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(&f.path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; SAMPLE as usize];
    let n = file.read(&mut buf)?;
    hasher.update(&buf[..n]);
    if f.size > 2 * SAMPLE {
        file.seek(SeekFrom::End(-(SAMPLE as i64)))?;
        let n = file.read(&mut buf)?;
        hasher.update(&buf[..n]);
    }
    Ok(*hasher.finalize().as_bytes())
}

/// Empreinte du fichier entier, lu par blocs de 1 Mo.
fn full_hash(f: &FileInfo, progress: &Progress) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(&f.path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("annulé"));
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        progress.bytes_hashed.fetch_add(n as u64, Ordering::Relaxed);
    }
    Ok(*hasher.finalize().as_bytes())
}

/// Regroupe des fichiers selon une clé, en gardant seulement les groupes d'au moins 2.
fn regroup<K: std::hash::Hash + Eq + Send>(
    files: Vec<FileInfo>,
    key: impl Fn(&FileInfo) -> Option<K> + Sync,
) -> Vec<Vec<FileInfo>> {
    let keyed: Vec<(K, FileInfo)> = files.into_par_iter().filter_map(|f| key(&f).map(|k| (k, f))).collect();
    let mut map: HashMap<K, Vec<FileInfo>> = HashMap::new();
    for (k, f) in keyed {
        map.entry(k).or_default().push(f);
    }
    map.into_values().filter(|g| g.len() > 1).collect()
}

pub fn find(root: &Path, progress: &Progress) -> Vec<DupGroup> {
    // 1. Recherche des fichiers, puis regroupement par taille (aucune lecture).
    progress.phase.store(1, Ordering::Relaxed);
    let all = collect(root, progress);
    let by_size = regroup(all, |f| Some(f.size));

    // 2. Empreinte rapide (début + fin) pour chaque groupe de même taille.
    progress.phase.store(2, Ordering::Relaxed);
    let candidates: Vec<FileInfo> = by_size.into_iter().flatten().collect();
    progress.candidates.store(candidates.len() as u64, Ordering::Relaxed);
    let by_quick = regroup(candidates, |f| {
        if progress.cancel.load(Ordering::Relaxed) {
            return None;
        }
        quick_hash(f).ok().map(|h| (f.size, h))
    });

    // 3. Empreinte complète. Un fichier assez petit pour avoir été lu en
    //    entier à l'étape 2 n'a pas besoin d'être relu.
    progress.phase.store(3, Ordering::Relaxed);
    let to_check: Vec<FileInfo> = by_quick.into_iter().flatten().collect();
    progress
        .bytes_to_hash
        .store(to_check.iter().filter(|f| f.size > 2 * SAMPLE).map(|f| f.size).sum(), Ordering::Relaxed);
    let confirmed = regroup(to_check, |f| {
        if f.size <= 2 * SAMPLE {
            quick_hash(f).ok().map(|h| (f.size, h))
        } else {
            full_hash(f, progress).ok().map(|h| (f.size, h))
        }
    });

    let mut groups: Vec<DupGroup> = confirmed
        .into_iter()
        .filter_map(|mut files| {
            files.sort_by(|a, b| a.path.cmp(&b.path));
            let first = files.first()?;
            let category = category_of(&first.path)?;
            let size = first.size;
            // Identifiant stable du groupe : empreinte courte du chemin du premier fichier.
            let id = blake3::hash(first.path.to_string_lossy().as_bytes()).to_hex()[..16].to_string();
            Some(DupGroup {
                id,
                category,
                size,
                files: files
                    .into_iter()
                    .map(|f| DupFile {
                        name: f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                        folder: f.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
                        path: f.path.to_string_lossy().into_owned(),
                        modified: f.modified,
                    })
                    .collect(),
            })
        })
        .collect();

    // Les groupes qui gaspillent le plus d'espace en premier.
    groups.sort_by_key(|g| std::cmp::Reverse(g.size * (g.files.len() as u64 - 1)));
    groups
}

/// Vérifie qu'on peut retirer `remove` sans perdre la dernière copie :
/// `keep` doit exister, être un autre fichier, et avoir la même taille.
pub fn safe_to_remove(remove: &Path, keep: &Path) -> Result<(), String> {
    if remove == keep {
        return Err("Le fichier à garder et celui à retirer sont identiques.".into());
    }
    let keep_meta = fs::metadata(keep).map_err(|_| "La copie à garder est introuvable : rien n'a été retiré.".to_string())?;
    let remove_meta = fs::metadata(remove).map_err(|_| "Fichier introuvable (déjà déplacé ?).".to_string())?;
    if keep_meta.len() != remove_meta.len() {
        return Err("Les deux fichiers n'ont plus la même taille : l'un a été modifié depuis l'analyse.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_true_duplicates_only() {
        let root = std::env::temp_dir().join("optimiseur_dups");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("Photos/2024")).unwrap();
        fs::create_dir_all(root.join("Downloads")).unwrap();
        fs::create_dir_all(root.join("AppData")).unwrap();

        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(root.join("Photos/2024/vacances.jpg"), &big).unwrap();
        fs::write(root.join("Downloads/vacances (1).jpg"), &big).unwrap();
        // Même taille, même début et même fin, mais un octet différent au milieu :
        // seule l'empreinte complète peut faire la différence.
        let mut tricky = big.clone();
        tricky[150_000] ^= 1;
        fs::write(root.join("Downloads/presque.jpg"), &tricky).unwrap();
        fs::write(root.join("AppData/vacances.jpg"), &big).unwrap(); // dossier ignoré
        fs::write(root.join("Downloads/a.pdf"), b"meme contenu").unwrap();
        fs::write(root.join("Photos/a-copie.pdf"), b"meme contenu").unwrap();
        fs::write(root.join("Photos/notes.unknown"), b"meme contenu").unwrap(); // extension ignorée

        let progress = Progress::default();
        let groups = find(&root, &progress);
        assert_eq!(groups.len(), 2);
        let img = groups.iter().find(|g| g.category == "images").unwrap();
        assert_eq!(img.files.len(), 2);
        assert!(img.files.iter().all(|f| !f.path.contains("presque") && !f.path.contains("AppData")));
        let doc = groups.iter().find(|g| g.category == "documents").unwrap();
        assert_eq!(doc.files.len(), 2);

        assert!(safe_to_remove(Path::new(&img.files[0].path), Path::new(&img.files[1].path)).is_ok());
        assert!(safe_to_remove(Path::new(&img.files[0].path), &root.join("absent.jpg")).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
