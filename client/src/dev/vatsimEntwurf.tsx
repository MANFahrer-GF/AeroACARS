// DESIGN-ENTWURF (nur Vorschau, nicht im Client): VATSIM-Seite, eigene
// Pilot-Ears-Seite und VATSIM-Einstellungen. Zum Abstimmen mit Thomas, bevor
// der Client umgebaut wird. Aufruf: vatsim-entwurf.html (vite.vatsim.config.mjs).
// Alles ist bedienbar und ändert den Zustand der Vorschau; nichts geht an
// einen Simulator. Vorbild: die iPad-App vPilot Remote (Handoff-Plugin).
import { StrictMode, useEffect, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "../App.css";
import "./vatsimEntwurf.css";
import { frequenzAusEingabe } from "../components/VatsimPanel";

document.documentElement.dataset.theme = new URLSearchParams(location.search).get("theme") ?? "dark";

type Seite = "vatsim" | "pilotears" | "einstellungen";
type Bereich = "del" | "gnd" | "twr" | "app" | "ctr" | "atis";

interface Lotse {
  ruf: string;
  khz: number;
  name: string;
  station: string;
  rating: string;
  bereich: Bereich;
  ruft?: boolean;
  naechster?: boolean;
  neu?: boolean;
  selcal?: boolean;
  ungelesen?: number;
  gruppe: "hier" | "route" | "ziel";
}

const LOTSEN: Lotse[] = [
  { ruf: "EDDF_TWR", khz: 119900, name: "Jonas M.", station: "Frankfurt Tower", rating: "S3", bereich: "twr", ruft: true, ungelesen: 1, gruppe: "hier" },
  { ruf: "EDDF_N_GND", khz: 121800, name: "Lea K.", station: "Frankfurt Ground", rating: "S2", bereich: "gnd", gruppe: "hier" },
  { ruf: "EDDF_DEL", khz: 121905, name: "Tim R.", station: "Frankfurt Delivery", rating: "S1", bereich: "del", gruppe: "hier" },
  { ruf: "EDDF_ATIS", khz: 118025, name: "Information K", station: "Frankfurt ATIS", rating: "ATIS", bereich: "atis", gruppe: "hier" },
  { ruf: "EDDF_N_DEP", khz: 120155, name: "Markus B.", station: "Langen Radar", rating: "C1", bereich: "app", naechster: true, gruppe: "route" },
  { ruf: "EDGG_KTG_CTR", khz: 124725, name: "Sarah W.", station: "Langen Radar", rating: "C1", bereich: "ctr", selcal: true, gruppe: "route" },
  { ruf: "EBBU_W_CTR", khz: 128205, name: "Pieter V.", station: "Brussels Control", rating: "C1", bereich: "ctr", neu: true, gruppe: "route" },
  { ruf: "LON_S_CTR", khz: 129425, name: "Oliver P.", station: "London Control", rating: "C3", bereich: "ctr", gruppe: "route" },
  { ruf: "EGLL_N_APP", khz: 119725, name: "Emma S.", station: "Heathrow Director", rating: "S3", bereich: "app", gruppe: "ziel" },
  { ruf: "EGLL_N_TWR", khz: 118505, name: "James H.", station: "Heathrow Tower", rating: "S2", bereich: "twr", gruppe: "ziel" },
];

interface Funk {
  c1a: number;
  c1s: number;
  c2a: number;
  c2s: number;
  sendet: 1 | 2;
  hoert1: boolean;
  hoert2: boolean;
  squawk: string;
  modeC: boolean;
  ident: boolean;
}

const fmt = (khz: number) => (khz / 1000).toFixed(3);

const frequenzAus = frequenzAusEingabe;

function anzeigeFrequenz(ziffern: string): string {
  const khz = frequenzAusEingabe(ziffern);
  if (khz) return fmt(khz);
  const z = /^1[0-3]/.test(ziffern) || ziffern === "1" ? ziffern : `1${ziffern}`;
  const v = (z + "______").slice(0, 6);
  return `${v.slice(0, 3)}.${v.slice(3)}`;
}

function Chip({ an, art, onClick, children }: { an: boolean; art: "tx" | "rx"; onClick: () => void; children: ReactNode }) {
  return (
    <button className={`ve-chip ve-chip--knopf${an ? ` ve-chip--${art}` : ""}`} onClick={onClick} title={an ? "eingeschaltet" : "ausgeschaltet"}>
      {children}
    </button>
  );
}

function Funkleiste({ funk, setFunk, tippen }: { funk: Funk; setFunk: (f: Funk) => void; tippen: (was: "COM1" | "COM2" | "XPDR") => void }) {
  const com = (n: 1 | 2) => {
    const a = n === 1 ? funk.c1a : funk.c2a;
    const s = n === 1 ? funk.c1s : funk.c2s;
    const hoert = n === 1 ? funk.hoert1 : funk.hoert2;
    return (
      <div className="ve-kachel">
        <span className="ve-kachel__name">
          COM{n}
          <Chip an={funk.sendet === n} art="tx" onClick={() => setFunk({ ...funk, sendet: n, ...(n === 1 ? { hoert1: true } : { hoert2: true }) })}>SENDEN</Chip>
          <Chip an={hoert} art="rx" onClick={() => setFunk({ ...funk, ...(n === 1 ? { hoert1: !hoert } : { hoert2: !hoert }) })}>HÖREN</Chip>
        </span>
        <button className="ve-kachel__gross" onClick={() => tippen(n === 1 ? "COM1" : "COM2")} title="Antippen: Frequenz eintippen">
          {fmt(a)} <span className="ve-stift">✎</span>
        </button>
        <span className="ve-kachel__fuss">
          <button className="ve-kachel__klein" onClick={() => tippen(n === 1 ? "COM1" : "COM2")}>STBY {fmt(s)}</button>
          <button className="ve-mini" onClick={() => setFunk(n === 1 ? { ...funk, c1a: s, c1s: a } : { ...funk, c2a: s, c2s: a })}>⇅ Tauschen</button>
        </span>
      </div>
    );
  };
  return (
    <div className="ve-funk">
      {com(1)}
      {com(2)}
      <div className="ve-kachel">
        <span className="ve-kachel__name">
          TRANSPONDER
          <button className={`ve-chip ve-chip--knopf${funk.modeC ? " ve-chip--rx" : ""}`} onClick={() => setFunk({ ...funk, modeC: !funk.modeC })}>
            {funk.modeC ? "MODE C" : "STANDBY"}
          </button>
        </span>
        <button className="ve-kachel__gross" onClick={() => tippen("XPDR")} title="Antippen: Code eintippen">
          {funk.squawk} <span className="ve-stift">✎</span>
        </button>
        <span className="ve-kachel__fuss">
          <span className="ve-dim ve-klein0">{funk.ident ? "Ident gesendet" : ""}</span>
          <button
            className={`ve-mini ve-mini--stark${funk.ident ? " ve-mini--an" : ""}`}
            onClick={() => {
              setFunk({ ...funk, ident: true });
              setTimeout(() => setFunk({ ...funk, ident: false }), 2500);
            }}
          >
            IDENT
          </button>
        </span>
      </div>
    </div>
  );
}

function Tastenfeld({ was, funk, setFunk, zu }: { was: "COM1" | "COM2" | "XPDR"; funk: Funk; setFunk: (f: Funk) => void; zu: () => void }) {
  const xpdr = was === "XPDR";
  const [z, setZ] = useState("");
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key === "Escape") zu();
      else if (/^[0-9]$/.test(e.key) && (!xpdr || e.key <= "7")) setZ((a) => (a + e.key).slice(0, xpdr ? 4 : 6));
      else if (e.key === "Backspace") setZ((a) => a.slice(0, -1));
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [xpdr, zu]);
  const khz = xpdr ? null : frequenzAus(z);
  const okXpdr = xpdr && /^[0-7]{4}$/.test(z);
  const setzen = (wohin: "aktiv" | "stby") => {
    if (xpdr) {
      if (okXpdr) setFunk({ ...funk, squawk: z });
    } else if (khz) {
      const n = was === "COM1" ? 1 : 2;
      setFunk({ ...funk, ...(wohin === "aktiv" ? (n === 1 ? { c1a: khz } : { c2a: khz }) : n === 1 ? { c1s: khz } : { c2s: khz }) });
    }
    zu();
  };
  const tippen = (d: string) => setZ((a) => (a + d).slice(0, xpdr ? 4 : 6));
  return (
    <div className="ve-scrim" onClick={zu}>
      <div className="ve-dialog" onClick={(e) => e.stopPropagation()} role="dialog" aria-label={xpdr ? "Transponder" : `${was} einstellen`}>
        <div className="ve-dialog__kopf">
          <b>{xpdr ? "Transponder" : `${was} einstellen`}</b>
          <button className="ve-x" onClick={zu} aria-label="Schließen">✕</button>
        </div>
        <div className="ve-dim ve-klein">jetzt {xpdr ? funk.squawk : `${fmt(was === "COM1" ? funk.c1a : funk.c2a)} · STBY ${fmt(was === "COM1" ? funk.c1s : funk.c2s)}`}</div>
        <div className={`ve-dialog__anzeige${z && !xpdr && !khz && z.length >= 3 ? " ve-dialog__anzeige--falsch" : ""}`}>
          {xpdr ? (z + "____").slice(0, 4) : z ? anzeigeFrequenz(z) : "___.___"}
        </div>
        <div className="ve-tasten">
          {["1", "2", "3", "4", "5", "6", "7", "8", "9"].map((d) => (
            <button key={d} className="ve-taste" disabled={xpdr && d > "7"} onClick={() => tippen(d)}>{d}</button>
          ))}
          <button className="ve-taste ve-taste--clr" onClick={() => setZ("")}>CLR</button>
          <button className="ve-taste" onClick={() => tippen("0")}>0</button>
          <button className="ve-taste" onClick={() => setZ((a) => a.slice(0, -1))}>⌫</button>
        </div>
        {xpdr ? (
          <>
            <div className="ve-schnell">
              {["2000", "1000", "7000", "1200"].map((c) => (
                <button key={c} className="button button--ghost" onClick={() => setZ(c)}>{c}</button>
              ))}
            </div>
            <div className="ve-dialog__fuss">
              <button className="button button--ghost" onClick={zu}>Abbrechen</button>
              <button className="button button--primary" disabled={!okXpdr} onClick={() => setzen("aktiv")}>Code setzen</button>
            </div>
          </>
        ) : (
          <div className="ve-dialog__fuss ve-dialog__fuss--drei">
            <button className="button button--ghost" onClick={zu}>Abbrechen</button>
            <button className="button button--secondary" disabled={!khz} onClick={() => setzen("stby")}>Auf Standby</button>
            <button className="button button--primary" disabled={!khz} onClick={() => setzen("aktiv")}>Aktiv setzen</button>
          </div>
        )}
        <p className="ve-dim ve-klein">{xpdr ? "Nur Ziffern 0–7. Tastatur geht auch, Esc schließt." : "Die 1 vorne darf fehlen: 199 → 119.900. 8,33 kHz wird erkannt. Tastatur geht auch, Esc schließt."}</p>
      </div>
    </div>
  );
}

function LotsenListe({ funk, setFunk, offen, setOffen, chatMit }: { funk: Funk; setFunk: (f: Funk) => void; offen: string | null; setOffen: (r: string | null) => void; chatMit: (r: string) => void }) {
  const [fest, setFest] = useState<string[]>(["LON_S_CTR"]);
  const [ausblenden, setAusblenden] = useState(false);
  const [gesehen, setGesehen] = useState<string[]>([]);
  const gruppen: { id: Lotse["gruppe"]; titel: string }[] = [
    { id: "hier", titel: "Hier · EDDF (am Boden)" },
    { id: "route", titel: "Auf der Route" },
    { id: "ziel", titel: "Ziel · EGLL" },
  ];
  const marken = (l: Lotse): [string, string][] => {
    const m: [string, string][] = [];
    if (l.ruft && !gesehen.includes(l.ruf)) m.push(["ruft", "RUFT DICH"]);
    if (funk.c1a === l.khz) m.push(["com", "AUF COM1"]);
    else if (funk.c2a === l.khz) m.push(["com", "AUF COM2"]);
    else if (funk.c1s === l.khz || funk.c2s === l.khz) m.push(["stby", "STBY"]);
    if (l.naechster) m.push(["naechster", "NÄCHSTER"]);
    if (l.selcal) m.push(["selcal", "SELCAL"]);
    if (l.neu && !gesehen.includes(l.ruf)) m.push(["neu", "NEU"]);
    return m;
  };
  const sortiert = [...LOTSEN].sort((a, b) => (fest.includes(a.ruf) ? 0 : 1) - (fest.includes(b.ruf) ? 0 : 1));
  const tunen = (l: Lotse, wo: "c1a" | "c2a" | "c1s" | "c2s") => {
    setFunk({ ...funk, [wo]: l.khz });
    setGesehen((g) => [...g, l.ruf]);
    setOffen(null);
  };
  return (
    <div className="ve-lotsen">
      <div className="ve-abschnitt">
        <span>LOTSEN · {LOTSEN.length}</span>
        <span className="ve-dim">nächster in ca. 14 min: EDDF_N_DEP</span>
        <label className="ve-dim"><input type="checkbox" checked={ausblenden} onChange={(e) => setAusblenden(e.target.checked)} /> gerastete ausblenden</label>
      </div>
      {fest.length > 0 && <div className="ve-gruppe">Angeheftet</div>}
      {[{ id: "fest" as const, titel: "" }, ...gruppen].map((g) => (
        <div key={g.id}>
          {g.id !== "fest" && <div className="ve-gruppe">{g.titel}</div>}
          {sortiert
            .filter((l) => (g.id === "fest" ? fest.includes(l.ruf) : !fest.includes(l.ruf) && l.gruppe === g.id))
            .filter((l) => !(ausblenden && (funk.c1a === l.khz || funk.c2a === l.khz)))
            .map((l) => {
              const ms = marken(l);
              const ruft = ms.some(([k]) => k === "ruft");
              return (
                <div key={l.ruf} className="ve-zeile-huelle">
                  <div
                    role="button"
                    tabIndex={0}
                    className={`ve-zeile ve-zeile--${l.bereich}${ruft ? " ve-zeile--ruft" : ""}${ms.some(([k]) => k === "neu") ? " ve-zeile--neu" : ""}`}
                    onClick={() => setOffen(offen === l.ruf ? null : l.ruf)}
                  >
                    <span className="ve-zeile__ruf">
                      {l.ruf}
                      <span className="ve-marken">{ms.map(([k, t]) => <span key={k} className={`ve-marke ve-marke--${k}`}>{t}</span>)}</span>
                    </span>
                    <span className="ve-zeile__freq">{fmt(l.khz)}</span>
                    <span className="ve-zeile__wer">
                      <span>{l.station}</span>
                      <span className="ve-dim">{l.name}</span>
                    </span>
                    <span className="ve-rating">{l.rating}</span>
                    <button
                      className={`ve-icon${fest.includes(l.ruf) ? " ve-icon--an" : ""}`}
                      title={fest.includes(l.ruf) ? "Lösen" : "Anheften"}
                      onClick={(e) => {
                        e.stopPropagation();
                        setFest((f) => (f.includes(l.ruf) ? f.filter((x) => x !== l.ruf) : [...f, l.ruf]));
                      }}
                    >
                      <svg viewBox="0 0 24 24" width="18" height="18" fill={fest.includes(l.ruf) ? "currentColor" : "none"} stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d="M9 4h6l-1 6 3 3H7l3-3z" /><path d="M12 13v7" /></svg>
                    </button>
                    <button
                      className="ve-icon"
                      title="Nachricht"
                      onClick={(e) => {
                        e.stopPropagation();
                        setGesehen((g) => [...g, l.ruf]);
                        chatMit(l.ruf);
                      }}
                    >
                      <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round"><path d="M4 5h16v11H9l-5 4z" /></svg>
                      {l.ungelesen && !gesehen.includes(l.ruf) ? <span className="ve-zahl">{l.ungelesen}</span> : null}
                    </button>
                  </div>
                  {offen === l.ruf && (
                    <div className="ve-pop" onClick={(e) => e.stopPropagation()}>
                      <div className="ve-pop__kopf">
                        {l.ruf} · {fmt(l.khz)}
                        <button className="ve-x" onClick={() => setOffen(null)} aria-label="Schließen">✕</button>
                      </div>
                      <div className="ve-dim ve-klein ve-pop__unter">{l.station} · {l.name} · {l.rating}</div>
                      <div className="ve-pop__raster">
                        <button className="button button--primary" onClick={() => tunen(l, "c1a")}>COM1</button>
                        <button className="button button--primary" onClick={() => tunen(l, "c2a")}>COM2</button>
                        <button className="button button--secondary" onClick={() => tunen(l, "c1s")}>STBY 1</button>
                        <button className="button button--secondary" onClick={() => tunen(l, "c2s")}>STBY 2</button>
                      </div>
                      <div className="ve-pop__zeile">
                        <button className="button button--ghost" onClick={() => { chatMit(l.ruf); setOffen(null); }}>Nachricht</button>
                        {l.bereich === "atis" && <button className="button button--ghost">ATIS lesen</button>}
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
        </div>
      ))}
    </div>
  );
}

function Nachrichten({ reiter, setReiter, funk }: { reiter: string; setReiter: (r: string) => void; funk: Funk }) {
  const [selcal, setSelcal] = useState(true);
  const sendeFreq = fmt(funk.sendet === 1 ? funk.c1a : funk.c2a);
  const reiterListe = [
    { id: "funk", name: "Funk" },
    { id: "EDDF_TWR", name: "EDDF_TWR", zahl: 1 },
    { id: "wetter", name: "Wetter" },
    { id: "verkehr", name: "Verkehr" },
  ];
  return (
    <div className="ve-chat">
      <div className="ve-reiter">
        {reiterListe.map((r) => (
          <button key={r.id} className={`ve-reiter__knopf${reiter === r.id ? " ve-reiter__knopf--an" : ""}`} onClick={() => setReiter(r.id)}>
            {r.name}
            {r.zahl && reiter !== r.id ? <span className="ve-zahl">{r.zahl}</span> : null}
          </button>
        ))}
      </div>
      <div className="ve-chat__liste">
        {reiter === "funk" && (
          <>
            <div className="ve-msg"><span className="ve-msg__kopf">121.800 · EDDF_N_GND · 18:51Z</span>DLH4TK, taxi to holding point runway 25C via N, N3.</div>
            <div className="ve-msg ve-msg--ich"><span className="ve-msg__kopf">121.800 · DLH4TK · 18:51Z</span>Taxi holding point 25C via N, N3, DLH4TK.</div>
            <div className="ve-msg"><span className="ve-msg__kopf">121.800 · EDDF_N_GND · 18:55Z</span>CFG1KM, give way to the Lufthansa A320 from the left.</div>
            <div className="ve-msg ve-msg--andich"><span className="ve-msg__kopf">121.800 · EDDF_N_GND · 18:58Z <span className="ve-marke ve-marke--andich">AN DICH</span></span>DLH4TK, contact Tower 119.900, bye.</div>
          </>
        )}
        {reiter === "EDDF_TWR" && (
          <>
            <div className="ve-msg ve-msg--andich"><span className="ve-msg__kopf">EDDF_TWR · 18:58Z <span className="ve-marke ve-marke--ruft">RUFT DICH</span></span>Please contact me on 119.900</div>
            <div className="ve-hinweis">Frequenz erkannt · <button className="button button--primary">119.900 auf COM1</button></div>
          </>
        )}
        {reiter === "wetter" && (
          <>
            <div className="ve-wetter"><b>EDDF</b> <span className="ve-dim">vor 12 min</span><code>EDDF 081820Z 24008KT 9999 FEW030 BKN045 06/02 Q1018 NOSIG</code></div>
            <div className="ve-wetter ve-wetter--atis"><b>ATIS K <span className="ve-marke ve-marke--neu">NEU</span></b><span>FRANKFURT INFORMATION K · ILS 25L/25C · DEP 25C/18 · TL70 · WIND 240/8 · QNH 1018</span></div>
            <div className="ve-wetter"><b>EGLL</b> <span className="ve-dim">vor 12 min</span><code>EGLL 081820Z 23012KT 9999 SCT025 09/05 Q1015 NOSIG</code></div>
            <p className="ve-dim ve-klein">Beim Verbinden und alle 30 min automatisch; neue ATIS-Kennung wird markiert.</p>
          </>
        )}
        {reiter === "verkehr" && (
          <>
            {[["CFG1KM", "A320", "1 NM", "Boden"], ["BAW907", "A321", "11 NM", "FL60"], ["UAE45", "A388", "25 NM", "FL230"]].map(([c, t, d, h]) => (
              <div key={c} className="ve-verkehr"><b>{c}</b><span className="ve-dim">{t}</span><span>{d}</span><span>{h}</span><button className="button button--ghost">Nachricht</button></div>
            ))}
          </>
        )}
      </div>
      {selcal && (
        <div className="ve-selcal">SELCAL von EDGG_KTG_CTR (AB-CD) <button className="button button--ghost" onClick={() => setSelcal(false)}>Quittieren</button></div>
      )}
      <div className="ve-senden">
        <input placeholder={reiter === "EDDF_TWR" ? "Nachricht an EDDF_TWR…" : `Funktext auf ${sendeFreq} (COM${funk.sendet})…`} />
        <button className="button button--primary">Senden</button>
      </div>
    </div>
  );
}

/** Prüfzeile wie die Statuszeile der iPad-App, ohne Verbindungsstatus. */
function Pruefzeile() {
  const [cdmOffen, setCdmOffen] = useState(false);
  return (
    <div className="ve-pruef">
      <div className="ve-pruef__zeile">
        <span className="ve-pruefpunkt ve-pruefpunkt--ok">✓ Rufzeichen DLH4TK = SimBrief (Flug DLH5364)</span>
        <span className="ve-pruefpunkt ve-pruefpunkt--ok">✓ SimBrief EDDF → EGLL</span>
        <span className="ve-pruefpunkt ve-pruefpunkt--warn">⚠ VATSIM-Flugplan: Typ A320, gebucht A20N</span>
        <button className={`ve-stup ve-stup--vor${cdmOffen ? " ve-stup--offen" : ""}`} onClick={() => setCdmOffen(!cdmOffen)}>
          Startfenster in 8 min
        </button>
      </div>
      {cdmOffen && (
        <div className="ve-cdm">
          {[
            ["TOBT", "1905", "Abflugbereit (bestätigt)"],
            ["TSAT", "1912", "Anlassfreigabe ab"],
            ["Fenster", "1907–1917", "TSAT −5 / +5 min"],
            ["TTOT", "1928", "Startzeit"],
            ["CTOT", "–", "kein Slot"],
            ["EXOT", "16 min", "Rollzeit"],
            ["Bahn / SID", "25C · OBOKA1G", ""],
          ].map(([k, v, e]) => (
            <div key={k} className="ve-cdm__feld">
              <span className="ve-dim">{k}</span>
              <b>{v}</b>
              <span className="ve-dim ve-klein0">{e}</span>
            </div>
          ))}
          <div className="ve-cdm__fuss">
            <span className="ve-dim">Quelle: VATSIM-CDM (api.viffsys.com), nur lesend · Frankfurt nimmt teil</span>
            <button className="button button--ghost" title="Öffnet vdgs.vatsimspain.es; dort meldest du die TOBT">TOBT ändern (VDGS-Seite) ↗</button>
          </div>
        </div>
      )}
    </div>
  );
}

const TYPEN = [
  ["A20N", "Airbus A320neo"], ["A320", "Airbus A320"], ["A21N", "Airbus A321neo"], ["A319", "Airbus A319"],
  ["A339", "Airbus A330-900"], ["A359", "Airbus A350-900"], ["B38M", "Boeing 737 MAX 8"], ["B738", "Boeing 737-800"],
  ["B77W", "Boeing 777-300ER"], ["B789", "Boeing 787-9"], ["BCS3", "Airbus A220-300"], ["E190", "Embraer 190"],
];

type Art = "pilot" | "shared" | "observer";
function VerbindenMaske({ verbinden }: { verbinden: (art: Art) => void }) {
  const [kodex, setKodex] = useState(false);
  const [art, setArt] = useState<Art>("pilot");
  const observer = art !== "pilot";
  // vPilot-Doku „Shared Cockpit“: Rufzeichen des fliegenden Piloten + ein Buchstabe.
  const [sharedRuf, setSharedRuf] = useState("DLH4TKA");
  const [typ, setTyp] = useState("A20N");
  const [rufzeichen, setRufzeichen] = useState("DLH4TK");
  const [selcal, setSelcal] = useState("AB-CD");
  // Kodex C3: Observer-Rufzeichen enden auf _OBS (Vorschlag aus den Initialen des Piloten).
  const [obsRuf, setObsRuf] = useState("TK_OBS");
  const typBekannt = TYPEN.some(([c]) => c === typ.trim().toUpperCase());
  const rufOk = art === "observer" ? /^[A-Z0-9]{1,8}_OBS$/.test(obsRuf.trim()) : /^[A-Z0-9]{2,12}$/.test((art === "shared" ? sharedRuf : rufzeichen).trim());
  const selcalOk = selcal === "" || /^[A-S]{2}-[A-S]{2}$/.test(selcal.toUpperCase());
  return (
    <div className="ve-seite">
      <div className="ve-kopf">
        <span className="ve-kopf__titel">VATSIM</span>
        <span className="ve-status"><span className="ve-punkt ve-punkt--aus" /> nicht verbunden</span>
        <span className="ve-dim">Flug DLH5364 · EDDF → EGLL</span>
      </div>
      <div className="ve-verbinden">
        <section className="ve-karte">
          <h3>Mit VATSIM verbinden</h3>
          <p className="ve-dim ve-klein">Vorbefüllt aus SimBrief und deiner Buchung. vPilot läuft im Hintergrund.</p>
          <div className="ve-form">
            <div className="ve-form__art" role="radiogroup" aria-label="Verbinden als">
              <span>Verbinden als</span>
              <div className="ve-arten">
                {([["pilot", "Pilot", "Du fliegst das Flugzeug"], ["shared", "Shared Cockpit", "Zweiter Pilot; darf funken"], ["observer", "Observer", "Nur zuhören, ohne Flugzeug"]] as const).map(([w, n, h]) => (
                  <label key={w} className={`ve-art${art === w ? " ve-art--an" : ""}`}>
                    <input type="radio" name="ve-art" checked={art === w} onChange={() => setArt(w)} />
                    <span><b>{n}</b><small>{h}</small></span>
                  </label>
                ))}
              </div>
            </div>
            <label>
              <span>Rufzeichen</span>
              {art === "observer" && <input value={obsRuf} onChange={(e) => setObsRuf(e.target.value.toUpperCase())} />}
              {art === "shared" && <input value={sharedRuf} onChange={(e) => setSharedRuf(e.target.value.toUpperCase())} />}
              {art === "pilot" && <input value={rufzeichen} onChange={(e) => setRufzeichen(e.target.value.toUpperCase())} list="ve-rufzeichen" />}
              {art === "observer" && (rufOk ? <span className="ve-ok">✓ Observer-Form (Initialen + _OBS)</span> : <span className="ve-warnfarbe">Muss auf _OBS enden, z. B. TK_OBS</span>)}
              {art === "shared" && (rufOk ? <span className="ve-ok">✓ Rufzeichen des Kapitäns + Buchstabe</span> : <span className="ve-warnfarbe">2–12 Zeichen, nur A–Z und 0–9</span>)}
              {art === "pilot" && (rufOk ? <span className="ve-ok">✓ ATC-Rufzeichen aus SimBrief</span> : <span className="ve-warnfarbe">2–12 Zeichen, nur A–Z und 0–9</span>)}
              <datalist id="ve-rufzeichen"><option value="DLH4TK">SimBrief (ATC-Rufzeichen)</option><option value="DLH5364">Flugnummer der Buchung</option><option value="BTX4TK">zuletzt verwendet</option></datalist>
            </label>
            <label>
              <span>Flugzeugtyp</span>
              <input value={observer ? "" : typ} onChange={(e) => setTyp(e.target.value.toUpperCase())} list="ve-typen" disabled={observer} placeholder="Typ suchen…" />
              {observer ? <span /> : typBekannt ? <span className="ve-ok">✓ passt zu SimBrief</span> : <span className="ve-warnfarbe">⚠ Unbekannter Typ: andere sehen dich mit falschem Modell</span>}
              <datalist id="ve-typen">{TYPEN.map(([c, n]) => <option key={c} value={c}>{n}</option>)}</datalist>
            </label>
            <label>
              <span>SELCAL</span>
              <input value={observer ? "" : selcal} onChange={(e) => setSelcal(e.target.value.toUpperCase())} disabled={observer} placeholder="AB-CD" />
              {observer ? <span /> : selcalOk ? <span className="ve-dim">aus SimBrief, freiwillig</span> : <span className="ve-warnfarbe">Form AB-CD (A–S)</span>}
            </label>
          </div>
          <div className="ve-kodex">
            <b>Verhaltenskodex</b>
            <span>{art === "observer"
              ? "Als Observer nur zuhören: nicht funken, nicht im Frequenz-Chat schreiben (C3), nicht übermäßig lange verbunden bleiben (A9)."
              : art === "shared"
                ? "Shared Cockpit: Der Kapitän verbindet sich normal, du im Observer-Modus. Deine Verbindung zählt als Pilot, du darfst funken; ihr haftet beide für alles, was gesendet wird (B11)."
                : "Eine Verbindung darf nicht unbeaufsichtigt sein (A9). Musst du weg, trenne. Höchstens 30 Minuten unbeaufsichtigt (B3(b))."}</span>
            <label><input type="checkbox" checked={kodex} onChange={(e) => setKodex(e.target.checked)} /> Gelesen und verstanden (einmalig)</label>
          </div>
          <div className="ve-reihe">
            <button className="button button--primary" disabled={!kodex || !rufOk || !selcalOk} onClick={() => verbinden(art)}>{art === "observer" ? "Als Observer verbinden" : art === "shared" ? "Als zweiter Pilot verbinden" : "Verbinden"}</button>
            <span className="ve-dim ve-klein0">Erfolg erst, wenn VATSIM die Verbindung bestätigt; eine Ablehnung (z. B. Rufzeichen belegt) wird angezeigt.</span>
          </div>
        </section>
        <section className="ve-karte">
          <h3>Vor dem Verbinden</h3>
          <div className="ve-check"><span className="ve-ok">✓</span><span>SimBrief: Flug <b>DLH5364</b>, ATC-Rufzeichen <b>DLH4TK</b>, EDDF → EGLL, A20N, OFP von 18:02Z</span></div>
          <div className="ve-check"><span className="ve-warnfarbe">⚠</span><span>VATSIM-Flugplan unter DLH4TK gefunden, aber Typ <b>A320</b> statt A20N <button className="button button--ghost">Bei VATSIM ändern</button></span></div>
          <div className="ve-check"><span className="ve-ok">✓</span><span>Flugzeug steht in <b>EDDF</b> (Gate A26) = Abflugort</span></div>
          <div className="ve-check"><span className="ve-ok">✓</span><span>Rufzeichen <b>DLH4TK</b> ist im Netz frei</span></div>
          <div className="ve-check"><span className="ve-dim">i</span><span>EDDF_DEL, EDDF_N_GND und EDDF_TWR sind online · ATIS K</span></div>
          <div className="ve-check"><span className="ve-dim">i</span><span>CDM: Frankfurt nimmt teil, TOBT wird nach dem Verbinden gemeldet</span></div>
        </section>
      </div>
    </div>
  );
}

type Zustand = "ok" | "vpilot-aus" | "kein-vpilot" | "plugin-fehlt" | "pe-aus" | "pe-fehlt";
const ZUSTAND_START = (new URLSearchParams(location.search).get("zustand") as Zustand) ?? "ok";

/** Leerer Zustand: ein Programm fehlt oder läuft nicht. Eine Aussage, ein Knopf. */
function StartHinweis({ titel, text, knopf, onKnopf, fuss }: { titel: string; text: string; knopf?: string; onKnopf?: () => void; fuss?: ReactNode }) {
  const [startet, setStartet] = useState(false);
  return (
    <div className="ve-start">
      <section className="ve-karte ve-start__karte">
        <h3>{titel}</h3>
        <p className="ve-dim">{text}</p>
        {knopf && (
          <button className="button button--primary" disabled={startet} onClick={() => { setStartet(true); setTimeout(() => onKnopf?.(), 1200); }}>
            {startet ? "Wird gestartet…" : knopf}
          </button>
        )}
        {fuss && <div className="ve-dim ve-klein ve-start__fuss">{fuss}</div>}
      </section>
    </div>
  );
}

function VatsimSeite({ zustand, setZustand }: { zustand: Zustand; setZustand: (z: Zustand) => void }) {
  const [verbunden, setVerbunden] = useState(new URLSearchParams(location.search).get("verbunden") !== "nein");
  const [funk, setFunk] = useState<Funk>({ c1a: 121800, c1s: 119900, c2a: 121500, c2s: 118025, sendet: 1, hoert1: true, hoert2: true, squawk: "1000", modeC: true, ident: false });
  const [tastenfeld, setTastenfeld] = useState<"COM1" | "COM2" | "XPDR" | null>(null);
  const [offen, setOffen] = useState<string | null>(null);
  const [reiter, setReiter] = useState("funk");
  const [art, setArt] = useState<Art>("pilot");
  const observer = art === "observer";
  if (zustand === "kein-vpilot")
    return <StartHinweis titel="vPilot ist nicht installiert" text="Für VATSIM braucht AeroACARS vPilot. Installiere es von vpilot.rosscarlson.dev und starte AeroACARS danach neu." fuss="Unter macOS gibt es vPilot nicht; die Seite zeigt dort nur diesen Hinweis." />;
  if (zustand === "plugin-fehlt")
    return <StartHinweis titel="Das AeroACARS-Plugin für vPilot fehlt" text="AeroACARS richtet es mit einem Klick im vPilot-Ordner ein. vPilot muss dafür geschlossen sein." knopf="Plugin einrichten" onKnopf={() => setZustand("vpilot-aus")} fuss="Läuft vPilot gerade, steht hier stattdessen: „Bitte vPilot schließen“." />;
  if (zustand === "vpilot-aus")
    return <StartHinweis titel="vPilot läuft nicht" text="Starte vPilot, dann meldet sich das Plugin und du kannst verbinden." knopf="vPilot starten" onKnopf={() => setZustand("ok")} fuss={<>Immer automatisch? Einstellungen › VATSIM › „vPilot mit AeroACARS starten“.</>} />;
  if (!verbunden) return <VerbindenMaske verbinden={(a) => { setArt(a); setVerbunden(true); }} />;
  return (
    <div className="ve-seite" onClick={() => setOffen(null)}>
      <div className="ve-kopf">
        <span className="ve-kopf__titel">VATSIM</span>
        <span className="ve-status"><span className="ve-punkt" /> {observer ? "TK_OBS · Observer" : art === "shared" ? "DLH4TKA · Shared Cockpit mit DLH4TK" : "DLH4TK · A20N · SELCAL AB-CD"}</span>
        <span className="ve-dim">Flug DLH5364 · EDDF → EGLL</span>
        <span className="ve-kopf__rechts">
          <span className="ve-dim">online 0:42</span>
          <button className="button button--secondary" onClick={() => setVerbunden(false)}>Trennen</button>
        </span>
      </div>
      {observer ? <div className="ve-observer">Observer: Du hörst und liest mit. Senden, Schreiben und Transponder sind gesperrt (VATSIM-Kodex C3).</div> : <Pruefzeile />}
      <Funkleiste funk={funk} setFunk={setFunk} tippen={setTastenfeld} />
      <div className="ve-haupt">
        <div onClick={(e) => e.stopPropagation()}>
          <LotsenListe funk={funk} setFunk={setFunk} offen={offen} setOffen={setOffen} chatMit={(r) => setReiter(r === "EDDF_TWR" ? r : "funk")} />
        </div>
        <Nachrichten reiter={reiter} setReiter={setReiter} funk={funk} />
      </div>
      {tastenfeld && <Tastenfeld was={tastenfeld} funk={funk} setFunk={setFunk} zu={() => setTastenfeld(null)} />}
    </div>
  );
}

function Regler({ name, wert, min, max, schritt, einheit, hilfe, onChange }: { name: string; wert: number; min: number; max: number; schritt: number; einheit: string; hilfe: string; onChange: (v: number) => void }) {
  return (
    <label className="ve-regler">
      <span className="ve-regler__kopf"><span>{name}</span><b>{wert}{einheit}</b></span>
      <input type="range" min={min} max={max} step={schritt} value={wert} onChange={(e) => onChange(Number(e.target.value))} />
      <span className="ve-dim ve-klein0">{hilfe}</span>
    </label>
  );
}

const PROFILE: Record<string, { b: string; ziel: number; decke: number; release: number; vorgriff: number }> = {
  VATSIM: { b: "Ausgewogen für Lotsen auf VATSIM", ziel: -18, decke: -1, release: 50, vorgriff: 5 },
  Live: { b: "Natürlicher Klang, wenig Eingriff", ziel: -20, decke: -3, release: 120, vorgriff: 3 },
  Aggressive: { b: "Leise und schwache Lotsen stark angehoben", ziel: -14, decke: -1, release: 30, vorgriff: 8 },
  Minimal: { b: "Nur Spitzen begrenzen", ziel: -24, decke: -1, release: 200, vorgriff: 2 },
  "Mein Headset": { b: "Eigenes Profil", ziel: -16, decke: -2, release: 60, vorgriff: 5 },
};

function PilotEarsSeite({ zustand, setZustand }: { zustand: Zustand; setZustand: (z: Zustand) => void }) {
  const [t, setT] = useState(0);
  const [an, setAn] = useState(new URLSearchParams(location.search).get("pe") !== "aus");
  const [vergleich, setVergleich] = useState(false);
  const [profil, setProfil] = useState<string | null>("VATSIM");
  const [werte, setWerte] = useState({ ziel: -18, decke: -1, release: 50, vorgriff: 5, pan: 0 });
  const [duck, setDuck] = useState({ an: true, staerke: 75, schwelle: 2 });
  const [latenz, setLatenz] = useState(30);
  const [verlauf, setVerlauf] = useState<{ ein: number; aus: number }[]>([]);
  useEffect(() => {
    const id = setInterval(() => setT((x) => x + 1), 100);
    return () => clearInterval(id);
  }, []);
  const spricht = Math.sin(t * 0.08) > -0.25;
  const laut = Math.sin(t * 0.021) > 0 ? 1 : 0.35; // mal lauter, mal leiser Lotse
  const zuf = (Math.sin(t * 1.9) + Math.sin(t * 3.1)) / 4 + 0.5;
  const ein = spricht ? (laut === 1 ? -14 : -34) + zuf * 10 : -58 + zuf * 4;
  const wirkt = an && !vergleich;
  const aus = !wirkt ? ein : spricht ? werte.ziel + 4 + zuf * 4 : -60;
  const ausgleich = wirkt && spricht ? Math.max(0, werte.ziel - ein + 6) : 0;
  const begrenzer = wirkt && spricht && zuf > 0.7 ? -(zuf - 0.7) * 10 : 0;
  useEffect(() => {
    setVerlauf((v) => [...v.slice(-99), { ein, aus }]);
  }, [t]); // eslint-disable-line react-hooks/exhaustive-deps
  const y = (db: number) => 100 - Math.max(0, Math.min(100, ((db + 60) / 60) * 100));
  const linie = (k: "ein" | "aus") => verlauf.map((p, i) => `${i * 4},${y(p[k])}`).join(" ");
  const setzeWert = (k: keyof typeof werte, v: number) => {
    setWerte({ ...werte, [k]: v });
    setProfil(null);
  };
  const waehle = (n: string) => {
    const p = PROFILE[n];
    setProfil(n);
    setWerte({ ...werte, ziel: p.ziel, decke: p.decke, release: p.release, vorgriff: p.vorgriff });
  };
  const discord = wirkt && duck.an && spricht ? 100 - duck.staerke : 100;
  if (zustand === "pe-fehlt")
    return <StartHinweis titel="Pilot Ears ist nicht installiert" text="Pilot Ears macht leise Lotsen lauter, begrenzt laute Spitzen und dreht Discord leiser, sobald ein Lotse spricht. Es ist freiwillig; VATSIM geht auch ohne." fuss="Nur Windows. Nach der Installation erkennt AeroACARS es von selbst." />;
  if (zustand === "pe-aus")
    return <StartHinweis titel="Pilot Ears läuft nicht" text="Starte Pilot Ears im Hintergrund, dann siehst du hier Ein/Aus, Pegel und Profile." knopf="Pilot Ears starten" onKnopf={() => setZustand("ok")} fuss={<>Normalerweise startet es mit AeroACARS (Einstellungen › Pilot Ears). Dieser Hinweis kommt nur, wenn das aus ist oder Pilot Ears beendet wurde.</>} />;
  return (
    <div className="ve-seite ve-pe">
      <div className="ve-kopf">
        <span className="ve-kopf__titel">Pilot Ears</span>
        <span className={`ve-pill${an ? " ve-pill--an" : ""}`}>{an ? (vergleich ? "Vergleich: Original" : "Ein · bearbeitet den Funkton") : "Aus · Funkton geht unbearbeitet durch"}</span>
        <span className="ve-kopf__rechts"><span className="ve-dim">Pilot Ears 2.1.0</span><button className="button button--ghost">Fenster von Pilot Ears öffnen</button></span>
      </div>

      <div className="ve-pe__oben">
        <section className="ve-karte ve-power">
          <button className={`ve-power__knopf${an ? " ve-power__knopf--an" : ""}`} onClick={() => setAn(!an)} aria-pressed={an}>
            <svg viewBox="0 0 24 24" width="44" height="44" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round"><path d="M12 3v9" /><path d="M6.3 7.3a8 8 0 1 0 11.4 0" /></svg>
            <span>{an ? "EIN" : "AUS"}</span>
          </button>
          <span className="ve-dim ve-klein">{an ? "Klicken zum Ausschalten" : "Klicken zum Einschalten"}</span>
          <div className="ve-power__info">
            <div><span className={vergleich || !an ? "ve-dim" : "ve-ok"}>●</span> vPilot erkannt</div>
            <div><span className="ve-ok">●</span> Discord gefunden</div>
            <div className="ve-dim">Latenz {latenz} ms</div>
          </div>
          <button
            className={`button ${vergleich ? "button--primary" : "button--ghost"} ve-breit`}
            disabled={!an}
            onMouseDown={() => setVergleich(true)}
            onMouseUp={() => setVergleich(false)}
            onMouseLeave={() => setVergleich(false)}
          >
            A/B: Original hören (gedrückt halten)
          </button>
          <span className="ve-neu-api">braucht Ergänzung in Pilot Ears</span>
        </section>

        <section className="ve-karte ve-verlauf">
          <h3>Pegel-Verlauf <span className="ve-dim ve-klein0">letzte 10 s · <span className="ve-leg ve-leg--ein" /> vom Lotsen <span className="ve-leg ve-leg--aus" /> in deinem Kopfhörer</span></h3>
          <svg viewBox="0 0 400 100" preserveAspectRatio="none" className="ve-verlauf__bild">
            <line x1="0" x2="400" y1={y(werte.ziel)} y2={y(werte.ziel)} className="ve-verlauf__ziel" />
            <polyline points={linie("ein")} className="ve-verlauf__ein" />
            <polyline points={linie("aus")} className="ve-verlauf__aus" />
          </svg>
          <div className="ve-werte">
            <div><span className="ve-dim">Eingang</span><b>{Math.round(ein)} dB</b></div>
            <div><span className="ve-dim">Ausgleich</span><b>{ausgleich ? `+${ausgleich.toFixed(1)}` : "0"} dB</b></div>
            <div><span className="ve-dim">Begrenzer</span><b className={begrenzer ? "ve-warnfarbe" : ""}>{begrenzer.toFixed(1)} dB</b></div>
            <div><span className="ve-dim">Ausgang</span><b>{Math.round(aus)} dB</b></div>
            <div><span className="ve-dim">Discord</span><b>{discord} %</b></div>
          </div>
          <p className="ve-dim ve-klein">{!an ? "Aus: Lotsen kommen so laut oder leise an, wie sie senden." : vergleich ? "Du hörst gerade das Original." : spricht ? (laut === 1 ? "Lauter Lotse – wird auf die Ziel-Lautstärke gebracht." : "Leiser Lotse – wird angehoben.") : "Ruhe auf der Frequenz."}</p>
        </section>
      </div>

      <section className="ve-karte">
        <h3>Klangprofil {profil ? "" : <span className="ve-dim ve-klein0">· eigene Einstellung (kein Profil)</span>}</h3>
        <div className="ve-profile ve-profile--reihe">
          {Object.entries(PROFILE).map(([n, p]) => (
            <button key={n} className={`ve-profil${profil === n ? " ve-profil--an" : ""}`} onClick={() => waehle(n)}>
              <b>{n}{n === "Mein Headset" ? " ★" : ""}</b>
              <span className="ve-dim">{p.b}</span>
            </button>
          ))}
          <button className="ve-profil ve-profil--neu"><b>+ Speichern</b><span className="ve-dim">Aktuelle Einstellung als eigenes Profil</span></button>
        </div>
      </section>

      <div className="ve-pe__unten">
        <section className="ve-karte">
          <h3>Feineinstellung</h3>
          <Regler name="Ziel-Lautstärke" wert={werte.ziel} min={-30} max={-6} schritt={1} einheit=" dB" hilfe="Wie laut jeder Lotse ankommen soll" onChange={(v) => setzeWert("ziel", v)} />
          <Regler name="Obergrenze" wert={werte.decke} min={-24} max={0} schritt={1} einheit=" dB" hilfe="Lauter wird es nie (schützt die Ohren)" onChange={(v) => setzeWert("decke", v)} />
          <Regler name="Erholung" wert={werte.release} min={5} max={500} schritt={5} einheit=" ms" hilfe="Wie schnell nach einer Spitze wieder angehoben wird" onChange={(v) => setzeWert("release", v)} />
          <Regler name="Vorgriff" wert={werte.vorgriff} min={0} max={200} schritt={1} einheit=" ms" hilfe="Fängt Spitzen ab, bevor sie zu hören sind" onChange={(v) => setzeWert("vorgriff", v)} />
          <Regler name="Links / Rechts" wert={werte.pan} min={-1} max={1} schritt={0.1} einheit="" hilfe="Funk z. B. nur links, Discord rechts" onChange={(v) => setzeWert("pan", v)} />
        </section>
        <section className="ve-karte">
          <h3 className="ve-h3-zeile">Discord leiser beim Funk <Schalter an={duck.an} onChange={(v) => setDuck({ ...duck, an: v })} /></h3>
          <div className={duck.an ? "" : "ve-aus"}>
            <div className="ve-discord">
              <div className="ve-discord__balken"><div style={{ width: `${discord}%` }} /></div>
              <span>{discord} %</span>
            </div>
            <Regler name="Stärke" wert={duck.staerke} min={0} max={100} schritt={5} einheit=" %" hilfe="Um wie viel Discord leiser wird, solange ein Lotse spricht" onChange={(v) => setDuck({ ...duck, staerke: v })} />
            <Regler name="Ansprechschwelle" wert={duck.schwelle} min={1} max={20} schritt={1} einheit="" hilfe="Ab welcher Funklautstärke abgesenkt wird" onChange={(v) => setDuck({ ...duck, schwelle: v })} />
            <div className="ve-feld"><span className="ve-dim">Discord-Ausgabe</span><select><option>Headset (Logitech G Pro X)</option><option>Lautsprecher (Realtek)</option></select></div>
            <div className="ve-reihe"><button className="button button--ghost">Automatisch erkennen</button><button className="button button--ghost">Absenkung testen</button></div>
          </div>
        </section>
        <section className="ve-karte">
          <h3>Einrichtung</h3>
          <div className="ve-feld"><span className="ve-dim">Funk kommt von</span><select><option>CABLE Output (VB-Audio) – vPilot</option></select></div>
          <div className="ve-quelle"><span className="ve-dim ve-klein0">Signal</span><div className="ve-discord__balken ve-quelle__balken"><div style={{ width: `${Math.max(0, ((ein + 60) / 60) * 100)}%` }} /></div></div>
          <div className="ve-feld"><span className="ve-dim">Ausgabe an</span><select><option>Headset (Logitech G Pro X)</option><option>Lautsprecher (Realtek)</option></select></div>
          <Regler name="Latenz" wert={latenz} min={10} max={200} schritt={5} einheit=" ms" hilfe="Kleiner = direkter, größer = stabiler. Wirkt beim nächsten Einschalten." onChange={setLatenz} />
          <div className="ve-reihe"><button className="button button--ghost">Testton abspielen</button><span className="ve-neu-api">braucht Ergänzung in Pilot Ears</span></div>
        </section>
      </div>
    </div>
  );
}

function Schalter({ an = false, onChange }: { an?: boolean; onChange?: (v: boolean) => void }) {
  const [v, setV] = useState(an);
  return (
    <button
      className={`ve-schalter${v ? " ve-schalter--an" : ""}`}
      onClick={() => {
        setV(!v);
        onChange?.(!v);
      }}
      aria-pressed={v}
    >
      <span />
    </button>
  );
}

function Wahl({ werte, start }: { werte: string[]; start: string }) {
  const [v, setV] = useState(start);
  return (
    <span className="ve-wahl">
      {werte.map((w) => <button key={w} className={w === v ? "ve-wahl--an" : ""} onClick={() => setV(w)}>{w}</button>)}
    </span>
  );
}

function EinstellungenSeite() {
  return (
    <div className="ve-seite">
      <div className="ve-kopf"><span className="ve-kopf__titel">Einstellungen</span><span className="ve-dim">› VATSIM und Pilot Ears (neue Abschnitte)</span></div>
      <div className="ve-einst-raster">
        <section className="ve-karte ve-einst">
          <h3>VATSIM</h3>
          <div className="ve-einst__zeile"><span>Farben der Lotsen<small>Je Bereich einstellbar</small></span>
            <span className="ve-farben">
              {[["Delivery", "#5b8def"], ["Boden", "#4caf50"], ["Turm", "#e5534b"], ["Anflug", "#e08a2e"], ["Center", "#8e6bd8"], ["ATIS", "#d4b62c"], ["Ruft dich", "#c45ad9"]].map(([n, f]) => (
                <span key={n} className="ve-farbe"><span style={{ background: f }} />{n}</span>
              ))}
            </span>
          </div>
          <div className="ve-einst__zeile"><span>Farbvorlage</span><Wahl werte={["Standard", "Farbenblind-sicher", "Gedeckt"]} start="Standard" /></div>
          <div className="ve-einst__zeile"><span>Kanalraster beim Eintippen<small>Gilt nur, wenn die Eingabe nicht eindeutig ist</small></span><Wahl werte={["8,33 kHz", "25 kHz"]} start="8,33 kHz" /></div>
          <div className="ve-einst__zeile"><span>Ungültige Frequenzen<small>Außerhalb 118.000–136.990 immer gesperrt</small></span><Wahl werte={["Sperren", "Erlauben"]} start="Sperren" /></div>
          <div className="ve-einst__zeile"><span>Wetter und ATIS automatisch holen</span><Schalter an /></div>
          <div className="ve-einst__zeile"><span>Gerastete Lotsen ausblenden</span><Schalter /></div>
          <div className="ve-einst__zeile"><span>Ton bei „Ruft dich“ und SELCAL</span><Schalter an /></div>
          <div className="ve-einst__zeile"><span>Tablet: Bildschirm wach halten</span><Schalter an /></div>
          <div className="ve-einst__zeile"><span>vPilot mit AeroACARS starten<small>Sonst startest du vPilot selbst oder per Knopf auf der VATSIM-Seite</small></span><Schalter /></div>
          <div className="ve-einst__zeile"><span>vPilot-Plugin</span><span className="ve-dim">installiert, 1.0.0 · <button className="button button--ghost">Neu einrichten</button></span></div>
        </section>
        <section className="ve-karte ve-einst">
          <h3>Pilot Ears</h3>
          <div className="ve-einst__zeile"><span>Mit AeroACARS starten<small>Pilot Ears läuft dann unsichtbar im Hintergrund</small></span><Schalter an /></div>
          <div className="ve-einst__zeile"><span>Automatisch einschalten, wenn vPilot startet</span><Schalter an /></div>
          <div className="ve-einst__zeile"><span>Mit Windows starten</span><Schalter /></div>
          <div className="ve-einst__zeile"><span>Geräte und Feineinstellung</span><button className="button button--ghost">Im Pilot-Ears-Fenster</button></div>
        </section>
      </div>
    </div>
  );
}

function Entwurf() {
  const start = (new URLSearchParams(location.search).get("seite") as Seite) ?? "vatsim";
  const [seite, setSeite] = useState<Seite>(start);
  const [zustand, setZustand] = useState<Zustand>(ZUSTAND_START);
  const nav: { id: Seite | "x"; name: string }[] = [
    { id: "x", name: "Flug" },
    { id: "x", name: "Karte" },
    { id: "vatsim", name: "VATSIM" },
    { id: "pilotears", name: "Pilot Ears" },
    { id: "x", name: "Logbuch" },
    { id: "einstellungen", name: "Einstellungen" },
  ];
  return (
    <div className="ve-shell">
      <aside className="ve-nav">
        <div className="ve-nav__marke">AeroACARS</div>
        {nav.map((n, i) => (
          <button key={i} className={`ve-nav__item${n.id === seite ? " ve-nav__item--an" : ""}`} disabled={n.id === "x"} onClick={() => n.id !== "x" && setSeite(n.id)}>
            {n.name}
          </button>
        ))}
        <label className="ve-nav__zustand">
          <span>Zustand zeigen</span>
          <select value={zustand} onChange={(e) => setZustand(e.target.value as Zustand)}>
            <option value="ok">alles läuft</option>
            <option value="vpilot-aus">vPilot läuft nicht</option>
            <option value="plugin-fehlt">Plugin fehlt</option>
            <option value="kein-vpilot">vPilot nicht installiert</option>
            <option value="pe-aus">Pilot Ears läuft nicht</option>
            <option value="pe-fehlt">Pilot Ears nicht installiert</option>
          </select>
        </label>
        <div className="ve-nav__fuss">Entwurf · nicht im Client</div>
      </aside>
      <main className="ve-app">
        {seite === "vatsim" && <VatsimSeite zustand={zustand} setZustand={setZustand} />}
        {seite === "pilotears" && <PilotEarsSeite zustand={zustand} setZustand={setZustand} />}
        {seite === "einstellungen" && <EinstellungenSeite />}
      </main>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Entwurf />
  </StrictMode>,
);
