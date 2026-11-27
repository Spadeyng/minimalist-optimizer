/**
 * Jauge circulaire en SVG.
 * Le principe : un cercle dont le contour est « en pointillés » avec un seul
 * long trait. strokeDasharray = périmètre, et strokeDashoffset décale ce
 * trait pour n'en laisser apparaître qu'une fraction (= la valeur).
 */
export default function RingGauge({ value = 0, size = 132, stroke = 12, tone = "neutral", label, sublabel }) {
  const radius = (size - stroke) / 2;
  const circumference = 2 * Math.PI * radius;
  const clamped = Math.min(Math.max(value, 0), 100);
  const offset = circumference * (1 - clamped / 100);

  return (
    <div className="ring" style={{ width: size, height: size }}>
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`}>
        <circle className="ring__track" cx={size / 2} cy={size / 2} r={radius} strokeWidth={stroke} />
        <circle
          className={`ring__value tone-${tone}`}
          cx={size / 2}
          cy={size / 2}
          r={radius}
          strokeWidth={stroke}
          strokeDasharray={circumference}
          strokeDashoffset={offset}
          // -90° : le remplissage démarre en haut, comme une horloge
          transform={`rotate(-90 ${size / 2} ${size / 2})`}
        />
      </svg>
      <div className="ring__center">
        <span className="ring__label">{label}</span>
        {sublabel && <span className="ring__sublabel">{sublabel}</span>}
      </div>
    </div>
  );
}
