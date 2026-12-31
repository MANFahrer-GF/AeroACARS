#!/usr/bin/env python3
"""OurAirports-Wochenlauf (AeroACARS 3.0, Pflichtenheft P-9.40 bis P-9.43).

Holt airports.csv und runways.csv von github.com/davidmegginson/ourairports-data
zu einem festen Commit, setzt sie in das Format unter bundle/ourairports/ um
(runways.csv 1:1 bis auf die Kennung, airports.csv nur ident,type,latitude_deg,longitude_deg;
ident = icao_code, wo er abweicht) und
prueft den neuen Stand gegen den alten. Schwellen am 29.10.2026 an drei echten
Staenden geeicht (Pflichtenheft P-9.42).

Rueckgabe: 0 = kein Unterschied oder neuer Stand geschrieben; 2 = Halt (nichts
geschrieben, Bericht nennt die Gruende); 1 = Fehler.

Seit 31.12.2026: Ein auffaelliger GSG-Flughafen haelt nicht mehr alles an (der
Vergleichsstand blieb sonst stehen und jede Woche war rot, ab 30.11.2026). Was
sich an den Koordinaten selbst belegt (Kurs, Umbenennung bei gleicher Lage), geht hinaus; jeder
andere auffaellige GSG-Platz behaelt seine bisherigen Zeilen und steht im
Bericht und in --gehalten (bleibt so auch ohne Live-Liste unter Pruefung). Von
Hand Geprueftes steht zeilengleich in --geprueft. Halt gibt es nur
noch fuer Auffaelligkeiten am ganzen Stand (Kopfzeilen, Anzahl, Verschiebungen).

GSG-Flughaefen: mit --gsg-url wird die aktuelle Liste (Plaetze aus Flugplaenen
und PIREPs der letzten 90 Tage) von live geholt; schlaegt der Abruf fehl oder
kommt kein gueltiger Code, gilt die feste Liste aus --gsg. Der Bericht nennt
die Quelle.

Aufruf: python3 -I aktualisieren.py --ziel bundle/ourairports
          [--commit SHA] [--gsg scripts/ourairports/gsg-flughaefen.txt]
          [--gsg-url https://live.kant.ovh/api/oeffentlich/gsg-flughaefen]
          [--bericht bericht.md] [--stand scripts/ourairports/stand.txt]
          [--roh-ordner DIR]
"""
import argparse
import csv
import io
import json
import math
import os
import re
import sys
import urllib.request

QUELLE = "https://raw.githubusercontent.com/davidmegginson/ourairports-data/{commit}/{datei}"
AIRPORTS_SPALTEN = ["ident", "type", "latitude_deg", "longitude_deg"]
# Kopfzeile des rohen airports.csv (Staende 27.10. und 29.10.2026); die
# umgesetzte Fassung hat immer dieselbe Kopfzeile, deshalb wird hier das
# Original geprueft (P-9.42 „Kopfzeilen nicht exakt wie erwartet“).
AIRPORTS_KOPF_ROH = ('"id","ident","type","name","latitude_deg","longitude_deg","elevation_ft","continent",'
                     '"iso_country","iso_region","municipality","scheduled_service","icao_code","iata_code",'
                     '"gps_code","local_code","home_link","wikipedia_link","keywords"')
RUNWAYS_KOPF = ('"id","airport_ref","airport_ident","length_ft","width_ft","surface","lighted","closed","le_ident",'
                '"le_latitude_deg","le_longitude_deg","le_elevation_ft","le_heading_degT","le_displaced_threshold_ft",'
                '"he_ident","he_latitude_deg","he_longitude_deg","he_elevation_ft","he_heading_degT","he_displaced_threshold_ft"')

# Geeicht 29.10.2026 (Woche: +0,05 % Plaetze, 28 Verschiebungen > 1 km;
# Monat: +0,17 %, 31 Verschiebungen).
ANZAHL_MINUS = -0.005
ANZAHL_PLUS = 0.02
VERSCHOBEN_KM = 1.0
VERSCHOBEN_HOECHSTENS = 100
BAHN_LAENGE_ANTEIL = 0.10
BAHN_KURS_GRAD = 5.0
GLEICHE_BAHN_KM = 0.1


def icao_zuordnung(roh: str) -> dict:
    """id -> ICAO: Plaetze, deren Kennung nicht ihr ICAO-Code ist.

    OurAirports fuehrt umbenannte Plaetze unter der alten Kennung (Lima: ident
    SPIM, icao_code SPJC; 845 Plaetze am 19.11.2026). Der Client sucht nach
    ICAO, fand SPJC nicht und meldete im Anflug einen Divert nach „SPIM“.
    Ist der Code schon eine Kennung, bleibt alles wie geliefert, auch bei
    einem geschlossenen Platz (FAHS: die richtigen Bahnen haengen an der
    geschlossenen Zeile, Test `a_wrong_reference_point_does_not_cost_an_airport_its_runways`).
    Den Code bekommt nur der erste Platz, der ihn traegt. Die neue Zeile steht
    HINTER der alten (gleiche Bahnen): Der Client entdoppelt Bahnen ueber die
    Geometrie und behaelt die erste Zeile in ICAO-Form, so bleiben aeltere
    Clients bei SPIM/MHSC (23 GSG-Fluege) wie bisher; ab dem Client mit
    `ZWILLINGE` (runway.rs) findet die zweite Kennung dieselben Bahnen. Die
    doppelte Bahn-id stoert nicht, der Client ordnet ueber airport_ident zu.
    """
    zeilen = list(csv.DictReader(io.StringIO(roh)))
    if not zeilen or "icao_code" not in zeilen[0] or "id" not in zeilen[0]:
        return {}
    nach_kennung = {z["ident"]: z for z in zeilen}
    um, vergeben = {}, set()
    for z in zeilen:
        icao = (z.get("icao_code") or "").strip()
        if not re.fullmatch(r"[A-Z0-9]{4}", icao) or icao == z["ident"] or z["type"] == "closed":
            continue
        if icao in vergeben:
            continue
        if icao in nach_kennung:
            continue
        um[z["id"]] = icao
        vergeben.add(icao)
    return um



def airports_umsetzen(roh: str) -> str:
    """Rohes airports.csv -> 4-Spalten-Fassung, Werte unveraendert als Text,
    Kennung = ICAO-Code, wo er abweicht ([`icao_zuordnung`])."""
    leser = csv.DictReader(io.StringIO(roh))
    fehlend = [s for s in AIRPORTS_SPALTEN if s not in (leser.fieldnames or [])]
    if fehlend:
        raise ValueError(f"airports.csv: Spalten fehlen: {fehlend}")
    um = icao_zuordnung(roh)
    aus = io.StringIO()
    schreiber = csv.writer(aus, lineterminator="\n")
    schreiber.writerow(AIRPORTS_SPALTEN)
    for z in leser:
        werte = [z[s] for s in AIRPORTS_SPALTEN]
        schreiber.writerow(werte)
        neu = um.get(z.get("id"))
        if neu is not None:
            schreiber.writerow([neu] + werte[1:])
    return aus.getvalue()


def runways_umsetzen(roh_rw: str, roh_ap: str) -> str:
    """Rohes runways.csv mit denselben Kennungen wie `airports_umsetzen`.
    Nur betroffene Zeilen aendern sich (airport_ident ueber airport_ref),
    alle anderen bleiben Byte fuer Byte wie geliefert."""
    um = icao_zuordnung(roh_ap)
    if not um:
        return roh_rw
    aus = []
    for i, zeile in enumerate(roh_rw.split("\n")):
        m = re.match(r'^("?\d+"?),("?)(\d+)\2,"([^"]*)",', zeile) if i else None
        if m is not None:
            neu = um.get(m.group(3))
            if neu is not None:
                aus.append(zeile)
                zeile = zeile[: m.start(4)] + neu + zeile[m.end(4):]
        aus.append(zeile)
    return "\n".join(aus)


def km(a, b):
    p = math.pi / 180
    la1, lo1, la2, lo2 = a[0] * p, a[1] * p, b[0] * p, b[1] * p
    h = math.sin((la2 - la1) / 2) ** 2 + math.cos(la1) * math.cos(la2) * math.sin((lo2 - lo1) / 2) ** 2
    return 6371 * 2 * math.asin(min(1.0, math.sqrt(h)))


def plaetze(text: str) -> dict:
    out = {}
    for z in csv.DictReader(io.StringIO(text)):
        try:
            pos = (float(z["latitude_deg"]), float(z["longitude_deg"]))
        except (ValueError, KeyError):
            pos = None
        out[z["ident"]] = (z["type"], pos)
    return out


def bahnen(text: str) -> dict:
    out = {}
    for z in csv.DictReader(io.StringIO(text)):
        out[(z["airport_ident"], z["le_ident"], z["he_ident"])] = z
    return out


def zahl(s):
    try:
        return float(s)
    except (TypeError, ValueError):
        return None


def enden(z):
    """((le_lat, le_lon), (he_lat, he_lon)) oder None."""
    w = [zahl(z.get(k)) for k in ("le_latitude_deg", "le_longitude_deg", "he_latitude_deg", "he_longitude_deg")]
    return None if None in w else ((w[0], w[1]), (w[2], w[3]))


def kurs_abstand(a: float, b: float) -> float:
    return abs((a - b + 180) % 360 - 180)


def kurs_belegt(z) -> bool:
    """Beide Kurse passen zu den Schwellenkoordinaten derselben Zeile (der des
    zweiten Endes darf fehlen)."""
    e, h = enden(z), zahl(z.get("le_heading_degT"))
    if e is None or h is None or e[0] == e[1]:
        return False
    (la1, lo1), (la2, lo2) = [(math.radians(a), math.radians(b)) for a, b in e]
    peil = math.degrees(math.atan2(math.sin(lo2 - lo1) * math.cos(la2),
                                   math.cos(la1) * math.sin(la2) - math.sin(la1) * math.cos(la2) * math.cos(lo2 - lo1)))
    gegen = zahl(z.get("he_heading_degT"))
    return (kurs_abstand(h, peil) <= BAHN_KURS_GRAD
            and (gegen is None or kurs_abstand(gegen, peil + 180) <= BAHN_KURS_GRAD))


def gleiche_lage(z0, z1) -> bool:
    """Beide Schwellen liegen, in derselben Reihenfolge, wo sie lagen."""
    e0, e1 = enden(z0), enden(z1)
    return (e0 is not None and e1 is not None
            and km(e0[0], e1[0]) <= GLEICHE_BAHN_KM and km(e0[1], e1[1]) <= GLEICHE_BAHN_KM)


def nummer_benachbart(a: str, b: str) -> bool:
    """Bahnnummern hoechstens um 1 auseinander (Missweisung wandert)."""
    m, n = re.match(r"\d{1,2}", a), re.match(r"\d{1,2}", b)
    return bool(m and n) and abs((int(n.group()) - int(m.group()) + 18) % 36 - 18) <= 1


def nur_umbenannt(z0, zeilen_neu) -> bool:
    """Eine neue Zeile ist dieselbe Bahn: gleiche Schwellen, gleiche Laenge,
    Kurs passt zu den Koordinaten, Nummern hoechstens um 1 verschoben,
    weiter offen oder weiter geschlossen."""
    l0 = zahl(z0.get("length_ft"))
    for z1 in zeilen_neu:
        l1 = zahl(z1.get("length_ft"))
        if (l0 and l1 and abs(l1 - l0) / l0 <= BAHN_LAENGE_ANTEIL and gleiche_lage(z0, z1) and kurs_belegt(z1)
                and z0.get("closed") == z1.get("closed")
                and nummer_benachbart(z0["le_ident"], z1["le_ident"]) and nummer_benachbart(z0["he_ident"], z1["he_ident"])):
            return True
    return False


def zwillinge(codes: set, roh_ap: str, alt_rw: str, neu_rw: str) -> set:
    """`codes` samt der zweiten Kennung desselben Platzes (Lima SPIM/SPJC,
    [`icao_zuordnung`]): Der Client entdoppelt und behaelt die erste Zeile."""
    paare = []
    um = icao_zuordnung(roh_ap)
    for z in csv.DictReader(io.StringIO(roh_ap)):
        if z.get("id") in um:
            paare.append({z["ident"], um[z["id"]]})
    for text in (alt_rw, neu_rw):
        je_id = {}
        for z in csv.DictReader(io.StringIO(text)):
            je_id.setdefault(z["id"], set()).add(z["airport_ident"])
        paare += [p for p in je_id.values() if len(p) > 1]
    aus = set(codes)
    for p in paare:
        if p & codes:
            aus |= p
    return aus


def grund_platz(grund: str):
    """ICAO eines GSG-Grunds, None fuer Gruende am ganzen Stand."""
    m = re.match(r"GSG-(?:Flughafen|Bahn) ([A-Z0-9]{4})\b", grund)
    return m.group(1) if m else None


def zurueckhalten(alt: str, neu: str, plaetze_alt: set, kennung) -> str:
    """`neu`, aber mit den Zeilen aus `alt` fuer diese Plaetze (an der Stelle
    der ersten ersetzten Zeile, sonst am Ende)."""
    behalten = {}
    for z in alt.split("\n")[1:]:
        if kennung(z) in plaetze_alt:
            behalten.setdefault(kennung(z), []).append(z)
    aus = []
    for i, z in enumerate(neu.split("\n")):
        k = kennung(z) if i else None
        if k in plaetze_alt:
            aus += behalten.pop(k, [])
        else:
            aus.append(z)
    rest = [z for zeilen in behalten.values() for z in zeilen]
    if rest:
        aus[-1:] = rest + [""] if aus[-1] == "" else [aus[-1]] + rest
    return "\n".join(aus)


def kennung_airports(zeile: str):
    return zeile.split(",", 1)[0].strip('"')


def kennung_runways(zeile: str):
    m = re.match(r'^"?\d+"?,"?\d+"?,"([^"]*)",', zeile)
    return m.group(1) if m else None


def geprueft_lesen(datei) -> set:
    if not datei:
        return set()
    with open(datei, encoding="utf-8") as f:
        return {z.strip() for z in f if z.strip() and not z.startswith("#")}


def pruefen(alt_ap: str, neu_ap: str, alt_rw: str, neu_rw: str, gsg: set, roh_ap_kopf=None, rw_kopf=None) -> list:
    """Liste der Haltegruende; leer = Stand darf hinaus."""
    gruende = []
    if roh_ap_kopf is not None and roh_ap_kopf.rstrip("\r") != AIRPORTS_KOPF_ROH:
        gruende.append("airports.csv (roh): Kopfzeile nicht wie erwartet")
    if rw_kopf is not None and neu_rw.split("\n", 1)[0].rstrip("\r") != rw_kopf:
        gruende.append("runways.csv: Kopfzeile nicht wie erwartet")
    if neu_rw.split("\n", 1)[0] != alt_rw.split("\n", 1)[0]:
        gruende.append("runways.csv: Kopfzeile geaendert")
    if neu_ap.split("\n", 1)[0] != alt_ap.split("\n", 1)[0]:
        gruende.append("airports.csv: Kopfzeile geaendert")
    a0, a1 = plaetze(alt_ap), plaetze(neu_ap)
    r0, r1 = bahnen(alt_rw), bahnen(neu_rw)
    for name, n0, n1 in (("Flughaefen", len(a0), len(a1)), ("Bahnen", len(r0), len(r1))):
        anteil = (n1 - n0) / n0 if n0 else 1.0
        if not (ANZAHL_MINUS <= anteil <= ANZAHL_PLUS):
            gruende.append(f"{name}: {n0} -> {n1} ({anteil:+.2%}) ausserhalb {ANZAHL_MINUS:+.1%}/{ANZAHL_PLUS:+.0%}")
    verschoben = [i for i in a0 if i in a1 and a0[i][1] and a1[i][1] and km(a0[i][1], a1[i][1]) > VERSCHOBEN_KM]
    if len(verschoben) > VERSCHOBEN_HOECHSTENS:
        gruende.append(f"{len(verschoben)} Flughaefen um > {VERSCHOBEN_KM} km verschoben (hoechstens {VERSCHOBEN_HOECHSTENS})")
    for i in sorted(gsg):
        if i in a0 and i not in a1:
            gruende.append(f"GSG-Flughafen {i} entfernt")
        elif i in a0 and a0[i][0] != a1[i][0]:
            gruende.append(f"GSG-Flughafen {i}: Typ {a0[i][0]} -> {a1[i][0]}")
        if i in verschoben:
            gruende.append(f"GSG-Flughafen {i} um > {VERSCHOBEN_KM} km verschoben ({km(a0[i][1], a1[i][1]):.1f} km)")
    je_platz = {}
    for k, z1 in r1.items():
        if k[0] in gsg:
            je_platz.setdefault(k[0], []).append(z1)
    for k, z1 in r1.items():
        if k[0] not in gsg or k in r0 or k[0] not in a0 or zahl(z1.get("le_heading_degT")) is None or kurs_belegt(z1):
            continue
        gruende.append(f"GSG-Bahn {k[0]} {k[1]}/{k[2]} neu, Kurs {z1.get('le_heading_degT')} nicht belegt")
    for k, z0 in r0.items():
        if k[0] not in gsg:
            continue
        z1 = r1.get(k)
        if z1 is None:
            if nur_umbenannt(z0, je_platz.get(k[0], [])):
                continue
            gruende.append(f"GSG-Bahn {k[0]} {k[1]}/{k[2]} entfernt oder umbenannt (war {z0.get('length_ft')} ft, Kurs {z0.get('le_heading_degT') or 'leer'})")
            continue
        l0, l1 = zahl(z0.get("length_ft")), zahl(z1.get("length_ft"))
        if l0 and l1 and abs(l1 - l0) / l0 > BAHN_LAENGE_ANTEIL:
            gruende.append(f"GSG-Bahn {k[0]} {k[1]}/{k[2]}: Laenge {l0:.0f} -> {l1:.0f} ft")
        for feld, name in (("le_heading_degT", "Kurs"), ("he_heading_degT", "Gegenkurs")):
            h0, h1 = zahl(z0.get(feld)), zahl(z1.get(feld))
            if h0 is not None and h1 is None:
                gruende.append(f"GSG-Bahn {k[0]} {k[1]}/{k[2]}: {name} {h0:.1f} -> leer")
            elif h0 is None and h1 is not None and not kurs_belegt(z1):
                gruende.append(f"GSG-Bahn {k[0]} {k[1]}/{k[2]}: {name} leer -> {h1:.1f}")
            elif (h0 is not None and h1 is not None and kurs_abstand(h1, h0) > BAHN_KURS_GRAD
                    and not (kurs_belegt(z1) and gleiche_lage(z0, z1))):
                gruende.append(f"GSG-Bahn {k[0]} {k[1]}/{k[2]}: {name} {h0:.1f} -> {h1:.1f}")
        c0, c1 = z0.get("closed"), z1.get("closed")
        if c0 != c1:
            gruende.append(f"GSG-Bahn {k[0]} {k[1]}/{k[2]}: geschlossen {c0} -> {c1}")
    return gruende


def holen(commit: str, datei: str, roh_ordner) -> str:
    if roh_ordner:
        with open(os.path.join(roh_ordner, datei), encoding="utf-8") as f:
            return f.read()
    with urllib.request.urlopen(QUELLE.format(commit=commit, datei=datei), timeout=120) as r:
        return r.read().decode("utf-8")


def abrufen(url: str) -> str:
    req = urllib.request.Request(url, headers={"User-Agent": "aeroacars-ourairports"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return r.read().decode("utf-8")


def gsg_flughaefen(url, datei):
    """(Menge, Vermerk): Liste von live und feste Datei, bei Ausfall nur die feste."""
    fest = set()
    if datei:
        with open(datei, encoding="utf-8") as f:
            fest = {z.strip().upper() for z in f if z.strip()}
    if not url:
        return fest, f"GSG-Flughaefen: feste Liste ({len(fest)})"
    try:
        codes = json.loads(abrufen(url)).get("icao")
        neu = {c.strip().upper() for c in codes if isinstance(c, str)} if isinstance(codes, list) else set()
        neu = {c for c in neu if re.fullmatch(r"[A-Z0-9]{4}", c)}
        if not neu:
            raise ValueError("keine gueltigen ICAO-Codes")
        # Eine unvollstaendige Antwort darf die GSG-Schwellen nicht still
        # abschwaechen: weniger als die Haelfte der festen Liste gilt als Ausfall.
        if len(neu) * 2 < len(fest):
            raise ValueError(f"nur {len(neu)} Codes, feste Liste hat {len(fest)}")
        return neu | fest, f"GSG-Flughaefen: aktuelle Liste von live ({len(neu)}) und feste Liste, zusammen {len(neu | fest)}"
    except Exception as e:  # noqa: BLE001 - jeder Ausfall faellt auf die feste Liste zurueck
        return fest, (f"GSG-Flughaefen: Abruf von live fehlgeschlagen ({type(e).__name__}: {e}), "
                      f"feste Liste genutzt ({len(fest)})")


def main(argv=None) -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--ziel", required=True)
    p.add_argument("--commit", default="main")
    p.add_argument("--gsg", default=None)
    p.add_argument("--gsg-url", default=None, help="aktuelle GSG-Flughafenliste von live; Rueckfall auf --gsg")
    p.add_argument("--bericht", default=None)
    p.add_argument("--stand", default=None, help="Datei fuer den OurAirports-Commit des geschriebenen Stands (P-9.44)")
    p.add_argument("--geprueft", default=None, help="Datei mit von Hand geprueften Gruenden, eine Zeile je Grund wie im Bericht")
    p.add_argument("--gehalten", default=None, help="Gruende der zurueckgehaltenen Plaetze; wird gelesen und fortgeschrieben")
    p.add_argument("--neu-gehalten", default=None, help="hierhin nur die Gruende, die beim letzten Lauf noch nicht gehalten wurden")
    p.add_argument("--roh-ordner", default=None, help="Rohdateien lokal statt von GitHub (Tests)")
    a = p.parse_args(argv)
    gsg, gsg_vermerk = gsg_flughaefen(a.gsg_url, a.gsg)
    bisher = geprueft_lesen(a.gehalten) if a.gehalten and os.path.exists(a.gehalten) else set()
    gsg = gsg | {grund_platz(g) for g in bisher if grund_platz(g)}
    if "fehlgeschlagen" in gsg_vermerk:
        print(f"::warning::{gsg_vermerk}")
    pfad_ap, pfad_rw = os.path.join(a.ziel, "airports.csv"), os.path.join(a.ziel, "runways.csv")
    with open(pfad_ap, encoding="utf-8") as f:
        alt_ap = f.read()
    with open(pfad_rw, encoding="utf-8") as f:
        alt_rw = f.read()
    roh_ap = holen(a.commit, "airports.csv", a.roh_ordner)
    neu_ap = airports_umsetzen(roh_ap)
    neu_rw = runways_umsetzen(holen(a.commit, "runways.csv", a.roh_ordner), roh_ap)
    bericht = [f"# OurAirports {a.commit}", "", gsg_vermerk, ""]
    alle = []
    if neu_ap != alt_ap or neu_rw != alt_rw:
        alle = pruefen(alt_ap, neu_ap, alt_rw, neu_rw, gsg, roh_ap.split("\n", 1)[0], RUNWAYS_KOPF)
    geprueft = geprueft_lesen(a.geprueft)
    offen = [g for g in alle if g not in geprueft]
    gruende = [g for g in offen if grund_platz(g) is None]
    halten = [g for g in offen if grund_platz(g) is not None]
    if gruende:
        bericht += ["**Halt** — nichts geschrieben. Gruende:", ""] + [f"- {g}" for g in gruende]
    else:
        codes = zwillinge({grund_platz(g) for g in halten}, roh_ap, alt_rw, neu_rw)
        neu_ap = zurueckhalten(alt_ap, neu_ap, codes, kennung_airports)
        neu_rw = zurueckhalten(alt_rw, neu_rw, codes, kennung_runways)
        gleich = neu_ap == alt_ap and neu_rw == alt_rw
        bericht += ["Kein Unterschied zum vorhandenen Stand." if gleich else "Alle Pruefungen bestanden, neuer Stand geschrieben."]
    if halten:
        bericht += ["", "GSG-Plaetze mit ungeprueften Aenderungen (behalten ihre bisherigen Daten, bis der Grund in --geprueft steht):", ""]
        bericht += [f"- {g}" for g in halten]
        print(f"::warning::OurAirports: {len({grund_platz(g) for g in halten})} GSG-Plaetze zurueckgehalten: {'; '.join(halten)}")
    if len(alle) > len(offen):
        bericht += ["", "Von Hand geprueft und uebernommen:", ""] + [f"- {g}" for g in alle if g in geprueft]
    text = "\n".join(bericht) + "\n"
    print(text)
    if a.bericht:
        with open(a.bericht, "w", encoding="utf-8") as f:
            f.write(text)
    if gruende:
        return 2
    if a.gehalten:
        with open(a.gehalten, "w", encoding="utf-8") as f:
            f.write("# Vom Wochenlauf geschrieben: Plaetze, die ihre bisherigen Daten behalten, mit Grund.\n"
                    "# Freigeben: Bahn pruefen und die Zeile nach geprueft.txt kopieren.\n" + "".join(g + "\n" for g in sorted(halten)))
    if a.neu_gehalten:
        with open(a.neu_gehalten, "w", encoding="utf-8") as f:
            f.write("".join(g + "\n" for g in halten if g not in bisher))
    if gleich:
        return 0
    with open(pfad_ap, "w", encoding="utf-8", newline="") as f:
        f.write(neu_ap)
    with open(pfad_rw, "w", encoding="utf-8", newline="") as f:
        f.write(neu_rw)
    if a.stand:
        with open(a.stand, "w", encoding="utf-8") as f:
            f.write(a.commit + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
