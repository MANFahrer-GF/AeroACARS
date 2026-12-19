// v3 (Beta 1): Klartext je Systembefehl für den Bestätigungsdialog der Hülle.
//
// Bewusst HIER im Programm und nicht in `bundle/texte/*.json`: Die Texte der
// Hülle dürfen nie aus dem Laufzeit-Paket kommen (Entscheidung Etappe 5) —
// sonst könnte ein fremdes Paket „Alle Flugprotokolle löschen“ als harmlose
// Aktion beschriften. Das gilt auch für Titel und Knöpfe des Dialogs
// (`RAHMEN`). Ein Test verlangt für jeden Befehl der Stufe „system“ in
// `src-tauri/befehle.json` Frage und Knopf in allen drei Sprachen.
//
// 30.10.2026 (Thomas' erster Start): Der Dialog stellt eine konkrete Frage
// mit dem tatsächlichen Wert („… ausschalten?“ statt „ein- oder
// ausschalten“), der Knopf nennt das Verb, Befehl und Rohwerte stehen nur
// noch unter „Technische Details“.

export type Sprache = "de" | "en" | "it";

export interface Text {
  frage: string;
  knopf: string;
}

/** Je Sprache Frage und Knopf; `aus` gilt, wenn der Befehl mit `enabled: false` kommt. */
export interface Eintrag {
  de: Text;
  en: Text;
  it: Text;
  aus?: Record<Sprache, Text>;
  /** `bild_quellen_setzen` nur mit `yokeTaste` oder nur mit `tastenkuerzel`: es geht nicht um die Quellen. */
  yoke?: Record<Sprache, Text>;
  taste?: Record<Sprache, Text>;
  /** `bild_loeschen` mit mehr als einem Bild. */
  mehrere?: Record<Sprache, Text>;
  /** `bild_quellen_setzen` mit `ordnerWaehlen: true`: Frage zum Ordnerdialog. */
  ordner?: Record<Sprache, Text>;
  /** `bild_hinzufuegen` ohne `pfade`: der Kern öffnet gleich die Dateiauswahl. */
  auswahl?: Record<Sprache, Text>;
}

export const BEFEHLSTEXTE: Record<string, Eintrag> = {
  activity_log_clear: {
    de: { frage: "Das Aktivitätsprotokoll in der App leeren?", knopf: "Leeren" },
    en: { frage: "Clear the activity log in the app?", knopf: "Clear" },
    it: { frage: "Svuotare il registro attività nell'app?", knopf: "Svuota" },
  },
  ascan_submit: {
    de: { frage: "Das gewählte Flugzeugpaket packen und an den AeroACARS-Live-Server senden?", knopf: "Senden" },
    en: { frage: "Pack the selected aircraft package and send it to the AeroACARS live server?", knopf: "Send" },
    it: { frage: "Comprimere il pacchetto aereo scelto e inviarlo al server live AeroACARS?", knopf: "Invia" },
  },
  bild_export: {
    de: { frage: "Die gewählten Bilder als ZIP-Datei „{{dateiname}}“ an einem Ort speichern, den du gleich auswählst?", knopf: "Speichern" },
    en: { frage: "Save the selected images as the ZIP file “{{dateiname}}” to a place you choose next?", knopf: "Save" },
    it: { frage: "Salvare le immagini scelte come file ZIP «{{dateiname}}» in un posto che sceglierai subito dopo?", knopf: "Salva" },
  },
  bild_hinzufuegen: {
    de: { frage: "{{anzahl}} Datei(en) als Kopie in den Bilderordner von AeroACARS aufnehmen? Die Originale bleiben unverändert.", knopf: "Hinzufügen" },
    en: { frage: "Add {{anzahl}} file(s) to the AeroACARS image folder as copies? The originals stay untouched.", knopf: "Add" },
    it: { frage: "Aggiungere {{anzahl}} file come copie alla cartella immagini di AeroACARS? Gli originali restano invariati.", knopf: "Aggiungi" },
    auswahl: {
      de: { frage: "Bilder (JPG, PNG), die du gleich auswählst, als Kopie in den Bilderordner von AeroACARS aufnehmen? Die Originale bleiben unverändert.", knopf: "Auswählen" },
      en: { frage: "Add images (JPG, PNG) that you choose next to the AeroACARS image folder as copies? The originals stay untouched.", knopf: "Choose" },
      it: { frage: "Aggiungere come copie alla cartella immagini di AeroACARS le immagini (JPG, PNG) che sceglierai subito dopo? Gli originali restano invariati.", knopf: "Scegli" },
    },
  },
  bild_loeschen: {
    de: { frage: "„{{bezeichnung}}“ in den Papierkorb legen? Die Datei lässt sich von dort zurückholen, Vorschau und Beschreibung werden endgültig entfernt. Bereits Gesendetes bleibt in Discord.", knopf: "In den Papierkorb" },
    en: { frage: "Move “{{bezeichnung}}” to the trash? You can restore the file from there; the preview and description are removed for good. Anything already sent stays in Discord.", knopf: "Move to trash" },
    it: { frage: "Spostare «{{bezeichnung}}» nel cestino? Il file si può recuperare da lì; anteprima e descrizione vengono rimosse definitivamente. Ciò che è già stato inviato resta su Discord.", knopf: "Sposta nel cestino" },
    mehrere: {
      de: { frage: "{{anzahl}} Bilder in den Papierkorb legen? Die Dateien lassen sich von dort zurückholen, Vorschauen und Beschreibungen werden endgültig entfernt. Bereits Gesendetes bleibt in Discord.", knopf: "In den Papierkorb" },
      en: { frage: "Move {{anzahl}} images to the trash? You can restore the files from there; previews and descriptions are removed for good. Anything already sent stays in Discord.", knopf: "Move to trash" },
      it: { frage: "Spostare {{anzahl}} immagini nel cestino? I file si possono recuperare da lì; anteprime e descrizioni vengono rimosse definitivamente. Ciò che è già stato inviato resta su Discord.", knopf: "Sposta nel cestino" },
    },
  },
  bild_quellen_setzen: {
    de: { frage: "Die Liste der Bildquellen speichern? AeroACARS beobachtet diese Ordner und übernimmt neue Bilder daraus (Kopieren oder Verschieben je Ordner). Das Tastenkürzel für die Fensteraufnahme wird mit angemeldet.", knopf: "Speichern" },
    en: { frage: "Save the list of image sources? AeroACARS watches these folders and takes over new images from them (copy or move, per folder). The shortcut for the window capture is registered as well.", knopf: "Save" },
    it: { frage: "Salvare l'elenco delle fonti immagine? AeroACARS osserva queste cartelle e acquisisce le nuove immagini (copia o spostamento, per cartella). Viene registrata anche la scorciatoia per l'acquisizione della finestra.", knopf: "Salva" },
    yoke: {
      de: { frage: "Den Yoke-Knopf für die Bildaufnahme ändern? Deine Bildquellen bleiben, wie sie sind.", knopf: "Speichern" },
      en: { frage: "Change the yoke button for capturing pictures? Your image sources stay as they are.", knopf: "Save" },
      it: { frage: "Cambiare il pulsante della cloche per gli scatti? Le fonti immagini restano invariate.", knopf: "Salva" },
    },
    taste: {
      de: { frage: "Das Tastenkürzel für die Bildaufnahme ändern? Deine Bildquellen bleiben, wie sie sind.", knopf: "Speichern" },
      en: { frage: "Change the shortcut for capturing pictures? Your image sources stay as they are.", knopf: "Save" },
      it: { frage: "Cambiare la scorciatoia per gli scatti? Le fonti immagini restano invariate.", knopf: "Salva" },
    },
    ordner: {
      de: { frage: "Einen Ordner als Bildquelle hinzufügen? Du wählst ihn gleich im Systemdialog aus. AeroACARS kopiert neue Bilder daraus, das Original bleibt; schon vorhandene Bilder werden nicht übernommen.", knopf: "Ordner wählen" },
      en: { frage: "Add a folder as an image source? You choose it next in the system dialog. AeroACARS copies new images from it and leaves the originals; images already there are not taken over.", knopf: "Choose folder" },
      it: { frage: "Aggiungere una cartella come fonte immagini? La sceglierai subito nella finestra di sistema. AeroACARS copia le nuove immagini e lascia gli originali; quelle già presenti non vengono acquisite.", knopf: "Scegli cartella" },
    },
  },
  bild_senden: {
    de: { frage: "{{anzahl}} Bild(er) jetzt an den Discord-Kanal deiner Airline senden? Ein gesendetes Bild lässt sich nicht zurückholen.", knopf: "Senden" },
    en: { frage: "Send {{anzahl}} image(s) to your airline's Discord channel now? A sent image cannot be taken back.", knopf: "Send" },
    it: { frage: "Inviare ora {{anzahl}} immagine/i al canale Discord della tua compagnia? Un'immagine inviata non si può ritirare.", knopf: "Invia" },
  },
  flight_forget_remote: {
    de: { frage: "Den hängenden Flug {{pirepId}} nur auf diesem Rechner vergessen? phpVMS erfährt davon nichts.", knopf: "Vergessen" },
    en: { frage: "Forget the stuck flight {{pirepId}} on this computer only? phpVMS is not told.", knopf: "Forget" },
    it: { frage: "Dimenticare il volo bloccato {{pirepId}} solo su questo computer? phpVMS non viene avvisato.", knopf: "Dimentica" },
  },
  flight_logs_auto_purge_set: {
    de: { frage: "Alte Flugprotokolle automatisch löschen? Protokolle älter als 30 Tage werden sofort gelöscht.", knopf: "Einschalten" },
    en: { frage: "Delete old flight logs automatically? Logs older than 30 days are deleted right away.", knopf: "Turn on" },
    it: { frage: "Eliminare automaticamente i vecchi registri di volo? I registri più vecchi di 30 giorni vengono eliminati subito.", knopf: "Attiva" },
    aus: {
      de: { frage: "Das automatische Löschen alter Flugprotokolle ausschalten?", knopf: "Ausschalten" },
      en: { frage: "Turn off automatic deletion of old flight logs?", knopf: "Turn off" },
      it: { frage: "Disattivare l'eliminazione automatica dei vecchi registri di volo?", knopf: "Disattiva" },
    },
  },
  flight_logs_delete_all: {
    de: { frage: "Alle Flugprotokolle auf diesem Rechner löschen? Das lässt sich nicht rückgängig machen.", knopf: "Alle löschen" },
    en: { frage: "Delete all flight logs on this computer? This cannot be undone.", knopf: "Delete all" },
    it: { frage: "Eliminare tutti i registri di volo su questo computer? Non si può annullare.", knopf: "Elimina tutto" },
  },
  flight_logs_purge_older_than: {
    de: { frage: "Flugprotokolle auf diesem Rechner löschen, die älter als {{olderThanDays}} Tage sind? Bei 0 sind das alle bereits hochgeladenen.", knopf: "Löschen" },
    en: { frage: "Delete flight logs on this computer older than {{olderThanDays}} days? With 0 that is every log already uploaded.", knopf: "Delete" },
    it: { frage: "Eliminare i registri di volo su questo computer più vecchi di {{olderThanDays}} giorni? Con 0 sono tutti quelli già caricati.", knopf: "Elimina" },
  },
  hoppie_clear_logon_code: {
    de: { frage: "Den gespeicherten Hoppie-Logon-Code (CPDLC) entfernen?", knopf: "Entfernen" },
    en: { frage: "Remove the stored Hoppie logon code (CPDLC)?", knopf: "Remove" },
    it: { frage: "Rimuovere il codice di logon Hoppie salvato (CPDLC)?", knopf: "Rimuovi" },
  },
  hoppie_set_logon_code: {
    de: { frage: "Den Hoppie-Logon-Code (CPDLC) auf diesem Rechner speichern?", knopf: "Speichern" },
    en: { frage: "Store the Hoppie logon code (CPDLC) on this computer?", knopf: "Save" },
    it: { frage: "Salvare il codice di logon Hoppie (CPDLC) su questo computer?", knopf: "Salva" },
  },
  kabinen_musik_entfernen: {
    de: { frage: "Das Musikstück „{{datei}}“ aus der Bordmusik entfernen?", knopf: "Entfernen" },
    en: { frage: "Remove the track “{{datei}}” from the cabin music?", knopf: "Remove" },
    it: { frage: "Rimuovere il brano «{{datei}}» dalla musica di bordo?", knopf: "Rimuovi" },
  },
  kabinen_musik_hinzufuegen: {
    de: { frage: "Die gewählte Musikdatei in die Bordmusik von {{airline}} kopieren?", knopf: "Hinzufügen" },
    en: { frage: "Copy the selected music file into the cabin music of {{airline}}?", knopf: "Add" },
    it: { frage: "Copiare il file musicale scelto nella musica di bordo di {{airline}}?", knopf: "Aggiungi" },
  },
  landing_delete: {
    de: { frage: "Diese Landung ({{pirepId}}) auf diesem Rechner löschen?", knopf: "Löschen" },
    en: { frage: "Delete this landing ({{pirepId}}) on this computer?", knopf: "Delete" },
    it: { frage: "Eliminare questo atterraggio ({{pirepId}}) su questo computer?", knopf: "Elimina" },
  },
  remote_server_revoke_pairing: {
    de: { frage: "Die Kopplung der LAN-Fernbedienung aufheben? Verbundene Geräte müssen sich neu koppeln.", knopf: "Aufheben" },
    en: { frage: "Revoke the LAN remote pairing? Connected devices must pair again.", knopf: "Revoke" },
    it: { frage: "Revocare l'abbinamento del telecomando LAN? I dispositivi collegati devono abbinarsi di nuovo.", knopf: "Revoca" },
  },
  remote_server_set_port: {
    de: { frage: "Die LAN-Fernbedienung auf Port {{port}} umstellen?", knopf: "Umstellen" },
    en: { frage: "Switch the LAN remote to port {{port}}?", knopf: "Switch" },
    it: { frage: "Spostare il telecomando LAN sulla porta {{port}}?", knopf: "Cambia" },
  },
  remote_server_start: {
    de: { frage: "Die LAN-Fernbedienung starten? Geräte in deinem Netz können sich dann mit diesem Rechner koppeln.", knopf: "Starten" },
    en: { frage: "Start the LAN remote? Devices on your network can then pair with this computer.", knopf: "Start" },
    it: { frage: "Avviare il telecomando LAN? I dispositivi della tua rete potranno abbinarsi a questo computer.", knopf: "Avvia" },
  },
  shell_auftraege: {
    de: { frage: "Offene Anfragen an die Hülle lesen?", knopf: "Lesen" },
    en: { frage: "Read open requests to the shell?", knopf: "Read" },
    it: { frage: "Leggere le richieste aperte alla shell?", knopf: "Leggi" },
  },
  shell_auftrag_beantworten: {
    de: { frage: "Eine Anfrage an die Hülle beantworten?", knopf: "Beantworten" },
    en: { frage: "Answer a request to the shell?", knopf: "Answer" },
    it: { frage: "Rispondere a una richiesta alla shell?", knopf: "Rispondi" },
  },
  update_installieren: {
    de: { frage: "Das bereitstehende AeroACARS-Update installieren? Das Programm startet danach neu.", knopf: "Installieren" },
    en: { frage: "Install the available AeroACARS update? The program restarts afterwards.", knopf: "Install" },
    it: { frage: "Installare l'aggiornamento di AeroACARS disponibile? Il programma si riavvia dopo.", knopf: "Installa" },
  },
  vatsim_plugin_installieren: {
    de: { frage: "Das AeroACARS-Plugin in den vPilot-Ordner kopieren?", knopf: "Einrichten" },
    en: { frage: "Copy the AeroACARS plugin into the vPilot folder?", knopf: "Set up" },
    it: { frage: "Copiare il plugin AeroACARS nella cartella di vPilot?", knopf: "Configura" },
  },
  vermessung_senden: {
    de: { frage: "Die Vermessung des Flugzeugs an den AeroACARS-Live-Server senden?", knopf: "Senden" },
    en: { frage: "Send the aircraft measurement to the AeroACARS live server?", knopf: "Send" },
    it: { frage: "Inviare la misurazione dell'aereo al server live AeroACARS?", knopf: "Invia" },
  },
  xplane_install_plugin: {
    de: { frage: "Das AeroACARS-Plugin in X-Plane installieren?", knopf: "Installieren" },
    en: { frage: "Install the AeroACARS plugin in X-Plane?", knopf: "Install" },
    it: { frage: "Installare il plugin AeroACARS in X-Plane?", knopf: "Installa" },
  },
};

/** Titel, Knöpfe und Hinweise des Dialogs — ebenfalls nie aus dem Paket. */
export const RAHMEN: Record<Sprache, { titel: string; abbrechen: string; details: string; weitere: string; leer: string; unbekannt: string; ausfuehren: string; laeuft: string }> = {
  de: {
    titel: "Bitte bestätigen",
    abbrechen: "Abbrechen",
    details: "Technische Details",
    weitere: "Danach warten noch {{anzahl}} weitere Anfragen.",
    leer: "Keine offene Anfrage.",
    unbekannt: "Die Oberfläche möchte eine Aktion ausführen, die dieses Programm nicht kennt. Nur ausführen, wenn du sie gerade selbst angestoßen hast.",
    ausfuehren: "Ausführen",
    laeuft: "Wird ausgeführt … dieses Fenster schließt sich danach von selbst.",
  },
  en: {
    titel: "Please confirm",
    abbrechen: "Cancel",
    details: "Technical details",
    weitere: "{{anzahl}} more requests are waiting.",
    leer: "No open request.",
    unbekannt: "The interface wants to run an action this program does not know. Only run it if you just started it yourself.",
    ausfuehren: "Run",
    laeuft: "Running … this window closes by itself afterwards.",
  },
  it: {
    titel: "Conferma",
    abbrechen: "Annulla",
    details: "Dettagli tecnici",
    weitere: "Restano in attesa altre {{anzahl}} richieste.",
    leer: "Nessuna richiesta aperta.",
    unbekannt: "L'interfaccia vuole eseguire un'azione che questo programma non conosce. Eseguila solo se l'hai appena avviata tu.",
    ausfuehren: "Esegui",
    laeuft: "In esecuzione … questa finestra si chiude da sola al termine.",
  },
};

export function sprache(roh: string | undefined): Sprache {
  const kurz = (roh ?? "").split("-")[0];
  return kurz === "de" || kurz === "en" || kurz === "it" ? kurz : "en";
}

/** Platzhalter `{{name}}` aus den Werten; einzeilig und gekürzt, weil die
 *  Werte von der Oberfläche kommen (sie wählen nur das Wort in der Frage,
 *  nie den Befehl). Fehlt ein Wert, bleibt „…“. */
function einsetzen(vorlage: string, werte: Record<string, unknown> | undefined): string {
  return vorlage.replace(/\{\{(\w+)\}\}/g, (_, k: string) => {
    const v = werte?.[k];
    if (v === undefined || v === null || GEHEIM.test(k)) return "…";
    // Steuer- und Richtungszeichen (U+202E u. a.) raus: Ein Wert darf den
    // Satz nicht optisch umdrehen (Pruefer 30.10.).
    const s = String(typeof v === "object" ? JSON.stringify(v) : v)
      .replace(/[\p{Cc}\p{Cf}]/gu, " ")
      .replace(/\s+/g, " ")
      .trim();
    return s.length > 60 ? `${s.slice(0, 60)}…` : s || "…";
  });
}

/** Besondere Fassung der Frage, wenn die Werte es verlangen (Ordnerdialog, Dateiauswahl). */
function variante(befehl: string, werte: Record<string, unknown> | undefined, e: Eintrag, s: Sprache): Text {
  if (befehl === "bild_quellen_setzen" && werte?.ordnerWaehlen === true && e.ordner) return e.ordner[s];
  if (befehl === "bild_quellen_setzen" && werte?.quellen === undefined) {
    if (werte && "yokeTaste" in werte && e.yoke) return e.yoke[s];
    if (typeof werte?.tastenkuerzel === "string" && e.taste) return e.taste[s];
  }
  if (befehl === "bild_hinzufuegen" && !(Array.isArray(werte?.pfade) && werte.pfade.length > 0) && e.auswahl) return e.auswahl[s];
  if (befehl === "bild_loeschen" && Array.isArray(werte?.bilder) && werte.bilder.length > 1 && e.mehrere) return e.mehrere[s];
  return e[s];
}

/** Frage und Knopf für einen Auftrag, oder `null` für einen unbekannten Befehl. */
export function dialogText(befehl: string, werte: Record<string, unknown> | undefined, roh: string | undefined): Text | null {
  const e = Object.prototype.hasOwnProperty.call(BEFEHLSTEXTE, befehl) ? BEFEHLSTEXTE[befehl] : undefined;
  if (!e) return null;
  const s = sprache(roh);
  const t = werte?.enabled === false && e.aus ? e.aus[s] : variante(befehl, werte, e, s);
  // `anzahl`: wie viele Bilder bzw. Dateien der Aufruf trägt (aus den echten Werten).
  const liste = Array.isArray(werte?.bilder) ? werte.bilder : Array.isArray(werte?.pfade) ? werte.pfade : undefined;
  const mit = liste ? { ...werte, anzahl: liste.length } : werte;
  return { frage: einsetzen(t.frage, mit), knopf: t.knopf };
}

/** Schlüssel, deren Wert geheim ist (Tauri übergibt camelCase: `apiKey`, `code`). */
const GEHEIM = /pass|key|token|secret|code|logon/i;
/** Längere Texte (z. B. CSV-Inhalt) gekürzt, damit die Werte lesbar bleiben. */
const HOECHSTENS = 200;

const MASKE = "••••••";

/** Geheimnisse auch in verschachtelten Werten maskieren (Codex 30.10.). */
function maskiert(v: unknown): unknown {
  if (Array.isArray(v)) return v.map(maskiert);
  if (v && typeof v === "object") {
    return Object.fromEntries(Object.entries(v).map(([k, w]) => [k, GEHEIM.test(k) ? MASKE : maskiert(w)]));
  }
  return v;
}

/** Werte für die Anzeige: Geheimnisse maskiert, lange Texte gekürzt. */
export function werteAnzeige(werte: Record<string, unknown> | undefined): [string, string][] {
  return Object.entries(werte ?? {}).map(([k, v]) => {
    if (GEHEIM.test(k)) return [k, MASKE];
    const text = typeof v === "string" ? v : JSON.stringify(maskiert(v)) ?? String(v);
    return [k, text.length > HOECHSTENS ? `${text.slice(0, HOECHSTENS)}… (${text.length})` : text];
  });
}
