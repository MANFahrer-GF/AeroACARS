// Verbundene VATSIM-Seite (T1–T5, T11): Kopf, Prüfzeile mit CDM, Funkleiste,
// Lotsenliste und Nachrichten. Observer (Rufzeichen auf _OBS, Kodex C3) hört
// nur; Shared Cockpit ist ebenfalls eine Observer-Verbindung, darf aber
// funken (Kodex B11, Definition „Pilot“).
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { openExternal } from "../../lib/ipc";
import { spieleChatTon } from "../../lib/chatTon";
import { loadVatSpy, type VatsimData } from "../../lib/vatsimKarte";
import { contactErledigt, contactMe, selcalAktiv } from "../../lib/vatsimLotsen";
import { ladeSender, mitKopplung, type SenderJe } from "../../lib/vatsimKopplung";
import { AUSWEICH_LEER, ausweichSchritt, cidAbweichend, eigenerPilot, flugplanBefunde, nurHoeren, sharedMit, verbindungsBeginn, type Ausweich, type FlugplanBefund } from "../../lib/vatsimNetz";
import type { Anzeige } from "../../lib/vatsimEinstellungen";
import { anlassfenster, referenz, minutenBis, useVdgsStand, VDGS_URL } from "../VdgsBand";
import type { Ausfuehren, FunkSetzen, VatsimStatus } from "../VatsimPanel";
import { Funkleiste, modeCAn, Tastenfeld, type Ziel } from "./Funkleiste";
import { LotsenListe } from "./LotsenListe";
import { OhneLotsen } from "./OhneLotsen";
import { Nachrichten, useLesestand } from "./Nachrichten";

/** Senderverzeichnis (gekoppelte Frequenzen) alle 15 s, solange die Seite offen
 *  ist. Fehler: `null` bzw. der letzte Stand bleibt — dann gilt wie bisher nur
 *  die Hauptfrequenz. */
function useSender(): SenderJe | null {
  const [sender, setSender] = useState<SenderJe | null>(null);
  useEffect(() => {
    let aktiv = true;
    const holen = () => {
      ladeSender().then((s) => { if (aktiv) setSender(s); }, () => undefined);
    };
    holen();
    const takt = window.setInterval(holen, 15_000);
    return () => {
      aktiv = false;
      window.clearInterval(takt);
    };
  }, []);
  return sender;
}

function dauer(ms: number): string {
  const min = Math.max(0, Math.floor(ms / 60000));
  return `${Math.floor(min / 60)}:${String(min % 60).padStart(2, "0")}`;
}

function useJetzt(takt = 15000): number {
  const [jetzt, setJetzt] = useState(Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setJetzt(Date.now()), takt);
    return () => window.clearInterval(id);
  }, [takt]);
  return jetzt;
}

/** Ausweichziel je Verbindung (Sitzung und Rufzeichen), übersteht den Tab-Wechsel der App. */
let ausweichSpeicher: { ruf: string; sitzung: number; a: Ausweich } | null = null;
/** Beim Abmelden: kein Ausweichziel an den nächsten Piloten geben. */
export function ausweichVergessen() {
  ausweichSpeicher = null;
}

export function VerbundenSeite({ st: stRoh, busy, ausfuehren, funk, feed, anzeige, feedNeuLaden }: {
  st: VatsimStatus;
  busy: boolean;
  ausfuehren: Ausfuehren;
  funk: FunkSetzen;
  feed: VatsimData | null;
  anzeige: Anzeige;
  feedNeuLaden?: () => void;
}) {
  const { t } = useTranslation();
  const netz = stRoh.netzwerk!;
  // Trennen mit Rückfrage (wie Handoff): ein versehentlicher Tipp kostet sonst die Verbindung.
  const [trennenFragen, setTrennenFragen] = useState(false);
  const jetzt = useJetzt();
  // R15 Ausweichziel (wie Handoff `diversionPending`): Zieländerung im eigenen
  // VATSIM-Plan nach dem Abheben erst nach Bestätigung übernehmen.
  const [ausweich, setAusweich] = useState<Ausweich>(() => (ausweichSpeicher?.ruf === netz.callsign && ausweichSpeicher.sitzung === stRoh.sitzung ? ausweichSpeicher.a : AUSWEICH_LEER));
  const feedZiel = feed ? eigenerPilot(feed.pilots, netz, sharedMit(netz))?.flight_plan?.arrival ?? null : null;
  useEffect(() => {
    setAusweich((a) => ausweichSchritt(a, feedZiel, stRoh.abgehoben, stRoh.ziel));
  }, [feedZiel, stRoh.abgehoben, stRoh.ziel]);
  useEffect(() => {
    ausweichSpeicher = { ruf: netz.callsign, sitzung: stRoh.sitzung, a: ausweich };
  }, [ausweich, netz.callsign, stRoh.sitzung]);
  // Gekoppelte Frequenzen (Thomas 12.12.2026): jede Zeile kennt ihre weiteren
  // Frequenzen und die, auf denen man den Lotsen von hier aus erreicht. Liste,
  // Kopf und „contact me“ rechnen damit gleich.
  const sender = useSender();
  const lotsenK = useMemo(
    () => Object.fromEntries(mitKopplung(Object.values(stRoh.lotsen), sender, stRoh.funk.position).map((l) => [l.callsign, l])),
    [stRoh.lotsen, sender, stRoh.funk.position],
  );
  const st = useMemo(() => {
    const neu = ausweich.bestaetigt;
    if (!neu || neu === stRoh.ziel) return { ...stRoh, lotsen: lotsenK };
    const flughaefen = stRoh.flughaefen.filter((x) => x !== stRoh.ziel && x !== neu);
    return { ...stRoh, lotsen: lotsenK, ziel: neu, flughaefen: [...flughaefen, neu] };
  }, [stRoh, lotsenK, ausweich.bestaetigt]);
  const ausweichen = (an: boolean) => {
    const ziel = ausweich.offen;
    setAusweich((a) => ({ ...a, offen: null, bestaetigt: an ? a.offen : a.bestaetigt }));
    if (an && ziel) void ausfuehren("vatsim_metar_anfordern", { station: ziel });
  };
  const [tastenfeld, setTastenfeld] = useState<Ziel | null>(null);
  const [chatZiel, setChatZiel] = useState<{ an: string; n: number } | null>(null);
  const lese = useLesestand(st);
  const hoeren = nurHoeren(netz);
  const captain = sharedMit(netz);
  const f = st.funk;

  // Ton bei „ruft dich“ und SELCAL, je Ereignis einmal.
  const gemeldet = useRef<Set<string>>(new Set());
  const contact = useMemo(() => contactMe(st.nachrichten, jetzt, [f.com1_aktiv_khz, f.com2_aktiv_khz], st.lotsen, contactErledigt(st.sitzung)), [st.nachrichten, jetzt, f.com1_aktiv_khz, f.com2_aktiv_khz, st.lotsen, st.sitzung]);
  const selcal = selcalAktiv(st.selcal, jetzt);
  useEffect(() => {
    const neu: string[] = [];
    for (const c of contact) if (!gemeldet.current.has(`c:${c.callsign}:${c.zeit_ms}`)) neu.push(`c:${c.callsign}:${c.zeit_ms}`);
    if (selcal && st.selcal && !gemeldet.current.has(`s:${st.selcal.zeit_ms}`)) neu.push(`s:${st.selcal.zeit_ms}`);
    if (neu.length === 0) return;
    neu.forEach((k) => gemeldet.current.add(k));
    if (anzeige.ton) spieleChatTon("direkt", null);
  }, [contact, selcal, st.selcal, anzeige.ton]);

  const modeC = modeCAn(f.xpdr_modus);

  return (
    <div className="vt-verbunden">
      <div className="vt-kopf">
        <span className="vt-kopf__titel">VATSIM</span>
        <span className="vt-status">
          <span className="vt-punkt" />{" "}
          {hoeren
            ? t("vatsim.kopf.observer", { ruf: netz.callsign })
            : captain
              ? t("vatsim.kopf.shared", { ruf: netz.callsign, captain })
              : [netz.callsign, netz.type_code, netz.selcal ? `SELCAL ${netz.selcal}` : null].filter(Boolean).join(" · ")}
        </span>
        {st.abflug && <span className="vt-dim">{t("vatsim.kopf.flug", { flug: st.vorschlag.flugnummer ?? "—", abflug: st.abflug, ziel: st.ziel ?? "—" })}</span>}
        <span className="vt-kopf__rechts">
          <span className="vt-dim">{t("vatsim.kopf.online", { dauer: dauer(jetzt - verbindungsBeginn(netz, feed ? eigenerPilot(feed.pilots, netz, captain) : undefined)) })}</span>
          {trennenFragen ? (
            <span className="vt-trennen-frage" role="alertdialog" aria-label={t("vatsim.trennen_frage")}>
              <span>{t("vatsim.trennen_frage")}</span>
              <button className="button button--primary" disabled={busy} onClick={() => { setTrennenFragen(false); void ausfuehren("vatsim_trennen"); }}>{t("vatsim.trennen")}</button>
              <button className="button button--ghost" onClick={() => setTrennenFragen(false)}>{t("vatsim.abbrechen")}</button>
            </span>
          ) : (
            <button className="button button--secondary" disabled={busy} onClick={() => setTrennenFragen(true)}>{t("vatsim.trennen")}</button>
          )}
        </span>
      </div>
      {ausweich.offen && (
        <div className="vt-ausweich" role="alert">
          <span>{t("vatsim.ausweich.frage", { ziel: ausweich.offen, geplant: stRoh.ziel ?? "—" })}</span>
          <button className="button button--primary" onClick={() => ausweichen(true)}>{t("vatsim.ausweich.bestaetigen")}</button>
          <button className="button button--ghost" onClick={() => ausweichen(false)}>{t("vatsim.ausweich.verwerfen")}</button>
        </div>
      )}
      {ausweich.bestaetigt && ausweich.bestaetigt !== stRoh.ziel && (
        <div className="vt-ausweich vt-ausweich--aktiv" role="status">
          {t("vatsim.ausweich.aktiv", { ziel: ausweich.bestaetigt, geplant: stRoh.ziel ?? "—" })}
        </div>
      )}
      {hoeren ? <div className="vt-observer" role="status">{t("vatsim.observer_hinweis")}</div> : <Pruefzeile st={st} feed={feed} neuLaden={feedNeuLaden} />}
      <Statuszeile st={st} feed={feed} />
      <Funkleiste
        f={f}
        funk={funk}
        busy={busy}
        nurHoeren={hoeren}
        onTippen={setTastenfeld}
        onModeC={() => void ausfuehren("vatsim_mode_c", { an: !(modeC ?? false) })}
        onIdent={() => ausfuehren("vatsim_ident")}
      />
      <OhneLotsen f={f} funk={funk} busy={busy} abflug={st.abflug} ziel={st.ziel} />
      <div className="vt-haupt">
        <LotsenListe
          st={st}
          feed={feed}
          funk={funk}
          busy={busy}
          ausfuehren={ausfuehren}
          anzeige={anzeige}
          chatMit={(an) => setChatZiel((z) => ({ an, n: (z?.n ?? 0) + 1 }))}
          ungelesen={lese.ungelesen}
          jetzt={jetzt}
        />
        <Nachrichten st={st} feed={feed} busy={busy} ausfuehren={ausfuehren} funk={funk} ziel={chatZiel} nurHoeren={hoeren} lese={lese} jetzt={jetzt} />
      </div>
      {tastenfeld && <Tastenfeld ziel={tastenfeld} f={f} raster={anzeige.raster} funk={funk} zu={() => setTastenfeld(null)} />}
    </div>
  );
}

/** Prüfzeile (T4, F15): Rufzeichen, SimBrief, VATSIM-Flugplan, Standort, CDM-Startfenster. */
/** X7 wie Handoff (Statuszeile): Verbindungen auf einen Blick, Einzelheiten aufklappbar. */
function Statuszeile({ st, feed }: { st: VatsimStatus; feed: VatsimData | null }) {
  const { t } = useTranslation();
  // SimBrief steht dabei, zählt aber nicht zur Ampel: ohne OFP (VFR, Observer,
  // Shared Cockpit) ist nichts kaputt.
  const teile: [string, boolean, boolean][] = [
    [t("vatsim.status.plugin"), st.plugin_verbunden, true],
    [t("vatsim.status.sim"), st.funk.verfuegbar, true],
    [t("vatsim.status.feed"), feed !== null, true],
    [st.vorschlag.ofp ? t("vatsim.status.simbrief") : t("vatsim.status.simbrief_keiner"), st.vorschlag.ofp, false],
  ];
  const fehlen = teile.filter(([, ok, zaehlt]) => zaehlt && !ok).length;
  const alleOk = fehlen === 0;
  return (
    <details className="vt-verbstatus">
      <summary>
        <span className={`vt-verbstatus__punkt${alleOk ? " vt-verbstatus__punkt--ok" : ""}`} aria-hidden />
        {alleOk ? t("vatsim.status.alles_ok") : t("vatsim.status.fehlen", { count: fehlen })}
      </summary>
      <ul>
        {teile.map(([text, ok, zaehlt]) => (
          // Was nicht zur Ampel zählt (SimBrief), fehlt neutral statt als Warnung.
          <li key={text} className={ok ? "vt-verbstatus--ok" : zaehlt ? "vt-verbstatus--nein" : "vt-dim"}>{ok ? "✓" : zaehlt ? "✕" : "–"} {text}</li>
        ))}
      </ul>
      <div className="vt-dim vt-klein0">
        {t("vatsim.status.versionen", { vpilot: st.vpilot_version ?? "—", plugin: st.plugin_version ?? "—" })}
      </div>
    </details>
  );
}

function Pruefzeile({ st, feed, neuLaden }: { st: VatsimStatus; feed: VatsimData | null; neuLaden?: () => void }) {
  const { t } = useTranslation();
  const netz = st.netzwerk!;
  const v = st.vorschlag;
  const [cdmOffen, setCdmOffen] = useState(false);
  const [plaetze, setPlaetze] = useState<Map<string, [number, number]> | undefined>(undefined);
  useEffect(() => {
    // Ohne Abbruchsignal (gemeinsamer Zwischenspeicher, siehe LotsenListe).
    let aktiv = true;
    loadVatSpy().then((d) => { if (aktiv) setPlaetze(d.airports); }, () => undefined);
    return () => { aktiv = false; };
  }, []);
  // F13: abgehoben laut Backend (AeroACARS-Flug oder in dieser VATSIM-Verbindung
  // schon in der Luft), übersteht Reiterwechsel; nach der Landung steht man am Ziel.
  const pos = st.funk.position;
  const ich = feed ? eigenerPilot(feed.pilots, netz, sharedMit(netz)) : undefined;
  const befunde = flugplanBefunde(
    ich,
    { abflug: st.abflug, ziel: st.ziel, typ: v.geplant_typ },
    plaetze,
    pos ? { lat: pos.lat, lon: pos.lon, gs_kt: pos.gs_kt, abgehoben: st.abgehoben } : null,
  );
  const [vdgs] = useVdgsStand(!!st.abflug);
  const stand = vdgs?.stand ?? null;
  const ref = stand ? referenz(stand) : null;
  const fenster = ref ? anlassfenster(ref.zeit) : null;
  const bis = ref ? minutenBis(ref.zeit) : null;

  const punkt = (art: "ok" | "warn", text: string, key: string) => (
    <span key={key} className={`vt-pruefpunkt vt-pruefpunkt--${art}`}>{art === "ok" ? "✓" : "⚠"} {text}</span>
  );
  const befundText = (b: FlugplanBefund): string => {
    switch (b.code) {
      case "kein_flugplan": return t("vatsim.pruef.kein_flugplan");
      case "standort": return t("vatsim.pruef.standort", { abflug: b.abflug, nm: Math.round(b.nm) });
      default: return t(`vatsim.pruef.${b.code}`, { vatsim: b.vatsim, gebucht: b.gebucht });
    }
  };

  const punkte = [];
  if (v.simbrief_rufzeichen) {
    punkte.push(netz.callsign === v.simbrief_rufzeichen || sharedMit(netz) === v.simbrief_rufzeichen
      ? punkt("ok", t("vatsim.pruef.ruf_ok", { ruf: netz.callsign, flug: v.flugnummer ?? v.simbrief_rufzeichen }), "ruf")
      : punkt("warn", t("vatsim.pruef.ruf_anders", { ruf: netz.callsign, simbrief: v.simbrief_rufzeichen }), "ruf"));
  }
  if (st.abflug && v.ofp) punkte.push(punkt("ok", t("vatsim.pruef.simbrief", { abflug: st.abflug, ziel: st.ziel ?? "—" }), "sb"));
  if (!feed || !ich) punkte.push(<span key="fp" className="vt-pruefpunkt vt-dim">{t("vatsim.pruef.feed_wartet")}</span>);
  else if (befunde.length === 0) punkte.push(punkt("ok", t("vatsim.pruef.plan_ok"), "fp"));
  else befunde.forEach((b, i) => punkte.push(punkt("warn", befundText(b), `b${i}`)));
  if (cidAbweichend(ich, netz, sharedMit(netz))) punkte.push(punkt("warn", t("vatsim.pruef.cid_anders"), "cid"));

  let cdmText: string | null = null;
  if (stand && ref) {
    cdmText = bis === null ? `${ref.art} ${ref.zeit}`
      : bis > 0 ? t("vatsim.cdm.fenster_in", { min: bis })
      : bis >= -5 ? t("vatsim.cdm.fenster_jetzt")
      : t("vatsim.cdm.fenster_vorbei", { art: ref.art, zeit: ref.zeit });
  } else if (vdgs?.cdm_platz) {
    cdmText = t("vatsim.cdm.kein_eintrag");
  }

  return (
    <div className="vt-pruef">
      <div className="vt-pruef__zeile">
        {punkte}
        {neuLaden && (
          <button className="button button--ghost vt-klein-knopf" onClick={neuLaden} title={t("vatsim.pruef.neu_laden_titel")}>
            {t("vatsim.pruef.neu_laden")}
          </button>
        )}
        {cdmText && (
          <button className={`vt-stup${bis !== null && bis <= 0 && bis >= -5 ? " vt-stup--jetzt" : " vt-stup--vor"}${cdmOffen ? " vt-stup--offen" : ""}`} aria-expanded={cdmOffen} onClick={() => setCdmOffen(!cdmOffen)}>
            {cdmText}
          </button>
        )}
      </div>
      {cdmOffen && (
        <div className="vt-cdm">
          {stand ? (
            [
              ["TOBT", stand.tobt || "–", stand.tobt_wunsch ? t("vatsim.cdm.wunsch", { zeit: stand.tobt_wunsch }) : t("vatsim.cdm.tobt")],
              ["TSAT", stand.tsat || "–", t("vatsim.cdm.tsat")],
              [t("vatsim.cdm.fenster"), fenster ? `${fenster[0]}–${fenster[1]}` : "–", ref ? `${ref.art} −5 / +5 min` : ""],
              ["CTOT", stand.ctot || "–", stand.ctot ? (stand.regulierung || "") : t("vatsim.cdm.kein_slot")],
              ["EXOT", stand.taxi_min !== null ? `${stand.taxi_min} min` : "–", t("vatsim.cdm.rollzeit")],
              [t("vatsim.cdm.bahn"), stand.rwy_sid || "–", ""],
            ].map(([k, w, e]) => (
              <div key={k} className="vt-cdm__feld">
                <span className="vt-dim">{k}</span>
                <b>{w}</b>
                <span className="vt-dim vt-klein0">{e}</span>
              </div>
            ))
          ) : (
            <p className="vt-dim">{t("vatsim.cdm.kein_eintrag_lang", { ruf: vdgs?.gefragt_als ?? netz.callsign })}</p>
          )}
          <div className="vt-cdm__fuss">
            <span className="vt-dim">{t("vatsim.cdm.quelle", { ruf: vdgs?.gefragt_als ?? "—" })}</span>
            <button className="button button--ghost" onClick={() => void openExternal(VDGS_URL)}>{t("vatsim.cdm.tobt_aendern")} ↗</button>
          </div>
        </div>
      )}
    </div>
  );
}
