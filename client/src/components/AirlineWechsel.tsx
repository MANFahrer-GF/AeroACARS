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
 * Mehr-Airline (E4): Airline wechseln oder hinzufügen. Nur mit der Fähigkeit
 * `airlines-1` und mindestens zwei Airlines in der signierten Liste; ein
 * älterer Kern zeigt nichts.
 */
export function AirlineWechsel({ flugLaeuft, nachWechsel, hinzufuegen }: Props) {
  const { t } = useTranslation();
  const [airlines, setAirlines] = useState<AirlineEintrag[] | null>(null);
  const [laeuft, setLaeuft] = useState(false);
  const [fehler, setFehler] = useState<string | null>(null);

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

  return (
    <div className="settings__section airline-wechsel">
      <h3>{t("settings.airline.title")}</h3>
      <p className="settings__row-hint">{flugLaeuft ? t("settings.airline.gesperrt") : t("settings.airline.hint")}</p>
      <div className="airline-wechsel__liste">
        {airlines.map((a) => (
          <button
            key={a.kennung}
            type="button"
            className={`airline-wechsel__eintrag${a.aktiv ? " airline-wechsel__eintrag--aktiv" : ""}`}
            disabled={a.aktiv || laeuft || flugLaeuft}
            aria-current={a.aktiv ? "true" : undefined}
            onClick={() => (a.angemeldet ? void wechseln(a.kennung) : hinzufuegen(a.kennung))}
          >
            <span className="airline-wechsel__punkt" style={a.farbe ? { background: a.farbe } : undefined} aria-hidden="true" />
            <span className="airline-wechsel__name">{a.name}</span>
            <span className="airline-wechsel__stand">
              {a.aktiv ? t("settings.airline.aktiv") : a.angemeldet ? t("settings.airline.wechseln") : t("settings.airline.hinzufuegen")}
            </span>
          </button>
        ))}
      </div>
      {fehler && (
        <div className="login__error" role="alert">
          {t(fehler)}
        </div>
      )}
    </div>
  );
}
