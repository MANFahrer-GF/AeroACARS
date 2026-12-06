"""python3 -I -m unittest discover -s scripts/bundle"""
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import freigabeweg as fw  # noqa: E402


def m(**dateien):
    return {"files": [{"path": p.replace("__", "/"), "sha256": h} for p, h in dateien.items()]}


class Freigabeweg(unittest.TestCase):
    def lauf(self, neu, alt, *schalter):
        with tempfile.TemporaryDirectory() as d:
            pn, pa = os.path.join(d, "neu.json"), os.path.join(d, "alt.json")
            json.dump(neu, open(pn, "w"))
            if alt is not None:
                json.dump(alt, open(pa, "w"))
            return fw.main(["", *schalter, pn, pa])

    def test_nur_ourairports_geaendert_ohne_freigabe(self):
        self.assertEqual(self.lauf(m(ourairports__runways_csv="b", texte__de="t"), m(ourairports__runways_csv="a", texte__de="t")), 0)

    def test_anderes_geaendert_braucht_freigabe(self):
        self.assertEqual(self.lauf(m(ourairports__runways_csv="b", texte__de="neu"), m(ourairports__runways_csv="a", texte__de="t")), 1)

    def test_datei_dazu_oder_weg_braucht_freigabe(self):
        self.assertEqual(self.lauf(m(ourairports__x="a", modul="w"), m(ourairports__x="a")), 1)
        self.assertEqual(self.lauf(m(ourairports__x="a"), m(ourairports__x="a", modul="w")), 1)

    def test_kein_veroeffentlichter_stand_braucht_freigabe(self):
        self.assertEqual(self.lauf(m(ourairports__x="a"), None), 1)

    # 19.11.2026: ein Versions-Commit erzeugte eine Generation ohne neuen Inhalt.
    def test_unveraendert_nur_bei_gleichem_inhalt(self):
        gleich = m(ourairports__x="a", ui__index_html="u")
        self.assertEqual(self.lauf(gleich, gleich, "--unveraendert"), 0)
        self.assertEqual(self.lauf(m(ourairports__x="b", ui__index_html="u"), gleich, "--unveraendert"), 1, "auch OurAirports zaehlt")
        self.assertEqual(self.lauf(m(ourairports__x="a"), gleich, "--unveraendert"), 1, "fehlende Datei")
        self.assertEqual(self.lauf(gleich, None, "--unveraendert"), 1, "ohne veroeffentlichten Stand weiterbauen")

    def test_manifest_feld_zaehlt(self):
        # 06.12.2026: Generation 120 trug score_version 27, das Modul rechnete 28.
        # Die Korrektur aendert nur das Manifest-Feld und muss eine Generation erzeugen.
        alt = {**m(module__bewertung_wasm="w"), "score_version": 27, "requires": ["a-1"]}
        neu = {**alt, "score_version": 28}
        self.assertEqual(self.lauf(neu, alt, "--unveraendert"), 1, "Fassung geaendert")
        self.assertEqual(self.lauf(neu, alt), 1, "Fassung braucht Freigabe")
        self.assertEqual(self.lauf({**alt, "requires": ["a-1", "b-1"]}, alt, "--unveraendert"), 1, "requires")
        self.assertEqual(self.lauf({**alt, "generation": 9, "created_at": "x"}, alt, "--unveraendert"), 0, "Generation/Zeit zaehlen nicht")


if __name__ == "__main__":
    unittest.main()
