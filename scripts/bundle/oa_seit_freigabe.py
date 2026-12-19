#!/usr/bin/env python3
"""Darf ein OurAirports-Wochenlauf ohne Einzelfreigabe hinaus? (Pruefung 20.12.2026, B1)

Zusaetzlich zu freigabeweg.py, das gegen den veroeffentlichten Stand AUF LIVE
vergleicht: Hier zaehlt, was GitHub selbst weiss. Seit dem Commit der zuletzt
von Thomas freigegebenen Generation duerfen sich unter den Paket-Pfaden
(notiz.PFADE) nur OurAirports-Dateien geaendert haben. So kann ein
uebernommener Live-Server (oder ein Token, der Ablaeufe starten darf) mit
nur_ourairports=true keine andere Aenderung ohne Freigabe hinausschicken.

Rueckgabe 0 = nur OurAirports, 1 = alles andere (auch: Basis unbekannt).
Aufruf: python3 -I oa_seit_freigabe.py   (GITHUB_TOKEN, GITHUB_REPOSITORY gesetzt)
"""
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import notiz  # noqa: E402

OA = "bundle/ourairports/"


def nur_ourairports(pfade) -> bool:
    """Alle geaenderten Paket-Pfade liegen unter bundle/ourairports/ (und es gibt welche)."""
    paket = [p for p in pfade if any(p == x or p.startswith(x + "/") for x in notiz.PFADE)]
    return bool(paket) and all(p.startswith(OA) for p in paket)


def main() -> int:
    basis = notiz.basis_von_github()
    if not basis:
        print("Keine freigegebene Generation bekannt: Freigabe noetig", file=sys.stderr)
        return 1
    sha = basis[1]
    try:
        pfade = subprocess.run(["git", "diff", "--name-only", sha, "HEAD"], check=True, capture_output=True, text=True).stdout.split()
    except (subprocess.CalledProcessError, OSError) as e:
        print(f"Vergleich mit {sha} nicht moeglich: {e}", file=sys.stderr)
        return 1
    if nur_ourairports(pfade):
        return 0
    print("Seit der letzten Freigabe aendert sich mehr als OurAirports: Freigabe noetig", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
