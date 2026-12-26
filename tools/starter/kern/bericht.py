# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Benchmark: Aus einem Session log wird ein kurzer Text zum Vergleichen, mit echter Bildrate, Szene, Chip, RAM, Einstellungen und Commit.
Er ist so geschrieben, wie ihn der Auswerter von MetalWatch VI liest (metalwatch-vi.github.io/bench), dazu kommt der Link zu dessen
Formular und der zu einer Meldung bei uns, beide fertig ausgefuellt. Verschickt wird nichts: Sie gehen im Browser auf, absenden kann nur
der Mensch davor. Gezaehlt wird jedes echte Bild, im eingebauten Benchmark (benchmark.py) genau 4 Minuten lang, sonst ab zwei Minuten nach
dem Laden bis zum Ende. Ausgesucht wird nichts."""
import csv
import io
import re
import statistics as st
import urllib.parse
import zipfile

from . import optionen as o, privat, profile, umgebung, wache
from .kopie import muss

QUELLE = 'https://github.com/TheHandsomeShr3k/HybridMac'
MELDUNG = QUELLE+'/issues/new'
FORMULAR = 'https://github.com/metalwatch-vi/metalwatch-vi.github.io/issues/new'
AUFWAERMEN_S, MINDESTENS_S, FENSTER_S = 120, 120, 5
WEG_S, MESSEN_S = 60, 240           # der eingebaute Benchmark: so lange nach dem Laden der Welt beginnt er, und so lange zaehlt er
BILDER, ANTEIL, AUFTRAEGE = 150, 135, 5
ZEILEN = 12             # so viele Zeilen hat der Verlauf hoechstens, sonst wird der Link fuer GitHub zu lang
LINK_MAX = 6800         # verschluesselt gezaehlt: Wer nicht angemeldet ist, kommt erst auf GitHubs Anmeldeseite, und die nimmt die Adresse so bis 6845 Zeichen
# Woertlich aus dem Formular, sonst fuellt GitHub das Feld nicht aus
SZENEN = {'world': 'Open World - Free Roam / Driving / City / Highway (heaviest)',
          'water': 'Chapter 1 - Boat & Water Sequence (GPU-heavy exterior)',
          'street': 'Prologue - Interior / Rooftop / Street Chase (mixed)',
          'cell': 'Prologue - Cell / Corridor (light interior)',
          'menu': 'Menus / Intro / Cutscene (non-gameplay)',
          'replay': 'Automated Replay / Headless (e.g., fixed-camera / frame replay)'}
ART = 'Hybrid - Wine + Direct Metal, No D3DMetal (e.g., MacBox GDK, ForjaVI, VIne, MetalVI, ApplePickerVI)'
STRAHLEN = {'on': 'Hardware Metal RT (M3+ experimental ray queries)', 'off': 'RT / BVH Disabled (e.g., BVH_BUILDER=0 or RT skip)'}
KONSOLE = {'x': 'Xbox Series X', 's': 'Xbox Series S'}


def ziel(wahl):
    """Wie viele Bilder je Sekunde das Spiel hoechstens macht: 30, so viele verlangt es selbst, ausser im Starter ist eine andere Grenze gewaehlt. None = keine.
    Logs der Fassungen davor kennen die Einstellung nicht, und das Original hat sie nicht: Dort sind es immer 30."""
    w = str(wahl.get('frame_rate', '30'))
    return 30 if wahl.get('version') == 'original' else int(w) if w.isdigit() else None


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


def strecke(bilder):
    """Die Bilder, die im eingebauten Benchmark zaehlen, [] = er wurde nicht fertig. Ein Menue und ein verdecktes Fenster (dann kommt kein Bild) sind kein
    Spiel: Neun Zehntel der Zeit muessen Bilder der Welt sein, und ein einzelnes Bild zaehlt dafuer hoechstens eine Sekunde."""
    da = welt(bilder)
    if da is None:
        return []
    a, b = (next((i for i in range(da, len(bilder)) if bilder[i][1] > bilder[da][1]+s*1e9), None) for s in (WEG_S, WEG_S+MESSEN_S))
    s = bilder[a:b] if b else []
    return s if sum(min(x[2], 1000) for x in s if x[6] >= AUFTRAEGE) >= .9*MESSEN_S*1000 else []


def messen(bilder, takt=(), ziel=30):
    """Die Zahlen aus allen Bildern eines gewoehnlichen Laufs (protokoll.Auftraege.bilder) und dem Takt der Grafikkarte: (Zeit in ns, MHz).
    {} = zu kurz gespielt."""
    b, ms = bilder[wache.GELADEN:], 0.
    for i, x in enumerate(b):
        if ms >= AUFWAERMEN_S*1000:
            b = b[i:]
            break
        ms += x[2]
    else:
        return {}
    return zaehlen(b, takt, ziel) if sum(x[2] for x in b) >= MINDESTENS_S*1000 else {}


def zaehlen(b, takt=(), ziel=30):
    """Die Zahlen aus genau diesen Bildern. Alle Fenster und Minuten sind Zeit, keine Bilderzahl: Sie stimmen bei jeder Bildrate."""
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
        w = [m for z, m in takt if teil[0][1] <= z <= teil[-1][1]]
        return [round(st.mean(w))] if w else []
    return dict(werte(b, ziel), median_fps=round(1000/st.median(x[2] for x in b), 2), gpu_ms=round(st.median(x[3] for x in b), 1),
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
    b = s.get('benchmark')
    if not b or not s.get('benchmark_run'):
        return None
    zahl = 'The graphics chip needed **%.1f of the %.1f ms** ' % (b['gpu_ms'], b['median_ms'])
    grenze = anschlag(b)        # hier immer die des Spiels: Der eingebaute Benchmark laeuft nur mit 30
    satz = (grenze[2][0].upper()+grenze[2][1:]+'. ' + zahl + 'it has for each.' if grenze else
            zahl + 'from one frame to the next. '+('It' if b['limited_by'] == 'graphics chip' else 'The processor')+' is what limits the speed here.')
    return dict(text=satz, chip=b['gpu_ms'], next=b['median_ms'], rows=[x[:3] for x in b['rows']])


def warum_nicht(s, namen=()):
    """Warum aus diesem Log kein Benchmark wird, '' = es geht."""
    if s.get('benchmark_run') and not s['benchmark_run']['finished']:
        return 'The benchmark was not finished, so there is no result. It ends by itself, %d minutes after the world is loaded, and a long time in a menu or out of sight does not count.' % ((WEG_S+MESSEN_S)//60)
    if s['settings'].get('frame_generation') == 'on' or s['performance'].get('generated_frames'):
        return 'Frame generation was on in this session. A benchmark counts only real frames: switch it off and play once more.'
    if s['performance'].get('from_5s_averages'):
        return 'This session has no line per frame. The original WinMac writes none, and before macOS 26 nobody does.'
    if 'benchmark' not in s and 'frames.csv' not in namen:
        return 'This log has no line per frame. Play once more with this version.'
    if not s.get('benchmark', True):
        return 'Too short for a benchmark: it takes at least 4 minutes in the world, the first 2 of them do not count.'
    return ''


def bildschirm(s):
    """Aufloesung, Skalierer und was an der Welt weniger ist als im Spiel vorgesehen. Wer vergleicht, muss das wissen."""
    w = s['settings']
    z = ['%dx%d -> %dx%d' % (*s['rendered'], *s['output'])] if s['rendered'] and s['output'] else []
    z.append("the game's own upscaler" if s['upscaler'] == 'game' else s['upscaler'] or 'upscaler unknown')
    return ', '.join(z+['%s %s' % (o.NACH_ID[n].titel.lower(), o.zeigen(n, w[n])) for n in ('draw_distance', 'pedestrians', 'traffic')])


def strom_text(s):
    """Strom oder Akku, Energiemodus und Waermestufe am Anfang und am Ende. '' bei einem Lauf, der das noch nicht festhielt."""
    def einer(x):
        teile = dict(source='%(source)s (%(battery_pct)d %%)' if x.get('source') == 'battery' and 'battery_pct' in x else '%(source)s', mode='energy mode %(mode)s', heat='heat level %(heat)d')
        return ', '.join(teil % x for n, teil in teile.items() if n in x)
    a, z = (einer(s.get('power', {}).get(n) or {}) for n in ('start', 'end'))
    return a+' at the start and at the end' if a and a == z else '; '.join(t+' at the '+n for t, n in ((a, 'start'), (z, 'end')) if t)


def text(s, b, szene, notiz=''):
    """Der Text. Das Wort im Namen des Originals darf nicht vorkommen: Daran erkennt der Auswerter dessen Logs und schriebe ihm unsere Zahlen zu."""
    from . import benchmark
    m, w, f, k, fest = s['mac'], s['settings'], b['windows'], s['memory'], s.get('benchmark_run')
    strahlen = 'on, hardware ray queries' if w['raytracing'] == 'on' else 'off'
    if s['confirmed_by_log'].get('raytracing') is False:
        strahlen += ' (not confirmed by the log)'
    z = ['HybridMac benchmark log: real frames only, frame generation off',
         'timestamp=%sZ commit=%s source=%s' % (s['started_utc'][:19], s['version']['commit'] or 'unknown', QUELLE),
         'host: Model: %s | Chip: %s | GPU: %sc | RAM: %s GB | macOS: %s%s' % (
             m.get('model_id') or m['model'] or 'unknown', m['chip'], m['gpu_cores'], m['memory_GB'], m['macos'], ' (%s)' % m['build'] if m['build'] else ''),
         'profile: %s | res: %s | fg=OFF' % (KONSOLE[w['console']], bildschirm(s)),
         'scene: '+SZENEN[szene]]
    if fest:
        z.append('benchmark: the built-in one, %s, save %s: the same save, settings and %d minutes on every Mac' % (KONSOLE[fest['profile']], fest.get('save', 'unknown'), MESSEN_S//60))
        z += ['different on this Mac: '+', '.join(fest['differs'])]*bool(fest['differs'])
    if nicht_vorn(fest):
        z.append('please note: '+nicht_vorn(fest))
    if notiz:
        z.append('what: '+notiz)
    z += ['ray tracing: '+strahlen,
          'settings: "%s", version %s, %s, %s%s%s' % (s['profile'], s['version']['name'], o.zeigen('display', w['display']).lower(), 'prepared shaders' if w['prewarmed'] == 'on' else 'empty shader cache',
                                                      ', HDR on'*(w.get('hdr') == 'on'), ', M3/M4 Experimental Shader Speedup on'*(w.get('m5_shaders') == 'on')),
          *['precautions against hangs, '+re.sub('WINMAC_(M4_)?', '', x) for x in [umgebung.stufe_text(s['guard'].get('step'), s['switches'])] if x],
          'duration=%dm n=%d min=%s p5=%s p10=%s med=%s mean=%s >=20:%d%% >=25:%d%% >=30:%d%%' % (
              MESSEN_S//60 if fest else b['seconds']//60, f['n'], f['min'], f['p5'], f['p10'], f['median'], f['mean'], f['from_20_pct'], f['from_25_pct'], f['from_30_pct']),
          'native_fps=%s median_fps=%s frame_ms=%s gpu_ms=%s | %d frames in %d s' % (b['average_fps'], b['median_fps'], b['median_ms'], b['gpu_ms'], b['frames'], b['seconds']),
          'slowest 1 %% of frames %s FPS | 95 %% within %s ms, 99 %% within %s ms, longest %s ms' % (b['slowest_1pct_fps'], b['p95_ms'], b['p99_ms'], b['worst_ms']),
          'graphics chip busy %s %%, limited by: %s' % (b['gpu_busy_pct'], b['limited_by']),
          *andere_grenze(w),        # erst hier: Wer den Text mit einem Programm liest, soll diese Zahl nicht fuer die Bildrate halten
          *[x[2]+', so this Mac may be faster than that' for x in [anschlag(b)] if x],
          'memory: peak_ram_gib=%s | swap up to %s GB | heat level of macOS at most %d (0 = normal)' % (k['peak_GB'], k['swap_GB'], s['thermal_max']),
          *['power: '+t for t in [strom_text(s)] if t],
          '%sended: %s' % ('gpu_errors=%d | ' % s['gpu_errors'] if 'gpu_errors' in s else '', s['hang'] and 'graphics chip hung' or s['ended'])]
    if s.get('left_out_MB'):
        z.append('a long session: the middle of its log was left out, these numbers are from its beginning and its end')
    z += ['', 'minute    FPS  median ms  chip busy %'+'  chip MHz'*any(len(x) > 3 for x in b['rows'])]
    z += ['%6d %6.1f %10.1f %12d' % (i*b['minutes_per_row'], *x[:3])+''.join('%10d' % y for y in x[3:]) for i, x in enumerate(b['rows'])]
    wann = ('for %d minutes, beginning %d minute after the world was loaded' % (MESSEN_S//60, WEG_S//60) if fest else
            'from %d minutes after the world was loaded to the end' % (AUFWAERMEN_S//60))
    stand = 'this commit, with the changes of its own it ran with' if '-' in s['version']['commit'] else 'this commit'
    if fest and benchmark.UHR not in s['switches']:
        stand += ' (its save works until %s)' % benchmark.gueltig_bis()
    nochmal = stand+(', shaders prepared with "Make native", then Benchmark in the window or ./Start.command start --benchmark %s' % fest['profile'] if fest else
                     ', these settings, shaders prepared with "Make native", this scene for 5 minutes or more with the session log on')
    return '\n'.join(z+['', 'Measured: every real frame the graphics chip finished, %s, nothing picked out.%s' % (
                            wann, ' Menus count too, and they always run at 30.' if andere_grenze(w) else ''),
                        'n, min, p5, p10, med and mean are windows of %d seconds. native_fps is frames by time, median_fps the median frame time.' % FENSTER_S,
                        'To repeat it: %s.' % nochmal])+'\n'


def ausgefuellt(ort, felder, feld, inhalt, rahmen='```text\n%s\n```'):
    """Der Link zu einem Formular bei GitHub, in dem alles schon steht. Zu lang darf er nicht werden, dann bleibt der Verlauf weg."""
    for rest in (inhalt, inhalt.split('\n\n')[0]):
        url = ort+'?'+urllib.parse.urlencode(dict(felder, **{feld: rahmen % rest.strip()}), quote_via=urllib.parse.quote)
        if len(urllib.parse.quote(url, safe='')) <= LINK_MAX:
            break
    return url


def meldung(s, b, inhalt, datei):
    """Eine Meldung bei uns. Nach dem eingebauten Benchmark gehoert sein Log dazu, und das muss der Mensch hineinziehen: Ein Link kann keine Datei
    anhaengen. Das Log einer eigenen Sitzung bleibt hier, darin stehen Programme und Dateien des Spiels."""
    m, fest = s['mac'], s.get('benchmark_run')
    was = 'Benchmark '+KONSOLE[fest['profile']].replace('Xbox ', '') if fest else 'Speed'
    titel = '%s: %.1f FPS on %s, %s GB' % (was, b['average_fps'], m['chip'].replace('Apple ', ''), m['memory_GB'])
    return ausgefuellt(MELDUNG, dict(title=titel), 'body', inhalt, ('**Please drag this file in here:** `'+datei+'`\n\n' if fest else '')+'```text\n%s\n```\n')


def link(s, b, szene, inhalt):
    """MetalWatchs Formular mit ausgefuellten Feldern. Die beiden Haken am Ende setzt jeder selbst."""
    m, w, f = s['mac'], s['settings'], b['windows']
    chip = m['chip'].replace('Apple ', '')
    felder = dict(
        template='benchmark_report.yml', title='[Mac Test] HybridMac on %s / %s GB: %s, %.1f native FPS' % (chip, m['memory_GB'], SZENEN[szene].split(' - ')[0].split(' (')[0], b['average_fps']),
        project='HybridMac (TheHandsomeShr3k)', source_url='%s (commit %s)' % (QUELLE, s['version']['commit'][:7] or 'unknown'),
        hardware=next(z for z in inhalt.split('\n') if z.startswith('host: '))[6:], track=ART, profile=KONSOLE[w['console']], scene=SZENEN[szene],
        ray_tracing=STRAHLEN[w['raytracing']], visuals=bildschirm(s),
        metrics=', '.join(['%.1f native FPS avg, %.1f median (%s ms), slowest 5 s %s FPS, %s, frame generation off' % (
            b['average_fps'], b['median_fps'], b['median_ms'], f['min'], 'built-in benchmark of %d min' % (MESSEN_S//60) if s.get('benchmark_run') else
            '%d min after %d min warm-up' % (b['seconds']//60, AUFWAERMEN_S//60)), *andere_grenze(w)]))
    return ausgefuellt(FORMULAR, felder, 'notes', inhalt)


def machen(p, orte, szene, notiz=''):
    """Text und Links zu einem gespeicherten Log. `notiz`: was man in der Szene gemacht hat, in eigenen Worten. Im eingebauten Benchmark
    steht die Szene fest."""
    from .protokoll import lesen
    s, _, dateien = lesen(p)
    grund = warum_nicht(s, [n for n, _ in dateien])
    muss(not grund, grund)
    szene = 'world' if s.get('benchmark_run') else szene
    muss(szene in SZENEN, 'Say which scene it was: '+', '.join(SZENEN)+'.')
    b = s.get('benchmark') or nachmessen(p, ziel(s['settings']))
    muss(b, warum_nicht(dict(s, benchmark={})))
    sauber = privat.Sauber(orte)
    notiz = sauber(' '.join(notiz.split())[:200])
    rest = sauber.reste(notiz)
    muss(not rest, 'The note still contains private data (%s).' % ', '.join(rest))
    inhalt = text(s, b, szene, notiz)
    return dict(text=inhalt, link=link(s, b, szene, inhalt), issue=meldung(s, b, inhalt, p.name), attach=bool(s.get('benchmark_run')), line=ergebnis(b),
                name='hybridmac-benchmark-%s.txt' % p.name.split('-log-')[1][:15])
