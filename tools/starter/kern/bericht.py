# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Benchmark: Aus einem Session log wird ein kurzer Text zum Vergleichen, mit echter Bildrate, Szene, Chip, RAM, Einstellungen und Commit.
Er ist so geschrieben, wie ihn der Auswerter von MetalWatch VI liest (metalwatch-vi.github.io/bench), dazu kommt der Link zu dessen
Formular, fertig ausgefuellt. Verschickt wird nichts: Das Formular geht im Browser auf, absenden kann es nur der Mensch davor.
Gezaehlt wird jedes echte Bild ab zwei Minuten nach dem Laden der Welt bis zum Ende. Ausgesucht wird nichts."""
import csv
import io
import statistics as st
import urllib.parse
import zipfile

from . import optionen as o, privat, profile, wache
from .kopie import muss

QUELLE = 'https://github.com/TheHandsomeShr3k/HybridMac'
FORMULAR = 'https://github.com/metalwatch-vi/metalwatch-vi.github.io/issues/new'
AUFWAERMEN_S, MINDESTENS_S, FENSTER_S = 120, 120, 5
ZEILEN = 12             # so viele Zeilen hat der Verlauf hoechstens, sonst wird der Link fuer GitHub zu lang
LINK_MAX = 6000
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


def messen(bilder, takt=()):
    """Die Zahlen eines Benchmarks aus allen Bildern eines Laufs (protokoll.Auftraege.bilder) und dem Takt der Grafikkarte: (Zeit in ns, MHz).
    {} = zu kurz gespielt."""
    from .protokoll import werte
    b, ms = bilder[wache.GELADEN:], 0.
    for i, x in enumerate(b):
        if ms >= AUFWAERMEN_S*1000:
            b = b[i:]
            break
        ms += x[2]
    else:
        return {}
    summe = sum(x[2] for x in b)
    if summe < MINDESTENS_S*1000:
        return {}
    schritt = -(-summe//(ZEILEN*60000))         # Minuten je Zeile im Verlauf, aufgerundet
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
    ab = lambda grenze: round(100*sum(x >= grenze for x in f)/len(f))

    def mhz(teil):
        w = [m for z, m in takt if teil[0][1] <= z <= teil[-1][1]]
        return [round(st.mean(w))] if w else []
    return dict(werte(b), median_fps=round(1000/st.median(x[2] for x in b), 2), gpu_ms=round(st.median(x[3] for x in b), 1),
                windows=dict(n=len(f), min=round(f[0], 1), p5=round(f[int(len(f)*.05)], 1), p10=round(f[int(len(f)*.1)], 1), median=round(st.median(f), 1),
                             mean=round(st.mean(f), 1), from_20_pct=ab(20), from_25_pct=ab(25), from_30_pct=ab(30)),
                minutes_per_row=int(schritt), rows=[[round(1000*len(t)/ms, 1), round(st.median(x[2] for x in t), 1), round(100*sum(x[3] for x in t)/ms), *mhz(t)]
                                                    for t, ms in verlauf])


def nachmessen(p):
    """Dasselbe aus der Datei. Logs der Fassungen davor haben die Zahlen noch nicht in der Zusammenfassung, aber eine Zeile je Bild."""
    with zipfile.ZipFile(p) as z:
        if 'frames.csv' not in z.namelist():
            return {}
        zahl, tafel = lambda x: float(x or 0), lambda n: csv.DictReader(io.StringIO(z.read(n).decode('utf-8')))
        return messen([(int(x['frame']), zahl(x['t_s'])*1e9, zahl(x['interval_ms']), zahl(x['gpu_busy_ms']), zahl(x['gpu_idle_ms']), zahl(x['queue_ms']),
                        int(x['buffers'] or 0), int(x.get('generated') or 0)) for x in tafel('frames.csv')],
                      [(zahl(x['t_s'])*1e9, float(x['gpu_mhz'])) for x in tafel('seconds.csv') if x.get('gpu_mhz')])


def warum_nicht(s, namen=()):
    """Warum aus diesem Log kein Benchmark wird, '' = es geht."""
    if s['settings'].get('frame_generation') == 'on' or s['performance'].get('generated_frames'):
        return 'Frame generation was on in this session. A benchmark counts only real frames: switch it off and play once more.'
    if s['performance'].get('from_5s_averages'):
        return 'This session ran with the original WinMac, which writes no line per frame.'
    if 'benchmark' not in s and 'frames.csv' not in namen:
        return 'This log has no line per frame. Play once more with this version.'
    if not s.get('benchmark', True):
        return 'Too short for a benchmark: it takes at least 4 minutes in the world, the first 2 of them do not count.'
    return ''


def bildschirm(s):
    """Aufloesung, Skalierer und was an der Welt weniger ist als im Spiel vorgesehen. Wer vergleicht, muss das wissen."""
    w = s['settings']
    z = ['%dx%d -> %dx%d' % (*s['rendered'], *s['output'])] if s['rendered'] and s['output'] else []
    return ', '.join(z+[s['upscaler'] or 'upscaler unknown']+['%s %s' % (o.NACH_ID[n].titel.lower(), o.zeigen(n, w[n])) for n in ('draw_distance', 'pedestrians', 'traffic')])


def text(s, b, szene, notiz=''):
    """Der Text. Das Wort im Namen des Originals darf nicht vorkommen: Daran erkennt der Auswerter dessen Logs und schriebe ihm unsere Zahlen zu."""
    m, w, f, k = s['mac'], s['settings'], b['windows'], s['memory']
    strahlen = 'on, hardware ray queries' if w['raytracing'] == 'on' else 'off'
    if s['confirmed_by_log'].get('raytracing') is False:
        strahlen += ' (not confirmed by the log)'
    z = ['HybridMac benchmark log: real frames only, frame generation off',
         'timestamp=%sZ commit=%s source=%s' % (s['started_utc'][:19], s['version']['commit'] or 'unknown', QUELLE),
         'host: Model: %s | Chip: %s | GPU: %sc | RAM: %s GB | macOS: %s%s' % (
             m.get('model_id') or m['model'] or 'unknown', m['chip'], m['gpu_cores'], m['memory_GB'], m['macos'], ' (%s)' % m['build'] if m['build'] else ''),
         'profile: %s | res: %s | fg=OFF' % (KONSOLE[w['console']], bildschirm(s)),
         'scene: '+SZENEN[szene]]
    if notiz:
        z.append('what: '+notiz)
    z += ['ray tracing: '+strahlen,
          'settings: "%s", version %s, %s, %s' % (s['profile'], s['version']['name'], o.zeigen('display', w['display']).lower(), 'prepared shaders' if w['prewarmed'] == 'on' else 'empty shader cache'),
          'duration=%dm n=%d min=%s p5=%s p10=%s med=%s mean=%s >=20:%d%% >=25:%d%% >=30:%d%%' % (
              b['seconds']//60, f['n'], f['min'], f['p5'], f['p10'], f['median'], f['mean'], f['from_20_pct'], f['from_25_pct'], f['from_30_pct']),
          'native_fps=%s median_fps=%s frame_ms=%s gpu_ms=%s | %d frames in %d s' % (b['average_fps'], b['median_fps'], b['median_ms'], b['gpu_ms'], b['frames'], b['seconds']),
          'slowest 1 %% of frames %s FPS | 95 %% within %s ms, 99 %% within %s ms, longest %s ms' % (b['slowest_1pct_fps'], b['p95_ms'], b['p99_ms'], b['worst_ms']),
          'graphics chip busy %s %%, limited by: %s' % (b['gpu_busy_pct'], b['limited_by']),
          'memory: peak_ram_gib=%s | swap up to %s GB | heat level of macOS at most %d (0 = normal)' % (k['peak_GB'], k['swap_GB'], s['thermal_max']),
          '%sended: %s' % ('gpu_errors=%d | ' % s['gpu_errors'] if 'gpu_errors' in s else '', s['hang'] and 'graphics chip hung' or s['ended'])]
    if s.get('left_out_MB'):
        z.append('a long session: the middle of its log was left out, these numbers are from its beginning and its end')
    z += ['', 'minute    FPS  median ms  chip busy %'+'  chip MHz'*any(len(x) > 3 for x in b['rows'])]
    z += ['%6d %6.1f %10.1f %12d' % (i*b['minutes_per_row'], *x[:3])+''.join('%10d' % y for y in x[3:]) for i, x in enumerate(b['rows'])]
    return '\n'.join(z+['', 'Measured: every real frame the graphics chip finished, from %d minutes after the world was loaded to the end, nothing picked out.' % (AUFWAERMEN_S//60),
                        'n, min, p5, p10, med and mean are windows of %d seconds. native_fps is frames by time, median_fps the median frame time.' % FENSTER_S,
                        'To repeat it: this commit, these settings, shaders prepared with "Make native", this scene for 5 minutes or more with the session log on.'])+'\n'


def link(s, b, szene, inhalt):
    """MetalWatchs Formular mit ausgefuellten Feldern. Die beiden Haken am Ende setzt jeder selbst."""
    m, w, f = s['mac'], s['settings'], b['windows']
    chip = m['chip'].replace('Apple ', '')
    felder = dict(
        template='benchmark_report.yml', title='[Mac Test] HybridMac on %s / %s GB: %s, %.1f native FPS' % (chip, m['memory_GB'], SZENEN[szene].split(' - ')[0].split(' (')[0], b['average_fps']),
        project='HybridMac (TheHandsomeShr3k)', source_url='%s (commit %s)' % (QUELLE, s['version']['commit'][:7] or 'unknown'),
        hardware=next(z for z in inhalt.split('\n') if z.startswith('host: '))[6:], track=ART, profile=KONSOLE[w['console']], scene=SZENEN[szene],
        ray_tracing=STRAHLEN[w['raytracing']], visuals=bildschirm(s),
        metrics='%.1f native FPS avg, %.1f median (%s ms), slowest 5 s %s FPS, %d min after %d min warm-up, frame generation off' % (
            b['average_fps'], b['median_fps'], b['median_ms'], f['min'], b['seconds']//60, AUFWAERMEN_S//60))
    for rest in (inhalt, inhalt.split('\n\n')[0]):       # ohne den Verlauf, wenn der Link sonst zu lang wuerde
        url = FORMULAR+'?'+urllib.parse.urlencode(dict(felder, notes='```text\n%s\n```' % rest.strip()), quote_via=urllib.parse.quote)
        if len(url) <= LINK_MAX:
            break
    return url


def machen(p, orte, szene, notiz=''):
    """Text und Link zu einem gespeicherten Log. `notiz`: was man in der Szene gemacht hat, in eigenen Worten."""
    from .protokoll import lesen
    s, _, dateien = lesen(p)
    grund = warum_nicht(s, [n for n, _ in dateien])
    muss(not grund, grund)
    muss(szene in SZENEN, 'Say which scene it was: '+', '.join(SZENEN)+'.')
    b = s.get('benchmark') or nachmessen(p)
    muss(b, warum_nicht(dict(s, benchmark={})))
    sauber = privat.Sauber(orte)
    notiz = sauber(' '.join(notiz.split())[:200])
    rest = sauber.reste(notiz)
    muss(not rest, 'The note still contains private data (%s).' % ', '.join(rest))
    inhalt = text(s, b, szene, notiz)
    return dict(text=inhalt, link=link(s, b, szene, inhalt), name='hybridmac-benchmark-%s.txt' % p.name[len('winmac-log-'):][:15],
                line='%.1f FPS on average, %.1f in the median, over %d minutes' % (b['average_fps'], b['median_fps'], b['seconds']//60))
