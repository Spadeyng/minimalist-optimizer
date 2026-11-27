export default function Badge({ tone = "neutral", children }) {
  return <span className={`badge tone-${tone}`}>{children}</span>;
}
