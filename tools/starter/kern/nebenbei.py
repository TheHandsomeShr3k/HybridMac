# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Was neben dem Spiel los ist: andere Programme, knapper Speicher, die tägliche Schadsoftware-Prüfung von macOS.
Alles nur Hinweise. Ohne sie startet das Spiel genauso."""
import os
import re
import subprocess as sp
import threading
import time

from . import wache

SYSENV = wache.SYSENV


def ausgabe(*befehl, zeit=8):
    try:
        return sp.run(befehl, env=SYSENV, capture_output=True, text=True, errors='replace', timeout=zeit).stdout
    except (OSError, sp.SubprocessError):
        return ''


def grosse_programme(ab=1.5):
    """Offene Apps, die zusammen viel Arbeitsspeicher belegen: [(GB, Name)]"""
    summe = {}
    for z in ausgabe('/bin/ps', '-Ao', 'rss=,comm=').splitlines():
        m = re.match(r'\s*(\d+)\s+/(?:Applications|Users/[^/]+/Applications)/(?:[^/]+/)*?([^/]+)\.app/', z)
        if m:
            summe[m[2]] = summe.get(m[2], 0)+int(m[1])/2**20
    return sorted(((round(v, 1), n) for n, v in summe.items() if v >= ab), reverse=True)


def speicher_knapp():
    """macOS meldet 1 = genug, 2 = knapp, 4 = sehr knapp."""
    t = ausgabe('/usr/sbin/sysctl', '-n', 'kern.memorystatus_vm_pressure_level').strip()
    return t.isdigit() and int(t) > 1


def strom():
    """Strom oder Akku, Energiemodus und Waermestufe in diesem Augenblick: alle drei bestimmen das Tempo der Karte mit. Nur gelesen. Was macOS nicht sagt, fehlt."""
    akku, jetzt = (ausgabe('/usr/bin/pmset', '-g', *x, zeit=4) for x in (('batt',), ()))
    von = re.search(r"drawing from '(AC|Battery|UPS) Power'", akku)
    voll = re.search(r'InternalBattery\S*\s[^\n]*?(\d+)%', akku)
    # Macs mit "High Power" kennen `powermode` (0, 1, 2), die anderen nur `lowpowermode` (0, 1)
    modus = re.search(r'(?m)^\s*powermode\s+([012])\b', jetzt) or re.search(r'(?m)^\s*lowpowermode\s+([01])\b', jetzt)
    warm = re.search(r'thermalpressurelevel\s+(\d+)', ausgabe('/usr/bin/notifyutil', '-g', 'com.apple.system.thermalpressurelevel', zeit=4))
    e = dict(source=von and dict(AC='power adapter', Battery='battery', UPS='UPS')[von[1]], battery_pct=int(voll[1]) if voll else None,
             mode=modus and ('automatic', 'low power', 'high power')[int(modus[1])], heat=int(warm[1]) if warm else None)
    return {n: x for n, x in e.items() if x is not None}


def programme():
    """CPU-Zeit in Sekunden je laufendem Programm {(pid, Name): s}"""
    p = {}
    for z in ausgabe('/bin/ps', '-Ao', 'pid=,time=,comm=').splitlines():
        m = re.match(r'\s*(\d+)\s+(?:(\d+)-)?(?:(\d+):)?(\d+):([\d.]+)\s+(.*)', z)
        if m:
            p[int(m[1]), m[6].split('/')[-1]] = int(m[2] or 0)*86400+int(m[3] or 0)*3600+int(m[4])*60+float(m[5])
    return p


def pruefung_lesen(text, jetzt):
    """Sekunden bis zum spätesten Start der täglichen Schadsoftware-Prüfung, aus den Zeilen des Zeitplaners von macOS."""
    rest = {}
    for art, bis in re.findall(r'SUBMITTED \S*XProtect\.PluginService\.(daemon|agent)\.scan:\S+ [^\n]*?\([^()\n]* - '
                               r'(\w+ \w+ +\d+ [\d:]+ \d+)\)', text):
        rest['System' if art == 'daemon' else 'Benutzer'] = round(time.mktime(time.strptime(bis))-jetzt)
    return rest


class Fremdlast:
    """Misst während des Kopierens, was andere Programme rechnen, und sieht nach, ob bald die Prüfung von macOS kommt."""
    EIGEN = ('cp', 'ps', 'python', 'Python', 'python3', 'bash', 'zsh', 'kernel_task', 'sandbox-exec', 'mds', 'mds_stores',
             'mdworker', 'fseventsd', 'apfsd', 'lsappinfo')

    def __init__(self):
        self.vorher, self.t0, self.plan = programme(), time.monotonic(), {}
        self.holen = threading.Thread(target=self.pruefung_holen, daemon=True)
        self.holen.start()

    def pruefung_holen(self):
        # liest nur das vorhandene Systemprotokoll, rund 8 s auf einem Kern mit niedrigem Vorrang
        t = ausgabe('/usr/bin/nice', '/usr/bin/log', 'show', '--last', '26h', '--style', 'compact', '--predicate',
                    'process == "dasd" AND eventMessage BEGINSWITH "SUBMITTED" AND eventMessage CONTAINS "XProtect.PluginService"',
                    zeit=40)
        try:
            self.plan.update(pruefung_lesen(t, time.time()))
        except ValueError:
            return
        bald = sorted(s for s in self.plan.values() if s < 3*3600)
        if bald:
            zeiten = dict.fromkeys(time.strftime('%H:%M', time.localtime(time.time()+max(s, 0))) for s in bald)
            wann = 'in a moment' if bald[0] < 60 else 'at '+' and '.join(zeiten)+' at the latest'
            wache.sagen('macOS checks for malware %s, even in the middle of a game. It takes 3 to 8 minutes and slows things down '
                        'that long.' % wann, 'note')

    def ergebnis(self):
        sek, k = max(time.monotonic()-self.t0, 1), {}
        for (pid, name), s in programme().items():
            if s > self.vorher.get((pid, name), 0) and not name.startswith(self.EIGEN):
                name = 'malware check of macOS (XProtect)' if name.startswith('XProtectRemediator') else name
                k[name] = k.get(name, 0)+(s-self.vorher.get((pid, name), 0))/sek
        viel = sorted(((round(v, 2), n) for n, v in k.items() if v >= 0.08), reverse=True)[:6]
        if viel:
            wache.sagen('Busy next to the game right now: '+', '.join('%s (%s cores)' % (n, v) for v, n in viel), 'note')
        self.holen.join(4)
        return dict(summe_kerne=round(sum(k.values()), 2), programme={n: v for v, n in viel},
                    pruefung_in_s={} if self.holen.is_alive() else dict(self.plan))


def starter_nach_vorn():
    """macOS lässt ein neues Programm nur nach vorn, wenn das Programm vorn ist, aus dem es gestartet wurde. Darum kommt
    vorher das Terminal oder die App nach vorn, in der dieser Starter läuft."""
    eltern = {int(a): int(b) for a, b in (z.split()[:2] for z in ausgabe('/bin/ps', '-Ao', 'pid=,ppid=').splitlines())}
    kette, pid = [], os.getpid()
    while pid > 1 and pid not in kette:
        kette.append(pid)
        pid = eltern.get(pid, 0)
    if wache.vorn()[0] in kette:
        return 'already in front'
    for pid in kette:
        m = re.search(r'"([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+)"', ausgabe('/usr/bin/lsappinfo', 'info', '-only', 'bundleid', str(pid)))
        if m:
            ausgabe('/usr/bin/open', '-b', m[1], zeit=5)
            return 'brought to the front: '+m[1]
    return 'starting program not found'


def spiel_nach_vorn(run, job, stand, spielmodus):
    """Wartet, bis das Spiel vorn ist, höchstens 90 s; danach kostet das nichts mehr."""
    t0, alt = time.monotonic(), None
    with (run/'vorn.txt').open('x', encoding='utf-8') as aus:
        while job.poll() is None and time.monotonic()-t0 < 90:
            pid, name = wache.vorn()
            if pid != alt:
                aus.write('%.1f s vorn %d %s\n' % (time.monotonic()-t0, pid, name))
                aus.flush()
                alt = pid
            if pid == job.pid:
                stand.update(vorn=True, nach_s=round(time.monotonic()-t0, 1))
                return
            time.sleep(1)
        stand.update(vorn=False, zuletzt=str(alt))
    if job.poll() is None:
        wache.sagen('The game is not in front. Please click into its window once%s.' %
                    (', then Game Mode turns on' if spielmodus else ''), 'note')
