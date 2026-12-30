# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Fenster, die von selbst aufgehen. Ob und welche, entscheidet nur diese Datei: Die App zeigt das erste davon, und nur, wenn gerade kein anderes offen ist.
Welchen Knopf jemand drueckte, sagt sie mit  starter.py state --popup ID --button KNOPF,  und wohin sie danach geht, steht am Knopf (`go`).
`wait`: so viele Sekunden laesst sich das Fenster nicht wegdruecken."""
import contextlib
import datetime as dt
import itertools
import os
import random
import re
from typing import NamedTuple

from . import bericht, bildformat, f10, karte_voll, optionen as o, profile, protokoll, quelle, umstieg, wache
from .orte import dieses_update, umwandler_fassung
from .profile import NEUESTE

KNOEPFE = 'WINMAC_HYBRID_BUTTONS'       # Ziele (`go`) und Arten von Fenstern, die es im ersten nicht gab, und "use": Den Knopf drueckt Return nicht. Nur das Fenster, das fragt, weiss, ob es sie kennt (app/Core.swift)

BILDWAHL = 'aspect'      # die Kennung des Fensters mit den gezeichneten Schirmen, und unter diesem Namen kennt es die App
NATIVE = 'native-'       # so beginnt die Kennung des einen Fensters, das nicht in alle() steht
NEU, ALT = 'updated', 'old-window'       # die beiden aus wechsel.py. Auch sie stehen dort nicht. Den ersten Namen kennt die App (Popups.swift)
LANG, LANG_S, WELT_S = 'long-session-', 30*60, 20*60       # so beginnt die Kennung der Eintrittskarte nach einer guten Sitzung: dahinter ihr Log. So lange war sie, und so lange davon war jemand in der Welt
SCHNELL, SCHNELL_S = 35, 5*60     # oder mehr als so viele echte Bilder je Sekunde ganz ohne Zwischenbilder, und dann genuegen so viele gemessene Sekunden (davor liegen zwei Minuten Aufwaermen)
NIE, LANG_BLICK = 'never', 6      # der Knopf, nach dem niemand mehr fragt, und in so viele Logs schaut es hoechstens
# Die Bilder auf der Karte, gezeichnet in app/TicketScenes.swift
BILDER = ('coast', 'night', 'boat', 'beach', 'wetlands', 'bridge', 'hotels', 'storm', 'pier', 'bank', 'fuel', 'chase', 'pair', 'vault', 'truck', 'jewels', 'casino', 'plan')
CRASH = 'crash-'       # so beginnt die Kennung der Karte nach einem Absturz: dahinter ihr Log
# und deren Bilder, gezeichnet in app/CrashScenes.swift
PANNEN = ('hydrant', 'trunk', 'pool', 'board', 'beached', 'gap', 'nosedive', 'rooftop', 'donut', 'tow', 'gator', 'hood', 'spill', 'rails', 'stuck', 'crane', 'channel', 'glitch')
MEHR = 'more-pictures'       # die Kennung des Fensters mit dem Tacho (app/Dial.swift): AMD Redstone zeigt jetzt bis zu vier Bilder je echtem
HZ = 'WINMAC_HYBRID_HZ'      # so viele Bilder je Sekunde zeigt der schnellste Schirm. Das weiss nur die App (app/Screens.swift)
BESSER, BESSER_FSR4 = 'better-', 'better-fsr4'       # so beginnt die Kennung des Fensters mit den neuen empfohlenen Einstellungen: dahinter das Profil. Das zweite holt erst FSR 4 dafuer
STATT = 'redstone-instead-'       # so beginnt die Kennung des Fensters, das sagt, dass AMD Redstone gewaehlt ist und hier nicht geht: dahinter, warum
AUSSETZER = 'dropouts'       # die Kennung des Fensters nach einer Sitzung mit Aussetzern der Grafikkarte
NACH_DEN_ANDEREN = AUSSETZER, LANG, BESSER       # diese kommen nie neben einem anderen und nie gleich danach
JE_TAG, FRAGEN = 2, (AUSSETZER, BILDWAHL, 'redstone', MEHR, 'm5_shaders', BESSER)       # so viele von denen, die etwas fragen oder empfehlen, an einem Tag. Was geschehen ist (ein Update, voller Speicher, eine lange Sitzung), zaehlt nicht dazu
ZEILEN, BREIT = 8, 72       # so viele Punkte passen auch bei der kleinsten Groesse hinein, ohne dass jemand rollen muss
STELLT_EIN = {('m5_shaders', 'on'): dict(m5_shaders='on', log='on', log_level='medium'), (AUSSETZER, 'use'): dict(raytracing='off'),          # Fenster und Knopf -> Einstellungen, die er dabei macht
              **{(BILDWAHL, k): dict(aspect=k) for k in o.FORMATE}, **{(MEHR, n): dict(frame_generation='redstone', frame_multiplier=n) for n in '234'}}


class Karte(NamedTuple):
    """Eine Karte, die nach einer Sitzung aufgeht: womit ihre Kennung beginnt, worin steht, was jemand geantwortet hat, und ihre Bilder"""
    vorne: str
    datei: str
    bilder: tuple


FAHRT, PANNE = Karte(LANG, 'lange-sitzung-gefragt', BILDER), Karte(CRASH, 'absturz-gefragt', PANNEN)


def alle(lage, wunsch, neu):
    """`neu`: das Update, das wartet (update.wartet). Bevor Setup fertig ist, gehoert das Fenster Setup. Die Karte nach einem Absturz kommt allein und vor allem anderen: Danach weiss
    niemand mehr, was war. Von den Fragen kommt das Bildformat zuerst. Hat heute schon jemand auf zwei davon geantwortet, warten die anderen bis morgen (JE_TAG)."""
    if not lage.orte.da:
        return []
    panne = 'crash' in os.environ.get(KNOEPFE, '').split() and absturz(lage.orte)
    if panne:
        return [panne]
    genug = len(heute(lage.orte)) >= JE_TAG
    frei = lambda *fenster: [f for f in fenster if f and not (genug and f['id'].startswith(FRAGEN))]
    voll = karte_voll.fenster(lage.orte, o.angepasst(wunsch, lage)[0])
    aussetzer = [] if voll or neu else frei(ohne_strahlen(lage, wunsch))
    if aussetzer:       # allein, und vor dem, was wir sonst anbieten: Es geht um die Sitzung von eben. War der Grafikspeicher voll, geht das vor: Daran liegt es dann eher
        return aussetzer
    return (frei(voll, bildwahl(lage, wunsch), redstone_geht_nicht(lage, wunsch) or redstone(lage, wunsch) or mehr_bilder(lage, wunsch), m5_shaders(lage, wunsch), update(lage, neu)) or
            frei(bessere(lage, wunsch) or 'ride' in os.environ.get(KNOEPFE, '').split() and lange_sitzung(lage.orte)))       # diese fragen nur, wenn sonst nichts ist


def heute_gefragt(orte):
    """Darin steht das Datum und darunter je Zeile die Kennung eines Fensters (FRAGEN), auf das an dem Tag jemand geantwortet hat"""
    return orte.ordner/'fenster-heute'


def heute(orte):
    """Auf welche davon heute schon jemand geantwortet hat"""
    try:
        tag, *da = heute_gefragt(orte).read_text(encoding='utf-8').split()
        return da if tag == dt.date.today().isoformat() else []
    except (OSError, ValueError):
        return []


def heute_merken(orte, kennung):
    """Auf einer ganz vollen Platte geht das nicht. Dann kommt heute vielleicht eines mehr, und mehr geschieht nicht."""
    if kennung.startswith(FRAGEN):
        with contextlib.suppress(OSError):
            heute_gefragt(orte).write_text('\n'.join(dict.fromkeys([dt.date.today().isoformat(), *heute(orte), kennung]))+'\n', encoding='utf-8')


def stellt_ein(fenster, knopf):
    """Welche Einstellungen dieser Knopf dabei macht, {} = keine"""
    art = (fenster or '')[len(BESSER):] if (fenster or '').startswith(BESSER) and knopf == 'use' else ''
    return dict(profile.PROFILE[art]['settings']) if art in profile.PROFILE else STELLT_EIN.get((fenster, knopf), {})


def format_gefragt(orte):
    """Eine Datei, sobald jemand auf das Fenster geantwortet oder es weggeklickt hat, oder das Bildformat selbst gewaehlt. Darin steht, was er waehlte, leer = nichts"""
    return orte.ordner/'bildformat-gefragt'


def gewaehltes_format(orte):
    """Was gilt, solange auswahl.json das Bildformat nicht nennt. Wer neu ist, hat dort noch gar nichts, und so bleibt es nach diesem Fenster: Setup holt FSR 4 oft erst danach, und dann
    soll gelten, was damit empfohlen ist. Und eine Fassung von frueher laesst es weg, sobald sie dort etwas speichert ("Go back")"""
    form = ''
    with contextlib.suppress(OSError, ValueError):
        form = format_gefragt(orte).read_text(encoding='utf-8')
    return form if form in o.FORMATE else o.NORMAL


def bildwahl(lage, wunsch):
    """Einmal auf jedem Mac, auch auf einem, dessen Schirm 16:9 hat: Wie soll das Bild den Schirm fuellen? Bis zum Klick gilt nichts, hervorgehoben ist nur, was passt. Es kommt erst,
    wenn das Programm mehr als 16:9 kann. Ein Fenster von frueher kann die Schirme nicht zeichnen und bekommt es nicht. Es ist dann nicht verbraucht und wartet auf das neue. Die Knoepfe
    heissen wie die Werte (STELLT_EIN), "no" laesst alles, wie es ist: So geht auch Esc."""
    if (BILDWAHL not in os.environ.get(KNOEPFE, '').split() or not bildformat.arten(os.environ) or not o.gilt('aspect', wunsch) or not o.normal(wunsch) or
            format_gefragt(lage.orte).exists()):
        return None
    geht = [k for k in bildformat.angebot(os.environ, lage.bildformate()) if not o.sperre('aspect', k, wunsch, lage)]
    if len(geht) < 2:
        return None
    wahl = o.angepasst(wunsch, lage)[0]
    z = bildformat.frage(os.environ, geht, wahl, not lage.knapp(wahl) and lage.knapp(dict(wahl, aspect='16x10')))
    return dict(id=BILDWAHL, title=bildformat.FRAGE, text=bildformat.SPAETER, points=[], advice=None, wait=0, shapes=z,
                buttons=[*(knopf(w['id'], 'Use '+w['name'], main=w['id'] == z['chosen']) for w in z['values']), knopf('no', 'Keep '+o.FORMATE[o.NORMAL].name)])


def native_gezeigt(orte):
    """Darin steht, fuer welche Fassung und welches macOS jemand auf das Fenster geantwortet hat"""
    return orte.ordner/'native-gezeigt'


def native_merken(orte, kennung):
    """Auf einer ganz vollen Platte geht das nicht. Dann kommt das Fenster beim naechsten Oeffnen noch einmal, und mehr geschieht nicht."""
    with contextlib.suppress(OSError):
        native_gezeigt(orte).write_text(kennung, encoding='utf-8')


def native(orte, s):
    """[] oder [Fenster]: einmal je Fassung, wenn das Spiel erst nach "Make native" startet. `s`: werkstatt.stand(). Das zu fragen dauert ein bis zwei Sekunden, darum steht es nicht
    in alle(), sondern kommt mit dem Stand der Shader, den die App beim Oeffnen sowieso holt. Laeuft es schon oder brach es ab, weiss der Spieler davon."""
    kennung = NATIVE+s['version']
    with contextlib.suppress(OSError, ValueError):
        if native_gezeigt(orte).read_text(encoding='utf-8') == kennung:
            return []
    if not s['must'] or s['running'] or s['fix'] == 'setup':
        return []
    return [dict(id=kennung, title='Your Mac needs new shaders', text=s['why'], points=[], advice=None, wait=0,
                 buttons=[knopf('no', 'OK', main=True)] if s['fix'] else [knopf('now', 'Make native', 'native', main=True), knopf('no', 'Not now')])]


def neu_da(lage, updates, offen=''):
    """Dieses Fenster hat gerade ein altes abgeloest (wechsel.py): warum es zu- und wieder aufging, und was neu ist. Die App zeigt es vor allen anderen. Braucht das Spiel erst
    "Make native", kommt danach das Fenster dazu. `updates`: update.gebracht(). `offen`: Das Fenster ist schon das neue, das Programm noch nicht (update.halb): Jemand hat "Later" gesagt
    oder das Update angehalten"""
    return dict(id=NEU, title='HybridMac has a new window' if offen else 'HybridMac was updated', points=knapp(punkte(lage, updates)[0]), advice=None, wait=0, buttons=[knopf('ok', 'OK', main=True)],
                text='It closed and opened again by itself, because the update brings a new window too.'+
                ' The rest of the update waits for you: "Update" on the tab This Mac finishes it, and nothing has to be loaded again.'*bool(offen))


def altes_fenster(grund):
    """`grund`: wechsel.bleibt_alt()"""
    app = quelle.auf_der_platte() if grund == 'open' else None
    return dict(id=ALT, title='This window is from an older version', points=[], advice=None, wait=0, buttons=[knopf('ok', 'OK', main=True)],
                text='It may lack buttons and messages. Quit HybridMac with ⌘Q, then open the one in %s.' % quelle.wo(app) if app else
                'It may lack buttons and messages, and the new one could not be built or put in its place. Quit HybridMac with ⌘Q, then open Start.command in %s once.' %
                quelle.kurz(quelle.REPO))


def karte_gefragt(orte, art=FAHRT):
    """Darin steht das Log, zu dem zuletzt jemand auf die Karte geantwortet oder das er schon selbst geteilt hat, oder "never", und darunter die Bilder, die in dieser Runde schon dran waren"""
    return orte.ordner/art.datei


def karte_stand(orte, art=FAHRT):
    """(Das Log oder 'never', die Bilder). Bis 2026-12-30 stand in der einen die Fassung: Dann hat zu einem Log noch niemand geantwortet"""
    try:
        erste, *bilder = karte_gefragt(orte, art).read_text(encoding='utf-8').split()
    except (OSError, ValueError):
        return '', []
    name = erste.removeprefix(art.vorne)
    return name if name == NIE or protokoll.NAME.fullmatch(name) else '', [b for b in bilder if b in art.bilder]


def karte_bild(log, bilder, art=FAHRT):
    """Irgendeines, aber jedes einmal, bevor eines wiederkommt. Zu demselben Log immer dasselbe, so oft die Karte auch aufgeht"""
    return random.Random(log).choice([b for b in art.bilder if b not in bilder] or [b for b in art.bilder if b != bilder[-1]])


def karte_merken(orte, kennung, nie=False):
    """Auf einer ganz vollen Platte geht das nicht. Dann fragt sie noch einmal, und mehr geschieht nicht. Die Antwort gilt auch fuer alles, was davor war: Eine Karte nach der anderen will niemand"""
    art = PANNE if kennung.startswith(CRASH) else FAHRT
    log, (vorher, bilder) = kennung.removeprefix(art.vorne), karte_stand(orte, art)
    if vorher == NIE or not protokoll.NAME.fullmatch(log) or vorher and _wann(vorher) > _wann(log):
        return
    bild = karte_bild(log, bilder, art)
    with contextlib.suppress(OSError):
        karte_gefragt(orte, art).write_text('\n'.join([NIE if nie else art.vorne+log, *([] if bild in bilder else bilder), bild])+'\n', encoding='utf-8')


def _wann(log):
    return protokoll.NAME.fullmatch(log)[1], log


def teilen_oder_nicht(titel, wohin):
    return [knopf('share', titel, wohin, main=True), knopf('no', 'Not now'), knopf(NIE, 'Don\'t ask again')]


def wie_lange(s):
    return '<1 min' if s < 60 else '%d min' % (s//60) if s < 3600 else '%d h %d min' % divmod(s//60, 60)


def auf_welchem(m):
    return dict(chip=(m['chip'] or 'Mac').replace('Apple ', ''), mac=', '.join(x for x in ('%s GB' % m['memory_GB'] if m['memory_GB'] else '', 'macOS %s' % m['macos'] if m['macos'] else '') if x))


def lange_sitzung(orte):
    """Je Sitzung einmal, wenn sie eine halbe Stunde oder laenger war oder ohne Zwischenbilder besonders schnell, mit dieser Fassung lief und gut zu Ende ging: ob jemand sie mit MetalWatch teilen
    moechte. Auch die vor der letzten zaehlt, wenn die letzte nur kurz war: Wer HybridMac mitten im Spiel hart beendet, sieht die Karte, wenn er es das naechste Mal oeffnet. Verschickt wird nichts:
    "Share my results" oeffnet das Formular, und absenden kann es nur der Mensch davor. `log`: Um welches es geht, muss die App wissen."""
    fassung, (zuletzt, bilder) = dieses_update(), karte_stand(orte)
    if not fassung or zuletzt == NIE:
        return None
    for p in protokoll.alle(orte)[:LANG_BLICK]:
        if zuletzt and _wann(p.name) <= _wann(zuletzt):
            return None
        try:
            s, _, dateien = protokoll.lesen(p)
            gut, wie = ausgegangen(s)
            if not gut or s['launcher'].get('update') != fassung:
                return None
            lief, b = s['performance'], s.get('benchmark')
            zeit = (lief.get('seconds') or 0)+(lief.get('menu_seconds') or 0)
            if s['benchmark_run'] or not b or bericht.warum_nicht(s, [n for n, _ in dateien]):
                continue
            lang = zeit >= LANG_S and lief['seconds'] >= WELT_S
            if not lang and not (b['average_fps'] > SCHNELL and b['seconds'] >= SCHNELL_S and not bericht.mit_zwischenbildern(s)):
                continue
            return dict(id=LANG+p.name, log=p.name, title='Enjoyed your last ride?', advice=None, wait=0, text='Share your results with MetalWatch!',
                        points=['It shows everybody how well HybridMac runs on which Mac.',
                                '“Share my results” opens MetalWatch right away, with everything filled in and the open world as the scene. Tick its two boxes and submit it with your GitHub account.',
                                'No names, no folders. Nothing is sent before you do that.'],
                        ride=dict(now='Enjoyed the ride?', picture=karte_bild(p.name, bilder), time=wie_lange(zeit), line=wie, fps='%.1f' % b['average_fps'], **auf_welchem(s['mac'])),
                        buttons=teilen_oder_nicht('Share my results', 'share'))
        except Exception:       # von einer frueheren Fassung, halb geschrieben, oder ein anderer Starter loescht es gerade: Dann fragt eben niemand
            return None
    return None


def abgestuerzt(s):
    """Woran diese Sitzung endete, wenn es ein Absturz war, sonst ''. Ein -9 ist nur einer, wenn dem Mac der Speicher ausging: Sonst hat jemand das Spiel hart beendet. Von einer, zu der niemand mehr
    das Ende aufschrieb, weiss man es nur, wenn der Mac seit ihrem Anfang neu gestartet ist: Dann blieb er wohl stehen oder ging aus. Was das Spiel ueberstanden hat, zaehlt nicht"""
    if s['settings'].get('version') == 'original':
        return ''
    if s['hang']:
        return 'Graphics chip hung'
    if s['ended'] == 'error' and s['exit_code'] == -9:
        return 'Memory ran out' if s['memory'].get('short') else ''
    if s['ended'] == 'still running or lost':
        return 'The Mac restarted' if wache.mac_start()[0] > dt.datetime.fromisoformat(s['started_utc']).timestamp() else ''
    return 'Game closed by itself' if s['ended'] == 'error' else ''


def absturz(orte):
    """Je Absturz einmal, wenn die letzte Sitzung einer war und mit dieser Fassung lief: ob jemand ihr Log schickt. Gleich danach, oder wenn HybridMac das naechste Mal aufgeht, auch nach einem Neustart des
    Macs. Verschickt wird nichts: "Share my log" oeffnet eine ausgefuellte Meldung bei uns und kopiert das Log, und absenden kann es nur der Mensch davor"""
    fassung, (zuletzt, bilder), p = dieses_update(), karte_stand(orte, PANNE), next(iter(protokoll.alle(orte)), None)
    if not fassung or not p or zuletzt == NIE or zuletzt and _wann(p.name) <= _wann(zuletzt):
        return None
    try:
        s = protokoll.lesen(p)[0]
        was, lief = abgestuerzt(s), s['performance']
        if not was or s['launcher'].get('update') != fassung:
            return None
        zeit, fps = max((lief.get('seconds') or 0)+(lief.get('menu_seconds') or 0), protokoll.dauer_s(s)), lief.get('average_fps')
        return dict(id=CRASH+p.name, log=p.name, title='Crashed last time?', advice=None, wait=0, text='Share your log!',
                    points=['It shows me where and why it stopped. That is how I find what to fix.',
                            '“Share my log” opens a message to HybridMac on GitHub, filled in, and copies the log. Click into the message, press ⌘V and submit it with your GitHub account.',
                            'Names, addresses and game files are already replaced. Nothing is sent before you do that.'],
                    ride=dict(now='Crashed?', picture=karte_bild(p.name, bilder, PANNE), time=wie_lange(zeit), line='and then it crashed', what=was, fps='%.1f' % fps if fps else '', **auf_welchem(s['mac'])),
                    buttons=teilen_oder_nicht('Share my log', 'report'))
    except Exception:       # von einer frueheren Fassung, halb geschrieben, oder ein anderer Starter loescht es gerade: Dann fragt eben niemand
        return None


def ausgegangen(s):
    """(Ging diese Sitzung gut zu Ende, was auf der Karte unter der Zeit steht). Gut ist auch, wenn jemand das Spiel von aussen schloss oder HybridMac hart beendete. Ist seit ihrem Anfang aber der Mac neu gestartet,
    blieb er vielleicht stehen, und nach einem -9 ohne genug Speicher nahm macOS das Spiel vielleicht selbst weg. Dann fragt niemand, ob es schoen war"""
    if s['hang'] or s['held_by_macos'] or s['guard'].get('at_the_end') or (s['guard'].get('dropouts_survived') or 0) > 2:
        return False, ''
    if s['ended'] in ('normal', 'stopped by you', 'quit from outside', 'benchmark finished'):
        return True, 'without a crash'
    if s['ended'] == 'still running or lost':
        an = dt.datetime.fromisoformat(s['started_utc']).timestamp()
        return 0 < wache.mac_start()[0] < an, 'on the road'
    return s['exit_code'] == -9 and not s['memory'].get('short'), 'on the road'


def ohne_strahlen_gefragt(orte):
    """Eine leere Datei, sobald jemand auf das Fenster geantwortet hat"""
    return orte.ordner/'ohne-strahlen-gefragt'


def ohne_strahlen_merken(orte):
    """Auf einer ganz vollen Platte geht das nicht. Dann fragt es beim naechsten Oeffnen noch einmal, und mehr geschieht nicht."""
    with contextlib.suppress(OSError):
        ohne_strahlen_gefragt(orte).touch()


def ohne_strahlen(lage, wunsch):
    """Einmal je Mac, nur auf M3 und M4: Die letzte Sitzung hatte drei oder mehr Aussetzer der Grafikkarte, und in fast allem, was dabei verloren ging, verfolgten Programme Strahlen. Dann
    bietet es an, Raytracing auszuschalten. Umgestellt wird nur mit dem Knopf, und Return drueckt ihn nicht ("use": Popups.swift). Wer gerade etwas ausprobiert ("trial"), wird nicht gefragt."""
    if lage.familie != 1009 or (wunsch['version'], wunsch['raytracing']) != ('hybrid', 'on') or 'use' not in os.environ.get(KNOEPFE, '').split() or ohne_strahlen_gefragt(lage.orte).exists():
        return None
    try:
        s = protokoll.lesen(protokoll.alle(lage.orte)[0])[0]
        g = s['guard']
        n, mit, ohne = g['dropouts_survived'], g['lost_with_rays'], g['lost_without_rays']
        if s['settings']['raytracing'] != 'on' or g['trial'] or min(n, mit) < 3 or mit <= 2*ohne:
            return None
    except Exception:       # keines da, von einer frueheren Fassung oder halb geschrieben: Dann fragt eben niemand
        return None
    return dict(id=AUSSETZER, title='The graphics chip stopped %d times' % n, advice=None, wait=0,
                text='That was in your last session. %s of the work it lost had ray tracing in it. You can play without ray tracing. I cannot promise that the chip stops less often then: nobody has measured it yet.' %
                     ('All' if not ohne else 'Most'),
                points=['Light and reflections look simpler without it. Your other settings stay as they are.',
                        'Some shaders are only needed without it. If they are not ready yet, the game builds them while you play, and may stutter at first.',
                        'To go back: Ray tracing on the tab Picture.',
                        'I ask this only once.'],
                buttons=[knopf('use', 'Turn it off', main=True), knopf('no', 'Leave it on')])


GEMESSEN = 'Measured on an M5 Pro as a Series X, the same walk: '
# (was jemand hat, was jetzt empfohlen ist) -> Titel und Punkte. Gemessen ist nur, was so dasteht. Die Zahlen: drei Fahrten vom 29.12.2026 und die Benchmarks von Spielern. MetalFX wird
# seitdem in Bewegung besser. Darum steht hier nirgends, um wie viel feiner FSR 4 ist, sondern nur, was auch danach stimmt
NEUES = {
    ('metalfx', 'light'): ('faster', [
        'FSR 4 instead of MetalFX, rendered at 960 × 544 instead of 1280 × 720.',
        GEMESSEN+'about 9 % more frames per second. The picture stays about as fine.',
        'On an M3 or M4 nobody has measured both yet. I calculated 5 to 15 % more frames there.']),
    ('compact', 'light'): ('faster', [
        'Rendered at 960 × 544 instead of 1280 × 720. FSR 4 stays on.',
        GEMESSEN+'about 9 % more frames per second, but 12 % less fine detail in motion.',
        'On your chip nobody has measured it yet. I calculated 10 to 15 % more frames.']),
    ('metalfx-max', 'standard'): ('new', [
        'FSR 4 instead of MetalFX. Everything else stays as it is.',
        'On an M5 Pro FSR 4 showed more fine detail in motion, with as many frames per second (measured on 29 December 2026).',
        'Players measured 28 frames per second with it on an M3 Max and 30, the limit, on an M4 Max. With MetalFX I calculated 1 or 2 more on the M3 Max.']),
    ('metalfx-max', 'compact'): ('faster', [
        'Series S instead of Series X: less work for the graphics chip, but also less detail.',
        'FSR 4 instead of MetalFX.',
        'With these settings a player measured 24.7 frames per second in the benchmark, on an M3 Max with 30 graphics cores like yours. With the ones you have I calculated about 22.']),
    ('basic', 'basic-light'): ('faster', [
        'Rendered at 960 × 544 instead of 1280 × 720. MetalFX stays on.',
        'The picture gets softer: it has 43 % fewer pixels to begin with.',
        'Nobody has measured it on an M1 or M2 yet. I estimate 5 to 15 % more frames.'])}


def bessere_gefragt(orte):
    """Darin steht je Zeile die Kennung eines dieser Fenster, auf das jemand geantwortet hat"""
    return orte.ordner/'bessere-gefragt'


def beantwortet(datei):
    try:
        return datei.read_text(encoding='utf-8').split()
    except (OSError, ValueError):
        return []


def dazu_merken(datei, kennung):
    """Auf einer ganz vollen Platte geht das nicht. Dann fragt es beim naechsten Oeffnen noch einmal, und mehr geschieht nicht."""
    with contextlib.suppress(OSError):
        datei.write_text('\n'.join(dict.fromkeys([*beantwortet(datei), kennung]))+'\n', encoding='utf-8')


def bessere_beantwortet(orte):
    return beantwortet(bessere_gefragt(orte))


def bessere_merken(orte, kennung):
    dazu_merken(bessere_gefragt(orte), kennung)


def bessere(lage, wunsch):
    """Einmal je Empfehlung, fuer alle, die noch genau das eingestellt haben, was hier bis zum 29.12.2026 empfohlen war: Jetzt ist es etwas anderes. Umgestellt wird nur mit dem Knopf.
    Wer etwas Eigenes hat, wird nie gefragt, auch nicht, wer im Spiel unter F10 einen anderen Hochrechner gewaehlt hat: Der ginge FSR 4 und MetalFX vor. Wer das Neue schon einmal gespielt
    hat, auch nicht: Der kennt es und ist zurueckgegangen. Fehlt dafuer nur FSR 4, holt der Knopf es, und danach kommt dieses Fenster mit den Einstellungen. Wer sie schon abgelehnt hat,
    hoert auch davon nichts mehr. Und wer noch nie gespielt hat, hat nichts von frueher."""
    alt = profile.fruehere(lage.geraet)
    if not alt or wunsch['version'] == 'original' or profile.profil_von(wunsch) != alt or not (lage.orte.ordner/'auswahl.json').exists() or f10.anderer_hochrechner(lage.orte):
        return None
    neu, (dann, titel) = profile.fuer(lage)[0], profile.mit_fsr4(lage)
    if neu == alt and wunsch['fsr4'] == 'on':       # auf dem M5 ist es schon gewaehlt und gilt, sobald es da ist
        return None
    ziel, kennung = (dann, BESSER_FSR4) if neu == alt else (neu, BESSER+neu)
    # Nach einem Update ist manchmal noch das alte Fenster offen. Dort drueckt Return jeden Hauptknopf, also auch den, der etwas umstellt: Dann wartet die Frage auf das neue
    if (alt, ziel) not in NEUES or {kennung, BESSER+ziel} & {*bessere_beantwortet(lage.orte)} or ('amd' if neu == alt else 'use') not in os.environ.get(KNOEPFE, '').split() or (
            schon_gespielt(lage.orte, alt, ziel)):
        return None
    was, punkte_ = NEUES[alt, ziel]
    punkte_, zahlen = [o.im_format(p, wunsch) for p in punkte_], '' if o.normal(wunsch) else ' The numbers are for 16:9.'        # die Groessen sind die seines Formats, gemessen ist es nur dort
    if neu == alt:
        return dict(id=kennung, title='I recommend FSR 4 for your %s now' % heisst(lage), advice=None, wait=0,
                    text='You play with the settings I recommended until now. I have new ones, but they need FSR 4, and it is not on this Mac yet.'+zahlen,
                    points=[*punkte_[:2], 'Setup says what it loads, from whom and how big it is, and asks first.',
                            'When it is ready, I ask you before anything changes.'],
                    buttons=[knopf('get', titel, 'amd', main=True), knopf('no', 'Not now')])
    if laufende_bilder(lage, wunsch) == 'redstone' and not o.redstone_gefahren(profile.anwenden(neu, wunsch)):
        punkte_ = [*punkte_, 'AMD Redstone stays on. Nobody has played with it at this size yet.']
    return dict(id=kennung, title='I have %s settings for your %s' % (was, heisst(lage)), advice=None, wait=0,
                text='You play with the ones I recommended until now. Nothing changes unless you click "Use them".'+zahlen,
                points=[*punkte_, 'Your shaders stay. To go back: "%s" on the tab Game under Profile.' % profile.name(alt)],
                buttons=[knopf('use', 'Use them', main=True), knopf('no', 'Keep mine')])


def selbst_gewaehlt(lage, vorher, wunsch):
    """Jemand hat im Fenster gerade selbst eingestellt, was hier frueher empfohlen war, und daneben stand schon, was es jetzt ist. Das ist die Antwort: Sonst ginge gleich nach dem Klick das
    Fenster auf, das davon abraet"""
    alt, neu = profile.fruehere(lage.geraet), profile.fuer(lage)[0]
    if alt and neu != alt and profile.profil_von(wunsch) == alt != profile.profil_von(vorher):
        bessere_merken(lage.orte, BESSER+neu)


def laufende_bilder(lage, wunsch):
    """Welche Zwischenbilder mit diesem Wunsch hier wirklich laufen"""
    return o.angepasst(wunsch, lage)[0]['frame_generation']


def bilder_bleiben(lage, vorher, wunsch):
    """Die Zwischenbilder gehoeren zu keinem Profil, haengen aber daran: Ohne FSR 4 macht Apple sie, auch wenn noch AMD Redstone gespeichert ist, und von selbst geht Redstone nur in der
    Groesse an, in der es gespielt wurde. "Use them" aendert daran nichts. `vorher`: was bis zum Klick galt. Zurueck kommt, was zu speichern ist"""
    laeuft = laufende_bilder(lage, vorher)
    return wunsch if laufende_bilder(lage, wunsch) == laeuft else dict(wunsch, frame_generation=laeuft)


def schon_gespielt(orte, alt, neu):
    """Liegt hier das Log einer guten Sitzung oder eines Benchmarks, in dem etwas von dem, was sich aendern wuerde, schon anders war?"""
    vorher, dann = profile.PROFILE[alt]['settings'], profile.PROFILE[neu]['settings']
    anders = [n for n in dann if dann[n] != vorher[n]]
    for p in protokoll.alle(orte):
        with contextlib.suppress(Exception):        # halb geschrieben, von einer anderen Fassung, oder ein anderer Starter loescht es gerade
            s = protokoll.lesen(p)[0]
            if s['ended'] in ('normal', 'stopped by you', 'benchmark finished') and any(s['settings'].get(n, vorher[n]) != vorher[n] for n in anders):
                return True
    return False


def redstone_gezeigt(orte):
    """Wie gefragt(): eine leere Datei, sobald jemand auf das Fenster geantwortet oder Redstone selbst gewaehlt hat."""
    return orte.ordner/'redstone-gezeigt'


def redstone(lage, wunsch):
    """Einmal je Mac, beim ersten Start nach dem Update oder nach Setup: AMD Redstone gibt es jetzt, und derselbe Knopf wie unter der Option holt es. Gleich nach
    dem Update ist noch das alte Fenster offen. Es kennt das Ziel "amd" nicht, dort waere der Hinweis verbraucht, und nichts geschaehe."""
    titel = next((t for t in (lage.amd_knopf(n, wunsch) for n in ('fsr4', 'frame_generation')) if t and 'Redstone' in t), '')
    if not titel or 'amd' not in os.environ.get(KNOEPFE, '').split() or redstone_gezeigt(lage.orte).exists():
        return None
    laenger, fsr4 = lage.redstone_laenger(), 'FSR 4' in titel
    mit = profile.mit_fsr4(lage)[0]
    empfohlen = fsr4 and bool(mit) and not lage.fuer_redstone        # auf M3 und M4 ist FSR 4 das, was es zu holen lohnt
    dann = profile.anwenden(mit, wunsch) if mit and not (lage.orte.ordner/'auswahl.json').exists() else wunsch        # ohne gespeicherte Einstellung gilt dann, was mit FSR 4 empfohlen ist
    return dict(id='redstone', title='New: AMD Redstone', wait=0,
                advice=dict(level='yes', text='Recommended for your %s.' % heisst(lage)) if lage.fuer_redstone else
                dict(level='yes', text='I recommend FSR 4 for your %s: it makes a sharp large picture out of a small one.' % heisst(lage)) if empfohlen else dict(level='no', text=laenger) if laenger else None,
                text='A neural network by AMD makes a picture between every two real ones, so motion looks smoother. One click gets it for your Mac.',
                points=['FSR 4 is not on this Mac yet, and the same click gets it'+(': it makes a sharp large picture out of a small one.' if not empfohlen else '.')]*fsr4+[
                        'Setup says what it loads, from whom and how big it is, and asks first.',
                        'When it is ready, HybridMac uses it from the next start on.' if umstieg.redstone_kommt(lage, dann) and o.redstone_gefahren(dann) else
                        'When it is ready, choose it on the tab Picture under Frame generation.',
                        'AMD Redstone: '+laenger if empfohlen else 'The game itself gets no faster. Each made picture costs graphics time and a little input delay.',
                        'It works with every output size. %s F10 switches it in the game.' % (
                            'In 16:10 it ran for five minutes in a test drive so far.' if wunsch['aspect'] == '16x10' else
                            'So far it was only played %sat 1080p, rendered at 1280 × 720.' % ('' if o.normal(wunsch) else 'in 16:9, '))],
                buttons=[knopf('get', titel, 'amd', main=True), knopf('no', 'Not now')])


def mehr_gezeigt(orte):
    """Eine leere Datei, sobald jemand auf das Fenster geantwortet oder 3× oder 4× selbst gewaehlt hat"""
    return orte.ordner/'mehr-bilder-gezeigt'


# Echte und gezeigte Bilder je Sekunde beim Fahren auf einem M5 Pro mit 120 Hz, Ausgabe 1440p, mit Raytracing (gemessen am 30.12.2026). Bei 2× sind es genau zweimal
# die echten, bei 4× fuenf Sekunden mit 26 echten, seit auch bei 24 bis 29 echten das dritte gemachte Bild kommt
TACHO = {'2': (27, 54), '3': (26, 78), '4': (26, 102)}


def mehr_bilder(lage, wunsch):
    """Einmal je Mac: AMD Redstone macht jetzt bis zu drei Bilder je echtem. Erst ab dem M3, denn davor kostet schon eines die Karte viel Zeit, und nur mit einem Schirm, der mehr als 60 Hz hat: Auf einem mit 60
    ist fuer mehr als eines meist kein Platz. Es kommt nur, wo es mit der jetzigen Wahl auch geht. Fehlen AMDs Dateien, holt sie der Knopf. Umgestellt wird sonst nur mit dem Knopf, und Return drueckt ihn nicht."""
    hz = os.environ.get(HZ, '')
    if ('frames' not in os.environ.get(KNOEPFE, '').split() or (lage.familie or 0) < o.AB_M3 or not hz.isdigit() or int(hz) <= 60 or mehr_gezeigt(lage.orte).exists() or o.vielfaches(wunsch) > 2 or
            not o.gilt('frame_generation', wunsch) or not lage.bietet('frame_multiplier', wunsch)):
        return None
    holen = next((t for t in (lage.amd_knopf(n, wunsch) for n in ('fsr4', 'frame_generation')) if t and 'Redstone' in t), '')
    if not holen and o.sperre('frame_generation', 'redstone', o.angepasst(wunsch, lage)[0], lage):
        return None
    alt = not lage.fuer_redstone
    return dict(id=MEHR, title='AMD Redstone: now up to 4×', advice=None, wait=0, points=[],
                text='%sThe numbers were measured on an M5 Pro at 1440p%s.' % (
                    'When it is ready, choose 3× or 4× on the tab Picture, in the menu under Frame generation. ' if holen else 'The controls still follow the real pictures. ',
                    ', and nobody has measured it on an %s yet' % heisst(lage) if alt else ''),
                frames=dict(name=o.NACH_ID['frame_multiplier'].titel, chosen='3' if alt else '4', soon=['MetalFX with more than 2×', 'Coming soon!'],
                            values=[dict(id=w.id, name=w.name, real=TACHO[w.id][0], shown=TACHO[w.id][1]) for w in o.NACH_ID['frame_multiplier'].werte],
                            facts=['Smoother gameplay', 'Up to three made pictures for each real one, and all of them at even gaps.',
                                   'A little later than 2×', 'All of them come from what the networks of AMD made. What you do shows about 9 ms later (measured).',
                                   'On the Neural Engine', 'From M3 on it does most of the work, at 4K as well. That leaves the graphics chip to the game.']),
                buttons=([knopf('get', holen, 'amd', main=True)] if holen else [knopf(w.id, 'Use '+w.name) for w in o.NACH_ID['frame_multiplier'].werte])+[knopf('no', 'Not now')])


def statt_gesagt(orte):
    """Darin steht je Zeile die Kennung eines der Fenster von redstone_geht_nicht, das jemand weggeklickt hat"""
    return orte.ordner/'redstone-statt-gesagt'


def warum_kein_redstone(lage, wunsch, wahl):
    """(Kurz fuer die Kennung, der Satz, der Knopf, der es behebt, oder ''), wenn AMD Redstone gewaehlt ist und auf diesem Mac nicht geht. None = es geht, oder es liegt an einer anderen
    Einstellung, die jemand selbst so gewaehlt hat: Dann steht der Grund daneben, und niemand muss es ihm sagen"""
    if wunsch['frame_generation'] != 'redstone' or wahl['frame_generation'] == 'redstone' or wahl['version'] == 'original' or o.sperre('frame_generation', 'redstone', wunsch):
        return None
    stand, satz = lage.redstone_stand(), o.sperre('frame_generation', 'redstone', dict(wahl, fsr4=wunsch['fsr4']), lage)
    if stand != 'gut':
        holen = next((t for t in (lage.amd_knopf(n, wunsch) for n in ('fsr4', 'frame_generation')) if t), '')
        return ('old-'+(umwandler_fassung() or '')[:12] if stand == 'alt' else 'failed' if stand == 'durchgefallen' else 'missing', satz, 'Make them again' if holen and stand == 'alt' else holen)
    if wahl['fsr4'] != 'on':
        return 'fsr4', 'It needs FSR 4, and that is not ready on this Mac.', lage.amd_knopf('fsr4', wunsch) or ''
    return 'size' if lage.ohne_redstone_groesse(o.ausgabe(wahl, o.skaliert_auf(wahl))) else 'other', satz, ''


def redstone_geht_nicht(lage, wunsch):
    """Wer AMD Redstone gewaehlt hat und stattdessen Apple MetalFX bekommt oder gar keine Zwischenbilder, soll es erfahren: je Ursache ein Mal, mit dem Knopf, der es behebt, wenn es einen
    gibt. Den kennt ein Fenster von frueher vielleicht nicht, dann wartet es auf das neue."""
    wahl = o.angepasst(wunsch, lage)[0]
    kurz, satz, holen = warum_kein_redstone(lage, wunsch, wahl) or ('', '', '')
    if not kurz or STATT+kurz in beantwortet(statt_gesagt(lage.orte)) or holen and 'amd' not in os.environ.get(KNOEPFE, '').split():
        return None
    apple = wahl['frame_generation'] == 'on'
    return dict(id=STATT+kurz, title='Apple MetalFX stands in for AMD Redstone' if apple else 'AMD Redstone does not work on this Mac now', advice=None, wait=0,
                text='You chose AMD Redstone for the pictures in between. It does not work on this Mac right now, so '+('Apple MetalFX makes them.' if apple else 'there are none.'),
                points=[satz, 'Your choice is kept. '+('At a size its files know, AMD Redstone makes them again.' if kurz == 'size' else 'As soon as AMD Redstone works, HybridMac uses it again.')]+[
                        'Setup asks first if it has to download anything.']*bool(holen),
                buttons=[knopf('get', holen, 'amd', main=True), knopf('no', 'Not now')] if holen else [knopf('ok', 'OK', main=True)])


def gefragt(orte):
    """Eine leere Datei neben auswahl.json und nicht darin, aus demselben Grund wie in tasten.py. Sie entsteht mit der Antwort auf das Fenster, oder wenn jemand
    die Option selbst einschaltet: Nach manchem Haenger schaltet die Wache sie wieder aus, und dann soll hier niemand dafuer werben."""
    return orte.ordner/'m5-gefragt'


def m5_shaders(lage, wunsch):
    """Einmal auf M3 und M4: Diese Option gibt es, wir empfehlen sie dort, und manche Sitzung damit endete mit einem Haenger. Alles drei soll gelesen sein, darum die drei
    Sekunden."""
    if wunsch['m5_shaders'] == 'on' or not o.gilt('m5_shaders', wunsch) or o.sperre('m5_shaders', 'on', wunsch, lage) or gefragt(lage.orte).exists():
        return None
    return dict(id='m5_shaders', title='HybridMac may run faster on your %s' % heisst(lage), advice=dict(level='yes', text='Recommended for your %s.' % heisst(lage)), wait=3,
                text='M3/M4 Experimental Shader Speedup leaves out a safety check that costs your graphics chip time. I recommend it for M3 and M4. '
                     'Players have run it for up to an hour at a time. Some of these sessions ended with a hang, as some do without it. So please watch the picture.',
                points=['Play with the session log on Medium while you try it. "Turn it on" sets that too.',
                        'If the picture looks wrong, take a screenshot and share it together with the log.',
                        'If the graphics chip hangs so that you have to restart the Mac, the setting turns itself off.',
                        'It needs a second set of shaders: up to 6 GB, and about as long as the first time. The game waits for them unless you turn it off again.'],
                buttons=[knopf('on', 'Turn it on', 'shaders', main=True), knopf('no', 'Not now')])


def update(lage, neu):
    """Was sich geaendert hat und ob es sich fuer diesen Chip lohnt. Ohne Eintraege in changes.json (tools/update) die Titel der Commits, ohne Rat."""
    if not neu:
        return None
    texte, alle_punkte, betrifft = punkte(lage, neu['updates'])
    rat = None
    gruende = [x['recommended']['why'] for x in neu['updates'] if betrifft(x['recommended']['chips'])]
    if gruende:
        rat = dict(level='yes', text=('Recommended for your %s. %s' % (heisst(lage), gruende[0])).strip())
    elif alle_punkte and not any(betrifft(c['chips']) for c in alle_punkte) and 0 < (lage.familie or 0) <= NEUESTE:       # von einem neueren Chip weiss die Liste nichts
        rat = dict(level='no', text='Nothing in it is for your %s. You can skip it.' % heisst(lage))
    return dict(id='update', title='There is an update', text='It is built next to the version you have now. Your settings, saves and shaders stay, and you can go back.',
                points=knapp(texte or neu['subjects']), advice=rat, wait=0, buttons=[knopf('now', 'Update now', 'update', main=True), knopf('later', 'Later')])


def punkte(lage, updates):
    """(Die Texte, alle Eintraege, eine Funktion, die sagt, ob einer diesen Chip betrifft). Was nur manche angeht, zuerst. Passt nicht alles ins Fenster, fehlt, was nur andere Chips angeht: Die Liste
    vom 29.12.2026 hatte neun Zeilen, und auf jedem Mac stand am Ende "and 2 more", auch fuer etwas, das ihn anging"""
    chip = (re.match(r'Apple (M\d+)\b', lage.chip) or ['', ''])[1]
    alle_ = [c for x in updates for c in x['changes']]

    def betrifft(chips):
        return chips == 'all' or bool(chip) and chip in chips
    texte = [c['text'] for c in sorted(alle_, key=lambda c: 1 if c['chips'] == 'all' else 0 if betrifft(c['chips']) else 2)]
    eigene = [c['text'] for c in alle_ if betrifft(c['chips'])]
    return texte if knapp(texte) == list(filter(None, dict.fromkeys(texte))) else [t for t in texte if t in eigene] or texte, alle_, betrifft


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
