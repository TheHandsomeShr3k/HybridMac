# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Jede Kombination der Optionen trocken durchgerechnet (Umgebung und Befehl), die Regeln je Chip und die Profile auf
nachgestellten Macs. Startet nichts.   /usr/bin/python3 -I -B test_optionen.py
Ein Update macht das auf jedem Mac, bevor es umstellt, und hoert nach zehn Minuten auf (update.py, selbsttest). Darum darf es nicht lange dauern."""
import ast
import contextlib
import hashlib
import importlib.util
import io
import itertools
import json
import os
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent), str(HIER.parents[1]/'einrichten')]
import starter                                              # noqa: E402
from bausteine import redstone_legen                        # noqa: E402
from kern import benchmark, bildformat, fenster, gesetzt, kopie, lage as kern_lage, lauf, messlauf, nachher, optionen as o, orte as orte_modul, popups, profile, umgebung as u, umstieg, wache, werkstatt, zaun      # noqa: E402
from kern.lage import M3, M5, RAM_X, Lage                   # noqa: E402
from kern.orte import AELTER, ALT_REDSTONE, DURCHGEFALLEN_REDSTONE, OHNE_GROESSE_REDSTONE, Fassung, Orte      # noqa: E402
from kern.orte import OHNE_REDSTONE as SATZ             # noqa: E402

OHNE_REDSTONE = SATZ % 'Get FSR 4 and Redstone'             # in diesen Ordnern ist auch FSR 4 nicht fertig
REGLER = {'draw_distance': (0.2, 0.7, 1.0, 1.5), 'pedestrians': (0.0, 0.5, 1.5), 'traffic': (0.0, 1.0, 1.5), 'sharpness': (0, 50, 100), 'mouse_speed': (0.5, 1.0, 3.0), 'mouse_updown': (0.5, 1.0, 2.0), 'mouse_aim': (0.25, 1.0, 1.5), 'vignette': (0, 50, 100)}
# Chip, GPU-Familie, Klasse, GB
MACS = {'M1 16': ('Apple M1', 1007, 'base', 16), 'M2 Max 32': ('Apple M2 Max', 1008, 'max', 32), 'M3 Pro 18': ('Apple M3 Pro', 1009, 'pro', 18),
        'M4 16': ('Apple M4', 1009, 'base', 16), 'M4 Max 48': ('Apple M4 Max', 1009, 'max', 48), 'M5 16': ('Apple M5', 1010, 'base', 16),
        'M5 24': ('Apple M5', 1010, 'base', 24), 'M5 Pro 24': ('Apple M5 Pro', 1010, 'pro', 24), 'M5 Max 36': ('Apple M5 Max', 1010, 'max', 36),
        'M5 Max 64': ('Apple M5 Max', 1010, 'max', 64), 'M6 Max 64': ('Apple M6 Max', 1011, 'max', 64), 'unknown': ('Apple Z9', None, None, 16)}
# Jeder Chip mit seinen Kernen und Speichergroessen: (Chip, Kerne der Grafikkarte, GB) -> (empfohlen bis zum 29.12.2026, jetzt, jetzt ohne FSR 4)
M1M2 = ('basic', 'basic-light', 'basic-light')          # vorlaeufig: Das Bild hat dort noch niemand angesehen
CHIPS = {('M1', 7, 8): M1M2, ('M1', 8, 16): M1M2, ('M1 Pro', 14, 16): M1M2, ('M1 Pro', 16, 32): M1M2, ('M1 Max', 24, 32): 'basic', ('M1 Max', 32, 64): 'basic', ('M1 Ultra', 48, 64): 'basic',
         ('M2', 8, 8): M1M2, ('M2', 10, 24): M1M2, ('M2 Pro', 16, 16): M1M2, ('M2 Pro', 19, 32): M1M2, ('M2 Max', 30, 32): 'basic', ('M2 Max', 38, 96): 'basic', ('M2 Ultra', 60, 64): 'basic',
         ('M3', 8, 8): ('metalfx', 'light', 'metalfx'), ('M3', 10, 24): ('metalfx', 'light', 'metalfx'), ('M3 Pro', 14, 18): ('metalfx', 'light', 'metalfx'), ('M3 Pro', 18, 36): ('metalfx', 'light', 'metalfx'),
         ('M3 Max', 30, 36): ('metalfx-max', 'compact', 'metalfx-max'), ('M3 Max', 30, 96): ('metalfx-max', 'compact', 'metalfx-max'), ('M3 Max', 40, 48): ('metalfx-max', 'standard', 'metalfx-max'),
         ('M3 Ultra', 60, 96): ('metalfx-max', 'standard', 'metalfx-max'), ('M4', 8, 16): ('metalfx', 'light', 'metalfx'), ('M4', 10, 32): ('metalfx', 'light', 'metalfx'),
         ('M4 Pro', 16, 24): ('metalfx', 'light', 'metalfx'), ('M4 Pro', 20, 64): ('metalfx', 'light', 'metalfx'), ('M4 Max', 32, 36): ('metalfx-max', 'standard', 'metalfx-max'),
         ('M4 Max', 40, 128): ('metalfx-max', 'standard', 'metalfx-max'), ('M5', 8, 16): ('compact', 'light', 'compact'), ('M5', 10, 16): ('compact', 'light', 'compact'), ('M5', 10, 32): ('compact', 'light', 'compact'),
         ('M5 Pro', 16, 24): 'standard', ('M5 Pro', 20, 48): 'standard', ('M5 Max', 32, 36): 'max', ('M5 Max', 40, 128): 'max', ('M5 Ultra', 80, 96): 'max', ('M6', 12, 16): 'compact', ('M6', 12, 32): 'compact',
         ('M6 Pro', 20, 24): 'standard', ('M6 Max', 40, 64): 'max',
         # Sagt der Mac seine Kerne nicht, bleibt es dort, wo es davon abhinge, beim Vorsichtigeren
         ('M5', None, 16): 'compact', ('M3 Max', None, 48): 'metalfx-max', ('M1', None, 16): 'basic'}
CHIPS = {k: v if isinstance(v, tuple) else (v,)*3 for k, v in CHIPS.items()}
KLEIN = ['960x544', '992x560', '1120x624']                  # weniger, als das Spiel selbst nimmt
KLEINE_PROFILE = ('light', 'basic-light')
UEBER_1440P = [*KLEIN, '1280x720']                          # fuer 4K in einem Schritt zu klein
KERNE = {'M1 16': 8, 'M2 Max 32': 38, 'M3 Pro 18': 18, 'M4 16': 10, 'M4 Max 48': 40, 'M5 16': 10, 'M5 24': 10, 'M5 Pro 24': 16, 'M5 Max 36': 32, 'M5 Max 64': 40, 'M6 Max 64': 40}      # der Grafikkarte
EMPFOHLEN = {'M1 16': 'basic-light', 'M2 Max 32': 'basic', 'M3 Pro 18': 'light', 'M4 16': 'light', 'M4 Max 48': 'standard', 'M5 16': 'light',
             'M5 24': 'light', 'M5 Pro 24': 'standard', 'M5 Max 36': 'max', 'M5 Max 64': 'max', 'M6 Max 64': 'max', 'unknown': 'basic'}


def ohne_werkstatt(orte):
    """Statt werkstatt.stand: Das startet jedes Mal ein Programm, und fuer jeden Mac und jeden Schalter waeren es Hunderte"""
    return dict(ok=False, ready=0, total=0, done=False, small=False, faster=False, unread=False, running=False, seconds=0, steps=[], text='')


def platz(gb):
    """WINMAC_METAL_ATOMIC_ROOM bis M4"""
    return '2' if gb > 32 else '1' if gb >= 24 else 'whole' if gb >= 16 else '0'


def adressen(familie, gb):
    """WINMAC_M4_VIS_ALIAS und WINMAC_METAL_ALIAS_OWN: Eine Adresse fuer jedes Byte haben M3 und M4, und M1 und M2 ab 24 GB"""
    return ('3', '1') if familie and familie < M5 and (familie >= M3 or gb >= 24) else ('1', None)


def geraet(name):
    chip, familie, klasse, gb = MACS[name]
    return dict(chip=chip, familie=familie, klasse=klasse, ram_gib=gb, gpu_kerne=KERNE.get(name), macos='27.2.1', modell_kurz='MacBook Pro')


def von_chip(chip, kerne, gb):
    """Das Geraet zu einer Zeile aus CHIPS"""
    teile = re.match(r'M(\d)(?: (\w+))?', chip)
    return dict(chip='Apple '+chip, familie={1: 1007, 2: 1008, 3: 1009, 4: 1009, 5: 1010, 6: 1011}[int(teile[1])], klasse=(teile[2] or 'base').lower(), ram_gib=gb, gpu_kerne=kerne, macos='27.2.1',
                modell_kurz='MacBook Pro')


PRIVATES = tempfile.TemporaryDirectory()        # ein Zustandsordner, in dem nur der private Ordner liegt: Angaben zum Spiel und eine Laufzeit fuer FSR 4
for teil in ('fsr4/src', 'fsr4/build'):
    (Path(PRIVATES.name)/'nur-lokal'/teil).mkdir(parents=True)
(Path(PRIVATES.name)/'nur-lokal/titel.toml').touch()
GEHOLT = tempfile.TemporaryDirectory()          # dasselbe, aber mit den Angaben zum Spiel, die Setup holt, statt eigener
for teil in ('fsr4/src', 'fsr4/build', 'notizen'):
    (Path(GEHOLT.name)/'nur-lokal'/teil).mkdir(parents=True)
GEHOLTE = 'format = 1\n\n[compute]\nbarrier_after = ["0123456789abcdef"]\n'                 # der Teil daraus, nach dem der Starter fragt. Das Programm ist erfunden
(Path(GEHOLT.name)/'nur-lokal/notizen/titel.toml').write_text(GEHOLTE)
VORIGES_PROGRAMM = b'MZ ... WINMAC_METAL_BARRIER_AFTER_LOCKS ...'                               # so eins setzt nach Programmen mit Sperren selbst eine Schranke
NEUES_PROGRAMM = VORIGES_PROGRAMM+u.OHNE_ANGABEN.encode()                                      # und so eins hilft sich selbst, wenn es die Angaben zum Spiel ablehnt


def mac(name='M5 Pro 24', pruefung=None, privat=True, ordner=None):
    """Ein Mac ohne eingerichtete Teile, damit nur die Regeln zaehlen und nicht, was hier gerade liegt. Ohne `privat` fehlt auch der private Ordner."""
    return Lage(Orte({}, Path(ordner or (PRIVATES.name if privat else '/nirgends'))), dict(geraet=geraet(name), optionen=pruefung or {}))


def redstone_ordner(d):
    """Ein Zustandsordner mit Angaben zum Spiel, einer Laufzeit fuer FSR 4 und dem Ordner fuer AMDs Zwischenbilder"""
    for teil in ('fsr4/src', 'fsr4/build'):
        (d/'nur-lokal'/teil).mkdir(parents=True)
    (d/'nur-lokal/titel.toml').touch()
    redstone_legen(d)
    return d


def umwandler_groessen():
    """Die Bilder, fuer die der Umwandler Schritte macht (tools/macos/redstone/layout.py, DISPLAYS)"""
    r = subprocess.run([sys.executable, '-I', '-B', '-c', 'import sys; sys.path.insert(0, sys.argv[1]); import layout; print(layout.DISPLAYS)', str(Path(__file__).resolve().parents[2]/'macos/redstone')],
                       capture_output=True, text=True)
    return set(ast.literal_eval(r.stdout))


def programm_formen():
    """Die Tabelle der Formen aus dem Programm (crates/winmac-loader/src/shape.rs): {Name: ([Ausgabe], [innen])}"""
    zahlen = lambda t: [tuple(map(int, p)) for p in re.findall(r'\((\d+), (\d+)', t)]
    return {n: (zahlen(a), zahlen(i)) for n, a, i in re.findall(r'name: "(\w+)",.*?outputs: \[(.*?)\],\s+renders: &\[(.*?)\],', (HIER.parents[2]/'crates/winmac-loader/src/shape.rs').read_text(encoding='utf-8'), re.S)}


def werte(x):
    return [w.id for w in x.werte]+list(REGLER.get(x.id, ()))


def kombinationen():
    """Alle Kombinationen der festen Werte. Die Regler wandern dabei ueber ihre Enden und die gefahrenen Werte. Zwischenbilder haengen nur am Bildweg:
    Mit ihnen genuegt je ein Controller, ein Bildschirm, eine Anzeige und eine Aufzeichnung. Ebenso bei den Groessen und
    Bildraten, die spaeter dazukamen: Alles mit allem waeren elfmal so viele. Das Bildformat, "M3/M4 Experimental Shader Speedup", "Experimental faster MetalFX", Redstone auf der Neural Engine, 3× und 4× davon, HDR, die Grenze mit Zwischenbildern, die Tastenleiste, die Knopfsymbole, Anti-lag, die Ichperspektive, die Maus, der Filter der Texturen und was die Ferne weich macht
    aendern ueberall dieselben Schalter und haben ihre eigene Pruefung."""
    haupt = [x for x in o.OPTIONEN if x.id not in REGLER and x.id not in ('aspect', 'm5_shaders', 'metalfx_direct', 'redstone_neural', 'frame_multiplier', 'hdr', 'frame_rate_shown', 'anti_lag', 'input_guide', 'button_symbols', 'first_person', 'mouse', 'texture_filter', *o.WEICH)]
    egal = ('controller', 'display', 'prewarmed', 'hud', 'log', 'log_level')
    erste = dict(output=('1080p', '1440p'), inner=('1280x720', '1472x828', 'game'), frame_rate=('30',))
    for spaeter, nur in ((False, erste), (True, {n: (o.STANDARD[n],) for n in egal})):
        for i, kombi in enumerate(itertools.product(*(('hybrid',) if x.id == 'version' else nur.get(x.id) or werte(x) for x in haupt))):
            wahl = dict(o.STANDARD, **{x.id: w for x, w in zip(haupt, kombi)})
            if wahl['frame_generation'] == 'on' and any(wahl[n] != o.STANDARD[n] for n in egal):
                continue
            if spaeter != (o.neue_groesse(wahl) or wahl['output'] == '4k' or wahl['frame_rate'] != '30'):
                continue
            for n, (name, stufen) in enumerate(REGLER.items()):
                wahl[name] = stufen[(i >> n) % len(stufen)]
            yield wahl


class Alle(unittest.TestCase):
    def test_jede_kombination(self):
        gesamt = {}
        for name, privat in (('M5 Pro 24', True), ('M4 Max 48', True), ('M1 16', True), ('M5 Pro 24', False), ('M5 Pro 24', None)):
            lage, name = mac(name, privat=privat, ordner=GEHOLT.name if privat is None else None), {True: name, None: name+' with notes from Setup'}.get(privat, name+' alone')
            gesamt[name] = 0
            for wahl in kombinationen():
                if o.fehler(wahl, lage):
                    continue
                gesamt[name] += 1
                e, a = u.bauen(wahl, lage)          # prueft Schutz, Zwischenbilder und die kleinste innere Groesse selbst
                self.pruefen(wahl, e, a, lage)
                self.assertTrue(privat is not False or wahl['fsr4'] == 'off' and (wahl['console'] == 's' or not (o.neue_groesse(wahl) or wahl['output'] == '4k' or wahl['inner'] == '1472x828')), wahl)
                self.assertTrue(privat is not False or wahl['frame_generation'] == 'off' or wahl['console'] == 's', wahl)
        print('allowed combinations: %s' % gesamt)
        # 5 Bildwege (X 1080p, X 1440p in 1472x828, 1440p nach Wahl des Spiels mit beiden, S 1080p) mal 3 Controller, 3 Bildschirme,
        # 2 vorgewaermt, 3 Anzeigen, 2 Log, 3 Stufen; mal FSR 4 an/aus und Strahlen an/aus; M1 mit 16 GB nur Series S ohne Strahlen.
        # Dazu jeder einmal mit Zwischenbildern; nicht, wo das Spiel selbst hochrechnet (Series X mit 1440p nach seiner Wahl).
        # Spaeter kamen dazu: mit Series X elf Bildwege (drei bei 1080p, vier bei 1440p, vier bei 4K) und 4K nach Wahl des Spiels, mit Series S dieselben und
        # 1440p in 1472x828, dazu drei Bildraten fuer jeden Weg, die alten eingeschlossen. Zwischenbilder nicht bei 4K, also bei 7 und 8 der neuen. Und mit beiden drei kleine
        # bei jeder Ausgabe und 1280x720 bei 4K. Was bei 4K ueber 1440p geht, diese vier, geht auch mit Zwischenbildern.
        # Ohne den privaten Ordner bleibt FSR 4 aus, und mit Series X gibt es nur 1080p und 1440p nach Wahl des Spiels, ohne Zwischenbilder; mit den
        # Angaben zum Spiel, die Setup holt, sind es alle. 4K braucht 24 GB Speicher, auf dem M1 mit 16 fehlen also die neun Wege dorthin
        rest, raten = 3*3*2*3*2*3, 3

        def zahl(alte, neue, alte_mit, neue_mit):
            """Bildwege einer Konsole, dann dieselben mit Zwischenbildern"""
            return alte*rest+alte_mit+neue+neue_mit+raten*(alte+neue+alte_mit+neue_mit)
        x, s = zahl(3, 11+1+3*3+1, 2, 7+3*2+4), zahl(2, 12+1+3*3+1, 2, 8+3*2+4)
        self.assertEqual(gesamt, {'M5 Pro 24': (x+s)*2*2, 'M4 Max 48': (x+s)*2*2, 'M1 16': zahl(2, 12+1+3*3+1-9, 2, 8+3*2)*2, 'M5 Pro 24 alone': (zahl(2, 0, 0, 0)+s)*2,
                                  'M5 Pro 24 with notes from Setup': (x+s)*2*2})

    def pruefen(self, wahl, e, a, lage):
        b, h = a['innen']
        self.assertTrue(b >= 1280 and h >= 720 or wahl['inner'] in KLEIN, (wahl, a))
        self.assertEqual((e['WINMAC_M4_RESID_WARTEN'], e['WINMAC_M4_FLUG'], e['WINMAC_M4_NOTBREMSE']), ('5', '1', '6'))
        self.assertEqual(e['WINMAC_SHADER_HINWEIS'], '1')
        self.assertEqual([e['WINMAC_METALFX_FG'+n] for n in ('', '_CLEAN')], [str(int(wahl['frame_generation'] == 'on')), '1'])      # der zweite immer
        self.assertEqual([e['WINMAC_METALFX_FG%s_EXPLICIT' % n] for n in ('', '_CLEAN')], ['1']*2)      # die Wahl hier vor settings.ini
        self.assertEqual({n: e[n] for n in e if n == 'LANG' or n.startswith('LC_')}, dict(LANG='C', LC_ALL='C'))      # Englisch auf jedem Mac, Zahlen mit Punkt
        for nie in ('WINMAC_M4_PASS_PROFILE', 'WINMAC_METAL_GPU_TIMES'):
            self.assertEqual(e.get(nie, '0'), '0')
        self.assertEqual(a['konsole'], 'series-'+wahl['console'])
        if wahl['inner'] != 'game':
            self.assertEqual(wahl['inner'], '%dx%d' % (b, h))
        neu = o.neue_groesse(wahl)
        aus = o.AUSGABE['1440p' if wahl['output'] == '4k' and wahl['inner'] in UEBER_1440P else wahl['output']]
        self.assertEqual((e.get('WINMAC_RENDER_AT'), e['WINMAC_OUTPUT'], a['skaliert'], a['ausgabe']), (wahl['inner'] if neu else None, '%dx%d' % aus, aus, o.AUSGABE[wahl['output']]))
        self.assertTrue(b <= aus[0] < 3*b and h <= aus[1] < 3*h, (wahl, a))           # weiter reichen FSR 4, MetalFX und Redstone nicht
        self.assertTrue(not neu or (e['WINMAC_TEST_SERIES_X_1440'], e['WINMAC_UPSCALER_MODE'], e['WINMAC_SERIES_X_TEMPORAL']) == ('0', 'quality', str(int(wahl['console'] == 'x'))), wahl)
        self.assertEqual((e.get('WINMAC_FRAME_HZ'), 'winmac_gpu::frame=info' in e['WINMAC_LOG']), (None, False) if wahl['frame_rate'] == '30' else (wahl['frame_rate'], True))
        self.assertEqual(e['WINMAC_FSR4'] == '412', wahl['fsr4'] == 'on')
        self.assertEqual('WINMAC_METAL_RT' in e, wahl['raytracing'] == 'on')
        self.assertTrue(wahl['raytracing'] == 'off' or lage.familie >= M3)
        self.assertEqual('WINMAC_FULLSCREEN' in e, wahl['display'] != 'window')
        self.assertEqual(e.get('WINMAC_METAL_BOUNDS'), '1' if lage.familie < M5 else None)
        self.assertEqual((e['WINMAC_M4_VIS_ALIAS'], e.get('WINMAC_METAL_ALIAS_OWN')), adressen(lage.familie, lage.geraet['ram_gib']))
        self.assertEqual(e['WINMAC_DRAIN_BEFORE'], '4fb41636' if lage.familie == M3 else '4fb41636:cut')
        self.assertEqual(e['WINMAC_METAL_DIRECT_INDIRECT_COMPUTE'], '1')
        self.assertEqual(e.get('WINMAC_METAL_ATOMIC_ROOM'), None if lage.familie >= M5 else platz(lage.geraet['ram_gib']))
        self.assertEqual((e.get('WINMAC_HAIR_ATOMIC64'), e.get('WINMAC_HAIR_ORDER')), ('1', None) if lage.familie >= M3 else (None, '1') if lage.familie else (None, None))
        self.assertEqual(e.get('WINMAC_METAL_FRAME_LEVELS') == '1', wahl['log'] == 'on' and wahl['log_level'] == 'high')
        self.assertEqual(float(e['WINMAC_CROWD_DENSITY']), wahl['pedestrians'])
        self.assertEqual(e.get('WINMAC_METAL_BUDGET_GB'), {24: '12', 16: '7.2', 48: None}[lage.geraet['ram_gib']])
        self.assertEqual('WINMAC_SPILL_SHADERS' in e, lage.geraet['ram_gib'] < 20)

    def test_vorrat_an_texturen(self):
        """Erst ab 48 GB bleiben mehr Texturen im Speicher. Darunter merkt niemand etwas davon, und unter 20 GB gilt weiter die eigene, feste Grenze"""
        ist = {}
        for gb in (8, 16, 18, 24, 32, 36, 48, 64, 128, None):
            lage = mac('M4 Max 48')
            lage.geraet = dict(lage.geraet, ram_gib=gb)
            e = u.bauen(o.STANDARD, lage)[0]
            ist[gb] = e.get('WINMAC_KEPT_MIPS_AUTO_MB'), e.get('WINMAC_KEPT_MIPS_MB')
        self.assertEqual(ist, {**dict.fromkeys((8, 16, 18), (None, '320')), **dict.fromkeys((24, 32, 36, None), ('1024', None)), **dict.fromkeys((48, 64, 128), ('1536', None))})
        # winmac.exe nimmt den Wert so, und nur mit diesem Schalter gibt es ihn wieder her, wenn es auf der Karte eng wird
        rust = (Path(u.__file__).resolve().parents[3]/'crates/winmac-gpu/src/mips.rs').read_text(encoding='utf-8')
        self.assertIn('.map(|v| v.clamp(128 << 20, 2048 << 20))', rust)
        self.assertEqual(e['WINMAC_TEX_HEAPS_RECLAIM'], '1')

    def test_programme_auf_der_platte(self):
        """Unter 32 GB haelt unser Programm auf der Platte, was das Spiel uebergibt und nicht zeichnet. Ein aelteres, das dafuer jedes Mal alles neu schreibt,
        tut es nur dort, wo es das immer tat. Die Shader-Werkstatt sieht den Schalter nur auf diesen kleinen Macs, wie bisher"""
        with tempfile.TemporaryDirectory() as t:
            neu, alt = Path(t)/'neu.exe', Path(t)/'alt.exe'
            neu.write_bytes(b'x programs.idx x')
            alt.write_bytes(b'x')
            for exe, soll in ((neu, ('M1 16', 'M5 Pro 24')), (alt, ('M1 16',)), (Path(t)/'nichts', ('M1 16',)), (None, ('M1 16',))):
                for name in ('M1 16', 'M5 Pro 24', 'M4 Max 48'):
                    lage = mac(name)
                    lage.orte.hybrid.exe = exe
                    self.assertEqual(u.bauen(o.STANDARD, lage)[0].get('WINMAC_SPILL_SHADERS'), '1' if name in soll else None, (exe, name))
        rust = (Path(u.__file__).resolve().parents[3]/'crates/winmac-gpu/src/pipeline/containers.rs').read_text(encoding='utf-8')
        for name in kopie.PROGRAMME:
            self.assertIn('"%s"' % Path(name).name, rust)            # heissen sie dort anders, hebt der Starter sie nicht auf
        self.assertEqual(Path(kopie.PROGRAMME[1]).name, u.PROGRAMME_DATEI)

    def test_gemessene_wege_durch_fsr4(self):
        """Was Setup auf diesem Chip gemessen hat, geht als WINMAC_FSR4_WAYS an das Spiel. Fehlt es, ist es kaputt oder von woanders, rechnet FSR 4 wie bisher."""
        wege = dict(in_once=dict(ms=9.6, percent=-1.6, spread=.4, rounds=24, same_pictures=True), out_tile=dict(ms=10.4, percent=6.1, spread=.5, rounds=24))
        gut = dict(v=1, chip='Apple M4 Max', macos='27.2.1', runtime='passt', port_ms=9.8, ways=wege, chosen=['in_once'], together=dict(ms=9.64, percent=-1.6, spread=.3))
        with tempfile.TemporaryDirectory() as t, mock.patch('laufzeit.fassung', lambda o: 'passt'):
            datei = Path(t)/messlauf.DATEI

            def bauen(inhalt, name='M4 Max 48', exe=Path(t)/'winmac.exe', **wahl):
                datei.unlink(missing_ok=True)
                if inhalt is not None:
                    datei.write_text(inhalt if isinstance(inhalt, str) else json.dumps(inhalt))
                lage = mac(name)
                lage.orte.hybrid.exe = exe
                e, a = u.bauen(dict(o.STANDARD, **dict(dict(fsr4='on'), **wahl)), lage)
                return e.get('WINMAC_FSR4_WAYS'), a['fsr4_gemessen']
            satz = 'port 9.80 ms a picture; in_once -1.6 % (spread 0.4), out_tile +6.1 % (spread 0.5); in use: '
            self.assertEqual(bauen(gut), ('in_once', satz+'in_once, together 9.64 ms'))
            self.assertEqual(bauen(dict(gut, chosen=[], together=None, low_power=True)), (None, satz+"the port's own way; measured in Low Power Mode"))
            self.assertEqual(bauen(dict(gut, chosen=[], together=None, ways={})), (None, "port 9.80 ms a picture; nothing to try with this runtime; in use: the port's own way"))
            self.assertEqual(bauen(dict(gut, chosen=['in_once', 'neu_2']))[0], 'in_once,neu_2')
            for mehr, dort, text in ((dict(percent=-3.2), 'in_once', ' (-3.2 % in 4K)'), (dict(percent=2.5), None, ' (+2.5 % in 4K, not used above 1080p)'),       # ueber 1080p zaehlt 4K
                                     (dict(percent=-3.2, same_pictures=False), None, ' (-3.2 % in 4K, other picture, not used above 1080p)')):
                d = dict(gut, in_4k=dict(mehr, ms=39., spread=.4))
                self.assertEqual(bauen(d), ('in_once', satz+'in_once, together 9.64 ms'+text))
                self.assertEqual(bauen(d, output='4k', inner='2560x1440')[0], dort)
                self.assertEqual(bauen(d, output='1440p', inner='1920x1080')[0], dort)
            self.assertEqual(bauen(gut, output='4k', inner='2560x1440')[0], 'in_once')
            self.assertIn('out_tile +6.1 % (spread 0.5) other picture', bauen(dict(gut, ways=dict(wege, out_tile=dict(wege['out_tile'], same_pictures=False))))[1])
            for schlecht in (None, '', '{', '[]', 'null', dict(gut, v=2), dict(gut, chip='Apple M4'), dict(gut, runtime='andere'), dict(gut, chosen='in_once'), dict(gut, chosen=[1]),
                             dict(gut, chosen=['a b']), dict(gut, chosen=['a,b']), dict(gut, chosen=['A\n']), dict(gut, port_ms='schnell'), dict(gut, ways=[]), dict(gut, ways={'x': {}}),
                             dict(gut, together=None), dict(gut, in_4k=None), dict(gut, in_4k={'percent': '-3'}), {n: x for n, x in gut.items() if n != 'chosen'}):
                self.assertEqual(bauen(schlecht), (None, ''), schlecht)
            self.assertEqual(bauen(gut, fsr4='off'), (None, ''))
            self.assertEqual(bauen(gut, exe=None), (None, ''))
            for name in ('M5 Pro 24', 'M6 Max 64', 'unknown'):        # ab dem M5 gibt es nichts zu waehlen
                self.assertEqual(bauen(dict(gut, chip=MACS[name][0]), name), (None, ''), name)

    def test_input_guide(self):
        for controller in ('keyboard', 'dualsense', 'xbox'):
            normal = dict(o.STANDARD, controller=controller)
            with mock.patch.dict(os.environ, WINMAC_INPUT_GUIDE='1'):
                baseline = u.bauen(normal, mac())[0]
            self.assertNotIn('WINMAC_INPUT_GUIDE', baseline)
            guided = u.bauen(dict(normal, input_guide='on'), mac())[0]
            self.assertEqual(guided, dict(baseline, WINMAC_INPUT_GUIDE='1'))
        self.assertFalse(o.gilt('input_guide', dict(o.STANDARD, version='original')))

    def test_maus_neben_dem_controller(self):
        """Ab Werk an, wie bisher, und kein Teil eines Profils. Aus aendert genau einen Schalter, und der zaehlt fuer keinen Shader. "Keyboard and mouse" behaelt die Maus,
        gleich was hier steht. Einem aelteren Programm, das den neuen Wert nicht kennt, sagt es der alte"""
        self.assertEqual((o.STANDARD['mouse'], profile.profil_von(dict(o.STANDARD, mouse='off')), [k for k, p in profile.PROFILE.items() if 'mouse' in p['settings']]), ('on', 'standard', []))
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        for controller, anders in (('dualsense', {'WINMAC_MOUSE_PAD'}), ('xbox', {'WINMAC_MOUSE_PAD'}), ('keyboard', set())):
            aus, ein = (u.bauen(dict(o.STANDARD, controller=controller, mouse=x), mac())[0] for x in ('off', 'on'))
            self.assertEqual({n for n in {*aus, *ein} if aus.get(n) != ein.get(n)}, anders, controller)
            self.assertEqual((aus['WINMAC_MOUSE_PAD'], ein['WINMAC_MOUSE_PAD'], ein['WINMAC_HOST_KEYS']), ('pointer' if anders else '1', '1', '1'), controller)
            self.assertEqual(o.gilt('mouse', dict(o.STANDARD, controller=controller)), bool(anders), controller)
        self.assertIn('WINMAC_MOUSE_PAD', werkstatt.WIE_FRUEHER)
        self.assertEqual([w.id for w in o.NACH_ID['controller'].werte if 'ouse' in w.text], ['keyboard'])       # der Satz unter der Wahl steht auch da, wenn die Maus aus ist
        self.assertFalse(o.gilt('mouse', dict(o.STANDARD, version='original')))
        self.assertEqual(o.stand('mouse', 'off', o.STANDARD, mac())[0], o.UNTESTED)
        with tempfile.TemporaryDirectory() as d:
            exe = Path(d)/'winmac.exe'
            for inhalt, soll in ((b'WINMAC_MOUSE_PAD', '0'), (b'WINMAC_MOUSE_PAD=pointer', 'pointer')):
                exe.write_bytes(inhalt)
                self.assertEqual(Fassung(dict(exe=str(exe))).ohne_maus(), soll)

    def test_die_regler_der_maus(self):
        """Bei 1× steht kein Schalter da: Wer nichts umstellt, hat genau die Maus von vorher. Jeder Regler aendert genau einen, und keiner zaehlt fuer die Shader: Sonst waeren nach einem
        Zug daran alle noch einmal vorzubereiten. Ohne Maus im Spiel tun sie nichts, und ein aelteres Programm kennt die zwei neuen nicht"""
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        self.assertEqual({n: o.STANDARD[n] for n in o.MAUS}, dict.fromkeys(o.MAUS, 1))
        self.assertTrue(all(werkstatt.NUR_FAHRT.fullmatch(s) for s in (*o.MAUS.values(), 'WINMAC_KEY_BINDINGS', 'WINMAC_PAD_SETTINGS')))
        for wahl in (dict(o.STANDARD), dict(o.STANDARD, controller='keyboard'), dict(o.STANDARD, controller='keyboard', mouse='off')):
            grund = u.bauen(wahl, mac())[0]
            self.assertFalse(set(o.MAUS.values()) & set(grund))
            for n, schalter in o.MAUS.items():
                self.assertEqual(u.bauen(dict(wahl, **{n: 1.25}), mac())[0], dict(grund, **{schalter: '1.25'}), n)
                self.assertTrue(o.gilt(n, wahl))
        for wahl in (dict(o.STANDARD, mouse='off'), dict(o.STANDARD, version='original')):
            for n, schalter in o.MAUS.items():
                self.assertNotIn(schalter, u.bauen(dict(wahl, **{n: 1.25}), mac())[0])
                self.assertFalse(o.gilt(n, wahl))
        self.assertEqual([(o.zeigen('mouse_speed', w), o.wert_lesen('mouse_speed', t)) for w, t in ((1.0, '1x'), (1.25, '1.25×'), (3.0, '3'))], [('1×', 1), ('1.25×', 1.25), ('3×', 3)])
        for n, w in (('mouse_speed', 3.5), ('mouse_updown', .4), ('mouse_aim', '2x')):
            with self.assertRaisesRegex(ValueError, 'goes from .*× to .*×'):
                o.wert_lesen(n, w)
        self.assertEqual([z for z in o.zeilen(dict(o.STANDARD, mouse_speed=2.0, mouse_aim=.5)) if z not in o.zeilen(o.STANDARD)], [('Mouse look speed', '2×'), ('Mouse, while aiming', '0.5×')])
        self.assertEqual((o.stand('mouse_aim', 1.0, o.STANDARD, mac())[0], o.stand('mouse_aim', .5, o.STANDARD, mac())[0]), (o.TESTED, o.UNTESTED))
        with tempfile.TemporaryDirectory() as d:
            exe = Path(d)/'winmac.exe'
            for inhalt, soll in ((b'WINMAC_MOUSE_SENS', ['mouse_speed']), (b'WINMAC_MOUSE_SENS WINMAC_MOUSE_UPDOWN WINMAC_MOUSE_AIM', [*o.MAUS])):
                exe.write_bytes(inhalt)
                lage = Lage(Orte(dict(hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=dict(familie=1010, ram_gib=24), optionen={}))
                self.assertEqual([n for n in o.MAUS if lage.bietet(n, o.STANDARD)], soll)

    def test_anti_lag(self):
        """Ab Werk an, mit und ohne Zwischenbilder, und kein Teil eines Profils. Aus aendert genau einen Schalter, und keiner zaehlt fuer die Shader. Auch "aus" steht in der
        Umgebung, sonst gaelte eine alte Wahl aus F10. Ein aelteres Programm und eine aeltere Bruecke kennen es nicht"""
        an, ohne = dict(o.STANDARD), dict(o.STANDARD, anti_lag='off')
        self.assertEqual((o.STANDARD['anti_lag'], profile.profil_von(ohne), [k for k, p in profile.PROFILE.items() if 'anti_lag' in p['settings']]), ('on', 'standard', []))
        self.assertTrue(all(o.gilt('anti_lag', dict(an, frame_generation=art)) and not o.sperre('anti_lag', 'on', dict(an, frame_generation=art), mac()) for art in ('off', 'on', 'redstone')))
        aus, ein = u.bauen(ohne, mac())[0], u.bauen(an, mac())[0]
        self.assertEqual({n: (aus.get(n), ein.get(n)) for n in {*aus, *ein} if aus.get(n) != ein.get(n)}, {'WINMAC_ANTI_LAG': ('0', '1')})
        self.assertEqual((aus['WINMAC_ANTI_LAG_EXPLICIT'], ein['WINMAC_ANTI_LAG_EXPLICIT']), ('1', '1'))
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        self.assertTrue(all(werkstatt.NUR_FAHRT.fullmatch(n) for n in ein if 'ANTI_LAG' in n))
        self.assertFalse(o.gilt('anti_lag', dict(o.STANDARD, version='original')))
        with tempfile.TemporaryDirectory() as d:
            exe, so = Path(d)/'winmac.exe', Path(d)/'bruecke/aarch64-unix/winmac_metal.so'
            so.parent.mkdir(parents=True)
            for programm, bruecke, soll in ((b'..', b'WINMAC_ANTI_LAG', AELTER), (b'WINMAC_INPUT_FRESH', b'..', AELTER), (b'WINMAC_INPUT_FRESH', b'WINMAC_ANTI_LAG', '')):
                exe.write_bytes(programm)
                so.write_bytes(bruecke)
                self.assertEqual(Fassung(dict(exe=str(exe), bruecke=str(so.parents[1]))).ohne_anti_lag(), soll, (programm, bruecke))
        self.assertEqual(Fassung({}).ohne_anti_lag(), '')

    def test_ichperspektive(self):
        """Ab Werk aus und kein Teil eines Profils. Sie geht nur, wo die Angaben zum Spiel die Kamera nennen, sonst ist sie grau und sagt, was hilft. Wo sie geht,
        gilt immer das Fenster: Auch "aus" steht in der Umgebung, sonst gaelte eine alte Wahl aus F10"""
        an = dict(o.STANDARD, first_person='on')
        self.assertEqual((o.STANDARD['first_person'], profile.profil_von(an), [k for k, p in profile.PROFILE.items() if 'first_person' in p['settings']]), ('off', 'standard', []))
        for lage, grund in ((mac(), 'Your own title notes do not say'), (mac(privat=False), 'Needs the title notes. Run Setup'), (mac(ordner=GEHOLT.name), 'Needs the title notes of this version. Run Setup')):
            self.assertTrue(o.sperre('first_person', 'on', an, lage).startswith(grund), o.sperre('first_person', 'on', an, lage))
            wahl, saetze = o.angepasst(an, lage)
            self.assertEqual((wahl['first_person'], len([s for s in saetze if s.startswith('First person: Off. ')])), ('off', 1), saetze)
            self.assertFalse([n for n in u.bauen(dict(o.fertig(wahl), console='s', fsr4='off'), lage)[0] if 'FIRST_PERSON' in n])
        for ort in ('notizen/titel.toml', 'titel.toml'):
            with tempfile.TemporaryDirectory() as d:
                p = Path(d)/'nur-lokal'/ort
                p.parent.mkdir(parents=True)
                p.write_text(GEHOLTE+'\n[first_person]\nnumber = 7\n')
                lage, s = mac(ordner=d), dict(o.STANDARD, console='s', fsr4='off')
                self.assertEqual((o.sperre('first_person', 'on', an, lage), o.stand('first_person', 'on', an, lage)[0]), ('', o.UNTESTED))
                aus, ein = u.bauen(s, lage)[0], u.bauen(dict(s, first_person='on'), lage)[0]
                self.assertEqual({n: (aus.get(n), ein.get(n)) for n in {*aus, *ein} if aus.get(n) != ein.get(n)}, {'WINMAC_FIRST_PERSON': ('0', '1')})
                self.assertEqual((aus['WINMAC_FIRST_PERSON_EXPLICIT'], ein['WINMAC_FIRST_PERSON_EXPLICIT']), ('1', '1'))
        self.assertFalse(o.gilt('first_person', dict(o.STANDARD, version='original')))
        self.assertEqual(o.gemerkt({n: w for n, w in o.STANDARD.items() if n != 'first_person'}).get('first_person'), None)       # eine Auswahl von frueher kennt sie nicht
        with tempfile.TemporaryDirectory() as d:
            exe = Path(d)/'winmac.exe'
            for inhalt, soll in ((b'..', AELTER), (b'WINMAC_FIRST_PERSON', '')):
                exe.write_bytes(inhalt)
                self.assertEqual(Fassung(dict(exe=str(exe))).ohne_ichperspektive(), soll)
        self.assertEqual(Fassung({}).ohne_ichperspektive(), '')

    def test_ichperspektive_laesst_die_shader_gelten(self):
        """Nennen die Angaben zum Spiel nach einem Update auch die Kamera, kommen zwei Schalter dazu, und jeder Klick auf "First person" aendert einen davon.
        Keiner aendert einen Shader: Zaehlte einer in die Kennung der Werkstatt (kern.py), bereitete jeder Mac jedes Mal alle noch einmal vor"""
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        with tempfile.TemporaryDirectory() as d:
            w, ist, mit = object.__new__(werkstatt.Werkstatt), [], GEHOLTE+'\n[first_person]\nnumber = 7\n'
            w.heim = Path(d).resolve()
            notiz = w.heim/'nur-lokal/notizen/titel.toml'
            notiz.parent.mkdir(parents=True)
            for text, wert in ((GEHOLTE, 'off'), (mit, 'off'), (mit, 'on')):
                notiz.write_text(text)
                e = u.bauen(dict(o.STANDARD, console='s', fsr4='off', first_person=wert), mac(ordner=w.heim))[0]
                (w.heim/'schalter.json').write_text(json.dumps(e))
                with mock.patch.dict(os.environ, WINMAC_WERKSTATT_SCHALTER=str(w.heim/'schalter.json')):
                    ist.append((e.get('WINMAC_FIRST_PERSON'), json.dumps(w.schalter_kennung(), sort_keys=True)))
        self.assertEqual([x for x, _ in ist], [None, '0', '1'])
        self.assertEqual(len({k for _, k in ist}), 1, [n for _, k in ist for n in json.loads(k) if 'FIRST' in n])

    def test_knopfsymbole_lassen_die_shader_gelten(self):
        """Dasselbe fuer die Knopfsymbole: Weder die Angaben dazu noch eine Wahl, auch keine von selbst, lassen einen Mac seine Shader noch einmal vorbereiten"""
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        with tempfile.TemporaryDirectory() as d:
            w, ist = object.__new__(werkstatt.Werkstatt), []
            w.heim = Path(d).resolve()
            notiz = w.heim/'nur-lokal/notizen/titel.toml'
            notiz.parent.mkdir(parents=True)
            for text, wert in ((GEHOLTE, 'auto'), (GEHOLTE+'\n[prompts]\naddress = "x"\n', 'xbox'), (GEHOLTE+'\n[prompts]\naddress = "x"\n', 'playstation'), (GEHOLTE+'\n[prompts]\naddress = "x"\n', 'keyboard'),
                               (GEHOLTE+'\n[prompts]\naddress = "x"\n\n[prompts_live]\nsearch = 1\n', 'auto')):
                notiz.write_text(text)
                with mock.patch.object(kern_lage, 'playstation_pad', lambda: False):        # auch wenn hier gerade ein DualSense angesteckt ist
                    e = u.bauen(dict(o.STANDARD, console='s', fsr4='off', button_symbols=wert), mac(ordner=w.heim))[0]
                (w.heim/'schalter.json').write_text(json.dumps(e))
                with mock.patch.dict(os.environ, WINMAC_WERKSTATT_SCHALTER=str(w.heim/'schalter.json')):
                    ist.append(([e.get('WINMAC_PROMPTS'+n) for n in ('', '_LIVE', '_FOLLOW')], json.dumps(w.schalter_kennung(), sort_keys=True)))
        self.assertEqual([x for x, _ in ist], [[None]*3, [None, '1', None], ['playstation', '1', None], ['keyboard', '1', None], [None, None, '1']])
        self.assertEqual(len({k for _, k in ist}), 1)

    def test_knopfsymbole(self):
        """Ab Werk entscheidet, womit jemand spielt. Ohne die Angaben zum Spiel sind die neuen Bilder grau, "Automatic" bleibt stehen und aendert nichts"""
        self.assertEqual((o.STANDARD['button_symbols'], [k for k, p in profile.PROFILE.items() if 'button_symbols' in p['settings']]), ('auto', []))
        for lage, grund in ((mac(), 'Your own title notes do not say where the game chooses its camera and finds its button symbols.'), (mac(privat=False), 'Needs the title notes. Run Setup'),
                            (mac(ordner=GEHOLT.name), 'Needs the title notes of this version. Run Setup')):
            for wert in o.GEZEICHNET:
                self.assertTrue(o.sperre('button_symbols', wert, o.STANDARD, lage).startswith(grund), o.sperre('button_symbols', wert, o.STANDARD, lage))
            self.assertEqual([o.sperre('button_symbols', w, o.STANDARD, lage) for w in ('auto', 'xbox')], ['', ''])
            self.assertEqual(o.stand('button_symbols', 'auto', o.STANDARD, lage)[0], o.TESTED)
            for wert in ('auto', 'xbox'):
                self.assertEqual([n for n in u.bauen(dict(o.STANDARD, console='s', fsr4='off', controller='keyboard', button_symbols=wert), lage)[0] if 'PROMPTS' in n], [])
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)/'nur-lokal/notizen/titel.toml'
            p.parent.mkdir(parents=True)
            p.write_text(GEHOLTE+'\n[prompts]\naddress = "x"\n')
            for wert, controller, sony, soll in (('auto', 'keyboard', True, 'keyboard'), ('auto', 'dualsense', True, 'playstation'), ('auto', 'dualsense', False, None), ('auto', 'xbox', True, 'playstation'),
                                                 ('playstation', 'keyboard', False, 'playstation'), ('nintendo', 'dualsense', True, 'nintendo'),
                                                 ('keyboard', 'dualsense', True, 'keyboard'), ('xbox', 'dualsense', True, None)):
                with self.subTest(wert=wert, controller=controller, sony=sony), mock.patch.object(kern_lage, 'playstation_pad', lambda: sony):
                    lage, s = mac(ordner=d), dict(o.STANDARD, console='s', fsr4='off', controller=controller, button_symbols=wert)
                    e = u.bauen(s, lage)[0]
                    self.assertEqual((o.sperre('button_symbols', wert, s, lage), e.get('WINMAC_PROMPTS')), ('', soll))
                    self.assertEqual(e.get('WINMAC_PROMPTS_LIVE'), None if wert == 'auto' else '1')      # eine feste Wahl: Auch die erste Aenderung im laufenden Spiel ist sofort zu sehen
                    # Automatic geht nur mit, wo auch die Symbole im Bild wechseln koennen. Mit den Notizen von vorher zeigt es wie immer, womit jemand beim Start spielt
                    self.assertNotIn('WINMAC_PROMPTS_FOLLOW', e)
                    p.write_text(GEHOLTE+'\n[prompts]\naddress = "x"\n\n[prompts_live]\nsearch = 1\n')
                    e = u.bauen(s, mac(ordner=d))[0]
                    self.assertEqual([e.get('WINMAC_PROMPTS'+n) for n in ('', '_LIVE', '_FOLLOW')], [soll, None, '1'] if wert == 'auto' else [soll, '1', None])
                    with mock.patch.dict(u.GRUND['grund'], WINMAC_PROMPTS_FOLLOW='0'):
                        self.assertEqual(u.bauen(s, mac(ordner=d))[0]['WINMAC_PROMPTS_FOLLOW'], '0')
                    p.write_text(GEHOLTE+'\n[prompts]\naddress = "x"\n')
                    with mock.patch.dict(u.GRUND['grund'], WINMAC_PROMPTS_LIVE='0'):
                        self.assertEqual(u.bauen(s, lage)[0]['WINMAC_PROMPTS_LIVE'], '0')               # wer es selbst abschaltet, behaelt seinen Wert
                    self.assertFalse([n for n in u.bauen(dict(s, version='original'), lage)[0] if 'PROMPTS' in n])
                    self.assertEqual(o.stand('button_symbols', wert, s, lage)[0], o.TESTED)
        geraet = lambda hersteller, seite, art: dict(VendorID=hersteller, PrimaryUsagePage=seite, PrimaryUsage=art)
        for liste, soll in (([], False), ([geraet(0x54c, 1, 5)], True), ([geraet(0x45e, 1, 5)], False), ([geraet(0x54c, 12, 1)], False), ([geraet(0x45e, 1, 5), geraet(0x54c, 1, 4)], True), ([{}], False)):
            self.assertEqual(kern_lage.playstation_darin(liste), soll)
        # Seinen Namen sagt ein Geraet selbst, und macOS schreibt ihn so in die Liste. Ein Zeichen darin, das es in XML nicht gibt, hielt bis 2026-12-30-5 das ganze Fenster auf (ExpatError)
        echt, schlecht = subprocess.run, lambda hersteller: plistlib.dumps([dict(geraet(0x45e, 1, 5), SerialNumber='EIMER'), geraet(hersteller, 1, 5)]).replace(b'EIMER', b'\x01\xff\x7f\x00')
        with self.assertRaises(Exception) as fehler:
            plistlib.loads(schlecht(0x54c))
        self.assertNotIsInstance(fehler.exception, ValueError)
        for roh, soll in ((schlecht(0x54c), True), (schlecht(0x45e), False), (b'', False), (b'<plist><array>', False), (b'bplist00', False), (b'\x01', False), (plistlib.dumps(['x', geraet(0x54c, 1, 5)]), True)):
            sagt = lambda befehl, **mehr: subprocess.CompletedProcess(befehl, 0, roh) if 'IOHIDDevice' in befehl else echt(befehl, **mehr)
            with mock.patch.object(kern_lage.sp, 'run', sagt), tempfile.TemporaryDirectory() as d:
                self.assertEqual(kern_lage.playstation_pad(), soll, roh[:40])
                (Path(d)/'nur-lokal').mkdir()
                (Path(d)/'nur-lokal/titel.toml').write_text(GEHOLTE+'\n[prompts]\naddress = "x"\n')
                lage = mac(ordner=d)
                self.assertEqual((u.knopfsymbole(o.STANDARD, lage), {x['id'] for x in fenster.aufbauen(lage, dict(o.STANDARD))['options']} >= {'console', 'output'}), ('playstation' if soll else 'xbox', True))
        with tempfile.TemporaryDirectory() as d:
            exe = Path(d)/'winmac.exe'
            for inhalt, soll in ((b'..', (AELTER, AELTER, AELTER, '', '')), (b'WINMAC_PROMPTS', ('', AELTER, '', '', '')), (b'WINMAC_PROMPTS_FOLLOW', ('', '', '', '', ''))):
                exe.write_bytes(inhalt)
                lage = mac()
                lage.orte.hybrid = Fassung(dict(exe=str(exe)))
                self.assertEqual(tuple(lage._von_den_teilen('button_symbols', w, o.STANDARD) for w in (*o.GEZEICHNET, 'auto', 'xbox')), soll)
        self.assertEqual({w.id for w in o.NACH_ID['button_symbols'].werte}, {*o.GEZEICHNET, 'auto', 'xbox'})
        self.assertEqual(o.gemerkt(dict(button_symbols='nintendo', hud='off')), dict(button_symbols='nintendo', hud='off'))
        self.assertEqual(o.gemerkt(dict(button_symbols='steam', hud='off')), dict(hud='off'))       # eine Wahl, die es hier nicht gibt, kostet nur sich selbst

    def test_tastatur_und_maus(self):
        """Beide gehen in jeder Wahl, auch neben einem Controller: Das Spiel sieht immer nur ein Pad. So ist ein Controller, der sich in der
        Pause abschaltet und wiederkommt, fuer das Spiel kein anderes Geraet. Ohne Maus gibt es Gas, Bremse, Zielen und Schiessen nur auf O und U.
        Die Tabelle im Leitfaden nennt genau die Tasten aus dem Programm."""
        for wahl in ('dualsense', 'xbox', 'keyboard'):
            e = u.bauen(dict(o.STANDARD, controller=wahl), mac())[0]
            self.assertEqual((e['WINMAC_HOST_KEYS'], e['WINMAC_MOUSE_PAD'], e['WINMAC_KEYMAP']), ('1', '1', 'pc'), wahl)
            self.assertEqual(e['WINMAC_HOST_PADS'], '0' if wahl == 'keyboard' else '1')
            self.assertEqual((e.get('WINMAC_ONE_PAD'), e.get('WINMAC_PAD_RESCUE')), ('leaves', '1' if wahl == 'xbox' else None), wahl)
            # Der direkte Weg nimmt jeden Controller, den macOS kennt, und ist voreingestellt. Die Namen der Werte in auswahl.json bleiben die alten
            self.assertEqual((e['WINMAC_CONTROLLER'], e.get('WINMAC_NATIVE_PADS')), ('dualsense', 'any') if wahl == 'dualsense' else ('xbox', None), wahl)
        repo = HIER.parents[2]
        quelle = (repo/'crates/winmac-hle/src/modules/gameinput.rs').read_text(encoding='utf-8')
        tabelle = re.search(r'const PC_BUTTONS: .*?= \[(.*?)\n\];', quelle, re.S)[1]
        knopf = dict(A='A', B='B', X='X', Y='Y', LEFT_SHOULDER='LB', RIGHT_SHOULDER='RB', LEFT_STICK='Left stick, pressed',
                     RIGHT_STICK='Right stick, pressed', VIEW='View', MENU='Menu', UP='D-pad', DOWN='D-pad', LEFT='D-pad', RIGHT='D-pad')
        name = {'0x1B': 'Esc', '0xA0': 'Shift', '0xA1': 'Shift', '0x0D': 'Return', '0x08': 'Delete', '0x20': 'Space', '0x09': 'Tab', '0xA2': 'Left Control',
                '0x26': 'Arrow keys', '0x28': 'Arrow keys', '0x25': 'Arrow keys', '0x27': 'Arrow keys'}
        soll = {}
        for taste, ziel in re.findall(r"^    \((0x[0-9A-F]{2}|b'.'), +(\w+)\),", tabelle, re.M):
            soll.setdefault(knopf[ziel], set()).add(name.get(taste) or taste[2])
        self.assertEqual(sum(map(len, soll.values())), 17)
        for ziel, taste in (('RT', "right_trigger: on(b'O')"), ('LT', "left_trigger: on(b'U')")):
            self.assertIn(taste, quelle)
            soll[ziel] = {taste[-3]}
        ist = {z.split('|')[2].strip(): set(re.findall(r'\*\*(.+?)\*\*', z.split('|')[1])) for z in
               re.search(r'\n## Keyboard and mouse\n(.*?)\n## ', (repo/'GUIDE.md').read_text(encoding='utf-8'), re.S)[1].splitlines() if z.startswith('| **')}
        for ziel, tasten in soll.items():
            self.assertEqual(tasten, ist[ziel]-{'Left mouse button', 'Right mouse button'}, ziel)

    def test_was_gesperrt_ist_wird_still_nie_gebaut(self):
        """Auch wer die Regeln umgeht, bekommt nie ein zu kleines Bild, Zwischenbilder oder einen Start ohne Schutz."""
        gut = u.bauen(o.STANDARD, mac())[0]
        for falsch in (dict(WINMAC_UPSCALER_MODE='balanced', WINMAC_OUTPUT='1920x1080', WINMAC_SERIES_X_TEMPORAL='0'),
                       dict(WINMAC_UPSCALER_MODE='58%', WINMAC_SERIES_X_TEMPORAL='0'), dict(WINMAC_M4_NOTBREMSE='0'),
                       dict(WINMAC_M4_FLUG='0'), dict(WINMAC_M4_RESID_WARTEN='0'), dict(WINMAC_METALFX_FG='1'), dict(WINMAC_METALFX_FG_EXPLICIT='0'),
                       dict(WINMAC_RENDER_AT='2560x1440'), dict(WINMAC_RENDER_AT='1280x720', WINMAC_OUTPUT='3840x2160'), dict(WINMAC_RENDER_AT='1600x900'),
                       dict(WINMAC_RENDER_AT='1024x576'), dict(WINMAC_RENDER_AT='960x544', WINMAC_OUTPUT='3840x2160'), dict(WINMAC_RENDER_AT='1120x624', WINMAC_OUTPUT='3840x2160'),
                       dict(WINMAC_RENDER_AT='1920x1080', WINMAC_SERIES_X_TEMPORAL='0'), dict(WINMAC_FRAME_HZ='0'), dict(WINMAC_FRAME_HZ='30'), dict(WINMAC_FRAME_HZ='unlimited'),
                       dict(WINMAC_KEYS='menu:Enter'), dict(WINMAC_PAD_SCRIPT='1:on'), dict(DYLD_INSERT_LIBRARIES='x')):
            with self.assertRaises(ValueError, msg=falsch):
                u.pruefen({**gut, **falsch}, 'series-x')
        with self.assertRaises(ValueError):         # und umgekehrt: gewaehlt, aber nicht an
            u.pruefen(gut, 'series-x', 'on')
        an = u.bauen(dict(o.STANDARD, frame_generation='on'), mac())[0]
        u.pruefen(an, 'series-x', 'on')
        u.pruefen(dict(an, WINMAC_FRAME_HZ='60'), 'series-x', 'on')
        redstone = dict(an, WINMAC_METALFX_FG='0', WINMAC_REDSTONE_FG='1', WINMAC_REDSTONE_ROOT='/x')
        u.pruefen(redstone, 'series-x', 'redstone')
        for art, falsch in (('on', {}), ('off', {}), ('on', dict(WINMAC_METALFX_FG='1')), ('redstone', dict(WINMAC_METALFX_FG='1')),       # nie beide zugleich
                            ('redstone', dict(WINMAC_REDSTONE_FG='0')), ('redstone', dict(WINMAC_REDSTONE_ROOT='')), ('redstone', dict(WINMAC_FSR4='0')), ('redstone', dict(WINMAC_HDR_FG='0')), ('redstone', dict(WINMAC_FRAME_HZ_SHOWN='90')),
                            ('redstone', dict(WINMAC_OUTPUT='1920x1088')), ('redstone', dict(WINMAC_OUTPUT='3840x2160', WINMAC_RENDER_AT='1280x720'))):
            with self.assertRaises(ValueError, msg=(art, falsch)):
                u.pruefen({**redstone, **falsch}, 'series-x', art)
        for aus, innen in itertools.product(o.AUSGABE.values(), o.INNEN):       # Redstone geht mit jedem Paar, das es hier gibt
            if o.paar(aus, o.INNEN[innen]):
                u.pruefen(dict(redstone, WINMAC_OUTPUT='%dx%d' % aus, WINMAC_RENDER_AT=innen), 'series-x', 'redstone')

    def test_die_umgebung_von_vorher_bleibt(self):
        """Wer nichts Neues waehlt, startet Zeichen fuer Zeichen mit denselben Schaltern wie vor den neuen Groessen und Bildraten: Aendert sich bei der Vorgabe auch
        nur einer, muss jeder Mac seine Shader noch einmal vorbereiten, und die alten Fahrten belegen nichts mehr. Ist eine andere Aenderung gewollt, gehoeren
        hier die neuen Summen hin. Was seither dazukam, zaehlt fuer die Shader nicht und steht darum nicht in den Summen: der Schalter fuer die Controller, auf
        M1 bis M4 der Platz hinter kleinen Texturen, was jeder Chip fuer die Karte anders bekommt (test_karte), und was unten sonst mit Namen herausgenommen wird.
        Die Summen der anderen Macs sind aus der letzten Fassung, die "M3/M4 Experimental Shader Speedup" noch nicht kannte"""
        spiel, grund = dict(o.STANDARD, output='1440p', inner='game'), {**u.GRUND['grund'], **u.GRUND['umbauten']}
        for name, privat, wahl, soll in (('M5 Pro 24', True, 'standard', (380, 70655)),
                                         ('M5 Pro 24', True, 'max', (380, 38610)),
                                         ('M5 Pro 24', True, 'compact', (382, 58156)),
                                         ('M5 Pro 24', True, spiel, (380, 30575)),
                                         ('M5 Pro 24', False, 'standard', (378, 47792)),
                                         ('M5 Pro 24', False, 'compact', (380, 82271)),
                                         ('M5 Pro 24', False, spiel, (378, 76501)),
                                         ('M5 Max 64', True, 'max', (379, 87083)),
                                         ('M4 Max 48', True, 'metalfx-max', (379, 1596)),
                                         ('M4 16', True, 'metalfx', (387, 81351)),
                                         ('M3 Pro 18', True, 'metalfx', (387, 74748)),
                                         ('M2 Max 32', True, 'basic', (350, 24691)),
                                         ('M1 16', True, 'basic', (355, 3798))):
            e = u.bauen(profile.anwenden(wahl, o.STANDARD) if isinstance(wahl, str) else wahl, mac(name, privat=privat))[0]
            self.assertEqual(e.pop('WINMAC_NATIVE_PADS'), 'any')
            self.assertEqual([e.pop(n, None) for n in u.TABELLEN], ['1', 'close'], name)      # ueberall: wann die Tabellen der Shader geschrieben werden
            self.assertEqual([e.pop('WINMAC_ANTI_LAG'+n) for n in ('', '_EXPLICIT')], ['1', '1'], name)      # ueberall: Anti-lag, ab Werk an
            self.assertEqual({n: e.pop(n) for n in [*e] if n.startswith('WINMAC_TON_')}, dict(u.GRUND['ton'], WINMAC_TON_ZAEHLER='5'), name)       # ueberall: der Ton, und mit diesem Protokoll oefter eine Zeile
            self.assertEqual(e.pop('WINMAC_SOUND_PICTURE'), '1', name)       # ueberall, wo aufgezeichnet wird: ob Ton und Bild zusammenbleiben
            self.assertEqual(e.pop('WINMAC_CLOUD_MOTION'), '1', name)       # ueberall: die Bewegung naher Wolken fuer den Hochrechner
            self.assertEqual(e.pop('WINMAC_METAL_TIGHT'), '1', name)       # ueberall: Ist der Grafikspeicher fast voll, geht, was entbehrlich ist
            self.assertEqual(e.pop('WINMAC_METAL_VIEW_AGE'), '20', name)       # ueberall: Ansichten von Puffern, die niemand mehr braucht, gehen
            self.assertEqual(e.pop('WINMAC_TRAP_RETURNS'), '1', name)       # ueberall: Manche Aufrufe, die das Spiel sonst beenden, kehren zurueck
            self.assertEqual(e.pop('WINMAC_REFERENCE_FIX'), '1', name)       # ueberall: Das Spiel gibt keinen Verweis mehr zweimal zurueck. Fuer die Shader zaehlt er nicht (kern.py, NUR_FAHRT)
            self.assertEqual(e.pop('LC_ALL'), 'C', name)       # ueberall: Englisch, solange der Spielstand nichts anderes sagt. Fuer die Shader zaehlen nur WINMAC_ und RAYS
            self.assertEqual([e.pop('WINMAC_HDR'+n) for n in ('', '_FG', '_LOOK', '_HINT')], ['1']*4, name)       # ueberall: HDR, wo der Schirm es zeigt
            familie, gb = MACS[name][1], MACS[name][3]
            self.assertEqual(e.pop('WINMAC_M4_LODBIAS', None), '1' if familie >= M5 else None, name)       # ab M5: Texturen so scharf, wie das Spiel sie will
            self.assertEqual(e.pop('WINMAC_SECOND_LODBIAS'), 'full', name)       # ueberall: auch das, was das Spiel an der zweiten Stelle verlangt
            self.assertEqual(e.pop('WINMAC_METAL_ATOMIC_ROOM', None), None if familie >= M5 else platz(gb), name)
            self.assertEqual({n: e.pop(n, None) for n in u.KARTE}, u.karte(familie, gb), name)
            self.assertEqual(e['WINMAC_TIME_STEP_MAX'], '0.1', name)        # ueberall: Unter 15 Bildern je Sekunde haelt die Uhr des Spiels mit. Fuer die Shader zaehlt er wie vorher, also leer (kern.py, WIE_SONST)
            e['WINMAC_TIME_STEP_MAX'] = ''
            if gb >= 48:        # ab 48 GB: mehr Platz fuer Texturen, die gerade niemand zeigt. Fuer die Shader zaehlt er nicht (kern.py, WIE_SONST)
                self.assertEqual(e['WINMAC_KEPT_MIPS_AUTO_MB'], '1536', name)
                e['WINMAC_KEPT_MIPS_AUTO_MB'] = '1024'
            self.assertEqual(u.karte(familie)['WINMAC_M4_HANDOFF_GATE'], '2', name)        # ueberall: keine Schlange wartet auf der Karte auf eine andere. Fuer die Shader zaehlt der Schalter nicht (kern.py, NUR_FAHRT)
            e.update({n: grund[n] for n in u.KARTE if n in grund}, WINMAC_METAL_DIRECT_INDIRECT_COMPUTE='2', WINMAC_M4_HANDOFF_GATE='1')
            e = {n: 'Ort' if v[:2] == 'Z:' or v.startswith('/') else v for n, v in e.items() if n not in ('USER', 'LOGNAME')}
            self.assertEqual((len(e), int(hashlib.sha256(json.dumps(e, sort_keys=True).encode()).hexdigest(), 16) % 99991), soll, (name, privat, wahl))

    def test_m5_beschleunigungen(self):
        """Zu sehen nur auf M3 und M4, von sich aus aus, in keinem Profil. An aendert genau einen Schalter. Steht "an" in der Datei von einem anderen Mac, bleibt es
        ohne Wirkung, und wer es dort verlangt, erfaehrt den Grund"""
        for name, (_, familie, _, _) in MACS.items():
            with tempfile.TemporaryDirectory() as d:
                lage, da = mac(name, ordner=d), familie == 1009
                self.assertEqual([x['value'] for x in fenster.aufbauen(lage, o.STANDARD)['options'] if x['id'] == 'm5_shaders'], ['off']*da, name)
                (Path(d)/'auswahl.json').write_text(json.dumps(dict(o.STANDARD, m5_shaders='on', traffic=1.0)))
                gelesen = starter.auswahl_lesen(lage)
                self.assertEqual((gelesen['m5_shaders'], gelesen['traffic']), ('on' if da else 'off', 1.0), name)
            grund = 'An M5 always runs like this.' if (familie or 0) >= M5 else 'Only for M3 and M4.'
            self.assertEqual(o.sperre('m5_shaders', 'on', o.STANDARD, lage), '' if da else grund, name)
            aus, an = (u.bauen(o.angepasst(dict(o.STANDARD, m5_shaders=x), lage)[0], lage)[0] for x in ('off', 'on'))
            self.assertEqual({n: (aus.get(n), an.get(n)) for n in {*aus, *an} if aus.get(n) != an.get(n)}, {'WINMAC_METAL_BOUNDS': ('1', '0')} if da else {}, name)
        self.assertFalse([k for k, p in profile.PROFILE.items() if 'm5_shaders' in p['settings']])

    def test_hdr(self):
        """Von sich aus an und in keinem Profil, denn es haengt am Bildschirm: Zeigt der es nicht, laesst die Bruecke es weg. Aus steht kein Schalter davon da. Mit
        Zwischenbildern geht es zugleich. Ein aelteres Programm oder eine aeltere Bruecke wuerde die Schalter still uebergehen"""
        lage = mac()
        self.assertEqual((o.STANDARD['hdr'], [k for k, p in profile.PROFILE.items() if 'hdr' in p['settings']]), ('on', []))
        an = {n: (None, '1') for n in ('WINMAC_HDR', 'WINMAC_HDR_FG', 'WINMAC_HDR_LOOK', 'WINMAC_HDR_HINT')}
        for wahl in (o.STANDARD, profile.anwenden('compact', o.STANDARD), profile.anwenden('max', o.STANDARD), dict(o.STANDARD, frame_generation='on')):
            self.assertEqual((o.fehler(wahl, lage), o.angepasst(wahl, lage), o.stand('hdr', 'on', wahl, lage)[0]), ([], (wahl, []), o.UNTESTED))
            self.assertEqual(profile.profil_von(dict(wahl, hdr='off')), profile.profil_von(wahl))
            aus, ein = (u.bauen(dict(wahl, hdr=x), lage)[0] for x in ('off', 'on'))
            self.assertEqual({n: (aus.get(n), ein.get(n)) for n in {*aus, *ein} if aus.get(n) != ein.get(n)}, an)
        with self.assertRaises(ValueError):         # ohne den zweiten Schalter schloesse in der Bruecke das eine das andere aus
            u.pruefen({n: w for n, w in ein.items() if n != 'WINMAC_HDR_FG'}, 'series-x', 'on')
        # Der Benchmark bleibt, wie er war: Seine Zahlen sollen sich vergleichen lassen
        self.assertEqual([benchmark.FEST[n] for n in ('hdr', 'anti_lag')], ['off', 'off'])
        with tempfile.TemporaryDirectory() as d:        # den Hinweis im Spiel gibt es, bis es hier einmal in HDR lief
            hier = mac(ordner=Path(d))
            umstieg.hdr_gesehen(hier.orte).touch()
            self.assertEqual([u.bauen(o.STANDARD, hier)[0].get(n) for n in ('WINMAC_HDR', 'WINMAC_HDR_HINT')], ['1', None])
        with tempfile.TemporaryDirectory() as d:
            exe, so = Path(d)/'winmac.exe', Path(d)/'bruecke/aarch64-unix/winmac_metal.so'
            so.parent.mkdir(parents=True)
            for programm, bruecke, soll in ((b'..', b'..', AELTER), (b'WINMAC_HDR', b'..', AELTER), (b'..', b'WINMAC_HDR_SCREEN', AELTER), (b'WINMAC_HDR', b'WINMAC_HDR_SCREEN', '')):
                exe.write_bytes(programm)
                so.write_bytes(bruecke)
                self.assertEqual(Fassung(dict(exe=str(exe), bruecke=str(so.parents[1]))).ohne_hdr(), soll, (programm, bruecke))
            for programm, bruecke, ohne in ((b'..', b'WINMAC_HDR_SCREEN', (AELTER, AELTER)), (b'WINMAC_FRAME_HZ_SHOWN', b'WINMAC_HDR_FG', ('', ''))):
                exe.write_bytes(programm)
                so.write_bytes(bruecke)
                f = Fassung(dict(exe=str(exe), bruecke=str(so.parents[1])))
                self.assertEqual((f.ohne_bildgrenze(), f.ohne_hdr_fg()), ohne)
        self.assertEqual([getattr(Fassung({}), n)() for n in ('ohne_hdr', 'ohne_hdr_fg', 'ohne_bildgrenze')], ['']*3)
        # Zurueck in der Fassung davor: Ohne Zwischenbilder bleibt HDR, mit ihnen waere es dort ein Schalter ohne Wirkung
        lage.merker['hdr_fg'] = AELTER
        self.assertEqual([lage._von_den_teilen('hdr', 'on', dict(o.STANDARD, frame_generation=art)) for art in ('off', 'on')], ['', AELTER])

    def test_grenze_mit_zwischenbildern(self):
        """Echte und gemachte Bilder zusammen. Die Haelfte ist echt, also kann die Grenze nicht ueber dem Doppelten der Bildrate liegen. Zu sehen ist sie nur mit
        Zwischenbildern, der Schalter steht aber immer da: F10 kann sie im Spiel einschalten"""
        lage, x = mac(), o.NACH_ID['frame_rate_shown']
        self.assertEqual((o.STANDARD['frame_rate_shown'], [w.id for w in x.werte]), ('max', ['max', '30', '40', '50', '60', '70', '80', '100', '120']))
        self.assertFalse([k for k, p in profile.PROFILE.items() if 'frame_rate_shown' in p['settings']])
        for art in ('off', 'on'):
            for rate, frei in (('30', 4), ('40', 6), ('60', 8), ('max', 8)):
                wahl = dict(o.STANDARD, frame_generation=art, frame_rate=rate)
                self.assertEqual(o.gilt('frame_rate_shown', wahl), art == 'on')
                self.assertEqual(o.moeglich('frame_rate_shown', wahl, lage), [w.id for w in x.werte][:9 if art == 'off' else frei+1], (art, rate))
                for w in x.werte:
                    ohne, mit = (u.bauen(dict(wahl, frame_rate_shown=n), lage)[0] for n in ('max', w.id)) if not o.sperre('frame_rate_shown', w.id, wahl, lage) else ({}, {})
                    self.assertEqual({n for n in {*ohne, *mit} if ohne.get(n) != mit.get(n)}, {'WINMAC_FRAME_HZ_SHOWN', *['WINMAC_LOG']*(rate == '30')} if w.id != 'max' and mit else set())
                    self.assertEqual(mit.get('WINMAC_FRAME_HZ_SHOWN'), w.id if w.id != 'max' and mit else None)
                    self.assertLessEqual(mit.get('WINMAC_LOG', '').count('winmac_gpu::frame=info'), 1)
        zu_viel = dict(o.STANDARD, frame_generation='on', frame_rate_shown='80')
        self.assertEqual(o.angepasst(zu_viel, lage), (dict(zu_viel, frame_rate_shown='max'), ['Limit with frame generation: None. A frame rate of 30 gives 60 at most.']))
        self.assertEqual(o.stand('frame_rate_shown', '80', zu_viel, lage), (o.UNTESTED, '40 of them are real. Above 60 only on a screen with more than 60 Hz. One short run with 40 so far.'))
        self.assertEqual(o.stand('frame_rate_shown', '30', zu_viel, lage)[1], '15 of them are real, so the controls react more slowly. One short run with 40 so far.')
        # So viele echte sind es dann hoechstens, auch in einem Log, das nicht jede Einstellung kennt
        for rate, beide, art, echt in (('30', 'max', 'on', 30), ('60', '80', 'on', 40), ('60', '80', 'off', 60), ('max', '80', 'redstone', 40), ('max', 'max', 'on', None),
                                       ('40', '30', 'on', 15), ('max', '80', 'off', None)):
            self.assertEqual(o.echte_bilder(dict(frame_rate=rate, frame_rate_shown=beide, frame_generation=art)), echt, (rate, beide, art))
        self.assertEqual((o.echte_bilder({}), o.echte_bilder(dict(frame_rate='60'))), (30, 60))

    def test_dieselben_groessen_wie_im_programm(self):
        """hooks.rs prueft das Paar noch einmal selbst. Nimmt es eines nicht, liefe das Spiel still in einer anderen Groesse als im Fenster steht"""
        rust = (HIER.parents[2]/o.HOOKS).read_text(encoding='utf-8')
        if 'fn render_at' not in rust:
            self.skipTest('hooks.rs has no render_at yet')
        listen = [[(int(b), int(h)) for b, h in re.findall(r'\((\d+), (\d+)\)', x)] for x in re.findall(r'\bconst \w+: [^;=]*\(i32, i32\)[^=]*=\s*&?\[(.*?)\];', rust, re.S)]
        self.assertIn([*o.INNEN.values()], listen)
        self.assertIn([*o.AUSGABE.values()], listen)
        # Und dieselben Paare. Die Tests in hooks.rs laufen nur unter Wine (tools/macos/test-wine.sh), dieser jedes Mal
        eigene = re.search(r'const OWN_SIZE: \(i32, i32\) = \((\d+), (\d+)\);', rust)
        regel = re.search(r'let fits = output\.0 < (\d) \* render\.0 && output\.1 < (\d) \* render\.1;\s*\(render\.0 <= output\.0 && fits\)\.then_some', rust)
        self.assertTrue(eigene and regel, 'render_at in hooks.rs has another rule now: paar() in optionen.py must say the same')
        self.assertEqual(tuple(map(int, eigene.groups())), o.KLEINSTES_BILD)
        b, h = map(int, regel.groups())
        for aus, innen in itertools.product(o.AUSGABE.values(), o.INNEN.values()):
            self.assertEqual(o.paar(aus, innen), innen[0] <= aus[0] and aus[0] < b*innen[0] and aus[1] < h*innen[1], (aus, innen))


BREITE = 'built-in 1512x982;external 3440x1440'


class Bildformat(unittest.TestCase):
    """16:9, 16:10 und 21:9: eine Tabelle fuer alle Groessen (optionen.FORMATE). Bei 16:9 ist alles wie vorher, und solange das benutzte Programm es nicht kann, ist nichts davon zu sehen"""
    def mac(self, *worte, kann=True, **mehr):
        lage = mac(*worte, **mehr)
        lage.merker['bildformate'] = {'16x10', '21x9', '20x13'} if kann else set()
        return lage

    def test_die_tabelle(self):
        """Jede Stufe hat in jedem Format eine Groesse in dessen Form, nur die groesste innen gibt es allein bei 16:9. Keine ist groesser, als FSR 4 und AMD Redstone koennen, und innen
        ist keine Hoehe ein Vielfaches von 64. Was bei 16:9 zusammen geht, geht ueberall"""
        self.assertEqual([(k, f.name) for k, f in o.FORMATE.items()], [('16x9', '16:9'), ('16x10', '16:10'), ('21x9', '21:9'), ('20x13', 'Whole screen')])
        self.assertEqual((o.STANDARD['aspect'], [w.id for w in o.NACH_ID['aspect'].werte], [w.name for w in o.NACH_ID['aspect'].werte]), ('16x9', [*o.FORMATE], ['16:9', '16:10', '21:9', 'Whole screen']))
        eigen = o.FORMATE['16x9']
        self.assertEqual((eigen.innen, {k: p for k, (_, p) in eigen.ausgabe.items()}, [n for n, _ in eigen.ausgabe.values()]), (o.INNEN, o.AUSGABE, ['1080p', '1440p', '4K']))
        for k, f in o.FORMATE.items():
            form = {'16x9': 16/9, '16x10': 1.6, '21x9': 43/18, '20x13': 20/13}[k]
            self.assertEqual(([*f.innen], [*f.ausgabe]), ([*o.INNEN][:None if k == '16x9' else -1], [*o.AUSGABE]), k)
            self.assertEqual([p for p in f.innen.values()], sorted(f.innen.values()), k)
            for b, h in [*f.innen.values(), *(p for _, p in f.ausgabe.values())]:
                self.assertTrue(b % 2 == h % 2 == 0 and abs(b/h/form-1) < .01 and b <= 3840 and h <= 2160, (k, b, h))
            for stufe, (b, h) in f.innen.items():
                self.assertTrue(b % 16 == 0 and h % 64 and b*h >= o.INNEN[stufe][0]*o.INNEN[stufe][1], (k, stufe))
            for a, i in itertools.product(o.AUSGABE, f.innen):
                self.assertTrue(o.paar(f.ausgabe[a][1], f.innen[i]) or not o.paar(o.AUSGABE[a], o.INNEN[i]), (k, a, i))
                self.assertEqual(f.ausgabe[a][1] == f.innen[i], o.AUSGABE[a] == o.INNEN[i], (k, a, i))
        self.assertEqual([[o.mehr_pixel(dict(o.STANDARD, aspect=k, output=a)) for a in o.AUSGABE] for k in o.FORMATE], [[0]*3, [11, 11, -10], [33, 34, -26], [16, 16, -20]])

    def test_dieselben_wie_im_programm(self):
        """Das Programm nimmt nur die Groessen aus seiner eigenen Tabelle (shape.rs, wanted) und sonst 16:9. Darum steht hier genau dasselbe, und was der Starter ihm nennt, geht dort"""
        dort = programm_formen()
        self.assertEqual({k: ([p for _, p in f.ausgabe.values()], [*f.innen.values()]) for k, f in o.FORMATE.items()}, dort)
        lage = self.mac()
        for k, konsole, a, i, fg in itertools.product(('16x10', '21x9', '20x13'), 'xs', o.AUSGABE, [*o.INNEN, 'game'], ('off', 'on')):
            wahl = o.angepasst(dict(o.STANDARD, aspect=k, console=konsole, output=a, inner=i, frame_generation=fg), lage)[0]
            e, angaben = u.bauen(wahl, lage)
            aus, innen = (tuple(map(int, e[n].split('x'))) for n in ('WINMAC_OUTPUT', 'WINMAC_RENDER_AT'))        # beide immer
            self.assertTrue(e['WINMAC_PICTURE_ASPECT'] == k and aus in dort[k][0] and innen in dort[k][1] and all(i <= x < 3*i for x, i in zip(aus, innen)), (wahl, aus, innen))
            self.assertEqual((angaben['skaliert'], angaben['innen'], e['WINMAC_FIDELITYFX_METALFX'], e['WINMAC_HUD_1080P'], e['WINMAC_SERIES_X_TEMPORAL']), (aus, innen, 'temporal', *[str(int(konsole == 'x'))]*2))

    def test_was_es_nur_bei_16_9_gibt(self):
        """Die groesste innere Groesse und "The game's choice" sind in den anderen Formaten grau, mit dem Grund, und es gilt die naechste Stufe. Der Wunsch bleibt: Zurueck bei 16:9 ist er
        wieder da. Nichts davon bricht ab"""
        lage = self.mac()
        for k, groesste in (('16x10', '1920 × 1200'), ('21x9', '2560 × 1080'), ('20x13', '1920 × 1248')):
            for a, i, soll in (('1440p', '2560x1440', '1920x1080'), ('4k', '2560x1440', '1920x1080'), ('1080p', '2560x1440', '1280x720'), ('1440p', 'game', '1280x720'), ('4k', 'game', '1280x720'), ('1080p', 'game', '1280x720')):
                wunsch = dict(o.STANDARD, aspect=k, output=a, inner=i)
                z = fenster.aufbauen(lage, wunsch)
                [x] = [x for x in z['options'] if x['id'] == 'inner']
                self.assertEqual((z['wish']['inner'], z['choice']['inner'], {w['id']: w['blocked'] for w in x['values'] if w['id'] in o.NUR_16_9}),
                                 (i, soll, {'2560x1440': 'Only with 16:9. The largest here is %s.' % groesste, 'game': 'Only with 16:9. In %s HybridMac sets the size.' % o.FORMATE[k].name}))
                self.assertTrue(all(w['rule'] for w in x['values'] if w['id'] in o.NUR_16_9))
                self.assertEqual([w['name'] for w in x['values'] if w['id'] == '2560x1440'], ['2560 × 1440'])
                if a != '1080p':
                    self.assertEqual(o.angepasst(dict(wunsch, aspect='16x9'), lage)[0]['inner'], i)
                u.bauen(wunsch, lage)           # auch wer es ungeprueft verlangte, bekaeme eine Groesse aus der Tabelle
                self.assertTrue(fenster.groessentext(wunsch))
            with self.assertRaisesRegex(ValueError, 'Only with 16:9. The largest'):
                with tempfile.TemporaryDirectory() as d:
                    (Path(d)/'nur-lokal').mkdir()
                    (Path(d)/'nur-lokal/titel.toml').touch()
                    starter.wuenschen(starter.parser().parse_args(['start', '--aspect', k, '--output', '1440p', '--inner', '2560x1440']), self.mac(ordner=d))

    def test_ueber_1440p(self):
        """Was bei 16:9 fuer 4K ueber 1440p geht, geht es in jedem Format. So gibt es Zwischenbilder von MetalFX ueberall mit denselben Stufen, und der Satz, warum nicht, stimmt"""
        lage = self.mac()
        for k in o.FORMATE:
            for i in o.FORMATE[k].innen:
                wahl = dict(o.STANDARD, aspect=k, output='4k', inner=i)
                self.assertEqual((o.skaliert_auf(wahl), bool(o.sperre('frame_generation', 'on', wahl, lage))), (('1440p', False) if i in UEBER_1440P else ('4k', True)), (k, i))
            self.assertEqual(o.sperre('frame_generation', 'on', dict(o.STANDARD, aspect=k, output='4k', inner='1920x1080'), lage),
                             'Not at 4K with more than %d × %d: it works on the finished picture, and that would take too long there.' % o.FORMATE[k].innen['1280x720'])

    def test_solange_das_programm_es_nicht_kann(self):
        """So ist es heute: nirgends zu sehen, auch nicht in der Hilfe, und wer es trotzdem verlangt, erfaehrt den Grund. Hat es jemand gewaehlt und geht dann zu einem aelteren Programm
        zurueck, sieht er es grau, und seine Wahl bleibt"""
        lage = self.mac(kann=False)
        with mock.patch.dict(os.environ, {bildformat.SCHIRME: BREITE}):
            z, alt = fenster.aufbauen(lage, o.STANDARD), fenster.aufbauen(lage, dict(o.STANDARD, aspect='21x9'))
        self.assertEqual((o.sperre('aspect', '16x10', o.STANDARD, lage), [x['id'] for x in z['options'] if x['id'] == 'aspect'], z['notes']), (AELTER, [], fenster.aufbauen(mac(), o.STANDARD)['notes']))
        self.assertNotIn('Aspect', json.dumps([z['options'], z['notes']]))
        [x] = [x for x in alt['options'] if x['id'] == 'aspect']
        self.assertEqual((alt['wish']['aspect'], alt['choice']['aspect'], [(w['id'], w['blocked']) for w in x['values']]), ('21x9', '16x9', [('16x9', ''), ('21x9', AELTER)]))
        self.assertIn('Not everything you chose is possible here yet: 21:9. The reason is next to each.', alt['notes'])
        for kann in (False, True):
            with contextlib.redirect_stdout(io.StringIO()) as aus:
                starter.tabelle(o.STANDARD, self.mac(kann=kann))
            self.assertEqual('Aspect ratio' in aus.getvalue(), kann)
            with mock.patch.object(starter.Orte, 'lesen', return_value=mock.Mock(hybrid=mock.Mock(bildformate=lambda namen: {*namen} if kann else set()))), contextlib.redirect_stdout(io.StringIO()) as aus:
                with self.assertRaises(SystemExit):
                    starter.main(['start', '--help'])
            self.assertEqual(('--aspect' in aus.getvalue(), '--output' in aus.getvalue()), (kann, True))

    def test_was_das_programm_dafuer_kennen_muss(self):
        """Beide, Programm und Bruecke, kennen den Schalter und die Worte dazu. Fehlt eines davon, gibt es nichts zu sehen, und die Umgebung ist die von 16:9, gleich was jemand gewaehlt
        hat. So ist es, solange der Schalter dort noch der einer Probe ist (WINMAC_TRIAL_SHAPE). Nennt das Programm nur eine Form, gibt es nur diese"""
        hoch, breit_, schalter, probe, worte = b' picture shape 16x10', b' picture shape 21x9', b'x WINMAC_PICTURE_ASPECT', b'x WINMAC_TRIAL_SHAPE', b' picture shape: picture %lux%lu'
        with tempfile.TemporaryDirectory() as d:
            exe, so = Path(d)/'winmac.exe', Path(d)/'bruecke/aarch64-unix/winmac_metal.so'
            so.parent.mkdir(parents=True)
            f, namen = Fassung(dict(exe=str(exe), bruecke=str(so.parents[1]))), ['16x10', '21x9']
            for programm, bruecke, soll in ((b'..', b'..', ''), (probe+hoch+breit_, probe+worte, ''), (schalter+hoch+breit_, probe+worte, ''), (probe+hoch+breit_, schalter+worte, ''),
                                            (schalter, schalter+worte, ''), (schalter+hoch+breit_, schalter, ''), (hoch+breit_, worte, ''), (schalter+hoch, schalter+worte, '16x10'),
                                            (schalter+breit_, schalter+worte, '21x9'), (schalter+hoch+breit_, schalter+worte, '16x10 21x9')):
                exe.write_bytes(programm)
                so.write_bytes(bruecke)
                self.assertEqual(f.bildformate(namen), {*soll.split()}, (programm, bruecke))
                lage = self.mac()
                lage.orte.hybrid = f
                with mock.patch.object(Lage, 'bildformate', lambda self: f.bildformate(namen)), mock.patch.dict(os.environ, {bildformat.SCHIRME: BREITE, popups.KNOEPFE: 'amd share use aspect'}):
                    z = fenster.aufbauen(lage, o.STANDARD)
                    self.assertEqual([[w['id'] for w in x['values']] for x in z['options'] if x['id'] == 'aspect'], [[k for k in o.FORMATE if k == '16x9' or k in soll]] if soll else [])
                    self.assertEqual(popups.bildwahl(lage, o.STANDARD) is not None, bool(soll))
                    for k in namen:
                        wahl = o.angepasst(dict(o.STANDARD, aspect=k), lage)[0]
                        self.assertEqual((wahl['aspect'], 'WINMAC_PICTURE_ASPECT' in u.bauen(wahl, lage)[0]), (k, True) if k in soll else ('16x9', False))
                    with contextlib.redirect_stdout(io.StringIO()) as aus:
                        starter.tabelle(o.STANDARD, lage)
                    self.assertEqual(('Aspect ratio' in aus.getvalue(), AELTER in aus.getvalue()), (bool(soll), False))
        self.assertEqual(Fassung({}).bildformate(namen), set())         # noch nicht eingerichtet: Dann weiss es niemand

    def test_so_ist_es_heute(self):
        """Der Schalter heisst in den Quellen von Programm und Bruecke noch wie in der Probe: Aus ihnen gebaut, sieht niemand etwas. Bekommt er seinen Namen, dann in beiden zugleich, und
        dann sind auch die Worte da, nach denen der Starter fragt"""
        quellen = [(HIER.parents[2]/n).read_text(encoding='utf-8') for n in ('crates/winmac-loader/src/shape.rs', 'tools/macos/metal-bridge.sh')]
        namen = [re.search(r'SWITCH: &str = "(\w+)"', quellen[0])[1], re.search(r'static int shape_asked.*?getenv\("(\w+)"\)', quellen[1], re.S)[1]]
        self.assertIn(namen, ([n]*2 for n in ('WINMAC_TRIAL_SHAPE', 'WINMAC_PICTURE_ASPECT')))
        self.assertTrue(all('"picture shape %s"' % k in quellen[0] for k in ('16x10', '21x9', '20x13')) and 'picture shape: picture' in quellen[1])

    def test_schalter(self):
        """Bei 16:9 ist die Umgebung Zeichen fuer Zeichen die von vorher. Sonst kommt genau ein Schalter dazu, und die Groessen sind die des Formats, mit beiden Konsolen. Alles geht durch
        dieselbe Pruefung vor dem Start"""
        lage = self.mac()
        for konsole, a, i, fg in itertools.product('xs', o.AUSGABE, [i for i in o.INNEN if i not in o.NUR_16_9], ('off', 'on')):
            wahl = dict(o.STANDARD, console=konsole, output=a, inner=i, frame_generation=fg)
            if o.fehler(wahl, lage):
                continue
            normal, _ = u.bauen(wahl, lage)
            self.assertNotIn('WINMAC_PICTURE_ASPECT', normal)
            for k in ('16x10', '21x9', '20x13'):
                f, dort = o.FORMATE[k], dict(wahl, aspect=k)
                self.assertEqual((o.fehler(dort, lage), o.angepasst(dort, lage)), ([], (dort, [])))
                e, angaben = u.bauen(dort, lage)
                self.assertEqual({n for n in {*e, *normal} if e.get(n) != normal.get(n)}-{'WINMAC_PICTURE_ASPECT', 'WINMAC_OUTPUT', 'WINMAC_RENDER_AT', 'WINMAC_UPSCALER_MODE', 'WINMAC_TEST_SERIES_X_1440'}, set())
                auf, innen = f.ausgabe[o.skaliert_auf(wahl)][1], f.innen[i]
                self.assertEqual((e['WINMAC_PICTURE_ASPECT'], e['WINMAC_OUTPUT'], e['WINMAC_RENDER_AT']), (k, '%dx%d' % auf, '%dx%d' % innen))
                self.assertEqual((angaben['ausgabe'], angaben['skaliert'], angaben['innen']), (f.ausgabe[a][1], auf, innen))
        e = u.bauen(dict(o.STANDARD, aspect='16x10'), lage)[0]
        for falsch in (dict(WINMAC_PICTURE_ASPECT='4x3'), dict(WINMAC_RENDER_AT='1280x720'), dict(WINMAC_OUTPUT='1920x1080')):
            with self.assertRaises(ValueError):
                u.pruefen(dict(e, **falsch), 'series-x')
        with self.assertRaisesRegex(ValueError, 'no such picture format: 4x3'):         # auch mit lauter Groessen, die zu 16:9 passen
            u.pruefen(dict(u.bauen(o.STANDARD, lage)[0], WINMAC_PICTURE_ASPECT='4x3'), 'series-x')

    def test_ueber_1080p(self):
        """1920 x 1200 ist schon mehr als 1080p. FSR 4 braucht dafuer dieselben Teile wie fuer 1440p, und ein schnellerer Weg gilt dort nur, wenn er es auch in 4K war"""
        lage = self.mac('M4 Max 48')
        lage.orte.da = True
        lage.merker['fsr4_nur_1080'] = 'Only the parts for 1080p.'
        with mock.patch.object(Lage, '_fsr4', return_value=('', False)):
            self.assertEqual([o.sperre('fsr4', 'on', dict(o.STANDARD, aspect=k), lage) for k in o.FORMATE], ['', *['Only the parts for 1080p.']*3])
        lage = self.mac('M4 Max 48')
        with mock.patch.object(Lage, 'fsr4_gemessen', return_value=dict(chosen=['weg'], in_4k=dict(percent=3.0), port_ms=1., ways={}, together=dict(ms=1.))):
            self.assertEqual([u.bauen(dict(o.STANDARD, aspect=k), lage)[0].get('WINMAC_FSR4_WAYS') for k in o.FORMATE], ['weg', None, None, None])

    def test_saetze_mit_den_groessen_des_formats(self):
        """Was fuer 16:9 geschrieben ist, nennt in den anderen deren Groessen und Namen, und nirgends bleibt eine von 16:9 stehen"""
        lage = self.mac()
        def zeigt(**mehr):
            return {x['id']: x for x in fenster.aufbauen(lage, dict(o.STANDARD, **mehr))['options']}
        hoch, breit = zeigt(aspect='16x10'), zeigt(aspect='21x9')
        self.assertEqual([[w['name'] for w in x['output']['values']] for x in (zeigt(), hoch, breit)], [['1080p', '1440p', '4K'], ['1200p', '1600p', '4K'], ['1080p', '1440p', '4K']])
        self.assertEqual([w['name'] for w in hoch['inner']['values']][3:8], ['1280 × 800', '1472 × 920', '1664 × 1040', '1920 × 1200, native', '2560 × 1440'])
        self.assertEqual((hoch['output']['text'].count('1200p or 1600p'), [x['output']['values'][2]['text'] for x in (zeigt(), hoch, breit)]),
                         (1, ['Only %s shows all of it. Every frame takes longer.' % x for x in ('a 4K screen', 'a screen with 3456 × 2160 pixels or more', 'a screen with 3840 × 1600 pixels or more')]))
        self.assertIn('More pixels show more and cost time: 1920 × 1200 has 2.25 times as many as 1280 × 800. The three sizes below 1280 × 800 are', hoch['inner']['text'])
        self.assertIn("native 4K makes it quit while it loads. Its own choice is two thirds of the output. The three sizes below 1280 × 720 are", zeigt()['inner']['text'])
        self.assertIn('960 × 600 has 44 % fewer', hoch['inner']['text'])
        self.assertIn('2560 × 1080 has 2.24 times as many as 1712 × 720', breit['inner']['text'])
        for k in ('16x10', '21x9', '20x13'):
            for a, i, fg in itertools.product(o.AUSGABE, o.INNEN, ('off', 'on')):
                z = fenster.aufbauen(lage, dict(o.STANDARD, aspect=k, output=a, inner=i, frame_generation=fg))
                for x in z['options']:          # die eine, die es nur bei 16:9 gibt, heisst auch hier so
                    x['values'] = [w for w in x['values'] if (x['id'], w['id']) != ('inner', '2560x1440')]
                alles = json.dumps([[x for x in z['options'] if x['id'] in ('output', 'inner', 'frame_generation')], z['size'], z['notes'], fenster.groessentext(z['choice'])], ensure_ascii=False)
                fremd = {'%d × %d' % p for p in [*o.INNEN.values(), *o.AUSGABE.values()]}-{'%d × %d' % p for p in [*o.FORMATE[k].innen.values(), *(p for _, p in o.FORMATE[k].ausgabe.values())]}
                self.assertEqual([x for x in fremd if x in alles], [], (k, a, i))
        self.assertEqual(fenster.groessenhinweis(dict(o.STANDARD, aspect='16x10'), lage), 'Rendered at 1280 × 800, shown at 1920 × 1200. 11 % more pixels than 16:9, and they cost time.')
        self.assertEqual(fenster.groessenhinweis(dict(o.STANDARD, aspect='21x9', inner='1920x1080'), lage), 'Native: rendered and shown at 2560 × 1080, nothing is scaled up. 33 % more pixels than 16:9, and they cost time.')
        self.assertEqual(fenster.groessenhinweis(dict(o.STANDARD, aspect='16x10', output='4k', inner='960x544'), lage),
                         'Rendered at 960 × 600, made 2560 × 1600 first, shown at 3456 × 2160. Softer, with 44 % fewer pixels than 1280 × 800. Faster only where the graphics chip is what holds the game back.')
        self.assertEqual(o.zeilen(dict(o.STANDARD, aspect='21x9', output='4k'))[8:11], [('Aspect ratio', '21:9'), ('Output', '4K'), ('Rendered at', '1712 × 720')])

    def test_der_ganze_schirm_nur_mit_kamera(self):
        """Die Form fuer den Streifen neben der Kamera steht nur da, wo der eingebaute Schirm einen hat"""
        for schirm, soll in (('built-in 1512x982', True), ('built-in 1728x1117', True), ('built-in 1440x900', False), ('built-in 2240x1260', False), ('external 1512x982', False), ('external 1920x1200', False), (BREITE, True)):
            umgebung = {bildformat.SCHIRME: schirm}
            self.assertEqual('20x13' in bildformat.angebot(umgebung, {'16x10', '21x9', '20x13'}), soll, schirm)
            self.assertNotIn('20x13', bildformat.angebot(umgebung, {'16x10', '21x9'}))      # ein Programm von frueher
        self.assertEqual(bildformat.saetze('20x13', ['macbook'])[0], 'Fills the camera strip too')

    def test_was_nur_bei_16_9_stimmt(self):
        """Keine gemessene Zahl von 16:9 und kein "Tested" steht bei einem anderen Format"""
        lage = self.mac()
        for k in ('16x10', '21x9', '20x13'):
            for konsole, a, i in itertools.product('xs', o.AUSGABE, o.INNEN):
                wahl = dict(o.STANDARD, aspect=k, console=konsole, output=a, inner=i)
                self.assertIsNone(o.probe(wahl))
                for name in ('aspect', 'output', 'inner'):
                    self.assertEqual(o.stand(name, wahl[name], wahl, lage)[0], o.UNTESTED, (k, name))
                self.assertNotIn('frames per second', o.stand('inner', i, wahl, lage)[1])
            z = fenster.aufbauen(lage, dict(o.STANDARD, aspect=k))
            self.assertEqual(({p['label'] for p in z['profiles']}, {p['tested'] for p in z['profiles']}, z['profile']), ({'Not tested yet with '+o.FORMATE[k].name}, {False}, 'standard'))

    def test_redstone_in_den_anderen_formaten(self):
        """AMD Redstone geht auch dort: Der Wunsch gilt, die Bruecke bekommt den Ordner, und ob es die Groesse gibt, sagt der Plan auf diesem Mac. Kennt er sie nicht, gilt MetalFX, und
        der Grund steht dabei. Von selbst geht es nur in 16:10 an, und nur bei der Groesse, mit der es lief"""
        with tempfile.TemporaryDirectory() as d:
            ordner = redstone_ordner(Path(d))
            plan = ordner/'nur-lokal/redstone/plan.json'
            for k, a, i, konsole in itertools.product(('16x10', '21x9', '20x13'), o.AUSGABE, o.INNEN, 'xs'):
                lage = self.mac(ordner=ordner)
                wahl, saetze = o.angepasst(dict(o.STANDARD, aspect=k, console=konsole, output=a, inner=i, frame_generation='redstone'), lage)
                e = u.bauen(wahl, lage)[0]
                self.assertEqual((wahl['frame_generation'], [x for x in saetze if 'Frame' in x], e['WINMAC_REDSTONE_FG'], e['WINMAC_METALFX_FG'], e['WINMAC_PICTURE_ASPECT']), ('redstone', [], '1', '0', k))
                self.assertEqual((lage.redstone_empfohlen(wahl), umstieg.redstone_kommt(lage, dict(wahl, frame_generation='off'))),
                                 ((k, wahl['output'], wahl['inner']) == ('16x10', '1080p', '1280x720'), k == '16x10'))
            for kann in (True, False):          # kann das Programm es nicht, ist das Bild 16:9, und dann gilt, was dort gilt
                self.assertEqual(umstieg.redstone_kommt(self.mac(ordner=ordner, kann=kann), dict(o.STANDARD, aspect='21x9')), not kann)
            plan.write_text(json.dumps(dict(displays={'%dx%d' % p: {} for p in o.AUSGABE.values()})))         # der Plan einer Fassung, die nur 16:9 kannte
            lage = self.mac(ordner=ordner)
            for k, a, i, pixel, statt in (('16x10', '1080p', '1280x720', '1920 × 1200', 'on'), ('21x9', '4k', '960x544', '3440 × 1440', 'on'), ('21x9', '4k', '1472x828', '3840 × 1600', 'off')):
                z = fenster.aufbauen(lage, dict(o.STANDARD, aspect=k, output=a, inner=i, frame_generation='redstone'))
                [grund] = [w['blocked'] for x in z['options'] if x['id'] == 'frame_generation' for w in x['values'] if w['id'] == 'redstone']
                self.assertEqual((z['wish']['frame_generation'], z['choice']['frame_generation'], grund), ('redstone', statt, OHNE_GROESSE_REDSTONE % tuple(map(int, pixel.split(' × ')))))
            an = dict(WINMAC_REDSTONE_FG='1', WINMAC_METALFX_FG='0', WINMAC_REDSTONE_ROOT='/x', WINMAC_FSR4='412')
            e = dict(u.bauen(dict(o.STANDARD, aspect='16x10', frame_generation='on'), lage)[0], **an)           # und eine Groesse, die keiner anbietet, laesst die Pruefung vor dem Start nicht durch
            u.pruefen(e, 'series-x', 'redstone')
            for falsch in (dict(WINMAC_FSR4='0'), dict(WINMAC_REDSTONE_ROOT='')):
                with self.assertRaisesRegex(ValueError, 'AMD Redstone only goes with'):
                    u.pruefen(dict(e, **falsch), 'series-x', 'redstone')
        ohne = self.mac()          # fehlen nur seine Dateien, heisst der Knopf ueberall gleich
        with mock.patch.object(Lage, '_fsr4', return_value=('', False)):
            self.assertEqual([ohne.amd_knopf('frame_generation', dict(o.STANDARD, aspect=k)) for k in o.FORMATE], ['Get AMD Redstone']*4)
            ohne.orte.da = True
            self.assertEqual([ohne.amd_setup(dict(o.STANDARD, aspect=k)) for k in o.FORMATE], [dict(title='Get AMD Redstone', again=False)]*4)

    def test_gemessene_zeiten_nennen_ihre_groesse(self):
        """Auf M1 bis M4 sind die Zeiten der Zwischenbilder bei 1920 x 1080 gemessen. In einem anderen Format steht das dabei, auch wo die Ausgabe ebenfalls 1080p heisst"""
        lage = Lage(self.mac().orte, dict(geraet=dict(von_chip('M4 Max', 40, 128), gpu_kerne=40), optionen={}))
        for fg in ('on', 'redstone'):
            for k in o.FORMATE:
                satz = o.stand('frame_generation', fg, dict(o.STANDARD, aspect=k, frame_generation=fg), lage)[1]
                if 'measured' in satz:
                    self.assertEqual('at 1920 × 1080' in satz, k != '16x9', satz)
                self.assertNotRegex(satz, 'At .* Redstone takes about' if k != '16x9' else 'niemals')

    def test_im_reiter(self):
        """21:9 steht mit einem breiten Schirm da, sobald er angesteckt ist. Zieht ihn jemand ab, bleibt die Wahl, und der Satz darunter sagt, wie es dann aussieht"""
        lage, ohne = self.mac(), 'built-in 1512x982'
        def zeigt(schirme, **mehr):
            with mock.patch.dict(os.environ, {bildformat.SCHIRME: schirme}):
                [x] = [x for x in fenster.aufbauen(lage, dict(o.STANDARD, **mehr))['options'] if x['id'] == 'aspect']
            return x['card'], [w['name'] for w in x['values']], next(w['text'] for w in x['values'] if w['id'] == x['value']), x['badge']
        self.assertEqual(zeigt(ohne), ('picture', ['16:9', '16:10', 'Whole screen'], '', ''))
        self.assertEqual(zeigt(BREITE), ('picture', ['16:9', '16:10', '21:9', 'Whole screen'], '', ''))
        self.assertEqual(zeigt(ohne, aspect='16x10')[2:], ('', 'untested'))
        self.assertEqual(zeigt(BREITE, aspect='21x9')[1:], (['16:9', '16:10', '21:9', 'Whole screen'], '', 'untested'))
        self.assertEqual(zeigt(ohne, aspect='21x9')[1:3], (['16:9', '16:10', '21:9', 'Whole screen'], 'No wide screen is connected, so black bars stay.'))
        reihe = [x.id for x in o.OPTIONEN]
        self.assertEqual(reihe[reihe.index('aspect'):][:3], ['aspect', 'output', 'inner'])

    def test_im_terminal(self):
        """Dort nennt niemand die Schirme, und waehlen kann man jedes. Der Benchmark bleibt bei 16:9, damit sich seine Zahlen vergleichen lassen"""
        with tempfile.TemporaryDirectory() as d:
            (Path(d)/'nur-lokal').mkdir()
            (Path(d)/'nur-lokal/titel.toml').touch()
            lage = self.mac(ordner=d)
            for wort, k in (('21:9', '21x9'), ('16x10', '16x10'), ('16:9', '16x9')):
                args = starter.parser().parse_args(['start', '--aspect', wort])
                self.assertEqual([x['aspect'] for x in starter.wuenschen(args, lage)[:2]], [k]*2)
            with self.assertRaisesRegex(ValueError, 'Aspect ratio takes'):
                starter.wuenschen(starter.parser().parse_args(['start', '--aspect', '4:3']), lage)
            with self.assertRaisesRegex(ValueError, 'does not know this yet'):
                starter.wuenschen(starter.parser().parse_args(['start', '--aspect', '16:10']), self.mac(ordner=d, kann=False))
        self.assertEqual({benchmark.wunsch(art, dict(o.STANDARD, aspect='16x10'))['aspect'] for art in 'xs'}, {'16x9'})

    def test_nach_dem_spiel(self):
        """Das Protokoll wird mit den Groessen des Formats verglichen"""
        wahl = dict(o.STANDARD, aspect='16x10')
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)/'Spiel.log'
            for aus, innen, soll in (('1920x1200', '1280x800', (True, True, False)), ('1920x1080', '1280x720', (False, False, True))):
                p.write_text("resolution     on: the title's output is %s (WINMAC_OUTPUT, built in)\nwinmac_fsr4: first FSR 4 frame encoded in the frame %s -> %s\n" % (aus, innen, aus))
                ja, mehr = nachher.belege(p, wahl)
                self.assertEqual((ja['output'], ja['inner'], mehr['zu_klein']), soll)
        with mock.patch.object(wache, 'sagen') as sagt:
            lauf.abschluss(None, wahl, dict(wache=dict(bilder=9), protokoll=dict(zu_klein=True, innen=(1280, 720))))
        self.assertIn('Careful, the game rendered below 1280 × 800 (1280 × 720).', [x.args[0] for x in sagt.call_args_list])

    def test_namen_des_formats(self):
        """Auch oben im Fenster stehen seine Groessen. Und der Rat zu Apples Zwischenbildern sagt, wo seine Zahl gemessen ist"""
        lage, wahl = self.mac(), dict(o.STANDARD, aspect='21x9', output='4k')
        lage.orte.da = True
        lage.merker['groessen'] = 'Not with this program.'
        self.assertIn(', 4K, 1712 × 720, ', next(z for z in fenster.aufbauen(lage, wahl)['notes'] if z.startswith('Not everything you chose is possible here yet: ')))
        m4 = self.mac('M4 Max 48')
        with mock.patch.object(Lage, '_gemessen', return_value=('', '4.1')):
            self.assertEqual(['MetalFX takes 4.1 ms (measured%s)' % wo in o.stand('frame_generation', 'on', dict(o.STANDARD, aspect=k, frame_generation='on'), m4)[1]
                              for k, wo in zip(o.FORMATE, ('', ' at 1920 × 1080', ' at 1920 × 1080'))], [True]*3)


def texte(datei):
    """Alle Zeichenketten eines Python-Programms ausser den Beschreibungen seiner Funktionen."""
    baum = ast.parse(datei.read_text(encoding='utf-8'))
    beschreibung = {id(k.body[0].value) for k in ast.walk(baum) if isinstance(k, (ast.Module, ast.ClassDef, ast.FunctionDef)) and k.body
                    and isinstance(k.body[0], ast.Expr)}
    return [k.value for k in ast.walk(baum) if isinstance(k, ast.Constant) and isinstance(k.value, str) and id(k) not in beschreibung]


class Regeln(unittest.TestCase):
    def test_series_s_kann_dieselben_groessen(self):
        """Wer die Konsole wechselt, behaelt Ausgabe und innere Groesse, und keine ist bei der einen gesperrt und bei der anderen nicht."""
        wahl = dict(profile.anwenden('max', o.STANDARD), console='s')
        self.assertEqual((wahl['output'], wahl['inner'], o.angepasst(wahl, mac('M5 Max 64'))), ('1440p', '1472x828', (wahl, [])))
        for aus in o.AUSGABE:
            for name in ('output', 'inner'):
                x, s = (o.moeglich(name, dict(o.STANDARD, console=k, output=aus), mac()) for k in 'xs')
                self.assertEqual(x, s, (aus, name))
        self.assertEqual({(a, i) for a in o.AUSGABE for i in o.INNEN if not o.neue_groesse(dict(o.STANDARD, console='s', output=a, inner=i))}, {('1080p', '1280x720')})

    def test_was_der_chip_nicht_kann(self):
        for name, option, wert, satz in (('M2 Max 32', 'raytracing', 'on', 'Needs an M3 chip or newer.'),
                                         ('M5 16', 'console', 'x', 'Needs 24 GB of memory.')):
            self.assertEqual(o.sperre(option, wert, o.STANDARD, mac(name)), satz)
            self.assertNotEqual(o.angepasst(o.STANDARD, mac(name))[0][option], wert)
        for name in ('M5 Pro 24', 'M5 Max 64', 'M6 Max 64'):
            self.assertEqual(o.fehler(o.STANDARD, mac(name)), [])

    def test_fsr4_auf_jedem_chip(self):
        """Vor dem M3 ist es aus, bis es jemand einschaltet. Vor dem M5 steht dabei, wie viel laenger es dauert, soweit es gemessen ist"""
        an = dict(o.STANDARD, console='s', raytracing='off')
        for name in ('M1 16', 'M2 Max 32', 'M3 Pro 18', 'M4 16', 'M4 Max 48'):
            m = mac(name)
            self.assertEqual((o.sperre('fsr4', 'on', an, m), o.angepasst(an, m)[0]['fsr4']), ('', 'on'), name)
            self.assertEqual(o.stand('fsr4', 'on', an, m), (o.TESTED if m.familie == 1009 else o.UNTESTED, m.fsr4_laenger()), name)
            self.assertIn('takes the graphics chip longer: ', m.fsr4_laenger())
            self.assertEqual('(measured)' in m.fsr4_laenger(), name != 'M1 16', name)
            self.assertEqual(profile.anwenden(profile.fuer(m)[0], o.STANDARD)['fsr4'], 'on' if m.familie == 1009 else 'off', name)
        for name in ('M5 Pro 24', 'M5 Max 64', 'M6 Max 64'):
            self.assertEqual((mac(name).fsr4_laenger(), o.stand('fsr4', 'on', an, mac(name))[0]), ('', o.TESTED), name)

    def test_das_fenster_nennt_einen_grund_nur_einmal(self):
        """Neben der Option steht, was diesem Mac fehlt. Oben stehen nur noch die Namen und die Regeln, die man sonst nirgends sieht."""
        m1, m5 = mac('M1 16'), mac('M5 Max 64')
        z = fenster.aufbauen(m1, dict(o.STANDARD, console='x', fsr4='on', raytracing='on'))
        self.assertEqual(z['notes'][0], 'Not everything you chose is possible here yet: Series X, Ray tracing. The reason is next to each.')
        self.assertFalse([s for s in z['notes'][1:] if s.startswith(('Console', 'Ray tracing'))])
        werte_ = {(x['id'], w['id']): w for x in z['options'] for w in x['values']}
        for paar in (('console', 'x'), ('raytracing', 'on')):
            self.assertTrue(werte_[paar]['blocked'] and not werte_[paar]['rule'])
        z = fenster.aufbauen(m5, dict(o.STANDARD, output='4k', inner='1472x828', frame_generation='on'))
        self.assertTrue(z['notes'][0].startswith('Frame generation: Off. Not at 4K'), z['notes'])
        for klein in UEBER_1440P:                   # sie entstehen in 1440p, dort geht es
            wahl = dict(o.STANDARD, output='4k', inner=klein, frame_generation='on')
            self.assertEqual((o.angepasst(wahl, m5), u.bauen(wahl, m5)[0]['WINMAC_METALFX_FG']), ((wahl, []), '1'))

    def test_series_s_zeigt_dieselben_groessen(self):
        """Mit Series S ist bei Ausgabe und innerer Groesse dasselbe zu waehlen wie mit Series X, und kein Knopf verweist auf die andere. Ungefahren heisst auch so"""
        def optionen(**mehr):
            return {x['id']: x for x in fenster.aufbauen(mac(), dict(o.STANDARD, **mehr))['options']}
        for aus in o.AUSGABE:
            innen = o.VORGABE_INNEN[aus]
            x, s = (optionen(console=k, output=aus, inner=innen) for k in 'xs')
            self.assertEqual({z['instead'] for z in (*x.values(), *s.values())}, {None})
            for name in ('output', 'inner'):
                self.assertEqual(*([(w['id'], w['blocked']) for w in z[name]['values']] for z in (x, s)), (aus, name))
            self.assertEqual(o.stand('inner', innen, dict(o.STANDARD, console='s', output=aus, inner=innen))[0], o.TESTED if aus == '1080p' else o.UNTESTED, aus)

    def test_groessen_auf_einem_mac_der_nur_series_s_kann(self):
        """Unter 24 GB gilt sie statt Series X, mit 1080p. Wer dort eine Groesse waehlt, bekommt sie, und sie bleibt. 4K braucht dort auch mit ihr mehr Speicher"""
        lage, gross = mac('M4 16'), dict(o.STANDARD, output='1440p', inner='2560x1440')
        self.assertEqual({n: o.angepasst(gross, lage)[0][n] for n in ('console', 'output', 'inner')}, dict(console='s', output='1080p', inner='1280x720'))
        for klar, soll in ((dict(output='1440p'), ('s', '1440p', '1472x828')), (dict(inner='1920x1080'), ('s', '1080p', '1920x1080')), (dict(output='1440p', inner='1920x1080'), ('s', '1440p', '1920x1080')),
                           (dict(output='1080p'), ('s', '1080p', '1280x720'))):
            for vorher in (o.STANDARD, gross):
                wunsch = o.mitziehen(dict(vorher, **klar), klar, lage, vorher)
                wahl, saetze = o.angepasst(wunsch, lage)
                self.assertEqual((tuple(wunsch[n] for n in ('console', 'output', 'inner')), {n: wahl[n] for n in klar}, saetze), (soll, klar, []), (klar, vorher['output']))
        # Wer etwas anderes einstellt, dessen Wunsch bleibt fuer den Tag, an dem er einen groesseren Mac hat
        self.assertEqual(o.mitziehen(dict(gross, hud='off'), dict(hud='off'), lage, gross), dict(gross, hud='off'))
        self.assertEqual(o.mitziehen(dict(gross, output='1080p'), dict(output='1080p'), mac(), gross), dict(gross, output='1080p', inner='1280x720'))
        for name, soll in (('M4 16', 'Needs 24 GB of memory.'), ('M3 Pro 18', 'Needs 24 GB of memory.'), ('M5 Pro 24', '')):
            self.assertEqual({o.sperre('output', '4k', dict(o.STANDARD, console=k), mac(name)) for k in 'xs'}, {soll}, name)
        self.assertEqual([o.sperre('output', '1440p', dict(o.STANDARD, console='s'), mac(name)) for name in ('M4 16', 'M5 Pro 24')], ['', ''])

    def test_groesse_des_spiels_mit_series_s(self):
        """Mit ihr ist die Groesse, die das Spiel selbst nimmt, nicht dieselbe Frage wie mit Series X: Dort fehlt nur die Fahrt"""
        x, s = (o.stand('inner', 'game', dict(o.STANDARD, console=k, output='1440p', inner='game'))[1] for k in 'xs')
        self.assertTrue(x.startswith('Never run.') and s == 'Nobody has run 1440p rendered at the size the game picks yet.', (x, s))

    def test_ein_mac_der_nur_series_s_kann_beginnt_mit_deren_groesse(self):
        """Sonst liefe ein kleiner Mac von sich aus in einer Groesse, die ein Profil fuer Series X meint"""
        wahl, saetze = o.angepasst(dict(profile.anwenden('max', o.STANDARD), console='x'), mac('M1 16'))
        self.assertEqual((wahl['console'], wahl['output'], wahl['inner']), ('s', '1080p', '1280x720'))
        self.assertTrue(any(z.startswith('Console: Series S.') for z in saetze), saetze)

    def test_zwischenbilder(self):
        """In keinem Profil, und ohne die Dateien fuer Redstone von sich aus aus. An gehen sie nur, wo MetalFX sie anbietet und einer unserer Skalierer Tiefe und
        Bewegung bekommt. Sonst ist der Wert grau, mit dem Grund. Zu waehlen ist nur das Verfahren, was es sauberer macht, ist keine Option."""
        self.assertEqual((o.STANDARD['frame_generation'], [k for k, p in profile.PROFILE.items() if 'frame_generation' in p['settings']]), ('off', []))
        self.assertEqual([x.id for x in o.OPTIONEN if x.id.startswith('frame_generation')], ['frame_generation'])
        an, voll, allein = dict(o.STANDARD, frame_generation='on'), mac(), mac(privat=False)
        grund = lambda wahl, lage: o.sperre('frame_generation', 'on', wahl, lage)
        self.assertEqual([grund(dict(o.STANDARD, fsr4=x), voll) for x in ('on', 'off')], ['', ''])
        self.assertIn('needs the title notes', grund(o.STANDARD, allein))
        self.assertEqual(grund(dict(o.STANDARD, console='s', fsr4='off'), allein), '')
        gross = dict(o.STANDARD, output='1440p')
        self.assertEqual(grund(dict(gross, inner='1472x828'), voll), '')
        self.assertRegex(grund(dict(gross, inner='game'), voll), r'^Not with the size the game chooses\..* gets no motion')
        self.assertEqual([grund(dict(gross, inner=x), voll) for x in o.INNEN], ['']*len(o.INNEN))
        # Nur bei 4K und nur mit mehr als 1280x720 gibt es Apples nicht. Das sagen der Grund und der Text zur inneren Groesse, und AMDs gehen auch dort
        ohne = {(a, i) for a, i in itertools.product(o.AUSGABE, o.INNEN) if not o.sperre('inner', i, dict(o.STANDARD, output=a)) and grund(dict(o.STANDARD, output=a, inner=i), voll)}
        self.assertEqual(ohne, {('4k', i) for i in o.INNEN if i not in UEBER_1440P})
        self.assertEqual({o.sperre('frame_generation', 'redstone', dict(o.STANDARD, output=a, inner=i)) for a, i in ohne}, {''})
        self.assertTrue(all(grund(dict(o.STANDARD, output=a, inner=i), voll).startswith('Not at 4K with more than 1280 × 720: ') for a, i in ohne))
        self.assertIn('at 4K, frame generation by Apple MetalFX needs 1280 × 720 or less.', o.NACH_ID['inner'].text)
        for rate in ('40', '60', 'max'):
            self.assertEqual(grund(dict(o.STANDARD, frame_rate=rate), voll), '')        # seit die Bruecke Zwischenbilder weglaesst, fuer die kein Platz ist
            self.assertEqual(o.angepasst(dict(an, frame_rate=rate), voll)[0], dict(an, frame_rate=rate))
            self.assertEqual(o.stand('frame_generation', 'on', dict(an, frame_rate=rate), voll), (o.UNTESTED, 'It was only driven with a frame rate of 30.'))
        self.assertEqual(o.stand('frame_generation', 'on', an, voll), (o.TESTED, ''))
        self.assertIn('needs the title notes', grund(dict(gross, inner='game'), allein))        # der Weg, der hier wirklich hilft
        alt = mac(pruefung={'frame_generation': dict(geht='nein', grund='Needs macOS 26.')})
        self.assertEqual((grund(o.STANDARD, alt), o.angepasst(an, alt)[0]['frame_generation']), ('Needs macOS 26.', 'off'))
        self.assertIn(('Frame generation', 'Needs macOS 26.'), alt.fehlliste())
        for wahl, lage in ((an, voll), (o.STANDARD, voll), (an, alt), (dict(gross, inner='game', frame_generation='on'), voll)):
            z = {x['id']: x for x in fenster.aufbauen(lage, wahl)['options']}
            fg = z['frame_generation']
            self.assertEqual((fg['card'], fg['applies']), ('picture', True))
            self.assertEqual(fg['value'], 'on' if wahl is an and lage is voll else 'off')
            self.assertEqual(next(w for w in fg['values'] if w['id'] == 'on')['blocked'], grund(wahl, lage))
        self.assertNotRegex(o.NACH_ID['frame_generation'].text, r'(?i)double|twice|faster fps|more fps|boost')
        self.assertIn('the game gets no faster', o.NACH_ID['frame_generation'].text)
        # Gefahren ist es mit beiden, aber nur mit 30 Bildern je Sekunde.
        self.assertEqual([o.stand('frame_generation', 'on', dict(an, **x))[0] for x in ({}, dict(console='s'), dict(frame_rate='60'))], [o.TESTED, o.TESTED, o.UNTESTED])

    def redstone_mac(self, name='M5 Pro 24', dateien=True, **mehr):
        """Ein Mac mit dem privaten Ordner und, mit `dateien`, denen fuer AMDs Zwischenbilder"""
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        d = redstone_ordner(Path(t.name).resolve())
        if not dateien:
            shutil.rmtree(d/'nur-lokal/redstone')
        return mac(name, ordner=d, **mehr)

    def gelesen(self, lage, gemerkt=None):
        """Die Wahl, mit der Fenster und Terminal beginnen. `gemerkt`: was in auswahl.json steht, None = es gibt sie noch nicht"""
        datei = lage.orte.ordner/'auswahl.json'
        datei.unlink(missing_ok=True) if gemerkt is None else datei.write_text(json.dumps(gemerkt))
        return starter.auswahl_lesen(lage)

    def test_die_erste_wahl(self):
        """Solange nichts gespeichert ist, beginnt ein M5 oder neuer mit AMD Redstone, wenn die Dateien da sind und es mit seinem Profil geht. Alle anderen beginnen
        ohne Zwischenbilder. Gespeichert aendert sich nur ein "off" von frueher, und das einmal (RedstoneGehtAn). Der Benchmark bleibt ohne"""
        mit = {'M5 Pro 24'}             # die Max bekommen ein Profil mit 1440p und der einfache M5 eines mit 960x544: Dort geht Redstone, gespielt hat es so aber noch niemand
        for name, kennung in EMPFOHLEN.items():
            for dateien in (True, False):
                lage = self.redstone_mac(name, dateien)
                erste = self.gelesen(lage)
                self.assertEqual(erste, dict(profile.anwenden(kennung, o.STANDARD), frame_generation='redstone' if dateien and name in mit else 'off'), (name, dateien))
                self.assertEqual((profile.profil_von(erste), o.angepasst(erste, lage)[0]['frame_generation']), (kennung, erste['frame_generation']), name)
                self.assertEqual({benchmark.wunsch(art, erste)['frame_generation'] for art in benchmark.ART}, {'off'})
                aus = 'redstone' if dateien and lage.fuer_redstone else 'off'
                for art, soll in (('off', aus), ('on', 'on'), ('redstone', 'redstone')):
                    self.assertEqual(self.gelesen(lage, dict(o.STANDARD, frame_generation=art))['frame_generation'], soll, name)
                self.assertEqual(self.gelesen(lage, dict(console='s'))['frame_generation'], aus)       # auch eine Datei, in der es noch nicht steht
        # Geht FSR 4 auf diesem M5 nicht, wird es auch nicht die erste Wahl
        self.assertEqual(self.gelesen(self.redstone_mac(pruefung=dict(fsr4=dict(geht='nein', grund='x'))))['frame_generation'], 'off')

    def test_empfehlung_im_fenster(self):
        """Ein kurzer Satz im Text der Karte, auf einem M5 oder neuer und nur bei der Groesse, mit der Redstone gespielt wurde. Gesperrt wird dadurch nichts, und davor steht er nie"""
        def text(lage, **mehr):
            return next(x for x in fenster.aufbauen(lage, dict(o.STANDARD, **mehr))['options'] if x['id'] == 'frame_generation')['text']
        immer = o.NACH_ID['frame_generation'].text
        for name, (chip, familie, _, gb) in MACS.items():
            lage, wahl = self.redstone_mac(name), dict(console='x' if gb >= RAM_X else 's', raytracing='off')
            soll = immer+' Recommended for your %s: AMD Redstone.' % chip.replace('Apple ', '') if (familie or 0) >= M5 else immer
            self.assertEqual({text(lage, frame_generation=art, **wahl) for art in ('off', 'on')}, {soll}, name)
            # Ist es gewaehlt, steht noch da, wo es 3× und 4× gibt. Danach nicht mehr, und davor auch nicht
            self.assertEqual(text(lage, frame_generation='redstone', **wahl), soll+' The menu also has 3× and 4×.'*(soll != immer), name)
            self.assertEqual(text(self.redstone_mac(name, False), **wahl), immer, name)
        voll = self.redstone_mac()
        for anders in (dict(fsr4='off'), dict(output='1440p', inner='1472x828'), dict(output='4k', inner='1472x828'), dict(inner='1920x1080')):
            self.assertEqual(text(voll, **anders), immer, anders)
        self.assertEqual([voll.redstone_empfohlen(dict(o.STANDARD, version=x)) for x in ('hybrid', 'original')], [True, False])       # das Original hat keine

    def test_was_frueher_zu_waehlen_war(self):
        """Der Schalter fuer die Bewegungspflege ist weg, sie ist immer an. Wer ihn aus hatte, behaelt alles andere. Fuer ein altes Protokoll hat er weiter seinen Namen"""
        eigenes, voll = dict(o.STANDARD, console='s', draw_distance=0.6, log='on', frame_generation='on'), self.redstone_mac()
        alt = dict(eigenes, frame_generation_cleanup='off')
        self.assertEqual(self.gelesen(voll, alt), eigenes)
        with self.assertRaises(ValueError):
            o.fertig(dict(frame_generation_cleanup='on'))
        self.assertEqual((o.zeilen(alt)[-1], len(o.zeilen(dict(alt, kommt_erst_noch='on')))), (('FG motion clean-up', 'Off'), len(alt)-2-len(o.MAUS)))       # 16:9 und das Vielfache der Zwischenbilder stehen nicht da, und kein Regler der Maus, den niemand bewegt hat
        self.assertEqual([o.zeigen('version', x) for x in ('classic', 'x')], ['Classic', 'x'])

    def test_redstone_werte_und_schalter(self):
        """Drei Werte. Ein gemerktes "on" von frueher bleibt MetalFX. Jeder Wert stellt genau die Schalter, die mit der Bruecke ausgemacht sind, und nur wenn der Ordner da
        ist, gibt es die beiden von Redstone: Sonst ist die Umgebung Zeichen fuer Zeichen die von vorher"""
        self.assertEqual([(w.id, w.name) for w in o.NACH_ID['frame_generation'].werte], [('off', 'Off'), ('on', 'Apple MetalFX'), ('redstone', 'AMD Redstone')])
        self.assertEqual([o.gemerkt({'frame_generation': x}) for x in ('on', 'off', 'an')], [dict(frame_generation='on'), dict(frame_generation='off'), dict(frame_generation='on')])
        voll, leer = self.redstone_mac(), self.redstone_mac(dateien=False)
        ort = str(voll.orte.ordner/'nur-lokal/redstone')
        for konsole in 'xs':
            for art, metalfx, redstone in (('off', '0', '0'), ('on', '1', '0'), ('redstone', '0', '1')):
                wahl = dict(o.STANDARD, console=konsole, frame_generation=art)
                self.assertEqual(o.angepasst(wahl, voll), (wahl, []))
                e = u.bauen(wahl, voll)[0]
                self.assertEqual({n: w for n, w in e.items() if ('_FG' in n or 'REDSTONE' in n) and n != 'WINMAC_HDR_FG'},
                                 dict(WINMAC_METALFX_FG=metalfx, WINMAC_METALFX_FG_EXPLICIT='1', WINMAC_METALFX_FG_CLEAN='1', WINMAC_METALFX_FG_CLEAN_EXPLICIT='1',
                                      WINMAC_REDSTONE_FG=redstone, WINMAC_REDSTONE_ROOT=ort, **{'WINMAC_REDSTONE_NEURAL': '1', 'WINMAC_FG_LATE': '1'} if redstone == '1' else {}), art)
                if redstone == '1':
                    with self.assertRaises(ValueError):
                        u.bauen(wahl, leer)
                    continue
                ohne = u.bauen(wahl, leer)[0]
                ort_weg = lambda e: {n: w.replace('\\', '/').replace(str(voll.orte.ordner), 'X').replace(str(leer.orte.ordner), 'X') for n, w in e.items()}
                self.assertEqual({n: w for n, w in ort_weg(e).items() if ort_weg(ohne).get(n) != w}, {'WINMAC_REDSTONE_FG': '0', 'WINMAC_REDSTONE_ROOT': 'X/nur-lokal/redstone'})
                self.assertFalse(set(ohne)-set(e))

    def test_redstone_auf_der_neural_engine(self):
        """"Redstone on the Neural Engine (experimental)" ist ab dem M3 von sich aus an, davor gibt es das nicht, und im Benchmark ist es nie an. Zu sehen ist es nur mit AMD Redstone und nur, wo die Bruecke es kann. An aendert
        genau einen Schalter, und auch den nur, solange AMD Redstone gewaehlt ist: Sonst geht in der Bruecke alles seinen gewohnten Weg. "as-before" nimmt es mit Redstone zusammen weg"""
        titel = 'Redstone on the Neural Engine (experimental)'
        self.assertEqual((o.STANDARD['redstone_neural'], benchmark.FEST['redstone_neural'], o.NACH_ID['redstone_neural'].titel), ('on', 'off', titel))
        self.assertFalse([k for k, p in profile.PROFILE.items() if 'redstone_neural' in p['settings']])
        for name in ('M1 16', 'M3 Pro 18', 'M4 Max 48', 'M5 Pro 24', 'M6 Max 64'):
            for dateien, art in itertools.product((True, False), ('off', 'on', 'redstone')):
                lage = self.redstone_mac(name, dateien)
                wahl, saetze = o.angepasst(dict(o.STANDARD, console='s', frame_generation=art), lage)
                da, kann = wahl['frame_generation'] == 'redstone', name[1] not in '12'
                self.assertEqual((da, o.gibt_es('redstone_neural', lage.familie), lage.bietet('redstone_neural', wahl)), (dateien and art == 'redstone', kann, kann))
                self.assertFalse([s for s in saetze if titel in s] or [s for s in o.fehler(wahl, lage) if titel in s], (name, saetze))      # auf einem M1 hat das niemand gewaehlt, also sagt auch niemand, dass es nicht geht
                aus, an = (u.bauen(dict(wahl, redstone_neural=x), lage)[0] for x in ('off', 'on'))
                self.assertEqual({n: (aus.get(n), an.get(n)) for n in {*aus, *an} if aus.get(n) != an.get(n)}, {'WINMAC_REDSTONE_NEURAL': (None, '1')} if da and kann else {}, (name, dateien, art))
                gezeigt = [(x['value'], x['applies'], x['title'], [w['blocked'] for w in x['values']]) for x in fenster.aufbauen(lage, wahl)['options'] if x['id'] == 'redstone_neural']
                self.assertEqual(gezeigt, [('on', da, titel, ['', ''])]*kann, (name, dateien, art))
        lage, an = self.redstone_mac('M4 Max 48'), dict(o.STANDARD, console='s', frame_generation='redstone', redstone_neural='on')
        self.assertEqual([o.experimente(w) for w in (an, dict(an, frame_generation='on'), dict(an, redstone_neural='off'))], [', %s on' % titel, '', ''])
        self.assertEqual(o.stand('redstone_neural', 'on', an, lage)[0], o.UNTESTED)
        u.versuch_merken('as-before', lage.orte)
        self.assertNotIn('WINMAC_REDSTONE_NEURAL', u.bauen(an, lage)[0])
        # "trial neural" ist dasselbe fuer das Terminal: nur mit AMD Redstone, und wo die Option schon an ist, aendert es nichts
        u.versuch_merken('neural', lage.orte)
        for art, option, geht, steht in (('redstone', 'off', True, True), ('redstone', 'on', False, True), ('on', 'off', False, False), ('off', 'on', False, False)):
            e, a = u.bauen(dict(an, frame_generation=art, redstone_neural=option), lage)
            self.assertEqual((a['versuch'], e.get('WINMAC_REDSTONE_NEURAL')), ('neural'*geht, '1' if steht else None), (art, option))
            self.assertIn('its two networks run on the Neural Engine' if geht else 'it changes nothing unless "Frame generation" is "AMD Redstone" and that option is off.', u.versuch_satz(lage, a))
        u.versuch_datei(lage.orte).unlink()
        # Eine Bruecke, die es nicht kann, etwa nach "Go back to previous version": Dann steht es nirgends, und weil es von sich aus an ist, haelt es niemanden auf und aendert keine Einstellung
        with tempfile.TemporaryDirectory() as d:
            so = Path(d)/'aarch64-unix/winmac_metal.so'
            so.parent.mkdir()
            for text, bibliothek, soll in ((b'..', True, AELTER), (b'WINMAC_REDSTONE_NEURAL', False, AELTER), (b'WINMAC_REDSTONE_NEURAL', True, '')):
                so.write_bytes(text)
                so.with_name('redstone-engine.dylib').touch() if bibliothek else so.with_name('redstone-engine.dylib').unlink(missing_ok=True)
                f = Fassung(dict(bruecke=d))
                self.assertEqual(f.ohne_neural(), soll, (text, bibliothek))
                lage = self.redstone_mac('M4 Max 48')
                lage.merker['ohne_neural'] = f.ohne_neural()
                (Path(d)/'winmac.exe').touch()
                neu = Lage(Orte(dict(hybrid=dict(exe=d+'/winmac.exe', bruecke=d)), lage.orte.ordner), dict(geraet=lage.geraet, optionen={}))
                self.assertEqual(u.versuch_geht_nicht('neural', neu), ', the version in use cannot do it on this Mac'*bool(soll))
                self.assertEqual((lage.bietet('redstone_neural', an), u.bauen(an, lage)[0].get('WINMAC_REDSTONE_NEURAL')), (not soll, None if soll else '1'))
                self.assertEqual([o.sperre('redstone_neural', x, an, y) for x in ('on', 'off') for y in (lage, neu)], ['']*4)
                self.assertEqual(o.angepasst(an, lage), (an, []))
        self.assertEqual(Fassung({}).ohne_neural(), '')

    def test_das_fenster_wird_erst_gefragt_wenn_es_etwas_zu_zeigen_gibt(self):
        """Mit AMD Redstone auf jedem Chip und bei jeder Groesse, auch bei 2×, ob die Neural Engine die Bilder macht oder die Karte. Sonst steht der Schalter nirgends. "trial old-pacing" nimmt es zurueck, und mit
        einer Bruecke von frueher bleibt es, wie es dort war"""
        for name, art, mal, neural in itertools.product(('M1 16', 'M4 Max 48', 'M5 Pro 24', 'M6 Max 64'), ('off', 'on', 'redstone'), '24', ('on', 'off')):
            lage = self.redstone_mac(name)
            wahl = dict(o.STANDARD, console='s', raytracing='off', frame_generation=art, frame_multiplier=mal, redstone_neural=neural)
            self.assertEqual(u.bauen(wahl, lage)[0].get('WINMAC_FG_LATE'), '1' if art == 'redstone' else None, (name, art, mal))
            u.versuch_merken('old-pacing', lage.orte)
            e, a = u.bauen(wahl, lage)
            self.assertEqual((a['versuch'], e.get('WINMAC_FG_LATE'), e.get('WINMAC_FG_PICTURES')), ('old-pacing', '0', None) if art == 'redstone' else ('', None, None), (name, art, mal))
            self.assertIn('against controls that feel slower with AMD Redstone: '+('with AMD Redstone as frame' if art == 'redstone' else 'it changes nothing unless "Frame generation" is "AMD Redstone".'), u.versuch_satz(lage, a))
        with tempfile.TemporaryDirectory() as d:
            so = Path(d)/'aarch64-unix/winmac_metal.so'
            so.parent.mkdir()
            (Path(d)/'winmac.exe').touch()
            for text, soll in ((b'WINMAC_REDSTONE_FG', AELTER), (b'WINMAC_FG_LATE WINMAC_FG_PICTURES', '')):
                so.write_bytes(text)
                self.assertEqual(Fassung(dict(bruecke=d)).ohne_spaet(), soll)
                lage = self.redstone_mac()
                lage.merker.update(ohne_spaet=soll, ohne_vielfaches=soll)
                e = u.bauen(dict(o.STANDARD, frame_generation='redstone', frame_multiplier='4'), lage)[0]
                self.assertEqual((e.get('WINMAC_FG_LATE'), e.get('WINMAC_FG_PICTURES')), (None, None) if soll else ('1', '4'))
                neu = Lage(Orte(dict(hybrid=dict(exe=d+'/winmac.exe', bruecke=d)), lage.orte.ordner), dict(geraet=lage.geraet, optionen={}))
                self.assertEqual(u.versuch_geht_nicht('old-pacing', neu), ', the version in use cannot do it on this Mac'*bool(soll))
        self.assertEqual(Fassung({}).ohne_spaet(), '')

    def test_drei_und_vier_bilder_je_echtem(self):
        """"Frame multiplier": von sich aus 2×, und dann ist die Umgebung Zeichen fuer Zeichen die ohne diese Option. 3× und 4× stellen genau einen Schalter dazu, und nur mit AMD Redstone. Sonst ist nichts davon
        zu sehen. Kein Profil und kein Benchmark stellt es um"""
        x = o.NACH_ID['frame_multiplier']
        self.assertEqual((o.STANDARD['frame_multiplier'], benchmark.FEST['frame_multiplier'], [(w.id, w.name) for w in x.werte]), ('2', '2', [('2', '2×'), ('3', '3×'), ('4', '4×')]))
        self.assertFalse([k for k, p in profile.PROFILE.items() if 'frame_multiplier' in p['settings']])
        self.assertEqual([o.wert_lesen('frame_multiplier', w) for w in ('3', '3x', '4×')], ['3', '3', '4'])
        for name, art, mal in itertools.product(('M1 16', 'M4 Max 48', 'M5 Pro 24', 'M6 Max 64'), ('off', 'on', 'redstone'), '234'):
            lage = self.redstone_mac(name)
            wahl = dict(o.STANDARD, console='s', raytracing='off', frame_generation=art, frame_multiplier=mal)
            self.assertEqual(o.angepasst(wahl, lage), (wahl, []), (name, art, mal))
            ohne, mit = (u.bauen(w, lage)[0] for w in ({n: w for n, w in wahl.items() if n != 'frame_multiplier'}, wahl))
            self.assertNotIn('WINMAC_FG_PICTURES', ohne)
            self.assertEqual(mit, dict(ohne, **(dict(WINMAC_FG_PICTURES=mal) if (art, mal > '2') == ('redstone', True) else {})), (name, art, mal))
            self.assertEqual([(z['value'], z['applies']) for z in fenster.aufbauen(lage, wahl)['options'] if z['id'] == 'frame_multiplier'], [(mal, art == 'redstone')])
        self.assertEqual(self.gelesen(lage, dict(frame_generation='redstone', console='s')), dict(o.STANDARD, frame_generation='redstone', console='s'))          # gespeichert, bevor es die Option gab

    def test_so_steht_das_vielfache_da(self):
        """Im Fenster, im Terminal und im Protokoll steht es bei AMD Redstone. Dort sagen auch die Saetze, dass es mehr als eines ist, und wie viele der Bilder dann echt sind"""
        lage = self.redstone_mac()
        amd = {mal: dict(o.STANDARD, frame_generation='redstone', frame_multiplier=mal) for mal in '234'}
        self.assertEqual([o.zeigen('frame_generation', 'redstone', w) for w in (*amd.values(), dict(amd['4'], frame_generation='on'), None)],
                         ['AMD Redstone', 'AMD Redstone 3×', 'AMD Redstone 4×', 'AMD Redstone', 'AMD Redstone'])
        self.assertEqual([[z for z in o.zeilen(w) if 'AMD' in z[1] or 'multiplier' in z[0]] for w in amd.values()], [[('Frame generation', 'AMD Redstone'+m)] for m in ('', ' 3×', ' 4×')])
        self.assertEqual([o.experimente(dict(w, redstone_neural='off')) for w in (*amd.values(), dict(amd['4'], frame_generation='on'), {})], ['', ', Frame multiplier 3×', ', Frame multiplier 4×', '', ''])
        fg, grenze = o.NACH_ID['frame_generation'], o.NACH_ID['frame_rate_shown']
        self.assertEqual([o.text(fg, w).partition(' between')[0] for w in amd.values()], ['Adds a picture', 'Adds up to two pictures', 'Adds up to three pictures'])
        self.assertEqual([re.search('together. (.+?[.]) The', o.text(grenze, w))[1] for w in (*amd.values(), dict(amd['4'], frame_generation='on'))],
                         ['Half of them are real.', 'At most half of them are real, and often only a third.', 'At most half of them are real, and often only a quarter.', 'Half of them are real.'])
        self.assertEqual([o.sperre('frame_rate_shown', '120', w) for w in amd.values()], ['A frame rate of 30 gives 60 at most.', 'A frame rate of 30 gives 90 at most.', ''])
        self.assertTrue(o.stand('frame_rate_shown', '80', amd['3'], lage)[1].startswith('Up to 40 of them are real.'))
        self.assertEqual([o.stand('frame_multiplier', mal, w, lage)[0] for mal, w in amd.items()], [o.TESTED, o.UNTESTED, o.UNTESTED])
        self.assertEqual([o.stand('frame_generation', 'redstone', w, lage) for w in amd.values()], [(o.TESTED, ''), *((o.UNTESTED, '%s× ran for a few minutes only so far.' % m) for m in '34')])
        for name in ('M1 16', 'M4 Max 48'):        # hier steht schon der Rat, dass es ohne schneller ist, und fuer mehr ist in einem kleinen Fenster kein Platz
            vor_m5 = self.redstone_mac(name)
            texte = [z['text']+z['remark'] for w in amd.values() for z in fenster.aufbauen(vor_m5, dict(w, console='s'))['options'] if z['id'] == 'frame_generation']
            self.assertEqual(['The menu also' in t or 'ran for a few minutes' in t for t in texte], [False]*3)
        self.assertIn('3× and 4× ran for a few minutes only so far.', o.NACH_ID['frame_multiplier'].text)
        zeigt = {mal: next(z for z in fenster.aufbauen(lage, w)['options'] if z['id'] == 'frame_generation') for mal, w in amd.items()}
        self.assertEqual([('The menu also has 3× and 4×.' in z['text'], z['shown'], z['values'][2]['name']) for z in zeigt.values()],
                         [(True, 'AMD Redstone', 'AMD Redstone'), (False, 'AMD Redstone 3×', 'AMD Redstone'), (False, 'AMD Redstone 4×', 'AMD Redstone')])       # neben dem Titel ist kein Platz fuer mehr

    def test_ein_versuch_geht_dem_vielfachen_vor(self):
        """Mit "old-pacing" passt nur eines je echtem ins Fenster, gleich was gewaehlt ist, und die Sitzung sagt auch das. Und wer den Schalter von Hand abstellt, liest dort nicht 4×"""
        lage = self.redstone_mac('M4 Max 48')
        for versuch, option in itertools.product(('old-pacing', 'wait'), '234'):
            u.versuch_merken(versuch, lage.orte)
            wahl = dict(o.STANDARD, console='s', frame_generation='redstone', frame_multiplier=option)
            bilder = option if versuch == 'wait' and option > '2' else None
            e, a = u.bauen(wahl, lage)
            self.assertEqual((e.get('WINMAC_FG_PICTURES'), e.get('WINMAC_FG_LATE'), u.mehrfach(e)), (bilder, str(int(versuch == 'wait')), bilder or '2'), (versuch, option))
            self.assertEqual(u.mehrfach(u.bauen(wahl, lage, None, dict(WINMAC_FG_LATE='0'))[0]), '2')
            if versuch != 'wait':
                self.assertEqual(a['versuch'], versuch)
        # Mit --set kann der erste Schalter auch auf 0 stehen. Dann macht die Bruecke nur eines je echtem, und das sagt auch die Sitzung. Und ein Log von einer spaeteren Fassung kennt vielleicht noch mehr
        self.assertEqual([u.mehrfach(dict(WINMAC_FG_LATE=a, WINMAC_FG_PICTURES=b)) for a, b in ('13', '24', '04', '12', '19')]+[u.mehrfach(dict(WINMAC_FG_PICTURES='3'))], ['3', '4', '2', '2', '2', '2'])
        self.assertEqual([o.vielfaches(dict(frame_generation='redstone', frame_multiplier=w)) for w in ('2', '3', '4', '6', 'auto', None)], [2, 3, 4, 2, 2, 2])

    def test_eine_bruecke_ohne_vielfaches(self):
        """Nach "Go back to previous version": Es bleibt bei 2×, die Option ist nicht mehr zu sehen, ein Satz sagt warum, und was gewaehlt war, bleibt gespeichert. Wer es dort verlangt, bekommt den Grund"""
        with tempfile.TemporaryDirectory() as d:
            so = Path(d)/'aarch64-unix/winmac_metal.so'
            so.parent.mkdir()
            for text, soll in ((b'WINMAC_FG_LATE', AELTER), (b'WINMAC_FG_PICTURES', '')):
                so.write_bytes(text)
                self.assertEqual(Fassung(dict(bruecke=d)).ohne_vielfaches(), soll)
                lage, wahl = self.redstone_mac(), dict(o.STANDARD, frame_generation='redstone', frame_multiplier='3')
                lage.merker['ohne_vielfaches'] = soll
                self.assertEqual((lage.bietet('frame_multiplier', wahl), u.bauen(wahl, lage)[0].get('WINMAC_FG_PICTURES')), (not soll, None if soll else '3'))
                lage.orte.da = True
                with mock.patch.object(Lage, '_von_den_teilen', lambda self, n, w, wahl, echt=Lage._von_den_teilen: echt(self, n, w, wahl) if n == 'frame_multiplier' else ''):
                    self.assertEqual(o.angepasst(wahl, lage), (dict(wahl, frame_multiplier='2'), ['Frame multiplier: 2×. '+soll]) if soll else (wahl, []))
                    self.assertEqual(o.sperre('frame_multiplier', '3', wahl, lage), soll)
                    self.assertEqual(o.angepasst(dict(wahl, frame_generation='on'), lage)[1], [])          # ohne AMD Redstone sagt niemand etwas davon
                    # Auch im Fenster steht der Satz ganz da. "The reason is next to each" waere falsch: Die Option ist dort dann nicht zu sehen
                    self.assertEqual([s for s in fenster.aufbauen(lage, wahl)['notes'] if 'multiplier' in s or 'next to each' in s], ['Frame multiplier: 2×. '+soll]*bool(soll))
        self.assertEqual(Fassung({}).ohne_vielfaches(), '')

    def von_hand(self, d, exe=b'', so=b''):
        """Ein M5 Pro mit einem Programm und einer Bruecke, in denen genau diese Texte stehen"""
        lage = mac(ordner=d)
        f = lage.orte.hybrid = Fassung(dict(exe=d+'/probe.exe', bruecke=d+'/bruecke'))
        f.so.parent.mkdir(parents=True, exist_ok=True)
        f.exe.write_bytes(exe)
        f.so.write_bytes(so)
        return lage

    def test_schalter_von_hand(self):
        """--set: Was erlaubt ist, kommt genau so in die Umgebung und sonst nichts. Was nicht geht, sagt ein Satz. Der Schalter aus docs/tuning.md geht, im Programm wie in der Bruecke"""
        diag, wahl = 'WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG', dict(o.STANDARD, raytracing='on')
        text = (HIER.parents[2]/'docs/tuning.md').read_text(encoding='utf-8')
        self.assertIn('./Start.command start --set %s\n' % gesetzt.BEISPIEL, text)
        self.assertEqual(gesetzt.BEISPIEL, diag+'=1')
        self.assertIn('"%s"' % diag, (HIER.parents[2]/'crates/winmac-gpu/src/mac_switches.rs').read_text(encoding='utf-8'))
        with tempfile.TemporaryDirectory() as d:
            for exe, so in ((diag.encode()+b'WINMAC_X', b''), (b'', diag.encode()+b'\0')):
                lage = self.von_hand(d, exe, so)
                ohne, mit = u.bauen(wahl, lage)[0], u.bauen(wahl, lage, gesetzt=gesetzt.lesen([gesetzt.BEISPIEL], lage, wahl))
                self.assertEqual((mit[0], mit[1]['gesetzt']), (dict(ohne, **{diag: '1'}), {diag: '1'}))
            alle = 'WINMAC_M4_WAKE', 'WINMAC_TIME_STEP_MAX', 'WINMAC_LOG', 'WINMAC_FG_LATE', 'WINMAC_FG_PICTURES', 'WINMAC_M4_TRIAL'
            # So steht es in winmac.exe: ohne Luecke zum naechsten Text
            lage = self.von_hand(d, b'WINMAC_TIME_STEP_MAX9time stWINMAC_M4_WAKEWINMAC_LOGId\0\0WINMAC_SHADER_OPT WINMAC_M4_TRIAL_OUT\0WINMAC_M4_TRIAL\0'+b'\0'.join(n.encode() for n in sorted(
                {*u.SCHUTZ, *u.WEITER, *u.VERLANGT, 'WINMAC_LOG_FILE', 'WINMAC_M4_DUMP_DIR', 'WINMAC_METAL_FRAME_SHOTS', 'WINMAC_SAVE_OP', 'WINMAC_KEYS', 'WINMAC_M4_ERHOLUNG_TEST', 'WINMAC_WARM_LIST'})),
                b'WINMAC_FG_LATE\0WINMAC_FG_PICTURES\0')
            self.assertEqual(gesetzt.lesen([n+'=1=2 a:b' for n in alle], lage, wahl), dict.fromkeys(alle, '1=2 a:b'))
            self.assertEqual((gesetzt.lesen(None, lage, wahl), gesetzt.lesen(['WINMAC_LOG='], lage, wahl), gesetzt.satz({}), gesetzt.text(None)), ({}, {'WINMAC_LOG': ''}, '', ''))
            for worte, soll in ((['WINMAC_LOG'], 'takes NAME=VALUE'), (['winmac_log=1'], 'takes NAME=VALUE'), (['PATH=1'], 'takes NAME=VALUE'), (['WINMAC_LOG =1'], 'takes NAME=VALUE'),
                                (['DYLD_INSERT_LIBRARIES=x'], 'takes NAME=VALUE'), (['WINMAC_LOG=1', 'WINMAC_LOG=2'], 'WINMAC_LOG is there twice'),
                                *((['WINMAC_LOG='+w], 'in one line of at most 200') for w in ('x'*201, 'a\nb', 'a\0', '\x1b[1m', '\udcff')),
                                *(([n+'=1'], 'hang protection') for n in {**u.SCHUTZ, **u.WEITER}), *(([n+'=1'], 'follows from your settings') for n in sorted(u.VERLANGT)),
                                *(([n+'=x'], 'file or a folder') for n in ('WINMAC_LOG_FILE', 'WINMAC_M4_DUMP_DIR', 'WINMAC_METAL_FRAME_SHOTS', 'WINMAC_CACHE_DIR', 'WINMAC_TITLE_PROFILE')),
                                (['WINMAC_LOG=/tmp/x'], 'file or a folder'), (['WINMAC_LOG=Z:\\x'], 'file or a folder'),
                                *(([n+'=1'], 'for tests and other tools') for n in ('WINMAC_SAVE_OP', 'WINMAC_KEYS', 'WINMAC_M4_ERHOLUNG_TEST', 'WINMAC_WARM_METAL', 'WINMAC_OFFSCREEN_X')),
                                (['WINMAC_FG_LAT=1'], 'does not know WINMAC_FG_LAT.'), (['WINMAC_M4_WAK=1'], 'does not know'), (['WINMAC_ANTI_LAG=1'], 'does not know'),
                                (['WINMAC_SHADER_OPT=1'], 'may change how shaders are made'), (['WINMAC_M4_WAKE=0', 'WINMAC_SHADER_OPT=1'], 'may change how shaders are made')):
                with self.assertRaises(ValueError, msg=worte) as e:
                    gesetzt.lesen(worte, lage, wahl)
                self.assertIn(soll, str(e.exception), worte)
            with self.assertRaisesRegex(ValueError, 'only works with HybridMac'):
                gesetzt.lesen(['WINMAC_LOG=x'], lage, dict(wahl, version='original'))
            lage.orte.hybrid = Fassung({})
            with self.assertRaisesRegex(ValueError, 'not built on this Mac yet'):
                gesetzt.lesen(['WINMAC_LOG=x'], lage, wahl)
        # Nichts, was die letzte Pruefung ansieht, laesst sich von Hand stellen, und keiner der Orte, die der Starter eintraegt
        quelle = (HIER.parent/'kern/umgebung.py').read_text(encoding='utf-8')
        self.assertEqual({*re.findall(r"e(?:\.get\(|\[)'(WINMAC_\w+)'", re.search(r'(?ms)^def pruefen\(.*?^def ', quelle)[0])} | {'WINMAC_HDR'}, u.VERLANGT)
        e = u.bauen(dict(wahl, frame_generation='redstone'), self.redstone_mac(), Path('/nirgends'))[0]
        orte = {n for n, w in e.items() if n.startswith('WINMAC_') and (w.startswith('/') or w[1:3] == ':\\')}
        self.assertGreater(len(orte), 4)
        self.assertEqual({n for n in orte if not gesetzt.ORTE.fullmatch(n) and n not in u.VERLANGT}, set())

    def test_schalter_von_hand_am_terminal(self):
        """check und show sagen, was gesetzt ist, und merken sich nichts. Beim Benchmark geht es nicht, und "env" kennt es nicht: Damit fragt die Werkstatt"""
        with tempfile.TemporaryDirectory() as d:
            lage = self.von_hand(d, b'WINMAC_M4_WAKE\0WINMAC_M4_TURNS\0')

            def ruf(*worte):
                aus, fehler = io.StringIO(), io.StringIO()
                with mock.patch.object(starter.Lage, 'lesen', lambda *a, **k: lage), contextlib.redirect_stdout(aus), contextlib.redirect_stderr(fehler):
                    try:
                        code = starter.main(['--pfade', d+'/pfade.json', *worte])
                    except (ValueError, SystemExit) as e:
                        code = str(e)
                return code, aus.getvalue()+fehler.getvalue()
            zwei = '--set', 'WINMAC_M4_WAKE=0', '--set', 'WINMAC_M4_TURNS=0'
            satz = 'Set by hand, for this one time only: WINMAC_M4_WAKE=0, WINMAC_M4_TURNS=0.'
            self.assertIn('\n'+satz+'\n', ruf('show', *zwei)[1])
            self.assertNotIn('by hand', ruf('show')[1])
            z = json.loads(ruf('check', '--json', *zwei)[1])
            self.assertEqual(([z['env'][n] for n in ('WINMAC_M4_WAKE', 'WINMAC_M4_TURNS')], z['details']['gesetzt'], satz in z['notes']), (['0', '0'], dict(WINMAC_M4_WAKE='0', WINMAC_M4_TURNS='0'), True))
            self.assertNotEqual(json.loads(ruf('check', '--json')[1])['env']['WINMAC_M4_WAKE'], '0')
            self.assertIn('--set does not go with it', ruf('start', '--benchmark', 's', *zwei)[0])
            self.assertIn('unrecognized arguments', ruf('env', *zwei)[1])
            for tun in ('show', 'check', 'start'):
                self.assertIn('does not know WINMAC_M4_WAK.', ruf(tun, '--traffic', '0.5', '--set', 'WINMAC_M4_WAK=0')[0], tun)
            self.assertFalse(list(Path(d).glob('**/auswahl.json')))

    def test_ob_die_netze_hier_geprobt_sind(self):
        """Der Ordner fuer die Neural Engine zaehlt nur mit einer Probe auf genau diesem Chip und diesem macOS, und nur, wenn Setups Schreiber ihn noch erkennt. Alles andere heisst "offen": Dann macht
        Setup ihn vor dem Start neu"""
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            marke, schreiber = d/'neural/1920x1080/redstone.json', d/'neural.py'
            marke.parent.mkdir(parents=True)
            schreiber.write_text('import sys; from pathlib import Path; o = Path(sys.argv[2]); sys.exit(sys.argv[1] != "--check" or sys.argv[3] != "1920x1080" or int((o/"stand").read_text()))')
            (d/'stand').write_text('0')
            gut = dict(ok=True, chip='Apple M4', build='26C1')
            with mock.patch.object(orte_modul, 'NEURAL', schreiber):
                for probe, chip, build, soll in ((gut, 'Apple M4', '26C1', ('gut', '')), (gut, 'Apple M4', '26C2', ('offen', '')), (gut, 'Apple M4 Pro', '26C1', ('offen', '')), (gut, 'Apple M4', None, ('offen', '')),
                                                 (dict(gut, build=None), 'Apple M4', None, ('offen', '')), (dict(gut, ok=False, why='too far off'), 'Apple M4', '26C1', ('nein', 'too far off')),
                                                 (dict(gut, ok='ja'), 'Apple M4', '26C1', ('nein', 'the test did not go well')), (None, 'Apple M4', '26C1', ('offen', '')), ([], 'Apple M4', '26C1', ('offen', ''))):
                    marke.write_text(json.dumps(dict(tested=probe)))
                    self.assertEqual(orte_modul.neural_stand(d, '1920x1080', chip, build), soll, (probe, chip, build))
                marke.write_text(json.dumps(dict(tested=gut)))
                (d/'stand').write_text('3')             # von einer anderen Fassung geschrieben, oder veraendert
                self.assertEqual(orte_modul.neural_stand(d, '1920x1080', 'Apple M4', '26C1'), ('offen', ''))
                self.assertEqual(orte_modul.neural_stand(d, '2560x1440', 'Apple M4', '26C1'), ('offen', ''))
        self.assertTrue(orte_modul.NEURAL.is_file())

    def test_redstone_ordner(self):
        """Der Ordner zaehlt nur ganz, mit der Probe auf der Karte und von dieser Fassung gemacht. Sonst steht der Weg dabei: Setup, mit dem Namen seines Knopfs"""
        voll = self.redstone_mac()
        d, marke = voll.orte.ordner/'nur-lokal/redstone', json.loads((voll.orte.ordner/'nur-lokal/redstone/redstone.json').read_text())

        def grund(fassung=None, **anders):
            (d/'redstone.json').write_text(json.dumps(dict(marke, **anders)))
            with mock.patch('kern.orte.umwandler_fassung', return_value=fassung):
                lage = Lage(voll.orte, dict(geraet=voll.geraet, optionen={}))
                satz = o.sperre('frame_generation', 'redstone', o.STANDARD, lage)
                self.assertEqual(lage.redstone, None if satz else d)
            return satz
        self.assertEqual([grund(), grund(marke['made_by']), grund(tested=dict(ms=1))], ['']*3)      # ohne den Umwandler gibt es nichts zu vergleichen
        self.assertEqual([grund('anders'), grund(''), grund('anders', tested=dict(ok=False))], [ALT_REDSTONE]*3)
        self.assertEqual(grund(marke['made_by'], tested=dict(ok=False, why='x')), DURCHGEFALLEN_REDSTONE % 'Get FSR 4 and Redstone')
        for falsch in (dict(v=2), dict(tested={}), dict(tested=None), dict(files={}), dict(files=[]), dict(files=dict(fehlt='x')), dict(made_by=None, v=None)):
            self.assertEqual(grund(marke['made_by'], **falsch), OHNE_REDSTONE, falsch)
        self.assertEqual(grund(), '')
        (d/'plan.json').write_text('')
        self.assertEqual(grund(), OHNE_REDSTONE)
        (d/'redstone.json').write_text('{')
        self.assertEqual(o.sperre('frame_generation', 'redstone', o.STANDARD, Lage(voll.orte, dict(geraet=voll.geraet, optionen={}))), OHNE_REDSTONE)
        with mock.patch.object(Lage, '_fsr4', lambda self: ('', False)):          # FSR 4 ist da: Dann heisst der Knopf anders
            self.assertEqual(o.sperre('frame_generation', 'redstone', o.STANDARD, mac()), SATZ % 'Get AMD Redstone')

    def test_redstone_groessen(self):
        """Welche Ausgaben AMDs Zwischenbilder koennen, steht im Plan auf diesem Mac und sonst nirgends. Fehlt eine, gilt MetalFX, und der Grund steht dabei"""
        voll = self.redstone_mac()
        plan = voll.orte.ordner/'nur-lokal/redstone/plan.json'

        def neu(text):
            plan.write_text(text)
            return Lage(voll.orte, dict(geraet=voll.geraet, optionen={}))
        lage = neu(json.dumps(dict(displays={'1920x1080': {}, '1920x1200': {}, '3440x1440': {}})))
        self.assertEqual([lage.ohne_redstone_groesse(p) for p in ((1920, 1080), (1920, 1200), (3440, 1440), (2560, 1440), (3840, 2400))],
                         ['', '', '', OHNE_GROESSE_REDSTONE % (2560, 1440), OHNE_GROESSE_REDSTONE % (3840, 2400)])
        wahl = dict(o.STANDARD, frame_generation='redstone')
        self.assertEqual(o.angepasst(wahl, lage), (wahl, []))
        self.assertEqual(o.angepasst(dict(wahl, output='1440p', inner='1472x828'), lage), (dict(wahl, output='1440p', inner='1472x828', frame_generation='on'),
                         ['Frame generation: %s. %s' % (o.zeigen('frame_generation', 'on'), OHNE_GROESSE_REDSTONE % (2560, 1440))]))
        for kaputt in ('x', '{}', '[]', '{"displays": {}}', '{"displays": 3}', '{"displays": {"gross": {}}}'):       # dann sagt es die Bruecke
            self.assertEqual(neu(kaputt).ohne_redstone_groesse((2560, 1440)), '', kaputt)
        self.assertLessEqual({*o.AUSGABE.values(), (1920, 1200), (2560, 1600), (3456, 2160), (2560, 1080), (3440, 1440), (3840, 1600)}, umwandler_groessen())      # alles, was der Starter anbietet, kann der Umwandler

    @unittest.skipUnless(hasattr(o, 'FORMATE'), 'this starter knows 16:9 alone')
    def test_redstone_in_jedem_format(self):
        """Welche Form des Bildes der Starter auch anbietet, AMDs Zwischenbilder gehen dort in jeder Ausgabe, und gefragt wird nach der Groesse dieser Form. Sonst steht im Fenster still
        "Only with 16:9", und niemand merkt es. 3840x2400 und 5120x2160 kann der Umwandler nicht: Die groessten sind dort 3456x2160 und 3840x1600"""
        voll, kann = self.redstone_mac(), umwandler_groessen()

        def lage(groessen):
            (voll.orte.ordner/'nur-lokal/redstone/plan.json').write_text(json.dumps(dict(displays={'%dx%d' % p: {} for p in groessen})))
            return Lage(voll.orte, dict(geraet=voll.geraet, optionen={}))
        for form, f in o.FORMATE.items():
            for stufe, (_, pixel) in f.ausgabe.items():
                wahl = dict(o.STANDARD, aspect=form, output=stufe, inner='1920x1080')
                with self.subTest(aspect=form, output=stufe):
                    self.assertIn(pixel, kann)
                    self.assertEqual(o.sperre('frame_generation', 'redstone', wahl, lage(kann)), '')
                    self.assertEqual(o.sperre('frame_generation', 'redstone', wahl, lage(kann-{pixel})), OHNE_GROESSE_REDSTONE % pixel)       # der Plan einer Fassung von vorher

    @unittest.skipUnless(hasattr(o, 'FORMATE'), 'this starter knows 16:9 alone')
    def test_redstone_empfohlen_wo_es_gespielt_wurde(self):
        """Gehen ist noch nicht empfehlen: Von selbst geht Redstone nur in einer Form an, in der es im Spiel lief (REDSTONE_GEFAHREN), also nicht in 21:9, und nur bei dieser Groesse. Die
        Zeiten, die in 16:9 gemessen sind, stehen bei keiner anderen Form"""
        lage = self.redstone_mac()
        lage.merker['bildformate'] = {*o.FORMATE}-{'16x9'}
        for form in {*o.FORMATE}-{'16x9'}:
            wahl = dict(o.STANDARD, aspect=form)
            with self.subTest(aspect=form):
                self.assertEqual((lage.redstone_empfohlen(wahl), umstieg.redstone_kommt(lage, wahl)), (form == '16x10',)*2)
                self.assertFalse(lage.redstone_empfohlen(dict(wahl, output='1440p', inner='1920x1080')))
                self.assertNotIn(' ms here', o.stand('frame_generation', 'redstone', dict(wahl, output='1440p', inner='1920x1080', frame_generation='redstone'), lage)[1])

    def test_redstone_sperren(self):
        """Wo es nicht geht, steht ein kurzer Grund dabei, und statt Redstone gilt MetalFX, wenn das geht, sonst nichts. Der Wunsch bleibt gemerkt"""
        voll = self.redstone_mac()
        spiel, fsr = 'Not with the size the game chooses.', 'Only with FSR 4.'
        for mehr, grund, statt in ((dict(), '', None), (dict(console='s'), '', None), (dict(output='1440p', inner='game'), spiel, 'off'), (dict(output='4k', inner='game'), spiel, 'off'),
                                   (dict(console='s', output='1440p', inner='game'), '', None), (dict(console='s', output='4k', inner='game'), '', None),
                                   (dict(fsr4='off'), fsr, 'on'), (dict(console='s', fsr4='off'), fsr, 'on'), (dict(frame_rate='60'), '', None), (dict(frame_rate='max', fsr4='off'), fsr, 'on'),
                                   (dict(output='1440p', inner='1472x828', fsr4='off'), fsr, 'on'), (dict(output='4k', inner='1472x828', fsr4='off'), fsr, 'off'),
                                   *((dict(console=k, output=a, inner=i), '', None) for k in 'xs' for a in o.AUSGABE for i in o.INNEN if o.paar(o.AUSGABE[a], o.INNEN[i]))):
            wahl = dict(o.STANDARD, frame_generation='redstone', **mehr)
            ist = o.sperre('frame_generation', 'redstone', wahl, voll)
            self.assertTrue(ist.startswith(grund) and bool(ist) == bool(grund), (mehr, ist))
            neu, saetze = o.angepasst(wahl, voll)
            self.assertEqual(neu, dict(wahl, frame_generation=statt or 'redstone'), mehr)
            self.assertEqual(saetze, ['Frame generation: %s. %s' % (o.zeigen('frame_generation', statt), ist)] if statt else [])
            self.assertEqual(fenster.aufbauen(voll, wahl)['wish']['frame_generation'], 'redstone')
            u.bauen(neu, voll)
        # HDR geht mit beiden
        for art in ('on', 'redstone'):
            self.assertEqual(o.angepasst(dict(o.STANDARD, hdr='on', frame_generation=art), voll), (dict(o.STANDARD, hdr='on', frame_generation=art), []))
        # Kein Chip ist gesperrt. Was macOS oder MetalFX fehlt, sperrt nur das eigene Verfahren
        for name, (_, familie, _, gb) in MACS.items():
            lage = self.redstone_mac(name)
            wahl = dict(o.STANDARD, console='x' if gb >= RAM_X else 's', raytracing='off')
            self.assertEqual([o.sperre('frame_generation', x, wahl, lage) for x in ('redstone', 'on')], ['']*2, name)
            wahl['frame_generation'] = 'redstone'               # es geht auf jedem Chip ab dem M1 und startet dort auch
            self.assertEqual(o.angepasst(wahl, lage), (wahl, []), name)
            self.assertEqual(u.bauen(wahl, lage)[0]['WINMAC_REDSTONE_FG'], '1', name)
        kein = lambda **x: self.redstone_mac(pruefung={n: dict(geht='nein', grund=g) for n, g in x.items()})
        self.assertEqual([o.sperre('frame_generation', x, o.STANDARD, kein(frame_generation='No MetalFX.')) for x in ('on', 'redstone')], ['No MetalFX.', ''])
        self.assertEqual(o.angepasst(dict(o.STANDARD, frame_generation='on'), kein(frame_generation='No MetalFX.'))[0]['frame_generation'], 'off')      # nie von selbst auf Redstone

    def test_redstone_ohne_die_dateien(self):
        """So sieht es fast jeder: ein grauer Wert mit dem Grund daneben, sonst wie immer. Bei "This Mac" steht nichts davon, denn es fehlt niemandem"""
        lage = mac()
        self.assertEqual([o.sperre('frame_generation', x, o.STANDARD, lage) for x in ('off', 'on', 'redstone')], ['', '', OHNE_REDSTONE])
        z = fenster.aufbauen(lage, dict(o.STANDARD, frame_generation='redstone'))
        x = next(x for x in z['options'] if x['id'] == 'frame_generation')
        self.assertEqual((x['value'], [(w['blocked'], w['rule']) for w in x['values']]), ('on', [('', False)]*2+[(OHNE_REDSTONE, False)]))
        self.assertIn('Not everything you chose is possible here yet: Frame generation (AMD Redstone). The reason is next to each.', z['notes'])
        self.assertNotIn('Redstone', str(z['mac']))
        # Ohne Angaben zum Spiel fehlt bei Series X noch mehr. Dann steht zuerst da, was sonst niemand holen kann
        self.assertEqual(o.sperre('frame_generation', 'redstone', o.STANDARD, mac(privat=False)), OHNE_REDSTONE)

    def test_redstone_texte(self):
        """Gefahren wurde es mit beiden Konsolen, bei der Größe ab Werk. Dort steht kein Vorbehalt mehr"""
        x, lage = o.NACH_ID['frame_generation'], self.redstone_mac()
        for teil in ('the game gets no faster', 'F10 switches it.'):
            self.assertIn(teil, x.text)
        for konsole in ('s', 'x'):
            wahl = dict(o.STANDARD, console=konsole, frame_generation='redstone')
            z = next(y for y in fenster.aufbauen(lage, wahl)['options'] if y['id'] == x.id)
            self.assertEqual((o.stand(x.id, 'redstone', wahl)[0], z['badge'], z['remark']), (o.TESTED, '', ''))
            # Bei jeder anderen Groesse steht da, dass sie noch niemand gespielt hat, und ueber 1080p, wie lange ein Bild auf einem M5 Pro braucht
            for aus, innen, zeit in (('1080p', '1920x1080', ''), ('1440p', '1472x828', ' 3.2 ms here, and 2.0 ms at 1080p.'), ('1440p', '2560x1440', ' 3.2 ms here, and 2.0 ms at 1080p.'),
                                     ('4k', '1472x828', ' 6.5 ms here, and 2.0 ms at 1080p.'), ('4k', '960x544', ' 3.2 ms here, and 2.0 ms at 1080p.'), ('1080p', '960x544', '')):
                z = next(y for y in fenster.aufbauen(lage, dict(wahl, output=aus, inner=innen))['options'] if y['id'] == x.id)
                self.assertEqual((z['value'], z['badge']), ('redstone', 'untested'))
                self.assertTrue(z['remark'].startswith('Nobody has played with it at this size yet.') and z['remark'].endswith(zeit or 'yet.'), z['remark'])

    def test_zwischenbilder_gehoeren_zu_keinem_profil(self):
        """Wer sie an-, aus- oder umstellt, faehrt weiter "Standard". Und wer das Profil wechselt, behaelt sie"""
        lage = self.redstone_mac()
        for kennung, art in itertools.product(profile.PROFILE, ('off', 'on', 'redstone')):
            wahl = profile.anwenden(kennung, dict(o.STANDARD, frame_generation=art))
            self.assertEqual((profile.profil_von(wahl), wahl['frame_generation'], fenster.aufbauen(lage, wahl)['profile']), (kennung, art, kennung))

    def test_redstone_hinweis_vor_dem_m5(self):
        """Auf M1 bis M4 steht dabei, was am schnellsten ist: keine Zwischenbilder, sonst die von MetalFX. Auf der M5-Familie und danach nicht. Der Rat sperrt nichts und stellt nichts um"""
        schnell = 'Fastest here is frame generation off'
        for name, (_, familie, _, gb) in MACS.items():
            lage, vor = self.redstone_mac(name), bool(familie and familie < M5)
            hinweis, apple = lage.redstone_laenger(), lage.metalfx_kostet()
            self.assertEqual((hinweis.startswith('Made for the M5. '+schnell+', then MetalFX. Per picture, AMD Redstone takes '), apple.startswith(schnell+'. ')), (vor, vor), name)
            for art in ('on', 'redstone'):
                wahl = dict(o.STANDARD, console='x' if gb >= RAM_X else 's', raytracing='off', frame_generation=art)
                z = next(y for y in fenster.aufbauen(lage, wahl)['options'] if y['id'] == 'frame_generation')
                self.assertEqual((z['value'], [w['blocked'] for w in z['values']]), (art, ['']*3), name)
                self.assertEqual((z['badge'], z['remark']), ('untested' if vor else '', hinweis) if art == 'redstone' else ('', apple), name)
                self.assertEqual('Redstone' in z['remark'], art == 'redstone' and vor)
            z = next(y for y in fenster.aufbauen(lage, dict(o.STANDARD, console='s', raytracing='off'))['options'] if y['id'] == 'frame_generation')
            self.assertEqual((z['value'], z['remark']), ('off', ''), name)            # wer sie aus hat, braucht den Rat nicht
        def auf(chip, familie, kerne=None):
            return Lage(Orte({}, Path('/nirgends')), dict(geraet=dict(chip=chip, familie=familie, gpu_kerne=kerne), optionen={}))
        for chip, familie, ms in (('Apple M1', 1007, 12), ('Apple M1 Ultra', 1007, 4), ('Apple M2 Pro', 1008, 5), ('Apple M3', 1009, 8), ('Apple M4 Max', 1009, 2), ('Apple M4', 1009, 4), ('?', 1008, 9)):
            lage = auf(chip, familie)
            self.assertTrue(lage.redstone_laenger().endswith(' takes about %d ms longer than MetalFX (estimated).' % ms), chip)
            self.assertNotRegex(lage.metalfx_kostet(), r'\d')
            for aus, name, mal, dann in (('1440p', '1440p', '1.6', ', then MetalFX'), ('4k', '4K', '3.6', '')):          # die Schaetzung gilt fuer 1080p, der Faktor ist gemessen. Bei 4K gibt es MetalFX nicht
                self.assertEqual(lage.redstone_laenger(aus), 'Made for the M5. %s%s. Per picture, AMD Redstone takes about %d ms longer than MetalFX (estimated at 1080p). '
                                 'At %s Redstone takes about %s times as long.' % (schnell, dann, ms, name, mal))
                self.assertEqual(o.stand('frame_generation', 'redstone', dict(o.STANDARD, output=aus, inner='1472x828'), lage),
                                 (o.UNTESTED, lage.redstone_laenger(aus)+' Nobody has played with it at this size yet.'))
        # Gemessen heisst es nur auf genau diesem Chip mit genau so vielen Kernen
        for chip, familie, kerne, amd, apple in (('Apple M2 Max', 1008, 38, '6.3 to 6.7 ms and MetalFX 3.6 to 3.7 ms (measured).', 'MetalFX takes 3.6 to 3.7 ms (measured).'),
                                                 ('Apple M4 Pro', 1009, 16, '6.6 ms and MetalFX 4.5 ms (measured).', 'MetalFX takes 4.5 ms (measured).'),
                                                 ('Apple M4', 1009, 10, 'AMD Redstone takes 9.4 ms (measured).', 'Each made picture takes time from the real ones.'),
                                                 ('Apple M3 Pro', 1009, 18, 'about 5 ms longer than MetalFX (estimated).', 'MetalFX takes 4.9 ms (measured).'),
                                                 ('Apple M2 Max', 1008, 30, 'about 3 ms longer than MetalFX (estimated).', 'Each made picture takes time from the real ones.'),
                                                 ('Apple M5', 1010, 10, '', '')):
            lage = auf(chip, familie, kerne)
            self.assertEqual((lage.redstone_laenger()[-len(amd):] if amd else lage.redstone_laenger(), lage.metalfx_kostet()[-len(apple):] if apple else lage.metalfx_kostet()), (amd, apple), chip)
        self.assertIn('(measured at 1080p). At 1440p Redstone', auf('Apple M2 Max', 1008, 38).redstone_laenger('1440p'))
        # Was sonst noch zu sagen ist, steht dahinter
        lage = auf('Apple M4 Pro', 1009, 16)
        self.assertEqual(o.stand('frame_generation', 'on', dict(o.STANDARD, frame_rate='60'), lage), (o.UNTESTED, lage.metalfx_kostet()+' It was only driven with a frame rate of 30.'))
        self.assertEqual(o.stand('frame_generation', 'on', o.STANDARD), (o.TESTED, ''))

    def test_welche_groessen_zusammen_gehen(self):
        """Jede mit jeder, die nicht kleiner ist, die Wahl des Spiels nur ueber 1080p. Je Seite wird weniger als dreifach vergroessert: Bei 4K geht darum manches ueber 1440p"""
        frei = lambda **mehr: o.moeglich('inner', dict(o.STANDARD, **mehr), mac())
        alle = [*o.INNEN][len(KLEIN):]
        self.assertEqual([*o.INNEN], [*KLEIN, '1280x720', '1472x828', '1664x936', '1920x1080', '2560x1440'])
        for konsole in 'xs':
            self.assertEqual({a: frei(console=konsole, output=a) for a in o.AUSGABE}, {'1080p': KLEIN+alle[:4], '1440p': [*o.INNEN, 'game'], '4k': [*o.INNEN, 'game']})
        self.assertEqual(o.sperre('inner', '2560x1440', o.STANDARD), 'Larger than the output.')
        for aus, innen in itertools.product(o.AUSGABE, [*o.INNEN, 'game']):
            wahl = dict(o.STANDARD, output=aus, inner=innen)
            self.assertEqual(o.skaliert_auf(wahl), '1440p' if aus == '4k' and innen in UEBER_1440P else aus, wahl)
        self.assertEqual({p: o.neue_groesse(dict(o.STANDARD, output=p[0], inner=p[1])) for p in o.ALTE_PAARE}, dict.fromkeys(o.ALTE_PAARE, False))
        for aus, innen, text in (('4k', '2560x1440', 'Rendered at 2560 × 1440, shown at 3840 × 2160'), ('1440p', '2560x1440', 'Native: rendered and shown at 2560 × 1440, nothing is scaled up'),
                                 ('4k', '1280x720', 'Rendered at 1280 × 720, made 2560 × 1440 first, shown at 3840 × 2160'), ('1440p', '1280x720', 'Rendered at 1280 × 720, shown at 2560 × 1440')):
            self.assertEqual(fenster.groessentext(dict(o.STANDARD, output=aus, inner=innen)), text)
        self.assertEqual(u.bauen(dict(o.STANDARD, output='4k', inner='game'), mac())[1]['innen'], (2560, 1440))
        # Genau eine Groesse je Ausgabe heisst in der Auswahl native: die der Ausgabe selbst. Mit 3840x2160 beendet sich das Spiel beim Laden, das gibt es nicht
        for aus, nativ in (('1080p', ['1920x1080']), ('1440p', ['2560x1440']), ('4k', [])):
            namen = {w.id: o.wertname('inner', w, dict(o.STANDARD, output=aus)) for w in o.NACH_ID['inner'].werte}
            self.assertEqual([n for n, x in namen.items() if x.endswith(', native')], nativ)
        self.assertEqual(o.wertname('output', o.NACH_ID['output'].werte[0], o.STANDARD), '1080p')

    def test_was_eine_groesse_gekostet_hat(self):
        """Bilder je Sekunde stehen nur bei einem Paar, das gefahren wurde, und nur so, wie es gefahren wurde. Geprueft heisst es damit noch nicht"""
        for konsole, aus, innen, bilder in [(k, *paar, n) for k, proben in o.PROBEN.items() for paar, n in proben.items()]:
            wahl = dict(o.STANDARD, console=konsole, output=aus, inner=innen)
            self.assertEqual(o.angepasst(wahl, mac()), (wahl, []))
            satz = 'On an M5 Pro that was about %d frames per second, standing still.' % bilder
            self.assertTrue(fenster.aufbauen(mac(), wahl)['size'].endswith('. '+satz))
            stand, dazu = o.stand('inner', innen, wahl)
            self.assertEqual((stand, 'about %d frames per second on an M5 Pro' % bilder in dazu), (o.UNTESTED, True))
            for anders in (dict(fsr4='off'), dict(raytracing='off')):
                self.assertNotIn('M5 Pro', fenster.aufbauen(mac(), dict(wahl, **anders))['size'])
                self.assertTrue(o.probiert(dict(wahl, **anders)).endswith(' ran only with FSR 4 and ray tracing so far.'))      # und nicht "Nobody has run"
        self.assertEqual({o.stand('inner', x, dict(o.STANDARD, output='4k'))[1].split(' 4K')[0] for x in ('1664x936',)}, {'Nobody has run'})
        self.assertEqual(o.stand('output', '4k', o.STANDARD)[1], o.stand('inner', '1472x828', dict(o.STANDARD, output='4k', inner='1472x828'))[1])

    def mac_mit_formaten(self, name):
        lage = mac(name)
        lage.merker['bildformate'] = {'16x10', '21x9'}
        return lage

    def test_wo_der_speicher_ausgehen_kann(self):
        """Als Series S kostet alles ueber 1080p oder ueber 1280x720 innen rund 1,3 GB mehr. Auf einem Mac mit weniger als 24 GB steht das an der Zeile, die es ausloest, und nur einmal.
        Woran es liegt, steht in resolution.rs: Die Ausgabe allein genuegt"""
        satz = 'Takes about 1.3 GB more memory than 1080p rendered at 1280 × 720. This Mac has %d GB, and it can run out.'
        def zeilen(lage, **mehr):
            z = fenster.aufbauen(lage, dict(o.STANDARD, console='s', **mehr))
            aus = next(x for x in z['options'] if x['id'] == 'output')
            return next(w['text'] for w in aus['values'] if w['id'] == aus['value']), z['size']
        for name, gb in (('M4 16', 16), ('M3 Pro 18', 18), ('M5 16', 16), ('M5 24', 24), ('M5 Pro 24', 24), ('M4 Max 48', 48)):
            for aus, innen, wo in (('1080p', '1280x720', None), ('1080p', '960x544', None), ('1080p', '1472x828', 1), ('1080p', '1920x1080', 1), ('1440p', '1280x720', 0), ('1440p', '1472x828', 0),
                                   ('1440p', '960x544', 0), ('1440p', 'game', 0)):
                self.assertEqual([satz % gb in t for t in zeilen(mac(name), output=aus, inner=innen)], [gb < 24 and i == wo for i in (0, 1)], (name, aus, innen))
        # Jedes andere Format nimmt sie schon bei der kleinsten Groesse. Dann steht es bei den Groessen, kurz und nur einmal
        als = 'It takes more memory than 16:9. Your %d GB can run out.'
        self.assertEqual([fenster.groessenhinweis(dict(o.STANDARD, console='s', aspect='16x10'), mac(name)) for name in ('M4 16', 'M5 Pro 24')], [
            'Rendered at 1280 × 800, shown at 1920 × 1200. It takes more memory than 16:9. Your 16 GB can run out.', 'Rendered at 1280 × 800, shown at 1920 × 1200. 11 % more pixels than 16:9, and they cost time.'])
        for name, gb in (('M4 16', 16), ('M5 Pro 24', 24)):
            for k, aus, innen in itertools.product(('16x10', '21x9'), ('1080p', '1440p'), ('960x544', '1280x720', '1920x1080')):
                lage = self.mac_mit_formaten(name)
                z = fenster.aufbauen(lage, dict(o.STANDARD, console='s', aspect=k, output=aus, inner=innen))
                self.assertEqual((als % gb in z['size'], json.dumps(z['options']+[z['size']], ensure_ascii=False).count('more memory than')), (gb < 24, int(gb < 24)), (name, k, aus, innen))
        self.assertEqual({fenster.speicherhinweis(dict(o.STANDARD, output='1440p', **x), mac('M4 16'), 'output') for x in (dict(console='s', version='original'), dict(console='x'))}, {''})
        rust = (HIER.parents[2]/'crates/winmac-loader/src/resolution.rs').read_text(encoding='utf-8')
        self.assertRegex(rust, r'if more \|\| larger')

    def test_sichtweite(self):
        """100 % ist gemessen, und was es kostet, steht an der Zeile"""
        [x] = [x for x in o.OPTIONEN if x.id == 'draw_distance']
        self.assertRegex(x.text, r'about 4 % longer for each frame \(measured\)')
        self.assertEqual([o.stand('draw_distance', w, dict(o.STANDARD, draw_distance=w))[0] for w in (0.7, 1.0, 1.5)], [o.TESTED, o.UNTESTED, o.UNTESTED])
        self.assertIn('100 % ran for a few minutes', o.stand('draw_distance', 1.0, o.STANDARD)[1])

    def test_kleiner_als_das_spiel_selbst(self):
        """Weniger als 1280x720 gibt es nur mit einem Profil fuer kleine Grafikkarten, oder wenn jemand es selbst waehlt: keine Vorgabe und nichts, was HybridMac von sich aus umstellt. Es
        steht da, was es kostet, und wie viel es so schon lief: 960x544 ein paar Minuten, 1120x624 mit Series S frueher, sonst nichts"""
        self.assertEqual(({k: p['settings']['inner'] for k, p in profile.PROFILE.items() if p['settings']['inner'] in KLEIN}, {*o.VORGABE_INNEN.values()} & {*KLEIN}), (dict.fromkeys(KLEINE_PROFILE, '960x544'), set()))
        weniger = {'960x544': 43, '992x560': 40, '1120x624': 24}
        gezeigt = {'1080p': 'shown at 1920 × 1080', '1440p': 'shown at 2560 × 1440', '4k': 'made 2560 × 1440 first, shown at 3840 × 2160'}
        voll = self.redstone_mac()
        for konsole, innen, aus in itertools.product('xs', KLEIN, o.AUSGABE):
            wahl = dict(o.STANDARD, console=konsole, output=aus, inner=innen)
            self.assertEqual(o.angepasst(wahl, mac()), (wahl, []))
            e, a = u.bauen(wahl, mac())
            self.assertEqual((e['WINMAC_RENDER_AT'], e['WINMAC_UPSCALER_MODE'], '%dx%d' % a['innen'], a['ausgabe']), (innen, 'quality', innen, o.AUSGABE[aus]))
            self.assertEqual(e['WINMAC_OUTPUT'], '1920x1080' if aus == '1080p' else '2560x1440')
            text = fenster.aufbauen(mac(), wahl)['size']
            self.assertEqual(text, 'Rendered at %s, %s. Softer, with %d %% fewer pixels than 1280 × 720. Faster only where the graphics chip is what holds the game back.' % (
                o.zeigen('inner', innen), gezeigt[aus], weniger[innen]))
            lief = (konsole, innen, aus) == ('s', '1120x624', '1080p')
            self.assertEqual(o.stand('inner', innen, wahl), (o.OLDER, 'It ran on 21 and 22 Dec 2026 with an older build, not with this one yet.') if lief else
                             (o.UNTESTED, 'It ran for a few minutes only so far, on 29 Dec 2026: on foot, on one M5 Pro, as a Series X with FSR 4.') if (innen, aus) == ('960x544', '1080p') else
                             (o.UNTESTED, 'Nobody has run %s rendered at %s yet.' % (o.zeigen('output', aus), o.zeigen('inner', innen))))
            # Mit FSR 4 und mit MetalFX, und mit beiden Arten von Zwischenbildern
            for mehr in (dict(fsr4='off'), dict(frame_generation='on'), dict(fsr4='off', frame_generation='on'), dict(frame_generation='redstone')):
                self.assertEqual(o.angepasst(dict(wahl, **mehr), voll), (dict(wahl, **mehr), []), mehr)
                u.bauen(dict(wahl, **mehr), voll)
            # Wer die Ausgabe wechselt, bekommt trotzdem deren Vorgabe: Die kleinen gibt es nur, wenn jemand sie selbst waehlt
            for andere in {*o.AUSGABE}-{aus}:
                self.assertEqual(o.mitziehen(o.fertig(dict(output=andere), wahl), dict(output=andere), mac(), wahl)['inner'], o.VORGABE_INNEN[andere])

    def test_die_vorgabe_zu_jeder_ausgabe(self):
        """Wer die Ausgabe wechselt, bekommt deren Vorgabe, bei 1440p wie immer 1472x828. Wer dieselbe noch einmal nennt, behaelt, was er gewaehlt hat"""
        lage = mac()
        for aus, innen in o.VORGABE_INNEN.items():
            for vorher in (o.STANDARD, dict(o.STANDARD, output='1440p', inner='1920x1080'), dict(o.STANDARD, output='4k', inner='2560x1440')):
                klar = dict(output=aus)
                neu = o.mitziehen(o.fertig(klar, vorher), klar, lage, vorher)
                self.assertEqual(neu['inner'], vorher['inner'] if vorher['output'] == aus else innen, (aus, vorher['inner']))
                self.assertEqual(o.angepasst(neu, lage), (neu, []))
        self.assertEqual(o.angepasst(dict(o.STANDARD, inner='2560x1440'), lage)[0]['inner'], '1280x720')

    def test_ein_aelteres_programm_kennt_das_neue_nicht(self):
        """Nach "Go back to previous version" laeuft ein aelteres winmac.exe unter diesem Fenster. Es ueberginge jeden Schalter, den es nicht kennt, ohne ein Wort:
        Die neuen Groessen, 4K und die Bildraten sind dann grau. WINMAC_FRAME_HZ allein zaehlt nicht, das kannte es schon, aber auch fuer die Menues"""
        with tempfile.TemporaryDirectory() as d:
            exe, privat = Path(d).resolve()/'winmac.exe', Path(d).resolve()/'nur-lokal'
            (privat/'fsr4/build').mkdir(parents=True)
            (privat/'fsr4/src').mkdir()
            (privat/'titel.toml').touch()
            for programm, geht in ((b'MZ WINMAC_FRAME_HZ WINMAC_RENDER_SIZE_LOG', False), (b'MZ WINMAC_FRAME_HZ_NOW WINMAC_RENDER_AT WINMAC_NATIVE_PADS', True)):
                exe.write_bytes(programm)
                lage = Lage(Orte(dict(hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=geraet('M5 Pro 24'), optionen={}))
                soll = '' if geht else 'The version in use does not know this yet. Run Setup once.'
                gross = dict(o.STANDARD, output='1440p')
                self.assertEqual({o.sperre('frame_rate', x, o.STANDARD, lage) for x in ('40', '60', 'max')} | {o.sperre('output', '4k', o.STANDARD, lage)}
                                 | {o.sperre('inner', x, o.STANDARD, lage) for x in ('1472x828', '1664x936', '1920x1080')}
                                 | {o.sperre('inner', x, gross, lage) for x in ('1280x720', '1920x1080', '2560x1440')}, {soll})
                self.assertEqual([o.sperre('frame_rate', '30', o.STANDARD, lage), o.sperre('output', '1440p', o.STANDARD, lage), o.sperre('inner', '1472x828', gross, lage),
                                  o.sperre('inner', 'game', gross, lage), o.sperre('inner', '1280x720', o.STANDARD, lage)], ['']*5)
                wahl = o.angepasst(dict(o.STANDARD, output='4k', inner='1920x1080', frame_rate='60', fsr4='off', raytracing='off', prewarmed='off'), lage)[0]
                self.assertEqual((wahl['output'], wahl['inner'], wahl['frame_rate']), ('4k', '1920x1080', '60') if geht else ('1080p', '1280x720', '30'))
                satz = next((s for s in fenster.aufbauen(lage, dict(o.STANDARD, frame_rate='60'))['notes'] if 'is possible here yet' in s), '')
                self.assertEqual('Frame rate 60' in satz, not geht, satz)          # "60" allein sagte niemandem etwas
                # "Controller" nimmt dort nur einen DualSense. Gesperrt ist es nicht, denn der geht ja
                self.assertEqual([[s for s in u.unterschiede(lage, u.bauen(dict(o.STANDARD, controller=x), lage)[1]) if 'takes a DualSense only' in s] != []
                                  for x in ('dualsense', 'xbox', 'keyboard')], [not geht, False, False])
            # Die drei unter 1280x720 kamen als letzte, bei beiden Konsolen zugleich. Nur ein Programm, in dem der Satz aus hooks.rs steht, nimmt sie
            satz = re.search(r'fn tell_smaller.*?info!\("(.*?)"\)', (HIER.parents[2]/o.HOOKS).read_text(encoding='utf-8'), re.S)[1]
            for programm, soll in ((b'MZ WINMAC_RENDER_AT path as a Series S', AELTER), (b'MZ WINMAC_RENDER_AT path as a Series S '+satz.encode(), '')):
                exe.write_bytes(programm)
                lage = Lage(Orte(dict(hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=geraet('M5 Pro 24'), optionen={}))
                self.assertEqual({o.sperre('inner', x, dict(o.STANDARD, console=k), lage) for x in KLEIN for k in 'xs'}, {soll})
                self.assertEqual({o.sperre('inner', '1472x828', dict(o.STANDARD, console=k), lage) for k in 'xs'}, {''})

    def test_fsr4_ueber_1080p(self):
        """Eine Laufzeit ohne die Rechenschritte fuer 2160 kann nur 1080p. Mehr rechnete dann still MetalFX hoch, also steht es da, und MetalFX bleibt waehlbar"""
        with tempfile.TemporaryDirectory() as d:
            b = Path(d).resolve()/'nur-lokal/fsr4/build'
            b.mkdir(parents=True)
            (b.parent/'src').mkdir()
            (b.parents[1]/'titel.toml').touch()
            for teile, geht in (((), False), (('fsr412_2160_di1_x_ae1_y/bindings.json',), False), (('fsr412_native_2160/x',), True)):
                for n in teile:
                    (b/n).parent.mkdir()
                    (b/n).touch()
                lage = Lage(Orte(dict(hybrid=dict(exe='x')), Path(d)), dict(geraet=geraet('M5 Pro 24'), optionen={}))
                with mock.patch.object(Lage, '_fsr4', lambda s: ('', False)):
                    for aus in o.AUSGABE:
                        wahl = dict(o.STANDARD, output=aus, inner='1472x828')
                        grund = o.sperre('fsr4', 'on', wahl, lage)
                        self.assertEqual(grund.startswith('The FSR 4 runtime on this Mac only has the parts for 1080p.'), aus != '1080p' and not geht, (aus, teile))
                        self.assertEqual((bool(grund), o.sperre('fsr4', 'off', wahl, lage)), (aus != '1080p' and not geht, ''))

    def test_gesperrtes_mit_demselben_grund_in_einer_zeile(self):
        with contextlib.redirect_stdout(io.StringIO()) as aus:
            starter.tabelle(o.STANDARD, mac(privat=False))
        zeilen = [z.strip() for z in aus.getvalue().splitlines() if '1664 × 936' in z]
        self.assertEqual(len(zeilen), 1, zeilen)
        self.assertTrue(zeilen[0].startswith('not here · 960 × 544, 992 × 560, 1120 × 624, 1472 × 828, 1664 × 936, 1920 × 1080: Needs the title notes'), zeilen)

    def test_eigene_programme_fehlen(self):
        """Passen die eigenen Metal-Programme nicht zur Fassung, steht das im Fenster, mit dem Ausweg. Sind sie nur noch nicht eingebaut, steht das da."""
        with tempfile.TemporaryDirectory() as d:
            d = Path(d).resolve()
            lage = Lage(Orte(dict(hybrid=dict(bruecke=str(d/'b'))), d), dict(geraet=geraet('M5 Pro 24'), optionen={}))
            zusatz, merk = d/'nur-lokal/nativ/bridge.patch.gz', d/'b/own-parts.txt'
            for p in (zusatz, merk, d/'b/aarch64-unix/winmac_metal.so'):
                p.parent.mkdir(parents=True, exist_ok=True)
            (d/'b/aarch64-unix/winmac_metal.so').write_bytes(b'x')
            satz = lambda: [s for s in fenster.aufbauen(lage, o.STANDARD)['notes'] if 'hand-written' in s]
            self.assertRegex(satz()[0], 'not in this repo')                                     # gar kein privater Ordner
            zusatz.write_bytes(b'alt')
            self.assertRegex(satz()[0], 'not built in yet. Run Setup')                          # erst nach dem Bau hingelegt
            merk.write_text('do not fit\n%s\n' % hashlib.sha256(b'alt').hexdigest())
            self.assertRegex(satz()[0], 'runs without your hand-written programs, .*choose the private folder of your first Mac again')
            zusatz.write_bytes(b'neu')
            self.assertRegex(satz()[0], 'not built in yet. Run Setup')                          # neuer Ordner da, noch nicht gebaut
            (d/'b/aarch64-unix/winmac_metal.so').write_bytes(b'x WINMAC_NATIVE_MSL x')
            lage.merker.clear()
            self.assertEqual(satz(), [])                                                        # drin

    def test_hybrid_mit_dem_wine_von_setup(self):
        """Das ARM64-Wine, das Setup baut, kannte anfangs selbst keine Controller, und lange gefahren ist damit noch niemand. Beides steht im Fenster. Mit CrossOvers
        Wine bleibt alles, wie es war."""
        with tempfile.TemporaryDirectory() as d:
            d = Path(d).resolve()
            so = d/'w/lib/wine/aarch64-unix/winebus.so'
            so.parent.mkdir(parents=True)

            def sicht(inhalt, aus, wahl=o.STANDARD):
                so.write_bytes(inhalt)
                lage = Lage(Orte(dict(hybrid=dict(wine=str(d/'w'), wine_aus=aus)), d), dict(geraet=geraet('M5 Pro 24'), optionen={}))
                return (o.sperre('controller', 'xbox', wahl, lage), o.sperre('controller', 'dualsense', wahl, lage),
                        {o.stand(x, wahl[x], wahl, lage)[0] for x in ('version', 'display', 'controller')})
            grund, dualsense, stand = sicht(b'iohid_bus_init', 'own')
            # Niemand soll dafuer Wine neu bauen: Die erste Wahl geht an Wine vorbei. Setup hilft nur dem, der unbedingt ueber Wine will
            self.assertRegex(grund, r'^This Wine knows no controllers itself\. The choice "Controller" does not need that\. Run Setup again only if you want to go through Wine')
            lage = Lage(Orte(dict(hybrid=dict(wine=str(d/'w'), wine_aus='own')), d), dict(geraet=geraet('M5 Pro 24'), optionen={}))
            wahl, saetze = o.angepasst(dict(o.STANDARD, controller='xbox'), lage)
            self.assertEqual((wahl['controller'], [s for s in saetze if s.startswith('Controller')]), ('dualsense', ['Controller: not "Controller (backup)". '+grund]))
            self.assertEqual((dualsense, stand), ('', {o.TESTED if o.EIGENES_WINE_GEFAHREN else o.UNTESTED}))
            self.assertEqual(sicht(b'x GCController x', 'own')[0], '')
            self.assertEqual(sicht(b'x libSDL2-2.0.0.dylib x', 'crossover'), ('', '', {o.TESTED}))
            # Sein Startprogramm nennt sich selbst ein Spiel, darum geht der Spielmodus dort in jedem Vollbild an.
            for aus, gesperrt in (('own', True), ('crossover', False)):
                lage = Lage(Orte(dict(hybrid=dict(wine=str(d/'w'), wine_aus=aus)), d), dict(geraet=geraet('M5 Pro 24'), optionen={}))
                wahl = dict(o.STANDARD, display='fullscreen')
                self.assertEqual(o.sperre('display', 'fullscreen', wahl, lage)[:9], 'With the '*gesperrt, aus)
                self.assertEqual(o.sperre('display', 'window', wahl, lage), '')

    def test_geraetepruefung_sperrt(self):
        lage = mac(pruefung={'hybrid': dict(geht='nein', grund='Needs macOS 27.'), 'series_s': dict(geht='ungeprueft', grund='x')})
        self.assertEqual(o.sperre('version', 'hybrid', o.STANDARD, lage), 'Needs macOS 27.')
        # Einen Ausweg gibt es dann nicht, auch nicht das unveraenderte WinMac daneben: Dorthin wechselt nur der Mensch
        with mock.patch.object(Lage, 'sperre', lambda s, name, wert, wahl: 'Needs macOS 27.' if (name, wert) == ('version', 'hybrid') else ''):
            self.assertEqual(o.moeglich('version', o.STANDARD, lage), ['original'])
            self.assertEqual((o.angepasst(o.STANDARD, lage), o.fehler(o.STANDARD, lage)), ((o.STANDARD, []), ['HybridMac cannot start here. Needs macOS 27.']))
        self.assertEqual(o.sperre('console', 's', o.STANDARD, lage), '')

    def test_standard_ist_durchgehend_geprueft(self):
        """"Standard" darf nirgends "untested" tragen, nur HDR und der Filter der Texturen: Beide sind ab Werk an und sagen es ehrlich. Ebenso jede Abweichung. Die Neural Engine tut nur mit AMD
        Redstone etwas, und erst dort sagt sie es, und ebenso 3× und 4×."""
        self.assertEqual([x.id for x in o.OPTIONEN if
                          o.stand(x.id, o.STANDARD[x.id], o.STANDARD)[0] != o.TESTED], ['texture_filter', 'hdr'])
        for x in o.OPTIONEN:
            for w in werte(x):
                wahl = o.angepasst(dict(o.STANDARD, **{x.id: w}, **dict(frame_generation='redstone') if x.id == 'frame_multiplier' else {}))[0]
                if wahl[x.id] == w and w != o.STANDARD[x.id] and (x.id, w) not in (('console', 's'), ('anti_lag', 'off'), ('texture_filter', 'game'), ('frame_generation', 'on'), ('frame_generation', 'redstone'), ('redstone_neural', 'off'), ('hud', 'off'), ('hdr', 'off'), ('log_level', 'high'), ('button_symbols', 'xbox'), *(('button_symbols', w) for w in o.GEZEICHNET)):
                    stand, satz = o.stand(x.id, w, wahl)
                    self.assertNotEqual(stand, o.TESTED, (x.id, w))
                    self.assertTrue(satz.endswith('.'), (x.id, w))

    def test_nur_der_m5_pro_gilt_als_geprueft(self):
        for name in MACS:
            stand, satz = o.stand('version', 'hybrid', o.STANDARD, mac(name))
            self.assertEqual(stand == o.TESTED, name.startswith('M5 Pro'), name)
            self.assertTrue(satz or stand == o.TESTED)

    def test_falsche_werte(self):
        for name, wert in (('traffic', 'nan'), ('traffic', '1.6'), ('draw_distance', '0.1'), ('fsr4', 'yes'), ('sharpness', '101'), ('nothing', 1),
                           ('traffic', True), ('console', None)):
            with self.assertRaises(ValueError, msg=(name, wert)):
                o.fertig({name: wert})
        self.assertEqual(o.fertig({'traffic': '80%'})['traffic'], 0.8)
        self.assertEqual(o.fertig({'raytracing': 'aus'})['raytracing'], 'off')      # so ruft die Werkstatt noch
        self.assertEqual(o.fertig({'output': '4K'})['output'], '4k')

    def test_pfade_kommen_nur_aus_pfade_json(self):
        with tempfile.TemporaryDirectory() as d:
            e = u.bauen(o.STANDARD, Lage(Orte.lesen(Path(d)/'pfade.json'), dict(geraet=dict(familie=1010), optionen={})))[0]
        self.assertFalse([k for k, v in e.items() if '/Users' in v or '\\Users' in v])
        json.dumps(e)

    def test_texte_sind_englisch(self):
        """Jeder Satz im Programm und im Fenster ist Englisch. Deutsch sind nur Kommentare, Namen und einzelne Schluesselwoerter."""
        tools = Path(o.__file__).resolve().parents[2]
        saetze = [(p.name, t) for p in [*(tools/'starter/kern').glob('*.py'), tools/'starter/starter.py', tools/'update/update.py', tools/'logs/analyze.py']
                  for t in texte(p)]
        saetze += [(p.name, t) for p in (tools/'starter/app').glob('*.swift') for t in re.findall(r'"((?:[^"\\\n]|\\.)+)"', p.read_text(encoding='utf-8'))]
        saetze += [('profiles.json', t) for x in [*profile.PROFILE.values(), *profile.DATEN['recommend']] for n, t in x.items()
                   if n.startswith(('name', 'note', 'why'))]
        self.assertGreater(len(saetze), 400)
        for wo, t in saetze:
            if ' ' in t.strip():
                self.assertNotRegex(t.replace('nur-lokal', ''), r'[äöüßÄÖÜ]|(?i:\b(?:und|nicht|der|das|ist|mit|ohne|kein|keine|nur|wird|fehlt|auf|bei|vom|zum|einen?|noch|schon)\b)', wo)


    def test_niemand_sagt_wir(self):
        """HybridMac macht ein Mensch. Im Fenster, im Terminal, in den Texten zum Teilen und in der Anleitung steht darum I oder niemand, nie we"""
        starter_ = Path(o.__file__).resolve().parents[1]
        saetze = [(p.name, t) for p in [*(starter_/'kern').glob('*.py'), starter_/'starter.py'] for t in texte(p)]
        saetze += [(p.name, t) for p in (starter_/'app').glob('*.swift') for t in re.findall(r'"((?:[^"\\\n]|\\.)+)"', p.read_text(encoding='utf-8'))]
        saetze += [('profiles.json', t) for x in [*profile.PROFILE.values(), *profile.DATEN['recommend']] for n, t in x.items() if n.startswith(('name', 'note', 'why'))]
        self.assertGreater(len(saetze), 400)
        saetze += [('GUIDE.md', t.replace('a US keyboard', '').replace('use US key positions', '')) for t in (starter_.parents[1]/'GUIDE.md').read_text(encoding='utf-8').splitlines()]
        self.assertEqual([(wo, t) for wo, t in saetze if ' ' in t.strip() and re.search(r"(?i)(?<!\\)\b(we|us|our|ours|let's)\b", t) and t != 'our heap' and 'zoom' not in t], [])      # so heisst eine Zeile im Log des Programms, und so ein anderes


    def test_kein_wort_gegen_metalfx(self):
        """Wie viel feiner FSR 4 als MetalFX ist, ist nur mit einem MetalFX gemessen, das seitdem in Bewegung besser wird. Kein Text begruendet darum etwas damit, dass MetalFX weicher oder
        schlechter waere"""
        repo = HIER.parents[2]
        saetze = [(p.name, t) for p in [*(repo/'tools/starter/kern').glob('*.py'), *(repo/'tools/einrichten').glob('*.py')] for t in texte(p)]
        saetze += [(p.name, t) for p in (repo/'GUIDE.md', repo/'README.md', repo/'tools/starter/README.md', profile.DATEI) for t in p.read_text(encoding='utf-8').splitlines()]
        schlecht = re.compile(r'(?i)(finer|sharper|better|clearer)\b[^.]{0,30} than (Apple )?MetalFX|MetalFX[^.]{0,20} (is|looks|gets) (softer|worse|blurr\w+|less fine)')
        self.assertGreater(len(saetze), 800)
        self.assertEqual([(wo, t) for wo, t in saetze if schlecht.search(t)], [])
        self.assertTrue(all(schlecht.search(t) for t in ('In motion it is finer than MetalFX.', 'FSR 4 suits your M4 better than MetalFX', 'MetalFX is softer')))


class Profile(unittest.TestCase):
    def test_jedes_profil_geht_auf_seinem_mac(self):
        """Was fuer einen Mac empfohlen wird, darf dort nichts enthalten, was sein Chip nicht kann, und nur die Profile fuer kleine Grafikkarten rechnen unter 1280 x 720."""
        for name, erwartet in EMPFOHLEN.items():
            kennung, satz = profile.fuer(mac(name))
            self.assertEqual((kennung, satz), profile.empfehlung(geraet(name)))
            self.assertEqual(kennung, erwartet, name)
            wahl, lage = profile.anwenden(kennung, o.STANDARD), mac(name)
            self.assertEqual(o.fehler(wahl, lage), [], name)
            self.assertEqual(profile.profil_von(wahl), kennung)
            b, h = u.bauen(wahl, lage)[1]['innen']
            self.assertEqual((b, h), (960, 544) if kennung in KLEINE_PROFILE else (1472, 828) if kennung == 'max' else (1280, 720))
            self.assertIn(profile.name(kennung), satz)
            self.assertEqual('new chip' in satz, name.startswith('M6'), satz)

    def test_jeder_chip(self):
        """Welche Einstellungen jeder Chip bekommt, frueher und jetzt, nach der Zahl seiner Kerne. Ohne FSR 4 bleibt es ueberall beim Alten, und nie mit weniger als 1280x720"""
        ohne = lambda einstellungen, namen: 'fsr4' not in namen
        for (chip, kerne, gb), (alt, neu, ohne_fsr4) in CHIPS.items():
            g = von_chip(chip, kerne, gb)
            kennung, satz = profile.empfehlung(g)
            self.assertEqual((kennung, profile.empfehlung(g, geht=ohne)[0], profile.fruehere(g) or neu), (neu, ohne_fsr4, alt), (chip, kerne, gb))
            self.assertEqual('nothing was tested on it' in satz, chip in ('M6 Pro', 'M6 Max'), satz)       # auf dem einfachen M6 haben Spieler gemessen
            self.assertNotRegex(satz, r'\{|None|(?i:\b(we|our|us)\b)')
            for k, x in (neu, satz), (ohne_fsr4, profile.empfehlung(g, geht=ohne)[1]):
                self.assertTrue(x.startswith('Recommended for your MacBook Pro (%s, %d GB): %s. ' % (chip, gb, profile.name(k))), x)
            self.assertEqual(profile.PROFILE[ohne_fsr4]['settings']['inner'], '1472x828' if neu == 'max' else '960x544' if neu == 'basic-light' else '1280x720')
            # Was es braucht, kann sein Chip auch, und an Leuten, Autos und Grenze aendert sich nichts
            wahl, lage = profile.anwenden(neu, o.STANDARD), Lage(Orte({}, Path(PRIVATES.name)), dict(geraet=g, optionen={}))
            self.assertEqual((o.fehler(wahl, lage), profile.fuer(lage)), ([], (kennung, satz)), chip)
            self.assertEqual({n for n in o.IM_PROFIL if wahl[n] != profile.PROFILE[alt]['settings'][n]} - {'console', 'fsr4', 'inner'}, set(), chip)
        self.assertEqual(lage.ungeprueft(), 'I have only tested this on an M5 Pro so far.')
        self.assertEqual({c: Lage(Orte({}, Path('/x')), dict(geraet=von_chip(c, 12, 32), optionen={})).ungeprueft() for c in ('M5 Pro', 'M6', 'M6 Pro')},
                         {'M5 Pro': '', 'M6': 'I have only tested this on an M5 Pro so far.', 'M6 Pro': 'New chip, not tested.'})

    def test_ohne_fsr4_steht_da_was_es_brachte(self):
        """Fehlt FSR 4 noch und ein Klick holt es, sagt die Empfehlung, was es dann waere. Vor Setup nicht, und nicht, wo es nichts aendert oder nicht geht"""
        def satz(chip, kerne, gb, da=True, privat=True, nein=False):
            lage = Lage(Orte(dict(hybrid=dict(wine='/w')) if da else {}, Path(ordner if privat else '/nirgends')), dict(geraet=von_chip(chip, kerne, gb), optionen=dict(fsr4=dict(geht='nein', grund='x')) if nein else {}))
            return profile.fuer(lage)
        with tempfile.TemporaryDirectory() as ordner:
            (Path(ordner)/'nur-lokal').mkdir()
            (Path(ordner)/'nur-lokal/titel.toml').touch()
            for (chip, kerne, gb), (alt, neu, ohne_fsr4) in CHIPS.items():
                kennung, s = satz(chip, kerne, gb)
                self.assertEqual((kennung, ' With FSR 4 I recommend %s: "Get FSR 4 and Redstone" is on the tab Picture.' % profile.name(neu) in s), (ohne_fsr4, neu != ohne_fsr4), s)
                self.assertLess(len(s), 260)
                for wie in (dict(da=False), dict(nein=True)):
                    self.assertEqual((satz(chip, kerne, gb, **wie)[0], 'With FSR 4 I' in satz(chip, kerne, gb, **wie)[1]), (ohne_fsr4, False), wie)
            # Als Series X braucht FSR 4 auch die Angaben zum Spiel. Fehlen die, hilft der Knopf nicht, und es steht da, was fehlt
            self.assertRegex(satz('M4 Max', 40, 48, privat=False)[1], r'^Recommended for .*: MetalFX Max\. .* need title notes, which are not part of this project: Setup can get them\.$')
            self.assertIn('With FSR 4 I recommend Light', satz('M4 Pro', 16, 24, privat=False)[1])

    def test_der_knopf_ist_auch_da(self):
        """Der Satz nennt den Knopf auf der Seite Picture nur, wenn er dort gerade steht: Als Series X ohne Angaben zum Spiel und beim Original gibt es ihn nicht"""
        lage = Lage(Orte(dict(hybrid=dict(wine='/w')), Path('/nirgends')), dict(geraet=von_chip('M4 Pro', 16, 24), optionen={}))
        gesehen = set()
        for mehr in (dict(console='s'), dict(console='x'), dict(version='original')):
            z = fenster.aufbauen(lage, dict(o.STANDARD, **mehr))
            [satz], knopf = [t for t in z.values() if isinstance(t, str) and 'With FSR 4 I recommend Light' in t], next(q for q in z['options'] if q['id'] == 'fsr4')['get']
            self.assertEqual(satz.endswith(' With FSR 4 I recommend Light'+(': "%s" is on the tab Picture.' % knopf if knopf else '.')), True, (mehr, satz))
            gesehen.add(bool(knopf))
        self.assertEqual(gesehen, {True, False})

    def test_eine_fruehere_fassung(self):
        """"Go back to previous version" bringt vielleicht ein Programm, das die kleinen Groessen nicht kennt. Dann wird keine empfohlen"""
        for (chip, kerne, gb), (alt, neu, ohne_fsr4) in CHIPS.items():
            lage = Lage(Orte({}, Path(PRIVATES.name)), dict(geraet=von_chip(chip, kerne, gb), optionen={}))
            sperre = lage.sperre
            lage.sperre = lambda n, w, wahl: 'zu alt' if n == 'inner' and w in KLEIN else sperre(n, w, wahl)
            self.assertEqual(profile.fuer(lage)[0], alt if neu in KLEINE_PROFILE else neu, chip)

    def test_wer_noch_classic_hat(self):
        """Classic gibt es nicht mehr. War nur das eingerichtet, fuehrt das Fenster zu Setup. Zu altes macOS hat Vorrang: Dort hilft Setup nicht"""
        nein = dict(hybrid=dict(id='hybrid', geht='nein', grund='Needs macOS 27.'))
        nur, beide = dict(klassisch=dict(wine='/w')), dict(klassisch=dict(wine='/w'), hybrid=dict(wine='/h'))
        with tempfile.TemporaryDirectory() as d:
            for daten, pruefung, satz in ((nur, {}, 'This Mac was set up with Classic, which is no longer part of HybridMac. Run Setup once'), (nur, nein, 'HybridMac cannot start here. Needs macOS 27.'),
                                          (beide, {}, ' is missing'), ({}, {}, 'This Mac is not set up yet.')):
                lage = Lage(Orte(daten, Path(d)), dict(geraet=geraet('M5 16'), optionen=pruefung))
                self.assertIn(satz, lage.start_fehlt(o.STANDARD), (daten, pruefung))
                self.assertEqual((lage.orte.da, fenster.aufbauen(lage, o.STANDARD)['setup']['done']), (daten is beide,)*2)

    def test_was_im_eigenen_ordner_liegt(self):
        """Den Raytracing-Satz, den das Einrichten hier gebaut hat, nennt niemand einen privaten Ordner"""
        with tempfile.TemporaryDirectory() as d:
            o_ = Path(d)/'nur-lokal/ersatz'
            o_.mkdir(parents=True)
            (o_/'0.compute.dxil').touch()
            self.assertEqual(Orte({}, Path(d)).eigenes(), ['ray tracing programs'])
            (o_/'gebaut.json').touch()
            self.assertEqual(Orte({}, Path(d)).eigenes(), [])

    def test_korrekturen(self):
        """Ohne die Korrekturen fuer Wasser und Nebel steht da, was man sieht und was hilft. Zurueck bei einer Version, die sie nicht kennt, hilft Setup nicht"""
        with tempfile.TemporaryDirectory() as d:
            exe, p = Path(d)/'winmac.exe', Path(d)/'nur-lokal/korrekturen/korrekturen.txt'
            p.parent.mkdir(parents=True)
            for kennt, da, satz in ((True, False, 'Setup can get them.'), (False, False, 'Setup can get them.'), (False, True, 'This version does not know the fixes'), (True, True, '')):
                exe.write_bytes(b'MZ '+b'WINMAC_CODE_FIXES'*kennt)
                p.write_text('x') if da else p.unlink(missing_ok=True)
                lage = Lage(Orte(dict(hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=geraet('M5 Pro 24'), optionen={}))
                e, a = u.bauen(o.STANDARD, lage)
                self.assertEqual((e.get('WINMAC_CODE_FIXES'), a['korrekturen']), (u.win(p.resolve()), True) if kennt and da else (None, False))
                gesagt = [s for s in u.unterschiede(lage, a) if 'water and fog' in s]
                self.assertEqual((len(gesagt), all(satz in s and 'coloured specks' in s for s in gesagt)), (int(bool(satz)), True), gesagt)

    def test_liste_zum_ueberlappen(self):
        """Welche Programme sich ueberlappen duerfen: eine eigene Liste geht vor, die der Werkstatt gilt nur, wenn jemand genau sie angesehen hat, und noch
        nicht auf M3 und M4"""
        sys.path.append(str(HIER.parents[1]/'shader-werkstatt'))
        import ueberlappung
        with tempfile.TemporaryDirectory() as d:
            d = Path(d).resolve()
            eigene, liste = d/'nur-lokal/schattenliste.txt', d/'speicher/chip'/ueberlappung.NAME
            (liste.parent/'Warmcache').mkdir(parents=True)
            eigene.parent.mkdir()
            (eigene.parent/'titel.toml').touch()

            def nimmt(chip='M5 Pro 24'):
                lage = Lage(Orte(dict(hybrid=dict(warmcache=str(liste.parent/'Warmcache'))), d), dict(geraet=geraet(chip), optionen={}))
                x = u.bauen(o.STANDARD, lage)[0].get('WINMAC_M4_SHADOW_LISTEN')
                self.assertEqual([str(p) for p in zaun.darf_lesen(lage, o.STANDARD)[1] if p in (eigene, liste)], [x] if x else [])
                return x
            self.assertIsNone(nimmt())
            summe = ueberlappung.write(liste, {'a'*16: 'depth', 'b'*16: 'pick'})
            self.assertIsNone(nimmt())
            with mock.patch.object(ueberlappung, 'PROVEN', (summe,)):
                self.assertEqual([nimmt(c) for c in MACS], [None if MACS[c][1] == 1009 else str(liste) for c in MACS])
                eigene.write_text('')
                self.assertEqual({nimmt(c) for c in MACS}, {str(eigene)})
                eigene.unlink()
                ueberlappung.write(liste, {'a'*16: 'depth'})
                self.assertIsNone(nimmt())

    def test_ohne_den_privaten_ordner(self):
        """Die meisten haben ihn nicht. Dann darf kein Profil und kein Satz etwas versprechen, was ohne ihn nicht geht: kein FSR 4, kein 1440p aus
        1472x828 und mit Series X kein MetalFX. Der Wunsch bleibt gemerkt, mit dem Ordner gilt er wieder ganz."""
        for name in MACS:
            allein, voll = mac(name, privat=False), mac(name)
            for kennung in profile.PROFILE:
                for fsr4 in ('on', 'off'):
                    wunsch = dict(profile.anwenden(kennung, o.STANDARD), fsr4=fsr4)
                    z = fenster.aufbauen(allein, wunsch)
                    wo, wahl, x = (name, kennung, fsr4), z['choice'], z['choice']['console'] == 'x'
                    klein = kennung in KLEINE_PROFILE           # sie rechnen als Series S, dafuer braucht es keine Angaben zum Spiel
                    self.assertEqual((wahl['output'], wahl['inner'], wahl['fsr4'], z['wish']), ('1080p', '960x544' if klein else '1280x720', 'off', wunsch), wo)
                    self.assertEqual(z['size'].split('. ')[:2], ['Rendered at 960 × 544, shown at 1920 × 1080', 'Softer, with 43 % fewer pixels than 1280 × 720'] if klein else
                                     ['Rendered at 1280 × 720, shown at 1920 × 1080', 'More pixels show more and cost time.'], wo)
                    e, a = u.bauen(wahl, allein)
                    self.assertEqual((a['innen'], e['WINMAC_FSR4']), ((960, 544) if klein else (1280, 720), '0'), wo)
                    self.assertEqual({p['tested'] for p in z['profiles']}, {False}, wo)
                    merk = next(q for q in z['options'] if q['id'] == 'fsr4')['remark']
                    self.assertEqual('uses its own upscaler' in merk, x, wo)
                    self.assertEqual(any(s.startswith('Output: 1080p. 1440p rendered at 1472 × 828 needs the title notes') for s in z['notes']), kennung == 'max' and x, wo)
                    self.assertEqual(o.angepasst(wunsch, voll)[0]['output'], '1440p' if kennung == 'max' and x else '1080p', wo)
            gesagt = [profile.empfehlung(geraet(name), False)[1]]+[profile.notiz(k, False) for k in profile.PROFILE]
            for satz in gesagt+z['notes']+[q['remark'] for q in z['options']]:                    # wer keinen hat, soll nirgends "your private folder" lesen
                self.assertNotRegex(satz, r'your private folder|nur-lokal')
            for satz in gesagt:
                self.assertNotRegex(satz, r'room for 1440p|More picture|my test drives\.|24 GB\.$')
                self.assertTrue('MetalFX does' not in satz and ('1440p' not in satz or 'needs title notes, which are not part of this project' in satz), satz)
        z = fenster.aufbauen(mac('M5 Pro 24'), o.STANDARD)
        self.assertEqual([p['label'] for p in z['profiles'] if p['id'] in ('standard', 'max')], ['Tested', 'Estimate, not tested yet'])

    def test_mit_den_notizen_von_setup(self):
        """Ohne privaten Ordner, aber mit den Angaben zum Spiel, die Setup holt, geht auf jedem Mac dasselbe wie mit eigenen: FSR 4, MetalFX und 1440p aus
        1472x828 mit Series X. Nur dass es so noch niemand gefahren hat, steht dabei"""
        for name in MACS:
            geholt, eigen = mac(name, ordner=GEHOLT.name), mac(name)
            self.assertEqual(profile.empfehlung(geraet(name), geholt.notizen), profile.empfehlung(geraet(name)))
            for kennung in profile.PROFILE:
                for fsr4 in ('on', 'off'):
                    wunsch = dict(profile.anwenden(kennung, o.STANDARD), fsr4=fsr4)
                    z, soll = fenster.aufbauen(geholt, wunsch), fenster.aufbauen(eigen, wunsch)
                    self.assertEqual([z[n] for n in ('choice', 'wish', 'size', 'notes')], [soll[n] for n in ('choice', 'wish', 'size', 'notes')], (name, kennung, fsr4))
        self.assertEqual(o.angepasst(o.STANDARD, mac(ordner=GEHOLT.name)), (o.STANDARD, []))
        gefahren = o.GEHOLTE_NOTIZEN_GEFAHREN
        for lage, stand, schild in ((mac(), o.TESTED, 'Tested'), (mac(ordner=GEHOLT.name), o.TESTED if gefahren else o.UNTESTED, 'Tested' if gefahren else 'Not tested yet with the title notes from Setup')):
            self.assertEqual((o.stand('fsr4', 'on', o.STANDARD, lage)[0], [p['label'] for p in fenster.aufbauen(lage, o.STANDARD)['profiles'] if p['id'] == 'standard']), (stand, [schild]))

    def test_welche_notizen_das_spiel_bekommt(self):
        """Eine eigene titel.toml geht immer vor und wirkt genau wie bisher. Mit beiden reichen die Schranken des Spiels: Jede nennt die Programme, nach denen es
        eine vergisst"""
        with tempfile.TemporaryDirectory() as d:
            nur, woanders = Path(d).resolve()/'nur-lokal', Path(d).resolve()/'woanders'
            eigene, geholte = nur/'titel.toml', nur/'notizen/titel.toml'
            for p in (geholte, woanders/'titel.toml'):
                p.parent.mkdir(parents=True)
                p.write_text(GEHOLTE)
            exe = Path(d)/'winmac.exe'
            exe.write_bytes(NEUES_PROGRAMM)

            def lauf(**daten):
                lage = Lage(Orte(dict(daten, hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=geraet('M5 Pro 24'), optionen={}))
                e, a = u.bauen(o.STANDARD, lage)
                lesbar = [p for p in zaun.darf_lesen(lage, o.STANDARD)[1] if p and p.name == 'titel.toml']
                return e.get('WINMAC_TITLE_PROFILE'), e['WINMAC_METAL_SERIAL_COMPUTE'], lesbar, [s for s in u.unterschiede(lage, a) if 'title notes' in s]
            erwartet = lambda p: (u.win(p), '0', [p])
            for vorher, soll in ((lambda: None, geholte), (eigene.touch, eigene)):
                vorher()
                *ist, satz = lauf()
                self.assertEqual((tuple(ist), [s.startswith('The title notes from Setup are only a part') for s in satz]), (erwartet(soll), [True]*(soll == geholte)), satz)
            self.assertEqual(lauf(titel=str(woanders))[:3], erwartet(woanders/'titel.toml'))
            eigene.unlink()
            self.assertEqual(lauf(titel=str(woanders))[:3], erwartet(woanders/'titel.toml'))
            self.assertEqual(lauf(titel=str(nur/'weg'))[:3], erwartet(geholte))                              # der eigene Ort ist gerade nicht da
            geholte.unlink()
            *ist, satz = lauf()
            self.assertEqual((ist, len(satz), 'Setup can get the most important ones.' in satz[0]), ([None, 'direct', []], 1, True), satz)

    def test_1440p_selbst_gewaehlt(self):
        """Ohne die Angaben zum Spiel geht 1440p in seiner eigenen Groesse, wenn jemand es anklickt. Das steht dann auch da."""
        allein, voll = mac('M5 Max 64', privat=False), mac('M5 Max 64')
        for vorher in ('max', 'standard'):
            wunsch = profile.anwenden(vorher, o.STANDARD)
            for lage, innen in ((allein, 'game'), (voll, '1472x828')):
                klar = dict(output='1440p')
                neu = o.mitziehen(o.fertig(klar, wunsch), klar, lage, wunsch)
                self.assertEqual((neu['output'], neu['inner'], o.angepasst(neu, lage)[0]['output']), ('1440p', innen, '1440p'))
                zurueck = o.mitziehen(o.fertig(dict(output='1080p'), neu), dict(output='1080p'), lage)
                self.assertEqual((zurueck['output'], zurueck['inner']), ('1080p', '1280x720'))
        neu = o.angepasst(dict(o.STANDARD, output='1440p', inner='game'), allein)[0]
        self.assertEqual(u.bauen(neu, allein)[1]['innen'], (1707, 960))
        self.assertEqual(o.stand('output', '1440p', neu, allein), (o.UNTESTED, 'Nobody has run 1440p rendered at the size the game picks yet.'))
        self.assertEqual(o.mitziehen(dict(neu, inner='1472x828'), dict(output='1440p', inner='1472x828'), allein)['inner'], '1472x828')      # ausdruecklich: Fehler, nicht still

    def test_fruehere_namen(self):
        """Zwei Profile hiessen bis zum ersten Update wie die Fassung "Classic". Wer sie noch so ruft, bekommt dasselbe Profil."""
        self.assertEqual([p['name'] for p in profile.PROFILE.values()], ['Standard', 'Max', 'Compact', 'Light', 'MetalFX Max', 'MetalFX', 'Basic', 'Basic Light'])
        for alt, neu in profile.FRUEHER.items():
            for worte in (['show', '--profile', alt], ['state', '--profile', alt]):
                self.assertEqual(starter.parser().parse_args(worte).profile, neu)

    def test_nur_standard_ist_geprueft(self):
        self.assertEqual([k for k, p in profile.PROFILE.items() if p['tested']], ['standard'])
        self.assertEqual(profile.PROFILE['standard']['settings'], {n: o.STANDARD[n] for n in o.IM_PROFIL})
        for p in profile.PROFILE.values():
            self.assertEqual(set(p['settings']), set(o.IM_PROFIL))
            self.assertEqual(o.fertig(p['settings']), dict(o.STANDARD, **p['settings']))
            self.assertNotRegex(p['note'], r'(?i)\d+ ?fps')         # nie eine Bildrate versprechen

    def test_jede_aenderung_macht_custom(self):
        self.assertEqual(profile.profil_von(dict(o.STANDARD, traffic=0.55)), 'custom')
        self.assertEqual(profile.profil_von(dict(o.STANDARD, controller='xbox', log='on')), 'standard')

    def test_gegen_die_geraetepruefung(self):
        """Dieselben Macs mit den Antworten der echten Geraetepruefung (tools/einrichten/geraet.py)."""
        try:
            import geraet as g
        except ImportError:
            self.skipTest('tools/einrichten/geraet.py fehlt')
        if not hasattr(g, 'annahme') and not hasattr(g, 'main'):
            self.skipTest('andere Fassung der Geraetepruefung')
        import subprocess as sp
        for name, erwartet in EMPFOHLEN.items():
            chip, familie, klasse, gb = MACS[name]
            if familie is None:
                continue
            r = sp.run([sys.executable, '-I', '-B', g.__file__, '--json', '--assume', '%s,%d,27.2.1' % (chip, gb)], capture_output=True, text=True)
            z = json.loads(r.stdout.strip().splitlines()[-1])
            self.assertEqual((z['geraet']['familie'], z['geraet']['klasse']), (familie, klasse), name)
            self.assertEqual(profile.empfehlung(dict(z['geraet'], gpu_kerne=KERNE[name]))[0], erwartet, name)      # seine Kerne kennt nur ein echter Mac
            lage = Lage(Orte({}, Path(PRIVATES.name)), dict(geraet=z['geraet'], optionen={x['id']: x for x in z['optionen']}))
            self.assertEqual(o.fehler(profile.anwenden(erwartet, o.STANDARD), lage), [], name)


class Werkstatt(unittest.TestCase):
    """Die Shader-Werkstatt uebersetzt mit den Schaltern aus `starter.py env --json`. Sie muessen zu dem passen, was hier wirklich startet."""

    def schalter(self, name, programme, *worte, gemerkt=None):
        with tempfile.TemporaryDirectory() as d, contextlib.redirect_stdout(io.StringIO()) as aus:
            if gemerkt:
                (Path(d)/'auswahl.json').write_text(json.dumps(dict(o.STANDARD, **gemerkt)))
            ort = Path(d).resolve()/'nur-lokal/ersatz'
            ort.mkdir(parents=True)
            for i in range(programme):
                for art in ('dxil', 'views'):
                    (ort/('%016x.compute.%s' % (i, art))).touch()
            lage = Lage(Orte(dict(hybrid=dict(exe='x')), Path(d).resolve()), dict(geraet=geraet(name), optionen={}))      # schon eingerichtet
            args = starter.parser().parse_args(['umgebung', '--json', *worte])
            with mock.patch.object(starter.Lage, 'lesen', return_value=lage):
                self.assertEqual(args.los(args), 0)
        return json.loads(aus.getvalue())

    def test_reihenfolge_der_rechenschritte(self):
        """Ohne Angaben zum Spiel weiss niemand, nach welchen Programmen das Spiel eine Schranke vergisst. Dann bekommt jeder direkte Schritt mit
        einem anderen Programm eine (direct), auf keinen Fall gar keiner (0): Damit wurde im Original das Bild weiss. Die Angaben von Setup nennen das Programm, also
        reichen damit die Schranken des Spiels. Gegen den Stau bei Haaren hilft beides nicht, das macht winmac.exe selbst (pipeline/metal.rs, ordered_after_locks)"""
        for name, programme in (('M5 Pro 24', 64), ('M1 16', 0)):
            self.assertEqual(self.schalter(name, programme)['WINMAC_METAL_SERIAL_COMPUTE'], 'direct')
        self.assertEqual(u.bauen(o.STANDARD, mac())[0]['WINMAC_METAL_SERIAL_COMPUTE'], '0')
        # Mit "Go back to previous version" gehoert ein aelteres winmac.exe zu diesem Starter. Das setzt die Schranke noch nicht, also bleibt alles nacheinander.
        # Das vorige setzt sie, aber sonst keine einzige, wenn es die Angaben ablehnt (andere Version des Spiels): Es bleibt mit ihnen bei direct
        with tempfile.TemporaryDirectory() as d:
            exe, geholt = Path(d).resolve()/'winmac.exe', Path(d).resolve()/'nur-lokal/notizen/titel.toml'
            geholt.parent.mkdir(parents=True)
            for programm, notiz, soll in ((b'MZ an older one', None, '1'), (b'MZ an older one', GEHOLTE, '1'), (NEUES_PROGRAMM, None, 'direct'), (NEUES_PROGRAMM, GEHOLTE, '0'),
                                          (VORIGES_PROGRAMM, None, 'direct'), (VORIGES_PROGRAMM, GEHOLTE, 'direct'),
                                          (NEUES_PROGRAMM, 'format = 1\n', 'direct'), (NEUES_PROGRAMM, '', 'direct')):
                exe.write_bytes(programm)
                geholt.unlink(missing_ok=True)
                if notiz is not None:
                    geholt.write_text(notiz)
                lage = Lage(Orte(dict(hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=geraet('M5 Pro 24'), optionen={}))
                self.assertEqual(u.bauen(dict(o.STANDARD, fsr4='off', inner='1280x720'), lage)[0]['WINMAC_METAL_SERIAL_COMPUTE'], soll, (programm, notiz))
        rust = (Path(u.__file__).resolve().parents[3]/'crates/winmac-gpu/src/pipeline/metal.rs').read_text(encoding='utf-8')
        self.assertIn(u.OHNE_ANGABEN, rust)      # heisst der Satz dort anders, bekaeme kein Programm mehr die 0

    def test_tabellen_am_stueck_nur_mit_diesem_programm(self):
        """Nach dem Update mit "Later" oder nach "Go back to previous version" laeuft ein aelteres winmac.exe unter diesem Starter. Es nimmt die zwei Schalter fuer
        die Tabellen auch, kann damit aber einen Platz verlieren. Darum bekommt es sie nicht"""
        with tempfile.TemporaryDirectory() as d:
            exe = Path(d).resolve()/'winmac.exe'
            lage = lambda: Lage(Orte(dict(hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=geraet('M5 Pro 24'), optionen={}))
            nimmt = lambda: [u.bauen(dict(o.STANDARD, fsr4='off', inner='1280x720'), lage())[0].get(n) for n in u.TABELLEN]
            self.assertEqual(nimmt(), ['1', 'close'])       # noch keins da: das, was Setup gleich baut
            for programm, soll in ((b'MZ WINMAC_SLOT_BULK WINMAC_SLOT_LATE ... made as lists close, the rest at the submission', [None, None]),
                                   (b'MZ ... the rest at the submission ('+u.EINE_LISTE.encode()+b')', ['1', 'close'])):
                exe.write_bytes(programm)
                self.assertEqual(nimmt(), soll, programm)
        rust = (Path(u.__file__).resolve().parents[3]/'crates/winmac-gpu/src/descriptor/bulk.rs').read_text(encoding='utf-8')
        self.assertIn('the submission ('+u.EINE_LISTE+')', rust)      # heisst der Satz dort anders, bekaeme kein Programm mehr die Schalter

    def test_der_speicher_der_shader_behaelt_seinen_namen(self):
        """Der Ordner mit den uebersetzten Shadern heisst nach dem Text von shader_cache.rs, die Liste der fertigen Pipelines gilt fuer den von host.rs und library.rs.
        Aendert sich darin ein einziges Wort, auch nur in einem Kommentar, bereitet jeder Mac nach dem Update alle Shader noch einmal vor. Fast alles laesst sich
        anderswo tun, zum Beispiel in pipeline.rs, wo der Shader geholt wird"""
        ordner = Path(u.__file__).resolve().parents[3]/'crates/winmac-gpu/src'
        soll = {'shader_cache.rs': 60423, 'pipeline/host.rs': 57011, 'pipeline/library.rs': 90884}
        self.assertEqual({n: int(hashlib.sha256((ordner/n).read_bytes()).hexdigest(), 16) % 99991 for n in soll}, soll)

    def test_texturen_ab_m5(self):
        """Ab dieser Familie laesst die Bruecke in den Shadern weg, um wie viel schaerfer das Spiel seine Texturen haben will, und der Sampler bekommt es gesagt. Der Starter, die
        Bruecke und unser Programm (fuer sein Protokoll) muessen dieselbe Grenze haben, sonst waeren die Texturen auf einem Chip wieder weich"""
        for name, (_, familie, _, _) in MACS.items():
            e = u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off'), mac(name))[0]
            self.assertEqual(e.get('WINMAC_M4_LODBIAS'), '1' if familie and familie >= M5 else None, name)
            # Was das Spiel an der zweiten Stelle verlangt, haengt an seiner Bildgroesse, nicht am Chip: Jeder bekommt es, bei jeder Ausgabe und mit jedem Hochrechner
            for ausgabe, fsr4 in itertools.product(o.AUSGABE, ('on', 'off')):
                e = u.bauen(dict(o.STANDARD, output=ausgabe, inner='game', raytracing='off', fsr4=fsr4), mac(name))[0]
                self.assertEqual(e.get('WINMAC_SECOND_LODBIAS'), 'full', (name, ausgabe, fsr4))
        # Bis zum M4 fehlt der Wert in einem Teil der Shader. Kann der Sampler ihn doch, sagt das der Treiber, und dann bekommt er ihn. Sagt der nein oder nichts, bleibt es, wie es war
        for name, sagt, soll in (('M4 Max 48', True, '1'), ('M4 16', False, None), ('M3 Pro 18', None, None), ('M5 Pro 24', None, '1'), ('M5 16', False, '1')):
            lage = mac(name)
            lage.geraet.update({} if sagt is None else {'sampler_bias': sagt})
            e = u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off'), lage)[0]
            self.assertEqual((e.get('WINMAC_M4_LODBIAS'), e['WINMAC_SECOND_LODBIAS']), (soll, 'full'), (name, sagt))
        for datei, zeile in (('tools/macos/metal-bridge.sh', 'if (family < %d) flags |= 8 | 32;'), ('crates/winmac-gpu/src/descriptor/metal.rs', 'Some(..%d) => "the shaders"')):
            self.assertIn(zeile % M5, (HIER.parents[2]/datei).read_text(encoding='utf-8'))

    def test_strahlen_mit_einer_bruecke_von_vorher(self):
        """Nach einem Update mit "Later" startet dieser Starter noch die Bruecke von davor. Den neuen Wert kennt die nicht und taete auf M3 und M4 dann gar nichts: Sie bekommt den, den sie kennt"""
        satz = 'that began with something else is parted ahead of it'
        self.assertIn(satz, (HIER.parents[2]/'tools/metal/bridge/ray-start.h').read_text(encoding='utf-8'))
        with tempfile.TemporaryDirectory() as d:
            so = Path(d)/'bruecke/aarch64-unix/winmac_metal.so'
            so.parent.mkdir(parents=True)
            for text, soll in (('WINMAC_M4_RAY_START=%d: a program that traces rays', '5'), (satz, '6')):
                so.write_text(text)
                self.assertEqual(Fassung(dict(bruecke=str(so.parents[1]))).strahlen_weg(), soll)
        self.assertEqual(Fassung({}).strahlen_weg(), '6')
        for weg, (name, (_, familie, _, _)) in itertools.product('56', MACS.items()):
            lage = mac(name)
            lage.merker['strahlen_weg'] = weg
            e = u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off'), lage)[0]
            self.assertEqual((e.get('WINMAC_M4_RAY_START'), e.get('WINMAC_M4_RAY_START_AFTER_ERROR')), (weg, '8') if familie == 1009 else (None, None), name)

    def test_was_die_ferne_weich_macht(self):
        """Ab Werk steht kein Schalter da: Es bleibt das Bild des Spiels. "Off" setzt genau den einen, auf jedem Mac, und ein aelteres Programm bietet es nicht an. In keinem Profil, und der
        Benchmark misst wie bisher"""
        self.assertEqual(([o.STANDARD[n] for n in o.WEICH], [benchmark.FEST[n] for n in o.WEICH]), (['on']*3, ['on']*3))
        self.assertEqual([k for k, p in profile.PROFILE.items() if set(o.WEICH) & set(p['settings'])], [])
        schalter = {n: 'WINMAC_'+n.upper() for n in o.WEICH}
        quelle = (HIER.parents[2]/o.EFFEKTE).read_text(encoding='utf-8')
        for name in MACS:
            grund = dict(o.STANDARD, raytracing='off', fsr4='off')
            ohne = u.bauen(grund, mac(name))[0]
            self.assertFalse(set(schalter.values()) & set(ohne), name)
            for n, s in schalter.items():
                mit = u.bauen(dict(grund, **{n: 'off'}), mac(name))[0]
                self.assertEqual({k: w for k, w in mit.items() if ohne.get(k) != w}, {s: '0'}, (name, n))
                self.assertIn('=> "%s"' % s, quelle)
        with tempfile.TemporaryDirectory() as ort:
            exe = Path(ort)/'winmac.exe'
            for inhalt, soll in ((b'WINMAC_DISTANCE_BLUR', ''), (b'WINMAC_ANISOTROPY', AELTER)):
                exe.write_bytes(inhalt)
                self.assertEqual(Fassung(dict(exe=str(exe))).ohne_schaerfe(), soll)
        self.assertEqual(Fassung({}).ohne_schaerfe(), '')

    def test_hell_oder_dunkel_wie_das_fenster(self):
        """Mond und Sonne oben im Fenster: Das Menue im Spiel sieht genauso aus. Solange dort niemand geklickt hat, und im Terminal, steht kein Schalter da, und es ist wie macOS"""
        wahl = dict(o.STANDARD, raytracing='off', fsr4='off')
        with mock.patch.dict(os.environ):
            os.environ.pop('WINMAC_HYBRID_LOOK', None)
            ohne = u.bauen(wahl, mac('M5 Pro 24'))[0]
            self.assertNotIn('WINMAC_MENU_LOOK', ohne)
            for vom_fenster, soll in (('light', {'WINMAC_MENU_LOOK': 'light'}), ('dark', {'WINMAC_MENU_LOOK': 'dark'}), ('', {}), ('blau', {})):
                os.environ['WINMAC_HYBRID_LOOK'] = vom_fenster
                mit = u.bauen(wahl, mac('M5 Pro 24'))[0]
                self.assertEqual({k: w for k, w in mit.items() if ohne.get(k) != w}, soll, vom_fenster)
        quelle = lambda p: (HIER.parents[2]/p).read_text(encoding='utf-8')
        self.assertIn('getenv("WINMAC_MENU_LOOK")', quelle('tools/metal/bridge/hybrid-menu.h'))
        self.assertIn('"WINMAC_HYBRID_LOOK": look()', quelle('tools/starter/app/Core.swift'))
        self.assertIn('look == "dark" ? NSAppearance(named: .darkAqua) : look == "light" ? ', quelle('tools/starter/app/Panels.swift'))
        self.assertIn('{ Daylight.show(Outside().kept(Daylight.key)) }', quelle('tools/starter/app/Installer.swift'))        # schon vor dem ersten Fenster

    def test_dunkle_ecken(self):
        """Ab Werk 100 %, und dann steht kein Schalter da. Sonst genau der eine, mit dem Anteil. Ein aelteres Programm bekommt den Regler nicht. In keinem Profil, und der Benchmark misst wie bisher"""
        self.assertEqual((o.STANDARD['vignette'], benchmark.FEST['vignette']), (100, 100))
        r = o.NACH_ID['vignette'].regler
        self.assertEqual((r.von, r.bis, r.schritt, sorted(o.REIHE)), (0, 100, 5, sorted(o.NACH_ID)))
        self.assertIn('const NAME: &str = "WINMAC_VIGNETTE";', (HIER.parents[2]/'crates/winmac-gpu/src/vignette.rs').read_text(encoding='utf-8'))       # genau der, den das Programm liest
        self.assertEqual([k for k, p in profile.PROFILE.items() if 'vignette' in p['settings']], [])
        for name in MACS:
            grund = dict(o.STANDARD, raytracing='off', fsr4='off')
            ohne = u.bauen(grund, mac(name))[0]
            self.assertNotIn('WINMAC_VIGNETTE', ohne)
            for wert, soll in ((0, '0.00'), (5, '0.05'), (50, '0.50'), (95, '0.95')):
                mit = u.bauen(dict(grund, vignette=wert), mac(name))[0]
                self.assertEqual({k: w for k, w in mit.items() if ohne.get(k) != w}, {'WINMAC_VIGNETTE': soll}, (name, wert))
        self.assertEqual([o.wert_lesen('vignette', x) for x in ('0', '35', '40%', 100)], [0, 35, 40, 100])
        for falsch in ('-1', '101', 'off', 'nan'):
            self.assertRaises(ValueError, o.wert_lesen, 'vignette', falsch)
        self.assertEqual([o.marke('vignette', x, dict(o.STANDARD, vignette=x)) for x in (0, 95, 100)], ['untested', 'untested', ''])
        with tempfile.TemporaryDirectory() as ort:
            exe = Path(ort)/'winmac.exe'
            for inhalt, soll in ((b'WINMAC_VIGNETTE', ''), (b'WINMAC_DISTANCE_BLUR', AELTER)):
                exe.write_bytes(inhalt)
                self.assertEqual(Fassung(dict(exe=str(exe))).ohne_vignette(), soll)
        lage = mac('M5 Pro 24')
        for fehlt, da in (('', True), (AELTER, False)):
            lage.merker['ohne_vignette'] = fehlt
            self.assertEqual((lage.bietet('vignette', o.STANDARD), lage.bietet('heat_haze', o.STANDARD)), (da, True))

    def test_filter_der_texturen(self):
        """Ab Werk bekommt jeder Chip seine eigene Zahl, und die ist ein Mindestes: Wo das Spiel mehr will, bleibt es dabei. Eine Zahl, die jemand waehlt, gilt ueberall, und mit der Wahl
        des Spiels steht kein Schalter da. In keinem Profil, denn es haengt am Mac, und der Benchmark misst wie bisher. "trial soft" nimmt den Filter zurueck, auch einen selbst gewaehlten"""
        x = o.NACH_ID['texture_filter']
        self.assertEqual((o.STANDARD['texture_filter'], [w.name for w in x.werte]), ('auto', ['Automatic', "The game's choice", '2×', '4×', '8×', '16×']))
        self.assertEqual(([k for k, p in profile.PROFILE.items() if 'texture_filter' in p['settings']], benchmark.FEST['texture_filter']), ([], 'game'))
        # Das Fenster und GUIDE.md nennen dieselben Zahlen, und beide sagen, was unser Programm nie anfasst: Texturen, die das Spiel mit einer einzigen Probe liest
        lesen = lambda p: (HIER.parents[2]/p).read_text(encoding='utf-8')
        self.assertIn('filter & 0x180 != 0 || asked == 1 {', lesen('crates/winmac-gpu/src/title_samplers.rs'))
        for text in (x.text, lesen('GUIDE.md').replace('**', '')):
            self.assertIn('it asks for 2× to 16×. Automatic raises that to at least %s× on an M1 or M2, %s× on an M3 or M4 and %s× on an M5 or newer.' % u.KARTE['WINMAC_ANISOTROPY'], text)
            self.assertIn('Those that the game reads with a single sample stay as they are.', text)
        schalter = lambda wahl, lage: tuple(u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off', **wahl), lage)[0].get('WINMAC_ANISOTROPY'+n) for n in ('', '_EXACT'))
        for name, (_, familie, _, _) in MACS.items():
            lage, von_selbst = mac(name), ('4' if familie < M3 else '8' if familie < M5 else '16') if familie else None
            self.assertEqual({w.id: schalter(dict(texture_filter=w.id), lage) for w in x.werte},
                             {'auto': (von_selbst, None), 'game': (None, None), **{n: (n, '1') for n in ('2', '4', '8', '16')}}, name)
            zeile = next(z for z in fenster.aufbauen(lage, o.STANDARD)['options'] if z['id'] == 'texture_filter')
            self.assertEqual([w['name'] for w in zeile['values']][:2], ['Automatic'+(', %s×' % von_selbst if von_selbst else ''), "The game's choice"], name)
            for versuch in ('soft', 'as-before'):
                with mock.patch.object(u, 'versuch_gewaehlt', lambda _, v=versuch: v):
                    self.assertEqual([schalter(dict(texture_filter=w), lage)[0] for w in ('auto', '16')], ['0' if von_selbst else None, '0'], (name, versuch))

    def test_fertige_shader_gelten_nach_dem_update_weiter(self):
        """Die Shader-Werkstatt merkt sich, mit welchen Schaltern des Starters sie uebersetzt hat (kern.py, schalter_kennung). Kommt einer dazu oder aendert sich
        einer, muss nach dem Update jeder Mac alle Shader noch einmal vorbereiten: 23 Minuten auf einem M5 Pro, auf einem M1 weit mehr. Wird dieser Test rot und
        der Schalter aendert gar keinen Shader, gehoert er in kern.py zu NUR_FAHRT (neuer Schalter) oder zu WIE_FRUEHER (anderer Wert), nicht hierher"""
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        soll, ist, gewaehlt = {'M1 16': 65509, 'M3 Pro 18': 93716, 'M4 16': 36471, 'M4 Max 48': 85112, 'M5 Pro 24': 4204}, {}, dict(m5_shaders='on', traffic=1.5, sharpness=50)
        for name, gemerkt in itertools.product(soll, (None, gewaehlt)):
            e = {k: 'Ort' if str(v)[:2] in ('Z:', 'z:') or str(v).startswith('/') else str(v) for k, v in self.schalter(name, 64, '--fitted', gemerkt=gemerkt).items()}
            with tempfile.TemporaryDirectory() as d:
                w = object.__new__(werkstatt.Werkstatt)
                w.heim = Path(d)
                (w.heim/'schalter.json').write_text(json.dumps(e))
                with mock.patch.dict(os.environ, WINMAC_WERKSTATT_SCHALTER=str(w.heim/'schalter.json')):
                    zaehlt = w.schalter_kennung()
            ist[name, bool(gemerkt)] = int(hashlib.sha256(json.dumps(zaehlt, sort_keys=True).encode()).hexdigest(), 16) % 99991
        self.assertEqual({n: ist[n, False] for n in soll}, soll)
        # Von dem, was jemand im Fenster gewaehlt hat, zaehlt nur "M3/M4 Experimental Shader Speedup", und das nur, wo es das gibt: Dann sind es andere Shader
        self.assertEqual([n for n in soll if ist[n, True] != soll[n]], ['M3 Pro 18', 'M4 16', 'M4 Max 48'])
        # Einen Schalter bekam eine fruehere Fassung vor macOS 27.2 anders. Er zaehlt weiter wie damals.
        kennung = lambda e: w.schalter_kennung() if (w.heim/'schalter.json').write_text(json.dumps(e)) else None
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, WINMAC_WERKSTATT_SCHALTER=d+'/schalter.json'):
            w = object.__new__(werkstatt.Werkstatt)
            w.heim = Path(d)
            self.assertEqual(*(kennung(dict(WINMAC_GPU='metal', WINMAC_WATCH_SUBPAGES=x, WINMAC_X='1')) for x in '10'))
            self.assertNotEqual(*(kennung(dict(WINMAC_GPU='metal', WINMAC_WATCH_SUBPAGES='1', WINMAC_X=x)) for x in '10'))
            # Groesse, Bildrate, die Leiste mit den Tasten, das Aussehen des Menues und Zeitmarken aendern keinen Shader. Waehlt sie jemand, gilt sein Speicher weiter.
            neu = dict(WINMAC_RENDER_AT='1920x1080', WINMAC_FRAME_HZ='60', WINMAC_FRAME_HZ_NOW='1', WINMAC_INPUT_GUIDE='1', WINMAC_HYBRID_MENU='0', WINMAC_M4_FEW_MARKS='1', WINMAC_M4_SLOW_PASSES='1')
            self.assertEqual(kennung(dict(WINMAC_GPU='metal', WINMAC_X='1')), kennung(dict(WINMAC_GPU='metal', WINMAC_X='1', **neu)))
            # Auch kein Wert von "Frame generation" und keine Datei von Redstone
            with tempfile.TemporaryDirectory() as ort:
                ort, ist = Path(ort).resolve(), []
                (ort/'nur-lokal').mkdir()
                (ort/'nur-lokal/titel.toml').touch()
                for teil in ('fsr4/src', 'fsr4/build'):
                    (ort/'nur-lokal'/teil).mkdir(parents=True)
                for arten in (('off', 'on'), ('off', 'on', 'redstone')):
                    ist += [json.dumps(kennung(u.bauen(dict(o.STANDARD, frame_generation=art), mac(ordner=ort))[0]), sort_keys=True) for art in arten]
                    redstone_legen(ort)
            self.assertEqual((len(ist), len(set(ist)), 'REDSTONE' in ist[-1]), (5, 1, False))
            # Ebenso wenig, was der Chip fuer die Karte bekommt (umgebung.py, KARTE): Welcher Wert dort auch steht, die Shader gelten weiter
            for n, werte in u.KARTE.items():
                ohne = [{}]*(None in werte)
                self.assertEqual(len({json.dumps(kennung(dict(x, WINMAC_GPU='metal')), sort_keys=True) for x in ohne+[{n: w} for w in (*'0123', u.ABGEBEN, u.WARTEN)]}), 1, n)
            # Und nichts von dem, was Fassungen bis 2026-12-26-6 auf M3 und M4 nach zwei Aussetzern der Karte umstellten: Shader, die so vorbereitet wurden, gelten weiter
            grund = {**u.GRUND['grund'], **u.GRUND['umbauten'], **u.GRUND['strahlen']}
            frueher = dict(WINMAC_M4_RT_QUEUE2='0', WINMAC_M4_RT_NEBEN='0', WINMAC_M4_RT_TOPS='0', WINMAC_M4_RT_KETTE='0', WINMAC_METAL_BUF_HEAP_MB='64')
            self.assertEqual({n: werkstatt.WIE_SONST[n] for n in frueher}, {n: grund[n] for n in frueher})
            self.assertEqual(werkstatt.WIE_SONST['WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG'], grund['WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG'])       # mit --set geht er an (gesetzt.py)
            self.assertEqual({*werkstatt.WIE_SONST} - {*frueher}, {'WINMAC_M4_PASS_PROFILE', 'WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG', 'WINMAC_DRAIN_BEFORE', 'WINMAC_M4_K_DRAIN_EVENT', 'WINMAC_KEPT_MIPS_AUTO_MB', 'WINMAC_METAL_TARGET_EVICT',
                                                                       'WINMAC_TIME_STEP_MAX'})
            self.assertEqual(kennung(dict(WINMAC_GPU='metal', WINMAC_M4_PASS_PROFILE='0')), kennung(dict(WINMAC_GPU='metal', **u.HANGLOG, **{u.HANGORDNER: '/x'})))      # auch nicht `hanglog on`
            self.assertEqual(kennung(dict(WINMAC_GPU='metal', WINMAC_M4_PASS_PROFILE='0')), kennung(dict(WINMAC_GPU='metal', **u.SPEEDLOG)))     # und `speedlog on`
            for n, wert in frueher.items():
                self.assertEqual(kennung(dict(WINMAC_GPU='metal', **{n: wert})), kennung(dict(WINMAC_GPU='metal', **{n: grund[n]})), n)
                self.assertNotIn(n, kennung(dict(WINMAC_GPU='metal')))        # ohne Raytracing fehlen sie, und so bleibt es
            # Auch nicht, was jemand mit "trial" ausprobiert. Nur zwei sind gerade dafuer da: Fuer sie werden alle Shader neu gemacht, und der Satz dazu sagt es
            for name, (schalter, *_) in u.VERSUCHE.items():
                gleich = kennung(dict(WINMAC_GPU='metal', **schalter)) == kennung(dict(WINMAC_GPU='metal', **{n: grund[n] for n in schalter if n in grund}))
                self.assertEqual(gleich, name not in ('checks', 'single-reads'), schalter)
            # Auch nicht, dass ein Mac mit 24 GB die Programme des Spiels auf der Platte haelt. Unter 20 GB zaehlte der Schalter immer schon, dort bleibt er
            self.assertEqual(kennung(dict(WINMAC_GPU='metal')), kennung(dict(WINMAC_GPU='metal', WINMAC_SPILL_SHADERS='1')))
            self.assertIn('WINMAC_SPILL_SHADERS', kennung(dict(WINMAC_GPU='metal', **u.WENIG_SPEICHER)))
            # Und nicht, ob kaputte Ecken aus den Raytracing-Strukturen heraus bleiben
            self.assertEqual(kennung(dict(WINMAC_GPU='metal')), kennung(dict(WINMAC_GPU='metal', WINMAC_M4_RT_ECKEN='1', WINMAC_M4_RT_NIE='1', WINMAC_M4_RAY_START='6', WINMAC_M4_RAY_START_AFTER_ERROR='8')))

    def test_karte(self):
        """Was jeder Chip fuer die Grafikkarte bekommt, steht in einer Tabelle, und nur dort: Wer einen Wert aendert, hat ihn fuer jede Wahl geaendert. Rechts steht dasselbe wie in
        grundschalter.json, denn das bekommt ein Chip, den der Starter nicht kennt. Und in der Anleitung steht dieselbe Tabelle"""
        grund, text = {**u.GRUND['grund'], **u.GRUND['umbauten']}, (HIER.parents[2]/'docs/tuning.md').read_text(encoding='utf-8')
        self.assertEqual({n: w[2] for n, w in u.KARTE.items() if n in grund}, {n: grund[n] for n in u.KARTE if n in grund})
        for (name, (_, familie, _, gb)), strahlen in itertools.product(MACS.items(), ('on', 'off')):
            e = u.bauen(dict(o.STANDARD, raytracing=strahlen, fsr4='off'), mac(name))[0]
            soll = {n: (w[0] if familie < M3 else w[1] if familie < M5 else w[2]) if familie else grund.get(n) for n, w in u.KARTE.items()}
            soll.update(zip(('WINMAC_M4_VIS_ALIAS', 'WINMAC_METAL_ALIAS_OWN'), adressen(familie, gb)))      # das Einzige, was auch vom Speicher abhaengt
            soll.update(u.NUR_M1 if familie == 1007 else {})        # und das, worin sich ein M1 von einem M2 unterscheidet
            self.assertEqual({n: e.get(n) for n in u.KARTE}, soll, name)
        for n, werte in u.KARTE.items():
            self.assertIn('| `%s` | %s | ' % (n, ' | '.join('`%s`' % w if w else 'not set' for w in werte)), text)
        self.assertIn('and every M1 gets %s. ' % ' and '.join('`%s=%s`' % x for x in u.NUR_M1.items()), text)

    def test_wenig_speicher(self):
        """Ein M1 oder M2 mit weniger als 24 GB bekommt bei den Adressen wieder, was er bis 2026-12-28-2 hatte: Eine Adresse fuer jedes Byte kostet Grafikspeicher und war dort nur
        Vorsorge, denn er verfolgt keine Strahlen (Issue 92). Sonst aendert der Speicher an der Tabelle nichts, und wo niemand weiss, wie viel es ist, gilt sie ganz"""
        for familie, gb in itertools.product((1007, 1008, M3, M5, 1011), (None, 8, 16, 18, 23, 24, 32, 96)):
            anders = {n: w for n, w in u.karte(familie, gb).items() if w != u.karte(familie)[n]}
            self.assertEqual(anders, {'WINMAC_M4_VIS_ALIAS': '1', 'WINMAC_METAL_ALIAS_OWN': None} if familie < M3 and gb and gb < 24 else {}, (familie, gb))
        self.assertEqual((u.karte(0), u.karte(0, 16)), ({}, {}))
        # Wo die Anleitung sagt, dass M1 bis M4 die eine Adresse haben, sagt sie auch, welche von ihnen nicht
        text = (HIER.parents[2]/'docs/tuning.md').read_text(encoding='utf-8')
        stellen = [z for z in re.split(r'\n\n|\n(?=\|)', text) if re.search(r'M1\s+to\s+M4\s+(?:get|have|do)\b', z) and re.search(r'(?i)one[- ]address|VIS_ALIAS=3|^\| `3` \| Only those', z)]
        self.assertEqual((len(stellen), [z[:80] for z in stellen if '24 GB' not in z]), (5, []))
        self.assertIn('**An M1 or M2 with less than 24 GB does not get it** and has `WINMAC_M4_VIS_ALIAS=%s` again' % u.KNAPP['WINMAC_M4_VIS_ALIAS'], text)

    def test_alte_bilder_werden_bis_m4_nur_gezaehlt(self):
        """Dass Bilder den Grafikspeicher verlassen, hat auf M1 bis M4 noch niemand gesehen, und ein Teil davon ist dort anders gemacht als auf einem M5. Darum
        zaehlt es dort nur, mit jeder Wahl. Jeder Mac steht hier einzeln, damit niemand es nebenbei umstellt, und die fertigen Shader gelten ueberall weiter"""
        soll = {'M1 16': 'count', 'M2 Max 32': 'count', 'M3 Pro 18': 'count', 'M4 16': 'count', 'M4 Max 48': 'count', 'M5 16': '1', 'M5 24': '1', 'M5 Pro 24': '1', 'M5 Max 36': '1', 'M5 Max 64': '1',
                'M6 Max 64': '1', 'unknown': '1'}
        n = 'WINMAC_METAL_TARGET_EVICT'
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        self.assertEqual({*soll}, {*MACS})
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, WINMAC_WERKSTATT_SCHALTER=d+'/schalter.json'):
            w = object.__new__(werkstatt.Werkstatt)
            w.heim, w.ordner = Path(d), Path(d)
            kennung = lambda e: w.schalter_kennung() if (w.heim/'schalter.json').write_text(json.dumps(e)) else None
            for (name, wert), strahlen, bilder in itertools.product(soll.items(), ('on', 'off'), ('on', 'off')):
                e = u.bauen(dict(o.STANDARD, raytracing=strahlen, frame_generation=bilder, fsr4='off'), mac(name))[0]
                self.assertEqual(e[n], wert, (name, strahlen))
                # Bis 2026-12-29 stand ueberall die 1. Mit dem, was ein Mac heute bekommt, ist die Kennung der Werkstatt dieselbe, also braucht niemand noch einmal "Make native"
                self.assertEqual(kennung(e), kennung(dict(e, **{n: '1'})), (name, strahlen))
                self.assertEqual(kennung(e)[n], '1')
        rust = lambda p: (HIER.parents[2]/'crates/winmac-gpu/src/metal'/p).read_text(encoding='utf-8')
        self.assertIn('Some(v) if v == "%s" => Evict::Count' % soll['M1 16'], rust('ended.rs'))      # das Wort, auf das unser Programm hoert. Jedes andere ausser der 0 liesse sie gehen
        self.assertIn('Evict::asked(std::env::var_os("%s").as_deref())' % n, rust('texture.rs'))

    def test_die_empfehlung_braucht_keine_neuen_shader(self):
        """Wer von der frueheren Empfehlung zur neuen wechselt, spielt mit seinen fertigen Shadern weiter: Die Werkstatt sieht bei jedem Chip dieselben Schalter, gleich welches Profil gewaehlt ist"""
        for name, neu in EMPFOHLEN.items():
            ist = [self.schalter(name, 64, '--fitted', gemerkt=x) for x in (None, *(profile.PROFILE[k]['settings'] for k in {neu, profile.fruehere(geraet(name)) or neu, *KLEINE_PROFILE}))]
            for e in ist:
                for k, w in e.items():
                    e[k] = 'Ort' if str(w)[:2] in ('Z:', 'z:') or str(w).startswith('/') else w
            self.assertEqual([e for e in ist if e != ist[0]], [], name)

    def test_uhr_des_spiels(self):
        """Unter 15 echten Bildern je Sekunde lief das Spiel langsamer als die Uhr, denn mit jedem Bild ging seine eigene hoechstens 1/15 s weiter. Jeder Mac bekommt jetzt 0,1 s, mit jeder Wahl.
        Die fertigen Shader gelten weiter: Die Werkstatt sieht dieselbe Kennung wie mit dem leeren Wert von vorher. "trial as-before" nimmt es zurueck"""
        n = 'WINMAC_TIME_STEP_MAX'
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, WINMAC_WERKSTATT_SCHALTER=d+'/schalter.json'):
            w = object.__new__(werkstatt.Werkstatt)
            w.heim, w.ordner = Path(d), Path(d)
            kennung = lambda e: w.schalter_kennung() if (w.heim/'schalter.json').write_text(json.dumps(e)) else None
            for name, strahlen, art in itertools.product(MACS, ('on', 'off'), profile.PROFILE):
                e = u.bauen(dict(profile.anwenden(art, o.STANDARD), raytracing=strahlen), mac(name))[0]
                self.assertEqual(e[n], '0.1', (name, art))
                self.assertEqual((kennung(e), kennung(e)[n]), (kennung(dict(e, **{n: ''})), ''), (name, art))
            self.assertNotIn(n, kennung(dict(WINMAC_GPU='metal')))
        for name in MACS:
            with mock.patch.object(u, 'versuch_gewaehlt', lambda _: 'as-before'):
                self.assertEqual(u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off'), mac(name))[0][n], '', name)
        rust = (HIER.parents[2]/'crates/winmac-loader/src/time_step.rs').read_text(encoding='utf-8')
        self.assertIn('pub const SWITCH: &str = "%s";' % n, rust)
        self.assertRegex(rust, r'const LONGER: [^=]+= \[\n    \(0x[0-9a-f_]+, 0\.1\),')         # der kleinste, den es im Spiel gibt: Ein kleinerer waere derselbe

    def test_gruppenzahlen(self):
        """Wie ein Programm erfaehrt, wie viel es zu rechnen hat, haengt nur am Chip. Das gilt fuer jede Wahl, und kein "trial" stellt es nebenbei um."""
        n = 'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE'
        for name, (_, familie, _, _) in MACS.items():
            soll = u.karte(familie).get(n, u.GRUND['grund'][n])
            for strahlen in ('off', 'on') if familie and familie >= M3 else ('off',):
                wahl = dict(o.STANDARD, raytracing=strahlen, fsr4='off')
                self.assertEqual(u.bauen(wahl, mac(name))[0][n], soll, (name, strahlen))
                for versuch, (schalter, *_) in u.VERSUCHE.items():
                    with mock.patch.object(u, 'versuch_gewaehlt', lambda _, v=versuch: v):
                        self.assertEqual(u.bauen(wahl, mac(name))[0][n], schalter.get(n, soll), (name, strahlen, versuch))

    def test_haar_ohne_schloesser(self):
        """Den naechsten Wert je Bildpunkt behaelt die Grafikkarte erst ab einer bestimmten Familie mit einem eigenen Befehl, davor bleiben die Schloesser. Unser Programm und die
        Bruecke muessen dieselbe Grenze haben: Die Bruecke macht sonst keine Textur dafuer, oder Metal beendet das Spiel. Und kein Chip darunter bekommt den Schalter"""
        lesen = lambda p: (HIER.parents[2]/p).read_text(encoding='utf-8')
        programm = lesen('crates/winmac-gpu/src/hair_atomic.rs')
        ab = int(re.search(r'const FAMILY: u32 = (\d+);', programm)[1])
        self.assertIn('Err("the GPU family is below Apple%d (WINMAC_METAL_GPU_FAMILY)")' % (ab-1000), programm)         # daran sieht "trial atomic64", ob ein M2 es darf (umgebung.py, NUR_FUER)
        self.assertIn('format != MTLPixelFormatRG32Uint || gpu_family < %d;' % ab, lesen('tools/macos/metal-bridge.sh'))
        for name, (_, familie, _, _) in MACS.items():
            e = u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off'), mac(name))[0]
            self.assertTrue(e.get('WINMAC_HAIR_ATOMIC64', '0') == '0' or familie >= ab, name)

    def test_wie_viele_ihre_grenzpruefung_behalten(self):
        """Auf einem M5 wandeln wir Shader ohne Grenzpruefung um, bis auf die Programme in keep_bounds.rs. Wie viele es sind, steht an vier Stellen, in Ziffern oder in Worten. Wer
        die Liste aendert, vergisst sie leicht"""
        lesen = lambda p: ' '.join((HIER.parents[2]/p).read_text(encoding='utf-8').split())
        zahl, marken = re.search(r'const KNOWN: \[u32; (\d+)\] = \[(.*?)\];', lesen('crates/winmac-gpu/src/pipeline/keep_bounds.rs')).groups()
        n, marken = int(zahl), re.findall(r'\b0x[0-9a-f]{4}_[0-9a-f]{4}\b', marken)
        self.assertEqual((len(marken), len(set(marken))), (n, n))
        wort = '-'.join(x for x in ('twenty thirty forty fifty'.split()[n//10-2], ' one two three four five six seven eight nine'.split(' ')[n % 10]) if x)
        for datei, satz in (('NOTICE', wort+' programs keep their bounds checks'), ('docs/asset-policy.md', wort+' programs from the rest, as they keep their bounds checks'),
                            ('docs/macos.md', 'Unset: the %d known ones' % n), ('docs/tuning.md', '%d programs keep their bounds checks' % n)):
            self.assertIn(satz, lesen(datei), datei)

    def test_haar_der_reihe_nach(self):
        """M1 und M2 zeichnen Haar der Reihe nach statt mit Schloessern. Ab M3 steht der Schalter gar nicht da, dort bleibt alles, wie es war. "locks" nimmt auf jedem Mac beides zurueck,
        und "atomic64" laesst auf einem M2 die Reihenfolge stehen: Geht der Befehl dort nicht, zeichnet unser Programm weiter der Reihe nach (hair_order.rs)"""
        for (name, (_, familie, _, _)), versuch in itertools.product(MACS.items(), ('', 'locks', 'atomic64')):
            with mock.patch.object(u, 'versuch_gewaehlt', lambda _, v=versuch: v):
                e = u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off'), mac(name))[0]
            soll = ('1', None) if familie and familie >= M3 else (None, '1') if familie else (None, None)
            if versuch == 'locks':
                soll = tuple(w and '0' for w in soll)
            elif versuch == 'atomic64' and familie == 1008:
                soll = ('1', '1')
            self.assertEqual((e.get('WINMAC_HAIR_ATOMIC64'), e.get('WINMAC_HAIR_ORDER')), soll, (name, versuch))

    def test_alias(self):
        """"alias" setzte bis 2026-12-28-3 einen Wert, und der hielt jedes Update. Heute aendert das Wort nichts, legt nichts hin und sagt, warum, auch wenn der Wert von frueher noch daliegt"""
        with tempfile.TemporaryDirectory() as d:
            ordner, wahl = Path(d)/'neu', dict(o.STANDARD, raytracing='off', fsr4='off')
            ordner.mkdir()
            lage = Lage(Orte({}, ordner), dict(geraet=geraet('M4 16'), optionen={}))
            normal = u.bauen(wahl, lage)

            def sagt(*wert):
                aus = io.StringIO()
                with mock.patch.object(starter.Lage, 'lesen', lambda *a, **k: lage), contextlib.redirect_stdout(aus):
                    self.assertEqual(starter.main(['--pfade', str(ordner/'pfade.json'), 'alias', *wert]), 0)
                return aus.getvalue()
            for liegt in (None, *u.ALIAS):
                if liegt:
                    u.alias_datei(lage.orte).write_text(liegt+'\n')
                da = {p.name: p.read_text() for p in ordner.iterdir()}
                for wert in ((), *((w,) for w in (*u.ALIAS, 'auto'))):
                    text = sagt(*wert)
                    self.assertIn('"alias" no longer changes anything.', text)
                    self.assertIn('WINMAC_M4_VIS_ALIAS=%s, the value for this Mac.' % u.karte(M3)['WINMAC_M4_VIS_ALIAS'], text)
                    self.assertEqual((u.bauen(wahl, lage), {p.name: p.read_text() for p in ordner.iterdir()}), (normal, da), (liegt, wert))
            for versuch, wert in (('one-address', '3'), ('alias', '2'), ('clean', '0')):        # was auf Probe steht, gilt weiter, und der Satz sagt es
                u.versuch_merken(versuch, lage.orte)
                self.assertEqual(u.bauen(wahl, lage)[0]['WINMAC_M4_VIS_ALIAS'], wert)
                self.assertIn('WINMAC_M4_VIS_ALIAS=%s, as "trial %s" sets it.' % (wert, versuch), sagt('1'))
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                sagt('4')

    @mock.patch.object(werkstatt, 'stand', ohne_werkstatt)
    def test_hanglog(self):
        """Aus ist die Umgebung Zeichen fuer Zeichen wie ohne, und das Fenster sagt nichts dazu. An kommen genau zwei Schalter dazu, wenn die Bruecke sie kennt, und Fenster,
        `check` und Benchmark sagen es. Ein Start bekommt dazu seinen eigenen Ordner, wenn die Bruecke auch den kennt"""
        anders = lambda a, b: {n: b.get(n) for n in {*a, *b} if a.get(n) != b.get(n)}
        for name, (_, familie, _, _) in MACS.items():
            with tempfile.TemporaryDirectory() as d:
                d = Path(d)
                (d/'b/aarch64-unix').mkdir(parents=True)
                wahl = dict(o.STANDARD, raytracing='off', fsr4='off')
                for kann in (b'', b'WINMAC_M4_PROF_LOG', b'WINMAC_M4_DUMP_DIR', b'WINMAC_M4_PROF_LOG WINMAC_M4_DUMP_DIR'):
                    an, ordner = b'PROF_LOG' in kann, []
                    lage = Lage(Orte(dict(hybrid=dict(bruecke=str(d/'b'))), d), dict(geraet=geraet(name), optionen={}))
                    lage.orte.hybrid.so.parent.mkdir(parents=True, exist_ok=True)
                    lage.orte.hybrid.so.write_bytes(b'x'+kann)

                    def sagt(*wert):
                        aus = io.StringIO()
                        with mock.patch.object(starter.Lage, 'lesen', lambda *a, **k: lage), contextlib.redirect_stdout(aus):
                            self.assertEqual(starter.main(['--pfade', str(d/'pfade.json'), 'hanglog', *wert]), 0)
                        e, a = u.bauen(wahl, lage)
                        self.assertEqual((a['hanglog'], any('hang log' in s for s in benchmark.dazu(lage, a))), (e.get('WINMAC_M4_PASS_PROFILE') == '1',)*2)
                        start = u.bauen(wahl, lage, d/'lauf')[0]
                        ordner.append(start.get(u.HANGORDNER))
                        self.assertEqual((u.HANGORDNER in e, u.mit_hanglog(start)), (False, a['hanglog']))
                        return aus.getvalue(), e, fenster.aufbauen(lage, wahl)['mac']['hanglog']
                    (t0, e0, f0), (t1, e1, f1), (t2, e2, f2), (t3, e3, f3) = sagt(), sagt('on'), sagt(), sagt('off')
                    ab = 'This counts from the next start of the game.\n'
                    self.assertEqual([t.endswith(ab) for t in (t0, t1, t2, t3)], [False, True, False, True], name)
                    t1, t3 = t1[:-len(ab)], t3[:-len(ab)]
                    self.assertEqual((list(e0.items()), t0, f0), (list(e3.items()), t3, f3), name)
                    self.assertEqual((f0, f1, t1, e1), ('', t1.strip(), t2, e2), name)
                    self.assertIn('hang log is off', t0)
                    self.assertEqual((anders(e0, e1), 'Run Setup' in t1, 'hanglog off' in t1), (u.HANGLOG, False, True) if an else ({}, True, False), name)
                    self.assertEqual(ordner, [None, *[str(d/'lauf/Spielkopie/hang') if an and b'DUMP' in kann else None]*2, None], (name, kann))
                    self.assertFalse(u.hanglog_datei(lage.orte).exists())
                with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                    sagt('maybe')

    @mock.patch.object(werkstatt, 'stand', ohne_werkstatt)
    def test_speedlog(self):
        """Wie hanglog, und beide zusammen: genau die Schalter von speedlog, keiner doppelt oder gegen den anderen, und die Kosten stehen nur einmal da.
        Kennt die Bruecke nur hanglog, gilt nur das, und das Fenster sagt, was fehlt"""
        self.assertEqual({n: u.SPEEDLOG.get(n) for n in u.HANGLOG}, u.HANGLOG)
        for name, (_, familie, _, _) in MACS.items():
            with tempfile.TemporaryDirectory() as d:
                d = Path(d)
                (d/'b/aarch64-unix').mkdir(parents=True)
                wahl = dict(o.STANDARD, raytracing='off', fsr4='off')
                for kann, neu, kennt_hang in ((b'', {}, False), (b'WINMAC_M4_PROF_LOG', {}, True), (b'WINMAC_M4_PROF_LOG WINMAC_M4_PROF_TABLE', u.SPEEDLOG, True)):
                    lage = Lage(Orte(dict(hybrid=dict(bruecke=str(d/'b'))), d), dict(geraet=geraet(name), optionen={}))
                    lage.orte.hybrid.so.parent.mkdir(parents=True, exist_ok=True)
                    lage.orte.hybrid.so.write_bytes(b'x'+kann)

                    def sagt(was, *wert):
                        aus = io.StringIO()
                        with mock.patch.object(starter.Lage, 'lesen', lambda *a, **k: lage), contextlib.redirect_stdout(aus):
                            self.assertEqual(starter.main(['--pfade', str(d/'pfade.json'), was, *wert]), 0)
                        e, a = u.bauen(wahl, lage)
                        self.assertTrue(all(e[n] == w for n, w in u.SCHUTZ.items()))
                        dazu = [s for s in benchmark.dazu(lage, a) if ' log, it costs' in s]
                        return aus.getvalue(), e, fenster.aufbauen(lage, wahl)['mac']['hanglog'], dazu
                    t0, e0, f0, b0 = sagt('speedlog')
                    self.assertEqual((f0, b0, 'speed log is off' in t0), ('', [], True), name)
                    t1, e1, f1, b1 = sagt('speedlog', 'on')
                    self.assertEqual(({**e0, **neu}, 'Run Setup' in t1, 'speedlog off' in f1, '"Session log" on' in f1), (e1, not neu, bool(neu), bool(neu)), name)
                    self.assertEqual(b1, ['the speed log, it costs '+u.SPEEDLOG_KOSTET]*bool(neu))
                    t2, e2, f2, b2 = sagt('hanglog', 'on')
                    self.assertEqual(e2, {**e0, **(u.HANGLOG if kennt_hang else {}), **neu}, name)
                    self.assertEqual((b2, 'log is on' in f2, sum(f2.count('It costs '+x) for x in (u.HANGLOG_KOSTET, u.SPEEDLOG_KOSTET))), ([(b1 or ['the hang log, it costs '+u.HANGLOG_KOSTET])[0]] if kennt_hang else [], True, int(kennt_hang)), f2)
                    self.assertEqual((u.mit_hanglog(e2), u.mit_speedlog(e2)), (kennt_hang and not neu, bool(neu)))
                    t3, e3, _, b3 = sagt('speedlog', 'off')
                    self.assertEqual((e3, b3), ({**e0, **(u.HANGLOG if kennt_hang else {})}, ['the hang log, it costs '+u.HANGLOG_KOSTET]*kennt_hang), name)
                    t4, e4, f4, b4 = sagt('hanglog', 'off')
                    self.assertEqual((list(e4.items()), f4, b4), (list(e0.items()), '', []), name)
                    self.assertFalse(u.speedlog_datei(lage.orte).exists())
                with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                    sagt('speedlog', 'maybe')

    def test_selbst_gewaehlt_zaehlt_nicht_mehr(self):
        """Ein Wert, den jemand mit einer Fassung bis 2026-12-28-3 selbst gesetzt hat, aendert auf keinem Mac mehr etwas: Umgebung und Angaben sind dieselben wie ohne ihn,
        und auf M1 bis M4 gilt, was dort die Haenger beenden soll"""
        for (name, (_, familie, _, gb)), strahlen in itertools.product(MACS.items(), ('on', 'off')):
            wahl = dict(o.STANDARD, raytracing=strahlen, fsr4='off')
            with tempfile.TemporaryDirectory() as d:
                lage = mac(name, ordner=d)
                normal = u.bauen(wahl, lage)
                self.assertEqual((normal[0]['WINMAC_M4_VIS_ALIAS'], normal[0].get('WINMAC_METAL_ALIAS_OWN')), adressen(familie, gb), name)
                for wert in u.ALIAS:
                    u.alias_datei(lage.orte).write_text(wert+'\n')
                    self.assertEqual(u.bauen(wahl, lage), normal, (name, strahlen, wert))
                    self.assertEqual([s for s in u.unterschiede(lage, normal[1]) if 'ALIAS' in s], [], name)

    def test_versuch(self):
        """Mit "trial" stellt ein Tester auf jedem Mac genau das um, was dabeisteht, der naechste Name ersetzt den vorigen,
        und "off" nimmt es zurueck. Dann ist die Umgebung wieder Zeichen fuer Zeichen die alte, und weder das Fenster noch der Benchmark sagen etwas davon"""
        weiter, warten = ({'WINMAC_DRAIN_BEFORE': w} for w in ('4fb41636:cut', '4fb41636'))
        schranken, tafeln, gruppen = {'WINMAC_M4_VIS_ALIAS': '2'}, {'WINMAC_SLOT_BULK': '0', 'WINMAC_SLOT_LATE': '0'}, {'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': '1'}
        ganz, halb = ({'WINMAC_METAL4_TBDR_OVERLAP': w} for w in '01')
        davor = dict(schranken, **weiter, **tafeln, **gruppen, **halb, WINMAC_M4_SHADOW_OVERLAP='2', WINMAC_SHADER_STEPS_OFF='fest,grenze,halb,licht,maske,netz,raute,spur', WINMAC_FSR4_WAYS='',
                     WINMAC_KEPT_MIPS_AUTO_MB='1024', WINMAC_METALFX_EXPOSURE='1', WINMAC_TIME_STEP_MAX='',
                     **{'WINMAC_'+n: '0' for n in ('METAL_ATOMIC_ROOM', 'HAIR_ATOMIC64', 'M4_HANDOFF_GATE', 'M4_WAKE', 'M4_ROW_WAIT', 'M4_COUNTS_CLEAR', 'M4_GROUP_CHECK', 'M4_ALTE_LUECKEN', 'RT_FENCE_SPLIT', 'M4_MARKS_AFTER_ERROR', 'M4_SLOW_PASSES', 'CLOUD_MOTION', 'METALFX_MOTION_SHARP', 'METALFX_DROPS', 'METALFX_DIRECT',
                                                   'WATER_FLOW', 'CONSERVATIVE_RASTER', 'METALFX_FG_DISPLAYS', 'METALFX_FG_MARKS', 'METALFX_FG_PACING',
                                                   'M4_MESH_OWN_COUNT', 'METAL_WHOLE_PRIMITIVES', 'METAL_ATOMIC_LAYERS', 'M4_LODBIAS', 'SECOND_LODBIAS', 'ANISOTROPY', 'METAL_ALIAS_OWN', 'M4_RT_ECKEN', 'M4_RT_NIE', 'M4_RT_SIDE',
                                                   'M4_RAY_START', 'M4_RAY_START_AFTER_ERROR', 'METAL_FWD_PROGRESS', 'M4_TURNS', 'M4_FSR4_BLAME', 'HAIR_ORDER', 'METAL_TARGET_EVICT', 'METAL_TIGHT', 'METAL_VIEW_AGE', 'WIRE_GUARD', 'WIRE_AA', 'M4_GRID_LAYERS', 'AMBIENT_OPEN')})
        self.assertEqual({n: schalter for n, (schalter, _, _) in u.VERSUCHE.items()},
                         {'compare': {'WINMAC_M4_TRIAL': '30:asis,start8', 'WINMAC_M4_TRIAL_OUT': '0'}, 'overlap': {'WINMAC_M4_TURNS': '0'}, 'whole-passes': {'WINMAC_M4_RAY_START': '5', 'WINMAC_M4_RAY_START_AFTER_ERROR': '0'}, 'layers': {'WINMAC_METAL_ATOMIC_LAYERS': '0'},
                          'wait': warten, 'no-wait': weiter, 'wait-gpu': dict(weiter, WINMAC_M4_K_DRAIN_EVENT='1'), 'one-queue': {'WINMAC_M4_RT_QUEUE2': '0'},
                          'counts': gruppen, 'clean': dict(gruppen, **warten, WINMAC_M4_VIS_ALIAS='0', WINMAC_METAL_BUF_HEAP_MB='256', WINMAC_M4_RT_ECKEN='1'),
                          'as-before': davor, 'alias': schranken, 'one-address': {'WINMAC_M4_VIS_ALIAS': '3', 'WINMAC_METAL_ALIAS_OWN': '1'}, 'tables': tafeln, 'rules': {'WINMAC_SHADER_STEPS_OFF': 'grenze,licht,maske,raute'},
                          'full-waits': ganz, 'part-waits': halb, 'mesh-passes': {'WINMAC_M4_MESH_PASSES': '1'}, 'no-wake': {'WINMAC_M4_WAKE': '0'}, 'no-check': {'WINMAC_M4_GROUP_CHECK': '0'},
                          'locks': {'WINMAC_HAIR_ATOMIC64': '0', 'WINMAC_HAIR_ORDER': '0'}, 'atomic64': {'WINMAC_HAIR_ATOMIC64': '1'}, 'soft': {'WINMAC_SECOND_LODBIAS': '0', 'WINMAC_ANISOTROPY': '0'},
                          'let-go': {'WINMAC_METAL_TARGET_EVICT': '1'}, 'keep-all': {'WINMAC_METAL_TARGET_EVICT': 'count'},
                          'checks': {'WINMAC_METAL_BOUNDS': '1'}, 'single-reads': {'WINMAC_M5_WIDE_WINDOW': '0', 'WINMAC_M5_ADDR_WIDE_V2': '0', 'WINMAC_M5_RAW_COALESCE_V2': '0', 'WINMAC_M5_GATHER_OPT': '6'},
                          'neural': {'WINMAC_REDSTONE_NEURAL': '1'}, 'old-pacing': {'WINMAC_FG_LATE': '0'}, 'lamps': {'WINMAC_M4_GRID_LAYERS': '16'}, **{'wires-'+w: {'WINMAC_WIRE_AA': w} for w in ('9x1', '5x4', '3x8', '5x8')}})
        rust = (HIER.parents[2]/'crates/winmac-gpu/src/metal/wire_overlay.rs').read_text(encoding='utf-8')
        self.assertEqual({'wires-'+w for w in re.findall(r'(?m)^        "(\d+x\d+)" => \(', rust)}, {n for n in u.VERSUCHE if n.startswith('wires-')})      # winmac.exe kennt genau diese
        self.assertEqual({n for n in u.LESEN if n != 'WINMAC_METAL_BOUNDS'}, {*u.VERSUCHE['single-reads'][0]})
        kein = re.search(r'(?m)^LESEN = (\{.*\})$', (HIER.parents[2]/'tools/shader-werkstatt/werkstatt.py').read_text(encoding='utf-8'))[1]
        self.assertEqual(dict(ast.literal_eval(kein), WINMAC_METAL_BOUNDS='0'), u.LESEN)      # was die Werkstatt fuer "kein Versuch" haelt, haelt auch der Starter dafuer
        for (name, (_, familie, _, gb)), strahlen in itertools.product(MACS.items(), ('on', 'off')):
            with tempfile.TemporaryDirectory() as d:
                lage, wahl = mac(name, ordner=d), dict(o.STANDARD, raytracing=strahlen, fsr4='off')

                def stelle(*wort):
                    aus = io.StringIO()
                    with mock.patch.object(starter.Lage, 'lesen', lambda *a, **k: lage), mock.patch.object(starter, 'auswahl_lesen', lambda _: wahl), contextlib.redirect_stdout(aus):
                        self.assertEqual(starter.main(['--pfade', d+'/pfade.json', 'trial', *wort]), 0)
                    e, a = u.bauen(wahl, lage)
                    return list(e.items()), a['versuch'], [s for s in u.unterschiede(lage, a) if 'trial' in s], [s for s in benchmark.dazu(lage, a) if 'trial' in s], aus.getvalue()
                *vorher, text = stelle()
                self.assertEqual((vorher[1:], text.startswith('Nothing is on trial.\n'), [n+' ' in text for n in u.VERSUCHE]), (['', [], []], True, [True]*34), name)
                self.assertEqual({z.split()[2]: x[1] for z in text.split('\n') for x in [re.search(r' Only for ([^.]*)\.', z)] if x}, {n: x[1] for n, x in u.NUR_FUER.items() if x[1]})
                self.assertEqual([dict(vorher[0]).get(n) for n in ('WINMAC_M4_K_DRAIN_EVENT', 'WINMAC_M4_RT_QUEUE2')], ['0', '1' if strahlen == 'on' else None])
                # Was ein Mac ohnehin hat, was es ohne Raytracing nicht gibt und was nur fuer andere Chips ist, aendert nichts, und der Satz sagt es
                nichts = {n: 'nothing, this Mac does that anyway' for n in ('wait', 'no-wait', 'full-waits', 'part-waits', 'counts', 'locks')
                          if all({'WINMAC_HAIR_ATOMIC64': '0', 'WINMAC_HAIR_ORDER': '0', **dict(vorher[0])}[x] == w for x, w in u.VERSUCHE[n][0].items())}
                self.assertEqual(('wait' in nichts)+('no-wait' in nichts), 1)
                self.assertEqual(('full-waits' in nichts)+('part-waits' in nichts), 1)
                nichts.update({'one-queue': 'nothing while ray tracing is off'} if strahlen == 'off' else {})
                nichts.update({('one-address' if adressen(familie, gb) == ('3', '1') else 'alias'): 'nothing, this Mac does that anyway'})
                nichts.update({} if familie and familie < M3 else {'mesh-passes': 'nothing, it is only for M1 and M2'})
                nichts.update({} if familie == 1008 else {'atomic64': 'nothing, it is only for M2'})
                nichts.update({'overlap': 'nothing, this Mac does that anyway', **dict.fromkeys(('compare', 'whole-passes'), 'nothing, it is only for M3 and M4')} if familie != 1009 else
                              {'compare': 'nothing while ray tracing is off'} if strahlen == 'off' else {})
                nichts.update({} if familie and familie < M5 else {'layers': 'nothing, it is only for M1 to M4'})
                nichts['keep-all' if familie and familie < M5 else 'let-go'] = 'nothing, this Mac does that anyway'
                nichts.update(dict.fromkeys(('wires-3x8' if familie >= M5 else 'wires-5x4' if familie >= M3 else 'wires-9x1', 'lamps'), 'nothing, this Mac does that anyway') if familie else {})
                nichts['neural'] = 'nothing unless "Frame generation" is "AMD Redstone" and that option is off.'       # hier gibt es keine Zwischenbilder
                nichts['old-pacing'] = 'nothing unless "Frame generation" is "AMD Redstone".'
                nichts.update({} if familie and familie >= M5 else dict.fromkeys(('checks', 'single-reads'), 'nothing, it is only for M5 and later'))
                ohne = {'WINMAC_HAIR_ATOMIC64', 'WINMAC_HAIR_ORDER', 'WINMAC_ANISOTROPY', 'WINMAC_M4_LODBIAS', 'WINMAC_METAL_ALIAS_OWN', 'WINMAC_M4_RT_ECKEN', 'WINMAC_M4_RT_NIE', 'WINMAC_M4_RAY_START', 'WINMAC_M4_RAY_START_AFTER_ERROR', 'WINMAC_METAL_FWD_PROGRESS', 'WINMAC_M4_TURNS', 'WINMAC_M4_FSR4_BLAME', 'WINMAC_M4_GRID_LAYERS'}
                for versuch, (schalter, was, _) in u.VERSUCHE.items():
                    e, gilt, fenstersatz, benchmarksatz, text = stelle(versuch)
                    # Bei den Schranken hatte vorher nur ein M3 oder M4 je etwas anderes als 1, um die Ecken geht es nur mit Raytracing, eigene Wege durch FSR 4 gibt es nur mit ihm, Platz
                    # hinter Texturen bekommt erst seitdem, wer weniger als 24 GB hat, und unter 20 GB haben Texturen, die niemand zeigt, eine eigene Grenze. Das Ersatzlicht gibt es
                    # nur ohne Raytracing
                    eigene = {n: '1' if familie != M3 and (n, w) == ('WINMAC_M4_VIS_ALIAS', '2') else w for n, w in schalter.items() if (strahlen == 'on' or n != 'WINMAC_M4_RT_ECKEN' or
                              n in dict(vorher[0])) and n != 'WINMAC_FSR4_WAYS' and (n != 'WINMAC_AMBIENT_OPEN' or strahlen == 'off') and (n != 'WINMAC_KEPT_MIPS_AUTO_MB' or n in dict(vorher[0])) and
                              (n != 'WINMAC_METAL_ATOMIC_ROOM' or familie and familie < M5 and gb < 24) and
                              (w != '0' or n in dict(vorher[0]) or n not in ohne)}      # 0 ist bei manchen, was ohne den Schalter gilt
                    voll = versuch+(', but the shaders are not made for it yet' if 'WINMAC_SHADER_STEPS_OFF' in schalter or versuch in {'checks', 'single-reads'}-{*nichts} else '')
                    sonst = {n: w for n, w in vorher[0] if versuch != 'as-before' or not n.startswith('WINMAC_HDR')}      # HDR und Anti-lag sind dann aus, gleich was gewaehlt ist
                    sonst.update({'WINMAC_ANTI_LAG': '0'} if versuch == 'as-before' else {})
                    self.assertEqual(dict(e), {**sonst, **(eigene if versuch not in nichts else {})}, (name, versuch))
                    self.assertEqual((gilt, benchmarksatz), ('', []) if versuch in nichts else (voll, ['"%s" on trial' % voll]))
                    self.assertEqual([nichts.get(versuch, was) in s and ('Click "Make native" once' in s) == (voll != versuch) for s in fenstersatz], [True])
                    self.assertIn('against '+{'layers': 'long black rectangles in the sky', 'soft': 'fine patterns that flicker', 'let-go': 'memory that grows the longer you play', 'neural': 'what frame generation costs the graphics chip', 'old-pacing': 'controls that feel slower with AMD Redstone', 'lamps': 'what lamps cost the graphics chip',
                                                'checks': 'dark rooms that suddenly turn bright red',
                                                 'single-reads': 'dark rooms that suddenly turn bright red', **{n: 'power lines that break into pieces' for n in u.VERSUCHE if n.startswith('wires-')}}.get(versuch, 'dropouts of the graphics chip')+': ', fenstersatz[0])
                    self.assertEqual(text, fenstersatz[0]+'\nThis counts from the next start of the game.\n')
                    self.assertTrue(stelle()[-1].startswith(fenstersatz[0]+'\n\n'))
                    da = ['%s=%s' % (n, dict(e)[n]) for n in schalter if n in dict(e)]
                    self.assertEqual(u.versuch_text(gilt, dict(e)), '' if versuch in nichts else voll+': '+('%d switches, see docs/tuning.md' % len(da) if versuch == 'as-before' else ', '.join(da)))
                u.versuch_datei(lage.orte).write_text('something else')
                self.assertEqual(list(stelle()[:4]), vorher)
                stelle('wait')
                for _ in range(2):
                    self.assertEqual(stelle('off'), (*vorher, 'Nothing is on trial.\nThis counts from the next start of the game.\n'))
                self.assertFalse(u.versuch_datei(lage.orte).exists())
                self.assertIn('every Mac gets the sharper textures by itself', stelle('textures')[-1])       # der Name aus 2026-12-28-5: Er sagt es und merkt sich nichts
                self.assertFalse(u.versuch_datei(lage.orte).exists())
                with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                    stelle('both')
        with tempfile.TemporaryDirectory() as d:        # zwei Namen gibt es erst, wenn das Programm es kann: Ein frueheres liest den einen Schalter gar nicht und lehnt den anderen auf einem M2 ab
            for text, soll in (('MZ', ('', True)), ('MZ WINMAC_M4_MESH_PASSES', ('mesh-passes', True)), ('MZ the GPU family is below Apple9 (WINMAC_METAL_GPU_FAMILY)', ('', False))):
                exe, ist = Path(d)/'winmac.exe', []
                exe.write_text(text)
                for name in ('mesh-passes', 'atomic64'):
                    lage = Lage(Orte(dict(hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=geraet('M2 Max 32'), optionen={}))
                    u.versuch_merken(name, lage.orte)
                    a = u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off'), lage)[1]
                    self.assertEqual('nothing, the version in use cannot do it on this Mac.' in u.versuch_satz(lage, a), not a['versuch'])
                    ist.append(a['versuch'])
                self.assertEqual((ist[0], bool(ist[1])), soll, text)
        # Ebenso die zwei zu den alten Bildern: Ein winmac.exe, das "count" nicht kennt, zaehlt nicht. Beide kommen auf jedem Chip an, auch auf einem, den der Starter nicht kennt
        self.assertIn('"WINMAC_METAL_TARGET_EVICT=count: ', (HIER.parents[2]/'crates/winmac-gpu/src/metal/texture.rs').read_text(encoding='utf-8'))
        for (chip, (_, familie, _, _)), (text, kann) in itertools.product(MACS.items(), (('MZ WINMAC_METAL_TARGET_EVICT', False), ('MZ WINMAC_METAL_TARGET_EVICT=count: ', True))):
            with tempfile.TemporaryDirectory() as d:
                exe, name = Path(d)/'winmac.exe', 'let-go' if familie and familie < M5 else 'keep-all'
                exe.write_text(text)
                lage = Lage(Orte(dict(hybrid=dict(exe=str(exe))), Path(d)), dict(geraet=geraet(chip), optionen={}))
                u.versuch_merken(name, lage.orte)
                e, a = u.bauen(dict(o.STANDARD, raytracing='off', fsr4='off'), lage)
                self.assertEqual((a['versuch'], e['WINMAC_METAL_TARGET_EVICT']), (name, u.VERSUCHE[name][0]['WINMAC_METAL_TARGET_EVICT']) if kann else ('', u.karte(familie).get('WINMAC_METAL_TARGET_EVICT', '1')), (chip, text))
        with tempfile.TemporaryDirectory() as d:        # sind die Shader fuer den Versuch gemacht, sagt es niemand mehr. Danach muss die Werkstatt noch einmal heran
            lage, speicher = mac('M4 Max 48', ordner=d), Path(d)/'Warmcache'
            lage.orte.hybrid.warmcache = speicher
            speicher.mkdir()
            for da, name, soll in (([], 'rules', False), (['grenze', 'licht', 'maske', 'raute'], 'rules', True), (['grenze', 'licht', 'maske', 'raute'], 'as-before', False),
                                   (['grenze', 'licht', 'maske', 'raute'], 'alias', False), ([], 'alias', True), (['grenze', 'licht', 'maske', 'raute'], '', False), ([], '', True)):
                (speicher/'WERKSTATT.json').write_text(json.dumps(dict(ohne_schritte=da)))
                u.versuch_merken(name, lage.orte)
                a = u.bauen(o.STANDARD, lage)[1]
                self.assertEqual((u.versuch_shader(name, lage.orte), a['versuch'], 'Make native' in u.versuch_satz(lage, a)),
                                 (soll, name and name+('' if soll else u.NOCH_NICHT), bool(name) and not soll), (da, name))
        with tempfile.TemporaryDirectory() as d:        # auf einem M5 zaehlt auch, wie die Shader lesen, und ein zweiter Satz daneben gilt gleich wieder
            lage, speicher = mac('M5 Pro 24', ordner=d), Path(d)/'Warmcache'
            lage.orte.hybrid.warmcache = speicher
            speicher.mkdir()
            sonst = {n: w for n, w in u.LESEN.items() if n != 'WINMAC_METAL_BOUNDS'}      # so schreibt es die Werkstatt: Der eine steht ohne Versuch nicht in der Umgebung
            geprueft, einzeln = dict(sonst, WINMAC_METAL_BOUNDS='1'), u.VERSUCHE['single-reads'][0]
            for satz, passen in (({}, {''}), (dict(lesen=sonst), {''}), (dict(lesen=geprueft), {'checks'}), (dict(lesen=einzeln), {'single-reads'}),
                                 (dict(lesen=geprueft, auch=[dict(lesen=sonst)]), {'checks', ''}), (dict(lesen=geprueft, ohne_schritte=['maske']), set())):
                (speicher/'WERKSTATT.json').write_text(json.dumps(satz))
                self.assertEqual({n for n in ('', 'checks', 'single-reads') if u.versuch_shader(n, lage.orte)}, passen, satz)
                for name in ('checks', 'single-reads'):
                    u.versuch_merken(name, lage.orte)
                    a = u.bauen(o.STANDARD, lage)[1]
                    self.assertEqual((a['versuch'], 'makes all shaders again' in u.versuch_satz(lage, a)), (name+('' if name in passen else u.NOCH_NICHT), name not in passen), satz)

    def test_was_ein_versuch_kostet_steht_ueberall_gleich(self):
        """Was ein Versuch kostet, sagen `trial` und die Tabelle in docs/tuning.md. Nennt die eine Stelle eine Zahl, darf die andere nicht sagen, dass niemand gemessen hat. Meistens war
        es ein M5 Pro, sonst steht dabei, welcher Mac"""
        tuning = (HIER.parents[2]/'docs/tuning.md').read_text(encoding='utf-8')
        zeilen = dict(re.findall(r'(?m)^\| `([a-z0-9-]+)` \| `WINMAC_.*\| ([^|]*) \|$', tuning[tuning.index('./Start.command trial compare'):tuning.index('**What `as-before` takes back:**')]))
        zeilen.setdefault('as-before', re.search(r'(?m)^\| `as-before` \|.*\| ([^|]*) \|$', tuning)[1])
        self.assertEqual({n: z.startswith('Not measured') for n, z in zeilen.items()}, {n: kosten is None for n, (_, _, kosten) in u.VERSUCHE.items()})
        with tempfile.TemporaryDirectory() as d, contextlib.redirect_stdout(io.StringIO()) as aus:
            lage = mac('M5 Pro 24', ordner=d)
            with mock.patch.object(starter.Lage, 'lesen', lambda *a, **k: lage), mock.patch.object(starter, 'auswahl_lesen', lambda _: dict(o.STANDARD)):
                self.assertEqual(starter.main(['--pfade', d+'/pfade.json', 'trial']), 0)
        self.assertIn('If the graphics chip drops out now and then, or a dark room suddenly turns bright red on an M5, you can try one of these', aus.getvalue())
        liste = {z.split()[2]: z for z in aus.getvalue().splitlines() if z.startswith('  ./Start.command trial ')}
        self.assertEqual({n: 'Nobody has measured what it costs' in z for n, z in liste.items()}, {n: kosten is None for n, (_, _, kosten) in u.VERSUCHE.items()})
        self.assertTrue(liste['checks'].endswith('Only for M5 and later. On an M5 with 16 GB it costs about 3 ms a frame. (WINMAC_METAL_BOUNDS=1)'), liste['checks'])
        self.assertIn('On an M5 Pro it costs about 1 ms a frame. (', liste['wait'])

    def test_versuch_mit_alter_bruecke(self):
        """Eine Bruecke, die eine der Arten noch nicht kennt, liesse den ganzen Vergleich weg. Dann sagt es der Satz"""
        self.assertIn('{ "start8", TR_START | 8 }', (HIER.parents[2]/'tools/metal/bridge/ray-start.h').read_text(encoding='utf-8'))
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            (d/'winmac.exe').write_text('MZ')
            so = d/'aarch64-unix/winmac_metal.so'
            so.parent.mkdir()
            for name, text, soll in (('compare', '[winmac-trial] %s: lost', False), ('compare', '[winmac-trial] table %d (%s)\0start7', False), ('compare', '[winmac-trial] table %d (%s)\0start8', True),
                                     ('compare', None, True)):       # None: Sie fehlt noch, dann weiss es niemand
                so.unlink(missing_ok=True)
                if text:
                    so.write_text(text)
                lage = Lage(Orte(dict(hybrid=dict(exe=str(d/'winmac.exe'), bruecke=str(d))), d), dict(geraet=geraet('M4 Max 48'), optionen={}))
                u.versuch_merken(name, lage.orte)
                self.assertEqual((u.versuch_geht_nicht(name, lage), u.versuch_schalter(name, lage)),
                                 (', the version in use cannot do it on this Mac'*(not soll), u.VERSUCHE[name][0] if soll else {}))

    def test_metalfx_im_bild_ab_m2(self):
        """MetalFX rechnet von selbst ab dem M2 im Auftrag des Bildes: Auf einem M1 lief das noch nie. Jeder Mac steht hier einzeln, damit niemand es nebenbei umstellt. Fehlt der Schalter, entscheidet
        die Bruecke genauso, und nach dem ersten verlorenen Auftrag, in dem MetalFX steckt, geht sie auf M1 bis M4 auf den alten Weg zurueck"""
        soll = {'M1 16': '0', 'M2 Max 32': '1', 'M3 Pro 18': '1', 'M4 16': '1', 'M4 Max 48': '1', 'M5 16': '1', 'M5 24': '1', 'M5 Pro 24': '1', 'M5 Max 36': '1', 'M5 Max 64': '1',
                'M6 Max 64': '1', 'unknown': None}
        bruecke = (HIER.parents[2]/'tools/metal/bridge/mfx-direct.h').read_text(encoding='utf-8')
        von_selbst = int(re.search(r'\.asked = on && \*on \? strcmp\(on, "0"\) != 0 : family >= (\d+), ', bruecke)[1])
        self.assertIn('{ return again && family >= %d ? 3 : 1; }' % M5, bruecke)
        for name, fsr4, gewaehlt in itertools.product(MACS, ('on', 'off'), ('on', 'off')):
            if gewaehlt == 'off' or name[:2] != 'M1':           # was jemand dort frueher gewaehlt hat, zaehlt ab dem M2 nicht mehr: weder an noch aus
                self.assertEqual(u.bauen(dict(o.STANDARD, fsr4=fsr4, metalfx_direct=gewaehlt), mac(name))[0].get('WINMAC_METALFX_DIRECT'), soll[name], name)
            self.assertEqual(soll[name] == '1', (MACS[name][1] or 0) >= von_selbst, name)

    def test_schalter_fuer_metalfx(self):
        """"Experimental faster MetalFX" gibt es nur auf einem M1, von sich aus aus, in keinem Profil. Zu sehen ist es nur ohne FSR 4, gelten tut es auch mit: F10 kann mitten im Spiel
        wechseln. An aendert genau einen Schalter. Steht "an" in der Datei von einem anderen Mac, bleibt es ohne Wirkung, und wer es dort verlangt, erfaehrt den Grund. "as-before" geht vor"""
        for name, (_, familie, _, _) in MACS.items():
            with tempfile.TemporaryDirectory() as d:
                lage, da = mac(name, ordner=d), familie == 1007
                for fsr4 in ('on', 'off'):
                    self.assertEqual(o.gilt('metalfx_direct', dict(o.STANDARD, fsr4=fsr4)), fsr4 == 'off')
                    zeigt = {x['id']: x for x in fenster.aufbauen(lage, dict(o.STANDARD, fsr4=fsr4))['options']}        # wo die Dateien fehlen, ist FSR 4 dort ohnehin aus
                    self.assertEqual([(x['value'], x['applies'], x['title']) for x in [zeigt.get('metalfx_direct')] if x],
                                     [('off', zeigt['fsr4']['value'] == 'off', 'Experimental faster MetalFX')]*da, (name, fsr4))
                    aus, an = (u.bauen(o.angepasst(dict(o.STANDARD, fsr4=fsr4, metalfx_direct=x), lage)[0], lage)[0] for x in ('off', 'on'))
                    self.assertEqual({n: (aus.get(n), an.get(n)) for n in {*aus, *an} if aus.get(n) != an.get(n)}, {'WINMAC_METALFX_DIRECT': ('0', '1')} if da else {}, (name, fsr4))
                    # Ohne die Regeln davor, die ohne die Dateien FSR 4 ausschalten und auf anderen Chips diese Option: Mit FSR 4 steht es fuer F10 schon da, und ein Chip, den niemand kennt, bekommt es nie
                    self.assertEqual(u.bauen(dict(o.STANDARD, fsr4=fsr4, metalfx_direct='on'), lage)[0].get('WINMAC_METALFX_DIRECT'), '1' if familie else None, (name, fsr4))
                (Path(d)/'auswahl.json').write_text(json.dumps(dict(o.STANDARD, metalfx_direct='on', traffic=1.0)))
                gelesen = starter.auswahl_lesen(lage)
                self.assertEqual((gelesen['metalfx_direct'], gelesen['traffic']), ('on' if da else 'off', 1.0), name)
                grund = 'An M2 or newer does that by itself where macOS lets it.' if familie else 'Only for an M1.'
                self.assertEqual(o.sperre('metalfx_direct', 'on', o.STANDARD, lage), '' if da else grund, name)
                u.versuch_merken('as-before', lage.orte)
                self.assertEqual(u.bauen(dict(o.STANDARD, fsr4='off', metalfx_direct='on'), lage)[0]['WINMAC_METALFX_DIRECT'], '0', name)      # auch auf einem neuen Chip, den der Starter nicht kennt
        self.assertFalse([k for k, p in profile.PROFILE.items() if 'metalfx_direct' in p['settings']])
        an = dict(o.STANDARD, m5_shaders='on', metalfx_direct='on', fsr4='off')
        self.assertEqual([o.experimente(w) for w in (o.STANDARD, an, dict(an, fsr4='on'), dict(an, m5_shaders='off'), {})],
                         ['', ', M3/M4 Experimental Shader Speedup on, Experimental faster MetalFX on', ', M3/M4 Experimental Shader Speedup on', ', Experimental faster MetalFX on', ''])
        # Ein Series X ohne Angaben zum Spiel nimmt den Hochrechner des Spiels: Dann sagt der Satz daneben, dass es nichts tut
        for privat, wort in ((True, 'Please send me the log'), (False, 'It does nothing here')):
            lage = mac('M1 16', privat=privat)
            self.assertEqual(bool(lage.notizen), privat)
            self.assertIn(wort, o.stand('metalfx_direct', 'on', an, lage)[1])

    def test_versuch_endet_mit_dem_update(self):
        """Er gilt bis zum naechsten Update. Danach ist er aus, auch wenn die Datei von einem Starter ist, der das Update noch nicht dazuschrieb, und ein Satz sagt es"""
        self.assertRegex(u.neuestes_update(), r'^\d{4}-\d\d-\d\d(-\d+)?$')
        with tempfile.TemporaryDirectory() as d:
            lage, wahl, neu = mac('M4 Max 48', ordner=d), dict(o.STANDARD, raytracing='on', fsr4='off'), Path(d)/'changes.json'
            datei, normal = u.versuch_datei(lage.orte), u.bauen(wahl, lage)[0]
            def gilt():
                e, a = u.bauen(wahl, lage)
                return u.versuch_gewaehlt(lage.orte), a['versuch'], e == normal, [s for s in u.unterschiede(lage, a) if 'trial' in s], u.versuch_wahl(dict(wahl, hdr='on'), lage.orte)['hdr']
            with mock.patch.object(u, 'AENDERUNGEN', neu):
                neu.write_text('{"v": 1, "updates": [{"id": "2026-12-28-9"}, {"id": "2026-12-28-10"}]}')
                self.assertEqual(u.neuestes_update(), '2026-12-28-10')
                u.versuch_merken('wait-gpu', lage.orte)
                self.assertEqual((datei.read_text(), gilt()[:3]), ('wait-gpu 2026-12-28-10\n', ('wait-gpu', 'wait-gpu', False)))
                neu.write_text('{"v": 1, "updates": [{"id": "2026-12-29"}, {"id": "2026-12-28-10"}]}')
                for text in ('wait-gpu 2026-12-28-10\n', 'wait-gpu\n', 'as-before'):
                    datei.write_text(text)
                    ende = '"%s" is no longer on trial: it was chosen for another version. "./Start.command trial %s" chooses it again.' % ((text.split()[0],)*2)
                    self.assertEqual(gilt(), ('', '', True, [ende], 'on'), text)
                for text in ('something else', '', ' \n'):
                    datei.write_text(text)
                    self.assertEqual((gilt(), u.versuch_beendet(lage.orte)), (('', '', True, [], 'on'), ''), text)
                datei.write_text('wait-gpu   2026-12-29')      # von Hand geschrieben: Abstaende sind gleich
                self.assertEqual(gilt()[0], 'wait-gpu')
                datei.write_text('as-before 2026-12-28-10')     # Hat der Versuch die Shader geaendert, braucht das Ende noch einmal "Make native", und der Satz sagt es
                with mock.patch.object(u, 'versuch_shader', lambda name, orte: False):
                    self.assertEqual(u.versuch_beendet(lage.orte), '"as-before" is no longer on trial: it was chosen for another version. "./Start.command trial as-before" chooses it again. '
                                     'The shaders are still the ones for a trial. Click "Make native" once more.')
                self.assertEqual([u.versuch_gegen(x) for x in ('layers', 'layers'+u.NOCH_NICHT, 'compare', '', None)], [u.GEGEN['layers']]*2+['dropouts']*3)
                neu.write_text('nonsense')          # ohne die Liste haelt er, bis es wieder eine gibt
                u.versuch_merken('wait-gpu', lage.orte)
                self.assertEqual((datei.read_text(), gilt()[0]), ('wait-gpu\n', 'wait-gpu'))

    def test_wie_am_26_dezember(self):
        """"trial as-before" gibt der Karte auf jedem Mac, was sie in 2026-12-26-6 bekam. Die Summen kommen aus dem Starter jener Fassung (9921af4): je Mac vier Umgebungen, mit und ohne
        Raytracing und Zwischenbilder. Was es damals nicht gab, steht auf 0. Ebenso WINMAC_METAL_TARGET_EVICT: Das stand damals auf 1, aber nichts loeste es aus. Sonst sind nur Ton, Sprache und
        eine Zeile fuer das Protokoll anders, und die Werkstatt laesst jeden Schritt weg, den es damals nicht gab. Was seitdem ohne Schalter repariert ist, bleibt"""
        self.assertIn('const OPEN: f32 = %s;' % u.NUR_OHNE_STRAHLEN['WINMAC_AMBIENT_OPEN'], (HIER.parents[2]/'crates/winmac-gpu/src/ambient_estimate_set.rs').read_text(encoding='utf-8'))
        neu = {n for n, w in u.DAVOR.items() if w == '0' and n != 'WINMAC_METAL_ATOMIC_ROOM'} | {'WINMAC_ANTI_LAG'}
        for name, soll in (('M1 16', 20906), ('M2 Max 32', 48151), ('M3 Pro 18', 27449), ('M4 16', 6196), ('M4 Max 48', 38442), ('M5 Pro 24', 27040)):
            with tempfile.TemporaryDirectory() as d:
                lage, ist = mac(name, ordner=d), []
                u.versuch_merken('as-before', lage.orte)
                for strahlen, bilder in itertools.product(('on', 'off'), repeat=2):
                    e = u.bauen(dict(o.STANDARD, output='1440p', inner='game', raytracing=strahlen, frame_generation=bilder, log='off'), lage)[0]
                    self.assertEqual(('WINMAC_AMBIENT_OPEN' in e, e['WINMAC_METAL_TARGET_EVICT']), (strahlen == 'off', '0'), name)
                    self.assertEqual({n: e.pop(n, '0') for n in neu}, dict.fromkeys(neu, '0'), name)
                    e['WINMAC_METAL_TARGET_EVICT'] = '1'
                    self.assertEqual((e.pop('WINMAC_SHADER_STEPS_OFF'), e.pop('WINMAC_METALFX_EXPOSURE')), (u.DAVOR[u.SCHRITTE], '1'))      # 1 sagte die Bruecke damals von selbst
                    ist.append({n: 'Ort' if v[:2] == 'Z:' or v.startswith('/') else v for n, v in e.items()
                                if n not in ('USER', 'LOGNAME', 'LC_ALL', 'WINMAC_LOG', 'WINMAC_ANTI_LAG_EXPLICIT', 'WINMAC_REFERENCE_FIX', 'WINMAC_TRAP_RETURNS') and not n.startswith('WINMAC_TON_')})
                self.assertEqual(int(hashlib.sha256(json.dumps(ist, sort_keys=True).encode()).hexdigest(), 16) % 99991, soll, name)
        kette = (HIER.parents[2]/'tools/shader-werkstatt/optimierer/kette.py').read_text(encoding='utf-8')
        schritte = {*re.findall(r"(?m)^    '(\w+)': ", re.search(r'(?s)\nSCHRITTE = \{(.*?)\n\}', kette)[1])}
        self.assertEqual(schritte-{*'adr entkette exakt exakt4 knapp konst marke need ordnung sprung teile zahl zaun zaun3'.split()}, {*u.DAVOR[u.SCHRITTE].split(',')})
        # HDR, Anti-lag und Redstone sind aus, gleich was gewaehlt ist. MetalFX gab es schon, und bei jedem anderen Namen bleibt die Wahl, wie sie ist
        with tempfile.TemporaryDirectory() as d:
            lage = mac('M4 Max 48', ordner=d)
            wahl = dict(o.STANDARD, hdr='on', anti_lag='on')
            for name in u.VERSUCHE:
                u.versuch_merken(name, lage.orte)
                for art in ('off', 'on', 'redstone'):
                    ist = u.versuch_wahl(dict(wahl, frame_generation=art), lage.orte)
                    self.assertEqual(ist, dict(wahl, frame_generation=art) if name != 'as-before' else dict(wahl, hdr='off', anti_lag='off', frame_generation='on' if art == 'on' else 'off'))
                    self.assertEqual(u.versuch_wahl(ist, lage.orte), ist)

    def test_versuch_kommt_zuletzt(self):
        """Er stellt auch um, was erst mit einem Ort in die Umgebung kommt: die schnelleren Wege durch FSR 4. Und wo ein frueheres winmac.exe die Tabellen nie am Stueck schreibt, aendert "tables" nichts"""
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            exe = d/'winmac.exe'
            exe.write_text('MZ')
            redstone_ordner(d)
            lage = Lage(Orte(dict(hybrid=dict(exe=str(exe))), d), dict(geraet=geraet('M4 Max 48'), optionen={}))
            lage.merker['fsr4_gemessen'] = {'chosen': ['in_once', 'net7']}
            ist = []
            with mock.patch.object(messlauf, 'satz', lambda _: ''):
                for name in ('', 'as-before', 'tables'):
                    u.versuch_merken(name, lage.orte)
                    e, a = u.bauen(o.STANDARD, lage)
                    ist.append((e.get('WINMAC_FSR4_WAYS'), 'WINMAC_SLOT_BULK' in e, bool(a['versuch'])))
            self.assertEqual(ist, [('in_once,net7', False, False), ('', False, True), ('in_once,net7', False, False)])

    def test_platz_hinter_kleinen_texturen(self):
        """Nur bis M4, unter 16 GB gar nicht, unter 24 GB nur hinter ganzen Zahlen, und an fertigen Shadern vorbei: Mit und ohne den Schalter ist die Kennung der Werkstatt dieselbe. M5 und
        unbekannte Chips bekommen genau die Umgebung von vorher. Wer den Schalter selbst in grundschalter.json schreibt, behaelt seinen Wert"""
        self.assertEqual([u.platz_dahinter(gb) for gb in (None, 8, 15, 16, 18, 23, 24, 32, 33, 36, 128)], ['0']*3+['whole']*3+['1']*2+['2']*3)
        soll = {'M1 16': 'whole', 'M2 Max 32': '1', 'M3 Pro 18': 'whole', 'M4 16': 'whole', 'M4 Max 48': '2'}
        self.assertEqual({n: e['WINMAC_METAL_ATOMIC_ROOM'] for n in MACS for e in [u.bauen(o.STANDARD, mac(n))[0]] if 'WINMAC_METAL_ATOMIC_ROOM' in e}, soll)
        with mock.patch.dict(u.GRUND['grund'], WINMAC_METAL_ATOMIC_ROOM='0'):
            self.assertEqual(u.bauen(o.STANDARD, mac('M4 Max 48'))[0]['WINMAC_METAL_ATOMIC_ROOM'], '0')
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        for name in soll:
            e = u.bauen(o.STANDARD, mac(name))[0]
            kennung = {}
            for wert in (None, '0', 'whole', '1', '2'):
                with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, WINMAC_WERKSTATT_SCHALTER=d+'/schalter.json'):
                    (Path(d)/'schalter.json').write_text(json.dumps({**{k: v for k, v in e.items() if k != 'WINMAC_METAL_ATOMIC_ROOM'}, **({'WINMAC_METAL_ATOMIC_ROOM': wert} if wert else {})}))
                    w = object.__new__(werkstatt.Werkstatt)
                    w.heim = Path(d)
                    kennung[wert] = w.schalter_kennung()
            self.assertIn('WINMAC_METAL_BOUNDS', kennung[None], name)       # dieser zaehlt: er aendert die Shader
            self.assertTrue(all(k == kennung[None] for k in kennung.values()), name)

    def test_was_eine_neuere_fassung_schrieb(self):
        """Geht jemand zu einem aelteren Stand zurueck, kennt der eine neue Option nicht. Alle anderen Einstellungen bleiben."""
        with tempfile.TemporaryDirectory() as d:
            lage = Lage(Orte({}, Path(d)), dict(geraet=geraet('M5 Pro 24'), optionen={}))
            (Path(d)/'auswahl.json').write_text(json.dumps(dict(o.STANDARD, draw_distance=0.6, hud='off', kommt_erst_noch='on')))
            self.assertEqual(starter.auswahl_lesen(lage), dict(o.STANDARD, draw_distance=0.6, hud='off'))
            # und wer zuletzt mit Classic gespielt hat, behaelt alles ausser der Fassung
            (Path(d)/'auswahl.json').write_text(json.dumps(dict(o.STANDARD, version='classic', console='s', draw_distance=0.6)))
            self.assertEqual(starter.auswahl_lesen(lage), dict(o.STANDARD, console='s', draw_distance=0.6))
            # Ein einzelner Wert, den es hier nicht gibt, kostet nur sich selbst, nicht alle anderen
            eigenes = dict(o.STANDARD, console='s', draw_distance=0.6, log='on')
            for name, wert in (('hud', 'gibt es nicht'), ('output', '8k'), ('frame_rate', '144'), ('traffic', 7), ('raytracing', None), ('pedestrians', [1])):
                (Path(d)/'auswahl.json').write_text(json.dumps(dict(eigenes, **{name: wert})))
                self.assertEqual(starter.auswahl_lesen(lage), dict(eigenes, **{name: o.STANDARD[name]}), name)
            # und eine Datei von frueher, in der die Bildrate noch nicht steht
            (Path(d)/'auswahl.json').write_text(json.dumps({n: w for n, w in eigenes.items() if n != 'frame_rate'}))
            self.assertEqual(starter.auswahl_lesen(lage), eigenes)
            (Path(d)/'auswahl.json').write_text('[1]')
            self.assertEqual(starter.auswahl_lesen(lage), profile.anwenden('standard', o.STANDARD))

    def test_text_unter_der_ersten_wahl(self):
        """Er steht immer im Fenster, und zwei Zeilen genuegen. In Bildern des Fensters, so breit wie es aufgeht, waren 113 Zeichen zwei Zeilen und 120 schon drei"""
        erste = o.NACH_ID['controller'].werte[0].text
        self.assertTrue(erste.startswith('Best choice') and len(erste) <= 113, erste)

    def test_nur_was_der_mac_kann(self):
        for name, programme, worte, strahlen in (('M5 Pro 24', 64, (), True), ('M4 Max 48', 64, (), True), ('M1 16', 64, (), False),
                                                 ('M5 Pro 24', 40, (), False), ('M5 Pro 24', 0, (), False),
                                                 ('M5 Pro 24', 64, ('--raytracing', 'aus'), False), ('M5 Pro 24', 64, ('--fitted',), True)):
            e = self.schalter(name, programme, *worte)
            self.assertEqual('WINMAC_METAL_RT' in e, strahlen, (name, programme, worte))
            self.assertEqual('WINMAC_SHADER_REPLACE' in e, strahlen, (name, programme, worte))
        with self.assertRaises(ValueError):
            self.schalter('M1 16', 64, '--raytracing', 'on')

    def test_ihr_stand_im_fenster(self):
        """Fehlt nur ein kleiner Teil oder geht manches jetzt schneller, kommt das beim Fenster an, auch solange sie die Zahl noch nicht kennt. Aeltere
        Fassungen sagen nichts dazu"""
        with tempfile.TemporaryDirectory() as d:
            p, orte = Path(d)/'werkstatt.py', Orte(dict(hybrid=dict(exe='x')), Path(d))
            for sie, soll in ((dict(bereit=False, klein=True, fertig=None, gesamt=90, text='Only a small part is missing.', rest_s=40), (0, 90, False, True, False, False, 'Only a small part is missing. About 1 min of work left, measured on this Mac.')),
                              (dict(bereit=False, klein=True, fertig=88, gesamt=90, text='x'), (88, 90, False, True, False, False, 'x')), (dict(bereit=True, klein=False, fertig=90, gesamt=90, text='y'), (90, 90, True, False, False, False, 'y')),
                              (dict(bereit=True, klein=False, ungelesen=True, fertig=90, gesamt=90, text='w'), (90, 90, True, False, False, True, 'w')),
                              (dict(bereit=False, schneller=True, ungelesen=True, fertig=90, gesamt=90, text='v', rest_s=800, hoechstens=True), (90, 90, False, False, True, True, 'v At most about 13 min of work left, measured on this Mac.')),
                              (dict(bereit=False, fertig=0, gesamt=90, text='z'), (0, 90, False, False, False, False, 'z'))):
                p.write_text('print(%r)' % json.dumps(sie))
                with mock.patch.object(werkstatt, 'DATEI', p):
                    s = werkstatt.stand(orte)
                self.assertEqual((s['ok'], tuple(s[n] for n in ('ready', 'total', 'done', 'small', 'faster', 'unread', 'text'))), (True, soll))
            s = werkstatt.stand(Orte({}, Path(d)))
            self.assertEqual((s['small'], s['faster']), (False, False))

    def test_ob_es_pflicht_ist_im_fenster(self):
        """Das entscheidet die Werkstatt, hier kommt es nur an. Kann sie nichts sagen, ist es nie Pflicht, und eine aeltere sagt davon nichts"""
        satz = 'Please free up 1.4 GB more.'
        with tempfile.TemporaryDirectory() as d:
            p, orte = Path(d)/'werkstatt.py', Orte(dict(hybrid=dict(exe='x', warmcache=str(Path(d)/'warm'))), Path(d))
            for sie, soll in ((dict(noetig=True, warum='w', fassung='f'), (True, 'w', '', 'f')), (dict(noetig=False, warum='Es geht ohne.', fassung='f'), (False, 'Es geht ohne.', '', 'f')),
                              (dict(noetig=True, warum=satz, hilft='platz', fassung='f'), (True, satz+werkstatt.SPIEL_AUCH, 'space', 'f')), (dict(noetig=True, warum='w', hilft='setup'), (True, 'w', 'setup', '')),
                              (dict(noetig=True, warum='w', hilft='etwas'), (True, 'w', '', '')), (dict(art='error', noetig=True, warum='w'), (False, 'w', '', '')), ({}, (False, '', '', ''))):
                p.write_text('print(%r)' % json.dumps(dict(sie, text='x')))
                with mock.patch.object(werkstatt, 'DATEI', p):
                    s = werkstatt.stand(orte)
                    self.assertEqual(tuple(s[n] for n in ('must', 'why', 'fix', 'version')), soll, sie)
                    # vor einem Start fragt sie nur, wer schon einmal fertig war
                    self.assertEqual(werkstatt.vor_dem_spiel(orte), {})
                    (Path(d)/'warm').mkdir(exist_ok=True)
                    (Path(d)/'warm/WERKSTATT.json').write_text('{}')
                    self.assertEqual(werkstatt.vor_dem_spiel(orte), s)
                    (Path(d)/'warm/WERKSTATT.json').unlink()
            p.write_text('kaputt')
            with mock.patch.object(werkstatt, 'DATEI', p):
                self.assertEqual([werkstatt.stand(x)['must'] for x in (orte, Orte({}, Path(d)))], [False, False])
            self.assertEqual(werkstatt.vor_dem_spiel(Orte({}, Path(d))), {})
        self.assertIn(' %d GB ' % round(lauf.FREI/1e9), werkstatt.SPIEL_AUCH)       # so viel, wie der Start selbst verlangt


class MitAuswahl(unittest.TestCase):
    """Eine gespeicherte Auswahl und der Starter darauf"""
    def setUp(self):
        ort = tempfile.TemporaryDirectory()
        self.addCleanup(ort.cleanup)
        self.d = Path(ort.name)
        self.auswahl, self.angaben, self.mac = self.d/'auswahl.json', {}, 'M5 Pro 24'

    def rufen(self, *worte):
        """Ein Aufruf des Starters, jeder mit frischem Blick auf den Mac. Das Spiel startet nie, `gestartet` ist die Wahl, mit der es losginge"""
        lage, self.gestartet = Lage(Orte(self.angaben, self.d), dict(geraet=geraet(self.mac), optionen={})), None

        def start(lage, wahl, saetze=(), melden=False, bench=None, ohne_native=False, gesetzt=None, gewarnt=None):
            self.gestartet = wahl
            print(*saetze, sep='\n')
            return 0
        with mock.patch.object(starter.Lage, 'lesen', return_value=lage), mock.patch.object(lauf, 'starten', start), mock.patch.object(lauf, 'vorbedingungen'), \
                contextlib.redirect_stdout(io.StringIO()) as aus:
            starter.main(list(worte))
        return aus.getvalue()


class Umstieg(MitAuswahl):
    """Wer frueher "Xbox" gewaehlt hat, kommt einmal auf "Controller" und liest dazu einen Satz (kern/umstieg.py)"""
    def setUp(self):
        super().setUp()
        self.merker = self.d/'controller-umgestellt'
        self.gespeichert('xbox')

    def gespeichert(self, controller):
        self.auswahl.write_text(json.dumps(dict(o.STANDARD, controller=controller, hud='off')))

    def fenster(self, *worte):
        """(gewaehlter Controller, steht der Satz im Fenster?). Er steht genau einmal da, unter der Option"""
        text = self.rufen('state', '--json', *worte)
        x = next(x for x in json.loads(text)['options'] if x['id'] == 'controller')
        da = next(w['text'] for w in x['values'] if w['id'] == x['value']) == umstieg.SATZ
        self.assertEqual(text.count(json.dumps(umstieg.SATZ)), da, worte)
        return x['value'], da

    def stand(self):
        return json.loads(self.auswahl.read_text())['controller'], self.merker.exists()

    def test_einmal(self):
        # Wer nur nachsieht, bekommt den Satz jedes Mal, und nichts wird geschrieben. Auch die App sieht manchmal nur nach, ohne etwas zu zeigen (isSetUp)
        for _ in range(2):
            self.assertEqual(self.fenster(), ('dualsense', True))
            for tun in ('show', 'check'):
                self.assertEqual(self.rufen(tun).count(umstieg.SATZ), 1, tun)
        self.assertEqual((self.stand(), sorted(p.name for p in self.d.iterdir())), (('xbox', False), ['auswahl.json']))
        # Mit der ersten Einstellung wird er fest, und die Antwort sagt es noch einmal. Danach nie wieder
        self.assertEqual((self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand()), (('dualsense', True), ('dualsense', True)))
        self.assertEqual(self.fenster(), ('dualsense', False))
        self.assertNotIn(umstieg.SATZ, self.rufen('show'))
        # Wer jetzt selbst den Weg ueber Wine waehlt, behaelt ihn, im Fenster und beim Start
        self.assertEqual((self.fenster('--choice', '{"controller": "xbox"}', '--save'), self.fenster(), self.stand()), (('xbox', False), ('xbox', False), ('xbox', True)))
        self.assertNotIn(umstieg.SATZ, self.rufen('start'))
        self.assertEqual((self.gestartet['controller'], self.stand()), ('xbox', ('xbox', True)))

    def test_mit_dem_start(self):
        self.assertEqual(self.rufen('start').count(umstieg.SATZ), 1)
        self.assertEqual((self.gestartet['controller'], self.gestartet['hud'], self.stand()), ('dualsense', 'off', ('dualsense', True)))
        self.assertNotIn(umstieg.SATZ, self.rufen('start'))

    def test_der_benchmark_merkt_sich_nichts(self):
        for _ in range(2):
            self.assertEqual(self.rufen('start', '--benchmark', 'x', '--for-app').count(umstieg.SATZ), 1)
            self.assertEqual((self.gestartet['controller'], self.stand()), ('dualsense', ('xbox', False)))

    def test_wer_es_selbst_sagt(self):
        """Was jemand mit dieser Fassung waehlt, gilt sofort, auch bevor der Satz einmal da war"""
        self.assertEqual((self.fenster('--choice', '{"controller": "xbox"}', '--save'), self.fenster(), self.stand()), (('xbox', False), ('xbox', False), ('xbox', True)))
        for wert in ('xbox', 'keyboard', 'dualsense'):
            self.merker.unlink()
            self.gespeichert('xbox')
            self.assertNotIn(umstieg.SATZ, self.rufen('start', '--controller', wert))
            self.assertEqual((self.gestartet['controller'], self.stand()), (wert, (wert, True)))

    def test_alle_anderen_merken_nichts(self):
        for controller in ('dualsense', 'keyboard', None):       # None: noch nie etwas eingestellt
            self.merker.unlink(missing_ok=True)
            self.gespeichert(controller) if controller else self.auswahl.unlink()
            self.assertEqual(self.fenster(), (controller or 'dualsense', False))
            self.assertNotIn(umstieg.SATZ, self.rufen('show')+self.rufen('start'))
            self.assertEqual(self.gestartet['controller'], controller or 'dualsense')
            # Waehlen sie irgendwann den Weg ueber Wine, ist das kein "Xbox" von frueher
            self.assertEqual((self.fenster('--choice', '{"controller": "xbox"}', '--save'), self.fenster(), self.stand()), (('xbox', False), ('xbox', False), ('xbox', True)))

    def test_mit_dem_aelteren_programm_wartet_er(self):
        """Der neue Starter, aber noch das Programm von vorher ("Later" nach dem Update, oder zurueckgegangen): Das nimmt mit "Controller" nur einen DualSense. Wer
        "Xbox" hatte, bleibt dabei, bis das neue benutzt wird, und wer "Controller" waehlt, liest darunter, was hier gilt"""
        exe, unter = self.d/'winmac.exe', lambda *w: next(v['text'] for x in json.loads(self.rufen('state', '--json', *w))['options'] if x['id'] == 'controller'
                                                         for v in x['values'] if v['id'] == 'dualsense')
        self.angaben = dict(hybrid=dict(exe=str(exe)))
        exe.write_bytes(b'MZ WINMAC_CONTROLLER')
        for _ in range(2):
            self.assertEqual((self.fenster(), self.rufen('start').count(umstieg.SATZ), self.gestartet['controller'], self.stand()), (('xbox', False), 0, 'xbox', ('xbox', False)))
        self.assertEqual((self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand()), (('xbox', False), ('xbox', False)))
        self.assertEqual((unter(), len(umstieg.NUR_DUALSENSE) <= 113), (umstieg.NUR_DUALSENSE, True))
        exe.write_bytes(b'MZ WINMAC_CONTROLLER WINMAC_NATIVE_PADS')          # umgeschaltet: jetzt kommt er, und zwar einmal
        self.assertEqual((self.fenster(), self.rufen('start').count(umstieg.SATZ), self.gestartet['controller'], self.stand()), (('dualsense', True), 1, 'dualsense', ('dualsense', True)))
        self.assertNotIn(umstieg.NUR_DUALSENSE, unter())
        exe.write_bytes(b'MZ WINMAC_CONTROLLER')                             # und wieder zurueck: Gewaehlt bleibt "Controller", der Satz darunter stimmt
        self.assertEqual((self.fenster(), unter()), (('dualsense', False), umstieg.NUR_DUALSENSE))

    def test_wenn_der_merker_nicht_geht(self):
        """Dann bleibt alles, wie es war. Sonst kaeme der Umstieg bei jedem Start wieder, auch zu dem, der laengst selbst gewaehlt hat"""
        with mock.patch.object(Path, 'touch', side_effect=PermissionError(13, 'Permission denied')):
            for _ in range(2):
                self.assertNotIn(umstieg.SATZ, self.rufen('start'))
                self.assertEqual((self.gestartet['controller'], self.stand()), ('xbox', ('xbox', False)))
            self.assertEqual((self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand()), (('xbox', False), ('xbox', False)))
            self.rufen('start', '--controller', 'dualsense')            # auch dann gilt, was jemand selbst sagt
            self.assertEqual((self.gestartet['controller'], self.stand()), ('dualsense', ('dualsense', False)))
        self.gespeichert('xbox')
        self.addCleanup(self.d.chmod, 0o700)
        for rechte, soll in ((0o500, ('xbox', False)), (0o700, ('dualsense', True))):       # sobald es wieder geht, kommt er
            self.d.chmod(rechte)
            self.assertEqual((self.fenster(), umstieg.SATZ in self.rufen('show')), (soll, soll[1]))

    def test_wenn_die_auswahl_nicht_geht(self):
        """Bricht das Speichern ab, etwa weil die Platte voll ist, hat niemand den Satz gesehen. Also ist auch der Merker nicht verbraucht"""
        with mock.patch.object(Path, 'write_text', side_effect=OSError(28, 'No space left on device')), self.assertRaises(OSError):
            self.rufen('start')
        self.assertEqual((self.gestartet, self.stand()), (None, ('xbox', False)))
        self.assertEqual(self.fenster(), ('dualsense', True))


class LogGehtAn(MitAuswahl):
    """Frueher war das Session log von sich aus aus, und "off" steht in jeder Auswahl von damals. Einmal je Mac geht es an, mit einem Satz dazu. Danach gilt, was der
    Mensch waehlt"""
    def setUp(self):
        super().setUp()
        self.merker = self.d/'log-umgestellt'
        self.gespeichert()

    def gespeichert(self, **mehr):
        self.merker.unlink(missing_ok=True)
        self.auswahl.write_text(json.dumps(dict(o.STANDARD, **dict(dict(log='off', hud='off'), **mehr))))

    def fenster(self, *worte):
        """(steht das Log auf on?, steht der Satz im Fenster?). Er steht dann zweimal da: unter der Option und vorn auf der ersten Seite"""
        z = json.loads(self.rufen('state', '--json', *worte))
        x = next(x for x in z['options'] if x['id'] == 'log')
        da = next(w['text'] for w in x['values'] if w['id'] == x['value']) == umstieg.LOG_AN
        self.assertEqual(z['notes'].count(umstieg.SATZ_LOG), da, worte)
        self.assertEqual((z['choice']['log'], z['wish']['log']), (x['value'],)*2)
        return x['value'], da

    def stand(self):
        return json.loads(self.auswahl.read_text())['log'], self.merker.exists()

    def test_von_sich_aus_an(self):
        """Wer neu anfaengt, hat es an, auf Medium, und liest nichts dazu"""
        self.assertEqual((o.STANDARD['log'], o.STANDARD['log_level']), ('on', 'medium'))
        self.auswahl.unlink()
        self.assertEqual(self.fenster(), ('on', False))
        self.assertNotIn(umstieg.SATZ_LOG, self.rufen('start'))
        self.assertEqual((self.gestartet['log'], self.gestartet['log_level'], self.stand()), ('on', 'medium', ('on', True)))

    def test_einmal(self):
        for _ in range(2):          # wer nur nachsieht, schreibt nichts
            self.assertEqual(self.fenster(), ('on', True))
            for tun in ('show', 'check'):
                self.assertEqual(self.rufen(tun).count(umstieg.SATZ_LOG), 1, tun)
        self.assertEqual((self.stand(), sorted(p.name for p in self.d.iterdir())), (('off', False), ['auswahl.json']))
        self.assertEqual((self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand(), self.fenster()), (('on', True), ('on', True), ('on', False)))
        # Wer es jetzt ausschaltet, bei dem bleibt es aus
        self.assertEqual((self.fenster('--choice', '{"log": "off"}', '--save'), self.fenster(), self.stand()), (('off', False), ('off', False), ('off', True)))
        self.assertNotIn(umstieg.SATZ_LOG, self.rufen('show')+self.rufen('start'))
        self.assertEqual((self.gestartet['log'], self.stand()), ('off', ('off', True)))

    def test_mit_dem_start(self):
        self.assertEqual(self.rufen('start', '--for-app').count(umstieg.SATZ_LOG), 1)
        self.assertEqual((self.gestartet['log'], self.gestartet['hud'], self.stand()), ('on', 'off', ('on', True)))
        self.assertNotIn(umstieg.SATZ_LOG, self.rufen('start', '--for-app'))

    def test_wer_es_selbst_sagt(self):
        """Gilt sofort, auch bevor der Satz einmal da war. Und die Antwort auf das Fenster fuer M3 und M4 ist auch eine"""
        for worte, soll in ((('--log', 'off'), 'off'), (('--log', 'on'), 'on')):
            self.gespeichert()
            self.assertNotIn(umstieg.SATZ_LOG, self.rufen('start', *worte))
            self.assertEqual((self.gestartet['log'], self.stand()), (soll, (soll, True)))
        self.gespeichert()
        self.assertEqual((self.fenster('--choice', '{"log": "off"}', '--save'), self.fenster(), self.stand()), (('off', False), ('off', False), ('off', True)))

    def test_der_benchmark_merkt_sich_nichts(self):
        """Er schreibt sein Log immer, also sagt er auch nichts dazu"""
        self.assertNotIn(umstieg.SATZ_LOG, self.rufen('start', '--benchmark', 'x', '--for-app'))
        self.assertEqual((self.gestartet['log'], self.stand(), self.fenster()), ('on', ('off', False), ('on', True)))

    def test_das_original_behaelt_seines(self):
        """Solange das Original gewaehlt ist, bleibt das Log aus, und der Umstieg wartet auf den Hybrid. Wer es dort selbst ausschaltet, hat gewaehlt"""
        self.gespeichert(version='original')
        lesen = lambda *w: (json.loads(self.rufen('state', '--json', *w))['wish']['log'], *self.stand())
        self.assertEqual((lesen(), lesen('--choice', '{"hud": "apple"}', '--save'), lesen()), (('off', 'off', False),)*3)
        self.assertEqual(lesen('--choice', '{"version": "hybrid"}', '--save'), ('on', 'on', True))
        for worte, soll in (('{"version": "original"}', 'off'), ('{"log": "off"}', 'off')):
            self.gespeichert(version='original' if 'log' in worte else 'hybrid')
            self.assertEqual(lesen('--choice', worte, '--save'), (soll, soll, 'log' in worte))
        self.assertEqual(lesen('--choice', '{"version": "hybrid"}', '--save'), ('off', 'off', True))

    def test_auch_mit_dem_aelteren_programm(self):
        """Nach "Later" oder "Go back" startet dieser Starter das Programm von vorher. Der Umstieg vom Controller wartet dann, das Log nicht: Das kann es auch"""
        exe = self.d/'winmac.exe'
        self.angaben = dict(hybrid=dict(exe=str(exe)))
        exe.write_bytes(b'MZ WINMAC_CONTROLLER')
        self.gespeichert(controller='xbox')
        self.assertEqual((self.rufen('start').count(umstieg.SATZ_LOG), self.gestartet['log'], self.gestartet['controller'], self.stand()), (1, 'on', 'xbox', ('on', True)))
        self.assertFalse((self.d/'controller-umgestellt').exists())
        # Zurueck in der Fassung davor schaltet es jemand aus. Kommt er wieder, bleibt es aus
        self.auswahl.write_text(json.dumps(dict(json.loads(self.auswahl.read_text()), log='off')))
        self.assertEqual(self.fenster(), ('off', False))

    def test_wenn_etwas_nicht_geht(self):
        """Laesst sich der Merker nicht schreiben, bleibt es aus, sonst ginge es bei jedem Start wieder an. Und bricht das Speichern ab, ist er nicht verbraucht"""
        with mock.patch.object(Path, 'touch', side_effect=PermissionError(13, 'Permission denied')):
            for _ in range(2):
                self.assertNotIn(umstieg.SATZ_LOG, self.rufen('start'))
                self.assertEqual((self.gestartet['log'], self.stand()), ('off', ('off', False)))
        with mock.patch.object(Path, 'write_text', side_effect=OSError(28, 'No space left on device')), self.assertRaises(OSError):
            self.rufen('start')
        self.assertEqual((self.gestartet, self.stand(), self.fenster()), (None, ('off', False), ('on', True)))
        self.addCleanup(self.d.chmod, 0o700)
        for rechte, soll in ((0o500, ('off', False)), (0o700, ('on', True))):
            self.d.chmod(rechte)
            self.assertEqual(self.fenster(), soll)


class GroesseBleibt(MitAuswahl):
    """Series S konnte frueher nur 1080p aus 1280 x 720. In der Auswahl von damals steht oft noch die Groesse von davor. Sie gilt nicht auf einmal"""
    def gespeichert(self, **mehr):
        (self.d/'groessen-umgestellt').unlink(missing_ok=True)
        self.auswahl.write_text(json.dumps(dict(o.STANDARD, **dict(dict(console='s', output='1440p', inner='2560x1440'), **mehr))))

    def groesse(self, *worte):
        z = json.loads(self.rufen('state', '--json', *worte))
        if z['wish']['console'] == 's':
            self.assertEqual([z['wish'][n] for n in ('output', 'inner')], [z['choice'][n] for n in ('output', 'inner')])
        return z['wish']['output'], z['wish']['inner']

    def test_einmal(self):
        klein, gross = ('1080p', '1280x720'), ('1440p', '1472x828')
        self.gespeichert()
        self.assertEqual((self.groesse(), self.groesse(), self.groesse('--choice', '{"hud": "off"}', '--save'), self.groesse()), (klein,)*4)
        self.assertEqual((self.groesse('--choice', '{"output": "1440p"}', '--save'), self.groesse()), (gross, gross))        # ab jetzt gilt, was jemand waehlt
        self.gespeichert()
        self.assertEqual((self.groesse('--choice', '{"output": "1440p"}', '--save'), self.groesse()), (gross, gross))        # auch gleich beim ersten Mal
        self.gespeichert()
        self.rufen('start')
        self.assertEqual((self.gestartet['output'], self.gestartet['inner'], self.groesse()), (*klein, klein))
        # Mit Series X stand da, was auch galt, und wer jetzt zu ihr wechselt, bekommt seine Groesse von damals
        self.gespeichert(console='x')
        self.assertEqual(self.groesse(), ('1440p', '2560x1440'))
        self.gespeichert()
        self.assertEqual((self.groesse('--choice', '{"console": "x"}', '--save'), self.groesse()), (('1440p', '2560x1440'),)*2)


class HdrGehtAn(MitAuswahl):
    """"off" steht in jeder Auswahl aus der Zeit, als HDR von sich aus aus war. Es geht einmal an, mit einem Satz dazu. Danach gilt die eigene Wahl"""
    def setUp(self):
        super().setUp()
        self.merker = self.d/'hdr-umgestellt'
        self.gespeichert()

    def gespeichert(self, **mehr):
        self.merker.unlink(missing_ok=True)
        self.auswahl.write_text(json.dumps(dict(o.STANDARD, **dict(dict(hdr='off', hud='off'), **mehr))))

    def fenster(self, *worte):
        """(steht HDR auf on?, steht der Satz im Fenster?). Er steht dann zweimal da: unter der Option und vorn auf der ersten Seite"""
        z = json.loads(self.rufen('state', '--json', *worte))
        x = next(x for x in z['options'] if x['id'] == 'hdr')
        da = next(w['text'] for w in x['values'] if w['id'] == x['value']) == umstieg.SATZ_HDR
        self.assertEqual(z['notes'].count(umstieg.SATZ_HDR), da, worte)
        return z['wish']['hdr'], da

    def stand(self):
        return json.loads(self.auswahl.read_text())['hdr'], self.merker.exists()

    def test_von_sich_aus_an(self):
        """Wer neu anfaengt, hat es an und liest nichts dazu"""
        self.auswahl.unlink()
        self.assertEqual(self.fenster(), ('on', False))
        self.assertNotIn(umstieg.SATZ_HDR, self.rufen('start'))
        self.assertEqual((self.gestartet['hdr'], self.stand()), ('on', ('on', True)))

    def test_einmal(self):
        for _ in range(2):          # wer nur nachsieht, schreibt nichts
            self.assertEqual((self.fenster(), self.rufen('show').count(umstieg.SATZ_HDR), self.stand()), (('on', True), 1, ('off', False)))
        self.assertEqual((self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand(), self.fenster()), (('on', True), ('on', True), ('on', False)))
        # Wer es jetzt ausschaltet, bei dem bleibt es aus
        self.assertEqual((self.fenster('--choice', '{"hdr": "off"}', '--save'), self.fenster(), self.stand()), (('off', False), ('off', False), ('off', True)))
        self.assertNotIn(umstieg.SATZ_HDR, self.rufen('show')+self.rufen('start'))
        self.assertEqual((self.gestartet['hdr'], self.stand()), ('off', ('off', True)))

    def test_wer_es_selbst_sagt(self):
        for worte, soll in ((('--hdr', 'off'), 'off'), (('--hdr', 'on'), 'on')):
            self.gespeichert()
            self.assertNotIn(umstieg.SATZ_HDR, self.rufen('start', *worte))
            self.assertEqual((self.gestartet['hdr'], self.stand()), (soll, (soll, True)))

    def test_es_wartet(self):
        """Auf den Hybrid, auf ein Programm, das es kann, und bis der Merker sich schreiben laesst. Der Benchmark stellt nichts um"""
        self.gespeichert(version='original')
        self.assertEqual((self.fenster(), self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand()), (('off', False), ('off', False), ('off', False)))
        self.assertEqual((self.fenster('--choice', '{"version": "hybrid"}', '--save'), self.stand()), (('on', True), ('on', True)))
        self.gespeichert()
        self.assertNotIn(umstieg.SATZ_HDR, self.rufen('start', '--benchmark', 'x', '--for-app'))
        self.assertEqual((self.gestartet['hdr'], self.stand()), ('off', ('off', False)))
        with mock.patch.object(umstieg, 'steht', return_value=False):
            self.assertNotIn(umstieg.SATZ_HDR, self.rufen('start'))
            self.assertEqual((self.gestartet['hdr'], self.stand()), ('off', ('off', False)))
        exe = self.d/'winmac.exe'
        self.angaben = dict(hybrid=dict(exe=str(exe)))
        exe.write_bytes(b'MZ WINMAC_NATIVE_PADS')
        self.assertNotIn(umstieg.SATZ_HDR, self.rufen('start'))
        self.assertEqual((self.gestartet['hdr'], self.stand()), ('off', ('off', False)))
        # und auf eine Bruecke, die dunkle Stellen zeigt wie ohne HDR. Selbst einschalten kann man es davor schon
        so = self.d/'bruecke/aarch64-unix/winmac_metal.so'
        so.parent.mkdir(parents=True)
        self.angaben['hybrid'].update(bruecke=str(so.parents[1]))
        exe.write_bytes(b'MZ WINMAC_NATIVE_PADS WINMAC_HDR')
        for namen, soll in ((b'WINMAC_HDR_SCREEN WINMAC_HDR_FG', ('off', False)), (b'WINMAC_HDR_SCREEN WINMAC_HDR_FG WINMAC_HDR_LOOK', ('on', True))):
            so.write_bytes(namen)
            self.assertEqual(self.fenster(), soll, namen)

    def test_der_merker_weiss_wer_es_war(self):
        """Der Umstieg oder ein Mensch: Danach richtet sich "Go back" (update.py, hdr_zurueck)"""
        self.rufen('start')
        self.assertEqual((self.stand(), self.merker.read_text()), (('on', True), umstieg.VON_SELBST))
        self.rufen('start', '--hud', 'apple')           # etwas anderes gewaehlt
        self.assertEqual((self.stand(), self.merker.read_text()), (('on', True), umstieg.VON_SELBST))
        self.rufen('start', '--hdr', 'on')
        self.assertEqual((self.stand(), self.merker.read_text()), (('on', True), ''))


class RedstoneGehtAn(MitAuswahl):
    """"off" steht in jeder Auswahl aus der Zeit, als es AMD Redstone hier noch nicht gab. Ab dem M5 geht es einmal an, sobald Setup es geholt hat, mit einem Satz
    dazu. Danach, und fuer jeden, der die Zwischenbilder selbst eingestellt hat, gilt die eigene Wahl"""
    def setUp(self):
        super().setUp()
        self.merker = self.d/'redstone-umgestellt'
        self.gespeichert()

    def gespeichert(self, **mehr):
        self.merker.unlink(missing_ok=True)
        self.auswahl.write_text(json.dumps(dict(o.STANDARD, **dict(dict(hud='off'), **mehr))))

    def fenster(self, *worte):
        """(gewaehlte Zwischenbilder, steht der Satz im Fenster?). Er steht dann zweimal da: unter der Option und vorn auf der ersten Seite"""
        z = json.loads(self.rufen('state', '--json', *worte))
        x = next(x for x in z['options'] if x['id'] == 'frame_generation')
        da = next(w['text'] for w in x['values'] if w['id'] == x['value']) == umstieg.SATZ_REDSTONE
        self.assertEqual(z['notes'].count(umstieg.SATZ_REDSTONE), da, worte)
        return z['wish']['frame_generation'], da

    def stand(self):
        return json.loads(self.auswahl.read_text())['frame_generation'], self.merker.exists()

    def test_sobald_es_da_ist(self):
        self.assertEqual((self.fenster(), self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand()), (('off', False), ('off', False), ('off', False)))
        redstone_ordner(self.d)
        for _ in range(2):          # wer nur nachsieht, schreibt nichts
            self.assertEqual((self.fenster(), self.rufen('show').count(umstieg.SATZ_REDSTONE), self.stand()), (('redstone', True), 1, ('off', False)))
        self.assertEqual((self.fenster('--choice', '{"hud": "off"}', '--save'), self.stand(), self.fenster()), (('redstone', True), ('redstone', True), ('redstone', False)))
        # Wer es jetzt ausschaltet, bei dem bleibt es aus
        self.assertEqual((self.fenster('--choice', '{"frame_generation": "off"}', '--save'), self.fenster(), self.stand()), (('off', False), ('off', False), ('off', True)))
        self.assertNotIn(umstieg.SATZ_REDSTONE, self.rufen('show')+self.rufen('start'))
        self.assertEqual(self.gestartet['frame_generation'], 'off')

    def test_mit_dem_start(self):
        redstone_ordner(self.d)
        self.assertEqual(self.rufen('start', '--for-app').count(json.dumps(umstieg.SATZ_REDSTONE)), 1)
        self.assertEqual((self.gestartet['frame_generation'], self.gestartet['hud'], self.stand()), ('redstone', 'off', ('redstone', True)))
        self.assertNotIn(json.dumps(umstieg.SATZ_REDSTONE), self.rufen('start', '--for-app'))

    def test_wer_selbst_waehlt(self):
        """Apple MetalFX bleibt, und ein "off" von Hand auch, gleich ob vorher oder nachher"""
        for frueher in (True, False):
            self.gespeichert()
            if frueher:
                self.assertEqual((self.fenster('--choice', '{"frame_generation": "off"}', '--save'), self.stand()), (('off', False), ('off', True)))
                redstone_ordner(self.d)
            else:
                self.assertNotIn(umstieg.SATZ_REDSTONE, self.rufen('start', '--frame-generation', 'off'))
            self.assertEqual((self.fenster(), self.stand()), (('off', False), ('off', True)))
        self.gespeichert(frame_generation='on')
        self.assertEqual((self.fenster(), self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand()), (('on', False), ('on', False), ('on', False)))

    def test_nur_wo_wir_es_empfehlen(self):
        """Nicht vor dem M5, nicht beim Original und nicht bei 1440p, dort geht es gar nicht. Der Wechsel wartet, und nichts ist verbraucht"""
        redstone_ordner(self.d)
        self.mac = 'M4 Max 48'
        self.assertEqual((self.fenster(), self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand()), (('off', False), ('off', False), ('off', False)))
        self.mac = 'M5 Pro 24'
        for mehr, zurueck in ((dict(output='1440p', inner='1472x828'), '{"output": "1080p", "inner": "1280x720"}'), (dict(version='original'), '{"version": "hybrid"}')):
            self.gespeichert(**mehr)
            self.assertEqual((self.fenster(), self.fenster('--choice', '{"hud": "apple"}', '--save'), self.stand()), (('off', False), ('off', False), ('off', False)), mehr)
            self.assertEqual((self.fenster('--choice', zurueck, '--save'), self.stand()), (('redstone', True), ('redstone', True)), mehr)
        # Und wer im selben Zug auf 1440p geht, fuer den geht es nicht an
        self.gespeichert()
        self.assertEqual((self.fenster('--choice', '{"output": "1440p"}', '--save'), self.stand()), (('off', False), ('off', False)))

    def test_hdr_bleibt(self):
        """HDR und Zwischenbilder gehen zusammen: Keines haelt das andere auf"""
        redstone_ordner(self.d)
        for vorher, worte, soll in (('on', (), 'on'), ('on', ('--hdr', 'off'), 'off'), ('off', (), 'on'), ('off', ('--hdr', 'off'), 'off')):
            self.gespeichert(hdr=vorher)
            (self.d/'hdr-umgestellt').unlink(missing_ok=True)
            self.assertIn(umstieg.SATZ_REDSTONE, self.rufen('start', *worte))
            self.assertEqual((self.gestartet['hdr'], self.gestartet['frame_generation'], self.stand()), (soll, 'redstone', ('redstone', True)), worte)

    def test_der_benchmark_merkt_sich_nichts(self):
        redstone_ordner(self.d)
        self.assertNotIn(json.dumps(umstieg.SATZ_REDSTONE), self.rufen('start', '--benchmark', 'x', '--for-app'))
        self.assertEqual((self.gestartet['frame_generation'], self.stand(), self.fenster()), ('off', ('off', False), ('redstone', True)))

    def test_wenn_etwas_nicht_geht(self):
        """Laesst sich der Merker nicht schreiben, bleibt es aus, sonst ginge es bei jedem Start wieder an"""
        redstone_ordner(self.d)
        with mock.patch.object(Path, 'touch', side_effect=PermissionError(13, 'Permission denied')):
            self.assertNotIn(umstieg.SATZ_REDSTONE, self.rufen('start'))
            self.assertEqual((self.gestartet['frame_generation'], self.stand()), ('off', ('off', False)))
        self.addCleanup(self.d.chmod, 0o700)
        for rechte, soll in ((0o500, ('off', False)), (0o700, ('redstone', True))):
            self.d.chmod(rechte)
            self.assertEqual(self.fenster(), soll)


@unittest.skipUnless(os.environ.get('WINMAC_HYBRID_PFADE'), 'nur mit WINMAC_HYBRID_PFADE=.../pfade.json')
class DieserMac(unittest.TestCase):
    """Dieselben Kombinationen mit den echten Teilen dieses Macs: Umgebung und Befehl, wie sie starten wuerden. Startet nichts."""

    def test_jede_kombination_hier(self):
        lage = Lage.lesen()
        n, gesperrt = 0, {}
        for wahl in kombinationen():
            fehler = o.fehler(wahl, lage)
            if fehler:
                for f in fehler:
                    gesperrt[f] = gesperrt.get(f, 0)+1
                continue
            e, a = u.bauen(wahl, lage, lage.orte.laeufe/'SESSION')
            b = u.befehl(wahl, lage.orte, a['konsole'])
            self.assertTrue(Path(b[0]).is_file() and Path(b[1]).is_file(), b)
            self.assertEqual((b[2:4], b[5]), (['run', '--execute'], '--console'))
            self.assertTrue(a['innen'][0] >= 1280 and a['innen'][1] >= 720)
            self.assertEqual({k: e[k] for k in u.SCHUTZ}, u.SCHUTZ)
            n += 1
        print('%d combinations on this Mac' % n)
        for f, k in sorted(gesperrt.items(), key=lambda x: -x[1]):
            print('  not here (%d): %s' % (k, f))
        self.assertTrue(n)


if __name__ == '__main__':
    unittest.main(verbosity=1)
