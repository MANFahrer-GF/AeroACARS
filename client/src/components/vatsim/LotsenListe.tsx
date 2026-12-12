// Lotsenliste (T2, R3–R6, F1–F4): Gruppen Angeheftet / Hier / Route / Ziel,
// farbige Zeilen je Bereich, Marken (RUFT DICH, AUF COM1/2, STBY, NÄCHSTER,
// SELCAL, NEU). Ein Klick öffnet das Abstimm-Menü (COM1/COM2/STBY).
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { loadBoundaries, loadVatSpy, ratingLabel, type VatSpyData, type VatsimData } from "../../lib/vatsimKarte";
import { centerBand, centerEta, firUmrisse } from "../../lib/vatsimFir";
import { eigenerPilot, sharedMit } from "../../lib/vatsimNetz";
import {
  anheftungenPruefen, aufFrequenz, bereichVon, contactErledigt, contactMe, etaMarke, flughafenVon, gruppenFolge, gruppeVon, naechsterLotse, rang, SCHWALL_MS, selcalAktiv, sortieren, stationAusInfo, stationsname, type Gruppe, type LotseRoh,
} from "../../lib/vatsimLotsen";
import type { Anzeige } from "../../lib/vatsimEinstellungen";
import { frequenzGueltig, frequenzText, gespeichert, speichern, type Ausfuehren, type FunkSetzen, type VatsimStatus } from "../VatsimPanel";
import { geteiltSetzen } from "../../lib/vatsimGeteilt";

const ANGEHEFTET_SCHLUESSEL = "aeroacars.vatsim.angeheftet.v1";
const ANGEHEFTET_ABGEGEBEN = "aeroacars.vatsim.angeheftet.geteilt.v1";

/** Zeilenfarbe: APP und DEP teilen sich eine, FSS zählt zum Center. */
function farbe(callsign: string): string {
  const b = bereichVon(callsign);
  return b === "DEP" ? "app" : b === "FSS" ? "ctr" : ["DEL", "GND", "TWR", "APP", "CTR", "ATIS"].includes(b) ? b.toLowerCase() : "sonst";
}

/** Wie Handoff: neue Station blinkt etwa 5 s; zurück binnen 2 min = kein neues Öffnen. */
const NEU_BLINK_MS = 5_000;
const NEU_WIEDER_MS = 2 * 60_000;

/** Stand der NEU-Erkennung je Verbindung, außerhalb der Komponente: die Seite wird bei
 *  jedem Reiterwechsel neu eingehängt, sonst gälte jede Station dann als neu. */
let neuSpeicher: { verbindung: number | null; erstGesehen: number; vorher: Set<string>; weg: Map<string, number> } | null = null;
function neuStand(verbindung: number | null, jetzt: number) {
  if (!neuSpeicher || neuSpeicher.verbindung !== verbindung) {
    neuSpeicher = { verbindung, erstGesehen: jetzt, vorher: new Set(), weg: new Map() };
  }
  return neuSpeicher;
}

export function LotsenListe({ st, feed, funk, busy, ausfuehren, anzeige, chatMit, ungelesen, jetzt }: {
  st: VatsimStatus;
  feed: VatsimData | null;
  funk: FunkSetzen;
  busy: boolean;
  ausfuehren: Ausfuehren;
  anzeige: Anzeige;
  chatMit: (an: string) => void;
  ungelesen: (an: string) => number;
  jetzt: number;
}) {
  const { t } = useTranslation();
  const f = st.funk;
  const [angeheftet, setAngeheftet] = useState<string[]>(() => gespeichert(ANGEHEFTET_SCHLUESSEL, []));
  // R5 wie Handoff: ab 3.3.1 teilen PC und Tablet die angehefteten Lotsen über
  // AeroACARS. Hat AeroACARS noch keine, gibt dieses Gerät seine einmal ab.
  const fernAngeheftet = st.geteilt ? JSON.stringify(st.geteilt.angeheftet) : undefined;
  useEffect(() => {
    if (fernAngeheftet === undefined) return;
    const fern = JSON.parse(fernAngeheftet) as string[];
    const lokal = gespeichert<string[]>(ANGEHEFTET_SCHLUESSEL, []);
    if (fern.length === 0 && !gespeichert<boolean>(ANGEHEFTET_ABGEGEBEN, false) && lokal.length > 0) {
      // Erledigt erst, wenn AeroACARS den Umzug angenommen hat.
      void geteiltSetzen("angeheftet", lokal).then((ok) => { if (ok) speichern(ANGEHEFTET_ABGEGEBEN, true); });
      return;
    }
    speichern(ANGEHEFTET_ABGEGEBEN, true);
    setAngeheftet(fern);
    speichern(ANGEHEFTET_SCHLUESSEL, fern);
  }, [fernAngeheftet]);
  const [offen, setOffen] = useState<string | null>(null);
  // Stationsnamen („Langen Radar“) aus VatSpy: vPilot meldet nur Rufzeichen und Frequenz.
  const [namen, setNamen] = useState<VatSpyData | null>(null);
  // FIR-Umrisse für die Center-Zuständigkeit und ETA wie Handoff (vatsimFir.ts).
  const [geometrie, setGeometrie] = useState<Map<string, GeoJSON.Feature<GeoJSON.Polygon | GeoJSON.MultiPolygon>> | null>(null);
  useEffect(() => {
    let aktiv = true;
    loadBoundaries().then((g) => { if (aktiv) setGeometrie(g); }, () => undefined);
    return () => { aktiv = false; };
  }, []);
  const umrisse = useMemo(() => (namen?.firGrenzen && geometrie ? firUmrisse(namen.firGrenzen, geometrie) : null), [namen, geometrie]);
  useEffect(() => {
    // Ohne Abbruchsignal: der Abruf ist für alle gemeinsam zwischengespeichert,
    // ein Abbruch hier (StrictMode, schneller Tab-Wechsel) ließe alle Wartenden
    // leer ausgehen.
    let aktiv = true;
    loadVatSpy().then((d) => { if (aktiv) setNamen(d); }, () => undefined);
    return () => { aktiv = false; };
  }, []);

  // F4/R4 wie Handoff (`isNewStation`): neu ist eine Station, die nach dem
  // Verbindungsschwall (15 s) am Abflughafen öffnet, solange man noch nicht
  // abgehoben hat; sie blinkt etwa 5 s oder bis man sie antippt. Wer binnen
  // 2 min zurückkommt (FSD-Aussetzer), gilt nicht als neu.
  // Abflug und Ziel wie Handoff (ControllerRankingModel: vatsimPilot.Departure ?? flightPlan.Origin)
  // für die ganze Liste: aus dem eigenen VATSIM-Plan, sonst OFP/Buchung.
  const eigenerPlan = feed && st.netzwerk ? eigenerPilot(feed.pilots, st.netzwerk, sharedMit(st.netzwerk))?.flight_plan : null;
  const abflug = (eigenerPlan?.departure?.trim() || st.abflug)?.toUpperCase() ?? null;
  const ziel = (eigenerPlan?.arrival?.trim() || st.ziel)?.toUpperCase() ?? null;
  const flughaefen = useMemo(() => {
    const r = [abflug, ziel].filter((x): x is string => !!x);
    // Weitere Plätze aus dem Backend (z. B. Ausweichziel) bleiben dahinter.
    for (const x of st.flughaefen) if (!r.includes(x)) r.push(x);
    return r;
  }, [abflug, ziel, st.flughaefen]);
  const eingehaengt = useRef(false);
  const [neu, setNeu] = useState<Set<string>>(new Set());
  const zeitgeber = useRef<number[]>([]);
  useEffect(() => {
    const jetzt = Date.now();
    const da = new Set(Object.keys(st.lotsen));
    // Bekannte Stationen über das Neu-Einhängen der Seite hinweg (Reiterwechsel), je Verbindung.
    const s = neuStand(st.netzwerk?.seit_ms ?? null, jetzt);
    // Erster Lauf nach dem Einhängen: nur Ausgangsstand. Wer öffnete, während die Seite zu
    // war, ist nicht „neu“ (Handoff markiert nur die ersten 5 s nach dem Öffnen).
    // Weggefallene merken (auch über die zu gewesene Seite): Rückkehr binnen 2 min ist nicht neu.
    for (const c of s.vorher) if (!da.has(c)) s.weg.set(c, jetzt);
    if (!eingehaengt.current) {
      eingehaengt.current = true;
      s.vorher = da;
      return;
    }
    // Schwall wie Handoff ab Verbinden oder erstem Blick auf diese Verbindung (Modell angelegt).
    const imSchwall = jetzt - Math.max(st.netzwerk?.seit_ms ?? 0, s.erstGesehen) < SCHWALL_MS;
    const dazu = [...da].filter((c) => !s.vorher.has(c)).filter((c) => {
      const w = s.weg.get(c);
      s.weg.delete(c);
      return w === undefined || jetzt - w >= NEU_WIEDER_MS;
    });
    s.vorher = da;
    const neue = imSchwall || st.abgehoben || !abflug ? [] : dazu.filter((c) => flughafenVon(c) === abflug);
    if (neue.length === 0) return;
    setNeu((alt) => new Set([...alt, ...neue]));
    // Nicht beim nächsten Lauf abbrechen (die Liste ändert sich ständig), nur beim Abbau.
    zeitgeber.current.push(window.setTimeout(() => setNeu((alt) => new Set([...alt].filter((c) => !neue.includes(c)))), NEU_BLINK_MS));
  }, [st.lotsen, abflug, st.abgehoben, st.netzwerk?.seit_ms]);
  useEffect(() => () => zeitgeber.current.forEach((id) => window.clearTimeout(id)), []);

  const contact = useMemo(
    () => contactMe(st.nachrichten, jetzt, [f.com1_aktiv_khz, f.com2_aktiv_khz], st.lotsen, contactErledigt(st.sitzung)),
    [st.nachrichten, jetzt, f.com1_aktiv_khz, f.com2_aktiv_khz, st.lotsen, st.sitzung],
  );
  // Unbekannter Absender von „contact me“: eigene Zeile mit der Frequenz aus der Nachricht.
  const lotsen: LotseRoh[] = useMemo(() => {
    const l = Object.values(st.lotsen);
    for (const c of contact) if (!st.lotsen[c.callsign] && c.khz) l.push({ callsign: c.callsign, frequenz_khz: c.khz, lat: 0, lon: 0 });
    return l;
  }, [st.lotsen, contact]);
  const contactSet = useMemo(() => new Set(contact.map((c) => c.callsign)), [contact]);
  const contactText = useMemo(() => new Map(contact.map((c) => [c.callsign, c.text.trim()])), [contact]);
  const selcal = selcalAktiv(st.selcal, jetzt);
  const fir = useMemo(() => {
    if (!umrisse) return null;
    const gerastetCs = new Set(lotsen.filter((l) => aufFrequenz(l, f.com1_aktiv_khz) || aufFrequenz(l, f.com2_aktiv_khz)).map((l) => l.callsign));
    const band = centerBand(lotsen, f.position, umrisse, gerastetCs);
    return { band, eta: centerEta(band, f.position) };
  }, [umrisse, lotsen, f.position, f.com1_aktiv_khz, f.com2_aktiv_khz]);
  const naechster = useMemo(
    () => naechsterLotse(lotsen, f.position, flughaefen, f.com1_aktiv_khz, abflug, ziel, fir),
    [lotsen, f.position, flughaefen, f.com1_aktiv_khz, abflug, ziel, fir],
  );
  const imFeed = useMemo(() => new Map((feed?.controllers ?? []).map((c) => [c.callsign, c])), [feed]);
  const atisFeed = useMemo(() => new Map((feed?.atis ?? []).map((a) => [a.callsign, a])), [feed]);
  const sortiert = sortieren(lotsen, {
    com1: f.com1_aktiv_khz, com2: f.com2_aktiv_khz, standby: [f.com1_standby_khz, f.com2_standby_khz], contact: contactSet, selcal, naechster,
  });
  // Mit Kopplung zählt jede Frequenz, auf der man den Lotsen von hier erreicht (vatsimKopplung.ts).
  const gerastet = (l: LotseRoh) => aufFrequenz(l, f.com1_aktiv_khz) || aufFrequenz(l, f.com2_aktiv_khz);
  const sichtbar = sortiert.filter((l) => !(anzeige.gerasteteAusblenden && gerastet(l)));

  // Anheftung verfällt nach 5 min offline (wie Handoff); nur verbunden, sonst ist die Liste leer.
  const verbundenJa = !!st.netzwerk;
  useEffect(() => {
    if (!verbundenJa) return;
    const n = anheftungenPruefen(angeheftet, new Set(lotsen.map((l) => l.callsign)), jetzt);
    if (!n) return;
    setAngeheftet(n);
    speichern(ANGEHEFTET_SCHLUESSEL, n);
    void geteiltSetzen("angeheftet", n);
  }, [verbundenJa, angeheftet, lotsen, jetzt]);
  const heften = (cs: string) => {
    const n = angeheftet.includes(cs) ? angeheftet.filter((c) => c !== cs) : [...angeheftet, cs];
    setAngeheftet(n);
    speichern(ANGEHEFTET_SCHLUESSEL, n);
    void geteiltSetzen("angeheftet", n);
  };
  // Wie Handoff: Antippen beendet nur das Blinken einer neuen Station; „contact me“
  // bleibt, bis gerastet oder nach 5 min.
  const quittieren = (cs: string) => {
    setNeu((alt) => {
      if (!alt.has(cs)) return alt;
      const n = new Set(alt);
      n.delete(cs);
      return n;
    });
  };
  const abstimmen = (l: LotseRoh, art: "aktiv" | "standby", com: 1 | 2) => {
    void funk({ art, com, khz: l.frequenz_khz });
    quittieren(l.callsign);
    setOffen(null);
  };

  const marken = (l: LotseRoh): [string, string][] => {
    const m: [string, string][] = [];
    if (contactSet.has(l.callsign)) m.push(["ruft", t("vatsim.lotsen.ruft_dich")]);
    if (aufFrequenz(l, f.com1_aktiv_khz)) m.push(["com", t("vatsim.lotsen.auf_com", { com: 1 })]);
    else if (aufFrequenz(l, f.com2_aktiv_khz)) m.push(["com", t("vatsim.lotsen.auf_com", { com: 2 })]);
    else if (aufFrequenz(l, f.com1_standby_khz) || aufFrequenz(l, f.com2_standby_khz)) m.push(["stby", "STBY"]);
    if (naechster.sicher === l.callsign) m.push(["naechster", t("vatsim.lotsen.naechster")]);
    else if (naechster.wahrscheinlich.includes(l.callsign)) m.push(["naechster", t("vatsim.lotsen.wahrscheinlich")]);
    const eta = etaMarke(naechster.etaJe?.[l.callsign]);
    if (eta) m.push(["eta", eta]);
    if (selcal === l.callsign) m.push(["selcal", "SELCAL"]);
    if (neu.has(l.callsign) && !gerastet(l)) m.push(["neu", t("vatsim.lotsen.neu")]);
    return m;
  };

  const titel: Record<Gruppe, string> = {
    aktiv: t("vatsim.lotsen.gruppe_aktiv"),
    fest: t("vatsim.lotsen.gruppe_fest"),
    hier: t("vatsim.lotsen.gruppe_hier", { icao: abflug ?? "" }),
    route: t("vatsim.lotsen.gruppe_route"),
    ziel: t("vatsim.lotsen.gruppe_ziel", { icao: ziel ?? "" }),
  };
  const gruppen = gruppenFolge(st.abgehoben).map((id) => ({ id, titel: titel[id] }));
  // Stufen 1–4 wie Handoff über allen Gruppen: abgestimmt, Standby, „contact me“, SELCAL.
  const rangK = { com1: f.com1_aktiv_khz, com2: f.com2_aktiv_khz, standby: [f.com1_standby_khz, f.com2_standby_khz], contact: contactSet, selcal, naechster };
  const aktivSet = new Set(lotsen.filter((l) => rang(l, rangK) <= 4).map((l) => l.callsign));
  const naechsterText = naechster.sicher
    ? // Dieselbe ETA wie die Marke an der Zeile (eine Quelle, kein „in ca. 0 min“ neben „ETA <1′“).
      [t("vatsim.lotsen.naechster_ist", { cs: naechster.sicher }), etaMarke(naechster.etaJe?.[naechster.sicher])].filter(Boolean).join(" · ")
    : "";
  const funkMoeglich = f.verfuegbar;

  return (
    <div className="vt-lotsen" onClick={() => setOffen(null)}>
      <div className="vt-abschnitt">
        <span>{t("vatsim.lotsen.titel", { anzahl: lotsen.length })}</span>
        <span className="vt-dim">{naechsterText}</span>
      </div>
      {lotsen.length === 0 && <p className="vt-dim">{t("vatsim.lotsen.keine")}</p>}
      {gruppen.map((g) => {
        const zeilen = sichtbar.filter((l) => gruppeVon(l.callsign, abflug, ziel, angeheftet, aktivSet) === g.id);
        if (zeilen.length === 0) return null;
        return (
          <div key={g.id}>
            <div className="vt-gruppe">{g.titel}</div>
            {zeilen.map((l) => {
              const ms = marken(l);
              const info = imFeed.get(l.callsign);
              // Wie Handoff: eigene Info-Zeile des Lotsen zuerst, sonst VatSpy-Name.
              const station = stationAusInfo(info?.text_atis) ?? stationsname(l.callsign, namen);
              const atis = atisFeed.get(l.callsign);
              const fest = angeheftet.includes(l.callsign);
              const n = ungelesen(l.callsign);
              const ruft = ms.some(([k]) => k === "ruft");
              return (
                <div key={l.callsign} className="vt-zeile-huelle" onClick={(e) => e.stopPropagation()}>
                  <div
                    role="button"
                    tabIndex={0}
                    aria-expanded={offen === l.callsign}
                    className={`vt-zeile vt-zeile--${farbe(l.callsign)}${ruft ? " vt-zeile--ruft" : ""}${neu.has(l.callsign) && !gerastet(l) ? " vt-zeile--neu" : ""}`}
                    onClick={() => {
                      quittieren(l.callsign);
                      setOffen(offen === l.callsign ? null : l.callsign);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        setOffen(offen === l.callsign ? null : l.callsign);
                      }
                    }}
                  >
                    <span className="vt-zeile__ruf">
                      {l.callsign}
                      <span className="vt-marken">{ms.map(([k, text]) => <span key={k} className={`vt-marke vt-marke--${k}`}>{text}</span>)}</span>
                    </span>
                    <span className="vt-zeile__freq">{frequenzText(l.frequenz_khz)}</span>
                    {/* Gekoppelte Frequenzen (Thomas 12.12.2026) als eigene Zeile darunter; die gerastete ist hervorgehoben. */}
                    {l.weitere?.length ? (
                      <span className="vt-zeile__weitere" title={t("vatsim.lotsen.weitere_titel")}>
                        <span>{t("vatsim.lotsen.weitere_kurz")}</span>
                        {l.weitere.map((k) => (
                          <span key={k} className={k === f.com1_aktiv_khz || k === f.com2_aktiv_khz ? "vt-zeile__weitere--an" : undefined}>{frequenzText(k)}</span>
                        ))}
                      </span>
                    ) : null}
                    <span className="vt-zeile__wer">
                      <span>{atis?.code ? t("vatsim.lotsen.information", { kennung: atis.code }) : station ?? info?.name ?? ""}</span>
                      {/* Lotsenname klein darunter wie in der iPad-App (Tablet hat kein Hover). */}
                      {!atis?.code && station && info?.name ? <span className="vt-zeile__lotse">{info.name}</span> : null}
                    </span>
                    {ruft && contactText.get(l.callsign) ? <span className="vt-zeile__ruftext">{contactText.get(l.callsign)}</span> : null}
                    <span className="vt-rating">{info && info.rating > 0 ? ratingLabel(info.rating) : bereichVon(l.callsign) === "ATIS" ? "ATIS" : ""}</span>
                    <button
                      className={`vt-icon${fest ? " vt-icon--an" : ""}`}
                      aria-pressed={fest}
                      aria-label={fest ? t("vatsim.lotsen.loesen") : t("vatsim.lotsen.anheften")}
                      title={fest ? t("vatsim.lotsen.loesen") : t("vatsim.lotsen.anheften")}
                      onClick={(e) => {
                        e.stopPropagation();
                        heften(l.callsign);
                      }}
                    >
                      <svg viewBox="0 0 24 24" width="18" height="18" fill={fest ? "currentColor" : "none"} stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d="M9 4h6l-1 6 3 3H7l3-3z" /><path d="M12 13v7" /></svg>
                    </button>
                    <button
                      className="vt-icon"
                      disabled={!st.netzwerk}
                      aria-label={t("vatsim.lotsen.nachricht")}
                      title={t("vatsim.lotsen.nachricht")}
                      onClick={(e) => {
                        e.stopPropagation();
                        quittieren(l.callsign);
                        chatMit(l.callsign);
                      }}
                    >
                      <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d="M4 5h16v11H9l-5 4z" /></svg>
                      {n > 0 && <span className="vt-zahl">{n}</span>}
                    </button>
                  </div>
                  {offen === l.callsign && (
                    <div className="vt-pop" role="dialog" aria-label={l.callsign}>
                      <div className="vt-pop__kopf">
                        {l.callsign} · {frequenzText(l.frequenz_khz)}
                        <button className="vt-x" onClick={() => setOffen(null)} aria-label={t("vatsim.schliessen")}>✕</button>
                      </div>
                      {info?.name && <div className="vt-dim vt-klein vt-pop__unter">{[info.name, info.rating > 0 ? ratingLabel(info.rating) : null].filter(Boolean).join(" · ")}</div>}
                      {l.weitere?.length ? <div className="vt-dim vt-klein vt-pop__unter">{t("vatsim.lotsen.weitere_lang", { liste: l.weitere.map(frequenzText).join(" · ") })}</div> : null}
                      {funkMoeglich && frequenzGueltig(l.frequenz_khz) ? (
                        <div className="vt-pop__raster">
                          <button className="button button--primary" disabled={busy} onClick={() => abstimmen(l, "aktiv", 1)}>COM1</button>
                          <button className="button button--primary" disabled={busy} onClick={() => abstimmen(l, "aktiv", 2)}>COM2</button>
                          <button className="button button--secondary" disabled={busy} onClick={() => abstimmen(l, "standby", 1)}>STBY 1</button>
                          <button className="button button--secondary" disabled={busy} onClick={() => abstimmen(l, "standby", 2)}>STBY 2</button>
                        </div>
                      ) : (
                        <p className="vt-dim vt-klein">{t("vatsim.funk.nicht_verfuegbar")}</p>
                      )}
                      <div className="vt-pop__zeile">
                        <button className="button button--ghost" disabled={!st.netzwerk} onClick={() => { chatMit(l.callsign); setOffen(null); }}>{t("vatsim.lotsen.nachricht")}</button>
                        <button className="button button--ghost" disabled={busy || !st.netzwerk} onClick={() => void ausfuehren("vatsim_atis_anfordern", { rufzeichen: l.callsign })}>
                          {bereichVon(l.callsign) === "ATIS" ? t("vatsim.lotsen.atis_lesen") : t("vatsim.lotsen.info")}
                        </button>
                      </div>
                      {/* Antwort auf „Info“/„ATIS lesen“ steht hier, für jede Station (nicht nur Abflug/Ziel im Wetter-Reiter). */}
                      {st.atis[l.callsign]?.zeilen.length ? (
                        <div className="vt-pop__info" role="note">{st.atis[l.callsign].zeilen.join("\n")}</div>
                      ) : info?.text_atis?.length ? (
                        // Ohne Anfrage schon da: Info-Zeilen aus dem Feed (wie Handoff im Abstimm-Menü).
                        <div className="vt-pop__info" role="note">{info.text_atis.join("\n")}</div>
                      ) : null}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        );
      })}
    </div>
  );
}
