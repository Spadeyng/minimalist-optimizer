export default function Card({ title, subtitle, action, className = "", children }) {
  return (
    <section className={`card ${className}`}>
      <header className="card__header">
        <div>
          <h2 className="card__title">{title}</h2>
          {subtitle && <p className="card__subtitle">{subtitle}</p>}
        </div>
        {action}
      </header>
      <div className="card__body">{children}</div>
    </section>
  );
}
