#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""HybridMac shader workshop: makes the shaders of YOUR OWN copy of the game native for the graphics chip of THIS Mac.

  werkstatt.py status [--json]    how far it is; builds nothing
  werkstatt.py all    [--json]    everything that is still open, step by step
  werkstatt.py warm   [--json]    only prepare the pipelines again, for example after a macOS update
  werkstatt.py trial  [--json]    all steps on a small sample: does it work here, and how long will everything take?
  werkstatt.py proof  [--json]    only check on this graphics chip that the optimizers' arithmetic holds
  werkstatt.py overlap [--json]   list the programs behind which the next work may begin early (ueberlappung.py)
  werkstatt.py tidy   [--json]    delete the workshop's intermediate files; the finished shaders stay

Ctrl+C stops at any time; the next call continues where it stopped. The game folder is only read. Nothing is downloaded or
uploaded. The result stays on this Mac, outside this repository, in one folder per graphics chip:
  ~/Library/Application Support/WinMac-Hybrid/speicher/<graphics chip>/Warmcache"""
import argparse
import collections
import contextlib
import hashlib
import json
import multiprocessing as mp
import os
import random
import re
import shutil
import signal
import subprocess as sp
import sys
import time
from pathlib import Path

HIER = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HIER))
import ueberlappung                                                   # noqa: E402
import ueberlappung_chips                                             # noqa: E402
from kern import (Abbruch, Anzeige, METAL_ORDNER, Pause, STILLE, SYSENV, Werkstatt, allein, datei_klonen, dauer, fensterpfad,  # noqa: E402
                  frei_gb, gesperrt, kerne, klon, lies_json, schreib_json, zahl)

SCHRITTE = (('collect', 'Reading the shader pack'), ('translate', 'Translating shaders'), ('convert', 'Converting for this graphics chip'),
            ('improve', 'Improving shaders'), ('native', 'Native rewrites'), ('warm', 'Preparing pipelines'), ('check', 'Checking'),
            ('publish', 'Finishing'))
NAME = dict(SCHRITTE)
UMWANDELN_BLOCK, WAERMEN_BLOCK, PRUEFEN_BLOCK = 4096, 2048, 8192      # Pipelines je Aufruf; mehr als 8192 nimmt das Programm nicht
AUSLASSEN_MAX = 20                                                    # so viele Pipelines duerfen das Programm zum Abbruch bringen, mehr ist ein Fehler
PLATZ_NEU, PLATZ_WEITER = 15, 8                                       # GB
FENSTER = 45                                                          # Sekunden, aus denen die Restzeit gerechnet wird
KLEIN = 'Only a small part is missing: %s. Everything else is ready. "Make native" does just this part.'
KLEIN_NEU = 'Only what is new is missing: %s, and any that only this version of HybridMac knows. "Make native" adds just these.'
EINZELN = dict(korrekturen='the few shaders that the fixes for water and fog change', raytracing='the ray tracing programs that Setup built again')      # was nur fuer sein Programm zaehlt
FERTIG = 'Shaders ready for this graphics chip.'
FERTIG_NEU = FERTIG+' This version of HybridMac may know more of them than the one before. Click "Make native" once: it adds just these.'
SCHLUESSEL = re.compile(r'[0-9a-f]{32}')
PROGRAMM = re.compile(r'\b(?:compute|vertex|mesh|pixel) [0-9a-f]{16}\b')


def kurz(*teile):
    h = hashlib.sha256()
    for t in teile:
        h.update(json.dumps(t, sort_keys=True).encode())
    return h.hexdigest()[:16]


def datei_kennung(p):
    h = hashlib.sha256()
    with open(p, 'rb') as f:
        for b in iter(lambda: f.read(1 << 20), b''):
            h.update(b)
    return h.hexdigest()[:16]


def enden(p):
    """Groesse, Anfang und Ende einer grossen Datei. Nicht die Zeit: Eine Kopie des Spiels ist dasselbe Spiel."""
    n, h = p.stat().st_size, hashlib.sha256()
    with open(p, 'rb') as f:
        h.update(f.read(1 << 20))
        f.seek(max(0, n-(1 << 20)))
        h.update(f.read(1 << 20))
    return [n, h.hexdigest()]


def zeilen(p):
    try:
        return [z for z in Path(p).read_text(encoding='utf-8').splitlines() if z]
    except OSError:
        return []


def gilt_fuer(speicher):
    """Wozu ein fertiger Speicher ohne Korrekturen gehoert (sein WERKSTATT.json). Bevor es Korrekturen gab, stand dort nur die Kennung"""
    return speicher.get('basis') or speicher.get('kennung')


class Merkliste:
    """Erledigtes, eine Zeile je Stueck. Der Kopf nennt, wofuer es gilt; passt er nicht mehr, beginnt die Liste neu."""

    def __init__(self, p, gilt):
        self.p, kopf = Path(p), '# '+gilt
        z = zeilen(p)
        self.frisch = not z or z[0] != kopf
        self.da = {} if self.frisch else {x.split('\t', 1)[0]: x for x in z[1:]}
        if self.frisch:
            self.p.parent.mkdir(parents=True, exist_ok=True)
            self.p.write_text(kopf+'\n', encoding='utf-8')

    @staticmethod
    def kopf(p):
        z = zeilen(p)
        return z[0][2:] if z else None

    def dazu(self, neu):
        with open(self.p, 'a', encoding='utf-8') as h:
            for z in neu:
                h.write(z+'\n')
                self.da[z.split('\t', 1)[0]] = z
            h.flush()
            os.fsync(h.fileno())


class Uhr:
    """Zeit eines Schritts, getrennt nach Anlauf (bis ein Aufruf sein erstes Stueck liefert) und Arbeit je Stueck."""

    def __init__(self, fruehere=None):
        self.alt, self.aufrufe, self.anlauf, self.stueck, self.t0 = fruehere or {}, 0, 0.0, 0, time.monotonic()
        self.wartet, self.verlauf = False, collections.deque()

    def aufruf(self):
        self.aufrufe, self.beginn, self.wartet = self.aufrufe+1, time.monotonic(), True

    def fertig(self, n=1):
        if self.wartet:
            self.anlauf, self.wartet = self.anlauf+time.monotonic()-self.beginn, False
        self.stueck += n
        self.verlauf.append((time.monotonic()-self.t0-self.anlauf, self.stueck))
        while len(self.verlauf) > 2 and self.verlauf[-1][0]-self.verlauf[1][0] > FENSTER:
            self.verlauf.popleft()

    def je(self):
        """Sekunden je Stueck: aus der letzten Dreiviertelminute (die grossen Programme kommen oft zum Schluss), sonst aus der letzten
        Messung auf diesem Mac."""
        if not self.verlauf:
            return self.alt.get('je_stueck')
        arbeit, stueck = time.monotonic()-self.t0-self.anlauf-self.verlauf[0][0], self.stueck-self.verlauf[0][1]
        return arbeit/stueck if self.stueck >= 50 and arbeit > 5 and stueck else self.alt.get('je_stueck')

    def rest(self, stueck, aufrufe=0):
        je = self.je()
        return None if je is None else stueck*je+aufrufe*(self.anlauf/self.aufrufe if self.aufrufe else self.alt.get('anlauf', 0))

    def messung(self, faeden):
        s = time.monotonic()-self.t0
        return dict(je_stueck=max(0.0, s-self.anlauf)/self.stueck, anlauf=round(self.anlauf/max(1, self.aufrufe), 2), stueck=self.stueck,
                    sekunden=round(s, 1), am=time.strftime('%Y-%m-%d %H:%M'), faeden=faeden)


class Lauf:
    def __init__(self, als_json=False, probe=0):
        self.w = Werkstatt()
        if probe:                                                      # eigener Ordner, veroeffentlicht nichts
            self.w.werk = self.w.ordner/'probe'
            for name, ort in (('cache', 'cache'), ('original', 'original'), ('logs', 'protokolle'), ('stand_datei', 'stand.json')):
                setattr(self.w, name, self.w.werk/ort)
        self.probe, self.a = probe, Anzeige(als_json)
        ram = self.w.geraet.get('ram_gib') or 16
        self.faeden = max(2, min(kerne(), 16, int(ram/1.5)))
        self.liste, self.programme = self.w.werk/'pipelines.tsv', self.w.werk/'programme.tsv'
        self.schritt, self.basis, self.varianten, self.arten, self.warum, self.fehlt = '', {}, {}, {}, {}, []

    # ---- Kennungen ------------------------------------------------------------------------------------------------
    def kennungen(self):
        """Woran haengt welcher Schritt? Aendert sich eine Kennung, laeuft der Schritt noch einmal. Wie viel er dabei wieder
        verwenden darf, sagen `umwandler`, `optik` und `archiv`: Nach einem Update ohne neuen Uebersetzer findet er fast alles vor."""
        w = self.w
        _, exe, _, _ = w.pruefe_programm()
        paket, bau = w.paket(), lies_json(exe.parent/'fassung.json', {}) or {}
        msc = w.pfade.get('msc')
        from verbessern import optimierer_kennung
        teile, war = (enden(paket), bau.get('shader_schluessel') or datei_kennung(exe)), self.schritt_stand('translate').get('kennung')
        schalter = w.schalter_kennung()
        k = {'translate': kurz(*teile, schalter, self.probe)}
        if war not in (None, k['translate']) and war in [kurz(*teile, w.schalter_kennung(**s), self.probe) for s in (dict(alle=True), dict(WINMAC_MOUSE_PAD='1'))]:
            k['translate'] = war                                       # vorbereitet, als versteckte Dateien oder der Schalter der Maus noch mitzaehlten: Das gilt weiter
        # Die Liste gilt mit und ohne "M3/M4 Experimental Shader Speedup": Es aendert die Shader, nicht, welche Pipelines das Paket beschreibt
        liste = kurz(*teile, dict(schalter, WINMAC_METAL_BOUNDS='1'), self.probe) if schalter.get('WINMAC_METAL_BOUNDS') == '0' else k['translate']
        k['collect'] = kurz(liste, bau.get('commit') or datei_kennung(exe))      # jede neue Fassung liest die Liste neu (15 s); bleibt sie gleich, ist der Rest noch gut
        k['umwandler'] = kurz(w.familie, datei_kennung(Path(msc).expanduser()) if msc else '')
        k['optik'] = kurz(k['umwandler'], optimierer_kennung(), sorted(self.beweise()))
        k['archiv'] = kurz(k['optik'], w.geraet.get('build'), w.kennung)
        k['umgewandelt'], k['gewaermt'] = kurz(k['translate'], k['umwandler']), kurz(k['translate'], k['archiv'])      # was je Pipeline erledigt ist, gilt auch bei einer anderen Liste
        k['convert'] = kurz(k['umgewandelt'], self.alle_pipelines())
        k['improve'] = k['native'] = kurz(k['convert'], k['optik'])
        k['warm'] = k['check'] = k['publish'] = kurz(k['improve'], k['archiv'])
        self.k, self.basis, einzeln = k, dict(k), self.einzeln()
        self.varianten = self.mit_korrekturen(einzeln)
        if self.varianten != {}:                                       # nur diese Pipelines sind andere; `basis` sagt, woran alle uebrigen haengen
            k['convert'] = kurz(k['convert'], einzeln if self.varianten is None else self.varianten)
            k['improve'] = k['native'] = kurz(k['convert'], k['optik'])
            k['warm'] = k['check'] = k['publish'] = kurz(k['improve'], k['archiv'])
        return k

    def einzeln(self):
        """{Programm: was nur fuer dieses Programm zaehlt}: seine Korrektur und, wenn Setup es neu gebaut hat, das Raytracing-Programm. Fuer den Rest des
        Pakets aendert beides nichts. `arten` merkt sich, was es ist, fuer den Satz im Fenster. Eine Korrektur allein steht hier wie frueher."""
        s = self.w.schalter()
        fixes, neu = self.w.korrekturen(s), self.w.raytracing(s)
        self.arten = {p: {a for a, x in (('korrekturen', fixes), ('raytracing', neu)) if p in x} for p in {*fixes, *neu}}
        return {**fixes, **{p: [fixes.get(p), x] for p, x in neu.items()}}

    def mit_korrekturen(self, fixes):
        """{Pipeline: Kennung} fuer jede, in der ein Programm vorkommt, das einzeln zaehlt. None = noch nicht bekannt: Die Liste des Pakets nennt die
        Programme erst, wenn diese Fassung der Werkstatt es gelesen hat."""
        z = zeilen(self.programme) if fixes else ()
        if not fixes or not z or z[0] != next(iter(zeilen(self.liste)), ''):
            return None if fixes else {}
        je = {x: {p: fixes[p] for p in ps if p in fixes} for x, *ps in map(str.split, z[1:])}
        self.warum = {x: set().union(*(self.arten.get(p, ()) for p in ihre)) for x, ihre in je.items() if ihre}
        return {x: kurz(ihre) for x, ihre in je.items() if ihre}

    def marke(self, x):
        """So steht eine Pipeline in den Listen des Erledigten. Mit einer Korrektur ist sie dort eine andere: Beide Fassungen bleiben fertig, und wer
        zu einer Version ohne die Korrekturen zurueckgeht, findet alles vor."""
        v = (self.varianten or {}).get(x)
        return x+'.'+v if v else x

    def schritt_stand(self, name):
        return (self.w.stand().get('schritte') or {}).get(name) or {}

    def merke(self, name, **neu):
        s = self.w.stand().get('schritte') or {}
        s[name] = {**(s.get(name) or {}), **neu}
        self.w.merke(schritte=s)

    def tempo(self):
        return lies_json(self.w.ordner/'tempo.json', {}) or {}

    def gemessen(self, name, uhr, alle, frisch=None):
        """Tempo auf diesem Mac merken, fuer die Restzeit. Nur echte Arbeit zaehlt, nicht das Nachsehen, ob schon alles da ist. Auch die
        kleine Probe zaehlt nicht: Bei ihr bestimmen Anlauf und die paar groessten Programme die Zeit, hochgerechnet kaeme ein Vielfaches heraus."""
        n = uhr.stueck
        arbeit = n > 0 and (n if frisch is None else frisch)*4 >= n
        self.echt = arbeit and n*2 >= alle
        if arbeit and not self.probe and n >= max(20, alle/10):
            schreib_json(self.w.ordner/'tempo.json', dict(self.tempo(), **{name: uhr.messung(self.faeden)}))

    def schaetzung(self, pipelines, fertig=None):
        """(Schritt, Sekunden) fuer das, was noch offen ist. Nur aus eigenen Messungen dieses Macs, sonst None."""
        t, s, fertig, aus = self.tempo(), self.w.stand(), fertig or {}, []
        programme = s.get('programme') or 0
        for name, menge, block in (('translate', programme, 0), ('convert', pipelines, UMWANDELN_BLOCK), ('improve', s.get('dateien') or programme, 0),
                                   ('warm', pipelines, WAERMEN_BLOCK), ('check', pipelines, PRUEFEN_BLOCK)):
            offen = max(0, menge-fertig.get(name, 0))
            if name not in t:
                return None
            aus.append((name, offen*t[name]['je_stueck']+(-(-offen//block) if block else 1 if offen else 0)*t[name].get('anlauf', 0)))
        return aus

    def offen(self):
        """Pipelines, die noch nicht im Archiv liegen. Was hier gar nicht geht, ist erledigt."""
        w = self.w.werk
        da = {z.split('\t', 1)[0] for z in zeilen(w/'warm.fertig')[1:]} | {z.split('\t', 1)[0] for z in zeilen(w/'convert.fertig')[1:] if z.endswith('\tno')}
        return [x for x in self.alle_pipelines() if self.marke(x) not in da]

    def rest_klein(self, offen):
        """Sekunden, wenn nur Pipelines mit Korrekturen fehlen: das Lesen des Pakets, je Schritt ein Anlauf und das Hinstellen, alles auf diesem Mac
        gemessen. Der Anlauf zaehlt dreifach: In einem langen Lauf liegt schon alles im Speicher, hier kommt es erst von der Platte (gemessen: 59 statt
        22 Sekunden). Auf die wenigen Pipelines selbst kommt es weniger an. Ohne Messungen None."""
        t, feste = self.tempo(), ('collect',)*(self.varianten is None)+('publish',)
        if any(n not in t for n in ('convert', 'improve', 'warm', 'check')):
            return None
        return (sum(self.schritt_stand(n).get('voll') or self.schritt_stand(n).get('sekunden') or 0 for n in feste)
                + sum(3*t[n].get('anlauf', 0)+menge*offen*t[n]['je_stueck'] for n, menge in (('convert', 1), ('improve', 2), ('warm', 1), ('check', 1))))      # eine Pipeline hat hoechstens zwei Dateien

    # ---- Aufruf unseres Programms ---------------------------------------------------------------------------------
    def programm(self, name, extra, zeile=None, pipelines=True):
        worte = ['translate', '--cache']+(['--pipelines'] if pipelines else [])+['--jobs', str(self.faeden), fensterpfad(self.w.paket())]
        return self.w.wine(name, worte, extra, zeile=zeile)

    def fehler(self, name, log, r):
        if r == 124:
            return Abbruch('%s: the program said nothing for %s and was ended. Log: %s' % (NAME[name], dauer(STILLE), log))
        ende = [z for z in Path(log).read_text(encoding='utf-8', errors='replace').splitlines() if z.strip()][-3:]
        return Abbruch('%s did not finish (code %s). Last lines: %s  Log: %s' % (NAME[name], r, ' | '.join(z[:200] for z in ende), log))

    # ---- Schritte -------------------------------------------------------------------------------------------------
    def collect(self, k):
        """Welche Pipelines beschreibt das Shader-Paket? Uebersetzt nichts."""
        neu = self.w.werk/'index.neu'
        neu.unlink(missing_ok=True)
        r, log = self.programm('collect', {'WINMAC_PREBUILD_KEYS': fensterpfad(neu)})
        if r or not neu.is_file():
            raise self.fehler('collect', log, r)
        rechnen, zeichnen, benutzt, je, ohne = set(), {}, set(), {}, 0
        for z in zeilen(neu):
            t = z.split('\t')
            if SCHLUESSEL.fullmatch(t[0]):
                je[t[0]] = namen = PROGRAMM.findall(t[2])
                if t[1].startswith('Compute'):
                    rechnen.add(t[0])
                else:
                    zeichnen[t[0]] = namen[::-1]                       # the pixel program first
                benutzt.update(namen)                                  # nicht jedes Programm des Pakets kommt in einer Pipeline vor
            else:
                ohne += 1
        neu.unlink()
        if not rechnen and not zeichnen:
            raise Abbruch('The shader pack describes no pipeline this program knows. Is the game folder complete?')
        # Every block writes an archive with its own copies of the programs in it, so pipelines that share a pixel program stand together.
        nur = sorted(zeichnen.keys()-rechnen, key=lambda x: (zeichnen[x], x))
        alle = [(x, 'compute') for x in sorted(rechnen)]+[(x, 'graphics') for x in nur]
        im_paket = len(alle)
        if self.probe:                                                 # gleichmaessig aus beiden Arten, immer dieselben
            z = random.Random(1)
            n = min(self.probe//2, len(rechnen))
            alle = [(x, 'compute') for x in sorted(z.sample(sorted(rechnen), n))]
            alle += [(x, 'graphics') for x in sorted(z.sample(sorted(nur), min(self.probe-n, len(nur))))]
        # Zahl der Programme im Paket: der kleinste Block zaehlt alle und uebersetzt nur ein 256stel
        stufe = {}
        r, log = self.programm('count', {'WINMAC_WARM_SHADERS': '0/256'}, lambda z: self.stufen(z, stufe), pipelines=False)
        if r or 'unique' not in stufe:
            raise self.fehler('collect', log, r)
        for p, inhalt in ((self.programme, ''.join('%s\t%s\n' % (x, ' '.join(y.split()[1] for y in je[x])) for x, _ in alle)),
                          (self.liste, ''.join('%s\t%s\n' % x for x in alle))):
            t = p.with_suffix('.neu')
            t.write_text('# %s\n' % k+inhalt, encoding='utf-8')
            os.replace(t, p)
        self.w.merke(programme=stufe['unique'], dateien=len(benutzt), pipelines=len(alle), im_paket=im_paket, ohne_schluessel=ohne, compute=sum(a == 'compute' for _, a in alle))
        return len(alle), len(alle)

    @staticmethod
    def stufen(z, aus):
        m = re.match(r'STAGE END v=1 unique=(\d+) hits=(\d+) translated=(\d+) refused=(\d+)', z)
        if m:
            aus.update(zip(('unique', 'hits', 'translated', 'refused'), map(int, m.groups())))

    def alle_pipelines(self):
        return [z.split('\t')[0] for z in zeilen(self.liste) if not z.startswith('#')]

    def translate(self, k):
        """Alle Programme des Pakets uebersetzen. Jedes liegt sofort im Speicher, ein Abbruch verliert nichts."""
        stand = self.w.stand()
        gesamt, stufe, n, uhr = stand['programme'], {}, [0], Uhr(self.tempo().get('translate'))
        if self.probe:
            gesamt //= 64

        def zeile(z):
            if z.startswith('STAGE ITEM '):
                n[0] += 1
                uhr.fertig(z.split()[-2:-1] == ['0'])                  # schon frueher uebersetzte zaehlen nicht als Arbeit
                self.fortschritt('translate', n[0], max(gesamt, n[0]), uhr)
            else:
                self.stufen(z, stufe)
        uhr.aufruf()
        r, log = self.programm('translate', {'WINMAC_WARM_SHADERS': '0/64' if self.probe else 'all', 'WINMAC_WARM_LIST': '1'}, zeile, pipelines=False)
        if r or not stufe:
            raise self.fehler('translate', log, r)
        self.gemessen('translate', uhr, gesamt)
        fertig = stufe['hits']+stufe['translated']
        self.w.merke(nicht_uebersetzt=stufe['refused'])
        return fertig, fertig+stufe['refused']

    def fortschritt(self, name, fertig, gesamt, uhr, aufrufe=0):
        self.a.fortschritt(name, NAME[name], fertig, gesamt, uhr.rest(gesamt-fertig, aufrufe))

    def bloecke(self, name, k, groesse, extra, schluessel):
        """Pipelines blockweise durch unser Programm. Ein Block zaehlt erst, wenn er ganz fertig und geschrieben ist. Bricht das Programm
        in einem Block ab, wird er geteilt, bis die eine Pipeline gefunden ist, an der es liegt. Sie wird ausgelassen."""
        erledigt = Merkliste(self.w.werk/(name+'.fertig'), k)
        offen = [x for x in schluessel if self.marke(x) not in erledigt.da]
        stapel = [offen[i:i+groesse] for i in range(0, len(offen), groesse)]
        uhr, geaendert, daneben, ausgelassen = Uhr(self.tempo().get(name)), 0, 0, 0
        dateien = lambda: sum(p.endswith('.ir') for p in os.listdir(self.w.ir)) if self.w.ir.is_dir() else 0
        vorher = dateien()
        while stapel:
            teil = stapel.pop(0)
            r, log, nein, ende = self.block(name, teil, extra, uhr, len(schluessel), sum(map(len, stapel)), len(stapel))
            if r == 0 and ende.get('ok') == '1' and ende.get('pending') == '0':
                daneben, geaendert = 0, geaendert+int(ende.get('dirty', 0))
                erledigt.dazu('%s\t%s' % (self.marke(x), 'no' if x in nein else 'yes') for x in teil)
                continue
            daneben += 1
            if daneben > 14 or ausgelassen >= AUSLASSEN_MAX or frei_gb(self.w.ordner) < 2:      # 2^13 = 8192: Es liegt nicht an einer einzelnen
                raise self.fehler(name, log, r)
            if len(teil) > 1:
                stapel[:0] = [teil[:len(teil)//2], teil[len(teil)//2:]]
                continue
            ausgelassen += 1
            erledigt.dazu([self.marke(teil[0])+'\tno'])
            self.a.sag('note', 'One pipeline makes the program stop and is left out. The game builds it itself if it ever needs it.', schritt=name)
        self.gemessen(name, uhr, len(schluessel), dict(convert=dateien()-vorher, warm=geaendert).get(name))
        gut = sum(erledigt.da[self.marke(x)].endswith('\tyes') for x in schluessel)
        return gut, len(schluessel), geaendert

    def block(self, name, teil, extra, uhr, gesamt, danach, aufrufe):
        """Ein Aufruf. `danach` und `aufrufe`: was hinter diesem Block noch kommt"""
        datei, nein, ende, n = self.w.werk/(name+'.liste'), set(), {}, [0]
        datei.write_text('\n'.join(teil)+'\n', encoding='utf-8')

        def zeile(z):
            if z.startswith(('PREP RESOLVED ', 'PREP REFUSED ')):
                n[0] += 1
                if z.startswith('PREP REFUSED '):
                    nein.add(z.split()[-1])
                uhr.fertig()
                self.fortschritt(name, gesamt-danach-len(teil)+n[0], gesamt, uhr, aufrufe)
            elif z.startswith('PREP END '):
                ende.update(x.split('=') for x in z.split() if '=' in x)
        uhr.aufruf()
        r, log = self.programm(name, dict(extra, WINMAC_WARM_METAL='part', WINMAC_WARM_METAL_LIST=fensterpfad(datei)), zeile)
        return r, log, nein, ende

    def convert(self, k):
        """Apples Umwandler fuer jede Pipeline laufen lassen, ohne sie schon zu bauen: Erst wird verbessert, dann einmal gebaut."""
        w = self.w
        if w.stand().get('umwandler') != self.k['umwandler']:          # anderer Umwandler: seine alten Dateien gelten nicht mehr
            for p in (w.ir, w.original):
                shutil.rmtree(p, ignore_errors=True)
            w.merke(umwandler=self.k['umwandler'])
        gut, gesamt, _ = self.bloecke('convert', self.k['umgewandelt'], UMWANDELN_BLOCK, {'WINMAC_METAL_IR_ONLY': '1'}, self.alle_pipelines())
        return gut, gesamt

    def beweise(self):
        b = lies_json(self.w.ordner/'beweis.json', {}) or {}
        return tuple(n for n in ('zeros', 'short', 'reciprocal') if (b.get('ergebnis') or {}).get(n) is True) if b.get('gilt') == self.beweis_gilt() else ()

    def beweis_gilt(self):
        return kurz(self.w.kennung, self.w.geraet.get('build'), datei_kennung(HIER/'beweis/beweis.m'), datei_kennung(HIER/'beweis/soll.json'))

    def beweis(self):
        """Gilt auf dieser Grafikkarte, worauf sich die Optimierer verlassen? Schritte ohne Beweis laufen hier nicht."""
        p = self.w.ordner/'beweis.json'
        if (lies_json(p, {}) or {}).get('gilt') == self.beweis_gilt():
            return
        self.a.sag('note', 'Checking on this graphics chip that the optimizers compute exactly the same results (about two minutes) ...', schritt='improve')
        from beweisen import beweisen
        erg, text = beweisen(self.w.werk)
        schreib_json(p, dict(gilt=self.beweis_gilt(), ergebnis=erg, am=time.strftime('%Y-%m-%d %H:%M'), chip=self.w.geraet.get('chip'),
                             macos=self.w.geraet.get('macos'), einzeln=text))
        fehlt = [n for n, ok in erg.items() if not ok]
        self.a.sag('note', 'All checks passed on this graphics chip.' if not fehlt else
                   'Not proven on this graphics chip: %s. The steps that need it are left out here.' % ', '.join(fehlt), schritt='improve')

    def improve(self, k):
        """Unsere Optimierer ueber jede umgewandelte Datei. Das unveraenderte Original bleibt in original/."""
        from verbessern import eine
        w, k_liste = self.w, self.k['optik']
        w.original.mkdir(parents=True, exist_ok=True)
        for p in w.ir.glob('*.wird.*'):
            p.unlink()
        namen = sorted(p for p in os.listdir(w.ir) if p.endswith('.ir'))
        if not namen:
            raise Abbruch('There are no converted shaders to improve.')
        verbesserte = {z.split('\t')[0] for z in zeilen(w.werk/'verbessert.tsv')[1:]}
        weg = [n for n in namen if n in verbesserte and not (w.original/n).exists()]
        if weg and Merkliste.kopf(w.werk/'verbessert.tsv') != k_liste:  # "tidy" hat die Originale geloescht, jetzt werden sie wieder gebraucht
            self.a.sag('note', 'The untouched originals were deleted. Converting %s programs again ...' % zahl(len(weg)), schritt='improve')
            for n in weg:
                (w.ir/n).unlink()
            (w.werk/'verbessert.tsv').unlink()
            (w.werk/'convert.fertig').unlink(missing_ok=True)
            self.convert(self.schritt_stand('convert')['kennung'])
            namen, verbesserte = sorted(p for p in os.listdir(w.ir) if p.endswith('.ir')), set()
        for n in namen:                                                # Erst sichern, dann aendern: Was noch nicht gesichert ist, ist noch unveraendert
            if n not in verbesserte and not (w.original/n).exists():
                t = w.original/(n+'.neu')
                t.unlink(missing_ok=True)
                datei_klonen(w.ir/n, t)
                os.replace(t, w.original/n)
        liste = Merkliste(w.werk/'verbessert.tsv', k_liste)
        offen = [n for n in namen if n not in liste.da]
        uhr, vorher, puffer, schlecht = Uhr(self.tempo().get('improve')), len(namen)-len(offen), [], 0
        beweise = self.beweise()
        if offen:
            uhr.aufruf()
            pool = mp.get_context('spawn').Pool(self.faeden, initializer=still)
            try:
                for i, x in enumerate(pool.imap_unordered(eine, [(n, str(w.original), str(w.ir), beweise) for n in offen]), 1):
                    if x.get('fehler'):
                        schlecht += 1
                        self.a.sag('note', '%s: %s' % (x['datei'][:12], x['was']), schritt='improve')
                    else:
                        puffer.append('\t'.join(str(x.get(f, '')) for f in ('datei', 'art', 'was', 'alt', 'neu', 'sha')).replace('\n', ' '))
                    if len(puffer) >= 200:
                        liste.dazu(puffer)
                        puffer = []
                    uhr.fertig()
                    self.fortschritt('improve', vorher+i, len(namen), uhr)
                pool.close()
                pool.join()
            finally:
                pool.terminate()
                liste.dazu(puffer)
            self.gemessen('improve', uhr, len(namen))
        if schlecht:
            raise Abbruch('%d files could not be written. Is the disk full?' % schlecht)
        was = [z.split('\t')[2] for z in liste.da.values()]
        self.w.merke(verbessert=sum(x.startswith(('full', 'careful')) for x in was), vorsichtig=sum(x.startswith('careful') for x in was),
                     original_behalten=sum(x.startswith('kept') for x in was))
        return len(namen), len(namen)

    def native(self, k):
        """Platz fuer einen spaeteren Schritt: Programme, die der Automat ganz neu schreibt. Er laege in nativ.py und bekaeme nur
        Ordner auf diesem Mac: hinein w.original, hinaus w.ir. Heute gibt es ihn nicht."""
        if not (HIER/'nativ.py').is_file():
            return 0, 0
        from nativ import umschreiben
        return umschreiben(self.w, self.a)

    def warm(self, k):
        """Jede Pipeline einmal fuer genau diese Grafikkarte bauen, Rechenprogramme zuerst. Je Block entsteht eine Archivdatei."""
        if self.w.stand().get('archiv') != self.k['archiv']:           # anderes macOS oder andere Optimierer: alte Archive passen nicht mehr
            for p in self.w.archive.glob('*.metallib'):
                p.unlink()
            for n in ('warm.fertig', 'check.fertig'):
                (self.w.werk/n).unlink(missing_ok=True)
            self.w.merke(archiv=self.k['archiv'])
        umgewandelt, alle = Merkliste(self.w.werk/'convert.fertig', self.k['umgewandelt']).da, self.alle_pipelines()
        gut, gesamt, _ = self.bloecke('warm', self.k['gewaermt'], WAERMEN_BLOCK, {'WINMAC_METAL_COMPILE_MAX': '1'},
                                      [x for x in alle if not umgewandelt.get(self.marke(x), '').endswith('\tno')])
        self.w.merke(ohne_pipeline=len(alle)-gut)
        return gut, gesamt

    def check(self, k):
        """Zweiter Durchgang ueber alle Pipelines: Alles muss schon im Archiv liegen. Was in genau diesem Archiv schon geprueft ist, gilt weiter: Kommen
        nur Korrekturen dazu, wird auch nur geprueft, was sie aendern. Dazu die Pruefsummen der verbesserten Dateien."""
        fertig = Merkliste(self.w.werk/'warm.fertig', self.k['gewaermt']).da
        gut = [x for x in self.alle_pipelines() if fertig.get(self.marke(x), '').endswith('\tyes')]
        for _ in range(3):
            n, gesamt, neu = self.bloecke('check', self.basis['check'], PRUEFEN_BLOCK, {'WINMAC_METAL_COMPILE_MAX': '1'}, gut)
            if not neu:
                break
            (self.w.werk/'check.fertig').unlink(missing_ok=True)
            self.a.sag('note', '%s pipelines were not in the archive yet and have been added. Checking again.' % zahl(neu), schritt='check')
        else:
            raise Abbruch('The archive does not stay complete: every pass adds pipelines again. Please keep the logs in %s.' % self.w.logs)
        for z in zeilen(self.w.werk/'verbessert.tsv')[1:]:
            t = z.split('\t')
            if hashlib.sha256((self.w.ir/t[0]).read_bytes()).hexdigest() != t[5]:
                raise Abbruch('A finished shader changed on disk (%s). Please run "all" again after deleting the workshop folder.' % t[0][:12])
        return n, gesamt

    def publish(self, k):
        """Fertigen Speicher in einem Zug hinstellen. Auf APFS kostet die Kopie keinen Platz."""
        w, neu, alt = self.w, self.w.ordner/'Warmcache.neu', self.w.ordner/'Warmcache.alt'
        n = len(self.alle_pipelines())
        if self.probe:
            return n, n
        for p in (neu, alt):
            shutil.rmtree(p, ignore_errors=True)
        neu.mkdir(parents=True)
        for q in ('shaders', w.archive.name):
            klon(w.cache/q, neu/q)
        dazu = self.gelerntes(neu)
        frueh = list(dict.fromkeys(x for p in (*w.heim.glob('Gelernt.noindex/*-f%d/early-pipelines.txt' % w.familie), w.fertig/'pipelines/early-pipelines.txt')
                                   for x in zeilen(p) if SCHLUESSEL.fullmatch(x)))
        if not frueh:                                                  # vor der ersten Fahrt weiss es niemand: dann alle Rechenprogramme, ohne sie steht das Bild
            frueh = [z.split('\t')[0] for z in zeilen(self.liste) if z.endswith('\tcompute')]
        frueh = frueh[:8192]
        (neu/'pipelines').mkdir()
        (neu/'pipelines/early-pipelines.txt').write_text('\n'.join(frueh)+('\n' if frueh else ''), encoding='utf-8')
        s, basis, da = w.stand(), self.basis['publish'], self.geprueft()
        ohne = [x for x in self.alle_pipelines() if x not in da]
        schreib_json(neu/'WERKSTATT.json', dict(v=1, gpu=w.kennung, familie=w.familie, build=w.geraet.get('build'), kennung=k if ohne else basis,
                                                basis=basis, ohne=ohne, mit=sorted(x for x in da if '.' in x), pipelines=n,      # siehe passt()
                                                gelernt=dazu, am=time.strftime('%Y-%m-%d %H:%M'), beweise=list(self.beweise()),
                                                verbessert=s.get('verbessert'), auch=self.auch(neu, basis)))
        if w.fertig.exists():
            os.replace(w.fertig, alt)
        os.replace(neu, w.fertig)
        shutil.rmtree(alt, ignore_errors=True)
        self.eintragen()
        return n, n

    def auch(self, neu, basis):
        """[Wofuer der Speicher bisher galt], wenn der neue noch alle seine Dateien hat. Wer "M3/M4 Experimental Shader Speedup" (M3 und M4) umstellt, findet so die Shader
        von vorher sofort wieder: Beide Saetze liegen nebeneinander, und keine Datei des einen heisst wie eine des anderen."""
        alt = lies_json(self.w.fertig/'WERKSTATT.json', {}) or {}
        andere = [{f: x.get(f) for f in ('basis', 'kennung', 'ohne', 'mit')} for x in (alt, *(alt.get('auch') or ())) if gilt_fuer(x) not in (None, basis)]
        namen = lambda ordner: {p.relative_to(ordner) for p in ordner.rglob('*') if p.suffix in ('.dxil', '.ir', '.metallib')}
        return andere[:1] if andere and namen(self.w.fertig) <= namen(neu) else []

    def geprueft(self):
        """Jede Pipeline (als marke), die geprueft im Speicher liegt oder hier gar nicht geht, mit und ohne Korrekturen"""
        def erledigt(name, gilt, *enden):
            return {x for x, z in Merkliste(self.w.werk/(name+'.fertig'), gilt).da.items() if z.endswith(enden)}
        return erledigt('check', self.basis['check'], '\tyes') | erledigt('convert', self.k['umgewandelt'], '\tno') | erledigt('warm', self.k['gewaermt'], '\tno')

    def passt(self, fertig):
        """(Hat der fertige Speicher alles? Fehlt ihm hoechstens, was die Korrekturen aendern?) `fertig`: sein WERKSTATT.json. `basis` sagt, wozu er ohne
        Korrekturen gehoert, `ohne` nennt die Pipelines, die er nur mit einer hat, `mit` die, die er auch mit einer hat."""
        fertig = next((x for x in (fertig, *(fertig.get('auch') or ())) if gilt_fuer(x) == self.basis['publish']), None)
        if fertig is None:
            return False, False
        v, ohne, mit = self.varianten, set(fertig.get('ohne') or ()), set(fertig.get('mit') or ())
        self.fehlt = [x for x in v or () if self.marke(x) not in mit]
        ganz = v is not None and ohne <= set(v) and not self.fehlt
        return ganz, not ganz and set(self.offen()) <= ohne | set(v or ())

    def was_fehlt(self):
        """Der kleine Rest in Worten (EINZELN). Weiss sie noch nicht, welche Pipelines es sind, nennt sie alles, was in Frage kommt"""
        da = set().union(*([self.warum[x] for x in self.fehlt] or self.arten.values()))
        return ' and '.join(t for a, t in EINZELN.items() if a in da) or EINZELN['korrekturen']

    def gelerntes(self, neu):
        """Was das Spiel bei frueheren Laeufen selbst dazugelernt hat (der Starter hebt es auf), bleibt erhalten."""
        n, frisch = 0, (lies_json(self.w.fertig/'WERKSTATT.json', {}) or {}).get('build') in (None, self.w.geraet.get('build'))
        for quelle in self.w.heim.glob('Gelernt.noindex/*-f%d' % self.w.familie):
            for p in quelle.rglob('*'):
                rel = p.relative_to(quelle)
                if not p.is_file() or p.is_symlink() or rel.parts[0] not in ('shaders', self.w.archive.name) or (neu/rel).exists():
                    continue
                if p.suffix == '.metallib' and not frisch:             # Archive gelten nur fuer das macOS, auf dem sie entstanden sind
                    continue
                (neu/rel).parent.mkdir(parents=True, exist_ok=True)
                datei_klonen(p, neu/rel)
                n += 1
        return n

    def eintragen(self):
        """Den fertigen Speicher in pfade.json eintragen, wenn dort noch keiner steht."""
        p = self.w.heim/'pfade.json'
        d = lies_json(p)
        if not isinstance(d, dict):
            return
        neu = False
        for f in ('klassisch', 'hybrid'):
            if isinstance(d.get(f), dict) and not d[f].get('warmcache'):
                d[f]['warmcache'] = str(self.w.fertig)
                neu = True
        if neu:
            schreib_json(p, d)

    # ---- alles der Reihe nach -------------------------------------------------------------------------------------
    def los(self, ab=''):
        w = self.w
        w.paket()                                                      # erst nachsehen, ob Spiel und Programm da sind: Die Pruefung der Grafikkarte dauert zwei Minuten
        w.pruefe_programm()
        w.platz(PLATZ_WEITER if self.probe or self.schritt_stand('convert').get('kennung') else PLATZ_NEU)
        self.beweis()
        w.fest = w.schalter()                                          # bis zum Ende dieselben: Stellt inzwischen jemand "M3/M4 Experimental Shader Speedup" um, mischten sich sonst zwei Saetze
        k, t0 = self.kennungen(), time.monotonic()
        offen = bool(ab)
        for name, titel in SCHRITTE:
            s = self.schritt_stand(name)
            erledigt = s.get('kennung') == k[name] and s.get('ende') and not (offen and (name == ab or name in ('check', 'publish')))
            erledigt = erledigt and not (name == 'collect' and self.varianten is None)      # erst die neue Liste sagt, welche Pipelines Korrekturen haben
            if erledigt:
                continue
            self.schritt, t = name, time.monotonic()
            if name == ab:
                w.merke(archiv='')
            if name != 'native':
                self.a.sag('note', titel+' ...', schritt=name, name=titel)
            alt = s.get('sekunden') or 0 if s.get('kennung') == k[name] and not s.get('ende') else 0     # angehalten und fortgesetzt: Zeiten zusammenzaehlen
            self.merke(name, kennung=k[name], ende=None, sekunden=alt)
            self.echt = name not in ('translate', 'convert', 'improve', 'warm')      # die anderen sagen es in gemessen()
            try:
                fertig, gesamt = getattr(self, name)(k[name])
            finally:
                sek = round(alt+time.monotonic()-t, 1)
                self.merke(name, sekunden=sek)
            self.merke(name, ende=time.strftime('%Y-%m-%d %H:%M:%S'), fertig=fertig, gesamt=gesamt, **(dict(voll=sek) if self.echt or alt else {}))
            if name == 'collect':
                k = self.kennungen()                                   # ab hier haengt alles an der Liste, die jetzt da ist
            if name != 'native':
                self.a.fortschritt(name, titel, fertig, gesamt, 0, immer=True)
        return time.monotonic()-t0

    def overlap_offen(self):
        """Fehlt eine Liste, die das Spiel nehmen koennte? Nie, solange noch niemand eine angesehen hat, und nie auf einem Chip, auf dem der Starter sie nicht
        nimmt. Vermerkt wird davon nichts: Nimmt er sie nach einem Update auch dort, macht das naechste `all` sie"""
        return bool(ueberlappung.PROVEN) and ueberlappung_chips.used(self.w.familie) and self.w.stand().get('overlap') != kurz(self.k['translate'], datei_kennung(HIER/'ueberlappung.py'))

    def overlap(self):
        """Die Liste fuer WINMAC_M4_SHADOW_LISTEN (ueberlappung.py). Uebersetzt ist schon alles, unser Programm sagt nur noch einmal, welche Datei zu welchem
        Programm gehoert. Der Starter nimmt die Liste nur, wenn sie eine angesehene ist. Rueckgabe: (ein Satz, Pruefsumme)"""
        k, dateien = self.kennungen()['translate'], {}
        if self.schritt_stand('translate').get('kennung') != k or not self.schritt_stand('translate').get('ende'):
            raise Abbruch('The shaders are not translated yet. Please run "all" first.')

        def zeile(z):
            x = ueberlappung.mapping(z)
            if x:
                dateien.setdefault(x[0], set()).add(x[1])
        self.a.sag('progress', 'Last step: listing the programs the next work need not wait for …', schritt='overlap')      # wie weit es ist, sagt unser Programm dabei nicht
        r, log = self.programm('overlap', {'WINMAC_WARM_SHADERS': 'all', 'WINMAC_SHADER_CACHE_MAP_LOG': '1', 'WINMAC_LOG': 'winmac_gpu::metal=info'}, zeile, pipelines=False)
        if r or not dateien:
            raise self.fehler('translate', log, r)
        arten = {}
        pool = mp.get_context('spawn').Pool(self.faeden, initializer=still)
        try:
            for x, art in pool.imap_unordered(ueberlappung.one, [(x, str(self.w.cache/'shaders'/d)) for x, ds in dateien.items() for d in ds], 32):
                arten.setdefault(x, set()).add(art)
            pool.close()
            pool.join()                                                # nicht gleich terminate(): Wer gerade erst startet, hoert das Signal vielleicht nicht, und dann wartet es ewig
        finally:
            pool.terminate()
        liste = {x: next(iter(a)) for x, a in arten.items() if len(a) == 1 and a <= set(ueberlappung.KINDS)}
        summe, kaputt = ueberlappung.write(self.w.ordner/ueberlappung.NAME, liste), sum(any((a or '').startswith('error') for a in x) for x in arten.values())
        self.w.merke(overlap=kurz(k, datei_kennung(HIER/'ueberlappung.py')))
        return '%s of %s programs are listed as ones the next work need not wait for%s. %s' % (
            zahl(len(liste)), zahl(len(dateien)), ', %s could not be read' % zahl(kaputt) if kaputt else '', 'Nobody has looked at this list yet, so the game does not use it.'
            if summe not in ueberlappung.PROVEN else 'Somebody has looked at this list, so the game can use it.' if ueberlappung_chips.used(self.w.familie) else
            'Somebody has looked at this list, but the game does not use it on this graphics chip yet.'), summe

    def aufraeumen(self):
        """Nur Eigenes: Wine-Profil, Zwischenspeicher von Apple mit unserem Namen."""
        for art in ('DARWIN_USER_CACHE_DIR', 'DARWIN_USER_TEMP_DIR'):
            o = sp.run(['/usr/bin/getconf', art], capture_output=True, text=True, env=SYSENV).stdout.strip()
            for name in METAL_ORDNER.values() if o else ():
                shutil.rmtree(Path(o)/name, ignore_errors=True)


def still():
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    signal.signal(signal.SIGTERM, signal.SIG_DFL)
    with contextlib.suppress(OSError):         # mit dem niedrigsten Vorrang erlaubt macOS das nicht, und mehr als still geht nicht
        os.nice(5)


# ---- Auskunft ohne Arbeit -----------------------------------------------------------------------------------------------
def status(l):
    """Was fertig ist. Startet nichts."""
    w, s = l.w, l.w.stand()
    laeuft = gesperrt(w.sperre) if w.sperre.exists() else False
    fertig_da, gesamt, text = lies_json(w.fertig/'WERKSTATT.json', {}) or {}, s.get('pipelines') or 0, ''
    aus = dict(v=1, gpu=w.kennung, laeuft=laeuft, fertig=0, gesamt=gesamt, bereit=False, klein=False, ungelesen=False, text='', ordner=str(w.fertig),
               schritte=[dict(id=n, name=t, fertig=x.get('fertig') or 0, gesamt=x.get('gesamt') or 0, sekunden=x.get('voll') or x.get('sekunden'), ende=x.get('ende'))      # voll: der letzte echte Durchgang
                         for n, t in SCHRITTE for x in [l.schritt_stand(n)] if n != 'native' or (HIER/'nativ.py').is_file()])
    try:
        k = l.kennungen()
    except Abbruch as e:
        k, text = None, str(e)
    if k:
        aktuell, aus['klein'] = l.passt(fertig_da)
        liste = l.schritt_stand('collect')
        aus['ungelesen'] = liste.get('kennung') != k['collect'] or not liste.get('ende')      # eine neue Fassung kennt vielleicht mehr Pipelines, das sagt erst das Paket
        im_bau = Merkliste.kopf(w.werk/'warm.fertig') == k['gewaermt']      # was je Pipeline erledigt ist, zaehlt auch mit neuen Korrekturen und mit einer laengeren Liste
        liste, offen = set(map(l.marke, l.alle_pipelines())), l.offen()
        nein, warm = (sum(z.endswith(e) and z.split('\t', 1)[0] in liste for z in zeilen(w.werk/n)[1:]) for n, e in (('convert.fertig', '\tno'), ('warm.fertig', '\tyes')))
        warm = warm if im_bau else 0
        aus['gesamt'] = gesamt-nein if gesamt else fertig_da.get('pipelines') or 0
        aus['fertig'] = aus['gesamt'] if aktuell else None if aus['klein'] and (l.varianten is None or not im_bau) else warm      # None: Wie viele es sind, sagt erst das Paket
        aus['bereit'] = aktuell
        if aktuell:
            text = FERTIG_NEU if aus['ungelesen'] else FERTIG
        elif aus['klein']:
            text = (KLEIN_NEU if aus['ungelesen'] else KLEIN) % l.was_fehlt()
        elif fertig_da and fertig_da.get('build') != w.geraet.get('build'):
            text = 'macOS was updated. The pipelines have to be prepared again.'
        elif fertig_da and not warm:
            text = 'The program%s changed. The shaders have to be prepared again.' % (', the game or "M3/M4 Experimental Shader Speedup"' if w.familie == 1009 else ' or the game')
        else:
            text = 'Preparation is running.' if laeuft else 'Preparation was stopped and can continue.' if s.get('schritte') else 'Shaders are not prepared for this graphics chip yet.'
    aus['text'] = text
    if aus['klein']:                                                   # wie lange noch, aus den Messungen auf diesem Mac
        rest = None if aus['ungelesen'] or not im_bau else l.rest_klein(len(offen))      # zuletzt der andere Satz (siehe auch()): Dann geht sie einmal alles durch
        if rest:
            aus['rest_s'] = round(rest)
    elif k and not aus['bereit'] and gesamt:
        da = {n: 1 << 40 for n, _ in SCHRITTE if l.schritt_stand(n).get('kennung') == k[n] and l.schritt_stand(n).get('ende')}
        rest = l.schaetzung(aus['gesamt'], dict(da, warm=max(da.get('warm', 0), aus['fertig'])))
        if rest:
            aus['rest_s'] = round(sum(x for _, x in rest))
    return aus


def bericht(l):
    s = l.w.stand()
    teile = ['%s: %s, %s' % (t, zahl(x['fertig']), dauer(x['sekunden'])) for n, t in SCHRITTE for x in [l.schritt_stand(n)] if x.get('sekunden') and x.get('fertig')]
    extra = ['improved %s of %s shader files (%s with the careful recipe, %s kept unchanged)' % tuple(map(zahl, (
        s.get('verbessert', 0), l.schritt_stand('improve').get('gesamt', 0), s.get('vorsichtig', 0), s.get('original_behalten', 0))))] if s.get('verbessert') is not None else []
    if s.get('ohne_schluessel'):
        extra.append('%s descriptions in the pack are left out: a shader is missing in it, or this version cannot name a state; the game builds those itself' % zahl(s['ohne_schluessel']))
    return teile, extra


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('tun', choices=['status', 'stand', 'all', 'alles', 'warm', 'vorwaermen', 'trial', 'proof', 'overlap', 'tidy'], metavar='status|all|warm|trial|proof|overlap|tidy')
    ap.add_argument('--json', action='store_true', help='one JSON object per line')
    ap.add_argument('--count', type=int, default=240, help='trial: number of pipelines (default 240)')
    args = ap.parse_args()
    tun = {'stand': 'status', 'alles': 'all', 'vorwaermen': 'warm'}.get(args.tun, args.tun)
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    a = Anzeige(args.json)
    try:
        l = Lauf(args.json, probe=max(20, args.count) if tun == 'trial' else 0)
        if tun == 'status':
            x = status(l)
            print(json.dumps(x, ensure_ascii=False) if args.json else '%s: %s\n%s of %s pipelines ready.%s\nFolder: %s' % (
                l.w.geraet.get('chip'), x['text'], 'All but a few' if x['fertig'] is None else zahl(x['fertig']), zahl(x['gesamt']),
                ' About %s of work left, measured on this Mac.' % dauer(x['rest_s']) if x.get('rest_s') else '', x['ordner']))
            return 0
        with allein(l.w):
            if tun == 'proof':
                l.beweis()
                return 0
            if tun == 'overlap':
                text, summe = l.overlap()
                l.aufraeumen()
                a.sag('done', text, checksum=summe)
                return 0
            if tun == 'tidy':
                vorher = frei_gb(l.w.ordner)
                if not status(l)['bereit']:
                    raise Abbruch('The shaders are not finished yet, so the intermediate files are still needed.')
                for p in (l.w.original, l.w.logs, l.w.ordner/'probe'):
                    shutil.rmtree(p, ignore_errors=True)
                l.aufraeumen()
                a.sag('done', 'Freed about %.1f GB. The finished shaders are untouched. The next "all" makes the originals again.' % max(0, frei_gb(l.w.ordner)-vorher))
                return 0
            sek = l.los('warm' if tun == 'warm' else '')
            teile, extra = bericht(l)
            if tun == 'all' and l.overlap_offen():
                try:
                    extra.append(l.overlap()[0])
                except (Abbruch, OSError) as e:                            # die Shader sind fertig, nur eine Ersparnis fehlt
                    extra.append('There is no list of programs the next work need not wait for. %s' % e)
            l.aufraeumen()
            if tun == 'trial':
                extra.append('The whole game has %s pipelines. A sample is too small to say how long they take' % zahl(l.w.stand().get('im_paket')))
                shutil.rmtree(l.w.werk, ignore_errors=True)
            a.sag('done', ('Trial finished' if tun == 'trial' else 'Shaders ready')+' (%s).\n  %s' % (dauer(sek), '\n  '.join(teile+extra)), sekunden=round(sek))
        return 0
    except (Pause, KeyboardInterrupt):
        a.sag('paused', 'Stopped. Everything finished so far is kept; the next call continues here.')
        return 3
    except Abbruch as e:
        a.sag('error', str(e))
        return 1
    except BrokenPipeError:
        raise
    except OSError as e:                                             # voller Datentraeger, fehlende Rechte
        a.sag('error', 'A file could not be read or written: %s%s' % (e.strerror or e, ' (%s)' % e.filename if e.filename else ''))
        return 1


if __name__ == '__main__':
    with contextlib.suppress(BrokenPipeError):
        sys.exit(main())
