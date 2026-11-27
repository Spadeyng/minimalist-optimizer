// Liste « libellé : valeur » alignée, pour les infos textuelles.
export default function StatList({ items }) {
  return (
    <dl className="stats">
      {items.map(([label, value]) => (
        <div className="stats__row" key={label}>
          <dt>{label}</dt>
          <dd>{value ?? "n/d"}</dd>
        </div>
      ))}
    </dl>
  );
}
