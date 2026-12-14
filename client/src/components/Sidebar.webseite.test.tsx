// Thomas 14.12.2026: Symbol „Webseite“ öffnet das Cockpit der GSG-Webseite.
import { describe, it, expect, beforeAll, vi } from "vitest";
import { render, screen, fireEvent } from "@testing-library/react";
import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import deCommon from "../../../bundle/texte/de.json";

const geoeffnet = vi.fn((_url: string) => Promise.resolve());
vi.mock("../lib/ipc", async (orig) => ({
  ...(await orig<typeof import("../lib/ipc")>()),
  openExternal: (url: string) => geoeffnet(url),
}));

import { Sidebar, webseiteCockpit } from "./Sidebar";

beforeAll(async () => {
  await i18next.use(initReactI18next).init({
    lng: "de",
    resources: { de: { common: deCommon } },
    ns: ["common"],
    defaultNS: "common",
    interpolation: { escapeValue: false },
  });
});

function nav(webseiteUrl?: string) {
  return render(
    <Sidebar
      tab="flug"
      setTab={vi.fn()}
      collapsed={false}
      onToggleCollapsed={vi.fn()}
      cpdlcEnabled={false}
      cpdlcPendingCount={0}
      onCpdlcOpen={vi.fn()}
      chatAn={false}
      chatUngelesen={0}
      onChatOpen={vi.fn()}
      unreadNews={0}
      hasActiveFlight={false}
      phpvmsConnected
      simConnected
      simConnecting={false}
      simLabel="MSFS"
      webseiteUrl={webseiteUrl}
    />,
  );
}

describe("Webseiten-Symbol", () => {
  it("Cockpit-Adresse aus der Anmeldung", () => {
    expect(webseiteCockpit("https://german-sky-group.eu")).toBe("https://german-sky-group.eu/dashboard");
    expect(webseiteCockpit("https://german-sky-group.eu/ ")).toBe("https://german-sky-group.eu/dashboard");
    expect(webseiteCockpit("")).toBeUndefined();
    expect(webseiteCockpit(undefined)).toBeUndefined();
    expect(webseiteCockpit("javascript:alert(1)")).toBeUndefined();
  });

  it("öffnet beim Klick das Cockpit", () => {
    nav("https://german-sky-group.eu/dashboard");
    fireEvent.click(screen.getByRole("button", { name: deCommon.nav.webseite }));
    expect(geoeffnet).toHaveBeenCalledWith("https://german-sky-group.eu/dashboard");
  });

  it("fehlt ohne Anmeldung", () => {
    nav(undefined);
    expect(screen.queryByRole("button", { name: deCommon.nav.webseite })).toBeNull();
  });
});
