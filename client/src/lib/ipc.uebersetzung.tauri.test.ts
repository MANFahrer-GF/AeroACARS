// Nachprüfung 2, H2: Die Übersetzung der Unfall-Fehler greift auf dem echten
// Weg `invoke` → `rawInvoke` → Tauri, nicht nur als reine Funktion.
import { describe, it, expect, beforeAll, beforeEach, vi } from "vitest";
import i18next from "i18next";
import en from "../../../bundle/texte/en.json";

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

import { invoke, clearIpcCache } from "./ipc";

beforeAll(async () => {
  await i18next.init({ lng: "en", resources: { en: { common: en } }, defaultNS: "common", interpolation: { escapeValue: false } });
});
beforeEach(() => {
  tauriInvoke.mockReset();
  clearIpcCache();
});

describe("Unfall-Fehler über den Tauri-Weg", () => {
  it("ein Fehler mit Schlüssel kommt übersetzt beim Aufrufer an, Code bleibt", async () => {
    tauriInvoke.mockRejectedValue({
      code: "unfall_offen",
      message: "Flug 566 hat einen Absturz, sein Flugbericht ist noch offen. …",
      details: { schluessel: "unfall.fehler.pirep_offen", werte: { nr: "566" } },
    });
    await expect(invoke("flight_start", { bidId: 1 })).rejects.toMatchObject({
      code: "unfall_offen",
      message: "Flight 566 had an accident and its flight report is still open. Please resume this flight and file the accident.",
    });
  });

  it("ein Fehler ohne Schlüssel kommt unverändert an (dieselbe Instanz)", async () => {
    const roh = { code: "phpvms_error", message: "Server weg" };
    tauriInvoke.mockRejectedValue(roh);
    await expect(invoke("flight_start", { bidId: 1 })).rejects.toBe(roh);
  });
});
