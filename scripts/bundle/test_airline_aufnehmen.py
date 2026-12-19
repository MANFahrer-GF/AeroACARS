"""python3 -I -m unittest discover -s scripts/bundle"""
import json
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import airline_aufnehmen as aa  # noqa: E402

WURZEL = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
LISTE = open(os.path.join(WURZEL, aa.AIRLINES), encoding="utf-8").read()
LOGO = "data:image/png;base64,iVBORw0KGgo="


class Eintrag(unittest.TestCase):
    def test_gueltig(self):
        e = aa.eintrag("abc", "Alpha VA", "Phpvms.Alpha.org", "#A1B2C3", LOGO)
        self.assertEqual(e, {"kennung": "abc", "name": "Alpha VA", "phpvms_host": "phpvms.alpha.org",
                             "farbe": "#a1b2c3", "logo": LOGO})

    def test_ohne_logo_und_farbe_fehlen_die_felder(self):
        self.assertEqual(aa.eintrag("abc", "A", "a.org", "", ""), {"kennung": "abc", "name": "A", "phpvms_host": "a.org"})

    def test_abgelehnt(self):
        faelle = [
            ("gsg", "X", "x.org", "", ""),            # Stamm nie ueber diesen Weg
            ("A1", "X", "x.org", "", ""),             # Grossbuchstabe
            ("1ab", "X", "x.org", "", ""),            # Ziffer vorn
            ("abc", "", "x.org", "", ""),             # Name leer
            ("abc", "X\n", "x.org", "", ""),          # Steuerzeichen
            ("abc", "Foo\x7fVA", "x.org", "", ""),    # DEL (Rust is_control)
            ("abc", "Foo\x85VA", "x.org", "", ""),    # C1-Steuerzeichen
            ("abc", "X", "https://x.org", "", ""),    # nur Hostname
            ("abc", "X", "x.org:8443", "", ""),       # kein Port
            ("abc", "X", "localhost", "", ""),        # ohne Punkt
            ("abc", "X", "live.kant.ovh", "", ""),    # feste Gegenstelle
            ("abc", "X", "x.org", "rot", ""),         # Farbe
            ("abc", "X", "x.org", "", "data:image/gif;base64,R0lG"),   # Typ
            ("abc", "X", "x.org", "", "data:image/png;base64,<svg>"),  # kein base64
            ("abc", "X", "x.org", "", "data:image/png;base64," + "A" * aa.LOGO_MAX),  # zu gross
        ]
        for f in faelle:
            with self.assertRaises(aa.Fehler, msg=str(f)):
                aa.eintrag(*f)


class Liste(unittest.TestCase):
    def test_vorhandener_eintrag_unveraendert_ergibt_dieselbe_datei(self):
        d = json.loads(LISTE)
        chg = next(a for a in d["airlines"] if a["kennung"] == "chg")
        self.assertEqual(aa.liste_schreiben(LISTE, chg), LISTE)

    def test_neue_airline_kommt_dazu_gsg_bleibt_vorn(self):
        neu = json.loads(aa.liste_schreiben(LISTE, aa.eintrag("abc", "Alpha VA", "a.org", "", "")))
        kennungen = [a["kennung"] for a in neu["airlines"]]
        self.assertEqual(kennungen[0], "gsg")
        self.assertIn("abc", kennungen)
        self.assertEqual(neu["notiz"], json.loads(LISTE)["notiz"])

    def test_aenderung_ersetzt_statt_doppelt(self):
        neu = json.loads(aa.liste_schreiben(LISTE, aa.eintrag("chg", "Chartergroup", "chartergroupva.dynns.com", "", "")))
        self.assertEqual([a["kennung"] for a in neu["airlines"]].count("chg"), 1)

    def test_host_einer_anderen_airline_abgelehnt(self):
        with self.assertRaises(aa.Fehler):
            aa.liste_schreiben(LISTE, aa.eintrag("abc", "X", "german-sky-group.eu", "", ""))


class Hinweis(unittest.TestCase):
    TEXT = '{\n "paket": {\n  "pin": "x",\n  "neu_text": "Alter \\"Text\\"."\n }\n}\n'

    def test_ersetzen(self):
        neu = aa.hinweis_setzen(self.TEXT, "Alpha ist wählbar.", anhaengen=False)
        self.assertEqual(aa.neu_text(neu), "Alpha ist wählbar.")
        self.assertIn('"pin": "x"', neu)

    def test_anhaengen_wenn_schon_ein_hinweis_wartet(self):
        neu = aa.hinweis_setzen(self.TEXT, "Alpha ist wählbar.", anhaengen=True)
        self.assertEqual(aa.neu_text(neu), 'Alter "Text". Alpha ist wählbar.')
        # Zweimal derselbe Knopf: Satz nicht doppelt.
        self.assertEqual(aa.neu_text(aa.hinweis_setzen(neu, "Alpha ist wählbar.", anhaengen=True)),
                         'Alter "Text". Alpha ist wählbar.')

    def test_echte_texte_haben_genau_einen_hinweis(self):
        for s, pfad in aa.TEXTE.items():
            t = open(os.path.join(WURZEL, pfad), encoding="utf-8").read()
            self.assertEqual(aa.neu_text(aa.hinweis_setzen(t, aa.HINWEIS[s].format(name="Alpha"), False)),
                             aa.HINWEIS[s].format(name="Alpha"))


class Regeln(unittest.TestCase):
    def test_feste_hosts_wie_im_client(self):
        # Gleiche Liste wie paket-endpunkte HOSTS (sonst laesst der Knopf zu, was der Client verwirft).
        quelle = open(os.path.join(WURZEL, "client/src-tauri/crates/paket-endpunkte/src/lib.rs"), encoding="utf-8").read()
        block = quelle[quelle.index("pub const HOSTS"):quelle.index("];", quelle.index("pub const HOSTS"))]
        import re
        self.assertEqual(set(re.findall(r'\("\w+", "([^"]+)"\)', block)), aa.FESTE_HOSTS)
        self.assertIn(f"pub const AIRLINES_MAX: usize = {aa.MAX};", quelle)
        self.assertIn("pub const AIRLINE_LOGO_MAX: usize = 96 * 1024;", quelle)


class Ablauf(unittest.TestCase):
    """main() wie im Ablauf: eigenes Mini-Repo mit freigegebener Basis (Pruefung 20.12., B2)."""

    def setUp(self):
        import datetime
        import shutil
        import subprocess
        import tempfile
        self.sp = subprocess
        self.alt = os.getcwd()
        self.ort = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.ort, True)
        self.addCleanup(os.chdir, self.alt)
        os.chdir(self.ort)
        os.makedirs("bundle/tabellen")
        os.makedirs("bundle/texte")
        self.schreiben(aa.AIRLINES, '{\n "notiz": "n",\n "airlines": [\n  {"kennung": "gsg", "name": "GSG", "phpvms_host": "german-sky-group.eu"}\n ]\n}\n')
        for pfad in aa.TEXTE.values():
            self.schreiben(pfad, '{\n  "paket": {\n    "neu_text": "Alter Hinweis."\n  }\n}\n')
        self.git("init", "-q")
        self.git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", "basis", "--allow-empty")
        self.git("add", "-A")
        self.git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "basis")
        self.basis = self.git("rev-parse", "HEAD").strip()
        self.heute = datetime.date(2026, 12, 20)

    def git(self, *a):
        return self.sp.run(["git", *a], check=True, capture_output=True, text=True).stdout

    def schreiben(self, pfad, text):
        open(pfad, "w", encoding="utf-8").write(text)

    def lauf(self, name="Alpha VA", host="phpvms.alpha.org", basis=None):
        self.schreiben("angaben.json", json.dumps({"kennung": "abc", "name": name, "phpvms_host": host}))
        return aa.main(["--kennung", "abc", "--angaben", "angaben.json", "--basis-commit", self.basis if basis is None else basis], heute=self.heute)

    def hinweis(self, s="de"):
        return aa.neu_text(open(aa.TEXTE[s], encoding="utf-8").read())

    def freigeben(self):
        self.git("add", "-A")
        self.git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "freigabe")
        self.basis = self.git("rev-parse", "HEAD").strip()

    def test_neue_airline_setzt_hinweis(self):
        self.assertEqual(self.lauf(), 0)
        self.assertEqual(self.hinweis(), "Alpha VA ist jetzt als Airline in AeroACARS wählbar.")
        self.assertIn("phpvms.alpha.org", open(aa.AIRLINES, encoding="utf-8").read())

    def test_zweite_aenderung_am_tag_der_freigabe(self):
        # Pruefer-Hinweis 1: gleicher Tag, gleicher Satz → frueher Abbruch „unterscheidet sich nicht“.
        self.assertEqual(self.lauf(), 0)
        self.freigeben()
        self.assertEqual(self.lauf(name="Alpha Virtual"), 0)
        self.freigeben()
        self.assertEqual(self.lauf(host="phpvms2.alpha.org", name="Alpha Virtual"), 0)
        self.assertEqual(self.hinweis(), "Angaben von Alpha Virtual in AeroACARS aktualisiert (20.12.2026 #2).")
        vorher = self.hinweis("it")
        self.freigeben()
        self.assertEqual(self.lauf(host="phpvms3.alpha.org", name="Alpha Virtual"), 0)
        self.assertNotEqual(self.hinweis("it"), vorher)   # hinweis.py verlangt nur: anders als die letzte Freigabe
        self.assertIn("20.12.2026", self.hinweis("it"))

    def test_name_zweimal_vor_freigabe_nur_ein_satz(self):
        # Pruefer-Hinweis 2: kein „Alpha VA ist jetzt …“ neben „Alpha Virtual ist jetzt …“.
        self.assertEqual(self.lauf(), 0)
        self.assertEqual(self.lauf(name="Alpha Virtual"), 0)
        self.assertEqual(self.hinweis(), "Alpha Virtual ist jetzt als Airline in AeroACARS wählbar.")

    def test_fremder_wartender_hinweis_bleibt_beim_umbenennen(self):
        self.schreiben(aa.TEXTE["de"], open(aa.TEXTE["de"], encoding="utf-8").read().replace("Alter Hinweis.", "Neue Karte."))
        self.assertEqual(self.lauf(), 0)
        self.assertEqual(self.lauf(name="Alpha Virtual"), 0)
        self.assertEqual(self.hinweis(), "Neue Karte. Alpha Virtual ist jetzt als Airline in AeroACARS wählbar.")

    def test_satz_einer_anderen_airline_bleibt_ganz(self):
        # Pruefer-Randfall: Name „VA“ ist das Ende von „Alpha VA“ → nichts verstümmeln.
        satz = "Alpha VA ist jetzt als Airline in AeroACARS wählbar."
        self.assertEqual(aa.ohne_saetze_zu(satz, {"VA"}, "de"), satz)
        self.assertEqual(aa.ohne_saetze_zu("Neu. " + satz, {"VA"}, "de"), "Neu. " + satz)
        self.assertEqual(aa.ohne_saetze_zu("Neu. VA ist jetzt als Airline in AeroACARS wählbar.", {"VA"}, "de"), "Neu.")
        # Name mit Punkt im Namen einer anderen Airline („A.“ in „S.A.“): bleibt ganz
        sa = "Iberia S.A. ist jetzt als Airline in AeroACARS wählbar."
        self.assertEqual(aa.ohne_saetze_zu(sa, {"A."}, "de"), sa)

    def test_unveraendert_fasst_nichts_an(self):
        self.assertEqual(self.lauf(), 0)
        self.freigeben()
        self.assertEqual(self.lauf(), 0)
        self.assertEqual(self.git("status", "--porcelain", "bundle"), "")   # keine neue Generation

    def test_aenderung_nach_freigabe_hat_neuen_hinweis(self):
        self.assertEqual(self.lauf(), 0)
        self.freigeben()
        self.assertEqual(self.lauf(name="Alpha Virtual"), 0)
        self.assertEqual(self.hinweis(), "Angaben von Alpha Virtual in AeroACARS aktualisiert (20.12.2026).")
        self.assertEqual(self.hinweis("en"), "Details of Alpha Virtual updated in AeroACARS (20.12.2026).")

    def test_wartender_hinweis_bleibt(self):
        self.schreiben(aa.TEXTE["de"], '{\n  "paket": {\n    "neu_text": "Neues Kabinenmodul."\n  }\n}\n')
        self.assertEqual(self.lauf(), 0)
        self.assertEqual(self.hinweis(), "Neues Kabinenmodul. Alpha VA ist jetzt als Airline in AeroACARS wählbar.")
        self.assertEqual(self.hinweis("en"), "Alpha VA can now be selected as an airline in AeroACARS.")

    def test_zweimal_vor_der_freigabe_ohne_doppelung(self):
        self.assertEqual(self.lauf(), 0)
        self.assertEqual(self.lauf(host="vms.alpha.org"), 0)
        self.assertEqual(self.hinweis(), "Alpha VA ist jetzt als Airline in AeroACARS wählbar.")
        self.assertIn("vms.alpha.org", open(aa.AIRLINES, encoding="utf-8").read())

    def test_ohne_basis_abgelehnt_und_nichts_geschrieben(self):
        vorher = open(aa.AIRLINES, encoding="utf-8").read()
        self.assertEqual(self.lauf(basis=""), 1)
        self.assertEqual(self.lauf(basis="0" * 40), 1)
        self.assertEqual(open(aa.AIRLINES, encoding="utf-8").read(), vorher)
        self.assertEqual(self.hinweis(), "Alter Hinweis.")


if __name__ == "__main__":
    unittest.main()
