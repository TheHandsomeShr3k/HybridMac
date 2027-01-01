# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Session log: Aus dem Laufordner eines Starts wird eine einzige ZIP-Datei zum Ansehen und Weitergeben.
   summary.txt, summary.json, seconds.csv, frames.csv und chip-shares.csv (ab Medium), threads.csv und buffers.csv (High), game.log, crash/
Mit `speedlog on` dazu gpu-times.txt (zeittafel.py), mit `hanglog on` hangs/. Alles Persoenliche ist vorher ersetzt (privat.py). Verschickt wird nichts, ausser jemand klickt auf "Upload"."""
import collections
import contextlib
import csv
import datetime as dt
import io
import itertools
import json
import os
import re
import shutil
import stat
import subprocess as sp
import time
import zipfile
from bisect import bisect_right
from pathlib import Path

from . import bericht, gesetzt, karte_voll, langsam, lesefehler, menue, mitrechner, mitte, optionen as o, original, passt, privat, profile, quelle, rohlog, ruckler, schirme, speicher, tonausgabe, umgebung, verloren, wache, zeittafel, zweimal
from .kopie import SYSENV, muss
from .nachher import FARBE
from .orte import dieses_update, nummer

FORMAT = 1
ZIP_MAX = 25*2**20
MENGE = 10
STUNDEN = 72            # so lange bleibt ein Log dieser oder einer spaeteren Fassung liegen (verfallen). Fuer alle anderen gilt nur MENGE
NAME = re.compile(r'(?:hybridmac|winmac)-log-(\d{8}-\d{6})-[a-z]+-[a-z]+\.zip')      # vor dem 26.12.2026 hiessen sie winmac-log
BERICHT = 'crash/'      # hier liegen im Paket die Absturzberichte von macOS
HAENGER = 'hangs/'      # und hier, was die Bruecke zu den Auftraegen schrieb, in denen die Grafikkarte stand (tools/metal/bridge/hang-dump.h)
HANG_JE, HANG_ALLE = 2**20, 16*2**20        # Zeichen. In der Welt hat ein Auftrag 120.000 bis 540.000 (M5 Pro), und gepackt bleibt davon ein Fuenftel
MITGABE = re.compile(r'(?m)^(call \d+ \|.*\| )([0-9a-f]{2,})$')
LAUF = re.compile(r'\d{8}-\d{6}-\d{6}_[A-Za-z]+_\d+')
HITCH = re.compile(rb'metal hitch: .*? frame=(\d+) ms=(\d+) guard_wait_ms=(\d+) submit_ms=(\d+) gpu_ms=(\d+) upload_ms=(\d+) '
                   rb'new_pipelines=\[([\d, ]+)\]')
# Ein Faden des Spiels stand still, bis eine Pipeline da war oder die Zeit dafuer um (pipeline/make.rs, say_wait). made=false: Danach fehlte sie noch
GEWARTET = re.compile(rb'waited for a pipeline \(WINMAC_PIPELINE_WAITS\) frame=(\d+) waited_ms=([\d.]+) made=(true|false)')
UHR = re.compile(rb'(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{6})?)Z ')
UEBERSETZT = re.compile(rb'shader translated .*?cached=false')
ZEIT = re.compile(rb'^\S+T\S+Z\s+(WARN|ERROR)\s+(.*)')
FUENFER = re.compile(rb'metal frame summary frame=(\d+) fps=([\d.]+)')
GERAET = re.compile(rb'memory at periodic: device ([\d.]+) GiB')
ZAHL = re.compile(r'\b0x[0-9a-f]+\b|\b(?=[a-f]*\d)[0-9a-f]{8,}\b|\d+')
# Warum die Karte einen Auftrag beendet hat: die Nummer hinter der 0 am Ende seiner Zeile (tools/metal/bridge/error-reason.h, er_name)
GRUND = {2: 'timeout', 3: 'hang', 4: 'submissions ignored', 5: 'innocent victim', 8: 'out of memory', 9: 'invalid resource', 11: 'page fault', 12: 'too many viewports for a picture in tile memory only',
         13: 'too much geometry for a picture in tile memory only', 14: 'impacting interactivity'}
# Alle 5 s, solange es Zwischenbilder gibt (metal-bridge.sh, fg_tell): So viele echte Bilder waren es, und so oft hatte die Karte nichts mehr zu tun, weil das Fenster keins zurueckgab (fg-pacing.h, plan_idle)
ZWISCHEN = b'winmac_metal: frame generation (5 s): '
WARTETE = re.compile(rb'; planned: \d+ of (\d+),.*, which waited for the window (\d+) times(?:; (\d+) real ones alone)?')
TON = re.compile(rb'audio watch: [\d.]+ s; mixer [\d.]+ blocks/s, (\d+) missing, longest gap ([\d.]+), late\(12/16/24\) \d+/(\d+)/\d+')
# Diese Zeilen bleiben auch aus der Mitte einer langen Sitzung: Pausen und die halbe Minute danach (sound_picture.rs), Bildschirme und Fenster (Bruecke), Wechsel im Menue
# und mit F7, wann jemand ans Steuer kam oder davon weg (seat.rs), jedes Foto des Fotomodus und was das Spiel danach noch dazu rief (display.rs), woran es lag, dass die Bilder auf einmal langsam waren, und einmal je Minute, wem der Speicher gehoert.
# Und woher das Spiel nimmt, was fern im Dunst steht, eine Zeile je Bildgroesse (air_whole.rs)
BLEIBT, BLEIBT_HOECHSTENS = (b'sound and picture: ', b'[winmac-screen]', menue.ANFANG, menue.ICH, b' seat: ', b' photo: ', b'area="capture"', langsam.ANFANG, b'winmac_ton strom=', b' ENDE\n',
                              speicher.POSTEN, speicher.ZIELE, b'air_whole'), 4*2**20
# Und alles zu jedem Aussetzer, mit einem Platz fuer sich: welcher Auftrag, wo die Karte darin stand, ob es weiterging, ob eine neue Schlange kam und was nachgeholt wurde. Einer braucht rund 3 kB.
# Dazu jeder Unsinn als Gruppenzahl (group-check.h): Ohne die Pruefung der Bruecke waere er einer geworden
AUSSETZER, AUSSETZER_HOECHSTENS = (b'[winmac-hang]', b'[winmac-garbage]', b'[winmac-m4-slow-cb]', b'[slow-cb', b'failed: code', b'a Metal 4 GPU error', b'winmac_metal: WEITER: ', b'WINMAC_M4_NEW_QUEUE: macOS ',
                                   b'WINMAC_M4_ERHOLUNG'), 2*2**20
ENDE_LANG = 24*2**20    # Bytes Text, die vom Ende einer langen Sitzung bleiben: So ist ihr Log nicht groesser als vorher, als die Mitte ganz fehlte

# Die Tabelle, mit der die Bruecke mehrere Arten vergleicht, Strahlen zu verfolgen (tools/metal/bridge/ray-start.h, tr_table)
VERGLEICH = re.compile(rb'\[winmac-trial\] (?:table \d+ \(([^)]*)\):|(table \d+ ends)|  ([a-z0-9+]+): dropouts (\d+) \((\d+) without an error\) in (\d+\.\d+) s and (\d+) pictures; '
                       rb'in the first second of its turns (\d+) \((\d+)\) in (\d+\.\d+) s and (\d+) pictures \|(.*))')


class Vergleich:
    """Behaelt die letzte Tabelle, die ganz ist. Endet das Spiel mitten in einer, gilt die davor"""

    def __init__(self):
        self.offen, self.letzte = None, {}

    def zeile(self, z):
        m = VERGLEICH.search(z)
        if not m:
            return
        if m[1] is not None:
            self.offen = dict(when=m[1].decode('ascii', 'replace'), ways=[])
        elif self.offen and m[2]:
            self.letzte, self.offen = self.offen, None
        elif self.offen:
            zahlen = lambda a, b, c, d: dict(dropouts=int(a), without_error=int(b), seconds=float(c), pictures=int(d))
            self.offen['ways'].append(dict(way=m[3].decode(), **zahlen(*m.groups()[3:7]), first_seconds=zahlen(*m.groups()[7:11]), out=m[12].rstrip().endswith(b'| out')))


class Auftraege:
    """Rechnet aus den GPUCLOCK-Zeilen je Bild: Abstand zum vorigen, wie lange die Grafikkarte dabei gerechnet und wie lange sie
    auf neue Arbeit gewartet hat. Die Zeilen kommen fast in der Reihenfolge ihres Endes, darum rechnet es drei Bilder verzoegert.
    Ein Bild ist nur ein echtes (p). Erzeugte (g, Frame generation) zaehlt es daneben, ihre Rechenzeit gehoert zum naechsten echten. MetalFX' Hochrechnen (mfx) ist Arbeit wie jede
    andere, zaehlt aber nicht zu den Auftraegen eines Bildes: An ihrer Zahl haengt, was die Welt ist und was ein Menue (wache.WELT). Protokolle bis 2026-12-28-6 haben keine Zeile
    davon, dort sieht die Karte mit MetalFX etwas weniger beschaeftigt aus, als sie war."""

    def __init__(self):
        self.offen, self.enden, self.bilder, self.erzeugt = [], collections.deque(), [], []
        self.erste, self.letzte = {}, collections.deque(maxlen=5000)
        self.vorher, self.luecken = None, []        # Luecken: [letztes Bild davor, erstes danach]
        self.fehler, self.gruende = 0, collections.Counter()        # Auftraege, die die Grafikkarte mit einem Fehler beendet hat, und warum
        self.aus_der_mitte = ()         # (von, bis): Diese Bilder kennt nur `gerafft`
        self.fenster = []       # (von, bis, so oft wartete die Karte in dieser Zeit auf das Fenster), eine je Zeile mit ZWISCHEN

    def zwischen(self, z):
        m = WARTETE.search(z)
        if m and self.vorher:
            von = self.vorher-6*10**9
            self.fenster.append((max(von, self.fenster[-1][1]) if self.fenster else von, self.vorher, min(int(m[2]), int(m[1])+int(m[3] or 0))))

    def zeile(self, z):
        if z.startswith(ZWISCHEN):
            self.zwischen(z)
            return
        w = z.split()
        if len(w) == 7 and w[1] == b'mfx':
            with contextlib.suppress(ValueError):
                bild, gab, an, aus = map(int, w[2:6])
                if 0 < an <= aus:
                    self.letzte.append(('mfx', bild, gab, an, aus, 1))
                    self.offen.append((an, aus))
            return
        if len(w) not in (8, 9):        # 9: Hinter der 0 eines Fehlers steht noch der Grund (0: nicht gesagt)
            return
        art = w[1]
        try:
            bild, gab, an, aus, gut, grund = map(int, [*w[2:6], *w[7:], 0][:6])
        except ValueError:
            return
        if not gut:
            self.fehler += 1
            if grund:
                self.gruende[GRUND.get(grund, 'reason %d' % grund)] += 1
        if aus < an or not an:
            return
        self.letzte.append((art.decode(), bild, gab, an, aus, gut))
        self.offen.append((an, aus))
        e = self.erste.setdefault(bild, [gab, an, 0])
        e[0], e[1], e[2] = min(e[0], gab), min(e[1], an), e[2]+1
        if not gut:
            return              # die Karte war damit beschaeftigt, aber zu sehen war davon nichts: kein Zwischenbild und kein Bild
        if art == b'g':
            self.erzeugt.append(aus)
        if art == b'p':
            self.enden.append((bild, aus))
            if len(self.enden) > 3:
                self.rechnen(*self.enden.popleft())

    def gerafft(self, z):
        """Eine Zeile aus der Mitte einer langen Sitzung (mitte.py): ein Bild, das waehrend des Spiels schon gerechnet wurde, oder der Stand, mit dem es dahinter weitergeht"""
        with contextlib.suppress(ValueError):
            if z.startswith(mitte.STAND):
                self.offen, self.erste, self.erzeugt, self.vorher = [], {}, [], int(z.split()[1]) or None
                self.enden.clear()
                return
            bild, ende, weite, voll, warten, menge, dazu, _ = map(int, z.split()[1:])
            self.bilder.append((bild, ende, weite/1e6, voll/1e6, (weite-voll)/1e6, warten/1e6, menge, dazu))
            self.vorher = ende
            self.aus_der_mitte = (self.aus_der_mitte or (len(self.bilder)-1,))[0], len(self.bilder)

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


def uhr(z):
    """Wann unser Programm diese Zeile schrieb, in ms"""
    m = UHR.match(FARBE.sub(b'', z))
    return dt.datetime.fromisoformat(m[1].decode()+'+00:00').timestamp()*1e3 if m else None


def ursache(ms, gpu, hoch, neu, uebersetzt, gewartet=0.):
    """Warum ein Bild lange brauchte, nach dem, was unser Programm dazu schreibt. `uebersetzt`: So viele Shader wurden in diesem Bild fertig, `gewartet`: So lange stand davor ein
    Faden des Spiels still, weil eine Pipeline fehlte. Das zaehlt nur, wo sonst nichts zu sehen ist, und wie beim Laden erst ab drei Zehnteln des Bildes."""
    if uebersetzt:
        return 'new shader'
    if neu:
        return 'new pipeline'
    if hoch >= ms*.3:
        return 'loading'
    if gpu >= ms*.7:
        return 'graphics chip'
    return 'waiting for a pipeline' if gewartet >= ms*.3 else 'processor or loading'


def protokoll_lesen(quelle, ziel, sauber, grenze):
    """Ein Durchgang durch das Protokoll. Schreibt es gesaeubert und ohne die Messzeilen nach `ziel`; Rueckgabe: was drin stand.
    `grenze`: (Anfang, Ende) in Bytes, die vom Text bleiben, wenn er laenger ist."""
    a, zeiten, vergleich, hitch, meldungen, ton = Auftraege(), zeittafel.Sammler(), Vergleich(), {}, collections.Counter(), tonausgabe.Mischer()
    kurz = {}       # Meldung ohne ihre Zahlen -> wie sie im Paket steht. Gesaeubert, bevor sie gekuerzt wird: Ein halber Pfad waere keiner mehr
    gewartet = {}   # Bild, in dem es begann -> (wie oft auf eine Pipeline gewartet wurde, das laengste Mal in ms, wie oft sie danach noch fehlte)
    still = collections.defaultdict(list)       # und jedes Mal: wann es zu Ende war, und wie lange
    neu, uebersetzt, geraet, fuenfer, fehlt = 0, [], 0., [], 0.       # uebersetzt: wann jeder Shader fertig war, der nicht aus dem Speicher kam
    karte, schirm, umgestellt, traege, erste, zuletzt = verloren.Verloren(), schirme.Schirme(), menue.Menue(), langsam.Langsam(), None, b''       # die Zeilen der Bruecke und des Menues haben keine Uhrzeit: Es gilt die der letzten Zeile unseres Programms davor
    klang, wuchs = tonausgabe.Tonausgabe(), speicher.Speicher()
    text, laenge, schwanz, bleibt, gross, ausgelassen, ab, hinten = [], 0, collections.deque(), [], [0, 0], 0, None, grenze[1]
    with quelle.open('rb') as h, ziel.open('w', encoding='utf-8') as aus:
        def seit(z):            # s seit der ersten Zeile mit einer Uhrzeit
            jetzt = uhr(z)
            return (jetzt-erste)/1e3 if jetzt and erste else None

        def schreiben(stueck):
            aus.write(sauber(FARBE.sub(b'', b''.join(stueck)).decode('utf-8', 'replace')))
        for z in h:
            if z.startswith(b'GPUCLOCK '):
                a.zeile(z)
                continue
            if z.startswith((mitte.BILD, mitte.STAND)):
                a.gerafft(z)
                hinten = min(hinten, ENDE_LANG)
                continue
            if z.startswith(b'GPUTIME '):
                zeiten.zeile(z)
                continue
            if z.startswith(ZWISCHEN):
                a.zwischen(z)
            if z.startswith(rohlog.LUECKEN):
                a.luecke()
                zeiten.luecke()
                fehlt += float(z.split(b']', 1)[1].split()[0])
            if z[:2] == b'20' or z[:1] == b'\x1b':
                zuletzt = z
                erste = erste or uhr(z)
            if ab is None and b'frame interval raised' in z:
                ab = max([*a.erste, *(b[0] for b in a.bilder[-1:])], default=0)+1        # das erste Bild mit der anderen Grenze
            if b'[winmac-trial]' in z:
                vergleich.zeile(z)
            elif b'[winmac-hang]' in z or b'[winmac-m4-slow-cb]' in z:
                s = seit(zuletzt)
                karte.zeile(z, None if s is None else int(s/60), umgestellt.eben(s))
            elif langsam.ANFANG in z:
                s = seit(zuletzt)
                traege.zeile(z, None if s is None else int(s/60), umgestellt.eben(s))
            elif z.startswith((menue.ANFANG, menue.ICH)):
                umgestellt.zeile(z, seit(zuletzt))
            elif b'[winmac-screen]' in z:
                schirm.zeile(z)
            elif b'metal hitch' in z:
                m = HITCH.search(FARBE.sub(b'', z))
                if m:
                    ms, _, gab, gpu, hoch = map(int, m.groups()[1:6])
                    neu = sum(map(int, m[7].split(b',')))
                    hitch[int(m[1])] = ms, gpu, hoch, neu, uhr(z)
            elif b'waited for a pipeline' in z:
                m, bis = GEWARTET.search(FARBE.sub(b'', z)), uhr(z)
                if m:           # ohne Nummer gehoert es zu keinem Bild
                    oft, laengste, offen = gewartet.get(int(m[1]), (0, 0., 0))
                    gewartet[int(m[1])] = oft+1, max(laengste, float(m[2])), offen+(m[3] == b'false')
                    if bis:
                        still[int(m[1])].append((bis, float(m[2])))
            elif b'metal frame summary' in z:
                m = FUENFER.search(FARBE.sub(b'', z))
                if m and int(m[1]) > wache.GELADEN:
                    fuenfer.append(float(m[2]))
            elif b'shader translated' in z:
                if UEBERSETZT.search(FARBE.sub(b'', z)):
                    uebersetzt.append(uhr(z) or 0.)
            elif b'memory at periodic' in z:
                m = GERAET.search(z)
                geraet = max(geraet, float(m[1])) if m else geraet
            elif z.startswith(speicher.ANFANG):
                s = seit(zuletzt)
                wuchs.zeile(z, None if s is None else int(s/60))
            elif b'audio watch:' in z:
                m = TON.search(FARBE.sub(b'', z))
                if m and len(a.bilder) > wache.GELADEN:
                    ton.zeile(int(m[1]), float(m[2]), int(m[3]))
            elif tonausgabe.TREIBER in z or tonausgabe.BILD in z:
                klang.zeile(z, uhr(zuletzt))
            m = ZEIT.match(FARBE.sub(b'', z)) if b'WARN' in z or b'ERROR' in z else None
            if m:
                n = m[1].decode(), ZAHL.sub('#', m[2].decode('utf-8', 'replace'))
                if n not in kurz:
                    kurz[n] = n[0]+' '+ZAHL.sub('#', sauber(m[2].decode('utf-8', 'replace')))[:160]
                meldungen[kurz[n]] += 1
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
                while ausgelassen > hinten and len(schwanz) > 1:
                    alt = schwanz.popleft()
                    ausgelassen -= len(alt)
                    for nr, (namen, platz) in enumerate(((AUSSETZER, AUSSETZER_HOECHSTENS), (BLEIBT, BLEIBT_HOECHSTENS))):
                        if any(b in alt for b in namen):
                            if gross[nr] < platz:
                                bleibt.append(alt)
                                gross[nr] += len(alt)
                            break
        schreiben(text)
        weg = laenge-min(laenge, grenze[0])-ausgelassen-sum(gross)
        if weg > 1000:
            aus.write('\n[... %.1f MB left out here ...]\n' % (weg/1e6))
        schreiben(bleibt)
        schwanz = list(schwanz)
        for i in range(0, len(schwanz), 4096):
            schreiben(schwanz[i:i+4096])
    # Erst jetzt, denn die Zeile vom Warten steht vor oder nach der vom Ruckler. Aufgehalten hat es das Bild, das danach als naechstes kam, und das sagt die Uhr. Die Nummer in
    # seiner Zeile ist die, als es begann: Manchmal war das noch ein Bild davor, und manchmal rechnete das Spiel anderswo schon am naechsten
    def hielt_auf(b, ms, bis):
        return max((dauer for n in (b-1, b, b+1) for ende, dauer in still.get(n, ()) if bis and bis-ms < ende <= bis), default=0.)
    uebersetzt.sort()       # mehrere Faeden schreiben ihre Zeilen
    im_bild = lambda ms, bis: bisect_right(uebersetzt, bis)-bisect_right(uebersetzt, bis-ms) if bis else 0
    minuten = collections.Counter(int((t-erste)/6e4)+1 for t in uebersetzt if t and erste).most_common(1)
    hitch = {b: (ms, gpu, ursache(ms, gpu, hoch, neu, im_bild(ms, bis), hielt_auf(b, ms, bis)), neu) for b, (ms, gpu, hoch, neu, bis) in hitch.items()}
    return dict(bilder=a.schluss(), letzte=list(a.letzte), hitch=hitch, gewartet=gewartet, meldungen=meldungen, aus_der_mitte=a.aus_der_mitte, ton=ton.ergebnis(), geraet_GB=geraet, fuenfer=fuenfer, luecken=a.luecken, fenster=a.fenster, fehlt_MB=fehlt,
                fehler=a.fehler, gruende=a.gruende, schneller_ab=ab, zeiten=zeiten, vergleich=vergleich.letzte, verloren=karte.ergebnis(), strahlen=karte.strahlen,
                schirme=schirm.ergebnis(uhr(zuletzt)), menue=umgestellt.wechsel[-40:], langsam=traege.mal, klang=klang.ergebnis(), tempo=klang.tempo(), speicher=wuchs.ergebnis(),
                shader=dict(translated=len(uebersetzt), minute=minuten[0][0], most=minuten[0][1]) if minuten else dict(translated=0))


def tafel(p):
    """Was neben dem Spiel aufgezeichnet wurde (monitor.py). Ging der Mac mitten darin aus, ist die letzte Zeile manchmal nur halb da: Dann fehlt sie und nicht das ganze
    Protokoll, denn gerade dann braucht man es."""
    try:
        with p.open(encoding='utf-8', errors='replace') as h:
            return list(csv.DictReader((z for z in h if z.endswith('\n') and '\0' not in z), delimiter='\t'))
    except OSError:
        return []


def takte(run):
    """Takt der Grafikkarte, ab der Stufe Medium jede Sekunde einmal: (Zeit in ns, MHz)."""
    return [(int(z['monotonic_ns']), float(z['gpu_mhz'])) for z in tafel(run/'takt.tsv') if z.get('gpu_mhz') not in (None, '', '-1')]


def hitze(run):
    """Wie heiss der Mac macOS ist, in jeder Stufe jede Sekunde einmal: (Zeit in ns, Stufe)."""
    return [(int(z['monotonic_ns']), int(z['thermal'])) for z in tafel(run/'ram.tsv') if z.get('thermal', '').isdigit()]


def tabelle(kopf, zeilen):
    aus = io.StringIO()
    s = csv.writer(aus, lineterminator='\n')
    s.writerow(kopf)
    s.writerows(zeilen)
    return aus.getvalue()


def sekunden(run, bilder, anfang, luecken=()):
    """Je Sekunde eine Zeile: Bildrate, Karte, CPU, Speicher, Takt. Wo das Protokoll fehlt, bleiben die Bilder leer statt 0. Hinten steht, was seit der Zeile davor in den Speicher
    zurueckkam: Seiten des Spiels von der Platte, und auf dem ganzen Mac ausgepackt und aus der Auslagerung geholt. Daran sieht man, ob ein Ruckler vom Speicher kam"""
    zahl = lambda z, n, teiler=1, stellen=2: round(float(z[n])/teiler, stellen) if z.get(n) not in (None, '', '-1', '-1.000000') else ''
    takt, aus, i, j, vorher, davor = tafel(run/'takt.tsv'), [], 0, 0, None, {}
    mehr = lambda z, n, teiler: round(max(int(z[n])-int(davor[n]), 0)/teiler/dauer, 1) if z.get(n) and davor.get(n) else ''        # die Zaehler laufen seit dem Start des Spiels oder des Macs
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
                    round(sum(b[7] for b in hier)/dauer, 1) if da else '',
                    mehr(z, 'pageins', 1), mehr(z, 'decompressed_B', 2**20), mehr(z, 'swapin_B', 2**20)])
        davor = z
    return aus


SEKUNDEN = ('t_s fps worst_ms gpu_busy_pct memory_GB swap_GB compressed_GB pressure thermal game_cores other_cores cpu_busy_pct '
            'game_cpu_mhz game_fast_core_pct game_cpu_W gpu_mhz gpu_active_pct gpu_W generated_fps game_page_ins decompressed_MB swapped_in_MB').split()
BILDER = 'frame t_s interval_ms gpu_busy_ms gpu_idle_ms queue_ms buffers cause generated pipeline_wait_ms pipeline_waits_open'.split()


def kennzahlen(bilder, fuenfer=(), ziel=30, ab=None, fenster=()):
    """Aus allen Bildern der Welt, sobald sie geladen ist. Menues zaehlen nicht (bericht.in_der_welt), wie lange sie offen waren, steht daneben. Das Original
    schreibt keine Zeile je Bild, dort bleibt nur das Mittel seiner eigenen Fuenf-Sekunden-Zeilen."""
    alle = bilder[wache.GELADEN:]
    if not alle and len(fuenfer) >= 6:
        return dict(seconds=5*len(fuenfer), average_fps=round(sum(fuenfer)/len(fuenfer), 2), from_5s_averages=True)
    b = bericht.in_der_welt(bilder[wache.GELADEN-1:])
    return dict(werte(b, ziel, ab, fenster), menu_seconds=round((sum(x[2] for x in alle)-sum(x[2] for x in b))/1000)) if len(b) >= 300 else {}


GRENZE = '%d FPS limit'
GRENZE_SPIEL, GRENZE_SCHIRM, GRENZE_ZWISCHEN = GRENZE % 30, 'the screen', 'the screen, with frame generation'
SCHNELLER_AB = 3600     # spaetestens ab diesem Bild gilt die andere Grenze, vorher bleibt es auch in der Welt bei 30 (frame.rs, pace; metal/memory.rs, COLD_REAP_END_FRAME)


def gewartet_aufs_fenster(b, fenster):
    """Wartete die Karte bei mindestens der Haelfte dieser Bilder auf das Fenster? Nur mit Zwischenbildern, sonst sagt es niemand. Auf einem M6 mit einem Bildschirm von 60 Hz waren es
    97 von 100, in 18 anderen Logs mit Zwischenbildern hoechstens 14 (28.12.2026)."""
    enden = [x[1] for x in b]
    return 2*sum(min(n, bisect_right(enden, bis)-bisect_right(enden, von)) for von, bis, n in fenster) >= len(b)


def bremse(b, ziel=30, ab=None, fenster=()):
    """Was bei diesen Bildern gebremst hat. Das Spiel verlangt selbst hoechstens 30 Bilder je Sekunde, im Starter laesst sich eine andere Grenze waehlen (`ziel`,
    None = keine). Wer sie alle macht, den bremst nichts anderes, auch wenn die Karte fast voll ist. Ohne Grenze ist beim Bildschirm Schluss, bei 60 oder 120. Und mit
    Zwischenbildern kann er schon weit darunter bremsen (`fenster`: Auftraege.fenster). Wo das Protokoll davon nichts sagt, bleiben Karte und Prozessor: die Karte, wenn sie
    im Mittel oder ueber mehr als die halbe Zeit fast voll war. Lange Bilder, in denen sie nichts zu tun bekam (Nachladen, ein verdecktes Fenster), druecken das Mittel, und dann hiess
    es "processor", obwohl sie sonst fast immer rechnete."""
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
    voll = last >= 88 or 2*sum(x[2] for x in b if x[3] >= .88*x[2]) > sum(ms)
    return 'graphics chip' if voll else GRENZE_ZWISCHEN if gewartet_aufs_fenster(b, fenster) else 'processor'


MENUE_S = 10        # von hier an steht im Text, wie lange Menues und Ladebilder zu sehen waren


def werte(b, ziel=30, ab=None, fenster=()):
    """Bildrate, Bildabstaende und Auslastung aus genau diesen Bildern. `ziel`: die eingestellte Grenze (bericht.ziel), `fenster`: Auftraege.fenster."""
    ms = sorted(x[2] for x in b)
    summe, voll = sum(ms), sum(x[3] for x in b)
    stelle = lambda anteil: ms[int((len(ms)-1)*anteil)]
    langsam = ms[-max(len(ms)//100, 1):]
    fps, last = 1000*len(b)/summe, 100*voll/summe
    dazu = sum(x[7] for x in b)
    return dict(dict(generated_frames=dazu, generated_fps=round(1000*dazu/summe, 2)) if dazu else {}, frames=len(b), seconds=round(summe/1000), average_fps=round(fps, 2), slowest_1pct_fps=round(1000*len(langsam)/sum(langsam), 2),
                median_ms=round(stelle(.5), 1), p95_ms=round(stelle(.95), 1), p99_ms=round(stelle(.99), 1), worst_ms=round(ms[-1], 1), over_100_ms=sum(x > 100 for x in ms),
                gpu_busy_pct=round(last, 1), limited_by=bremse(b, ziel, ab, fenster))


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
    return dict(name=o.zeigen('version', name), commit=str(z.get('commit', ''))[:19], built=str(z.get('gebaut', '')), update=str(z.get('update', ''))[:14])


def fassungen(orte, name):
    """Programm und Starter, wie sie beim Start waren: Manches Log wird erst nach einem Update gepackt. Der Commit des Starters ist '', wenn ihn niemand kennt. In einem ZIP
    von GitHub steht er in einer Datei (update.py, ARCHIV)"""
    commit = ''
    with contextlib.suppress(OSError, ValueError, sp.SubprocessError):
        commit = (sp.run(['/usr/bin/git', '--no-optional-locks', '-C', str(privat.REPO), 'rev-parse', '--short=12', 'HEAD'], env=SYSENV, capture_output=True, text=True, timeout=5).stdout.strip()
                  if (privat.REPO/'.git').exists() else (privat.REPO/'tools/update/archiv.txt').read_text(encoding='utf-8')[:12])
    return dict(programm=fassung_text(orte, name), starter=dict(commit=commit if re.fullmatch('[0-9a-f]{12,40}', commit) else '', update=dieses_update()), fenster=quelle.vom_fenster(os.environ), fenster_warum=quelle.warum(os.environ))


def verschieden(programm, starter):
    """Ein Satz, wenn Programm und Starter nicht aus demselben Commit sind. Eigene Aenderungen daran zaehlen nicht, und ist einer unbekannt, sagt es nichts"""
    p, s = (str(x.get('commit') or '').split('-')[0] for x in (programm, starter))
    if not p or not s or p.startswith(s) or s.startswith(p):
        return ''
    p, s = nummer(programm.get('update')), nummer(starter.get('update'))
    return 'The launcher is %s, so %s.' % (('older than the program', 'it may have set wrong switches') if p and s and s < p else
                                           ('newer than the program', 'some settings may do nothing') if p and s and p < s else
                                           ('from another version than the program', 'its switches may not fit'))


def zusammenfassung(run, orte, d, notiz):
    start, end = (json.loads((run/n).read_text(encoding='utf-8')) if (run/n).is_file() else {} for n in ('Start.json', 'Ende.json'))
    wahl = {**o.STANDARD, 'hdr': 'off', **(start.get('wahl') or {})}        # der Ordner kann von einer Fassung sein, die noch nicht jede Option kannte
    g, w = start.get('geraet') or {}, end.get('wache') or {}
    angaben, p = start.get('angaben') or {}, end.get('protokoll') or {}
    ram = tafel(run/'ram.tsv')
    gross = lambda n: round(max((float(z[n]) for z in ram), default=0)/2**30, 2)
    dazu = round(gross('swap_B')-float(ram[0]['swap_B'])/2**30, 2) if ram else 0        # so viel lagerte der Mac waehrend des Spiels mehr aus als an seinem Anfang
    code, bench = end.get('game_exit'), start.get('benchmark')
    strecke = bericht.strecke(d['bilder']) if bench else []         # im eingebauten Benchmark zaehlen nur diese Bilder
    wie = ('hang' if w.get('haenger') else 'benchmark finished' if strecke and (end.get('abbruch') or code == 0) else
           'stopped by you' if end.get('abbruch') else 'normal' if code == 0 else 'still running or lost' if code is None else
           'quit from outside' if code in wache.VON_AUSSEN else 'error')
    e = json.loads((run/'env.json').read_text(encoding='utf-8')) if (run/'env.json').is_file() else {}
    schalter = {k: v if k != 'WINMAC_SHADER_REPLACE' else '%d programs' % (v.count(',')+1) for k, v in sorted(e.items())
                if k.startswith(('WINMAC_', 'MTL_', 'WINE', 'SDL_', 'ROSETTA'))}
    zaehlt = lambda bild: strecke[0][0] <= bild <= strecke[-1][0] if strecke else bild > wache.GELADEN
    f = start.get('fassungen') or {}
    programm, starter = f.get('programm') or fassung_text(orte, wahl['version']), f.get('starter') or {}
    welt = bericht.in_der_welt(d['bilder'][wache.GELADEN-1:])
    stockt, geruckelt = ruckler.zaehlen(((x[0], x[2]) for x in welt), ((bild, x[0], x[2]) for bild, x in d['hitch'].items()), zaehlt)
    schlimmste = sorted(((ms, bild, d['hitch'][bild][1], warum, d['hitch'][bild][3], ab) for bild, ms, warum, ab in geruckelt), reverse=True)[:20]
    ziel = 30 if (end.get('belege') or {}).get('frame_rate') is False else bericht.ziel(wahl)       # eine Grenze, die nie stieg, hat nichts gebremst
    fenster = d.get('fenster') or ()
    messung = bericht.zaehlen(strecke, takte(run), ziel, fenster) if strecke else {} if bench else bericht.messen(d['bilder'], takte(run), ziel, fenster)
    return dict(
        format=FORMAT, app='HybridMac', deleted_after_h=None if strecke else STUNDEN, note=notiz, level=wahl['log_level'] if wahl['log'] == 'on' else 'off',
        version=programm, launcher=dict(starter, note=verschieden(programm, starter) if wahl['version'] != 'original' else '', window=f.get('fenster') or '', window_why=f.get('fenster_warum') or ''), started_utc=start.get('start_utc', ''), ended_utc=end.get('exit_utc', ''), awake_s=wach_s(start, end),
        ended=wie, exit_code=code, held_by_macos=bool(end.get('haelt_fest')), hang=w.get('haenger') or '',
        mac=dict(chip=g.get('chip'), model=g.get('modell_kurz') or g.get('modell'), model_id=g.get('modell_id') or '', gpu_cores=g.get('gpu_kerne'), cpu_cores=g.get('cpu_kerne'),
                 memory_GB=g.get('ram_gib'), macos=g.get('macos'), build=g.get('build'), gpu_family=g.get('familie')),
        profile=profile.name(profile.profil_von(wahl)), settings={n: x for n, x in wahl.items() if o.gibt_es(n, g.get('familie'))}, rendered=p.get('innen') or angaben.get('innen'),
        output=p.get('ausgabe') or angaben.get('ausgabe'), scaled_to=p.get('skaliert') or angaben.get('skaliert'), shape_left_out=p.get('format_weg') or '', upscaler=p.get('skalierer', ''), upscaler_way=p.get('skalierer_weg', ''), screens=d.get('schirme') or {}, menu_changes=d.get('menue') or [], fsr4_measured=str(angaben.get('fsr4_gemessen') or ''), confirmed_by_log=end.get('belege') or {},
        performance=werte(strecke, ziel, None, fenster) if strecke else kennzahlen(d['bilder'], d['fuenfer'], ziel, d.get('schneller_ab'), fenster), benchmark=messung,
        benchmark_run=dict(bench, finished=bool(strecke), front_pct=(end.get('benchmark') or {}).get('vorn_pct')) if bench else {},
        frames_only_counted=nur_gezaehlt(d), gpu_errors=d['fehler'], gpu_error_reasons=dict(d['gruende'].most_common()), lost_orders=d.get('verloren') or [], left_out_MB=round(d['fehlt_MB'], 1), slowed_down=end.get('gebremst') or {},
        stutters=dict(stockt, worst=[dict(zip(('ms', 'frame', 'gpu_ms', 'cause', 'new_pipelines', 'over_ms'), x)) for x in schlimmste],
                      pipeline_waits=warten([x for b, x in d['gewartet'].items() if zaehlt(b)], schalter.get('WINMAC_PIPELINE_WAITS', '')))
        if wahl['log'] == 'on' and wahl['log_level'] != 'low' and (d['bilder'] or d['hitch']) else {},      # das Original nennt keins von beiden: Dann weiss es niemand
        suddenly_slow=d.get('langsam') or [] if wahl['log'] == 'on' else [], shaders=d.get('shader') or {} if wahl['log'] == 'on' else {}, audio=d['ton'] if wahl['log'] == 'on' and wahl['log_level'] != 'low' else {},
        sound=d.get('klang') or {} if wahl['log'] == 'on' else {}, game_clock=d.get('tempo') or {} if wahl['log'] == 'on' else {},
        memory=dict(peak_GB=gross('peak_B'), swap_GB=gross('swap_B'), swap_delta_GB=dazu, device_GB=d['geraet_GB'], growth=d.get('speicher') or {} if wahl['log'] == 'on' else {},
                    seconds_under_pressure=sum(z['pressure'] not in ('1', '-1') for z in ram), short=speicher.knapp(ram, welt, g.get('ram_gib') or 0)),
        thermal_max=max((int(z['thermal']) for z in ram), default=0), power=dict(start=start.get('strom') or {}, end=end.get('strom') or {}),
        other_programs=ohne_namen(start.get('fremdlast')), chip_shared=mitrechner.ergebnis(tafel(run/'karte.tsv'), start.get('monotonic_ns') or 0),
        earlier=bisher(run, orte), guard=dict(confirmed=bool(p.get('schutz')), longest_gap_s=w.get('laengste_pause_s'), finished_buffers=w.get('auftraege'), dropouts_survived=w.get('weiter', 0), restarts=neustarts(start, end), without_rays=bool(w.get('ohne_strahlen')), new_queues=w.get('schlangen') or {}, at_the_end=bool(w.get('zuletzt')),
                   step=angaben.get('vorsicht'), trial=angaben.get('versuch') or '', **d.get('strahlen') or {}), set_by_hand=angaben.get('gesetzt') or {}, own_keys=angaben.get('tasten') or 0, own_controller=angaben.get('pad') or '',
        trial_result=d.get('vergleich') or {}, went_on=p.get('fallen', 0), given_twice=p.get('zweimal') or {}, graphics_memory_full=bool(p.get('karte_voll')), files=p.get('dateien') or {},
        messages=[dict(count=n, text=t) for t, n in d['meldungen'].most_common(40)], switches=schalter)


def nur_gezaehlt(d):
    """Welcher Teil einer langen Sitzung in jeder Zahl steckt, aber nicht in frames.csv (mitte.py): {frames, from_min, to_min} seit dem ersten Bild, {} = keiner"""
    von, bis = d.get('aus_der_mitte') or (0, 0)
    b = d['bilder']
    return dict(frames=bis-von, from_min=round((b[von][1]-b[0][1])/6e10), to_min=round((b[bis-1][1]-b[0][1])/6e10)) if bis > von else {}


def bisher(run, orte):
    """Wie die Sitzungen davor ausgingen, je Version, die neueste zuerst. Seit welchem Update etwas geschieht und zum wievielten Mal, mussten wir in fast jedem Issue erst fragen, und dann
    waren die Logs von davor oft schon geloescht (STUNDEN). Gezaehlt wird nur, was noch daliegt, und wann jemand spielte, steht nicht dabei."""
    je = {}
    for p in alle(orte):
        with contextlib.suppress(Exception):        # ein halbes Log oder eines, das gerade ein anderer Starter loescht
            s = lesen(p)[0]
            if wann(p) >= run.name[:15] or (s.get('benchmark_run') or {}).get('finished'):
                continue
            v = s['version']
            x = je.setdefault((v['name'], v.get('update') or v.get('commit')), dict(version=' '.join(t for t in (v['name'], v.get('update') or v.get('commit')) if t),
                                                                                    sessions=0, seconds=0, hangs=0, errors=0, unknown=0, dropouts=0))
            for k, n in (('sessions', 1), ('seconds', dauer_s(s)), ('hangs', s['ended'] == 'hang'), ('errors', s['ended'] == 'error'), ('unknown', s['ended'] == 'still running or lost'),
                         ('dropouts', (s.get('guard') or {}).get('dropouts_survived') or 0)):
                x[k] += int(n)
    return list(je.values())


def neustarts(start, end):
    """Wie oft macOS die Grafikkarte waehrend des Spiels neu starten musste (haengt.neustarts), None = nicht bekannt"""
    vorher, nachher = (x.get('karte_neustarts', -1) for x in (start, end))
    return nachher-vorher if 0 <= vorher <= nachher else None


def warten(gewartet, ab):
    """Wie oft das Spiel auf eine Pipeline wartete, von `ab` ms an. Ohne diesen Schalter schreibt das Programm es nicht, dann ist es unbekannt und nicht 0. Mehrere
    Faeden warten oft zugleich, darum gibt es keine Summe der Zeiten. `open`: Danach gab es noch kein Ergebnis, ob sie je kam, steht hier nicht."""
    if not ab.isdigit() or not int(ab):
        return {}
    return dict(from_ms=int(ab), count=sum(x[0] for x in gewartet), frames=len(gewartet), longest_ms=max((x[1] for x in gewartet), default=0.), open=sum(x[2] for x in gewartet))


def ohne_namen(fremdlast):
    """Wie viel andere Programme beim Start rechneten. Wie sie heissen, geht niemanden etwas an."""
    return {k: v for k, v in (fremdlast or {}).items() if k != 'programme'}


def als_text(s):
    """Das Wichtigste fuer Menschen, ganz oben die eigene Notiz."""
    p, m, st = s['performance'], s['mac'], s['stutters']
    z = ['HybridMac session log', '']
    if s['note']:
        z += ['What happened: '+s['note'], '']
    dauer = p.get('seconds')
    z += ['Mac        %s, %s GPU cores, %s GB, macOS %s (%s)' % (m['chip'], m['gpu_cores'], m['memory_GB'], m['macos'], m['model'] or 'model unknown'),
          *bericht.fassungs_zeilen(s),
          'Profile    '+s['profile'],
          *('Benchmark  %s, %s' % (bericht.KONSOLE[b['profile']], 'finished' if b['finished'] else 'not finished, so there is no result')
            for b in [s.get('benchmark_run')] if b),
          'Started    %s UTC' % s['started_utc'][:19].replace('T', ' '), 'Ended      %s%s%s' % (
              s['ended'], '' if s['exit_code'] in (0, None) or s['ended'] == 'benchmark finished' else ' (code %s)' % s['exit_code'],
              ', but macOS held on to its process' if s.get('held_by_macos') else '')]
    if s['hang']:
        z.append('Hang       '+bericht.auf_englisch(s['hang']))
    if s['guard'].get('dropouts_survived'):
        z.append('Dropouts   %d of the graphics chip, %s%s' % (
            s['guard']['dropouts_survived'], 'the last one right before the game was quit' if s['guard'].get('at_the_end') else 'the game went on', ', from one on without ray tracing' if s['guard'].get('without_rays') else ''))
    if s.get('went_on'):
        z.append('Went on    after %d error%s of the game itself that would have ended it (WINMAC_TRAP_RETURNS)' % (s['went_on'], 's'*(s['went_on'] != 1)))
    z += zweimal.zeilen(s.get('given_twice'))
    z += ['Queues     '+x for x in [bericht.schlangen_text(s)] if x]
    z += ['GPU errors '+x for x in [bericht.fehler_text(s)] if x]
    z += ['Full       '+x for x in [karte_voll.text(s)] if x]+lesefehler.zeilen(s.get('files'))
    z += verloren.zeilen(s.get('lost_orders'))
    z += ['Restarts   '+x for x in [bericht.neustarts_text(s)] if x]
    z += ['Earlier    '+x for x in [bericht.bisher_text(s.get('earlier'))] if x]
    vorsicht = umgebung.stufe_text(s['guard'].get('step'), s['switches'])
    if vorsicht:
        z.append('Precaution '+vorsicht)
    if umgebung.mit_hanglog(s['switches']):
        z.append('Hang log   on, it costs '+umgebung.HANGLOG_KOSTET)
    if s.get('hang_files'):
        z.append('Hang files %d in %s, one for each order the graphics chip stood in or lost%s' % (
            s['hang_files']['files'], HAENGER, ', %d more did not fit' % s['hang_files']['left_out'] if s['hang_files']['left_out'] else ''))
    if s.get('speed_log'):
        z.append('Speed log  on, it costs %s; %s' % (umgebung.SPEEDLOG_KOSTET, zeittafel.verweis(s['speed_log'])))
    versuch = umgebung.versuch_text(s['guard'].get('trial'), s['switches'])
    if versuch:
        z.append('On trial   '+versuch)
    z += ['By hand    '+x for x in [gesetzt.text(s.get('set_by_hand'))] if x]
    z += ['Result     '+x for x in bericht.vergleich_text(s)]
    z.append('')
    z += ['  %-20s %s' % x for x in o.zeilen(s['settings'])]
    if s.get('own_keys'):          # wie viele, nicht welche
        z.append('  %-20s %d action%s on other keys' % ('Keys', s['own_keys'], 's'*(s['own_keys'] != 1)))
    if s.get('own_controller'):
        z.append('  %-20s %s' % ('Controller settings', s['own_controller']))
    z += ['  %-20s %s' % ('Changed in the game', x) for x in [menue.text(s.get('menu_changes'))] if x]
    if s['rendered'] and s['output']:
        z.append('  %-20s %s' % ('Picture', bericht.bild_text(s)))
    if s.get('shape_left_out'):
        z.append('  %-20s %s' % ('Stayed 16:9', s['shape_left_out']))
    z += ['  %-20s %s' % x for x in schirme.saetze(s.get('screens'))]
    if s.get('fsr4_measured'):
        z.append('  %-20s %s' % ('FSR 4 on this chip', s['fsr4_measured']))
    z.append('')
    if p.get('from_5s_averages'):
        z.append('Speed after loading: %.1f FPS on average (from its own 5-second lines)' % p['average_fps'])
    elif p:
        wo = 'in the benchmark' if (s.get('benchmark_run') or {}).get('finished') else 'in the game world' if 'menu_seconds' in p else 'after loading'
        z += ['Speed %s (%d min %02d s)' % (wo, *divmod(dauer, 60)),
              '  %.1f FPS on average, the slowest 1 %% at %.1f FPS' % (p['average_fps'], p['slowest_1pct_fps']),
              '  half of all frames within %s ms, 95 %% within %s ms, 99 %% within %s ms, longest %s ms' % (p['median_ms'], p['p95_ms'], p['p99_ms'], p['worst_ms'])+
              (', %d of more than 100 ms' % p['over_100_ms'] if 'over_100_ms' in p else ''),
              '  graphics chip busy %s %%, limited by: %s' % (p['gpu_busy_pct'], p['limited_by']),
              *['  The graphics chip had nothing to do while it waited for the screen. Without frame generation there may be more real frames here.']*(p['limited_by'] == GRENZE_ZWISCHEN),
              *('  '+satz for satz in bericht.andere_grenze(s['settings'])), *['  '+bericht.ANFANG]*((bericht.ziel(s['settings']) or 99) > 30)]
        if p.get('menu_seconds', 0) >= MENUE_S:
            z.append('  Menus and loading screens took %d min %02d s more. They do not count.' % divmod(p['menu_seconds'], 60))
        if p.get('generated_fps'):
            z.append('  These are real frames. Frame generation showed %.1f more per second in between.' % p['generated_fps'])
        z += ['  '+x[0].upper()+x[1:]+'.' for x in [bericht.spieltempo(s)] if x]
    else:
        z.append('Speed: the game did not run long enough in its world. Menus do not count.')
    if s.get('slowed_down'):
        z.append('  Slowed down: from minute %d on the graphics chip needed %.1f times as long for the same work.' % (s['slowed_down']['ab_s']//60+1, s['slowed_down']['mal']))
    z += ['  Suddenly slow: '*(not t.startswith(' '))+'    '*t.startswith(' ')+t.strip() for t in langsam.zeilen(s.get('suddenly_slow'))]
    nur = s.get('frames_only_counted')
    if s.get('left_out_MB'):
        z.append('  A long session: %.0f MB from the middle of its log were left out, so these numbers are %s.' % (s['left_out_MB'], 'without that part' if nur else 'from its beginning and its end'))
    elif nur:
        z.append('  A long session, and all of it counts here. Only frames.csv and game.log are shorter: they leave out most of what was between minute %d and %d.' % (nur['from_min'], nur['to_min']))
    z += ['Shaders: '+x for x in [bericht.shader_text(s.get('shaders'))] if x]
    if st:
        z += ruckler.zeilen(st)
        w = st.get('pipeline_waits') or {}
        if w.get('count'):
            z.append('  Waits for a pipeline of %d ms or more: %d in %d frames, the longest %.1f ms%s' % (
                w['from_ms'], w['count'], w['frames'], w['longest_ms'], '. After %d of them it was still not there' % w['open'] if w['open'] else ''))
    z += ['Audio: '+x for x in [tonausgabe.mischer_text(s['audio'])] if x]
    k = s['memory']
    if k['peak_GB']:
        z += ['Memory: game up to %.1f GB, graphics chip up to %.1f GB, swap up to %.1f GB, %d s under pressure' % (
            k['peak_GB'], k['device_GB'], k['swap_GB'], k['seconds_under_pressure']), 'Heat level of macOS: %d at most (0 = normal)' % s['thermal_max']]
    else:
        z.append('Memory: graphics chip up to %.1f GB. %s' % (k['device_GB'], bericht.nicht_gemessen(s)))
    z += ['Memory of the '+t for t in ['Mac '+speicher.knapp_text(k.get('short'))]*bool(k.get('short'))+['Mac: '+t+passt.gewarnt((s.get('other_programs') or {}).get('memory_warning')) for t in [speicher.halter_text((s.get('other_programs') or {}).get('memory'))] if t]
          + ['game '+t for t in [speicher.text(k.get('growth'))] if t]]
    z += ['Power: '+t for t in [bericht.strom_text(s)] if t]
    if s.get('chip_shared'):
        z.append('Others on the graphics chip: '+(mitrechner.text(s['chip_shared']) or 'nobody with more than %d %% of its time' % mitrechner.AB))
    ohne = [o.NACH_ID[n].titel for n, ok in s['confirmed_by_log'].items() if not ok and n in o.NACH_ID]
    if ohne:
        z.append('Not confirmed by the game\'s log: '+', '.join(ohne))
    if s['messages']:
        z += ['', 'Most frequent warnings and errors']+['  %5d x %s' % (x['count'], x['text']) for x in s['messages'][:12]]
    z += tonausgabe.zeilen(s.get('sound'))
    return '\n'.join(z)+'\n'


def zusammen(s, sauber):
    """Die Zusammenfassung, fuer Programme und fuer Menschen. Was ein Name sein kann, ist in beiden schon heraus"""
    s = sauber.angaben(s)
    return {'summary.txt': als_text(s), 'summary.json': json.dumps(s, ensure_ascii=False, indent=1)+'\n'}


def absturzberichte(run, start, end):
    """Berichte von macOS zu genau diesem Lauf: Grafikfehler (liegen schon im Laufordner) und Abstuerze seiner Wine-Programme."""
    gefunden = sorted(run.glob('gpuEvent*'))
    ab = start.get('monotonic_ns') and (run/'Start.json').stat().st_mtime
    if ab and end.get('game_exit') not in (0, None):
        for p in sorted((Path.home()/'Library/Logs/DiagnosticReports').glob('*.ips')):
            if re.match(r'(?i)wine|winmac', p.name) and ab <= p.stat().st_mtime <= time.time():
                gefunden.append(p)
    return gefunden[:5]


def haenger(run):
    """({Name im Paket: Text}, wie viele nicht mehr hineinpassten). Zuerst die verlorenen Auftraege, der fruehste vorn: Er ist meist der, an dem es lag. Am Ende einer Zeile steht,
    was das Spiel seinem Programm mitgab. Das ist aus dem Spiel, darum kommt nur mit, wie viel es war."""
    da = [p for p in (run/umgebung.HANG).glob('hang-*.txt') if stat.S_ISREG(p.lstat().st_mode)]      # nie ein Link
    texte, frei = {}, HANG_ALLE
    for p in sorted(da, key=lambda p: (b': LOST, error ' not in p.read_bytes(), int(re.sub(r'\D', '', p.name) or 0), p.name)):
        t = MITGABE.sub(lambda m: '%s%d bytes' % (m[1], len(m[2])//2), p.read_text(encoding='utf-8', errors='replace'))
        if len(t) > HANG_JE:
            t = '%s\n(%d characters left out)\n%s' % (t[:HANG_JE*3//4], len(t)-HANG_JE, t[-HANG_JE//4:])
        if len(t) <= frei:
            texte[HAENGER+p.name], frei = t, frei-len(t)
    return texte, len(da)-len(texte)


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
    texte, zu_viele = haenger(run)
    try:
        for grenze in ((10*2**20, 40*2**20), (3*2**20, 9*2**20), (2**20, 2*2**20)):
            d = protokoll_lesen(run/'Spiel.log', text, sauber, grenze)
            s = zusammenfassung(run, orte, d, sauber(notiz.strip()[:2000]))
            if texte:
                s['hang_files'] = dict(files=len(texte), left_out=zu_viele)
            tafel_text = zeittafel.anfuegen(s, d['zeiten'], d['bilder'])
            teile = {**zusammen(s, sauber), 'seconds.csv': tabelle(SEKUNDEN, sekunden(run, d['bilder'], anfang, d['luecken']))}
            if tafel_text:
                teile[zeittafel.DATEI] = tafel_text
            if mehr_als_low:
                teile['chip-shares.csv'] = tabelle(('t_s', 'who', 'pct'), ([round((int(z['monotonic_ns'])-anfang)/1e9, 1), z['who'], z['pct']] for z in tafel(run/'karte.tsv')))
                von, bis = d['aus_der_mitte'] or (0, 0)      # diese stehen in seconds.csv, je Sekunde eine Zeile
                teile['frames.csv'] = tabelle(BILDER, ([b, round((t-anfang)/1e9, 3)]+[round(x, 2) for x in werte]+[menge, d['hitch'].get(b, ('', '', ''))[2], dazu, *d['gewartet'].get(b, ('', '', ''))[1:]]
                                                       for b, t, *werte, menge, dazu in itertools.chain(d['bilder'][:von], d['bilder'][bis:])))
            if wahl['log'] == 'on' and wahl['log_level'] == 'high':
                teile['threads.csv'] = faeden(run)
                teile['buffers.csv'] = tabelle('kind frame submit_s start_s end_s ok'.split(),
                                               ([a, b, *(round((x-anfang)/1e9, 5) for x in (g, an, aus)), ok] for a, b, g, an, aus, ok in d['letzte']))
            for p in absturzberichte(run, start, end):
                teile[BERICHT+re.sub(r'[^\w.-]', '_', p.name)] = p.read_text(encoding='utf-8', errors='replace')[:4*2**20]
            teile.update(texte)
            for name in ('Wache.txt', 'Monitor.log'):
                if (run/name).is_file() and (run/name).stat().st_size:
                    teile[{'Wache.txt': 'guard.txt', 'Monitor.log': 'wine.txt'}[name]] = (run/name).read_text(encoding='utf-8', errors='replace')[-2**20:]
            teile = {n if n in privat.BEKANNT else sauber(n): sauber.absturz(t) if n.startswith(BERICHT) else sauber.datei(n, t) for n, t in teile.items() if not n.endswith('.csv') or t.count('\n') > 1}     # leere Tafeln nicht
            with zipfile.ZipFile(tmp, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
                for name, inhalt in teile.items():
                    z.writestr(name, inhalt)
                if not s['benchmark_run'].get('finished'):      # sein Ergebnis braucht es nicht, und in der Meldung sieht jeder hinein
                    z.write(text, 'game.log')
            nachsehen(tmp, sauber)
            if tmp.stat().st_size <= ZIP_MAX:
                break
        muss(tmp.stat().st_size <= ZIP_MAX, 'The log is too big to pack.')
        wache.sichern(ordner, [tmp.name])       # gleich kommt der Laufordner weg, und nach einem Haenger schaltet vielleicht jemand den Mac hart aus
        os.replace(tmp, ziel)
    finally:
        tmp.unlink(missing_ok=True)
        text.unlink(missing_ok=True)
    logs = alle(orte)
    ergebnisse = [p for p in logs if (sagt(p, 'benchmark_run') or {}).get('finished')]      # zaehlen fuer sich: Sonst waeren sie nach zehn Spielen weg, denn jedes schreibt ein Log
    for alt in [p for p in logs if p not in ergebnisse][MENGE:]+ergebnisse[MENGE:]:
        if alt != ziel:
            alt.unlink()
    return angaben(ziel)


def reste(zip_datei, sauber, nur=None):
    """{Datei im Paket: was darin nicht stehen darf}. `nur`: bloss diese ansehen."""
    with zipfile.ZipFile(zip_datei) as z:
        return {n: r for n in z.namelist() if nur is None or n in nur for r in [sauber.reste_der_datei(n, z.read(n).decode('utf-8', 'replace'))] if r}


def nachsehen(zip_datei, sauber):
    """Zweiter Blick in die fertige Datei: Steht doch etwas Persoenliches darin, wird sie nicht angelegt."""
    for name, rest in reste(zip_datei, sauber).items():
        muss(False, 'The log was not saved, because %s still contained private data (%s).' % (name, ', '.join(rest)))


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


def lesbare(orte):
    """Die Angaben zu allen Logs, neuester zuerst. Ging der Mac aus, waehrend eines geschrieben wurde, ist es vielleicht halb, und ein anderer Starter kann gerade eines
    geloescht haben. Dann fehlt es hier, und das Fenster geht trotzdem auf."""
    aus = []
    for p in alle(orte):
        with contextlib.suppress(Exception):
            aus.append(angaben(p))
    return aus


def sagt(p, n):
    """Was in diesem Feld der Zusammenfassung steht. Was sich nicht lesen laesst, sagt nichts."""
    try:
        with zipfile.ZipFile(p) as z:
            return json.loads(z.read('summary.json')).get(n)
    except Exception:
        return None


def verfallen(orte):
    """(Logs, Laufordner), die geloescht werden sollen, weil sich seit STUNDEN nichts mehr an ihnen geaendert hat. Logs nur, wenn sie es selbst sagen
    (deleted_after_h): Was eine fruehere Fassung schrieb und das Ergebnis eines fertigen Benchmarks bleiben. Nur, was hier selbst entstand, und nie ein Link."""
    um = time.time()-STUNDEN*3600

    def alt(p):
        s = p.lstat()
        return stat.S_ISREG(s.st_mode) and s.st_mtime < um

    def ergebnis(run):
        try:
            return (json.loads((run/'Ende.json').read_text(encoding='utf-8')).get('benchmark') or {}).get('fertig')
        except (OSError, ValueError):
            return False
    return ([p for p in ([] if (orte.ordner/'Session Logs').is_symlink() else alle(orte)) if alt(p) and sagt(p, 'deleted_after_h')],
            [r for r in unsere_laeufe(orte) if (r/'fertig').exists() and alt(r/'fertig') and not ergebnis(r)])


def lesen(p):
    with zipfile.ZipFile(p) as z:
        return json.loads(z.read('summary.json'), object_hook=privat.Felder), z.read('summary.txt').decode('utf-8'), [(i.filename, i.file_size) for i in z.infolist()]


def angaben(p):
    s, text, dateien = lesen(p)
    lauf = s['performance']
    try:
        tag = dt.datetime.fromisoformat(s['started_utc']).astimezone().strftime('%-d %b %Y, %H:%M')
    except ValueError:
        tag = 'unknown day'
    return dict(path=str(p), name=p.name, day=tag, bytes=p.stat().st_size, seconds=(lauf.get('seconds') or 0)+(lauf.get('menu_seconds') or 0) or dauer_s(s), fps=lauf.get('average_fps'),
                ended=s['ended'], version=s['version']['name'], level=s['level'], note=s['note'], summary=text, hours=s.get('deleted_after_h') or 0,
                files=[dict(name=n, bytes=b) for n, b in dateien],
                benchmark=dict(reason=bericht.warum_nicht(s, [n for n, _ in dateien]), scenes=[dict(id=k, name=v) for k, v in bericht.SZENEN.items()],
                               builtin=bericht.KONSOLE.get((s.get('benchmark_run') or {}).get('profile'), ''), result=bericht.ergebnis(s.get('benchmark')),
                               numbers=bericht.zahlen(s)))


def wach_s(start, end):
    """Vom Start bis zum Ende, nach der Uhr, die im Ruhezustand steht und die niemand stellt (monitor.uhr_ns). None = unbekannt"""
    a, b = start.get('monotonic_ns'), end.get('exit_monotonic_ns')
    return round((b-a)/1e9) if a and b else None


def dauer_s(s):
    """Wie lange die Sitzung war. Wer mittendrin den Deckel schliesst, hat bis zum naechsten Tag nicht gespielt. Logs von frueher nennen nur die Uhrzeiten."""
    if s.get('awake_s') is not None:
        return s['awake_s']
    try:
        a, b = (dt.datetime.fromisoformat(s[k]) for k in ('started_utc', 'ended_utc'))
        return round((b-a).total_seconds())
    except ValueError:
        return 0


def notiz_dazu(p, orte, text):
    """Schreibt "What happened?" oben in die Zusammenfassung. Der Rest der Datei bleibt, wie er ist, ausser in einem Log einer frueheren Fassung: Darin standen
    noch Dateien des Spiels und Namen anderer Programme, und die kommen hier heraus."""
    sauber = privat.Sauber(orte)
    s, _, _ = lesen(p)
    s.update(note=sauber(text.strip()[:2000]), other_programs=ohne_namen(s['other_programs']))
    neue = zusammen(s, sauber)
    nur = privat.ZUSAMMENFASSUNG if 'deleted_after_h' in s else None      # was diese Fassung gepackt hat, ist schon nachgesehen: Das dauert bei einem langen Log Sekunden
    neu, noch = p.with_name('.%s.%d' % (p.name, os.getpid())), {}
    try:
        for _ in range(2):          # beim zweiten Mal mit dem, was der zweite Blick beim ersten fand
            with zipfile.ZipFile(p) as alt, zipfile.ZipFile(neu, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
                for n, t in neue.items():
                    z.writestr(n, sauber.datei(n, t))
                for i in alt.infolist():
                    if i.filename in noch or nur is None and i.filename.startswith(BERICHT):
                        n, t = i.filename, alt.read(i).decode('utf-8', 'replace')
                        z.writestr(n if n in privat.BEKANNT else sauber(n), sauber.absturz(t) if n.startswith(BERICHT) else sauber.datei(n, t), zipfile.ZIP_DEFLATED)
                    elif i.filename not in neue:
                        z.writestr(i, alt.read(i))
            noch = reste(neu, sauber, nur)
            if not noch:
                break
        if noch:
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


def abgerissen(orte):
    """Ist die letzte Sitzung noch nicht zu Ende gebracht, weil der Mac ausging oder jemand diesen Starter beendete? Dann haben sie und ihr Fortschritt noch kein Log und keine Kopie (lauf.nachholen).
    Eine, die gerade laeuft, sieht genauso aus"""
    return any(gespielt(r) and not (r/'fertig').exists() for r in unsere_laeufe(orte)[:1])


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
    if reste(p, privat.Sauber(orte)):       # ein Log einer frueheren Fassung
        notiz_dazu(p, orte, lesen(p)[0]['note'])
    if gh('release', 'view', 'logs', '--repo', repo).returncode:
        r = gh('release', 'create', 'logs', '--repo', repo, '--title', 'Session logs', '--notes', 'Session logs, uploaded by hand from the starter.', '--latest=false')
        muss(r.returncode == 0, 'The place for logs could not be created: '+r.stderr.strip()[:200])
    r = gh('release', 'upload', 'logs', str(p), '--repo', repo, zeit=300)
    muss(r.returncode == 0, 'The upload failed: '+r.stderr.strip()[:200])
    return 'Uploaded to the private repo %s, release "logs".' % repo
