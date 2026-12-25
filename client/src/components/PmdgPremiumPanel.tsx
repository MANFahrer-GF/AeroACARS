import { useEffect, useState } from "react";
import { invoke } from "../lib/ipc";
import { useTranslation } from "react-i18next";
import { usePmdgFreischaltung } from "../lib/pmdgFreischaltung";
import { PmdgVarianten } from "./PmdgVarianten";
import type {
  PmdgStatus,
  SimConnectionState,
  SimSnapshot,
} from "../types";

/**
 * Settings → Debug: PMDG SDK status card.
 *
 * Three states:
 *
 *  1. **Inactive** (no PMDG variant detected) — grey badge, hint
 *     that the panel becomes useful once a PMDG aircraft is loaded.
 *  2. **Active** (variant detected, data flowing) — green badge,
 *     shows variant + last-packet age. This is the happy path.
 *  3. **SDK disabled** (variant detected, subscribed, no packets
 *     for >5s, AND the sim is fully connected — see `simState` prop)
 *     — amber warning with the exact instructions to enable the SDK.
 *
 * v0.3.0: Die Warnung wird NUR angezeigt wenn `simState === "connected"`
 * — sonst sieht der Pilot beim App-Start (Sim noch im Loading) eine
 * irreführende "SDK nicht aktiviert"-Warnung obwohl einfach noch keine
 * Daten fließen können.
 *
 * Polls `pmdg_status` every 2s — cheap, the Tauri command just
 * reads a mutex on the adapter side.
 *
 * Phase H.4 / v0.2.0 — Boeing Premium Telemetry.
 */
interface Props {
  simState: SimConnectionState;
  /** Latest sim snapshot — used to detect "aircraft fully loaded"
   *  state. PMDG NG3 takes 20-60s to initialize after MSFS shows the
   *  cockpit; firing the SDK warning earlier than that is misleading. */
  simSnapshot: SimSnapshot | null;
}

export function PmdgPremiumPanel({ simState, simSnapshot }: Props) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<PmdgStatus | null>(null);
  const { stand, setzen, fehler } = usePmdgFreischaltung(5000);

  useEffect(() => {
    let cancelled = false;
    async function poll() {
      try {
        const next = await invoke<PmdgStatus>("pmdg_status");
        if (!cancelled) setStatus(next);
      } catch {
        // IPC errors are transient on dev rebuilds; ignore.
      }
    }
    void poll();
    const id = window.setInterval(poll, 2000);
    return () => {
      cancelled = true;
      window.clearInterval(id);
    };
  }, []);

  if (!status) return null;

  // Decide the visual state.
  const variantLabel =
    status.variant === "ng3"
      ? "PMDG 737 NG3"
      : status.variant === "x777"
        ? "PMDG 777X"
        : null;

  // v0.3.0: SDK-Warnung erst wenn ALLE Vorbedingungen erfüllt sind:
  //   1. Sim ist tatsächlich Connected (nicht nur Connecting)
  //   2. Aircraft ist im MSFS fertig geladen (Sim liefert sinnvolle
  //      Snapshot-Daten — fuel + aircraft_title gesetzt). PMDG NG3
  //      braucht beim Cold-Start 20-60s bis das ClientData fließt;
  //      vorher würde die Warnung fälschlich fired werden.
  //   3. Backend's looks_like_sdk_disabled (variant + subscribed +
  //      !ever_received + stale > 5s)
  //   4. ZUSÄTZLICH eine UI-seitige Geduld von 20s nach Aircraft-Load
  //      damit ein langsam initialisierendes PMDG nicht False-Positiv
  //      gibt.
  const simConnected = simState === "connected";
  // "Aircraft fully loaded" Heuristik: MSFS-Snapshot hat ein Aircraft-
  // Title UND Fuel/Weight-Werte (= Aircraft-Modell ist initialisiert,
  // nicht nur Welt-Loading-Screen).
  const aircraftLoaded =
    !!simSnapshot &&
    !!simSnapshot.aircraft_title &&
    simSnapshot.fuel_total_kg > 0;
  const staleSecs = status.stale_secs ?? Number.MAX_SAFE_INTEGER;
  const showSdkWarning =
    status.looks_like_sdk_disabled &&
    simConnected &&
    aircraftLoaded &&
    staleSecs >= 20;
  const stateClass = showSdkWarning
    ? "pmdg-panel--warn"
    : status.ever_received
      ? "pmdg-panel--active"
      : "pmdg-panel--inactive";

  // "vor 0s" looks broken to the eye even though it's actually
  // healthy — PMDG fires PERIOD_ON_SET + FLAG_CHANGED on every
  // cockpit-value change, and a living simulation has many
  // changes per second (fuel needles, engine readouts, etc.).
  // So "0s old" = "data flowing constantly" = the desired state.
  // Display as "📡 live" to make that obvious. Pilot feedback
  // 2026-05-03: "da steht immer vor 0s".
  const ageLabel =
    status.stale_secs === null
      ? "—"
      : status.stale_secs <= 1
        ? t("pmdg_panel.age_live")
        : status.stale_secs < 60
          ? t("pmdg_panel.age_seconds", { secs: status.stale_secs })
          : t("pmdg_panel.age_minutes", { min: Math.floor(status.stale_secs / 60) });

  return (
    <section className={`pmdg-panel ${stateClass}`}>
      <header className="pmdg-panel__header">
        <span className="pmdg-panel__title">
          {t("pmdg_panel.title")}
        </span>
        {variantLabel && (
          <span className="pmdg-panel__variant">{variantLabel}</span>
        )}
      </header>

      {/* No PMDG aircraft loaded */}
      {!variantLabel && (
        <p className="pmdg-panel__hint">
          {t("pmdg_panel.inactive_hint")}
        </p>
      )}

      {stand && <PmdgVarianten stand={stand} setzen={setzen} fehler={fehler} />}

      {/* Anleitung immer erreichbar, solange noch keine Daten kommen —
          nicht erst, wenn die Warnung greift. */}
      {!showSdkWarning && !status.ever_received && (
        <details className="pmdg-panel__guide">
          <summary>{t("pmdg_panel.guide_title")}</summary>
          <SdkSchritte variante={status.variant} />
        </details>
      )}

      {/* PMDG loaded but SDK probably not enabled */}
      {variantLabel && showSdkWarning && (
        <div className="pmdg-panel__warning">
          <p className="pmdg-panel__warning-title">
            ⚠️ {t("pmdg_panel.sdk_disabled_title")}
          </p>
          {stand ? (
            <>
              <p>{t(stand.zustimmung ? "pmdg_frei.panel_an" : "pmdg_frei.panel_aus")}</p>
              <details className="pmdg-panel__guide">
                <summary>{t("pmdg_panel.guide_title")}</summary>
                <SdkSchritte variante={status.variant} />
              </details>
            </>
          ) : (
            <>
              <p>{t("pmdg_panel.sdk_disabled_explanation")}</p>
              <SdkSchritte variante={status.variant} />
            </>
          )}
        </div>
      )}

      {/* Active — data flowing */}
      {variantLabel && status.ever_received && !showSdkWarning && (
        <div className="pmdg-panel__active">
          <div className="pmdg-panel__metrics">
            <div className="pmdg-panel__metric">
              <span className="pmdg-panel__metric-label">
                {t("pmdg_panel.last_packet")}
              </span>
              <span className="pmdg-panel__metric-value">{ageLabel}</span>
            </div>
            <div className="pmdg-panel__metric">
              <span className="pmdg-panel__metric-label">
                {t("pmdg_panel.subscription")}
              </span>
              <span className="pmdg-panel__metric-value">
                {status.subscribed ? "✅" : "—"}
              </span>
            </div>
          </div>
          <p className="pmdg-panel__hint">
            {t("pmdg_panel.active_hint")}
          </p>
        </div>
      )}

      {/* Der frühere "waiting"-Hint (subscribed but no data) wurde
          v0.3.0 in drei spezifischere Hints aufgesplittet: waiting_for_sim,
          waiting_for_aircraft, waiting_init — siehe unten. */}

      {/* v0.3.0: Sim noch nicht verbunden — keine SDK-Bewertung möglich.
          Statt der irreführenden "SDK nicht aktiviert"-Warnung zeigen
          wir hier einen klaren "warte auf Sim"-Hint. */}
      {variantLabel && !simConnected && (
        <p className="pmdg-panel__hint">
          {t("pmdg_panel.waiting_for_sim")}
        </p>
      )}

      {/* v0.3.0: Sim verbunden, aber Aircraft noch nicht voll geladen
          (MSFS Welt-/Aircraft-Loading-Screen). PMDG braucht 20-60s
          bis es ClientData liefert — solange zeigen wir keinen
          False-Positive sondern einen "Aircraft lädt"-Hint. */}
      {variantLabel && simConnected && !aircraftLoaded && (
        <p className="pmdg-panel__hint">
          {t("pmdg_panel.waiting_for_aircraft")}
        </p>
      )}

      {/* Aircraft geladen, subscribed, aber noch keine Daten —
          und Geduld noch nicht aufgebraucht (< 20s seit Subscribe).
          Eigene Zeile, sonst wäre's "kein Hint sichtbar" während der
          Init-Phase. */}
      {variantLabel
        && simConnected
        && aircraftLoaded
        && !status.ever_received
        && !showSdkWarning && (
          <p className="pmdg-panel__hint">
            {t("pmdg_panel.waiting_init", {
              secs: Math.max(0, 20 - staleSecs),
            })}
          </p>
        )}
    </section>
  );
}

/** Ordner, in denen PMDG seine Optionen ablegt (nicht der Community-Ordner). */
const PMDG_ORDNER = [
  ["MSFS 2024 (Microsoft Store)", "%LOCALAPPDATA%\\Packages\\Microsoft.Limitless_8wekyb3d8bbwe\\LocalState\\WASM\\MSFS2024"],
  ["MSFS 2024 (Steam)", "%APPDATA%\\Microsoft Flight Simulator 2024\\WASM\\MSFS2024"],
  ["MSFS 2020 (Microsoft Store)", "%LOCALAPPDATA%\\Packages\\Microsoft.FlightSimulator_8wekyb3d8bbwe\\LocalState\\packages"],
  ["MSFS 2020 (Steam)", "%APPDATA%\\Microsoft Flight Simulator\\Packages"],
] as const;

const PMDG_DATEIEN = [
  { variante: "ng3", name: "737",
    ordner: [["736", "-600"], ["737", "-700, BBJ, BDSF"], ["738", "-800, BBJ2, BCF, BDSF"], ["739", "-900, -900ER"]],
    datei: "737_Options.ini", alt: "737NG3_Options.ini" },
  { variante: "x777", name: "777",
    ordner: [["77er", "-200ER"], ["77l", "-200LR"], ["77w", "-300ER"], ["77f", "777F"]],
    datei: "777_Options.ini", alt: "777X_Options.ini" },
] as const;

function SdkSchritte({ variante }: { variante: PmdgStatus["variant"] }) {
  const { t } = useTranslation();
  const passend = PMDG_DATEIEN.filter((d) => d.variante === variante);
  return (
    <ol className="pmdg-panel__steps">
      <li>{t("pmdg_panel.step_close_msfs")}</li>
      <li>
        {t("pmdg_panel.step_open_options_ini")}
        {PMDG_ORDNER.map(([sim, pfad]) => (
          <div key={sim}>
            {sim}: <code className="pmdg-panel__code">{pfad}</code>
          </div>
        ))}
      </li>
      <li>
        {t("pmdg_panel.step_file")}
        {(passend.length > 0 ? passend : PMDG_DATEIEN).map((d) => (
          <div key={d.name}>
            {d.name}: <code className="pmdg-panel__code">{d.datei}</code>{" "}
            ({t("pmdg_panel.step_file_alt", { datei: d.alt })})
            {d.ordner.map(([kuerzel, was]) => (
              <div key={kuerzel}>
                <code className="pmdg-panel__code">pmdg-aircraft-{kuerzel}</code> {was}
              </div>
            ))}
          </div>
        ))}
      </li>
      <li>
        {t("pmdg_panel.step_add_lines")}
        <pre className="pmdg-panel__code-block">
{`[SDK]
EnableDataBroadcast=1`}
        </pre>
      </li>
      <li>{t("pmdg_panel.step_save_restart")}</li>
      <li>{t("pmdg_frei.cdu")}</li>
    </ol>
  );
}
