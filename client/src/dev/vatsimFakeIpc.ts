// IPC-Attrappe für die VATSIM-Vorschau (vite.vatsim.config.mjs ersetzt
// ../lib/ipc hierdurch): verbunden als DLH4AB, Flug EDDF → EGLL, Lotsen,
// Funk und Pilot Ears mit bewegten Pegeln. Knöpfe ändern den Stand, damit
// sich die Seite bedienen lässt.
type Cb = (e: { payload: unknown }) => void;

export const isTauri = true;
export const formatIpcError = (e: unknown) => (e as { message?: string })?.message ?? String(e);
export async function openExternal(url: string) {
  window.open(url, "_blank");
}
export async function listen(_event: string, _cb: Cb) {
  return () => undefined;
}

const q = new URLSearchParams(location.search);
const jetzt = Date.now();
const min = 60_000;

const funk = {
  verfuegbar: true,
  // ?kopplung=1: COM1 auf 120.155 (Abflug Frankfurt, bei EDDF_N_APP gekoppelt).
  com1_aktiv_khz: q.get("kopplung") ? 120155 : 119900,
  com1_standby_khz: 121800,
  com2_aktiv_khz: 121500,
  com2_standby_khz: 118025,
  sendet: 1 as 1 | 2 | null,
  com1_hoert: true,
  com2_hoert: false,
  squawk: 1000,
  xpdr_modus: "ALT" as string | null,
  strom: true,
  // ?phase=reise: über Belgien nach Westen auf FL360, vor der EGTT-Grenze (Center-ETA wie Handoff).
  position: q.get("phase") === "reise"
    ? { lat: 51.0, lon: 3.5, hoehe_ft: 36000, agl_ft: 35900, gs_kt: 460, vs_fpm: 0, am_boden: false, kurs_deg: 270 }
    : { lat: 50.0333, lon: 8.5706, hoehe_ft: 364, agl_ft: 0, gs_kt: 0, vs_fpm: 0, am_boden: true },
};

const vatsim = {
  unterstuetzt: true,
  vpilot_installiert: true,
  vpilot_laeuft: true,
  plugin_installiert: true,
  plugin_aktuell: true,
  plugin_enthalten: true,
  plugin_verbunden: true,
  plugin_version: "1.0.0",
  vpilot_version: "3.10.1",
  // ?art=observer|shared|getrennt: Observer (TK_OBS), Shared Cockpit (DLH4ABA) oder Verbinden-Maske.
  netzwerk: q.get("art") === "getrennt" ? null
    : q.get("art") === "observer" ? { cid: "1234567", callsign: "TK_OBS", type_code: "", selcal: "", observer: true, seit_ms: jetzt - 42 * min, abgehoben: false, seit_geschaetzt: false }
    : q.get("art") === "shared" ? { cid: "1234567", callsign: "DLH4ABA", type_code: "", selcal: "", observer: true, seit_ms: jetzt - 42 * min, abgehoben: false, seit_geschaetzt: false }
    : { cid: "1234567", callsign: "DLH4AB", type_code: "A20N", selcal: "AB-CD", observer: false, seit_ms: jetzt - 42 * min, abgehoben: false, seit_geschaetzt: false },
  lotsen: {
    EDDF_TWR: { callsign: "EDDF_TWR", frequenz_khz: 119900, lat: 50.03, lon: 8.57 },
    EDDF_N_GND: { callsign: "EDDF_N_GND", frequenz_khz: 121800, lat: 50.03, lon: 8.57 },
    EDDF_N_APP: { callsign: "EDDF_N_APP", frequenz_khz: 120805, lat: 50.03, lon: 8.57 },
    EDGG_KTG_CTR: { callsign: "EDGG_KTG_CTR", frequenz_khz: 124725, lat: 50.3, lon: 8.9 },
    EGTT_CTR: { callsign: "EGTT_CTR", frequenz_khz: 127830, lat: 52.5, lon: -1.5 },
    EGLL_N_TWR: { callsign: "EGLL_N_TWR", frequenz_khz: 118505, lat: 51.47, lon: -0.46 },
  },
  nachrichten: [
    { nr: 1, zeit_ms: jetzt - 9 * min, art: "funk", von: "EDDF_N_GND", partner: null, text: "DLH4AB, taxi to holding point runway 25C via N, N3, hold short of runway 25C.", ausgehend: false, frequenzen_khz: [121800] },
    { nr: 2, zeit_ms: jetzt - 8 * min, art: "funk", von: "DLH4AB", partner: null, text: "Taxi to holding point 25C via N, N3, hold short 25C, DLH4AB.", ausgehend: true, frequenzen_khz: [121800] },
    { nr: 3, zeit_ms: jetzt - 6 * min, art: "privat", von: "EDDF_TWR", partner: "EDDF_TWR", text: "Hi, please report ready when at the holding point. Expect immediate departure.", ausgehend: false, frequenzen_khz: [] },
    { nr: 4, zeit_ms: jetzt - 5 * min, art: "privat", von: "DLH4AB", partner: "EDDF_TWR", text: "Wilco, thanks!", ausgehend: true, frequenzen_khz: [] },
    { nr: 5, zeit_ms: jetzt - 2 * min, art: "funk", von: "EDDF_TWR", partner: null, text: "DLH4AB, wind 240 degrees 8 knots, runway 25C cleared for take-off.", ausgehend: false, frequenzen_khz: [119900] },
    { nr: 6, zeit_ms: jetzt - 1 * min, art: "rundruf", von: "SERVER", partner: null, text: "Welcome to the VATSIM network. Fly safe!", ausgehend: false, frequenzen_khz: [] },
  ],
  metars: {
    EDDF: { station: "EDDF", roh: "EDDF 081820Z 24008KT 9999 FEW030 BKN045 06/02 Q1018 NOSIG", zeit_ms: jetzt - 12 * min },
    EGLL: { station: "EGLL", roh: "EGLL 081820Z 23012KT 9999 SCT025 09/05 Q1015 NOSIG", zeit_ms: jetzt - 12 * min },
  },
  atis: {
    EDDF: {
      callsign: "EDDF_ATIS",
      zeilen: ["FRANKFURT INFORMATION K", "MET REPORT TIME 1820", "EXPECT ILS APPROACH", "RUNWAY IN USE 25L AND 25C FOR LANDING, 25C AND 18 FOR TAKE-OFF", "TRANSITION LEVEL 70", "WIND 240 DEGREES 8 KNOTS", "QNH 1018"],
      kennung: "K",
      neu: true,
      zeit_ms: jetzt - 3 * min,
    },
  },
  selcal: null,
  vorschlag: { rufzeichen: "DLH4AB", typ: "A20N", selcal: "AB-CD", flugzeug: "Fenix A320neo", simbrief_rufzeichen: "DLH4AB", flugnummer: "DLH5364", zuletzt: "DLH4AB", ofp: true, geplant_typ: "A20N" },
  sitzung: jetzt - 60 * min,
  vpilot_autostart: false,
  pilotears_autostart: true,
  auto_wetter: true,
  flughaefen: ["EDDF", "EGLL"],
  abflug: q.get("ab") ?? "EDDF",   // ?ab=KSEZ&an=KJFK: CTAF-Plätze
  abgehoben: q.get("phase") === "reise",
  ziel: q.get("an") ?? "EGLL",
  funk,
};

const peZustand = q.get("pe");
const pe = {
  unterstuetzt: true,
  installiert: peZustand !== "fehlt",
  verbunden: peZustand !== "fehlt" && peZustand !== "getrennt",
  api: 1,
  // ?upd=bereit: Update 2.1.1 liegt bereit; ?upd=alt: Pilot Ears 2.0.5 (meldet kein Update)
  app_version: q.get("upd") === "alt" ? "2.0.5" : "2.1.0",
  // ?pe=weg: Gerät weg, Pilot Ears verbindet neu; ?pe=alt: Pilot Ears vor 2.0.3 (ohne details)
  status: {
    running: peZustand !== "aus" && peZustand !== "weg",
    state: peZustand === "aus" ? "off" : peZustand === "weg" ? "reconnecting" : "running",
    reconnectAttempts: peZustand === "weg" ? 4 : 0,
    bypass: false,
    vpilotDetected: true,
    duckingActive: false,
    preset: "VATSIM" as string | null,
    presetIsCustom: false,
    latencyMs: peZustand === "weg" ? 0 : 40,
    lastError: peZustand === "weg" ? { code: "device_lost", message: "audio device stopped" } : null,
  } as Record<string, unknown>,
  pegel: null as Record<string, number> | null,
  presets: [
    { name: "VATSIM", builtIn: true },
    { name: "Live", builtIn: true },
    { name: "Aggressive", builtIn: true },
    { name: "Minimal", builtIn: true },
    { name: "Mein Headset", builtIn: false },
  ],
  letzter_fehler: null,
  prozess_laeuft: peZustand !== "fehlt" && peZustand !== "getrennt",
};
const peConfig: Record<string, unknown> = {
  normalizerTargetDb: -18, limiterCeilingDb: -1, limiterReleaseMs: 50, limiterLookaheadMs: 5, latencyMs: 40, pan: 0,
  duckEnabled: true, duckAmount: 0.75, duckThreshold: 0.01, discordSourceDeviceId: "hs", inputDeviceId: "cable", outputDeviceId: "hs",
  autoEngageOnVPilot: true, startWithWindows: false, extraClientPrograms: ["MeinClient"], pttDuckEnabled: true, pttDuckAmount: 1, pttBinding: "joy:6f1d2b60-d5a0-11cf-bfc7-444553540000:3", customPresets: [{ name: "Mein Headset", targetDb: -16, ceilingDb: -2, releaseMs: 60, lookaheadMs: 5, pan: 0 }],
};
// Vorschau: CTAF-Abfrage bei live.kant.ovh (OhneLotsen) wie am 11.12.2026 gemessen.
const CTAF_VORSCHAU: Record<string, { khz: number | null; quelle: string | null; station: string | null }> = {
  KSEZ: { khz: 123000, quelle: "vatsim", station: "SEZ_CTAF" }, KJFK: { khz: 119100, quelle: "vatsim", station: "JFK_TWR" },
  YSCB: { khz: 118700, quelle: "vatsim", station: "CB_TWR" },
};
if (typeof window !== "undefined") {
  const echt = window.fetch.bind(window);
  window.fetch = (eingabe: RequestInfo | URL, init?: RequestInit) => {
    const url = String(eingabe instanceof Request ? eingabe.url : eingabe);
    if (!url.startsWith("https://live.kant.ovh/api/oeffentlich/ctaf?")) return echt(eingabe, init);
    const plaetze = decodeURIComponent(url.split("icao=")[1] ?? "").split(",");
    const antwort = Object.fromEntries(plaetze.map((p) => [p, CTAF_VORSCHAU[p] ?? { khz: null, quelle: null, station: null }]));
    return Promise.resolve(new Response(JSON.stringify({ plaetze: antwort }), { headers: { "Content-Type": "application/json" } }));
  };
}

let pttFangen = false;
function fakePtt() {
  const b = (peConfig as Record<string, unknown>).pttBinding as string | null | undefined;
  const gedrueckt = Math.floor(Date.now() / 2000) % 3 === 0;   // Vorschau: zeitweise „sendet“
  if (!b) return { binding: null, kind: null, code: null, keyName: null, device: null, button: null, pressed: false, capturing: pttFangen };
  if (b.startsWith("key:")) return { binding: b, kind: "key", code: Number(b.slice(4)), keyName: "F13", device: null, button: null, pressed: gedrueckt, capturing: pttFangen };
  const knopf = Number(b.split(":")[2]);
  return { binding: b, kind: "joystick", code: knopf, keyName: null, device: "Honeycomb Alpha Flight Controls", button: knopf + 1, pressed: gedrueckt, capturing: pttFangen };
}

const peVerlauf = { punkte: [] as [number, number, number][], nr: 0, zuletzt: 0 };

// Funk „spricht“ in Wellen; während gesprochen wird, duckt Discord.
function pegelJetzt() {
  if (!pe.status.running) return { inPeak: -120, inEnv: -120, agcGainDb: 0, limiterReductionDb: 0, outPeak: -120, discordLevel: 1 };
  const t = Date.now() / 1000;
  const spricht = Math.sin(t * 0.9) > -0.2;
  const zufall = Math.random();
  const ein = spricht ? -26 + zufall * 14 : -58 + zufall * 6;
  pe.status.duckingActive = spricht;
  return {
    inPeak: ein,
    inEnv: ein - 4,
    agcGainDb: spricht ? 6.5 + zufall : 0,
    limiterReductionDb: spricht && zufall > 0.6 ? -(zufall * 4) : 0,
    outPeak: spricht ? -12 + zufall * 8 : -60,
    discordLevel: spricht ? 0.25 : 1,
  };
}

function fehler(code: string, message: string) {
  return Object.assign(new Error(message), { code, message });
}

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  switch (cmd) {
    case "paket_info":
      return { faehigkeiten: ["vatsim-1"] } as T;
    case "vatsim_status":
      return structuredClone(vatsim) as T;
    case "pilotears_status": {
      // Wie das Backend: 30 Pegel je Sekunde, geglättet (schnell hoch, sanft runter).
      const jetzt = Date.now();
      const n = Math.min(150, Math.round(((jetzt - (peVerlauf.zuletzt || jetzt - 250)) * 30) / 1000));
      peVerlauf.zuletzt = jetzt;
      for (let i = 0; i < n; i++) {
        const m = pegelJetzt();
        const alt = peVerlauf.punkte[peVerlauf.punkte.length - 1] ?? [-60, -60, 0];
        const g = (a: number, b: number) => { const v = Math.max(-60, Math.min(0, b)); return a + (v - a) * (v > a ? 0.55 : 0.12); };
        peVerlauf.punkte.push([g(alt[0], m.inPeak), g(alt[1], m.outPeak), 1 - m.discordLevel]);
        pe.pegel = m;
      }
      peVerlauf.punkte.splice(0, Math.max(0, peVerlauf.punkte.length - 150));
      peVerlauf.nr += n;
      return { ...structuredClone(pe), verlauf: peVerlauf.punkte.map((p) => [...p]), verlauf_nr: peVerlauf.nr } as T;
    }
    case "pilotears_starten":
      pe.verbunden = true;
      return null as T;
    case "pilotears_befehl": {
      const c = args?.cmd as string;
      const a = (args?.args ?? {}) as Record<string, unknown>;
      if (c === "start") Object.assign(pe.status, { running: true, state: "running" });
      if (c === "stop") Object.assign(pe.status, { running: false, state: "off" });
      if (c === "applyPreset") Object.assign(pe.status, { preset: a.name, presetIsCustom: a.custom === true });
      if (c === "getConfig") {
        const k = structuredClone(peConfig) as Record<string, unknown>;
        if (peZustand === "alt") { delete k.pttDuckEnabled; delete k.pttDuckAmount; delete k.pttBinding; }
        return k as T;
      }
      if (c === "getStatus") {
        const st = structuredClone(pe.status);
        if (peZustand === "alt") return st as T;
        const laeuft = st.state === "running";
        const funkt = (pe.pegel?.inPeak ?? -120) > -50 || !laeuft;
        return {
          ...st,
          details: {
            update: q.get("upd") === "bereit" ? { version: "2.1.1" } : null,
            discord: { found: true, deviceNames: "Headset (Logitech G Pro X)", sessions: 1, ducking: laeuft && (pe.pegel?.discordLevel ?? 1) < 0.9, seenApps: "Discord, Spotify" },
            sourceSignal: funkt,
            sourcePeakDb: funkt ? -14 : -120,
            engine: laeuft ? { inputFormat: "48000 Hz · 2 ch · 32 bit", outputFormat: "48000 Hz · 2 ch", bufferedMs: 41.3, targetMs: 40, driftPpm: 2.4, underruns: 0 } : null,
            ptt: fakePtt(),
          },
        } as T;
      }
      if (c === "setConfig") {
        if (a.pttBinding === "capture") {
          // Vorschau: nach 3 s „drückt“ der Pilot F13
          pttFangen = true;
          const { pttBinding: _weg, ...rest } = a;
          Object.assign(peConfig, rest);
          setTimeout(() => { if (pttFangen) { pttFangen = false; (peConfig as Record<string, unknown>).pttBinding = "key:124"; } }, 3000);
          return structuredClone(peConfig) as T;
        }
        if ("pttBinding" in a) pttFangen = false;
        Object.assign(peConfig, a);
        return structuredClone(peConfig) as T;
      }
      if (c === "getDevices")
        return { render: [{ id: "hs", name: "Headset (Logitech G Pro X)", isDefault: true }, { id: "cable", name: "CABLE Input (VB-Audio)" }, { id: "lsp", name: "Lautsprecher (Realtek)" }] } as T;
      if (c === "setBypass") Object.assign(pe.status, { bypass: a.on === true });
      if (c === "playTestTone") {
        await new Promise((r) => setTimeout(r, 1000));
        return { ok: true, deviceId: "hs" } as T;
      }
      if (c === "autoDetectDiscord") return { deviceName: "Headset (Logitech G Pro X)" } as T;
      if (c === "testDucking") {
        await new Promise((r) => setTimeout(r, 1500));
        return { ok: true, sessions: 1 } as T;
      }
      if (c === "showWindow") throw fehler("discord_not_found", "nur Vorschau");
      return null as T;
    }
    case "vatsim_funk": {
      const e = args?.eingriff as Record<string, unknown> | undefined;
      if (e?.art === "squawk") funk.squawk = e.code as number;
      if (e?.art === "standby") funk[e.com === 2 ? "com2_standby_khz" : "com1_standby_khz"] = e.khz as number;
      if (e?.art === "aktiv") funk[e.com === 2 ? "com2_aktiv_khz" : "com1_aktiv_khz"] = e.khz as number;
      if (e?.art === "tauschen") {
        const k = e.com === 2 ? (["com2_aktiv_khz", "com2_standby_khz"] as const) : (["com1_aktiv_khz", "com1_standby_khz"] as const);
        [funk[k[0]], funk[k[1]]] = [funk[k[1]], funk[k[0]]];
      }
      if (e?.art === "senden") funk.sendet = e.com as 1 | 2;
      if (e?.art === "hoeren") funk[e.com === 2 ? "com2_hoert" : "com1_hoert"] = e.an as boolean;
      return null as T;
    }
    default:
      return null as T;
  }
}
