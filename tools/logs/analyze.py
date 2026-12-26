#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Reads a session log of HybridMac and says in a few lines how the session ran.

  analyze.py LOG.zip              one session
  analyze.py LOG.zip OTHER.zip    two sessions side by side, and which settings differ
  analyze.py --json LOG.zip       the same as data"""
import argparse
import csv
import io
import json
import re
import statistics as st
import sys
import zipfile

FORMAT = 1


def zahl(x):
    try:
        return float(x)
    except (TypeError, ValueError):
        return None


class Log:
    def __init__(self, datei):
        try:
            with zipfile.ZipFile(datei) as z:
                self.s = json.loads(z.read('summary.json'))
                self.sek = self.tafel(z, 'seconds.csv')
                self.bilder = self.tafel(z, 'frames.csv')
                self.faeden = self.tafel(z, 'threads.csv')
        except (OSError, KeyError, ValueError, zipfile.BadZipFile) as err:
            raise ValueError('%s is not a session log of HybridMac (%s).' % (datei, err)) from None
        if self.s.get('format') != FORMAT:
            raise ValueError('%s was written by another version (format %s, this tool knows %d).' % (datei, self.s.get('format'), FORMAT))
        self.s['settings'].setdefault('frame_rate', '30')       # Logs der Fassungen davor kennen die Einstellung nicht, da waren es immer 30
        self.s['settings'].setdefault('hdr', 'off')             # ebenso
        if self.s['mac'].get('gpu_family') == 1009:             # ebenso, und nur M3 und M4 haben sie
            self.s['settings'].setdefault('m5_shaders', 'off')

    @staticmethod
    def tafel(z, name):
        return list(csv.DictReader(io.StringIO(z.read(name).decode('utf-8')))) if name in z.namelist() else []

    def ziel(self):
        """Die eingestellte Grenze der Bildrate, None = keine. Das Original hat die Einstellung nicht, dort sind es immer 30."""
        w = self.s['settings']
        return 30 if w.get('version') == 'original' else int(w['frame_rate']) if str(w['frame_rate']).isdigit() else None

    def spiel(self):
        """Nur die Sekunden, in denen wirklich gespielt wurde: ab der ersten nach dem Laden bis zur letzten mit Bildern."""
        t0 = (zahl(self.sek[-1]['t_s'])-(self.s['performance'].get('seconds') or 0)) if self.sek else 0
        return [z for z in self.sek if zahl(z['t_s']) >= t0 and zahl(z['fps'])]

    def verlauf(self, feld):
        """(Mittel im ersten Fuenftel, Mittel im letzten Fuenftel) oder None bei zu kurzer Fahrt. Menues bleiben immer bei 30: Mit einer hoeheren Grenze saehe eine
        Pause am Ende sonst aus, als wuerde das Spiel langsamer. Man erkennt sie daran, dass die Karte dabei fast nichts tut. Auch die erste gute Minute in der Welt
        laeuft noch mit 30 (frame.rs, pace) und zaehlt dann nicht."""
        menue = lambda z: self.ziel() != 30 and zahl(z['fps']) < 31 and (zahl(z.get('gpu_busy_pct')) or 0) < 25
        w = [x for x in (zahl(z.get(feld)) for z in self.spiel()[70*(self.ziel() != 30):] if not menue(z)) if x is not None]
        n = len(w)//5
        return (st.mean(w[:n]), st.mean(w[-n:])) if n >= 30 else None

    def auffaellig(self):
        s, aus = self.s, []
        if s['hang']:
            aus.append('The graphics chip hung: '+s['hang'])
        if s['ended'] == 'error':
            aus.append('The game ended by itself with code %s.' % s['exit_code'])
        if not s['guard'].get('confirmed') and not s['version']['name'].startswith('Original'):
            aus.append('The hang protection did not report in the log.')
        ohne = [n for n, ok in s['confirmed_by_log'].items() if not ok]
        if ohne:
            aus.append('These settings were not confirmed by the log: %s.' % ', '.join(ohne))
        v = self.verlauf('fps')
        if v and v[1] < v[0]*.9:
            takt = self.verlauf('gpu_mhz')
            aus.append('It gets slower over time: %.1f FPS at first, %.1f at the end%s.' % (
                *v, ' (graphics clock %d to %d MHz)' % takt if takt and takt[1] < takt[0]*.95 else ''))
        if s['thermal_max']:
            aus.append('macOS reported heat, level %d.' % s['thermal_max'])
        k = s['memory']
        if k['seconds_under_pressure'] > 30:
            aus.append('Memory was short for %d s.' % k['seconds_under_pressure'])
        if k['swap_GB'] > 4:
            aus.append('%.1f GB were swapped to the disk.' % k['swap_GB'])
        if (s['guard'].get('longest_gap_s') or 0) > 3:
            aus.append('Once there was no new picture for %.1f s.' % s['guard']['longest_gap_s'])
        neu = (s['stutters'].get('by_cause') or {})
        if neu.get('new pipeline', 0)+neu.get('new shader', 0) > 50:
            aus.append('Many shaders were built while playing. "Make native" in the starter prepares them.')
        if s['audio'].get('missing', 0) > 20:
            aus.append('%d blocks of sound were missing.' % s['audio']['missing'])
        neben = s['other_programs'].get('programme') or {}
        if s['other_programs'].get('summe_kerne', 0) > 1:
            aus.append('Other programs were busy at the start: %s.' % ', '.join('%s (%.1f cores)' % x for x in neben.items()))
        return aus

    def kurz(self):
        s, p, st_, k = self.s, self.s['performance'], self.s['stutters'], self.s['memory']
        minuten = (p.get('seconds') or 0)/60
        je_minute = lambda n: round(n/minuten, 1) if n is not None and minuten else None
        takt = {n: st.mean(w) for n in ('gpu_mhz', 'game_cpu_mhz') for w in [[x for z in self.spiel() for x in [zahl(z.get(n))] if x]] if w}
        return dict(fps=p.get('average_fps'), generated_fps=p.get('generated_fps'), slowest_1pct=p.get('slowest_1pct_fps'), p99_ms=p.get('p99_ms'), minutes=round(minuten, 1),
                    limited_by=p.get('limited_by', ''), frame_limit=self.ziel(), gpu_busy_pct=p.get('gpu_busy_pct'),
                    stutters_per_minute=je_minute(st_.get('count')), stutters=st_.get('by_cause') or {},
                    missing_audio_per_minute=je_minute(s['audio'].get('missing')), memory_GB=k['peak_GB'], graphics_GB=k['device_GB'], swap_GB=k['swap_GB'],
                    short_of_memory_pct=round(100*k['seconds_under_pressure']/len(self.sek)) if self.sek else None, gpu_mhz=round(takt['gpu_mhz']) if 'gpu_mhz' in takt else None,
                    cpu_mhz=round(takt['game_cpu_mhz']) if 'game_cpu_mhz' in takt else None, notable=self.auffaellig())

    def kopf(self):
        s, m = self.s, self.s['mac']
        return '%s%s · %s · %s, %s GPU cores, %s GB, macOS %s · level %s' % (
            s['version']['name'], ' '+s['version']['commit'] if s['version']['commit'] else '', s['profile'], (m['chip'] or '').replace('Apple ', ''),
            m['gpu_cores'], m['memory_GB'], m['macos'], s['level'])


ZEILEN = (('fps', 'Average FPS', '%.1f'), ('generated_fps', 'Generated on top, not real (FPS)', '%.1f'), ('slowest_1pct', 'Slowest 1 % (FPS)', '%.1f'), ('p99_ms', '99 % within (ms)', '%.1f'),
          ('gpu_busy_pct', 'Graphics chip busy (%)', '%.0f'), ('stutters_per_minute', 'Stutters over 50 ms per minute', '%.1f'),
          ('missing_audio_per_minute', 'Missing sound blocks per minute', '%.1f'), ('memory_GB', 'Memory of the game (GB)', '%.1f'), ('graphics_GB', 'Memory of the graphics (GB)', '%.1f'),
          ('swap_GB', 'Swap (GB)', '%.1f'), ('short_of_memory_pct', 'Time short of memory (%)', '%d'), ('gpu_mhz', 'Graphics clock (MHz)', '%d'),
          ('cpu_mhz', 'CPU clock of the game (MHz)', '%d'), ('minutes', 'Minutes played', '%.1f'))


def einzeln(log):
    k, z = log.kurz(), [log.kopf()]
    if log.s['note']:
        z.append('What happened: '+log.s['note'])
    z.append('')
    if k['fps']:
        was = k['limited_by'].replace('the ', '')
        z.append('Runs at the %s.' % was if 'limit' in was else 'Limited by the %s.' % was if was else '')
    else:
        z.append('The game did not run long enough after loading for numbers.')
    if k['frame_limit'] != 30:
        z.append('Frame limit: %d FPS, set in the starter; the game itself asks for 30.' % k['frame_limit'] if k['frame_limit'] else 'No frame limit.')
    z += ['  %-32s %s' % (name, form % k[feld]) for feld, name, form in ZEILEN if k[feld] is not None]
    if k['stutters']:
        z.append('  %-32s %s' % ('Causes of stutters', ', '.join('%s %d' % x for x in k['stutters'].items())))
    if log.faeden:
        z += ['', 'Busiest threads (percent of one core)']+['  %-32s %s' % (f['name'] or f['thread'], f['average_pct']) for f in log.faeden[:8]]
    z += ['', 'Worth a look']+['  - '+t for t in k['notable']] if k['notable'] else ['', 'Nothing unusual.']
    return '\n'.join(z)


def vergleich(a, b):
    x, y = a.kurz(), b.kurz()
    z = ['A  '+a.kopf(), 'B  '+b.kopf(), '', '  %-32s %10s %10s %10s' % ('', 'A', 'B', 'B - A')]
    for feld, name, form in ZEILEN:
        if x[feld] is not None or y[feld] is not None:
            unterschied = ('%+.1f' if '.1' in form else '%+.0f') % (y[feld]-x[feld]) if None not in (x[feld], y[feld]) else ''
            z.append('  %-32s %10s %10s %10s' % (name, *(form % v if v is not None else '-' for v in (x[feld], y[feld])), unterschied))
    z.append('  %-32s %10s   %s' % ('Limited by', x['limited_by'] or '-', y['limited_by'] or '-'))
    anders = ['  %-32s %s -> %s' % (n, a.s['settings'].get(n), v) for n, v in b.s['settings'].items() if a.s['settings'].get(n) != v]
    alle = set(a.s['switches']) | set(b.s['switches'])
    ort = re.compile(r'~|/|[A-Z]:[\\~]')              # Pfade sind bei jedem Start andere und sagen nichts
    schalter = sorted(n for n in alle if a.s['switches'].get(n) != b.s['switches'].get(n)
                      and not any(ort.match(str(x.s['switches'].get(n, ''))) for x in (a, b)))
    z += ['', 'Settings that differ']+(anders or ['  none'])
    if schalter:
        z += ['', '%d switches of the program differ%s' % (len(schalter), ':' if len(schalter) <= 12 else ', the first ones:')]
        z += ['  %-32s %s -> %s' % (n, a.s['switches'].get(n, 'not set'), b.s['switches'].get(n, 'not set')) for n in schalter[:12]]
    if min(x['minutes'], y['minutes']) < 5:
        z += ['', 'One of the sessions is shorter than 5 minutes. Small differences mean nothing then.']
    return '\n'.join(z)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('log')
    p.add_argument('other', nargs='?')
    p.add_argument('--json', action='store_true')
    args = p.parse_args()
    try:
        logs = [Log(x) for x in (args.log, args.other) if x]
    except ValueError as err:
        sys.exit(str(err))
    if args.json:
        print(json.dumps([x.kurz() for x in logs], ensure_ascii=False))
    else:
        print(vergleich(*logs) if len(logs) == 2 else einzeln(logs[0]))


if __name__ == '__main__':
    main()
