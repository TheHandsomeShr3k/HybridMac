# SPDX-License-Identifier: GPL-3.0-or-later
"""Jede Kombination der Optionen trocken durchgerechnet (Umgebung und Befehl), die Regeln je Chip und die Profile auf
nachgestellten Macs. Startet nichts.   /usr/bin/python3 -I -B test_optionen.py"""
import ast
import contextlib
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
from kern import fenster, optionen as o, profile, umgebung as u      # noqa: E402
from kern.lage import M3, M5, Lage                          # noqa: E402
from kern.orte import Orte                                  # noqa: E402

REGLER = {'draw_distance': (0.2, 0.7, 1.0, 1.5), 'pedestrians': (0.0, 0.5, 1.5), 'traffic': (0.0, 1.0, 1.5), 'sharpness': (0, 50, 100)}
# Chip, GPU-Familie, Klasse, GB
MACS = {'M1 16': ('Apple M1', 1007, 'base', 16), 'M2 Max 32': ('Apple M2 Max', 1008, 'max', 32), 'M3 Pro 18': ('Apple M3 Pro', 1009, 'pro', 18),
        'M4 16': ('Apple M4', 1009, 'base', 16), 'M4 Max 48': ('Apple M4 Max', 1009, 'max', 48), 'M5 16': ('Apple M5', 1010, 'base', 16),
        'M5 24': ('Apple M5', 1010, 'base', 24), 'M5 Pro 24': ('Apple M5 Pro', 1010, 'pro', 24), 'M5 Max 36': ('Apple M5 Max', 1010, 'max', 36),
        'M5 Max 64': ('Apple M5 Max', 1010, 'max', 64), 'M6 Max 64': ('Apple M6 Max', 1011, 'max', 64), 'unknown': ('Apple Z9', None, None, 16)}
EMPFOHLEN = {'M1 16': 'basic', 'M2 Max 32': 'basic', 'M3 Pro 18': 'classic', 'M4 16': 'classic', 'M4 Max 48': 'classic-max', 'M5 16': 'compact',
             'M5 24': 'compact', 'M5 Pro 24': 'standard', 'M5 Max 36': 'max', 'M5 Max 64': 'max', 'M6 Max 64': 'max', 'unknown': 'basic'}


def geraet(name):
    chip, familie, klasse, gb = MACS[name]
    return dict(chip=chip, familie=familie, klasse=klasse, ram_gib=gb, macos='27.2.1', modell_kurz='MacBook Pro')


def mac(name='M5 Pro 24', pruefung=None):
    """Ein Mac ohne eingerichtete Teile, damit nur die Regeln zaehlen und nicht, was hier gerade liegt."""
    return Lage(Orte({}, Path('/nirgends')), dict(geraet=geraet(name), optionen=pruefung or {}))


def werte(x):
    return [w.id for w in x.werte]+list(REGLER.get(x.id, ()))


def kombinationen(fassungen=('hybrid', 'classic')):
    """Alle Kombinationen der festen Werte. Die Regler wandern dabei ueber ihre Enden und die gefahrenen Werte."""
    haupt = [x for x in o.OPTIONEN if x.id not in REGLER]
    for i, kombi in enumerate(itertools.product(*(fassungen if x.id == 'version' else werte(x) for x in haupt))):
        wahl = dict(o.STANDARD, **{x.id: w for x, w in zip(haupt, kombi)})
        for n, (name, stufen) in enumerate(REGLER.items()):
            wahl[name] = stufen[(i >> n) % len(stufen)]
        yield wahl


class Alle(unittest.TestCase):
    def test_jede_kombination(self):
        gesamt = {}
        for name in ('M5 Pro 24', 'M4 Max 48', 'M1 16'):
            lage = mac(name)
            gesamt[name] = 0
            for wahl in kombinationen():
                if o.fehler(wahl, lage):
                    continue
                gesamt[name] += 1
                e, a = u.bauen(wahl, lage)          # prueft Schutz, Zwischenbilder und die kleinste innere Groesse selbst
                self.pruefen(wahl, e, a, lage)
        print('allowed combinations: %s' % gesamt)
        # 4 Bildwege (X 1080p, X 1440p in 1472x828, X 1440p nach Wahl des Spiels, S 1080p) mal 2 Fassungen, 3 Controller, 3 Bildschirme,
        # 2 vorgewaermt, 3 Anzeigen, 2 Log, 3 Stufen; auf dem M5 mal FSR 4 an/aus und Strahlen an/aus; M1 mit 16 GB nur Series S ohne beides
        rest = 2*3*3*2*3*2*3
        self.assertEqual(gesamt, {'M5 Pro 24': 4*rest*2*2, 'M4 Max 48': 4*rest*2, 'M1 16': rest})

    def pruefen(self, wahl, e, a, lage):
        b, h = a['innen']
        self.assertTrue(b >= 1280 and h >= 720, (wahl, a))
        self.assertEqual((e['WINMAC_M4_RESID_WARTEN'], e['WINMAC_M4_FLUG'], e['WINMAC_M4_NOTBREMSE']), ('5', '1', '6'))
        self.assertEqual((e['WINMAC_METALFX_FG'], e['WINMAC_SHADER_HINWEIS']), ('0', '1'))
        for nie in ('WINMAC_M4_PASS_PROFILE', 'WINMAC_METAL_GPU_TIMES'):
            self.assertEqual(e.get(nie, '0'), '0')
        if wahl['console'] == 's':
            self.assertEqual((a['konsole'], e['WINMAC_OUTPUT'], (b, h)), ('series-s', '1920x1080', (1280, 720)))
        if wahl['inner'] != 'game':
            self.assertEqual(wahl['inner'], '%dx%d' % (b, h))
        self.assertEqual(e['WINMAC_FSR4'] == '412', wahl['fsr4'] == 'on')
        self.assertTrue(wahl['fsr4'] == 'off' or lage.familie >= M5)
        self.assertEqual('WINMAC_METAL_RT' in e, wahl['raytracing'] == 'on')
        self.assertTrue(wahl['raytracing'] == 'off' or lage.familie >= M3)
        self.assertEqual('WINMAC_FULLSCREEN' in e, wahl['display'] != 'window')
        self.assertEqual('WINMAC_METAL_BOUNDS' in e, lage.familie < M5)
        self.assertEqual(e.get('WINMAC_METAL_FRAME_LEVELS') == '1', wahl['log'] == 'on' and wahl['log_level'] == 'high')
        self.assertEqual(float(e['WINMAC_CROWD_DENSITY']), wahl['pedestrians'])
        self.assertEqual(e.get('WINMAC_METAL_BUDGET_GB'), {24: '12', 16: '7.2', 48: None}[lage.geraet['ram_gib']])
        self.assertEqual('WINMAC_SPILL_SHADERS' in e, lage.geraet['ram_gib'] < 20)

    def test_was_gesperrt_ist_wird_still_nie_gebaut(self):
        """Auch wer die Regeln umgeht, bekommt nie ein zu kleines Bild, Zwischenbilder oder einen Start ohne Schutz."""
        gut = u.bauen(o.STANDARD, mac())[0]
        for falsch in (dict(WINMAC_UPSCALER_MODE='balanced', WINMAC_OUTPUT='1920x1080', WINMAC_SERIES_X_TEMPORAL='0'),
                       dict(WINMAC_UPSCALER_MODE='58%', WINMAC_SERIES_X_TEMPORAL='0'), dict(WINMAC_M4_NOTBREMSE='0'),
                       dict(WINMAC_M4_FLUG='0'), dict(WINMAC_M4_RESID_WARTEN='0'), dict(WINMAC_METALFX_FG='1'),
                       dict(WINMAC_KEYS='menu:Enter'), dict(DYLD_INSERT_LIBRARIES='x')):
            with self.assertRaises(ValueError, msg=falsch):
                u.pruefen({**gut, **falsch}, 'series-x')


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
        for name, option, wert, satz in (('M4 Max 48', 'fsr4', 'on', 'Needs an M5 chip.'), ('M2 Max 32', 'raytracing', 'on', 'Needs an M3 chip or newer.'),
                                         ('M5 16', 'console', 'x', 'Needs 24 GB of memory.')):
            self.assertEqual(o.sperre(option, wert, o.STANDARD, mac(name)), satz)
            self.assertNotEqual(o.angepasst(o.STANDARD, mac(name))[0][option], wert)
        for name in ('M5 Pro 24', 'M5 Max 64', 'M6 Max 64'):
            self.assertEqual(o.fehler(o.STANDARD, mac(name)), [])

    def test_das_fenster_nennt_einen_grund_nur_einmal(self):
        """Neben der Option steht, was diesem Mac fehlt. Oben stehen nur noch die Namen und die Regeln, die man sonst nirgends sieht."""
        m1, m5 = mac('M1 16'), mac('M5 Max 64')
        z = fenster.aufbauen(m1, dict(o.STANDARD, console='x', fsr4='on', raytracing='on'))
        self.assertEqual(z['notes'][0], 'Not everything you chose is possible here yet: Series X, FSR 4, Ray tracing. The reason is next to each.')
        self.assertFalse([s for s in z['notes'][1:] if s.startswith(('Console', 'FSR 4', 'Ray tracing'))])
        werte_ = {(x['id'], w['id']): w for x in z['options'] for w in x['values']}
        for paar in (('console', 'x'), ('fsr4', 'on'), ('raytracing', 'on')):
            self.assertTrue(werte_[paar]['blocked'] and not werte_[paar]['rule'])
        z = fenster.aufbauen(m5, dict(o.STANDARD, console='s', output='1440p'))
        self.assertTrue(z['notes'][0].startswith('Output: 1080p. Series S stops at 1080p'))

    def test_geraetepruefung_sperrt(self):
        lage = mac(pruefung={'hybrid': dict(geht='nein', grund='Needs macOS 27.'), 'series_s': dict(geht='ungeprueft', grund='x')})
        self.assertEqual(o.sperre('version', 'hybrid', o.STANDARD, lage), 'Needs macOS 27.')
        self.assertEqual(o.angepasst(o.STANDARD, lage)[0]['version'], 'classic')
        self.assertEqual(o.sperre('console', 's', o.STANDARD, lage), '')

    def test_standard_ist_durchgehend_geprueft(self):
        """"Standard" darf nirgends "untested" tragen, ausser dass sie bisher immer mit Aufzeichnung lief. Jede Abweichung muss es ehrlich sagen."""
        self.assertEqual([x.id for x in o.OPTIONEN if x.id not in ('log', 'log_level') and
                          o.stand(x.id, o.STANDARD[x.id], o.STANDARD)[0] != o.TESTED], [])
        for x in o.OPTIONEN:
            for w in werte(x):
                wahl = o.angepasst(dict(o.STANDARD, **{x.id: w}))[0]
                if wahl[x.id] == w and w != o.STANDARD[x.id] and (x.id, w) not in (('version', 'classic'), ('hud', 'off'), ('log', 'on'), ('log_level', 'high')):
                    stand, satz = o.stand(x.id, w, wahl)
                    self.assertNotEqual(stand, o.TESTED, (x.id, w))
                    self.assertTrue(satz.endswith('.'), (x.id, w))

    def test_nur_der_m5_pro_gilt_als_geprueft(self):
        for name in MACS:
            for fassung in ('hybrid', 'classic'):
                stand, satz = o.stand('version', fassung, o.STANDARD, mac(name))
                self.assertEqual(stand == o.TESTED, name.startswith('M5 Pro'), name)
                self.assertTrue(satz or stand == o.TESTED)

    def test_falsche_werte(self):
        for name, wert in (('traffic', 'nan'), ('traffic', '1.6'), ('draw_distance', '0.1'), ('fsr4', 'yes'), ('sharpness', '101'), ('nothing', 1),
                           ('traffic', True), ('console', None)):
            with self.assertRaises(ValueError, msg=(name, wert)):
                o.fertig({name: wert})
        self.assertEqual(o.fertig({'traffic': '80%'})['traffic'], 0.8)
        self.assertEqual(o.fertig({'raytracing': 'aus'})['raytracing'], 'off')      # so ruft die Werkstatt noch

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
        saetze += [('profiles.json', t) for p in profile.PROFILE.values() for t in (p['name'], p['note'])]+[('profiles.json', r['why']) for r in profile.DATEN['recommend']]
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

    def test_nur_standard_ist_geprueft(self):
        self.assertEqual([k for k, p in profile.PROFILE.items() if p['tested']], ['standard'])
        self.assertEqual(profile.PROFILE['standard']['settings'], {n: o.STANDARD[n] for n in o.IM_PROFIL})
        for p in profile.PROFILE.values():
            self.assertEqual(set(p['settings']), set(o.IM_PROFIL))
            self.assertEqual(o.fertig(p['settings']), dict(o.STANDARD, **p['settings']))
            self.assertNotRegex(p['note'], r'(?i)\d+ ?fps')         # nie eine Bildrate versprechen

    def test_jede_aenderung_macht_custom(self):
        self.assertEqual(profile.profil_von(dict(o.STANDARD, traffic=0.55)), 'custom')
        self.assertEqual(profile.profil_von(dict(o.STANDARD, controller='xbox', log='on', version='classic')), 'standard')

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
            lage = Lage(Orte({}, Path('/nirgends')), dict(geraet=z['geraet'], optionen={x['id']: x for x in z['optionen']}))
            self.assertEqual(o.fehler(profile.anwenden(erwartet, o.STANDARD), lage), [], name)


class Werkstatt(unittest.TestCase):
    """Die Shader-Werkstatt uebersetzt mit den Schaltern aus `starter.py env --json`. Sie muessen zu dem passen, was hier wirklich startet."""

    def schalter(self, name, programme, *worte):
        with tempfile.TemporaryDirectory() as d, contextlib.redirect_stdout(io.StringIO()) as aus:
            ort = Path(d).resolve()/'nur-lokal/ersatz'
            ort.mkdir(parents=True)
            for i in range(programme):
                for art in ('dxil', 'views'):
                    (ort/('%016x.compute.%s' % (i, art))).touch()
            lage = Lage(Orte(dict(klassisch=dict(exe='x')), Path(d).resolve()), dict(geraet=geraet(name), optionen={}))      # schon eingerichtet
            args = starter.parser().parse_args(['umgebung', '--json', *worte])
            with mock.patch.object(starter.Lage, 'lesen', return_value=lage):
                self.assertEqual(args.los(args), 0)
        return json.loads(aus.getvalue())

    def test_nur_was_der_mac_kann(self):
        for name, programme, worte, strahlen in (('M5 Pro 24', 64, (), True), ('M4 Max 48', 64, (), True), ('M1 16', 64, (), False),
                                                 ('M5 Pro 24', 40, (), False), ('M5 Pro 24', 0, (), False),
                                                 ('M5 Pro 24', 64, ('--raytracing', 'aus'), False), ('M5 Pro 24', 64, ('--fitted',), True)):
            e = self.schalter(name, programme, *worte)
            self.assertEqual('WINMAC_METAL_RT' in e, strahlen, (name, programme, worte))
            self.assertEqual('WINMAC_SHADER_REPLACE' in e, strahlen, (name, programme, worte))
        with self.assertRaises(ValueError):
            self.schalter('M1 16', 64, '--raytracing', 'on')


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
