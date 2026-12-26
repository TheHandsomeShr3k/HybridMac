# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Session log: Aus dem Laufordner eines Starts wird eine einzige ZIP-Datei zum Ansehen und Weitergeben.
   summary.txt, summary.json, seconds.csv, frames.csv (ab Medium), threads.csv und buffers.csv (High), game.log, crash/
Alles Persoenliche ist vorher ersetzt (privat.py). Verschickt wird nichts, ausser jemand klickt auf "Upload"."""
import collections
import csv
import datetime as dt
import io
import json
import os
import re
import shutil
import subprocess as sp
import time
import zipfile
from pathlib import Path

from . import bericht, optionen as o, original, privat, profile, rohlog, umgebung, wache
from .kopie import SYSENV, muss
from .nachher import FARBE

FORMAT = 1
ZIP_MAX = 25*2**20
MENGE = 10
NAME = re.compile(r'(?:hybridmac|winmac)-log-(\d{8}-\d{6})-[a-z]+-[a-z]+\.zip')      # vor dem 26.12.2026 hiessen sie winmac-log
LAUF = re.compile(r'\d{8}-\d{6}-\d{6}_[A-Za-z]+_\d+')
RUCKELER_MS = 50
HITCH = re.compile(rb'metal hitch: .*? frame=(\d+) ms=(\d+) guard_wait_ms=(\d+) submit_ms=(\d+) gpu_ms=(\d+) upload_ms=(\d+) '
                   rb'new_pipelines=\[([\d, ]+)\]')
UEBERSETZT = re.compile(rb'shader translated .*?cached=false')
ZEIT = re.compile(rb'^\S+T\S+Z\s+(WARN|ERROR)\s+(.*)')
FUENFER = re.compile(rb'metal frame summary frame=(\d+) fps=([\d.]+)')
GERAET = re.compile(rb'memory at periodic: device ([\d.]+) GiB')
ZAHL = re.compile(r'\b0x[0-9a-f]+\b|\b(?=[a-f]*\d)[0-9a-f]{8,}\b|\d+')
TON = re.compile(rb'audio watch: [\d.]+ s; mixer [\d.]+ blocks/s, (\d+) missing, longest gap ([\d.]+)')


class Auftraege:
    """Rechnet aus den GPUCLOCK-Zeilen je Bild: Abstand zum vorigen, wie lange die Grafikkarte dabei gerechnet und wie lange sie
    auf neue Arbeit gewartet hat. Die Zeilen kommen fast in der Reihenfolge ihres Endes, darum rechnet es drei Bilder verzoegert.
    Ein Bild ist nur ein echtes (p). Erzeugte (g, Frame generation) zaehlt es daneben, ihre Rechenzeit gehoert zum naechsten echten."""

    def __init__(self):
        self.offen, self.enden, self.bilder, self.erzeugt = [], collections.deque(), [], []
        self.erste, self.letzte = {}, collections.deque(maxlen=5000)
        self.vorher, self.luecken = None, []        # Luecken: [letztes Bild davor, erstes danach]
        self.fehler = 0         # Auftraege, die die Grafikkarte mit einem Fehler beendet hat

    def zeile(self, z):
        try:
            _, art, bild, gab, an, aus, _, gut = z.split()
            bild, gab, an, aus = int(bild), int(gab), int(an), int(aus)
        except ValueError:
            return
        self.fehler += gut == b'0'
        if aus < an or not an:
            return
        self.letzte.append((art.decode(), bild, gab, an, aus, int(gut)))
        self.offen.append((an, aus))
        e = self.erste.setdefault(bild, [gab, an, 0])
        e[0], e[1], e[2] = min(e[0], gab), min(e[1], an), e[2]+1
        if art == b'g':
            self.erzeugt.append(aus)
        if art == b'p':
            self.enden.append((bild, aus))
            if len(self.enden) > 3:
                self.rechnen(*self.enden.popleft())

    def rechnen(self, bild, ende):
        gab, an, menge = self.erste.pop(bild, (0, 0, 0))
        if self.vorher and ende > self.vorher:
            voll, bis = 0, self.vorher
            for a, b in sorted(self.offen):
                a, b = max(a, bis), min(b, ende)
                if b > a:
                    voll, bis = voll+b-a, b
            weite = ende-self.vorher
            dazu = sum(self.vorher < x <= ende for x in self.erzeugt)
            self.bilder.append((bild, ende, weite/1e6, voll/1e6, (weite-voll)/1e6, max(an-gab, 0)/1e6, menge, dazu))
        elif not self.vorher and self.luecken:
            self.luecken[-1][1] = ende
        self.vorher = ende
        self.offen = [x for x in self.offen if x[1] > ende]
        self.erzeugt = [x for x in self.erzeugt if x > ende]
        if len(self.erste) > 64:
            for alt in sorted(self.erste)[:-32]:
                del self.erste[alt]

    def schluss(self):
        while self.enden:
            self.rechnen(*self.enden.popleft())
        return self.bilder

    def luecke(self):
        """Hier fehlt ein Stueck des Protokolls. Das naechste Bild hat keinen Vorgaenger."""
        self.schluss()
        self.luecken.append([self.vorher or 0, float('inf')])
        self.offen, self.erste, self.erzeugt, self.vorher = [], {}, [], None


def ursache(ms, gpu, hoch, neu, uebersetzt):
    """Warum ein Bild lange brauchte, nach dem, was unser Programm dazu schreibt."""
    if uebersetzt:
        return 'new shader'
    if neu:
        return 'new pipeline'
    if hoch >= ms*.3:
        return 'loading'
    return 'graphics chip' if gpu >= ms*.7 else 'processor or loading'


def protokoll_lesen(quelle, ziel, sauber, grenze):
    """Ein Durchgang durch das Protokoll. Schreibt es gesaeubert und ohne die Messzeilen nach `ziel`; Rueckgabe: was drin stand.
    `grenze`: (Anfang, Ende) in Bytes, die vom Text bleiben, wenn er laenger ist."""
    a, hitch, meldungen, ton = Auftraege(), {}, collections.Counter(), dict(missing=0, longest_gap_ms=0.)
    neu, uebersetzt, geraet, fuenfer, fehlt = 0, 0, 0., [], 0.
    text, laenge, schwanz, ausgelassen, ab = [], 0, collections.deque(), 0, None
    with quelle.open('rb') as h, ziel.open('w', encoding='utf-8') as aus:
        def schreiben(stueck):
            aus.write(sauber(FARBE.sub(b'', b''.join(stueck)).decode('utf-8', 'replace')))
        for z in h:
            if z.startswith(b'GPUCLOCK '):
                a.zeile(z)
                continue
            if z.startswith(rohlog.LUECKEN):
                a.luecke()
                fehlt += float(z.split(b']', 1)[1].split()[0])
            if ab is None and b'frame interval raised' in z:
                ab = max(a.erste, default=0)+1        # das erste Bild mit der anderen Grenze
            if b'metal hitch' in z:
                m = HITCH.search(FARBE.sub(b'', z))
                if m:
                    ms, _, gab, gpu, hoch = map(int, m.groups()[1:6])
                    neu = sum(map(int, m[7].split(b',')))
                    hitch[int(m[1])] = (ms, gpu, ursache(ms, gpu, hoch, neu, uebersetzt), neu)
                    uebersetzt = 0
            elif b'metal frame summary' in z:
                m = FUENFER.search(FARBE.sub(b'', z))
                if m and int(m[1]) > wache.GELADEN:
                    fuenfer.append(float(m[2]))
            elif b'shader translated' in z:
                uebersetzt += bool(UEBERSETZT.search(FARBE.sub(b'', z)))
            elif b'memory at periodic' in z:
                m = GERAET.search(z)
                geraet = max(geraet, float(m[1])) if m else geraet
            elif b'audio watch:' in z:
                m = TON.search(FARBE.sub(b'', z))
                if m and len(a.bilder) > wache.GELADEN:
                    ton['missing'] += int(m[1])
                    ton['longest_gap_ms'] = max(ton['longest_gap_ms'], float(m[2]))
            m = ZEIT.match(FARBE.sub(b'', z)) if b'WARN' in z or b'ERROR' in z else None
            if m:
                meldungen[m[1].decode()+' '+ZAHL.sub('#', m[2].decode('utf-8', 'replace'))[:160]] += 1
            if laenge < grenze[0]:
                text.append(z)
                laenge += len(z)
                if len(text) >= 4096:
                    schreiben(text)
                    text = []
            else:
                schwanz.append(z)
                laenge += len(z)
                ausgelassen += len(z)
                while ausgelassen > grenze[1] and len(schwanz) > 1:
                    ausgelassen -= len(schwanz.popleft())
        schreiben(text)
        weg = laenge-min(laenge, grenze[0])-ausgelassen
        if weg > 1000:
            aus.write('\n[... %.1f MB left out here ...]\n' % (weg/1e6))
        schwanz = list(schwanz)
        for i in range(0, len(schwanz), 4096):
            schreiben(schwanz[i:i+4096])
    return dict(bilder=a.schluss(), letzte=list(a.letzte), hitch=hitch, meldungen=meldungen, ton=ton, geraet_GB=geraet, fuenfer=fuenfer, luecken=a.luecken, fehlt_MB=fehlt,
                fehler=a.fehler, schneller_ab=ab)


def tafel(p):
    try:
        with p.open(encoding='utf-8') as h:
            return list(csv.DictReader(h, delimiter='\t'))
    except OSError:
        return []


def takte(run):
    """Takt der Grafikkarte, ab der Stufe Medium jede Sekunde einmal: (Zeit in ns, MHz)."""
    return [(int(z['monotonic_ns']), float(z['gpu_mhz'])) for z in tafel(run/'takt.tsv') if z.get('gpu_mhz') not in (None, '', '-1')]


def tabelle(kopf, zeilen):
    aus = io.StringIO()
    s = csv.writer(aus, lineterminator='\n')
    s.writerow(kopf)
    s.writerows(zeilen)
    return aus.getvalue()


def sekunden(run, bilder, anfang, luecken=()):
    """Je Sekunde eine Zeile: Bildrate, Karte, CPU, Speicher, Takt. Wo das Protokoll fehlt, bleiben die Bilder leer statt 0."""
    zahl = lambda z, n, teiler=1, stellen=2: round(float(z[n])/teiler, stellen) if z.get(n) not in (None, '', '-1', '-1.000000') else ''
    takt, aus, i, j, vorher = tafel(run/'takt.tsv'), [], 0, 0, None
    for z in tafel(run/'ram.tsv'):
        t = int(z['monotonic_ns'])
        hier = []
        while i < len(bilder) and bilder[i][1] <= t:
            hier.append(bilder[i])
            i += 1
        while j+1 < len(takt) and int(takt[j+1]['monotonic_ns']) <= t+5e8:
            j += 1
        k = takt[j] if takt else {}
        dauer = (t-vorher)/1e9 if vorher else 1
        vorher = t
        weite = sum(b[2] for b in hier)
        da = not any(von < t and t-dauer*1e9 < bis for von, bis in luecken)
        aus.append([round((t-anfang)/1e9, 1), round(len(hier)/dauer, 1) if da else '', round(max((b[2] for b in hier), default=0), 1) if da else '',
                    round(100*sum(b[3] for b in hier)/weite, 1) if weite and da else '', zahl(z, 'fp_B', 2**30), zahl(z, 'swap_B', 2**30),
                    zahl(z, 'compressor_B', 2**30), z['pressure'], z['thermal'], zahl(z, 'game_cores'), zahl(z, 'background_cores'),
                    zahl(z, 'busy_pct', 1, 1), *(k.get(n, '') for n in ('game_cpu_mhz', 'game_fast_core_pct', 'game_cpu_W', 'gpu_mhz',
                                                                    'gpu_active_pct', 'gpu_W')),
                    round(sum(b[7] for b in hier)/dauer, 1) if da else ''])
    return aus


SEKUNDEN = ('t_s fps worst_ms gpu_busy_pct memory_GB swap_GB compressed_GB pressure thermal game_cores other_cores cpu_busy_pct '
            'game_cpu_mhz game_fast_core_pct game_cpu_W gpu_mhz gpu_active_pct gpu_W generated_fps').split()
BILDER = 'frame t_s interval_ms gpu_busy_ms gpu_idle_ms queue_ms buffers cause generated'.split()


def kennzahlen(bilder, fuenfer=(), ziel=30, ab=None):
    """Aus allen Bildern ab dem Bild, an dem die Welt geladen ist. Das Original schreibt keine Zeile je Bild, dort bleibt nur das
    Mittel seiner eigenen Fuenf-Sekunden-Zeilen."""
    b = bilder[wache.GELADEN:]
    if not b and len(fuenfer) >= 6:
        return dict(seconds=5*len(fuenfer), average_fps=round(sum(fuenfer)/len(fuenfer), 2), from_5s_averages=True)
    return werte(b, ziel, ab) if len(b) >= 300 else {}


GRENZE = '%d FPS limit'
GRENZE_SPIEL, GRENZE_SCHIRM = GRENZE % 30, 'the screen'
SCHNELLER_AB = 3600     # spaetestens ab diesem Bild gilt die andere Grenze, vorher bleibt es auch in der Welt bei 30 (frame.rs, pace; metal/memory.rs, COLD_REAP_END_FRAME)


def bremse(b, ziel=30, ab=None):
    """Was bei diesen Bildern gebremst hat. Das Spiel verlangt selbst hoechstens 30 Bilder je Sekunde, im Starter laesst sich eine andere Grenze waehlen (`ziel`,
    None = keine). Wer sie alle macht, den bremst nichts anderes, auch wenn die Karte fast voll ist. Ohne Grenze ist beim Bildschirm Schluss, bei 60 oder 120."""
    kurz = False
    if ziel != 30:      # gilt nur in der Welt und nicht gleich am Anfang: Menues bleiben bei 30, und wie lange jemand darin war, sagt nichts ueber den Mac
        welt = [x for x in b if x[0] >= (ab or SCHNELLER_AB) and x[6] >= bericht.AUFTRAEGE]
        kurz = len(welt) < 300          # zu Ende, bevor die andere Grenze galt: Dann waren es noch die 30 des Spiels
        b = b if kurz else welt
    ms = sorted(x[2] for x in b)
    fps, last, mitte = 1000*len(ms)/sum(ms), 100*sum(x[3] for x in b)/sum(ms), ms[(len(ms)-1)//2]
    for grenze in (ziel, 30 if kurz else None):
        if grenze and mitte < 34*30/grenze and (29.5 if last >= 88 else 28)*grenze/30 < fps < 31*grenze/30:
            return GRENZE % grenze
    if not ziel and last < 88 and any(abs(fps-hz) <= 1 and mitte < 34*30/hz for hz in (60, 120)):
        return GRENZE_SCHIRM
    return 'graphics chip' if last >= 88 else 'processor'


def werte(b, ziel=30, ab=None):
    """Bildrate, Bildabstaende und Auslastung aus genau diesen Bildern. `ziel`: die eingestellte Grenze (bericht.ziel)."""
    ms = sorted(x[2] for x in b)
    summe, voll = sum(ms), sum(x[3] for x in b)
    stelle = lambda anteil: ms[int((len(ms)-1)*anteil)]
    langsam = ms[-max(len(ms)//100, 1):]
    fps, last = 1000*len(b)/summe, 100*voll/summe
    dazu = sum(x[7] for x in b)
    return dict(dict(generated_frames=dazu, generated_fps=round(1000*dazu/summe, 2)) if dazu else {}, frames=len(b), seconds=round(summe/1000), average_fps=round(fps, 2), slowest_1pct_fps=round(1000*len(langsam)/sum(langsam), 2),
                median_ms=round(stelle(.5), 1), p95_ms=round(stelle(.95), 1), p99_ms=round(stelle(.99), 1), worst_ms=round(ms[-1], 1),
                gpu_busy_pct=round(last, 1), limited_by=bremse(b, ziel, ab))


def fassung_text(orte, name):
    """Welcher Stand unseres Quelltexts lief: aus fassung.json neben der exe (tools/einrichten), sonst unbekannt. Eigene Aenderungen daran haengen als
    "-" und 6 Zeichen am Commit und gehoeren dazu."""
    if name == 'original':
        z = original.stand(orte)
        return dict(name='Original '+str(z.get('tag', '')), commit=str(z.get('commit', ''))[:12], built='')
    exe = orte.hybrid.exe if name == 'hybrid' else None
    try:
        z = json.loads((exe.parent/'fassung.json').read_text(encoding='utf-8'))
    except (OSError, ValueError, AttributeError):
        z = {}
    return dict(name=o.zeigen('version', name), commit=str(z.get('commit', ''))[:19], built=str(z.get('gebaut', '')))


def zusammenfassung(run, orte, d, notiz):
    start, end = (json.loads((run/n).read_text(encoding='utf-8')) if (run/n).is_file() else {} for n in ('Start.json', 'Ende.json'))
    wahl = dict(o.STANDARD, **(start.get('wahl') or {}))        # der Ordner kann von einer Fassung sein, die noch nicht jede Option kannte
    g, w = start.get('geraet') or {}, end.get('wache') or {}
    angaben, p = start.get('angaben') or {}, end.get('protokoll') or {}
    ram = tafel(run/'ram.tsv')
    gross = lambda n: round(max((float(z[n]) for z in ram), default=0)/2**30, 2)
    code, bench = end.get('game_exit'), start.get('benchmark')
    strecke = bericht.strecke(d['bilder']) if bench else []         # im eingebauten Benchmark zaehlen nur diese Bilder
    wie = ('hang' if w.get('haenger') else 'benchmark finished' if strecke and (end.get('abbruch') or code == 0) else
           'stopped by you' if end.get('abbruch') else 'normal' if code == 0 else 'still running or lost' if code is None else 'error')
    e = json.loads((run/'env.json').read_text(encoding='utf-8')) if (run/'env.json').is_file() else {}
    schalter = {k: v if k != 'WINMAC_SHADER_REPLACE' else '%d programs' % (v.count(',')+1) for k, v in sorted(e.items())
                if k.startswith(('WINMAC_', 'MTL_', 'WINE', 'SDL_', 'ROSETTA'))}
    hitch = sorted(((ms, bild, gpu, warum, neu) for bild, (ms, gpu, warum, neu) in d['hitch'].items() if ms >= RUCKELER_MS), reverse=True)
    geladen = [x for x in hitch if (strecke[0][0] <= x[1] <= strecke[-1][0] if strecke else x[1] > wache.GELADEN)]
    ziel = 30 if (end.get('belege') or {}).get('frame_rate') is False else bericht.ziel(wahl)       # eine Grenze, die nie stieg, hat nichts gebremst
    messung = bericht.zaehlen(strecke, takte(run), ziel) if strecke else {} if bench else bericht.messen(d['bilder'], takte(run), ziel)
    return dict(
        format=FORMAT, app='HybridMac', note=notiz, level=wahl['log_level'] if wahl['log'] == 'on' else 'off',
        version=fassung_text(orte, wahl['version']), started_utc=start.get('start_utc', ''), ended_utc=end.get('exit_utc', ''),
        ended=wie, exit_code=code, hang=w.get('haenger') or '',
        mac=dict(chip=g.get('chip'), model=g.get('modell_kurz') or g.get('modell'), model_id=g.get('modell_id') or '', gpu_cores=g.get('gpu_kerne'), cpu_cores=g.get('cpu_kerne'),
                 memory_GB=g.get('ram_gib'), macos=g.get('macos'), build=g.get('build'), gpu_family=g.get('familie')),
        profile=profile.name(profile.profil_von(wahl)), settings={n: x for n, x in wahl.items() if o.gibt_es(n, g.get('familie'))}, rendered=p.get('innen') or angaben.get('innen'),
        output=angaben.get('ausgabe'), upscaler=p.get('skalierer', ''), confirmed_by_log=end.get('belege') or {},
        performance=werte(strecke, ziel) if strecke else kennzahlen(d['bilder'], d['fuenfer'], ziel, d.get('schneller_ab')), benchmark=messung,
        benchmark_run=dict(bench, finished=bool(strecke), front_pct=(end.get('benchmark') or {}).get('vorn_pct')) if bench else {},
        gpu_errors=d['fehler'], left_out_MB=round(d['fehlt_MB'], 1), slowed_down=end.get('gebremst') or {},
        stutters=dict(over_ms=RUCKELER_MS, count=len(geladen), by_cause=dict(collections.Counter(x[3] for x in geladen).most_common()),
                      worst=[dict(zip(('ms', 'frame', 'gpu_ms', 'cause', 'new_pipelines'), x)) for x in geladen[:20]])
        if wahl['log'] == 'on' and wahl['log_level'] != 'low' else {},
        audio=d['ton'] if wahl['log'] == 'on' and wahl['log_level'] != 'low' else {},
        memory=dict(peak_GB=gross('peak_B'), swap_GB=gross('swap_B'), device_GB=d['geraet_GB'],
                    seconds_under_pressure=sum(z['pressure'] not in ('1', '-1') for z in ram)),
        thermal_max=max((int(z['thermal']) for z in ram), default=0), power=dict(start=start.get('strom') or {}, end=end.get('strom') or {}),
        other_programs={k: v for k, v in (start.get('fremdlast') or {}).items() if k != 'programme' or not strecke},        # ihre Namen gehen niemanden etwas an
        guard=dict(confirmed=bool(p.get('schutz')), longest_gap_s=w.get('laengste_pause_s'), finished_buffers=w.get('auftraege'), dropouts_survived=w.get('weiter', 0), without_rays=bool(w.get('ohne_strahlen')), at_the_end=bool(w.get('zuletzt')),
                   step=angaben.get('vorsicht')),
        messages=[dict(count=n, text=t) for t, n in d['meldungen'].most_common(40)], switches=schalter)


def als_text(s):
    """Das Wichtigste fuer Menschen, ganz oben die eigene Notiz."""
    p, m, st = s['performance'], s['mac'], s['stutters']
    z = ['HybridMac session log', '']
    if s['note']:
        z += ['What happened: '+s['note'], '']
    dauer = p.get('seconds')
    z += ['Mac        %s, %s GPU cores, %s GB, macOS %s (%s)' % (m['chip'], m['gpu_cores'], m['memory_GB'], m['macos'], m['model'] or 'model unknown'),
          'Version    %s%s' % (s['version']['name'], ', build '+s['version']['commit'] if s['version']['commit'] else ''),
          'Profile    '+s['profile'],
          *('Benchmark  %s, %s' % (bericht.KONSOLE[b['profile']], 'finished' if b['finished'] else 'not finished, so there is no result')
            for b in [s.get('benchmark_run')] if b),
          'Started    %s UTC' % s['started_utc'][:19].replace('T', ' '), 'Ended      %s%s' % (
              s['ended'], '' if s['exit_code'] in (0, None) or s['ended'] == 'benchmark finished' else ' (code %s)' % s['exit_code'])]
    if s['hang']:
        z.append('Hang       '+s['hang'])
    if s['guard'].get('dropouts_survived'):
        z.append('Dropouts   %d of the graphics chip, %s%s' % (
            s['guard']['dropouts_survived'], 'the last one right before the game was quit' if s['guard'].get('at_the_end') else 'the game went on', ', from one on without ray tracing' if s['guard'].get('without_rays') else ''))
    vorsicht = umgebung.stufe_text(s['guard'].get('step'), s['switches'])
    if vorsicht:
        z.append('Precaution '+vorsicht)
    z.append('')
    z += ['  %-20s %s' % (o.NACH_ID[n].titel, o.zeigen(n, v)) for n, v in s['settings'].items() if n in o.NACH_ID]
    if s['rendered'] and s['output']:
        z.append('  %-20s %d x %d, shown at %d x %d, upscaler %s' % ('Picture', *s['rendered'], *s['output'], s['upscaler'] or 'unknown'))
    z.append('')
    if p.get('from_5s_averages'):
        z.append('Speed after loading: %.1f FPS on average (from its own 5-second lines)' % p['average_fps'])
    elif p:
        wo = 'in the benchmark' if (s.get('benchmark_run') or {}).get('finished') else 'after loading'
        z += ['Speed %s (%d min %02d s)' % (wo, *divmod(dauer, 60)),
              '  %.1f FPS on average, the slowest 1 %% at %.1f FPS' % (p['average_fps'], p['slowest_1pct_fps']),
              '  half of all frames within %s ms, 95 %% within %s ms, 99 %% within %s ms, longest %s ms' % (p['median_ms'], p['p95_ms'], p['p99_ms'], p['worst_ms']),
              '  graphics chip busy %s %%, limited by: %s' % (p['gpu_busy_pct'], p['limited_by']),
              *('  '+satz for satz in bericht.andere_grenze(s['settings'])), *('  '+satz for satz in bericht.andere_grenze(s['settings']) and [bericht.ANFANG])]
        if p.get('generated_fps'):
            z.append('  These are real frames. Frame generation showed %.1f more per second in between.' % p['generated_fps'])
    else:
        z.append('Speed: the game did not run long enough after loading.')
    if s.get('slowed_down'):
        z.append('  Slowed down: from minute %d on the graphics chip needed %.1f times as long for the same work.' % (s['slowed_down']['ab_s']//60+1, s['slowed_down']['mal']))
    if s.get('left_out_MB'):
        z.append('  A long session: %.0f MB from the middle of its log were left out, so these numbers are from its beginning and its end.' % s['left_out_MB'])
    if st:
        z.append('Stutters over %d ms: %d%s' % (st['over_ms'], st['count'], ' ('+', '.join('%s %d' % x for x in st['by_cause'].items())+')' if st['count'] else ''))
    if s['audio']:
        z.append('Audio: %d missing blocks, longest gap %.1f ms' % (s['audio']['missing'], s['audio']['longest_gap_ms']))
    k = s['memory']
    z.append('Memory: game up to %.1f GB, graphics chip up to %.1f GB, swap up to %.1f GB, %d s under pressure' % (
        k['peak_GB'], k['device_GB'], k['swap_GB'], k['seconds_under_pressure']))
    z.append('Heat level of macOS: %d at most (0 = normal)' % s['thermal_max'])
    z += ['Power: '+t for t in [bericht.strom_text(s)] if t]
    ohne = [o.NACH_ID[n].titel for n, ok in s['confirmed_by_log'].items() if not ok and n in o.NACH_ID]
    if ohne:
        z.append('Not confirmed by the game\'s log: '+', '.join(ohne))
    if s['messages']:
        z += ['', 'Most frequent warnings and errors']+['  %5d x %s' % (x['count'], x['text']) for x in s['messages'][:12]]
    return '\n'.join(z)+'\n'


def absturzberichte(run, start, end):
    """Berichte von macOS zu genau diesem Lauf: Grafikfehler (liegen schon im Laufordner) und Abstuerze seiner Wine-Programme."""
    gefunden = sorted(run.glob('gpuEvent*'))
    ab = start.get('monotonic_ns') and (run/'Start.json').stat().st_mtime
    if ab and end.get('game_exit') not in (0, None):
        for p in sorted((Path.home()/'Library/Logs/DiagnosticReports').glob('*.ips')):
            if re.match(r'(?i)wine|winmac', p.name) and ab <= p.stat().st_mtime <= time.time():
                gefunden.append(p)
    return gefunden[:5]


def packen(run, orte, notiz=''):
    """Die ZIP-Datei zu einem Laufordner. Rueckgabe: Angaben fuer die Anzeige."""
    muss((run/'Spiel.log').is_file() and (run/'Start.json').is_file(), 'This session left no log behind.')
    rohlog.glaetten(run/'Spiel.log')        # nach einem Stromausfall ist das noch nicht geschehen
    sauber = privat.Sauber(orte)
    ordner = orte.ordner/'Session Logs'
    ordner.mkdir(parents=True, mode=0o700, exist_ok=True)
    start = json.loads((run/'Start.json').read_text(encoding='utf-8'))
    end = json.loads((run/'Ende.json').read_text(encoding='utf-8')) if (run/'Ende.json').is_file() else {}
    wahl = start['wahl']
    ziel = ordner/('hybridmac-log-%s-%s-%s.zip' % (run.name[:15], wahl['version'], wahl['log_level'] if wahl['log'] == 'on' else 'saved'))
    tmp = ziel.with_name('.%s.%d' % (ziel.name, os.getpid()))
    text = tmp.with_name(tmp.name+'.log')
    anfang = start.get('monotonic_ns') or 0
    mehr_als_low = wahl['log'] == 'on' and wahl['log_level'] != 'low'
    try:
        for grenze in ((10*2**20, 40*2**20), (3*2**20, 9*2**20), (2**20, 2*2**20)):
            d = protokoll_lesen(run/'Spiel.log', text, sauber, grenze)
            s = zusammenfassung(run, orte, d, sauber(notiz.strip()[:2000]))
            teile = {'summary.txt': als_text(s), 'summary.json': json.dumps(s, ensure_ascii=False, indent=1)+'\n',
                     'seconds.csv': tabelle(SEKUNDEN, sekunden(run, d['bilder'], anfang, d['luecken']))}
            if mehr_als_low:
                teile['frames.csv'] = tabelle(BILDER, ([b, round((t-anfang)/1e9, 3)]+[round(x, 2) for x in werte]+[menge, d['hitch'].get(b, ('', '', ''))[2], dazu]
                                                       for b, t, *werte, menge, dazu in d['bilder']))
            if wahl['log'] == 'on' and wahl['log_level'] == 'high':
                teile['threads.csv'] = faeden(run)
                teile['buffers.csv'] = tabelle('kind frame submit_s start_s end_s ok'.split(),
                                               ([a, b, *(round((x-anfang)/1e9, 5) for x in (g, an, aus)), ok] for a, b, g, an, aus, ok in d['letzte']))
            for p in absturzberichte(run, start, end):
                teile['crash/'+re.sub(r'[^\w.-]', '_', p.name)] = p.read_text(encoding='utf-8', errors='replace')[:4*2**20]
            for name in ('Wache.txt', 'Monitor.log'):
                if (run/name).is_file() and (run/name).stat().st_size:
                    teile[{'Wache.txt': 'guard.txt', 'Monitor.log': 'wine.txt'}[name]] = (run/name).read_text(encoding='utf-8', errors='replace')[-2**20:]
            teile = {sauber(n): sauber(t) for n, t in teile.items() if not n.endswith('.csv') or t.count('\n') > 1}     # leere Tafeln nicht
            with zipfile.ZipFile(tmp, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
                for name, inhalt in teile.items():
                    z.writestr(name, inhalt)
                if not s['benchmark_run'].get('finished'):      # sonst kommt dieses Paket in eine oeffentliche Meldung: nichts darin nennt Programme oder Dateien des Spiels
                    z.write(text, 'game.log')
            nachsehen(tmp, sauber)
            if tmp.stat().st_size <= ZIP_MAX:
                break
        muss(tmp.stat().st_size <= ZIP_MAX, 'The log is too big to pack.')
        os.replace(tmp, ziel)
    finally:
        tmp.unlink(missing_ok=True)
        text.unlink(missing_ok=True)
    for alt in alle(orte)[MENGE:]:
        alt.unlink()
    return angaben(ziel)


def nachsehen(zip_datei, sauber):
    """Zweiter Blick in die fertige Datei: Steht doch etwas Persoenliches darin, wird sie nicht angelegt."""
    with zipfile.ZipFile(zip_datei) as z:
        for name in z.namelist():
            rest = sauber.reste(z.read(name).decode('utf-8', 'replace')+name)
            muss(not rest, 'The log was not saved, because %s still contained private data (%s).' % (name, ', '.join(rest)))


def faeden(run):
    """CPU-Zeit je Faden des Spiels ueber die ganze Sitzung."""
    summe, spitze, name = collections.Counter(), collections.Counter(), {}
    z = tafel(run/'faeden.tsv')
    for x in z:
        tid, ns = x['tid'], int(x['cpu_ns'])
        summe[tid] += ns
        spitze[tid] = max(spitze[tid], ns)
        name[tid] = x['name']
    dauer = max((int(z[-1]['monotonic_ns'])-int(z[0]['monotonic_ns']))/1e9, 1) if z else 1
    return tabelle('thread name cpu_s average_pct peak_pct'.split(),
                   ([t, name[t], round(ns/1e9, 1), round(100*ns/1e9/dauer, 1), round(spitze[t]/1e7, 1)] for t, ns in summe.most_common()))


def wann(p):
    """Tag und Uhrzeit aus dem Namen eines Logs."""
    return NAME.fullmatch(p.name)[1]


def alle(orte):
    """Die gespeicherten Logs, neuester zuerst."""
    d = orte.ordner/'Session Logs'
    return sorted((p for p in d.glob('*-log-*.zip') if NAME.fullmatch(p.name)), key=lambda p: (wann(p), p.name), reverse=True) if d.is_dir() else []


def lesen(p):
    with zipfile.ZipFile(p) as z:
        return json.loads(z.read('summary.json')), z.read('summary.txt').decode('utf-8'), [(i.filename, i.file_size) for i in z.infolist()]


def angaben(p):
    s, text, dateien = lesen(p)
    lauf = s['performance']
    try:
        tag = dt.datetime.fromisoformat(s['started_utc']).astimezone().strftime('%-d %b %Y, %H:%M')
    except ValueError:
        tag = 'unknown day'
    return dict(path=str(p), name=p.name, day=tag, bytes=p.stat().st_size, seconds=lauf.get('seconds') or dauer_s(s), fps=lauf.get('average_fps'),
                ended=s['ended'], version=s['version']['name'], level=s['level'], note=s['note'], summary=text,
                files=[dict(name=n, bytes=b) for n, b in dateien],
                benchmark=dict(reason=bericht.warum_nicht(s, [n for n, _ in dateien]), scenes=[dict(id=k, name=v) for k, v in bericht.SZENEN.items()],
                               builtin=bericht.KONSOLE.get((s.get('benchmark_run') or {}).get('profile'), ''), result=bericht.ergebnis(s.get('benchmark')),
                               numbers=bericht.zahlen(s)))


def dauer_s(s):
    try:
        a, b = (dt.datetime.fromisoformat(s[k]) for k in ('started_utc', 'ended_utc'))
        return round((b-a).total_seconds())
    except ValueError:
        return 0


def notiz_dazu(p, orte, text):
    """Schreibt "What happened?" oben in die Zusammenfassung. Der Rest der Datei bleibt, wie er ist."""
    sauber = privat.Sauber(orte)
    s, _, _ = lesen(p)
    s['note'] = sauber(text.strip()[:2000])
    neu = p.with_name('.%s.%d' % (p.name, os.getpid()))
    try:
        with zipfile.ZipFile(p) as alt, zipfile.ZipFile(neu, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            z.writestr('summary.txt', als_text(s))
            z.writestr('summary.json', json.dumps(s, ensure_ascii=False, indent=1)+'\n')
            for i in alt.infolist():
                if i.filename not in ('summary.txt', 'summary.json'):
                    z.writestr(i, alt.read(i))
        nachsehen(neu, sauber)
        os.replace(neu, p)
    finally:
        neu.unlink(missing_ok=True)
    return angaben(p)


def unsere_laeufe(orte):
    """Laufordner, die dieser Starter selbst angelegt hat (Kennung in Start.json), neuester zuerst. Andere gehoeren uns nicht."""
    aus = []
    for p in orte.laeufe.glob('*_*_*') if orte.laeufe.is_dir() else ():
        try:
            if LAUF.fullmatch(p.name) and not p.is_symlink() and json.loads((p/'Start.json').read_text(encoding='utf-8')).get('starter') == 'WinMac Hybrid':
                aus.append(p)
        except (OSError, ValueError):
            pass
    return sorted(aus, key=lambda p: p.name, reverse=True)


def gespielt(run):
    """Lief in diesem Ordner schon das Spiel, oder liegen dort nur die Kopien fuer einen Start, der nie kam?"""
    try:
        return 'command' in json.loads((run/'Start.json').read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return False


def loeschen(orte):
    """Alle gespeicherten Logs und liegen gebliebenen Laufordner dieses Starters. Rueckgabe: Bytes."""
    n = 0
    for p in alle(orte):
        n += p.stat().st_size
        p.unlink()
    for run in unsere_laeufe(orte):
        n += sum(q.lstat().st_size for q in run.rglob('*') if q.is_file() and 'Spielkopie' not in q.parts)
        shutil.rmtree(run)
    return n


def gh(*args, zeit=30):
    """GitHubs eigenes Programm mit seiner eigenen Anmeldung. Fragt nie nach Kennwort oder Token."""
    ort = shutil.which('gh', path='/opt/homebrew/bin:/usr/local/bin:/usr/bin')
    if not ort:
        raise ValueError('GitHub\'s program "gh" is not installed.')
    return sp.run([ort, *args], env=dict(SYSENV, HOME=str(Path.home()), PATH=SYSENV['PATH']+':/opt/homebrew/bin:/usr/local/bin',
                                         GH_PROMPT_DISABLED='1', GH_NO_UPDATE_NOTIFIER='1', NO_COLOR='1'),
                  stdin=sp.DEVNULL, capture_output=True, text=True, errors='replace', timeout=zeit)


def eigenes_repo():
    """(Besitzer/Name, '') des eigenen Repos, wenn es privat ist und hier geschrieben werden darf, sonst ('', Grund)."""
    try:
        m = re.search(r'github\.com[/:]([\w.-]+/[\w.-]+?)(?:\.git)?\s', (privat.REPO/'.git/config').read_text(encoding='utf-8')+'\n')
        if not m:
            return '', 'This copy does not belong to a GitHub repo.'
        r = gh('repo', 'view', m[1], '--json', 'isPrivate,viewerPermission,nameWithOwner')
        if r.returncode:
            return '', 'gh is not signed in, or the repo is not reachable.'
        z = json.loads(r.stdout)
    except (OSError, ValueError, sp.SubprocessError) as err:
        return '', wache.klartext(err)
    if not z.get('isPrivate'):
        return '', 'The repo is public. Logs only go to a private one.'
    if z.get('viewerPermission') not in ('ADMIN', 'MAINTAIN', 'WRITE'):
        return '', 'You may not write to this repo.'
    return z['nameWithOwner'], ''


def hochladen(p, orte):
    """Nur auf ausdruecklichen Klick: haengt die ZIP-Datei an die Veroeffentlichung "logs" des eigenen privaten Repos."""
    muss(NAME.fullmatch(p.name) and p.is_file(), 'This is not a session log.')
    repo, grund = eigenes_repo()
    muss(repo, grund)
    nachsehen(p, privat.Sauber(orte))
    if gh('release', 'view', 'logs', '--repo', repo).returncode:
        r = gh('release', 'create', 'logs', '--repo', repo, '--title', 'Session logs', '--notes', 'Session logs, uploaded by hand from the starter.', '--latest=false')
        muss(r.returncode == 0, 'The place for logs could not be created: '+r.stderr.strip()[:200])
    r = gh('release', 'upload', 'logs', str(p), '--repo', repo, zeit=300)
    muss(r.returncode == 0, 'The upload failed: '+r.stderr.strip()[:200])
    return 'Uploaded to the private repo %s, release "logs".' % repo
