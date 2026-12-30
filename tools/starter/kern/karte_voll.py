# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Dem Grafikchip ging der Speicher aus, und er liess Arbeit fallen ("out of memory"): was der Spieler davon erfaehrt und was hilft. Nur wenn es wirklich geschah, und je Sitzung einmal.
Und: Der Speicher des ganzen Macs war so voll, dass es das Spiel bremste (speicher.knapp). Das sagt das Fenster einmal je Fassung, denn auf einem Mac mit 16 GB ist es sonst jeden Tag da."""
import contextlib

from . import optionen as o, speicher
from .orte import dieses_update

VOLL = 'memory-full-'       # so beginnt die Kennung des Fensters, dahinter steht das Log, um das es geht
KNAPP = VOLL+'short-'       # und so die des zweiten, dahinter die Fassung
GRUND = 'out of memory'     # so heisst es in error-reason.h und in der Zusammenfassung (protokoll.GRUND)
ZEILE = b', inner 8, out of memory'      # und so steht es in jeder Zeile der Bruecke ueber so einen Fehler
KLEIN = '1280x720'


def leichter(wahl):
    """Was umzustellen ist, damit das Spiel deutlich weniger Grafikspeicher braucht, {} = nichts mehr: Series S mit 1080p in 16:9, innen hoechstens 1280x720. Was winmac.exe ueber 1080p mehr hergibt
    (resolution.rs), liegt nur zum Teil im Grafikspeicher. Gezaehlt auf einem M4 mit 16 GB, zwei Sitzungen mit 1440p aus 1472x828 gegen drei mit 1080p aus 1280x720: 409 MiB grosse Puffer,
    102 fuer kurzlebige Bilder und 510 bis 800 neben dem, was fest liegt (Hochrechner, Zwischenbilder, Fenster). Mit jedem anderen Format gibt es ebenso viel mehr her (optionen.holt_mehr).
    Gezaehlt als Series S auf einem M5 Pro, zwei Sitzungen in 16:10 und eine in 21:9 gegen vier in 16:9 aus 1280x720: Davon liegen in 16:10 aus 1280x800 nur rund 0,1 GB mehr in der Karte
    (352 statt 297 MiB grosse Puffer, 705 bis 721 statt 672 bis 676 fuer Zeichenflaechen daneben), in 21:9 aus 1712x720 aber rund 0,7 GB (704, und 794 bis 799 daneben)"""
    if wahl.get('version') == 'original' or not {'console', 'output', 'inner'} <= set(wahl):
        return {}
    ziel = dict(console='s', aspect=o.NORMAL, output='1080p', inner=KLEIN if o.groesse(dict(wahl, aspect=o.NORMAL))[1] > o.KLEINSTES_BILD else wahl['inner'])
    return {n: w for n, w in ziel.items() if w != wahl.get(n, o.NORMAL)}


def rat(wahl):
    """Der eine Satz, der am meisten bringt. Eine Zahl steht nur dort, wo sie gezaehlt ist (leichter)"""
    neu = leichter(wahl)
    if not neu:
        return 'Ray tracing off needs less' if wahl.get('raytracing') == 'on' else ''
    satz = 'Output 1080p%s, rendered at %s, needs ' % (' in 16:9'*('aspect' in neu), o.zeigen('inner', neu.get('inner', wahl['inner'])))
    return ('Series S with o'+satz[1:] if 'console' in neu else satz)+'about 1 GB '*(wahl['output'] == '1440p' and set(neu) == {'output', 'inner'})+'less'


def verlor(s):
    """'131 pieces of work', '' = es geschah nicht. `s`: summary.json. Ohne die Zeilen mit den Zeiten der Karte weiss es nur nachher.belege, und wie oft, weiss dann niemand"""
    n = (s.get('gpu_error_reasons') or {}).get(GRUND) or 0
    return 'one piece of work' if n == 1 else '%d pieces of work' % n if n else 'work'*bool(s.get('graphics_memory_full'))


def text(s):
    """Die Zeile in der Zusammenfassung, '' = es geschah nicht"""
    r = rat(s.get('settings') or {})
    return 'the graphics memory: %s lost%s' % (verlor(s), '. '+r if r else '') if verlor(s) else ''


def satz(wahl):
    """Nach dem Spiel, im Terminal und im Fenster"""
    r = rat(wahl)
    return 'The graphics memory was full, and the graphics chip dropped work. Parts of the picture can go black then.%s Closing other apps helps too.' % (' '+r+'.' if r else '')


def gefragt(orte):
    """Darin steht, auf welches dieser Fenster zuletzt jemand geantwortet hat"""
    return orte.ordner/'speicher-voll-gefragt'


def merken(orte, kennung):
    """Auf einer ganz vollen Platte geht das nicht. Dann kommt das Fenster beim naechsten Oeffnen noch einmal, und mehr geschieht nicht."""
    with contextlib.suppress(OSError):
        gefragt(orte).write_text(kennung, encoding='utf-8')


def vorher(belegt):
    """Wer den Speicher vor dem Start fuellte, soweit es jemand gemessen hat (nebenbei.belegt_kurz)"""
    gb = {n: a['GB'] for n, a in ((belegt or {}).get('kinds') or {}).items() if n != 'macOS'}
    if sum(gb.values()) < 1:
        return 'Other apps had filled it before the game started. Quit them first, above all the browser.'
    teile = [(n, x) for n, x in (('the browser', gb.get('browsers', 0)), ('a Windows program that was still running', gb.get('Windows programs', 0))) if x >= 1]
    return 'Other programs held %.1f GB before the game started%s. Quit them first.' % (sum(gb.values()), ''.join(', %s %.1f GB of it' % x for x in teile))


def fenster(orte, wahl):
    """None oder das Fenster nach einer Sitzung, in der es geschah. Es zaehlt nur die letzte. Wer seitdem selbst umgestellt hat, was am meisten bringt, braucht es nicht mehr.
    `wahl`: womit das Spiel hier startet (optionen.angepasst), nicht was gewuenscht ist: Mit 16 GB laeuft auch eine Series X als Series S mit 1080p, und da gibt es nichts umzustellen"""
    from . import protokoll
    try:
        p = protokoll.alle(orte)[0]
        s = protokoll.lesen(p)[0]
        neu, knapp = leichter(wahl), {} if verlor(s) else (s.get('memory') or {}).get('short') or {}
        kennung = KNAPP+dieses_update() if knapp else VOLL+p.name
        if not (verlor(s) or knapp) or not neu and leichter(s['settings']):
            return None
        if gefragt(orte).exists() and gefragt(orte).read_text(encoding='utf-8') == kennung:
            return None
    except Exception:       # keines da, halb geschrieben, oder ein anderer Starter loescht es gerade
        return None
    knopf = lambda kennung, titel, main: dict(id=kennung, title=titel, main=main, go='')
    andere = (vorher((s.get('other_programs') or {}).get('memory')) if knapp.get('full_at_start') else
              'Other apps use the same memory. Close the ones you do not need%s.' % (', above all the browser'*bool(knapp)))
    return dict(id=kennung, title='Your Mac ran short of memory' if knapp else 'The graphics memory was full', advice=None, wait=0,
                text='In your last session macOS had to make room in memory %s. The game ran at %.1f frames per second%s.' % (*(
                    ('for '+speicher.knapp_dauer(knapp), knapp['fps'], ' then, and at %.1f in the rest of the time' % knapp['other_fps']) if knapp['other_fps'] else ('all the time', knapp['fps'], '')),) if knapp else
                'In your last session the graphics chip ran out of memory and dropped %s. Parts of the picture can go black then, and the game can end.' % verlor(s),
                points=[*[andere]*bool(knapp), *[rat(wahl)+'.']*bool(neu),
                        *['Ray tracing off needs less%s.' % (' too' if neu else '')]*(wahl['raytracing'] == 'on'),
                        *[andere]*(not knapp),
                        'The game needs more the longer you play. Save, quit and start it again when it has run for long.'],
                buttons=[knopf('use', ('Use Series S at 1080p' if 'console' in neu else 'Use 1080p' if 'output' in neu else 'Use 1280 × 720' if 'inner' in neu else 'Use 1080p')+' in 16:9'*('aspect' in neu), True), knopf('no', 'Not now', False)] if neu else
                [knopf('ok', 'OK', True)])
