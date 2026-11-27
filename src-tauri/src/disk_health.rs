//! Santé des disques physiques (SMART), via PowerShell.
//!
//! Pourquoi PowerShell plutôt qu'une bibliothèque Rust : Windows expose déjà
//! ces infos proprement avec `Get-PhysicalDisk` et `Get-StorageReliabilityCounter`.
//! Les relire nous-mêmes en parlant directement au pilote serait beaucoup plus
//! complexe pour le même résultat.
//!
//! Limite importante : `Get-StorageReliabilityCounter` (usure, température,
//! heures d'utilisation) demande les droits administrateur. Sans eux, on a
//! quand même le nom, le type et l'état de santé global du disque.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskHealthReport {
    pub is_admin: bool,
    pub disks: Vec<PhysicalDiskHealth>,
}

// Les champs en Option arrivent à `null` quand l'info est indisponible
// (pas admin, ou le disque ne la remonte pas).
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicalDiskHealth {
    pub name: Option<String>,
    pub media_type: Option<String>,   // "SSD", "HDD", "Unspecified"
    pub bus_type: Option<String>,     // "NVMe", "SATA", "USB"...
    pub health_status: Option<String>, // "Healthy", "Warning", "Unhealthy"
    pub size: Option<u64>,
    pub wear: Option<u8>,              // % d'usure consommée (0 = neuf)
    pub temperature: Option<u16>,      // °C
    pub temperature_max: Option<u16>,
    pub power_on_hours: Option<u32>,
    pub read_errors_total: Option<u64>,
    pub write_errors_total: Option<u64>,
}

/// Script exécuté par PowerShell. Il construit un objet propre puis le
/// convertit en JSON, que Rust lit avec serde.
#[cfg(windows)]
const SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$id = [Security.Principal.WindowsIdentity]::GetCurrent()
$isAdmin = ([Security.Principal.WindowsPrincipal]$id).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$disks = Get-PhysicalDisk | ForEach-Object {
  $r = $_ | Get-StorageReliabilityCounter
  [PSCustomObject]@{
    name             = $_.FriendlyName
    mediaType        = [string]$_.MediaType
    busType          = [string]$_.BusType
    healthStatus     = [string]$_.HealthStatus
    size             = $_.Size
    wear             = $r.Wear
    temperature      = $r.Temperature
    temperatureMax   = $r.TemperatureMax
    powerOnHours     = $r.PowerOnHours
    readErrorsTotal  = $r.ReadErrorsTotal
    writeErrorsTotal = $r.WriteErrorsTotal
  }
}
# @(...) force un tableau JSON même s'il n'y a qu'un seul disque
# (sinon PowerShell renverrait un objet seul, et serde attendrait une liste).
$report = [PSCustomObject]@{ isAdmin = $isAdmin; disks = @($disks | Where-Object { $_ }) }
ConvertTo-Json -InputObject $report -Depth 4 -Compress
"#;

#[cfg(windows)]
pub fn report() -> Result<DiskHealthReport, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    // Empêche une fenêtre de console noire de clignoter à chaque appel.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Impossible de lancer PowerShell : {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let json = stdout.trim();
    if json.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("PowerShell n'a rien renvoyé. {stderr}"));
    }
    serde_json::from_str(json).map_err(|e| format!("JSON illisible : {e}"))
}

#[cfg(not(windows))]
pub fn report() -> Result<DiskHealthReport, String> {
    Err("La santé des disques n'est disponible que sur Windows.".into())
}
