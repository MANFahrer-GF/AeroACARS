// Pilot Ears als eigener Reiter (nur Windows-Host, T7/T8, P1–P5).
//
// Pilot Ears bleibt ein eigenes Programm; AeroACARS steuert es über die
// Befehle `pilotears_*` (src-tauri/src/vatsim/pilotears.rs → Pipe
// `\\.\pipe\PilotEars.v1`, API 1). Pegel kommen als `meters`-Ereignis mit
// 10 Hz in den Hub; die Seite fragt den Stand alle 250 ms ab, damit sie auch
// über die LAN-Brücke ohne eigenes Ereignis läuft.

import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatIpcError, invoke } from "../lib/ipc";
import { StartHinweis } from "./vatsim/StartHinweis";
import "./vatsim.css";
import { PegelVerlauf } from "./vatsim/PegelVerlauf";

export interface PilotEarsStatus {
  unterstuetzt: boolean;
  installiert: boolean;
  verbunden: boolean;
  api: number | null;
  app_version: string | null;
  status: {
    running?: boolean;
    state?: "off" | "running" | "reconnecting";
    bypass?: boolean;
    vpilotDetected?: boolean;
    duckingActive?: boolean;
    preset?: string | null;
    presetIsCustom?: boolean;
    latencyMs?: number;
    lastError?: { code: string; message: string } | null;
  } | null;
  pegel: {
    inPeak?: number;
    agcGainDb?: number;
    limiterReductionDb?: number;
    outPeak?: number;
    discordLevel?: number;
  } | null;
  /** Ab Client 3.3.1: geglätteter Verlauf 30 Hz [ein dB, aus dB, Absenkung], älteste zuerst. */
  verlauf?: [number, number, number][];
  verlauf_nr?: number;
  presets: { name: string; builtIn: boolean }[] | null;
  letzter_fehler: { code: string; message: string } | null;
  /** Läuft ohne Pipe-Verbindung: Version ohne Fernsteuerung. */
  prozess_laeuft?: boolean;
  /** Läuft seit der Startfrist ohne Pipe (Backend): Version vor 2.0.0 (P5). */
  zu_alt?: boolean;
  /** Pipe offen, hello scheitert wiederholt (Backend): Pilot Ears hängt. */
  antwortet_nicht?: boolean;
}

/** Eigenes Profil, wie Pilot Ears es in `customPresets` führt. */
export interface EigenesProfil {
  name: string;
  targetDb: number;
  ceilingDb: number;
  releaseMs: number;
  lookaheadMs: number;
  pan: number;
}

/** Felder aus `getConfig`, die die Seite bedient (Bereiche wie im Fenster von Pilot Ears). */
export interface PilotEarsConfig {
  normalizerTargetDb?: number;
  limiterCeilingDb?: number;
  limiterReleaseMs?: number;
  limiterLookaheadMs?: number;
  latencyMs?: number;
  pan?: number;
  duckEnabled?: boolean;
  duckAmount?: number;
  duckThreshold?: number;
  discordSourceDeviceId?: string | null;
  inputDeviceId?: string | null;
  outputDeviceId?: string | null;
  autoEngageOnVPilot?: boolean;
  startWithWindows?: boolean;
  customPresets?: EigenesProfil[];
}

export const PILOTEARS_TAKT_MS = 250;
export const PILOTEARS_DOWNLOAD = "https://github.com/MANFahrer-GF/PilotEars/releases/latest";
/** Rückfall ohne Backend-Verlauf: 5 s bei 250 ms, wie die Grafik sonst. */
const VERLAUF_PUNKTE = 20;

/** dBFS (−120…0) auf 0…100 % einer Pegelleiste; unter −60 dB ist leer. */
export function pegelProzent(db: number | undefined): number {
  if (db === undefined || !Number.isFinite(db)) return 0;
  return Math.round(Math.min(100, Math.max(0, ((db + 60) / 60) * 100)));
}

/** Ansprechschwelle: Pilot Ears führt sie linear (1e-4…1), die Seite in dB (−80…0). */
export function schwelleDb(linear: number | undefined): number {
  if (!linear || linear <= 0) return -40;
  return Math.round(Math.max(-80, Math.min(0, 20 * Math.log10(linear))));
}
export function schwelleLinear(db: number): number {
  return Math.min(1, Math.max(1e-4, 10 ** (db / 20)));
}

export type PilotEarsZustand = "nicht_installiert" | "zu_alt" | "antwortet_nicht" | "startet" | "nicht_verbunden" | "aus" | "laeuft" | "verbindet";

/** Zustand der Seite. „Zu alt“: das Programm läuft, meldet sich aber nicht an der Pipe. */
export function pilotEarsZustand(s: PilotEarsStatus): PilotEarsZustand {
  if (!s.verbunden) {
    if (s.zu_alt) return "zu_alt";
    if (s.antwortet_nicht) return "antwortet_nicht";
    // Läuft, Pipe noch nicht auf oder hello steht aus: gerade gestartet.
    if (s.prozess_laeuft) return "startet";
    return s.installiert ? "nicht_verbunden" : "nicht_installiert";
  }
  const z = s.status?.state;
  if (z === "reconnecting") return "verbindet";
  return z === "running" || s.status?.running ? "laeuft" : "aus";
}

/** Eigenes Profil aus der aktuellen Einstellung; Namen 1–40 Zeichen, eindeutig, kein eingebauter Name. */
export function profilAnhaengen(
  cfg: PilotEarsConfig,
  name: string,
  eingebaut: readonly string[],
): { liste: EigenesProfil[] } | { fehler: "name_leer" | "name_lang" | "name_vergeben" } {
  const n = name.trim();
  if (!n) return { fehler: "name_leer" };
  if (n.length > 40) return { fehler: "name_lang" };
  const alt = cfg.customPresets ?? [];
  const klein = n.toLowerCase();
  if (eingebaut.some((e) => e.toLowerCase() === klein)) return { fehler: "name_vergeben" };
  const neu: EigenesProfil = {
    name: n,
    targetDb: cfg.normalizerTargetDb ?? -18,
    ceilingDb: cfg.limiterCeilingDb ?? -1,
    releaseMs: cfg.limiterReleaseMs ?? 50,
    lookaheadMs: cfg.limiterLookaheadMs ?? 5,
    pan: cfg.pan ?? 0,
  };
  // Gleicher Name eines eigenen Profils: überschreiben statt doppelt anlegen.
  return { liste: [...alt.filter((p) => p.name.toLowerCase() !== klein), neu] };
}

function fehlerText(t: (k: string, o?: Record<string, unknown>) => string, e: unknown): string {
  const code = (e as { code?: string })?.code;
  if (code) {
    const text = t(`vatsim.pilotears.fehler.${code}`, { defaultValue: "" });
    if (text) return text;
  }
  return formatIpcError(e);
}

function Regler({ name, wert, min, max, schritt, einheit, hilfe, onAendern }: {
  name: string; wert: number; min: number; max: number; schritt: number; einheit: string; hilfe: string; onAendern: (v: number) => void;
}) {
  const [lokal, setLokal] = useState(wert);
  const zieht = useRef(false);
  const frist = useRef<number | null>(null);
  useEffect(() => {
    if (!zieht.current) setLokal(wert);
  }, [wert]);
  useEffect(() => () => { if (frist.current) window.clearTimeout(frist.current); }, []);
  const anzeige = schritt < 1 ? lokal.toFixed(1) : String(Math.round(lokal));
  return (
    <label className="vt-regler">
      <span className="vt-regler__kopf"><span>{name}</span><b>{anzeige}{einheit}</b></span>
      <input
        type="range"
        min={min}
        max={max}
        step={schritt}
        value={lokal}
        onPointerDown={() => { zieht.current = true; }}
        onPointerUp={() => { zieht.current = false; }}
        onChange={(e) => {
          const v = Number(e.target.value);
          setLokal(v);
          // Erst nach kurzer Ruhe senden: jeder setConfig speichert in Pilot Ears.
          if (frist.current) window.clearTimeout(frist.current);
          frist.current = window.setTimeout(() => onAendern(v), 300);
        }}
      />
      <span className="vt-dim vt-klein0">{hilfe}</span>
    </label>
  );
}

function Schalter({ an, onChange, disabled, label }: { an: boolean; onChange: (v: boolean) => void; disabled?: boolean; label: string }) {
  return (
    <button role="switch" aria-checked={an} aria-label={label} disabled={disabled} className={`vt-schalter${an ? " vt-schalter--an" : ""}`} onClick={() => onChange(!an)}>
      <span />
    </button>
  );
}

export function PilotEarsSeite() {
  const { t } = useTranslation();
  const [st, setSt] = useState<PilotEarsStatus | null>(null);
  const [cfg, setCfg] = useState<PilotEarsConfig | null>(null);
  const [geraete, setGeraete] = useState<{ id: string; name: string; isDefault?: boolean }[]>([]);
  const [busy, setBusy] = useState(false);
  const [fehler, setFehler] = useState<string | null>(null);
  const [hinweis, setHinweis] = useState<string | null>(null);
  const [vergleich, setVergleich] = useState(false);
  const [verlauf, setVerlauf] = useState<{ ein: number; aus: number }[]>([]);
  const [speichernOffen, setSpeichernOffen] = useState(false);
  const [profilName, setProfilName] = useState("");
  const [testton, setTestton] = useState(false);

  const laden = useCallback(async () => {
    try {
      const s = await invoke<PilotEarsStatus>("pilotears_status");
      setSt(s);
      const p = s.pegel;
      if (s.verbunden && p && !s.verlauf) setVerlauf((v) => [...v.slice(-(VERLAUF_PUNKTE - 1)), { ein: p.inPeak ?? -120, aus: p.outPeak ?? -120 }]);
    } catch {
      /* nächster Takt versucht es wieder */
    }
  }, []);

  useEffect(() => {
    void laden();
    const id = window.setInterval(() => void laden(), PILOTEARS_TAKT_MS);
    return () => window.clearInterval(id);
  }, [laden]);

  const befehl = useCallback(async <T,>(cmd: string, args?: Record<string, unknown>): Promise<T | null> => {
    try {
      return await invoke<T>("pilotears_befehl", { cmd, args: args ?? {} });
    } catch (e) {
      setFehler(fehlerText(t, e));
      return null;
    }
  }, [t]);

  // Einstellungen und Geräte nach dem Verbinden und bei jedem Profilwechsel neu lesen.
  const verbunden = st?.verbunden === true;
  const preset = st?.status?.preset ?? null;
  useEffect(() => {
    if (!verbunden) {
      setCfg(null);
      return;
    }
    void befehl<PilotEarsConfig>("getConfig").then((c) => c && setCfg(c));
  }, [verbunden, preset, befehl]);
  useEffect(() => {
    if (!verbunden) return;
    void befehl<{ render?: { id: string; name: string; isDefault?: boolean }[] }>("getDevices").then((d) => setGeraete(d?.render ?? []));
  }, [verbunden, befehl]);

  // A/B: Loslassen schaltet zurück; auch beim Verlassen der Seite (Pilot Ears setzt es sonst erst beim Stopp zurück).
  const bypassAn = useRef(false);
  const bypass = useCallback((an: boolean) => {
    if (bypassAn.current === an) return;
    bypassAn.current = an;
    setVergleich(an);
    void befehl("setBypass", { on: an });
  }, [befehl]);
  useEffect(() => () => {
    if (bypassAn.current) void invoke("pilotears_befehl", { cmd: "setBypass", args: { on: false } }).catch(() => undefined);
  }, []);

  const ausfuehren = useCallback(
    async (cmd: string, args?: Record<string, unknown>, ok?: (r: unknown) => string | null) => {
      setBusy(true);
      setFehler(null);
      setHinweis(null);
      try {
        const r = cmd === "pilotears_starten" ? await invoke("pilotears_starten") : await invoke("pilotears_befehl", { cmd, args: args ?? {} });
        if (cmd === "setConfig" || cmd === "applyPreset") setCfg(r as PilotEarsConfig);
        const text = ok?.(r);
        if (text) setHinweis(text);
        await laden();
      } catch (e) {
        setFehler(fehlerText(t, e));
      } finally {
        setBusy(false);
      }
    },
    [laden, t],
  );
  const setzen = (felder: PilotEarsConfig) => void ausfuehren("setConfig", felder as Record<string, unknown>);

  if (!st) return <div className="vt-seite vt-leer">{t("vatsim.laden")}</div>;
  // Ohne Windows-Host gibt es den Reiter nicht (Konzept §Mac, vatsimVerfuegbar).
  if (!st.unterstuetzt) return null;

  const zustand = pilotEarsZustand(st);
  const meldungen = (
    <>
      {fehler && (
        <div className="vt-meldung vt-meldung--fehler" role="alert">
          {fehler}
          <button className="vt-x" onClick={() => setFehler(null)} aria-label={t("vatsim.schliessen")}>✕</button>
        </div>
      )}
      {hinweis && (
        <div className="vt-meldung" role="status">
          {hinweis}
          <button className="vt-x" onClick={() => setHinweis(null)} aria-label={t("vatsim.schliessen")}>✕</button>
        </div>
      )}
    </>
  );
  const download = { text: t("vatsim.pilotears.herunterladen"), url: PILOTEARS_DOWNLOAD };
  if (zustand === "nicht_installiert")
    return <div className="vt-seite">{meldungen}<StartHinweis titel={t("vatsim.pilotears.nicht_installiert_titel")} text={t("vatsim.pilotears.nicht_installiert")} link={download} fuss={t("vatsim.pilotears.nicht_installiert_fuss")} /></div>;
  if (zustand === "zu_alt")
    return <div className="vt-seite">{meldungen}<StartHinweis titel={t("vatsim.pilotears.zu_alt_titel")} text={t("vatsim.pilotears.zu_alt")} link={download} /></div>;
  if (zustand === "antwortet_nicht")
    return <div className="vt-seite">{meldungen}<StartHinweis titel={t("vatsim.pilotears.antwortet_nicht_titel")} text={t("vatsim.pilotears.antwortet_nicht")} /></div>;
  if (zustand === "startet")
    return <div className="vt-seite">{meldungen}<StartHinweis titel={t("vatsim.pilotears.startet_titel")} text={t("vatsim.pilotears.startet")} /></div>;
  if (zustand === "nicht_verbunden")
    return (
      <div className="vt-seite">
        {meldungen}
        <StartHinweis
          titel={t("vatsim.pilotears.aus_titel")}
          text={t("vatsim.pilotears.nicht_verbunden")}
          knopf={t("vatsim.pilotears.programm_starten")}
          busy={busy}
          onKnopf={() => void ausfuehren("pilotears_starten")}
          fuss={t("vatsim.pilotears.aus_fuss")}
        />
      </div>
    );

  const s = st.status ?? {};
  const p = st.pegel ?? {};
  const laeuft = zustand === "laeuft" || zustand === "verbindet";
  const c = cfg ?? {};
  const ziel = c.normalizerTargetDb ?? -18;
  const discordProzent = Math.round((p.discordLevel ?? 1) * 100);
  const eingebaut = (st.presets ?? []).filter((x) => x.builtIn).map((x) => x.name);
  const presetFehler = s.lastError ?? st.letzter_fehler;
  const geraetWahl = (feld: "inputDeviceId" | "outputDeviceId" | "discordSourceDeviceId", label: string) => (
    <label className="vt-feld">
      <span className="vt-dim">{label}</span>
      <select value={c[feld] ?? ""} disabled={busy || !cfg} onChange={(e) => setzen({ [feld]: e.target.value || null })}>
        <option value="">{t("vatsim.pilotears.geraet_waehlen")}</option>
        {geraete.map((g) => <option key={g.id} value={g.id}>{g.name}{g.isDefault ? ` (${t("vatsim.pilotears.standard")})` : ""}</option>)}
      </select>
    </label>
  );
  const profilSpeichern = () => {
    if (!cfg) return;
    const r = profilAnhaengen(cfg, profilName, eingebaut);
    if ("fehler" in r) {
      setFehler(t(`vatsim.pilotears.profil_${r.fehler}`));
      return;
    }
    void ausfuehren("setConfig", { customPresets: r.liste }, () => t("vatsim.pilotears.profil_gespeichert", { name: profilName.trim() }));
    setSpeichernOffen(false);
    setProfilName("");
  };

  return (
    <div className="vt-seite vt-pe">
      {meldungen}
      <div className="vt-kopf">
        <span className="vt-kopf__titel">Pilot Ears</span>
        <span className={`vt-pill${laeuft ? " vt-pill--an" : ""}`}>
          {laeuft ? (vergleich ? t("vatsim.pilotears.vergleich_aktiv") : t("vatsim.pilotears.ein_text")) : t("vatsim.pilotears.aus_text")}
        </span>
        <span className="vt-kopf__rechts">
          {st.app_version && <span className="vt-dim">Pilot Ears {st.app_version}</span>}
          <button className="button button--ghost" disabled={busy} onClick={() => void ausfuehren("showWindow")}>{t("vatsim.pilotears.fenster")}</button>
        </span>
      </div>

      <div className="vt-pe__oben">
        <section className="vt-karte vt-power">
          <button className={`vt-power__knopf${laeuft ? " vt-power__knopf--an" : ""}`} disabled={busy} aria-pressed={laeuft} onClick={() => void ausfuehren(laeuft ? "stop" : "start")}>
            <svg viewBox="0 0 24 24" width="44" height="44" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round"><path d="M12 3v9" /><path d="M6.3 7.3a8 8 0 1 0 11.4 0" /></svg>
            <span>{laeuft ? t("vatsim.pilotears.ein") : t("vatsim.pilotears.aus")}</span>
          </button>
          <span className="vt-dim vt-klein">{laeuft ? t("vatsim.pilotears.klick_aus") : t("vatsim.pilotears.klick_ein")}</span>
          <div className="vt-power__info">
            <div><span className={s.vpilotDetected ? "vt-ok" : "vt-dim"}>●</span> {s.vpilotDetected ? t("vatsim.pilotears.vpilot_erkannt") : t("vatsim.pilotears.vpilot_nicht_erkannt")}</div>
            <div><span className={c.discordSourceDeviceId ? "vt-ok" : "vt-dim"}>●</span> {c.discordSourceDeviceId ? t("vatsim.pilotears.discord_da") : t("vatsim.pilotears.discord_fehlt")}</div>
            {typeof s.latencyMs === "number" && <div className="vt-dim">{t("vatsim.pilotears.latenz", { ms: s.latencyMs })}</div>}
          </div>
          <button
            className={`button ${vergleich ? "button--primary" : "button--ghost"} vt-breit`}
            disabled={!laeuft}
            onPointerDown={() => bypass(true)}
            onPointerUp={() => bypass(false)}
            onPointerLeave={() => bypass(false)}
            onPointerCancel={() => bypass(false)}
            onKeyDown={(e) => { if (e.key === " " || e.key === "Enter") bypass(true); }}
            onKeyUp={() => bypass(false)}
            onBlur={() => bypass(false)}
          >
            {t("vatsim.pilotears.ab_vergleich")}
          </button>
        </section>

        <section className="vt-karte vt-verlauf">
          <h3>
            {t("vatsim.pilotears.verlauf")}{" "}
            <span className="vt-dim vt-klein0">
              {t("vatsim.pilotears.verlauf_zeit_5")} · <span className="vt-leg vt-leg--ein" /> {t("vatsim.pilotears.vom_lotsen")} <span className="vt-leg vt-leg--aus" /> {t("vatsim.pilotears.im_kopfhoerer")}
            </span>
          </h3>
          {st.verlauf ? (
            <PegelVerlauf verlauf={st.verlauf} nr={st.verlauf_nr ?? 0} zielDb={ziel} label={t("vatsim.pilotears.verlauf")} />
          ) : (
            // Client vor 3.3.1 liefert keinen Verlauf: aus den Abfragen, ohne Lauf.
            <PegelVerlauf verlauf={verlauf.map((v) => [v.ein, v.aus, 0] as const)} nr={verlauf.length} zielDb={ziel} label={t("vatsim.pilotears.verlauf")} fluessig={false} />
          )}
          <div className="vt-werte">
            <div><span className="vt-dim">{t("vatsim.pilotears.eingang")}</span><b>{Math.round(p.inPeak ?? -120)} dB</b></div>
            <div><span className="vt-dim">{t("vatsim.pilotears.ausgleich")}</span><b>{(p.agcGainDb ?? 0) > 0 ? "+" : ""}{(p.agcGainDb ?? 0).toFixed(1)} dB</b></div>
            <div><span className="vt-dim">{t("vatsim.pilotears.limiter")}</span><b className={(p.limiterReductionDb ?? 0) < -0.5 ? "vt-warnfarbe" : ""}>{(p.limiterReductionDb ?? 0).toFixed(1)} dB</b></div>
            <div><span className="vt-dim">{t("vatsim.pilotears.ausgang")}</span><b>{Math.round(p.outPeak ?? -120)} dB</b></div>
            <div><span className="vt-dim">{t("vatsim.pilotears.discord")}</span><b>{s.duckingActive ? t("vatsim.pilotears.geduckt") : `${discordProzent} %`}</b></div>
          </div>
          {!laeuft && <p className="vt-dim vt-klein">{t("vatsim.pilotears.aus_erklaerung")}</p>}
        </section>
      </div>

      <section className="vt-karte">
        <h3>{t("vatsim.pilotears.preset")} {!s.preset && <span className="vt-dim vt-klein0">· {t("vatsim.pilotears.preset_eigen")}</span>}</h3>
        <div className="vt-profile vt-profile--reihe" role="radiogroup" aria-label={t("vatsim.pilotears.preset")}>
          {(st.presets ?? []).map((pr) => {
            const aktiv = s.preset === pr.name && !!s.presetIsCustom === !pr.builtIn;
            return (
              <button
                key={`${pr.builtIn ? "b" : "c"}-${pr.name}`}
                role="radio"
                aria-checked={aktiv}
                className={`vt-profil${aktiv ? " vt-profil--an" : ""}`}
                disabled={busy}
                onClick={() => void ausfuehren("applyPreset", { name: pr.name, custom: !pr.builtIn })}
              >
                <b>{pr.name}{!pr.builtIn ? " ★" : ""}</b>
                {(() => {
                  const text = pr.builtIn ? t(`vatsim.pilotears.profil_text.${pr.name}`, { defaultValue: "" }) : t("vatsim.pilotears.profil_eigen");
                  return <span className="vt-dim">{text}</span>;
                })()}
              </button>
            );
          })}
          {!speichernOffen ? (
            <button className="vt-profil vt-profil--neu" disabled={busy || !cfg} onClick={() => setSpeichernOffen(true)}>
              <b>{t("vatsim.pilotears.profil_speichern")}</b>
              <span className="vt-dim">{t("vatsim.pilotears.profil_speichern_text")}</span>
            </button>
          ) : (
            <div className="vt-profil vt-profil--neu">
              <input
                autoFocus
                value={profilName}
                maxLength={40}
                placeholder={t("vatsim.pilotears.profil_name")}
                onChange={(e) => setProfilName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") profilSpeichern();
                  if (e.key === "Escape") setSpeichernOffen(false);
                }}
              />
              <span className="vt-reihe">
                <button className="button button--primary" disabled={busy || !profilName.trim()} onClick={profilSpeichern}>{t("vatsim.pilotears.speichern")}</button>
                <button className="button button--ghost" onClick={() => setSpeichernOffen(false)}>{t("vatsim.abbrechen")}</button>
              </span>
            </div>
          )}
        </div>
        {presetFehler && <p className="vt-warnfarbe vt-klein">{fehlerText(t, presetFehler)}</p>}
      </section>

      {cfg && (
        <div className="vt-pe__unten">
          <section className="vt-karte">
            <h3>{t("vatsim.pilotears.fein")}</h3>
            <Regler name={t("vatsim.pilotears.ziel")} wert={ziel} min={-30} max={-6} schritt={1} einheit=" dB" hilfe={t("vatsim.pilotears.ziel_hilfe")} onAendern={(v) => setzen({ normalizerTargetDb: v })} />
            <Regler name={t("vatsim.pilotears.decke")} wert={c.limiterCeilingDb ?? -1} min={-24} max={0} schritt={1} einheit=" dB" hilfe={t("vatsim.pilotears.decke_hilfe")} onAendern={(v) => setzen({ limiterCeilingDb: v })} />
            <Regler name={t("vatsim.pilotears.erholung")} wert={c.limiterReleaseMs ?? 50} min={5} max={500} schritt={5} einheit=" ms" hilfe={t("vatsim.pilotears.erholung_hilfe")} onAendern={(v) => setzen({ limiterReleaseMs: v })} />
            <Regler name={t("vatsim.pilotears.vorgriff")} wert={c.limiterLookaheadMs ?? 5} min={0} max={200} schritt={1} einheit=" ms" hilfe={t("vatsim.pilotears.vorgriff_hilfe")} onAendern={(v) => setzen({ limiterLookaheadMs: v })} />
            <Regler name={t("vatsim.pilotears.pan")} wert={c.pan ?? 0} min={-1} max={1} schritt={0.1} einheit="" hilfe={t("vatsim.pilotears.pan_hilfe")} onAendern={(v) => setzen({ pan: Math.round(v * 10) / 10 })} />
          </section>
          <section className="vt-karte">
            <h3 className="vt-h3-zeile">
              {t("vatsim.pilotears.ducking")}
              <Schalter an={c.duckEnabled ?? false} disabled={busy} label={t("vatsim.pilotears.ducking")} onChange={(v) => setzen({ duckEnabled: v })} />
            </h3>
            <div className={c.duckEnabled ? "" : "vt-aus"}>
              <div className="vt-discord">
                <div className="vt-discord__balken"><div style={{ width: `${discordProzent}%` }} /></div>
                <span>{discordProzent} %</span>
              </div>
              <Regler name={t("vatsim.pilotears.staerke")} wert={Math.round((c.duckAmount ?? 0.75) * 100)} min={0} max={100} schritt={5} einheit=" %" hilfe={t("vatsim.pilotears.staerke_hilfe")} onAendern={(v) => setzen({ duckAmount: v / 100 })} />
              <Regler name={t("vatsim.pilotears.schwelle")} wert={schwelleDb(c.duckThreshold)} min={-80} max={0} schritt={1} einheit=" dB" hilfe={t("vatsim.pilotears.schwelle_hilfe")} onAendern={(v) => setzen({ duckThreshold: schwelleLinear(v) })} />
              {geraetWahl("discordSourceDeviceId", t("vatsim.pilotears.discord_ausgabe"))}
              <div className="vt-reihe">
                <button
                  className="button button--ghost"
                  disabled={busy}
                  onClick={() => void ausfuehren("autoDetectDiscord", {}, (r) => t("vatsim.pilotears.discord_gefunden", { name: (r as { deviceName?: string })?.deviceName ?? "Discord" }))}
                >
                  {t("vatsim.pilotears.discord_erkennen")}
                </button>
                <button className="button button--ghost" disabled={busy} onClick={() => void ausfuehren("testDucking", {}, () => t("vatsim.pilotears.ducking_ok"))}>
                  {t("vatsim.pilotears.ducking_testen")}
                </button>
              </div>
            </div>
          </section>
          <section className="vt-karte">
            <h3>{t("vatsim.pilotears.einrichtung")}</h3>
            {geraetWahl("inputDeviceId", t("vatsim.pilotears.quelle"))}
            <div className="vt-quelle">
              <span className="vt-dim vt-klein0">{t("vatsim.pilotears.signal")}</span>
              <div className="vt-discord__balken vt-quelle__balken"><div style={{ width: `${pegelProzent(p.inPeak)}%` }} /></div>
            </div>
            {geraetWahl("outputDeviceId", t("vatsim.pilotears.ausgabe"))}
            <Regler name={t("vatsim.pilotears.latenz_regler")} wert={c.latencyMs ?? 30} min={10} max={200} schritt={5} einheit=" ms" hilfe={t("vatsim.pilotears.latenz_hilfe")} onAendern={(v) => setzen({ latencyMs: v })} />
            <div className="vt-reihe">
              <button
                className="button button--ghost"
                disabled={busy || testton}
                onClick={async () => {
                  // Antwort kommt erst nach dem Gong (~1 s); solange keinen zweiten.
                  setTestton(true);
                  const r = await befehl<{ ok?: boolean }>("playTestTone");
                  setTestton(false);
                  if (r?.ok) setHinweis(t("vatsim.pilotears.testton_ok"));
                }}
              >
                {testton ? t("vatsim.pilotears.testton_laeuft") : t("vatsim.pilotears.testton")}
              </button>
            </div>
          </section>
        </div>
      )}
    </div>
  );
}

export default PilotEarsSeite;
