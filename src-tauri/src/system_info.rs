//! Infos système : machine, CPU, RAM, volumes.
//! Ce module ne connaît pas Tauri : il prend un `System` et renvoie des structures.
//! lib.rs se charge de les exposer au front (le passe-plat).

use serde::Serialize;
use sysinfo::{Disks, DiskKind, Product, System};

/// Infos qui ne bougent pas (ou presque) : lues une fois à l'ouverture du dashboard.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")] // côté JS on aura `cpuBrand`, pas `cpu_brand`
pub struct SystemOverview {
    pub host_name: Option<String>,
    pub os_name: Option<String>,
    pub os_version: Option<String>,
    pub machine_vendor: Option<String>,
    pub machine_model: Option<String>,
    pub cpu_arch: String,
    pub cpu_brand: String,
    pub physical_cores: Option<usize>,
    pub logical_cores: usize,
    pub total_memory: u64,
    pub total_swap: u64,
    pub uptime_secs: Option<u64>,
    pub volumes: Vec<VolumeInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeInfo {
    pub name: String,
    pub mount_point: String,
    pub file_system: String,
    pub kind: String, // "SSD", "HDD" ou "Inconnu"
    pub total_space: u64,
    pub available_space: u64,
    pub is_removable: bool,
}

/// Infos qui bougent en permanence : interrogées toutes les ~1,5 s par le front.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveStats {
    pub cpu_usage: f32,          // moyenne de tous les cœurs, en %
    pub cpu_per_core: Vec<f32>,  // un % par cœur logique
    pub cpu_frequency_mhz: u64,
    pub used_memory: u64,
    pub total_memory: u64,
    pub used_swap: u64,
    pub total_swap: u64,
}

pub fn overview(sys: &System) -> SystemOverview {
    // `ok()` transforme une erreur en `None` : une info manquante ne doit pas
    // faire planter tout le dashboard, on affichera juste « inconnu ».
    let cpu_brand = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_default();

    SystemOverview {
        host_name: System::host_name().ok(),
        os_name: System::long_os_version().ok(),
        os_version: System::os_version().ok(),
        machine_vendor: Product::vendor_name().ok(),
        machine_model: Product::name().ok(),
        cpu_arch: System::cpu_arch(),
        cpu_brand,
        physical_cores: System::physical_core_count().ok(),
        logical_cores: sys.cpus().len(),
        total_memory: sys.total_memory(),
        total_swap: sys.total_swap(),
        uptime_secs: System::uptime().ok(),
        volumes: volumes(),
    }
}

fn volumes() -> Vec<VolumeInfo> {
    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return Vec::new();
    };
    disks
        .iter()
        .map(|d| VolumeInfo {
            name: d.name().to_string_lossy().into_owned(),
            mount_point: d.mount_point().to_string_lossy().into_owned(),
            file_system: d.file_system().to_string_lossy().into_owned(),
            kind: match d.kind() {
                DiskKind::SSD => "SSD",
                DiskKind::HDD => "HDD",
                _ => "Inconnu",
            }
            .to_string(),
            total_space: d.total_space(),
            available_space: d.available_space(),
            is_removable: d.is_removable(),
        })
        .collect()
}

pub fn live_stats(sys: &mut System) -> LiveStats {
    // Pourquoi on garde le même `System` entre deux appels :
    // l'usage CPU est un *delta* (temps occupé entre la mesure précédente et
    // celle-ci). Un `System` tout neuf n'a pas de mesure précédente, il
    // renverrait toujours 0 %.
    sys.refresh_cpu_usage();
    sys.refresh_cpu_frequency();
    sys.refresh_memory();

    let cpus = sys.cpus();
    LiveStats {
        cpu_usage: sys.global_cpu_usage(),
        cpu_per_core: cpus.iter().map(|c| c.usage()).collect(),
        cpu_frequency_mhz: cpus.first().map(|c| c.frequency()).unwrap_or(0),
        used_memory: sys.used_memory(),
        total_memory: sys.total_memory(),
        used_swap: sys.used_swap(),
        total_swap: sys.total_swap(),
    }
}
