#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Pruefungen fuer die Shader-Werkstatt, ohne Spiel, ohne Wine und ohne Grafikkarte: der ganze Ablauf an einem nachgebauten Wine.

  /usr/bin/python3 -I -B tools/shader-werkstatt/pruefen/test_werkstatt.py"""
import contextlib
import hashlib
import io
import json
import os
import re
import shutil
import signal
import struct
import subprocess as sp
import sys
import tempfile
import time
import unittest
import unittest.mock
from pathlib import Path

HIER = Path(__file__).resolve().parent
WERK = HIER.parent
REPO = HIER.parents[2]
sys.dont_write_bytecode = True
sys.path[:0] = [str(WERK/'optimierer'), str(WERK), str(REPO/'tools/einrichten')]
import bitstrom                                                      # noqa: E402
import kern                                                          # noqa: E402
import korrekturen                                                   # noqa: E402
import ueberlappung                                                  # noqa: E402
import ueberlappung_chips                                            # noqa: E402
import werkstatt                                                     # noqa: E402


class Ablauf(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        o = self.o = Path(t.name).resolve()
        self.g = kern.geraet()
        for d in ('wine/bin', 'fassung/bruecke/x86_64-unix', 'fassung/bruecke/x86_64-windows', 'spiel', 'zustand'):
            (o/d).mkdir(parents=True)
        (o/'wine/bin/wine').write_bytes((HIER/'schein_wine.py').read_bytes())
        (o/'wine/bin/wineserver').write_text('#!/bin/sh\nexit 0\n')
        for n in ('wine', 'wineserver'):
            (o/'wine/bin'/n).chmod(0o755)
        self.schein(langsam=0)
        (o/'fassung/winmac.exe').write_bytes(b'MZ WINMAC_WARM_METAL WINMAC_WARM_SHADERS')
        (o/'fassung/bruecke/x86_64-unix/winmac_metal.so').write_bytes(b'WINMAC_METAL_IR_ONLY')
        (o/'fassung/bruecke/x86_64-windows/winmac_metal.dll').write_bytes(b'MZ')
        self.bau('k1')
        (o/'spiel/shaders.rpf').write_bytes(b'paket')
        (o/'schalter.json').write_text(json.dumps(dict(WINMAC_GPU='metal', WINMAC_DXIL_PACK='/x', WINMAC_LOG='/y')))
        (o/'zustand/pfade.json').write_text(json.dumps(dict(v=1, spiel=str(o/'spiel'), spiel_exe='x.exe', klassisch=dict(
            wine=str(o/'wine'), exe=str(o/'fassung/winmac.exe'), bruecke=str(o/'fassung/bruecke')))))
        self.env = dict(os.environ, WINMAC_HYBRID_PFADE=str(o/'zustand/pfade.json'), WINMAC_WERKSTATT_SCHALTER=str(o/'schalter.json'))
        self.speicher = o/'zustand/speicher'/re.sub(r'[^A-Za-z0-9_.-]', '-', self.g['architektur'])
        self.bewiesen()

    def schein(self, **neu):
        self.s = dict(getattr(self, 's', dict(rechnen=30, zeichnen=60, pixel=20, doppelt=0, ohne=4, programme=700, familie=self.g['familie'], geht_nicht=[], absturz=[])), **neu)
        (self.o/'wine/bin/schein.json').write_text(json.dumps(self.s))

    def bau(self, schluessel, commit='c1'):
        (self.o/'fassung/fassung.json').write_text(json.dumps(dict(shader_schluessel=schluessel, commit=commit)))

    def bewiesen(self):
        """Die Rechenproben brauchen die Grafikkarte; hier gelten sie als bestanden."""
        gilt = werkstatt.kurz(self.speicher.name, self.g.get('build'), werkstatt.datei_kennung(WERK/'beweis/beweis.m'), werkstatt.datei_kennung(WERK/'beweis/soll.json'))
        kern.schreib_json(self.speicher/'beweis.json', dict(gilt=gilt, ergebnis=dict(zeros=True, short=True, reciprocal=True)))

    def ruf(self, *worte):
        r = sp.run([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), *worte, '--json'], env=self.env, capture_output=True, text=True, timeout=120)
        self.assertEqual(r.stderr, '')
        return r.returncode, [json.loads(z) for z in r.stdout.splitlines()]

    def aufrufe(self, ort='werkstatt', liste=False):
        """Was das Programm tun sollte. Der Aufruf fuer die Liste zum Ueberlappen kommt nur mit, wo es um ihn geht: `all` macht ihn erst, wenn es eine
        angesehene gibt (ueberlappung.PROVEN)"""
        p = self.speicher/ort/'aufrufe.txt'
        t = p.read_text().splitlines() if p.is_file() else []
        p.unlink(missing_ok=True)
        return [x for x in t if liste or x != 'list']

    def stand(self):
        return self.ruf('status')[1][0]

    @staticmethod
    def wie_frueher(d):
        """WERKSTATT.json, wie die Werkstatt sie schrieb, bevor es Korrekturen einzelner Programme gab"""
        return {n: x for n, x in d.items() if n not in ('basis', 'ohne', 'mit', 'auch')}

    def gemerkt(self):
        """(kennung, basis) des fertigen Speichers. Eine Version, die noch keine Korrekturen kennt, vergleicht nur die Kennung: Sie ist die ohne, sobald auch ohne alles da ist"""
        d = json.loads((self.speicher/'Warmcache/WERKSTATT.json').read_text())
        return d['kennung'], d['basis']

    def korrigiert(self, **wer):
        """Dem Spiel eine Datei mit Korrekturen mitgeben, wie der Starter es tut: {Pipeline des Schein-Pakets: ein Wort ihrer Korrektur}. Ohne Angabe keine"""
        s, p = json.loads((self.o/'schalter.json').read_text()), self.o/'korrekturen.txt'
        s.pop('WINMAC_CODE_FIXES', None)
        if wer:
            p.write_text(korrekturen.schreiben([(hashlib.md5(n.encode()).hexdigest()[:16], 64, 1, [(8, 16, [wort])], None) for n, wort in wer.items()]))
            s['WINMAC_CODE_FIXES'] = kern.fensterpfad(p)
        (self.o/'schalter.json').write_text(json.dumps(s))
        return p

    def lage(self):
        s = self.stand()
        return s['bereit'], s['klein'], s['fertig'], s['gesamt']

    def um(self, wert):
        """"M3/M4 Experimental Shader Speedup" umstellen: '1' = aus, '0' = an. Rueckgabe: die Lage danach"""
        p = self.o/'schalter.json'
        p.write_text(json.dumps(dict(json.loads(p.read_text()), WINMAC_METAL_BOUNDS=wert)))
        return self.lage()

    def test_korrekturen_nur_der_kleine_rest(self):
        """Alles ist vorbereitet, dann kommen Korrekturen fuer zwei Programme dazu: Es fehlen genau ihre Pipelines, und das steht vorher da. Danach gilt der
        Speicher mit und ohne sie, also auch nach "Go back" zu einer Version, die sie nicht kennt."""
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        self.assertEqual(self.lage(), (True, False, 90, 90))
        vorher, _ = self.gemerkt()
        self.korrigiert(c3=1, g7=1)
        self.assertEqual((self.lage(), self.stand()['text'], self.aufrufe()), ((False, True, 88, 90), werkstatt.KLEIN % werkstatt.EINZELN['korrekturen'], []))
        self.assertIn('rest_s', self.stand())                         # aus den Zeiten, die sie hier selbst gemessen hat
        zeiten = (self.speicher/'tempo.json').read_text()
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['convert 2', 'warm 2', 'warm 2'], (True, False, 90, 90)))
        self.assertEqual(self.gemerkt(), (vorher, vorher))
        self.assertEqual((self.speicher/'tempo.json').read_text(), zeiten)      # zwei Pipelines sagen nichts ueber das Tempo
        w = self.speicher/'Warmcache'
        self.assertEqual(len(list(w.glob('metal-cache-v1-f*/ir/*.ir'))), 92)
        self.korrigiert()
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []))
        self.korrigiert(g7=1, c3=1)                                    # dieselben in anderer Reihenfolge
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []))
        self.korrigiert(c3=2, g7=1)                                    # eine davon in einer neuen Fassung
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe(), self.lage()), ((False, True, 89, 90), 0, ['convert 1', 'warm 1', 'warm 1'], (True, False, 90, 90)))
        self.korrigiert(c3=1, g7=1)
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []))      # die Fassung davor ist auch noch da

    def test_korrekturen_nach_dem_update(self):
        """Der Speicher ist von einer Fassung der Werkstatt, die noch keine Korrekturen kannte: Er gilt weiter. Wie viele Pipelines es sind, sagt erst das
        Paket; bis dahin steht dort ehrlich, dass sie es nicht weiss"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        w = self.speicher/'werkstatt'
        (w/'programme.tsv').unlink()
        p = self.speicher/'Warmcache/WERKSTATT.json'
        p.write_text(json.dumps(self.wie_frueher(json.loads(p.read_text()))))
        self.assertEqual(self.lage(), (True, False, 90, 90))
        self.korrigiert(c3=1).write_text('kaputt')                     # eine Datei, die unser Programm nicht nimmt, aendert nichts, also fehlt auch nichts
        self.assertEqual(self.lage(), (True, False, 90, 90))
        self.bau('k1', 'c2')
        self.korrigiert(c3=1, g7=1)
        s = self.stand()                                               # die neue Fassung kennt vielleicht noch mehr Pipelines: wie lange es dauert, weiss sie nicht
        self.assertEqual((self.lage(), s['text'], s['ungelesen'], 'rest_s' in s), ((False, True, None, 90), werkstatt.KLEIN_NEU % werkstatt.EINZELN['korrekturen'], True, False))
        r = sp.run([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'status'], env=self.env, capture_output=True, text=True)
        self.assertIn('All but a few of 90 pipelines ready.', r.stdout)
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['index', 'shaders 0/256', 'convert 2', 'warm 2', 'warm 2'], (True, False, 90, 90)))
        (w/'programme.tsv').unlink()                                   # fehlt die Liste der Programme, liest sie das Paket noch einmal, auch wenn sonst alles beim Alten ist
        self.korrigiert(c3=2, g7=1)
        s = self.stand()
        self.assertEqual((s['text'], s['ungelesen']), (werkstatt.KLEIN % werkstatt.EINZELN['korrekturen'], False))
        self.assertGreaterEqual(s['rest_s'], 0)
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe(), self.lage()), ((False, True, None, 90), 0, ['index', 'shaders 0/256', 'convert 1', 'warm 1', 'warm 1'], (True, False, 90, 90)))
        (w/'programme.tsv').write_text('# eine aeltere Liste\n')         # gehoert nicht zu den Pipelines von heute: Sie sagt nicht, dass es hier nichts zu korrigieren gibt
        self.korrigiert(c3=3, g7=1)
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe(), self.lage()), ((False, True, None, 90), 0, ['index', 'shaders 0/256', 'convert 1', 'warm 1', 'warm 1'], (True, False, 90, 90)))
        self.korrigiert()
        self.bau('k1', 'c1')                                           # zurueck zur alten Version
        self.assertEqual(self.lage(), (True, False, 90, 90))

    def test_korrekturen_von_anfang_an(self):
        """Ein neuer Mac bereitet gleich alles mit den Korrekturen vor. Ohne sie fehlt dann der kleine Teil"""
        self.korrigiert(c3=1, g7=1)
        self.assertEqual(self.lage(), (False, False, 0, 0))
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['index', 'shaders 0/256', 'shaders all', 'convert 90', 'warm 90', 'warm 90'], (True, False, 90, 90)))
        mit, basis = self.gemerkt()
        self.assertNotEqual(mit, basis)                                # hier fehlt ohne Korrekturen noch etwas
        self.korrigiert()
        self.assertEqual(self.lage(), (False, True, 88, 90))
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['convert 2', 'warm 2', 'warm 2'], (True, False, 90, 90)))
        self.assertEqual(self.gemerkt(), (basis, basis))
        self.korrigiert(c3=1, g7=1)
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []))

    def test_korrekturen_die_nichts_aendern(self):
        """Eine Datei, die unser Programm nicht nimmt, und eine Korrektur fuer ein Programm, das in keiner Pipeline vorkommt"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        p = self.korrigiert(c3=1)
        gut = p.read_text()
        for inhalt in (gut[:-3], gut.replace('replace 8', 'replace 9'), ''):
            p.write_text(inhalt)
            self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []), inhalt)
        p.unlink()
        self.assertEqual(self.lage(), (True, False, 90, 90))
        self.korrigiert(fremd=1)
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []))

    def test_klein_ist_nur_was_klein_ist(self):
        """Fehlt mehr als die Pipelines mit Korrekturen, sagt das niemand: nach einem Update von macOS, mit einem neuen Uebersetzer oder wenn etwas verloren ging"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        self.korrigiert(c3=1, g7=1)
        self.bau('k2')
        self.assertEqual(self.lage()[:2], (False, False))
        self.bau('k1')
        p = self.speicher/'werkstatt/warm.fertig'
        alles = p.read_text()
        p.write_text('\n'.join(z for z in alles.splitlines() if not z.startswith(self.eins()))+'\n')
        self.assertEqual(self.lage(), (False, False, 87, 90))
        p.write_text(alles)
        self.assertEqual(self.lage(), (False, True, 88, 90))
        s, w = self.speicher/'werkstatt/stand.json', self.speicher/'Warmcache/WERKSTATT.json'
        s.write_text(json.dumps(dict(json.loads(s.read_text()), archiv='altes macOS')))
        w.write_text(json.dumps(dict(json.loads(w.read_text()), kennung='alt', basis='alt', build='alt')))
        self.assertEqual((self.lage()[:2], self.stand()['text']), ((False, False), 'macOS was updated. The pipelines have to be prepared again.'))
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['convert 2', 'warm 90', 'warm 90'], (True, False, 90, 90)))
        self.korrigiert()
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe(), self.lage()), ((False, True, 88, 90), 0, ['warm 2', 'warm 2'], (True, False, 90, 90)))

    def test_angehalten_und_dann_ein_update(self):
        """Was je Pipeline erledigt ist, zaehlt weiter: wenn die erste Vorbereitung halb fertig ist und ein Update Korrekturen bringt, und wenn die einer Fassung
        mit mehr Pipelines angehalten wurde. Dann ist nicht alles noch einmal zu tun, und das steht da"""
        self.assertEqual(self.ruf('all')[0], 0)
        w, p = self.speicher/'werkstatt', self.speicher/'werkstatt/warm.fertig'
        alles = p.read_text()
        self.bau('k1', 'c2')
        self.schein(zeichnen=65)
        with unittest.mock.patch.dict(os.environ, self.env):
            l = werkstatt.Lauf(True)
            l.merke('collect', kennung=l.kennungen()['collect'], ende='jetzt')
            l.collect(l.kennungen()['collect'])                        # die neue Liste ist gelesen, dann haelt jemand an
        self.assertEqual((self.lage(), self.stand()['text']), ((False, False, 90, 95), 'Preparation was stopped and can continue.'))
        self.bau('k1')
        self.schein(zeichnen=60)
        self.assertEqual(self.ruf('all')[0], 0)
        (self.speicher/'Warmcache').rename(self.o/'weg')
        halb = alles.splitlines()[:46]                                 # der Kopf und 45 Pipelines
        p.write_text('\n'.join(halb)+'\n')
        s = json.loads((w/'stand.json').read_text())
        s['schritte'] = {n: dict(x, ende=None) if n == 'warm' else x for n, x in s['schritte'].items() if n not in ('check', 'publish')}
        (w/'stand.json').write_text(json.dumps(s))
        self.assertEqual(self.lage(), (False, False, 45, 90))
        self.korrigiert(c3=1, g7=1)
        neu = sum(hashlib.md5(n.encode()).hexdigest()+'\tyes' in halb for n in ('c3', 'g7'))
        self.assertEqual((self.lage(), self.stand()['text']), ((False, False, 45-neu, 90), 'Preparation was stopped and can continue.'))

    def test_alles_und_danach_nichts_mehr(self):
        s = self.stand()
        self.assertEqual((s['bereit'], s['fertig'], s['laeuft']), (False, 0, False))
        code, z = self.ruf('all')
        self.assertEqual((code, z[-1]['art']), (0, 'done'), z[-3:])
        s = self.stand()
        self.assertEqual((s['bereit'], s['fertig'], s['gesamt']), (True, 90, 90))
        self.assertEqual([x['id'] for x in s['schritte']], ['collect', 'translate', 'convert', 'improve', 'warm', 'check', 'publish'])
        self.assertTrue(all(x['sekunden'] is not None and x['ende'] for x in s['schritte']))
        w = self.speicher/'Warmcache'
        self.assertEqual(len(list(w.glob('shaders/*/*.dxil'))), 700)
        self.assertEqual(len(list(w.glob('metal-cache-v1-f*/ir/*.ir'))), 90)
        self.assertEqual(len({k for p in w.glob('metal-cache-v1-f*/*.metallib') for k in p.read_text().split()}), 90)
        self.assertEqual(len((w/'pipelines/early-pipelines.txt').read_text().split()), 30)      # vor der ersten Fahrt: alle Rechenprogramme
        self.assertEqual(json.loads((self.o/'zustand/pfade.json').read_text())['klassisch']['warmcache'], str(w))
        self.assertEqual(self.aufrufe(), ['index', 'shaders 0/256', 'shaders all', 'convert 90', 'warm 90', 'warm 90'])
        self.assertEqual(json.loads((self.speicher/'werkstatt/stand.json').read_text())['dateien'], 30+60+20)      # die Programme, die in Pipelines vorkommen
        self.assertEqual(self.ruf('all')[0], 0)
        self.assertEqual(self.aufrufe(), [])

    def test_anhalten_und_weitermachen(self):
        self.schein(langsam=0.02)
        for n in range(4):                                           # mehrmals mitten in der Arbeit anhalten
            p = sp.Popen([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'all', '--json'], env=self.env, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
            ziel, bisher = time.monotonic()+2.5, self.speicher/'werkstatt/aufrufe.txt'
            while p.poll() is None and (time.monotonic() < ziel or not (bisher.is_file() and 'shaders all' in bisher.read_text())):      # erst muss das Paket gelesen sein ("shaders 0/256" gehoert noch dazu)
                time.sleep(0.05)
            if p.poll() is None:
                p.send_signal(signal.SIGINT if n % 2 else signal.SIGTERM)
            aus, fehler = p.communicate(timeout=30)
            self.assertIn(p.returncode, (0, 3), aus[-400:]+fehler)
            self.assertEqual(fehler, '')
            if p.returncode == 3:
                self.assertEqual(json.loads(aus.splitlines()[-1])['art'], 'paused')
                self.assertFalse((self.speicher/'Warmcache').exists())   # nie etwas Halbes
        self.schein(langsam=0)
        self.assertEqual(self.ruf('all')[0], 0)
        s = self.stand()
        self.assertEqual((s['bereit'], s['fertig']), (True, 90))
        t = self.aufrufe()
        self.assertEqual((t.count('index'), t[-1]), (1, 'warm 90'))      # gelesen wurde das Paket nur einmal

    def test_nach_einem_macos_update_nur_pipelines(self):
        self.ruf('all')
        self.aufrufe()
        p = self.speicher/'werkstatt/stand.json'
        s = json.loads(p.read_text())
        s['archiv'] = 'altes macOS'
        for n in ('warm', 'check', 'publish'):
            s['schritte'][n]['kennung'] = 'altes macOS'
        p.write_text(json.dumps(s))
        p = self.speicher/'Warmcache/WERKSTATT.json'
        p.write_text(json.dumps(dict(self.wie_frueher(json.loads(p.read_text())), kennung='alt', build='alt')))
        s = self.stand()
        self.assertEqual((s['bereit'], s['text']), (False, 'macOS was updated. The pipelines have to be prepared again.'))
        self.assertEqual(self.ruf('all')[0], 0)
        self.assertEqual(self.aufrufe(), ['warm 90', 'warm 90'])

    def test_vorwaermen_baut_nur_die_pipelines_neu(self):
        self.ruf('all')
        self.aufrufe()
        alt = {p.name for p in (self.speicher/'Warmcache').glob('metal-cache-v1-f*/*.metallib')}
        self.assertEqual(self.ruf('warm')[0], 0)
        self.assertEqual(self.aufrufe(), ['warm 90', 'warm 90'])
        self.assertFalse(alt & {p.name for p in (self.speicher/'Warmcache').glob('metal-cache-v1-f*/*.metallib')})

    def test_gelerntes_bleibt(self):
        """Was fruehere Fahrten dazugelernt haben, kommt in den naechsten fertigen Speicher"""
        self.ruf('all')
        q = self.o/('zustand/Gelernt.noindex/classic-f%d' % self.g['familie'])
        ir = 'metal-cache-v1-f%d/ir/%064d.ir' % (self.g['familie'], 7)
        for n, inhalt in ((ir, 'neu'), ('shaders/0123456789abcdef/%016x.dxil' % 9999, 'neu'), ('early-pipelines.txt', 'a'*32+'\n'), ('fremd.txt', 'x')):
            (q/n).parent.mkdir(parents=True, exist_ok=True)
            (q/n).write_text(inhalt)
        self.assertEqual(self.ruf('warm')[0], 0)
        w = self.speicher/'Warmcache'
        self.assertEqual((w/ir).read_text(), 'neu')
        self.assertEqual((w/'pipelines/early-pipelines.txt').read_text().split()[0], 'a'*32)
        self.assertEqual(len((w/'pipelines/early-pipelines.txt').read_text().split()), 31)      # die alte Liste geht nicht verloren
        self.assertFalse((w/'fremd.txt').exists())

    def test_neues_programm_ohne_neuen_uebersetzer(self):
        """Ein Update, das am Uebersetzer nichts aendert, laesst alles gelten"""
        self.ruf('all')
        self.aufrufe()
        (self.o/'fassung/winmac.exe').write_bytes(b'MZ neu WINMAC_WARM_METAL WINMAC_WARM_SHADERS')
        self.assertTrue(self.stand()['bereit'])
        self.bau('k2')                                               # neuer Uebersetzer: noch einmal, aber das Fertige wird wiederverwendet
        self.assertFalse(self.stand()['bereit'])
        self.assertEqual(self.ruf('all')[0], 0)
        self.assertEqual(self.aufrufe()[0], 'index')

    def test_neue_fassung_liest_nur_die_liste_neu(self):
        """Jede Fassung koennte die Pipelines des Pakets anders beschreiben. Gebaut wird aber nur, was in ihrer Liste neu ist. Bis dahin sagt der Stand, dass ein
        Klick noch etwas bringen kann, denn ob es so ist, weiss sie erst danach."""
        sagt = lambda: tuple(self.stand()[n] for n in ('bereit', 'ungelesen', 'text'))
        self.ruf('all')
        self.aufrufe()
        self.assertEqual(sagt(), (True, False, werkstatt.FERTIG))
        self.bau('k1', 'c2')
        self.assertEqual(sagt(), (True, True, werkstatt.FERTIG_NEU))
        self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, ['index', 'shaders 0/256']))
        self.assertEqual(sagt(), (True, False, werkstatt.FERTIG))
        self.bau('k1', 'c3')
        self.schein(zeichnen=65)
        self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, ['index', 'shaders 0/256', 'convert 5', 'warm 5', 'warm 95']))
        self.schein(zeichnen=50)                                     # weniger: Uebriges stoert nicht und zaehlt nicht mit
        self.bau('k1', 'c4')
        self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, ['index', 'shaders 0/256', 'warm 80']))
        s = self.stand()
        self.assertEqual((s['bereit'], s['fertig'], s['gesamt']), (True, 80, 80))

    def test_counts_pipelines_and_not_records(self):
        """Several lines of the list can be the same pipeline: it is built and counted once. The report says how many have no name."""
        self.schein(doppelt=7, ohne=3)
        code, z = self.ruf('all')
        self.assertEqual((code, z[-1]['art']), (0, 'done'), z[-3:])
        self.assertEqual(self.aufrufe(), ['index', 'shaders 0/256', 'shaders all', 'convert 90', 'warm 90', 'warm 90'])
        s = self.stand()
        self.assertEqual((s['bereit'], s['fertig'], s['gesamt']), (True, 90, 90))
        self.assertIn('3 descriptions in the pack are left out', ' '.join(x['text'] for x in z))

    def test_pipelines_that_share_a_pixel_program_stand_together(self):
        """Every archive has its own copies of the programs in it: a program whose pipelines were scattered would be in many archives."""
        import hashlib
        self.assertEqual(self.ruf('all')[0], 0)
        schluessel = lambda n, art: hashlib.md5(('%s%d' % (art, n)).encode()).hexdigest()
        pixel = {schluessel(i, 'g'): i % 20 for i in range(60)}
        z = [x.split('\t') for x in (self.speicher/'werkstatt/pipelines.tsv').read_text().splitlines()[1:]]
        self.assertEqual([a for _, a in z], ['compute']*30+['graphics']*60)
        order = [pixel[k] for k, a in z if a == 'graphics']
        self.assertEqual(len([1 for a, b in zip(order, order[1:]) if a != b]), 19)

    def test_private_dateien_zaehlen_nach_inhalt(self):
        a, b = self.o/'a/titel.toml', self.o/'b/titel.toml'
        for p, inhalt, bereit in ((a, 'x = 1', None), (b, 'x = 1', True), (b, 'x = 2', False)):
            p.parent.mkdir(exist_ok=True)
            p.write_text(inhalt)
            (self.o/'schalter.json').write_text(json.dumps(dict(WINMAC_GPU='metal', WINMAC_TITLE_PROFILE='Z:'+str(p).replace('/', '\\'))))
            if bereit is None:
                self.assertEqual(self.ruf('all')[0], 0)
            else:
                self.assertEqual(self.stand()['bereit'], bereit, inhalt)

    def test_notizen_von_setup_zaehlen_nicht(self):
        """Die Angaben zum Spiel, die Setup holt (einrichten/notizen.py), nennen keinen Shader. Kommen sie mit einem Update dazu oder aendern sie sich, bleibt alles
        Vorbereitete gueltig, und der Uebersetzer bekommt sie auch nicht zu sehen. Eine eigene titel.toml zaehlt wie immer"""
        geholt, eigen = self.o/'zustand/nur-lokal/notizen/titel.toml', self.o/'zustand/nur-lokal/titel.toml'
        geholt.parent.mkdir(parents=True)
        schalter = lambda p: (self.o/'schalter.json').write_text(json.dumps(dict(WINMAC_GPU='metal', **{'WINMAC_TITLE_PROFILE': kern.fensterpfad(p)} if p else {})))
        schalter(None)
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        schalter(geholt)
        for inhalt in ('eins', 'zwei'):
            geholt.write_text(inhalt)
            self.assertTrue(self.stand()['bereit'])
            self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, []))
        with unittest.mock.patch.dict(os.environ, self.env):
            self.assertEqual(kern.Werkstatt().schalter(), dict(WINMAC_GPU='metal'))
            eigen.write_text('eins')
            schalter(eigen)
            self.assertEqual(kern.Werkstatt().schalter(), dict(WINMAC_GPU='metal', WINMAC_TITLE_PROFILE=kern.fensterpfad(eigen)))
        self.assertFalse(self.stand()['bereit'])

    def test_reihenfolge_der_rechenschritte_zaehlt_wie_frueher(self):
        """Ohne eigene Angaben zum Spiel stand WINMAC_METAL_SERIAL_COMPUTE in den ersten Fassungen auf 1. Der Schalter aendert keinen Shader, also zaehlt er weiter so,
        gleich was der Starter heute sagt. Mit eigenen stand er immer auf 0"""
        eigen, geholt = self.o/'zustand/nur-lokal/titel.toml', self.o/'zustand/nur-lokal/notizen/titel.toml'
        geholt.parent.mkdir(parents=True)
        eigen.write_text('eigen')
        geholt.write_text('geholt')

        def kennung(wert, notiz=None):
            (self.o/'schalter.json').write_text(json.dumps(dict(WINMAC_GPU='metal', WINMAC_METAL_SERIAL_COMPUTE=wert, **{'WINMAC_TITLE_PROFILE': kern.fensterpfad(notiz)} if notiz else {})))
            with unittest.mock.patch.dict(os.environ, self.env):
                return kern.Werkstatt().schalter_kennung()
        frueher = kennung('1')
        self.assertEqual(frueher['WINMAC_METAL_SERIAL_COMPUTE'], '1')
        for wert, notiz in (('direct', None), ('0', None), ('direct', geholt), ('0', geholt)):
            self.assertEqual(kennung(wert, notiz), frueher, (wert, notiz))
        self.assertEqual(kennung('0', eigen)['WINMAC_METAL_SERIAL_COMPUTE'], '0')

    def test_versteckte_dateien_zaehlen_nicht(self):
        """Oeffnet jemand den Ordner der Raytracing-Programme im Finder, legt der eine .DS_Store dazu. In der ersten Fassung zaehlte sie mit: Was damals
        vorbereitet wurde, gilt weiter, solange sie so bleibt."""
        ordner, ds = self.o/'ersatz', self.o/'ersatz/.DS_Store'
        ordner.mkdir()
        (ordner/'a.dxil').write_text('eins')
        (self.o/'schalter.json').write_text(json.dumps(dict(WINMAC_GPU='metal', WINMAC_SHADER_REPLACE_DIR=kern.fensterpfad(ordner))))
        self.assertEqual(self.ruf('all')[0], 0)
        for inhalt in ('x', 'y'):
            ds.write_text(inhalt)
            self.assertTrue(self.stand()['bereit'])
        (ordner/'a.dxil').write_text('zwei')
        self.assertFalse(self.stand()['bereit'])
        self.assertEqual(self.ruf('all')[0], 0)
        echt = kern.Werkstatt.schalter_kennung
        with unittest.mock.patch.dict(os.environ, self.env), unittest.mock.patch.object(kern.Werkstatt, 'schalter_kennung', lambda w, alle=True, **anders: echt(w, True, **anders)):
            l = werkstatt.Lauf(True)                                   # derselbe Speicher, so wie ihn die erste Fassung hinterlassen haette
            k, p = l.kennungen(), l.w.fertig/'WERKSTATT.json'
            l.w.merke(schritte={n: dict(s, kennung=k[n]) for n, s in l.w.stand()['schritte'].items()})
            kern.schreib_json(p, dict(self.wie_frueher(kern.lies_json(p)), kennung=k['publish']))
        self.aufrufe()
        self.assertEqual((self.stand()['bereit'], self.ruf('all')[0], self.aufrufe()), (True, 0, []))
        ds.write_text('z')                                             # jetzt aendert der Finder sie: einmal noch, danach nie wieder
        self.assertFalse(self.stand()['bereit'])
        self.assertEqual(self.ruf('all')[0], 0)
        ds.unlink()
        self.assertTrue(self.stand()['bereit'])

    def satz(self, marke=True, **wer):
        """Ein Satz Raytracing-Programme im Ordner ersatz: {Pipeline des Schein-Pakets: ihr Inhalt}. Mit `marke` baut ihn Setup und schreibt seine Marke dazu, wie
        einrichten.py (strahlen_bauen). Rueckgabe: der Ordner"""
        o, neu = self.o/'ersatz', self.o/'ersatz.neu'
        neu.mkdir()
        for n, x in wer.items():
            for ende in ('dxil', 'm5opt.dxil', 'views'):
                (neu/('%s.compute.%s' % (hashlib.md5(n.encode()).hexdigest()[:16], ende))).write_text('%s %s' % (x, ende) if ende != 'views' else '0 0 0\n')
        if marke:
            basis = kern.basis_fuer(o)
            kern.schreib_json(neu/kern.GEBAUT, dict(v=2, stand=str(sorted(wer.items())), dateien=kern.satz(neu), **(dict(basis=basis) if basis else {})))
        shutil.rmtree(self.o/'ersatz.alt', ignore_errors=True)
        if o.exists():
            o.rename(self.o/'ersatz.alt')
        neu.rename(o)
        p = self.o/'schalter.json'
        p.write_text(json.dumps(dict(json.loads(p.read_text()), WINMAC_SHADER_REPLACE_DIR=kern.fensterpfad(o))))
        return o

    def test_raytracing_neu_gebaut(self):
        """Alles ist vorbereitet, dann baut ein Update die Raytracing-Programme neu. Zwei von dreien sind anders: Es fehlen genau ihre Pipelines, das steht da, und
        alle uebrigen gelten weiter. Auch nach weiteren Updates, zurueck zum Satz von vorher und mit einer Korrektur dazu"""
        o, raytracing = self.satz(c1='a', c2='a', c3='a'), werkstatt.KLEIN % werkstatt.EINZELN['raytracing']
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        self.assertEqual(self.lage(), (True, False, 90, 90))
        vorher, _ = self.gemerkt()
        self.satz(c1='a', c2='b', c3='b')
        self.assertEqual((self.lage(), self.stand()['text'], self.aufrufe()), ((False, True, 88, 90), raytracing, []))
        self.assertGreater(self.stand()['rest_s'], 0)
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['convert 2', 'warm 2', 'warm 2'], (True, False, 90, 90)))
        self.assertEqual((self.gemerkt(), self.ruf('all')[0], self.aufrufe()), ((vorher, vorher), 0, []))
        self.bau('k1', 'c2')                                           # eine neue Fassung liest nur die Liste neu
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, ['index', 'shaders 0/256']))
        self.satz(c1='a', c2='b', c3='c')                              # das naechste Update aendert nur eines
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe(), self.lage()), ((False, True, 89, 90), 0, ['convert 1', 'warm 1', 'warm 1'], (True, False, 90, 90)))
        self.korrigiert(c3=1, g7=1)                                    # eine Korrektur fuer eines davon und fuer ein anderes Programm
        self.assertEqual(self.lage(), (False, True, 88, 90))
        self.assertEqual(self.stand()['text'], werkstatt.KLEIN % ' and '.join(werkstatt.EINZELN.values()))
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['convert 2', 'warm 2', 'warm 2'], (True, False, 90, 90)))
        self.korrigiert()
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []))
        self.satz(c1='a', c2='a', c3='a')                              # wieder derselbe Inhalt wie ganz am Anfang
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []))
        shutil.rmtree(o)                                               # und der Ordner von damals, Datei fuer Datei: So sieht ihn eine Version, die das hier noch nicht kennt
        self.satz(c1='a', c2='a', c3='a')
        self.assertNotIn('basis', kern.lies_json(o/kern.GEBAUT))
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), 0, []))

    def test_raytracing_neu_gebaut_vor_dem_vorbereiten(self):
        """Wer vorher noch nichts vorbereitet hatte, bereitet einmal alles vor. Und wer seinen eigenen Satz hinlegt, bei dem zaehlt jede Datei darin"""
        self.satz(c1='a', c2='a')
        self.satz(c1='a', c2='b')
        self.assertEqual(self.lage(), (False, False, 0, 0))
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['index', 'shaders 0/256', 'shaders all', 'convert 90', 'warm 90', 'warm 90'], (True, False, 90, 90)))
        o = self.satz(c1='a', c2='c')
        self.assertEqual((self.lage(), self.ruf('all')[0], self.aufrufe()), ((False, True, 89, 90), 0, ['convert 1', 'warm 1', 'warm 1']))
        next(o.glob('*.m5opt.dxil')).write_text('von Hand')            # neben unserer Marke zaehlt, was wirklich da liegt
        self.assertEqual(self.lage(), (False, True, 89, 90))
        self.satz(marke=False, c1='mein', c2='mein')
        self.assertEqual(self.lage()[:2], (False, False))
        self.assertEqual((self.ruf('all')[0], self.lage()), (0, (True, False, 90, 90)))
        self.satz(marke=False, c1='mein', c2='anders')                 # wie bisher: Bei einem eigenen Satz zaehlt der ganze Ordner
        self.assertEqual(self.lage()[:2], (False, False))

    def test_raytracing_neu_gebaut_mit_zwei_saetzen(self):
        """Beide Saetze ("M3/M4 Experimental Shader Speedup" an und aus) sind fertig, dann baut ein Update die Raytracing-Programme neu: Jedem fehlen nur diese"""
        self.satz(c1='a', c2='a')
        for wert in '10':
            self.um(wert)
            self.assertEqual(self.ruf('all')[0], 0)
        self.assertEqual((self.um('1'), self.um('0')), ((True, False, 90, 90),)*2)
        self.satz(c1='b', c2='a')
        for wert in '01':
            self.assertEqual((self.um(wert)[:2], self.stand()['text']), ((False, True), werkstatt.KLEIN % werkstatt.EINZELN['raytracing']), wert)
        for wert in '01':
            self.um(wert)
            self.assertEqual((self.ruf('all')[0], self.lage()), (0, (True, False, 90, 90)), wert)
        self.assertEqual((self.um('0'), self.um('1')), ((True, False, 90, 90),)*2)
        w = self.speicher/'Warmcache'
        self.assertEqual((len(list(w.glob('shaders/*/*.dxil'))), len(list(w.glob('metal-cache-v1-f*/ir/*.ir')))), (2*700, 2*91))

    def test_raytracing_neu_gebaut_mit_datei_des_finders(self):
        """Vorbereitet, als eine .DS_Store im Ordner noch mitzaehlte. Der neue Ordner hat keine, und trotzdem fehlen nur die neuen Programme"""
        (self.satz(c1='a', c2='a')/'.DS_Store').write_text('x')
        self.assertEqual(self.ruf('all')[0], 0)
        echt = kern.Werkstatt.schalter_kennung
        with unittest.mock.patch.dict(os.environ, self.env), unittest.mock.patch.object(kern.Werkstatt, 'schalter_kennung', lambda w, alle=True, **anders: echt(w, True, **anders)):
            l = werkstatt.Lauf(True)
            k, p = l.kennungen(), l.w.fertig/'WERKSTATT.json'
            l.w.merke(schritte={n: dict(s, kennung=k[n]) for n, s in l.w.stand()['schritte'].items()})
            kern.schreib_json(p, dict(self.wie_frueher(kern.lies_json(p)), kennung=k['publish']))
        self.aufrufe()
        self.assertTrue(self.stand()['bereit'])
        self.satz(c1='a', c2='b')
        self.assertEqual(self.lage()[:2], (False, True))

    def test_die_maus_zaehlt_nicht(self):
        """Der Schalter der Maus aendert keinen Shader: Was mit ihm auf 0 vorbereitet wurde, gilt mit 1 weiter und umgekehrt. Auch was eine Fassung
        vorbereitet hat, die ihn mitzaehlte"""
        maus = lambda wert: (self.o/'schalter.json').write_text(json.dumps(dict(WINMAC_GPU='metal', WINMAC_MOUSE_PAD=wert)))
        maus('0')
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        maus('1')
        self.assertEqual((self.stand()['bereit'], self.ruf('all')[0], self.aufrufe()), (True, 0, []))
        echt = kern.Werkstatt.schalter_kennung
        with unittest.mock.patch.dict(os.environ, self.env), unittest.mock.patch.object(kern.Werkstatt, 'schalter_kennung', lambda w, **anders: echt(w, WINMAC_MOUSE_PAD='1')):
            l = werkstatt.Lauf(True)                                   # derselbe Speicher, so wie ihn die Fassung vom 25.12.2026, 04:41 Uhr hinterlassen haette
            k, p = l.kennungen(), l.w.fertig/'WERKSTATT.json'
            l.w.merke(schritte={n: dict(s, kennung=k[n]) for n, s in l.w.stand()['schritte'].items()})
            kern.schreib_json(p, dict(self.wie_frueher(kern.lies_json(p)), kennung=k['publish']))
        self.assertEqual((self.stand()['bereit'], self.ruf('all')[0], self.aufrufe()), (True, 0, []))

    def test_zwei_saetze_nebeneinander(self):
        """Auf M3 und M4 aendert "M3/M4 Experimental Shader Speedup" (WINMAC_METAL_BOUNDS) fast jeden Shader. Wer es einschaltet, dem fehlt alles, nur die Liste der Pipelines gilt
        weiter. Danach liegen beide Saetze da: Zurueck und wieder hin kostet nichts, bis dem Speicher etwas von einem fehlt"""
        um = self.um
        um('1')
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        self.assertEqual((um('0'), self.stand()['ungelesen']), ((False, False, 0, 90), False))
        self.assertIn('changed. The shaders have to be prepared again.', self.stand()['text'])
        self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, ['shaders all', 'convert 90', 'warm 90', 'warm 90']))
        for wert in '0101':
            self.assertEqual((um(wert), self.stand()['text']), ((True, False, 90, 90), werkstatt.FERTIG), wert)
        w = self.speicher/'Warmcache'
        self.assertEqual((len(list(w.glob('shaders/*/*.dxil'))), len(list(w.glob('metal-cache-v1-f*/ir/*.ir')))), (2*700, 2*90))
        self.korrigiert(c3=1)                                          # was dann noch fehlt, gilt fuer jeden Satz einzeln
        self.assertEqual((self.ruf('all')[0], self.lage(), um('0'), self.stand().get('rest_s')), (0, (True, False, 90, 90), (False, True, None, 90), None))
        self.korrigiert()
        self.assertEqual(um('0'), (True, False, 90, 90))
        next((self.speicher/'werkstatt').rglob('shaders/*ohne-pruefung/*.dxil')).unlink()
        um('1')
        self.assertEqual((self.ruf('all')[0], self.lage()[0], um('0')[0]), (0, True, False))

    def test_umgestellt_waehrend_sie_arbeitet(self):
        """Das geht: im Fenster, wenn sie im Terminal laeuft, und mit `start --m5-shaders`. Sie baut den Satz fertig, mit dem sie begonnen hat. Sonst laege von
        jedem nur ein Teil im Speicher, und der erste gaelte als fertig"""
        for anfang, danach in ('10', '01'):
            self.schein(umstellen='')
            self.um(anfang)
            self.schein(umstellen=danach)
            self.assertEqual(self.ruf('all')[0], 0)
            w = self.speicher/'Warmcache'
            da = [x for p in w.glob('metal-cache-v1-f*/*.metallib') for x in p.read_text().split()]
            self.assertEqual((len(da), len(set(da)), all(x.endswith('ohne-pruefung') == (anfang == '0') for x in da)), (90, 90, True))
            self.assertEqual((self.lage()[0], self.um(anfang)[0]), (False, True))
            for ordner in (w, self.speicher/'werkstatt'):              # fuer den zweiten Durchgang von vorn
                shutil.rmtree(ordner)

    def test_was_nicht_geht_haelt_nichts_auf(self):
        self.schein(geht_nicht=[hashlib.md5(b'c3').hexdigest(), hashlib.md5(b'g7').hexdigest()])
        self.assertEqual(self.ruf('all')[0], 0)
        s = self.stand()
        self.assertEqual((s['bereit'], s['fertig'], s['gesamt']), (True, 88, 88))

    def test_eine_boese_pipeline_haelt_nichts_auf(self):
        """Bricht das Programm an einer Pipeline ab, wird genau sie gefunden und ausgelassen"""
        self.schein(absturz=[hashlib.md5(b'g7').hexdigest()])
        code, z = self.ruf('all')
        self.assertEqual((code, z[-1]['art']), (0, 'done'), z[-3:])
        self.assertEqual(sum('makes the program stop' in x['text'] for x in z), 1)
        s = self.stand()
        self.assertEqual((s['bereit'], s['fertig'], s['gesamt']), (True, 89, 89))

    def test_alles_bricht_ab(self):
        """Liegt es nicht an einer einzelnen Pipeline, endet die Werkstatt mit einer klaren Meldung statt endlos zu teilen"""
        self.schein(absturz=[hashlib.md5(('%s%d' % (a, n)).encode()).hexdigest() for a, m in (('c', 30), ('g', 60)) for n in range(m)])
        code, z = self.ruf('all')
        self.assertEqual((code, z[-1]['art']), (1, 'error'))
        self.assertIn('did not finish (code 9)', z[-1]['text'])
        self.assertFalse((self.speicher/'Warmcache').exists())

    def test_wer_zu_lange_schweigt_wird_beendet(self):
        with unittest.mock.patch.dict(os.environ, self.env):
            w = kern.Werkstatt()
            self.schein(langsam=30)
            (self.o/'liste').write_text(self.eins()+'\n')
            t = time.monotonic()
            r, _ = w.wine('stille', ['translate', '--cache', kern.fensterpfad(w.paket())],
                          dict(WINMAC_WARM_METAL='part', WINMAC_WARM_METAL_LIST=kern.fensterpfad(self.o/'liste')), stille=1)
        self.assertEqual(r, 124)
        self.assertLess(time.monotonic()-t, 20)

    @staticmethod
    def eins():
        return hashlib.md5(b'c0').hexdigest()

    def test_probe_veroeffentlicht_nichts(self):
        code, z = self.ruf('trial', '--count', '40')
        self.assertEqual((code, z[-1]['art']), (0, 'done'), z[-2:])
        self.assertFalse((self.speicher/'Warmcache').exists())
        self.assertFalse((self.speicher/'probe').exists())
        self.assertFalse(self.stand()['bereit'])

    def test_nur_echte_arbeit_zaehlt_als_messung(self):
        """Weder die kleine Probe noch ein Durchgang, der alles schon vorfindet, sagt, wie lange dieser Mac fuer alles braucht"""
        tempo = lambda: json.loads((self.speicher/'tempo.json').read_text())
        self.schein(programme=20000, rechnen=3000, zeichnen=9000)
        code, z = self.ruf('trial', '--count', '60')
        self.assertEqual(code, 0, z[-2:])
        self.assertIn('The whole game has 12,000 pipelines', z[-1]['text'])
        self.assertFalse((self.speicher/'tempo.json').exists())
        self.assertNotIn('rest_s', self.stand())
        self.schein(programme=700, rechnen=30, zeichnen=60)
        self.assertEqual(self.ruf('all')[0], 0)
        t, s = tempo(), {x['id']: x['sekunden'] for x in self.stand()['schritte']}
        self.assertEqual(set(t), {'translate', 'convert', 'improve', 'warm', 'check'})
        self.assertTrue(all(x['je_stueck'] >= 0 and x['anlauf'] >= 0 for x in t.values()))
        self.bau('k2')                                               # neuer Uebersetzer, gleiche Dateien: nachsehen geht schnell und sagt nichts
        self.assertGreater(self.stand()['rest_s'], 0)
        self.assertEqual(self.ruf('all')[0], 0)
        n, z = tempo(), {x['id']: x['sekunden'] for x in self.stand()['schritte']}
        for was in ('translate', 'convert', 'improve', 'warm'):
            self.assertEqual((n[was], z[was]), (t[was], s[was]), was)

    def test_aufraeumen_und_danach_wieder_verbessern(self):
        self.assertEqual(self.ruf('tidy')[0], 1)                     # noch nicht fertig: nichts loeschen
        self.ruf('all')
        self.assertEqual(self.ruf('tidy')[0], 0)
        self.assertFalse((self.speicher/'werkstatt/original').exists())
        self.assertTrue(self.stand()['bereit'])
        self.aufrufe()
        k = json.loads((self.speicher/'beweis.json').read_text())
        k['ergebnis']['short'] = False                                # andere Optimierer: die Originale werden wieder gebraucht
        (self.speicher/'beweis.json').write_text(json.dumps(k))
        self.assertEqual(self.ruf('all')[0], 0)
        self.assertEqual(self.aufrufe()[0], 'convert 90')
        self.assertEqual(len(list((self.speicher/'werkstatt/original').glob('*.ir'))), 90)

    def test_liste_zum_ueberlappen(self):
        """`overlap` schreibt, was die Regel unter den uebersetzten Programmen findet. Das Spiel bekommt die Liste erst, wenn jemand sie angesehen hat, und auch
        dann bleibt der fertige Speicher gueltig"""
        self.assertEqual(self.ruf('overlap')[1][-1]['text'], 'The shaders are not translated yet. Please run "all" first.')
        code, z = self.ruf('all')
        self.assertEqual(code, 0)
        macht = bool(ueberlappung.PROVEN) and ueberlappung_chips.used(self.g['familie'])       # wo sie niemand nimmt, macht `all` keine
        # Sie dauert laenger als mancher Schritt davor. Ohne eine Zeile dazu stuende im Fenster so lange, der Schritt davor sei fertig
        self.assertEqual(('Last step' in [x for x in z if x['art'] == 'progress'][-1]['text'], z[-1]['art']), (macht, 'done'), z[-3:])
        self.assertEqual(self.aufrufe(), ['index', 'shaders 0/256', 'shaders all', 'convert 90', 'warm 90', 'warm 90'])
        p, programme = self.speicher/'overlap.txt', self.speicher/'werkstatt/cache/shaders/0123456789abcdef'
        self.assertEqual(p.exists(), macht)
        for i, inhalt in ((3, erfunden(5, ['storeOutput.f32', 'rawBufferLoad.f32'], farben=1)), (4, erfunden(5, ['textureStore.f32'], farben=1)),
                          (5, erfunden(7, WAEHLT)), (6, erfunden(5, ['sample.f32']))):
            (programme/('%016x.dxil' % i)).write_bytes(inhalt)
        code, z = self.ruf('overlap')
        self.assertEqual((code, z[-1]['art']), (0, 'done'), z)
        self.assertRegex(z[-1]['text'], r'^3 of 700 programs .*\. Nobody has looked at this list yet, so the game does not use it\.$')
        self.assertEqual([x for x in p.read_text().splitlines() if x[0] != '#'], ['color %016x' % 3, 'depth %016x' % 6, 'pick %016x' % 5])
        self.assertEqual(z[-1]['checksum'], ueberlappung.checksum(p.read_text()))
        self.assertEqual(self.aufrufe(liste=True), ['list'])
        s = json.loads((self.o/'schalter.json').read_text())
        (self.o/'schalter.json').write_text(json.dumps(dict(s, WINMAC_M4_SHADOW_LISTEN=str(p))))
        self.assertTrue(self.stand()['bereit'])                        # sie aendert keinen Shader
        (self.o/'eigene.txt').write_text('')
        (self.o/'schalter.json').write_text(json.dumps(dict(s, WINMAC_M4_SHADOW_LISTEN=str(self.o/'eigene.txt'))))
        self.assertFalse(self.stand()['bereit'])                       # eine eigene zaehlt wie bisher
        (self.o/'schalter.json').write_text(json.dumps(s))
        (programme/('%016x.dxil' % 7)).write_bytes(erfunden(7, WAEHLT)[:200])
        self.assertIn(', 1 could not be read.', self.ruf('overlap')[1][-1]['text'])

    def test_all_macht_die_liste_wenn_es_eine_angesehene_gibt(self):
        with unittest.mock.patch.dict(os.environ, self.env), unittest.mock.patch.object(ueberlappung, 'PROVEN', ('x',)):
            l = werkstatt.Lauf(True)
            l.kennungen()
            l.w.familie = 1010
            self.assertTrue(l.overlap_offen())
            l.w.merke(overlap=werkstatt.kurz(l.k['translate'], werkstatt.datei_kennung(WERK/'ueberlappung.py')))
            self.assertFalse(l.overlap_offen())
            l.k['translate'] = 'andere Programme'
            self.assertTrue(l.overlap_offen())
            with unittest.mock.patch.object(ueberlappung, 'PROVEN', ()):
                self.assertFalse(l.overlap_offen())

    def test_auf_m3_und_m4_wartet_niemand_auf_die_liste(self):
        """Der Starter nimmt sie dort nicht, also macht `all` sie nicht. Nimmt eine spaetere Fassung sie dort, holt das naechste `all` sie nach, auch wenn sonst alles
        fertig ist. Wer sie selbst verlangt, bekommt sie und liest, dass das Spiel sie nicht nimmt"""
        def alles(nicht):
            aus = io.StringIO()
            with unittest.mock.patch.dict(os.environ, self.env), unittest.mock.patch.object(sys, 'argv', ['werkstatt.py', 'all', '--json']), contextlib.redirect_stdout(aus), \
                    unittest.mock.patch.object(ueberlappung, 'PROVEN', ('x',)), unittest.mock.patch.object(ueberlappung_chips, 'NOT_YET', nicht):
                self.assertEqual(werkstatt.main(), 0, aus.getvalue())
            return self.aufrufe(liste=True)
        self.addCleanup(signal.signal, signal.SIGTERM, signal.getsignal(signal.SIGTERM))
        hier = self.g['familie']
        self.assertNotIn('list', alles((hier,)))
        self.assertFalse((self.speicher/'overlap.txt').exists())
        self.assertEqual((alles((hier,)), alles(()), alles(())), ([], ['list'], []))
        self.assertTrue((self.speicher/'overlap.txt').is_file())
        with unittest.mock.patch.dict(os.environ, self.env), unittest.mock.patch.object(ueberlappung_chips, 'NOT_YET', (hier,)), contextlib.redirect_stdout(io.StringIO()):
            l = werkstatt.Lauf(True)
            summe = ueberlappung.checksum((self.speicher/'overlap.txt').read_text())
            with unittest.mock.patch.object(ueberlappung, 'PROVEN', (summe,)):
                self.assertRegex(l.overlap()[0], 'the game does not use it on this graphics chip yet')
        self.assertEqual([ueberlappung_chips.used(f) for f in (1007, 1008, 1009, 1010)], [True, True, False, True])

    def test_ohne_die_liste_ist_all_trotzdem_fertig(self):
        """Die Liste kommt nach den Shadern. Scheitert nur sie, zum Beispiel an einem vollen Datentraeger, ist `all` kein Fehler: Es sagt, was fehlt"""
        self.addCleanup(signal.signal, signal.SIGTERM, signal.getsignal(signal.SIGTERM))
        for fehler in (werkstatt.Abbruch('Why it failed.'), OSError(28, 'Why it failed.')):
            aus = io.StringIO()
            with unittest.mock.patch.dict(os.environ, self.env), unittest.mock.patch.object(sys, 'argv', ['werkstatt.py', 'all', '--json']), \
                    unittest.mock.patch.multiple(werkstatt.Lauf, los=lambda *_: 1, overlap_offen=lambda _: True, overlap=unittest.mock.Mock(side_effect=fehler)), \
                    contextlib.redirect_stdout(aus):
                self.assertEqual(werkstatt.main(), 0)
            z = json.loads(aus.getvalue().splitlines()[-1])
            self.assertEqual(z['art'], 'done', z)
            self.assertRegex(z['text'], r'^Shaders ready(?s:.*)There is no list of programs .*Why it failed\.')

    def test_nie_zweimal_und_nie_neben_dem_spiel(self):
        for sperre, text in ((self.speicher/'werkstatt/sperre', 'already running'), (self.o/'zustand/starter.lock', 'game is running')):
            sperre.parent.mkdir(parents=True, exist_ok=True)
            h = sp.Popen([sys.executable, '-I', '-c', 'import fcntl,sys\nf=open(sys.argv[1],"a+")\nfcntl.flock(f,fcntl.LOCK_EX)\nprint(1,flush=True)\nsys.stdin.read()', str(sperre)], stdin=sp.PIPE, stdout=sp.PIPE)
            try:
                h.stdout.readline()
                code, z = self.ruf('all')
                self.assertEqual((code, z[-1]['art']), (1, 'error'))
                self.assertIn(text, z[-1]['text'])
            finally:
                h.communicate()

    def test_ohne_schreibrecht_ein_klarer_satz(self):
        (self.speicher/'werkstatt').mkdir(parents=True, exist_ok=True)
        (self.speicher/'werkstatt').chmod(0o500)
        try:
            code, z = self.ruf('all')
        finally:
            (self.speicher/'werkstatt').chmod(0o700)
        self.assertEqual((code, z[-1]['art']), (1, 'error'), z[-1:])
        self.assertIn('Permission denied', z[-1]['text'])

    def test_ohne_spiel_ein_klarer_satz(self):
        """Der Satz kommt sofort, nicht erst nach zwei Minuten Pruefung der Grafikkarte. Dasselbe gilt fuer unser Programm."""
        (self.speicher/'beweis.json').unlink()
        paket, zustand, exe = self.o/'spiel/shaders.rpf', self.o/'zustand/pfade.json', self.o/'fassung/winmac.exe'
        gewaehlt = zustand.read_text()

        def nicht_gewaehlt():
            paket.write_bytes(b'paket')
            zustand.write_text(json.dumps(dict(json.loads(gewaehlt), spiel=None)))

        def nicht_gebaut():
            zustand.write_text(gewaehlt)
            exe.unlink()
        for fehlt, satz in ((paket.unlink, 'Choose the game'), (nicht_gewaehlt, 'Choose the game'), (nicht_gebaut, 'Run Setup first')):
            fehlt()
            for was in ('all', 'warm', 'trial'):
                code, z = self.ruf(was)
                self.assertEqual((code, z[-1]['art']), (1, 'error'))
                self.assertIn(satz, z[-1]['text'])
                self.assertFalse([x for x in z if 'graphics chip' in x['text']], z)
            self.assertIn(satz, self.stand()['text'])
        self.assertFalse((self.speicher/'beweis.json').exists())


WAEHLT = ['atomicBinOp.i32', 'bufferStore.f32', 'bufferStore.i32', 'getDimensions', 'textureLoad.f32', 'rawBufferLoad.f32', 'cbufferLoadLegacy.i32']


def erfunden(stufe, arbeit, farben=0, worte=None, dazu=()):
    """Eine Datei des Shader-Speichers um ein Programm, das es nicht gibt: Es nennt diese Arbeitsschritte. Mit `worte` speichert sein Rumpf sie einmal, mit
    `dazu` stehen auch diese Befehle darin."""
    B, S = bitstrom.Block, lambda code, *v: bitstrom.Satz(3, code, list(v))
    namen, m, t = ['main', *('dx.op.'+x for x in arbeit)], B(8, 3), B(17, 4)
    t.teile = [S(1, 4), S(2), S(7, 32), S(21, 0, 0), S(21, 0, 0, *[1]*10)]                  # nichts, eine ganze Zahl, main, ein Speichern
    m.teile = [S(1, 1), t]+[S(8, 3 if i else 2, 0, i > 0, 0, 0, 0, 0, 0) for i in range(len(namen))]
    if worte is not None:
        zahlen, n = [140, 9, *worte, 15, 4], len(namen)
        c, f = B(11, 4), B(12, 4)
        c.teile = [S(1, 1)]+[S(4, x*2) for x in zahlen]
        n += len(zahlen)
        speichern = S(34, 0, 1 << 15, 3, n-1, *(n-len(namen)-x for x in (0, 1, 1, 1, 2, 3, 4, 5, 6, 7)))
        f.teile = [S(1, 1), speichern, *(S(*x) for x in dazu), S(10)]
        m.teile += [c, f]
    v = B(14, 4)
    v.teile = [S(1, i, *x.encode()) for i, x in enumerate(namen)]
    m.teile.append(v)
    code = bitstrom.bytes_(bitstrom.schreibe([m]))
    aus = b''.join(struct.pack('<8I', 0, 8+32*farben, i, 0, 3, i, 15, 0) for i in range(farben))+b'SV_TARGET\0'
    beide = ((b'DXIL', struct.pack('<2I4s3I', 0x60, len(code)//4+6, b'DXIL', 0x102, 16, len(code))+code), (b'OSG1', struct.pack('<2I', farben, 8)+aus))
    anfang, tafel, inhalt = 32+4*len(beide), [], b''
    for name, x in beide:
        tafel.append(anfang+len(inhalt))
        inhalt += name+struct.pack('<I', len(x))+x
    alles = b'DXBC'+bytes(16)+struct.pack('<3I', 1, anfang+len(inhalt), len(beide))+struct.pack('<%dI' % len(beide), *tafel)+inhalt
    return b'VSH2'+struct.pack('<2I', stufe, len(alles))+alles


class Ueberlappung(unittest.TestCase):
    """Die Regel, hinter welchen Programmen die naechste Arbeit frueher anfangen darf (ueberlappung.py), an erfundenen Programmen"""
    def test_zeichnen(self):
        for soll, arbeit, farben in (('depth', [], 0), ('color', ['storeOutput.f32'], 1), ('color', ['sample.f32', 'rawBufferLoad.f32', 'textureLoad.f32'], 8),
                                     (None, ['bufferLoad.f32'], 1), (None, ['textureStore.f32'], 1), (None, ['rawBufferStore.i32'], 0), (None, ['bufferStore.f32'], 1),
                                     (None, ['atomicBinOp.i32'], 1), (None, ['atomicCompareExchange.i32'], 0), (None, ['bufferUpdateCounter'], 0),
                                     (None, ['textureStoreSample.f32'], 1), (None, ['writeSamplerFeedback'], 0)):
            self.assertEqual(ueberlappung.kind(erfunden(5, arbeit, farben)), soll, arbeit)

    def test_auswaehlen(self):
        self.assertEqual(ueberlappung.kind(erfunden(7, WAEHLT)), 'pick')
        for zu in ('sampleLevel.f32', 'textureGather.f32', 'bufferLoad.i32', 'rawBufferStore.i32', 'textureStore.f32', 'atomicCompareExchange.i32'):
            self.assertIsNone(ueberlappung.kind(erfunden(7, WAEHLT+[zu])), zu)
        for x in WAEHLT[:5]:
            self.assertIsNone(ueberlappung.kind(erfunden(7, [y for y in WAEHLT if y != x])), x)
        for stufe in (4, 5, 6):                                        # dieselbe Arbeit an anderer Stelle
            self.assertIsNone(ueberlappung.kind(erfunden(stufe, WAEHLT)), stufe)

    def test_zaehler_zuruecksetzen(self):
        speichert = ['rawBufferStore.i32']
        self.assertEqual(ueberlappung.kind(erfunden(7, speichert, worte=(0, 1, 1, 0))), 'pick')
        self.assertEqual(ueberlappung.kind(erfunden(7, speichert+['cbufferLoadLegacy.i32'], worte=(0, 1, 1, 0))), 'pick')
        for worte in ((0, 0, 0, 0), (1, 1, 1, 0), (0, 1, 1, 1), (0, 1, 2, 0)):
            self.assertIsNone(ueberlappung.kind(erfunden(7, speichert, worte=worte)), worte)
        self.assertIsNone(ueberlappung.kind(erfunden(7, speichert)))   # ohne Rumpf
        self.assertIsNone(ueberlappung.kind(erfunden(7, speichert+['rawBufferLoad.i32'], worte=(0, 1, 1, 0))))
        self.assertIsNone(ueberlappung.kind(erfunden(7, speichert, worte=(0, 1, 1, 0), dazu=[(11, 0)])))      # es kann springen
        n = 1+8+1                                                      # main, das Speichern, seine Zahlen
        self.assertIsNone(ueberlappung.kind(erfunden(7, speichert, worte=(0, 1, 1, 0), dazu=[(34, 0, 1 << 15, 3, n-1, *[n-2]*10)])))      # es speichert zweimal

    def test_alles_andere(self):
        for stufe in (4, 6):
            self.assertIsNone(ueberlappung.kind(erfunden(stufe, [])))
        self.assertIsNone(ueberlappung.kind(b'VSL1'+bytes(40)))        # zwei Programme in einer Datei
        with tempfile.TemporaryDirectory() as t:
            p = Path(t)/'x'
            p.write_bytes(erfunden(5, [])[:150])
            self.assertTrue(ueberlappung.one(('a', p))[1].startswith('error'))
            self.assertTrue(ueberlappung.one(('a', p.with_name('y')))[1].startswith('error'))

    def test_eine_beschaedigte_datei_haelt_nichts_auf(self):
        """Sie kann jede Anzahl nennen. Der Leser lehnt sie dann ab und zaehlt nicht bis dahin"""
        def strom(*worte):
            zahl = lage = 0
            for wert, breite in ((0xdec04342, 32), (1, 2), (8, 8), (3, 4), (0, 50), *worte):      # der Anfang eines Moduls, dann 3 Bit je Befehl
                zahl, lage = zahl | wert << lage, lage+breite
            return zahl.to_bytes(lage//8+9, 'little')
        viele = lambda bit: [(1 << bit-1, bit)]*8+[(1, bit)]           # 2 hoch 32 oder mehr, in Haeppchen
        for name, worte in (('Bauplan', [(2, 3), *viele(5)]), ('Zahlen', [(3, 3), (1, 6), *viele(6)]),
                            ('Reihe', [(2, 3), (2, 5), (0, 1), (3, 3), (0, 1), (1, 3), (8, 5), (4, 3), *viele(6)]),
                            ('Breite', [(2, 3), (1, 5), (0, 1), (1, 3), *viele(5)]), ('Breite des Blocks', [(1, 3), (14, 8), *viele(4), (0, 128)]),
                            ('Reihen ohne Inhalt', [(2, 3), (2, 5), (0, 1), (3, 3), (0, 1), (1, 3), (0, 5), *[(4, 3), (63, 6), (20, 6)]*60, (0, 6000)])):
            with self.assertRaisesRegex(ValueError, 'past the end|too wide|too many numbers', msg=name):
                ueberlappung.module(strom(*worte), ueberlappung.NAMES)

    def test_nur_eine_angesehene_liste(self):
        with tempfile.TemporaryDirectory() as t:
            p, arten = Path(t)/ueberlappung.NAME, {'a'*16: 'depth', 'b'*16: 'pick'}
            summe = ueberlappung.write(p, arten)
            self.assertFalse(ueberlappung.proven(p))
            with unittest.mock.patch.object(ueberlappung, 'PROVEN', (summe,)):
                self.assertTrue(ueberlappung.proven(p))
                p.write_text('\n'.join(reversed(p.read_text().splitlines())))      # die Reihenfolge ist gleich
                self.assertTrue(ueberlappung.proven(p))
                for andere in ({'a'*16: 'depth'}, dict(arten, **{'c'*16: 'color'}), {'a'*16: 'color', 'b'*16: 'pick'}, {}):
                    ueberlappung.write(p, andere)
                    self.assertFalse(ueberlappung.proven(p), andere)
                self.assertFalse(ueberlappung.proven(p.with_name('nichts')))

    def test_welche_datei_wem_gehoert(self):
        z = ' INFO winmac_gpu::metal: WINMAC_SHADER_CACHE_MAP_LOG: guest->cache mapping kind="%s" guest_hash="0123456789abcdef" pixel_guest="" stage="Ps" cache_path=%s from_cache=true'
        for ort in (r'Z:\A Folder\cache\shaders\0f\1a\2b', '/A Folder/cache/shaders/0f/1a/2b'):
            self.assertEqual(ueberlappung.mapping(z % ('VSH2', ort)), ('0123456789abcdef', '0f/1a/2b'))
        self.assertIsNone(ueberlappung.mapping(z % ('VSL1', ort)))     # die zwei Programme einer Pipeline in einer Datei
        self.assertIsNone(ueberlappung.mapping('STAGE ITEM 0123456789abcdef pixel 1 1'))


class Einzelnes(unittest.TestCase):
    def test_nie_in_ein_repo(self):
        with self.assertRaises(kern.Abbruch):
            kern.ausserhalb(REPO/'speicher')
        with tempfile.TemporaryDirectory() as t:
            (Path(t)/'.git').mkdir()
            with self.assertRaises(kern.Abbruch):
                kern.ausserhalb(Path(t)/'a/b')

    def test_unbewiesene_schritte_fallen_weg(self):
        import kette
        rezepte = json.loads((WERK/'rezepte.json').read_text())
        for name in ('full', 'careful'):
            for art, r in rezepte[name].items():
                alles = kette.rezept_fuer(r, ('zeros', 'short', 'reciprocal'))
                self.assertEqual(alles, r, (name, art))
                ohne = kette.rezept_fuer(r, ()) or ''
                self.assertFalse(set(re.split(r'[,+]', ohne)) & set(kette.BEWEIS), (name, art))

    def test_auch_mit_dem_niedrigsten_vorrang(self):
        """Dort lehnt macOS os.nice ab. Ein Rechenhelfer darf daran nicht sterben: Der Pool startete ihn sonst endlos neu, und die Werkstatt stand still."""
        r = sp.run(['/usr/bin/nice', '-n', '20', sys.executable, '-I', '-B', '-c', 'import sys; sys.path[:0] = sys.argv[1:]; import werkstatt; werkstatt.still(); print("da")',
                    str(WERK/'optimierer'), str(WERK), str(REPO/'tools/einrichten')], capture_output=True, text=True)
        self.assertEqual((r.stdout, r.stderr), ('da\n', ''))

    def test_nur_fahrtschalter_fallen_weg(self):
        for n in ('WINMAC_LOG', 'WINMAC_OFFSCREEN', 'WINMAC_METAL_CACHE', 'WINMAC_SHADER_HINWEIS', 'WINMAC_M4_NOTBREMSE', 'WINMAC_M4_WEITER', 'WINMAC_M4_ERHOLUNG', 'WINMAC_M4_ERHOLUNG_TEST',
                  'WINMAC_FSR4_ROOT', 'WINMAC_DXIL_PACK', 'WINMAC_PAD_SCRIPT', 'WINMAC_ONE_PAD', 'WINMAC_NATIVE_PADS', 'WINMAC_METAL_ATOMIC_ROOM', 'WINMAC_HDR', 'WINMAC_HDR_WHITE', 'WINMAC_RENDER_AT', 'WINMAC_FRAME_HZ', 'WINMAC_FRAME_HZ_NOW'):
            self.assertTrue(kern.NUR_FAHRT.fullmatch(n), n)
        for n in ('WINMAC_SHADER_OPT', 'WINMAC_SHADER_REPLACE', 'WINMAC_SHADER_REPLACE_DIR', 'WINMAC_HALVES_WALK', 'WINMAC_TITLE_PROFILE', 'WINMAC_GPU'):
            self.assertFalse(kern.NUR_FAHRT.fullmatch(n), n)

    def test_keine_shader_und_keine_privaten_orte(self):
        """In diesem Ordner liegen nur Programme und Text: kein Bitcode, keine Listen mit Kennungen, keine Pfade eines Macs"""
        for p in WERK.rglob('*'):
            if p.is_dir() or '__pycache__' in p.parts:
                continue
            self.assertIn(p.suffix, ('.py', '.m', '.json', '.md'), p)
            t = p.read_text(encoding='utf-8')
            self.assertIsNone(re.search(r'/Us'+r'ers/\w', t), p)
            lang = [x for x in re.findall(r'(?<![0-9a-zA-Z])[0-9a-f]{16}(?![0-9a-zA-Z])', t) if not re.fullmatch(r'0*|f*|0123456789abcdef', x)]
            self.assertEqual([x for x in lang if re.search('[a-f]', x) and re.search('[0-9]', x)], [], p)


if __name__ == '__main__':
    unittest.main()
