# SPDX-License-Identifier: GPL-3.0-or-later
"""irmarke.py: EINE vorhandene Lesung als "volatile" kennzeichnen, direkt an der uebersetzten Shaderdatei (.ir).

Adresse und Wert bleiben gleich. Apples Uebersetzer laesst dann aber fuer den ganzen Shader
eine Umformung weg, die in grossen Rechenprogrammen viele Register in den Speicher auslagert. In kleinen Programmen bringt es nichts oder
kostet ein wenig, darum steht der Schritt nur im Rezept fuer grosse (rezepte.json). Bevorzugt wird eine Lesung im Gruppenspeicher (3), sonst
im Geraetespeicher (1), sonst eine Konstante (2)."""
from irlocker import GEP, LOAD


def raum(m, v):
    """Speicherart, auf die der Zeiger v zeigt; None = unbekannt"""
    while True:
        x = m.wt[v][1]
        if x is not None and x >= 0:
            return m.typen[x][1][1] if m.typen[x][0] == 8 else None
        e = m.defs.get(v)
        if e is None or e.code != GEP:
            return None
        v = next(q[1] for q in e.teile if q[0] != 'x')


def marke(m, wahl=(3, 1, 2)):
    lesungen = [e for e in m.ein if e.code == LOAD]
    if any(e.teile[-1] == ('x', 1) for e in lesungen):
        return {'schon': 1}
    for r in wahl:
        for e in lesungen:
            if e.teile[-1] == ('x', 0) and raum(m, e.teile[0][1]) == r:
                e.teile, e.neu = e.teile[:-1]+[('x', 1)], True
                return {'raum%d' % r: 1}
    return {'keine': 1}
