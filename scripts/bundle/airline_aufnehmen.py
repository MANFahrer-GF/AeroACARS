"""Eine Airline in die signierte Liste aufnehmen (Thomas 20.12.2026: „ein Klick
im Admin-Panel, keine KI“).

Der Betreiber klickt in AeroACARS Live „In AeroACARS aufnehmen“. Live startet
den Ablauf `airline-aufnehmen.yml`, der dieses Skript ruft, committet und den
normalen Generationslauf startet. Freigegeben wird wie jede Generation durch
Thomas (Environment bundle-produktion): Wer Live uebernimmt, kann den Knopf
druecken, aber nicht freigeben.

Regeln wie `airlines_lesen` im Client (paket-endpunkte/src/lib.rs). Der
Selbsttest des Pakets prueft danach noch einmal (fail-closed).

python3 -I scripts/bundle/airline_aufnehmen.py --kennung chg --angaben DATEI [--basis-commit SHA]
  DATEI: Antwort von live (GET /api/airline-aufnahme/<kennung>):
         {"kennung", "name", "phpvms_host", "farbe"?, "logo"?}
  SHA:   Commit der zuletzt freigegebenen Generation (Pflicht). Steht dort ein
         anderer Hinweistext als jetzt, wartet schon eine Aenderung mit
         eigenem Hinweis: dann wird der Satz angehaengt statt ersetzt. Steht
         die Airline dort schon, heisst der Satz „Angaben aktualisiert“.
Ausgabe: eine Zeile fuer die Commit-Nachricht. Aendert sich die Liste nicht,
bleiben auch die Texte unberuehrt (keine neue Generation).
"""
import argparse
import datetime
import json
import re
import subprocess
import sys
import unicodedata

AIRLINES = "bundle/tabellen/airlines.json"
TEXTE = {"de": "bundle/texte/de.json", "en": "bundle/texte/en.json", "it": "bundle/texte/it.json"}
STAMM = "gsg"
MAX = 64
LOGO_MAX = 96 * 1024
# Feste Gegenstellen des Clients (paket-endpunkte HOSTS): nie als phpVMS-Host.
FESTE_HOSTS = {"live.kant.ovh", "www.hoppie.nl", "api.viffsys.com", "www.simbrief.com",
               "aviationweather.gov", "vats.im"}
HINWEIS = {
    "de": "{name} ist jetzt als Airline in AeroACARS wählbar.",
    "en": "{name} can now be selected as an airline in AeroACARS.",
    "it": "{name} è ora selezionabile come compagnia in AeroACARS.",
}
# Airline steht schon in der freigegebenen Liste (Logo, Name, Farbe oder Host
# geaendert). Mit Datum, damit der Hinweis sich vom zuletzt freigegebenen
# unterscheidet (hinweis.py verlangt einen neuen Text).
HINWEIS_GEAENDERT = {
    "de": "Angaben von {name} in AeroACARS aktualisiert ({datum}).",
    "en": "Details of {name} updated in AeroACARS ({datum}).",
    "it": "Dati di {name} aggiornati in AeroACARS ({datum}).",
}


class Fehler(Exception):
    pass


def kennung_ok(k: str) -> bool:
    return re.fullmatch(r"[a-z][a-z0-9]{1,11}", k) is not None


def host_ok(h: str) -> bool:
    if len(h) > 253 or "." not in h or h in FESTE_HOSTS:
        return False
    return all(t and not t.startswith("-") and not t.endswith("-") and re.fullmatch(r"[a-z0-9-]+", t)
               for t in h.split("."))


def logo_ok(l: str) -> bool:
    for p in ("data:image/png;base64,", "data:image/webp;base64,", "data:image/svg+xml;base64,"):
        if l.startswith(p):
            rest = l[len(p):]
            return len(l) <= LOGO_MAX and rest != "" and re.fullmatch(r"[A-Za-z0-9+/=]+", rest) is not None
    return False


def farbe_ok(f: str) -> bool:
    return re.fullmatch(r"#[0-9a-fA-F]{6}", f) is not None


def name_ok(n: str) -> bool:
    # Wie Rust `char::is_control` (Kategorie Cc: U+0000-001F und U+007F-009F).
    return 0 < len(n) <= 60 and n == n.strip() and not any(unicodedata.category(c) == "Cc" for c in n)


def eintrag(kennung: str, name: str, host: str, farbe: str, logo: str) -> dict:
    host = host.strip().lower()
    if not kennung_ok(kennung):
        raise Fehler("Kennung ungueltig (a-z0-9, 2-12 Zeichen, Buchstabe vorn)")
    if kennung == STAMM:
        raise Fehler("Die Stamm-Airline wird hier nie geaendert")
    if not name_ok(name):
        raise Fehler("Name ungueltig (1-60 Zeichen, ohne Steuerzeichen)")
    if not host_ok(host):
        raise Fehler("phpVMS-Host ungueltig (nur Hostname, kein fester Gegenstellen-Host)")
    e = {"kennung": kennung, "name": name, "phpvms_host": host}
    if farbe:
        if not farbe_ok(farbe):
            raise Fehler("Farbe ungueltig (#rrggbb)")
        e["farbe"] = farbe.lower()
    if logo:
        if not logo_ok(logo):
            raise Fehler("Logo ungueltig (data:image/png|webp|svg+xml;base64, hoechstens 96 KB)")
        e["logo"] = logo
    return e


def liste_schreiben(text: str, e: dict) -> str:
    """Traegt `e` ein (neu oder ersetzt), eine Zeile je Airline wie bisher."""
    d = json.loads(text)
    airlines = d["airlines"]
    if any(a["kennung"] != e["kennung"] and a["phpvms_host"] == e["phpvms_host"] for a in airlines):
        raise Fehler("Dieser phpVMS-Host gehoert schon einer anderen Airline")
    neu = [a for a in airlines if a["kennung"] != e["kennung"]] + [e]
    neu.sort(key=lambda a: (a["kennung"] != STAMM, a["kennung"]))
    if len(neu) > MAX:
        raise Fehler(f"Hoechstens {MAX} Airlines")
    zeilen = ",\n".join("  " + json.dumps(a, ensure_ascii=False) for a in neu)
    kopf = {k: v for k, v in d.items() if k != "airlines"}
    roh = json.dumps(kopf, ensure_ascii=False, indent=1)
    return roh[:-2] + ',\n "airlines": [\n' + zeilen + "\n ]\n}\n"


def neu_text(text: str) -> str:
    return (json.loads(text).get("paket", {}).get("neu_text") or "").strip()


def hinweis_setzen(text: str, satz: str, anhaengen: bool) -> str:
    zeile = re.compile(r'^(\s*"neu_text": )"(?:[^"\\]|\\.)*"', re.M)
    if len(zeile.findall(text)) != 1:
        raise Fehler("paket.neu_text nicht eindeutig gefunden")
    bisher = neu_text(text)
    if anhaengen and bisher and satz not in bisher:
        satz = bisher + " " + satz
    elif anhaengen and satz in bisher:
        satz = bisher
    neu = zeile.sub(lambda m: m.group(1) + json.dumps(satz, ensure_ascii=False), text)
    if neu_text(neu) != satz:
        raise Fehler("Hinweistext liess sich nicht setzen")
    return neu


def ohne_saetze_zu(text: str, namen, sprache: str) -> str:
    """Wartende Saetze dieser Airline (auch unter altem Namen) entfernen: beim
    zweiten Klick vor der Freigabe ersetzt der neue Satz den alten."""
    for vorlage in (HINWEIS[sprache], HINWEIS_GEAENDERT[sprache]):
        for name in namen:
            muster = re.escape(vorlage).replace(re.escape("{name}"), re.escape(name)).replace(re.escape("{datum}"), r"[^)]*")
            # Nur ganze Saetze: am Textanfang oder nach einem Satzende, sonst
            # traefe „VA …“ auch das Ende von „Alpha VA …“ (Pruefer-Randfall).
            # Satzende heisst Punkt UND Leerraum (eigene Hinweise trennen so),
            # sonst gaelte der Punkt in „S.A.“ als Satzende.
            text = re.sub(r"(?:^\s*|(?<=[.!?])\s+)" + muster, "", text)
    return text.strip()


def text_bei(commit: str, pfad: str) -> str:
    try:
        return subprocess.run(["git", "show", f"{commit}:{pfad}"], check=True, capture_output=True, text=True).stdout
    except (subprocess.CalledProcessError, OSError):
        return ""


def eintrag_in(text: str, kennung: str):
    try:
        return next((x for x in json.loads(text)["airlines"] if x.get("kennung") == kennung), None)
    except (ValueError, KeyError, TypeError):
        return None


def main(argv=None, heute=None) -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--kennung", required=True)
    p.add_argument("--angaben", required=True)
    p.add_argument("--basis-commit", default="")
    a = p.parse_args(argv)
    try:
        # Ohne Basis koennte ein wartender Hinweis still ueberschrieben werden.
        if not a.basis_commit or not text_bei(a.basis_commit, AIRLINES):
            raise Fehler("Zuletzt freigegebene Generation unbekannt (Basis-Commit fehlt)")
        d = json.load(open(a.angaben, encoding="utf-8"))
        if not isinstance(d, dict) or d.get("kennung") != a.kennung:
            raise Fehler("Angaben gehoeren nicht zu dieser Kennung")
        felder = {k: d.get(k) or "" for k in ("name", "phpvms_host", "farbe", "logo")}
        if not all(isinstance(v, str) for v in felder.values()):
            raise Fehler("Angaben ungueltig")
        e = eintrag(a.kennung, felder["name"], felder["phpvms_host"], felder["farbe"], felder["logo"])
        alt = open(AIRLINES, encoding="utf-8").read()
        neu = liste_schreiben(alt, e)
        if neu == alt:
            print(f"Unveraendert: {e['kennung']} ({e['name']}) steht schon so in der Liste")
            return 0
        freigegeben = eintrag_in(text_bei(a.basis_commit, AIRLINES), e["kennung"]) is not None
        bisher_name = (eintrag_in(alt, e["kennung"]) or {}).get("name", e["name"])
        tag = (heute or datetime.date.today()).strftime("%d.%m.%Y")
        vorlage = HINWEIS_GEAENDERT if freigegeben else HINWEIS
        basen = {s: neu_text(text_bei(a.basis_commit, pfad)) for s, pfad in TEXTE.items()}
        # Zweite Aenderung am Tag der Freigabe: gleicher Satz waere kein neuer
        # Hinweis (Pruefer-Hinweis 1) → laufende Nummer am Datum.
        n = 1
        while any(vorlage[s].format(name=e["name"], datum=tag if n == 1 else f"{tag} #{n}") in basen[s] for s in TEXTE):
            n += 1
        datum = tag if n == 1 else f"{tag} #{n}"
        texte = {}
        for s, pfad in TEXTE.items():
            jetzt = open(pfad, encoding="utf-8").read()
            basis = basen[s]
            # Wartet schon ein eigener Hinweis (anders als bei der Freigabe)? Dann
            # anhaengen, aber ohne einen frueheren Satz zu dieser Airline.
            anhaengen = basis != neu_text(jetzt)
            if anhaengen:
                rest = ohne_saetze_zu(neu_text(jetzt), {bisher_name, e["name"]}, s)
                jetzt = hinweis_setzen(jetzt, rest, False)
                anhaengen = rest != ""
            texte[s] = hinweis_setzen(jetzt, vorlage[s].format(name=e["name"], datum=datum), anhaengen)
            if neu_text(texte[s]) == basis:
                raise Fehler("Hinweistext unterscheidet sich nicht von der letzten Freigabe")
    except (Fehler, OSError, ValueError, KeyError) as x:
        print(f"Abgelehnt: {x}", file=sys.stderr)
        return 1
    open(AIRLINES, "w", encoding="utf-8").write(neu)
    for s, pfad in TEXTE.items():
        open(pfad, "w", encoding="utf-8").write(texte[s])
    art = "Angaben aktualisiert" if freigegeben else "aufnehmen"
    print(f"Airline {art}: {e['kennung']} ({e['name']}) -> {e['phpvms_host']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
