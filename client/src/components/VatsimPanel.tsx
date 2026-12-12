// VATSIM-Seite: vPilot aus AeroACARS heraus bedienen (nur mit Windows-Host).
//
// Spricht über die Befehle `vatsim_*` mit dem eigenen vPilot-Plugin
// (src-tauri/src/vatsim). Aufbau nach dem freigegebenen Entwurf
// (src/dev/vatsimEntwurf.tsx), Abgleich-Liste GSG/docs/vatsim-umbau-abgleichliste.md.
// Läuft auch auf dem Tablet über die LAN-Brücke; das Ereignis `vatsim-stand`
// kommt dort über den WebSocket.

import { useCallback, useEffect, useState, type CSSProperties } from "react";
import { useTranslation } from "react-i18next";
import { invoke, listen } from "../lib/ipc";
import { fetchVatsimData, type VatsimData } from "../lib/vatsimKarte";
import { farbVariablen, useAnzeige, useGeteilteAnzeige } from "../lib/vatsimEinstellungen";
import type { Geteilt } from "../lib/vatsimGeteilt";
import { StartHinweis } from "./vatsim/StartHinweis";
import { VerbindenMaske } from "./vatsim/VerbindenMaske";
import { VerbundenSeite } from "./vatsim/VerbundenSeite";
import "./vatsim.css";

export interface VatsimNetzwerk {
  cid: string;
  callsign: string;
  type_code: string;
  selcal: string;
  observer: boolean;
  /** Beginn dieser Verbindung (ms, vom Backend; übersteht Reiterwechsel). */
  seit_ms: number;
  /** In dieser Verbindung schon in der Luft gewesen (F13-Merker, Backend). */
  abgehoben: boolean;
  /** `seit_ms` ist nur die erste Sichtung (Neustart von AeroACARS); dann zählt die Feed-Anmeldezeit. */
  seit_geschaetzt: boolean;
}
export interface VatsimLotse {
  callsign: string;
  frequenz_khz: number;
  lat: number;
  lon: number;
  /** Nur im Frontend ergänzt (vatsimKopplung.ts): weitere/erreichbare Frequenzen. */
  weitere?: number[];
  hoert?: number[];
}
export interface VatsimNachricht {
  nr: number;
  zeit_ms: number;
  art: "privat" | "funk" | "rundruf";
  von: string;
  partner: string | null;
  text: string;
  ausgehend: boolean;
  frequenzen_khz: number[];
}
export interface VatsimStatus {
  unterstuetzt: boolean;
  vpilot_installiert: boolean;
  vpilot_laeuft: boolean;
  plugin_installiert: boolean | null;
  plugin_aktuell: boolean | null;
  plugin_enthalten: boolean;
  plugin_verbunden: boolean;
  plugin_version: string | null;
  vpilot_version: string | null;
  netzwerk: VatsimNetzwerk | null;
  lotsen: Record<string, VatsimLotse>;
  nachrichten: VatsimNachricht[];
  metars: Record<string, { station: string; roh: string; zeit_ms: number }>;
  atis: Record<string, { callsign: string; zeilen: string[]; kennung: string | null; neu: boolean; zeit_ms: number }>;
  selcal: { von: string; frequenzen_khz: number[]; zeit_ms: number } | null;
  vorschlag: {
    rufzeichen: string | null;
    typ: string | null;
    selcal: string | null;
    flugzeug: string | null;
    simbrief_rufzeichen: string | null;
    flugnummer: string | null;
    zuletzt: string | null;
    /** Ein SimBrief-OFP steht dahinter; nur dann „SimBrief: …“. */
    ofp: boolean;
    /** Geplanter Typ (OFP oder Buchung des laufenden Flugs), nie der zuletzt benutzte. */
    geplant_typ: string | null;
  };
  /** Laufkennung dieses AeroACARS-Starts (ms); Nachrichten und `nr` überstehen
   * einen vPilot-Neustart, der Lesestand hängt daran (F12). */
  sitzung: number;
  auto_wetter: boolean;
  flughaefen: string[];
  abflug: string | null;
  ziel: string | null;
  /** Laufender Flug ist abgehoben (Backend, `takeoff_at`); Standortprüfung nur davor (F13). */
  abgehoben: boolean;
  funk: VatsimFunk;
  vpilot_autostart: boolean;
  pilotears_autostart: boolean;
  /** Ab Client 3.3.1: was PC und Tablet teilen (fehlt bei älteren). */
  geteilt?: Geteilt;
}
/** Funk/Transponder des Simulators (nur MSFS, vPilot kennt kein X-Plane). */
export interface VatsimFunk {
  verfuegbar: boolean;
  com1_aktiv_khz: number | null;
  com1_standby_khz: number | null;
  com2_aktiv_khz: number | null;
  com2_standby_khz: number | null;
  sendet: 1 | 2 | null;
  com1_hoert: boolean | null;
  com2_hoert: boolean | null;
  squawk: number | null;
  /** Transponder-Modus wie am Panel („STBY“, „ALT“, „TA-RA“ …), `null` wenn unbekannt. */
  xpdr_modus: string | null;
  /** Avionik-Strom; `false` = Funkgeräte dunkel. */
  strom: boolean | null;
  /** `kurs_deg` ab Client 3.3.1 (rechtweisend), für den Sektoreintritt wie Handoff. */
  position: { lat: number; lon: number; hoehe_ft: number; agl_ft: number; gs_kt: number; vs_fpm: number; am_boden: boolean; kurs_deg?: number } | null;
}
export type FunkEingriff =
  | { art: "aktiv" | "standby"; com: 1 | 2; khz: number }
  | { art: "tauschen" | "senden"; com: 1 | 2 }
  | { art: "hoeren"; com: 1 | 2; an: boolean }
  | { art: "squawk"; code: number };

/** 123725 → "123.725" */
export function frequenzText(khz: number): string {
  if (!Number.isFinite(khz) || khz <= 0) return "—";
  return (khz / 1000).toFixed(3);
}

/** Gültiger Kanalname in kHz (wie `sim_core::funk::frequenz_gueltig`). */
export function frequenzGueltig(khz: number): boolean {
  return Number.isInteger(khz) && khz >= 118000 && khz <= 136990 && khz % 5 === 0 && khz % 25 !== 20;
}

/**
 * Tastenfeld-Ziffern zur Frequenz: die führende 1 darf fehlen („23725“), kurze
 * Eingaben werden mit Nullen aufgefüllt („1215“ = 121.500), und fünf Ziffern
 * auf 2 oder 7 meinen den 25-kHz-Kanal („12172“ = 121.725). Eine 1 mit 4–9
 * dahinter ist die Zehnerstelle („199“ = 119.900), denn das Band reicht nur
 * von 118 bis 136.
 */
export function frequenzAusEingabe(ziffern: string): number | null {
  const khz = frequenzRoh(ziffern);
  return khz !== null && frequenzGueltig(khz) ? khz : null;
}

/** Die Eingabe als kHz ohne Gültigkeitsprüfung (für den Fehlertext im Tastenfeld). */
export function frequenzRoh(ziffern: string): number | null {
  if (!/^\d{1,6}$/.test(ziffern)) return null;
  let z = /^1[0-3]/.test(ziffern) || ziffern === "1" ? ziffern : `1${ziffern}`;
  if (z.length < 3 || z.length > 6) return null;
  if (z.length === 5 && /[27]$/.test(z)) z += "5";
  return Number(z.padEnd(6, "0"));
}

/** Squawk aus vier Ziffern 0–7. */
export function squawkAusEingabe(ziffern: string): number | null {
  return /^[0-7]{4}$/.test(ziffern) ? Number(ziffern) : null;
}

/** Hat der Simulator den Eingriff übernommen? (für den Hinweis danach) */
export function eingriffUebernommen(e: FunkEingriff, f: VatsimFunk): boolean {
  switch (e.art) {
    case "aktiv":
      return (e.com === 1 ? f.com1_aktiv_khz : f.com2_aktiv_khz) === e.khz;
    case "standby":
      return (e.com === 1 ? f.com1_standby_khz : f.com2_standby_khz) === e.khz;
    case "senden":
      return f.sendet === e.com;
    case "hoeren":
      return (e.com === 1 ? f.com1_hoert : f.com2_hoert) === e.an;
    case "squawk":
      return f.squawk === e.code;
    case "tauschen":
      return true;
  }
}

/** Meldung nennt unser Rufzeichen (als eigenes Wort). */
export function anMichGerichtet(text: string, rufzeichen: string | null | undefined): boolean {
  if (!rufzeichen) return false;
  const r = rufzeichen.toUpperCase().replace(/[^A-Z0-9]/g, "");
  if (!r) return false;
  return new RegExp(`(^|[^A-Z0-9])${r}([^A-Z0-9]|$)`).test(text.toUpperCase());
}

export function speichern(schluessel: string, wert: unknown) {
  try {
    localStorage.setItem(schluessel, JSON.stringify(wert));
  } catch {
    /* nur Komfort */
  }
}

export function gespeichert<T>(schluessel: string, standard: T): T {
  try {
    const roh = localStorage.getItem(schluessel);
    return roh ? (JSON.parse(roh) as T) : standard;
  } catch {
    return standard;
  }
}

export function uhrzeit(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getUTCHours()).padStart(2, "0")}:${String(d.getUTCMinutes()).padStart(2, "0")}Z`;
}

/** F8: „schon verbunden“ beim Verbinden und „nicht verbunden“ beim Trennen sind kein Fehler. */
export function zielErreicht(befehl: string, e: unknown): boolean {
  const code = (e as { code?: string })?.code;
  return (befehl === "vatsim_verbinden" && code === "already_connected") || (befehl === "vatsim_trennen" && code === "not_connected");
}

export function fehlerText(t: (k: string, o?: Record<string, unknown>) => string, e: unknown): string {
  const code = (e as { code?: string })?.code;
  if (code) return t(`vatsim.fehler.${code}`, { defaultValue: (e as { message?: string }).message ?? code });
  return String((e as { message?: string })?.message ?? e);
}

/** R19: Bildschirm wach halten (Screen Wake Lock), solange `an` und die Seite sichtbar ist. */
function useWachHalten(an: boolean): void {
  useEffect(() => {
    if (!an || typeof navigator === "undefined" || !("wakeLock" in navigator)) return;
    let sperre: { release: () => Promise<void> } | null = null;
    let aus = false;
    const holen = () => {
      if (document.visibilityState !== "visible") return;
      (navigator as unknown as { wakeLock: { request: (t: "screen") => Promise<{ release: () => Promise<void> }> } }).wakeLock
        .request("screen")
        .then((s) => {
          if (aus) void s.release();
          else sperre = s;
        })
        .catch(() => undefined);
    };
    holen();
    document.addEventListener("visibilitychange", holen);
    return () => {
      aus = true;
      document.removeEventListener("visibilitychange", holen);
      void sperre?.release().catch(() => undefined);
    };
  }, [an]);
}

/** Datenfeed alle 15 s, solange `aktiv` (geteilter Abruf mit der Karte; so oft erneuert VATSIM ihn). */
function useVatsimFeed(aktiv: boolean): [VatsimData | null, () => void] {
  const [daten, setDaten] = useState<VatsimData | null>(null);
  const neuLaden = () => {
    fetchVatsimData(undefined, true).then(setDaten, () => undefined);
  };
  useEffect(() => {
    if (!aktiv) {
      setDaten(null);
      return;
    }
    const ab = new AbortController();
    const holen = () => {
      fetchVatsimData(ab.signal).then(setDaten, () => undefined);
    };
    holen();
    const takt = window.setInterval(holen, 15_000);
    return () => {
      window.clearInterval(takt);
      ab.abort();
    };
  }, [aktiv]);
  return [daten, neuLaden];
}

export type Ausfuehren = (befehl: string, args?: Record<string, unknown>) => Promise<boolean>;
export type FunkSetzen = (e: FunkEingriff) => Promise<void>;

export function VatsimPanel() {
  const { t } = useTranslation();
  const [st, setSt] = useState<VatsimStatus | null>(null);
  const [fehler, setFehler] = useState<string | null>(null);
  const [hinweis, setHinweis] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [anzeige] = useAnzeige();
  useGeteilteAnzeige(st?.geteilt);
  useWachHalten(anzeige.wach);
  // Feed schon vor dem Verbinden: die Maske prüft Flugplan und freies Rufzeichen.
  const [feed, feedNeuLaden] = useVatsimFeed(st?.plugin_verbunden === true);

  const laden = useCallback(() => {
    invoke<VatsimStatus>("vatsim_status")
      .then((s) => setSt(s))
      .catch((e) => setFehler(fehlerText(t, e)));
  }, [t]);

  useEffect(() => {
    laden();
    const p = listen("vatsim-stand", () => laden());
    // vPilot starten/beenden meldet kein Ereignis: alle 5 s nachsehen.
    const takt = window.setInterval(laden, 5000);
    return () => {
      window.clearInterval(takt);
      void p.then((ab) => ab());
    };
  }, [laden]);

  const ausfuehren: Ausfuehren = useCallback(
    async (befehl, args) => {
      setBusy(true);
      setFehler(null);
      try {
        await invoke(befehl, args);
        laden();
        return true;
      } catch (e) {
        // F8: Ziel schon erreicht (vPilot war schon verbunden bzw. schon getrennt).
        if (zielErreicht(befehl, e)) {
          laden();
          return true;
        }
        setFehler(fehlerText(t, e));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [laden, t],
  );

  // Funk im Simulator setzen; 2 s später nachsehen, ob das Flugzeug ihn
  // übernommen hat (manche Add-ons ignorieren die Standard-Ereignisse).
  const funk: FunkSetzen = useCallback(
    async (eingriff) => {
      setFehler(null);
      setHinweis(null);
      try {
        await invoke("vatsim_funk", { eingriff });
      } catch (e) {
        setFehler(fehlerText(t, e));
        return;
      }
      window.setTimeout(() => {
        invoke<VatsimStatus>("vatsim_status")
          .then((s) => {
            setSt(s);
            if (!eingriffUebernommen(eingriff, s.funk)) setHinweis(t("vatsim.funk.nicht_uebernommen"));
          })
          .catch(() => undefined);
      }, 2000);
    },
    [t],
  );

  if (!st) return <div className="vt-seite vt-leer">{fehler ?? t("vatsim.laden")}</div>;

  const meldungen = (
    <>
      {fehler && (
        <div className="vt-meldung vt-meldung--fehler" role="alert">
          {fehler}
          <button className="vt-x" onClick={() => setFehler(null)} aria-label={t("vatsim.schliessen")}>✕</button>
        </div>
      )}
      {hinweis && (
        <div className="vt-meldung" role="status">
          {hinweis}
          <button className="vt-x" onClick={() => setHinweis(null)} aria-label={t("vatsim.schliessen")}>✕</button>
        </div>
      )}
    </>
  );

  let inhalt;
  // Ohne Windows-Host gibt es den Reiter nicht (Konzept §Mac, vatsimVerfuegbar).
  if (!st.unterstuetzt) return null;
  if (!st.vpilot_installiert && !st.vpilot_laeuft) {
    inhalt = <StartHinweis titel={t("vatsim.start.kein_vpilot_titel")} text={t("vatsim.start.kein_vpilot")} link={{ text: "vpilot.rosscarlson.dev", url: "https://vpilot.rosscarlson.dev" }} />;
  } else if (st.plugin_installiert === false || st.plugin_aktuell === false) {
    const titel = st.plugin_installiert === false ? t("vatsim.start.plugin_fehlt_titel") : t("vatsim.start.plugin_alt_titel");
    if (!st.plugin_enthalten) inhalt = <StartHinweis titel={titel} text={t("vatsim.start.plugin_nicht_enthalten")} />;
    else if (st.vpilot_laeuft) inhalt = <StartHinweis titel={titel} text={t("vatsim.start.vpilot_schliessen")} />;
    else inhalt = <StartHinweis titel={titel} text={t("vatsim.start.plugin_text")} knopf={t("vatsim.start.plugin_einrichten")} busy={busy} onKnopf={() => ausfuehren("vatsim_plugin_installieren")} />;
  } else if (!st.vpilot_laeuft) {
    inhalt = <StartHinweis titel={t("vatsim.start.vpilot_aus_titel")} text={t("vatsim.start.vpilot_aus")} knopf={t("vatsim.start.vpilot_starten")} busy={busy} onKnopf={() => ausfuehren("vatsim_vpilot_starten")} fuss={t("vatsim.start.vpilot_aus_fuss")} />;
  } else if (!st.plugin_verbunden) {
    inhalt = <StartHinweis titel={t("vatsim.start.warte_titel")} text={t("vatsim.start.warte_auf_plugin")} />;
  } else if (!st.netzwerk) {
    inhalt = <VerbindenMaske st={st} busy={busy} ausfuehren={ausfuehren} feed={feed} />;
  } else {
    inhalt = <VerbundenSeite st={st} busy={busy} ausfuehren={ausfuehren} funk={funk} feed={feed} anzeige={anzeige} feedNeuLaden={feedNeuLaden} />;
  }

  return (
    <div className="vt-seite vatsim" style={farbVariablen(anzeige) as CSSProperties}>
      {meldungen}
      {inhalt}
    </div>
  );
}

export default VatsimPanel;
