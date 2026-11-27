//! Processus en cours : liste regroupée par programme, et fermeture.
//!
//! Pourquoi regrouper : Chrome, Discord ou VS Code lancent des dizaines de
//! processus chacun. Pour savoir « qui mange ma RAM », c'est le total par
//! programme qui compte, comme dans le Gestionnaire des tâches.

use serde::Serialize;
use std::collections::HashMap;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Processus vitaux de Windows. En fermer un peut provoquer un écran bleu ou
/// une déconnexion immédiate. La vérification est faite ici, côté Rust, et pas
/// seulement côté interface : c'est la cuisine qui refuse le plat, pas le serveur.
const PROTECTED: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "memory compression",
    "secure system",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "msmpeng.exe", // antivirus Defender (Windows refuse de toute façon de le fermer)
];

pub fn is_protected(name: &str) -> bool {
    PROTECTED.contains(&name.to_lowercase().as_str())
}

/// Vrai si `pid` est un descendant de l'Optimiseur (enfant, petit-enfant...).
/// Notre interface tourne dans des processus msedgewebview2 lancés par l'app :
/// les fermer ferait planter l'Optimiseur lui-même. On remonte donc la chaîne
/// des parents pour voir si on tombe sur notre propre PID.
fn is_own_descendant(sys: &System, pid: u32, own_pid: u32) -> bool {
    let mut current = Pid::from_u32(pid);
    // Limite de 32 niveaux : protection contre une boucle si Windows a
    // réattribué un PID de parent mort à un autre processus.
    for _ in 0..32 {
        match sys.process(current).and_then(|p| p.parent()) {
            Some(parent) if parent.as_u32() == own_pid => return true,
            Some(parent) if parent != current => current = parent,
            _ => return false,
        }
    }
    false
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessGroup {
    pub name: String,      // "chrome.exe"
    pub count: usize,      // nombre de processus regroupés
    pub pids: Vec<u32>,
    pub memory: u64,       // octets, somme du groupe
    pub cpu: f32,          // % de la capacité totale du CPU (0 à 100)
    pub exe: Option<String>,
    pub protected: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessSnapshot {
    pub groups: Vec<ProcessGroup>,
    pub process_count: usize,
    pub used_memory: u64,
    pub total_memory: u64,
}

pub fn snapshot(sys: &mut System) -> ProcessSnapshot {
    // `true` = on retire de la liste les processus qui se sont fermés depuis.
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_exe(UpdateKind::OnlyIfNotSet),
    );
    sys.refresh_memory();

    // sysinfo donne l'usage CPU d'un processus par rapport à UN cœur
    // (un programme qui sature 4 cœurs affiche 400 %). On divise par le nombre
    // de cœurs pour avoir un % de la machine entière, comme le Gestionnaire des tâches.
    let cores = sys.cpus().len().max(1) as f32;
    let own_pid = std::process::id();

    let mut groups: HashMap<String, ProcessGroup> = HashMap::new();
    let mut process_count = 0;

    for (pid, p) in sys.processes() {
        let pid = pid.as_u32();
        if pid == 0 {
            continue; // « Processus inactif du système » : ce n'est pas un vrai programme
        }
        process_count += 1;

        let name = p.name().to_string_lossy().into_owned();
        let group = groups
            .entry(name.to_lowercase())
            .or_insert_with(|| ProcessGroup {
                protected: is_protected(&name),
                name,
                count: 0,
                pids: Vec::new(),
                memory: 0,
                cpu: 0.0,
                exe: None,
            });

        group.count += 1;
        group.pids.push(pid);
        group.memory += p.memory();
        group.cpu += p.cpu_usage() / cores;
        if group.exe.is_none() {
            group.exe = p.exe().map(|e| e.to_string_lossy().into_owned());
        }
        if pid == own_pid || is_own_descendant(sys, pid, own_pid) {
            group.protected = true; // on ne se ferme pas soi-même, ni notre interface
        }
    }

    let mut groups: Vec<ProcessGroup> = groups.into_values().collect();
    groups.sort_by(|a, b| b.memory.cmp(&a.memory));

    ProcessSnapshot {
        groups,
        process_count,
        used_memory: sys.used_memory(),
        total_memory: sys.total_memory(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KillResult {
    pub closed: usize,
    pub failed: usize,
}

/// Ferme une liste de processus (un groupe entier en pratique).
///
/// Attention : c'est une fermeture forcée (comme « Fin de tâche »). Le
/// programme n'a pas l'occasion d'enregistrer : un document non sauvegardé
/// est perdu.
pub fn kill(sys: &mut System, pids: &[u32]) -> Result<KillResult, String> {
    let own_pid = std::process::id();

    // 1er passage : on vérifie TOUT avant de fermer quoi que ce soit.
    // Si un seul processus est protégé, on refuse l'ensemble.
    for &pid in pids {
        if pid == own_pid || is_own_descendant(sys, pid, own_pid) {
            return Err("Ce groupe contient des processus de l'Optimiseur lui-même.".into());
        }
        if let Some(p) = sys.process(Pid::from_u32(pid)) {
            let name = p.name().to_string_lossy();
            if is_protected(&name) {
                return Err(format!("{name} est un processus système protégé."));
            }
        }
    }

    // 2e passage : fermeture.
    let mut result = KillResult { closed: 0, failed: 0 };
    for &pid in pids {
        match sys.process(Pid::from_u32(pid)) {
            Some(p) => {
                if p.kill() {
                    result.closed += 1;
                } else {
                    result.failed += 1; // souvent : droits insuffisants
                }
            }
            // Déjà fermé entre-temps (fermer le parent ferme souvent les enfants).
            None => result.closed += 1,
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protection_ignores_case() {
        assert!(is_protected("SvcHost.exe"));
        assert!(is_protected("System"));
        assert!(!is_protected("chrome.exe"));
    }
}
