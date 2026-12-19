// Einstellungen › Cockpit: Abschnitte „VATSIM“ und „Pilot Ears“ (T9, T10).
// Nur, wenn der Host vPilot kann (Windows) und das Programm `vatsim-1` meldet,
// genau wie der Reiter. Anzeige-Einstellungen gelten je Gerät (localStorage),
// Programm-Einstellungen (Autostart, Wetter) stehen im Client.
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatIpcError, invoke, openExternal } from "../../lib/ipc";
import { useMenueProgramme } from "../../lib/menueProgramme";
import { vatsimVerfuegbar } from "../../lib/vatsimVerfuegbar";
import { FARB_GRUPPEN, THEMEN_MAX, farbenVon, themaLoeschen, themaSpeichern, useAnzeige, useGeteilteAnzeige, type Anzeige } from "../../lib/vatsimEinstellungen";
import type { VatsimStatus } from "../VatsimPanel";
import "../vatsim.css";
import { pilotEarsZustand, programmName, type PilotEarsConfig, type PilotEarsStatus } from "../PilotEarsSeite";

function Haken({ an, onChange, titel, hinweis, disabled }: { an: boolean; onChange: (v: boolean) => void; titel: string; hinweis?: string; disabled?: boolean }) {
  return (
    <label className="settings__checkbox">
      <input type="checkbox" checked={an} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span>
        <strong>{titel}</strong>
        {hinweis && <span className="settings__row-hint">{hinweis}</span>}
      </span>
    </label>
  );
}

/** Anleitung für Piloten und Airlines: was vPilot-Plugin und Pilot Ears tun. */
export const ANLEITUNG_ZUSATZPROGRAMME = "https://live.kant.ovh/guides/zusatzprogramme/";

/** `teil`: Der Assistent fragt die Menüleiste im Schritt „Extras“ und die
 *  Programm-Einstellungen im Schritt „Planung“; die Einstellungen zeigen alles. */
export function VatsimEinstellungen({ teil = "alles" }: { teil?: "alles" | "menue" | "programme" } = {}) {
  const { t } = useTranslation();
  const [an, setAn] = useState(false);
  const [st, setSt] = useState<VatsimStatus | null>(null);
  const [pe, setPe] = useState<PilotEarsStatus | null>(null);
  const [peCfg, setPeCfg] = useState<PilotEarsConfig | null>(null);
  const [neuesProgramm, setNeuesProgramm] = useState("");
  const [fehler, setFehler] = useState<string | null>(null);
  const [ladeFehler, setLadeFehler] = useState(false);
  const [anzeige, setAnzeige] = useAnzeige();
  const [menue, setMenue] = useMenueProgramme();
  const [themaName, setThemaName] = useState("");
  useGeteilteAnzeige(st?.geteilt);

  const laden = useCallback(async () => {
    try {
      const s = await invoke<VatsimStatus>("vatsim_status");
      setSt(s);
      setLadeFehler(false);
      const p = await invoke<PilotEarsStatus>("pilotears_status");
      setPe(p);
      if (p?.verbunden) setPeCfg(await invoke<PilotEarsConfig>("pilotears_befehl", { cmd: "getConfig", args: {} }));
      else setPeCfg(null);
    } catch {
      /* Abschnitt bleibt beim alten Stand; war noch keiner da, Hinweis statt leerer Fläche. */
      setLadeFehler(true);
    }
  }, []);

  useEffect(() => {
    let weg = false;
    void invoke<{ faehigkeiten?: unknown }>("paket_info")
      .then((i) => vatsimVerfuegbar(Array.isArray(i?.faehigkeiten) ? i.faehigkeiten : [], () => invoke<{ unterstuetzt?: boolean }>("vatsim_status")))
      .then((ja) => {
        if (weg) return;
        setAn(ja);
        if (ja) void laden();
      })
      .catch(() => undefined);
    return () => { weg = true; };
  }, [laden]);

  const befehl = async (cmd: string, args: Record<string, unknown>) => {
    setFehler(null);
    try {
      await invoke(cmd, args);
      await laden();
    } catch (e) {
      setFehler(formatIpcError(e));
    }
  };
  const peSetzen = (felder: PilotEarsConfig) => void befehl("pilotears_befehl", { cmd: "setConfig", args: felder });
  const aendern = (teil: Partial<Anzeige>) => setAnzeige({ ...anzeige, ...teil });

  if (!an) return null;
  if (!st) return ladeFehler ? <p className="settings__row-hint" role="alert">{t("vatsim.einst.lade_fehler")}</p> : null;
  const vorlagen: [string, string][] = [
    ["standard", t("vatsim.einst.vorlage_standard")],
    ["gruen", t("vatsim.einst.vorlage_gruen")],
    ["rot", t("vatsim.einst.vorlage_rot")],
    ["gedeckt", t("vatsim.einst.vorlage_gedeckt")],
    ...anzeige.themen.map((x): [string, string] => [`thema:${x.name}`, `★ ${x.name}`]),
    ["eigen", t("vatsim.einst.vorlage_eigen")],
  ];
  const auswahl = anzeige.vorlage === "eigen" && anzeige.thema && anzeige.themen.some((x) => x.name === anzeige.thema) ? `thema:${anzeige.thema}` : anzeige.vorlage;
  const waehlen = (w: string) => {
    if (w.startsWith("thema:")) {
      const x = anzeige.themen.find((y) => y.name === w.slice(6));
      if (x) aendern({ vorlage: "eigen", eigen: { ...x.farben }, thema: x.name });
    } else aendern({ vorlage: w as Anzeige["vorlage"], thema: null });
  };
  const farben = farbenVon(anzeige);
  // Wie Handoff: eine Farbe ändern macht aus der Vorlage eine eigene Kopie.
  const farbeSetzen = (g: (typeof FARB_GRUPPEN)[number], wert: string) => aendern({ vorlage: "eigen", eigen: { ...farben, [g]: wert }, thema: null });
  const themaSichern = () => {
    setAnzeige(themaSpeichern(anzeige, themaName));
    setThemaName("");
  };
  const peZustand = pe ? pilotEarsZustand(pe) : null;
  // Ausblenden heißt: nicht nutzen. Dann startet AeroACARS das Programm auch nicht mehr mit.
  const menueSetzen = (programm: "vatsim" | "pilotears", sichtbar: boolean) => {
    setMenue({ ...menue, [programm]: sichtbar });
    if (sichtbar) return;
    if (programm === "vatsim" && st.vpilot_autostart) void befehl("vatsim_autostart_setzen", { programm: "vpilot", an: false });
    if (programm === "pilotears" && st.pilotears_autostart) void befehl("vatsim_autostart_setzen", { programm: "pilotears", an: false });
  };

  return (
    <>
      {teil !== "programme" && (
      <div className="settings__section" data-testid="menue-programme">
        <h3>{t("vatsim.menue.titel")}</h3>
        <p className="settings__row-hint">{t("vatsim.menue.text")}</p>
        <Haken an={menue.vatsim} onChange={(v) => menueSetzen("vatsim", v)} titel={t("vatsim.menue.vatsim")} hinweis={t("vatsim.menue.vatsim_hinweis")} />
        <Haken an={menue.pilotears} onChange={(v) => menueSetzen("pilotears", v)} titel={t("vatsim.menue.pilotears")} hinweis={t("vatsim.menue.pilotears_hinweis")} />
        <button type="button" className="button button--ghost" onClick={() => void openExternal(ANLEITUNG_ZUSATZPROGRAMME)}>
          {t("vatsim.menue.anleitung")}
        </button>
      </div>
      )}
      {teil !== "menue" && menue.vatsim && (
      <div className="settings__section">
        <h3>VATSIM</h3>
        {fehler && <p className="settings__row-hint" role="alert">{fehler}</p>}
        <label className="settings__field">
          <span className="settings__field-label">{t("vatsim.einst.farben")}</span>
          <select value={auswahl} onChange={(e) => waehlen(e.target.value)}>
            {vorlagen.map(([w, n]) => <option key={w} value={w}>{n}</option>)}
          </select>
        </label>
        <div className="vt-themen">
          <input
            value={themaName}
            maxLength={30}
            placeholder={t("vatsim.einst.thema_name")}
            aria-label={t("vatsim.einst.thema_name")}
            onChange={(e) => setThemaName(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && themaName.trim()) themaSichern(); }}
          />
          <button
            className="button button--secondary"
            disabled={!themaName.trim() || (anzeige.themen.length >= THEMEN_MAX && !anzeige.themen.some((x) => x.name === themaName.trim()))}
            onClick={themaSichern}
          >
            {t("vatsim.einst.thema_speichern")}
          </button>
          {auswahl.startsWith("thema:") && (
            <button className="button button--ghost" onClick={() => setAnzeige(themaLoeschen(anzeige, anzeige.thema ?? ""))}>
              {t("vatsim.einst.thema_loeschen")}
            </button>
          )}
        </div>
        <div className="vt-farben">
          {FARB_GRUPPEN.map((g) => (
            <label key={g} className="vt-farbe">
              <input
                type="color"
                value={farben[g]}
                aria-label={t(`vatsim.einst.gruppe_${g}`)}
                onChange={(e) => farbeSetzen(g, e.target.value)}
              />
              {t(`vatsim.einst.gruppe_${g}`)}
            </label>
          ))}
        </div>
        <label className="settings__field">
          <span className="settings__field-label">{t("vatsim.einst.zeilenton")}</span>
          <input
            type="range"
            min={5}
            max={45}
            step={1}
            value={anzeige.zeilenton}
            aria-label={t("vatsim.einst.zeilenton")}
            onChange={(e) => aendern({ zeilenton: Number(e.target.value) })}
          />
          <span className="vt-dim">{anzeige.zeilenton} %</span>
        </label>
        <label className="settings__field">
          <span className="settings__field-label">{t("vatsim.einst.raster")}</span>
          <select value={anzeige.raster} onChange={(e) => aendern({ raster: e.target.value as Anzeige["raster"] })}>
            <option value="833">{t("vatsim.einst.raster_833")}</option>
            <option value="25">{t("vatsim.einst.raster_25")}</option>
          </select>
        </label>
        <Haken an={st.auto_wetter} onChange={(v) => void befehl("vatsim_auto_wetter_setzen", { an: v })} titel={t("vatsim.einst.wetter")} hinweis={t("vatsim.einst.wetter_hinweis")} />
        <Haken an={anzeige.gerasteteAusblenden} onChange={(v) => aendern({ gerasteteAusblenden: v })} titel={t("vatsim.einst.gerastete")} />
        <Haken an={anzeige.ton} onChange={(v) => aendern({ ton: v })} titel={t("vatsim.einst.ton")} hinweis={t("vatsim.einst.ton_hinweis")} />
        <Haken an={anzeige.wach} onChange={(v) => aendern({ wach: v })} titel={t("vatsim.einst.wach")} hinweis={t("vatsim.einst.wach_hinweis")} />
        <Haken an={st.vpilot_autostart} onChange={(v) => void befehl("vatsim_autostart_setzen", { programm: "vpilot", an: v })} titel={t("vatsim.einst.vpilot_autostart")} hinweis={t("vatsim.einst.vpilot_autostart_hinweis")} />
        <p className="settings__row-hint">
          {st.plugin_installiert === false ? t("vatsim.einst.plugin_fehlt")
            : st.plugin_aktuell === false ? t("vatsim.einst.plugin_alt")
            : st.plugin_installiert ? t("vatsim.einst.plugin_ok", { version: st.plugin_version ?? "—" })
            : t("vatsim.einst.plugin_unbekannt")}
        </p>
        {st.plugin_enthalten && (
          <button
            className="button button--ghost"
            style={{ alignSelf: "flex-start" }}
            disabled={st.vpilot_laeuft}
            title={st.vpilot_laeuft ? t("vatsim.start.vpilot_schliessen") : undefined}
            onClick={() => void befehl("vatsim_plugin_installieren", {})}
          >
            {t("vatsim.einst.plugin_neu")}
          </button>
        )}
      </div>
      )}

      {teil !== "menue" && menue.pilotears && (
      <div className="settings__section">
        <h3>Pilot Ears</h3>
        <Haken an={st.pilotears_autostart} onChange={(v) => void befehl("vatsim_autostart_setzen", { programm: "pilotears", an: v })} titel={t("vatsim.einst.pe_autostart")} hinweis={t("vatsim.einst.pe_autostart_hinweis")} />
        {peCfg ? (
          <>
            <Haken an={peCfg.autoEngageOnVPilot ?? false} onChange={(v) => peSetzen({ autoEngageOnVPilot: v })} titel={t("vatsim.einst.pe_mit_vpilot")} hinweis={t("vatsim.einst.pe_mit_vpilot_hinweis")} />
            {/* Weitere Funk-Programme wie im Fenster (Liste, Klick entfernt, „+ Programm“). */}
            {Array.isArray(peCfg.extraClientPrograms) && (() => {
              const liste = peCfg.extraClientPrograms;
              const dazu = () => {
                const n = programmName(neuesProgramm);
                if (n.length > 64) return;   // Pilot Ears nimmt 1–64 Zeichen (ConfigRules); ein Pfad davor ist erlaubt
                setNeuesProgramm("");
                if (!n || liste.some((x) => x.toLowerCase() === n.toLowerCase())) return;
                peSetzen({ extraClientPrograms: [...liste, n] });
              };
              return (
                <div className="vt-programme-block">
                  <strong>{t("vatsim.einst.pe_programme")}</strong>
                  <span className="settings__row-hint">{t("vatsim.einst.pe_programme_hinweis")}</span>
                  <div className="vt-reihe vt-programme">
                    {liste.map((n) => (
                      <button
                        key={n}
                        className="button button--ghost"
                        aria-label={t("vatsim.einst.pe_programm_weg", { name: n })}
                        onClick={() => peSetzen({ extraClientPrograms: liste.filter((x) => x !== n) })}
                      >
                        {n}.exe ✕
                      </button>
                    ))}
                    <input
                      value={neuesProgramm}
                      maxLength={200}
                      placeholder={t("vatsim.einst.pe_programm_platzhalter")}
                      onChange={(e) => setNeuesProgramm(e.target.value)}
                      onKeyDown={(e) => { if (e.key === "Enter") dazu(); }}
                    />
                    <button className="button button--ghost" disabled={!programmName(neuesProgramm) || programmName(neuesProgramm).length > 64} onClick={dazu}>{t("vatsim.einst.pe_programm_dazu")}</button>
                  </div>
                </div>
              );
            })()}
            {typeof peCfg.startWithWindows === "boolean" && (
              <Haken an={peCfg.startWithWindows} onChange={(v) => peSetzen({ startWithWindows: v })} titel={t("vatsim.einst.pe_windows")} />
            )}
            <p className="settings__row-hint">{t("vatsim.einst.pe_geraete")}</p>
          </>
        ) : (
          <p className="settings__row-hint">
            {peZustand === "nicht_installiert" ? t("vatsim.pilotears.nicht_installiert")
              : peZustand === "zu_alt" ? t("vatsim.pilotears.zu_alt")
              : peZustand === "antwortet_nicht" ? t("vatsim.pilotears.antwortet_nicht")
              : peZustand === "startet" ? t("vatsim.pilotears.startet")
              : t("vatsim.einst.pe_nicht_verbunden")}
          </p>
        )}
      </div>
      )}
    </>
  );
}
