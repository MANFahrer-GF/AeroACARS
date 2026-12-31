"""Tests fuer den OurAirports-Wochenlauf: python3 -I -m unittest discover scripts/ourairports"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import aktualisieren as oa  # noqa: E402

AP_KOPF = "ident,type,latitude_deg,longitude_deg\n"
RW_KOPF = '"id","airport_ref","airport_ident","length_ft","width_ft","le_ident","le_heading_degT","he_ident"\n'


def ap(zeilen):
    return AP_KOPF + "".join(f"{i},{t},{la},{lo}\n" for i, t, la, lo in zeilen)


def rw(zeilen):
    return RW_KOPF + "".join(f'"1","1","{a}","{l}","150","{le}","{h}","{he}"\n' for a, l, le, h, he in zeilen)


# 1000 Fuellplaetze, damit kleine Aenderungen unter den Anzahl-Schwellen bleiben.
FUELL = [(f"X{n:04d}", "small_airport", 10 + n / 1000, 10) for n in range(1000)]
BASIS_AP = FUELL + [("EDDF", "large_airport", 50.0333, 8.5706)]
BASIS_RW = [(f"X{n:04d}", 3000, "09", 90, "27") for n in range(1000)] + [("EDDF", 13123, "07C", 69.9, "25C")]
GSG = {"EDDF"}


def bahn(platz, le, he, laenge, kurs, a=(50.0, 8.0), b=(50.0, 8.05), nr="1", gegen="", zu="0"):
    k = oa.RUNWAYS_KOPF.replace('"', "").split(",")
    w = dict(id=nr, airport_ref="1", airport_ident=platz, length_ft=str(laenge), le_ident=le, he_ident=he, le_heading_degT=str(kurs), he_heading_degT=str(gegen), closed=zu,
             le_latitude_deg=str(a[0]), le_longitude_deg=str(a[1]), he_latitude_deg=str(b[0]), he_longitude_deg=str(b[1]))
    return ",".join(x if n in ("id", "airport_ref") else f'"{x}"' for n in k for x in [w.get(n, "")])


class Belegt(unittest.TestCase):
    """31.12.2026: Was sich an den Koordinaten belegt, haelt nicht an."""

    def gruende(self, alt, neu):
        text = lambda z: "\n".join([oa.RUNWAYS_KOPF] + z) + "\n"  # noqa: E731
        return oa.pruefen(ap(BASIS_AP), ap(BASIS_AP), text(alt), text(neu), GSG)

    def test_kurs_nach_koordinaten(self):
        alt = [bahn("EDDF", "09", "27", 11700, 104)]
        self.assertEqual(self.gruende(alt, [bahn("EDDF", "09", "27", 11700, 90)]), [])
        self.assertTrue(any("Kurs" in g for g in self.gruende(alt, [bahn("EDDF", "09", "27", 11700, 60)])))

    def test_umbenannt_nur_bei_gleicher_lage_und_laenge(self):
        alt = [bahn("EDDF", "09", "27", 11700, 90)]
        halt = lambda neu: any("umbenannt" in g for g in self.gruende(alt, neu))  # noqa: E731
        self.assertFalse(halt([bahn("EDDF", "10", "28", 11700, 90)]))
        self.assertTrue(halt([bahn("EDDF", "10", "28", 9000, 90)]))
        self.assertTrue(halt([bahn("EDDF", "10", "28", 11700, 90, a=(50.01, 8.0), b=(50.01, 8.05))]))

    def test_falsche_bahnen_gehen_nicht_als_belegt_durch(self):
        alt = [bahn("EDDF", "09", "27", 11700, 90)]
        a, b = (50.0, 8.0), (50.0, 8.05)
        for neu in [bahn("EDDF", "09L", "27R", 11700, 270), bahn("EDDF", "09L", "27R", 11700, ""), bahn("EDDF", "27", "09", 11700, 90),
                    bahn("EDDF", "18", "36", 11700, 90), bahn("EDDF", "09", "27", 11700, 270, a=b, b=a),
                    bahn("EDDF", "09", "27", 11700, 0, a=(51.0, 8.0), b=(51.03, 8.0)), bahn("EDDF", "09", "27", 11700, "")]:
            self.assertTrue(self.gruende(alt, [neu]), neu)

    def test_zusaetzliche_bahn_darf_sich_nicht_widersprechen(self):
        alt = [bahn("EDDF", "09", "27", 11700, 90)]
        quer = lambda kurs: alt + [bahn("EDDF", "18", "36", 9000, kurs, a=(50.0, 8.0), b=(49.97, 8.0))]  # noqa: E731
        self.assertTrue(any("nicht belegt" in g for g in self.gruende(alt, quer(90))))
        for kurs in (180, ""):
            self.assertFalse([g for g in self.gruende(alt, quer(kurs)) if oa.grund_platz(g)], kurs)

    def test_geschlossen_ist_ein_grund(self):
        alt = [bahn("EDDF", "09", "27", 11700, 90)]
        self.assertTrue(any("geschlossen" in g for g in self.gruende(alt, [bahn("EDDF", "09", "27", 11700, 90, zu="1")])))
        self.assertTrue(self.gruende(alt, [bahn("EDDF", "10", "28", 11700, 90, zu="1")]))

    def test_kurs_des_zweiten_endes(self):
        alt = [bahn("EDDF", "09", "27", 11700, 104, gegen=284)]
        self.assertEqual(self.gruende(alt, [bahn("EDDF", "09", "27", 11700, 90, gegen=270)]), [])
        self.assertTrue(self.gruende(alt, [bahn("EDDF", "09", "27", 11700, 90, gegen=90)]))
        alt = [bahn("EDDF", "09", "27", 11700, 90, gegen=270)]
        self.assertEqual(self.gruende(alt, [bahn("EDDF", "10", "28", 11700, 90, gegen=270)]), [])
        self.assertTrue(self.gruende(alt, [bahn("EDDF", "10", "28", 11700, 90, gegen=90)]))
        self.assertTrue(any("Gegenkurs" in g for g in self.gruende(alt, [bahn("EDDF", "09", "27", 11700, 90, gegen=90)])))

    def test_typwechsel_verdeckt_keine_verschiebung(self):
        neu = FUELL + [("EDDF", "medium_airport", 50.0533, 8.5706)]
        g = oa.pruefen(ap(BASIS_AP), ap(neu), rw(BASIS_RW), rw(BASIS_RW), GSG)
        self.assertTrue(any("Typ" in x for x in g) and any("verschoben" in x for x in g), g)


class Zurueckhalten(unittest.TestCase):
    def test_zeilen_bleiben_an_ihrer_stelle(self):
        alt, neu = "k\nA,1\nB,1\nB,2\nC,1\n", "k\nA,9\nB,9\nC,9\n"
        self.assertEqual(oa.zurueckhalten(alt, neu, {"B"}, oa.kennung_airports), "k\nA,9\nB,1\nB,2\nC,9\n")
        self.assertEqual(oa.zurueckhalten(alt, "k\nA,9\n", {"B"}, oa.kennung_airports), "k\nA,9\nB,1\nB,2\n")
        self.assertEqual(oa.zurueckhalten(alt, neu, set(), oa.kennung_airports), neu)

    def test_zwilling_wird_mit_gehalten(self):
        roh = oa.AIRPORTS_KOPF_ROH + "\n" + '1,"SPIM","large_airport","",-12,-77,,"","","","","yes","SPJC","","","","","",""\n'
        rw_ = "\n".join([oa.RUNWAYS_KOPF, bahn("SPIM", "16", "34", 11506, 150)]) + "\n"
        self.assertEqual(oa.zwillinge({"SPJC"}, roh, oa.RUNWAYS_KOPF, oa.RUNWAYS_KOPF), {"SPIM", "SPJC"})
        self.assertEqual(oa.zwillinge({"SPJC"}, oa.AIRPORTS_KOPF_ROH, oa.runways_umsetzen(rw_, roh), oa.RUNWAYS_KOPF), {"SPIM", "SPJC"})
        self.assertEqual(oa.zwillinge({"EDDF"}, roh, rw_, rw_), {"EDDF"})

    def test_gehaltener_platz_bleibt_ohne_live_liste_gehalten(self):
        rc, eddf, eddm, _, _ = self.lauf(gsg="EDDM\n", gehalten="GSG-Bahn EDDF 09/27: Laenge 11700 -> 9000 ft\n")
        self.assertEqual((rc, eddf, eddm), (0, "11700", "13000"))
        self.assertEqual(self.neu_gehalten, "GSG-Bahn EDDM 08/26: Laenge 13000 -> 10000 ft\n")
        self.assertIn("GSG-Bahn EDDF 09/27: Laenge 11700 -> 9000 ft\n", self.gehalten)

    def lauf(self, geprueft="", gsg="EDDF\nEDDM\n", gehalten=""):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            schreib = lambda n, t: open(os.path.join(d, n), "w", encoding="utf-8").write(t)  # noqa: E731
            os.mkdir(os.path.join(d, "roh"))
            roh = lambda typ, la: oa.AIRPORTS_KOPF_ROH + "\n" + "".join(  # noqa: E731
                f'{n},"{i}","{t}","",{b},8,,"","","","","no","","","","","","",""\n'
                for n, i, t, b in [(1, "EDDF", "large_airport", 50), (2, "EDDM", "large_airport", 48), (3, "XXXX", typ, la)])
            rwt = lambda f, m: "\n".join([oa.RUNWAYS_KOPF, bahn("EDDF", "09", "27", f, 90), bahn("EDDM", "08", "26", m, 90, nr="2")]) + "\n"  # noqa: E731
            schreib("airports.csv", oa.airports_umsetzen(roh("small_airport", 10)))
            schreib("runways.csv", rwt(11700, 13000))
            schreib("roh/airports.csv", roh("heliport", 10))
            schreib("roh/runways.csv", rwt(9000, 10000))
            schreib("gsg.txt", gsg)
            schreib("gehalten.txt", gehalten)
            schreib("geprueft.txt", "# Vermerk\n" + geprueft)
            rc = oa.main(["--ziel", d, "--roh-ordner", os.path.join(d, "roh"), "--gsg", os.path.join(d, "gsg.txt"),
                          "--geprueft", os.path.join(d, "geprueft.txt"), "--bericht", os.path.join(d, "b.md"),
                          "--gehalten", os.path.join(d, "gehalten.txt"), "--neu-gehalten", os.path.join(d, "neu.txt")])
            lies = lambda n: open(os.path.join(d, n), encoding="utf-8").read()  # noqa: E731
            r = oa.bahnen(lies("runways.csv"))
            self.gehalten, self.neu_gehalten = lies("gehalten.txt"), lies("neu.txt")
            return rc, r[("EDDF", "09", "27")]["length_ft"], r[("EDDM", "08", "26")]["length_ft"], lies("airports.csv"), lies("b.md")

    def test_auffaelliger_platz_haelt_die_anderen_nicht_auf(self):
        rc, eddf, eddm, plaetze, bericht = self.lauf("GSG-Bahn EDDM 08/26: Laenge 13000 -> 10000 ft\n")
        self.assertEqual((rc, eddf, eddm), (0, "11700", "10000"))
        self.assertIn("XXXX,heliport", plaetze)
        self.assertIn("behalten ihre bisherigen Daten", bericht)
        self.assertIn("GSG-Bahn EDDF 09/27: Laenge 11700 -> 9000 ft", bericht)


class Pruefen(unittest.TestCase):
    def gruende(self, neu_ap=BASIS_AP, neu_rw=BASIS_RW):
        return oa.pruefen(ap(BASIS_AP), ap(neu_ap), rw(BASIS_RW), rw(neu_rw), GSG)

    def test_unveraendert_kein_halt(self):
        self.assertEqual(self.gruende(), [])

    def test_kleine_aenderung_ausserhalb_gsg_kein_halt(self):
        neu = BASIS_AP + [("NEU1", "heliport", 1, 1)]
        verschoben = [(i, t, la + (0.05 if i == "X0001" else 0), lo) for i, t, la, lo in neu]
        self.assertEqual(self.gruende(neu_ap=verschoben), [])

    def test_gsg_flughafen_entfernt(self):
        self.assertTrue(any("EDDF entfernt" in g for g in self.gruende(neu_ap=FUELL)))

    def test_gsg_flughafen_typ_geaendert(self):
        neu = FUELL + [("EDDF", "medium_airport", 50.0333, 8.5706)]
        self.assertTrue(any("EDDF: Typ" in g for g in self.gruende(neu_ap=neu)))

    def test_gsg_flughafen_verschoben(self):
        neu = FUELL + [("EDDF", "large_airport", 50.0533, 8.5706)]
        self.assertTrue(any("EDDF um >" in g for g in self.gruende(neu_ap=neu)))

    def test_gsg_bahn_laenge_kurs_und_umbenennung(self):
        laenger = BASIS_RW[:-1] + [("EDDF", 15000, "07C", 69.9, "25C")]
        self.assertTrue(any("Laenge" in g for g in self.gruende(neu_rw=laenger)))
        gedreht = BASIS_RW[:-1] + [("EDDF", 13123, "07C", 76.0, "25C")]
        self.assertTrue(any("Kurs" in g for g in self.gruende(neu_rw=gedreht)))
        umbenannt = BASIS_RW[:-1] + [("EDDF", 13123, "08C", 69.9, "26C")]
        self.assertTrue(any("entfernt oder umbenannt" in g for g in self.gruende(neu_rw=umbenannt)))

    def test_kurs_ueber_null_grad_ist_kleine_aenderung(self):
        alt = BASIS_RW[:-1] + [("EDDF", 13123, "36", 359.0, "18")]
        neu = BASIS_RW[:-1] + [("EDDF", 13123, "36", 1.0, "18")]
        self.assertEqual(oa.pruefen(ap(BASIS_AP), ap(BASIS_AP), rw(alt), rw(neu), GSG), [])

    def test_massenloeschung_und_zu_viele_verschiebungen(self):
        self.assertTrue(any("Flughaefen:" in g for g in self.gruende(neu_ap=BASIS_AP[:900])))
        viele = [(i, t, la + 0.05, lo) if i != "EDDF" else (i, t, la, lo) for i, t, la, lo in BASIS_AP[:150]] + BASIS_AP[150:]
        self.assertTrue(any("verschoben (hoechstens" in g for g in self.gruende(neu_ap=viele)))

    def test_kopfzeile_geaendert(self):
        self.assertTrue(any("Kopfzeile" in g for g in oa.pruefen(ap(BASIS_AP), "x\n", rw(BASIS_RW), rw(BASIS_RW), GSG)))

    def test_rohe_kopfzeile_airports(self):
        basis = (ap(BASIS_AP), ap(BASIS_AP), rw(BASIS_RW), rw(BASIS_RW), GSG)
        self.assertEqual(oa.pruefen(*basis, oa.AIRPORTS_KOPF_ROH + "\r"), [])
        neu = oa.AIRPORTS_KOPF_ROH + ',"neue_spalte"'
        self.assertTrue(any("roh" in g for g in oa.pruefen(*basis, neu)))

    def test_feste_kopfzeile_runways(self):
        # Auch wenn alter und neuer Stand dieselbe falsche Kopfzeile haben.
        basis = (ap(BASIS_AP), ap(BASIS_AP), rw(BASIS_RW), rw(BASIS_RW), GSG, None)
        self.assertTrue(any("runways.csv: Kopfzeile nicht" in g for g in oa.pruefen(*basis, oa.RUNWAYS_KOPF)))
        self.assertEqual(oa.pruefen(*basis, RW_KOPF.strip()), [])
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../bundle/ourairports/runways.csv"), encoding="utf-8") as f:
            self.assertEqual(f.readline().rstrip("\n"), oa.RUNWAYS_KOPF)

    def test_jede_anzahl_schwelle(self):
        # Flughaefen: +2 % haelt nicht, darueber Halt (1001 Plaetze).
        plus = [(f"N{n:03d}", "small_airport", 1, 1) for n in range(21)]
        self.assertFalse(any("Flughaefen:" in g for g in self.gruende(neu_ap=BASIS_AP + plus[:20])))
        self.assertTrue(any("Flughaefen:" in g for g in self.gruende(neu_ap=BASIS_AP + plus)))
        # Bahnen: -0,5 % haelt nicht, darueber Halt; +2 % ebenso.
        self.assertFalse(any("Bahnen:" in g for g in self.gruende(neu_rw=BASIS_RW[5:])))
        self.assertTrue(any("Bahnen:" in g for g in self.gruende(neu_rw=BASIS_RW[6:])))
        mehr = [(f"N{n:03d}", 3000, "09", 90, "27") for n in range(21)]
        self.assertFalse(any("Bahnen:" in g for g in self.gruende(neu_rw=BASIS_RW + mehr[:20])))
        self.assertTrue(any("Bahnen:" in g for g in self.gruende(neu_rw=BASIS_RW + mehr)))
        # Verschiebungen: 100 haelt nicht, 101 Halt.
        def schiebe(n):
            return [(i, t, la + 0.05, lo) if k < n else (i, t, la, lo) for k, (i, t, la, lo) in enumerate(BASIS_AP)]
        self.assertFalse(any("verschoben (hoechstens" in g for g in self.gruende(neu_ap=schiebe(100))))
        self.assertTrue(any("verschoben (hoechstens" in g for g in self.gruende(neu_ap=schiebe(101))))


class Lauf(unittest.TestCase):
    def test_stand_wird_nur_bei_neuem_stand_geschrieben(self):
        import tempfile
        from unittest import mock
        mock.patch.object(oa, "RUNWAYS_KOPF", RW_KOPF.strip()).start()
        self.addCleanup(mock.patch.stopall)
        with tempfile.TemporaryDirectory() as d:
            ziel, roh = os.path.join(d, "ziel"), os.path.join(d, "roh")
            os.mkdir(ziel)
            os.mkdir(roh)
            zeile = '"1","EDDF","large_airport","Frankfurt","50.0333","8.5706"' + ",x" * 13 + "\n"
            with open(os.path.join(roh, "airports.csv"), "w") as f:
                f.write(oa.AIRPORTS_KOPF_ROH + "\n" + zeile)
            with open(os.path.join(roh, "runways.csv"), "w") as f:
                f.write(rw([("EDDF", 13123, "07C", 69.9, "25C")]))
            with open(os.path.join(ziel, "airports.csv"), "w") as f:
                f.write(oa.airports_umsetzen(oa.AIRPORTS_KOPF_ROH + "\n" + zeile))
            with open(os.path.join(ziel, "runways.csv"), "w") as f:
                f.write(rw([("EDDF", 13123, "07C", 69.9, "25C")]))
            stand = os.path.join(d, "stand.txt")
            args = ["--ziel", ziel, "--roh-ordner", roh, "--commit", "abc123", "--stand", stand]
            self.assertEqual(oa.main(args), 0)
            self.assertFalse(os.path.exists(stand))  # kein Unterschied: nichts geschrieben
            with open(os.path.join(roh, "runways.csv"), "w") as f:
                f.write(rw([("EDDF", 13200, "07C", 69.9, "25C")]))
            self.assertEqual(oa.main(args), 0)
            with open(stand) as f:
                self.assertEqual(f.read(), "abc123\n")


class GsgListe(unittest.TestCase):
    """Aktuelle Liste von live, Rueckfall auf die feste Datei (P-9.42)."""

    def setUp(self):
        import tempfile
        from unittest import mock
        d = tempfile.mkdtemp()
        self.fest = os.path.join(d, "gsg.txt")
        with open(self.fest, "w") as f:
            f.write("EDDF\nEDDM\n")
        self.mock = mock

    def mit_antwort(self, antwort):
        def abrufen(url):
            if isinstance(antwort, Exception):
                raise antwort
            return antwort
        with self.mock.patch.object(oa, "abrufen", abrufen):
            return oa.gsg_flughaefen("https://live.invalid/api/oeffentlich/gsg-flughaefen", self.fest)

    def test_live_liste_ergaenzt_feste(self):
        gsg, vermerk = self.mit_antwort('{"tage": 90, "stand": 1, "icao": ["KJFK", "egll", "x", 5]}')
        self.assertEqual(gsg, {"KJFK", "EGLL", "EDDF", "EDDM"})
        self.assertIn("aktuelle Liste von live (2)", vermerk)

    def test_rueckfall_bei_netzfehler(self):
        gsg, vermerk = self.mit_antwort(OSError("404 Not Found"))
        self.assertEqual(gsg, {"EDDF", "EDDM"})
        self.assertIn("fehlgeschlagen", vermerk)
        self.assertIn("feste Liste genutzt (2)", vermerk)

    def test_rueckfall_bei_leerer_oder_kaputter_antwort(self):
        # Eine leere Live-Liste darf die GSG-Schwellen nicht still abschalten.
        for antwort in ('{"icao": []}', '{"icao": ["ZZ", null]}', "<html>Fehler</html>", "[]", '{"icao": "EDDF"}'):
            gsg, vermerk = self.mit_antwort(antwort)
            self.assertEqual(gsg, {"EDDF", "EDDM"}, antwort)
            self.assertIn("feste Liste genutzt", vermerk, antwort)

    def test_rueckfall_bei_zu_kurzer_liste(self):
        with open(self.fest, "w") as f:
            f.write("EDDF\nEDDM\nEDDH\nEDDK\nEDDL\n")
        gsg, vermerk = self.mit_antwort('{"icao": ["KJFK", "EGLL"]}')
        self.assertEqual(gsg, {"EDDF", "EDDM", "EDDH", "EDDK", "EDDL"})
        self.assertIn("nur 2 Codes", vermerk)
        # Gegenprobe: ab der Haelfte gilt die Live-Liste.
        gsg, _ = self.mit_antwort('{"icao": ["KJFK", "EGLL", "LFPG"]}')
        self.assertEqual(gsg, {"KJFK", "EGLL", "LFPG", "EDDF", "EDDM", "EDDH", "EDDK", "EDDL"})

    def test_ohne_url_feste_liste(self):
        gsg, vermerk = oa.gsg_flughaefen(None, self.fest)
        self.assertEqual(gsg, {"EDDF", "EDDM"})
        self.assertEqual(vermerk, "GSG-Flughaefen: feste Liste (2)")

    def test_vermerk_im_bericht_auch_ohne_unterschied(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            ziel, roh = os.path.join(d, "ziel"), os.path.join(d, "roh")
            os.mkdir(ziel)
            os.mkdir(roh)
            zeile = '"1","EDDF","large_airport","Frankfurt","50.0333","8.5706"' + ",x" * 13 + "\n"
            for o in (roh, ziel):
                with open(os.path.join(o, "runways.csv"), "w") as f:
                    f.write(rw([("EDDF", 13123, "07C", 69.9, "25C")]))
            with open(os.path.join(roh, "airports.csv"), "w") as f:
                f.write(oa.AIRPORTS_KOPF_ROH + "\n" + zeile)
            with open(os.path.join(ziel, "airports.csv"), "w") as f:
                f.write(oa.airports_umsetzen(oa.AIRPORTS_KOPF_ROH + "\n" + zeile))
            bericht = os.path.join(d, "bericht.md")
            with self.mock.patch.object(oa, "abrufen", side_effect=OSError("weg")):
                rc = oa.main(["--ziel", ziel, "--roh-ordner", roh, "--gsg", self.fest,
                              "--gsg-url", "https://live.invalid/x", "--bericht", bericht])
            self.assertEqual(rc, 0)
            with open(bericht) as f:
                text = f.read()
            self.assertIn("Abruf von live fehlgeschlagen", text)
            self.assertIn("Kein Unterschied", text)

    def test_live_liste_wirkt_auf_die_pruefung(self):
        # Gegenprobe: KJFK steht nur in der Live-Liste; seine Entfernung haelt
        # den Lauf nur an, wenn die Live-Liste tatsaechlich verwendet wird.
        alt = ap(BASIS_AP + [("KJFK", "large_airport", 40.64, -73.78)])
        gsg_live, _ = self.mit_antwort('{"icao": ["KJFK"]}')
        gsg_fest, _ = self.mit_antwort(OSError("weg"))
        self.assertIn("GSG-Flughafen KJFK entfernt", oa.pruefen(alt, ap(BASIS_AP), rw(BASIS_RW), rw(BASIS_RW), gsg_live))
        self.assertEqual(oa.pruefen(alt, ap(BASIS_AP), rw(BASIS_RW), rw(BASIS_RW), gsg_fest), [])


class Umsetzen(unittest.TestCase):
    def test_vier_spalten_werte_unveraendert(self):
        roh = '"id","ident","type","name","latitude_deg","longitude_deg"\n"1","EDDF","large_airport","Frankfurt, Main","50.0333","8.5706"\n'
        self.assertEqual(oa.airports_umsetzen(roh), AP_KOPF + "EDDF,large_airport,50.0333,8.5706\n")

    def test_fehlende_spalte(self):
        with self.assertRaises(ValueError):
            oa.airports_umsetzen('"id","ident"\n"1","EDDF"\n')


ROH_AP_KOPF = '"id","ident","type","name","latitude_deg","longitude_deg","icao_code","gps_code"\n'
ROH_RW_KOPF = '"id","airport_ref","airport_ident","length_ft","le_ident","he_ident"\n'


class IcaoStattKennung(unittest.TestCase):
    """Sichtung 19.11.2026: Lima steht in OurAirports als SPIM (icao_code SPJC);
    der Client sah im Anflug auf SPJC einen Divert nach „SPIM“."""

    ROH_AP = ROH_AP_KOPF + (
        '"6217","SPIM","large_airport","Jorge Chavez","-12.0219","-77.114305","SPJC","SPJC"\n'
        '"1","EDDF","large_airport","Frankfurt","50.0333","8.5706","EDDF","EDDF"\n'
        '"2","FAHT","medium_airport","Eastgate","-24.36","31.04","FAHS","FAHS"\n'
        '"3","FAHS","closed","Non-Existent","-24.4","31.0","",""\n'
        '"4","OLD1","small_airport","Alt","1","1","NEW1",""\n'
        '"5","NEW1","small_airport","Belegt","2","2","",""\n'
        '"6","AU-0539","large_airport","Western Sydney","-33.9","150.7","YSWS",""\n'
        '"7","XX-1","small_airport","Kein Code","3","3","",""\n'
        '"8","BAD1","small_airport","Ungueltig","4","4","ab-1",""\n')
    ROH_RW = ROH_RW_KOPF + (
        '238150,6217,"SPIM",11506,"16L","34R"\n'
        '1,1,"EDDF",13123,"07C","25C"\n'
        '2,2,"FAHT",8000,"04","22"\n'
        '3,3,"FAHS",1000,"01","19"\n'
        '4,4,"OLD1",2000,"09","27"\n')

    def test_icao_ersetzt_die_kennung(self):
        aus = oa.airports_umsetzen(self.ROH_AP)
        zeilen = aus.split("\n")
        self.assertIn("SPJC,large_airport,-12.0219,-77.114305", zeilen)
        self.assertIn("YSWS,large_airport,-33.9,150.7", zeilen)
        self.assertIn("SPIM,large_airport,-12.0219,-77.114305", zeilen, "alte ICAO-Kennung bleibt als Zweitzeile")
        self.assertIn("AU-0539,large_airport,-33.9,150.7", zeilen, "jede alte Kennung bleibt")
        self.assertIn("EDDF,large_airport,50.0333,8.5706", zeilen)
        self.assertIn("XX-1,small_airport,3,3", zeilen, "ohne icao_code bleibt die Kennung")
        self.assertIn("BAD1,small_airport,4,4", zeilen, "ungueltiger icao_code wird nicht uebernommen")

    def test_belegter_code_bleibt_wie_geliefert_auch_geschlossen(self):
        # FAHS: die richtigen Bahnen haengen an der geschlossenen Zeile.
        zeilen = oa.airports_umsetzen(self.ROH_AP).split("\n")
        self.assertIn("FAHT,medium_airport,-24.36,31.04", zeilen)
        self.assertIn("FAHS,closed,-24.4,31.0", zeilen)
        self.assertEqual(sum(1 for z in zeilen if z.startswith("FAHS,")), 1)

    def test_echte_kollision_behaelt_die_kennung(self):
        zeilen = oa.airports_umsetzen(self.ROH_AP).split("\n")
        self.assertIn("OLD1,small_airport,1,1", zeilen)
        self.assertIn("NEW1,small_airport,2,2", zeilen)

    def test_neue_zeile_steht_hinter_der_alten(self):
        ap = oa.airports_umsetzen(self.ROH_AP)
        self.assertLess(ap.index("SPIM,"), ap.index("SPJC,"))
        rw = oa.runways_umsetzen(self.ROH_RW, self.ROH_AP)
        self.assertLess(rw.index('"SPIM"'), rw.index('"SPJC"'))

    def test_bahnen_wandern_mit(self):
        aus = oa.runways_umsetzen(self.ROH_RW, self.ROH_AP)
        self.assertIn('238150,6217,"SPJC",11506,"16L","34R"', aus.split("\n"))
        self.assertIn('238150,6217,"SPIM",11506,"16L","34R"', aus.split("\n"), "Bahnen auch unter der alten Kennung")
        self.assertIn('3,3,"FAHS",1000,"01","19"', aus.split("\n"), "Bahnen des geschlossenen Platzes bleiben")
        self.assertNotIn('2,2,"FAHS"', aus)
        self.assertIn('4,4,"OLD1",2000,"09","27"', aus.split("\n"))
        self.assertTrue(aus.startswith(ROH_RW_KOPF))

    def test_derselbe_code_nur_einmal(self):
        roh = ROH_AP_KOPF + '"1","AA-1","small_airport","A","1","1","ZZZZ",""\n"2","AA-2","small_airport","B","2","2","ZZZZ",""\n'
        zeilen = oa.airports_umsetzen(roh).split("\n")
        self.assertIn("ZZZZ,small_airport,1,1", zeilen)
        self.assertIn("AA-2,small_airport,2,2", zeilen)

    def test_ohne_icao_spalte_unveraendert(self):
        roh = '"id","ident","type","name","latitude_deg","longitude_deg"\n"1","EDDF","large_airport","F","50","8"\n'
        rw_roh = ROH_RW_KOPF + '1,1,"EDDF",13123,"07C","25C"\n'
        self.assertEqual(oa.runways_umsetzen(rw_roh, roh), rw_roh)


if __name__ == "__main__":
    unittest.main()
