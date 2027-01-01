# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Das Spiel wollte einen Verweis zurueckgeben, den es schon nicht mehr gab (WINMAC_REFERENCE_FIX, apps/winmac/src/references.rs). Ohne den Schalter stuerzt es daran ab (Meldung 185).
Wie oft das geschah, steht im Log und in der Meldung: So zeigt sich, ob Spieler es wirklich erleben."""
import re

ZEILE = re.compile(rb'references: an entry was to be given back that was no longer there[^\n]*')


def gezaehlt(m, farbe):
    """{} = nie, sonst {times, taken}. `m`: das rohe Protokoll, `farbe`: was darin nur Farbe ist. Jede Zeile zaehlt alle bis dahin, aber nach der 16. steht nur noch jede da, mit der es doppelt
    so viele sind: Es waren mindestens so viele. taken: wie oft der Platz schon jemand anderem gehoerte"""
    z = ZEILE.findall(m)
    return {n.decode(): int(w) for n, w in re.findall(rb' (times|taken)=(\d+)', farbe.sub(b'', z[-1]))} if z else {}


def zeilen(d):
    """In der Zusammenfassung und in der Meldung"""
    n, k = (d or {}).get('times') or 0, (d or {}).get('taken') or 0
    return ['Caught     an error of the game itself that can end it, %d time%s%s: two of its threads cleared the same thing away (WINMAC_REFERENCE_FIX)%s' % (
        n, 's'*(n != 1), ' or more'*(n > 16), ', and %d time%s it was something else by then' % (k, 's'*(k != 1)) if k else '')] if n else []
