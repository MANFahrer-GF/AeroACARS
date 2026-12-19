// Mehr-Airline (Prüfung 19.12., H3): Das Signal `airline-gewechselt` gilt dem
// jeweils anderen Fenster. Das auslösende Fenster lädt selbst — reagierte es
// auch auf das Signal, baute es den Assistenten mitten in der Anmeldung neu
// auf und verlöre den Anmeldeschritt.
import { describe, it, expect, vi } from "vitest";

const tauriInvoke = vi.hoisted(() => {
  (globalThis as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  if (typeof window !== "undefined") {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  }
  return vi.fn();
});
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...a: unknown[]) => tauriInvoke(...a),
}));

import { invoke, eigenerAirlineWechselKuerzlich } from "./ipc";

describe("eigener Airline-Wechsel", () => {
  it("gilt während und kurz nach profil_wechseln/phpvms_login, nicht bei anderen Befehlen", async () => {
    expect(eigenerAirlineWechselKuerzlich()).toBe(false);
    tauriInvoke.mockResolvedValue(null);
    await invoke("app_info");
    expect(eigenerAirlineWechselKuerzlich()).toBe(false);

    let fertig: (v: unknown) => void = () => undefined;
    tauriInvoke.mockReturnValueOnce(new Promise((r) => (fertig = r)));
    const laeuft = invoke("phpvms_login", { url: "", apiKey: "x", airline: "chg" });
    // Das Signal des Kerns kommt, bevor der Befehl zurückkehrt.
    expect(eigenerAirlineWechselKuerzlich(Date.now() + 60_000)).toBe(true);
    fertig({ profile: {}, base_url: "" });
    await laeuft;
    expect(eigenerAirlineWechselKuerzlich()).toBe(true);
    expect(eigenerAirlineWechselKuerzlich(Date.now() + 60_000)).toBe(false);

    // Auch ein abgelehnter Wechsel endet sauber.
    tauriInvoke.mockRejectedValueOnce({ code: "flight_active", message: "" });
    await expect(invoke("profil_wechseln", { airline: "gsg" })).rejects.toBeTruthy();
    expect(eigenerAirlineWechselKuerzlich(Date.now() + 60_000)).toBe(false);
  });
});
