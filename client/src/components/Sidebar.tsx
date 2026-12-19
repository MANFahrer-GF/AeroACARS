/**
 * Seitenleiste — ersetzt die horizontale Tab-Leiste (Redesign Stufe D).
 *
 * Gründe für den Wechsel:
 *   - Die alte `.tabs` war `display:flex` OHNE `flex-wrap` und OHNE
 *     `overflow-x`. Bei zehn Einträgen und 80 Zeichen deutscher
 *     Beschriftung passte das im 900-px-Minimum gerade so — ohne Reserve
 *     und ohne definiertes Verhalten beim Überlauf.
 *   - Die App war auf 1200 px gedeckelt; darüber entstanden tote Ränder.
 *     Mit der Seitenleiste darf der Inhalt mitwachsen.
 *   - Die drei Statusanzeigen (phpVMS, Simulator, Aufzeichnung) lagen in
 *     der Kopfzeile und konkurrierten dort mit dem Flugtitel.
 *
 * Einklappbar auf eine reine Symbolleiste (216 px ↔ 60 px), Zustand wird
 * gemerkt. Sämtliche Texte, Bedingungen und Zähler sind unverändert aus
 * App.tsx übernommen.
 */

import { type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { isTauri, istSimTablet, openExternal } from "../lib/ipc";

/** Alle Hauptreiter — eine Liste, aus der auch der Typ entsteht, damit
 *  `reiterAusSeite` keinen neuen Reiter lautlos verwirft. */
const REITER = [
  "flug", "map", "cpdlc", "vatsim", "pilotears", "chat", "logbook", "landing", "bilder", "telemetrie",
  "notizblock", "kabine", "news", "log", "settings", "hilfe", "about", "devpreview",
] as const;

export type Tab = (typeof REITER)[number];

/** Reiter, der fehlt (Fähigkeit nicht gemeldet), fällt auf „Flug“ zurück statt eine leere Seite zu zeigen. */
/** Cockpit der VA-Webseite (phpVMS `/dashboard`) aus der Adresse der Anmeldung. */
export function webseiteCockpit(baseUrl: string | null | undefined): string | undefined {
  const basis = (baseUrl ?? "").trim().replace(/\/+$/, "");
  return /^https?:\/\//i.test(basis) ? `${basis}/dashboard` : undefined;
}

export function erlaubterReiter(tab: Tab, bilderAn: boolean, vatsimAn = false, pilotearsAn = vatsimAn): Tab {
  if (tab === "bilder" && !bilderAn) return "flug";
  if (tab === "vatsim" && !vatsimAn) return "flug";
  if (tab === "pilotears" && !pilotearsAn) return "flug";
  return tab;
}

/**
 * Seitenname von außen (StreamDeck-Ereignis `deck-seite`) → Reiter.
 *
 * Die Gegenstellen kennen noch die alten Reiter „cockpit“ und „briefing“
 * (`DECK_SEITEN` in panel_server.rs, Tasten im StreamDeck-Plugin) — beide
 * landen jetzt auf „Flug“. Unbekanntes wird verworfen statt als Reiter
 * gesetzt, sonst stünde der Pilot vor einer leeren Seite.
 */
export function reiterAusSeite(seite: unknown): Tab | null {
  if (seite === "cockpit" || seite === "briefing") return "flug";
  if (seite === "bordbuch") return "logbook"; // eigener Reiter bis 10.11.2026, jetzt im Logbuch
  return (REITER as readonly unknown[]).includes(seite) ? (seite as Tab) : null;
}

const STORAGE_KEY = "aeroacars.nav.collapsed";

export function getInitialCollapsed(): boolean {
  // Im Sim-Tablet ist der Platz knapp: dort startet die Leiste immer
  // eingeklappt (Thomas, Test 09.12.2026); aufklappen geht weiterhin.
  if (istSimTablet()) return true;
  try {
    return localStorage.getItem(STORAGE_KEY) === "1";
  } catch {
    return false;
  }
}

/* ---------------------------------------------------------------- Symbole */
/* Bewusst als Inline-SVG statt Emoji: Emoji rendern unter Windows und macOS
   unterschiedlich, lassen sich nicht einfärben und werden vom Screenreader
   vorgelesen. Strichstärke 1.6, currentColor. */

const I = {
  kabine: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M4 10v4a1 1 0 0 0 1 1h2l5 4V5L7 9H5a1 1 0 0 0-1 1z" /><path d="M16 9a4 4 0 0 1 0 6M18.5 6.5a7.5 7.5 0 0 1 0 11" />
    </svg>
  ),
  notizblock: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M4 20h4L19 9a2.1 2.1 0 0 0-3-3L5 17v3z" /><path d="M14 8l3 3" />
    </svg>
  ),
  telemetrie: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M3 20h18" /><path d="M3 15l4-5 4 3 4-7 6 8" />
    </svg>
  ),
  chat: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M21 11.5a8.4 8.4 0 0 1-9 8.4 9.6 9.6 0 0 1-3.5-.7L3 21l1.9-4.6A8.2 8.2 0 0 1 3.6 11.5a8.4 8.4 0 0 1 9-8.4 8.4 8.4 0 0 1 8.4 8.4z" />
    </svg>
  ),
  /* Flugzeug im Umriss: ein Reiter für Briefing und Cockpit. */
  flug: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M21 16v-2l-8-5V3.5a1.5 1.5 0 0 0-3 0V9l-8 5v2l8-2.5V19l-2 1.5V22l3.5-1 3.5 1v-1.5L13 19v-5.5z" />
    </svg>
  ),
  map: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="m9 4-6 3v13l6-3 6 3 6-3V4l-6 3-6-3z" /><path d="M9 4v13M15 7v13" />
    </svg>
  ),
  vatsim: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M12 13v8" /><path d="M8.5 9.5a5 5 0 0 1 7 0" /><path d="M5.5 6.5a9 9 0 0 1 13 0" /><circle cx="12" cy="12.5" r="1.2" />
    </svg>
  ),
  pilotears: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M4 15v-3a8 8 0 0 1 16 0v3" /><rect x="3" y="14" width="4" height="6" rx="1.5" /><rect x="17" y="14" width="4" height="6" rx="1.5" />
    </svg>
  ),
  cpdlc: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M4 5h16v11H8l-4 4V5z" /><path d="M8 9h8M8 12.5h5" />
    </svg>
  ),
  logbook: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M5 4.5A1.5 1.5 0 0 1 6.5 3H19v18H6.5A1.5 1.5 0 0 1 5 19.5v-15z" /><path d="M5 17h14M9 7h6" />
    </svg>
  ),
  landing: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M3 20h18" /><path d="M5 16.5 19.5 12a1.6 1.6 0 0 0-1-3L15 10 9 5 6.5 5.8 10 11l-4 1.3-2.5-1.8-1.3.5L5 16.5z" />
    </svg>
  ),
  bilder: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M4 8h3l2-3h6l2 3h3v11H4z" /><circle cx="12" cy="13" r="3.5" />
    </svg>
  ),
  news: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M3 6h13v12H3z" /><path d="M16 10h3l2 3v5h-5M6 10h7M6 13.5h5" />
    </svg>
  ),
  webseite: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="12" cy="12" r="9" /><path d="M3 12h18M12 3c2.5 2.7 3.8 5.7 3.8 9s-1.3 6.3-3.8 9c-2.5-2.7-3.8-5.7-3.8-9S9.5 5.7 12 3z" />
    </svg>
  ),
  log: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M4 4h16v16H4z" /><path d="M7.5 9h9M7.5 12h9M7.5 15h5" />
    </svg>
  ),
  settings: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1A1.7 1.7 0 0 0 9 19.4a1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1A1.7 1.7 0 0 0 4.6 9a1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.9V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" />
    </svg>
  ),
  /* Rettungsring: Hilfe anfordern. */
  hilfe: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="12" cy="12" r="9" /><circle cx="12" cy="12" r="4" /><path d="m5.6 5.6 3.6 3.6M14.8 14.8l3.6 3.6M18.4 5.6l-3.6 3.6M9.2 14.8l-3.6 3.6" />
    </svg>
  ),
  about: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <circle cx="12" cy="12" r="9" /><path d="M12 11v5M12 8h.01" />
    </svg>
  ),
  dev: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M9 3h6M10 3v6.5L5.5 18A2 2 0 0 0 7.2 21h9.6a2 2 0 0 0 1.7-3L14 9.5V3" />
    </svg>
  ),
  collapse: (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
      <path d="M4 5h16v14H4z" /><path d="M10 5v14" />
    </svg>
  ),
  plane: (
    <svg viewBox="0 0 24 24" fill="currentColor">
      <path d="M21 16v-2l-8-5V3.5a1.5 1.5 0 0 0-3 0V9l-8 5v2l8-2.5V19l-2 1.5V22l3.5-1 3.5 1v-1.5L13 19v-5.5z" />
    </svg>
  ),
};

/* ------------------------------------------------------------------ Zeile */

function Item({
  icon,
  label,
  active,
  badge,
  badgeLabel,
  dot,
  title,
  onClick,
}: {
  icon: ReactNode;
  label: string;
  active: boolean;
  badge?: ReactNode;
  badgeLabel?: string;
  dot?: boolean;
  title?: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className={`navitem ${active ? "navitem--active" : ""}`}
      aria-current={active ? "page" : undefined}
      title={title ?? label}
      onClick={onClick}
    >
      <span className="navitem__icon" aria-hidden="true">
        {icon}
      </span>
      <span className="navitem__label">{label}</span>
      {badge != null && (
        <span className="navitem__badge" aria-label={badgeLabel}>
          {badge}
        </span>
      )}
      {dot && <span className="navitem__dot" aria-hidden="true" />}
    </button>
  );
}

/* --------------------------------------------------------------- Sidebar */

export function Sidebar({
  tab,
  setTab,
  collapsed,
  onToggleCollapsed,
  cpdlcEnabled,
  cpdlcPendingCount,
  onCpdlcOpen,
  chatAn,
  chatUngelesen,
  onChatOpen,
  kabineAn,
  bilderAn,
  vatsimAn,
  pilotearsAn = vatsimAn,
  unreadNews,
  webseiteUrl,
  hasActiveFlight,
  phpvmsConnected,
  simConnected,
  simConnecting,
  simLabel,
  recording,
  updateButton,
}: {
  tab: Tab;
  setTab: (t: Tab) => void;
  collapsed: boolean;
  onToggleCollapsed: () => void;
  cpdlcEnabled: boolean;
  cpdlcPendingCount: number;
  onCpdlcOpen: () => void;
  chatAn: boolean;
  chatUngelesen: number;
  onChatOpen: () => void;
  /** Kabinenansagen (Beta) eingeschaltet: Reiter „Kabine“ zeigen. */
  kabineAn?: boolean;
  /** Fähigkeit `bilder-1` gemeldet (P-11.33): sonst bleibt der Reiter „Bilder“ weg. */
  bilderAn?: boolean;
  /** Fähigkeit `vatsim-1` und Windows-Host (vPilot): sonst kein Reiter „VATSIM“. */
  vatsimAn?: boolean;
  /** Wie `vatsimAn`, aber für den Reiter „Pilot Ears“ (je Programm ausblendbar). */
  pilotearsAn?: boolean;
  unreadNews: number;
  /** Adresse der Webseite der VA (aus der Anmeldung); ohne Anmeldung kein Symbol. */
  webseiteUrl?: string;
  hasActiveFlight: boolean;
  phpvmsConnected: boolean;
  simConnected: boolean;
  simConnecting: boolean;
  simLabel: string;
  recording?: ReactNode;
  updateButton?: ReactNode;
}) {
  const { t } = useTranslation();

  return (
    <nav className="nav" aria-label={t("app.name")}>
      <div className="nav__brand">
        <span className="nav__mark" aria-hidden="true">
          {I.plane}
        </span>
        <span className="nav__wordmark">
          <span className="nav__name">{t("app.name")}</span>
          <span className="nav__tagline">{t("app.tagline")}</span>
        </span>
      </div>

      <div className="nav__list">
        {/* „Flug“ vereint seit 3.0 Briefing und Cockpit (Thomas: „Der
            Briefing-Tab ist nur fürs Briefing da und danach total
            wertlos“). Ohne Flug zeigt er das Briefing, mit Flug das
            Cockpit — siehe FlugView. Steht zuerst, weil eine Sitzung dort
            beginnt; ist auch der Startreiter (App.tsx). */}
        <Item
          icon={I.flug}
          label={t("tabs.flug")}
          active={tab === "flug"}
          dot={hasActiveFlight}
          onClick={() => setTab("flug")}
        />
        <Item icon={I.map} label={t("tabs.map")} active={tab === "map"} onClick={() => setTab("map")} />
        {cpdlcEnabled && (
          <Item
            icon={I.cpdlc}
            label={t("tabs.cpdlc")}
            active={tab === "cpdlc"}
            badge={
              cpdlcPendingCount > 0 ? (cpdlcPendingCount > 9 ? "9+" : cpdlcPendingCount) : undefined
            }
            badgeLabel={t("cpdlc.badge_pending", { count: cpdlcPendingCount })}
            onClick={onCpdlcOpen}
          />
        )}
        {vatsimAn && (
          <Item icon={I.vatsim} label={t("tabs.vatsim")} active={tab === "vatsim"} onClick={() => setTab("vatsim")} />
        )}
        {pilotearsAn && (
          <Item icon={I.pilotears} label={t("tabs.pilotears")} active={tab === "pilotears"} onClick={() => setTab("pilotears")} />
        )}
        {chatAn && (
        <Item
          icon={I.chat}
          label={t("tabs.chat", "Chat")}
          active={tab === "chat"}
          badge={chatUngelesen > 0 ? (chatUngelesen > 9 ? "9+" : chatUngelesen) : undefined}
          badgeLabel={t("chat.ungelesen", { count: chatUngelesen, defaultValue: "{{count}} ungelesene Zurufe" })}
          onClick={onChatOpen}
        />
        )}
        <Item icon={I.logbook} label={t("tabs.logbook")} active={tab === "logbook"} onClick={() => setTab("logbook")} />
        <Item icon={I.landing} label={t("tabs.landing")} active={tab === "landing"} onClick={() => setTab("landing")} />
        {bilderAn && (
          <Item icon={I.bilder} label={t("tabs.bilder")} active={tab === "bilder"} onClick={() => setTab("bilder")} />
        )}
        {/* Kabinenansagen (Beta): nur auf dem Sim-PC und nur eingeschaltet —
            dort spielt der Ton. */}
        {isTauri && kabineAn && (
          <Item icon={I.kabine} label={t("tabs.kabine")} active={tab === "kabine"} onClick={() => setTab("kabine")} />
        )}
        {/* v1.8.1: Notizblock fuer den Apple Pencil — nur in der Tablet-
            Ansicht (LAN-Fernbedienung), dort sitzt der Stift. */}
        {!isTauri && (
          <Item
            icon={I.notizblock}
            label={t("tabs.notizblock")}
            active={tab === "notizblock"}
            onClick={() => setTab("notizblock")}
          />
        )}
        {/* v1.8: Telemetrie-Monitor. Seit v1.8.1 auch auf dem Tablet
            (LAN-Bruecke, eigener Telemetrie-Kanal). */}
        <Item
          icon={I.telemetrie}
          label={t("tabs.telemetrie")}
          active={tab === "telemetrie"}
          onClick={() => setTab("telemetrie")}
        />
        <Item
          icon={I.news}
          label={t("nav.news")}
          active={tab === "news"}
          badge={unreadNews > 0 ? (unreadNews > 9 ? "9+" : unreadNews) : undefined}
          badgeLabel={t("news.new_badge")}
          onClick={() => setTab("news")}
        />
        {/* Thomas 14.12.2026: GSG-Webseite (Cockpit) aus AeroACARS öffnen.
            PC: Standardbrowser; Tablet: Safari-Ansicht über AeroACARS. */}
        {webseiteUrl && (
          <Item
            icon={I.webseite}
            label={t("nav.webseite")}
            active={false}
            onClick={() => void openExternal(webseiteUrl).catch(() => {})}
          />
        )}
        <Item icon={I.log} label={t("tabs.log")} active={tab === "log"} onClick={() => setTab("log")} />
        <Item icon={I.settings} label={t("tabs.settings")} active={tab === "settings"} onClick={() => setTab("settings")} />
        {/* Beta 1 (Thomas): „Hilfe anfordern ist mir zu versteckt“ — eigene
            Seite statt Knopf unter „Über“. F1 führt ebenfalls hin (App.tsx). */}
        <Item
          icon={I.hilfe}
          label={t("tabs.hilfe")}
          active={tab === "hilfe"}
          title={t("hilfe.kuerzel")}
          onClick={() => setTab("hilfe")}
        />
        <Item icon={I.about} label={t("tabs.about")} active={tab === "about"} onClick={() => setTab("about")} />
        {import.meta.env.DEV && (
          <Item
            icon={I.dev}
            label="Preview"
            active={tab === "devpreview"}
            title="Dev-only: RunwayDiagram-Preview mit Mock-Daten"
            onClick={() => setTab("devpreview")}
          />
        )}
      </div>

      <div className="nav__foot">
        {updateButton}
        <span
          className={`navstatus navstatus--${phpvmsConnected ? "online" : "offline"}`}
          title={t("status.tooltip", {
            service: t("status.phpvms"),
            state: phpvmsConnected ? t("status.phpvms_connected") : t("status.phpvms_disconnected"),
          })}
        >
          <span className="navstatus__dot" />
          <span className="navstatus__text">{t("status.phpvms")}</span>
        </span>
        <span
          className={`navstatus navstatus--${
            simConnected ? "online" : simConnecting ? "connecting" : "offline"
          }`}
          title={t("status.tooltip", {
            service: simLabel,
            state: simConnected
              ? t("status.simulator_connected")
              : simConnecting
                ? t("status.simulator_connecting")
                : t("status.simulator_disconnected"),
          })}
        >
          <span className="navstatus__dot" />
          <span className="navstatus__text">{simLabel}</span>
        </span>
        {recording}
      </div>

      <div className="nav__tools">
        <button
          type="button"
          className="navtool"
          onClick={onToggleCollapsed}
          aria-label={collapsed ? t("nav.expand") : t("nav.collapse")}
          title={collapsed ? t("nav.expand") : t("nav.collapse")}
          aria-pressed={collapsed}
        >
          {I.collapse}
        </button>
      </div>
    </nav>
  );
}
