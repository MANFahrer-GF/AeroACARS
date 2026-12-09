// @vitest-environment-options {"url": "http://127.0.0.1:47848/"}
//
// Ablauf der Freischaltung am Sim-Tablet, nicht nur die Hilfsfunktionen:
// Start mit altem Token, 401 mit stiller Neuanmeldung, 401 ohne Erfolg.
import { describe, it, expect, vi, afterEach } from "vitest";
import { renderHook, waitFor, act } from "@testing-library/react";

const ipc = await import("./ipc");
const { useFernFreischaltung } = await import("./fernFreischaltung");

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

function token(t: string): Response {
  return new Response(JSON.stringify({ token: t }), { status: 200 });
}

describe("Freischaltung am Sim-Tablet", () => {
  it("holt beim Start trotz gespeichertem Token zuerst einen frischen", async () => {
    ipc.setRemoteToken("alt-vom-letzten-lauf");
    const f = vi.spyOn(globalThis, "fetch").mockResolvedValue(token("frisch"));
    const { result } = renderHook(() => useFernFreischaltung());
    expect(result.current.unlocked).toBe(false); // alter Token zählt nicht
    expect(result.current.bootstrapping).toBe(true);
    await waitFor(() => expect(result.current.unlocked).toBe(true));
    expect(f).toHaveBeenCalledWith("/api/sim-auth", { method: "POST" });
    expect(ipc.getRemoteToken()).toBe("frisch");
    expect(result.current.bootstrapping).toBe(false);
  });

  it("bleibt nach einem 401 freigeschaltet, wenn die stille Anmeldung klappt", async () => {
    vi.spyOn(globalThis, "fetch").mockResolvedValue(token("eins"));
    const { result } = renderHook(() => useFernFreischaltung());
    await waitFor(() => expect(result.current.unlocked).toBe(true));
    vi.spyOn(globalThis, "fetch").mockResolvedValue(token("zwei"));
    act(() => ipc.clearRemoteToken());
    await waitFor(() => expect(ipc.getRemoteToken()).toBe("zwei"));
    expect(result.current.unlocked).toBe(true);
  });

  it("zeigt die Warteseite, wenn die stille Anmeldung scheitert", async () => {
    vi.spyOn(globalThis, "fetch").mockResolvedValue(token("eins"));
    const { result } = renderHook(() => useFernFreischaltung());
    await waitFor(() => expect(result.current.unlocked).toBe(true));
    vi.spyOn(globalThis, "fetch").mockResolvedValue(new Response("{}", { status: 403 }));
    act(() => ipc.clearRemoteToken());
    await waitFor(() => expect(result.current.unlocked).toBe(false));
  });
});
