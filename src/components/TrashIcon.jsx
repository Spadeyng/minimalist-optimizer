/**
 * Poubelle dont le couvercle s'ouvre au survol du bouton qui la contient.
 * Le couvercle (anse + trait) est un groupe à part : en CSS, on le fait
 * pivoter autour de sa charnière, à son extrémité droite.
 */
export default function TrashIcon({ size = 16 }) {
  return (
    <svg
      className="trash-icon"
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <g className="trash-icon__lid">
        <path d="M2.5 4.5h11" />
        <path d="M6 4.5V3a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v1.5" />
      </g>
      <path d="M3.75 4.5l.7 8.6a1 1 0 0 0 1 .9h5.1a1 1 0 0 0 1-.9l.7-8.6" />
      <path d="M6.5 7v4.5M9.5 7v4.5" />
    </svg>
  );
}
