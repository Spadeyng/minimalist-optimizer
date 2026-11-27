//! Batterie : charge, état, et surtout usure.
//!
//! L'usure se calcule en comparant deux capacités :
//! - `energy_full_design` : ce que la batterie stockait neuve (en Wh)
//! - `energy_full`        : ce qu'elle stocke aujourd'hui quand elle est « pleine »
//! Santé = energy_full / energy_full_design. Une batterie à 80 % de santé
//! affiche 100 % de charge, mais ce 100 % vaut 80 % de sa capacité d'origine.

use serde::Serialize;
use starship_battery::units::energy::watt_hour;
use starship_battery::units::ratio::percent;
use starship_battery::units::time::minute;
use starship_battery::{Manager, State};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryInfo {
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub technology: String,
    pub state: String,
    pub charge_percent: f32,
    pub health_percent: f32,
    pub energy_full_wh: f32,
    pub energy_full_design_wh: f32,
    pub cycle_count: Option<u32>,
    pub minutes_to_empty: Option<f32>,
    pub minutes_to_full: Option<f32>,
}

/// Renvoie une liste vide sur un PC fixe (pas de batterie), ce n'est pas une erreur.
pub fn batteries() -> Result<Vec<BatteryInfo>, String> {
    let manager = Manager::new().map_err(|e| e.to_string())?;
    let mut out = Vec::new();

    for item in manager.batteries().map_err(|e| e.to_string())? {
        let b = item.map_err(|e| e.to_string())?;
        out.push(BatteryInfo {
            vendor: b.vendor().map(str::to_string),
            model: b.model().map(str::to_string),
            technology: b.technology().to_string(),
            state: match b.state() {
                State::Charging => "En charge",
                State::Discharging => "Sur batterie",
                State::Full => "Pleine",
                State::Empty => "Vide",
                State::Paused => "Charge en pause",
                _ => "Inconnu",
            }
            .to_string(),
            charge_percent: b.state_of_charge().get::<percent>(),
            health_percent: b.state_of_health().get::<percent>(),
            energy_full_wh: b.energy_full().get::<watt_hour>(),
            energy_full_design_wh: b.energy_full_design().get::<watt_hour>(),
            cycle_count: b.cycle_count(),
            minutes_to_empty: b.time_to_empty().map(|t| t.get::<minute>()),
            minutes_to_full: b.time_to_full().map(|t| t.get::<minute>()),
        });
    }
    Ok(out)
}
