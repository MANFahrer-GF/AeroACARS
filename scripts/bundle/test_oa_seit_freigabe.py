import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import oa_seit_freigabe as oa  # noqa: E402


class NurOurAirports(unittest.TestCase):
    def test_nur_oa(self):
        self.assertTrue(oa.nur_ourairports(["bundle/ourairports/airports.json", "scripts/ourairports/stand.txt", "docs/x.md"]))

    def test_andere_paketdatei(self):
        self.assertFalse(oa.nur_ourairports(["bundle/ourairports/airports.json", "bundle/tabellen/airlines.json"]))
        self.assertFalse(oa.nur_ourairports(["bundle/ourairports/a.json", "client/src/App.tsx"]))

    def test_leer_oder_ohne_paketpfad(self):
        self.assertFalse(oa.nur_ourairports([]))
        self.assertFalse(oa.nur_ourairports(["docs/x.md"]))

    def test_kein_praefix_trick(self):
        # „bundle-x“ ist kein Paket-Pfad, „bundle/ourairports-x/“ nicht OurAirports
        self.assertFalse(oa.nur_ourairports(["bundle/ourairports-x/a.json"]))

    def test_ohne_basis_freigabe(self):
        alt = oa.notiz.basis_von_github
        oa.notiz.basis_von_github = lambda: None
        try:
            self.assertEqual(oa.main(), 1)
        finally:
            oa.notiz.basis_von_github = alt


if __name__ == "__main__":
    unittest.main()
