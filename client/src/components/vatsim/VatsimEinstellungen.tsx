// Einstellungen › Cockpit: Abschnitte „VATSIM“ und „Pilot Ears“ (T9, T10).
// Nur, wenn der Host vPilot kann (Windows) und das Programm `vatsim-1` meldet,
// genau wie der Reiter. Anzeige-Einstellungen gelten je Gerät (localStorage),
// Programm-Einstellungen (Autostart, Wetter) stehen im Client.
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatIpcError, invoke } from "../../lib/ipc";
import { vatsimVerfuegbar } from "../../lib/vatsimVerfuegbar";
import { FARB_GRUPPEN, FARBENBLIND, GEDECKT, STANDARD, useAnzeige, type Anzeige } from "../../lib/vatsimEinstellungen";
import type { VatsimStatus } from "../VatsimPanel";
import "../vatsim.css";
import { pilotEarsZustand, type PilotEarsConfig, type PilotEarsStatus } from "../PilotEarsSeite";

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

export function VatsimEinstellungen() {
  const { t } = useTranslation();
  const [an, setAn] = useState(false);
  const [st, setSt] = useState<VatsimStatus | null>(null);
  const [pe, setPe] = useState<PilotEarsStatus | null>(null);
  const [peCfg, setPeCfg] = useState<PilotEarsConfig | null>(null);
  const [fehler, setFehler] = useState<string | null>(null);
  const [anzeige, setAnzeige] = useAnzeige();

  const laden = useCallback(async () => {
    try {
      const s = await invoke<VatsimStatus>("vatsim_status");
      setSt(s);
      const p = await invoke<PilotEarsStatus>("pilotears_status");
      setPe(p);
      if (p?.verbunden) setPeCfg(await invoke<PilotEarsConfig>("pilotears_befehl", { cmd: "getConfig", args: {} }));
      else setPeCfg(null);
    } catch {
      /* Abschnitt bleibt beim alten Stand */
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

  if (!an || !st) return null;
  const vorlagen: [Anzeige["vorlage"], string][] = [
    ["standard", t("vatsim.einst.vorlage_standard")],
    ["farbenblind", t("vatsim.einst.vorlage_farbenblind")],
    ["gedeckt", t("vatsim.einst.vorlage_gedeckt")],
    ["eigen", t("vatsim.einst.vorlage_eigen")],
  ];
  const farben = anzeige.vorlage === "farbenblind" ? FARBENBLIND : anzeige.vorlage === "gedeckt" ? GEDECKT : anzeige.vorlage === "eigen" ? anzeige.eigen : STANDARD;
  const peZustand = pe ? pilotEarsZustand(pe) : null;

  return (
    <>
      <div className="settings__section">
        <h3>VATSIM</h3>
        {fehler && <p className="settings__row-hint" role="alert">{fehler}</p>}
        <label className="settings__field">
          <span className="settings__field-label">{t("vatsim.einst.farben")}</span>
          <select value={anzeige.vorlage} onChange={(e) => aendern({ vorlage: e.target.value as Anzeige["vorlage"] })}>
            {vorlagen.map(([w, n]) => <option key={w} value={w}>{n}</option>)}
          </select>
        </label>
        <div className="vt-farben">
          {FARB_GRUPPEN.map((g) => (
            <label key={g} className="vt-farbe">
              <input
                type="color"
                value={farben[g]}
                disabled={anzeige.vorlage !== "eigen"}
                aria-label={t(`vatsim.einst.gruppe_${g}`)}
                onChange={(e) => aendern({ eigen: { ...anzeige.eigen, [g]: e.target.value } })}
              />
              {t(`vatsim.einst.gruppe_${g}`)}
            </label>
          ))}
        </div>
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

      <div className="settings__section">
        <h3>Pilot Ears</h3>
        <Haken an={st.pilotears_autostart} onChange={(v) => void befehl("vatsim_autostart_setzen", { programm: "pilotears", an: v })} titel={t("vatsim.einst.pe_autostart")} hinweis={t("vatsim.einst.pe_autostart_hinweis")} />
        {peCfg ? (
          <>
            <Haken an={peCfg.autoEngageOnVPilot ?? false} onChange={(v) => peSetzen({ autoEngageOnVPilot: v })} titel={t("vatsim.einst.pe_mit_vpilot")} hinweis={t("vatsim.einst.pe_mit_vpilot_hinweis")} />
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
    </>
  );
}
