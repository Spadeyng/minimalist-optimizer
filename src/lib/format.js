// Petites fonctions de mise en forme, réutilisées dans tous les écrans.

const nf1 = new Intl.NumberFormat("fr-FR", { maximumFractionDigits: 1 });
const nf0 = new Intl.NumberFormat("fr-FR", { maximumFractionDigits: 0 });

// Base 1024, comme l'Explorateur Windows : un disque vendu « 512 Go »
// (base 1000) apparaît donc vers 476 Go ici, c'est normal.
const UNITS = ["o", "Ko", "Mo", "Go", "To"];

export function formatBytes(bytes) {
  if (bytes == null) return "n/d";
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${nf1.format(value)} ${UNITS[unit]}`;
}

export function formatPercent(value) {
  if (value == null || Number.isNaN(value)) return "n/d";
  return `${nf0.format(value)} %`;
}

export function formatNumber(value, digits = 0) {
  if (value == null) return "n/d";
  return new Intl.NumberFormat("fr-FR", { maximumFractionDigits: digits }).format(value);
}

export function formatDuration(totalSeconds) {
  if (totalSeconds == null) return "n/d";
  const days = Math.floor(totalSeconds / 86400);
  const hours = Math.floor((totalSeconds % 86400) / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  if (days > 0) return `${days} j ${hours} h`;
  if (hours > 0) return `${hours} h ${minutes} min`;
  return `${minutes} min`;
}

export function percentOf(part, total) {
  if (!total) return 0;
  return (part / total) * 100;
}

/**
 * Donne une « tonalité » (ok / warn / danger) à une valeur, pour colorer
 * jauges et badges de façon cohérente partout dans l'app.
 * - higherIsWorse = true  : ex. usage CPU, disque plein (plus c'est haut, pire c'est)
 * - higherIsWorse = false : ex. santé batterie (plus c'est haut, mieux c'est)
 */
export function toneFor(value, { warn, danger, higherIsWorse = true }) {
  if (value == null) return "neutral";
  if (higherIsWorse) {
    if (value >= danger) return "danger";
    if (value >= warn) return "warn";
    return "ok";
  }
  if (value <= danger) return "danger";
  if (value <= warn) return "warn";
  return "ok";
}
