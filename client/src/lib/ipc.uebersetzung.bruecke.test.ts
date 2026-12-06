// Nachprüfung 2, H2: Die Übersetzung der Unfall-Fehler greift auch über die
// LAN-Brücke — einzeln (HTTP 422) und im Bündel (`/api/cmd-batch`). Die
// Brücke schickt `details` mit (router.rs).
import { describe, it, expect, beforeAll, beforeEach, vi } from "vitest";
import i18next from "i18next";
import it_ from "../../../bundle/texte/it.json";

const fetchMock = vi.fn();
(globalThis as unknown as { fetch: unknown }).fetch = fetchMock;
localStorage.setItem("aeroacars.remote.token", "test-token");

const { invoke, _buendelungZuruecksetzen } = await import("./ipc");

const UNFALL = {
  code: "unfall_offen",
  message: "Dieser Flug hat einen Absturz. …",
  details: { schluessel: "unfall.fehler.sperre", werte: {} },
};
const ITALIENISCH = "Questo volo ha avuto un incidente. Non può essere scartato né proseguito – invia l'incidente.";

function antwort(status: number, koerper: unknown) {
  return { status, ok: status === 200, json: async () => koerper, text: async () => JSON.stringify(koerper) };
}

beforeAll(async () => {
  await i18next.init({ lng: "it", resources: { it: { common: it_ } }, defaultNS: "common", interpolation: { escapeValue: false } });
});
beforeEach(() => {
  fetchMock.mockReset();
  _buendelungZuruecksetzen();
});

describe("Unfall-Fehler über die LAN-Brücke", () => {
  it("im Bündel: der Unfall-Fehler kommt übersetzt, der Nachbar bekommt sein Ergebnis", async () => {
    fetchMock.mockResolvedValue(antwort(200, [
      { status: 422, error: UNFALL },
      { status: 200, value: [1, 2, 3] },
    ]));
    const [a, b] = await Promise.allSettled([invoke("airport_get", { icao: "EPWA" }), invoke("landing_list")]);
    expect(fetchMock.mock.calls[0][0]).toBe("/api/cmd-batch");
    expect(a).toMatchObject({ status: "rejected", reason: { code: "unfall_offen", message: ITALIENISCH } });
    expect(b).toEqual({ status: "fulfilled", value: [1, 2, 3] });
  });

  it("einzeln: HTTP 422 mit details kommt übersetzt", async () => {
    fetchMock.mockImplementation(async (url: string) =>
      url === "/api/cmd-batch" ? antwort(404, {}) : antwort(422, UNFALL),
    );
    await expect(invoke("flight_discard")).rejects.toMatchObject({ code: "unfall_offen", message: ITALIENISCH });
  });
});
