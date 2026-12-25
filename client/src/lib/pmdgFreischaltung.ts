// PMDG-Freischaltung (25.12.2026): AeroACARS trägt nach einmaliger Zustimmung
// `[SDK] EnableDataBroadcast=1` in die Options-Dateien ein und hält sie nach.
// Der Kern (pmdg_freischaltung.rs) schreibt; hier nur Stand und Anzeigewahl.
import { useCallback, useEffect, useState } from "react";
import { invoke } from "./ipc";
import type { FlightPhase, PmdgStatus } from "../types";

export type PmdgLage = "nie_geladen" | "aus" | "an" | "unlesbar";

export interface PmdgVariante {
  id: string;
  /** Kürzel wie `PmdgStatus.paket` („738“, „77w“). */
  paket: string;
  name: string;
  /** Weitere Ausführungen im selben Paket („BBJ2, BCF, BDSF“). */
  auch: string;
  familie: "ng3" | "x777";
  simulator: string;
  lage: PmdgLage;
  /** Wie oft hintereinander eingetragen, ohne dass es gehalten hat. */
  schreibungen: number;
  eingetragen_am: number | null;
  /** Seit unserem Eintrag kamen Cockpit-Daten an. */
  daten_gesehen: boolean;
  fehler: boolean;
}

export interface PmdgFreischaltung {
  unterstuetzt: boolean;
  /** `null` = noch nie gefragt. */
  zustimmung: boolean | null;
  varianten: PmdgVariante[];
}

/** Ab dem zweiten vergeblichen Eintrag hilft nur noch der Weg über das CDU. */
export const CDU_AB = 2;

/** Stand mit Nachfrage im Takt; `null` = älterer Kern, nicht Windows oder noch nicht gelesen. */
export function usePmdgFreischaltung(taktMs: number) {
  const [stand, setStand] = useState<PmdgFreischaltung | null>(null);
  const [fehler, setFehler] = useState(false);
  useEffect(() => {
    let weg = false;
    const lesen = async () => {
      let s: PmdgFreischaltung | null = null;
      try {
        s = await invoke<PmdgFreischaltung>("pmdg_freischaltung_status");
      } catch {
        /* älterer Kern: ohne Freischaltung weiter wie bisher */
      }
      if (!weg) setStand(s?.unterstuetzt ? s : null);
    };
    void lesen();
    const id = window.setInterval(() => void lesen(), taktMs);
    return () => {
      weg = true;
      window.clearInterval(id);
    };
  }, [taktMs]);
  const setzen = useCallback(async (an: boolean) => {
    setFehler(false);
    try {
      setStand(await invoke<PmdgFreischaltung>("pmdg_freischaltung_setzen", { an }));
    } catch {
      setFehler(true);
    }
  }, []);
  return { stand, setzen, fehler };
}

/** Textschlüssel und Ton der Lage einer Variante. */
export function lageAnzeige(v: PmdgVariante, zugestimmt: boolean): { schluessel: string; ton: "ok" | "warn" | "neutral" | "info" } {
  if (v.lage === "unlesbar") return { schluessel: "unlesbar", ton: "warn" };
  if (v.lage === "an") {
    if (v.daten_gesehen) return { schluessel: "an", ton: "ok" };
    if (v.schreibungen >= CDU_AB) return { schluessel: "verworfen", ton: "warn" };
    return v.eingetragen_am !== null ? { schluessel: "naechster_start", ton: "ok" } : { schluessel: "an", ton: "ok" };
  }
  if (!zugestimmt) return { schluessel: v.lage === "aus" ? "aus" : "erst_laden", ton: "neutral" };
  if (v.lage === "nie_geladen") return { schluessel: "vorgemerkt", ton: "info" };
  return v.fehler ? { schluessel: "fehler", ton: "warn" } : { schluessel: "nach_msfs", ton: "info" };
}

/** Vom Startlauf bis zur Parkposition stört kein Hinweis. */
const RUHE = new Set<FlightPhase>([
  "takeoff_roll", "takeoff", "climb", "cruise", "holding", "descent", "approach", "final", "landing", "taxi_in",
]);
export const inRuhe = (phase: FlightPhase | null) => phase !== null && RUHE.has(phase);

export type PmdgHinweisArt =
  | { art: "fragen" | "nach_flug"; name: string }
  | { art: "nach_msfs" | "neustart" | "von_hand"; name: string; merkmal: string }
  | { art: "eingetragen" | "verworfen"; name: string; merkmal: string };

/** Merkmal eines Eintrags: ein neuer Eintrag meldet sich wieder. */
const merkmalVon = (v: PmdgVariante) => `${v.id}:${v.eingetragen_am}`;

/** Welcher Hinweis gerade dran ist (höchstens einer). */
export function hinweisWaehlen(e: {
  stand: PmdgFreischaltung | null;
  status: PmdgStatus | null;
  /** PMDG geladen, wartet lange genug, keine Daten. */
  datenFehlen: boolean;
  liefOhne: string | null;
  phase: FlightPhase | null;
  spaeter: boolean;
  gesehen: readonly string[];
}): PmdgHinweisArt | null {
  const { stand, status } = e;
  if (!stand || inRuhe(e.phase)) return null;
  const neu = (h: Extract<PmdgHinweisArt, { merkmal: string }>) => (h.merkmal.split("\n").every((m) => e.gesehen.includes(m)) ? null : h);

  if (e.datenFehlen && status?.variant) {
    const treffer = stand.varianten.filter((v) => v.paket === status.paket);
    const v = treffer.find((x) => x.lage !== "an") ?? treffer[0];
    const name = v?.name ?? (status.variant === "ng3" ? "737" : "777");
    const paket = status.paket ?? status.variant;
    if (v?.lage === "an") {
      return v.schreibungen >= CDU_AB
        ? neu({ art: "verworfen", name, merkmal: merkmalVon(v) })
        : neu({ art: "neustart", name, merkmal: `neustart:${paket}` });
    }
    if (stand.zustimmung) {
      return !v || v.lage === "unlesbar" || v.fehler
        ? neu({ art: "von_hand", name, merkmal: `von_hand:${paket}` })
        : neu({ art: "nach_msfs", name, merkmal: `nach_msfs:${paket}` });
    }
    if (stand.zustimmung === null && !e.spaeter && !e.liefOhne) return { art: "fragen", name };
  }
  if (e.liefOhne && stand.zustimmung === null) return { art: "nach_flug", name: e.liefOhne };

  if (stand.zustimmung) {
    const offen = stand.varianten.filter((v) => v.lage === "an" && v.eingetragen_am !== null && !v.daten_gesehen && !e.gesehen.includes(merkmalVon(v)));
    for (const art of ["verworfen", "eingetragen"] as const) {
      const gruppe = offen.filter((v) => v.schreibungen >= CDU_AB === (art === "verworfen"));
      if (gruppe.length > 0) {
        return {
          art,
          name: [...new Set(gruppe.map((v) => v.name))].join(", "),
          merkmal: gruppe.map((v) => merkmalVon(v)).join("\n"),
        };
      }
    }
    const kaputt = stand.varianten.find((v) => v.fehler || v.lage === "unlesbar");
    if (kaputt) return neu({ art: "von_hand", name: kaputt.name, merkmal: `von_hand:${kaputt.paket}` });
  }
  return null;
}
