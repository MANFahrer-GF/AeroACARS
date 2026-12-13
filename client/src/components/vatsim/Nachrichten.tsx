// Nachrichten (R11–R13, R17, F12, F16): Reiter Funk, je Gesprächspartner,
// Wetter, Verkehr. An mich gerichtete Meldungen sind hervorgehoben, „contact
// me“ bietet die genannte Frequenz an. Der Lesestand gilt je Plugin-Sitzung,
// weil `nr` mit jeder Sitzung neu beginnt.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { VatsimData } from "../../lib/vatsimKarte";
import { aufFrequenz, frequenzAusText, selcalAktiv } from "../../lib/vatsimLotsen";
import { sharedMit, verkehrInDerNaehe } from "../../lib/vatsimNetz";
import {
  anMichGerichtet, frequenzGueltig, frequenzText, gespeichert, speichern, uhrzeit,
  type Ausfuehren, type FunkSetzen, type VatsimNachricht, type VatsimStatus,
} from "../VatsimPanel";
import { geteiltSetzen } from "../../lib/vatsimGeteilt";

const GELESEN_SCHLUESSEL = "aeroacars.vatsim.gelesen.v2";
/** Verkehr in der Nähe wie das Handoff-Plugin: bis 20 NM. */
export const VERKEHR_NM = 20;

export type Gelesen = { sitzung: number; je: Record<string, number> };

/** Geschlossene Privat-Reiter: Partner → letzte Nachrichtennummer beim Schließen. */
const geschlossen: Record<string, number> = {};
/** Sitzung, zu der die Merker gehören: Nachrichtennummern beginnen je Sitzung neu. */
let geschlossenSitzung: number | null = null;
/** Für Tests und Abmelden: alle Reiter wieder zeigen. */
export function reiterZuruecksetzen() {
  for (const k of Object.keys(geschlossen)) delete geschlossen[k];
  geschlossenSitzung = null;
}

/** Lesestand dieses Geräts und der geteilte (anderes Gerät) für die laufende Sitzung vereint. */
export function lesestandVereint(lokal: Gelesen, fern: unknown, sitzung: number): Record<string, number> {
  const je: Record<string, number> = lokal.sitzung === sitzung ? { ...lokal.je } : {};
  const f = fern as Partial<Gelesen> | null | undefined;
  if (f && f.sitzung === sitzung && f.je && typeof f.je === "object") {
    for (const [r, nr] of Object.entries(f.je)) if (typeof nr === "number" && nr > (je[r] ?? 0)) je[r] = nr;
  }
  return je;
}

export function useLesestand(st: VatsimStatus) {
  const [gelesen, setGelesen] = useState<Gelesen>(() => gespeichert(GELESEN_SCHLUESSEL, { sitzung: 0, je: {} }));
  // Neue Plugin-Sitzung: alter Lesestand passt nicht mehr zu den neuen Nummern.
  // R11 wie Handoff: ab 3.3.1 zählt auch, was auf dem anderen Gerät gelesen wurde
  // (je Reiter die höhere Nummer).
  const je = lesestandVereint(gelesen, st.geteilt?.gelesen, st.sitzung);
  const imReiter = (n: VatsimNachricht, r: string) => (r === "funk" ? n.art !== "privat" : n.art === "privat" && n.partner === r);
  const ungelesen = (r: string) => st.nachrichten.filter((n) => imReiter(n, r) && !n.ausgehend && n.nr > (je[r] ?? 0)).length;
  const lesen = (r: string) => {
    const liste = st.nachrichten.filter((n) => imReiter(n, r));
    const hoechste = liste.length ? liste[liste.length - 1].nr : 0;
    if (hoechste > (je[r] ?? 0)) {
      const neu = { sitzung: st.sitzung, je: { ...je, [r]: hoechste } };
      setGelesen(neu);
      speichern(GELESEN_SCHLUESSEL, neu);
      void geteiltSetzen("gelesen", neu);
    }
  };
  return { ungelesen, lesen, imReiter };
}

const CHAT_RAND_PX = 12;   // Luft zum unteren Rand

/** Höchste Höhe des Kastens: vom eigenen oberen Rand bis zum unteren Rand des
 *  scrollenden Bereichs (sonst des Fensters), nie mehr als der sichtbare
 *  Bereich. Thomas 11.12.2026: „dynamisch aber nie länger als Fensterrand >
 *  sonst scrollen“. In sehr kleinen Fenstern wird er flach; scrollt die Seite,
 *  klebt er oben (sticky) und wird neu gemessen, also wieder höher. */
export function chatHoechstHoehe(oben: number, unten: number, bereichHoehe: number): number {
  const platz = Math.floor(unten - oben - CHAT_RAND_PX);
  const ganz = Math.floor(bereichHoehe - CHAT_RAND_PX);
  return Math.max(0, Math.min(platz, ganz));
}

function scrollBereich(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const y = getComputedStyle(p).overflowY;
    if (y === "auto" || y === "scroll") return p;
  }
  return null;
}

/** Setzt `--vt-chat-max` am Kasten; neu bei Größe, Scrollen und wenn sich
 *  der Inhalt darüber ändert (z. B. Hinweiszeilen). */
function useBisZumRand() {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const bereich = scrollBereich(el);
    let rahmen = 0;
    const messen = () => {
      rahmen = 0;
      const r = bereich ? bereich.getBoundingClientRect() : { top: 0, bottom: window.innerHeight };
      el.style.setProperty("--vt-chat-max", `${chatHoechstHoehe(el.getBoundingClientRect().top, r.bottom, r.bottom - r.top)}px`);
    };
    const bald = () => { if (!rahmen) rahmen = requestAnimationFrame(messen); };
    messen();
    window.addEventListener("resize", bald);
    bereich?.addEventListener("scroll", bald, { passive: true });
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(bald) : null;
    const seite = el.closest(".vt-seite");
    if (ro && seite) ro.observe(seite);
    if (ro && bereich) ro.observe(bereich);
    return () => {
      window.removeEventListener("resize", bald);
      bereich?.removeEventListener("scroll", bald);
      ro?.disconnect();
      if (rahmen) cancelAnimationFrame(rahmen);
    };
  }, []);
  return ref;
}

export function Nachrichten({ st, feed, busy, ausfuehren, funk, ziel, nurHoeren, lese, jetzt }: {
  st: VatsimStatus;
  feed: VatsimData | null;
  busy: boolean;
  ausfuehren: Ausfuehren;
  funk: FunkSetzen;
  ziel: { an: string; n: number } | null;
  nurHoeren: boolean;
  lese: ReturnType<typeof useLesestand>;
  jetzt: number;
}) {
  const { t } = useTranslation();
  const [reiter, setReiterRoh] = useState<string>("funk");
  // Geschlossene Privat-Reiter (Feldbefund 09.12.2026: sonst unübersichtlich).
  // Merkt die letzte Nachrichtennummer beim Schließen; eine neuere Nachricht
  // des Partners oder ein gezieltes Öffnen holt den Reiter zurück. Modulweit,
  // damit es den Tab-Wechsel der App übersteht.
  if (geschlossenSitzung !== st.sitzung) {
    reiterZuruecksetzen();
    geschlossenSitzung = st.sitzung;
  }
  const [zu, setZu] = useState<Record<string, number>>(() => ({ ...geschlossen }));
  // Neue Sitzung, während die Seite offen bleibt (AeroACARS neu gestartet): Merker verwerfen.
  useEffect(() => setZu({ ...geschlossen }), [st.sitzung]);
  const setReiter = (r: string) => {
    if (r in geschlossen) {
      delete geschlossen[r];
      setZu({ ...geschlossen });
    }
    setReiterRoh(r);
  };
  const schliessen = (p: string) => {
    geschlossen[p] = Math.max(0, ...st.nachrichten.filter((n) => n.art === "privat" && n.partner === p).map((n) => n.nr));
    setZu({ ...geschlossen });
    if (reiter === p) setReiterRoh("funk");
  };
  const [text, setText] = useState("");
  const [neuerPartner, setNeuerPartner] = useState("");
  const eigenes = st.netzwerk?.callsign ?? null;
  const f = st.funk;

  useEffect(() => {
    if (ziel) setReiter(ziel.an);
  }, [ziel]);

  const partner = useMemo(() => {
    const p = new Set<string>();
    for (const n of st.nachrichten) if (n.art === "privat" && n.partner && n.nr > (zu[n.partner] ?? -1)) p.add(n.partner);
    if (!["funk", "wetter", "verkehr"].includes(reiter)) p.add(reiter);
    return [...p].sort();
  }, [st.nachrichten, reiter, zu]);

  const istChat = reiter !== "wetter" && reiter !== "verkehr";
  // Neueste oben (Thomas 13.12.2026): die Liste scrollt nicht mit, unten kamen neue Nachrichten ungesehen an.
  const sichtbar = istChat ? st.nachrichten.filter((n) => lese.imReiter(n, reiter)).sort((x, y) => y.nr - x.nr) : [];
  useEffect(() => {
    if (istChat) lese.lesen(reiter);
  });

  const senden = async () => {
    const an = reiter === "funk" ? null : reiter;
    if (await ausfuehren("vatsim_nachricht_senden", { an, text })) setText("");
  };
  const sendeKhz = f.sendet === 2 ? f.com2_aktiv_khz : f.com1_aktiv_khz;
  const selcal = selcalAktiv(st.selcal, jetzt);
  // Shared Cockpit: das eigene Flugzeug ist das des Kapitäns, es zählt nicht als Verkehr.
  const flugzeug = st.netzwerk ? (sharedMit(st.netzwerk) ?? st.netzwerk.callsign) : null;
  const verkehr = useMemo(
    () => (feed && flugzeug ? verkehrInDerNaehe(feed.pilots, flugzeug, VERKEHR_NM, 30, f.position) : []),
    [feed, flugzeug, f.position],
  );
  const atisFuer = (icao: string) => Object.values(st.atis).filter((a) => a.callsign.startsWith(`${icao}_`));

  const reiterListe = [
    { id: "funk", name: t("vatsim.nachrichten.funk") },
    ...partner.map((p) => ({ id: p, name: p })),
    { id: "wetter", name: t("vatsim.nachrichten.wetter") },
    { id: "verkehr", name: t("vatsim.nachrichten.verkehr", { anzahl: verkehr.length }) },
  ];

  const chatRef = useBisZumRand();

  return (
    <div className="vt-chat" ref={chatRef}>
      <div className="vt-reiter" role="tablist">
        {reiterListe.map((r) => {
          const n = r.id === "wetter" || r.id === "verkehr" ? 0 : lese.ungelesen(r.id);
          return (
            <span key={r.id} className="vt-reiter__gruppe">
              <button role="tab" aria-selected={reiter === r.id} className={`vt-reiter__knopf${reiter === r.id ? " vt-reiter__knopf--an" : ""}`} onClick={() => setReiter(r.id)}>
                {r.name}
                {n > 0 && reiter !== r.id && <span className="vt-zahl">{n}</span>}
              </button>
              {partner.includes(r.id) && (
                <button
                  type="button"
                  className="vt-reiter__zu"
                  aria-label={t("vatsim.nachrichten.reiter_schliessen", { an: r.id })}
                  title={t("vatsim.nachrichten.reiter_schliessen", { an: r.id })}
                  onClick={() => schliessen(r.id)}
                >×</button>
              )}
            </span>
          );
        })}
        <input
          className="vt-reiter__neu"
          value={neuerPartner}
          placeholder={t("vatsim.nachrichten.neu_an")}
          maxLength={12}
          disabled={!st.netzwerk || nurHoeren}
          onChange={(e) => setNeuerPartner(e.target.value.toUpperCase())}
          onKeyDown={(e) => {
            if (e.key === "Enter" && neuerPartner.trim()) {
              setReiter(neuerPartner.trim());
              setNeuerPartner("");
            }
          }}
        />
      </div>
      <div className="vt-chat__liste" role="log" aria-live="polite">
        {istChat && sichtbar.length === 0 && <p className="vt-dim">{t("vatsim.nachrichten.leer")}</p>}
        {istChat && sichtbar.map((n) => {
          const direkt = !n.ausgehend && (n.art === "privat" || anMichGerichtet(n.text, eigenes));
          const contactKhz = n.art === "privat" && !n.ausgehend && /contact me/i.test(n.text) ? frequenzAusText(n.text) : null;
          // Gekoppelte Frequenzen (12.12.2026): ist man über COM1 schon beim Absender und nennt er
          // eine seiner eigenen Frequenzen, braucht es keinen Knopf (wie contactMe „beantwortet“).
          const absender = st.lotsen[n.von];
          const schonDa = contactKhz !== null && !!absender && aufFrequenz(absender, f.com1_aktiv_khz)
            && (contactKhz === absender.frequenz_khz || (absender.weitere ?? []).includes(contactKhz));
          return (
            <div key={n.nr} className={`vt-msg${n.ausgehend ? " vt-msg--ich" : ""}${direkt && n.art !== "privat" ? " vt-msg--andich" : ""}${n.art === "rundruf" ? " vt-msg--rundruf" : ""}`}>
              <span className="vt-msg__kopf">
                {n.frequenzen_khz.length > 0 && <span>{n.frequenzen_khz.map(frequenzText).join(", ")} ·</span>}
                <span>{n.von} · {uhrzeit(n.zeit_ms)}</span>
                {direkt && n.art !== "privat" && <span className="vt-marke vt-marke--andich">{t("vatsim.nachrichten.an_dich")}</span>}
              </span>
              {n.text}
              {contactKhz !== null && f.verfuegbar && frequenzGueltig(contactKhz) && contactKhz !== f.com1_aktiv_khz && !schonDa && (
                <span className="vt-hinweis">
                  {t("vatsim.nachrichten.frequenz_erkannt")}
                  <button className="button button--primary" disabled={busy} onClick={() => void funk({ art: "aktiv", com: 1, khz: contactKhz })}>
                    {t("vatsim.nachrichten.auf_com1", { freq: frequenzText(contactKhz) })}
                  </button>
                </span>
              )}
            </div>
          );
        })}
        {reiter === "wetter" && (
          <>
            {st.flughaefen.length === 0 && <p className="vt-dim">{t("vatsim.wetter.kein_flug")}</p>}
            {st.flughaefen.map((icao) => (
              <div key={icao} className="vt-wetter">
                <span className="vt-wetter__kopf">
                  <b>{icao}</b>
                  <span className="vt-dim">{st.metars[icao] ? uhrzeit(st.metars[icao].zeit_ms) : ""}</span>
                  <button className="button button--ghost vt-klein-knopf" disabled={busy || !st.netzwerk} onClick={() => void ausfuehren("vatsim_metar_anfordern", { station: icao })}>
                    {t("vatsim.wetter.metar_holen")}
                  </button>
                </span>
                <code>{st.metars[icao]?.roh ?? t("vatsim.wetter.kein_metar")}</code>
                {atisFuer(icao).map((a) => (
                  <div key={a.callsign} className="vt-wetter vt-wetter--atis">
                    <b>
                      {a.callsign} {a.kennung ? t("vatsim.wetter.information", { kennung: a.kennung }) : ""}
                      {a.neu && <span className="vt-marke vt-marke--neu">{t("vatsim.lotsen.neu")}</span>}
                    </b>
                    <span>{a.zeilen.join(" · ")}</span>
                  </div>
                ))}
              </div>
            ))}
            <p className="vt-dim vt-klein">{st.auto_wetter ? t("vatsim.wetter.automatisch_an") : t("vatsim.wetter.automatisch_aus")}</p>
          </>
        )}
        {reiter === "verkehr" && (
          <>
            {verkehr.length === 0 && <p className="vt-dim">{feed ? t("vatsim.verkehr.keiner", { nm: VERKEHR_NM }) : t("vatsim.laden")}</p>}
            {verkehr.map((v) => (
              <div key={v.callsign} className="vt-verkehr">
                <b>{v.callsign}</b>
                <span className="vt-dim">{v.typ ?? ""}</span>
                <span>{Math.round(v.nm)} NM</span>
                <span>{v.hoeheFt < 1000 ? t("vatsim.verkehr.boden") : `FL${Math.round(v.hoeheFt / 100)}`}</span>
                <button className="button button--ghost" disabled={nurHoeren} onClick={() => setReiter(v.callsign)}>{t("vatsim.lotsen.nachricht")}</button>
              </div>
            ))}
          </>
        )}
      </div>
      {selcal && (
        <div className="vt-selcal" role="alert">
          {t("vatsim.selcal_alarm", { von: selcal, code: st.netzwerk?.selcal || "" })}
          <button className="button button--ghost" disabled={busy} onClick={() => void ausfuehren("vatsim_selcal_quittieren")}>{t("vatsim.quittieren")}</button>
        </div>
      )}
      {istChat && (
        <div className="vt-senden">
          <input
            value={text}
            maxLength={2000}
            disabled={!st.netzwerk || nurHoeren}
            placeholder={
              nurHoeren ? t("vatsim.nachrichten.observer_gesperrt")
              : reiter === "funk" ? t("vatsim.nachrichten.funk_platzhalter", { freq: sendeKhz ? frequenzText(sendeKhz) : "—", com: f.sendet ?? 1 })
              : t("vatsim.nachrichten.privat_platzhalter", { an: reiter })
            }
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && text.trim() && !busy) void senden();
            }}
          />
          <button className="button button--primary" disabled={busy || !st.netzwerk || nurHoeren || !text.trim()} onClick={() => void senden()}>
            {t("vatsim.nachrichten.senden")}
          </button>
        </div>
      )}
    </div>
  );
}
