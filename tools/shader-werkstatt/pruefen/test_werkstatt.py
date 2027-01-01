#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Pruefungen fuer die Shader-Werkstatt, ohne Spiel, ohne Wine und ohne Grafikkarte: der ganze Ablauf an einem nachgebauten Wine.

  /usr/bin/python3 -I -B tools/shader-werkstatt/pruefen/test_werkstatt.py"""
import contextlib
import errno
import fcntl
import hashlib
import io
import json
import os
import plistlib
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
import gruende                                                       # noqa: E402
import kern                                                          # noqa: E402
import korrekturen                                                   # noqa: E402
import packen                                                        # noqa: E402
import ueberlappung                                                  # noqa: E402
import ueberlappung_chips                                            # noqa: E402
import werkstatt                                                     # noqa: E402

GEPACKT = 703                                                         # verschiedene Programme in den 700 Dateien von schein_wine.py: 594 einzelne, aus 99 Paaren 99 und 10


def gepackt(p):
    """{BLAKE3: Bytes} aus einer gepackten Datei, so wie der Leser es nimmt (dxil_pack.rs)"""
    b = p.read_bytes()
    z = [struct.unpack_from('<32sQQ', b, 16+48*i) for i in range(struct.unpack_from('<Q', b, 8)[0])]
    return {h: b[wo:wo+lang] for h, wo, lang in z}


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
        kern.schreib_json(self.speicher/'beweis.json', dict(gilt=gilt, ergebnis=dict(zeros=True, short=True, reciprocal=True, halves=True)))
        gilt = werkstatt.kurz(self.speicher.name, self.g.get('build'), werkstatt.datei_kennung(WERK/'beweis/gleich.m'))
        kern.schreib_json(self.speicher/'gleich.json', dict(gilt=gilt, ergebnis=dict(reads=True)))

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

    def wie_frueher(self):
        """Der fertige Speicher, wie ihn die erste Fassung hinterliess: ohne die Liste der Programme, und die Optimierer gehoerten zur Kennung des Archivs"""
        w, p = self.speicher/'werkstatt', self.speicher/'Warmcache/WERKSTATT.json'
        with unittest.mock.patch.dict(os.environ, self.env):
            k = werkstatt.Lauf(True).kennungen()
        optik = 'die Optimierer von damals'
        archiv = werkstatt.kurz(optik, self.g.get('build'), self.speicher.name)
        improve, gewaermt = werkstatt.kurz(k['convert'], optik), werkstatt.kurz(k['translate'], archiv)
        ende = werkstatt.kurz(improve, archiv)
        for name, kopf in (('verbessert.tsv', optik), ('warm.fertig', gewaermt), ('check.fertig', ende)):
            (w/name).write_text('\n'.join(['# '+kopf, *(w/name).read_text().splitlines()[1:]])+'\n')
        (w/'programme.tsv').unlink()
        s = json.loads((w/'stand.json').read_text())
        s['archiv'] = archiv
        s.pop('veraltet')
        for name, kennung in (('improve', improve), ('native', improve), ('warm', ende), ('check', ende), ('publish', ende)):
            s['schritte'][name]['kennung'] = kennung
        (w/'stand.json').write_text(json.dumps(s))
        p.write_text(json.dumps(dict({n: x for n, x in json.loads(p.read_text()).items() if n not in ('basis', 'ohne', 'mit', 'auch', 'grund', 'optik')}, kennung=ende)))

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
        """Die Fassung davor kannte noch keine Korrekturen: Was sie gebaut hat, gilt weiter. Wie viele Pipelines es sind, sagt erst das Paket; bis dahin steht
        dort ehrlich, dass sie es nicht weiss"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        w = self.speicher/'werkstatt'
        (w/'programme.tsv').unlink()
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
        w.write_text(json.dumps(dict(json.loads(w.read_text()), kennung='alt', basis='alt', grund='alt', build='alt')))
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
        self.assertEqual([x['id'] for x in s['schritte']], ['collect', 'translate', 'convert', 'improve', 'warm', 'check', 'publish', 'pack'])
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

    def hier(self, **statt):
        """Wie ruf('all'), aber in diesem Prozess und mit ausgetauschten Teilen von packen.py"""
        with unittest.mock.patch.dict(os.environ, self.env), unittest.mock.patch.object(sys, 'argv', ['werkstatt.py', 'all', '--json']), \
                unittest.mock.patch.multiple(packen, **statt), contextlib.redirect_stdout(io.StringIO()) as aus:
            code = werkstatt.main()
        return code, [json.loads(z) for z in aus.getvalue().splitlines()]

    def paket_fehlt(self, z=()):
        """Nur das Paket fehlt: Es ist keines da, auch kein angefangenes, und das Fenster sagt genau das"""
        self.assertEqual([p.name for p in self.speicher.rglob('code.pack*')], [], z)
        s = self.stand()
        self.assertEqual((self.lage(), s['ungepackt'], s['text']), ((False, True, 90, 90), True, werkstatt.OHNE_PAKET))

    def test_gepackt_fuer_das_spiel(self):
        """Neben dem fertigen Speicher liegt jedes seiner Programme noch einmal, jedes genau einmal und Byte fuer Byte so, wie das Spiel es im Speicher findet.
        Dazu kommt, was fruehere Fahrten gelernt haben, aber nichts von einem frueheren Uebersetzer: Danach schlaegt niemand mehr nach."""
        self.assertEqual(self.ruf('all')[0], 0)
        p, w, summe = self.speicher/'code.pack', self.speicher/'Warmcache', packen.blake3()
        self.assertEqual((packen.lesbar(p), p.stat().st_mode & 0o777), (GEPACKT, 0o400))
        self.assertEqual(json.loads((w/'WERKSTATT.json').read_text())['gepackt'], dict(v=packen.FASSUNG, programme=GEPACKT, bytes=p.stat().st_size))

        def im_speicher():
            alle = [x.read_bytes() for x in w.glob('shaders/0123456789abcdef/*')]
            return {summe(b[a:a+n]): b[a:a+n] for b in alle for _, a, n in packen.programme(b)}
        self.assertEqual(gepackt(p), im_speicher())
        gelernt, neu = self.o/('zustand/Gelernt.noindex/classic-f%d/shaders' % self.g['familie']), lambda b: b'VSH2'+struct.pack('<II', 7, len(b))+b
        for ordner, b in (('0123456789abcdef', b'gelernt'), ('f'*16, b'von frueher')):
            (gelernt/ordner).mkdir(parents=True)
            (gelernt/ordner/'neu.dxil').write_bytes(neu(b))
        self.assertEqual(self.ruf('warm')[0], 0)
        self.assertTrue((w/'shaders'/('f'*16)/'neu.dxil').is_file())
        self.assertEqual((packen.lesbar(p), gepackt(p)), (GEPACKT+1, im_speicher()))
        self.assertIn(b'gelernt', gepackt(p).values())

    def test_paket_wird_nachgereicht(self):
        """Wer schon alles vorbereitet hat, bekommt nur das Paket dazu, ohne einen einzigen Aufruf unseres Programms. So steht es auch vorher im Fenster."""
        self.assertEqual(self.ruf('all')[0], 0)
        p, w = self.speicher/'code.pack', self.speicher/'Warmcache/WERKSTATT.json'
        soll, archive = p.read_bytes(), sorted(x.name for x in (self.speicher/'Warmcache').rglob('*.metallib'))
        self.aufrufe()

        def frueher():                                                # so hinterliess es die Werkstatt, bevor es das Paket gab
            p.unlink()
            w.write_text(json.dumps({n: x for n, x in json.loads(w.read_text()).items() if n != 'gepackt'}))
        for weg in (frueher, p.unlink, lambda: (p.chmod(0o600), p.write_bytes(soll[:-16]), p.chmod(0o400))):
            weg()
            self.assertEqual((self.lage(), self.stand()['text']), ((False, True, 90, 90), werkstatt.OHNE_PAKET))
            self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage(), p.read_bytes() == soll), (0, [], (True, False, 90, 90), True))
        self.assertEqual(sorted(x.name for x in (self.speicher/'Warmcache').rglob('*.metallib')), archive)
        war = p.stat().st_ino
        self.assertEqual((self.ruf('all')[0], p.stat().st_ino), (0, war))      # ist es da, bleibt es dasselbe
        self.assertEqual((self.hier(FASSUNG=packen.FASSUNG+1)[0], packen.lesbar(p)), (0, GEPACKT))
        self.assertNotEqual(p.stat().st_ino, war)                      # eine neue Fassung von packen.py macht es noch einmal

    def test_paket_nach_dem_update(self):
        """So trifft das Update jeden, der schon alles vorbereitet hat: Die neue Fassung kennt vielleicht mehr Pipelines, und die gepackte Datei gibt es noch nicht. Es
        bleibt alles gueltig, und ein Klick liest die Liste und packt, mehr nicht. Der Schalter, mit dem das Spiel die Datei bekommt, aendert daran nichts"""
        self.assertEqual(self.ruf('all')[0], 0)
        p, w, ab = self.speicher/'code.pack', self.speicher/'Warmcache/WERKSTATT.json', self.o/'schalter.json'
        p.unlink()
        w.write_text(json.dumps({n: x for n, x in json.loads(w.read_text()).items() if n != 'gepackt'}))
        self.aufrufe()
        self.bau('k1', 'c2')
        s = self.stand()
        self.assertEqual((s['bereit'], s['klein'], s['fertig'], s['gesamt'], s['ungelesen'], s['ungepackt'], s['text'], 'rest_s' in s),
                         (False, True, 90, 90, True, True, werkstatt.OHNE_PAKET_NEU, False))
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage(), packen.lesbar(p)), (0, ['index', 'shaders 0/256'], (True, False, 90, 90), GEPACKT))
        for paket in (kern.fensterpfad(p), kern.fensterpfad(self.o/'privat.pack'), None):
            ab.write_text(json.dumps({**{n: x for n, x in json.loads(ab.read_text()).items() if n != 'WINMAC_DXIL_PACK'}, **({'WINMAC_DXIL_PACK': paket} if paket else {})}))
            self.assertEqual((self.lage(), self.stand()['text'], self.ruf('all')[0], self.aufrufe()), ((True, False, 90, 90), werkstatt.FERTIG, 0, []), paket)

    def test_paket_geht_nicht(self):
        """Angehalten, Platte voll oder kein BLAKE3: Die Shader sind trotzdem fertig, und liegen bleibt weder ein halbes noch das Paket des vorigen Speichers"""
        def bricht(fehler):
            def f(*_):
                raise fehler
            return f
        self.assertEqual(self.ruf('all')[0], 0)
        self.korrigiert(c3=1)                                          # ein neuer Speicher, angehalten kurz vor dem Umbenennen
        self.assertEqual((self.hier(lesbar=bricht(KeyboardInterrupt()))[0], self.lage()[0]), (3, False))
        self.paket_fehlt()
        code, z = self.hier(lesbar=bricht(OSError(28, 'No space left on device')))
        self.assertEqual((code, z[-1]['art']), (0, 'done'))
        self.assertIn('No space left on device', ' '.join(x['text'] for x in z if x['art'] == 'note'))
        self.paket_fehlt(z)                                            # beim naechsten Mal noch einmal
        with unittest.mock.patch.object(packen.shutil, 'disk_usage', lambda _: unittest.mock.Mock(free=10**9)), unittest.mock.patch.object(kern.Werkstatt, 'platz', lambda *_: None):
            code, z = self.hier(FASSUNG=packen.FASSUNG)
        self.assertEqual((code, z[-1]['art']), (0, 'done'))
        self.assertIn('have to stay free', ' '.join(x['text'] for x in z if x['art'] == 'note'))
        self.paket_fehlt(z)                                            # auch dann, sobald Platz ist
        code, z = self.hier(lesbar=lambda p: 0)
        self.assertIn('came out wrong', ' '.join(x['text'] for x in z if x['art'] == 'note'))
        self.assertEqual((code, self.lage(), [p.name for p in self.speicher.rglob('code.pack*')]), (0, (True, False, 90, 90), []))      # geht hier nie: Dann fehlt auch nichts
        self.korrigiert(c3=2)                                          # mit dem naechsten Speicher versucht sie es wieder
        code, z = self.hier(blake3=bricht(packen.Unmoeglich('LLVM on this Mac does not offer BLAKE3')))
        self.assertIn('does not offer BLAKE3. The shaders are ready all the same', ' '.join(x['text'] for x in z if x['art'] == 'note'))
        self.korrigiert(c3=3)
        self.assertEqual((code, self.ruf('all')[0], self.lage(), packen.lesbar(self.speicher/'code.pack')), (0, 0, (True, False, 90, 90), GEPACKT))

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
        p.write_text(json.dumps(dict(json.loads(p.read_text()), kennung='alt', basis='alt', grund='alt', build='alt')))
        s = self.stand()
        self.assertEqual((s['bereit'], s['schneller'], s['text']), (False, False, 'macOS was updated. The pipelines have to be prepared again.'))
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

    def archive(self):
        return {p.name for p in self.speicher.glob('werkstatt/cache/metal-cache-v1-f*/*.metallib')}

    def test_der_speicher_der_ersten_fassung_gilt_weiter(self):
        """Er passt weiter zum Spiel, und das steht da, auch wie lange es hoechstens dauert. Gebaut wird nur, was anders herauskommt; die Archive bleiben, auch wenn
        jemand mittendrin anhaelt. So lange liegt der fertige Speicher unveraendert da"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.wie_frueher()
        self.aufrufe()
        warm = self.speicher/'Warmcache'
        inhalt = lambda: {str(p.relative_to(warm)): p.read_bytes() for p in warm.rglob('*') if p.is_file() and p.name != 'WERKSTATT.json'}
        alt, vorher, gilt = self.archive(), inhalt(), lambda: tuple(self.stand()[n] for n in ('bereit', 'klein', 'schneller', 'fertig', 'gesamt', 'text'))
        self.assertEqual(gilt(), (False, False, True, 90, 90, werkstatt.SCHNELLER))
        self.assertTrue(self.stand()['hoechstens'])
        z = self.speicher/'tempo.json'
        z.write_text(json.dumps({n: dict(t, je_stueck=1) for n, t in json.loads(z.read_text()).items()}))      # sonst waere es weniger als eine Sekunde
        self.assertIn(' At most about ', sp.run([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'status'], env=self.env, capture_output=True, text=True).stdout)
        rest = self.stand()['rest_s']
        for dauerte, dazu in ((None, 120), (70, 70)):                # neue Rechenproben laufen vorher einmal auf der Grafikkarte
            kern.schreib_json(self.speicher/'beweis.json', dict(gilt='', sekunden=dauerte))
            self.assertEqual(self.stand()['rest_s'], rest+dazu)
        self.bewiesen()
        self.bau('k1', 'c2')
        self.korrigiert(c3=1, g7=1)
        ohne = werkstatt.SCHNELLER_OHNE % werkstatt.EINZELN['korrekturen']
        self.assertEqual(gilt(), (False, False, True, 90, 90, ohne))
        with unittest.mock.patch.dict(os.environ, self.env), contextlib.redirect_stdout(io.StringIO()):
            with unittest.mock.patch.object(werkstatt.Lauf, 'native', side_effect=KeyboardInterrupt), self.assertRaises(KeyboardInterrupt):
                werkstatt.Lauf(True).los()
        self.assertEqual((gilt(), self.aufrufe(), inhalt() == vorher), ((False, False, True, 90, 90, ohne), ['index', 'shaders 0/256', 'convert 2'], True))
        self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, ['warm 90', 'warm 90']))
        self.assertEqual((len(self.archive()-alt), alt-self.archive(), gilt()), (1, set(), (True, False, False, 90, 90, werkstatt.FERTIG)))
        self.assertNotIn('hoechstens', self.stand())
        self.bau('k2')                                                 # ein neuer Uebersetzer dagegen: Da passt nichts mehr
        self.assertEqual(gilt()[:3], (False, False, False))

    def test_andere_optimierer_bauen_nur_was_anders_ist(self):
        """Was wieder genauso herauskommt, sieht LLVM kein zweites Mal an. Erst wenn mehr als ein Drittel anders ist, faengt das Archiv neu an"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        liste, stand, geprueft = self.speicher/'werkstatt/verbessert.tsv', self.speicher/'werkstatt/stand.json', []

        def eine(a, anders):
            q = (Path(a[1])/a[0]).read_bytes()
            b = q+b' anders' if a[0] in anders else q
            (Path(a[2])/a[0]).write_bytes(b)
            geprueft.append(hashlib.sha256(b).hexdigest() not in a[4])
            return dict(datei=a[0], art='x', was='full', alt=1, neu=1, sha=hashlib.sha256(b).hexdigest())

        nacheinander = lambda anzahl, tun, arbeit, *_: contextlib.nullcontext(map(tun, arbeit))      # ohne eigene Prozesse: Sie saehen die Attrappe nicht
        namen = [z.split('\t')[0] for z in liste.read_text().splitlines()[1:]]
        for kennung, anders, neue, summe, bleibt in (('A', 0, 0, 0, True), ('B', 20, 20, 20, True), ('C', 10, 10, 30, True), ('D', 14, 4, 0, False)):
            import verbessern
            geprueft.clear()
            alt = self.archive()
            with unittest.mock.patch.dict(os.environ, self.env), contextlib.redirect_stdout(io.StringIO()), \
                    unittest.mock.patch.multiple(verbessern, optimierer_kennung=lambda: kennung, eine=lambda a: eine(a, namen[:anders])), \
                    unittest.mock.patch.object(werkstatt, 'verteilt', nacheinander):
                l = werkstatt.Lauf(True)
                self.assertTrue(werkstatt.status(l)['schneller'])
                l.los()
                self.assertTrue(werkstatt.status(l)['bereit'])
            s = json.loads(stand.read_text())
            self.assertEqual((sum(geprueft), s['veraltet'], alt <= self.archive(), self.aufrufe()), (neue, summe, bleibt, ['warm 90', 'warm 90']), kennung)
        self.assertFalse((self.speicher/'werkstatt/verbessert.alt.tsv').exists())

    def test_haar_und_blaetter_ohne_schloesser(self):
        """Der Schalter kommt mit einem Update dazu. Der fertige Speicher bleibt spielbar und sagt, was "Make native" bringt. Danach geht jeder Schritt noch einmal
        ueber alles, denn welche Programme Schloesser haben, weiss erst der Uebersetzer; was gleich bleibt, liegt bereit. Ohne den Schalter gilt alles wie vorher"""
        def haar(wert):
            p = self.o/'schalter.json'
            p.write_text(json.dumps(dict(json.loads(p.read_text()), **{kern.HAAR: wert})))
            with unittest.mock.patch.dict(os.environ, self.env):
                l = werkstatt.Lauf(True)
                return l.kennungen(), l.w.schalter_kennung()
        lage = lambda: tuple(self.stand()[n] for n in ('bereit', 'klein', 'schneller', 'fertig', 'gesamt', 'text'))
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        (ohne, schalter), (mit, auch) = haar('0'), haar('1')
        self.assertEqual({n for n in ohne if ohne[n] == mit[n]}, {'collect', 'umwandler', 'optik', 'archiv', 'grund'})
        self.assertEqual((schalter, kern.HAAR in schalter), (auch, False))
        self.assertEqual(lage(), (False, False, True, 90, 90, werkstatt.OHNE_HAAR))
        alt = self.archive()
        self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, ['shaders all', 'convert 90', 'warm 90', 'warm 90']))
        self.assertEqual((lage(), alt <= self.archive()), ((True, False, False, 90, 90, werkstatt.FERTIG), True))
        self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, []))
        self.assertEqual(haar('0'), (ohne, schalter))                  # jemand will sie zurueck, siehe "./Start.command trial"
        self.assertEqual(lage(), (False, False, True, 90, 90, werkstatt.SCHNELLER))
        self.assertEqual((self.ruf('all')[0], lage()[0]), (0, True))

    def test_haar_der_reihe_nach(self):
        """M1 und M2 bekommen statt des Befehls die Reihenfolge der Karte: Auch dann macht "Make native" nur diese Shader noch einmal, und zu jeder Art gehoert eine eigene Kennung.
        Mit dem Befehl, also ab M3, zaehlt der zweite Schalter nicht, und jede Kennung ist die von vorher"""
        def kennungen(**wie):
            p = self.o/'schalter.json'
            p.write_text(json.dumps(dict(json.loads(p.read_text()), **wie)))
            with unittest.mock.patch.dict(os.environ, self.env):
                l = werkstatt.Lauf(True)
                return l.kennungen(), l.w.schalter_kennung()
        lage = lambda: tuple(self.stand()[n] for n in ('bereit', 'klein', 'schneller', 'fertig', 'gesamt', 'text'))
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        (ohne, schalter), (reihe, auch) = kennungen(), kennungen(**{kern.HAAR_REIHE: '1'})
        self.assertEqual({n for n in ohne if ohne[n] == reihe[n]}, {'collect', 'umwandler', 'optik', 'archiv', 'grund'})
        self.assertEqual((schalter, kern.HAAR_REIHE in schalter), (auch, False))
        self.assertEqual(lage(), (False, False, True, 90, 90, werkstatt.OHNE_HAAR.replace(' for seconds', '')))
        self.assertEqual((self.ruf('all')[0], self.aufrufe()), (0, ['shaders all', 'convert 90', 'warm 90', 'warm 90']))
        self.assertEqual((lage(), self.ruf('all')[0], self.aufrufe()), ((True, False, False, 90, 90, werkstatt.FERTIG), 0, []))
        beide, befehl = kennungen(**{kern.HAAR: '1'}), kennungen(**{kern.HAAR: '1', kern.HAAR_REIHE: '0'})
        self.assertEqual((beide, befehl[0]['translate'], befehl[0]['gewaermt']), (befehl, werkstatt.kurz(ohne['translate'], 'hair'), werkstatt.kurz(werkstatt.kurz(ohne['grund'], ohne['optik']), 'hair')))
        self.assertEqual({n for n in reihe if reihe[n] == befehl[0][n]}, {'collect', 'umwandler', 'optik', 'archiv', 'grund'})
        self.assertEqual(lage(), (False, False, True, 90, 90, werkstatt.SCHNELLER))             # der Reihe nach gebaut, jetzt mit dem Befehl: spielbar, und "Make native" bringt etwas
        self.assertEqual(kennungen(**{kern.HAAR: '0', kern.HAAR_REIHE: '0'}), (ohne, schalter))         # "./Start.command trial locks"

    def test_haar_und_der_speicher_der_ersten_fassung(self):
        """Beides mit einem Update: Auch ein Speicher, der `grund` noch nicht nennt, bleibt spielbar, und das Fenster sagt, was "Make native" bringt"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.wie_frueher()
        p = self.o/'schalter.json'
        p.write_text(json.dumps(dict(json.loads(p.read_text()), **{kern.HAAR: '1'})))
        s, alt = self.stand(), self.archive()
        self.assertEqual([s[n] for n in ('bereit', 'klein', 'schneller', 'fertig', 'gesamt', 'text')], [False, False, True, 90, 90, werkstatt.OHNE_HAAR])
        self.assertEqual((self.ruf('all')[0], self.stand()['bereit'], alt <= self.archive()), (0, True, True))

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

    def test_eigene_angaben_ohne_shader_zaehlen_nicht(self):
        """Kommt in eine eigene titel.toml, was First Person, die Knopf-Symbole, der Sitz am Steuer und die Trigger brauchen, gilt alles Vorbereitete weiter. Alles andere darin zaehlt wie immer"""
        p = self.o/'a/titel.toml'
        p.parent.mkdir()
        (self.o/'schalter.json').write_text(json.dumps(dict(WINMAC_GPU='metal', WINMAC_TITLE_PROFILE=kern.fensterpfad(p))))
        eigen = '[functions.other]\nrva = 1\n\n[addresses]\nplace = 2\n%s\n[groups]\nlist = [\n  "a",\n]\n'
        dazu = ('\n[functions.choose_camera]\nrva = 3\nentry = [1]\n\n[functions.view_state]\nrva = 4\n\n[functions.assign_text]\nrva = 5\n\n'
                '[first_person]\nnumber = 2\n\n[prompts]\nicons = { 4 = "a" }\n\n[prompts_live]\nsearch = { rva = 7, bytes = [1] }\n\n[seat]\nplayer = 8\nriding = [{ part = 9 }, { part = 10 }]\n\n'
                '[pad_effects]\nslot = 11\nkinds = { off = 0, push = 12 }\n')
        p.write_text(eigen % '')
        self.assertEqual(kern.angaben(p), kern.inhalt(p))              # ohne sie die Kennung von immer
        self.assertEqual(self.ruf('all')[0], 0)
        for inhalt, bereit in ((eigen % 'movie_address = 6\n'+dazu, True), (eigen % ''+dazu, True), (eigen % 'other = 7\n'+dazu, False),
                               ((eigen % '').replace('"a"', '"b"')+dazu, False), (eigen % ''+dazu+'\n[more]\nx = 1\n', False), (eigen % '', True)):
            p.write_text(inhalt)
            self.assertEqual(self.stand()['bereit'], bereit, inhalt)
        # Was dahinter steht, zaehlt, wie es auch geschrieben ist: eingerueckt, mit fremden Zeilenenden, als Text ueber mehrere Zeilen
        for ende in ('\n  [more]\n  x = %d\n', '\n\t[[more]]\n\tx = %d\n', '\r[more]\rx = %d\n', '\n[more]\nx = """\n[prompts]\n%d\n"""\n'):
            kennungen = set()
            for x in range(2):
                p.write_bytes((eigen % ''+dazu+ende % x).encode())
                kennungen.add(kern.angaben(p))
            self.assertEqual(len(kennungen), 2, ende)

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

    def test_wann_die_tabellen_geschrieben_werden_zaehlt_nicht(self):
        """Wann und wie die Tabellen der Shader geschrieben werden, aendert keinen Shader. Was vorbereitet ist, gilt weiter, gleich wie der Starter diese zwei Schalter
        stellt, und auch wenn er sie wieder weglaesst"""
        def kennung(**dazu):
            (self.o/'schalter.json').write_text(json.dumps(dict(WINMAC_GPU='metal', **dazu)))
            with unittest.mock.patch.dict(os.environ, self.env):
                return kern.Werkstatt().schalter_kennung()
        ohne = kennung()
        for n, werte in dict(WINMAC_SLOT_BULK=('0', '1', 'check'), WINMAC_SLOT_LATE=('0', 'close', 'check')).items():
            for w in werte:
                self.assertEqual(kennung(**{n: w}), ohne, (n, w))
        for n in ('WINMAC_SLOT_DIRECT', 'WINMAC_SLOT_RUN'):      # die zaehlen seit jeher mit
            self.assertNotEqual(kennung(**{n: '1'}), ohne, n)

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
            kern.schreib_json(p, dict(kern.lies_json(p), kennung=k['publish'], basis=l.basis['publish'], grund=k['grund']))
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
            kern.schreib_json(p, dict(kern.lies_json(p), kennung=k['publish'], basis=l.basis['publish'], grund=k['grund']))
        self.aufrufe()
        self.assertTrue(self.stand()['bereit'])
        self.satz(c1='a', c2='b')
        self.assertEqual(self.lage()[:2], (False, True))

    def test_neue_optimierer_und_neue_raytracing_programme(self):
        """Ein Update bringt beides zugleich, dazu eine Korrektur: Der Speicher von vorher passt weiter, und ein Durchgang holt alles"""
        self.satz(c1='a', c2='a')
        self.assertEqual(self.ruf('all')[0], 0)
        self.wie_frueher()
        self.satz(c1='b', c2='a')
        self.korrigiert(c3=1)
        s = self.stand()
        self.assertEqual([s[n] for n in ('bereit', 'klein', 'schneller', 'text')], [False, False, True, werkstatt.SCHNELLER_OHNE % ' and '.join(werkstatt.EINZELN.values())])
        self.assertEqual((self.ruf('all')[0], self.lage()), (0, (True, False, 90, 90)))
        self.satz(c1='b', c2='b')                                      # danach zaehlt wieder jedes Programm einzeln, auch im Text
        self.assertEqual((self.lage()[:2], self.stand()['text']), ((False, True), werkstatt.KLEIN % werkstatt.EINZELN['raytracing']))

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
            kern.schreib_json(p, dict(kern.lies_json(p), kennung=k['publish'], basis=l.basis['publish'], grund=k['grund']))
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
        self.assertEqual(packen.lesbar(self.speicher/'code.pack'), 2*GEPACKT)      # die gepackte Datei hat beide, also hilft sie auch nach dem Umstellen
        self.korrigiert(c3=1)                                          # was dann noch fehlt, gilt fuer jeden Satz einzeln
        self.assertEqual((self.ruf('all')[0], self.lage(), um('0'), self.stand().get('rest_s')), (0, (True, False, 90, 90), (False, True, None, 90), None))
        self.korrigiert()
        self.assertEqual(um('0'), (True, False, 90, 90))
        next((self.speicher/'werkstatt').rglob('shaders/*/*ohne-pruefung.dxil')).unlink()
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

    def test_ein_versuch_laesst_schritte_weg(self):
        """Ohne Versuch gilt die Kennung von immer. Mit einem fehlen die genannten Schritte, auch in den Prozessen, die rechnen, und der Stand sagt, dass "Make native" dafuer
        einmal noetig ist. Danach steht im Speicher, welche fehlen, und zurueck geht es genauso"""
        import kette
        import verbessern

        def stand(schritte):
            p = self.o/'schalter.json'
            p.write_text(json.dumps(dict(json.loads(p.read_text()), WINMAC_SHADER_STEPS_OFF=schritte)))
            s = self.stand()
            return s['bereit'], s['schneller'], s['text']
        self.assertEqual(self.ruf('all')[0], 0)
        with unittest.mock.patch.dict(os.environ, self.env):
            l = werkstatt.Lauf(True)
            k = l.kennungen()
            self.assertEqual((k['optik'], l.ohne), (werkstatt.kurz(k['umwandler'], verbessern.optimierer_kennung(), sorted(l.beweise())), []))
        fertig = (True, False, werkstatt.FERTIG)
        for schritte, vorher in (('maske,raute', werkstatt.VERSUCH), ('raute,maske', None), ('', werkstatt.SCHNELLER)):
            if vorher:
                self.assertEqual(stand(schritte), (False, True, vorher), schritte)
                self.assertEqual(self.ruf('all')[0], 0)
            self.assertEqual(stand(schritte), fertig, schritte)
            self.assertEqual(json.loads((self.speicher/'Warmcache/WERKSTATT.json').read_text())['ohne_schritte'], sorted(filter(None, schritte.split(','))))
        rezept, beweise = verbessern.REZEPTE['full']['Compute'], (*set(kette.BEWEIS.values()), *kette.CHIP.values())
        namen = lambda r: [s.partition('=')[0].partition('+')[0] for s in r.split(',')]
        self.assertLessEqual({'maske', 'raute'}, set(namen(rezept)))
        for ohne in ([], ['maske', 'raute']):
            with werkstatt.mp.get_context('spawn').Pool(1, initializer=werkstatt.schritte_aus.start, initargs=(ohne, werkstatt.still)) as pool:
                self.assertEqual(namen(pool.apply(kette.rezept_fuer, (rezept, beweise))), [n for n in namen(rezept) if n not in ohne])

    def test_ein_versuch_liest_anders(self):
        """"trial checks" und "trial single-reads" aendern auf einem M5 jeden Shader. Der Stand sagt, warum alle neu sein muessen, und nach dem Versuch gilt der Satz von vorher sofort
        wieder. Im Speicher steht, wie er liest: Daran sieht der Starter, fuer welchen Versuch er ist. M1 bis M4 schreiben davon nichts"""
        import kern
        sonst = json.loads((WERK.parent/'starter/kern/grundschalter.json').read_text(encoding='utf-8'))['grund']
        self.assertEqual({n: sonst[n] for n in werkstatt.LESEN}, werkstatt.LESEN)
        p = self.o/'schalter.json'

        def stand(**schalter):
            p.write_text(json.dumps({**{n: w for n, w in json.loads(p.read_text()).items() if n != 'WINMAC_METAL_BOUNDS'}, **werkstatt.LESEN, **schalter}))
            return self.stand()
        gelesen = lambda: json.loads((self.speicher/'Warmcache/WERKSTATT.json').read_text())
        m5 = kern.geraet()['familie'] >= 1010
        stand()
        self.assertEqual(self.ruf('all')[0], 0)
        self.assertEqual(gelesen().get('lesen'), werkstatt.LESEN if m5 else None)
        s = stand(WINMAC_METAL_BOUNDS='1')
        self.assertEqual((s['bereit'], s['noetig'], 'trial' in s['text'], 'trial' in s['warum']), (False, True, m5, m5))
        self.assertEqual((self.ruf('all')[0], self.stand()['bereit'], stand()['bereit']), (0, True, True))
        if m5:
            self.assertEqual([x.get('lesen') for x in (gelesen(), *gelesen()['auch'])], [dict(werkstatt.LESEN, WINMAC_METAL_BOUNDS='1'), werkstatt.LESEN])
            daten = {n: x for n, x in gelesen().items() if n not in ('lesen', 'auch')}      # ein Speicher von vor diesem Update: Ein neues Programm ist kein Versuch
            (self.speicher/'Warmcache/WERKSTATT.json').write_text(json.dumps(daten))
            self.bau('k2')
            self.assertIn('The program or the game changed.', self.stand()['text'])

    def test_zwei_saetze_und_neue_optimierer(self):
        """Beide Saetze passen weiter zum Spiel, bis einer neu gemacht ist. "improve" rechnet dann beide neu, gebaut wird nur der eine: Der andere fehlt wieder, und
        das steht auch da"""
        def um(wert):
            p = self.o/'schalter.json'
            p.write_text(json.dumps(dict(json.loads(p.read_text()), WINMAC_METAL_BOUNDS=wert)))
            s = self.stand()
            return s['bereit'], s['klein'], s['schneller'], s['fertig'], s['gesamt']
        for wert in '10':
            um(wert)
            self.assertEqual(self.ruf('all')[0], 0)
        w, p = self.speicher/'werkstatt', self.speicher/'Warmcache/WERKSTATT.json'
        frueher = lambda x: dict(x, basis='damals'+x['grund'], kennung='damals'+x['grund'], optik='damals')
        d, s = json.loads(p.read_text()), json.loads((w/'stand.json').read_text())
        p.write_text(json.dumps(dict(frueher(d), auch=[frueher(x) for x in d['auch']])))
        for n in ('improve', 'native', 'warm', 'check', 'publish'):
            s['schritte'][n]['kennung'] = 'damals'
        (w/'stand.json').write_text(json.dumps(s))
        for n in ('verbessert.tsv', 'warm.fertig', 'check.fertig'):
            (w/n).write_text('\n'.join(['# damals', *(w/n).read_text().splitlines()[1:]])+'\n')
        for wert in '0101':
            self.assertEqual((um(wert), self.stand()['text']), ((False, False, True, 90, 90), werkstatt.SCHNELLER), wert)
        self.assertEqual((self.ruf('all')[0], um('1'), um('0')), (0, (True, False, False, 90, 90), (False, False, False, 0, 90)))
        self.assertIn('changed. The shaders have to be prepared again.', self.stand()['text'])
        self.assertEqual((self.ruf('all')[0], um('0'), um('1')), (0, *[(True, False, False, 90, 90)]*2))

    def test_was_nicht_geht_haelt_nichts_auf(self):
        self.schein(geht_nicht=[hashlib.md5(b'c3').hexdigest(), hashlib.md5(b'g7').hexdigest()])
        self.assertEqual(self.ruf('all')[0], 0)
        s = self.stand()
        self.assertEqual((s['bereit'], s['fertig'], s['gesamt']), (True, 88, 88))

    ALLE = [hashlib.md5(('%s%d' % (a, n)).encode()).hexdigest() for a in 'cg' for n in range(5000)]
    LANG = '%s/Library/Application Support/WinMac-Hybrid/apple/gptk/lib/external/D3DMetal.framework/Versions/A/Resources/libmetalirconverter.dylib' % Path.home()
    # as macOS writes it (measured with a library whose signature is broken), and what is left of it in the short text of each pipeline
    LADEN = "dlopen(%s, 0x0006): tried: '%s' (code signature invalid in <6A45> '%s' (errno=85) sliceOffset=0x0), '/Cryptexes/OS%s' (no such file)" % ((LANG,)*4)

    def abbruch(self, was='all'):
        """Der Satz, mit dem sie aufhoert"""
        code, z = self.ruf(was)
        self.assertEqual((code, z[-1]['art']), (1, 'error'), z[-2:])
        self.assertFalse(any('archive not confirmed' in x['text'] for x in z))
        return z[-1]['text']

    def test_apples_umwandler_laedt_nicht(self):
        """Es trifft jede Pipeline: ein Aufruf und nicht fuenfzehn, der wahre Grund steht da, und keine Pipeline gilt danach als eine, die hier nicht geht"""
        msc = self.o/'gptk/Resources/libmetalirconverter.dylib'
        msc.parent.mkdir(parents=True)
        msc.write_bytes(b'x')
        with open(msc.with_name('Info.plist'), 'wb') as h:
            plistlib.dump(dict(CFBundleShortVersionString='4.0b3'), h)
        p = self.o/'zustand/pfade.json'
        p.write_text(json.dumps(dict(json.loads(p.read_text()), msc=str(msc))))
        kaputt = dict(geht_nicht=self.ALLE, warum=('dlopen %s: %s' % (self.LANG, self.LADEN))[:255], vorweg='winmac_metal: the shader converter did not load: '+self.LADEN)
        self.schein(zeichnen=4500, **kaputt)
        text = self.abbruch()
        self.assertEqual(self.aufrufe(), ['index', 'shaders 0/256', 'shaders all', 'convert 4096'])
        for teil in ("Apple's shader converter did not load", 'Then run Setup.', 'The program said: "code signature invalid in', "Apple's toolkit on this Mac: 4.0b3.", 'convert.log'):
            self.assertIn(teil, text)
        self.assertEqual(len((self.speicher/'werkstatt/convert.fertig').read_text().splitlines()), 1)
        self.schein(geht_nicht=[], warum='', vorweg='')
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['convert 4096', 'convert 434']+['warm 2048', 'warm 2048', 'warm 434', 'warm 4530'], (True, False, 4530, 4530)))
        self.schein(zeichnen=4503, **dict(kaputt, vorweg=''))          # ein Update bringt drei neue. Auch jetzt liegt es nicht an ihnen, und eine aeltere Bruecke sagt weniger
        self.bau('k1', 'c2')
        self.assertIn("Apple's shader converter did not load", self.abbruch())
        self.schein(geht_nicht=[], warum='')
        self.assertEqual((self.ruf('all')[0], self.lage()), (0, (True, False, 4533, 4533)))
        self.aufrufe()
        self.schein(zeichnen=4506, geht_nicht=[hashlib.md5(b'g4504').hexdigest()], warum=kaputt['warum'])      # zwei der neuen lagen noch im Speicher
        self.bau('k1', 'c3')
        self.assertIn("Apple's shader converter did not load", self.abbruch())
        self.schein(geht_nicht=[])
        self.assertEqual((self.ruf('all')[0], self.lage()), (0, (True, False, 4536, 4536)))

    def test_nichts_geht(self):
        """Der Umwandler laeuft, nimmt aber keine einzige: Auch das sagt sie sofort. Eine fruehere Fassung liess dabei gute Pipelines aus, die kommen wieder dazu"""
        self.schein(geht_nicht=self.ALLE, warum='the converter refused it (error 5)')
        for _ in range(2):
            text = self.abbruch()
            self.assertIn("Apple's shader converter did not take a single shader.", text)
            self.assertIn('The program said: "the converter refused it (error 5)".', text)
        self.assertEqual(self.aufrufe(), ['index', 'shaders 0/256', 'shaders all', 'convert 90', 'convert 90'])
        self.schein(warum='')                                          # ohne einen Grund im Protokoll wenigstens, was zu tun ist
        code, z = self.ruf('all')
        self.assertRegex(z[-1]['text'], r'did not finish \(code 1\)\. Restart the Mac .* Last lines: .*PREP END')
        with open(self.speicher/'werkstatt/convert.fertig', 'a') as h:
            h.write('%s\tno\n%s\tno\n' % (self.ALLE[0], self.ALLE[1]))
        self.schein(geht_nicht=[])
        self.assertEqual((self.ruf('all')[0], self.lage()), (0, (True, False, 90, 90)))

    def test_wenige_neue_gehen_hier_nicht(self):
        """Ein Update bringt ein paar neue Pipelines, und genau die lehnt der Umwandler ab: Das haelt nichts auf und wird nicht geteilt"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        self.schein(zeichnen=65, geht_nicht=[hashlib.md5(b'g%d' % n).hexdigest() for n in range(60, 65)], warum='the converter refused it (error 5)')
        self.bau('k1', 'c2')
        code, z = self.ruf('all')
        self.assertEqual((code, self.lage()), (0, (True, False, 90, 90)))
        self.assertEqual([x['text'] for x in z[:-1] if 'left out' in x['text']], ['5 pipelines do not work on this Mac and are left out. The program said: "the converter refused it (error 5)".'])
        self.assertEqual([x for x in self.aufrufe() if x.startswith('convert')], ['convert 5'])
        with unittest.mock.patch.object(werkstatt, 'WENIGE', 4), unittest.mock.patch.dict(os.environ, self.env), contextlib.redirect_stdout(io.StringIO()):
            self.schein(zeichnen=70, geht_nicht=self.ALLE)              # so viele auf einmal liegen nicht an den einzelnen
            l = werkstatt.Lauf(True)
            l.kennungen()
            with self.assertRaisesRegex(kern.Abbruch, 'did not take a single shader'):
                l.bloecke('convert', l.k['umgewandelt'], 4096, {'WINMAC_METAL_IR_ONLY': '1'}, self.ALLE[5065:5070])

    def test_beim_pruefen_faellt_nichts_weg(self):
        """Was dort ankommt, ist gerade gebaut worden. Lehnt es alles ab, stimmt sonst etwas nicht: Es haelt an, und das naechste Mal prueft es noch einmal"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.korrigiert(c3=1)
        self.schein(pruefen_geht_nicht=True, warum='pipeline: Compiler encountered an internal error')
        self.assertRegex(self.abbruch(), r'^Checking did not finish\. .* The program said: "pipeline: Compiler encountered an internal error"\.')
        self.schein(pruefen_geht_nicht=False)
        self.aufrufe()
        self.assertEqual((self.ruf('all')[0], self.aufrufe(), self.lage()), (0, ['warm 1'], (True, False, 90, 90)))

    def test_ein_absturz_hat_seinen_eigenen_grund(self):
        """Einzelne Pipelines gehen auf keinem Mac. Bricht das Programm ab, steht nicht ihr Grund in der Meldung, sondern das Letzte, was es sagte"""
        p, nein = self.o/'x.log', 'metal: compute pipeline refused error=%s shaders=[compute 0]\n'
        with unittest.mock.patch.dict(os.environ, self.env):
            l = werkstatt.Lauf(True)
        for text, abgelehnt, da, fehlt in ((nein % 'the converter refused it (error 5)'+'thread panicked\n', False, 'did not finish (code 9). Restart the Mac', 'refused it (error 5)". '),
                                           (nein % 'the converter refused it (error 5)', True, 'did not take a single shader.', 'code 9'),
                                           (nein % 'the converter refused it (error 5)'*3+'[archive-save] error mode=rebuild err=size 0 or rename\n', False, 'The program said: "size 0 or rename".', 'gptk'),
                                           (nein % 'dlopen x: y'+'thread panicked\n', False, 'converter did not load.', 'code 9')):
            p.write_text(text)
            z = str(l.fehler('convert', p, 9, abgelehnt))
            self.assertIn(da, z)
            self.assertNotIn(fehlt, z)

    def test_apples_umwandler_fehlt(self):
        """Etwa weil jemand das Toolkit in den Papierkorb gelegt hat, wie es die Meldung sagt, und Setup noch nicht lief"""
        p = self.o/'zustand/pfade.json'
        p.write_text(json.dumps(dict(json.loads(p.read_text()), msc=str(self.o/'weg.dylib'))))
        for text in (self.abbruch(), self.stand()['text']):
            self.assertRegex(text, r"^Apple's shader converter is missing\. .* Run Setup")

    def test_gruende(self):
        """Was in einem Protokoll steht, und was die Meldung daraus macht"""
        p, vor = self.o/'x.log', '\x1b[2m2026-12-26T08:00:00Z\x1b[0m \x1b[31mERROR\x1b[0m \x1b[2mwinmac_gpu::metal\x1b[0m\x1b[2m:\x1b[0m '
        nein = vor+'metal: compute pipeline refused \x1b[3merror\x1b[0m\x1b[2m=\x1b[0m%s \x1b[3mshaders\x1b[0m\x1b[2m=\x1b[0m[compute 0]\n'
        for text, alle, satz in ((vor+'WINMAC_GPU=metal: no Metal backend: no Metal device, queue, event or residency set\n', True, 'HybridMac could not reach the graphics chip.'),
                                 (vor+'WINMAC_GPU=metal: no Metal backend: Z:\\x\\winmac_metal.dll loaded without its unix library (status 0x1): is it\n', True, 'HybridMac could not reach the graphics chip.'),
                                 (vor+'WINMAC_GPU=metal: no Metal backend: the library has ABI 4 and the caller 5: rebuild both\n', True, 'Two parts of HybridMac do not belong together.'),
                                 (nein % 'missing IRCompilerCreate', True, "Apple's shader converter did not load. It is a part of Apple's toolkit, and every shader needs it."),
                                 (nein % 'newLibraryWithData: This library is using language version 9.0' *3+nein % 'the converter refused it (error 1)', False, "macOS could not read what Apple's shader converter made."),
                                 ('[archive-save] error mode=sidecar err=No space left on device\n', True, 'The disk is full.'),
                                 (nein % 'pipeline: Compiler encountered an internal error', False, ''), ('PREP END v=1 made=0\n', False, '')):
            p.write_text(text)
            g = gruende.Gruende(p)
            self.assertEqual((g.alle, g.satz), (alle, satz), text)
            self.assertRegex(g.rat, r'\.$')
            self.assertEqual(('newest macOS' in g.rat, 'Go to Folder' in g.kurz()), ('newest macOS' in g.kurz(), False))      # der kurze Satz laesst nur den Weg im Finder weg
            self.assertLess(len(werkstatt.PFLICHT_SETUP % g.kurz()), 260)
        p.write_text(nein % ('dlopen %s/x: y' % Path.home()))
        self.assertEqual(gruende.Gruende(p).wortlaut(), 'dlopen ~/x: y')
        quelle = (REPO/'crates/winmac-gpu/src/pipeline/metal.rs').read_text()+(REPO/'tools/macos/metal-bridge.sh').read_text()+(REPO/'crates/winmac-gpu/src/metal/mod.rs').read_text()
        for x in ('error = %e, ?shaders, "metal: compute pipeline refused"', 'error = %e, ?shaders, "metal: render pipeline refused"', 'the converter refused it (error %u)', '"dlopen %s: %s"',
                  'winmac_metal: the shader converter did not load: %s', '"newLibraryWithData: %s"', '"missing %s"', 'no Metal backend: {e}', 'the library has ABI %d', 'no Metal device, queue'):
            self.assertIn(x, quelle)                                   # die Zeilen, nach denen die Werkstatt sucht, schreibt unser Programm noch so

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

    def test_die_suche_nach_der_einen_dauert_nicht_ewig(self):
        """Schweigt unser Programm an einer Pipeline, wartet sie einmal lange. Beim Suchen genuegt eine Minute: Frueher kamen so drei Stunden zusammen. Wo ein Aufruf auf diesem Mac
        lange braucht, bis er das Erste liefert, wartet sie laenger, und beim naechsten Block wieder so lange wie immer"""
        echt, gewartet = kern.Werkstatt.wine, []

        def wine(w, name, worte, extra, zeile=None, stille=kern.STILLE, **mehr):
            liste = (w.werk/'warm.liste').read_text().split() if name == 'warm' else ()
            if name == 'warm':
                gewartet.append((len(liste), stille))
            return (124, w.logs/'warm.log') if self.eins() in liste else echt(w, name, worte, extra, zeile=zeile, stille=stille, **mehr)
        for n, start, kurz in ((1, None, kern.STILLE_WIEDER), (2, 20, 200)):
            self.bau('k%d' % n)
            gewartet.clear()
            with unittest.mock.patch.object(kern.Werkstatt, 'wine', wine), unittest.mock.patch.object(werkstatt, 'WAERMEN_BLOCK', 30), \
                    (unittest.mock.patch.object(werkstatt.Uhr, 'start', lambda u: start) if start else contextlib.nullcontext()):
                code, z = self.auf_der_platte(500, 'all')
            self.assertEqual((code, sum('makes the program stop' in x['text'] for x in z)), (0, 1), z[-3:])
            self.assertEqual((sum(anzahl == 30 for anzahl, _ in gewartet), {(anzahl == 30, s) for anzahl, s in gewartet}), (3, {(True, 900), (False, kurz)}), gewartet)

    @staticmethod
    def eins():
        return hashlib.md5(b'c0').hexdigest()

    # ---- wenn beim Verbessern etwas steht ---------------------------------------------------------------------------
    def neue(self, schluessel='k1', stehen=5):
        """Fuenf neue Pipelines, und an so vielen davon kommt beim Verbessern niemand vorbei: Statt des Originals liegt dort eine Roehre, in die niemand schreibt. Rueckgabe: diese"""
        self.schein(zeichnen=self.s['zeichnen']+5)
        self.bau(schluessel, 'c%d' % self.s['zeichnen'])
        namen = [hashlib.md5(b'g%d' % (self.s['zeichnen']-1-n)).hexdigest() for n in range(stehen)]
        rohre = [self.speicher/'werkstatt/original'/(hashlib.sha256(k.encode()).hexdigest()+'.ir') for k in namen]
        for x in rohre:
            os.mkfifo(x)
        return rohre

    def beim_verbessern(self):
        """(Die Werkstatt, die gerade daran arbeitet, die Nummern ihrer fuenf Helfer)"""
        p = sp.Popen([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'all', '--json'], env=self.env, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
        self.addCleanup(p.terminate)                                   # scheitert der Test, stuende sie sonst fuer immer da und hielte den Mac wach
        while 'Improving shaders' not in p.stdout.readline():
            self.assertIsNone(p.poll())
        ziel, helfer = time.monotonic()+30, []
        while len(helfer) < 5 and time.monotonic() < ziel:
            time.sleep(.05)
            z = [z.split(None, 2) for z in sp.run(['/bin/ps', '-axo', 'pid=,ppid=,command='], capture_output=True, text=True).stdout.splitlines()]
            helfer = [int(k) for k, von, was in z if von == str(p.pid) and 'spawn_main' in was]
        time.sleep(1)                                                  # jetzt stehen sie, und die anderen sind fertig
        self.assertEqual(len(helfer), 5)
        return p, helfer

    def weg(self, pids):
        """Laeuft davon keiner mehr?"""
        ziel, da = time.monotonic()+10, set(pids)
        while da and time.monotonic() < ziel:
            time.sleep(.05)
            for k in list(da):
                try:
                    os.kill(k, 0)
                except ProcessLookupError:
                    da.discard(k)
        return not da

    def verbessert(self):
        return len((self.speicher/'werkstatt/verbessert.tsv').read_text().splitlines())-1

    def test_ein_toter_helfer_haelt_nicht_alles_an(self):
        """Beendet jemand oder macOS einen Helfer, wartete sie frueher fuer immer: kein Fehler, und das Spiel blieb zu. Jetzt endet sie sofort und zaehlt es, und nach dem zweiten Mal
        startet das Spiel. Was fertig war, bleibt es"""
        self.assertEqual(self.ruf('all')[0], 0)
        rohre = self.neue('k2')                                        # ein anderer Uebersetzer: Dann ist es Pflicht
        for mal in range(2):
            p, helfer = self.beim_verbessern()
            os.kill(helfer[mal], signal.SIGKILL)
            t = time.monotonic()
            aus, fehler = p.communicate(timeout=60)
            self.assertLess(time.monotonic()-t, 10)
            z = json.loads(aus.splitlines()[-1])
            self.assertEqual((p.returncode, fehler, z['art'], self.weg(helfer)), (1, '', 'error', True), z)
            self.assertRegex(z['text'], r'^A part of "Make native" was ended too early \(code -9\), .* It goes on where it stopped\.$')
            self.assertEqual(self.pflicht(self.TROTZDEM if mal else 'Please click it once more'), (not mal, ''))
        for x in rohre:
            x.unlink()
        self.assertEqual((self.ruf('all')[0], self.pflicht(), self.verbessert()), (0, (False, ''), 95))

    def test_anhalten_beim_verbessern(self):
        """Auch wenn gerade alle rechnen: Es haelt sofort an, kein Helfer bleibt zurueck, und beim naechsten Mal fehlt nur noch, was nicht fertig war"""
        self.addCleanup(signal.signal, signal.SIGINT, signal.signal(signal.SIGINT, signal.default_int_handler))      # im Hintergrund gestartet, uebergeht Python das Zeichen
        self.assertEqual(self.ruf('all')[0], 0)
        for signal_ in (signal.SIGINT, signal.SIGTERM):
            davor, rohre = self.verbessert(), self.neue(stehen=2)
            p, helfer = self.beim_verbessern()
            t = time.monotonic()
            p.send_signal(signal_)
            aus, fehler = p.communicate(timeout=60)
            self.assertLess(time.monotonic()-t, 5)
            self.assertEqual((p.returncode, fehler, json.loads(aus.splitlines()[-1])['art'], self.weg(helfer), self.zettel()), (3, '', 'paused', True, 0), aus[-400:])
            self.assertIn(self.verbessert(), range(davor+1, davor+4))
            for x in rohre:
                x.unlink()
            self.assertEqual((self.ruf('all')[0], self.verbessert(), self.lage()[0]), (0, davor+5, True))

    def test_helfer_enden_mit_der_werkstatt(self):
        """Stuerzt sie selbst ab, rechnet keiner weiter und wartet auf jemanden, den es nicht mehr gibt"""
        self.assertEqual(self.ruf('all')[0], 0)
        rohre = self.neue(stehen=2)
        p, helfer = self.beim_verbessern()
        p.kill()
        p.wait(timeout=60)
        for x in rohre:                                                # was sie gerade tun, tun sie noch fertig
            os.close(os.open(x, os.O_WRONLY | os.O_NONBLOCK))
        self.assertTrue(self.weg(helfer))
        p.communicate(timeout=60)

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

    def test_aufraeumen_und_dann_mitten_im_umwandeln_anhalten(self):
        """Nach dem Aufraeumen wird fuer neue Optimierer noch einmal umgewandelt. Wer das anhaelt, bekommt beim naechsten Mal den Rest: Sonst baute das Spiel
        die fehlenden Dateien ohne unsere Optimierer"""
        self.schein(zeichnen=4500)                                     # mehr als ein Block: Angehalten wird dazwischen
        self.ruf('all')
        self.assertEqual(self.ruf('tidy')[0], 0)
        k = json.loads((self.speicher/'beweis.json').read_text())
        k['ergebnis']['short'] = False
        (self.speicher/'beweis.json').write_text(json.dumps(k))
        p = sp.Popen([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'all', '--json'], env=self.env, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
        w, ziel = self.speicher/'werkstatt', time.monotonic()+30
        ir = lambda: len(list(w.glob('cache/metal-cache-v1-f*/ir/*.ir')))
        while p.poll() is None and time.monotonic() < ziel and ((w/'verbessert.tsv').exists() or ir() < 5):
            time.sleep(0.01)
        p.send_signal(signal.SIGTERM)
        aus, fehler = p.communicate(timeout=30)
        self.assertEqual((p.returncode, fehler), (3, ''), aus[-400:])
        self.assertLess(ir(), 4530)
        self.assertEqual(self.ruf('all')[0], 0)
        self.assertEqual((ir(), len(list((w/'original').glob('*.ir')))), (4530, 4530))
        self.assertTrue(self.stand()['bereit'])

    def test_datei_die_die_optimierer_nicht_kennen(self):
        """Sie bleibt, wie sie war, und steht ohne Pruefsumme in der Liste. Das ist kein Schaden auf der Platte"""
        self.ruf('all')
        p = self.speicher/'werkstatt/verbessert.tsv'
        z = p.read_text().splitlines()
        z[1] = z[1].split('\t')[0]+'\t\tkept: error: unknown\t\t\t'
        p.write_text('\n'.join(z)+'\n')
        p = self.speicher/'werkstatt/stand.json'
        s = json.loads(p.read_text())
        s['schritte']['check']['ende'] = None
        p.write_text(json.dumps(s))
        code, z = self.ruf('all')
        self.assertEqual((code, self.stand()['bereit']), (0, True), z[-2:])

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
        kaputt = lambda text: int(re.search(r', (\d+) could not be read\.', text)[1])      # die uebrigen von schein_wine.py sind keine echten Programme
        self.assertEqual(kaputt(self.ruf('overlap')[1][-1]['text']), kaputt(z[-1]['text'])+1)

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

    def test_solange_sie_arbeitet_schlaeft_der_mac_nicht(self):
        """Wer sie anklickt und weggeht, findet sie fertig vor. Danach darf er wieder"""
        self.schein(langsam=.5)
        p = sp.Popen([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'all', '--json'], env=self.env, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
        while '"art": "progress"' not in p.stdout.readline():
            self.assertIsNone(p.poll())
        wach = lambda: '/usr/bin/caffeinate -i -w %d' % p.pid in sp.run(['/bin/ps', '-axo', 'command='], capture_output=True, text=True).stdout.splitlines()
        self.assertTrue(wach())
        p.send_signal(signal.SIGTERM)
        p.communicate(timeout=60)
        self.assertEqual((p.returncode, wach()), (3, False))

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

    # ---- wann "Make native" Pflicht ist, und wann nicht -----------------------------------------------------------
    def stellt(self, **schalter):
        """Schalter des Starters aendern, etwa was ein Update mitbringt"""
        p = self.o/'schalter.json'
        p.write_text(json.dumps(dict(json.loads(p.read_text()), **schalter)))

    def pflicht(self, warum='', s=None):
        """(Pflicht?, was der Spieler zuerst selbst tun muss). Der Satz dazu muss `warum` enthalten, und ohne Pflicht darf keiner da stehen, ausser `warum` nennt ihn"""
        s = s or self.stand()
        self.assertIn(warum, s['warum'])
        self.assertEqual(bool(s['warum']), s['noetig'] or bool(warum), s)
        self.assertLessEqual(len(s['warum']), 260)                      # er steht unter dem grossen Knopf
        return s['noetig'], s['hilft']

    def auf_der_platte(self, frei, *worte):
        """`worte` in diesem Prozess, als waeren `frei` GB frei. Rueckgabe wie ruf()"""
        gb = lambda ordner: frei
        with unittest.mock.patch.object(kern, 'frei_gb', gb), unittest.mock.patch.object(werkstatt, 'frei_gb', gb), unittest.mock.patch.dict(os.environ, self.env), \
                unittest.mock.patch.object(sys, 'argv', ['werkstatt.py', *worte, '--json']), contextlib.redirect_stdout(io.StringIO()) as aus:
            code = werkstatt.main()
        return code, [json.loads(z) for z in aus.getvalue().splitlines()]

    def anderes_macos(self):
        """Als haette ein anderes macOS alles gebaut"""
        s, w = self.speicher/'werkstatt/stand.json', self.speicher/'Warmcache/WERKSTATT.json'
        d = json.loads(s.read_text())
        d.update(archiv='altes macOS', schritte={n: dict(x, kennung='alt') if n in ('warm', 'check', 'publish') else x for n, x in d['schritte'].items()})
        s.write_text(json.dumps(d))
        w.write_text(json.dumps(dict(json.loads(w.read_text()), kennung='alt', basis='alt', grund='alt', build='alt')))
        for n in ('warm.fertig', 'check.fertig'):
            (s.parent/n).write_text('# alt\n')

    def test_pflicht_beim_ersten_mal_nie(self):
        """Wer noch nie fertig war, dem wird es nur empfohlen: davor, mittendrin und mit einer halben Vorbereitung"""
        self.assertEqual(self.pflicht(), (False, ''))
        self.schein(absturz=self.ALLE)
        for _ in range(3):
            self.abbruch()
            self.assertEqual(self.pflicht(), (False, ''))
        self.schein(absturz=[])
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))

    def test_pflicht_wenn_ein_kleiner_teil_fehlt(self):
        """Korrekturen und die Raytracing-Programme, die ein Update neu baut: Das Spiel baute sie erst beim Spielen"""
        self.satz(c1='a', c2='a')
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))
        self.satz(c1='a', c2='b')
        self.assertEqual(self.pflicht('Before you play, this Mac has to make %s. It takes about ' % werkstatt.EINZELN['raytracing']), (True, ''))
        self.bau('k1', 'c2')                                           # so kommt ein Update an: Wie viele es sind, weiss sie noch nicht
        self.assertEqual(self.pflicht('It takes a few minutes.'), (True, ''))
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))
        self.korrigiert(c3=1)
        self.assertEqual(self.pflicht(werkstatt.EINZELN['korrekturen']), (True, ''))
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))

    def test_pflicht_wenn_alles_neu_muss(self):
        """Ein anderes Programm, ein anderes macOS, und wenn davon erst die Haelfte getan ist"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k2')
        self.assertEqual(self.pflicht('The program or the game changed. Before you play, this Mac has to make its shaders again. It takes about '), (True, ''))
        self.bau('k1')
        self.anderes_macos()
        self.assertEqual(self.pflicht('macOS was updated. Before you play, '), (True, ''))
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))
        self.bau('k2')
        w = self.speicher/'werkstatt'
        with unittest.mock.patch.dict(os.environ, self.env):
            gilt = werkstatt.Lauf(True).kennungen()['gewaermt']
        (w/'warm.fertig').write_text('# %s\n%s\tyes\n' % (gilt, self.eins()))      # die erste ist schon gebaut
        self.assertEqual(self.pflicht('Before you play, "Make native" has to finish. It goes on where it stopped.'), (True, ''))

    def test_wer_freiwillig_klickt_und_anhaelt_spielt_weiter(self):
        """Eine neue Fassung kennt mehr Pipelines. Das Spiel geht auch ohne sie, und das bleibt so, wenn jemand "Make native" anklickt und anhaelt, als sie die Liste schon gelesen
        hat. Fehlt dabei etwas, das sein muss, wartet es"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k1', 'c2')
        self.schein(zeichnen=65)
        self.assertEqual(self.pflicht(), (False, ''))
        with unittest.mock.patch.dict(os.environ, self.env):
            l = werkstatt.Lauf(True)
            l.merke('collect', kennung=l.kennungen()['collect'], ende='jetzt')
            l.collect(l.kennungen()['collect'])
        s = self.stand()
        self.assertEqual((self.lage(), s['text'], self.pflicht(s=s)), ((False, False, 90, 95), 'Preparation was stopped and can continue.', (False, '')))
        self.korrigiert(c3=1)
        self.assertEqual(self.pflicht(werkstatt.EINZELN['korrekturen']), (True, ''))
        self.korrigiert()
        self.stellt(**{kern.HAAR: '1'})
        self.assertEqual(self.pflicht('for hair, leaves'), (True, ''))
        self.assertEqual((self.ruf('all')[0], self.pflicht(), self.lage()), (0, (False, ''), (True, False, 95, 95)))

    def test_pflicht_wenn_haar_fehlt(self):
        """Haar, Blaetter und Zaeune, allein und zusammen mit etwas anderem"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.stellt(**{kern.HAAR: '1'})
        self.assertEqual(self.pflicht('the shaders for hair, leaves and fences once more. The old ones can stop the graphics chip for seconds. It takes at most about '), (True, ''))
        self.stellt(WINMAC_SHADER_STEPS_OFF='maske')                     # auch wenn jemand gerade etwas ausprobiert
        self.assertEqual((self.pflicht('for hair, leaves'), self.stand()['text']), ((True, ''), werkstatt.OHNE_HAAR))
        self.stellt(WINMAC_SHADER_STEPS_OFF='')
        self.korrigiert(c3=1)
        self.assertEqual(self.pflicht('new shaders, above all those for hair, leaves and fences.'), (True, ''))
        self.korrigiert()
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))
        self.stellt(**{kern.HAAR: '0'})                                 # "trial locks" will die alten zurueck
        self.assertEqual((self.pflicht(), self.stand()['bereit']), ((False, ''), False))

    def test_pflicht_auf_m1_und_m2(self):
        """Dort zeichnet die Karte Haar, Blaetter und Zaeune seit diesem Update der Reihe nach. Wer es bekommt, macht diese Shader einmal neu, bevor er spielt, und nur diese. Wer dann
        zurueck will ("trial locks") oder auf einem M2 den Befehl versucht ("trial atomic64"), spielt weiter. Die Zeit ist eher zu hoch: Sie zaehlt jede Pipeline, nicht nur die mit Haar"""
        for familie in (1007, 1008):
            with self.subTest(familie=familie):
                shutil.rmtree(self.speicher, ignore_errors=True)
                self.bewiesen()
                self.schein(familie=familie)
                self.stellt(**{kern.HAAR: '0', kern.HAAR_REIHE: '0'})
                echt = kern.geraet()
                with unittest.mock.patch.object(kern, 'geraet', lambda: dict(echt, familie=familie)):
                    lage = lambda: self.auf_der_platte(500, 'status')[1][0]
                    self.assertEqual((self.auf_der_platte(500, 'all')[0], self.pflicht(s=lage())), (0, (False, '')))
                    self.aufrufe()
                    kern.schreib_json(self.speicher/'tempo.json', {n: dict(je_stueck=1, anlauf=0) for n in ('translate', 'convert', 'improve', 'warm', 'check')})
                    self.stellt(**{kern.HAAR_REIHE: '1'})
                    s = lage()
                    self.assertGreaterEqual(s['rest_s'], 3*90)
                    self.assertEqual(self.pflicht('Before you play, this Mac has to make the shaders for hair, leaves and fences once more. The old ones can stop the graphics chip. '
                                                  'It takes at most about %d min on this Mac.' % round(s['rest_s']/60), s=s), (True, ''))
                    self.assertEqual((s['text'], s['hoechstens'], s['fertig']), (werkstatt.OHNE_HAAR.replace(' for seconds', ''), True, s['gesamt']))
                    self.assertEqual((self.auf_der_platte(500, 'all')[0], self.pflicht(s=lage()), lage()['bereit']), (0, (False, ''), True))
                    self.assertEqual(self.aufrufe(), ['shaders all', 'convert 90', 'warm 90', 'warm 90'])
                    self.stellt(**{kern.HAAR_REIHE: '0'})               # "trial locks"
                    self.assertEqual((self.pflicht(s=lage()), lage()['schneller']), ((False, ''), True))
                    self.stellt(**{kern.HAAR_REIHE: '1'})               # sein Ende
                    self.assertEqual((self.pflicht(s=lage()), lage()['bereit']), ((False, ''), True))
        self.stellt(**{kern.HAAR: '1'})                                 # "trial atomic64" auf dem M2
        self.schein(familie=1008)
        with unittest.mock.patch.object(kern, 'geraet', lambda: dict(echt, familie=1008)):
            self.assertEqual((self.pflicht(s=lage()), lage()['text']), ((False, ''), werkstatt.SCHNELLER))
            self.stellt(**{kern.HAAR: '0'})                             # sein Ende, ohne "Make native" dazwischen
            self.assertEqual((self.pflicht(s=lage()), lage()['bereit']), ((False, ''), True))
            self.stellt(**{kern.HAAR: '1'})
            self.assertEqual((self.auf_der_platte(500, 'all')[0], self.pflicht(s=lage())), (0, (False, '')))
            self.stellt(**{kern.HAAR: '0'})                             # und mit: Dann fehlen im fertigen Speicher die der Reihe nach
            self.assertEqual(self.pflicht('for hair, leaves and fences once more.', s=lage()), (True, ''))

    def test_haar_auf_einem_m2_ist_nur_ein_versuch(self):
        """Den Befehl der Karte schaltet dort nur "trial atomic64" ein, und ein Versuch ist nie Pflicht"""
        self.schein(familie=1008)
        echt = kern.geraet()
        with unittest.mock.patch.object(kern, 'geraet', lambda: dict(echt, familie=1008)):
            self.assertEqual(self.auf_der_platte(500, 'all')[0], 0)
            self.stellt(**{kern.HAAR: '1'})
            s = self.auf_der_platte(500, 'status')[1][0]
        self.assertEqual((s['text'], self.pflicht(s=s)), (werkstatt.OHNE_HAAR, (False, '')))

    def test_keine_pflicht_wenn_es_nur_schneller_ginge(self):
        """Neue Optimierer und ein Versuch: Das Spiel nimmt, was da ist. Bringt dasselbe Update aber auch neue Programme, fehlen die wirklich"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.stellt(WINMAC_SHADER_STEPS_OFF='maske')
        self.assertEqual((self.stand()['text'], self.pflicht()), (werkstatt.VERSUCH, (False, '')))
        self.stellt(WINMAC_SHADER_STEPS_OFF='')
        self.wie_frueher()
        self.assertEqual((self.stand()['text'], self.pflicht()), (werkstatt.SCHNELLER, (False, '')))
        self.korrigiert(c3=1)
        self.assertEqual(self.stand()['text'], werkstatt.SCHNELLER_OHNE % werkstatt.EINZELN['korrekturen'])
        self.assertEqual(self.pflicht(werkstatt.EINZELN['korrekturen']), (True, ''))
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))

    def test_keine_pflicht_fuer_das_paket_oder_eine_neue_liste(self):
        """Beides aendert kein Bild: die gepackte Datei, und dass eine neue Fassung vielleicht mehr kennt"""
        self.assertEqual(self.ruf('all')[0], 0)
        (self.speicher/'code.pack').unlink()
        self.assertEqual((self.stand()['klein'], self.pflicht()), (True, (False, '')))
        self.bau('k1', 'c2')
        self.assertEqual((self.stand()['text'], self.pflicht()), (werkstatt.OHNE_PAKET_NEU, (False, '')))
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k1', 'c3')
        self.assertEqual((self.stand()['text'], self.pflicht()), (werkstatt.FERTIG_NEU, (False, '')))

    def test_ohne_die_zwischendateien_entscheidet_der_fertige_speicher(self):
        """Wer werkstatt/ geloescht hat, um Platz zu schaffen, spielt weiter: Der fertige Speicher passt ja. Nur wenn der sagt, dass ihm etwas fehlt, wartet das Spiel"""
        self.korrigiert(c3=1)
        self.assertEqual(self.ruf('all')[0], 0)
        shutil.rmtree(self.speicher/'werkstatt')
        self.assertEqual(self.pflicht(), (False, ''))
        self.stellt(**{kern.HAAR: '1'})
        self.assertEqual(self.pflicht('for hair, leaves'), (True, ''))
        self.stellt(**{kern.HAAR: '0'})
        self.bau('k2')
        self.assertEqual(self.pflicht('The program or the game changed.'), (True, ''))
        self.bau('k1')
        self.assertEqual((self.pflicht(), self.ruf('all')[0], self.pflicht(), self.stand()['bereit']), ((False, ''), 0, (False, ''), True))

    def test_pflicht_auch_mit_dem_zweiten_satz(self):
        """Mit "M3/M4 Experimental Shader Speedup" liegen zwei Saetze da. Es zaehlt der, den das Spiel nimmt, auch bei Haar und bei Versuchen"""
        self.assertEqual((self.um('1')[0], self.ruf('all')[0], self.pflicht()), (False, 0, (False, '')))
        for _ in range(2):                                             # eingeschaltet fehlt der zweite Satz, und wer nicht warten will, schaltet es wieder aus
            self.assertEqual((self.um('0')[0], self.pflicht(werkstatt.PFLICHT_M5+' It takes about ')), (False, (True, '')))
            self.assertTrue(self.stand()['warum'].endswith(' on this Mac.'+werkstatt.PFLICHT_M5_AUS))
            self.assertEqual((self.um('1')[0], self.pflicht()), (True, (False, '')))
        self.um('0')
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))
        self.stellt(**{kern.HAAR: '1'})
        self.assertEqual([(self.um(x)[0], self.pflicht('for hair, leaves')) for x in '01'], [(False, (True, ''))]*2)
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))
        self.assertEqual((self.um('0')[0], self.pflicht('Before you play')), (False, (True, '')))
        self.assertEqual((self.ruf('all')[0], self.pflicht(), self.um('1')[0], self.pflicht()), (0, (False, ''), True, (False, '')))

    def test_haar_beim_zweiten_satz_von_frueher(self):
        """Bis 2026-12-28-4 stand bei dem Satz, den das Spiel gerade nicht nimmt, nicht, ob die Shader fuer Haar dabei sind. Dann weiss es niemand, und deswegen wartet das Spiel nicht.
        Nennt es der ganze Speicher nicht, ist er aelter als sie: Dann fehlen sie"""
        self.stellt(**{kern.HAAR: '1'})
        for wert in '10':
            self.um(wert)
            self.assertEqual(self.ruf('all')[0], 0)
        p = self.speicher/'Warmcache/WERKSTATT.json'
        d = json.loads(p.read_text())
        self.assertEqual((d['haar'], [x.pop('haar') for x in d['auch']]), (True, [True]))
        p.write_text(json.dumps(d))
        shutil.rmtree(self.speicher/'werkstatt')                       # ohne die Zwischendateien, oder mit neuen Optimierern, sagt es nur noch dieser Speicher
        self.assertEqual([(self.um(x)[0], self.pflicht()) for x in '01'], [(False, (False, ''))]*2)
        d.pop('haar')
        p.write_text(json.dumps(d))
        self.assertEqual([(self.um(x)[0], self.pflicht('for hair, leaves')) for x in '01'], [(False, (True, ''))]*2)

    def test_haar_fehlt_auch_beim_zweiten_satz(self):
        """Wird aus einem Speicher, der so alt ist, der zweite Satz, steht dort danach, dass sie fehlen"""
        self.um('1')
        self.assertEqual(self.ruf('all')[0], 0)
        p = self.speicher/'Warmcache/WERKSTATT.json'
        p.write_text(json.dumps({n: x for n, x in json.loads(p.read_text()).items() if n != 'haar'}))
        self.stellt(**{kern.HAAR: '1'})
        self.um('0')
        self.assertEqual((self.ruf('all')[0], self.pflicht(), [x['haar'] for x in json.loads(p.read_text())['auch']]), (0, (False, ''), [False]))
        self.assertEqual((self.um('1')[0], self.pflicht('for hair, leaves')), (False, (True, '')))

    def test_pflicht_wenn_der_schalter_ausging(self):
        """Auf einem M3 oder M4 gibt es nur den Satz mit "M3/M4 Experimental Shader Speedup", und jemand schaltet es aus, oder der Starter tut es nach einem Haenger: Dann steht
        genau das da, und nie, dass man es wieder einschalten soll"""
        self.um('0')
        self.assertEqual((self.ruf('all')[0], self.pflicht()), (0, (False, '')))
        self.um('1')
        self.assertEqual(self.pflicht(werkstatt.PFLICHT_M5_WEG+' It takes about '), (True, ''))
        self.assertTrue(self.stand()['warum'].endswith(' on this Mac.'))
        self.bau('k2')          # diesen Schalter stellt auf einem M5 nur "trial checks", darum heisst es dort so
        self.assertEqual(self.pflicht(('You started or ended a trial ("./Start.command trial").' if self.g['familie'] >= 1010 else ' changed.')+' Before you play, this Mac has to make its shaders again.'), (True, ''))

    # ---- der Platz, den es dafuer braucht ---------------------------------------------------------------------------
    def braucht(self):
        """GB, die sie jetzt verlangt"""
        s = self.auf_der_platte(0, 'status')[1][0]
        self.assertEqual((s['noetig'], s['hilft'], s['platz']['frei'], s['platz']['fehlt']), (True, 'platz', 0, s['platz']['braucht']), s)
        return s['platz']['braucht']

    def test_eine_volle_platte_bleibt_gesperrt(self):
        """Wer keinen Platz hat, macht welchen: Der Satz nennt, was es braucht, was frei ist und was fehlt. Ist es frei, geht es ohne Weiteres los. Wie oft auch immer
        jemand es vorher versucht, es zaehlt nicht als Fehler"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.aufrufe()
        self.korrigiert(c3=1)
        satz = r'its disk is too full\. That needs ([\d.]+) GB of free space, and 1\.2 GB are free\. Please free up ([\d.]+) GB more\.$'
        for _ in range(3):
            s = self.auf_der_platte(1.26, 'status')[1][0]
            self.assertEqual(self.pflicht('free space', s), (True, 'platz'))
            braucht, fehlt = map(float, re.search(satz, s['warum']).groups())
            self.assertEqual((s['platz'], round(1.2+fehlt, 1)), (dict(braucht=braucht, frei=1.2, fehlt=fehlt), braucht))
            code, z = self.auf_der_platte(1.26, 'all')
            self.assertEqual((code, z[-1]['art']), (1, 'error'))
            self.assertIn('It needs %g GB, and 1.2 GB are free. Please free up %g GB more.' % (braucht, fehlt), z[-1]['text'])
            self.assertEqual(self.aufrufe(), [])                       # sie faengt gar nicht erst an
        s = self.auf_der_platte(1.2+fehlt, 'status')[1][0]             # genau so viel reicht dann auch
        self.assertEqual((s['platz'], self.pflicht('It takes about ', s)), (None, (True, '')))
        self.assertEqual((self.auf_der_platte(1.2+fehlt, 'all')[0], self.pflicht()), (0, (False, '')))

    def test_ein_kleiner_rest_braucht_wenig_platz(self):
        """Fruehere Fassungen verlangten fuer jeden Rest 8 GB. Was es wirklich braucht, haengt daran, was fehlt"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.korrigiert(c3=1)
        klein = self.braucht()
        self.korrigiert()
        self.stellt(**{kern.HAAR: '1'})
        haar = self.braucht()
        self.stellt(**{kern.HAAR: '0'})
        self.bau('k2')
        alles = self.braucht()
        self.bau('k1')
        self.anderes_macos()
        macos = self.braucht()
        self.assertTrue(2 < klein < haar < 3 < macos < 5 < alles <= 8, (klein, haar, macos, alles))

    def test_der_platz_wird_aufgerundet(self):
        """Wer genau so viel frei macht, wie da steht, hat danach genug"""
        with unittest.mock.patch.dict(os.environ, self.env):
            w = kern.Werkstatt()
        for gb, frei, soll in ((2.31, 1.26, dict(braucht=2.4, frei=1.2, fehlt=1.2)), (2.3, 2.29, dict(braucht=2.3, frei=2.2, fehlt=.1)), (15, 14, dict(braucht=15, frei=14, fehlt=1)), (2.31, 2.31, None)):
            with unittest.mock.patch.object(kern, 'frei_gb', lambda ordner: frei):
                self.assertEqual(w.platz(gb), soll)

    def test_solange_sie_arbeitet_ist_die_platte_nicht_zu_voll(self):
        """Sie schreibt gerade selbst. Dass der Platz knapp wird, sagt sie, wenn sie daran scheitert"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k2')
        self.assertEqual(self.pflicht('its disk is too full', self.auf_der_platte(1, 'status')[1][0]), (True, 'platz'))
        with open(self.speicher/'werkstatt/sperre', 'a+') as h:
            fcntl.flock(h, fcntl.LOCK_EX)
            s = self.auf_der_platte(1, 'status')[1][0]
        self.assertEqual((s['laeuft'], s['platz'], self.pflicht('Before you play', s)), (True, None, (True, '')))

    def test_beim_ersten_mal_braucht_es_viel_platz(self):
        code, z = self.auf_der_platte(14, 'all')
        self.assertEqual((code, z[-1]['text']), (1, 'There is not enough free space for "Make native". It needs 15 GB, and 14 GB are free. Please free up 1 GB more.'))
        self.assertEqual(self.auf_der_platte(15, 'all')[0], 0)

    # ---- wenn sie an uns scheitert ----------------------------------------------------------------------------------
    def scheitert(self, mal=1, **womit):
        """`mal` Durchgaenge, die an unserem Programm scheitern, und danach ist das Programm wieder heil"""
        self.schein(**(womit or dict(absturz=self.ALLE)))
        for _ in range(mal):
            self.abbruch()
        self.schein(absturz=[], geht_nicht=[], warum='', vorweg='')

    def zettel(self):
        return len(list((self.speicher/'werkstatt').glob('gescheitert-*')))

    TROTZDEM = 'You can play without "Make native": it stopped with an error of HybridMac twice in a row.'

    def test_nach_zwei_fehlern_von_uns_geht_das_spiel_wieder(self):
        """Einer reicht nicht. Danach zaehlt es von vorn: nach einem guten Ende, mit einer neuen Fassung und mit einem neuen macOS"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k2', 'c2')
        self.scheitert()
        self.assertEqual(self.pflicht('"Make native" stopped with an error the last time. Please click it once more'), (True, ''))
        self.scheitert()
        s = self.stand()
        self.assertEqual((self.pflicht(self.TROTZDEM, s), s['bereit'], s['platz']), ((False, ''), False, None))
        self.scheitert()
        self.assertEqual(self.pflicht('3 times in a row'), (False, ''))
        self.bau('k2', 'c3')                                           # das naechste Update hat den Fehler vielleicht nicht mehr
        self.assertEqual(self.pflicht('Before you play'), (True, ''))
        self.scheitert(2)
        self.assertEqual((self.pflicht(self.TROTZDEM), self.zettel()), ((False, ''), 2))      # und die Zettel der alten Fassung sind weg
        self.assertEqual((self.ruf('all')[0], self.zettel(), self.pflicht()), (0, 0, (False, '')))
        self.bau('k3', 'c3')
        self.scheitert(2)
        self.assertEqual(self.pflicht(self.TROTZDEM), (False, ''))
        echt = kern.geraet()
        with unittest.mock.patch.object(kern, 'geraet', lambda: dict(echt, build='99Z1')):
            s = self.auf_der_platte(500, 'status')[1][0]
        self.assertEqual(self.pflicht('Before you play', s), (True, ''))

    def test_mit_einer_zeile_bleibt_es_immer_pflicht(self):
        """FREI_NACH = 0 in werkstatt.py nimmt die Ausnahme zurueck, sonst aendert sich nichts"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k2')
        self.scheitert(3)
        self.assertEqual(self.pflicht('3 times in a row'), (False, ''))
        with unittest.mock.patch.object(werkstatt, 'FREI_NACH', 0):
            self.assertEqual(self.pflicht('Please click it once more', self.auf_der_platte(500, 'status')[1][0]), (True, ''))

    def test_was_nicht_als_fehler_zaehlt(self):
        """Anhalten, das Terminalfenster schliessen, die App beenden, eine volle Platte und ein laufendes Spiel: Es bleibt Pflicht, wie oft es auch vorkommt"""
        for s, wie in ((signal.SIGINT, signal.default_int_handler), (signal.SIGHUP, signal.SIG_DFL)):      # im Hintergrund oder mit nohup gestartet, uebergeht Python das Zeichen
            self.addCleanup(signal.signal, s, signal.signal(s, wie))
        self.assertEqual(self.ruf('all')[0], 0)
        self.schein(langsam=.5)                                        # so ist sie auf keinem Mac fertig, bevor jemand anhaelt
        for i, signal_ in enumerate((signal.SIGTERM, signal.SIGHUP, signal.SIGINT, None)):      # None: niemand hoert mehr zu
            self.bau('k%d' % (i+4))
            p = sp.Popen([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'all', '--json'], env=self.env, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
            while '"art": "progress"' not in p.stdout.readline():
                self.assertIsNone(p.poll())
            self.assertEqual((self.zettel(), self.pflicht('Before you play')), (1, (True, '')))      # solange sie arbeitet, zaehlt ihr Zettel nicht
            if signal_:
                p.send_signal(signal_)
            else:
                p.stdout.close()
            p.wait(timeout=60)
            p.stderr.close()
            p.stdout.close()
            self.assertEqual((p.returncode == 3, self.zettel(), self.pflicht('Before you play')), (bool(signal_), 0, (True, '')), signal_)
        self.schein(langsam=0, geht_nicht=self.ALLE, warum='x', vorweg='[archive-save] error mode=sidecar err=No space left on device')
        for _ in range(3):
            self.assertIn('The disk is full.', self.abbruch())
        self.assertEqual((self.zettel(), self.pflicht('Before you play')), (0, (True, '')))
        self.schein(geht_nicht=[], warum='', vorweg='')
        self.bau('k3')
        with unittest.mock.patch.object(werkstatt.Lauf, 'translate', side_effect=OSError(errno.ENOSPC, 'No space left on device')):
            for _ in range(3):
                self.assertIn('No space left', self.auf_der_platte(500, 'all')[1][-1]['text'])
        self.assertEqual((self.zettel(), self.pflicht('Before you play')), (0, (True, '')))

    def test_wo_sie_nicht_schreiben_darf(self):
        """Nach einem Aufruf mit sudo gehoert ihr Ordner root. Dann scheitert sie jedes Mal, noch bevor sie es zaehlen kann: Das Spiel startet, und der Satz nennt den Ordner"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k2')
        w = self.speicher/'werkstatt'
        for p, recht in ((w, 0o500), (w/'sperre', 0o400)):
            war = p.stat().st_mode & 0o777
            p.chmod(recht)
            try:
                self.assertIn('Permission denied', self.abbruch())
                s = self.stand()
            finally:
                p.chmod(war)
            self.assertEqual((s['noetig'], s['hilft'], s['platz'], s['warum']), (False, '', None, werkstatt.KEIN_RECHT % w))
            self.assertEqual(self.pflicht('Before you play'), (True, ''))
        shutil.rmtree(w)                                               # noch nicht angelegt: Dann zaehlt der Ordner darueber
        self.assertEqual(self.pflicht('Before you play'), (True, ''))

    def test_ein_absturz_der_werkstatt_zaehlt(self):
        """Auch wenn sie keine Zeit mehr hat, etwas aufzuschreiben, und wenn der Fehler in ihr selbst steckt: Dann steht er in einem Satz da und im Protokoll, wo"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k2')
        self.schein(langsam=.5)
        p = sp.Popen([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'all', '--json'], env=self.env, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
        while '"art": "progress"' not in p.stdout.readline():
            self.assertIsNone(p.poll())
        p.kill()
        p.communicate(timeout=60)
        self.schein(langsam=0)
        self.assertEqual(self.pflicht('Please click it once more'), (True, ''))
        with unittest.mock.patch.object(werkstatt.Lauf, 'translate', side_effect=KeyError('unbedacht')):
            code, z = self.auf_der_platte(500, 'all')
        self.assertEqual((code, z[-1]['art']), (1, 'error'))
        self.assertRegex(z[-1]['text'], r"^HybridMac made an error \(KeyError\('unbedacht'\)\)\. .* Log: /.*/error\.log$")
        self.assertIn('KeyError', Path(z[-1]['text'].partition('Log: ')[2]).read_text())
        self.assertEqual(self.pflicht(self.TROTZDEM), (False, ''))

    def test_fertig_und_trotzdem_nicht_fertig(self):
        """Sagte sie jedes Mal "fertig" und der Speicher passte doch nicht, kaeme sonst niemand mehr ins Spiel"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k2')
        with unittest.mock.patch.object(werkstatt.Lauf, 'publish', lambda l, k: (90, 90)), unittest.mock.patch.object(werkstatt.Lauf, 'pack', lambda l, k: (90, 90)):
            for _ in range(2):
                self.assertEqual(self.auf_der_platte(500, 'all')[0], 0)
        self.assertEqual(self.pflicht(self.TROTZDEM), (False, ''))

    def test_was_setup_richten_kann(self):
        """Laedt Apples Umwandler nicht, bleibt es Pflicht, mit dem Weg dorthin, egal wie oft jemand es versucht. Lief Setup seitdem, geht der Knopf wieder. Liegt es
        danach noch immer daran, kann der Spieler nichts mehr tun"""
        self.assertEqual(self.ruf('all')[0], 0)
        self.bau('k2')
        kaputt = dict(geht_nicht=self.ALLE, warum=('dlopen %s: %s' % (self.LANG, self.LADEN))[:255], vorweg='winmac_metal: the shader converter did not load: '+self.LADEN)
        self.scheitert(3, **kaputt)
        self.assertEqual(self.pflicht('"Make native" stopped. Apple\'s shader converter did not load.'), (True, 'setup'))
        p = self.o/'zustand/pfade.json'
        os.utime(p, ns=(time.time_ns(),)*2)                            # Setup lief
        self.assertEqual(self.pflicht('Before you play'), (True, ''))
        self.scheitert(1, **kaputt)
        self.assertEqual(self.pflicht('in a row'), (False, ''))
        self.assertEqual((self.ruf('all')[0], self.zettel(), self.pflicht()), (0, 0, (False, '')))

    def test_im_terminal_steht_es_auch(self):
        self.assertEqual(self.ruf('all')[0], 0)
        self.korrigiert(c3=1)
        r = sp.run([sys.executable, '-I', '-B', '-S', str(WERK/'werkstatt.py'), 'status'], env=self.env, capture_output=True, text=True)
        self.assertRegex(r.stdout, r'Before you play, this Mac has to make .*\n89 of 90 pipelines ready\.')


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


class Paket(unittest.TestCase):
    """packen.py fuer sich: Es muss genau das schreiben, was unser Programm liest (crates/winmac-gpu/src/pipeline/dxil_pack.rs)"""

    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.o = Path(t.name)
        self.p = self.o/'code.pack'

    @staticmethod
    def eintrag(stufe, b):
        return b'VSH2'+struct.pack('<II', stufe, len(b))+b+b'was sonst noch dazugehoert'

    @staticmethod
    def paar(mesh, pixel=None):
        return b'VSL1'+struct.pack('<I', len(mesh))+mesh+(b'\1'+struct.pack('<I', len(pixel))+pixel if pixel else b'\0')

    def packe(self, *dateien):
        for i, b in enumerate(dateien):
            (self.o/'shaders/ab').mkdir(parents=True, exist_ok=True)
            (self.o/('shaders/ab/%03d' % i)).write_bytes(b)
        return packen.packen([self.o/'shaders'], self.p, self.o)

    def test_dasselbe_format_wie_im_leser(self):
        """Dieselbe kleine Datei baut der Leser in seiner eigenen Pruefung von Hand (the_workshop_writes_this_format) und nimmt sie: gleiche Pruefsumme, gleiche Datei"""
        mesh, rechnen = self.eintrag(6, b'guest'), self.eintrag(7, b'ABCDE')
        self.assertEqual(self.packe(self.paar(mesh), rechnen, mesh), (2, 144))
        self.assertEqual(packen.blake3()(self.p.read_bytes()).hex(), 'bea54fda4523d04b3094ba0dd1ff06d3c470b92aa14562b01921c96ea49b9e2b')
        self.assertEqual((packen.lesbar(self.p), list(gepackt(self.p).values())), (2, [b'ABCDE', b'guest']))

    def test_was_im_speicher_steht(self):
        a, b = self.eintrag(6, b'mesh'), self.eintrag(5, b'pixel')
        for datei, soll in ((self.eintrag(7, b'x'), [(7, b'x')]), (self.paar(a, b), [(6, b'mesh'), (5, b'pixel')]), (self.paar(a), [(6, b'mesh')]),
                            (b'VSHEgeht nicht', []), (b'', []), (b'VSL1', []), (self.eintrag(7, b''), [])):
            self.assertEqual([(s, datei[wo:wo+n]) for s, wo, n in packen.programme(datei)], soll, datei)
            for ende in range(len(datei)):                             # abgeschnitten: hoechstens weniger, nie etwas anderes
                self.assertLessEqual({(s, datei[wo:wo+n]) for s, wo, n in packen.programme(datei[:ende])}, set(soll))

    def test_was_der_leser_nicht_nimmt(self):
        self.packe(self.eintrag(7, b'ABCDE'))
        gut = self.p.read_bytes()
        self.assertEqual((len(gut), packen.lesbar(self.p)), (80, 1))
        self.p.chmod(0o600)
        falsch = [gut[:n] for n in range(80)]+[gut+b'\0']
        falsch += [gut[:ab]+struct.pack('<Q', x)+gut[ab+8:] for ab, x in ((0, 0), (8, 0), (8, 65537), (48, 0), (48, 65), (48, 2**64-1), (56, 0), (56, 17), (56, 2**64-1))]
        doppelt = gut[:8]+struct.pack('<Q', 2)+gut[16:48]+struct.pack('<QQ', 112, 5)+gut[16:48]+struct.pack('<QQ', 128, 5)+gut[64:]*2
        for b in falsch+[doppelt]:
            self.p.write_bytes(b)
            self.assertEqual(packen.lesbar(self.p), 0, b)
        self.assertEqual(packen.lesbar(self.o/'gibt es nicht'), 0)

    def test_was_nicht_hineinpasst_bleibt_draussen(self):
        """Mehr als den Leser gibt es nie. Die Rechenprogramme gehen vor, danach fehlt nur, was wirklich keinen Platz mehr hat"""
        alle = [self.eintrag(5, b'%02d' % i*400) for i in range(5)]+[self.eintrag(7, b'rechnen'), self.eintrag(5, b'klein')]
        with unittest.mock.patch.object(packen, 'HOECHSTENS', 2000):
            n, gross = self.packe(*alle)
            self.assertEqual((n, gross <= 2000, packen.lesbar(self.p)), (4, True, 4))
        self.assertEqual([b[:7] for b in gepackt(self.p).values()], [b'rechnen', b'0000000', b'0101010', b'klein'])
        with unittest.mock.patch.object(packen, 'PROGRAMME_MAX', 3):
            self.assertEqual(self.packe(*alle)[0], 3)

    def test_eine_fast_volle_platte(self):
        """Die Datei macht die Platte nie voll: Bleibt daneben zu wenig frei, wird sie gar nicht erst angefangen, und die Meldung nennt beide Zahlen"""
        frei = lambda b: unittest.mock.patch.object(packen.shutil, 'disk_usage', lambda _: unittest.mock.Mock(free=b))
        with frei(packen.FREI_BLEIBT+79), self.assertRaisesRegex(packen.Platz, r'needs 0\.0 GB and 2 GB have to stay free, but only 2\.0 GB are'):
            self.packe(self.eintrag(7, b'ABCDE'))
        self.assertEqual([p.name for p in self.o.glob('code.pack*')], [])
        with frei(packen.FREI_BLEIBT+80):
            self.assertEqual(self.packe(self.eintrag(7, b'ABCDE')), (1, 80))

    def test_ohne_schreibschutz_keine_datei(self):
        """Etwa auf exFAT: Was sich dort noch aendern laesst, naehme der Leser nie, und dann belegt es auch keinen Platz"""
        with unittest.mock.patch.object(packen.os, 'fchmod', lambda *_: None), self.assertRaisesRegex(packen.Unmoeglich, 'read-only'):
            self.packe(self.eintrag(7, b'ABCDE'))
        self.assertEqual([p.name for p in self.o.glob('code.pack*')], [])

    def test_blake3_wird_erst_geprueft(self):
        self.assertEqual(packen.blake3()(b'abc').hex(), '6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85')
        with unittest.mock.patch.object(packen, 'PROBE', ((b'', '00'*32),)), self.assertRaisesRegex(packen.Unmoeglich, 'wrong results'):
            packen.blake3()
        with unittest.mock.patch.object(packen.irbau, 'llvm', lambda: self.o/'bin'), self.assertRaisesRegex(packen.Unmoeglich, 'does not offer'):
            packen.blake3()


class Einzelnes(unittest.TestCase):
    def test_nie_in_ein_repo(self):
        with self.assertRaises(kern.Abbruch):
            kern.ausserhalb(REPO/'speicher')
        with tempfile.TemporaryDirectory() as t:
            (Path(t)/'.git').mkdir()
            with self.assertRaises(kern.Abbruch):
                kern.ausserhalb(Path(t)/'a/b')

    def test_unbewiesene_schritte_fallen_weg(self):
        import beweisen
        import kette
        rezepte, soll = (json.loads((WERK/n).read_text()) for n in ('rezepte.json', 'beweis/soll.json'))
        self.assertEqual(set(kette.BEWEIS.values()), set(beweisen.BEWEISE))
        self.assertEqual(set(soll)-{'about'}, set(beweisen.RECHNEN))
        for name in ('full', 'careful'):
            for art, r in rezepte[name].items():
                alles = kette.rezept_fuer(r, (*beweisen.BEWEISE, *kette.CHIP.values()))
                self.assertEqual(alles, r, (name, art))
                ohne = kette.rezept_fuer(r, ()) or ''
                self.assertFalse(set(re.split(r'[,+]', ohne)) & {*kette.BEWEIS, *kette.CHIP}, (name, art))

    def test_zwei_lesungen_ein_befehl(self):
        """Hier wird nur gebaut, nichts laeuft auf der Grafikkarte. Programme, die wirklich anders sind, muessen auch anders herauskommen."""
        import beweisen
        with tempfile.TemporaryDirectory() as t:
            erg, text = beweisen.gleiche(t)
            if any('could not be built' in x for x in text['reads']):
                self.skipTest('no clang')
            self.assertEqual((erg, text), ({'reads': True}, {'reads': ['passed']}))
            self.assertEqual(os.listdir(t), [])
            echt = beweisen.maschinencode
            for falsch in (lambda b: 0, lambda b: [*echt(b), b], lambda b: echt(b'')):          # alles gleich, alles anders, nichts zu lesen
                with unittest.mock.patch.object(beweisen, 'maschinencode', falsch):
                    self.assertEqual(beweisen.gleiche(t)[0], {'reads': False})
            alle = beweisen.laufen
            for art in beweisen.ZEICHNEN:                                    # eine Art fehlt: nichts bewiesen
                with unittest.mock.patch.object(beweisen, 'laufen', lambda *w: [x for x in alle(*w) if not x['pair'].endswith(art)]):
                    self.assertEqual(beweisen.gleiche(t), ({'reads': False}, {'reads': ['missing']}))
            with unittest.mock.patch.object(beweisen, 'bauen', unittest.mock.Mock(side_effect=OSError('no clang'))):
                self.assertEqual(beweisen.gleiche(t), ({'reads': False}, {'reads': ['no clang']}))

    def test_auch_mit_dem_niedrigsten_vorrang(self):
        """Dort lehnt macOS os.nice ab. Ein Rechenhelfer darf daran nicht sterben: Der Pool startete ihn sonst endlos neu, und die Werkstatt stand still."""
        r = sp.run(['/usr/bin/nice', '-n', '20', sys.executable, '-I', '-B', '-c', 'import sys; sys.path[:0] = sys.argv[1:]; import werkstatt; werkstatt.still(); print("da")',
                    str(WERK/'optimierer'), str(WERK), str(REPO/'tools/einrichten')], capture_output=True, text=True)
        self.assertEqual((r.stdout, r.stderr), ('da\n', ''))

    def test_was_llvm_schon_kennt_muss_es_nicht_noch_einmal_ansehen(self):
        import verbessern
        neu, gerufen = b'neu', []
        kette = unittest.mock.Mock(art_von=lambda q: 'Compute', rezept_fuer=lambda r, b: r, wandle=lambda q, r: (neu, dict(adr_fraglich=0)),
                                   formal=lambda b: gerufen.append(b) or 'LLVM: no')
        with unittest.mock.patch.multiple(verbessern, kette=kette, huelle_ok=lambda b: None):
            self.assertEqual(verbessern.verbessere(b'alt', ('zeros', 'short', 'reciprocal'), [hashlib.sha256(neu).hexdigest()])[0], neu)
            self.assertEqual(gerufen, [])
            self.assertEqual(verbessern.verbessere(b'alt', ('zeros', 'short', 'reciprocal'), ['0'])[0], None)
            self.assertGreaterEqual(len(gerufen), 2)

    def test_abschnitte_ohne_shader(self):
        """Kommt in eigenen Angaben zum Spiel ein Abschnitt dazu, der keinen Shader nennt, gelten die vorbereiteten weiter: Die Kennung ist die von vorher. Jeder andere zaehlt"""
        with tempfile.TemporaryDirectory() as t:
            p = Path(t)/'titel.toml'
            def kennung(dazu=''):
                p.write_text('[functions.other]\nrva = 1\n\n[groups]\nlist = [\n  "a",\n]\n'+dazu)
                return kern.angaben(p)
            for name in ('first_person', 'prompts', 'prompts_live', 'seat', 'functions.assign_text'):
                self.assertEqual(kennung('\n[%s]\nx = { rva = 7, bytes = [1] }\n' % name), kennung(), name)
                self.assertNotEqual(kennung('\n[%s_too]\nx = 1\n' % name), kennung(), name)
        for name in ('WINMAC_PROMPTS_LIVE', 'WINMAC_PROMPTS_FOLLOW'):       # welche Knopfsymbole zu sehen sind, steht auch in keinem
            self.assertTrue(kern.NUR_FAHRT.fullmatch(name), name)

    def test_nur_fahrtschalter_fallen_weg(self):
        for n in ('WINMAC_LOG', 'WINMAC_PAD_SETTINGS', 'WINMAC_OFFSCREEN', 'WINMAC_METAL_CACHE', 'WINMAC_SHADER_HINWEIS', 'WINMAC_M4_NOTBREMSE', 'WINMAC_M4_WEITER', 'WINMAC_M4_NEW_QUEUE', 'WINMAC_M4_NEW_QUEUE_TEST', 'WINMAC_M4_OLD_QUEUE_TEST', 'WINMAC_M4_ERHOLUNG', 'WINMAC_M4_ERHOLUNG_TEST', 'WINMAC_M4_FSR4_BLAME',
                  *('WINMAC_M4_'+n for n in ('MESH_PASSES', 'ROW_WAIT', 'COUNTS_CLEAR', 'GROUP_CHECK', 'ALTE_LUECKEN', 'MARKS_AFTER_ERROR', 'RT_SIDE', 'RAY_START', 'RAY_START_AFTER_ERROR', 'SLOW_PASSES', 'DUMP_DIR', 'MESH_OWN_COUNT', 'LODBIAS')), 'WINMAC_RT_FENCE_SPLIT', 'WINMAC_ANISOTROPY', 'WINMAC_SECOND_LODBIAS', 'WINMAC_METAL_WHOLE_PRIMITIVES', 'WINMAC_METAL_ATOMIC_LAYERS', 'WINMAC_METAL_VIEW_KINDS',
                  'WINMAC_FSR4_ROOT', 'WINMAC_FSR4_WAYS', 'WINMAC_DXIL_PACK', 'WINMAC_PAD_SCRIPT', 'WINMAC_ONE_PAD', 'WINMAC_NATIVE_PADS', 'WINMAC_HYBRID_MENU', 'WINMAC_MENU_LOOK', 'WINMAC_FIRST_PERSON', 'WINMAC_FIRST_PERSON_EXPLICIT', 'WINMAC_PROMPTS', 'WINMAC_PROMPTS_DUMP', 'WINMAC_METAL_ATOMIC_ROOM', 'WINMAC_HDR', 'WINMAC_HDR_WHITE', 'WINMAC_RENDER_AT', 'WINMAC_TRIAL_SHAPE', 'WINMAC_PICTURE_ASPECT', 'WINMAC_FRAME_HZ', 'WINMAC_FRAME_HZ_NOW', 'WINMAC_REDSTONE_FG', 'WINMAC_REDSTONE_ROOT',
                  *('WINMAC_REDSTONE_'+n for n in ('MATH', 'CLEAN', 'NEURAL')), 'WINMAC_WIRE_MOTION', 'WINMAC_WIRE_GUARD', 'WINMAC_WIRE_OVERLAY_SEEN', 'WINMAC_WIRE_AA', 'WINMAC_SEAT', 'WINMAC_DUALSENSE_TRIGGERS', 'WINMAC_TRIGGER_TRACE', 'WINMAC_MAP_MOUSE', 'WINMAC_MOUSE_CURVE', 'WINMAC_MOUSE_UPDOWN', 'WINMAC_MOUSE_AIM', 'WINMAC_PAD_ECHO', 'WINMAC_PAD_STICKS', 'WINMAC_THREAD_FLOOR', 'WINMAC_TRAP_RETURNS', 'WINMAC_REFERENCE_FIX', 'WINMAC_METAL_TIGHT', 'WINMAC_METAL_TIGHT_GB', 'WINMAC_METAL_VIEW_AGE', 'WINMAC_SOUND_PICTURE', 'WINMAC_CLOUD_MOTION', 'WINMAC_CLOUD_MOTION_BEAT', 'WINMAC_METALFX_MOTION_SHARP', 'WINMAC_METALFX_MOTION_SHARP_BEAT', 'WINMAC_METALFX_DROPS', 'WINMAC_METALFX_DROPS_BEAT', 'WINMAC_METALFX_DIRECT', 'WINMAC_METALFX_DIRECT_BEAT', 'WINMAC_AMBIENT_OPEN', 'WINMAC_VIGNETTE', 'WINMAC_HEAT_HAZE', 'WINMAC_AIR_FULL_PICTURE', 'WINMAC_DISTANCE_BLUR', 'WINMAC_DEPTH_OF_FIELD', *('WINMAC_METALFX_FG_'+n for n in ('DISPLAYS', 'SPACING', 'PACING', 'GUARD', 'MARKS', 'PRESERVE', 'MV_SCALE', 'EXPLICIT', 'CLEAN_EXPLICIT'))):
            self.assertTrue(kern.NUR_FAHRT.fullmatch(n), n)
        for n in ('WINMAC_SHADER_OPT', 'WINMAC_SHADER_REPLACE', 'WINMAC_SHADER_REPLACE_DIR', 'WINMAC_HALVES_WALK', 'WINMAC_TITLE_PROFILE', 'WINMAC_GPU', 'WINMAC_AMBIENT', 'WINMAC_AMBIENT_FLOOR', *kern.WIE_FRUEHER):      # die letzten zaehlen mit festen Werten
            self.assertFalse(kern.NUR_FAHRT.fullmatch(n), n)

    def test_die_form_des_bildes_zaehlt_nicht(self):
        """Wer das Bild auf 16:10 oder 21:9 stellt oder zurueck, bereitet dafuer keine Shader noch einmal vor: Die Form aendert keinen"""
        with tempfile.TemporaryDirectory() as t:
            w, datei = object.__new__(kern.Werkstatt), Path(t)/'schalter.json'
            w.heim = w.ordner = Path(t)

            def kennung(**dazu):
                datei.write_text(json.dumps(dict(WINMAC_GPU='metal', WINMAC_SHADER_OPT='1', **dazu)))
                with unittest.mock.patch.dict(os.environ, WINMAC_WERKSTATT_SCHALTER=str(datei)):
                    return json.dumps(w.schalter_kennung())
            ohne = kennung()
            self.assertNotEqual(kennung(WINMAC_X='1'), ohne)
            for n in ('WINMAC_TRIAL_SHAPE', 'WINMAC_PICTURE_ASPECT'):
                self.assertNotIn(n, ohne)
                for wert in ('', '16x9', '16x10', '21x9'):
                    self.assertEqual(kennung(**{n: wert}), ohne, (n, wert))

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
