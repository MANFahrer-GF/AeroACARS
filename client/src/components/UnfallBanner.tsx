import { useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke } from "../lib/ipc";
import type { ActiveFlightInfo, FlightEndOutcome } from "../types";
import { resolveFlightIdent } from "../lib/callsign";

interface Props {
  activeFlight: ActiveFlightInfo;
  /** Der Unfall-PIREP ist eingereicht — Elternteil zeigt das Erfolgs-Banner
   *  und räumt den Flug weg (gleiche Zusage wie beim Sprung-Banner). */
  onFiledSuccess: (outcome: FlightEndOutcome) => void;
}

/**
 * „Absturz ist Absturz" (Thomas 06.12.2026, Bauliste K11). Anlass Michel
 * LOT 566: Absturz kurz nach dem Start, die App fuhr trotzdem nach
 * „Arrived", bot Weiterfliegen und Verwerfen an, und der Flug verschwand.
 *
 * Ein bestätigter Absturz hat genau einen Ausgang: „Unfall einreichen"
 * (Entscheidungen E1 „nie verwerfen", E2 „nur nach Klick"). Kein Verwerfen,
 * kein Fortsetzen — das Backend verweigert beides ohnehin
 * (`unfall_sperre_pruefen`). Die Schilderung ist freiwillig und steht im
 * PIREP oben unter dem Unfall-Kopf; der Admin fragt bei Bedarf nach (E5).
 *
 * Widerspruch „nur harte Landung" gibt es nur, wenn die App den Unfall aus
 * den Messwerten geschlossen hat. Hat der Simulator den Absturz gemeldet,
 * entscheidet allein der Admin (E5) — der Knopf erscheint dann nicht.
 *
 * Hängt in App.tsx oben, nicht im Cockpit-Reiter: wer auf einem anderen
 * Reiter steht, sähe sonst nichts (gleiche Lehre wie beim Sprung-Banner).
 */
export function UnfallBanner({ activeFlight, onFiledSuccess }: Props) {
  const { t, i18n } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [schilderung, setSchilderung] = useState("");

  if (activeFlight.accident_detected !== true) return null;
  const vomSimulator = activeFlight.accident_kind === "sim_crash";

  const zeit = activeFlight.accident_at
    ? new Date(activeFlight.accident_at).toLocaleTimeString(i18n.language, {
        hour: "2-digit",
        minute: "2-digit",
        timeZone: "UTC",
      }) + " UTC"
    : null;

  const einreichen = async (harteLandung: boolean) => {
    setBusy(true);
    setError(null);
    try {
      // Widerspruch „harte Landung" ist eine normale Abgabe: steht der
      // Flieger auf einem anderen Platz, geht der Divert mit (Pruefer N6),
      // sonst scheiterte sie an `not_at_arrival`, ohne Ausweg.
      const divertPlatz = activeFlight.divert_hint?.actual_icao ?? null;
      const divert =
        harteLandung &&
        divertPlatz &&
        divertPlatz.toUpperCase() !== activeFlight.arr_airport.trim().toUpperCase()
          ? { divertTo: divertPlatz, divertReason: t("unfall.divert_grund") }
          : {};
      await invoke("flight_end", {
        unfallSchilderung: schilderung.trim() || null,
        accidentDecision: harteLandung ? "as_hard_landing" : "as_accident",
        ...divert,
      });
      onFiledSuccess({
        kind: "filed",
        callsign: activeFlight.airline_icao
          ? `${activeFlight.airline_icao} ${resolveFlightIdent(activeFlight.flight_number, activeFlight.callsign)}`
          : resolveFlightIdent(activeFlight.flight_number, activeFlight.callsign),
        dpt: activeFlight.dpt_airport,
        arr: activeFlight.arr_airport,
      });
    } catch (e) {
      const m =
        typeof e === "object" && e !== null && "message" in e
          ? String((e as { message: string }).message)
          : String(e);
      setError(m);
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="divert-banner unfall-banner" role="alert" data-testid="unfall-banner">
      <header className="divert-banner__header">
        <span className="divert-banner__icon" aria-hidden="true">
          ⚠
        </span>
        <h2 className="divert-banner__title">{t("unfall.titel")}</h2>
      </header>
      <p className="divert-banner__body">
        {vomSimulator ? t("unfall.text_sim") : t("unfall.text_heuristik")}
      </p>
      {zeit && <p className="divert-banner__body">{t("unfall.zeit", { zeit })}</p>}
      <label className="sprung-banner__feld">
        <span>{t("unfall.schilderung_label")}</span>
        <textarea
          className="sprung-banner__eingabe"
          rows={3}
          maxLength={500}
          value={schilderung}
          disabled={busy}
          placeholder={t("unfall.schilderung_platzhalter")}
          onChange={(e) => setSchilderung(e.target.value)}
        />
      </label>
      {error && <p className="divert-banner__error">{error}</p>}
      <div className="divert-banner__actions">
        <button
          type="button"
          className="button button--primary"
          disabled={busy}
          onClick={() => void einreichen(false)}
        >
          {busy ? t("unfall.laeuft") : t("unfall.einreichen")}
        </button>
        {!vomSimulator && (
          <button
            type="button"
            className="button button--ghost"
            disabled={busy}
            onClick={() => void einreichen(true)}
          >
            {t("unfall.harte_landung")}
          </button>
        )}
      </div>
    </section>
  );
}
