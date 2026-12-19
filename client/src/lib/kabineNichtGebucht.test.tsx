import { describe, it, expect, vi, beforeEach } from "vitest";
import { renderHook, waitFor } from "@testing-library/react";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));
vi.mock("./ipc", async (orig) => ({
  ...(await orig<typeof import("./ipc")>()),
  invoke: invokeMock,
}));

import { useKabineNichtGebucht } from "./kabineNichtGebucht";

function zustand(nicht_freigeschaltet: boolean) {
  invokeMock.mockImplementation((cmd: string) =>
    cmd === "kabinen_zustand"
      ? Promise.resolve({ beta: false, kontingent_erschoepft: false, flug_aus: false, nicht_freigeschaltet })
      : Promise.resolve(null));
}

beforeEach(() => invokeMock.mockReset());

// Thomas 19.12.2026: Hat die Airline die Kabine nicht gebucht, verschwindet der
// Kabinen-Reiter (App.tsx gibt `kabineAn && !nichtGebucht` an die Sidebar).
describe("useKabineNichtGebucht", () => {
  it("Partner ohne Freigabe: nicht gebucht", async () => {
    zustand(true);
    const { result } = renderHook(() => useKabineNichtGebucht({ id: 1 }, true));
    await waitFor(() => expect(result.current).toBe(true));
  });

  it("Gegenprobe: gebucht bleibt false", async () => {
    zustand(false);
    const { result } = renderHook(() => useKabineNichtGebucht({ id: 1 }, true));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("kabinen_zustand"));
    expect(result.current).toBe(false);
  });

  it("ohne Sitzung wird nichts gefragt; Airline-Wechsel liest neu", async () => {
    zustand(true);
    const { result, rerender } = renderHook(({ s }) => useKabineNichtGebucht(s, true), { initialProps: { s: null as unknown } });
    expect(invokeMock).not.toHaveBeenCalled();
    rerender({ s: { id: 1 } });
    await waitFor(() => expect(result.current).toBe(true));
    zustand(false);
    rerender({ s: { id: 2 } });
    await waitFor(() => expect(result.current).toBe(false));
    expect(invokeMock).toHaveBeenCalledTimes(2);
  });

  it("aufgefrischte Sitzung: Reiter blitzt nicht kurz wieder auf", async () => {
    zustand(true);
    const { result, rerender } = renderHook(({ s }) => useKabineNichtGebucht(s, true), { initialProps: { s: { id: 1 } as unknown } });
    await waitFor(() => expect(result.current).toBe(true));
    // Zweite Antwort kommt erst spaeter: bis dahin bleibt der alte Wert.
    let loesen: (v: unknown) => void = () => {};
    const spaet = new Promise((res) => { loesen = res; });
    invokeMock.mockImplementation(() => spaet);
    rerender({ s: { id: 1 } });
    await waitFor(() => expect(invokeMock).toHaveBeenCalledTimes(2));
    expect(result.current).toBe(true);
    loesen({ beta: false, kontingent_erschoepft: false, flug_aus: false, nicht_freigeschaltet: true });
    await spaet;
    expect(result.current).toBe(true);
  });
});
