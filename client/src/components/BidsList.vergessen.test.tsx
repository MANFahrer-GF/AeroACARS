// Vergessen-Wächter: Flug gebucht, Sim wach, nichts aufgezeichnet. Die Leiste
// sagt, was zu tun ist, und bietet „nicht aufzeichnen“. Ein älterer Client
// kennt den Befehl nicht — dann bleibt sie unsichtbar.
import { describe, it, expect, vi, beforeAll, beforeEach } from "vitest";
import { render, screen, fireEvent, waitFor } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock("../lib/ipc", async (orig) => ({
  ...(await orig<typeof import("../lib/ipc")>()),
  invoke: invokeMock,
}));

import { VergessenBanner } from "./BidsList";

beforeAll(async () => {
  await i18next.use(initReactI18next).init({
    lng: "de",
    resources: { de: { common: deCommon } },
    ns: ["common"],
    defaultNS: "common",
    interpolation: { escapeValue: false },
  });
});

beforeEach(() => {
  invokeMock.mockReset();
});

describe("VergessenBanner", () => {
  it("zeigt beim Rollen den Flug und den Ausweg", async () => {
    invokeMock.mockImplementation((cmd: string) =>
      cmd === "vergessen_waechter_status"
        ? Promise.resolve({ stufe: "rollt", flug: "GSG1234" })
        : Promise.resolve(null),
    );
    render(<VergessenBanner />);
    expect(await screen.findByText("Flug nicht gestartet")).toBeTruthy();
    expect(
      screen.getByText(
        "Du rollst, aber Flug GSG1234 wird nicht aufgezeichnet. Vor dem Abheben „Flug starten“ drücken, in der Luft geht es nicht mehr.",
      ),
    ).toBeTruthy();
  });

  it("nennt ohne eindeutigen Flug den gebuchten Flug allgemein", async () => {
    invokeMock.mockResolvedValue({ stufe: "triebwerke", flug: null });
    render(<VergessenBanner />);
    expect(
      await screen.findByText(
        "Die Triebwerke laufen, aber dein gebuchter Flug wird nicht aufgezeichnet. Jetzt „Flug starten“ drücken, solange du am Boden bist.",
      ),
    ).toBeTruthy();
  });

  it("schaltet mit einem Klick stumm", async () => {
    invokeMock.mockImplementation((cmd: string) =>
      cmd === "vergessen_waechter_status"
        ? Promise.resolve({ stufe: "triebwerke", flug: "GSG1" })
        : Promise.resolve(null),
    );
    render(<VergessenBanner />);
    fireEvent.click(await screen.findByRole("button", { name: "Diesen Flug nicht aufzeichnen" }));
    expect(invokeMock).toHaveBeenCalledWith("vergessen_waechter_stumm");
    await waitFor(() => expect(screen.queryByText("Flug nicht gestartet")).toBeNull());
  });

  it("bleibt bei nichts Anstehendem und bei älterem Client unsichtbar", async () => {
    invokeMock.mockResolvedValue(null);
    const { container, unmount } = render(<VergessenBanner />);
    await waitFor(() => expect(invokeMock).toHaveBeenCalled());
    expect(container.innerHTML).toBe("");
    unmount();

    invokeMock.mockReset();
    invokeMock.mockRejectedValue(new Error("command vergessen_waechter_status not found"));
    const zwei = render(<VergessenBanner />);
    await waitFor(() => expect(invokeMock).toHaveBeenCalled());
    expect(zwei.container.innerHTML).toBe("");
  });
});
