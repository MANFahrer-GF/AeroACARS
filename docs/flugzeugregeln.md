# Flugzeugregeln (`flugzeugregeln-1`)

Flugzeugprofile, Schalter und Anzeigen kommen als Programm mit der Generation:
`bundle/module/regeln.wasm`, gebaut aus `client/src-tauri/crates/regeln-wasm`.
Ein neuer Client ist dafür nicht nötig.

## Ablauf

1. Der Adapter (MSFS oder X-Plane) baut den Snapshot wie bisher.
2. Am Ende von `snapshot()` gehen Flugzeugkennung, bestellte Quellen und
   verlangte Felder an das Regelmodul. Es rechnet in einem eigenen Faden,
   abgeschottet, mit Rechengrenze.
3. Die Antwort setzt Felder, füllt eigene Anzeigen und schreibt Protokollzeilen.

Fällt das Modul des Pakets aus, läuft das eingebaute; fällt auch das aus, gilt
die eingebaute Auswertung ohne Regeln. Der Flug läuft in jedem Fall weiter.

**Gesperrt** (`GESPERRT` in `sim-core/src/regelschicht.rs`): Position, Höhe,
Lage, Geschwindigkeit, Sinkrate, Aufsetzwerte, Zeit. Was bei der Landung
gemessen wird, ändert keine Regel.

**Mit Absicht setzbar** sind Zustand und Art des Flugzeugs: Parkbremse, laufende
Triebwerke, Muster, Fahrwerksart, Gewichte. Genau das liest ein Profil falsch.
Die Flugphase und die Wahl der Grenzwerte lesen diese Felder mit; eine Regel
dafür braucht deshalb einen Test über einen ganzen Flug.

## Neue Regel anlegen

1. In `regeln-wasm/src/regeln.rs` eine `Regel` schreiben und in `ALLE`
   eintragen. Der Beleg (Messung, Herstellerdatei, HubHop) steht im Kommentar.
2. Eine Folge in `regeln-wasm/tests/modul.rs` ergänzen (`faelle()` und ein Test
   mit erwarteten Werten).
3. `sh scripts/bundle/modul-bauen.sh regeln`, dann `cargo test -p regeln-wasm`.
4. `regeln.wasm` mit committen. Die CI prüft, dass es zum Quelltext passt.
5. Neue Generation wie üblich.

Quellen: `lvar`, `var` (auch `A:`), `text_var`, `ereignis` (`B:`), `dataref`,
`dataref_text`, `pmdg737`, `pmdg777`, `Quelle::Klientdaten` für jede andere
Hersteller-Schnittstelle über SimConnect.

| Wunsch | Bauteil |
|---|---|
| erst gültig, wenn einmal an | `nach_einmal_an`, `war_einmal` |
| erst nach einer Zeit gültig | `seit` |
| nur mit Hauptschalter | zweiten Wert lesen und verknüpfen |
| unbekannt statt 0 | `setze(feld, None)` |
| eingebauten Wert behalten | `setze_wenn` |
| neue Anzeige | `anzeige(...)` und `zeige` |
| Zeile im Flugprotokoll | `melde_wechsel`, `melde` |

## Abgleich mit dem Auftrag

| Zusage | Kriterium | Beleg |
|---|---|---|
| Neue Anzeigen | Name, Einheit, Text im Monitor, im Flug-Log und als Meldung | `telemetrie.rs` `freie_anzeigen_haengen_hinten_an`, `useTelemetrie.test.tsx`, `regelwerk_tests.rs` |
| Rechenlogik aus dem Paket | Modul im Paket ersetzt das eingebaute, kaputtes verwirft das Paket | `laufzeit_paket.rs` `regelmodul_kommt_aus_dem_paket` |
| Alle Quellen | L:, A:, B:, Dataref, Hersteller-Block | `tests/abnahme.rs` `a1_*`, Tests in `sim-msfs` und `sim-xplane` |
| Abnahme 1: unbekanntes Flugzeug | MSFS und X-Plane, nur mit Modul | `a1_unbekanntes_flugzeug_msfs`, `a1_unbekanntes_flugzeug_xplane` |
| Abnahme 2: APU Fenix und PMDG | Ergebnis gleich dem Programmcode | `a2_apu_fenix`, `a2_apu_pmdg` |
| Abnahme 3: HubHop-Abgleich | Feld für Feld gleich dem Programmcode, alle Muster | `a3_hubhop_abgleich_msfs`, `a3_hubhop_abgleich_xplane` |
| Abnahme 4: neue Anzeige | in `a1_*` enthalten (Reifendruck, Küchenstrom, EFB-Seite) | wie Abnahme 1 |

Die Abnahme rechnet mit nachgestellten Simulatorwerten. Am echten Simulator
sind die neuen Abonnements (Definition 6, Hersteller-Block) noch nicht gelaufen.

Das Abnahmemodul `tests/abnahme.wasm` bindet die Auswertung des Clients ein.
Nach Änderungen an `telemetry.rs` oder `dataref.rs`:
`sh scripts/bundle/modul-bauen.sh abnahme`.

## Grenzen

- Eine neue Schnittstelle, die nicht über SimConnect oder Datarefs läuft, und
  Änderungen von Microsoft oder Laminar an der Verbindung brauchen einen Client.
- PMDG 737: Im VNAV sind die Lampen SPEED und N1 dunkel, das SDK nennt den
  Schubmodus dann nicht. Er bleibt leer.
