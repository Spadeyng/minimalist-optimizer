// Interrupteur on/off. C'est une vraie case à cocher (accessible au clavier
// et aux lecteurs d'écran), simplement habillée en CSS.
export default function Toggle({ checked, onChange, disabled, label }) {
  return (
    <label className={`toggle ${disabled ? "is-disabled" : ""}`} title={label}>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
        aria-label={label}
      />
      <span className="toggle__track">
        <span className="toggle__thumb" />
      </span>
    </label>
  );
}
