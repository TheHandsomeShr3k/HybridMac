# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Den eigenen Ordner von einem anderen Mac uebernehmen: Angaben zum Spiel, Raytracing-Programme, FSR 4, eigene Fassungen einzelner Programme,
Korrekturen fuer Wasser und Nebel.

Auswaehlen darf man den Ordner nur-lokal selbst, den Ordner WinMac-Hybrid, in dem er liegt, oder den Ordner aussen herum. Liegt daneben Apples
Toolkit (apple/gptk/lib), gehoert es dazu.

Hier wird nie etwas ueberschrieben oder geloescht: Was fehlt, wird kopiert. Was gleich ist, bleibt. Wo sich etwas unterscheidet, entscheidet
der Mensch (einrichten.py fragt), und was dann weichen muss, wird nur umbenannt."""
import filecmp
import json
import os
import re
import shutil
import stat
from pathlib import Path

ORDNER, TOOLKIT = 'nur-lokal', 'apple/gptk/lib'
NAME = re.compile(r'(?i)nur[-_ ]lokal\b.*')                          # auch "nur lokal" und "nur-lokal 2"
# Was in dem Ordner etwas bedeutet, und wie es heisst. Alles andere darin bleibt, wo es ist.
TEILE = {'titel.toml': 'title notes', 'schattenliste.txt': 'list for the shadows', 'ersatz': 'ray tracing programs', 'fsr4': 'FSR 4 runtime',
         'nativ': 'hand-written shaders', 'korrekturen': 'fixes for water and fog', 'original': 'files of the original WinMac'}
GANZ = ('fsr4',)                                                      # gehoert zusammen: ganz das eine oder ganz das andere
FEST = stat.UF_IMMUTABLE | stat.UF_APPEND
NICHT = re.compile(r'\.DS_Store|\._.*|.*\.before-\d{8}-\d{6}(?:-\d+)?|.*\.(?:wird|neu|klon)|__pycache__')


class Fehler(Exception):
    """Ein Grund in einem Satz, der so angezeigt werden kann."""


def teile(o):
    """Welche Teile hier liegen, in fester Reihenfolge: [Name]"""
    da = {'titel.toml': (o/'titel.toml').is_file(), 'schattenliste.txt': (o/'schattenliste.txt').is_file(), 'ersatz': any((o/'ersatz').glob('*.dxil')),
          'fsr4': (o/'fsr4/src').is_dir() and (o/'fsr4/build').is_dir(), 'nativ': (o/'nativ/bridge.patch.gz').is_file(), 'korrekturen': (o/'korrekturen/korrekturen.txt').is_file(),
          'original': any(dateien(o/'original'))}
    return [n for n in TEILE if da[n]]


def namen(liste):
    return ', '.join(TEILE[n] for n in TEILE if n in liste)


def dateien(o):
    """Alle Dateien darunter, ohne Reste und ohne das, was der Finder dazulegt"""
    for ort, ordner, da in os.walk(o):
        ordner[:] = sorted(n for n in ordner if not NICHT.fullmatch(n))
        yield from (Path(ort)/n for n in sorted(da) if not NICHT.fullmatch(n) and (Path(ort)/n).is_file())


def stark(o):
    """Sicher ein solcher Ordner: Einer, in dem nur "original" liegt, sagt nichts"""
    return bool(set(teile(o))-{'original'})


def suchen(orte):
    """Eigene Ordner von einem anderen Mac, die in Downloads oder auf dem Schreibtisch liegen. Tiefer nur in Ordnern, die nach WinMac oder HybridMac heissen."""
    def hinein(o, tiefe):
        try:
            da = sorted(x for x in o.iterdir() if x.is_dir() and not x.is_symlink())
        except OSError:                                               # nicht da, oder macOS erlaubt den Blick hinein nicht
            return
        for x in da:
            if NAME.fullmatch(x.name):
                if stark(x):
                    yield x
            elif tiefe and any(n in x.name.lower() for n in ('winmac', 'hybridmac')):
                yield from hinein(x, tiefe-1)
    for o in orte:
        yield from hinein(o, 2)


def finden(p):
    """(Ordner nur-lokal oder None, Toolkit oder None) aus dem, was ausgewaehlt wurde. Gibt es mehrere, muss der Mensch einen nennen."""
    p = Path(p).expanduser()
    if not p.exists():
        raise Fehler('There is nothing at this place: %s' % p)
    p = p.resolve() if p.is_dir() else p.resolve().parent
    if stark(p) or (NAME.fullmatch(p.name) and teile(p)):
        da = [p]
    elif p.name in TEILE and stark(p.parent):                        # ein Teil daraus angeklickt
        da = [p.parent]
    else:
        da = next((x for x in ([o for o in sorted(p.glob(m+'nur?lokal*')) if o.is_dir() and NAME.fullmatch(o.name) and teile(o)] for m in ('', '*/', '*/*/')) if x), [])
    if len(da) > 1:
        raise Fehler('There are %d private folders in it. Please choose one of them: %s' % (len(da), ', '.join(str(o.parent.relative_to(p)) for o in da)))
    ordner = da[0] if da else None
    oben = [ordner.parent] if ordner else [p, *(o for o in (p.parent, p.parent.parent) if p.name in ('apple', 'gptk')), *sorted(o for o in p.glob('*') if o.is_dir())]
    toolkit = next((o/TOOLKIT for o in oben if (o/TOOLKIT/'external/D3DMetal.framework').is_dir()), None)
    if not ordner and not toolkit:
        raise Fehler('This is not a private folder: %s. It is called %s and has files like titel.toml, ersatz or fsr4 in it. The folder around it is fine too.' % (p.name or p, ORDNER))
    return ordner, toolkit


def gleich(a, b):
    if filecmp.cmp(a, b, shallow=False):
        return True
    if a.name != 'bindings.json':
        return False
    try:                                                              # nennt einen Ort auf dem Mac, auf dem es entstand; der Bau traegt den eigenen ein
        x, y = (json.loads(p.read_text(encoding='utf-8')) for p in (a, b))
        return isinstance(x, dict) and {k: v for k, v in x.items() if k != 'initializer'} == {k: v for k, v in y.items() if k != 'initializer'}
    except (OSError, ValueError, AttributeError):
        return False


def vergleich(quelle, ziel, ohne=()):
    """(fehlt hier, liegt hier anders), beides Namen unterhalb des Ordners. Veraendert nichts."""
    fehlt, anders = [], []
    for teil in teile(quelle):
        if teil in ohne:
            continue
        for p in [quelle/teil] if (quelle/teil).is_file() else dateien(quelle/teil):
            n = p.relative_to(quelle)
            if not os.path.lexists(ziel/n):
                fehlt.append(n)
            elif not (ziel/n).is_file() or not gleich(p, ziel/n):
                anders.append(n)
    return fehlt, anders


def kopieren(quelle, ziel, liste, klon):
    """`klon(a, b)`: eine Kopie, die auf derselben Platte keinen Platz kostet; False = ging nicht. Jede Datei bekommt erst fertig ihren Namen."""
    for n in liste:
        neu = (ziel/n).with_name('.%s.%d.neu' % (n.name, os.getpid()))      # nie der Name einer Datei, die schon dort liegt
        neu.parent.mkdir(parents=True, exist_ok=True)
        try:
            if not klon(quelle/n, neu):
                shutil.copyfile(quelle/n, neu)
            merkmale = neu.stat().st_flags
            if merkmale & FEST:                                       # im Finder geschuetzt: Der Klon waere es auch und bekaeme seinen Namen nicht
                os.chflags(neu, merkmale & ~FEST)
            if os.path.lexists(ziel/n):                               # kann nicht sein: vergleich() und beiseite() waren vorher
                raise Fehler('%s is there already. Nothing was overwritten.' % n)
            os.rename(neu, ziel/n)
        finally:
            neu.unlink(missing_ok=True)
