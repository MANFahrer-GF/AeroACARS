// Verbundene VATSIM-Seite (T1–T5, T11): Kopf, Prüfzeile mit CDM, Funkleiste,
// Lotsenliste und Nachrichten. Observer (Rufzeichen auf _OBS, Kodex C3) hört
// nur; Shared Cockpit ist ebenfalls eine Observer-Verbindung, darf aber
// funken (Kodex B11, Definition „Pilot“).
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { openExternal } from "../../lib/ipc";
import { spieleChatTon } from "../../lib/chatTon";
import { loadVatSpy, type VatsimData } from "../../lib/vatsimKarte";
import { contactMe, selcalAktiv } from "../../lib/vatsimLotsen";
import { eigenerPilot, flugplanBefunde, nurHoeren, sharedMit, verbindungsBeginn, type FlugplanBefund } from "../../lib/vatsimNetz";
import type { Anzeige } from "../../lib/vatsimEinstellungen";
import { anlassfenster, referenz, minutenBis, useVdgsStand, VDGS_URL } from "../VdgsBand";
import type { Ausfuehren, FunkSetzen, VatsimStatus } from "../VatsimPanel";
import { Funkleiste, modeCAn, Tastenfeld, type Ziel } from "./Funkleiste";
import { LotsenListe } from "./LotsenListe";
import { Nachrichten, useLesestand } from "./Nachrichten";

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

export function VerbundenSeite({ st, busy, ausfuehren, funk, feed, anzeige }: {
  st: VatsimStatus;
  busy: boolean;
  ausfuehren: Ausfuehren;
  funk: FunkSetzen;
  feed: VatsimData | null;
  anzeige: Anzeige;
}) {
  const { t } = useTranslation();
  const netz = st.netzwerk!;
  const jetzt = useJetzt();
  const [tastenfeld, setTastenfeld] = useState<Ziel | null>(null);
  const [chatZiel, setChatZiel] = useState<{ an: string; n: number } | null>(null);
  const lese = useLesestand(st);
  const hoeren = nurHoeren(netz);
  const captain = sharedMit(netz);
  const f = st.funk;

  // Ton bei „ruft dich“ und SELCAL, je Ereignis einmal.
  const gemeldet = useRef<Set<string>>(new Set());
  const contact = useMemo(() => contactMe(st.nachrichten, jetzt, [f.com1_aktiv_khz, f.com2_aktiv_khz], st.lotsen), [st.nachrichten, jetzt, f.com1_aktiv_khz, f.com2_aktiv_khz, st.lotsen]);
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
          <button className="button button--secondary" disabled={busy} onClick={() => void ausfuehren("vatsim_trennen")}>{t("vatsim.trennen")}</button>
        </span>
      </div>
      {hoeren ? <div className="vt-observer" role="status">{t("vatsim.observer_hinweis")}</div> : <Pruefzeile st={st} feed={feed} />}
      <Funkleiste
        f={f}
        funk={funk}
        busy={busy}
        nurHoeren={hoeren}
        onTippen={setTastenfeld}
        onModeC={() => void ausfuehren("vatsim_mode_c", { an: !(modeC ?? false) })}
        onIdent={() => ausfuehren("vatsim_ident")}
      />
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
function Pruefzeile({ st, feed }: { st: VatsimStatus; feed: VatsimData | null }) {
  const { t } = useTranslation();
  const netz = st.netzwerk!;
  const v = st.vorschlag;
  const [cdmOffen, setCdmOffen] = useState(false);
  const [plaetze, setPlaetze] = useState<Map<string, [number, number]> | undefined>(undefined);
  useEffect(() => {
    const ab = new AbortController();
    loadVatSpy(ab.signal).then((d) => setPlaetze(d.airports), () => undefined);
    return () => ab.abort();
  }, []);
  // F13: abgehoben laut Backend (AeroACARS-Flug oder in dieser VATSIM-Verbindung
  // schon in der Luft), übersteht Reiterwechsel; nach der Landung steht man am Ziel.
  const pos = st.funk.position;
  const ich = feed ? eigenerPilot(feed.pilots, netz, sharedMit(netz)) : undefined;
  const befunde = flugplanBefunde(
    ich,
    { abflug: st.abflug, ziel: st.ziel, typ: v.typ },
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
  if (st.abflug) punkte.push(punkt("ok", t("vatsim.pruef.simbrief", { abflug: st.abflug, ziel: st.ziel ?? "—" }), "sb"));
  if (!feed || !ich) punkte.push(<span key="fp" className="vt-pruefpunkt vt-dim">{t("vatsim.pruef.feed_wartet")}</span>);
  else if (befunde.length === 0) punkte.push(punkt("ok", t("vatsim.pruef.plan_ok"), "fp"));
  else befunde.forEach((b, i) => punkte.push(punkt("warn", befundText(b), `b${i}`)));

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
