# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Jede Kombination der Optionen trocken durchgerechnet (Umgebung und Befehl), die Regeln je Chip und die Profile auf
nachgestellten Macs. Startet nichts.   /usr/bin/python3 -I -B test_optionen.py"""
import ast
import contextlib
import hashlib
import importlib.util
import io
import itertools
import json
import os
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER.parent), str(HIER.parents[1]/'einrichten')]
import starter                                              # noqa: E402
from kern import benchmark, fenster, lauf, optionen as o, profile, umgebung as u, umstieg, werkstatt, zaun      # noqa: E402
from kern.lage import M3, M5, RAM_X, Lage                   # noqa: E402
from kern.orte import AELTER, Fassung, Orte                 # noqa: E402

REGLER = {'draw_distance': (0.2, 0.7, 1.0, 1.5), 'pedestrians': (0.0, 0.5, 1.5), 'traffic': (0.0, 1.0, 1.5), 'sharpness': (0, 50, 100)}
# Chip, GPU-Familie, Klasse, GB
MACS = {'M1 16': ('Apple M1', 1007, 'base', 16), 'M2 Max 32': ('Apple M2 Max', 1008, 'max', 32), 'M3 Pro 18': ('Apple M3 Pro', 1009, 'pro', 18),
        'M4 16': ('Apple M4', 1009, 'base', 16), 'M4 Max 48': ('Apple M4 Max', 1009, 'max', 48), 'M5 16': ('Apple M5', 1010, 'base', 16),
        'M5 24': ('Apple M5', 1010, 'base', 24), 'M5 Pro 24': ('Apple M5 Pro', 1010, 'pro', 24), 'M5 Max 36': ('Apple M5 Max', 1010, 'max', 36),
        'M5 Max 64': ('Apple M5 Max', 1010, 'max', 64), 'M6 Max 64': ('Apple M6 Max', 1011, 'max', 64), 'unknown': ('Apple Z9', None, None, 16)}
EMPFOHLEN = {'M1 16': 'basic', 'M2 Max 32': 'basic', 'M3 Pro 18': 'metalfx', 'M4 16': 'metalfx', 'M4 Max 48': 'metalfx-max', 'M5 16': 'compact',
             'M5 24': 'compact', 'M5 Pro 24': 'standard', 'M5 Max 36': 'max', 'M5 Max 64': 'max', 'M6 Max 64': 'max', 'unknown': 'basic'}


def platz(gb):
    """WINMAC_METAL_ATOMIC_ROOM bis M4"""
    return '2' if gb > 32 else '1' if gb >= 24 else '0'


def geraet(name):
    chip, familie, klasse, gb = MACS[name]
    return dict(chip=chip, familie=familie, klasse=klasse, ram_gib=gb, macos='27.2.1', modell_kurz='MacBook Pro')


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


def werte(x):
    return [w.id for w in x.werte]+list(REGLER.get(x.id, ()))


def kombinationen():
    """Alle Kombinationen der festen Werte. Die Regler wandern dabei ueber ihre Enden und die gefahrenen Werte. Zwischenbilder haengen nur am Bildweg:
    Mit ihnen genuegt je ein Controller, ein Bildschirm, eine Anzeige und eine Aufzeichnung. Ohne sie zaehlt der zweite Schalter nicht. Ebenso die Groessen
    und Bildraten, die spaeter dazukamen: Alles mit allem waeren elfmal so viele. "M3/M4 Experimental Shader Speedup" und HDR aendern ueberall denselben einen Schalter und haben
    ihre eigene Pruefung."""
    haupt = [x for x in o.OPTIONEN if x.id not in REGLER
             and x.id not in ('m5_shaders', 'hdr', 'memory', 'button_layout')
             and not x.id.startswith('memory_')]
    egal = ('controller', 'display', 'prewarmed', 'hud', 'log', 'log_level', 'button_layout')
    erste = dict(output=('1080p', '1440p'), inner=('1280x720', '1472x828', 'game'), frame_rate=('30',))
    for spaeter, nur in ((False, erste), (True, {n: (o.STANDARD[n],) for n in egal})):
        for i, kombi in enumerate(itertools.product(*(('hybrid',) if x.id == 'version' else nur.get(x.id) or werte(x) for x in haupt))):
            wahl = dict(o.STANDARD, **{x.id: w for x, w in zip(haupt, kombi)})
            an = wahl['frame_generation'] == 'on'
            if an and any(wahl[n] != o.STANDARD[n] for n in egal) or not an and wahl['frame_generation_cleanup'] == 'off':
                continue
            if spaeter != (o.neue_groesse(wahl) or wahl['output'] == '4k' or wahl['frame_rate'] != '30'):
                continue
            for n, (name, stufen) in enumerate(REGLER.items()):
                wahl[name] = stufen[(i >> n) % len(stufen)]
            yield wahl


class Alle(unittest.TestCase):
    def test_button_layout_defaults_and_environment(self):
        lage = mac('M5 16')
        xbox = u.bauen(dict(o.STANDARD), lage)[0]
        self.assertEqual(o.STANDARD['button_layout'], 'xbox')
        self.assertEqual([w.id for w in o.NACH_ID['button_layout'].werte], ['xbox', 'playstation'])
        self.assertNotIn('WINMAC_BUTTON_LAYOUT', xbox)
        self.assertNotIn('WINMAC_PS_PROMPTS', xbox)

        playstation = u.bauen(dict(o.STANDARD, button_layout='playstation'), lage)[0]
        self.assertEqual(playstation['WINMAC_BUTTON_LAYOUT'], 'playstation')
        self.assertEqual(playstation['WINMAC_PS_PROMPTS'], '1')

        old = o.fertig(o.gemerkt({'button_layout': 'automatic'}))
        self.assertEqual(old['button_layout'], 'xbox')

        with self.assertRaises(ValueError):
            o.fertig(dict(button_layout='unknown'))

    def test_experimental_memory_defaults_and_environment(self):
        lage = mac('M5 16')
        stock = u.bauen(dict(o.STANDARD), lage)[0]
        for name, _, _, switch, _ in o.MEMORY:
            if switch == 'WINMAC_METAL_TARGET_EVICT_ANY':
                self.assertEqual(stock[switch], '0')
            else:
                self.assertNotIn(switch, stock)
        self.assertEqual(stock['WINMAC_METAL_TARGET_EVICT'], '0')

        self.assertEqual(o.STANDARD['memory'], 'off')
        self.assertTrue(all(o.STANDARD[name] == 'off' for name, *_ in o.MEMORY))

        for name, _, _, switch, _ in o.MEMORY:
            enabled = dict(o.STANDARD, memory='on', **{name: 'on'})
            e = u.bauen(enabled, lage)[0]
            if name == 'memory_background':
                self.assertEqual(e[switch], '1')
            else:
                self.assertEqual(e[switch], '1')
            if name == 'memory_targets':
                self.assertEqual(e['WINMAC_METAL_TARGET_EVICT'], '1')

        disabled = dict(o.STANDARD, memory='off', memory_governor='on',
                        memory_targets='on', memory_wraps='on', memory_depth='on',
                        memory_background='on')
        e = u.bauen(disabled, lage)[0]
        for _, _, _, switch, _ in o.MEMORY:
            if switch == 'WINMAC_METAL_TARGET_EVICT_ANY':
                self.assertEqual(e[switch], '0')
            else:
                self.assertNotIn(switch, e)

        original = dict(o.STANDARD, version='original', memory='on')
        self.assertTrue(o.sperre('memory', 'on', original))
        self.assertTrue(o.sperre('memory_governor', 'on', original))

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
                self.assertTrue(privat is not False or (wahl['fsr4'], o.neue_groesse(wahl), wahl['output'] == '4k', wahl['inner'] == '1472x828') == ('off', False, False, False), wahl)
                self.assertTrue(privat is not False or wahl['frame_generation'] == 'off' or wahl['console'] == 's', wahl)
        print('allowed combinations: %s' % gesamt)
        # 4 Bildwege (X 1080p, X 1440p in 1472x828, X 1440p nach Wahl des Spiels, S 1080p) mal 3 Controller, 3 Bildschirme,
        # 2 vorgewaermt, 3 Anzeigen, 2 Log, 3 Stufen; mal FSR 4 an/aus und Strahlen an/aus; M1 mit 16 GB nur Series S ohne Strahlen.
        # Ohne den privaten Ordner bleiben drei Bildwege, ohne 1472x828 und ohne FSR 4; mit den Angaben zum Spiel, die Setup holt, sind es alle.
        # Dazu die mit Zwischenbildern, mit und ohne Bewegungspflege; nicht, wo das Spiel selbst hochrechnet (1440p nach seiner Wahl, Series X
        # ohne den Ordner)
        # Spaeter kamen dazu: mit Series X elf Bildwege (drei bei 1080p, vier bei 1440p, vier bei 4K) und 4K nach Wahl des Spiels, dazu drei Bildraten fuer
        # jeden Weg, die alten eingeschlossen. Zwischenbilder nur mit 30 und nicht bei 4K, also bei sieben der neuen. Ohne den Ordner bleiben die Bildraten
        rest, mit = 3*3*2*3*2*3, 2
        neue, raten = 11+1, 3
        voll = 4*rest+3*mit+neue+raten*(4+neue)+7*mit
        self.assertEqual(gesamt, {'M5 Pro 24': voll*2*2, 'M4 Max 48': voll*2*2, 'M1 16': (rest+mit+raten)*2, 'M5 Pro 24 alone': (3*rest+mit+3*raten)*2,
                                  'M5 Pro 24 with notes from Setup': voll*2*2})

    def pruefen(self, wahl, e, a, lage):
        b, h = a['innen']
        self.assertTrue(b >= 1280 and h >= 720, (wahl, a))
        self.assertEqual((e['WINMAC_M4_RESID_WARTEN'], e['WINMAC_M4_FLUG'], e['WINMAC_M4_NOTBREMSE']), ('5', '1', '6'))
        self.assertEqual(e['WINMAC_SHADER_HINWEIS'], '1')
        self.assertEqual((e['WINMAC_METALFX_FG'], e['WINMAC_METALFX_FG_CLEAN']), tuple(str(int(wahl[n] == 'on')) for n in ('frame_generation', 'frame_generation_cleanup')))
        self.assertEqual((e['WINMAC_METALFX_FG_EXPLICIT'], e['WINMAC_METALFX_FG_CLEAN_EXPLICIT']), ('1', '1'))      # die Wahl hier vor settings.ini
        self.assertEqual((e['LANG'], [n for n in e if n.startswith('LC_')]), ('C', []))      # die Sprache des Macs, Zahlen mit Punkt
        for nie in ('WINMAC_M4_PASS_PROFILE', 'WINMAC_METAL_GPU_TIMES'):
            self.assertEqual(e.get(nie, '0'), '0')
        if wahl['console'] == 's':
            self.assertEqual((a['konsole'], e['WINMAC_OUTPUT'], (b, h)), ('series-s', '1920x1080', (1280, 720)))
        if wahl['inner'] != 'game':
            self.assertEqual(wahl['inner'], '%dx%d' % (b, h))
        neu = o.neue_groesse(wahl)
        self.assertEqual((e.get('WINMAC_RENDER_AT'), e['WINMAC_OUTPUT']), (wahl['inner'] if neu else None, '%dx%d' % o.AUSGABE[wahl['output']]))
        self.assertTrue(not neu or (e['WINMAC_TEST_SERIES_X_1440'], e['WINMAC_UPSCALER_MODE'], e['WINMAC_SERIES_X_TEMPORAL']) == ('0', 'quality', '1'), wahl)
        self.assertEqual((e.get('WINMAC_FRAME_HZ'), 'winmac_gpu::frame=info' in e['WINMAC_LOG']), (None, False) if wahl['frame_rate'] == '30' else (wahl['frame_rate'], True))
        self.assertEqual(e['WINMAC_FSR4'] == '412', wahl['fsr4'] == 'on')
        self.assertEqual('WINMAC_METAL_RT' in e, wahl['raytracing'] == 'on')
        self.assertTrue(wahl['raytracing'] == 'off' or lage.familie >= M3)
        self.assertEqual('WINMAC_FULLSCREEN' in e, wahl['display'] != 'window')
        self.assertEqual(e.get('WINMAC_METAL_BOUNDS'), '1' if lage.familie < M5 else None)
        self.assertEqual(e['WINMAC_M4_VIS_ALIAS'], '2' if lage.familie == M3 else '1')
        self.assertEqual(e.get('WINMAC_METAL_ATOMIC_ROOM'), None if lage.familie >= M5 else platz(lage.geraet['ram_gib']))
        self.assertEqual(e.get('WINMAC_METAL_FRAME_LEVELS') == '1', wahl['log'] == 'on' and wahl['log_level'] == 'high')
        self.assertEqual(float(e['WINMAC_CROWD_DENSITY']), wahl['pedestrians'])
        self.assertEqual(e.get('WINMAC_METAL_BUDGET_GB'), {24: '12', 16: '7.2', 48: None}[lage.geraet['ram_gib']])
        self.assertEqual('WINMAC_SPILL_SHADERS' in e, lage.geraet['ram_gib'] < 20)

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
                       dict(WINMAC_RENDER_AT='1920x1080', WINMAC_SERIES_X_TEMPORAL='0'), dict(WINMAC_FRAME_HZ='0'), dict(WINMAC_FRAME_HZ='30'), dict(WINMAC_FRAME_HZ='unlimited'),
                       dict(WINMAC_KEYS='menu:Enter'), dict(WINMAC_PAD_SCRIPT='1:on'), dict(DYLD_INSERT_LIBRARIES='x')):
            with self.assertRaises(ValueError, msg=falsch):
                u.pruefen({**gut, **falsch}, 'series-x')
        with self.assertRaises(ValueError):         # und umgekehrt: gewaehlt, aber nicht an
            u.pruefen(gut, 'series-x', True)
        an = u.bauen(dict(o.STANDARD, frame_generation='on'), mac())[0]
        u.pruefen(an, 'series-x', True)
        with self.assertRaises(ValueError):
            u.pruefen(dict(an, WINMAC_FRAME_HZ='60'), 'series-x', True)

    def test_die_umgebung_von_vorher_bleibt(self):
        """Wer nichts Neues waehlt, startet Zeichen fuer Zeichen mit denselben Schaltern wie vor den neuen Groessen und Bildraten: Aendert sich bei der Vorgabe auch
        nur einer, muss jeder Mac seine Shader noch einmal vorbereiten, und die alten Fahrten belegen nichts mehr. Ist eine andere Aenderung gewollt, gehoeren
        hier die neuen Summen hin. Was seither dazukam, zaehlt fuer die Shader nicht und steht darum nicht in den Summen: ein Schalter ueberall, auf M1 bis M4 der
        Platz hinter kleinen Texturen, auf M3 und M4 der andere Umgang mit den Zwischenspeichern der Karte. Die Summen der anderen Macs sind aus der letzten
        Fassung, die "M3/M4 Experimental Shader Speedup" noch nicht kannte"""
        spiel = dict(o.STANDARD, output='1440p', inner='game')
        for name, privat, wahl, soll in (('M5 Pro 24', True, 'standard', (374, 85998)),
                                         ('M5 Pro 24', True, 'max', (374, 65524)),
                                         ('M5 Pro 24', True, 'compact', (376, 7599)),
                                         ('M5 Pro 24', True, spiel, (374, 33511)),
                                         ('M5 Pro 24', False, 'standard', (372, 10618)),
                                         ('M5 Pro 24', False, 'compact', (374, 98268)),
                                         ('M5 Pro 24', False, spiel, (372, 95906)),
                                         ('M5 Max 64', True, 'max', (373, 62202)),
                                         ('M4 Max 48', True, 'metalfx-max', (373, 97665)),
                                         ('M4 16', True, 'metalfx', (381, 7792)),
                                         ('M3 Pro 18', True, 'metalfx', (381, 48020)),
                                         ('M2 Max 32', True, 'basic', (344, 63959)),
                                         ('M1 16', True, 'basic', (349, 23064))):
            e = u.bauen(profile.anwenden(wahl, o.STANDARD) if isinstance(wahl, str) else wahl, mac(name, privat=privat))[0]
            self.assertEqual(e.pop('WINMAC_NATIVE_PADS'), 'any')
            familie, gb = MACS[name][1], MACS[name][3]
            self.assertEqual(e.pop('WINMAC_METAL_ATOMIC_ROOM', None), None if familie >= M5 else platz(gb), name)
            self.assertEqual(e['WINMAC_M4_VIS_ALIAS'], '2' if familie == 1009 else '1', name)
            e['WINMAC_M4_VIS_ALIAS'] = '1'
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
        """Von sich aus aus und in keinem Profil, denn es haengt am Bildschirm. An kommt genau ein Schalter dazu, aus steht er gar nicht da. Mit Zwischenbildern geht
        es nicht, und wer die danach einschaltet, erfaehrt den Grund. Ein aelteres Programm oder eine aeltere Bruecke wuerde den Schalter still uebergehen"""
        lage = mac()
        self.assertEqual((o.STANDARD['hdr'], [k for k, p in profile.PROFILE.items() if 'hdr' in p['settings']]), ('off', []))
        an, grund = dict(o.STANDARD, hdr='on'), 'Not together with frame generation.'
        self.assertEqual((o.fehler(an, lage), o.stand('hdr', 'on', an, lage)[0], profile.profil_von(an)), ([], o.UNTESTED, 'standard'))
        for wahl in (o.STANDARD, profile.anwenden('compact', o.STANDARD), profile.anwenden('max', o.STANDARD)):
            aus, ein = (u.bauen(dict(wahl, hdr=x), lage)[0] for x in ('off', 'on'))
            self.assertEqual({n: (aus.get(n), ein.get(n)) for n in {*aus, *ein} if aus.get(n) != ein.get(n)}, {'WINMAC_HDR': (None, '1')})
        beide = dict(an, frame_generation='on')
        self.assertTrue(o.sperre('hdr', 'on', beide, lage).startswith(grund))
        wahl, saetze = o.angepasst(beide, lage)
        self.assertEqual((wahl['frame_generation'], wahl['hdr']), ('on', 'off'))
        self.assertEqual(len(saetze), 1)
        self.assertTrue(saetze[0].startswith('HDR: Off. '+grund), saetze)
        with self.assertRaises(ValueError):
            u.bauen(beide, lage)
        with tempfile.TemporaryDirectory() as d:
            exe, so = Path(d)/'winmac.exe', Path(d)/'bruecke/aarch64-unix/winmac_metal.so'
            so.parent.mkdir(parents=True)
            for programm, bruecke, soll in ((b'..', b'..', AELTER), (b'WINMAC_HDR', b'..', AELTER), (b'..', b'WINMAC_HDR_SCREEN', AELTER), (b'WINMAC_HDR', b'WINMAC_HDR_SCREEN', '')):
                exe.write_bytes(programm)
                so.write_bytes(bruecke)
                self.assertEqual(Fassung(dict(exe=str(exe), bruecke=str(so.parents[1]))).ohne_hdr(), soll, (programm, bruecke))
        self.assertEqual(Fassung({}).ohne_hdr(), '')

    def test_dieselben_groessen_wie_im_programm(self):
        """hooks.rs prueft das Paar noch einmal selbst. Nimmt es eines nicht, liefe das Spiel still in einer anderen Groesse als im Fenster steht"""
        rust = (HIER.parents[2]/o.HOOKS).read_text(encoding='utf-8')
        if 'fn render_at' not in rust:
            self.skipTest('hooks.rs has no render_at yet')
        listen = [[(int(b), int(h)) for b, h in re.findall(r'\((\d+), (\d+)\)', x)] for x in re.findall(r'\bconst \w+: [^;=]*\(i32, i32\)[^=]*= &?\[(.*?)\];', rust, re.S)]
        self.assertIn([*o.INNEN.values()], listen)
        self.assertIn([*o.AUSGABE.values()], listen)


def texte(datei):
    """Alle Zeichenketten eines Python-Programms ausser den Beschreibungen seiner Funktionen."""
    baum = ast.parse(datei.read_text(encoding='utf-8'))
    beschreibung = {id(k.body[0].value) for k in ast.walk(baum) if isinstance(k, (ast.Module, ast.ClassDef, ast.FunctionDef)) and k.body
                    and isinstance(k.body[0], ast.Expr)}
    return [k.value for k in ast.walk(baum) if isinstance(k, ast.Constant) and isinstance(k.value, str) and id(k) not in beschreibung]


class Regeln(unittest.TestCase):
    def test_series_s_und_1440p(self):
        wahl, saetze = o.angepasst(dict(profile.anwenden('max', o.STANDARD), console='s'), mac('M5 Max 64'))
        self.assertEqual((wahl['output'], wahl['inner']), ('1080p', '1280x720'))
        self.assertEqual(len(saetze), 1)

    def test_was_der_chip_nicht_kann(self):
        for name, option, wert, satz in (('M2 Max 32', 'raytracing', 'on', 'Needs an M3 chip or newer.'),
                                         ('M5 16', 'console', 'x', 'Needs 24 GB of memory.')):
            self.assertEqual(o.sperre(option, wert, o.STANDARD, mac(name)), satz)
            self.assertNotEqual(o.angepasst(o.STANDARD, mac(name))[0][option], wert)
        for name in ('M5 Pro 24', 'M5 Max 64', 'M6 Max 64'):
            self.assertEqual(o.fehler(o.STANDARD, mac(name)), [])

    def test_fsr4_auf_jedem_chip(self):
        """Vor dem M5 ist es aus, bis es jemand einschaltet. Dort steht dabei, dass es laenger dauert und niemand es probiert hat"""
        an = dict(o.STANDARD, console='s', raytracing='off')
        for name in ('M1 16', 'M2 Max 32', 'M3 Pro 18', 'M4 16', 'M4 Max 48'):
            m = mac(name)
            self.assertEqual((o.sperre('fsr4', 'on', an, m), o.angepasst(an, m)[0]['fsr4']), ('', 'on'), name)
            self.assertEqual(o.stand('fsr4', 'on', an, m), (o.UNTESTED, m.fsr4_laenger()), name)
            self.assertIn('takes the graphics chip longer', m.fsr4_laenger())
            self.assertEqual(profile.anwenden(profile.empfehlung(m.geraet)[0], o.STANDARD)['fsr4'], 'off', name)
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
        z = fenster.aufbauen(m5, dict(o.STANDARD, console='s', output='1440p'))
        self.assertTrue(z['notes'][0].startswith('Output: 1080p. Series S stops at 1080p'))

    def test_series_s_nennt_den_grund_und_den_ausweg(self):
        """Mit Series S ist bei den Groessen nichts zu waehlen. Alle anderen nennen denselben Grund, also steht er im Fenster nur einmal, und unter der Ausgabe
        stellt ein Knopf auf Series X um. Den gibt es nur, wo dieser Mac das kann, und nie mit Series X. Der Leitfaden sagt es mit denselben Worten. In
        `buttons` steht er nicht: Das Fenster der Fassung davor fragt nach einem Update schon diesen Kern, und bei ihm holt jeder Knopf dort FSR 4"""
        ausgabe, knopf = o.NACH_ID['output'], dict(title='Use Series X', option='console', value='x')
        for name, (_, _, _, gb) in MACS.items():
            for lage in (mac(name), mac(name, privat=False)):
                for konsole, aus, innen in itertools.product('xs', o.AUSGABE, (*o.INNEN, 'game')):
                    wahl = o.angepasst(dict(o.STANDARD, console=konsole, output=aus, inner=innen), lage)[0]
                    self.assertEqual(fenster.knoepfe(ausgabe, wahl, lage), dict(buttons=[], instead=knopf if konsole == 's' and gb >= RAM_X else None), (name, konsole, aus, innen))
        nur_s = dict(o.STANDARD, console='s')
        for wahl, lage in ((nur_s, mac(pruefung={'series_x': dict(geht='nein', grund='x')})), (dict(nur_s, version='original'), mac())):
            self.assertIsNone(fenster.knoepfe(ausgabe, wahl, lage)['instead'])

        def optionen(wahl):
            return {x['id']: x for x in fenster.aufbauen(mac(), wahl)['options']}
        s = optionen(nur_s)
        self.assertEqual([n for n, z in s.items() if z['instead']], ['output'])
        x = optionen(o.fertig({knopf['option']: knopf['value']}, nur_s))
        self.assertEqual((x['console']['value'], x['output']['instead'], [w['id'] for w in x['output']['values'] if w['blocked']]), ('x', None, []))
        leitfaden = dict(re.findall(r'^\| \*\*(.+?)\*\* \| (.+) \|$', (HIER.parents[2]/'GUIDE.md').read_text(encoding='utf-8'), re.M))
        for option, einzige, zeile in (('output', '1080p', 'Console'), ('inner', '1280x720', 'Rendered at')):
            grau = [w for w in s[option]['values'] if w['id'] != einzige]
            self.assertEqual((len({w['blocked'] for w in grau}), {w['rule'] for w in grau}), (1, {True}), option)
            satz = grau[0]['blocked'].split('. ')[0].rstrip('.')
            self.assertTrue(satz.startswith('Series S '), satz)
            self.assertIn(satz[9:], leitfaden[zeile])
        for wort in ('**%s**' % knopf['title'], '%d GB of memory' % RAM_X, *(w.name for w in ausgabe.werte)):
            self.assertIn(wort, leitfaden['Output'])

    def test_zwischenbilder(self):
        """Von sich aus aus, in jedem Profil. An gehen sie nur, wo MetalFX sie anbietet und einer unserer Skalierer Tiefe und Bewegung bekommt. Sonst ist der
        Schalter grau, mit dem Grund. Der zweite ist nur zu bedienen, wenn der erste an ist."""
        self.assertEqual((o.STANDARD['frame_generation'], o.STANDARD['frame_generation_cleanup']), ('off', 'on'))
        self.assertEqual({p['settings']['frame_generation'] for p in profile.PROFILE.values()}, {'off'})
        an, voll, allein = dict(o.STANDARD, frame_generation='on'), mac(), mac(privat=False)
        grund = lambda wahl, lage: o.sperre('frame_generation', 'on', wahl, lage)
        self.assertEqual([grund(dict(o.STANDARD, fsr4=x), voll) for x in ('on', 'off')], ['', ''])
        self.assertIn('needs the title notes', grund(o.STANDARD, allein))
        self.assertEqual(grund(dict(o.STANDARD, console='s', fsr4='off'), allein), '')
        gross = dict(o.STANDARD, output='1440p')
        self.assertEqual(grund(dict(gross, inner='1472x828'), voll), '')
        self.assertRegex(grund(dict(gross, inner='game'), voll), r'^Not with the size the game chooses\..* gets no motion')
        self.assertEqual([grund(dict(gross, inner=x), voll) for x in o.INNEN], ['']*len(o.INNEN))
        self.assertTrue(grund(dict(o.STANDARD, output='4k', inner='1920x1080'), voll).startswith('Not at 4K'))
        for rate in ('40', '60', 'max'):
            self.assertTrue(grund(dict(o.STANDARD, frame_rate=rate), voll).startswith('Only with a frame rate of 30'))
            self.assertEqual(o.angepasst(dict(an, frame_rate=rate), voll)[0], dict(o.STANDARD, frame_rate=rate))        # die Bildrate bleibt, die Zwischenbilder gehen aus
        self.assertIn('needs the title notes', grund(dict(gross, inner='game'), allein))        # der Weg, der hier wirklich hilft
        alt = mac(pruefung={'frame_generation': dict(geht='nein', grund='Needs macOS 26.')})
        self.assertEqual((grund(o.STANDARD, alt), o.angepasst(an, alt)[0]['frame_generation']), ('Needs macOS 26.', 'off'))
        self.assertIn(('Frame generation', 'Needs macOS 26.'), alt.fehlliste())
        for wahl, lage in ((an, voll), (o.STANDARD, voll), (an, alt), (dict(gross, inner='game', frame_generation='on'), voll)):
            z = {x['id']: x for x in fenster.aufbauen(lage, wahl)['options']}
            fg, pflege = z['frame_generation'], z['frame_generation_cleanup']
            self.assertEqual((fg['card'], pflege['card'], fg['applies']), ('picture', 'picture', True))
            self.assertEqual((fg['value'], pflege['applies']), ('on', True) if wahl is an and lage is voll else ('off', False))
            self.assertEqual(next(w for w in fg['values'] if w['id'] == 'on')['blocked'], grund(wahl, lage))
        for x in ('frame_generation', 'frame_generation_cleanup'):
            self.assertNotRegex(o.NACH_ID[x].text, r'(?i)double|twice|faster fps|more fps|boost')
        self.assertIn('the game gets no faster', o.NACH_ID['frame_generation'].text)
        # Gefahren ist es bisher nur mit Series X.
        self.assertEqual([o.stand('frame_generation', 'on', dict(an, **x))[0] for x in ({}, dict(console='s'))], [o.TESTED, o.UNTESTED])

    def test_welche_groessen_zusammen_gehen(self):
        """Nie groesser als die Ausgabe, je Seite weniger als dreifach vergroessert, die Wahl des Spiels nur ueber 1080p. Series S kennt nur eine Groesse"""
        frei = lambda **mehr: o.moeglich('inner', dict(o.STANDARD, **mehr), mac())
        alle = [*o.INNEN]
        self.assertEqual(alle, ['1280x720', '1472x828', '1664x936', '1920x1080', '2560x1440'])
        self.assertEqual({a: frei(output=a) for a in o.AUSGABE}, {'1080p': alle[:4], '1440p': [*alle[:5], 'game'], '4k': [*alle[1:], 'game']})
        self.assertEqual(frei(console='s'), ['1280x720'])
        self.assertEqual(o.moeglich('output', dict(o.STANDARD, console='s')), ['1080p'])
        self.assertEqual({p: o.neue_groesse(dict(o.STANDARD, output=p[0], inner=p[1])) for p in o.ALTE_PAARE}, dict.fromkeys(o.ALTE_PAARE, False))
        for aus, text in (('4k', 'Rendered at 2560 × 1440, shown at 3840 × 2160'), ('1440p', 'Native: rendered and shown at 2560 × 1440, nothing is scaled up')):
            self.assertEqual(fenster.groessentext(dict(o.STANDARD, output=aus, inner='2560x1440')), text)
        self.assertEqual(u.bauen(dict(o.STANDARD, output='4k', inner='game'), mac())[1]['innen'], (2560, 1440))
        # Genau eine Groesse je Ausgabe heisst in der Auswahl native: die der Ausgabe selbst. Mit 3840x2160 beendet sich das Spiel beim Laden, das gibt es nicht
        for aus, nativ in (('1080p', ['1920x1080']), ('1440p', ['2560x1440']), ('4k', [])):
            namen = {w.id: o.wertname('inner', w, dict(o.STANDARD, output=aus)) for w in o.NACH_ID['inner'].werte}
            self.assertEqual([n for n, x in namen.items() if x.endswith(', native')], nativ)
        self.assertEqual(o.wertname('output', o.NACH_ID['output'].werte[0], o.STANDARD), '1080p')

    def test_was_eine_groesse_gekostet_hat(self):
        """Bilder je Sekunde stehen nur bei einem Paar, das gefahren wurde, und nur so, wie es gefahren wurde. Geprueft heisst es damit noch nicht"""
        for (aus, innen), bilder in o.PROBEN.items():
            wahl = dict(o.STANDARD, output=aus, inner=innen)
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

    def test_die_vorgabe_zu_jeder_ausgabe(self):
        """Wer die Ausgabe wechselt, bekommt deren Vorgabe, bei 1440p wie immer 1472x828. Wer dieselbe noch einmal nennt, behaelt, was er gewaehlt hat"""
        lage = mac()
        for aus, innen in o.VORGABE_INNEN.items():
            for vorher in (o.STANDARD, dict(o.STANDARD, output='1440p', inner='1920x1080'), dict(o.STANDARD, output='4k', inner='2560x1440')):
                klar = dict(output=aus)
                neu = o.mitziehen(o.fertig(klar, vorher), klar, lage, vorher)
                self.assertEqual(neu['inner'], vorher['inner'] if vorher['output'] == aus else innen, (aus, vorher['inner']))
                self.assertEqual(o.angepasst(neu, lage), (neu, []))
        self.assertEqual(o.angepasst(dict(o.STANDARD, output='4k'), lage)[0]['inner'], '1472x828')                        # 1280x720 geht bei 4K nicht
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
        self.assertTrue(zeilen[0].startswith('not here · 1472 × 828, 1664 × 936, 1920 × 1080: Needs the title notes'), zeilen)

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
            self.assertEqual((wahl['controller'], [s for s in saetze if s.startswith('Controller')]), ('dualsense', ['Controller: not "Controller through Wine". '+grund]))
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
        """"Standard" darf nirgends "untested" tragen, ausser dass sie bisher immer mit Aufzeichnung lief. Jede Abweichung muss es ehrlich sagen."""
        self.assertEqual([x.id for x in o.OPTIONEN if x.id not in ('log', 'log_level') and
                          o.stand(x.id, o.STANDARD[x.id], o.STANDARD)[0] != o.TESTED], [])
        for x in o.OPTIONEN:
            for w in werte(x):
                wahl = o.angepasst(dict(o.STANDARD, **{x.id: w}))[0]
                if wahl[x.id] == w and w != o.STANDARD[x.id] and (x.id, w) not in (('console', 's'), ('frame_generation', 'on'), ('hud', 'off'), ('log', 'on'),
                                                                                   ('log_level', 'high')):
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


class Profile(unittest.TestCase):
    def test_jedes_profil_geht_auf_seinem_mac(self):
        """Was fuer einen Mac empfohlen wird, darf dort nichts enthalten, was sein Chip nicht kann, und nie unter 1280 x 720 rechnen."""
        for name, erwartet in EMPFOHLEN.items():
            kennung, satz = profile.empfehlung(geraet(name))
            self.assertEqual(kennung, erwartet, name)
            wahl, lage = profile.anwenden(kennung, o.STANDARD), mac(name)
            self.assertEqual(o.fehler(wahl, lage), [], name)
            self.assertEqual(profile.profil_von(wahl), kennung)
            b, h = u.bauen(wahl, lage)[1]['innen']
            self.assertTrue(b >= 1280 and h >= 720)
            self.assertIn(profile.name(kennung), satz)
            self.assertEqual('new chip' in satz, name.startswith('M6'), satz)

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
                    self.assertEqual((wahl['output'], wahl['inner'], wahl['fsr4'], z['wish']), ('1080p', '1280x720', 'off', wunsch), wo)
                    self.assertEqual(z['size'], 'Rendered at 1280 × 720, shown at 1920 × 1080. More pixels show more and cost time.', wo)
                    e, a = u.bauen(wahl, allein)
                    self.assertEqual((a['innen'], e['WINMAC_FSR4']), ((1280, 720), '0'), wo)
                    self.assertEqual({p['tested'] for p in z['profiles']}, {False}, wo)
                    merk = next(q for q in z['options'] if q['id'] == 'fsr4')['remark']
                    self.assertEqual('uses its own upscaler' in merk, x, wo)
                    self.assertEqual(any(s.startswith('Output: 1080p. 1440p rendered at 1472 × 828 needs the title notes') for s in z['notes']), kennung == 'max' and x, wo)
                    self.assertEqual(o.angepasst(wunsch, voll)[0]['output'], '1440p' if kennung == 'max' and x else '1080p', wo)
            gesagt = [profile.empfehlung(geraet(name), False)[1]]+[profile.notiz(k, False) for k in profile.PROFILE]
            for satz in gesagt+z['notes']+[q['remark'] for q in z['options']]:                    # wer keinen hat, soll nirgends "your private folder" lesen
                self.assertNotRegex(satz, r'your private folder|nur-lokal')
            for satz in gesagt:
                self.assertNotRegex(satz, r'room for 1440p|More picture|our test drives\.|24 GB\.$')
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
        self.assertEqual([p['name'] for p in profile.PROFILE.values()], ['Standard', 'Max', 'Compact', 'MetalFX Max', 'MetalFX', 'Basic'])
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
            self.assertEqual(profile.empfehlung(z['geraet'])[0], erwartet, name)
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

    def test_fertige_shader_gelten_nach_dem_update_weiter(self):
        """Die Shader-Werkstatt merkt sich, mit welchen Schaltern des Starters sie uebersetzt hat (kern.py, schalter_kennung). Kommt einer dazu oder aendert sich
        einer, muss nach dem Update jeder Mac alle Shader noch einmal vorbereiten: 23 Minuten auf einem M5 Pro, auf einem M1 weit mehr. Wird dieser Test rot und
        der Schalter aendert gar keinen Shader, gehoert er in kern.py zu NUR_FAHRT (neuer Schalter) oder zu WIE_FRUEHER (anderer Wert), nicht hierher"""
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        soll, ist, gewaehlt = {'M1 16': 65509, 'M3 Pro 18': 93716, 'M4 16': 36471, 'M4 Max 48': 85112, 'M5 Pro 24': 4204}, {}, dict(m5_shaders='on', traffic=1.5)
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
            # Groesse und Bildrate aendern keinen Shader. Waehlt sie jemand, gilt sein Speicher weiter.
            neu = dict(WINMAC_RENDER_AT='1920x1080', WINMAC_FRAME_HZ='60', WINMAC_FRAME_HZ_NOW='1')
            self.assertEqual(kennung(dict(WINMAC_GPU='metal', WINMAC_X='1')), kennung(dict(WINMAC_GPU='metal', WINMAC_X='1', **neu)))
            # Ebenso wenig, welche Schranken das Alias-Bit tragen: gleich, was der Chip bekommt oder jemand mit "alias" waehlt
            self.assertEqual(len({json.dumps(kennung(dict(WINMAC_GPU='metal', WINMAC_M4_VIS_ALIAS=x)), sort_keys=True) for x in '012'}), 1)
            # Und nichts von dem, was der Selbstschutz auf M3 und M4 dazustellt (umgebung.py, VORSICHTIG): jeder Schalter einzeln, und alles zusammen auf jedem dieser Macs
            grund = {**u.GRUND['grund'], **u.GRUND['umbauten'], **u.GRUND['strahlen']}
            self.assertEqual(werkstatt.WIE_SONST, {n: grund[n] for n in u.VORSICHTIG})
            for n, wert in u.VORSICHTIG.items():
                self.assertEqual(kennung(dict(WINMAC_GPU='metal', **{n: wert})), kennung(dict(WINMAC_GPU='metal', **{n: grund[n]})), n)
                self.assertNotIn(n, kennung(dict(WINMAC_GPU='metal')))        # ohne Raytracing fehlen sie, und so bleibt es
            for name, strahlen in itertools.product(('M3 Pro 18', 'M4 16', 'M4 Max 48'), ('on', 'off')):
                ist = []
                for stufe in (0, 1, 2):
                    with tempfile.TemporaryDirectory() as ort:
                        lage = mac(name, ordner=ort)
                        for n in range(1, stufe+1):
                            u.alias_aussetzer(lage.orte, n).touch()
                        e = u.bauen(dict(o.STANDARD, raytracing=strahlen, fsr4='off'), lage)[0]
                    ist.append((kennung(e), {n: e.get(n) for n in u.VORSICHTIG}))
                self.assertEqual((ist[1], ist[2][0]), (ist[0], ist[0][0]), (name, strahlen))
                self.assertNotEqual(ist[2][1], ist[0][1])

    def test_alias(self):
        """Nur M3 und M4 bekommen die 2. Mit "alias" stellt ein Tester um, ohne eine Datei im Repo zu aendern; der naechste Start gilt, "auto" nimmt es zurueck."""
        for name, (_, familie, _, _) in MACS.items():
            self.assertEqual(u.bauen(o.STANDARD if familie == M5 else dict(o.STANDARD, raytracing='off', fsr4='off'), mac(name))[0]['WINMAC_M4_VIS_ALIAS'], '2' if familie == M3 else '1', name)
        with tempfile.TemporaryDirectory() as d:
            pfade, lage = Path(d)/'neu/pfade.json', Lage(Orte({}, Path(d)/'neu'), dict(geraet=geraet('M4 16'), optionen={}))
            wahl = dict(o.STANDARD, raytracing='off', fsr4='off')
            def stelle(*wert):
                aus = io.StringIO()
                with mock.patch.object(starter.Lage, 'lesen', lambda *a, **k: lage), contextlib.redirect_stdout(aus):
                    self.assertEqual(starter.main(['--pfade', str(pfade), 'alias', *wert]), 0)
                e, a = u.bauen(wahl, lage)
                return e['WINMAC_M4_VIS_ALIAS'], 'VIS_ALIAS=%s,' % e['WINMAC_M4_VIS_ALIAS'] in aus.getvalue(), 'you chose' in aus.getvalue(), any('alias auto' in s for s in u.unterschiede(lage, a))
            self.assertEqual(stelle(), ('2', True, False, False))
            for wert in '012':
                self.assertEqual(stelle(wert), (wert, True, True, True))
                self.assertEqual(stelle(), (wert, True, True, True))
            self.assertEqual(stelle('auto'), ('2', True, False, False))
            self.assertEqual(stelle('auto'), ('2', True, False, False))
            u.alias_datei(lage.orte).write_text('7')
            self.assertEqual(stelle(), ('2', True, False, False))
            # Nach einem Aussetzer der Karte (wache.py, ohne_alias) gilt hier 0, eine eigene Wahl geht vor, "auto" nimmt beides zurueck. Ein M5 sieht nicht hin
            u.alias_aussetzer(lage.orte).write_text('x')
            self.assertEqual(stelle(), ('0', True, False, True))
            self.assertEqual(stelle('1'), ('1', True, True, True))
            m5 = Lage(lage.orte, dict(geraet=geraet('M5 Pro 24'), optionen={}))
            u.alias_datei(lage.orte).unlink()
            self.assertEqual((u.bauen(wahl, m5)[0]['WINMAC_M4_VIS_ALIAS'], u.alias_stufe(m5)), ('1', None))
            self.assertEqual(stelle(), ('0', True, False, True))
            self.assertEqual(stelle('auto'), ('2', True, False, False))
            self.assertFalse(u.alias_aussetzer(lage.orte).exists())
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                stelle('3')

    def test_zweite_stufe(self):
        """Setzt die Karte eines M3 oder M4 auch ohne das Alias-Bit aus (wache.py, ohne_alias), aendert die zweite Datei genau die Schalter in VORSICHTIG. Jeder andere Chip
        startet Zeichen fuer Zeichen wie vorher, auch wenn beide Dateien da sind. Eine eigene Wahl geht vor, "auto" nimmt beide Stufen zurueck, und "alias" sagt alles dazu"""
        self.assertEqual(u.VORSICHTIG, dict(WINMAC_M4_RT_QUEUE2='0', WINMAC_M4_RT_NEBEN='0', WINMAC_M4_RT_TOPS='0', WINMAC_M4_RT_KETTE='0', WINMAC_METAL_BUF_HEAP_MB='64'))
        for (name, (_, familie, _, _)), strahlen in itertools.product(MACS.items(), ('on', 'off')):
            wahl = dict(o.STANDARD, raytracing=strahlen, fsr4='off')
            with tempfile.TemporaryDirectory() as d:
                lage, ist = mac(name, ordner=d), []
                gefragt = lambda: ist.append(u.bauen(wahl, lage)) or ist[-1][1]['vorsicht']
                self.assertEqual(gefragt(), 0 if familie == M3 else None, name)
                u.alias_aussetzer(lage.orte).touch()
                self.assertEqual(gefragt(), 1 if familie == M3 else None, name)
                u.alias_aussetzer(lage.orte, 2).touch()
                self.assertEqual(gefragt(), 2 if familie == M3 else None, name)
                e0, e1, e2 = (e for e, _ in ist)
                anders = lambda a, b: {n: (a.get(n), b.get(n)) for n in {*a, *b} if a.get(n) != b.get(n)}
                soll = {n: (e0[n], w) for n, w in u.VORSICHTIG.items() if strahlen == 'on' or n == 'WINMAC_METAL_BUF_HEAP_MB'}
                self.assertEqual((anders(e0, e1), anders(e1, e2)), (dict(WINMAC_M4_VIS_ALIAS=('2', '0')), soll) if familie == M3 else ({}, {}), (name, strahlen))
                self.assertEqual(('most careful settings against hangs' in benchmark.dazu(lage, ist[2][1]), 'most careful settings. With ray tracing they cost' in str(u.unterschiede(lage, ist[2][1]))), (familie == M3,)*2)
                self.assertNotIn('most careful', str((benchmark.dazu(lage, ist[1][1]), u.unterschiede(lage, ist[1][1]))))
                for wert in u.ALIAS:                    # selbst gewaehlt: nur dieser Schalter, nichts von den Stufen
                    u.alias_datei(lage.orte).write_text(wert)
                    e, a = u.bauen(wahl, lage)
                    self.assertEqual((anders(dict(e0, WINMAC_M4_VIS_ALIAS=wert), e), a['vorsicht']), ({}, 'own'), (name, wert))
        with tempfile.TemporaryDirectory() as d:
            lage = mac('M3 Pro 18', ordner=d)

            def sagt(*wert):
                aus = io.StringIO()
                with mock.patch.object(starter.Lage, 'lesen', lambda *a, **k: lage), contextlib.redirect_stdout(aus):
                    self.assertEqual(starter.main(['--pfade', d+'/pfade.json', 'alias', *wert]), 0)
                return aus.getvalue()
            self.assertNotIn('step', sagt())
            u.alias_aussetzer(lage.orte).touch()
            for stueck in ('VIS_ALIAS=0, because the graphics chip dropped out', 'step 1 of 2', 'alias auto'):
                self.assertIn(stueck, sagt())
            self.assertNotIn('QUEUE2', sagt())
            u.alias_aussetzer(lage.orte, 2).touch()
            self.assertEqual(lage.ungeprueft() and u.bauen(o.STANDARD, lage)[1]['vorsicht'], 2)
            for stueck in ('VIS_ALIAS=0, because the graphics chip dropped out', 'step 2 of 2: It happened with step 1 too', 'WINMAC_METAL_BUF_HEAP_MB=64', 'With ray tracing they cost some speed', 'alias auto'):
                self.assertIn(stueck, sagt())
            self.assertEqual(('step' in sagt('2'), 'as you chose' in sagt()), (False, True))
            self.assertIn('VIS_ALIAS=2, the value for this Mac', sagt('auto'))
            self.assertEqual(list(Path(d).glob('vis-alias*')), [])
            u.alias_aussetzer(lage.orte, 2).touch()     # so laesst es eine Fassung zurueck, die nur die erste Datei kennt: Auch ihr "auto" gilt
            self.assertIn('VIS_ALIAS=2, the value for this Mac', sagt())

    def test_platz_hinter_kleinen_texturen(self):
        """Nur bis M4, unter 24 GB gar nicht, und an fertigen Shadern vorbei: Mit und ohne den Schalter ist die Kennung der Werkstatt dieselbe. M5 und
        unbekannte Chips bekommen genau die Umgebung von vorher. Wer den Schalter selbst in grundschalter.json schreibt, behaelt seinen Wert"""
        soll = {'M1 16': '0', 'M2 Max 32': '1', 'M3 Pro 18': '0', 'M4 16': '0', 'M4 Max 48': '2'}
        self.assertEqual({n: e['WINMAC_METAL_ATOMIC_ROOM'] for n in MACS for e in [u.bauen(o.STANDARD, mac(n))[0]] if 'WINMAC_METAL_ATOMIC_ROOM' in e}, soll)
        with mock.patch.dict(u.GRUND['grund'], WINMAC_METAL_ATOMIC_ROOM='0'):
            self.assertEqual(u.bauen(o.STANDARD, mac('M4 Max 48'))[0]['WINMAC_METAL_ATOMIC_ROOM'], '0')
        spec = importlib.util.spec_from_file_location('werkstatt_kern', HIER.parents[2]/'tools/shader-werkstatt/kern.py')
        werkstatt = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(werkstatt)
        for name in soll:
            e = u.bauen(o.STANDARD, mac(name))[0]
            kennung = {}
            for wert in (None, '0', '1', '2'):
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
        self.assertLessEqual(len(o.NACH_ID['controller'].werte[0].text), 113)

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
        """Fehlt nur ein kleiner Teil, kommt das beim Fenster an, auch solange sie die Zahl noch nicht kennt. Aeltere Fassungen sagen nichts dazu"""
        with tempfile.TemporaryDirectory() as d:
            p, orte = Path(d)/'werkstatt.py', Orte(dict(hybrid=dict(exe='x')), Path(d))
            for sie, soll in ((dict(bereit=False, klein=True, fertig=None, gesamt=90, text='Only a small part is missing.', rest_s=40), (True, 0, 90, False, True, False, 'Only a small part is missing. About 1 min of work left, measured on this Mac.')),
                              (dict(bereit=False, klein=True, fertig=88, gesamt=90, text='x'), (True, 88, 90, False, True, False, 'x')), (dict(bereit=True, klein=False, fertig=90, gesamt=90, text='y'), (True, 90, 90, True, False, False, 'y')),
                              (dict(bereit=True, klein=False, ungelesen=True, fertig=90, gesamt=90, text='w'), (True, 90, 90, True, False, True, 'w')),
                              (dict(bereit=False, fertig=0, gesamt=90, text='z'), (True, 0, 90, False, False, False, 'z'))):
                p.write_text('print(%r)' % json.dumps(sie))
                with mock.patch.object(werkstatt, 'DATEI', p):
                    s = werkstatt.stand(orte)
                self.assertEqual(tuple(s[n] for n in ('ok', 'ready', 'total', 'done', 'small', 'unread', 'text')), soll)
            self.assertFalse(werkstatt.stand(Orte({}, Path(d)))['small'])


class Umstieg(unittest.TestCase):
    """Wer frueher "Xbox" gewaehlt hat, kommt einmal auf "Controller" und liest dazu einen Satz (kern/umstieg.py)"""
    def setUp(self):
        ort = tempfile.TemporaryDirectory()
        self.addCleanup(ort.cleanup)
        self.d = Path(ort.name)
        self.auswahl, self.merker, self.angaben = self.d/'auswahl.json', self.d/'controller-umgestellt', {}
        self.gespeichert('xbox')

    def gespeichert(self, controller):
        self.auswahl.write_text(json.dumps(dict(o.STANDARD, controller=controller, hud='off')))

    def rufen(self, *worte):
        """Ein Aufruf des Starters, jeder mit frischem Blick auf den Mac. Das Spiel startet nie, `gestartet` ist die Wahl, mit der es losginge"""
        lage, self.gestartet = Lage(Orte(self.angaben, self.d), dict(geraet=geraet('M5 Pro 24'), optionen={})), None

        def start(lage, wahl, saetze=(), melden=False, bench=None):
            self.gestartet = wahl
            print(*saetze, sep='\n')
            return 0
        with mock.patch.object(starter.Lage, 'lesen', return_value=lage), mock.patch.object(lauf, 'starten', start), mock.patch.object(lauf, 'vorbedingungen'), \
                contextlib.redirect_stdout(io.StringIO()) as aus:
            starter.main(list(worte))
        return aus.getvalue()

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
