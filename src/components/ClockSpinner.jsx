/**
 * Petite horloge animée : la grande aiguille fait un tour par seconde,
 * la petite un tour toutes les 12 secondes (comme une vraie horloge en accéléré).
 * Les aiguilles tournent autour du centre grâce à `transform-origin` en CSS.
 */
export default function ClockSpinner({ size = 14, label = "En cours" }) {
  return (
    <svg className="clock-spinner" width={size} height={size} viewBox="0 0 16 16" role="status" aria-label={label}>
      <circle cx="8" cy="8" r="6.5" fill="none" stroke="currentColor" strokeWidth="1.5" />
      <line className="clock-spinner__hour" x1="8" y1="8" x2="8" y2="5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
      <line className="clock-spinner__minute" x1="8" y1="8" x2="8" y2="3.5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
    </svg>
  );
}
