import { describe, it, expect, vi, beforeEach } from "vitest";
import { renderHook, waitFor } from "@testing-library/react";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));
vi.mock("./ipc", async (orig) => ({
  ...(await orig<typeof import("./ipc")>()),
  invoke: invokeMock,
}));

import { useCrewStoryMoeglich } from "./crewStoryMoeglich";

function lage(aktiv: string, status: number) {
  invokeMock.mockImplementation((cmd: string) =>
    Promise.resolve(
      cmd === "paket_info" ? { faehigkeiten: ["airlines-1"] }
      : cmd === "airlines_liste" ? ["gsg", "chg"].map((kennung) => ({ kennung, aktiv: kennung === aktiv }))
      : cmd === "modul_api" ? { status, daten: null } : null));
}
const gefragt = () => invokeMock.mock.calls.filter((c) => c[0] === "modul_api").length;

function mitschreiben(sitzung: string) {
  const werte: boolean[] = [];
  const h = renderHook(({ s }) => {
    const ja = useCrewStoryMoeglich(s);
    werte.push(ja);
    return ja;
  }, { initialProps: { s: sitzung } });
  return { ...h, werte };
}

beforeEach(() => invokeMock.mockReset());

describe("useCrewStoryMoeglich", () => {
  it("Partner ohne passendes Begleitmodul: der Knopf erscheint auch nicht kurz", async () => {
    lage("chg", 404);
    const { werte } = mitschreiben("https://alt");
    await waitFor(() => expect(gefragt()).toBe(1));
    await new Promise((r) => setTimeout(r, 20));
    expect(werte).not.toContain(true);
  });

  it("Partner mit passendem Begleitmodul: bestätigt, danach ohne neue Frage", async () => {
    lage("chg", 422);
    const { result, unmount } = mitschreiben("https://neu");
    await waitFor(() => expect(result.current).toBe(true));
    unmount();
    const zweites = mitschreiben("https://neu");
    await waitFor(() => expect(zweites.result.current).toBe(true));
    expect(gefragt()).toBe(1);
  });

  it("GSG: möglich ohne Frage; der Wechsel zu einem Partner ohne Modul nimmt den Knopf weg", async () => {
    lage("gsg", 404);
    const { result, rerender } = mitschreiben("https://gsg");
    await waitFor(() => expect(result.current).toBe(true));
    expect(gefragt()).toBe(0);
    lage("chg", 404);
    rerender({ s: "https://alt2" });
    await waitFor(() => expect(result.current).toBe(false));
  });
});
