export default function UsageBar({ label, detail, percent = 0, tone = "neutral", compact = false }) {
  const clamped = Math.min(Math.max(percent, 0), 100);
  return (
    <div className={`usage ${compact ? "usage--compact" : ""}`}>
      {(label || detail) && (
        <div className="usage__head">
          <span className="usage__label">{label}</span>
          <span className="usage__detail">{detail}</span>
        </div>
      )}
      <div className="usage__track">
        <div className={`usage__fill tone-${tone}`} style={{ width: `${clamped}%` }} />
      </div>
    </div>
  );
}
