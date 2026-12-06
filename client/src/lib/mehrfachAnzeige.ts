// Landeepisode (06.12.2026): liest aus einer gerenderten Landungsseite die
// Stellen, die der Gleichheitstest Mehrfachkontakt vergleicht. GESPIEGELT in
// die Webapp (scripts/anzeige-sync.mjs), damit beide Seiten dieselben Stellen
// lesen: client lib/landungsFaelle.test.tsx, webapp __tests__/landungsFaelle.test.tsx.
export function mehrfachAnzeige(c: ParentNode) {
  const text = (e: Element | null | undefined) => (e?.textContent ?? "FEHLT").replace(/\s+/g, " ").trim();
  return {
    kopf: text(c.querySelector(".lande-ablauf-kopf:not(.berichtigung-vermerk)")),
    zeilen: [...c.querySelectorAll(".lande-ablauf__tabelle tbody tr")].map((z) =>
      [...z.querySelectorAll("td")].map((d) => d.textContent).join(" | "),
    ),
    marken: [...c.querySelectorAll(".landing-flags .landing-flag")].map((e) => e.textContent ?? ""),
    sinkrate: text(c.querySelector(".landing-keyvals dd")),
    score_basis: text(c.querySelector(".sinkrate-score-tile")),
    // Zusatzzeilen der Teilnoten G-Kraft und Hopser (07.12.2026): gemessen und gewertet
    // muessen dort erklaert stehen, Kontakte = Aufsetzen + Hopser.
    zusatz: [...c.querySelectorAll(".landing-subscore__extra li")]
      .map((e) => text(e))
      .filter((z) => /X-Plane|Bodenkontakte/.test(z)),
    // Wert und Punkte der Kachel, die die Bodenkontakte nennt (Hopser-Teilnote):
    // Kopf, Marke und Teilnote muessen dieselbe Zahl Hopser zeigen.
    hopser: (() => {
      const k = [...c.querySelectorAll(".landing-subscore__extra li")]
        .find((e) => /Bodenkontakte/.test(e.textContent ?? ""))
        ?.closest(".landing-subscore");
      return k ? `${text(k.querySelector(".landing-subscore__value"))} · ${text(k.querySelector(".landing-subscore__points"))}` : "FEHLT";
    })(),
  };
}
