import { useEffect, useState } from "react";
import { zustandLesen } from "./kabinenansagen";

/**
 * Hat die Airline der Sitzung die Kabine NICHT gebucht (Partner ohne
 * Freigabe)? Dann gibt es keinen Kabinen-Reiter; der Kern spielt auch keine
 * Musik und keine Reaktionen (Thomas 19.12.2026). Je Sitzung neu gelesen
 * (Airline-Wechsel = neue Sitzung). Im Zweifel (Fehler, keine Sitzung) false:
 * der Reiter folgt dann wie bisher dem Schalter.
 */
export function useKabineNichtGebucht(sitzung: unknown, aktiv: boolean): boolean {
  const [nichtGebucht, setNichtGebucht] = useState(false);
  useEffect(() => {
    // Neue Sitzung (auch nur aufgefrischt, z. B. nach Flugende): alten Wert
    // behalten, bis die Antwort da ist, damit der Reiter nicht kurz aufblitzt.
    if (!aktiv || !sitzung) {
      setNichtGebucht(false);
      return;
    }
    let weg = false;
    void Promise.resolve(zustandLesen())
      .then((z) => { if (!weg) setNichtGebucht(!!z?.nicht_freigeschaltet); })
      .catch(() => undefined);
    return () => { weg = true; };
  }, [sitzung, aktiv]);
  return nichtGebucht;
}
