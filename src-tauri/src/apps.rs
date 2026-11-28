//! Logiciels installés : liste, taille réelle, dernière utilisation,
//! désinstallation et recherche des restes.
//!
//! D'où vient la liste : de la même source que « Paramètres > Applications ».
//! - Logiciels classiques : clés de registre « Uninstall ». Chaque installeur y
//!   écrit une fiche (nom, éditeur, dossier, commande de désinstallation).
//! - Applis du Microsoft Store et paquets MSIX (Arc, Dia...) : via PowerShell
//!   (`Get-AppxPackage`), car elles ne passent pas par ces clés.
//!
//! Désinstallation : on lance TOUJOURS le désinstalleur officiel du logiciel.
//! Il sait ce qu'il a installé (services, pilotes, raccourcis, registre).
//! Supprimer le dossier à la main laisserait tout ça orphelin.
//!
//! Exception : les entrées « fantômes ». Leur commande de désinstallation
//! pointe vers un exe qui n'existe plus (dossier supprimé à la main,
//! désinstallation interrompue). Windows les garde dans la liste et affiche
//! « Windows ne trouve pas ...unins000.exe ». Là, il n'y a plus d'assistant à
//! lancer : on sauvegarde la fiche du registre (.reg) puis on la supprime.

use crate::caches::measure;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub install_date: Option<String>, // "2025-05-18"
    pub size: u64,
    pub size_is_estimate: bool, // vrai tant que la taille réelle n'a pas été mesurée
    pub install_location: Option<String>,
    pub source: &'static str, // "registry" | "store"
    pub last_used: Option<u64>, // secondes depuis 1970
    pub run_count: Option<u32>,
    pub running: bool,
    pub broken: bool, // désinstalleur introuvable : entrée fantôme
    #[serde(skip)]
    pub data_dir: Option<PathBuf>, // dossier de données des applis Store (mesuré avec l'appli)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leftover {
    pub path: String,
    pub size: u64,
    pub reason: &'static str,
    pub confidence: &'static str, // "high" | "medium"
}

// ---------- Outils de comparaison de noms ----------

/// « Riot Vanguard » → « riotvanguard » : minuscules, lettres et chiffres seulement.
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Le « cœur » du nom, sans version ni architecture :
/// « 7-Zip 23.01 (x64) » → « 7zip », « Discord » → « discord ».
pub fn name_core(name: &str) -> String {
    let cut = name.split(" (").next().unwrap_or(name);
    let words: Vec<&str> = cut
        .split_whitespace()
        .take_while(|w| !is_version(w))
        .collect();
    let core = norm(&words.join(" "));
    if core.is_empty() { norm(name) } else { core }
}

/// « 23.01 », « v2.4.1 », « 2024 » : un mot qui ressemble à un numéro de version.
fn is_version(word: &str) -> bool {
    let w = word.trim_start_matches(['v', 'V']);
    w.chars().any(|c| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// Noms de dossiers trop génériques pour être attribués à un logiciel.
const GENERIC: &[&str] = &[
    "microsoft", "windows", "packages", "temp", "programs", "commonfiles", "google", "nvidia",
    "nvidiacorporation", "intel", "amd", "apple", "adobe", "mozilla", "crashdumps", "cache",
    "d3dscache", "windowsapps", "installer", "packagecache", "default", "public", "common",
];

/// Certains installeurs déclarent un dossier d'installation absurde : la racine
/// du disque, « Program Files » tout entier, le profil utilisateur... Le
/// mesurer donnerait une taille fausse (et énorme). On l'ignore dans ces cas.
pub fn sane_location(loc: &str) -> bool {
    let p = loc.trim().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    if p.len() <= 3 {
        return false; // « C: » ou « C:\ »
    }
    let var = |k: &str| std::env::var(k).unwrap_or_default().trim_end_matches('\\').to_lowercase();
    let forbidden = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "SystemRoot", "ProgramData", "USERPROFILE", "APPDATA", "LOCALAPPDATA"];
    !forbidden.iter().map(|k| var(k)).any(|f| !f.is_empty() && f == p)
}

/// « 20250518 » → « 2025-05-18 ». Tout autre format (certains installeurs
/// écrivent « 11/03/25 », ambigu) est ignoré plutôt que mal interprété.
pub fn parse_install_date(raw: &str) -> Option<String> {
    let r = raw.trim();
    (r.len() == 8 && r.chars().all(|c| c.is_ascii_digit()))
        .then(|| format!("{}-{}-{}", &r[..4], &r[4..6], &r[6..]))
}

/// Secondes depuis 1970 → « AAAA-MM-JJ » (algorithme « civil from days »
/// de Howard Hinnant, pour éviter une bibliothèque de dates juste pour ça).
pub fn unix_to_date(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Nom d'un paquet Store sans le préfixe de l'éditeur :
/// « TheBrowserCompany.Arc » → « Arc ». On coupe au PREMIER point, pas au
/// dernier : « CanonicalGroupLimited.Ubuntu22.04LTS » doit donner
/// « Ubuntu22.04LTS », pas « 04LTS ».
pub fn pretty_store_name(name: &str) -> String {
    name.split_once('.').map(|(_, rest)| rest).unwrap_or(name).to_string()
}

/// Commande de désinstallation → (exécutable, arguments).
/// Gère `"C:\chemin avec espaces\uninst.exe" /S` et `C:\chemin\uninst.exe /S`.
pub fn split_command(cmd: &str) -> Option<(String, String)> {
    let c = cmd.trim();
    if let Some(rest) = c.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((rest[..end].to_string(), rest[end + 1..].trim().to_string()));
    }
    // to_ascii_lowercase garde les mêmes positions en octets que l'original.
    match c.to_ascii_lowercase().find(".exe") {
        Some(i) => Some((c[..i + 4].to_string(), c[i + 4..].trim().to_string())),
        None => {
            let mut parts = c.splitn(2, ' ');
            Some((parts.next()?.to_string(), parts.next().unwrap_or("").trim().to_string()))
        }
    }
}

/// Remplace les variables d'environnement : « %ProgramFiles%\App » →
/// « C:\Program Files\App ». Les fiches de type REG_EXPAND_SZ sont lues
/// brutes, sans ce remplacement. Une variable inconnue reste telle quelle.
pub fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) => {
                let name = &after[..end];
                match std::env::var(name).ok().filter(|_| !name.is_empty()) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Le désinstalleur a-t-il disparu ? `present` dit si un chemin existe.
///
/// On ne répond « oui » que si on en est SÛR, car la conséquence est de
/// proposer la suppression de la fiche :
/// - chemin relatif (« MsiExec.exe », « rundll32.exe ») : Windows le cherche
///   lui-même dans ses dossiers système, on ne peut pas conclure → non ;
/// - MSI : msiexec est toujours là, le paquet est géré par Windows → non ;
/// - lecteur absent (disque externe débranché, D: non monté) : l'exe est
///   peut-être juste hors ligne → non ;
/// - chemin réseau (\\serveur\...) : idem, et le tester peut bloquer → non.
pub fn uninstaller_missing(cmd: &str, present: impl Fn(&Path) -> bool) -> bool {
    let Some((exe, _)) = split_command(cmd) else { return false };
    let exe = exe.trim().trim_matches('"');
    let lower = exe.to_ascii_lowercase();
    if lower.ends_with("msiexec.exe") || lower.ends_with("msiexec") {
        return false;
    }
    let b = exe.as_bytes();
    let drive_path = b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    if !drive_path || !present(Path::new(&exe[..3])) {
        return false;
    }
    !present(Path::new(exe))
}

/// « Existe » au sens prudent : seule l'erreur « introuvable » compte comme
/// absent. Un accès refusé (dossier protégé, app lancée sans droits admin)
/// ne doit pas faire croire que le fichier a disparu.
pub fn path_present(p: &Path) -> bool {
    !matches!(std::fs::metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

// ---------- Recherche des restes ----------

/// Un dossier où chercher les restes. `dot_only` : n'y regarder que les
/// dossiers cachés « .nom » (le dossier utilisateur, où les outils de dev
/// rangent leur config : .eclipse, .gradle...). Sans ce filtre, « Music » ou
/// « Documents » pourraient ressembler au nom d'un logiciel.
pub struct LeftoverRoot {
    pub path: PathBuf,
    pub dot_only: bool,
}

pub struct LeftoverQuery<'a> {
    pub name: &'a str,
    pub publisher: Option<&'a str>,
    pub install_location: Option<&'a str>,
}

/// Cherche, dans les dossiers où les logiciels rangent leurs données, ceux qui
/// portent le nom du logiciel désinstallé.
///
/// `other_names` = cœurs de noms des logiciels ENCORE installés : un dossier
/// qui correspond aussi à l'un d'eux n'est jamais proposé (ex. un dossier
/// « Riot Games » quand League of Legends est encore là).
pub fn find_leftovers(q: &LeftoverQuery, roots: &[LeftoverRoot], other_names: &[String]) -> Vec<Leftover> {
    let core = name_core(q.name);
    let publisher = q.publisher.map(norm).unwrap_or_default();
    let mut found: Vec<Leftover> = Vec::new();
    let mut push = |path: PathBuf, reason: &'static str, confidence: &'static str, found: &mut Vec<Leftover>| {
        let p = path.to_string_lossy().into_owned();
        if found.iter().any(|f| path.starts_with(&f.path) || Path::new(&f.path).starts_with(&path)) {
            return; // déjà couvert par un dossier parent ou enfant trouvé avant
        }
        let size = measure(&path).0;
        found.push(Leftover { path: p, size, reason, confidence });
    };

    // 1. Le dossier d'installation lui-même, s'il a survécu à la désinstallation.
    if let Some(loc) = q.install_location.filter(|l| !l.trim().is_empty() && sane_location(l)) {
        let loc = PathBuf::from(loc.trim().trim_matches('"'));
        if loc.is_dir() {
            push(loc, "Dossier d'installation restant", "high", &mut found);
        }
    }

    let belongs_to_other = |folder: &str| {
        other_names.iter().any(|o| o == folder || (folder.len() >= 5 && o.starts_with(folder)))
    };
    let matches = |folder: &str| -> Option<(&'static str, &'static str)> {
        if folder.is_empty() || GENERIC.contains(&folder) || belongs_to_other(folder) {
            return None;
        }
        if folder == core {
            return Some(("Même nom que le logiciel", "high"));
        }
        let (short, long) = if folder.len() < core.len() { (folder, core.as_str()) } else { (core.as_str(), folder) };
        if short.len() >= 5 && long.starts_with(short) {
            return Some(("Nom très proche", "medium"));
        }
        None
    };

    // 2. Dossiers au nom du logiciel, et dossiers rangés sous le nom de l'éditeur
    //    (ex. AppData\Local\Riot Games\<logiciel>).
    for root in roots {
        let Ok(rd) = std::fs::read_dir(&root.path) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if root.dot_only && !entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let folder = norm(&entry.file_name().to_string_lossy());
            if let Some((reason, confidence)) = matches(&folder) {
                push(path, reason, confidence, &mut found);
            } else if !publisher.is_empty() && (folder == publisher || publisher.starts_with(&folder) && folder.len() >= 4) {
                if let Ok(sub) = std::fs::read_dir(&path) {
                    for e in sub.flatten() {
                        if !e.file_type().is_ok_and(|t| t.is_dir()) {
                            continue;
                        }
                        if let Some((reason, confidence)) = matches(&norm(&e.file_name().to_string_lossy())) {
                            push(e.path(), reason, confidence, &mut found);
                        }
                    }
                }
            }
        }
    }
    found.sort_by(|a, b| b.size.cmp(&a.size));
    found
}

/// Dossiers où chercher les restes.
pub fn leftover_roots() -> Vec<LeftoverRoot> {
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = ["APPDATA", "LOCALAPPDATA", "ProgramData", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|k| var(k))
        .collect();
    // Installations « pour moi seulement » (VS Code, Eclipse...) : AppData\Local\Programs.
    if let Some(local) = var("LOCALAPPDATA") {
        dirs.push(local.join("Programs"));
    }
    if let Some(home) = var("USERPROFILE") {
        dirs.push(home.join(r"AppData\LocalLow"));
    }
    dirs.dedup();
    let mut roots: Vec<LeftoverRoot> = dirs.into_iter().map(|path| LeftoverRoot { path, dot_only: false }).collect();
    if let Some(home) = var("USERPROFILE") {
        roots.push(LeftoverRoot { path: home, dot_only: true });
    }
    roots
}

// ---------- Windows : registre, Store, UserAssist, désinstallation ----------

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

    fn sources() -> Vec<(&'static str, RegKey, &'static str)> {
        vec![
            ("hklm", RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL),
            ("hklm32", RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL_32),
            ("hkcu", RegKey::predef(HKEY_CURRENT_USER), UNINSTALL),
        ]
    }

    fn open_entry(id: &str) -> Option<RegKey> {
        let (src, sub) = id.strip_prefix("reg:")?.split_once(':')?;
        let (_, hive, path) = sources().into_iter().find(|(s, _, _)| *s == src)?;
        hive.open_subkey(format!(r"{path}\{sub}")).ok()
    }

    pub fn registry_apps() -> Vec<AppEntry> {
        let mut apps: Vec<AppEntry> = Vec::new();
        for (src, hive, path) in sources() {
            let Ok(root) = hive.open_subkey(path) else { continue };
            for sub in root.enum_keys().filter_map(Result::ok) {
                let Ok(k) = root.open_subkey(&sub) else { continue };
                let s = |n: &str| k.get_value::<String, _>(n).ok().filter(|v| !v.trim().is_empty());
                let d = |n: &str| k.get_value::<u32, _>(n).ok();

                let Some(name) = s("DisplayName") else { continue };
                // Composants système, mises à jour et correctifs : Windows les masque aussi.
                if d("SystemComponent") == Some(1) || s("ParentKeyName").is_some() || s("UninstallString").is_none() {
                    continue;
                }
                if s("ReleaseType").is_some_and(|r| r.contains("Update") || r.contains("Hotfix")) {
                    continue;
                }
                let version = s("DisplayVersion");
                // Le même logiciel peut être déclaré à deux endroits : on n'en garde qu'un.
                if apps.iter().any(|a| a.name == name && a.version == version) {
                    continue;
                }
                let install_location = s("InstallLocation")
                    .map(|l| l.trim().trim_matches('"').trim_end_matches('\\').to_string())
                    .filter(|l| !l.is_empty() && sane_location(l));
                // Date déclarée ; à défaut, date de création du dossier d'installation.
                let install_date = s("InstallDate").and_then(|v| parse_install_date(&v)).or_else(|| {
                    let created = std::fs::metadata(install_location.as_ref()?).ok()?.created().ok()?;
                    let secs = created.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
                    Some(unix_to_date(secs))
                });

                let broken = s("UninstallString")
                    .is_some_and(|c| uninstaller_missing(&expand_env(&c), path_present));

                apps.push(AppEntry {
                    id: format!("reg:{src}:{sub}"),
                    name,
                    version,
                    publisher: s("Publisher"),
                    install_date,
                    // EstimatedSize est déclaré par l'installeur, en Ko, et souvent faux ou absent.
                    size: u64::from(d("EstimatedSize").unwrap_or(0)) * 1024,
                    size_is_estimate: true,
                    install_location,
                    source: "registry",
                    last_used: None,
                    run_count: None,
                    running: false,
                    broken,
                    data_dir: None,
                });
            }
        }
        apps
    }

    const STORE_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$apps = Get-AppxPackage | Where-Object { -not $_.IsFramework -and -not $_.NonRemovable -and $_.SignatureKind -ne 'System' -and -not $_.IsResourcePackage } | ForEach-Object {
  [PSCustomObject]@{ name = $_.Name; fullName = $_.PackageFullName; family = $_.PackageFamilyName; version = $_.Version; location = $_.InstallLocation; publisher = $_.Publisher }
}
ConvertTo-Json -InputObject @($apps | Where-Object { $_ }) -Compress
"#;

    #[derive(serde::Deserialize)]
    struct StoreRaw {
        name: String,
        #[serde(rename = "fullName")]
        full_name: String,
        family: String,
        version: Option<String>,
        location: Option<String>,
        publisher: Option<String>,
    }

    fn powershell(script: &str) -> Result<String, String> {
        let out = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("PowerShell : {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }


    pub fn store_apps() -> Vec<AppEntry> {
        let Ok(json) = powershell(STORE_SCRIPT) else { return Vec::new() };
        let raw: Vec<StoreRaw> = serde_json::from_str(&json).unwrap_or_default();
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        raw.into_iter()
            .map(|r| AppEntry {
                id: format!("appx:{}", r.full_name),
                name: pretty_store_name(&r.name),
                version: r.version,
                // Publisher ressemble à « CN=Microsoft Corporation, O=... » : on garde le CN.
                publisher: r.publisher.map(|p| {
                    p.split(',').next().unwrap_or(&p).trim_start_matches("CN=").trim_matches('"').to_string()
                }),
                install_date: None,
                size: 0,
                size_is_estimate: true,
                install_location: r.location.filter(|l| sane_location(l)),
                source: "store",
                last_used: None,
                run_count: None,
                running: false,
                broken: false,
                data_dir: local.as_ref().map(|l| l.join("Packages").join(&r.family)),
            })
            .collect()
    }

    /// Décodage ROT13 : chaque lettre décalée de 13 places (a↔n, b↔o...).
    /// Windows « chiffre » ainsi les noms dans UserAssist (ce n'est pas une
    /// vraie protection, juste un masquage).
    fn rot13(s: &str) -> String {
        s.chars()
            .map(|c| match c {
                'a'..='z' => (((c as u8 - b'a' + 13) % 26) + b'a') as char,
                'A'..='Z' => (((c as u8 - b'A' + 13) % 26) + b'A') as char,
                _ => c,
            })
            .collect()
    }

    /// Les chemins de UserAssist commencent souvent par l'identifiant d'un
    /// « dossier connu » au lieu du chemin réel.
    fn expand_known_folder(path: &str) -> String {
        let var = |k: &str| std::env::var(k).unwrap_or_default();
        let map = [
            ("{6D809377-6AF0-444B-8957-A3773F02200E}", var("ProgramW6432")),
            ("{905E63B6-C1BF-494E-B29C-65B732D3D21A}", var("ProgramFiles")),
            ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", var("ProgramFiles(x86)")),
            ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", var("SystemRoot")),
            ("{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}", var("LOCALAPPDATA")),
            ("{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}", var("APPDATA")),
        ];
        for (guid, real) in map {
            if path.len() >= guid.len() && path[..guid.len()].eq_ignore_ascii_case(guid) && !real.is_empty() {
                return format!("{real}{}", &path[guid.len()..]);
            }
        }
        path.to_string()
    }

    /// Historique de lancement des programmes (menu Démarrer, Explorateur).
    /// Renvoie (chemin de l'exe en minuscules, dernière utilisation, nombre de lancements).
    ///
    /// Format de chaque valeur (72 octets depuis Windows 7) : nombre de
    /// lancements à l'octet 4, date du dernier lancement (FILETIME) à l'octet 60.
    pub fn user_assist() -> Vec<(String, u64, u32)> {
        let mut out = Vec::new();
        let Ok(root) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist")
        else {
            return out;
        };
        for guid in root.enum_keys().filter_map(Result::ok) {
            let Ok(count) = root.open_subkey(format!(r"{guid}\Count")) else { continue };
            for (name, value) in count.enum_values().filter_map(Result::ok) {
                let bytes = &value.bytes;
                if bytes.len() < 68 {
                    continue;
                }
                let path = expand_known_folder(&rot13(&name));
                if !path.to_ascii_lowercase().ends_with(".exe") {
                    continue;
                }
                let runs = u32::from_le_bytes(bytes[4..8].try_into().unwrap_or_default());
                let filetime = u64::from_le_bytes(bytes[60..68].try_into().unwrap_or_default());
                if filetime == 0 {
                    continue;
                }
                // FILETIME : intervalles de 100 ns depuis 1601 → secondes depuis 1970.
                let unix = (filetime / 10_000_000).saturating_sub(11_644_473_600);
                out.push((path.replace('/', "\\").to_lowercase(), unix, runs));
            }
        }
        out
    }

    /// Le logiciel est-il encore installé ? On regarde si sa fiche existe
    /// toujours dans le registre : tout désinstalleur (assistant classique,
    /// MSI, Steam...) la supprime en dernier, une fois son travail terminé.
    /// C'est donc un signal fiable de « désinstallation finie ».
    pub fn is_installed(id: &str) -> bool {
        if id.starts_with("appx:") {
            return store_apps().iter().any(|a| a.id == id);
        }
        open_entry(id).is_some_and(|k| k.get_value::<String, _>("UninstallString").is_ok())
    }

    pub fn uninstall(id: &str) -> Result<String, String> {
        if let Some(full_name) = id.strip_prefix("appx:") {
            // Le nom vient de notre propre liste, mais on vérifie quand même qu'il
            // ne contient que des caractères de nom de paquet avant de le passer à PowerShell.
            if !full_name.chars().all(|c| c.is_ascii_alphanumeric() || "._-~".contains(c)) {
                return Err("Nom de paquet invalide.".into());
            }
            powershell(&format!("Remove-AppxPackage -Package '{full_name}'"))?;
            return Ok("Application supprimée.".into());
        }

        let key = open_entry(id).ok_or("Logiciel introuvable (déjà désinstallé ?)")?;
        let command: String = key.get_value("UninstallString").map_err(|_| "Pas de commande de désinstallation.")?;
        let command = expand_env(&command);
        // Sans ce test, Windows afficherait « Windows ne trouve pas ...unins000.exe ».
        if uninstaller_missing(&command, path_present) {
            return Err("Le désinstalleur de ce logiciel n'existe plus. Utilise « Nettoyer l'entrée ».".into());
        }
        let (exe, mut args) = split_command(&command).ok_or("Commande de désinstallation illisible.")?;

        // Les entrées MSI utilisent parfois /I (installer/réparer) au lieu de /X (désinstaller).
        if exe.to_ascii_lowercase().ends_with("msiexec.exe") || exe.eq_ignore_ascii_case("msiexec") {
            args = args.replacen("/I{", "/X{", 1).replacen("/i{", "/X{", 1);
        }

        // On passe par « start » : contrairement à un lancement direct, il
        // déclenche la fenêtre de confirmation administrateur (UAC) quand le
        // désinstalleur en a besoin.
        Command::new("cmd.exe")
            .raw_arg(format!("/C start \"\" \"{exe}\" {args}"))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Impossible de lancer le désinstalleur : {e}"))?;
        Ok("Désinstalleur lancé.".into())
    }

    /// Supprime la fiche d'une entrée fantôme, après l'avoir sauvegardée.
    ///
    /// Ordre volontaire : 1) on revérifie que le désinstalleur manque vraiment
    /// (l'interface peut avoir une liste périmée), 2) on exporte la clé en .reg
    /// avec l'outil officiel `reg.exe`, 3) on supprime seulement si l'export a
    /// réussi. Un double-clic sur le .reg remet l'entrée en place.
    pub fn remove_broken_entry(id: &str, backup_dir: &Path) -> Result<String, String> {
        let (src, sub) = id
            .strip_prefix("reg:")
            .and_then(|r| r.split_once(':'))
            .ok_or("Seules les entrées du registre peuvent être nettoyées.")?;
        let (_, hive, path) = sources().into_iter().find(|(s, _, _)| *s == src).ok_or("Source inconnue.")?;

        {
            let key = hive.open_subkey(format!(r"{path}\{sub}")).map_err(|_| "Entrée introuvable (déjà supprimée ?)")?;
            let command: String = key.get_value("UninstallString").map_err(|_| "Pas de commande de désinstallation.")?;
            if !uninstaller_missing(&expand_env(&command), path_present) {
                return Err("Le désinstalleur existe : utilise « Désinstaller ».".into());
            }
        }

        std::fs::create_dir_all(backup_dir).map_err(|e| format!("Dossier de sauvegarde : {e}"))?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let safe: String = sub.chars().map(|c| if c.is_alphanumeric() || "-_{}.".contains(c) { c } else { '_' }).collect();
        let file = backup_dir.join(format!("{stamp}_{src}_{safe}.reg"));
        let hive_name = if src == "hkcu" { "HKCU" } else { "HKLM" };
        let out = Command::new("reg.exe")
            .args(["export", &format!(r"{hive_name}\{path}\{sub}"), &file.to_string_lossy(), "/y"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("reg.exe : {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "Sauvegarde impossible, rien n'a été supprimé : {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }

        let parent = hive
            .open_subkey_with_flags(path, winreg::enums::KEY_ALL_ACCESS)
            .map_err(|e| denied_or(e, "Ouverture du registre"))?;
        parent.delete_subkey_all(sub).map_err(|e| denied_or(e, "Suppression"))?;
        Ok(format!("Entrée retirée de la liste Windows. Sauvegarde : {}", file.display()))
    }

    /// Les fiches HKLM (installations « pour tous les utilisateurs ») ne
    /// sont modifiables qu'en administrateur. Message clair dans ce cas.
    fn denied_or(e: std::io::Error, what: &str) -> String {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            "Droits administrateur nécessaires pour cette entrée : relance l'app en administrateur.".into()
        } else {
            format!("{what} : {e}")
        }
    }
}

#[cfg(windows)]
pub use imp::{is_installed, registry_apps, remove_broken_entry, store_apps, uninstall, user_assist};

#[cfg(not(windows))]
pub fn registry_apps() -> Vec<AppEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn store_apps() -> Vec<AppEntry> { Vec::new() }
#[cfg(not(windows))]
pub fn user_assist() -> Vec<(String, u64, u32)> { Vec::new() }
#[cfg(not(windows))]
pub fn is_installed(_id: &str) -> bool { false }
#[cfg(not(windows))]
pub fn uninstall(_id: &str) -> Result<String, String> { Err("Disponible uniquement sur Windows.".into()) }
#[cfg(not(windows))]
pub fn remove_broken_entry(_id: &str, _backup_dir: &Path) -> Result<String, String> {
    Err("Disponible uniquement sur Windows.".into())
}

/// Relie l'historique de lancement et les processus en cours à chaque logiciel :
/// un exe dont le chemin commence par le dossier d'installation lui appartient.
pub fn enrich(apps: &mut [AppEntry], history: &[(String, u64, u32)], running_exes: &[String]) {
    for app in apps.iter_mut() {
        let Some(loc) = app.install_location.as_ref() else { continue };
        let prefix = format!("{}\\", loc.to_lowercase().trim_end_matches('\\'));
        if prefix.len() < 8 {
            continue; // « C:\ » tout court : trop large pour être fiable
        }
        for (_, last, runs) in history.iter().filter(|(p, _, _)| p.starts_with(&prefix)) {
            if app.last_used.is_none_or(|l| *last > l) {
                app.last_used = Some(*last);
            }
            app.run_count = Some(app.run_count.unwrap_or(0) + runs);
        }
        app.running = running_exes.iter().any(|e| e.starts_with(&prefix));
    }
}

/// Vrai si le dossier d'installation déclaré CONTIENT celui d'un autre logiciel.
/// Ex. un installeur qui déclare « C:\Program Files\Adobe » au lieu de son
/// propre sous-dossier : le mesurer additionnerait toutes les applis Adobe.
/// Dans ce cas, on garde la taille déclarée par l'installeur.
pub fn is_shared_parent(app: &AppEntry, all: &[AppEntry]) -> bool {
    let Some(loc) = app.install_location.as_ref() else { return false };
    let prefix = format!("{}\\", loc.to_lowercase().trim_end_matches('\\'));
    all.iter()
        .filter(|o| o.id != app.id)
        .filter_map(|o| o.install_location.as_ref())
        .any(|o| o.to_lowercase().starts_with(&prefix))
}

/// Taille réelle sur le disque : dossier d'installation + données (applis Store).
pub fn real_size(app: &AppEntry) -> Option<u64> {
    let mut total = 0;
    let mut measured = false;
    for dir in [app.install_location.as_ref().map(PathBuf::from), app.data_dir.clone()].into_iter().flatten() {
        if dir.is_dir() {
            total += measure(&dir).0;
            measured = true;
        }
    }
    measured.then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn names() {
        assert_eq!(name_core("7-Zip 23.01 (x64)"), "7zip");
        assert_eq!(name_core("Riot Vanguard"), "riotvanguard");
        assert_eq!(name_core("DOOM Eternal"), "doometernal");
    }

    #[test]
    fn dates_and_locations() {
        assert_eq!(parse_install_date("20250518"), Some("2025-05-18".into()));
        assert_eq!(parse_install_date("11/03/25"), None);
        assert_eq!(unix_to_date(0), "1970-01-01");
        assert_eq!(unix_to_date(1_795_740_000), "2026-11-27");
        assert!(!sane_location("C:\\"));
        assert!(sane_location("C:\\Riot Games\\VALORANT"));
    }

    #[test]
    fn store_names() {
        assert_eq!(pretty_store_name("TheBrowserCompany.Arc"), "Arc");
        assert_eq!(pretty_store_name("CanonicalGroupLimited.Ubuntu22.04LTS"), "Ubuntu22.04LTS");
        assert_eq!(pretty_store_name("SansPoint"), "SansPoint");
    }

    #[test]
    fn commands() {
        assert_eq!(
            split_command(r#""C:\Program Files\App\unins000.exe" /SILENT"#),
            Some((r"C:\Program Files\App\unins000.exe".into(), "/SILENT".into()))
        );
        assert_eq!(
            split_command(r"C:\Program Files\App\uninstall.exe --force"),
            Some((r"C:\Program Files\App\uninstall.exe".into(), "--force".into()))
        );
        assert_eq!(
            split_command("MsiExec.exe /I{1234-ABCD}"),
            Some(("MsiExec.exe".into(), "/I{1234-ABCD}".into()))
        );
    }

    #[test]
    fn leftovers_search() {
        let root = std::env::temp_dir().join("optimiseur_leftovers");
        let _ = fs::remove_dir_all(&root);
        for d in ["Discord/Cache", "DiscordPTB", "Riot Games/Riot Vanguard", "Riot Games/League of Legends", "Microsoft", "Spotify"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        fs::write(root.join("Discord/Cache/x"), vec![0u8; 10]).unwrap();
        let install = root.join("InstallDir");
        fs::create_dir_all(&install).unwrap();

        let q = LeftoverQuery { name: "Discord", publisher: Some("Discord Inc."), install_location: Some(install.to_str().unwrap()) };
        let roots = [LeftoverRoot { path: root.clone(), dot_only: false }];
        let found = find_leftovers(&q, &roots, &["spotify".into()]);
        let names: Vec<String> = found.iter().map(|f| Path::new(&f.path).file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert!(names.contains(&"Discord".into()));
        assert!(names.contains(&"DiscordPTB".into())); // nom proche
        assert!(names.contains(&"InstallDir".into())); // dossier d'installation restant
        assert!(!names.contains(&"Microsoft".into()));

        // Sous le dossier de l'éditeur, sans emporter les autres jeux du même éditeur
        let q = LeftoverQuery { name: "Riot Vanguard", publisher: Some("Riot Games, Inc"), install_location: None };
        let found = find_leftovers(&q, &roots, &["leagueoflegends".into()]);
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("Riot Vanguard"));

        // Un dossier qui appartient à un logiciel encore installé n'est jamais proposé
        let q = LeftoverQuery { name: "Spotify Web Helper", publisher: None, install_location: None };
        assert!(find_leftovers(&q, &roots, &["spotify".into()]).is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn broken_uninstallers() {
        // Monde simulé : seuls C:\ et un désinstalleur existent.
        let present = |p: &Path| {
            let s = p.to_string_lossy();
            s == "C:\\" || s == r"C:\Program Files\App\unins000.exe"
        };
        let missing = |c: &str| uninstaller_missing(c, present);
        assert!(!missing(r#""C:\Program Files\App\unins000.exe" /SILENT"#)); // présent
        assert!(missing(r#""C:\Users\Alex\AppData\Local\Programs\Eclipse\unins000.exe""#)); // le cas Eclipse
        assert!(missing(r"C:\Old\uninstall.exe /S")); // sans guillemets
        assert!(!missing("MsiExec.exe /X{1234-ABCD}")); // MSI : géré par Windows
        assert!(!missing(r"C:\Windows\System32\msiexec.exe /X{1234}"));
        assert!(!missing("rundll32.exe foo.dll,Uninstall")); // chemin relatif : on ne sait pas
        assert!(!missing(r#""D:\Jeux\Game\unins000.exe""#)); // lecteur D: absent (disque débranché ?)
        assert!(!missing(r"\\nas\apps\uninst.exe")); // réseau
        assert!(!missing(""));
    }

    #[test]
    fn env_expansion() {
        // SAFETY : test mono-thread sur une variable propre au test.
        unsafe { std::env::set_var("OPTI_TEST_DIR", r"C:\Apps") };
        assert_eq!(expand_env(r"%OPTI_TEST_DIR%\x\un.exe"), r"C:\Apps\x\un.exe");
        assert_eq!(expand_env(r"%VARIABLE_INCONNUE_42%\a"), r"%VARIABLE_INCONNUE_42%\a");
        assert_eq!(expand_env("100% sûr"), "100% sûr");
        assert_eq!(expand_env("sans variable"), "sans variable");
    }

    #[test]
    fn home_dot_folders_only() {
        let home = std::env::temp_dir().join("optimiseur_home");
        let _ = fs::remove_dir_all(&home);
        for d in [".eclipse", "eclipse-workspace", "Music"] {
            fs::create_dir_all(home.join(d)).unwrap();
        }
        let roots = [LeftoverRoot { path: home.clone(), dot_only: true }];
        let q = LeftoverQuery { name: "Eclipse IDE 2025-09", publisher: None, install_location: None };
        let found = find_leftovers(&q, &roots, &[]);
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with(".eclipse")); // jamais le dossier de projets
        let q = LeftoverQuery { name: "MusicBee", publisher: None, install_location: None };
        assert!(find_leftovers(&q, &roots, &[]).is_empty()); // « Music » ignoré
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn shared_parent_detection() {
        let mk = |id: &str, loc: &str| AppEntry {
            id: id.into(), name: id.into(), version: None, publisher: None, install_date: None,
            size: 0, size_is_estimate: true, install_location: Some(loc.into()),
            source: "registry", last_used: None, run_count: None, running: false, broken: false, data_dir: None,
        };
        let all = vec![
            mk("indesign", r"C:\Program Files\Adobe"),
            mk("photoshop", r"C:\Program Files\Adobe\Adobe Photoshop 2025"),
            mk("adobeplus", r"C:\Program Files\AdobePlus"),
        ];
        assert!(is_shared_parent(&all[0], &all));
        assert!(!is_shared_parent(&all[1], &all));
        assert!(!is_shared_parent(&all[2], &all)); // « AdobePlus » n'est pas dans « Adobe »
    }

    #[test]
    fn enrich_links_history() {
        let mut apps = vec![AppEntry {
            id: "a".into(), name: "Steam".into(), version: None, publisher: None, install_date: None,
            size: 0, size_is_estimate: true, install_location: Some(r"C:\Program Files (x86)\Steam".into()),
            source: "registry", last_used: None, run_count: None, running: false, broken: false, data_dir: None,
        }];
        let history = vec![
            (r"c:\program files (x86)\steam\steam.exe".to_string(), 100, 3),
            (r"c:\program files (x86)\steam\bin\helper.exe".to_string(), 200, 1),
            (r"c:\program files (x86)\steamworks\x.exe".to_string(), 999, 1), // autre dossier !
        ];
        enrich(&mut apps, &history, &[r"c:\program files (x86)\steam\steam.exe".into()]);
        assert_eq!(apps[0].last_used, Some(200));
        assert_eq!(apps[0].run_count, Some(4));
        assert!(apps[0].running);
    }
}
