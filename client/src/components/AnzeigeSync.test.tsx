// Die Anzeige darf nicht wieder auseinanderlaufen.
//
// Dieselbe Landebahn-Grafik lief zweimal: einmal im Pilot-Client, einmal
// in der Webapp. Am 23.08.2026 gemessen unterschieden sie sich in **1066
// von 1743 Zeilen**. Die Webapp-Fassung kannte die halbe v1.7.0-Anzeige
// nicht — keine Queransicht, kein Spurband, keine Ereignisliste — und
// nichts hat es gemeldet: Beide Fassungen kompilierten, beide Testläufe
// waren grün, beide Seiten sahen für sich plausibel aus.
//
// Genau das ist das Tückische an dieser Fehlerklasse. Sie fällt nicht auf,
// wenn man eine Seite ansieht, sondern erst, wenn jemand dieselbe Landung
// an beiden Stellen aufruft und sich fragt, welche der beiden Grafiken
// jetzt stimmt.
//
// Der Abgleich läuft über `scripts/anzeige-sync.mjs`. Dieser Test ruft ihn
// bei jedem Lauf auf.

import { describe, it, expect } from "vitest";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
// eslint-disable-next-line @typescript-eslint/ban-ts-comment
// @ts-expect-error — reines JS-Werkzeug ohne Typen, bewusst.
import {
  unbekannteSchalter,
  vergleiche,
  fehlendeSchluessel,
  DATEIEN,
  AUSNAHMEN,
  GETRENNT_3_0,
  WEBAPP,
} from "../../../scripts/anzeige-sync.mjs";

describe("Anzeige Client ↔ Webapp", () => {
  it("zeigt beidseitig dieselbe Grafik", () => {
    if (!existsSync(WEBAPP)) {
      // In einer CI ohne das Webapp-Repo lässt sich nichts vergleichen.
      // Der Test meldet das und geht durch — er täuscht keinen Abgleich
      // vor, den er nicht geführt hat.
      console.warn(
        `[Anzeige-Sync] Webapp nicht gefunden (${WEBAPP}) — nicht verglichen.`,
      );
      return;
    }
    const { drift } = vergleiche() as {
      drift: Array<{ rel: string; grund: string }>;
    };
    expect(
      drift.map((d) => `${d.rel}: ${d.grund}`),
      "Die Anzeige ist auseinandergelaufen. Abgleich:\n" +
        "  node scripts/anzeige-sync.mjs --schreiben",
    ).toEqual([]);
  });

  /**
   * Gleiche Datei ist nicht gleiche Anzeige.
   *
   * Am 24.08.2026 waren alle sieben Dateien byteweise identisch — und in
   * der Webapp fehlten **46 von 108** Beschriftungen des
   * `runway_v2`-Blocks. `t()` fällt bei einem fehlenden Schlüssel
   * stillschweigend auf seinen `defaultValue` zurück, und der ist im
   * Quelltext deutsch. Ein englischsprachiger Pilot las in der
   * Landeanalyse „AUSROLLEN ENDE" neben „ROLLOUT".
   *
   * Der Datei-Abgleich darüber konnte das nicht sehen: Sprachdateien
   * stehen nicht in seiner Liste und dürfen es nicht — beide Repos führen
   * eigene Texte ausserhalb der Grafik. Geprüft wird die Schnittmenge,
   * die die Grafik wirklich anfasst.
   */
  it("hat beidseitig jede Beschriftung, die die Grafik benutzt", () => {
    const luecken = fehlendeSchluessel() as Array<{
      seite: string;
      sprache: string;
      schluessel: string;
    }>;
    expect(
      luecken.map((l) => `${l.seite}/${l.sprache}: ${l.schluessel}`),
      "Ein fehlender Schlüssel wird nicht gemeldet — die Zeile erscheint " +
        "still in der Vorgabesprache (Deutsch). Abgleich:\n" +
        "  node scripts/anzeige-sync.mjs --schreiben",
    ).toEqual([]);
  });

  it("deckt den ganzen Abhängigkeitsbaum der Grafik ab", () => {
    // Eine Datei, die die Grafik braucht, aber nicht in der Liste steht,
    // wird stillschweigend nicht abgeglichen — und das ist derselbe
    // Zustand wie vorher, nur mit einem grünen Test daneben.
    //
    // Deshalb wird der Baum hier nachgerechnet statt geglaubt: Jeder
    // relative Import einer gelisteten Datei muss selbst gelistet sein.
    const liste = DATEIEN as string[];
    // 3.0: je Seite eigene Dateien (GETRENNT_3_0) gibt es auf beiden Seiten —
    // ausser denen mit `beidseitig: false`, die nur der Client hat.
    const getrennt = GETRENNT_3_0 as Record<string, { beidseitig: boolean; grund: string }>;
    const ohneEndung = (p: string) => p.replace(/\.tsx?$/, "");
    const readFileSync = (p: string) =>
      // eslint-disable-next-line @typescript-eslint/no-require-imports
      (require("node:fs") as typeof import("node:fs")).readFileSync(p, "utf-8");

    const fehlend: string[] = [];
    for (const rel of liste) {
      const quelle = readFileSync(resolve(__dirname, "..", rel));
      for (const m of quelle.matchAll(/from\s+"(\.[^"]+)"/g)) {
        const ziel = resolve(resolve(__dirname, "..", rel), "..", m[1]);
        // Auf welchen Listeneintrag zeigt der Import?
        const passt = liste.some((k) =>
          resolve(__dirname, "..", k).replace(/\.tsx?$/, "") ===
          ziel.replace(/\.tsx?$/, ""),
        );
        const erlaubt = Object.keys(AUSNAHMEN as Record<string, string>).includes(
          m[1],
        );
        const eigen = Object.entries(getrennt).find(
          ([k]) => ohneEndung(resolve(__dirname, "..", k)) === ohneEndung(ziel),
        );
        if (eigen && !eigen[1].beidseitig) {
          fehlend.push(`${rel} → ${m[1]} (gibt es nur im Client)`);
        } else if (!passt && !erlaubt && !eigen) fehlend.push(`${rel} → ${m[1]}`);
      }
    }
    expect(
      fehlend,
      "Diese Importe gehören zur Grafik, werden aber nicht abgeglichen.\n" +
        "Entweder in DATEIEN aufnehmen — oder im Kopf von anzeige-sync.mjs\n" +
        "begründen, warum sie repo-eigen bleiben (wie das Glossar-Modal).",
    ).toEqual([]);
  });
});

// 06.12.2026: `--webapp <pfad>` wurde still übergangen, `--schreiben` schrieb
// dann in den Haupt-Checkout. Unbekannte Angaben werden jetzt abgelehnt.
describe("Abgleich-Skript: Schalter", () => {
  it("nur --schreiben ist erlaubt, alles andere wird gemeldet", () => {
    expect(unbekannteSchalter([])).toEqual([]);
    expect(unbekannteSchalter(["--schreiben"])).toEqual([]);
    expect(unbekannteSchalter(["--schreiben", "--webapp", "/x/webapp/src"])).toEqual(["--webapp", "/x/webapp/src"]);
  });
});

