import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke, isTauri } from "../lib/ipc";
import { syncedSet, syncedRemove } from "../lib/syncedStorage";
import { consentIsUnset, getConsent, setConsent } from "../lib/sentry";
import { setLanguage, SUPPORTED_LANGUAGES, LANGUAGE_LABELS, type SupportedLanguage } from "../i18n";
import type { LoginResult, SimKind, UiError } from "../types";
import { LoginPage } from "./LoginPage";
import { RemoteServerPanel } from "./RemoteServerPanel";
import { TABLET_DOWNLOAD } from "./MsfsHudPanel";
import { extern } from "./HilfeSeite";
import { zustandLesen, einstellungenLesen, einstellungenSetzen, stoppen, type Einstellungen as KabinenEinstellungen } from "../lib/kabinenansagen";
import { vatsimVerfuegbar } from "../lib/vatsimVerfuegbar";
import { VatsimEinstellungen } from "./vatsim/VatsimEinstellungen";
import { HoppieSettingsPanel } from "./HoppieSettingsPanel";
import { DiscordRpcPanel } from "./DiscordRpcPanel";
import { PmdgVarianten } from "./PmdgVarianten";
import { usePmdgFreischaltung } from "../lib/pmdgFreischaltung";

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

const BEGONNEN_KEY = `${EINRICHTUNG_KEY}.begonnen`;

/** Erstinstallation läuft: Wer mittendrin beendet, bekommt den Assistenten
 *  beim nächsten Start wieder (SimBrief und Fehlerberichte sind Pflicht). */
export function einrichtungBeginnen(): void {
  try {
    if (localStorage.getItem(EINRICHTUNG_KEY) !== "1") localStorage.setItem(BEGONNEN_KEY, "1");
  } catch {
    /* noop */
  }
}

function einrichtungBegonnen(): boolean {
  try {
    return localStorage.getItem(BEGONNEN_KEY) === "1";
  } catch {
    return false;
  }
}

export function einrichtungAbhaken(): void {
  try {
    localStorage.setItem(EINRICHTUNG_KEY, "1");
    localStorage.removeItem(BEGONNEN_KEY);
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
): "sprache" | "fehlerberichte" | null {
  // Erstinstallation abgebrochen (App beendet): von vorn, die Pflichtfragen
  // dürfen nicht still entfallen.
  // Gilt für jeden Start (auch Ladefehler oder abgemeldet), sonst würde das
  // Abhaken darunter die offenen Pflichtfragen still erledigen.
  if (einrichtungBegonnen() && !einrichtungErledigt()) return "sprache";
  if (ergebnis !== "keine" || neuinstallation === false) {
    einrichtungAbhaken();
    // Bestandspiloten ohne Antwort zu den Fehlerberichten (das Banner gibt es
    // nicht mehr): nur diese Frage nachholen.
    return ergebnis === "sitzung" && consentIsUnset() ? "fehlerberichte" : null;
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

/**
 * Alle Schritte in fester Reihenfolge. Jeder Schritt hat genau ein Thema und
 * passt ohne Scrollen auf die Seite (Thomas 20.12.2026: „Punkt für Punkt,
 * nichts darf untergehen“). Welche davon erscheinen, entscheidet `sichtbar`.
 */
export const SCHRITTE = [
  "sprache",
  "anmeldung",
  "simulator",
  "flug",
  "simbrief",
  "hoppie",
  "pmdg",
  "zusatz",
  "kabine",
  "hud_msfs",
  "hud_xplane",
  "lan",
  "komfort",
  "fehlerberichte",
  "discord",
  "bordbuch",
  "fertig",
] as const;
export type Schritt = (typeof SCHRITTE)[number];

const SIMS: SimKind[] = ["msfs2024", "msfs2020", "xplane11", "xplane12", "off"];

/** Schalter, die Einstellungen und Assistent teilen (gespeichert wird in der App). */
export interface EinstellungsSchalter {
  autoFile: boolean;
  onAutoFileChange: (next: boolean) => void;
  autoStart: boolean;
  onAutoStartChange: (next: boolean) => void;
  approachAdvisoriesEnabled: boolean;
  onApproachAdvisoriesEnabledChange: (next: boolean) => void;
  chatAn: boolean;
  onChatAnChange: (next: boolean) => void;
  minimizeToTray: boolean;
  onMinimizeToTrayChange: (next: boolean) => void;
  onKabineAnChange: (next: boolean) => void;
}

/** Ein Schalter im Stil der Einstellungen. */
function Schalter({ an, onChange, titel, hinweis, hinweisHtml }: { an: boolean; onChange: (next: boolean) => void; titel: string; hinweis?: string; hinweisHtml?: string }) {
  return (
    <label className="settings__checkbox">
      <input type="checkbox" checked={an} onChange={(e) => onChange(e.target.checked)} />
      <span>
        <strong>{titel}</strong>
        {hinweisHtml !== undefined ? (
          <span className="settings__row-hint" dangerouslySetInnerHTML={{ __html: hinweisHtml }} />
        ) : (
          hinweis && <span className="settings__row-hint">{hinweis}</span>
        )}
      </span>
    </label>
  );
}

const istMsfs = (sim: SimKind | "auto" | null) => sim === "auto" || sim === null || sim === "msfs2020" || sim === "msfs2024";
const istXplane = (sim: SimKind | "auto" | null) => sim === "auto" || sim === null || sim === "xplane11" || sim === "xplane12";

/** HUD in MSFS: die vier Wege, jeder in einem Satz. */
function HudMsfs() {
  const { t } = useTranslation();
  return (
    <>
      <ul className="einrichtung__wege">
        {(["msfs_panel", "msfs_flow", "msfs_tablet", "msfs_browser"] as const).map((k) => (
          <li key={k} dangerouslySetInnerHTML={{ __html: t(`einrichtung.hud.${k}`) }} />
        ))}
      </ul>
      <p>
        <button type="button" className="button" onClick={() => void extern(TABLET_DOWNLOAD)}>
          {t("einrichtung.hud.pakete")}
        </button>
      </p>
    </>
  );
}

/** Kabinenansagen kurz: an/aus, Sprachen, eigener Name. Der Rest steht in den Einstellungen. */
function KabineKurz({ onAnChange }: { onAnChange?: (an: boolean) => void }) {
  const { t } = useTranslation();
  const [e, setE] = useState<KabinenEinstellungen | null>(null);
  const [fehler, setFehler] = useState<string | null>(null);
  useEffect(() => {
    void Promise.resolve(einstellungenLesen())
      .then((x) => setE(x ?? null))
      .catch(() => setE(null));
  }, []);
  if (!e) return null;
  const aendern = async (patch: Partial<KabinenEinstellungen>) => {
    setFehler(null);
    const neu = { ...e, ...patch };
    setE(neu);
    try {
      if (patch.an === false) stoppen();
      const gespeichert = await einstellungenSetzen(neu, "einstellungen");
      setE(gespeichert);
      if (patch.an !== undefined) onAnChange?.(gespeichert.an);
    } catch {
      setFehler(t("einrichtung.kabine_fehler"));
    }
  };
  return (
    <div className="settings__section">
      <Schalter an={e.an} onChange={(an) => void aendern({ an })} titel={t("kabine.einstellungen.an_label")} />
      {e.an && (
        <div className="einrichtung__eingerueckt">
          <label className="settings__field">
            <span className="settings__field-label">{t("kabine.einstellungen.zweite_sprache")}</span>
            <select
              value={e.zweite_sprache}
              onChange={(ev) => void aendern({ zweite_sprache: ev.target.value as KabinenEinstellungen["zweite_sprache"] })}
            >
              <option value="airline">{t("kabine.einstellungen.sprache_airline")}</option>
              <option value="airline_de">{t("kabine.einstellungen.sprache_airline_de")}</option>
            </select>
          </label>
          <Schalter
            an={e.echter_name}
            onChange={(v) => void aendern({ echter_name: v })}
            titel={t("kabine.einstellungen.echter_name")}
            hinweis={t("kabine.einstellungen.echter_name_hint")}
          />
        </div>
      )}
      {fehler && <p className="settings__row-hint" role="alert">{fehler}</p>}
      <p className="settings__row-hint">{t("einrichtung.kabine_mehr")}</p>
    </div>
  );
}

/** Kleine Flagge je Sprache als eingebautes Bild: Windows zeigt Flaggen-Emoji nur als Buchstaben. */
function Flagge({ sprache }: { sprache: SupportedLanguage }) {
  const rahmen = { className: "einrichtung__flagge", viewBox: "0 0 60 40", "aria-hidden": true } as const;
  if (sprache === "de")
    return (
      <svg {...rahmen}>
        <rect width="60" height="13.34" fill="#000" />
        <rect y="13.33" width="60" height="13.34" fill="#DD0000" />
        <rect y="26.66" width="60" height="13.34" fill="#FFCE00" />
      </svg>
    );
  if (sprache === "it")
    return (
      <svg {...rahmen}>
        <rect width="20" height="40" fill="#009246" />
        <rect x="20" width="20" height="40" fill="#fff" />
        <rect x="40" width="20" height="40" fill="#CE2B37" />
      </svg>
    );
  // Englisch: Union Jack
  return (
    <svg {...rahmen}>
      <clipPath id="flagge-gb">
        <rect width="60" height="40" />
      </clipPath>
      <g clipPath="url(#flagge-gb)">
        <rect width="60" height="40" fill="#012169" />
        <path d="M0,0 60,40 M60,0 0,40" stroke="#fff" strokeWidth="8" />
        <path d="M0,0 60,40 M60,0 0,40" stroke="#C8102E" strokeWidth="3" />
        <path d="M30,0 V40 M0,20 H60" stroke="#fff" strokeWidth="12" />
        <path d="M30,0 V40 M0,20 H60" stroke="#C8102E" strokeWidth="7" />
      </g>
    </svg>
  );
}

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
  /** Schalter aus der App (Flugaufzeichnung, Chat, Tray, Kabine). */
  schalter?: EinstellungsSchalter;
}

/**
 * Einrichtungs-Assistent: ein Thema je Seite, ohne Scrollen (siehe SCHRITTE). Er nutzt die vorhandenen Einstellungs-Bausteine, damit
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
  schalter,
}: Props) {
  const { t, i18n } = useTranslation();
  const [schritt, setSchritt] = useState<Schritt>(startSchritt);
  useEffect(() => einrichtungBeginnen(), []);
  const inhaltRef = useRef<HTMLDivElement>(null);
  // Neuer Schritt beginnt oben, auch wenn der vorige (Cockpit) weit gescrollt war.
  useEffect(() => {
    inhaltRef.current?.scrollTo?.({ top: 0 });
  }, [schritt]);
  const [sim, setSim] = useState<SimKind | "auto" | null>(null);
  const [simbrief, setSimbrief] = useState(() => localStorage.getItem("simbrief_username") ?? "");
  const [simbriefTest, setSimbriefTest] = useState<{ ton: "ok" | "fehler" | "laeuft"; text: string } | null>(null);
  // Anonyme Fehlerberichte: früher ein Banner über der App, jetzt eine
  // Frage hier (Thomas 20.12.2026). `null` = noch nicht entschieden.
  const [fehlerberichte, setFehlerberichte] = useState<boolean | null>(() => (consentIsUnset() ? null : getConsent()));
  const [fehlerberichteFehler, setFehlerberichteFehler] = useState(false);
  const [simbriefOk, setSimbriefOk] = useState(false);
  // Bei „Airline hinzufügen“ zählt erst die Anmeldung bei der neuen Airline.
  const [neuAngemeldet, setNeuAngemeldet] = useState(false);
  const anmeldungOffen = !sitzung || (neueAirline !== undefined && !neuAngemeldet);
  // Ohne Sitzung geht es nach der Anmeldung nicht weiter; die Frage nach
  // den Fehlerberichten braucht eine Antwort (Ja und Nein gleichwertig).
  // SimBrief ist Pflicht und muss geprüft sein (Thomas 20.12.2026): ohne
  // Namen kein Weiter; mit Namen prüft „Prüfen und weiter“ erst.
  const weiterGesperrt =
    (schritt === "anmeldung" && anmeldungOffen) ||
    (schritt === "fehlerberichte" && fehlerberichte === null) ||
    (schritt === "simbrief" && (!simbrief.trim() || simbriefTest?.ton === "laeuft"));

  // Kabinenansagen nur, wenn sie für diese Airline freigeschaltet sind.
  const [kabineFrei, setKabineFrei] = useState(false);
  useEffect(() => {
    // Im Zweifel verborgen: neue Sitzung, Netz- oder Serverfehler (der Kern
    // meldet dann `beta: null`) zeigen den Schritt nicht.
    setKabineFrei(false);
    if (!isTauri || !sitzung) return;
    let weg = false;
    void Promise.resolve(zustandLesen())
      .then((z) => {
        if (!weg) setKabineFrei(!!z && !z.nicht_freigeschaltet && z.beta !== null && z.beta !== undefined);
      })
      .catch(() => undefined);
    return () => {
      weg = true;
    };
  }, [sitzung]);

  const pmdg = usePmdgFreischaltung(15_000);

  // Zusatzprogramme (vPilot-Plugin, Pilot Ears) gibt es nur, wo der Host sie kann.
  const [zusatzDa, setZusatzDa] = useState(false);
  useEffect(() => {
    if (!isTauri) return;
    let weg = false;
    void Promise.resolve(invoke<{ faehigkeiten?: unknown }>("paket_info"))
      .then((i) =>
        vatsimVerfuegbar(Array.isArray(i?.faehigkeiten) ? i.faehigkeiten : [], () =>
          invoke<{ unterstuetzt?: boolean }>("vatsim_status"),
        ),
      )
      .then((ja) => {
        if (!weg) setZusatzDa(ja);
      })
      .catch(() => undefined);
    return () => {
      weg = true;
    };
  }, []);

  const sichtbar = SCHRITTE.filter((s) => {
    // Nur wer PMDG für MSFS installiert hat, wird gefragt.
    if (s === "pmdg") return istMsfs(sim) && sim !== null && (pmdg.stand?.varianten.length ?? 0) > 0;
    if (s === "zusatz") return zusatzDa;
    if (s === "kabine") return kabineFrei;
    if (s === "hud_msfs") return istMsfs(sim) && sim !== null;
    if (s === "hud_xplane") return istXplane(sim) && sim !== null;
    if (s === "lan") return isTauri;
    return true;
  });
  const pos = SCHRITTE.indexOf(schritt);
  const nr = sichtbar.indexOf(schritt);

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

  function weiterZu() {
    const naechster = sichtbar.find((s) => SCHRITTE.indexOf(s) > pos);
    if (naechster) setSchritt(naechster);
  }

  async function weiter() {
    if (weiterGesperrt) return;
    if (schritt === "simbrief") {
      simbriefSpeichern();
      if (!simbriefOk && !(await simbriefPruefen())) return;
    }
    weiterZu();
  }

  function zurueck() {
    const vorher = [...sichtbar].reverse().find((s) => SCHRITTE.indexOf(s) < pos);
    if (vorher) setSchritt(vorher);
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

  async function simbriefPruefen(): Promise<boolean> {
    const u = simbrief.trim();
    if (!u || simbriefTest?.ton === "laeuft") return false;
    setSimbriefTest({ ton: "laeuft", text: t("einrichtung.simbrief_prueft") });
    try {
      const r = await invoke<{ ok: boolean; origin?: string; destination?: string; callsign?: string; error_code?: string }>(
        "verify_simbrief_identifier",
        { username: u, userId: null },
      );
      setSimbriefOk(r.ok);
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
          : {
              ton: "fehler",
              text:
                r.error_code === "user_not_found"
                  ? t("einrichtung.simbrief_nicht_gefunden")
                  : t(`settings.simbrief.verify_err_${r.error_code ?? "unknown"}`),
            },
      );
      return r.ok;
    } catch {
      setSimbriefOk(false);
      setSimbriefTest({ ton: "fehler", text: t("settings.simbrief.verify_err_unknown") });
      return false;
    }
  }

  function fehlerberichteWaehlen(an: boolean) {
    setFehlerberichte(an);
    setFehlerberichteFehler(false);
    // Wie in den Einstellungen: gemerkt wird erst, wenn der Kern die Wahl
    // übernommen hat. Scheitert das, bleibt die Frage offen (kein Weiter).
    void Promise.resolve(invoke("error_reporting_set_consent", { enabled: an }))
      .then(() => setConsent(an))
      .catch(() => {
        setFehlerberichte(null);
        setFehlerberichteFehler(true);
      });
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
          {sichtbar.map((s, i) => (
            <li
              key={s}
              className={`einrichtung__punkt${s === schritt ? " einrichtung__punkt--aktiv" : ""}${SCHRITTE.indexOf(s) < pos ? " einrichtung__punkt--erledigt" : ""}`}
              aria-current={s === schritt ? "step" : undefined}
            >
              <span className="einrichtung__nr">{i + 1}</span>
              <span className="einrichtung__name">{t(`einrichtung.schritt.${s}`)}</span>
            </li>
          ))}
        </ol>

        <div className="einrichtung__inhalt" ref={inhaltRef}>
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
                  <Flagge sprache={l} />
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

          {schritt === "flug" && schalter && (
            <div className="settings__section">
              <Schalter
                an={schalter.autoStart}
                onChange={schalter.onAutoStartChange}
                titel={t("settings.auto_start_label")}
                hinweis={t("settings.auto_start_hint")}
              />
              <Schalter
                an={schalter.autoFile}
                onChange={schalter.onAutoFileChange}
                titel={t("settings.auto_file_label")}
                hinweis={t("settings.auto_file_hint")}
              />
              <Schalter
                an={schalter.approachAdvisoriesEnabled}
                onChange={schalter.onApproachAdvisoriesEnabledChange}
                titel={t("approach_advisory.settings_label")}
                hinweis={t("approach_advisory.settings_hint")}
              />
            </div>
          )}

          {schritt === "simbrief" && (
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
                    setSimbriefOk(false);
                  }}
                  onBlur={simbriefSpeichern}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void weiter();
                  }}
                />
              </label>
              {simbriefTest && (
                <p
                  className={`einrichtung__ergebnis einrichtung__ergebnis--${simbriefTest.ton}`}
                  role={simbriefTest.ton === "laeuft" ? "status" : "alert"}
                >
                  {simbriefTest.ton === "ok" ? "✓ " : simbriefTest.ton === "fehler" ? "⚠ " : ""}
                  {simbriefTest.text}
                </p>
              )}
            </>
          )}

          {schritt === "hoppie" && <HoppieSettingsPanel />}

          {schritt === "pmdg" && pmdg.stand && (
            <PmdgVarianten stand={pmdg.stand} setzen={pmdg.setzen} fehler={pmdg.fehler} />
          )}

          {schritt === "zusatz" && <VatsimEinstellungen teil="menue" />}

          {schritt === "kabine" && <KabineKurz onAnChange={schalter?.onKabineAnChange} />}

          {schritt === "hud_msfs" && <HudMsfs />}

          {schritt === "hud_xplane" && (
            <p className="einrichtung__text" dangerouslySetInnerHTML={{ __html: t("einrichtung.hud.xplane") }} />
          )}

          {schritt === "lan" && <RemoteServerPanel kompakt />}

          {schritt === "komfort" && schalter && (
            <div className="settings__section">
              <Schalter
                an={schalter.chatAn}
                onChange={schalter.onChatAnChange}
                titel={t("chat.settings_an_label", "Pilotenchat verwenden")}
                hinweis={t("chat.settings_an_hint")}
              />
              <Schalter
                an={schalter.minimizeToTray}
                onChange={schalter.onMinimizeToTrayChange}
                titel={t("behaviour.minimize_to_tray_label")}
                hinweis={t("einrichtung.tray_hinweis")}
              />
            </div>
          )}

          {schritt === "fehlerberichte" && (
            <>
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
              {fehlerberichteFehler && (
                <p className="settings__row-hint" role="alert">
                  {t("einrichtung.fehlerberichte_fehler")}
                </p>
              )}
              {fehlerberichte === null && <p className="settings__row-hint">{t("einrichtung.fehlerberichte_pflicht")}</p>}
            </>
          )}

          {schritt === "discord" && <DiscordRpcPanel />}

          {schritt === "bordbuch" && (
            <ul className="einrichtung__wege">
              {(["wo_logbuch", "wo_band", "wo_einstellungen"] as const).map((k) => (
                <li key={k} dangerouslySetInnerHTML={{ __html: t(`einrichtung.bordbuch.${k}`) }} />
              ))}
            </ul>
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
          {nr !== 0 && (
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
            <button type="button" className="button button--primary" onClick={() => void weiter()} disabled={weiterGesperrt}>
              {schritt === "simbrief" && !simbriefOk ? t("einrichtung.simbrief_weiter") : t("einrichtung.weiter")}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
