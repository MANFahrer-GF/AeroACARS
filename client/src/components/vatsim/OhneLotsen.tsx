// Advisory/CTAF-Knöpfe (Thomas 11.12.2026): immer unter COM1/COM2/Transponder.
// VATSIM: ohne Lotsen gilt Advisory 122.800; in den CTAF-Divisionen (USA,
// Kanada, Karibik, Mexiko, Australien/Pazifik) die CTAF des Platzes, an
// Plätzen mit Turm dessen Frequenz. Online abgefragt (Thomas: „Tabelle nur zur
// Not“): live.kant.ovh fragt das VATSIM-Verzeichnis, zur Not die echte CTAF aus
// OurAirports (aeroacars-live: ctafAbfrage.ts). Per fetch ohne Token, weil die
// Rust-Freigabeliste neue Pfade erst mit einem neuen Client kennt; die
// Inhaltsrichtlinie erlaubt live.kant.ovh (auch am Tablet). Ohne Antwort gilt
// 122.800. Ein Klick setzt die Frequenz aktiv auf COM1.
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { frequenzText, type FunkSetzen, type VatsimFunk } from "../VatsimPanel";

export const ADVISORY_KHZ = 122800;
export const CTAF_URL = "https://live.kant.ovh/api/oeffentlich/ctaf";
const ZEITGRENZE_MS = 10_000;

/** CTAF je Platz in kHz; `null` = keine CTAF (Advisory), fehlt der Platz = nicht abrufbar. */
export type CtafStand = Record<string, number | null>;
const gemerkt = new Map<string, Promise<CtafStand>>();

/** Einmal je Programmlauf und Platzpaar; ein Fehlschlag wird nicht gemerkt. */
export function ctafAbfragen(plaetze: string[]): Promise<CtafStand> {
  const schluessel = plaetze.join(",");
  if (!plaetze.length) return Promise.resolve({});
  const alt = gemerkt.get(schluessel);
  if (alt) return alt;
  const p = fetch(`${CTAF_URL}?icao=${encodeURIComponent(schluessel)}`, { signal: AbortSignal.timeout(ZEITGRENZE_MS) })
    .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
    .then((d: { plaetze?: Record<string, { khz?: unknown }> }) => {
      const aus: CtafStand = {};
      for (const pl of plaetze) {
        const k = d.plaetze?.[pl]?.khz;
        if (k === null) aus[pl] = null;
        else if (typeof k === "number" && k >= 118000 && k <= 136975) aus[pl] = k;
      }
      return aus;
    });
  gemerkt.set(schluessel, p);
  p.catch(() => gemerkt.delete(schluessel));
  return p;
}

/** Nur für Tests: Zwischenspeicher leeren. */
export function ctafVergessen() {
  gemerkt.clear();
}

export function OhneLotsen({ f, funk, busy, abflug, ziel }: {
  f: VatsimFunk;
  funk: FunkSetzen;
  busy: boolean;
  abflug: string | null | undefined;
  ziel: string | null | undefined;
}) {
  const { t } = useTranslation();
  const plaetze = [...new Set([abflug, ziel].filter((p): p is string => !!p).map((p) => p.trim().toUpperCase()))];
  const schluessel = plaetze.join(",");
  const [stand, setStand] = useState<{ fuer: string; ctaf: CtafStand; fehler: boolean }>({ fuer: "", ctaf: {}, fehler: false });
  useEffect(() => {
    let aktiv = true;
    ctafAbfragen(schluessel ? schluessel.split(",") : []).then(
      (ctaf) => { if (aktiv) setStand({ fuer: schluessel, ctaf, fehler: false }); },
      () => { if (aktiv) setStand({ fuer: schluessel, ctaf: {}, fehler: true }); },
    );
    return () => { aktiv = false; };
  }, [schluessel]);
  const ctaf = stand.fuer === schluessel ? stand.ctaf : {};
  const knopf = (schluessel: string, art: string, ort: string | null, khz: number, titel: string) => {
    const an = f.verfuegbar && f.com1_aktiv_khz === khz;
    return (
      <button
        key={schluessel}
        className={`vt-frei__knopf${an ? " vt-frei__knopf--an" : ""}`}
        disabled={busy || !f.verfuegbar}
        title={f.verfuegbar ? titel : t("vatsim.frei.von_hand", { frequenz: frequenzText(khz) })}
        onClick={() => void funk({ art: "aktiv", com: 1, khz })}
      >
        <span className="vt-frei__art">{art}</span>
        {ort && <span className="vt-frei__ort">{ort}</span>}
        <span className="vt-frei__frequenz">{frequenzText(khz)}</span>
      </button>
    );
  };

  return (
    <div className="vt-frei" role="group" aria-label={t("vatsim.frei.titel")}>
      <span className="vt-frei__titel">{t("vatsim.frei.titel")}</span>
      {knopf("advisory", "ADVISORY", null, ADVISORY_KHZ, t("vatsim.frei.advisory_tipp"))}
      {plaetze.map((p) => {
        const k = ctaf[p];
        const titel = typeof k === "number" ? t("vatsim.frei.ctaf_tipp", { platz: p })
          : k === null ? t("vatsim.frei.kein_ctaf", { platz: p })
          : t("vatsim.frei.unbekannt", { platz: p });
        return knopf(p, "CTAF", p, k ?? ADVISORY_KHZ, titel);
      })}
      <span className="vt-frei__hinweis">{t("vatsim.frei.klick")}</span>
    </div>
  );
}
