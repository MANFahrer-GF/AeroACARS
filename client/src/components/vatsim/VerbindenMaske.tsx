// Verbinden-Maske (T3, T4, T11, R1, R2): wie in vPilot eine Auswahl statt
// freier Felder, dazu die Prüfungen „Vor dem Verbinden“. Erfolg meldet erst
// VATSIM (F8): Die Maske wartet auf `netzwerk` und meldet nach 60 s ohne
// Antwort eine Ablehnung oder Zeitüberschreitung.
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ICAO_TYPEN, typBekannt } from "../../lib/icaoTypen";
import { loadVatSpy, type VatsimData } from "../../lib/vatsimKarte";
import { entfernungNm, STANDORT_GRENZE_NM } from "../../lib/vatsimNetz";
import { gespeichert, speichern, type Ausfuehren, type VatsimStatus } from "../VatsimPanel";

const KODEX_SCHLUESSEL = "aeroacars.vatsim.kodex.v1";
export const WARTEN_MS = 60_000;

export type Art = "pilot" | "shared" | "observer";

/** Prüfung je Art: Observer endet auf _OBS (Kodex C3), sonst 2–12 Zeichen A–Z/0–9 wie vPilot. */
export function rufzeichenOk(art: Art, ruf: string): boolean {
  const r = ruf.trim().toUpperCase();
  return art === "observer" ? /^[A-Z0-9]{1,8}_OBS$/.test(r) : /^[A-Z0-9]{2,12}$/.test(r);
}

export function selcalOk(s: string): boolean {
  return s.trim() === "" || /^[A-HJ-MP-S]{2}-?[A-HJ-MP-S]{2}$/.test(s.trim().toUpperCase());
}

/** Eingaben der Maske für die laufende Sitzung: Der Tab-Wechsel baut die
 *  Maske ab, ohne diesen Entwurf wären die Eingaben weg (Feldbefund 09.12.2026).
 *  Er gilt nur zum selben Vorschlag (`basis`): Kommt ein anderer Flug, zählt
 *  dessen Vorschlag, sonst hinge das alte Rufzeichen im neuen Flug. */
type Entwurf = { basis: string; art: Art; ruf: string; sharedRuf: string; obsRuf: string; typ: string; selcal: string };
let entwurf: Entwurf | null = null;
export function entwurfVergessen() { entwurf = null; }

function vorschlagsWerte(v: VatsimStatus["vorschlag"]) {
  return { ruf: v.rufzeichen ?? "", shared: v.rufzeichen ? `${v.rufzeichen}A` : "", typ: v.typ ?? "", selcal: v.selcal ?? "" };
}

export function VerbindenMaske({ st, busy, ausfuehren, feed }: { st: VatsimStatus; busy: boolean; ausfuehren: Ausfuehren; feed: VatsimData | null }) {
  const { t } = useTranslation();
  const v = st.vorschlag;
  const basis = `${v.rufzeichen ?? ""}|${v.typ ?? ""}`;
  const [e0] = useState(() => (entwurf && entwurf.basis === basis ? entwurf : null));
  const [art, setArt] = useState<Art>(e0?.art ?? "pilot");
  const [ruf, setRuf] = useState(e0?.ruf || v.rufzeichen || "");
  const [sharedRuf, setSharedRuf] = useState(e0?.sharedRuf || (v.rufzeichen ? `${v.rufzeichen}A` : ""));
  const [obsRuf, setObsRuf] = useState(e0?.obsRuf ?? "");
  const [typ, setTyp] = useState(e0?.typ || v.typ || "");
  const [selcal, setSelcal] = useState(e0?.selcal || v.selcal || "");
  useEffect(() => { entwurf = { basis, art, ruf, sharedRuf, obsRuf, typ, selcal }; }, [basis, art, ruf, sharedRuf, obsRuf, typ, selcal]);
  const [kodexOk, setKodexOk] = useState<boolean>(() => gespeichert(KODEX_SCHLUESSEL, false));
  const [haken, setHaken] = useState(false);
  const [wartetSeit, setWartetSeit] = useState<number | null>(null);
  const [zeitUeber, setZeitUeber] = useState(false);
  const zeit = useRef<number | null>(null);

  // Vorschlag ändert sich bei offener Maske (OFP geladen, Flug gestartet, auch
  // vom Tablet): ein Feld folgt, solange es leer ist oder noch den alten
  // Vorschlag trägt; was der Pilot selbst eingetragen hat, bleibt.
  const vorher = useRef(vorschlagsWerte(v));
  useEffect(() => {
    const alt = vorher.current;
    const neu = vorschlagsWerte(v);
    // Unverändertes Feld folgt auch einem leeren Vorschlag (kein SELCAL des
    // alten Flugzeugs stehen lassen); ein leeres Feld nimmt den neuen.
    const folgen = (x: string, a: string, n: string) => (x === a ? n : x || n);
    setRuf((r) => folgen(r, alt.ruf, neu.ruf));
    setSharedRuf((r) => folgen(r, alt.shared, neu.shared));
    setTyp((x) => folgen(x, alt.typ, neu.typ));
    setSelcal((x) => folgen(x, alt.selcal, neu.selcal));
    vorher.current = neu;
  }, [v.rufzeichen, v.typ, v.selcal]);

  useEffect(() => () => {
    if (zeit.current !== null) window.clearTimeout(zeit.current);
  }, []);

  const aktuellerRuf = art === "observer" ? obsRuf : art === "shared" ? sharedRuf : ruf;
  const rufGut = rufzeichenOk(art, aktuellerRuf);
  const typGut = art !== "pilot" || /^[A-Z0-9]{2,4}$/.test(typ.trim().toUpperCase());
  const selcalGut = art !== "pilot" || selcalOk(selcal);
  const bereit = rufGut && typGut && selcalGut && (kodexOk || haken) && !busy && wartetSeit === null;

  const verbinden = async () => {
    if (!kodexOk && haken) {
      speichern(KODEX_SCHLUESSEL, true);
      setKodexOk(true);
    }
    setZeitUeber(false);
    const ok = await ausfuehren("vatsim_verbinden", {
      args: { rufzeichen: aktuellerRuf.trim().toUpperCase(), typ: art === "pilot" ? typ.trim().toUpperCase() : "", selcal: art === "pilot" ? selcal : "", beobachter: art !== "pilot", flugzeug: v.flugzeug },
    });
    if (!ok) return;
    setWartetSeit(Date.now());
    zeit.current = window.setTimeout(() => {
      setWartetSeit(null);
      setZeitUeber(true);
    }, WARTEN_MS);
  };

  const rufHinweis = !rufGut
    ? art === "observer" ? t("vatsim.verbinden.obs_form") : t("vatsim.verbinden.ruf_form")
    : art === "observer" ? t("vatsim.verbinden.obs_ok")
    : art === "shared" ? t("vatsim.verbinden.shared_ok")
    : v.simbrief_rufzeichen && ruf.trim().toUpperCase() === v.simbrief_rufzeichen ? t("vatsim.verbinden.ruf_simbrief") : "";

  const kodexText = art === "observer" ? t("vatsim.kodex.observer") : art === "shared" ? t("vatsim.kodex.shared") : t("vatsim.kodex.text");
  const knopf = art === "observer" ? t("vatsim.verbinden.als_observer") : art === "shared" ? t("vatsim.verbinden.als_shared") : t("vatsim.verbinden.verbinden");

  return (
    <>
      <div className="vt-kopf">
        <span className="vt-kopf__titel">{t("tabs.vatsim")}</span>
        <span className="vt-status"><span className="vt-punkt vt-punkt--aus" /> {t("vatsim.verbinden.nicht_verbunden")}</span>
        {(v.flugnummer || st.abflug) && (
          <span className="vt-dim">{t("vatsim.kopf.flug", { flug: v.flugnummer ?? "—", abflug: st.abflug ?? "—", ziel: st.ziel ?? "—" })}</span>
        )}
      </div>
      <div className="vt-verbinden">
        <section className="vt-karte">
          <h3>{t("vatsim.verbinden.titel")}</h3>
          <div className="vt-form">
            <div className="vt-form__art" role="radiogroup" aria-label={t("vatsim.verbinden.als")}>
              <span>{t("vatsim.verbinden.als")}</span>
              <div className="vt-arten">
                {(["pilot", "shared", "observer"] as const).map((w) => (
                  <label key={w} className={`vt-art${art === w ? " vt-art--an" : ""}`}>
                    <input type="radio" name="vt-art" checked={art === w} onChange={() => setArt(w)} />
                    <span><b>{t(`vatsim.verbinden.art_${w}`)}</b><small>{t(`vatsim.verbinden.art_${w}_hilfe`)}</small></span>
                  </label>
                ))}
              </div>
            </div>
            <label>
              <span>{t("vatsim.verbinden.rufzeichen")}</span>
              {art === "pilot" && <input value={ruf} maxLength={12} list="vt-rufzeichen" onChange={(e) => setRuf(e.target.value.toUpperCase())} />}
              {art === "shared" && <input value={sharedRuf} maxLength={12} onChange={(e) => setSharedRuf(e.target.value.toUpperCase())} />}
              {art === "observer" && <input value={obsRuf} maxLength={12} placeholder="TK_OBS" onChange={(e) => setObsRuf(e.target.value.toUpperCase())} />}
              <span className={rufGut ? "vt-ok" : "vt-warnfarbe"}>{rufHinweis}</span>
              <datalist id="vt-rufzeichen">
                {v.simbrief_rufzeichen && <option value={v.simbrief_rufzeichen}>{t("vatsim.verbinden.quelle_simbrief")}</option>}
                {v.flugnummer && v.flugnummer !== v.simbrief_rufzeichen && <option value={v.flugnummer}>{t("vatsim.verbinden.quelle_flugnummer")}</option>}
                {v.zuletzt && v.zuletzt !== v.simbrief_rufzeichen && v.zuletzt !== v.flugnummer && <option value={v.zuletzt}>{t("vatsim.verbinden.quelle_zuletzt")}</option>}
              </datalist>
            </label>
            <label>
              <span>{t("vatsim.verbinden.typ")}</span>
              <input value={art === "pilot" ? typ : ""} maxLength={4} list="vt-typen" disabled={art !== "pilot"} placeholder={t("vatsim.verbinden.typ_suchen")} onChange={(e) => setTyp(e.target.value.toUpperCase())} />
              {art !== "pilot" ? <span /> : !typGut ? <span className="vt-warnfarbe">{t("vatsim.verbinden.typ_form")}</span>
                : typBekannt(typ) ? <span className="vt-ok">{v.geplant_typ && typ.trim().toUpperCase() === v.geplant_typ ? t("vatsim.verbinden.typ_simbrief") : ""}</span>
                : <span className="vt-warnfarbe">{t("vatsim.verbinden.typ_unbekannt")}</span>}
              <datalist id="vt-typen">{ICAO_TYPEN.map(([c, n]) => <option key={c} value={c}>{n}</option>)}</datalist>
            </label>
            <label>
              <span>{t("vatsim.verbinden.selcal")}</span>
              <input value={art === "pilot" ? selcal : ""} maxLength={5} placeholder="AB-CD" disabled={art !== "pilot"} onChange={(e) => setSelcal(e.target.value.toUpperCase())} />
              {art !== "pilot" ? <span /> : selcalGut ? <span className="vt-dim">{t("vatsim.verbinden.selcal_frei")}</span> : <span className="vt-warnfarbe">{t("vatsim.verbinden.selcal_form")}</span>}
            </label>
          </div>
          <div className="vt-kodex">
            <b>{t("vatsim.kodex.titel")}</b>
            <span>{kodexText}</span>
            {!kodexOk && (
              <label>
                <input type="checkbox" checked={haken} onChange={(e) => setHaken(e.target.checked)} /> {t("vatsim.kodex.bestaetigen")}
              </label>
            )}
          </div>
          <div className="vt-reihe vt-reihe--mitte">
            <button className="button button--primary" disabled={!bereit} onClick={() => void verbinden()}>
              {wartetSeit !== null ? t("vatsim.verbinden.wartet") : knopf}
            </button>
            <span className="vt-dim vt-klein0">
              {zeitUeber ? <span className="vt-warnfarbe">{t("vatsim.verbinden.keine_antwort")}</span> : t("vatsim.verbinden.erfolg_erst")}
            </span>
          </div>
        </section>
        <VorDemVerbinden st={st} feed={feed} ruf={aktuellerRuf.trim().toUpperCase()} />
      </div>
    </>
  );
}

/** Prüfungen vor dem Verbinden: SimBrief, VATSIM-Plan, Standort, Rufzeichen frei, wer online ist. */
function VorDemVerbinden({ st, feed, ruf }: { st: VatsimStatus; feed: VatsimData | null; ruf: string }) {
  const { t } = useTranslation();
  const v = st.vorschlag;
  const [plaetze, setPlaetze] = useState<Map<string, [number, number]> | null>(null);
  useEffect(() => {
    // Ohne Abbruchsignal (gemeinsamer Zwischenspeicher, siehe LotsenListe).
    let aktiv = true;
    loadVatSpy().then((d) => { if (aktiv) setPlaetze(d.airports); }, () => undefined);
    return () => { aktiv = false; };
  }, []);
  const plan = feed?.pilots.find((p) => p.callsign === ruf) ?? feed?.prefiles?.find((p) => p.callsign === ruf);
  const belegt = feed?.pilots.some((p) => p.callsign === ruf) ?? false;
  const online = useMemo(
    () => (feed?.controllers ?? []).filter((c) => st.abflug && c.callsign.startsWith(`${st.abflug}_`)).map((c) => c.callsign),
    [feed, st.abflug],
  );
  const atis = feed?.atis?.find((a) => st.abflug && a.callsign.startsWith(`${st.abflug}_`));
  const pos = st.funk.position;
  const ort = st.abflug ? plaetze?.get(st.abflug) : undefined;
  const nm = pos && ort ? entfernungNm(pos.lat, pos.lon, ort[1], ort[0]) : null;
  const fp = plan?.flight_plan ?? null;

  const zeile = (art: "ok" | "warn" | "info", inhalt: React.ReactNode, key: string) => (
    <div key={key} className="vt-check">
      <span className={art === "ok" ? "vt-ok" : art === "warn" ? "vt-warnfarbe" : "vt-dim"}>{art === "ok" ? "✓" : art === "warn" ? "⚠" : "i"}</span>
      <span>{inhalt}</span>
    </div>
  );

  return (
    <section className="vt-karte">
      <h3>{t("vatsim.vorher.titel")}</h3>
      {st.abflug && v.ofp
        ? zeile("ok", t("vatsim.vorher.simbrief", { flug: v.flugnummer ?? "—", ruf: v.simbrief_rufzeichen ?? v.flugnummer ?? "—", abflug: st.abflug, ziel: st.ziel ?? "—", typ: v.geplant_typ ?? "—" }), "sb")
        : zeile("info", t("vatsim.vorher.kein_flug", { tab: t("tabs.flug") }), "sb")}
      {!feed
        ? zeile("info", t("vatsim.vorher.feed_laedt"), "fp")
        : !ruf
          ? zeile("info", t("vatsim.vorher.ruf_fehlt"), "fp")
        : !fp
          ? zeile("warn", t("vatsim.vorher.kein_plan", { ruf }), "fp")
          : fp.aircraft_short && v.geplant_typ && fp.aircraft_short.toUpperCase() !== v.geplant_typ
            ? zeile("warn", t("vatsim.vorher.plan_typ", { ruf, typ: fp.aircraft_short, gebucht: v.geplant_typ }), "fp")
            : fp.departure && st.abflug && fp.departure.toUpperCase() !== st.abflug
              ? zeile("warn", t("vatsim.vorher.plan_abflug", { ruf, abflug: fp.departure, gebucht: st.abflug }), "fp")
              : zeile("ok", t("vatsim.vorher.plan_ok", { ruf }), "fp")}
      {nm !== null && st.abflug && (nm <= STANDORT_GRENZE_NM
        ? zeile("ok", t("vatsim.vorher.standort_ok", { abflug: st.abflug }), "ort")
        : zeile("warn", t("vatsim.vorher.standort_weg", { abflug: st.abflug, nm: Math.round(nm) }), "ort"))}
      {feed && ruf && zeile(belegt ? "warn" : "ok", belegt ? t("vatsim.vorher.ruf_belegt", { ruf }) : t("vatsim.vorher.ruf_frei", { ruf }), "frei")}
      {feed && st.abflug && zeile("info", online.length
        ? t("vatsim.vorher.online", { liste: online.join(", ") }) + (atis?.code ? ` · ATIS ${atis.code}` : "")
        : t("vatsim.vorher.niemand_online", { abflug: st.abflug }), "online")}
    </section>
  );
}
