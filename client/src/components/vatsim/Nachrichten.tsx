// Nachrichten (R11–R13, R17, F12, F16): Reiter Funk, je Gesprächspartner,
// Wetter, Verkehr. An mich gerichtete Meldungen sind hervorgehoben, „contact
// me“ bietet die genannte Frequenz an. Der Lesestand gilt je Plugin-Sitzung,
// weil `nr` mit jeder Sitzung neu beginnt.
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { VatsimData } from "../../lib/vatsimKarte";
import { frequenzAusText, selcalAktiv } from "../../lib/vatsimLotsen";
import { sharedMit, verkehrInDerNaehe } from "../../lib/vatsimNetz";
import {
  anMichGerichtet, frequenzGueltig, frequenzText, gespeichert, speichern, uhrzeit,
  type Ausfuehren, type FunkSetzen, type VatsimNachricht, type VatsimStatus,
} from "../VatsimPanel";

const GELESEN_SCHLUESSEL = "aeroacars.vatsim.gelesen.v2";
/** Verkehr in der Nähe wie das Handoff-Plugin: bis 20 NM. */
export const VERKEHR_NM = 20;

type Gelesen = { sitzung: number; je: Record<string, number> };

export function useLesestand(st: VatsimStatus) {
  const [gelesen, setGelesen] = useState<Gelesen>(() => gespeichert(GELESEN_SCHLUESSEL, { sitzung: 0, je: {} }));
  // Neue Plugin-Sitzung: alter Lesestand passt nicht mehr zu den neuen Nummern.
  const je = gelesen.sitzung === st.sitzung ? gelesen.je : {};
  const imReiter = (n: VatsimNachricht, r: string) => (r === "funk" ? n.art !== "privat" : n.art === "privat" && n.partner === r);
  const ungelesen = (r: string) => st.nachrichten.filter((n) => imReiter(n, r) && !n.ausgehend && n.nr > (je[r] ?? 0)).length;
  const lesen = (r: string) => {
    const liste = st.nachrichten.filter((n) => imReiter(n, r));
    const hoechste = liste.length ? liste[liste.length - 1].nr : 0;
    if (hoechste > (je[r] ?? 0)) {
      const neu = { sitzung: st.sitzung, je: { ...je, [r]: hoechste } };
      setGelesen(neu);
      speichern(GELESEN_SCHLUESSEL, neu);
    }
  };
  return { ungelesen, lesen, imReiter };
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
  const [reiter, setReiter] = useState<string>("funk");
  const [text, setText] = useState("");
  const [neuerPartner, setNeuerPartner] = useState("");
  const eigenes = st.netzwerk?.callsign ?? null;
  const f = st.funk;

  useEffect(() => {
    if (ziel) setReiter(ziel.an);
  }, [ziel]);

  const partner = useMemo(() => {
    const p = new Set<string>();
    for (const n of st.nachrichten) if (n.art === "privat" && n.partner) p.add(n.partner);
    if (!["funk", "wetter", "verkehr"].includes(reiter)) p.add(reiter);
    return [...p].sort();
  }, [st.nachrichten, reiter]);

  const istChat = reiter !== "wetter" && reiter !== "verkehr";
  const sichtbar = istChat ? st.nachrichten.filter((n) => lese.imReiter(n, reiter)) : [];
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

  return (
    <div className="vt-chat">
      <div className="vt-reiter" role="tablist">
        {reiterListe.map((r) => {
          const n = r.id === "wetter" || r.id === "verkehr" ? 0 : lese.ungelesen(r.id);
          return (
            <button key={r.id} role="tab" aria-selected={reiter === r.id} className={`vt-reiter__knopf${reiter === r.id ? " vt-reiter__knopf--an" : ""}`} onClick={() => setReiter(r.id)}>
              {r.name}
              {n > 0 && reiter !== r.id && <span className="vt-zahl">{n}</span>}
            </button>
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
          return (
            <div key={n.nr} className={`vt-msg${n.ausgehend ? " vt-msg--ich" : ""}${direkt && n.art !== "privat" ? " vt-msg--andich" : ""}${n.art === "rundruf" ? " vt-msg--rundruf" : ""}`}>
              <span className="vt-msg__kopf">
                {n.frequenzen_khz.length > 0 && <span>{n.frequenzen_khz.map(frequenzText).join(", ")} ·</span>}
                <span>{n.von} · {uhrzeit(n.zeit_ms)}</span>
                {direkt && n.art !== "privat" && <span className="vt-marke vt-marke--andich">{t("vatsim.nachrichten.an_dich")}</span>}
              </span>
              {n.text}
              {contactKhz !== null && f.verfuegbar && frequenzGueltig(contactKhz) && contactKhz !== f.com1_aktiv_khz && (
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
