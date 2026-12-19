import { type CSSProperties, type FormEvent, useEffect, useState } from "react";
import { invoke } from "../lib/ipc";
import { useTranslation } from "react-i18next";
import type { LoginResult, UiError } from "../types";

interface Props {
  initialUrl?: string;
  /** v0.12.1 (Stream B LE6): pre-seeded error — set when a session
   *  restore was blocked by the pilot-status gate, so the form opens
   *  with the status-specific message instead of blank. */
  initialError?: UiError | null;
  onSuccess: (result: LoginResult) => void;
  /** Mehr-Airline: diese Airline vorwählen („Airline hinzufügen“). */
  vorauswahl?: string;
}

const KNOWN_ERROR_CODES = new Set([
  "invalid_url",
  "network",
  "unauthenticated",
  "forbidden",
  "not_found",
  "rate_limited",
  "server",
  "bad_response",
  "keyring",
  "config_path",
  "config_read",
  "config_write",
  "config_parse",
  // v0.12.1 (Stream B) — pilot-status gate
  "pilot_pending",
  "pilot_rejected",
  "pilot_on_leave",
  "pilot_suspended",
  "pilot_state_unknown",
  // Mehr-Airline
  "airline_unbekannt",
  "flight_active",
]);

function errorKey(code: string): string {
  return KNOWN_ERROR_CODES.has(code)
    ? `login.error.${code}`
    : "login.error.unknown";
}

function isUiError(value: unknown): value is UiError {
  return (
    typeof value === "object" &&
    value !== null &&
    "code" in value &&
    "message" in value
  );
}

/** Eine Airline aus der signierten Liste des Kerns (ohne Domain). */
export interface AirlineEintrag {
  kennung: string;
  name: string;
  logo?: string | null;
  farbe?: string | null;
  angemeldet: boolean;
  aktiv: boolean;
}

/** Bis zu so vielen Airlines Kacheln mit Logo, darüber Suche + Liste. */
export const AIRLINES_KACHELN = 4;

export function LoginPage({
  initialUrl: _initialUrl = "",
  initialError = null,
  onSuccess,
  vorauswahl,
}: Props) {
  const { t } = useTranslation();
  const [apiKey, setApiKey] = useState("");
  const [submitting, setSubmitting] = useState(false);
  // v0.12.1 (Stream B LE6): seed with the restore-block error if present.
  const [error, setError] = useState<UiError | null>(initialError);
  // Mehr-Airline: Liste nur mit der Faehigkeit `airlines-1`; ein aelterer
  // Kern kennt den Befehl nicht und meldet sich wie bisher bei GSG an.
  const [airlines, setAirlines] = useState<AirlineEintrag[] | null>(null);
  const [gewaehlt, setGewaehlt] = useState<string | null>(null);
  const [suche, setSuche] = useState("");

  useEffect(() => {
    let weg = false;
    void Promise.resolve(invoke<{ faehigkeiten?: unknown }>("paket_info"))
      .then(async (i) => {
        if (!Array.isArray(i?.faehigkeiten) || !i.faehigkeiten.includes("airlines-1")) return;
        const liste = await invoke<AirlineEintrag[]>("airlines_liste");
        if (weg || !Array.isArray(liste) || liste.length === 0) return;
        setAirlines(liste);
        setGewaehlt(
          (alt) =>
            alt ??
            liste.find((a) => a.kennung === vorauswahl)?.kennung ??
            liste.find((a) => a.aktiv)?.kennung ??
            (liste.length === 1 ? liste[0].kennung : null),
        );
      })
      .catch(() => {
        /* aelterer Kern: Anmeldung wie bisher */
      });
    return () => {
      weg = true;
    };
  }, []);

  const airline = airlines?.find((a) => a.kennung === gewaehlt) ?? null;
  const mitListe = airlines !== null;
  // Ab mehr als AIRLINES_KACHELN Airlines keine Logo-Leiste mehr, sondern
  // Suche + kompakte Liste (Thomas 20.12.2026). Die gewählte bleibt sichtbar.
  const alsListe = (airlines?.length ?? 0) > AIRLINES_KACHELN;
  const s = suche.trim().toLowerCase();
  const sichtbar =
    airlines?.filter(
      (a) =>
        !alsListe ||
        s === "" ||
        a.kennung === gewaehlt ||
        [a.name, a.kennung].some((x) => x.toLowerCase().includes(s)),
    ) ?? [];
  // Für diese Airline liegt schon ein Schlüssel: ohne neue Eingabe wechseln
  // (Prüfung 19.12., B3 — sonst müsste der Pilot ihn erneut einfügen).
  const gespeichert = airline !== null && airline.angemeldet && !airline.aktiv;

  async function mitGespeichertem() {
    if (submitting || !airline) return;
    setSubmitting(true);
    setError(null);
    try {
      await invoke("profil_wechseln", { airline: airline.kennung });
      const result = await invoke<LoginResult | null>("phpvms_load_session");
      if (result) onSuccess(result);
      else setError({ code: "unknown", message: "" });
    } catch (err: unknown) {
      setError(isUiError(err) ? err : { code: "unknown", message: String(err) });
    } finally {
      setSubmitting(false);
    }
  }

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    if (submitting || (mitListe && !airline)) return;
    setSubmitting(true);
    setError(null);
    try {
      const result = await invoke<LoginResult>("phpvms_login", {
        // Der Kern nimmt den Host nur aus der signierten Airline-Liste.
        url: "",
        apiKey: apiKey.trim(),
        ...(airline ? { airline: airline.kennung } : {}),
      });
      onSuccess(result);
    } catch (err: unknown) {
      if (isUiError(err)) {
        setError(err);
      } else {
        setError({ code: "unknown", message: String(err) });
      }
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <section className="login">
      <h2>{airline ? t("login.title_airline", { airline: airline.name }) : mitListe ? t("login.title_wahl") : t("login.title")}</h2>
      <p className="login__description">{mitListe ? t("login.description_wahl") : t("login.description")}</p>

      {mitListe && alsListe && (
        <input
          type="search"
          className="login__airline-suche"
          value={suche}
          placeholder={t("login.airline_suche")}
          aria-label={t("login.airline_suche")}
          onChange={(e) => setSuche(e.target.value)}
          disabled={submitting}
        />
      )}
      {mitListe && (
        <div
          className={`login__airlines${alsListe ? " login__airlines--liste" : ""}`}
          role="radiogroup"
          aria-label={t("login.airline_label")}
        >
          {sichtbar.map((a) => (
            <button
              key={a.kennung}
              type="button"
              role="radio"
              aria-checked={a.kennung === gewaehlt}
              className={`login__airline${a.kennung === gewaehlt ? " login__airline--gewaehlt" : ""}`}
              style={a.farbe ? ({ "--airline-farbe": a.farbe } as CSSProperties) : undefined}
              onClick={() => {
                setGewaehlt(a.kennung);
                setError(null);
              }}
              disabled={submitting}
            >
              {a.logo ? (
                <img className="login__airline-logo" src={a.logo} alt="" />
              ) : (
                <span className="login__airline-schild">{a.name}</span>
              )}
              <span className="login__airline-name">{a.name}</span>
              {a.angemeldet && <span className="login__airline-hinweis">{t("login.airline_gespeichert")}</span>}
            </button>
          ))}
          {sichtbar.length === 0 && <p className="login__airline-hinweis">{t("login.airline_keine")}</p>}
        </div>
      )}

      <form className="login__form" onSubmit={handleSubmit}>
        <label className="field">
          <span className="field__label">{t("login.api_key_label")}</span>
          <input
            type="password"
            autoComplete="off"
            spellCheck={false}
            required={!gespeichert}
            placeholder={t("login.api_key_placeholder")}
            value={apiKey}
            onChange={(e) => setApiKey(e.currentTarget.value)}
            disabled={submitting || (mitListe && !airline)}
          />
        </label>

        {error && (
          <div className="login__error" role="alert">
            {t(errorKey(error.code))}
          </div>
        )}

        <button
          type="submit"
          className="button button--primary"
          disabled={submitting || !apiKey || (mitListe && !airline)}
        >
          {submitting ? t("login.submitting") : t("login.submit")}
        </button>
        {gespeichert && !apiKey && (
          <button type="button" className="button" disabled={submitting} onClick={() => void mitGespeichertem()}>
            {t("login.mit_gespeichertem")}
          </button>
        )}
      </form>
    </section>
  );
}
