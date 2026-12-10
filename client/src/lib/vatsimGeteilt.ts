// Was PC und Tablet (LAN-Brücke) teilen: angeheftete Lotsen, Farben
// und Lesestand (R5, R11, R18 wie Handoff). Ab Client 3.3.1 verwahrt AeroACARS sie
// (`vatsim_geteilt_setzen`, zurück über `vatsim_status.geteilt`); ältere Clients
// lehnen den Befehl ab, dann bleibt es beim Speicher des Geräts.
import { invoke } from "./ipc";

export type GeteiltFeld = "angeheftet" | "anzeige" | "gelesen";

export interface Geteilt {
  angeheftet: string[];
  anzeige: unknown | null;
  gelesen: unknown | null;
}

/** Schreibt einen geteilten Wert. `false`, wenn AeroACARS ablehnt (älterer Client):
 * das ist kein Befund, das Gerät behält dann seinen eigenen Stand. */
export function geteiltSetzen(feld: GeteiltFeld, wert: unknown): Promise<boolean> {
  return invoke<void>("vatsim_geteilt_setzen", { feld, wert }).then(() => true).catch(() => false);
}
