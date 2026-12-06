import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke } from "../lib/ipc";
import { displayCallsign } from "../lib/callsign";

/** Ein eingereihter Unfall-PIREP, dessen Meldung noch nicht beim Recorder ist
 *  (Rust `UnfallWarteschlangeEintrag`). */
export interface UnfallWarteschlangeEintrag {
  pirep_id: string;
  airline_icao: string;
  flight_number: string;
  dpt_airport: string;
  arr_airport: string;
  queued_at: string;
}

/** Abfragetakt; der Warteschlangen-Worker versucht im selben Rhythmus. */
export const UNFALL_WARTESCHLANGE_TAKT_MS = 30_000;

/**
 * „Absturz ist Absturz“, Nachprüfung B1 (Fable-Hinweis): Ein Unfall-Eintrag
 * bleibt in der Warteschlange, bis seine Meldung beim Live-Server ist (E1 „nie
 * verwerfen“). Ohne Live-Zugang kann das dauern. Bisher stand das nur im Log;
 * diese Karte zeigt es dem Piloten auf jedem Reiter, mit dem Ausweg.
 * Verschwindet von selbst, sobald die Meldung zugestellt ist.
 */
export function UnfallWarteschlangeBanner() {
  const { t } = useTranslation();
  const [eintraege, setEintraege] = useState<UnfallWarteschlangeEintrag[]>([]);

  useEffect(() => {
    let aktiv = true;
    const abfragen = async () => {
      try {
        const liste = await invoke<UnfallWarteschlangeEintrag[]>("unfall_warteschlange_offen");
        if (aktiv) setEintraege(Array.isArray(liste) ? liste : []);
      } catch {
        // Abfrage gescheitert: den letzten Stand stehen lassen, nicht
        // fälschlich „alles gemeldet“ zeigen.
      }
    };
    void abfragen();
    const timer = setInterval(() => void abfragen(), UNFALL_WARTESCHLANGE_TAKT_MS);
    return () => {
      aktiv = false;
      clearInterval(timer);
    };
  }, []);

  if (eintraege.length === 0) return null;
  return (
    <>
      {eintraege.map((e) => (
        <section
          key={e.pirep_id}
          className="divert-banner unfall-banner"
          role="alert"
          data-testid="unfall-warteschlange-banner"
        >
          <header className="divert-banner__header">
            <span className="divert-banner__icon" aria-hidden="true">
              ⚠
            </span>
            <h2 className="divert-banner__title">{t("unfall.warteschlange_titel")}</h2>
          </header>
          <p className="divert-banner__body">
            {t("unfall.warteschlange_text", {
              flug: displayCallsign(e.airline_icao, e.flight_number),
              dep: e.dpt_airport,
              arr: e.arr_airport,
            })}
          </p>
          <p className="divert-banner__body">{t("unfall.warteschlange_tipp", { pirep: e.pirep_id })}</p>
        </section>
      ))}
    </>
  );
}
