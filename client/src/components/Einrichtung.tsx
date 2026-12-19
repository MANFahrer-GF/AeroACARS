import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke, isTauri } from "../lib/ipc";
import { syncedSet, syncedRemove } from "../lib/syncedStorage";
import { consentIsUnset, getConsent, setConsent } from "../lib/sentry";
import { setLanguage, SUPPORTED_LANGUAGES, LANGUAGE_LABELS, type SupportedLanguage } from "../i18n";
import type { LoginResult, SimKind, UiError } from "../types";
import { LoginPage } from "./LoginPage";
import { KabinenSettingsPanel } from "./KabinenSettingsPanel";
import { VatsimEinstellungen } from "./vatsim/VatsimEinstellungen";
import { HoppieSettingsPanel } from "./HoppieSettingsPanel";
import { DiscordRpcPanel } from "./DiscordRpcPanel";

/** Gesetzt, sobald die Einrichtung einmal durchlaufen ist (oder eine
 *  vorhandene Sitzung still übernommen wurde, E2). */
export const EINRICHTUNG_KEY = "aeroacars.einrichtung";

export function einrichtungErledigt(): boolean {
  try {
    return localStorage.getItem(EINRICHTUNG_KEY) === "1";
  } catch {
    return true;
  }
}

export function einrichtungAbhaken(): void {
  try {
    localStorage.setItem(EINRICHTUNG_KEY, "1");
  } catch {
    /* noop */
  }
}

/**
 * Mehr-Airline (E2): Nach dem Laden der gespeicherten Sitzung beim Start.
 * Eine vorhandene (auch abgewiesene) Sitzung wird still übernommen; den
 * Assistenten sieht nur eine Neuinstallation. `neuinstallation` meldet der
 * Kern (Spuren im Datenordner vor dem ersten Schreiben); `false` heißt: ein
 * abgemeldeter Bestandspilot (Prüfung 19.12., B4). `null` = unbekannt
 * (älterer Kern), dann entscheidet der eigene Merker.
 */
export function einrichtungNachStart(
  ergebnis: "sitzung" | "keine" | "fehler",
  neuinstallation: boolean | null = null,
): "sprache" | null {
  if (ergebnis !== "keine" || neuinstallation === false) {
    einrichtungAbhaken();
    return null;
  }
  return einrichtungErledigt() ? null : "sprache";
}

/** Meldung des Kerns aus `paket_info` (fehlt bei älteren Kernen). */
export async function neuinstallationLaut(info: () => Promise<unknown>): Promise<boolean | null> {
  try {
    const i = (await info()) as { neuinstallation?: unknown } | null;
    return typeof i?.neuinstallation === "boolean" ? i.neuinstallation : null;
  } catch {
    return null;
  }
}

export const SCHRITTE = ["sprache", "anmeldung", "simulator", "kabine", "planung", "extras", "fertig"] as const;
export type Schritt = (typeof SCHRITTE)[number];

const SIMS: SimKind[] = ["msfs2024", "msfs2020", "xplane11", "xplane12", "off"];

interface Props {
  /** Bereits angemeldet (Assistent per Knopf geöffnet): Schritt Anmeldung
   *  zeigt nur, mit welchem Konto es weitergeht. */
  sitzung: LoginResult | null;
  startSchritt?: Schritt;
  initialError?: UiError | null;
  onAngemeldet: (s: LoginResult) => void;
  onFertig: () => void;
  /** „Airline hinzufügen“: Anmeldung bei dieser Airline, auch wenn schon
   *  eine Sitzung (der bisherigen Airline) besteht. Die bisherige bleibt,
   *  bis die neue Anmeldung gelingt (Prüfung 19.12., B3). */
  neueAirline?: string;
  /** Nicht bei der Erstinstallation: der Assistent lässt sich schließen. */
  abbrechbar?: boolean;
}

/**
 * Einrichtungs-Assistent (Design-Canvas „AeroACARS Einrichtung“): Sprache,
 * Airline + Anmeldung, Simulator, Kabinenansagen, Flugplanung & Netzwerk,
 * Extras, Prüfen. Er nutzt die vorhandenen Einstellungs-Bausteine, damit
 * jede Wahl genau dort landet, wo sie auch später in den Einstellungen steht.
 */
export function Einrichtung({
  sitzung,
  startSchritt = "sprache",
  initialError,
  onAngemeldet,
  onFertig,
  neueAirline,
  abbrechbar = false,
}: Props) {
  const { t, i18n } = useTranslation();
  const [schritt, setSchritt] = useState<Schritt>(startSchritt);
  const [sim, setSim] = useState<SimKind | "auto" | null>(null);
  const [simbrief, setSimbrief] = useState(() => localStorage.getItem("simbrief_username") ?? "");
  const [simbriefTest, setSimbriefTest] = useState<{ ton: "ok" | "fehler" | "laeuft"; text: string } | null>(null);
  // Anonyme Fehlerberichte: früher ein Banner über der App, jetzt eine
  // Frage hier (Thomas 20.12.2026). `null` = noch nicht entschieden.
  const [fehlerberichte, setFehlerberichte] = useState<boolean | null>(() => (consentIsUnset() ? null : getConsent()));
  const nr = SCHRITTE.indexOf(schritt);
  // Bei „Airline hinzufügen“ zählt erst die Anmeldung bei der neuen Airline.
  const [neuAngemeldet, setNeuAngemeldet] = useState(false);
  const anmeldungOffen = !sitzung || (neueAirline !== undefined && !neuAngemeldet);
  // Ohne Sitzung geht es nach der Anmeldung nicht weiter; die Frage nach
  // den Fehlerberichten braucht eine Antwort (Ja und Nein gleichwertig).
  const weiterGesperrt = (schritt === "anmeldung" && anmeldungOffen) || (schritt === "extras" && fehlerberichte === null);

  useEffect(() => {
    if (!isTauri) return;
    let weg = false;
    void Promise.resolve(invoke<{ automatisch: boolean; kind: string }>("sim_get_auswahl"))
      .then((a) => {
        if (!weg && a) setSim(a.automatisch ? "auto" : (a.kind as SimKind));
      })
      .catch(() => undefined);
    return () => {
      weg = true;
    };
  }, []);

  function weiter() {
    if (weiterGesperrt) return;
    if (schritt === "planung") simbriefSpeichern();
    if (nr < SCHRITTE.length - 1) setSchritt(SCHRITTE[nr + 1]);
  }

  function zurueck() {
    if (nr > 0) setSchritt(SCHRITTE[nr - 1]);
  }

  async function simWaehlen(next: SimKind | "auto") {
    setSim(next);
    try {
      await invoke("sim_set_kind", { kind: next });
    } catch {
      /* wie in den Einstellungen: die Anzeige folgt dem Wächter */
    }
  }

  function simbriefSpeichern() {
    const u = simbrief.trim();
    if (u) syncedSet("simbrief_username", u);
    else syncedRemove("simbrief_username");
    void Promise.resolve(
      invoke("set_simbrief_settings", { username: u || null, userId: localStorage.getItem("simbrief_user_id") || null }),
    ).catch(() => null);
  }

  async function simbriefPruefen() {
    const u = simbrief.trim();
    if (!u || simbriefTest?.ton === "laeuft") return;
    setSimbriefTest({ ton: "laeuft", text: t("einrichtung.simbrief_prueft") });
    try {
      const r = await invoke<{ ok: boolean; origin?: string; destination?: string; callsign?: string; error_code?: string }>(
        "verify_simbrief_identifier",
        { username: u, userId: null },
      );
      setSimbriefTest(
        r.ok
          ? {
              ton: "ok",
              text: t("settings.simbrief.verify_ok", {
                origin: r.origin ?? "—",
                destination: r.destination ?? "—",
                callsign: r.callsign ?? "—",
              }),
            }
          : { ton: "fehler", text: t(`settings.simbrief.verify_err_${r.error_code ?? "unknown"}`) },
      );
    } catch {
      setSimbriefTest({ ton: "fehler", text: t("settings.simbrief.verify_err_unknown") });
    }
  }

  function fehlerberichteWaehlen(an: boolean) {
    setFehlerberichte(an);
    // Wie in den Einstellungen: gemerkt wird erst, wenn der Kern die Wahl übernommen hat.
    void Promise.resolve(invoke("error_reporting_set_consent", { enabled: an }))
      .then(() => setConsent(an))
      .catch(() => undefined);
  }

  function fertig() {
    einrichtungAbhaken();
    onFertig();
  }

  const sprache = (SUPPORTED_LANGUAGES as readonly string[]).includes(i18n.language)
    ? (i18n.language as SupportedLanguage)
    : "en";

  return (
    <div className="einrichtung" role="dialog" aria-modal="true" aria-labelledby="einrichtung-titel">
      <div className="einrichtung__karte">
        <ol className="einrichtung__schritte" aria-label={t("einrichtung.fortschritt")}>
          {SCHRITTE.map((s, i) => (
            <li
              key={s}
              className={`einrichtung__punkt${i === nr ? " einrichtung__punkt--aktiv" : ""}${i < nr ? " einrichtung__punkt--erledigt" : ""}`}
              aria-current={i === nr ? "step" : undefined}
            >
              <span className="einrichtung__nr">{i + 1}</span>
              <span className="einrichtung__name">{t(`einrichtung.schritt.${s}`)}</span>
            </li>
          ))}
        </ol>

        <div className="einrichtung__inhalt">
          <h2 id="einrichtung-titel">{t(`einrichtung.titel.${schritt}`)}</h2>
          {schritt !== "anmeldung" && <p className="einrichtung__text">{t(`einrichtung.text.${schritt}`)}</p>}

          {schritt === "sprache" && (
            <div className="einrichtung__wahl" role="radiogroup" aria-label={t("einrichtung.schritt.sprache")}>
              {SUPPORTED_LANGUAGES.map((l) => (
                <button
                  key={l}
                  type="button"
                  role="radio"
                  aria-checked={sprache === l}
                  className={`einrichtung__option${sprache === l ? " einrichtung__option--gewaehlt" : ""}`}
                  onClick={() => setLanguage(l)}
                >
                  {LANGUAGE_LABELS[l]}
                </button>
              ))}
            </div>
          )}

          {schritt === "anmeldung" &&
            (sitzung && !anmeldungOffen ? (
              <p className="einrichtung__text">
                {t("einrichtung.angemeldet", {
                  name: sitzung.profile.name,
                  airline: sitzung.profile.airline?.name ?? "",
                })}
              </p>
            ) : (
              <LoginPage
                initialError={initialError}
                vorauswahl={neueAirline}
                onSuccess={(s) => {
                  setNeuAngemeldet(true);
                  onAngemeldet(s);
                }}
              />
            ))}

          {schritt === "simulator" && (
            <div className="einrichtung__wahl" role="radiogroup" aria-label={t("einrichtung.schritt.simulator")}>
              {(["auto", ...SIMS] as const).map((k) => (
                <button
                  key={k}
                  type="button"
                  role="radio"
                  aria-checked={sim === k}
                  disabled={!isTauri}
                  className={`einrichtung__option${sim === k ? " einrichtung__option--gewaehlt" : ""}`}
                  onClick={() => void simWaehlen(k)}
                >
                  {t(`sim.kinds.${k}`)}
                </button>
              ))}
            </div>
          )}

          {schritt === "kabine" && (isTauri ? <KabinenSettingsPanel /> : null)}

          {schritt === "planung" && (
            <>
              <label className="settings__field">
                <span className="settings__field-label">{t("einrichtung.simbrief_label")}</span>
                <input
                  type="text"
                  value={simbrief}
                  autoComplete="off"
                  onChange={(e) => {
                    setSimbrief(e.target.value);
                    setSimbriefTest(null);
                  }}
                  onBlur={simbriefSpeichern}
                />
              </label>
              <div className="einrichtung__pruefen">
                <button
                  type="button"
                  className="button"
                  onClick={() => void simbriefPruefen()}
                  disabled={!simbrief.trim() || simbriefTest?.ton === "laeuft"}
                >
                  {t("settings.simbrief.verify_button")}
                </button>
                {simbriefTest && (
                  <span
                    className={`einrichtung__ergebnis einrichtung__ergebnis--${simbriefTest.ton}`}
                    role={simbriefTest.ton === "laeuft" ? "status" : "alert"}
                  >
                    {simbriefTest.ton === "ok" ? "✓ " : simbriefTest.ton === "fehler" ? "⚠ " : ""}
                    {simbriefTest.text}
                  </span>
                )}
              </div>
              <VatsimEinstellungen teil="programme" />
              <HoppieSettingsPanel />
            </>
          )}

          {schritt === "extras" && (
            <>
              <div className="settings__section">
                <h3>{t("einrichtung.fehlerberichte_titel")}</h3>
                <p className="settings__row-hint">{t("error_reporting.banner_body")}</p>
                <div className="einrichtung__wahl" role="radiogroup" aria-label={t("einrichtung.fehlerberichte_titel")}>
                  {[true, false].map((an) => (
                    <button
                      key={String(an)}
                      type="button"
                      role="radio"
                      aria-checked={fehlerberichte === an}
                      className={`einrichtung__option${fehlerberichte === an ? " einrichtung__option--gewaehlt" : ""}`}
                      onClick={() => fehlerberichteWaehlen(an)}
                    >
                      {t(an ? "error_reporting.banner_accept" : "error_reporting.banner_decline")}
                    </button>
                  ))}
                </div>
                {fehlerberichte === null && <p className="settings__row-hint">{t("einrichtung.fehlerberichte_pflicht")}</p>}
              </div>
              <VatsimEinstellungen teil="menue" />
              <DiscordRpcPanel />
            </>
          )}

          {schritt === "fertig" && (
            <dl className="einrichtung__zusammenfassung">
              <dt>{t("einrichtung.schritt.sprache")}</dt>
              <dd>{LANGUAGE_LABELS[sprache]}</dd>
              <dt>{t("einrichtung.airline")}</dt>
              <dd>{sitzung?.profile.airline?.name ?? "—"}</dd>
              <dt>{t("einrichtung.pilot")}</dt>
              <dd>{sitzung ? `${sitzung.profile.ident ?? ""} ${sitzung.profile.name}`.trim() : "—"}</dd>
              <dt>{t("einrichtung.schritt.simulator")}</dt>
              <dd>{sim ? t(`sim.kinds.${sim}`) : "—"}</dd>
              <dt>{t("einrichtung.simbrief_label")}</dt>
              <dd>{simbrief.trim() || "—"}</dd>
              <dt>{t("einrichtung.fehlerberichte_titel")}</dt>
              <dd>{fehlerberichte === null ? "—" : t(fehlerberichte ? "einrichtung.fehlerberichte_an" : "einrichtung.fehlerberichte_aus")}</dd>
            </dl>
          )}
        </div>

        <div className="einrichtung__knoepfe">
          {nr > 0 && (
            <button type="button" className="button button--ghost" onClick={zurueck}>
              {t("einrichtung.zurueck")}
            </button>
          )}
          {abbrechbar && schritt !== "fertig" && (
            <button type="button" className="button button--ghost" onClick={onFertig}>
              {t("einrichtung.abbrechen")}
            </button>
          )}
          <span className="einrichtung__luecke" />
          {schritt === "fertig" ? (
            <button type="button" className="button button--primary" onClick={fertig}>
              {t("einrichtung.los")}
            </button>
          ) : (
            <button type="button" className="button button--primary" onClick={weiter} disabled={weiterGesperrt}>
              {t("einrichtung.weiter")}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
