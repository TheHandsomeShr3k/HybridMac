# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Brauchten die Bilder auf einmal ein Vielfaches ihrer Zeit, und woran lag es? Aus den Zeilen mit [winmac-slow] (tools/metal/bridge/slow-passes.h). Ein Spieler (Issue 56) hatte von einer
Sekunde auf die andere vier Bilder in der Sekunde, ohne einen Fehler, und sein Log sagte nur, dass die Karte so lange rechnete, nicht woran."""
import re

ANFANG = b'[winmac-slow]'
BEGINN = re.compile(rb'\[winmac-slow\] the last \d+ pictures took the GPU (\d+) ms each, (\d+) ms was the middle of those before\. The longest order of picture \d+ took (\d+) ms, ([^.]+)\.')
AUFTRAG = re.compile(rb'\[winmac-slow\] order of submission \d+ \(\w+ queue\): ([\d.]+) ms, [\d.]+ of them in its \d+ (passes|parts)')
TEIL = re.compile(rb'\[winmac-slow\]   ([\d.]+) ms: (.+)')
VORBEI = re.compile(rb'\[winmac-slow\] over after (\d+) s ')
FEHLER = b'[winmac-slow] that began right after an error of the GPU'            # tools/metal/bridge/over-picture.h sagt es dann auch ueber dem Bild
KENNUNG = re.compile(r', (?:the (?:first|last)(?: of the first \d+)?|program) (?:pipe:0x)?[0-9a-f]+\b|, the first \d+(?= \()')      # sagt nur uns etwas und steht in game.log


class Langsam:
    """Eintraege: minute (so lange lief die Sitzung da schon), s (wie lange es dauerte), after (was gerade umgestellt war), ms und before_ms je Bild, longest_ms und work des laengsten
    Auftrags, dann aus den Bildern mit Zeitmarken der laengste Durchgang (passes) und das laengste Programm (parts), jeweils {ms, of_ms, what}"""

    def __init__(self):
        self.mal, self.auftrag = [], None

    def zeile(self, z, minute=None, eben=''):
        m = BEGINN.search(z)
        if m:
            self.mal.append(dict(minute=minute, s=None, after=eben, ms=int(m[1]), before_ms=int(m[2]), longest_ms=int(m[3]), work=m[4].decode('utf-8', 'replace'), passes=None, parts=None))
            self.auftrag = None
        if m or not self.mal:
            return
        x, m = self.mal[-1], AUFTRAG.search(z)
        if FEHLER in z:
            x['after_error'] = True
            return
        if m:
            self.auftrag = float(m[1]), m[2].decode()
            return
        m = TEIL.search(z)
        if m and self.auftrag:      # das laengste aus allen Auftraegen des Bildes
            (von, art), ms = self.auftrag, float(m[1])
            if not x[art] or ms > x[art]['ms']:
                x[art] = dict(ms=ms, of_ms=von, what=KENNUNG.sub('', m[2].decode('utf-8', 'replace').strip()))
            return
        m = VORBEI.search(z)
        if m:
            x['s'] = int(m[1])


def zeilen(mal, ab=0):
    """Fuer Menschen, je Mal eine Zeile und bis zu zwei darunter. `ab`: was schneller vorbei war (s), etwa ein Ort, der laedt, bleibt weg"""
    z = []
    for x in mal or ():
        if x['s'] is not None and x['s'] < ab:
            continue
        fehler = ' right after an error, and macOS keeps the chip slow then: start the game again'*bool(x.get('after_error'))
        z.append('%sthe pictures suddenly took the graphics chip %d ms instead of %d ms%s%s%s' % (
            'in minute %d ' % (x['minute']+1) if x['minute'] is not None else '', x['ms'], x['before_ms'], fehler, ', '+x['after'] if x['after'] else '',
            ', for %d s' % x['s'] if x['s'] is not None else ', and it was not over when the log ended' if x is mal[-1] else ''))
        z += ['  %s: %.0f of %.0f ms in %s' % (n, t['ms'], t['of_ms'], t['what']) for n, t in (('longest pass', x['passes']), ('longest program', x['parts'])) if t]
        if not x['passes'] and x['longest_ms']:
            z.append('  the longest order took %d ms: %s' % (x['longest_ms'], x['work']))
    return z
