import { useEffect, useRef, useState } from "react";
import { hierarchy, treemap, treemapSquarify } from "d3-hierarchy";
import { formatBytes } from "../lib/format";

/**
 * Treemap : chaque élément devient un rectangle dont la SURFACE est
 * proportionnelle à sa taille. L'œil compare des surfaces bien plus vite
 * qu'une liste de chiffres.
 *
 * d3-hierarchy ne dessine rien : il calcule seulement les coordonnées
 * (x0, y0, x1, y1) de chaque rectangle. L'algorithme « squarify » découpe
 * l'espace en visant des rectangles proches du carré, plus lisibles que de
 * longues bandes fines. Le dessin, lui, c'est du simple HTML positionné.
 */
export default function Treemap({ entries, onOpen, onReveal }) {
  const ref = useRef(null);
  const [box, setBox] = useState({ width: 0, height: 0 });

  // ResizeObserver : on recalcule la disposition si la fenêtre change de taille.
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const observer = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      setBox({ width: Math.floor(width), height: Math.floor(height) });
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  let leaves = [];
  if (box.width > 0 && entries.length > 0) {
    const root = hierarchy({ children: entries })
      .sum((d) => d.size ?? 0) // la racine n'a pas de taille propre : elle additionne ses enfants
      .sort((a, b) => b.value - a.value);
    treemap().tile(treemapSquarify).size([box.width, box.height]).paddingInner(3).round(true)(root);
    leaves = root.leaves();
  }

  return (
    <div className="treemap" ref={ref}>
      {leaves.map((leaf, i) => {
        const d = leaf.data;
        const w = leaf.x1 - leaf.x0;
        const h = leaf.y1 - leaf.y0;
        const showLabel = w > 64 && h > 30;
        const clickable = d.kind === "dir" || d.kind === "file";
        return (
          <button
            key={d.name}
            className={`treemap__cell kind-${d.kind}`}
            style={{
              left: leaf.x0,
              top: leaf.y0,
              width: w,
              height: h,
              // Les dossiers alternent entre quelques teintes pour bien se distinguer.
              "--hue": d.kind === "dir" ? 220 + (i % 6) * 22 : undefined,
            }}
            title={`${d.name}\n${formatBytes(d.size)}${d.kind === "dir" ? "\nClic : ouvrir le dossier" : d.kind === "file" ? "\nClic : afficher dans l'Explorateur" : ""}`}
            disabled={!clickable}
            onClick={() => (d.kind === "dir" ? onOpen(d.name) : onReveal(d.name))}
          >
            {showLabel && (
              <>
                <span className="treemap__name">{d.name}</span>
                <span className="treemap__size">{formatBytes(d.size)}</span>
              </>
            )}
          </button>
        );
      })}
    </div>
  );
}
