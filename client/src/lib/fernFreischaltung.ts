// Freischaltung der Fernoberflaeche (LAN-Tablet, Sim-Tablet) beim Start und
// nach einem 401. Aus `main.tsx` herausgezogen, damit der Ablauf selbst
// getestet ist und nicht nur seine Hilfsfunktionen (Pruefer 09.12.2026).
import { useEffect, useState } from "react";
import {
  consumePinFromUrl,
  gespeicherterTokenGilt,
  hasRemoteToken,
  isTauri,
  istSimTablet,
  onReauthNeeded,
  simTabletAnmelden,
} from "./ipc";

export interface FernFreischaltung {
  /** Darf die App gezeigt werden? (Tauri: immer.) */
  unlocked: boolean;
  /** Noch beim Anmelden — nichts zeigen, sonst blitzt die PIN-Seite auf. */
  bootstrapping: boolean;
  setUnlocked: (an: boolean) => void;
}

export function useFernFreischaltung(): FernFreischaltung {
  // Tauri: nie gesperrt. Browser: gesperrt bis ein gueltiger Token da ist.
  const [unlocked, setUnlocked] = useState(() => isTauri || gespeicherterTokenGilt());
  const [bootstrapping, setBootstrapping] = useState(() => !isTauri && !gespeicherterTokenGilt());

  useEffect(() => {
    if (isTauri) return;
    let cancelled = false;
    // 401-Handler: zurueck ins Gate. Sim-Tablet: still neu anmelden (der
    // Token gilt nur fuer einen Lauf von AeroACARS), erst bei Fehlschlag
    // die Warteseite.
    const off = onReauthNeeded(() => {
      if (cancelled) return;
      if (istSimTablet()) {
        void simTabletAnmelden().then((ok) => {
          if (!cancelled && !ok) setUnlocked(false);
        });
        return;
      }
      setUnlocked(false);
    });
    // QR-Auto-Auth (no-op ohne `?pin=`); am Sim-Tablet ohne PIN. Dort zaehlt
    // nur ein eben geholter Token (ein alter aus dem letzten Lauf liegt evtl.
    // noch im Speicher, gilt aber nicht mehr).
    if (!gespeicherterTokenGilt()) {
      const anmeldung = istSimTablet()
        ? simTabletAnmelden()
        : consumePinFromUrl().then(() => hasRemoteToken());
      void anmeldung
        .then((ok) => {
          if (!cancelled && ok) setUnlocked(true);
        })
        .finally(() => {
          if (!cancelled) setBootstrapping(false);
        });
    } else {
      setBootstrapping(false);
    }
    return () => {
      cancelled = true;
      off();
    };
  }, []);

  return { unlocked, bootstrapping, setUnlocked };
}
