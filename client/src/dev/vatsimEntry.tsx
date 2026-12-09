// Vorschau der VATSIM-Seite mit Pilot Ears im echten Anwendungsrahmen,
// IPC durch vatsimFakeIpc.ts ersetzt (vite.vatsim.config.mjs).
// ?lang=en|it wechselt die Sprache, ?pe=aus|fehlt zeigt Pilot Ears gestoppt
// bzw. nicht installiert, ?seite=pilotears|einstellungen die anderen Seiten.
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import de from "../../../bundle/texte/de.json";
import en from "../../../bundle/texte/en.json";
import it from "../../../bundle/texte/it.json";
import "../App.css";
import { VatsimPanel } from "../components/VatsimPanel";
import { PilotEarsSeite } from "../components/PilotEarsSeite";
import { VatsimEinstellungen } from "../components/vatsim/VatsimEinstellungen";

const lng = new URLSearchParams(location.search).get("lang") ?? "de";
void i18n.use(initReactI18next).init({
  lng,
  resources: { de: { common: de }, en: { common: en }, it: { common: it } },
  ns: ["common"],
  defaultNS: "common",
  interpolation: { escapeValue: false },
});
const seite = new URLSearchParams(location.search).get("seite");
document.documentElement.dataset.theme = new URLSearchParams(location.search).get("theme") ?? "dark";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <div className="shell" data-nav="wide">
      <aside className="nav" />
      <main className="app">
        {seite === "pilotears" ? <PilotEarsSeite /> : seite === "einstellungen" ? <section className="settings"><VatsimEinstellungen /></section> : <VatsimPanel />}
      </main>
    </div>
  </StrictMode>,
);
