// Funkleiste (T1, R7–R10): Kacheln COM1, COM2, Transponder. Die große Zahl
// öffnet das Tastenfeld; SENDEN/HÖREN schalten, „Tauschen“ tauscht aktiv
// und Standby. Ohne MSFS-Werte (X-Plane, kein Sim) bleibt nur der Hinweis.
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Anzeige } from "../../lib/vatsimEinstellungen";
import { frequenzAusEingabe, frequenzRoh, frequenzText, squawkAusEingabe, type FunkSetzen, type VatsimFunk } from "../VatsimPanel";

export type Ziel = "COM1" | "COM2" | "XPDR";

/** Transponder sendet Höhe (Mode C/S)? `null` = unbekannt. */
export function modeCAn(modus: string | null): boolean | null {
  if (!modus) return null;
  const m = modus.toUpperCase();
  if (["ALT", "TA", "TA-RA", "TARA", "ON", "XPNDR", "AUTO"].includes(m)) return true;
  if (["STBY", "STANDBY", "OFF", "TEST", "GND"].includes(m)) return false;
  return null;
}

/** 25-kHz-Raster: mehrdeutige Fünfstellige auf den nächsten 25-kHz-Kanal (12172 → 121.725). */
export function frequenzMitRaster(ziffern: string, raster: Anzeige["raster"]): number | null {
  const khz = frequenzAusEingabe(ziffern);
  if (khz === null || raster === "833") return khz;
  return khz % 25 === 0 ? khz : null;
}

/** Warum eine Eingabe nicht geht, wie Handoff (FrequencyTuneSheet.validationError):
 *  außerhalb des Bands, oder kein Kanal im gewählten Raster, mit dem anderen Raster
 *  als Vorschlag nur, wenn es die Eingabe annähme. */
export function frequenzFehler(ziffern: string, raster: Anzeige["raster"]): "band" | "raster" | "raster_wechsel" | null {
  if (ziffern.length < 3 || frequenzMitRaster(ziffern, raster) !== null) return null;
  const khz = frequenzRoh(ziffern);
  if (khz === null) return null;
  if (khz < 118000 || khz > 136990) return "band";
  return frequenzMitRaster(ziffern, raster === "833" ? "25" : "833") !== null ? "raster_wechsel" : "raster";
}

function Chip({ an, art, onClick, children, gesperrt }: { an: boolean; art: "tx" | "rx"; onClick: () => void; children: string; gesperrt?: boolean }) {
  return (
    <button className={`vt-chip vt-chip--knopf${an ? ` vt-chip--${art}` : ""}`} aria-pressed={an} disabled={gesperrt} onClick={onClick}>
      {children}
    </button>
  );
}

export function Funkleiste({ f, funk, busy, nurHoeren, onTippen, onModeC, onIdent }: {
  f: VatsimFunk;
  funk: FunkSetzen;
  busy: boolean;
  /** Observer (Kodex C3): nichts senden, Transponder gesperrt. */
  nurHoeren: boolean;
  onTippen: (z: Ziel) => void;
  onModeC: (an: boolean) => void;
  onIdent: () => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [identBis, setIdentBis] = useState(0);
  if (!f.verfuegbar) return <div className="vt-karte vt-dim">{t("vatsim.funk.nicht_verfuegbar")}</div>;
  const dunkel = f.strom === false;
  const com = (n: 1 | 2) => {
    const a = n === 1 ? f.com1_aktiv_khz : f.com2_aktiv_khz;
    const s = n === 1 ? f.com1_standby_khz : f.com2_standby_khz;
    const hoert = (n === 1 ? f.com1_hoert : f.com2_hoert) === true;
    const ziel: Ziel = n === 1 ? "COM1" : "COM2";
    return (
      <div className="vt-kachel">
        <span className="vt-kachel__name">
          COM{n}
          <Chip an={f.sendet === n} art="tx" gesperrt={busy || nurHoeren} onClick={() => void funk({ art: "senden", com: n })}>{t("vatsim.funk.senden")}</Chip>
          <Chip an={hoert} art="rx" gesperrt={busy} onClick={() => void funk({ art: "hoeren", com: n, an: !hoert })}>{t("vatsim.funk.hoeren")}</Chip>
        </span>
        <button className="vt-kachel__gross" title={t("vatsim.funk.eintippen")} aria-label={t("vatsim.funk.com_einstellen", { com: n })} onClick={() => onTippen(ziel)}>
          {a ? frequenzText(a) : "---.---"} <span className="vt-stift">✎</span>
        </button>
        <span className="vt-kachel__fuss">
          <button className="vt-kachel__klein" onClick={() => onTippen(ziel)}>STBY {s ? frequenzText(s) : "---.---"}</button>
          <button className="vt-mini" disabled={busy} onClick={() => void funk({ art: "tauschen", com: n })}>⇅ {t("vatsim.funk.tauschen")}</button>
        </span>
      </div>
    );
  };
  const modeC = modeCAn(f.xpdr_modus);
  const ident = identBis > Date.now();
  return (
    <div className={`vt-funk${dunkel ? " vt-funk--dunkel" : ""}`}>
      {dunkel && <div className="vt-funk__strom">{t("vatsim.funk.kein_strom")}</div>}
      {com(1)}
      {com(2)}
      <div className="vt-kachel">
        <span className="vt-kachel__name">
          {t("vatsim.funk.transponder")}
          <button
            className={`vt-chip vt-chip--knopf${modeC ? " vt-chip--rx" : ""}`}
            disabled={busy || nurHoeren}
            aria-pressed={modeC === true}
            title={f.xpdr_modus ? t("vatsim.funk.modus_im_sim", { modus: f.xpdr_modus }) : undefined}
            onClick={() => onModeC(modeC !== true)}
          >
            {modeC === null ? t("vatsim.funk.modus_unbekannt") : modeC ? "MODE C" : "STANDBY"}
          </button>
        </span>
        <button className="vt-kachel__gross" disabled={nurHoeren} aria-label={t("vatsim.funk.squawk_einstellen")} onClick={() => onTippen("XPDR")}>
          {f.squawk !== null ? String(f.squawk).padStart(4, "0") : "----"} <span className="vt-stift">✎</span>
        </button>
        <span className="vt-kachel__fuss">
          <span className="vt-dim vt-klein0">{ident ? t("vatsim.funk.ident_gesendet") : ""}</span>
          <button
            className={`vt-mini vt-mini--stark${ident ? " vt-mini--an" : ""}`}
            disabled={busy || nurHoeren}
            onClick={async () => {
              // „gesendet“ erst, wenn vPilot das IDENT angenommen hat.
              if (!(await onIdent())) return;
              setIdentBis(Date.now() + 2500);
              window.setTimeout(() => setIdentBis(0), 2600);
            }}
          >
            IDENT
          </button>
        </span>
      </div>
    </div>
  );
}

/** Anzeige der Ziffern im Tastenfeld: fehlende Stellen als Unterstrich. */
function anzeigeFrequenz(ziffern: string, khz: number | null): string {
  if (khz) return frequenzText(khz);
  const z = /^1[0-3]/.test(ziffern) || ziffern === "1" ? ziffern : `1${ziffern}`;
  const v = (z + "______").slice(0, 6);
  return `${v.slice(0, 3)}.${v.slice(3)}`;
}

export function Tastenfeld({ ziel, f, raster, funk, zu }: { ziel: Ziel; f: VatsimFunk; raster: Anzeige["raster"]; funk: FunkSetzen; zu: () => void }) {
  const { t, i18n } = useTranslation();
  const xpdr = ziel === "XPDR";
  const max = xpdr ? 4 : 6;
  // Wie Handoff (FrequencyTuneSheet.prefill): mit der aktiven Frequenz vorbelegt, CLR leert.
  const [z, setZ] = useState(() => {
    const k = xpdr ? null : ziel === "COM2" ? f.com2_aktiv_khz : f.com1_aktiv_khz;
    return k ? String(k) : "";
  });
  // R9 wie Handoff (SPACING-Knopf): Raster für diese Eingabe umschalten; Vorgabe aus den Einstellungen.
  const [r, setR] = useState<Anzeige["raster"]>(raster);
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key === "Escape") zu();
      else if (/^[0-9]$/.test(e.key) && (!xpdr || e.key <= "7")) setZ((a) => (a + e.key).slice(0, max));
      else if (e.key === "Backspace") setZ((a) => a.slice(0, -1));
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [xpdr, max, zu]);
  const khz = xpdr ? null : frequenzMitRaster(z, r);
  const fehler = xpdr ? null : frequenzFehler(z, r);
  const rasterText = (x: Anzeige["raster"]) => (x === "833" ? new Intl.NumberFormat(i18n.language).format(8.33) : "25");
  const code = xpdr ? squawkAusEingabe(z) : null;
  const n = ziel === "COM2" ? 2 : 1;
  const setzen = (art: "aktiv" | "standby") => {
    if (xpdr && code !== null) void funk({ art: "squawk", code });
    else if (khz !== null) void funk({ art, com: n, khz });
    zu();
  };
  const tippen = (d: string) => setZ((a) => (a + d).slice(0, max));
  const jetzt = xpdr
    ? f.squawk !== null ? String(f.squawk).padStart(4, "0") : "----"
    : `${frequenzText((n === 1 ? f.com1_aktiv_khz : f.com2_aktiv_khz) ?? 0)} · STBY ${frequenzText((n === 1 ? f.com1_standby_khz : f.com2_standby_khz) ?? 0)}`;
  const titel = xpdr ? t("vatsim.funk.transponder_titel") : t("vatsim.funk.com_einstellen", { com: n });
  return (
    <div className="vt-scrim" onClick={zu}>
      <div className="vt-dialog" role="dialog" aria-label={titel} onClick={(e) => e.stopPropagation()}>
        <div className="vt-dialog__kopf">
          <b>{titel}</b>
          <button className="vt-x" onClick={zu} aria-label={t("vatsim.schliessen")}>✕</button>
        </div>
        <div className="vt-dim vt-klein">{t("vatsim.funk.jetzt", { wert: jetzt })}</div>
        <div className={`vt-dialog__anzeige${!xpdr && z.length >= 3 && khz === null ? " vt-dialog__anzeige--falsch" : ""}`} aria-live="polite">
          {xpdr ? (z + "____").slice(0, 4) : z ? anzeigeFrequenz(z, khz) : "___.___"}
        </div>
        {!xpdr && fehler && (
          <div className="vt-klein vt-dialog__fehler" role="alert">
            {fehler === "band"
              ? t("vatsim.funk.fehler_band")
              : t(fehler === "raster_wechsel" ? "vatsim.funk.fehler_raster_wechsel" : "vatsim.funk.fehler_raster", {
                  raster: rasterText(r), anderes: rasterText(r === "833" ? "25" : "833"),
                })}
          </div>
        )}
        <div className="vt-tasten">
          {["1", "2", "3", "4", "5", "6", "7", "8", "9"].map((d) => (
            <button key={d} className="vt-taste" disabled={xpdr && d > "7"} onClick={() => tippen(d)}>{d}</button>
          ))}
          <button className="vt-taste vt-taste--clr" onClick={() => setZ("")}>CLR</button>
          <button className="vt-taste" onClick={() => tippen("0")}>0</button>
          <button className="vt-taste" aria-label={t("vatsim.funk.zurueck")} onClick={() => setZ((a) => a.slice(0, -1))}>⌫</button>
        </div>
        {xpdr ? (
          <>
            <div className="vt-schnell">
              {["2000", "1000", "7000", "1200"].map((c) => (
                <button key={c} className="button button--ghost" onClick={() => setZ(c)}>{c}</button>
              ))}
            </div>
            <div className="vt-dialog__fuss">
              <button className="button button--ghost" onClick={zu}>{t("vatsim.abbrechen")}</button>
              <button className="button button--primary" disabled={code === null} onClick={() => setzen("aktiv")}>{t("vatsim.funk.code_setzen")}</button>
            </div>
          </>
        ) : (
          <div className="vt-dialog__fuss vt-dialog__fuss--drei">
            <button
              className="button button--ghost vt-raster"
              aria-label={t("vatsim.funk.raster_umschalten")}
              title={t("vatsim.funk.raster_umschalten")}
              onClick={() => setR(r === "833" ? "25" : "833")}
            >
              {t("vatsim.funk.raster_wert", { wert: rasterText(r) })}
            </button>
            <button className="button button--ghost" onClick={zu}>{t("vatsim.abbrechen")}</button>
            <button className="button button--secondary" disabled={khz === null} onClick={() => setzen("standby")}>{t("vatsim.funk.auf_standby")}</button>
            <button className="button button--primary" disabled={khz === null} onClick={() => setzen("aktiv")}>{t("vatsim.funk.aktiv_setzen")}</button>
          </div>
        )}
        <p className="vt-dim vt-klein">{xpdr ? t("vatsim.funk.hilfe_xpdr") : t("vatsim.funk.hilfe_frequenz")}</p>
      </div>
    </div>
  );
}
