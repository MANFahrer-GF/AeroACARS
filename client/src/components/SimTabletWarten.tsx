// Sim-Tablet: Warteseite statt PIN-Seite.
//
// Das Tablet im Simulator meldet sich ohne PIN an (`/api/sim-auth`, siehe
// `remote/sim_tablet.rs`). Diese Seite erscheint nur, wenn das nicht klappt —
// meist, weil AeroACARS gerade neu startet. Sie versucht es alle 3 s erneut,
// ohne dass jemand im Sim tippen oder klicken muss.

import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { simTabletAnmelden } from "../lib/ipc";

/** Abstand der neuen Versuche. */
export const SIM_TABLET_WIEDERHOLUNG_MS = 3000;

interface Props {
  onAuthenticated: () => void;
}

export function SimTabletWarten({ onAuthenticated }: Props) {
  const { t } = useTranslation();
  // Rückruf über eine Referenz: ein neuer Rückruf bei jedem Zeichnen der
  // Eltern soll die Versuchsschleife nicht neu starten.
  const fertig = useRef(onAuthenticated);
  fertig.current = onAuthenticated;

  useEffect(() => {
    let aus = false;
    let wecker: ReturnType<typeof setTimeout> | undefined;
    const versuch = () => {
      void simTabletAnmelden().then((ok) => {
        if (aus) return;
        if (ok) fertig.current();
        else wecker = setTimeout(versuch, SIM_TABLET_WIEDERHOLUNG_MS);
      });
    };
    versuch();
    return () => {
      aus = true;
      if (wecker !== undefined) clearTimeout(wecker);
    };
  }, []);

  return (
    <div className="remote-pin-gate">
      <div className="remote-pin-gate__card">
        <h1 className="remote-pin-gate__title">{t("remote.simTablet.title")}</h1>
        <p className="remote-pin-gate__subtitle">{t("remote.simTablet.waiting")}</p>
      </div>
    </div>
  );
}
