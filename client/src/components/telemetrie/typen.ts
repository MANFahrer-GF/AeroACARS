/**
 * Telemetrie-Monitor (v1.8) — Typen, gespiegelt aus
 * `src-tauri/src/telemetrie.rs`.
 */

export type Quelle = "sim" | "addon" | "berechnet" | "zusatz";
export type Art = "zahl" | "schalter" | "text";
export type Gruppe =
  | "flug"
  | "aero"
  | "wind"
  | "triebwerke"
  | "sprit"
  | "fahrwerk"
  | "steuerung"
  | "autopilot"
  | "anflug"
  | "systeme"
  | "licht"
  | "funk"
  | "umgebung"
  | "sim"
  | "flugzeug";

export const GRUPPEN: Gruppe[] = [
  "flug",
  "aero",
  "wind",
  "triebwerke",
  "sprit",
  "fahrwerk",
  "steuerung",
  "autopilot",
  "anflug",
  "systeme",
  "licht",
  "funk",
  "umgebung",
  "sim",
  "flugzeug",
];

export interface Kanal {
  id: string;
  gruppe: Gruppe;
  einheit: string;
  stellen: number;
  quelle: Quelle;
  art: Art;
  /** Sprache → Name. Nur Anzeigen, die erst die Flugzeugregeln der
   *  Generation angelegt haben; alle anderen stehen in `texte/`. */
  name?: Record<string, string>;
}

/** Name eines Kanals in der Sprache des Piloten. */
export function kanalName(k: Kanal, t: (schluessel: string) => string, sprache: string): string {
  const n = k.name;
  if (!n) return t(`telemetrie.kanal.${k.id}`);
  return n[sprache.slice(0, 2)] ?? n.en ?? n.de ?? Object.values(n)[0] ?? k.id;
}

/** Eine Gruppe, die diese Oberflaeche nicht kennt, steht unter „Systeme“. */
export function kanalGruppe(k: Kanal): Gruppe {
  return GRUPPEN.includes(k.gruppe) ? k.gruppe : "systeme";
}

export interface Katalog {
  zahlen: Kanal[];
  texte: Kanal[];
}

/** Ein Messpunkt: `t` in ms seit Epoche, `z`/`s` in Katalog-Reihenfolge. */
export interface Frame {
  t: number;
  z: (number | null)[];
  s: (string | null)[];
}

export interface StartAntwort {
  katalog: Katalog;
  verlauf: Frame[];
}
