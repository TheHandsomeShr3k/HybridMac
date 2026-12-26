# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Fenster, die von selbst aufgehen. Ob und welche, entscheidet nur diese Datei: Die App zeigt das erste davon, und nur, wenn gerade kein anderes offen ist.
Welchen Knopf jemand drueckte, sagt sie mit  starter.py state --popup ID --button KNOPF,  und wohin sie danach geht, steht am Knopf (`go`).
`wait`: so viele Sekunden laesst sich das Fenster nicht wegdruecken."""
import itertools
import re

from .profile import NEUESTE

ZEILEN, BREIT = 8, 72       # so viele Punkte passen auch bei der kleinsten Groesse hinein, ohne dass jemand rollen muss


def alle(lage, neu):
    """`neu`: das Update, das wartet (update.wartet). Bevor Setup fertig ist, gehoert das Fenster Setup."""
    return [f for f in (update(lage, neu),) if f] if lage.orte.da else []


def update(lage, neu):
    """Was sich geaendert hat und ob es sich fuer diesen Chip lohnt. Ohne Eintraege in changes.json (tools/update) die Titel der Commits, ohne Rat."""
    if not neu:
        return None
    chip = (re.match(r'Apple (M\d+)\b', lage.chip) or ['', ''])[1]
    punkte, rat = [c for x in neu['updates'] for c in x['changes']], None

    def betrifft(chips):
        return chips == 'all' or bool(chip) and chip in chips
    gruende = [x['recommended']['why'] for x in neu['updates'] if betrifft(x['recommended']['chips'])]
    if gruende:
        rat = dict(level='yes', text=('Recommended for your %s. %s' % (heisst(lage), gruende[0])).strip())
    elif punkte and not any(betrifft(c['chips']) for c in punkte) and 0 < (lage.familie or 0) <= NEUESTE:       # von einem neueren Chip weiss die Liste nichts
        rat = dict(level='no', text='Nothing in it is for your %s. You can skip it.' % heisst(lage))
    texte = [c['text'] for c in sorted(punkte, key=lambda c: 1 if c['chips'] == 'all' else 0 if betrifft(c['chips']) else 2)]      # was nur manche angeht, zuerst
    return dict(id='update', title='There is an update', text='It is built next to the version you have now. Your settings, saves and shaders stay, and you can go back.',
                points=knapp(texte or neu['subjects']), advice=rat, wait=0, buttons=[knopf('now', 'Update now', 'update', main=True), knopf('later', 'Later')])


def heisst(lage):
    """Dieser Mac in einem Satz: "M4 Max" """
    return lage.chip.replace('Apple ', '') if re.match(r'Apple M\d', lage.chip) else 'Mac'


def knopf(kennung, titel, wohin='', main=False):
    return dict(id=kennung, title=titel, main=main, go=wohin)


def knapp(punkte):
    """Hoechstens ZEILEN Zeilen. Passt nicht alles, zaehlt die letzte den Rest."""
    punkte = list(filter(None, dict.fromkeys(punkte)))
    bis = list(itertools.accumulate(-(-len(p)//BREIT) for p in punkte))
    if not bis or bis[-1] <= ZEILEN:
        return punkte
    n = sum(z < ZEILEN for z in bis)
    return punkte[:n]+['and %d more' % (len(punkte)-n)]
