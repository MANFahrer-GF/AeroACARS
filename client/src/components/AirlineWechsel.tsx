import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke } from "../lib/ipc";
import type { AirlineEintrag } from "./LoginPage";

interface Props {
  /** Ein Flug läuft: Wechseln ist gesperrt (E4), der Kern lehnt ohnehin ab. */
  flugLaeuft: boolean;
  /** Nach erfolgreichem Wechsel: lokale Sitzung aufräumen und die Sitzung
   *  des neuen Profils laden (oder die Anmeldung zeigen). */
  nachWechsel: () => void | Promise<void>;
  /** Airline ohne gespeicherten Schlüssel: erst anmelden, dann wechseln —
   *  die bisherige Sitzung bleibt bis dahin bestehen (Prüfung 19.12., B3). */
  hinzufuegen: (kennung: string) => void;
}

/**
 * Mehr-Airline (E4): Airline wechseln oder hinzufügen. Oben die aktive
 * Airline mit Logo, darunter eine Klappliste für alle anderen (angemeldet /
 * noch nicht angemeldet), damit die Fläche bei vielen Airlines nicht wächst. Nur mit der Fähigkeit
 * `airlines-1` und mindestens zwei Airlines in der signierten Liste; ein
 * älterer Kern zeigt nichts.
 */
export function AirlineWechsel({ flugLaeuft, nachWechsel, hinzufuegen }: Props) {
  const { t } = useTranslation();
  const [airlines, setAirlines] = useState<AirlineEintrag[] | null>(null);
  const [laeuft, setLaeuft] = useState(false);
  const [fehler, setFehler] = useState<string | null>(null);
  const [wahl, setWahl] = useState("");

  useEffect(() => {
    let weg = false;
    void Promise.resolve(invoke<{ faehigkeiten?: unknown }>("paket_info"))
      .then(async (i) => {
        if (!Array.isArray(i?.faehigkeiten) || !i.faehigkeiten.includes("airlines-1")) return;
        const liste = await invoke<AirlineEintrag[]>("airlines_liste");
        if (!weg && Array.isArray(liste)) setAirlines(liste);
      })
      .catch(() => {
        /* aelterer Kern: kein Wechsel */
      });
    return () => {
      weg = true;
    };
  }, []);

  if (!airlines || airlines.length < 2) return null;

  async function wechseln(kennung: string) {
    if (laeuft || flugLaeuft) return;
    setLaeuft(true);
    setFehler(null);
    try {
      await invoke("profil_wechseln", { airline: kennung });
    } catch (e) {
      const code = e && typeof e === "object" && "code" in e ? String((e as { code: unknown }).code) : "";
      setFehler(code === "flight_active" ? "login.error.flight_active" : code === "airline_unbekannt" ? "login.error.airline_unbekannt" : "login.error.unknown");
      setLaeuft(false);
      return;
    }
    await nachWechsel();
  }

  const aktiv = airlines.find((a) => a.aktiv) ?? null;
  const andere = airlines.filter((a) => !a.aktiv);
  const angemeldete = andere.filter((a) => a.angemeldet);
  const neue = andere.filter((a) => !a.angemeldet);
  const gewaehlt = andere.find((a) => a.kennung === wahl) ?? null;
  const gesperrt = laeuft || flugLaeuft;

  return (
    <div className="settings__section airline-wechsel">
      <h3>{t("settings.airline.title")}</h3>
      <p className="settings__row-hint">{flugLaeuft ? t("settings.airline.gesperrt") : t("settings.airline.hint")}</p>
      {aktiv && (
        <div className="airline-wechsel__aktiv" aria-current="true">
          {aktiv.logo ? (
            <img className="airline-wechsel__logo" src={aktiv.logo} alt="" />
          ) : (
            <span className="airline-wechsel__punkt" style={aktiv.farbe ? { background: aktiv.farbe } : undefined} aria-hidden="true" />
          )}
          <span className="airline-wechsel__name">{aktiv.name}</span>
          <span className="airline-wechsel__stand">{t("settings.airline.aktiv")}</span>
        </div>
      )}
      {/* Eine Klappliste statt einer Zeile je Airline: bleibt bei zehn oder fünfzig Airlines gleich groß. */}
      <div className="airline-wechsel__wahl">
        <label className="airline-wechsel__label" htmlFor="airline-wechsel-wahl">
          {t("settings.airline.andere")}
        </label>
        <div className="airline-wechsel__zeile">
          <select
            id="airline-wechsel-wahl"
            className="airline-wechsel__select"
            value={wahl}
            disabled={gesperrt}
            onChange={(e) => setWahl(e.target.value)}
          >
            <option value="">{t("settings.airline.auswaehlen")}</option>
            {angemeldete.length > 0 && (
              <optgroup label={t("settings.airline.gruppe_angemeldet")}>
                {angemeldete.map((a) => (
                  <option key={a.kennung} value={a.kennung}>
                    {a.name}
                  </option>
                ))}
              </optgroup>
            )}
            {neue.length > 0 && (
              <optgroup label={t("settings.airline.gruppe_neu")}>
                {neue.map((a) => (
                  <option key={a.kennung} value={a.kennung}>
                    {a.name}
                  </option>
                ))}
              </optgroup>
            )}
          </select>
          <button
            type="button"
            className="button button--primary"
            disabled={!gewaehlt || gesperrt}
            onClick={() => {
              if (!gewaehlt) return;
              if (gewaehlt.angemeldet) void wechseln(gewaehlt.kennung);
              else hinzufuegen(gewaehlt.kennung);
            }}
          >
            {gewaehlt && !gewaehlt.angemeldet ? t("settings.airline.hinzufuegen") : t("settings.airline.wechseln")}
          </button>
        </div>
        {gewaehlt && !gewaehlt.angemeldet && <p className="settings__row-hint">{t("settings.airline.neu_hinweis")}</p>}
      </div>
      {fehler && (
        <div className="login__error" role="alert">
          {t(fehler)}
        </div>
      )}
    </div>
  );
}
