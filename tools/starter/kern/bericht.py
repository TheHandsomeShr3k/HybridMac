# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Benchmark: Aus einem Session log wird ein kurzer Text zum Vergleichen, mit echter Bildrate, Szene, Chip, RAM, Einstellungen und Commit.
Er ist so geschrieben, wie ihn der Auswerter von MetalWatch VI liest (metalwatch-vi.github.io/bench), dazu kommt der Link zu dessen
Formular und der zu einer Meldung bei uns, beide fertig ausgefuellt. Verschickt wird nichts: Sie gehen im Browser auf, absenden kann nur
der Mensch davor. Ebenso die Meldung zu irgendeinem Log (teilen). Gezaehlt wird jedes echte Bild, im eingebauten Benchmark (benchmark.py) genau 4 Minuten lang, sonst ab zwei Minuten nach
dem Laden bis zum Ende. Ausgesucht wird nichts."""
import csv
import io
import re
import statistics as st
import urllib.parse
import zipfile

from . import gesetzt, karte_voll, langsam, lesefehler, menue, mitrechner, optionen as o, privat, profile, ruckler, schirme, speicher, umgebung, verloren, wache, zeittafel
from .kopie import muss

QUELLE = 'https://github.com/TheHandsomeShr3k/HybridMac'
MELDUNG = QUELLE+'/issues/new'
FORMULAR = 'https://github.com/metalwatch-vi/metalwatch-vi.github.io/issues/new'
AUFWAERMEN_S, MINDESTENS_S, FENSTER_S = 120, 120, 5
WEG_S, MESSEN_S = 60, 240           # der eingebaute Benchmark: so lange nach dem Laden der Welt beginnt er, und so lange zaehlt er
BILDER, ANTEIL, AUFTRAEGE = 150, 135, 5
ZEILEN = 12             # so viele Zeilen hat der Verlauf hoechstens, sonst wird der Link fuer GitHub zu lang
LINK_MAX = 6800         # verschluesselt gezaehlt: Wer nicht angemeldet ist, kommt erst auf GitHubs Anmeldeseite, und die nimmt die Adresse so bis 6845 Zeichen
# Woertlich aus dem Formular, sonst bleibt das Feld bei GitHub leer (Stand: 28.12.2026, test_die_auswahl_des_formulars)
SZENEN = {'world': 'Open World - Free Roam / Driving / City / Highway (heaviest)',
          'water': 'Chapter 1 - Boat & Water Sequence (GPU-heavy exterior)',
          'street': 'Prologue - Interior / Rooftop / Street Chase (mixed)',
          'cell': 'Prologue - Cell / Corridor (light interior)',
          'menu': 'Menus / Intro / Cutscene (non-gameplay)',
          'replay': 'Automated Replay / Headless (e.g., fixed-camera / frame replay)'}
EINGEBAUT = 'Built-in Port Benchmark (e.g., HybridMac 4m, WinMac 5m)'
ART = 'Hybrid - Wine (Native ARM64 CrossArch or Rosetta 2) + Direct Metal (WinMac, Florida Driving Sim, HybridMac, MacBox GDK, ZverDVD, Silica)'
STRAHLEN = {'on': 'Hardware Metal RT (M3+ ray queries - Full or Indoors)', 'off': 'RT / BVH Disabled (RT Off / BVH_BUILDER=0)', '': 'Stock defaults / Not sure'}
ZWISCHEN = {False: 'Frame Generation OFF (preferred - pure native FPS)', True: 'FG ON during run, reporting rendered-only native FPS (includes FG GPU cost)'}
BAU = {False: 'Stock release / unmodified main', True: 'Custom build (open PRs, local patches, or custom branch)', None: 'Not sure'}
KONSOLE = {'x': 'Xbox Series X', 's': 'Xbox Series S'}


def ziel(wahl):
    """Wie viele Bilder je Sekunde das Spiel hoechstens macht: 30, so viele verlangt es selbst, ausser im Starter ist eine andere Grenze gewaehlt. None = keine.
    Logs der Fassungen davor kennen die Einstellung nicht, und das Original hat sie nicht: Dort sind es immer 30."""
    return 30 if wahl.get('version') == 'original' else o.echte_bilder(wahl)


def andere_grenze(wahl):
    """[Satz], wenn eine andere Grenze als 30 eingestellt war: Wer vergleicht, muss das wissen. Sonst []."""
    n = ziel(wahl)
    return [] if n == 30 else ['frame limit: %d FPS, set in the starter; the game itself asks for 30' % n if n else 'no frame limit']


ANFANG = 'the first minute in the world runs at 30 all the same, and it counts here'       # hoechstens bis Bild 3600 (protokoll.py, SCHNELLER_AB)


def welt(bilder, von=0):
    """Das erste Bild der geladenen Welt, als Stelle in der Liste, None = noch nicht da: Von 150 Bildern ab dort haben mindestens 135 fuenf
    Auftraege oder mehr. Menue und Ladebild haben hoechstens vier. Nachgesehen am 25.12.2026 an neun Fahrten."""
    n = 0
    for i in range(von, len(bilder)):
        n += bilder[i][6] >= AUFTRAEGE
        if i-von >= BILDER:
            n -= bilder[i-BILDER][6] >= AUFTRAEGE
        if n >= ANTEIL and i-von >= BILDER-1:
            return i-BILDER+1
    return None


def in_der_welt(bilder):
    """Nur die Bilder der Spielwelt, ab dem zweiten. In einem Menue schafft fast jeder Mac die 30: Wer lange in der Pause war, las sonst 26 Bilder je Sekunde, wo es im
    Spiel 20 waren. Das erste nach einem Menue bleibt auch weg, denn sein Abstand begann noch dort."""
    return [b for a, b in zip(bilder, bilder[1:]) if min(a[6], b[6]) >= wache.WELT]


def strecke(bilder):
    """Die Bilder, die im eingebauten Benchmark zaehlen, [] = er wurde nicht fertig. Ein Menue und ein verdecktes Fenster (dann kommt kein Bild) sind kein
    Spiel: Neun Zehntel der Zeit muessen Bilder der Welt sein, und ein einzelnes Bild zaehlt dafuer hoechstens eine Sekunde."""
    da = welt(bilder)
    if da is None:
        return []
    a, b = (next((i for i in range(da, len(bilder)) if bilder[i][1] > bilder[da][1]+s*1e9), None) for s in (WEG_S, WEG_S+MESSEN_S))
    s = bilder[a:b] if b else []
    return s if sum(min(x[2], 1000) for x in s if x[6] >= AUFTRAEGE) >= .9*MESSEN_S*1000 else []


def messen(bilder, takt=(), ziel=30, fenster=()):
    """Die Zahlen aus allen Bildern der Welt eines gewoehnlichen Laufs (protokoll.Auftraege.bilder) und dem Takt der Grafikkarte: (Zeit in ns, MHz).
    {} = zu kurz gespielt."""
    b, ms = in_der_welt(bilder[wache.GELADEN-1:]), 0.
    for i, x in enumerate(b):
        if ms >= AUFWAERMEN_S*1000:
            b = b[i:]
            break
        ms += x[2]
    else:
        return {}
    return zaehlen(b, takt, ziel, fenster) if sum(x[2] for x in b) >= MINDESTENS_S*1000 else {}


def zaehlen(b, takt=(), ziel=30, gewartet=()):
    """Die Zahlen aus genau diesen Bildern. Alle Fenster und Minuten sind Zeit, keine Bilderzahl: Sie stimmen bei jeder Bildrate. `gewartet`: Auftraege.fenster."""
    from .protokoll import werte
    schritt = -(-sum(x[2] for x in b)//(ZEILEN*60000))         # Minuten je Zeile im Verlauf, aufgerundet
    fenster, verlauf = [], []
    for liste, dauer in ((fenster, FENSTER_S*1000), (verlauf, schritt*60000)):
        teil, ms = [], 0.
        for x in b:
            teil.append(x)
            ms += x[2]
            if ms >= dauer:
                liste.append((teil, ms))
                teil, ms = [], 0.
        if liste is verlauf and ms >= dauer/4:      # der angefangene Rest, wenn er lang genug ist
            liste.append((teil, ms))
    f = sorted(1000*len(t)/ms for t, ms in fenster)
    ab = lambda grenze: round(100*sum(round(x, 1) >= grenze for x in f)/len(f))        # gerundet wie die Zahlen daneben, sonst faellt 29.99 durch

    def mhz(teil):
        da = {int(x[1]//1e9) for x in teil}         # Sekunden mit einem dieser Bilder: Ein Menue dazwischen zaehlt nicht, dort taktet die Karte herunter
        w = [m for z, m in takt if int(z//1e9) in da]
        return [round(st.mean(w))] if w else []
    return dict(werte(b, ziel, None, gewartet), median_fps=round(1000/st.median(x[2] for x in b), 2), gpu_ms=round(st.median(x[3] for x in b), 1),
                windows=dict(n=len(f), min=round(f[0], 1), p5=round(f[int(len(f)*.05)], 1), p10=round(f[int(len(f)*.1)], 1), median=round(st.median(f), 1),
                             mean=round(st.mean(f), 1), from_20_pct=ab(20), from_25_pct=ab(25), from_30_pct=ab(30)),
                minutes_per_row=int(schritt), rows=[[round(1000*len(t)/ms, 1), round(st.median(x[2] for x in t), 1), round(100*sum(x[3] for x in t)/ms), *mhz(t)]
                                                    for t, ms in verlauf])


def nachmessen(p, ziel=30):
    """Dasselbe aus der Datei. Logs der Fassungen davor haben die Zahlen noch nicht in der Zusammenfassung, aber eine Zeile je Bild."""
    with zipfile.ZipFile(p) as z:
        if 'frames.csv' not in z.namelist():
            return {}
        zahl, tafel = lambda x: float(x or 0), lambda n: csv.DictReader(io.StringIO(z.read(n).decode('utf-8')))
        return messen([(int(x['frame']), zahl(x['t_s'])*1e9, zahl(x['interval_ms']), zahl(x['gpu_busy_ms']), zahl(x['gpu_idle_ms']), zahl(x['queue_ms']),
                        int(x['buffers'] or 0), int(x.get('generated') or 0)) for x in tafel('frames.csv')],
                      [(zahl(x['t_s'])*1e9, float(x['gpu_mhz'])) for x in tafel('seconds.csv') if x.get('gpu_mhz')], ziel)


def nicht_vorn(fest):
    """Nur vor allen anderen Fenstern gilt der Spielmodus. War das Spiel im Benchmark laenger dahinter, gehoert das zum Ergebnis."""
    p = (fest or {}).get('front_pct')
    return '' if p is None or p >= 95 else 'the game was %s, and Game Mode needs that' % ('in front for only %d %% of the time' % p if p else 'never in front')


def anschlag(b):
    """(Bilder je Sekunde, wessen Grenze das ist, der Satz dazu), wenn der Mac vielleicht mehr koennte. () = er selbst hat gebremst."""
    from .protokoll import GRENZE_SCHIRM, GRENZE_SPIEL
    was = b['limited_by']
    if was == GRENZE_SPIEL:
        return 30, 'the limit of the game', 'the game itself asks for 30 frames per second and no more'
    if was == GRENZE_SCHIRM:
        return round(b['average_fps']), 'the limit of the screen', 'the screen shows no more frames per second'
    n = int(was.split()[0]) if was.endswith(' FPS limit') else 0
    return (n, 'the limit you chose', '%d frames per second is the limit you chose' % n) if n else ()


def ergebnis(b):
    if not b:
        return ''
    n, wessen, _ = anschlag(b) or (0, '', '')
    return '%.1f FPS on average, %.1f in the median%s' % (b['average_fps'], b['median_fps'], ', '+wessen if n and b['average_fps'] > 29.5*n/30 else '')


def zahlen(s):
    """Fuer die Seite mit dem Ergebnis im Fenster: wie lange die Karte an einem Bild rechnet, wie viel Zeit von einem zum naechsten vergeht, was das heisst
    (die wichtigste Zahl zwischen **), und der Verlauf in Minuten. None = kein eingebauter Benchmark oder kein Ergebnis."""
    from .protokoll import GRENZE_ZWISCHEN
    b = s.get('benchmark')
    if not b or not s.get('benchmark_run'):
        return None
    zahl = 'The graphics chip needed **%.1f of the %.1f ms** ' % (b['gpu_ms'], b['median_ms'])
    grenze = anschlag(b)        # hier immer die des Spiels: Der eingebaute Benchmark laeuft nur mit 30
    satz = (grenze[2][0].upper()+grenze[2][1:]+'. ' + zahl + 'it has for each.' if grenze else
            zahl + 'from one frame to the next. '+{'graphics chip': 'It', GRENZE_ZWISCHEN: 'The screen, with frame generation,'}.get(b['limited_by'], 'The processor')+' is what limits the speed here.')
    return dict(text=satz, chip=b['gpu_ms'], next=b['median_ms'], rows=[x[:3] for x in b['rows']])


def warum_nicht(s, namen=()):
    """Warum aus diesem Log kein Benchmark wird, '' = es geht."""
    if s.get('benchmark_run') and not s['benchmark_run']['finished']:
        return 'The benchmark was not finished, so there is no result. It ends by itself, %d minutes after the world is loaded, and a long time in a menu or out of sight does not count.' % ((WEG_S+MESSEN_S)//60)
    if s.get('benchmark_run') and s['performance'].get('generated_frames'):
        return 'Frame generation was switched on while the benchmark ran, so it cannot be compared with others. Do it once more without.'
    if s['performance'].get('from_5s_averages'):
        return 'This session has no line per frame. The original WinMac writes none, and before macOS 26 nobody does.'
    if 'benchmark' not in s and 'frames.csv' not in namen:
        return 'This log has no line per frame. Play once more with this version.'
    if not s.get('benchmark', True):
        return 'Too short for a benchmark: it takes at least 4 minutes in the world, the first 2 of them do not count.'
    return ''


def mit_zwischenbildern(s):
    """Auch wenn sie erst im Spiel dazukamen (F10). Gezaehlt werden sie nie, aber sie kosten die Karte Zeit, und wer vergleicht, muss das wissen."""
    return s['settings'].get('frame_generation', 'off') != 'off' or bool(s['performance'].get('generated_frames'))


def strahlen(s):
    """'on', 'off' oder '' = weder noch: Das Log bestaetigt sie nicht, oder ein Aussetzer hat sie mitten im Spiel abgeschaltet."""
    an = s['settings']['raytracing']
    return '' if an == 'on' and (s['confirmed_by_log'].get('raytracing') is False or s['guard'].get('without_rays')) else an


def zwischenschritt(s):
    """[Groesse], wenn FSR 4 oder MetalFX auf weniger als die Ausgabe gerechnet hat (optionen.skaliert_auf), sonst []. Logs von frueher nennen sie nicht."""
    return [x for x in [s.get('scaled_to')] if x and list(x) != list(s['output'])]


def form(s):
    """['16:10'], wenn das Bild dieser Sitzung ein anderes Format als 16:9 hatte, sonst []. Gewaehlt ist es auch, wenn das Spiel es nicht nahm."""
    return [] if o.normal(s['settings']) or s.get('shape_left_out') else [o.format_von(s['settings']).name]


def bild_text(s):
    weg = ', '+s['upscaler_way'] if s.get('upscaler_way') else ''       # nur mit MetalFX, und Logs von frueher nennen ihn nicht
    return '%s%d x %d, %sshown at %d x %d, upscaler %s%s' % (''.join(x+', ' for x in form(s)), *s['rendered'], ''.join('made %d x %d first, ' % tuple(x) for x in zwischenschritt(s)), *s['output'], s['upscaler'] or 'unknown', weg)


def bildschirm(s):
    """Aufloesung, Skalierer und was an der Welt weniger ist als im Spiel vorgesehen. Wer vergleicht, muss das wissen."""
    w = s['settings']
    z = form(s)+([' -> '.join('%dx%d' % tuple(x) for x in (s['rendered'], *zwischenschritt(s), s['output']))] if s['rendered'] and s['output'] else [])
    z.append("the game's own upscaler" if s['upscaler'] == 'game' else s['upscaler'] or 'upscaler unknown')
    return ', '.join(z+['%s %s' % (o.NACH_ID[n].titel.lower(), o.zeigen(n, w[n])) for n in ('draw_distance', 'pedestrians', 'traffic')])


def strom_text(s):
    """Strom oder Akku, Energiemodus und Waermestufe am Anfang und am Ende. '' bei einem Lauf, der das noch nicht festhielt."""
    def einer(x):
        teile = dict(source='%(source)s (%(battery_pct)d %%)' if x.get('source') == 'battery' and 'battery_pct' in x else '%(source)s', mode='energy mode %(mode)s', heat='heat level %(heat)d')
        return ', '.join(teil % x for n, teil in teile.items() if n in x)
    a, z = (einer(s.get('power', {}).get(n) or {}) for n in ('start', 'end'))
    return a+' at the start and at the end' if a and a == z else '; '.join(t+' at the '+n for t, n in ((a, 'start'), (z, 'end')) if t)


def spieltempo(s):
    """'' ab 97 %, und wenn es niemand gezaehlt hat. Wer weniger echte Bilder hat, als das Spiel fuer seine Uhr braucht, sieht es in Zeitlupe, waehrend der Ton normal laeuft"""
    p = (s.get('game_clock') or {}).get('pct', 100)
    if round(p) >= 97:
        return ''
    try:
        ab = round(1/float(s['switches'].get('WINMAC_TIME_STEP_MAX') or 1/15))        # leer: 1/15 s je Bild, wie das Spiel es will
    except (ValueError, ZeroDivisionError):
        ab = 0
    return 'the game ran at %d %% of real time' % round(p)+(', because below %d real frames per second its clock falls behind' % ab if ab else '')


def stopps(s):
    """'' wenn es keine gab. Der letzte kurz vor dem Ende zaehlt mit, aber ob es danach weitergegangen waere, weiss niemand."""
    n = s['guard'].get('dropouts_survived') or 0
    return 'the graphics chip stopped for a moment %d time%s%s' % (n, 's'*(n != 1), ', the last one right before the game was quit' if s['guard'].get('at_the_end') else ' and the game went on') if n else ''


def ausdauer(s, b):
    """Wie lange, wie viel Speicher, wie warm, und ob etwas schiefging: alles aus dieser Sitzung. Was nicht gemessen wurde, fehlt, und "crash-free" steht nur da, wenn das Spiel
    richtig zu Ende ging."""
    from .protokoll import dauer_s
    k, minuten = s['memory'], dauer_s(s)//60
    gut = 'crash-free' if not s['hang'] and s['ended'] in ('normal', 'stopped by you', 'quit from outside', 'benchmark finished') else \
        'ended by a hang of the graphics chip' if s['hang'] or s['ended'] == 'hang' else 'closed by force, no crash in the log' if s['ended'] == 'error' and s['exit_code'] == -9 else \
        'ended by an error' if s['ended'] == 'error' else 'no end in the log'
    quellen = {x.get('source') for x in s.get('power', {}).values() if x.get('source')}
    z = ['%dm measured' % (b['seconds']//60)+(' / %dm total ' % minuten if minuten >= b['seconds']//60 else ', ')+gut]
    z += ['%d frames >100 ms' % n for n in [b.get('over_100_ms')] if n is not None]
    if k['peak_GB']:
        z += ['%.1f GB peak RAM' % k['peak_GB'], *['+%.1f GB swap delta' % n for n in [k.get('swap_delta_GB')] if n is not None], 'thermal level %d' % s['thermal_max']]
    z += ['%d GPU errors' % n+' in the part of the log that is left'*bool(s.get('left_out_MB')) for n in [s.get('gpu_errors')] if n is not None]
    z += [x for x in [stopps(s), spieltempo(s).split(',')[0]] if x]
    return ', '.join(z+['AC power' if quellen == {'power adapter'} else 'battery power' if quellen == {'battery'} else 'partly on battery']*bool(quellen))


def text(s, b, szene, notiz=''):
    """Der Text. Das Wort im Namen des Originals darf nicht vorkommen: Daran erkennt der Auswerter dessen Logs und schriebe ihm unsere Zahlen zu."""
    from . import benchmark
    from .protokoll import dauer_s
    m, w, f, k, fest = s['mac'], s['settings'], b['windows'], s['memory'], s.get('benchmark_run')
    dazu, minuten = mit_zwischenbildern(s), dauer_s(s)//60
    rt = 'on, Hardware RT (ray queries)' if w['raytracing'] == 'on' else 'off'
    if s['confirmed_by_log'].get('raytracing') is False:
        rt += ' (not confirmed by the log)'
    if s['guard'].get('without_rays'):
        rt += ', until the graphics chip stopped for a moment: from then on it was off'
    art = o.zeigen('frame_generation', w['frame_generation'], w) if w.get('frame_generation', 'off') != 'off' else 'switched on in the game'
    z = ['HybridMac session log: rendered-only native FPS. Frame generation was ON (%s), its frames are not counted here' % art if dazu else
         'HybridMac benchmark log: real frames only, frame generation off',
         'timestamp=%sZ commit=%s source=%s' % (s['started_utc'][:19], s['version']['commit'] or 'unknown', QUELLE),
         'host: Model: %s | Chip: %s | GPU: %sc | RAM: %s GB | macOS: %s%s' % (
             m.get('model_id') or m['model'] or 'unknown', m['chip'], m['gpu_cores'], m['memory_GB'], m['macos'], ' (%s)' % m['build'] if m['build'] else ''),
         'profile: %s | res: %s | fg=%s' % (KONSOLE[w['console']], bildschirm(s), 'ON' if dazu else 'OFF'),
         'scene: '+SZENEN[szene]]
    if fest:
        z.append('benchmark: the built-in one, %s, save %s: the same save, settings and %d minutes on every Mac' % (KONSOLE[fest['profile']], fest.get('save', 'unknown'), MESSEN_S//60))
        z += ['different on this Mac: '+', '.join(fest['differs'])]*bool(fest['differs'])
    if nicht_vorn(fest):
        z.append('please note: '+nicht_vorn(fest))
    if fest and s.get('menu_changes'):      # womit er begann, ist ueberall gleich, F10 und F7 gehen trotzdem
        z.append('please note: changed while it ran, so it may not compare with others: '+menue.text(s['menu_changes']))
    if notiz:
        z.append('what: '+notiz)
    z += ['ray tracing: '+rt,
          'settings: "%s", version %s, %s, %s%s%s' % (s['profile'], s['version']['name'], o.zeigen('display', w['display']).lower(), 'prepared shaders' if w['prewarmed'] == 'on' else 'empty shader cache',
                                                      '' if w.get('hdr') != 'on' else ', HDR on' if s['confirmed_by_log'].get('hdr') else ', HDR on but not shown', o.experimente(w)),
          *['hang log: on, it costs '+umgebung.HANGLOG_KOSTET]*umgebung.mit_hanglog(s['switches']),
          *['speed log: on, it costs %s, so this Mac is faster without it; %s' % (umgebung.SPEEDLOG_KOSTET, x) for x in [zeittafel.verweis(s.get('speed_log'))] if x],
          *['precautions against hangs, '+re.sub('WINMAC_(M4_)?', '', x) for x in [umgebung.stufe_text(s['guard'].get('step'), s['switches'])] if x],
          *['on trial against %s, ' % umgebung.versuch_gegen(s['guard'].get('trial'))+re.sub('WINMAC_(M4_)?', '', x) for x in [umgebung.versuch_text(s['guard'].get('trial'), s['switches'])] if x],
          *['set by hand, for this session only: '+x.replace('WINMAC_', '') for x in [gesetzt.text(s.get('set_by_hand'))] if x],
          *['result of the trial, '+x for x in vergleich_text(s)],
          *['MetalFX worked '+x for x in [s.get('upscaler_way')] if x],
          'duration=%dm n=%d min=%s p5=%s p10=%s med=%s mean=%s >=20:%d%% >=25:%d%% >=30:%d%%' % (
              MESSEN_S//60 if fest else b['seconds']//60, f['n'], f['min'], f['p5'], f['p10'], f['median'], f['mean'], f['from_20_pct'], f['from_25_pct'], f['from_30_pct']),
          'native_fps=%s median_fps=%s frame_ms=%s gpu_ms=%s | %d frames in %d s' % (b['average_fps'], b['median_fps'], b['median_ms'], b['gpu_ms'], b['frames'], b['seconds']),
          '1%% low %s FPS | slowest 5s %s FPS | 95 %% within %s ms, 99 %% within %s ms, longest %s ms%s' % (
              b['slowest_1pct_fps'], f['min'], b['p95_ms'], b['p99_ms'], b['worst_ms'], ' | %d frames >100 ms' % b['over_100_ms'] if 'over_100_ms' in b else ''),
          *['frame generation made %.1f more frames per second in between, and that takes time on the graphics chip' % n for n in [b.get('generated_fps')] if n],
          'graphics chip busy %s %%, limited by: %s' % (b['gpu_busy_pct'], b['limited_by']),
          *[x for x in [spieltempo(s)] if x],
          *['fsr 4 on this chip, measured by Setup: '+x for x in [s.get('fsr4_measured')] if x],
          *andere_grenze(w),        # erst hier: Wer den Text mit einem Programm liest, soll diese Zahl nicht fuer die Bildrate halten
          *[x[2]+', so this Mac may be faster than that' for x in [anschlag(b)] if x],
          *['whole session: %d minutes, with loading and menus' % minuten]*(minuten >= max(b['seconds']//60, 1) and not fest),
          'memory: peak_ram_gib=%s | %g GB swap at most%s | thermal level %d of macOS (0 = normal)' % (
              k['peak_GB'], k['swap_GB'], ', +%.1f GB of it while it ran' % k['swap_delta_GB'] if k['swap_GB'] and 'swap_delta_GB' in k else '', s['thermal_max']) if k['peak_GB'] else 'memory, swap and heat: not measured',
          *['power: '+t for t in [strom_text(s)] if t],
          *[x for x in [stopps(s)] if x],
          '%sended: %s' % ('gpu_errors=%d | ' % s['gpu_errors'] if 'gpu_errors' in s else '', s['hang'] and 'graphics chip hung' or s['ended'])]
    if s.get('left_out_MB'):
        z.append('a long session: %s' % ('a part of its log is missing, these numbers are without it' if s.get('frames_only_counted') else
                                         'the middle of its log was left out, these numbers are from its beginning and its end'))
    z += ['', 'minute    FPS  median ms  chip busy %'+'  chip MHz'*any(len(x) > 3 for x in b['rows'])]
    z += ['%6d %6.1f %10.1f %12d' % (i*b['minutes_per_row'], *x[:3])+''.join('%10d' % y for y in x[3:]) for i, x in enumerate(b['rows'])]
    wann = ('for %d minutes, beginning %d minute after the world was loaded' % (MESSEN_S//60, WEG_S//60) if fest else
            'from %d minutes after the world was loaded to the end' % (AUFWAERMEN_S//60))
    stand = 'this commit, with the changes of its own it ran with' if '-' in s['version']['commit'] else 'this commit'
    if fest and benchmark.UHR not in s['switches']:
        stand += ' (its save works until %s)' % benchmark.gueltig_bis()
    nochmal = stand+(', shaders prepared with "Make native", then Benchmark in the window or ./Start.command start --benchmark %s' % fest['profile'] if fest else
                     ', these settings, shaders prepared with "Make native", this scene for 5 minutes or more with the session log on')
    return '\n'.join(z+['', 'Measured: every real frame %sthe graphics chip finished, %s, %s.' % (
                            ('', wann, 'nothing picked out') if fest else ('of the game world ', wann, 'without menus')),
                        'n, min, p5, p10, med and mean are windows of %d seconds. native_fps is frames by time, median_fps the median frame time.' % FENSTER_S,
                        'To repeat it: %s.' % nochmal])+'\n'


def adresse(ort, felder):
    """(Link zu einem Formular bei GitHub, in dem alles schon steht, nimmt GitHub ihn in dieser Laenge?)"""
    url = ort+'?'+urllib.parse.urlencode(felder, quote_via=urllib.parse.quote)
    return url, len(urllib.parse.quote(url, safe='')) <= LINK_MAX


def ausgefuellt(ort, felder, feld, inhalt, rahmen='```text\n%s\n```'):
    """Zu lang darf der Link nicht werden, dann bleibt der Verlauf weg, danach die Notiz (200 Bildchen sind 4000 Zeichen), und zuletzt Zeile um Zeile von hinten: Das Wichtigste
    steht vorn, und die anderen Felder bleiben ganz."""
    kurz = inhalt.split('\n\n')[0]
    zeilen = re.sub(r'\nwhat: .*', '', kurz).split('\n')
    for rest in (inhalt, kurz, *('\n'.join(zeilen[:n]) for n in range(len(zeilen), 0, -1))):
        url, passt = adresse(ort, dict(felder, **{feld: rahmen % rest.strip()}))
        if passt:
            break
    return url


def meldung(s, b, inhalt, datei):
    """Eine Meldung bei uns. Das Log dazu kann nur der Mensch hineinziehen, denn ein Link kann keine Datei anhaengen. Der Text reicht auch, darum steht die Bitte in
    einem Kommentar, den nur er sieht. Nach "speedlog on" ist die Datei das Wichtigste, dann steht sie da, wo jeder sie sieht. Das Log einer eigenen Sitzung aus einer
    frueheren Fassung bleibt hier: Darin stehen noch Programme und Dateien des Spiels."""
    m, fest = s['mac'], s.get('benchmark_run')
    was = 'Benchmark '+KONSOLE[fest['profile']].replace('Xbox ', '') if fest else 'Speed'
    titel = '%s: %.1f FPS on %s, %s GB' % (was, b['average_fps'], m['chip'].replace('Apple ', ''), m['memory_GB'])
    bitte = ('**Please drag this file in here:** `%s`\nIt says what takes how long on this graphics chip. “Show in Finder” in HybridMac finds it.\n\n' if s.get('speed_log') else
             '<!-- The text is enough. If you like, drag this file in here too: %s. “Show in Finder” in HybridMac finds it. -->\n\n') % datei
    return ausgefuellt(MELDUNG, dict(title=titel), 'body', inhalt, (bitte if fest or 'deleted_after_h' in s else '')+'```text\n%s\n```\n')


def link(s, b, szene, inhalt):
    """MetalWatchs Formular mit ausgefuellten Feldern. Die beiden Haken am Ende setzt jeder selbst."""
    m, w, f, commit, fest = s['mac'], s['settings'], b['windows'], s['version']['commit'], s.get('benchmark_run')
    chip, wo = m['chip'].replace('Apple ', ''), EINGEBAUT if fest else SZENEN[szene]
    felder = dict(
        template='benchmark_report.yml', title='[Mac Test] HybridMac on %s / %s GB: %s, %.1f native FPS' % (chip, m['memory_GB'], wo.split(' - ')[0].split(' (')[0], b['average_fps']),
        project='HybridMac (TheHandsomeShr3k)', source_url='%s (commit %s)' % (QUELLE, commit[:7] or 'unknown'), build_type=BAU['-' in commit if commit else None],
        hardware=next(z for z in inhalt.split('\n') if z.startswith('host: '))[6:], track=ART, profile=KONSOLE[w['console']], scene=wo,
        ray_tracing=STRAHLEN[strahlen(s)], fg_mode=ZWISCHEN[mit_zwischenbildern(s)], visuals=bildschirm(s), stability=ausdauer(s, b),
        metrics=', '.join(['%.1f avg / %.1f median native FPS (%s ms frame, %s ms GPU, 1%% low %.1f, p10 %s, slowest 5s %s%s)%s' % (
            b['average_fps'], b['median_fps'], b['median_ms'], b['gpu_ms'], b['slowest_1pct_fps'], f['p10'], f['min'], ', %d frames >100 ms' % b['over_100_ms'] if 'over_100_ms' in b else '',
            ' [FG excluded]'*mit_zwischenbildern(s)),
            'built-in benchmark of %d min' % (MESSEN_S//60) if fest else '%d min after %d min warm-up' % (b['seconds']//60, AUFWAERMEN_S//60), *andere_grenze(w)]))
    return ausgefuellt(FORMULAR, felder, 'notes', inhalt)


def machen(p, orte, szene, notiz=''):
    """Text und Links zu einem gespeicherten Log. `notiz`: was man in der Szene gemacht hat, in eigenen Worten. Im eingebauten Benchmark
    steht die Szene fest."""
    from .protokoll import lesen
    s, _, dateien = lesen(p)
    namen = [n for n, _ in dateien]
    grund = warum_nicht(s, namen)
    muss(not grund, grund)
    szene = 'world' if s.get('benchmark_run') else szene
    muss(szene in SZENEN, 'Say which scene it was: '+', '.join(SZENEN)+'.')
    # Logs der Fassungen davor zaehlten die Menues noch mit: dann aus den Bildern neu. In der Stufe Low sind keine darin, da bleibt es bei der Zahl von damals
    fertig = s.get('benchmark_run') or 'menu_seconds' in s['performance'] or 'frames.csv' not in namen
    b = (s.get('benchmark') if fertig else {}) or nachmessen(p, ziel(s['settings']))
    muss(b, warum_nicht(dict(s, benchmark={})))
    sauber = privat.Sauber(orte)
    notiz = sauber(' '.join(notiz.split())[:200])
    rest = sauber.reste(notiz)
    muss(not rest, 'The note still contains private data (%s).' % ', '.join(rest))
    inhalt = text(s, b, szene, notiz)
    return dict(text=inhalt, link=link(s, b, szene, inhalt), issue=meldung(s, b, inhalt, p.name), attach=bool(s.get('speed_log')), line=ergebnis(b),
                name='hybridmac-benchmark-%s.txt' % p.name.split('-log-')[1][:15])


# ---- Ein Log melden -----------------------------------------------------------------------------------------------------
BITTE = '<!-- Please write here in a few words what happened. What did you do right before? -->'      # sieht nur, wer die Meldung schreibt
# Eine Meldung kam ohne ihre Datei an: Der Name in dieser Zeile sah aus, als hinge sie schon daran (Issue 52)
DATEI = ('**Please drag this file into this box before you send it:** `%s`\n“Show in Finder” in HybridMac finds it. It is attached when a line with a link to it appears here. '
         'Without the file I can hardly help: the lines below say what happened, only the file says where and why.')
# Das Fenster hat sie schon kopiert. Ob die Seite sie so annimmt, haengt am Browser: Darum steht auch hier, wie es sonst geht
KOPIERT = ('**Please click into this box and press ⌘V before you send it: the log is copied already.** `%s`\nIt is attached when a line with a link to it appears here. If none does, drag the file in: '
           '“Show in Finder” in HybridMac finds it. Without the file I can hardly help: the lines below say what happened, only the file says where and why.')


def kurz_gesagt(s):
    """Der Titel: was war, und auf welchem Mac."""
    m, n, p = s['mac'], s['guard'].get('dropouts_survived') or 0, s['performance']
    aussetzer = '%d dropout%s' % (n, 's'*(n != 1))
    was = ('Graphics chip hung' if s['hang'] else
           'Game closed by itself%s%s' % (' (code %s)' % s['exit_code'] if s['exit_code'] is not None else '', ', '+aussetzer if n else '') if s['ended'] == 'error' else
           'Session was cut off' if s['exit_code'] is None and s['ended'] not in ('stopped by you', 'benchmark finished') else
           aussetzer if n else 'Benchmark not finished' if (s.get('benchmark_run') or {}).get('finished') is False else
           'Log: %.1f FPS' % p['average_fps'] if p.get('average_fps') else 'Log of a short session')
    return '%s on %s, %s GB' % (was, (m['chip'] or 'unknown chip').replace('Apple ', ''), m['memory_GB'])


# Die Notbremse der Bruecke sagt es auf Deutsch, und die Wache liest sie so (wache.py). Bytes, damit test_texte_sind_englisch sie nicht fuer Texte von hier haelt
NOTBREMSE = ((rb'Seit ([\d.]+) s liegt ein Fehler der Grafikkarte vor \(Code (.*?), Abgabe (\d+)\)\.', r'the graphics chip did not go on after an error (code \2, submission \3), \1 s after it.'),
             (rb'Seit ([\d.]+) s macht die Anzeige-Schlange nichts mehr, die Karte sonst schon: Es kommt kein Bild mehr\.', r'no picture came for \1 s, though the graphics chip did all else.'),
             (rb'Seit ([\d.]+) s wird auf der Grafikkarte kein Auftrag mehr fertig, sie ist dabei durchgehend beschaeftigt \((-?\d+) %\)\.', r'the graphics chip finished nothing for \1 s and was busy all the time (\2 %).'),
             (rb'Seit ([\d.]+) s wird auf der Grafikkarte kein Auftrag mehr fertig, und am Fenster liegt es nicht, was immer der Treiber als Auslastung meldet \((-?\d+) %\)\.',
              r'the graphics chip finished nothing for \1 s (the driver says \2 % busy).'),
             (rb'Aeltester Auftrag: (\w+).*?, Abgabe (\d+), Art (.), Bild (\d+)\.', lambda m: 'The oldest open order: %s queue, submission %s, kind %s, frame %s.' % (
                 {'Hauptschlange': 'main', 'zweite': 'second'}.get(m[1], 'other'), *m.groups()[1:])),
             (rb'Das Spiel wird beendet \(Code 97\)\.', 'The game was ended (code 97).'), (rb'WINMAC-NOTBREMSE: ', ''))


def auf_englisch(satz):
    for deutsch, englisch in NOTBREMSE:
        satz = re.sub(deutsch.decode(), englisch, satz)
    return satz


def neustarts_text(s):
    n = s['guard'].get('restarts')
    return '%d of the graphics chip meanwhile, counted by macOS, other programs included' % n if n else ''


def schlangen_text(s):
    """Macht macOS nach einem Fehler mit einer Schlange der Karte nichts mehr, nimmt die Bruecke eine neue (WINMAC_M4_NEW_QUEUE). Leer, wenn das nicht vorkam."""
    n = s['guard'].get('new_queues') or {}
    return 'macOS did nothing more of %s of the graphics chip, so a new one took its place' % ' and '.join(
        'the %s queue%s' % (q, ' (%d times)' % k if k > 1 else '') for q, k in n.items()) if n else ''


def fehler_text(s):
    """Wie viele Auftraege die Grafikkarte mit einem Fehler beendet hat, und warum: '983 (submissions ignored 981, hang 2)'. Leer, wenn keinen. Aeltere Logs nennen keinen Grund."""
    n, warum = s.get('gpu_errors') or 0, s.get('gpu_error_reasons') or {}
    return ('%d (%s)' % (n, ', '.join('%s %d' % x for x in warum.items())) if warum else str(n)) if n else ''


def nicht_gemessen(s):
    """Ohne Session log schaut beim Spielen niemand nach Speicher und Waerme (lauf.py, Monitor). Eine 0 saehe aus wie ein Mac, dem nichts fehlte."""
    return 'The game, swap and heat were not measured'+' (session log off)'*(s['level'] == 'off')


def vergleich_text(s):
    """Was "trial compare" ergab, je Art eine Zeile. Die erste Sekunde nach jedem Wechsel zaehlt mit und steht noch einmal fuer sich: Da rechnet die Karte oft noch an Arbeit der anderen Art.
    Vergleichen laesst sich nur, was auf gleich viele Bilder kommt, darum steht es auch je 1.000 da, ab so vielen."""
    aus, namen = [], {'asis': 'asis (the usual way)', 'start5': 'start5 (as in version 2026-12-28-6)', 'start7': 'start7 (between the two)', 'start8': 'start8 (rays never right behind something short)', 'noturns': 'noturns (less waiting)', 'calm+turns': 'calm+turns (every extra wait)'}
    for w in (s.get('trial_result') or {}).get('ways') or ():
        frueh = w['first_seconds']
        n, ohne, bilder = (w[x]+frueh[x] for x in ('dropouts', 'without_error', 'pictures'))
        # Bilder je Sekunde ohne die erste Sekunde: Da rechnet die Karte oft noch an Arbeit der anderen Art. Unter einer halben Minute sagt die Zahl nichts
        aus.append('%s: %d dropout%s%s in %.1f min and %d pictures%s%s%s' % (
            namen.get(w['way'], w['way']), n, '' if n == 1 else 's', ' (%s)' % ', '.join([*['%d without an error' % ohne]*bool(ohne), *['%d in the first second of a turn' % frueh['dropouts']]*bool(frueh['dropouts'])])
            if ohne or frueh['dropouts'] else '', (w['seconds']+frueh['seconds'])/60, bilder, ', %.2f in 1,000 pictures' % (1000*n/bilder) if bilder >= 1000 else '',
            ', %.1f FPS' % (w['pictures']/w['seconds']) if w['seconds'] >= 30 else '', ', then it was left out' if w['out'] else ''))
    if aus and s['trial_result'].get('when', '').startswith('rays are switched off'):
        aus.append('It ended early: a dropout switched ray tracing off until the next start')
    return aus


def bisher_text(liste):
    """Fuer Menschen: die Sitzungen davor (protokoll.bisher), hoechstens drei Versionen"""
    z = []
    for x in (liste or ())[:3]:
        was = ['%d %s' % (x[k], wie) for k, wie in (('hangs', 'ended by a hang'), ('errors', 'ended by an error'), ('unknown', 'without an end in the log')) if x[k]]
        was += ['%d dropout%s of the graphics chip survived' % (x['dropouts'], 's'*(x['dropouts'] != 1))]*bool(x['dropouts'])
        z.append('%s: %d session%s, %d min, %s' % (x['version'], x['sessions'], 's'*(x['sessions'] != 1), round(x['seconds']/60), ', '.join(was) or 'no trouble'))
    return '; '.join(z)


def shader_text(x, ab=1):
    """Wie viele Shader noch fehlten und waehrend des Spiels uebersetzt wurden, ab so vielen. Rund 55 sind es auch nach "Make native", mehr als das merkt man als Ruckeln"""
    if not x or x['translated'] < ab:
        return ''
    return '{translated:,} {was} not ready and translated while the game ran, most of them in minute {minute} ({most:,})'.format(was='was' if x['translated'] == 1 else 'were', **x)


def fassungs_zeilen(s):
    """Programm, Starter und Fenster, jedes mit seinem Stand, und davor ein deutlicher Satz, wenn sie nicht zusammengehoeren: Ein alter Starter vor einem neuen Programm setzt dessen
    Schalter falsch, und das sah lange aus wie ein Fehler des Programms (Issue 47). Aeltere Logs kennen den Starter oder das Fenster nicht."""
    v, x = s['version'], s.get('launcher') or {}
    stand = lambda d: ', '.join(n+' '+d[k] for n, k in (('build', 'commit'), ('update', 'update')) if d.get(k))
    anders = x.get('window') == 'other'
    return [*['NOT A PAIR '+t for t in [x.get('note')] if t],
            *['NOT A PAIR The window (HybridMac.app) is from another version than the launcher, so it may lack settings or messages. '+(
                'The new one could not be built or put in its place. Quit HybridMac with ⌘Q, then open Start.command once.' if x.get('window_why') == 'disk' else
                'The one from before an update was still open. Quit HybridMac with ⌘Q, then open it again.')]*anders,
            'Version    '+', '.join(t for t in (v['name'], stand(v)) if t),
            *['Launcher   '+stand(x)+{'same': ', with its own window', 'other': ', with a window of another version'}.get(x.get('window'), '')]*bool(stand(x))]


def eckdaten(s):
    """Was man als Erstes wissen will, eine Angabe je Zeile, das Wichtigste vorn: Wird der Link zu lang, faellt es von hinten weg."""
    from .protokoll import dauer_s
    m, w, p, st_, k, g = s['mac'], s['settings'], s['performance'], s['stutters'], s['memory'], s['guard']
    anders = ['%s %s' % (o.NACH_ID[n].titel, o.zeigen(n, x, w)) for n, x in w.items() if n in o.NACH_ID and n not in ('log', 'frame_multiplier') and x != o.STANDARD.get(n)]          # das Vielfache steht bei AMD Redstone
    n, dauer = g.get('dropouts_survived') or 0, dauer_s(s)
    z = ['Mac        %s, %s GPU cores, %s GB, macOS %s%s (%s)' % (m['chip'], m['gpu_cores'], m['memory_GB'], m['macos'], ' '+m['build'] if m.get('build') else '', m['model'] or 'model unknown'),
         *fassungs_zeilen(s),
         'Ended      %s%s%s' % (s['ended'], '' if s['exit_code'] in (0, None) or s['ended'] == 'benchmark finished' else ' (code %s)' % s['exit_code'], ', after %d min' % (dauer//60) if dauer >= 60 else ''),
         *['Hang       '+auf_englisch(s['hang'])]*bool(s['hang']),
         *['Dropouts   %d of the graphics chip%s%s' % (n, ', the last one right before the game was quit' if g.get('at_the_end') else '',
                                                      ', from one on without ray tracing' if g.get('without_rays') else '')]*bool(n),
         *['Queues     '+x for x in [schlangen_text(s)] if x],
         *['GPU errors '+x for x in [fehler_text(s)] if x],
         *['Full       '+x for x in [karte_voll.text(s)] if x], *lesefehler.zeilen(s.get('files')),
         *verloren.zeilen(s.get('lost_orders')),
         *['Restarts   '+x for x in [neustarts_text(s)] if x],
         *['Earlier    '+x for x in [bisher_text(s.get('earlier'))] if x],
         'Settings   '+(', '.join(anders) or 'all as they come'),
         *['Changed    '+x for x in [menue.text(s.get('menu_changes'))] if x],
         *(['Picture    '+bild_text(s)] if s['rendered'] and s['output'] else []),
         *(n.ljust(11)+x for n, x in schirme.saetze(s.get('screens')))]
    z += [n.ljust(11)+x for n, x in (('Precaution', umgebung.stufe_text(g.get('step'), s['switches'])), ('On trial', umgebung.versuch_text(g.get('trial'), s['switches'])), ('By hand', gesetzt.text(s.get('set_by_hand')))) if x]
    z += ['Result     '+x for x in vergleich_text(s)]
    z += [n.ljust(11)+'on, it costs '+x for n, x in (('Hang log', umgebung.HANGLOG_KOSTET*umgebung.mit_hanglog(s['switches'])), ('Speed log', umgebung.SPEEDLOG_KOSTET*bool(s.get('speed_log')))) if x]
    if p.get('average_fps'):
        z.append('Speed      %.1f FPS on average%s' % (p['average_fps'], '' if p.get('from_5s_averages') else ', the slowest 1 %% at %.1f, half of all frames within %s ms, limited by: %s' % (
            p['slowest_1pct_fps'], p['median_ms'], p['limited_by']))+('. Frame generation showed %.1f more per second in between' % p['generated_fps'] if p.get('generated_fps') else ''))
    z += ['Game clock '+x for x in [spieltempo(s)] if x]
    if s.get('slowed_down'):
        z.append('Slowed     from minute %d on the graphics chip needed %.1f times as long for the same work' % (s['slowed_down']['ab_s']//60+1, s['slowed_down']['mal']))
    z += [('' if t.startswith(' ') else 'Slow').ljust(11)+t.strip() for t in langsam.zeilen(s.get('suddenly_slow'), 3)]
    if st_:
        z.append('Stutters   %d over %s%s%s' % (st_['count'], ruckler.grenze_text(st_), ', at least twice the usual frame'*(st_.get('over_ms_to', 0) > ruckler.AB_MS), ruckler.ursachen_text(st_)))
    z += ['Shaders    '+x for x in [shader_text(s.get('shaders'), 200)] if x]
    if k['peak_GB']:
        z += ['Memory     game up to %.1f GB, graphics chip up to %.1f GB, swap up to %.1f GB, %d s under pressure' % (k['peak_GB'], k['device_GB'], k['swap_GB'], k['seconds_under_pressure']),
              *['           of the Mac '+t for t in [speicher.knapp_text(k.get('short'))] if t], *['           it '+t for t in [speicher.text(k.get('growth'))] if t],
              'Heat       level %d at most (0 = normal)' % s['thermal_max']]
    else:
        z += ['Memory     graphics chip up to %.1f GB. %s' % (k['device_GB'], nicht_gemessen(s)), *['           it '+t for t in [speicher.text(k.get('growth'))] if t]]
    z += ['Power      '+x for x in [strom_text(s)] if x]
    z += ['Others     on the graphics chip: '+x for x in [mitrechner.text(s.get('chip_shared'), 10., 25.)] if x]
    if s['messages']:
        z += ['', 'Most frequent warnings and errors']+['%5d x %s' % (x['count'], x['text'][:120]) for x in s['messages'][:8]]
    return z


def woertlich(text):
    """Worte eines Menschen fuer eine Meldung. Ein < ohne den Strich davor verschluckte dort alles, was danach kommt, und ``` am Anfang einer Zeile oeffnete einen Block."""
    return re.sub(r'(?m)^(\s*)(?=```|~~~)', r'\1\\', text).replace('<', '\\<')


def teilen(p, orte, worte=None, kopiert=False):
    """Der Link zu einer fertig ausgefuellten Meldung bei uns, mit den Worten des Menschen, einer Bitte um die Datei (ein Link kann keine anhaengen) und den
    Eckdaten. `worte`: was er gerade geschrieben hat, sonst das, was im Log schon steht. Es steht danach auch in der Datei. `kopiert`: Er hat sie in der Zwischenablage. Absenden kann nur er."""
    from .protokoll import angaben, lesen, notiz_dazu
    s = lesen(p)[0]
    worte = s['note'] if worte is None else worte.strip()
    if worte != s['note'] or 'deleted_after_h' not in s:        # aus einem Log einer frueheren Fassung kommt dabei heraus, was heute nicht mehr darin stuende
        notiz_dazu(p, orte, worte)
        s = lesen(p)[0]
    z, gesagt, titel = eckdaten(s), woertlich(s['note']), kurz_gesagt(s)
    while True:
        inhalt = '**What happened?**\n%s\n\n%s\n\n```text\n%s\n```\n' % (gesagt or BITTE, (KOPIERT if kopiert else DATEI) % p.name, '\n'.join(z).strip())
        url, passt = adresse(MELDUNG, dict(title=titel, body=inhalt))
        if passt or not (len(z) > 3 or len(gesagt) > 100):
            break
        if len(z) > 3 and (len(z) > 12 or len(gesagt) < 600):       # zuerst die Meldungen, dann sehr lange Worte, dann der Rest
            z.pop()
        else:
            gesagt = gesagt[:len(gesagt)*3//4].rstrip()+' …'
    return dict(issue=url, title=titel, text=inhalt, log=angaben(p))
