# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Passt das Spiel noch neben das, was offen ist, in den Speicher dieses Macs? Gefragt wird beim Klick auf "Start game" und im Terminal kurz vor dem Start. Zu sagen gibt es nur etwas, wenn der
Spieler es aendern kann: Es passt nicht, und seine Apps halten so viel davon, dass Beenden hilft.

Die Regel ist an 23 Protokollen vom 30.12.2026 geprueft, in denen steht, wer vor dem Start wie viel hielt (nebenbei.belegt). Sie trifft fuenf davon: Mit 16 GB und einem Browser mit 2,3 GB packte macOS
in 91 % der Zeit ueber 2 GB je Sekunde aus, mit 24 GB und 7,3 GB Apps in 45 %, mit 24 GB und 4,6 GB zehn Sekunden lang am Stueck, und zwei weitere standen 115 und 464 s unter Druck. In den anderen
war genug Platz, oder es gab nichts zu beenden: Zehn Macs mit 16 GB waren auch ohne eine einzige App voll.

Die Namen der Apps gehen nur ins Fenster oder ins Terminal. Im Protokoll steht hoechstens, wie viel es war und was der Spieler dann tat (WARNUNG)."""
import contextlib

from . import nebenbei, optionen as o

VORHER = 'memory-before'        # die Kennung des Fensters
LOHNT = 2.                      # GB, die sich zusammen beenden lassen. Darunter wurde es in keinem Protokoll merklich besser
NENNEN = .3                     # GB, ab denen eine App in der Liste steht, und
HOECHSTENS = 5                  # so viele davon
WARNUNG = 'quit', 'anyway'      # was der Spieler tat, fuer das Protokoll
EIGENE = 'HybridMac'            # so beginnt der Name dieser App
DICHTE = dict(draw_distance=.7, pedestrians=.5, traffic=.5)     # die drei Regler, und wo sie bei den meisten stehen


def bedarf(wahl):
    """Wie viele GB das Spiel mit diesen Einstellungen nach einer halben Stunde belegt (phys_footprint, auf einem Mac mit hoechstens 24 GB). Aus zwei Quellen:
    69 Protokolle von Spielern mit mindestens vier Minuten in der Welt, ausgeglichen nach Einstellungen, Dauer, Fassung und Groesse des Macs. Auf 44 Macs mit 16 bis 24 GB liegt die Zahl in der
    Mitte 0,3 GB zu hoch, vier von fuenf liegen zwischen 1,4 darunter und 1,7 darueber. Ein Mac ab 32 GB belegt rund 2,5 GB mehr, aber das nimmt das Spiel sich nur, weil es da ist.
    Und 33 eigene Fahrten auf einem M5 Pro mit 24 GB, je zwei Minuten am selben Ort: Raytracing +0,9 bis 1,0 (Spieler +1,5 bis 1,8, denn mit der Zeit wird es mehr), Series X +1,0
    (Spieler +1,3 bis 1,5), AMD Redstone +0,9 bis 1,1, mit 2, 3 und 4 Bildern gleich viel, MetalFX dazwischen +0,3, FSR 4 nichts. 4K aus 1472 x 828 mit Redstone +1,8 gegen 1440p aus 1280 x 720,
    1440p gegen 1080p +0,3 mit Redstone und nichts ohne. Was das Spiel selbst fuer Zeichenflaechen nimmt, waechst um 0,3 bis 0,5 je Million Pixel innen."""
    aus, innen = (b*h/1e6 for b, h in o.groesse(wahl))
    zwischen = wahl['frame_generation']
    dichte = sum(float(wahl[n])-mitte for n, mitte in DICHTE.items())
    return (12.4 + 1.2*(wahl['console'] != 's') + 1.5*(wahl['raytracing'] == 'on') + dict(redstone=.9, on=.3).get(zwischen, 0) + .4*(innen-.92) + (.25 if zwischen == 'redstone' else .05)*(aus-2.07)
            + .8*dichte)


def womit(wahl):
    """Die Einstellungen, von denen das abhaengt, so wie das Fenster sie nennt"""
    dichte = sum(float(wahl[n])-mitte for n, mitte in DICHTE.items())
    return ', '.join([o.zeigen('console', wahl['console']), o.zeigen('output', wahl['output'], wahl)] + ['ray tracing']*(wahl['raytracing'] == 'on')
                     + [o.zeigen('frame_generation', wahl['frame_generation'], wahl)]*(wahl['frame_generation'] != 'off') + ['a busy city']*(dichte >= .5))


def leichter(wahl):
    """Was am meisten davon spart: hoechstens zwei Einstellungen, die je ein halbes GB bringen. '' = keine"""
    anders = [('ray tracing off', dict(raytracing='off')), ('frame generation off', dict(frame_generation='off')), ('Series S', dict(console='s')), ('output 1080p', dict(output='1080p')),
              ('fewer cars and people', {n: min(float(wahl[n]), mitte) for n, mitte in DICHTE.items()})]
    spart = sorted(((round(bedarf(wahl)-bedarf(dict(wahl, **w)), 1), text) for text, w in anders), key=lambda x: -x[0])
    da = ['%s (%.1f GB)' % (text, gb) for gb, text in spart if gb >= .5][:2]
    return 'To save more: '+' or '.join(da)+'.' if da else ''


def rechnen(ram, wahl, belegt):
    """None = es passt, oder Beenden hilft nicht. `belegt`: nebenbei.belegt()"""
    if not ram or not belegt or wahl.get('version') == 'original':
        return None
    apps = sorted(((round(gb, 1), name) for (art, name), (gb, _) in belegt.items() if art in ('apps', 'browsers') and gb >= NENNEN and not name.startswith(EIGENE)), reverse=True)[:HOECHSTENS]
    alles, frei, spiel = sum(gb for gb, _ in belegt.values()), sum(gb for gb, _ in apps), bedarf(wahl)
    if frei < LOHNT or spiel+alles <= ram:
        return None
    macos = sum(gb for (art, _), (gb, _) in belegt.items() if art == 'macOS')
    return dict(mac=ram, game=round(spiel, 1), macos=round(macos, 1), other=round(max(alles-macos-frei, 0), 1), apps=[dict(name=n, gb=gb) for gb, n in apps])


def nie(orte):
    """Liegt sie da, will der Spieler das Fenster nicht mehr"""
    return orte.ordner/'speicher-vorher-nie'


def nie_wieder(orte):
    with contextlib.suppress(OSError):      # auf einer vollen Platte fragt es eben noch einmal
        nie(orte).touch()


def hinweis(lage, wahl):
    return rechnen(lage.geraet.get('ram_gib'), wahl, nebenbei.belegt())


def fenster(lage, wahl):
    """None oder das Fenster vor dem Start (app/Memory.swift zeichnet es)"""
    h = None if nie(lage.orte).exists() else hinweis(lage, wahl)
    if not h:
        return None
    rest = h['game']+h['macos']+h['other']-h['mac']         # was auch ohne diese Apps nicht passt
    knopf = lambda kennung, titel, main, go: dict(id=kennung, title=titel, main=main, go=go)
    return dict(id=VORHER, title='Too much luggage', advice=None, wait=0, memory=h,
                text='With your settings (%s) the game needs about %d of your %d GB, and your apps are in its seat. Take some of them out, or it will stutter.' % (womit(wahl), h['game']+.5, h['mac']),
                points=[('It stays tight on this Mac. '+leichter(wahl)).strip()]*(rest > 0),
                buttons=[knopf('quit', 'Quit and start', True, 'play'), knopf('anyway', 'Start anyway', False, 'play'), knopf('no', 'Cancel', False, ''), knopf('never', "Don't ask again", False, 'play')])


def gewarnt(was):
    """Fuer das Protokoll: was der Spieler tat, nachdem das Fenster gefragt hatte. '' = es fragte nicht"""
    return dict(quit='. HybridMac said before the start that it would not fit, and some of them were quit then', anyway='. HybridMac said before the start that it would not fit').get(was, '')


def satz(h):
    """Dasselbe im Terminal, '' = es passt"""
    return 'The game needs about %d GB, and that does not fit next to what is open: %s. Quit what you do not need with Cmd+Q first, or it will stutter.' % (
        h['game']+.5, ', '.join('%s (%.1f GB)' % (a['name'], a['gb']) for a in h['apps'])) if h else ''
