//! Programmes lancés au démarrage de Windows : lecture et activation/désactivation.
//!
//! Où Windows range ces programmes :
//! - les clés de registre « Run » (une valeur = un programme + sa ligne de commande)
//! - les dossiers « Démarrage » (un raccourci .lnk = un programme)
//!
//! Comment on les désactive : exactement comme le Gestionnaire des tâches.
//! On ne supprime rien. Windows lit une clé à part, « StartupApproved »,
//! qui contient pour chaque programme 12 octets dont le premier dit
//! « actif » ou « désactivé ». On ne modifie que ce drapeau : c'est
//! réversible à tout moment, et le changement apparaît aussi dans le
//! Gestionnaire des tâches (et inversement).

use serde::Serialize;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StartupItem {
    pub source: String,       // identifiant de l'emplacement, renvoyé tel quel pour activer/désactiver
    pub source_label: String, // texte lisible pour l'interface
    pub name: String,         // nom de la valeur de registre ou du raccourci
    pub command: String,
    pub enabled: bool,
    pub needs_admin: bool,    // les emplacements « Tous les utilisateurs » demandent les droits admin
    pub exe_name: Option<String>,
    pub memory: Option<u64>,  // RAM utilisée en ce moment si le programme tourne (rempli dans lib.rs)
}

/// Extrait le nom de l'exécutable d'une ligne de commande.
/// `"C:\Program Files\Discord\Update.exe" --processStart Discord.exe` → `update.exe`
pub fn exe_name(command: &str) -> Option<String> {
    let c = command.trim();
    let path = if let Some(rest) = c.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        // to_ascii_lowercase garde la même longueur en octets que l'original,
        // donc la position trouvée est valable pour découper `c`.
        match c.to_ascii_lowercase().find(".exe") {
            Some(i) => &c[..i + 4],
            None => c.split_whitespace().next()?,
        }
    };
    // Dernier morceau après un \ ou un / = le nom du fichier.
    let file = path.rsplit(['\\', '/']).next()?.trim();
    (!file.is_empty()).then(|| file.to_lowercase())
}

/// Lit le drapeau StartupApproved. Valeur absente = actif (Windows n'écrit la
/// valeur qu'à la première désactivation). Premier octet impair (03) = désactivé,
/// pair (02, 06) = actif.
pub fn is_enabled_flag(bytes: Option<&[u8]>) -> bool {
    match bytes.and_then(|b| b.first()) {
        Some(first) => first % 2 == 0,
        None => true,
    }
}

/// Construit les 12 octets du drapeau.
/// Désactivé : 03 00 00 00 + la date de désactivation (format FILETIME de Windows :
/// nombre d'intervalles de 100 ns depuis le 1er janvier 1601).
pub fn flag_bytes(enabled: bool) -> Vec<u8> {
    let mut bytes = vec![0u8; 12];
    if enabled {
        bytes[0] = 0x02;
    } else {
        bytes[0] = 0x03;
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        const SECS_1601_TO_1970: u64 = 11_644_473_600;
        let filetime = (unix.as_secs() + SECS_1601_TO_1970) * 10_000_000
            + u64::from(unix.subsec_nanos()) / 100;
        bytes[4..12].copy_from_slice(&filetime.to_le_bytes());
    }
    bytes
}

#[cfg(windows)]
mod imp {
    use super::*;
    use winreg::enums::{RegType, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::{RegKey, RegValue};

    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

    enum Hive {
        User,
        Machine,
    }

    impl Hive {
        fn key(&self) -> RegKey {
            match self {
                Hive::User => RegKey::predef(HKEY_CURRENT_USER),
                Hive::Machine => RegKey::predef(HKEY_LOCAL_MACHINE),
            }
        }
    }

    enum Location {
        Registry(&'static str),
        Folder(std::path::PathBuf),
    }

    struct Source {
        id: &'static str,
        label: &'static str,
        hive: Hive, // ruche qui contient la clé StartupApproved correspondante
        location: Location,
        approved_subkey: &'static str,
        needs_admin: bool,
    }

    fn sources() -> Vec<Source> {
        let appdata = std::env::var_os("APPDATA").map(std::path::PathBuf::from);
        let programdata = std::env::var_os("ProgramData").map(std::path::PathBuf::from);
        let startup = r"Microsoft\Windows\Start Menu\Programs\Startup";

        let mut list = vec![
            Source {
                id: "user_run",
                label: "Utilisateur",
                hive: Hive::User,
                location: Location::Registry(r"Software\Microsoft\Windows\CurrentVersion\Run"),
                approved_subkey: "Run",
                needs_admin: false,
            },
            Source {
                id: "machine_run",
                label: "Tous les utilisateurs",
                hive: Hive::Machine,
                location: Location::Registry(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"),
                approved_subkey: "Run",
                needs_admin: true,
            },
            Source {
                id: "machine_run32",
                label: "Tous les utilisateurs (32 bits)",
                hive: Hive::Machine,
                location: Location::Registry(r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run"),
                approved_subkey: "Run32",
                needs_admin: true,
            },
        ];
        if let Some(dir) = appdata {
            list.push(Source {
                id: "user_folder",
                label: "Dossier Démarrage",
                hive: Hive::User,
                location: Location::Folder(dir.join(startup)),
                approved_subkey: "StartupFolder",
                needs_admin: false,
            });
        }
        if let Some(dir) = programdata {
            list.push(Source {
                id: "common_folder",
                label: "Dossier Démarrage (commun)",
                hive: Hive::Machine,
                location: Location::Folder(dir.join(startup)),
                approved_subkey: "StartupFolder",
                needs_admin: true,
            });
        }
        list
    }

    fn approved_flag(source: &Source, name: &str) -> bool {
        let raw = source
            .hive
            .key()
            .open_subkey(format!(r"{APPROVED}\{}", source.approved_subkey))
            .and_then(|k| k.get_raw_value(name))
            .ok();
        is_enabled_flag(raw.as_ref().map(|v| v.bytes.as_slice()))
    }

    pub fn list() -> Vec<StartupItem> {
        let mut items = Vec::new();

        for source in sources() {
            // (nom, commande) pour chaque entrée de cet emplacement
            let entries: Vec<(String, String)> = match &source.location {
                Location::Registry(path) => match source.hive.key().open_subkey(path) {
                    Ok(key) => key
                        .enum_values()
                        .filter_map(Result::ok)
                        .filter_map(|(name, _)| {
                            let command: String = key.get_value(&name).ok()?;
                            Some((name, command))
                        })
                        .collect(),
                    Err(_) => Vec::new(), // la clé n'existe pas sur ce PC : rien à lister
                },
                Location::Folder(dir) => match std::fs::read_dir(dir) {
                    Ok(read) => read
                        .filter_map(Result::ok)
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .filter(|n| !n.eq_ignore_ascii_case("desktop.ini"))
                        .map(|n| (n.clone(), dir.join(&n).to_string_lossy().into_owned()))
                        .collect(),
                    Err(_) => Vec::new(),
                },
            };

            for (name, command) in entries {
                items.push(StartupItem {
                    source: source.id.to_string(),
                    source_label: source.label.to_string(),
                    enabled: approved_flag(&source, &name),
                    needs_admin: source.needs_admin,
                    exe_name: exe_name(&command),
                    memory: None,
                    name,
                    command,
                });
            }
        }
        items
    }

    pub fn set_enabled(source_id: &str, name: &str, enabled: bool) -> Result<(), String> {
        let source = sources()
            .into_iter()
            .find(|s| s.id == source_id)
            .ok_or_else(|| format!("Emplacement inconnu : {source_id}"))?;

        let path = format!(r"{APPROVED}\{}", source.approved_subkey);
        // create_subkey ouvre la clé, ou la crée si elle n'existe pas encore.
        let (key, _) = source.hive.key().create_subkey(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                "Droits administrateur nécessaires pour cet emplacement.".to_string()
            } else {
                e.to_string()
            }
        })?;

        let value = RegValue {
            bytes: flag_bytes(enabled),
            vtype: RegType::REG_BINARY,
        };
        key.set_raw_value(name, &value).map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
pub use imp::{list, set_enabled};

#[cfg(not(windows))]
pub fn list() -> Vec<StartupItem> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn set_enabled(_source: &str, _name: &str, _enabled: bool) -> Result<(), String> {
    Err("Disponible uniquement sur Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_from_quoted_command() {
        assert_eq!(
            exe_name(r#""C:\Program Files\Discord\Update.exe" --processStart Discord.exe"#),
            Some("update.exe".into())
        );
    }

    #[test]
    fn exe_from_unquoted_command_with_spaces() {
        assert_eq!(
            exe_name(r"C:\Program Files\Steam\steam.exe -silent"),
            Some("steam.exe".into())
        );
    }

    #[test]
    fn flag_roundtrip() {
        assert!(is_enabled_flag(None));
        assert!(is_enabled_flag(Some(&flag_bytes(true))));
        assert!(!is_enabled_flag(Some(&flag_bytes(false))));
        assert!(is_enabled_flag(Some(&[0x06, 0, 0, 0])));
    }
}
