# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Das Spiel konnte seine eigenen Dateien nicht lesen (read_again in crates/winmac-hle/src/modules/dstorage.rs): was der Spieler davon erfaehrt und was im Log steht. Eine Sitzung ging nach
3.568 solchen Stellen von selbst zu, und niemand sah, warum."""
import re

ZEILE = re.compile(rb"dstorage: a (?:file of the title's cannot be read any more|read failed at first and went well when it was tried again)[^\n]*")
WARUM = {**dict.fromkeys((2, 3, 15, 19, 21, 55, 433, 1006, 1167), 'the disk they are on was not there'), 4: 'too many files were open', 5: 'macOS did not allow it', 6: 'they were closed',
         **dict.fromkeys((8, 14, 1450, 1455), 'there was no memory left for it'), 32: 'another program held them', **dict.fromkeys((23, 31, 1117), 'the disk gave an error')}


def gezaehlt(m, farbe):
    """{} = nichts davon, sonst {lost, error, saved}. `m`: das rohe Protokoll, `farbe`: was darin nur Farbe ist. Dort steht jede Stelle nur bis zur zwanzigsten, danach jede tausendste: Es waren mindestens so viele"""
    aus = {}
    for z in ZEILE.findall(m):
        z = farbe.sub(b'', z)
        for name, n in re.findall(rb' (lost|saved)=(\d+)', z):
            aus[name.decode()] = int(n)
        if b' lost=' in z:
            aus['error'] = int((re.search(rb'\(os error (\d+)\)', z) or [0, 0])[1])
    return aus


def warum(d):
    return WARUM.get(d.get('error'), 'Windows error %d' % (d.get('error') or 0))


def zeilen(d):
    """In der Zusammenfassung"""
    d, z = d or {}, []
    if d.get('lost'):
        z.append('Files      could not be read any more, %d time%s or more: %s (%d)' % (d['lost'], 's'*(d['lost'] != 1), warum(d), d.get('error') or 0))
    if d.get('saved'):
        z.append('Files      %d read%s went well only when tried again' % (d['saved'], 's'*(d['saved'] != 1)))
    return z


def satz(d):
    """Nach dem Spiel, im Terminal und im Fenster, '' = es geschah nicht oder ging beim zweiten Mal gut"""
    return 'The game could not read its own files any more: %s. It closes then. If they are on an external disk, see that it stays connected.' % warum(d) if d and d.get('lost') else ''
