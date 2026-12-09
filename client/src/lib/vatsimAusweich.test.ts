// R15 Ausweichziel wie im Handoff-Plugin (ControllerRankingModel.cs: Zieländerung
// nach dem Abheben → bestätigen/verwerfen; am Boden vor dem Start kein Ausweichen).
import { describe, expect, it } from "vitest";
import { AUSWEICH_LEER, ausweichSchritt } from "./vatsimNetz";

describe("ausweichSchritt", () => {
  it("fragt nur nach dem Abheben und nur bei echter Änderung", () => {
    let a = ausweichSchritt(AUSWEICH_LEER, "EPWA", false, "EPWA");
    expect(a).toEqual({ letztes: "EPWA", offen: null, bestaetigt: null });
    // Am Boden umgeplant: neuer Plan, keine Rückfrage.
    a = ausweichSchritt(a, "EPKK", false, "EPWA");
    expect(a.offen).toBeNull();
    // In der Luft, gleiches Ziel wie zuletzt gesehen: nichts.
    a = ausweichSchritt(a, "EPKK", true, "EPWA");
    expect(a.offen).toBeNull();
    // In der Luft geändert: Rückfrage.
    a = ausweichSchritt(a, " epra ", true, "EPWA");
    expect(a.offen).toBe("EPRA");
    // Bleibt offen, solange der Feed das neue Ziel zeigt.
    expect(ausweichSchritt(a, "EPRA", true, "EPWA").offen).toBe("EPRA");
    // Zurück aufs geplante Ziel: nichts mehr offen.
    expect(ausweichSchritt(a, "EPWA", true, "EPWA")).toEqual({ letztes: "EPWA", offen: null, bestaetigt: null });
    // Leerer Feed-Wert ändert nichts.
    expect(ausweichSchritt(a, null, true, "EPWA")).toBe(a);
  });
  it("ein bestätigtes Ziel löst keine neue Rückfrage aus, das geplante hebt es auf", () => {
    const a = { letztes: "EPWA", offen: null, bestaetigt: "EPRA" };
    expect(ausweichSchritt(a, "EPRA", true, "EPWA")).toEqual({ letztes: "EPRA", offen: null, bestaetigt: "EPRA" });
    expect(ausweichSchritt(a, "EPWA", true, "EPWA").bestaetigt).toBeNull();
  });
});
