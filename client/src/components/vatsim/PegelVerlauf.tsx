// Pegelverlauf wie im Programm Pilot Ears (Ui/ScopeView.cs): 5 s bei 30 Hz,
// Eingang als graue Fläche, Kopfhörer als Linie mit Fläche, Ziel gestrichelt,
// Discord-Absenkung als Band unten, Kurven geglättet. Läuft flüssig, weil die
// Seite zwischen den Abfragen (250 ms) mit requestAnimationFrame weiterschiebt
// und dafür gut 0,3 s hinter dem neuesten Punkt bleibt.
import { useEffect, useRef, useState } from "react";

export const PEGEL_HZ = 30;
const PUNKTE = 150;
/** Puffer hinter dem neuesten Punkt, damit der Lauf zwischen Abfragen nie stockt. */
const VERZUG = 10;
const MIN_DB = -60;

/** Glatte Kurve: quadratische Stücke durch die Mittelpunkte (wie ScopeView.Trace). */
export function glattePfad(punkte: ReadonlyArray<readonly [number, number]>): string {
  if (punkte.length === 0) return "";
  const f = (n: number) => Math.round(n * 10) / 10;
  let d = `M${f(punkte[0][0])},${f(punkte[0][1])}`;
  for (let i = 1; i < punkte.length - 1; i++) {
    const [cx, cy] = punkte[i];
    const [nx, ny] = punkte[i + 1];
    d += ` Q${f(cx)},${f(cy)} ${f((cx + nx) / 2)},${f((cy + ny) / 2)}`;
  }
  if (punkte.length > 1) {
    const [lx, ly] = punkte[punkte.length - 1];
    d += ` L${f(lx)},${f(ly)}`;
  }
  return d;
}

/** Welcher (gebrochene) Punkt steht gerade am rechten Rand? */
export function laufende(nr: number, empfangenMs: number, jetztMs: number): number {
  return Math.min(nr, nr - VERZUG + ((jetztMs - empfangenMs) * PEGEL_HZ) / 1000);
}

const B = 400;
const H = 100;
const RAND = 4;
const y = (db: number) => H - RAND - ((Math.max(MIN_DB, Math.min(0, db)) - MIN_DB) / -MIN_DB) * (H - 2 * RAND);

export function PegelVerlauf({ verlauf, nr, zielDb, label, fluessig = true }: {
  /** Älteste zuerst: [Eingang dB, Kopfhörer dB, Absenkung 0..1]. */
  verlauf: ReadonlyArray<readonly [number, number, number]>;
  nr: number;
  zielDb: number;
  label: string;
  /** Älterer Client ohne Verlauf (nur 4 Punkte/s): nicht weiterschieben. */
  fluessig?: boolean;
}) {
  const empfang = useRef({ nr, t: performance.now() });
  if (empfang.current.nr !== nr) empfang.current = { nr, t: performance.now() };
  const [jetzt, setJetzt] = useState(() => performance.now());
  useEffect(() => {
    if (!fluessig || window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
    let id = 0;
    const schritt = (t: number) => { setJetzt(t); id = requestAnimationFrame(schritt); };
    id = requestAnimationFrame(schritt);
    return () => cancelAnimationFrame(id);
  }, [fluessig]);

  const ende = fluessig ? laufende(nr, empfang.current.t, Math.max(jetzt, empfang.current.t)) : nr;
  // Index des rechten Randes im Feld (letzter Punkt = nr).
  const rechts = verlauf.length - 1 - (nr - ende);
  const sichtbar = fluessig ? PUNKTE - VERZUG : Math.max(2, verlauf.length);
  const x = (i: number) => ((i - (rechts - (sichtbar - 1))) * B) / (sichtbar - 1);
  const pts = (k: 0 | 1) => verlauf.map((p, i) => [x(i), y(p[k])] as const).filter(([px]) => px >= -B / 50 && px <= B + B / 50);
  const ein = pts(0);
  const aus = pts(1);
  const flaeche = (p: ReadonlyArray<readonly [number, number]>) =>
    p.length > 1 ? `${glattePfad(p)} L${p[p.length - 1][0]},${H} L${p[0][0]},${H} Z` : "";
  const zy = y(zielDb);
  return (
    <svg viewBox={`0 0 ${B} ${H}`} preserveAspectRatio="none" className="vt-verlauf__bild" role="img" aria-label={label}>
      <defs>
        <linearGradient id="vt-aus-strich" x1="0" x2="1" y1="0" y2="0">
          <stop offset="0" stopColor="#22d3ee" /><stop offset="0.6" stopColor="#818cf8" /><stop offset="1" stopColor="#c084fc" />
        </linearGradient>
        <linearGradient id="vt-aus-flaeche" x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stopColor="#22d3ee" stopOpacity="0.33" /><stop offset="1" stopColor="#c084fc" stopOpacity="0" />
        </linearGradient>
      </defs>
      {[-12, -24, -36, -48].map((g) => <line key={g} x1="0" x2={B} y1={y(g)} y2={y(g)} className="vt-verlauf__gitter" />)}
      {verlauf.map((p, i) => {
        const px = x(i);
        return p[2] > 0.02 && px >= 0 && px <= B
          ? <rect key={i} x={px} y={H - 5 * p[2] - 1} width={B / (sichtbar - 1) + 0.5} height={5 * p[2] + 1} className="vt-verlauf__duck" />
          : null;
      })}
      {ein.length > 1 && <path d={flaeche(ein)} className="vt-verlauf__ein" />}
      {aus.length > 1 && <path d={flaeche(aus)} fill="url(#vt-aus-flaeche)" stroke="none" />}
      {aus.length > 1 && <path d={glattePfad(aus)} className="vt-verlauf__glanz" />}
      {aus.length > 1 && <path d={glattePfad(aus)} className="vt-verlauf__aus" stroke="url(#vt-aus-strich)" />}
      <line x1="0" x2={B} y1={zy} y2={zy} className="vt-verlauf__ziel" />
    </svg>
  );
}
