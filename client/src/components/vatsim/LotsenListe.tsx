// Lotsenliste (T2, R3–R6, F1–F4): Gruppen Angeheftet / Hier / Route / Ziel,
// farbige Zeilen je Bereich, Marken (RUFT DICH, AUF COM1/2, STBY, NÄCHSTER,
// SELCAL, NEU). Ein Klick öffnet das Abstimm-Menü (COM1/COM2/STBY).
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ratingLabel, type VatsimData } from "../../lib/vatsimKarte";
import {
  bereichVon, contactMe, gruppeVon, naechsterLotse, SCHWALL_MS, selcalAktiv, sortieren, type Gruppe, type LotseRoh,
} from "../../lib/vatsimLotsen";
import type { Anzeige } from "../../lib/vatsimEinstellungen";
import { frequenzGueltig, frequenzText, gespeichert, speichern, type Ausfuehren, type FunkSetzen, type VatsimStatus } from "../VatsimPanel";

const ANGEHEFTET_SCHLUESSEL = "aeroacars.vatsim.angeheftet.v1";

/** Zeilenfarbe: APP und DEP teilen sich eine, FSS zählt zum Center. */
function farbe(callsign: string): string {
  const b = bereichVon(callsign);
  return b === "DEP" ? "app" : b === "FSS" ? "ctr" : ["DEL", "GND", "TWR", "APP", "CTR", "ATIS"].includes(b) ? b.toLowerCase() : "sonst";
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
  const [offen, setOffen] = useState<string | null>(null);
  const [gesehen, setGesehen] = useState<Set<string>>(new Set());

  // F4: „neu“ nur für Lotsen, die nach dem Verbindungsschwall (15 s) dazukommen.
  const bekannt = useRef<Set<string>>(new Set());
  const verbundenSeit = useRef<number>(Date.now());
  const [neu, setNeu] = useState<Set<string>>(new Set());
  useEffect(() => {
    const jetztDa = Object.keys(st.lotsen);
    const imSchwall = Date.now() - verbundenSeit.current < SCHWALL_MS;
    const dazu = jetztDa.filter((c) => !bekannt.current.has(c));
    jetztDa.forEach((c) => bekannt.current.add(c));
    if (!imSchwall && dazu.length) setNeu((alt) => new Set([...alt, ...dazu]));
  }, [st.lotsen]);

  const contact = useMemo(
    () => contactMe(st.nachrichten, jetzt, [f.com1_aktiv_khz, f.com2_aktiv_khz], st.lotsen),
    [st.nachrichten, jetzt, f.com1_aktiv_khz, f.com2_aktiv_khz, st.lotsen],
  );
  // Unbekannter Absender von „contact me“: eigene Zeile mit der Frequenz aus der Nachricht.
  const lotsen: LotseRoh[] = useMemo(() => {
    const l = Object.values(st.lotsen);
    for (const c of contact) if (!st.lotsen[c.callsign] && c.khz) l.push({ callsign: c.callsign, frequenz_khz: c.khz, lat: 0, lon: 0 });
    return l;
  }, [st.lotsen, contact]);
  const contactSet = useMemo(() => new Set(contact.map((c) => c.callsign)), [contact]);
  const selcal = selcalAktiv(st.selcal, jetzt);
  const naechster = useMemo(
    () => naechsterLotse(lotsen, f.position, st.flughaefen, f.com1_aktiv_khz, st.abflug, st.ziel),
    [lotsen, f.position, st.flughaefen, f.com1_aktiv_khz, st.abflug, st.ziel],
  );
  const imFeed = useMemo(() => new Map((feed?.controllers ?? []).map((c) => [c.callsign, c])), [feed]);
  const atisFeed = useMemo(() => new Map((feed?.atis ?? []).map((a) => [a.callsign, a])), [feed]);
  const sortiert = sortieren(lotsen, {
    com1: f.com1_aktiv_khz, com2: f.com2_aktiv_khz, standby: [f.com1_standby_khz, f.com2_standby_khz], contact: contactSet, selcal, naechster,
  });
  const gerastet = (l: LotseRoh) => l.frequenz_khz === f.com1_aktiv_khz || l.frequenz_khz === f.com2_aktiv_khz;
  const sichtbar = sortiert.filter((l) => !(anzeige.gerasteteAusblenden && gerastet(l)));

  const heften = (cs: string) => {
    const n = angeheftet.includes(cs) ? angeheftet.filter((c) => c !== cs) : [...angeheftet, cs];
    setAngeheftet(n);
    speichern(ANGEHEFTET_SCHLUESSEL, n);
  };
  const quittieren = (cs: string) => {
    setGesehen((g) => new Set(g).add(cs));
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
    if (contactSet.has(l.callsign) && !gesehen.has(l.callsign)) m.push(["ruft", t("vatsim.lotsen.ruft_dich")]);
    if (l.frequenz_khz === f.com1_aktiv_khz) m.push(["com", t("vatsim.lotsen.auf_com", { com: 1 })]);
    else if (l.frequenz_khz === f.com2_aktiv_khz) m.push(["com", t("vatsim.lotsen.auf_com", { com: 2 })]);
    else if (l.frequenz_khz === f.com1_standby_khz || l.frequenz_khz === f.com2_standby_khz) m.push(["stby", "STBY"]);
    if (naechster.sicher === l.callsign) m.push(["naechster", t("vatsim.lotsen.naechster")]);
    else if (naechster.wahrscheinlich.includes(l.callsign)) m.push(["naechster", t("vatsim.lotsen.wahrscheinlich")]);
    if (selcal === l.callsign) m.push(["selcal", "SELCAL"]);
    if (neu.has(l.callsign)) m.push(["neu", t("vatsim.lotsen.neu")]);
    return m;
  };

  const gruppen: { id: Gruppe; titel: string }[] = [
    { id: "fest", titel: t("vatsim.lotsen.gruppe_fest") },
    { id: "hier", titel: t("vatsim.lotsen.gruppe_hier", { icao: st.abflug ?? "" }) },
    { id: "route", titel: t("vatsim.lotsen.gruppe_route") },
    { id: "ziel", titel: t("vatsim.lotsen.gruppe_ziel", { icao: st.ziel ?? "" }) },
  ];
  const naechsterText = naechster.sicher
    ? naechster.etaMin !== null
      ? t("vatsim.lotsen.naechster_eta", { cs: naechster.sicher, min: naechster.etaMin })
      : t("vatsim.lotsen.naechster_ist", { cs: naechster.sicher })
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
        const zeilen = sichtbar.filter((l) => gruppeVon(l.callsign, st.abflug, st.ziel, angeheftet) === g.id);
        if (zeilen.length === 0) return null;
        return (
          <div key={g.id}>
            <div className="vt-gruppe">{g.titel}</div>
            {zeilen.map((l) => {
              const ms = marken(l);
              const info = imFeed.get(l.callsign);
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
                    className={`vt-zeile vt-zeile--${farbe(l.callsign)}${ruft ? " vt-zeile--ruft" : ""}${neu.has(l.callsign) ? " vt-zeile--neu" : ""}`}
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
                    <span className="vt-zeile__wer">
                      <span>{atis?.code ? t("vatsim.lotsen.information", { kennung: atis.code }) : info?.name ?? ""}</span>
                    </span>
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
