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

SYSENV = dict(PATH=wache.SYSENV['PATH'], LC_CTYPE='UTF-8')       # sonst schreibt ps ein ä im Namen einer App als M-CM-$, und so kennt sie niemand. Alles andere bleibt wie mit LC_ALL=C


def ausgabe(*befehl, zeit=8):
    try:
        return sp.run(befehl, env=SYSENV, capture_output=True, encoding='utf-8', errors='replace', timeout=zeit).stdout
    except (OSError, sp.SubprocessError):
        return ''


BROWSER = re.compile(r'(?i)safari|webkit|chrom|firefox|edge|brave|opera|vivaldi|^(arc|orion|zen)$')
MACOS = '/System/', '/usr/', '/sbin/', '/bin/', '/Library/Apple/'


def wessen(pid, weg):
    """(Art, Name) eines laufenden Programms. Art: apps, browsers, macOS, Windows programs (auch ein frueheres Spiel), others"""
    m = re.match(r'/(?:System/)?(?:Applications|Users/[^/]+/Applications)/(?:[^/]+/)*?([^/]+)\.app/', weg)
    name = m[1] if m else weg.rsplit('/', 1)[-1] or ('kernel_task' if pid == '0' else '')
    if re.search(r'(?i)wine|\.exe$', name) or '/wine' in weg:
        return 'Windows programs', name
    if BROWSER.search(name) and (not weg.startswith(MACOS) or re.search('Safari|WebKit', name)):        # macOS hat eigene Programme mit "knowledge" im Namen, und darin steckt "edge"
        return 'browsers', 'Safari' if 'WebKit' in name else name
    return 'macOS' if pid == '0' or weg.startswith(MACOS) else 'apps' if m else 'others', name


def belegt():
    """Wer wie viel vom Speicher des Macs belegt, auch gepresst oder ausgelagert: {(Art, Name): [GB, davon gepresst]}. {} = macOS sagt es nicht. `ps` zeigt nur, was gerade offen daliegt, und auf einem
    vollen Mac ist das der kleinere Teil: Auf einem mit 16 GB lagen schon vor dem Spiel 5,9 GB gepresst da, und niemand wusste, von wem"""
    wege = dict(re.findall(r'(?m)^\s*(\d+)\s+(\S.*)$', ausgabe('/bin/ps', '-Ao', 'pid=,comm=')))
    summe = {}
    for pid, *zahlen in re.findall(r'(?m)^(\d+)\*?\s+(\d+[BKMGT])[+-]?\s+(\d+[BKMGT])[+-]?\s*$', ausgabe('/usr/bin/top', '-l', '1', '-stats', 'pid,mem,cmprs')):
        s = summe.setdefault(wessen(pid, wege.get(pid, '')), [0., 0.])
        for i, z in enumerate(zahlen):
            s[i] += int(z[:-1])*1024.**('BKMGT'.index(z[-1])-3)
    return summe


def belegt_kurz(summe, ab=.5):
    """Dasselbe fuer das Protokoll. Dort steht mit Namen nur, was zu macOS gehoert: Was sonst jemand offen hat, geht niemanden etwas an"""
    arten, macos = {}, {}
    for (art, name), (gb, gepresst) in summe.items():
        a = arten.setdefault(art, dict(GB=0., compressed_GB=0., largest_GB=0.))
        a['GB'], a['compressed_GB'], a['largest_GB'] = a['GB']+gb, a['compressed_GB']+gepresst, max(a['largest_GB'], gb)
        if art == 'macOS' and gb >= ab:
            macos[name] = round(gb, 1)
    return dict(kinds={n: {k: round(x, 1) for k, x in a.items()} for n, a in sorted(arten.items(), key=lambda x: -x[1]['GB'])}, macos=macos) if arten else {}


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


def mehr_kuehlung(s):
    """Wurde der Mac am Netzteil heiss, und hat er einen Energiemodus, in dem die Luefter schneller laufen duerfen, der aus ist? `s`: strom() gleich nach dem Spiel.
    Welche Macs ihn haben, sagt macOS selbst. In zwei Protokollen eines M4 Max ohne ihn fiel der Takt des Prozessors nach vier Minuten von 3,5 auf 2,1 GHz."""
    return bool(s.get('heat') and s.get('source') == 'power adapter' and s.get('mode') == 'automatic' and re.search(r'\bhighpowermode\b', ausgabe('/usr/bin/pmset', '-g', 'cap', zeit=4)))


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
        self.speicher = {}
        self.wer = threading.Thread(target=lambda: self.speicher.update(belegt_kurz(belegt())), daemon=True)
        self.wer.start()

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
        self.wer.join(4)
        return dict(summe_kerne=round(sum(k.values()), 2), programme={n: v for v, n in viel}, memory=dict(self.speicher),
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
