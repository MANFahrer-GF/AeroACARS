import { useEffect, useRef, useState, useCallback } from "react";
import type { Update } from "@tauri-apps/plugin-updater";
import { invoke, isTauri, listen } from "../lib/ipc";

// v0.16.0 (#LAN-Remote): die Updater-/Process-Plugins existieren nur im
// Tauri-Build. In einem reinen LAN-Browser (Tablet) gibt es keinen
// Updater — der Tablet-Nutzer kann die Desktop-App eh nicht aktualisieren.
// Deshalb werden `plugin-updater` und `plugin-process` NICHT mehr statisch
// am Modulkopf importiert (das würde im Browser-Bundle beim Eval die
// fehlenden Tauri-Globals anfassen). Stattdessen lazy `import()` nur auf dem
// Tauri-Pfad. `import type { Update }` oben ist rein typseitig und wird vom
// Bundler wegradiert — kein Runtime-Effekt.
async function tauriCheckForUpdate(): Promise<Update | null> {
  if (!isTauri) return null;
  const { check } = await import("@tauri-apps/plugin-updater");
  return (await check()) as Update | null;
}

/** v3 (Etappe 5, P-8.01): Laden, Installieren und Neustart macht die Hülle
 *  (`update_installieren`, Rust; die Oberfläche hat dafür keine Rechte). Der
 *  Fortschritt kommt als Ereignis in der Form des JS-Plugins. */
type DownloadEvent =
  | { event: "Started"; data: { contentLength?: number | null } }
  | { event: "Progress"; data: { chunkLength: number } }
  | { event: "Finished" };

/** Text bis zum Download-Start. Ab 3.0.0-beta.2.2 fragt der Client nicht
 *  mehr nach; ältere Clients zeigen noch das Fenster der Hülle. */
export const BITTE_BESTAETIGEN = "Update startet … erscheint das Fenster „AeroACARS — Bestätigung“, dort bestätigen.";

/** Fehler der Hülle, wenn der Pilot abbricht oder ihr Fenster schließt. */
export function istAbgelehnt(err: unknown): boolean {
  return typeof err === "object" && err !== null && (err as { code?: unknown }).code === "huelle_abgelehnt";
}

/**
 * v0.5.48 — Zentraler Update-Checker mit Eskalations-Stufen.
 *
 * **Warum ein Hook?** Zwei UI-Komponenten — UpdateBanner (Band, sofort
 * ab Fund) und UpdateButton (im Flug und nach „Später“) — zeigen
 * denselben Update-Status. Beide müssen aus EINER Quelle kommen sonst
 * doppelte `check()`-Calls und inkonsistente Stage-Berechnung.
 * Hook bietet diese Quelle. Wird einmal in App.tsx aufgerufen, das
 * Ergebnis via Props an Button + Banner weitergegeben.
 *
 * **Polling-Strategie (Pilot-App-spezifisch):**
 *
 * - **Beim App-Start:** 1× sofort (wie heute)
 * - **Während App läuft:** alle 4 h re-check (langer Cruise =
 *   stunden-lange Sessions, Pilot soll Updates mitbekommen)
 * - **Bei Window-Focus:** re-check wenn der letzte Check > 30 min her
 *   ist (Pilot wechselt vom Sim zurück zur App nach Stunden)
 * - **Niemals:** kein Spam-Polling — GitHub-API hat Rate-Limits, plus
 *   wir wollen den Sim-FPS nicht stören
 *
 * **Eskalations-Stages (für UI):**
 *
 * - `none` — kein Update
 * - `fresh` — Update gerade entdeckt, < 24 h gesehen
 * - `pulse` — > 24 h gesehen, Pilot hat ignoriert → Button glüht
 * - `banner` — > 72 h gesehen → Button glüht dauerhaft. Das Band selbst
 *   hängt nicht an der Stufe (`updateBandSichtbar`)
 *
 * **localStorage-Keys:**
 *
 * - `aeroacars.update.first_seen.{version}` — wann das aktuelle Update
 *   zum ersten Mal entdeckt wurde (für Stage-Berechnung)
 * - `aeroacars.update.dismissed_until` — Pilot klickt „Später" → 4 h
 *   Banner-Stille (Button bleibt sichtbar)
 * - `aeroacars.update.last_check_at` — letzter erfolgreicher Check
 *   (für Focus-Re-Check-Throttle)
 */

const FOUR_HOURS_MS = 4 * 60 * 60 * 1000;
const THIRTY_MIN_MS = 30 * 60 * 1000;
const ONE_DAY_MS = 24 * 60 * 60 * 1000;
const THREE_DAYS_MS = 3 * ONE_DAY_MS;
const SNOOZE_DURATION_MS = FOUR_HOURS_MS;

/**
 * Wie lange nach dem Start ein gefundenes Update noch als „beim Start
 * da gewesen" gilt.
 *
 * Der Pflicht-Riegel darf NUR am Anfang zuschlagen. Ein Update, das
 * vier Stunden später im Turnus auftaucht, würde den Piloten sonst
 * mitten in der Sitzung aussperren — womöglich zwischen zwei Flügen,
 * mit einer offenen Buchung.
 *
 * Zehn Minuten, nicht null: Der erste Versuch scheitert oft, weil beim
 * Anmelden am Rechner das Netz noch nicht steht. Dieser Fall gehört
 * noch zum Start.
 */
const STARTFENSTER_MS = 10 * 60 * 1000;

export type UpdateStage = "none" | "fresh" | "pulse" | "banner";

export interface UseUpdateCheckerResult {
  update: Update | null;
  stage: UpdateStage;
  /** True nur während ein Download/Install läuft. */
  installing: boolean;
  /** Lokalisierter Status-String während Download (oder null). */
  progress: string | null;
  /** Pilot klickt „Später" → Banner für 4 h zu, Button bleibt. */
  snoozeBanner: () => void;
  /** True wenn Pilot gerade snoozed hat — Banner bleibt versteckt
   *  bis snooze abläuft. Button ignoriert das. */
  bannerSnoozed: boolean;
  /** Manuell installieren + relaunchen. */
  installAndRelaunch: () => Promise<void>;
  /**
   * True, wenn beim Start eine neuere Version vorlag.
   *
   * Trägt den Pflicht-Riegel (`UpdateGate`). Bewusst getrennt von
   * `update != null`: Ein Update, das erst im Vier-Stunden-Turnus
   * gefunden wird, ist NICHT startbezogen und darf nicht sperren.
   */
  pflichtUpdate: boolean;
  /**
   * True, sobald ein Installationsversuch gescheitert ist.
   *
   * Erst dann darf der Riegel einen Ausweg anbieten. Ohne das würde
   * ein kaputter Updater den Client unbenutzbar machen — der Pilot
   * käme an einer Meldung nicht vorbei, die er nicht erfüllen kann.
   */
  installationGescheitert: boolean;
}

function readNum(key: string): number | null {
  try {
    const v = localStorage.getItem(key);
    if (!v) return null;
    const n = Number(v);
    return Number.isFinite(n) ? n : null;
  } catch {
    return null;
  }
}

function writeNum(key: string, n: number) {
  try {
    localStorage.setItem(key, String(n));
  } catch {
    // localStorage voll oder disabled — ignorieren
  }
}

function clearKey(key: string) {
  try {
    localStorage.removeItem(key);
  } catch {
    /* noop */
  }
}

function firstSeenKey(version: string): string {
  return `aeroacars.update.first_seen.${version}`;
}

const DISMISS_KEY = "aeroacars.update.dismissed_until";
const LAST_CHECK_KEY = "aeroacars.update.last_check_at";

/** Räumt veraltete first_seen-Einträge aus localStorage auf — wenn
 *  Pilot von v0.5.45 → v0.5.46 → v0.5.47 läuft, sammeln sich sonst
 *  beliebig viele alte Keys. */
function pruneOldVersionKeys(currentVersion: string) {
  try {
    const prefix = "aeroacars.update.first_seen.";
    const toDelete: string[] = [];
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (key && key.startsWith(prefix) && key !== firstSeenKey(currentVersion)) {
        toDelete.push(key);
      }
    }
    toDelete.forEach((k) => localStorage.removeItem(k));
  } catch {
    /* noop */
  }
}

function computeStage(
  update: Update | null,
  bannerSnoozed: boolean,
  now: number,
): UpdateStage {
  if (!update) return "none";
  const seenAt = readNum(firstSeenKey(update.version));
  // Falls noch nie gesehen (sollte nicht passieren wenn Hook korrekt
  // läuft, aber Defensive), ist es per Definition fresh.
  if (seenAt == null) return "fresh";
  const age = now - seenAt;
  if (age >= THREE_DAYS_MS && !bannerSnoozed) return "banner";
  if (age >= ONE_DAY_MS) return "pulse";
  return "fresh";
}

export function useUpdateChecker(): UseUpdateCheckerResult {
  const [update, setUpdate] = useState<Update | null>(null);
  const [pflichtUpdate, setPflichtUpdate] = useState(false);
  const [installationGescheitert, setInstallationGescheitert] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [progress, setProgress] = useState<string | null>(null);
  // tick zwingt Re-Compute der Stage einmal pro Minute. Nötig weil
  // sich die Stage rein durch Zeitablauf (24 h, 72 h) ändert ohne
  // dass `update` sich ändert.
  const [, setTick] = useState(0);
  // Lock damit zwei parallele check()-Calls (z.B. Mount + Focus
  // gleichzeitig nach Sleep) nicht doppeln.
  const checkInFlight = useRef(false);
  // Für den Pflicht-Riegel: Wann startete die App, und hat der erste
  // GELUNGENE Check schon stattgefunden? Ein gescheiterter Check (kein
  // Netz) zählt nicht — sonst entschiede die Netzlage darüber, ob der
  // Riegel je greift.
  const startZeit = useRef(Date.now());
  const ersterCheckGelungen = useRef(false);

  const performCheck = useCallback(async () => {
    // Browser-Build (LAN-Tablet): kein Updater — Hook bleibt no-op.
    if (!isTauri) return;
    if (checkInFlight.current) return;
    checkInFlight.current = true;
    try {
      const u = await tauriCheckForUpdate();
      writeNum(LAST_CHECK_KEY, Date.now());
      // Den Riegel scharfschalten — aber nur einmal, und nur wenn
      // dieser erste gelungene Check noch ins Startfenster fällt.
      if (!ersterCheckGelungen.current) {
        ersterCheckGelungen.current = true;
        if (u != null && Date.now() - startZeit.current < STARTFENSTER_MS) {
          setPflichtUpdate(true);
        }
      }
      if (u) {
        setUpdate(u);
        // Erste Sichtung dieser Version → Timestamp setzen.
        // Bei späteren Re-Checks nicht überschreiben (sonst würde der
        // Pulse-/Banner-Timer nie hochzählen).
        const k = firstSeenKey(u.version);
        if (readNum(k) == null) writeNum(k, Date.now());
        pruneOldVersionKeys(u.version);
      } else {
        // Kein Update mehr → eventuelle alte first_seen-Einträge
        // löschen, dann State zurücksetzen.
        setUpdate(null);
        setPflichtUpdate(false);
        clearKey(DISMISS_KEY);
      }
    } catch {
      // Offline / GitHub down — leise. Nächster Tick versucht's wieder.
    } finally {
      checkInFlight.current = false;
    }
  }, []);

  // Initial-Check beim Mount + Polling alle 4 h.
  useEffect(() => {
    void performCheck();
    const id = setInterval(() => void performCheck(), FOUR_HOURS_MS);
    return () => clearInterval(id);
  }, [performCheck]);

  // Re-Check bei Window-Focus (Pilot kommt vom Sim zurück), aber nur
  // wenn letzter Check > 30 min her — sonst sinnloses Spam-Polling
  // bei jedem Tab-Wechsel.
  useEffect(() => {
    const onFocus = () => {
      const last = readNum(LAST_CHECK_KEY) ?? 0;
      if (Date.now() - last >= THIRTY_MIN_MS) void performCheck();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [performCheck]);

  // Stage-Tick: einmal pro Minute neu rendern damit fresh→pulse→banner
  // ohne neuen check() greifen. Billig — nur ein State-Bump.
  useEffect(() => {
    if (!update) return;
    const id = setInterval(() => setTick((t) => t + 1), 60 * 1000);
    return () => clearInterval(id);
  }, [update]);

  const dismissedUntil = readNum(DISMISS_KEY) ?? 0;
  const now = Date.now();
  const bannerSnoozed = dismissedUntil > now;
  const stage = computeStage(update, bannerSnoozed, now);

  const snoozeBanner = useCallback(() => {
    writeNum(DISMISS_KEY, Date.now() + SNOOZE_DURATION_MS);
    // Tick triggern damit Banner sofort verschwindet.
    setTick((t) => t + 1);
  }, []);

  const installAndRelaunch = useCallback(async () => {
    if (!update || installing) return;
    setInstalling(true);
    // 3.0.0-beta.2.1 (Thomas 31.10.): Erst bestätigt der Pilot im eigenen
    // Fenster der Hülle; „Lädt…“ erst ab `Started`, „Installiere…“ erst ab
    // `Finished`. Vorher stand hier schon „Installiere“, während die
    // Bestätigung noch offen war.
    setProgress(BITTE_BESTAETIGEN);
    try {
      // Erst NOCH EINMAL nachsehen, was gerade die neueste ist.
      //
      // Der gefundene Stand kann Stunden alt sein: Geprüft wird beim
      // Start, alle vier Stunden und beim Fenster-Fokus. Ein Client, der
      // seit gestern Abend läuft, trägt die Version von gestern im Knopf
      // — und installierte sie auch, obwohl inzwischen eine neuere da
      // ist. Danach fand er die neuere und der Pilot durfte ein zweites
      // Mal updaten (Thomas, 20.09.2026: „39 / 40 / 41, es wird nicht
      // gleich 41 gezogen").
      //
      // Schlägt die Abfrage fehl (kein Netz), bleibt es beim bekannten
      // Stand — lieber ein Update von gestern als gar keines.
      let zuInstallieren = update;
      try {
        const frisch = await tauriCheckForUpdate();
        if (frisch && frisch.version !== update.version) {
          zuInstallieren = frisch;
          setUpdate(frisch);
          // Die Eskalations-Uhr für die neue Fassung mitziehen. Ohne das
          // stünde nach einer gescheiterten Installation wieder „frisch
          // entdeckt" statt der Stufe, die der Pilot schon erreicht hatte
          // (Abnahme 20.09.2026).
          const k = firstSeenKey(frisch.version);
          if (readNum(k) == null) writeNum(k, readNum(firstSeenKey(update.version)) ?? Date.now());
          pruneOldVersionKeys(frisch.version);
          setProgress(`Neuere Fassung gefunden: ${frisch.version} — ${BITTE_BESTAETIGEN}`);
        }
      } catch {
        // Keine Verbindung: mit dem bekannten Stand weitermachen.
      }
      let downloaded = 0;
      let total = 0;
      const fortschritt = (event: DownloadEvent) => {
        switch (event.event) {
          case "Started":
            total = event.data.contentLength ?? 0;
            setProgress(
              total > 0
                ? `Download: 0 / ${(total / 1_048_576).toFixed(1)} MB`
                : "Download startet…",
            );
            break;
          case "Progress":
            downloaded += event.data.chunkLength;
            setProgress(
              total > 0
                ? `Download: ${(downloaded / 1_048_576).toFixed(1)} / ${(total / 1_048_576).toFixed(1)} MB`
                : `Download: ${(downloaded / 1_048_576).toFixed(1)} MB`,
            );
            break;
          case "Finished":
            setProgress("Installiere — App startet gleich neu…");
            break;
        }
      };
      const aus = await listen<DownloadEvent>("update-fortschritt", (e) => fortschritt(e.payload));
      try {
        // Startet bei Erfolg neu und kehrt nicht zurück.
        await invoke("update_installieren", { version: zuInstallieren.version });
      } finally {
        aus();
      }
    } catch (err) {
      // Abgebrochen in der Hülle: zurück zum Dialog, kein Fehler — sonst
      // ginge der Pflicht-Riegel fälschlich in den Ausweg.
      if (istAbgelehnt(err)) {
        setProgress(null);
        setInstalling(false);
        return;
      }
      // Der Kern schickt `{ code, message }`, kein Error.
      setProgress(`Fehler: ${(err as { message?: string } | null)?.message ?? err}`);
      setInstalling(false);
      // Ab hier darf der Riegel einen Ausweg zeigen. Siehe
      // `installationGescheitert` in der Schnittstelle.
      setInstallationGescheitert(true);
    }
  }, [update, installing]);

  return {
    update,
    stage,
    installing,
    progress,
    snoozeBanner,
    bannerSnoozed,
    installAndRelaunch,
    pflichtUpdate,
    installationGescheitert,
  };
}
