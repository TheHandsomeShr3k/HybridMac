# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Fenster, die von selbst aufgehen. Ob und welche, entscheidet nur diese Datei: Die App zeigt das erste davon, und nur, wenn gerade kein anderes offen ist.
Welchen Knopf jemand drueckte, sagt sie mit  starter.py state --popup ID --button KNOPF,  und wohin sie danach geht, steht am Knopf (`go`).
`wait`: so viele Sekunden laesst sich das Fenster nicht wegdruecken."""
import itertools
import re

from . import optionen as o
from .profile import NEUESTE

ZEILEN, BREIT = 8, 72       # so viele Punkte passen auch bei der kleinsten Groesse hinein, ohne dass jemand rollen muss
STELLT_EIN = {('m5_shaders', 'on'): dict(m5_shaders='on', log='on', log_level='medium')}      # Fenster und Knopf -> Einstellungen, die er dabei macht


def alle(lage, wunsch, neu):
    """`neu`: das Update, das wartet (update.wartet). Bevor Setup fertig ist, gehoert das Fenster Setup."""
    return [f for f in (m5_shaders(lage, wunsch), update(lage, neu)) if f] if lage.orte.da else []


def gefragt(orte):
    """Eine leere Datei neben auswahl.json und nicht darin, aus demselben Grund wie in tasten.py. Sie entsteht mit der Antwort auf das Fenster, oder wenn jemand
    die Option selbst einschaltet: Nach einem Haenger schaltet die Wache sie wieder aus, und dann soll hier niemand dafuer werben."""
    return orte.ordner/'m5-gefragt'


def m5_shaders(lage, wunsch):
    """Einmal auf M3 und M4: Diese Option gibt es, wir empfehlen sie dort, und bisher lief damit nur ein M4 Max. Alles drei soll gelesen sein, darum die drei
    Sekunden."""
    if wunsch['m5_shaders'] == 'on' or not o.gilt('m5_shaders', wunsch) or o.sperre('m5_shaders', 'on', wunsch, lage) or gefragt(lage.orte).exists():
        return None
    return dict(id='m5_shaders', title='HybridMac may run faster on your %s' % heisst(lage), advice=dict(level='yes', text='Recommended for your %s.' % heisst(lage)), wait=3,
                text='M3/M4 Experimental Shader Speedup leaves out a safety check that costs your graphics chip time. We recommend it for M3 and M4. '
                     'We know of only one Mac that ran it so far, an M4 Max, so please watch the picture.',
                points=['Play with the session log on Medium while you try it. "Turn it on" sets that too.',
                        'If the picture looks wrong, take a screenshot and share it together with the log.',
                        'If the graphics chip hangs, you have to restart the Mac, and the setting turns itself off.',
                        'It needs a second set of shaders: up to 6 GB, and about as long as the first time.'],
                buttons=[knopf('on', 'Turn it on', 'shaders', main=True), knopf('no', 'Not now')])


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
