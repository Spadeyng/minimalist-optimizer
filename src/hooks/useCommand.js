import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/**
 * Appelle une commande Rust et garde le résultat dans l'état React.
 *
 * - interval > 0 : la commande est rappelée en boucle (ex. CPU toutes les 1,5 s)
 * - reload()     : relance manuellement (ex. bouton « Actualiser »)
 *
 * On enchaîne des setTimeout plutôt qu'un setInterval : le prochain appel ne
 * part qu'une fois le précédent terminé. Si une mesure prend plus de temps
 * que l'intervalle, les appels ne s'empilent jamais.
 */
export function useCommand(command, { interval = 0 } = {}) {
  const [state, setState] = useState({ data: null, error: null, loading: true });
  const [nonce, setNonce] = useState(0);

  useEffect(() => {
    let cancelled = false; // évite de mettre à jour un composant démonté
    let timer;

    async function run() {
      setState((s) => ({ ...s, loading: true }));
      try {
        const data = await invoke(command);
        if (!cancelled) setState({ data, error: null, loading: false });
      } catch (err) {
        if (!cancelled) setState((s) => ({ ...s, error: String(err), loading: false }));
      }
      if (!cancelled && interval > 0) timer = setTimeout(run, interval);
    }

    run();
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [command, interval, nonce]);

  const reload = useCallback(() => setNonce((n) => n + 1), []);
  return { ...state, reload };
}
