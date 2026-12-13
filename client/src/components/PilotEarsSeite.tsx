// Pilot Ears als eigener Reiter (nur Windows-Host, T7/T8, P1–P5).
//
// Pilot Ears bleibt ein eigenes Programm; AeroACARS steuert es über die
// Befehle `pilotears_*` (src-tauri/src/vatsim/pilotears.rs → Pipe
// `\\.\pipe\PilotEars.v1`, API 1). Pegel kommen als `meters`-Ereignis mit
// 10 Hz in den Hub; die Seite fragt den Stand alle 250 ms ab, damit sie auch
// über die LAN-Brücke ohne eigenes Ereignis läuft.

import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatIpcError, invoke, openExternal } from "../lib/ipc";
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
    reconnectAttempts?: number;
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

/** Ab Pilot Ears 2.0.3 in der Antwort auf `getStatus` (nie im status-Ereignis): was das Fenster zusätzlich zeigt. */
export interface PilotEarsDetails {
  discord?: { found?: boolean; deviceNames?: string; sessions?: number; ducking?: boolean; seenApps?: string };
  /** Funk kommt an der Quelle an (Endpunkt-Pegel, auch ausgeschaltet; hält 2 s). */
  sourceSignal?: boolean;
  /** Lautester Quellpegel seit der letzten Abfrage, dBFS. */
  sourcePeakDb?: number;
  /** Nur bei laufendem Ton. */
  engine?: { inputFormat?: string; outputFormat?: string; bufferedMs?: number; targetMs?: number; driftPpm?: number; underruns?: number } | null;
  /** Ab 2.0.4: die Sprechtaste, die Pilot Ears beobachtet. */
  ptt?: PilotEarsPtt;
  /** Ab 2.0.6: heruntergeladenes Update, das `showWindow` mit `update: true` installiert. */
  update?: { version?: string } | null;
}

/** Sprechtaste (Pilot Ears 2.0.4): Taste, Maustaste oder Joystick-Knopf; `button` zählt ab 1. */
export interface PilotEarsPtt {
  binding?: string | null;
  kind?: "key" | "mouse" | "joystick" | null;
  code?: number | null;
  keyName?: string | null;
  device?: string | null;
  button?: number | null;
  pressed?: boolean;
  capturing?: boolean;
}

/** Anzeigetext der Sprechtaste, wie im Fenster von Pilot Ears. */
export function pttTastenText(t: (k: string, o?: Record<string, unknown>) => string, p?: PilotEarsPtt | null): string {
  if (p?.capturing) return t("vatsim.pilotears.ptt_warte");
  if (!p?.binding) return t("vatsim.pilotears.ptt_keine");
  const name = p.kind === "key" ? (p.keyName || `VK ${p.code ?? "?"}`)
    : p.kind === "mouse" ? t("vatsim.pilotears.ptt_maus", { n: p.code === 4 ? 3 : p.code === 5 ? 4 : 5 })
    : t("vatsim.pilotears.ptt_joy", { name: p.device || "Joystick", knopf: p.button ?? "?" });
  return t(p.pressed ? "vatsim.pilotears.ptt_taste_sendet" : "vatsim.pilotears.ptt_taste", { name });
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
  extraClientPrograms?: string[];
  /** Ab 2.0.4: Discord auch beim Senden leiser (1 = aus). `pttBinding: "capture"` startet das Zuweisen. */
  pttDuckEnabled?: boolean;
  pttDuckAmount?: number;
  pttBinding?: string | null;
}

export const PILOTEARS_TAKT_MS = 250;
/** Details (Discord, Quellsignal, Diagnose) holen; Pilot Ears misst die Quelle nur, solange gefragt wird. */
export const PILOTEARS_DETAILS_MS = 1000;
/** Wie im Fenster: Funk = Eingang über −50 dB, „Live“ bis 3 s danach. */
const FUNK_DB = -50;
const FUNK_HALTEN_MS = 3000;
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
/** Ab dieser Version meldet Pilot Ears ein bereites Update selbst und installiert es auf Zuruf. */
export const PILOTEARS_UPDATE_AB = "2.0.6";

/**
 * Pilot Ears älter als 2.0.6 (Thomas 11.12.2026: „Anzeige, dass das zu alt ist“):
 * es meldet kein Update, also hier selbst als veraltet zeigen. Unlesbar = nicht veraltet.
 */
export function pilotEarsVeraltet(version: string | null | undefined): boolean {
  const m = /^(\d+)\.(\d+)\.(\d+)/.exec(version ?? "");
  if (!m) return false;
  const [a, b, c] = PILOTEARS_UPDATE_AB.split(".").map(Number);
  const [x, y, z] = m.slice(1).map(Number);
  return x !== a ? x < a : y !== b ? y < b : z < c;
}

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

/** Taktabweichung wie im Fenster ({4:+0;-0;0}): ganze ppm mit Vorzeichen, 0 ohne. */
export function driftText(ppm: number | undefined): string {
  const n = Math.round(ppm ?? 0);
  return n > 0 ? `+${n}` : n < 0 ? `−${-n}` : "0";
}

/** Quelle und Ausgabe gewählt und verschieden (Fenster: SetupComplete). */
export function einrichtungKomplett(c: PilotEarsConfig): boolean {
  return !!c.inputDeviceId && !!c.outputDeviceId && c.inputDeviceId.toLowerCase() !== c.outputDeviceId.toLowerCase();
}

export type PilotEarsStufe = "verloren" | "geduckt" | "live" | "wartet" | "einrichtung" | "aus";

/** Statuspille wie im Fenster von Pilot Ears (UpdateStatus); `funkVorMs` = seit dem letzten Funk, null = noch keiner. */
export function pilotEarsStufe(zustand: PilotEarsZustand, ducking: boolean, funkVorMs: number | null, cfg: PilotEarsConfig | null): PilotEarsStufe {
  if (zustand === "verbindet") return "verloren";
  if (zustand === "laeuft") return ducking ? "geduckt" : funkVorMs !== null && funkVorMs < FUNK_HALTEN_MS ? "live" : "wartet";
  return cfg && !einrichtungKomplett(cfg) ? "einrichtung" : "aus";
}

/** Obergrenze der Ziel-Lautstärke wie Pilot Ears ab 2.0.7: darüber nahm der Limiter die
 *  Lautstärke gleich wieder weg (−12 → −6 dB brachte nur 1–2 dB, Thomas 13.12.2026). */
export const ZIEL_MAX_DB = -12;

/** Programmname wie Pilot Ears ihn führt: ohne Pfad, ohne „.exe“ (VatsimClients.NormalizeProgram). */
export function programmName(eingabe: string): string {
  let n = eingabe.trim().replace(/^"+|"+$/g, "");
  n = n.split(/[\\/]/).pop() ?? "";
  if (/\.exe$/i.test(n)) n = n.slice(0, -4);
  return n.trim();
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

function Regler({ name, wert, min, max, schritt, einheit, hilfe, text, onAendern }: {
  name: string; wert: number; min: number; max: number; schritt: number; einheit: string; hilfe?: string;
  /** Eigene Anzeige des Werts (z. B. „aus“ bei 100 %). */
  text?: (v: number) => string;
  onAendern: (v: number) => void;
}) {
  const [lokal, setLokal] = useState(wert);
  const zieht = useRef(false);
  const frist = useRef<number | null>(null);
  useEffect(() => {
    if (!zieht.current) setLokal(wert);
  }, [wert]);
  useEffect(() => () => { if (frist.current) window.clearTimeout(frist.current); }, []);
  const anzeige = text ? text(lokal) : (schritt < 1 ? lokal.toFixed(1) : String(Math.round(lokal))) + einheit;
  return (
    <label className="vt-regler">
      <span className="vt-regler__kopf"><span>{name}</span><b>{anzeige}</b></span>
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
      {hilfe && <span className="vt-dim vt-klein0">{hilfe}</span>}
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
  const [details, setDetails] = useState<PilotEarsDetails | null>(null);
  /** Pilot Ears vor 2.0.3: getStatus ohne `details`. */
  const [ohneDetails, setOhneDetails] = useState(false);
  const [loeschFrage, setLoeschFrage] = useState<string | null>(null);
  const letzterFunk = useRef<number | null>(null);

  const laden = useCallback(async () => {
    try {
      const s = await invoke<PilotEarsStatus>("pilotears_status");
      setSt(s);
      const p = s.pegel;
      // „Live“ wie im Fenster: Funk in den letzten 3 s; ohne laufenden Ton vergessen.
      if (s.status?.state !== "running") letzterFunk.current = null;
      else if ((p?.inPeak ?? -120) > FUNK_DB) letzterFunk.current = Date.now();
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
  // Geräte wie im Fenster beim Öffnen der Auswahl neu lesen (später eingeschaltetes Bluetooth-Headset),
  // dazu nach jedem Zustandswechsel (Gerät weg / wieder da). Nur bei Änderung neu zeichnen.
  const geraeteLaden = useCallback(() => {
    void befehl<{ render?: { id: string; name: string; isDefault?: boolean }[] }>("getDevices").then((d) => {
      if (!d) return;
      const neu = d.render ?? [];
      setGeraete((alt) => (JSON.stringify(alt) === JSON.stringify(neu) ? alt : neu));
    });
  }, [befehl]);
  const peZustandRoh = st?.status?.state;
  useEffect(() => {
    if (verbunden) geraeteLaden();
  }, [verbunden, peZustandRoh, geraeteLaden]);

  // Details (ab Pilot Ears 2.0.3) im Sekundentakt, nur solange die Seite offen und verbunden ist.
  useEffect(() => {
    if (!verbunden) {
      setDetails(null);
      return;
    }
    let weg = false;
    const holen = () =>
      void invoke<{ details?: PilotEarsDetails | null }>("pilotears_befehl", { cmd: "getStatus", args: {} })
        .then((r) => {
          if (weg) return;
          setOhneDetails(!r || r.details === undefined);
          setDetails(r?.details ?? null);
        })
        .catch(() => undefined);
    holen();
    const id = window.setInterval(holen, PILOTEARS_DETAILS_MS);
    return () => {
      weg = true;
      window.clearInterval(id);
    };
  }, [verbunden]);
  useEffect(() => {
    if (!loeschFrage) return;
    const id = window.setTimeout(() => setLoeschFrage(null), 4000);
    return () => window.clearTimeout(id);
  }, [loeschFrage]);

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
  const an = zustand === "laeuft";
  // Gerät weg, Pilot Ears verbindet alle 2 s neu (Fenster: rote Pille, roter Ring, Versuche).
  const weg = zustand === "verbindet";
  const stufe = pilotEarsStufe(zustand, !!s.duckingActive, letzterFunk.current === null ? null : Date.now() - letzterFunk.current, cfg);
  const versuche = s.reconnectAttempts ?? 0;
  const stufeText = stufe === "verloren" && versuche > 0 ? t("vatsim.pilotears.stufe.verloren_n", { n: versuche }) : t(`vatsim.pilotears.stufe.${stufe}`);
  const stufeKlasse = { live: " vt-pill--an", wartet: " vt-pill--an", geduckt: " vt-pill--warn", verloren: " vt-pill--weg", einrichtung: " vt-pill--info", aus: "" }[stufe];
  const dc = details?.discord;
  const c = cfg ?? {};
  const ptt = details?.ptt;
  /** Pilot Ears ab 2.0.4 kennt die Sprechtaste (Feld in getConfig). */
  const pttDa = c.pttDuckEnabled !== undefined;
  // Pilot Ears vor 2.0.7 kann noch bis −6 gespeichert haben: angezeigt wird höchstens die Obergrenze.
  const ziel = Math.min(c.normalizerTargetDb ?? -18, ZIEL_MAX_DB);
  const discordProzent = Math.round((p.discordLevel ?? 1) * 100);
  const eingebaut = (st.presets ?? []).filter((x) => x.builtIn).map((x) => x.name);
  // Nur der Fehler aus dem Status: Pilot Ears löscht ihn nach dem Neuverbinden. Das error-Ereignis
  // (`letzter_fehler`) bleibt im Backend stehen und hielt „Das Audiogerät ist weg“ für immer (Thomas 10.12.2026).
  const presetFehler = s.lastError ?? null;
  const geraetWahl = (feld: "inputDeviceId" | "outputDeviceId", label: string) => {
    const wert = c[feld] ?? "";
    // Gewählt, aber gerade nicht da (Headset aus): bleibt gewählt und sagt es, statt „Gerät wählen“.
    const fehlt = !!wert && !geraete.some((g) => g.id.toLowerCase() === wert.toLowerCase());
    return (
      <label className="vt-feld">
        <span className="vt-dim">{label}</span>
        <select value={wert} disabled={busy || !cfg} onFocus={geraeteLaden} onChange={(e) => setzen({ [feld]: e.target.value || null })}>
          <option value="">{t("vatsim.pilotears.geraet_waehlen")}</option>
          {fehlt && <option value={wert}>{t("vatsim.pilotears.geraet_fehlt")}</option>}
          {geraete.map((g) => <option key={g.id} value={g.id}>{g.name}{g.isDefault ? ` (${t("vatsim.pilotears.standard")})` : ""}</option>)}
        </select>
      </label>
    );
  };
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
        <span className={`vt-pill${an && vergleich ? " vt-pill--an" : stufeKlasse}`}>
          {an && vergleich ? t("vatsim.pilotears.vergleich_aktiv") : stufeText}
        </span>
        <span className="vt-kopf__rechts">
          {st.app_version && <span className="vt-dim">Pilot Ears {st.app_version}</span>}
          {/* Update (Thomas 11.12.2026): ab 2.0.6 installiert Pilot Ears es auf Zuruf und startet neu;
              ältere öffnen auf denselben Befehl ihr Fenster, dort steht ihr Update-Knopf. */}
          {details?.update?.version ? (
            <>
              <span className="vt-pill vt-pill--info">{t("vatsim.pilotears.update_bereit", { v: details.update.version })}</span>
              <button
                className="button button--primary"
                disabled={busy}
                onClick={() => void ausfuehren("showWindow", { update: true }, (r) => ((r as { updating?: boolean } | null)?.updating ? t("vatsim.pilotears.update_laeuft") : null))}
              >
                {t("vatsim.pilotears.update_jetzt")}
              </button>
            </>
          ) : (
            pilotEarsVeraltet(st.app_version) && (
              <>
                <span className="vt-pill vt-pill--warn">{t("vatsim.pilotears.veraltet")}</span>
                <button
                  className="button button--primary"
                  disabled={busy}
                  onClick={() => void ausfuehren("showWindow", { update: true }, () => t("vatsim.pilotears.veraltet_hinweis"))}
                >
                  {t("vatsim.pilotears.update_jetzt")}
                </button>
                <button className="button button--ghost" onClick={() => void openExternal(PILOTEARS_DOWNLOAD)}>
                  {t("vatsim.pilotears.herunterladen_kurz")}<span aria-hidden="true"> ↗</span>
                </button>
              </>
            )
          )}
          <button className="button button--ghost" disabled={busy} onClick={() => void ausfuehren("showWindow")}>{t("vatsim.pilotears.fenster")}</button>
        </span>
      </div>

      <div className="vt-pe__oben">
        <section className="vt-karte vt-power">
          {/* Wie im Fenster: ein Klick bei „Gerät weg“ startet von Hand (gewinnt gegen das Neuverbinden). */}
          <button className={`vt-power__knopf${an ? " vt-power__knopf--an" : weg ? " vt-power__knopf--weg" : ""}`} disabled={busy} aria-pressed={an} onClick={() => void ausfuehren(an ? "stop" : "start")}>
            <svg viewBox="0 0 24 24" width="44" height="44" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round"><path d="M12 3v9" /><path d="M6.3 7.3a8 8 0 1 0 11.4 0" /></svg>
            <span>{an ? t("vatsim.pilotears.ein") : weg ? t("vatsim.pilotears.weg_knopf") : t("vatsim.pilotears.start")}</span>
          </button>
          <span className={`vt-klein ${weg ? "vt-fehlerfarbe" : "vt-dim"}`}>{weg ? t("vatsim.pilotears.weg_hinweis") : an ? t("vatsim.pilotears.klick_aus") : t("vatsim.pilotears.klick_ein")}</span>
          <div className="vt-power__info">
            <div><span className={s.vpilotDetected ? "vt-ok" : "vt-dim"}>●</span> {s.vpilotDetected ? t("vatsim.pilotears.vpilot_erkannt") : t("vatsim.pilotears.vpilot_nicht_erkannt")}</div>
            {dc ? (
              <div><span className={dc.found ? (dc.ducking ? "vt-warnfarbe" : "vt-ok") : "vt-dim"}>●</span> {dc.found ? t("vatsim.pilotears.discord_kurz_gefunden") : t("vatsim.pilotears.discord_kurz_fehlt")}</div>
            ) : (
              <div><span className={c.discordSourceDeviceId ? "vt-ok" : "vt-dim"}>●</span> {c.discordSourceDeviceId ? t("vatsim.pilotears.discord_da") : t("vatsim.pilotears.discord_fehlt")}</div>
            )}
            {an && typeof s.latencyMs === "number" && <div className="vt-dim">{t("vatsim.pilotears.latenz", { ms: s.latencyMs })}</div>}
          </div>
          <button
            className={`button ${vergleich ? "button--primary" : "button--ghost"} vt-breit`}
            disabled={!an}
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
          {!an && !weg && <p className="vt-dim vt-klein">{t("vatsim.pilotears.aus_erklaerung")}</p>}
        </section>
      </div>

      <section className="vt-karte">
        <h3>{t("vatsim.pilotears.preset")} {!s.preset && <span className="vt-dim vt-klein0">· {t("vatsim.pilotears.preset_eigen")}</span>}</h3>
        <div className="vt-profile vt-profile--reihe" role="radiogroup" aria-label={t("vatsim.pilotears.preset")}>
          {(st.presets ?? []).map((pr) => {
            const aktiv = s.preset === pr.name && !!s.presetIsCustom === !pr.builtIn;
            const knopf = (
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
            if (pr.builtIn) return knopf;
            // Eigenes Profil löschen (Fenster: Kontextmenü „Löschen“); zweiter Klick bestätigt.
            const frage = loeschFrage === pr.name;
            return (
              <div key={`c-${pr.name}`} className="vt-profil-huelle">
                {knopf}
                <button
                  className={`vt-profil__weg${frage ? " vt-profil__weg--frage" : ""}`}
                  disabled={busy || !cfg}
                  aria-label={t("vatsim.pilotears.profil_loeschen", { name: pr.name })}
                  onClick={() => {
                    if (!frage) return setLoeschFrage(pr.name);
                    setLoeschFrage(null);
                    const rest = (cfg?.customPresets ?? []).filter((x) => x.name !== pr.name);
                    void ausfuehren("setConfig", { customPresets: rest }, () => t("vatsim.pilotears.profil_geloescht", { name: pr.name }));
                  }}
                >
                  {frage ? t("vatsim.pilotears.profil_loeschen_frage") : "✕"}
                </button>
              </div>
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
            <Regler name={t("vatsim.pilotears.ziel")} wert={ziel} min={-30} max={ZIEL_MAX_DB} schritt={1} einheit=" dB" hilfe={t("vatsim.pilotears.ziel_hilfe")} onAendern={(v) => setzen({ normalizerTargetDb: v })} />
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
            {dc && (
              <div className="vt-klein vt-discord-status">
                <div><span className={dc.found ? (dc.ducking ? "vt-warnfarbe" : "vt-ok") : "vt-dim"}>●</span> {dc.found ? t("vatsim.pilotears.discord_gefunden_auf", { name: dc.deviceNames }) : t("vatsim.pilotears.discord_nicht_gefunden")}</div>
                {/* Am Tablet gibt es kein Hover: die Apps als Zeile statt Tooltip. */}
                <div className="vt-dim">{dc.seenApps ? t("vatsim.pilotears.discord_apps", { apps: dc.seenApps }) : t("vatsim.pilotears.discord_keine_apps")}</div>
              </div>
            )}
            <div className={c.duckEnabled ? "" : "vt-aus"}>
              <div className="vt-discord">
                <div className="vt-discord__balken"><div style={{ width: `${discordProzent}%` }} /></div>
                <span>{discordProzent} %</span>
              </div>
              <Regler name={t("vatsim.pilotears.staerke")} wert={Math.round((c.duckAmount ?? 0.75) * 100)} min={0} max={100} schritt={5} einheit=" %" hilfe={t("vatsim.pilotears.staerke_hilfe")} onAendern={(v) => setzen({ duckAmount: v / 100 })} />
              <Regler name={t("vatsim.pilotears.schwelle")} wert={schwelleDb(c.duckThreshold)} min={-80} max={0} schritt={1} einheit=" dB" hilfe={t("vatsim.pilotears.schwelle_hilfe")} onAendern={(v) => setzen({ duckThreshold: schwelleLinear(v) })} />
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
          {/* 2.0.4: Discord auch beim Senden (Thomas 11.12.2026). vPilot meldet die Sprechtaste nicht, Pilot Ears beobachtet sie selbst.
              Eigene Karte statt unter „Discord beim Funk“: die eine Spalte war doppelt so lang wie die anderen (Thomas 11.12.2026). */}
          <section className="vt-karte vt-ptt">
            <h3 className="vt-h3-zeile">
              {t("vatsim.pilotears.ptt_titel")}
              {pttDa && <Schalter an={c.pttDuckEnabled ?? false} disabled={busy} label={t("vatsim.pilotears.ptt_titel")} onChange={(v) => setzen({ pttDuckEnabled: v })} />}
            </h3>
            {pttDa ? (
              <div className={c.pttDuckEnabled ? "" : "vt-aus"}>
                <div className="vt-ptt__taste">
                  <span className="vt-ptt__name">{t("vatsim.pilotears.ptt_sprechtaste")}</span>
                  <button
                    className="button button--ghost vt-ptt__knopf"
                    disabled={busy}
                    onClick={() => setzen({ pttBinding: ptt?.capturing ? (ptt.binding ?? null) : "capture" })}
                  >
                    {ptt?.capturing ? t("vatsim.pilotears.ptt_abbrechen") : ptt?.binding ? t("vatsim.pilotears.ptt_aendern") : t("vatsim.pilotears.ptt_zuweisen")}
                  </button>
                  {ptt?.binding && !ptt.capturing && (
                    <button className="button button--ghost vt-ptt__knopf" disabled={busy} aria-label={t("vatsim.pilotears.ptt_entfernen")} title={t("vatsim.pilotears.ptt_entfernen")} onClick={() => setzen({ pttBinding: null })}>
                      ✕
                    </button>
                  )}
                </div>
                <span className={`vt-ptt__chip${ptt?.pressed && !ptt.capturing ? " vt-ptt__chip--sendet" : ""}${ptt?.capturing ? " vt-ptt__chip--wartet" : ""}`}>{pttTastenText(t, ptt)}</span>
                <Regler
                  name={t("vatsim.pilotears.ptt_staerke")}
                  wert={Math.round((c.pttDuckAmount ?? 1) * 100)}
                  min={0} max={100} schritt={5} einheit=" %"
                  text={(v) => (v >= 100 ? t("vatsim.pilotears.ptt_aus") : `−${Math.round(v)} %`)}
                  onAendern={(v) => setzen({ pttDuckAmount: v / 100 })}
                />
              </div>
            ) : (
              <p className="vt-klein vt-dim">{t("vatsim.pilotears.ptt_ab_204")}</p>
            )}
            <p className="vt-klein vt-dim vt-ptt__tipp">{t("vatsim.pilotears.ptt_discord_tipp")}</p>
          </section>
          <section className="vt-karte">
            <h3>{t("vatsim.pilotears.einrichtung")}</h3>
            {geraetWahl("inputDeviceId", t("vatsim.pilotears.quelle"))}
            <div className="vt-quelle">
              <span className="vt-dim vt-klein0">{t("vatsim.pilotears.signal")}</span>
              {/* Ab 2.0.3 der Endpunkt-Pegel: zeigt den Funk auch, solange Pilot Ears aus ist. */}
              <div className="vt-discord__balken vt-quelle__balken"><div style={{ width: `${pegelProzent(an || !details ? p.inPeak : details.sourcePeakDb)}%` }} /></div>
            </div>
            {details && (
              <p className={`vt-klein0 ${details.sourceSignal ? "vt-ok" : "vt-dim"}`}>{details.sourceSignal ? t("vatsim.pilotears.signal_ja") : t("vatsim.pilotears.signal_nein")}</p>
            )}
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
            {details ? (
              <p className="vt-dim vt-klein0 vt-diagnose">
                {details.engine
                  ? t("vatsim.pilotears.diagnose", {
                      ein: details.engine.inputFormat ?? "",
                      aus: details.engine.outputFormat ?? "",
                      puffer: Math.round(details.engine.bufferedMs ?? 0),
                      ziel: Math.round(details.engine.targetMs ?? 0),
                      drift: driftText(details.engine.driftPpm),
                      aussetzer: details.engine.underruns ?? 0,
                    })
                  : t("vatsim.pilotears.diagnose_aus")}
              </p>
            ) : (
              ohneDetails && <p className="vt-dim vt-klein0">{t("vatsim.pilotears.ab_203")}</p>
            )}
          </section>
        </div>
      )}
    </div>
  );
}

export default PilotEarsSeite;
