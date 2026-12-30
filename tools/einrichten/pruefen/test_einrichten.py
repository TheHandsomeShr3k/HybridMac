#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Pruefungen fuer das Einrichten und die Geraetepruefung. Baut, laedt und startet nichts; schreibt nur in einen eigenen Wegwerfordner.

  /usr/bin/python3 -I -B tools/einrichten/pruefen/test_einrichten.py"""
import contextlib
import ctypes
import difflib
import fcntl
import gzip
import hashlib
import importlib.util
import io
import json
import os
import plistlib
import random
import re
import shutil
import stat
import struct
import subprocess as sp
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
REPO = HIER.parents[2]
sys.dont_write_bytecode = True
sys.path[:0] = [str(HIER.parent), str(HIER)]
import eigenes                                                       # noqa: E402
import einrichten as e                                               # noqa: E402
import ersatz                                                        # noqa: E402
import geraet                                                        # noqa: E402
import korrekturen                                                   # noqa: E402
import lader                                                         # noqa: E402
import laufzeit                                                      # noqa: E402
import notizen                                                       # noqa: E402
import redstone                                                      # noqa: E402
import strahlen                                                      # noqa: E402
import test_korrekturen                                              # noqa: E402
import test_notizen                                                  # noqa: E402
import wine_bau                                                      # noqa: E402


class Geraete(unittest.TestCase):
    """Was geht auf welchem Chip? (Chip, GB, macOS) -> Optionen, die NICHT gehen duerfen"""
    NIE = {'native_msl'}                                             # nicht Teil dieses Repos
    LISTE = {
        'Apple M1,16,27.2.1': {'hw_raytracing', 'series_x'},
        'Apple M2 Max,32,27.2.1': {'hw_raytracing'},
        'Apple M3 Pro,18,27.2.1': {'series_x'},
        'Apple M4,16,27.2.1': {'series_x'},
        'Apple M4 Max,48,27.2.1': set(),
        'Apple M5,16,27.2.1': {'series_x'},
        'Apple M5,24,27.2.1': set(),
        'Apple M5 Pro,24,27.2.1': set(),
        'Apple M5 Max,36,27.2.1': set(),
        'Apple M5 Max,64,27.2.1': set(),
        'Apple M6 Max,64,28.0': set(),
        'Apple M5 Max,36,26.4': {'hybrid'},
        'Apple M3 Max,36,15.5': {'hybrid', 'fsr4', 'metal4', 'frame_generation'},
    }

    def test_liste(self):
        for mac, soll in self.LISTE.items():
            o = {x['id']: x for x in geraet.optionen(geraet.angenommen(mac))}
            self.assertEqual({k for k, x in o.items() if x['geht'] == 'nein'}, soll | self.NIE, mac)
            for k, x in o.items():
                self.assertTrue(x['grund'] or x['geht'] == 'ja', (mac, k))
                self.assertTrue(x['beleg'], (mac, k))

    def test_nur_ein_chip_ist_geprueft(self):
        for mac in self.LISTE:
            ja = [x['id'] for x in geraet.optionen(geraet.angenommen(mac)) if x['geht'] == 'ja']
            self.assertEqual(bool(ja), mac.startswith('Apple M5 Pro'), mac)

    def test_zwischenbilder_fragt_metalfx(self):
        neu, nein = (dict(geraet.angenommen('Apple M5 Pro,24,27.2.1'), zwischenbilder=x) for x in (True, False))
        grund = lambda g: next(x['grund'] for x in geraet.optionen(g) if x['id'] == 'frame_generation' and x['geht'] == 'nein')
        self.assertEqual(grund(nein), 'MetalFX does not offer it for this graphics chip.')
        self.assertEqual(grund(geraet.angenommen('Apple M3 Max,36,15.5')), 'Needs macOS 26.')
        self.assertRaises(StopIteration, grund, neu)

    def test_ob_ein_sampler_den_schaerfewert_haelt(self):
        """Das sagt nur der Treiber. Fuer einen angenommenen Mac weiss es niemand, und fehlt die Frage in einem macOS, darf die Antwort nicht ja sein"""
        for mac in ('Apple M4 Max,48,27.2.1', 'Apple M5 Pro,24,27.2.1'):
            self.assertIsNone(geraet.angenommen(mac)['sampler_bias'])
        quelle = (REPO/'tools/einrichten/geraet.py').read_text(encoding='utf-8')
        self.assertRegex(quelle, r"bias = call\(dev, 'respondsToSelector:', [^\n]+ and call\(dev, frage, ctypes\.c_bool\)")

    def test_klasse_und_familie(self):
        for mac, klasse, familie in (('Apple M1', 'base', 1007), ('Apple M2 Ultra', 'ultra', 1008), ('Apple M4 Pro', 'pro', 1009), ('Apple M5 Max', 'max', 1010), ('Apple M6', 'base', 1011), ('Apple M6 Pro', 'pro', 1011), ('Apple M7 Max', 'max', 1012)):
            g = geraet.angenommen(mac+',64')
            self.assertEqual((g['klasse'], g['familie'], g['neuer_als_geprueft']), (klasse, familie, familie > 1010 and mac != 'Apple M6'))

    def test_belege_stehen_im_quelltext(self):
        gefehlt = []
        for x in geraet.optionen(geraet.angenommen('Apple M5 Pro,24')):
            for b in x['beleg']:
                if b['art'] == 'code':
                    p = REPO/b['datei']
                    if not p.is_file() or b['stelle'] not in p.read_text(encoding='utf-8', errors='replace'):
                        gefehlt.append((x['id'], b['datei'], b['stelle']))
        self.assertEqual(gefehlt, [])

    def test_ausgabe_ist_eine_zeile_json(self):
        with redirect_stdout(io.StringIO()) as aus:
            geraet.main(['--json', '--assume', 'Apple M5 Max,64'])
        d = json.loads(aus.getvalue())
        self.assertEqual((aus.getvalue().count('\n'), d['geraet']['ram_gib'], d['geraet']['klasse']), (1, 64, 'max'))


class Einrichten(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.o = Path(t.name).resolve()/'zustand'
        self.o.mkdir()
        self.p = self.o/'pfade.json'
        m = mock.patch.dict(os.environ, WINMAC_HYBRID_PFADE=str(self.p))
        m.start()
        self.addCleanup(m.stop)

    def fassung(self, k, schluessel, arten=('klassisch', 'hybrid'), wine=None):
        """Eine Fassung, wie sie Setup frueher baute: Damals gab es noch Classic"""
        o = self.o/'fassungen'/k
        o.mkdir(parents=True)
        (o/'winmac.exe').write_text('exe')
        wine = wine or {a: 'w1' for a in arten}
        (o/'fassung.json').write_text(json.dumps(dict(v=1, commit=k, gebaut='2026-12-24 1%d:00' % len(k), shader_schluessel=schluessel, wine=wine, **{a: True for a in arten})))
        for a, w in wine.items():
            q = self.o/('wine' if a == 'klassisch' else 'wine-arm')/w
            (q/'bin').mkdir(parents=True, exist_ok=True)
            (q/'bin/wine').write_text('')
            (q/'fertig.json').write_text('{}')
            (self.o/'prefix'/('%s-%s' % (a, w))).mkdir(parents=True, exist_ok=True)

    def ruf(self, *worte):
        with redirect_stdout(io.StringIO()) as aus, mock.patch.object(sys, 'argv', ['einrichten.py', *worte, '--json']):
            code = e.main()
        return code, [json.loads(z) for z in aus.getvalue().splitlines()]

    def test_umschalten_laesst_fremde_felder_stehen(self):
        fremd = dict(spiel='/spiel', spiel_exe='x.exe', titel='/t', ersatz='/e', laeufe='/l', klassisch=dict(warmcache='/w'))
        self.p.write_text(json.dumps(fremd))
        self.fassung('aaaaaaaaaaaa', '11')
        code, z = self.ruf('switch', 'aaaaaaaaaaaa')
        d = json.loads(self.p.read_text())
        self.assertEqual((code, z[-1]['art'], z[-1]['shaders_again']), (0, 'done', False))
        self.assertEqual({k: d[k] for k in ('spiel', 'spiel_exe', 'titel', 'ersatz', 'laeufe')}, {k: fremd[k] for k in ('spiel', 'spiel_exe', 'titel', 'ersatz', 'laeufe')})
        self.assertEqual((d['fassung'], d['klassisch']['warmcache']), ('aaaaaaaaaaaa', '/w'))
        self.assertEqual(d['hybrid']['bruecke'], str(self.o/'fassungen/aaaaaaaaaaaa/bruecke-arm'))
        self.assertTrue(all(k in d['hybrid'] for k in ('wine', 'exe', 'bruecke', 'prefix')))
        self.assertEqual((d['hybrid']['wine_aus'], 'wine_aus' in d['klassisch']), ('crossover', False))      # so alte Fassungen hatten nur CrossOvers Wine

    def test_umschalten_merkt_sich_den_ordner(self):
        """Dorthin schickt ein Starter, der fuer diese Fassung zu alt ist (starter/kern/orte.py). Sonst bleibt der Zettel, wie er war"""
        self.fassung('a', '11')
        f = self.o/'fassungen/a/fassung.json'
        vorher = json.loads(f.read_text())
        for _ in range(2):
            self.assertEqual(self.ruf('switch', 'a')[0], 0)
            self.assertEqual(json.loads(f.read_text()), dict(vorher, ordner=str(e.REPO)))

    def test_neue_shader_werden_angesagt(self):
        self.fassung('a', '11')
        self.fassung('bb', '22')
        self.fassung('ccc', '22')
        self.assertFalse(self.ruf('switch', 'a')[1][-1]['shaders_again'])          # zum ersten Mal: nichts, was neu waere
        self.assertTrue(self.ruf('switch', 'bb')[1][-1]['shaders_again'])
        self.assertFalse(self.ruf('switch', 'ccc')[1][-1]['shaders_again'])
        self.assertTrue(self.ruf('switch', 'a')[1][-1]['shaders_again'])           # zurueck zur alten

    def test_zurueck_nimmt_das_alte_wine(self):
        self.fassung('a', '11', wine=dict(klassisch='alt'), arten=('klassisch',))
        self.fassung('bb', '11', wine=dict(klassisch='neu', hybrid='neu'))
        self.ruf('switch', 'bb')
        self.ruf('switch', 'a')
        d = json.loads(self.p.read_text())
        self.assertTrue(d['klassisch']['wine'].endswith('/wine/alt'))
        self.assertNotIn('hybrid', d)                                              # diese Fassung hat keinen Hybrid

    def test_entfernen(self):
        self.fassung('a', '11', wine=dict(klassisch='alt', hybrid='beide'))
        self.fassung('bb', '11', wine=dict(klassisch='neu', hybrid='beide'))
        self.ruf('switch', 'bb')
        self.assertEqual(self.ruf('remove', 'bb')[0], 1)                           # die eingeschaltete nie
        self.assertEqual(self.ruf('remove', '../zustand')[0], 1)
        self.assertEqual(self.ruf('remove', 'a')[0], 0)
        da = sorted(str(p.relative_to(self.o)) for d in ('fassungen', 'wine', 'wine-arm', 'prefix') for p in (self.o/d).iterdir())
        self.assertEqual(da, ['fassungen/bb', 'prefix/hybrid-beide', 'prefix/klassisch-neu', 'wine-arm/beide', 'wine/neu'])

    def test_entfernen_bricht_ab(self):
        """Faellt dabei der Strom aus, gilt sie nicht mehr als fertig gebaut, und Setup raeumt den Rest beim naechsten Mal weg"""
        self.fassung('a', '11')
        self.fassung('bb', '11')
        self.ruf('switch', 'bb')
        with mock.patch.object(e.shutil, 'rmtree', side_effect=OSError(5, 'x')):
            self.assertEqual(self.ruf('remove', 'a')[0], 1)
        self.assertEqual([x['id'] for x in e.fassungen(e.Mac())], ['bb'])
        self.assertEqual([p.name for p in (self.o/'fassungen').iterdir() if p.name != 'bb'], ['a.wird'])

    def test_von_frueher_auf_neu_und_zurueck(self):
        """Eine neue Fassung hat kein Classic mehr, also faellt es aus pfade.json heraus. Zurueck auf die alte geht es weiter wie bisher, und wird sie geloescht,
        gehen ihr Wine und ihr Profil mit"""
        self.fassung('alt', '11', wine=dict(klassisch='k', hybrid='h'))
        self.fassung('neueste', '11', wine=dict(hybrid='h'), arten=('hybrid',))
        f = self.o/'fassungen/neueste/fassung.json'
        f.write_text(json.dumps(dict(json.loads(f.read_text()), klassisch=False)))      # so schreibt sie Setup
        for k, soll in (('alt', ['hybrid', 'klassisch']), ('neueste', ['hybrid']), ('alt', ['hybrid', 'klassisch']), ('neueste', ['hybrid'])):
            self.assertEqual(self.ruf('switch', k)[0], 0)
            d = json.loads(self.p.read_text())
            self.assertEqual(sorted({'klassisch', 'hybrid'} & set(d)), soll, k)
            self.assertTrue(all(Path(d[a]['exe']) == self.o/'fassungen'/k/'winmac.exe' and Path(d[a]['wine']).is_dir() for a in soll))
        with redirect_stdout(io.StringIO()) as aus, mock.patch.object(sys, 'argv', ['einrichten.py', 'versions']):
            self.assertEqual(e.main(), 0)
        zeile = {k: next(z for z in aus.getvalue().splitlines() if k in z.split()) for k in ('alt', 'neueste')}
        self.assertEqual([('Hybrid' in z, 'Classic' in z) for z in zeile.values()], [(True, True), (True, False)], zeile)
        self.assertEqual(self.ruf('remove', 'alt')[0], 0)
        da = sorted(str(p.relative_to(self.o)) for d in ('fassungen', 'wine', 'wine-arm', 'prefix') for p in (self.o/d).iterdir())
        self.assertEqual(da, ['fassungen/neueste', 'prefix/hybrid-h', 'wine-arm/h'])

    def test_umschalten_geht_auch_ohne_macos_27(self):
        """Wer auf einem aelteren macOS eine Fassung mit Classic hat, kann weiter zwischen seinen Fassungen wechseln"""
        self.fassung('a', '11', arten=('klassisch',))
        g = geraet.angenommen('Apple M3 Max,36,26.4')
        with mock.patch.object(e.Mac, 'geraet', lambda s: dict(geraet=g, optionen=geraet.optionen(g))):
            self.assertEqual((self.ruf('switch', 'a')[0], self.ruf('versions')[0], json.loads(self.p.read_text())['fassung']), (0, 0, 'a'))
        with redirect_stdout(io.StringIO()) as aus, mock.patch.object(sys, 'argv', ['einrichten.py', 'versions']):      # als Text, wie im Terminal
            self.assertEqual(e.main(), 0)
        self.assertRegex(aus.getvalue(), r'^\* a .*  Classic$')

    def test_halbe_fassung_wird_nie_benutzt(self):
        self.fassung('a', '11')
        (self.o/'fassungen/a/winmac.exe').unlink()
        self.assertEqual(self.ruf('switch', 'a')[0], 1)
        self.assertFalse(self.p.exists())

    def test_reste_eines_abgebrochenen_laufs(self):
        """Halb Gebautes geht beim naechsten Bauen weg: nur unsere eigenen Namen, nie neben einem laufenden Setup und nie beim blossen Nachsehen"""
        self.fassung('a', '11')
        reste = ['fassungen/b.wird', 'wine/w2.wird', 'wine-arm/w3.wird', 'nur-lokal/ersatz.wird', 'nur-lokal/original/shaders/replace.wird', 'apple/gptk/lib.wird', 'bau.noindex',
                 'tmpab12cd_x.wird']
        bleibt = ['fassungen/a', 'nur-lokal/ersatz', 'nur-lokal/ersatz.before-20261224-120000', 'nur-lokal/mein.wird', 'nur-lokal/original/shaders/replace', 'nur-lokal/tmpab12cd_x.wird', 'speicher/x.wird']
        for x in reste+bleibt:
            (self.o/x).mkdir(parents=True, exist_ok=True)
            (self.o/x/'datei').write_text('x')
        da = lambda namen: [x for x in namen if (self.o/x/'datei').is_file()]
        for worte in (('versions',), ('check',), ('switch', 'a')):
            self.ruf(*worte)
            self.assertEqual(da(reste), reste)
        g = geraet.angenommen('Apple M5 Pro,24,27.2.1')
        with mock.patch.object(e.Setup, 'bauen', return_value='a'), mock.patch.object(e.Mac, 'geraet', lambda s: dict(geraet=g, optionen=geraet.optionen(g))):
            with open(self.o/'einrichten.sperre', 'a+') as h:                     # ein anderes Setup arbeitet noch
                fcntl.flock(h, fcntl.LOCK_EX)
                with mock.patch.object(e, 'vorfahren', return_value=set()):
                    self.assertEqual(self.ruf('build')[0], 1)
            self.assertEqual(da(reste), reste)
            code, z = self.ruf('build')
            self.assertEqual((code, z[0]['art'], len(z)), (0, 'note', 2), z)
            self.assertEqual((da(reste), da(bleibt)), ([], bleibt))
            self.assertEqual(len(self.ruf('build')[1]), 1)                        # beim naechsten Mal ist nichts mehr zu sagen

    def test_liste(self):
        self.fassung('a', '11')
        self.fassung('bb', '22')
        (self.o/'fassungen/ccc.wird').mkdir()
        self.ruf('switch', 'a')
        x = self.ruf('versions')[1][0]['fassungen']
        self.assertEqual([(f['id'], f['an'], f['ganz']) for f in x], [('bb', False, True), ('a', True, True)])

    def test_nie_neben_dem_spiel(self):
        """Und nie neben der Werkstatt: Beide benutzen gerade die Fassung, die hier umgeschaltet oder geloescht wuerde"""
        self.fassung('a', '11')
        for sperre, satz in (('starter.lock', 'The game is running. Please quit it first.'), ('speicher/gpu/werkstatt/sperre', 'The shaders are being prepared. Please stop that first.')):
            (self.o/sperre).parent.mkdir(parents=True, exist_ok=True)
            halter = sp.Popen([sys.executable, '-I', '-c', 'import fcntl,sys\nf=open(sys.argv[1],"a+")\nfcntl.flock(f,fcntl.LOCK_EX)\nprint(1,flush=True)\nsys.stdin.read()', str(self.o/sperre)],
                              stdin=sp.PIPE, stdout=sp.PIPE)
            try:
                halter.stdout.readline()
                for worte in (('switch', 'a'), ('remove', 'a')):
                    code, z = self.ruf(*worte)
                    self.assertEqual((code, z[-1]['text']), (1, satz))
            finally:
                halter.communicate()
        self.assertTrue((self.o/'fassungen/a/winmac.exe').is_file())

    def test_unter_dem_update_geht_es(self):
        """Haelt der Rufende die Sperre des Starters selbst (tools/update), ist das kein Spiel."""
        self.fassung('a', '11')
        with open(self.o/'starter.lock', 'a+') as h:
            fcntl.flock(h, fcntl.LOCK_EX)
            r = sp.run([sys.executable, '-I', '-B', str(HIER.parent/'einrichten.py'), 'switch', 'a', '--json'], capture_output=True, text=True)
        self.assertEqual((r.returncode, json.loads(r.stdout.splitlines()[-1])['art']), (0, 'done'), r.stdout+r.stderr)

    def test_keine_antwort_heisst_nein(self):
        for als_json, antwort, soll in ((True, '', False), (False, '', False), (False, 'yes\n', False), (True, 'no\n', False), (True, 'yes\n', True)):      # ohne Terminal und ohne JSON fragt niemand
            with redirect_stdout(io.StringIO()) as aus, mock.patch.object(sys, 'stdin', io.StringIO(antwort)):
                self.assertEqual(e.Reden(als_json).gefragt('x', 'Download it?'), soll)
            self.assertEqual(aus.getvalue().count('"art": "question"'), int(als_json))

    def test_nichts_laedt_ohne_frage(self):
        """Geladen wird nur an drei Stellen, jede erst nach ihrer Frage: die Dateien des Originals, Wines Quelltext und (lader.py) sein Startprogramm"""
        for n, soll in (('einrichten.py', ['curl', 'curl']), ('wine_bau.py', []), ('geraet.py', []), ('ersatz.py', [])):
            self.assertEqual(re.findall(r'\bcurl\b|\bwget\b|urllib|http\.client|requests', (HIER.parent/n).read_text(encoding='utf-8')), soll, n)
        self.assertEqual([(HIER.parent/n).read_text(encoding='utf-8').count('lader.holen(') for n in ('einrichten.py', 'wine_bau.py')], [1, 0])

    def test_keine_privaten_orte(self):
        for p in HIER.parent.rglob('*.py'):
            self.assertIsNone(re.search(r'/Us'+r'ers/\w', p.read_text(encoding='utf-8')), p.name)

    def test_wine_wird_nur_neu_gebaut_wenn_noetig(self):
        """Wine neu zu bauen dauert Minuten. Eine Aenderung am Profil oder am Zaun darf das nicht ausloesen."""
        teile = {x: wine_bau.stand(x) for x in ('hybrid', 'eigen', 'profil')}
        self.assertEqual(teile, {x: wine_bau.stand(x) for x in teile})
        self.assertIn('BAU_ARM', teile['eigen'])
        self.assertIn('CrossArchitecture.framework', teile['hybrid'])
        with mock.patch.object(wine_bau, 'EINSTELLUNGEN', 'anders'), mock.patch.object(wine_bau, 'zaun', None):
            self.assertEqual([x for x in teile if wine_bau.stand(x) != teile[x]], ['profil'])
        with mock.patch.object(wine_bau, 'OHNE', ()):
            self.assertEqual([x for x in teile if wine_bau.stand(x) != teile[x]], ['hybrid'])
        for was in (mock.patch.dict(wine_bau.QUELLTEXT, sha256='anders'), mock.patch.dict(lader.DATEIEN, neu=(1, 'x'))):
            with was:
                self.assertEqual([x for x in teile if wine_bau.stand(x) != teile[x]], ['eigen'])

    def test_kennung_mit_eigenen_aenderungen(self):
        r = self.o/'repo'
        r.mkdir()
        git = lambda *w: sp.run(['/usr/bin/git', '-C', str(r), '-c', 'user.name=t', '-c', 'user.email=t', *w], check=True, capture_output=True, text=True).stdout.strip()
        git('init', '-q')
        (r/'a.txt').write_text('1')
        git('add', '.')
        git('commit', '-qm', 'x')
        with mock.patch.object(e, 'REPO', r):
            sauber = e.baum_kennung()
            self.assertEqual(sauber, git('rev-parse', '--short=12', 'HEAD'))
            (r/'README.md').write_text('nur Text')
            self.assertEqual(e.baum_kennung(), sauber)
            (r/'a.txt').write_text('2')
            eins = e.baum_kennung()
            (r/'b.txt').write_text('neu')
            self.assertEqual(len({sauber, eins, e.baum_kennung()}), 3)
            self.assertTrue(eins.startswith(sauber+'-'))


    def test_kennung_ohne_git(self):
        """Als ZIP von GitHub steht der Commit im Ordner, in einem kopierten Ordner nicht. Beides laesst sich bauen, und eine Aenderung faellt auf."""
        r, k = self.o/'repo', 'a'*39+'b'
        (r/'tools/update').mkdir(parents=True)
        (r/'crates').mkdir()
        (r/'crates/a.rs').write_text('1')
        aussen = lambda *w: sp.run(['/usr/bin/git', '-C', str(self.o), '-c', 'user.name=t', '-c', 'user.email=t', *w], check=True, capture_output=True)
        aussen('init', '-q')                                                     # ein fremdes Git in einem Ordner darueber
        (self.o/'x').write_text('')
        aussen('add', 'x')
        aussen('commit', '-qm', 'x')
        with mock.patch.object(e, 'REPO', r):
            for zeile, muster in (('$Format:%H %cs$\n', '[0-9a-f]{12}'), (k+' 2026-12-24\n', k[:12])):
                (r/'tools/update/archiv.txt').write_text(zeile)
                eins = e.baum_kennung()
                self.assertRegex(eins, '^%s$' % muster)
                (r/'README.md').write_text('nur Text')
                (r/'aus').mkdir(exist_ok=True)
                (r/'aus/gebaut').write_text(zeile)
                self.assertEqual(e.baum_kennung(), eins)
                (r/'crates/a.rs').write_text('2')
                zwei = e.baum_kennung()
                self.assertNotEqual(zwei, eins)
                self.assertEqual(zwei.startswith(eins+'-'), zeile.startswith(k))
                (r/'crates/a.rs').write_text('1')
                self.assertEqual(e.baum_kennung(), eins)
            e.Setup(e.Reden(True)).haken()                                       # und in das fremde Git schreibt Setup nichts
        self.assertEqual(sp.run(['/usr/bin/git', '-C', str(self.o), 'config', '--get', 'core.hooksPath'], capture_output=True, text=True).stdout, '')
        zeilen = (REPO/'.gitattributes').read_text(encoding='utf-8').splitlines()
        self.assertIn(e.ARCHIV+' export-subst', zeilen)
        self.assertEqual((REPO/e.ARCHIV).read_text(encoding='utf-8'), '$Format:%H %cs$\n')

    def test_ein_enter_zu_viel_beantwortet_nichts(self):
        """In einem echten Terminal: Was vor der Frage getippt wurde, zaehlt nicht als Antwort"""
        import pty
        import time
        pid, fd = pty.fork()
        if not pid:
            text = 'import sys,time;sys.path.insert(0,%r);import einrichten as e;print("los",flush=True);time.sleep(.5);print("<%%s>"%%e.Reden().gefragt("x","Download?"),flush=True)' % str(HIER.parent)
            os.execv(sys.executable, [sys.executable, '-I', '-B', '-c', text])
        bild, ende, vorher, antwort = '', time.monotonic()+20, False, False
        while time.monotonic() < ende and '>' not in bild:
            try:
                bild += os.read(fd, 1000).decode()
            except OSError:
                break
            if 'los' in bild and not vorher:
                vorher = os.write(fd, b'\n')
            if '[y/N]' in bild and not antwort:
                time.sleep(.3)
                self.assertNotIn('<', bild)
                antwort = os.write(fd, b'y\n')
        os.close(fd)
        os.waitpid(pid, 0)
        self.assertIn('<True>', bild)


class Ausgedacht(unittest.TestCase):
    """Setup auf einem ausgedachten Mac"""
    original_da = strahlen_da = klein_da = quellen_da = True

    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        for m in (mock.patch.dict(os.environ, WINMAC_HYBRID_PFADE=str(Path(t.name).resolve()/'pfade.json')), mock.patch.object(laufzeit, 'kennt', lambda o: True),
                  mock.patch.object(redstone, 'UMWANDELN', Path(t.name)/'convert.py')):      # Redstone hat seine eigenen Pruefungen (test_amd.py)
            m.start()
            self.addCleanup(m.stop)

    def setup(self, *worte, tun='build', mac='Apple M5 Pro,24,27.2.1', antwort='', **anders):
        """(Code, Meldungen, was gebaut wuerde) fuer einen ausgedachten Mac, auf dem alles da ist ausser `anders`"""
        g = geraet.angenommen(mac)
        da = dict(geraet=lambda s: dict(geraet=g, optionen=geraet.optionen(g)), sdk=lambda s: ('27.3', ''), rosetta=lambda s: True, rust=lambda s: '',
                  brew=lambda s: Path('/opt/homebrew/bin/brew'), brew_fehlt=lambda s, eigen=False: [], frei_gb=lambda s: 100.0,
                  crossover=lambda s: (Path('/Applications/CrossOver Preview.app'), e.CROSSOVER_GEPRUEFT), toolkit=lambda s, o=None: (Path('/toolkit'), e.GPTK_GEPRUEFT))
        gebaut, aus = [], io.StringIO()
        self.gerufen = []                                             # was es starten wollte
        with contextlib.ExitStack() as st:
            st.enter_context(mock.patch.object(e, 'such_orte', lambda: [Path(os.environ['WINMAC_HYBRID_PFADE']).parent/n for n in ('Downloads', 'Desktop')]))
            st.enter_context(mock.patch.object(laufzeit, 'ABLAGE', Path(os.environ['WINMAC_HYBRID_PFADE']).parent/'Library'))
            for n, f in dict(da, **anders).items():
                st.enter_context(mock.patch.object(e.Mac, n, f))
            st.enter_context(mock.patch.object(e.Setup, 'rufe', getattr(type(self), 'rufe', None) or (lambda s, cmd, env, was, grenze=None: self.fail('started: %s' % was))))
            st.enter_context(mock.patch.object(e.Setup, 'fassung', getattr(type(self), 'fassung', None) or (
                lambda s: gebaut.append('hybrid') or setattr(self, 'mit_fsr4', s.fsr4()) or 'version1')))
            st.enter_context(mock.patch.object(e, 'lauf', lambda *a, echt=e.lauf, **k: echt(*a, **k) if 'apply' in a or a[0] == '/usr/bin/plutil' else self.gerufen.append(a) or sp.CompletedProcess(a, 0, '', '')))
            st.enter_context(mock.patch.object(e, 'baum_kennung', lambda: 'version1'))
            if self.original_da:
                st.enter_context(mock.patch.object(e.Setup, 'original_offen', lambda s: []))
            if self.strahlen_da:
                st.enter_context(mock.patch.object(e.Setup, 'strahlen_lage', lambda s, nochmal: None))
            if self.klein_da:
                st.enter_context(mock.patch.object(e.Setup, 'klein_lage', lambda s, nochmal: {}))
            if self.quellen_da:                                       # was der Bau des eigenen Wine braucht, liegt schon im Vorrat
                st.enter_context(mock.patch.multiple(e.Setup, quelltext_da=lambda s: Path('/wine.tar.xz'), starter_da=lambda s: Path('/wine.app')))
            st.enter_context(mock.patch.object(sys, 'argv', ['einrichten.py', tun, *worte, '--json']))
            st.enter_context(mock.patch.object(sys, 'stdin', io.StringIO(antwort)))
            with redirect_stdout(aus):
                code = e.main()
        return code, [json.loads(z) for z in aus.getvalue().splitlines()], gebaut


class Fehlendes(Ausgedacht):
    """Fehlt etwas auf dem Mac, sagt Setup es in einem Satz, bevor es irgendetwas baut oder laedt."""

    def test_alles_da(self):
        code, z, gebaut = self.setup()
        self.assertEqual((code, z[-1]['art'], gebaut), (0, 'done', ['hybrid']))

    def test_was_nur_der_mensch_kann(self):
        for anders, satz in ((dict(sdk=lambda s: ('', 'Run in Terminal: xcode-select --install')), 'xcode-select'), (dict(rosetta=lambda s: False), 'softwareupdate --install-rosetta'),
                             (dict(brew=lambda s: None), 'https://brew.sh'), (dict(toolkit=lambda s, o=None: (None, '')), 'developer.apple.com')):
            code, z, gebaut = self.setup(**anders)
            self.assertEqual((code, gebaut), (4, []), satz)
            self.assertTrue(any(x['art'] == 'you' and satz in x['text'] for x in z), (satz, z))

    def test_drei_dinge_auf_einmal(self):
        code, z, _ = self.setup(sdk=lambda s: ('', 'x'), rosetta=lambda s: False, brew=lambda s: None)
        self.assertEqual((code, [x['id'] for x in z if x['art'] == 'you' and 'id' in x]), (4, ['xcode', 'rosetta', 'homebrew']))

    def alte_fassung(self, **was):
        """Eine Fassung von frueher ist in Benutzung"""
        heim = Path(os.environ['WINMAC_HYBRID_PFADE']).parent
        (heim/'fassungen/alt').mkdir(parents=True, exist_ok=True)
        (heim/'fassungen/alt/winmac.exe').write_text('x')
        (heim/'fassungen/alt/fassung.json').write_text(json.dumps(was))
        (heim/'pfade.json').write_text(json.dumps(dict(v=1, fassung='alt')))
        return heim

    def test_gebaut_wird_nur_der_hybrid(self):
        """Was die benutzte Fassung auch hat: Das Update und Setup bauen den Hybrid und sonst nichts"""
        for da in (dict(hybrid=True), dict(klassisch=True, hybrid=False), dict(klassisch=True, hybrid=True), {}):
            self.alte_fassung(**da)
            code, z, gebaut = self.setup()
            self.assertEqual((code, gebaut, [x for x in z if x['art'] == 'you'], 'Classic' in json.dumps(z)), (0, ['hybrid'], [], False), z)
            with mock.patch.object(e.Setup, 'umschalten', lambda s, k: False):
                code, z, gebaut = self.setup(tun='run')
            self.assertEqual((code, gebaut, 'Classic' in json.dumps(z)), (0, ['hybrid'], False), z)
            self.assertIn('Setup finished. HybridMac is ready, version version1.', z[-1]['text'])

    def test_only_von_frueher(self):
        """--only hybrid ist, was Setup immer tut. Classic gibt es nicht mehr, das steht dann in einem Satz da"""
        self.assertEqual(self.setup('--only', 'hybrid')[::2], (0, ['hybrid']))
        code, z, gebaut = self.setup('--only', 'classic')
        self.assertEqual((code, gebaut, [x['text'] for x in z]), (1, [], ['There is only one version of HybridMac now, the Hybrid. Please leave out --only.']))
        with redirect_stdout(io.StringIO()) as aus, mock.patch.object(sys, 'argv', ['einrichten.py', '--help']), self.assertRaises(SystemExit):
            e.main()
        self.assertEqual((re.findall(r'(?i)classic|--only|both versions', aus.getvalue()), 'macOS older than 27' in aus.getvalue()), ([], True))

    def test_dieser_mac_kann_es_nicht(self):
        """Das steht ganz am Anfang da, in einem Satz: Nichts wird gefragt, gerufen, gebaut oder geschrieben, und eine Fassung von frueher bleibt in Benutzung"""
        heim, soll = Path(os.environ['WINMAC_HYBRID_PFADE']).parent, 'HybridMac needs macOS 27. This Mac has macOS %s.'
        stand = lambda: {str(p.relative_to(heim)): p.read_bytes() if p.is_file() else None for p in heim.rglob('*')}
        for bleibt in ('', ' The version you have stays in use.'):
            if bleibt:
                self.alte_fassung(klassisch=True)
            vorher = stand()
            for mac, macos in (('Apple M3 Max,36,26.4', '26.4'), ('Apple M4,16,15.5', '15.5'), ('Apple M2,16,14.5', '14.5')):
                for tun in ('run', 'build', 'bauen', 'fsr4'):
                    code, z, gebaut = self.setup(tun=tun, mac=mac, antwort='yes\n', rust=lambda s: 'missing', brew_fehlt=lambda s, eigen=False: ['llvm'])
                    self.assertEqual((code, [(x['art'], x['text']) for x in z]), (1, [('error', soll % macos+bleibt)]), tun)
                    self.assertEqual((gebaut, self.gerufen, stand() == vorher), ([], [], True), tun)
            x = self.setup(tun='check', mac='Apple M3 Max,36,26.4')[1][0]['teile']
            self.assertEqual([(y['stand'], y['text']) for y in x if y['id'] == 'hybrid'], [('blocked', soll % '26.4')])
            self.assertNotIn('Classic', json.dumps(x))
            self.assertEqual(stand(), vorher)

    def test_andere_gruende(self):
        """Auch was sonst gegen den Hybrid spricht (geraet.py), wird ein ganzer Satz"""
        gut = geraet.angenommen('Apple M5 Pro,24,27.2.1')
        for anders, satz in (({}, ''), (dict(macos='26.6.1'), 'HybridMac needs macOS 27. This Mac has macOS 26.6.1.'), (dict(generation=None), 'HybridMac needs a Mac with an Apple chip.'),
                             (dict(cross_arch=False), 'HybridMac does not run on this Mac. macOS says that this Mac cannot run x86-64 code this way.'),
                             (dict(seite_4k=False), 'HybridMac does not run on this Mac. This macOS cannot start a program with 4 KiB pages.')):
            g = dict(gut, **anders)
            self.assertEqual(e.geht_nicht(dict(geraet=g, optionen=geraet.optionen(g))), satz)

    def test_klappt_es_nicht_bleibt_die_alte(self):
        """Kein Ausweg auf etwas anderes: Setup nennt den Grund und schaltet nichts um"""
        heim = self.alte_fassung(klassisch=True, hybrid=True)
        def fassung(s):
            raise e.Abbruch('Step "wine-arm64" failed (code 1): no luck')
        with mock.patch.object(Fehlendes, 'fassung', fassung, create=True):
            for tun in ('run', 'build'):
                code, z, _ = self.setup(tun=tun)
                self.assertEqual((code, z[-1]['art'], z[-1]['text']), (1, 'error', 'Step "wine-arm64" failed (code 1): no luck'))
                self.assertEqual((json.loads((heim/'pfade.json').read_text()), 'Classic' in json.dumps(z)), (dict(v=1, fassung='alt'), False))

    def test_zu_wenig_platz(self):
        code, z, gebaut = self.setup(frei_gb=lambda s: 10.0)
        self.assertEqual((code, gebaut), (1, []))
        self.assertIn('10 GB free', z[-1]['text'])

    def test_andere_macs(self):
        for mac, geht in (('Apple M1,16,27.0', True), ('Apple M2,16,27.2.1', True), ('Apple M5 Max,64,27.2.1', True), ('Apple M6 Max,64,28.0', True), ('Apple M3 Max,36,26.4', False),
                          ('Apple M4,16,15.5', False), ('Apple M2,16,14.5', False)):
            code, z, gebaut = self.setup(mac=mac)
            self.assertEqual((code, gebaut), (0, ['hybrid']) if geht else (1, []), (mac, z))

    def test_ohne_ja_wird_nichts_installiert(self):
        for anders in (dict(brew_fehlt=lambda s, eigen=False: ['llvm']), dict(rust=lambda s: 'missing'), dict(rust=lambda s: 'target')):
            for antwort in ('', 'no\n'):
                code, z, gebaut = self.setup(antwort=antwort, **anders)
                self.assertEqual((code, gebaut), (4, []))
                self.assertTrue(any(x['art'] == 'question' for x in z))
                self.assertIn('Nothing was downloaded', z[-1]['text'])

    def test_eine_frage_fuer_alles(self):
        """Eine Liste mit Name, Quelle, Groesse und Summe. Vor dem Ja wird nichts installiert, danach fragt niemand mehr"""
        fehlt = dict(brew_fehlt=lambda s, eigen=False: ['llvm'], rust=lambda s: 'missing')
        for antwort, soll in (('no\n', 4), ('yes\n', 0)):
            los = []
            with mock.patch.object(e.Setup, 'werkzeuge', lambda s: los.append(1)):
                code, z, gebaut = self.setup(antwort=antwort, **fehlt)
            fragen = [x for x in z if x['art'] == 'question']
            self.assertEqual((code, len(fragen), [x['id'] for x in fragen[0]['posten']], bool(los), bool(gebaut)), (soll, 1, ['packages', 'rust', 'crates'], not soll, not soll))
        zeilen = fragen[0]['text'].split('\n')
        self.assertEqual(len(zeilen), 5)
        for zeile, x in zip(zeilen[1:-1], fragen[0]['posten']):
            self.assertRegex(zeile, r'^- .+, from .+, [\d.]+ [MG]B( on disk)?$')
            self.assertTrue(x['was'] in zeile and x['woher'] in zeile)
        self.assertIn('Together about %.1f GB' % ((e.BREW['llvm']+e.RUST_MB+e.KISTEN_MB)/1000), zeilen[-1])
        z = self.setup(antwort='no\n', **fehlt)[1]
        self.assertIn('missing: the build tools, Rust, the Rust packages.', z[-1]['text'])

    def test_liste_fuer_einen_leeren_mac(self):
        """Diese Liste traegt die App in sich, um vor dem ersten Laden zu fragen. Es ist dieselbe wie in der Frage, und dieser Mac spielt keine Rolle"""
        with redirect_stdout(io.StringIO()) as aus, mock.patch.object(sys, 'argv', ['einrichten.py', 'downloads', '--json']):
            self.assertEqual(e.main(), 0)
        alles = {x['id']: x for x in json.loads(aus.getvalue())['posten']}
        self.assertEqual(list(alles), ['packages', 'rust', 'crates', 'original', 'wine-source-arm', 'wine-loader', 'raytracing', 'fixes', 'notes'])
        self.assertNotIn('Classic', aus.getvalue())
        self.assertTrue(all(x['kurz'] and x['woher'] and x['mb'] > 0 for x in alles.values()))
        self.strahlen_da = self.klein_da = self.quellen_da = False
        stellen = dict(quelltext_da=lambda s: None, starter_da=lambda s: None, kisten_da=lambda s: False, original_offen=lambda s: [(x, None) for x in e.lies_json(e.ORIGINAL)])
        self.original_da = False
        with mock.patch.multiple(e.Setup, **stellen):
            z = self.setup(antwort='no\n', brew_fehlt=lambda s, eigen=False: [*e.BREW, *e.BREW_EIGEN], rust=lambda s: 'missing', crossover=lambda s: (None, ''))[1]
        frage = {x['id']: x for x in next(x for x in z if x['art'] == 'question')['posten']}
        self.assertEqual(alles, frage)

    def test_plan(self):
        """Was das Fenster mit Haken zeigt: nur, was noch kommt"""
        plan = lambda **k: [x['id'] for z in self.setup(antwort='yes\n', **k)[1] if z['art'] == 'plan' for x in z['teile']]
        self.assertEqual(plan(), ['wine-hybrid', 'version'])
        self.assertEqual(plan(wine_da=lambda s, art, kennung=None: Path('/wine')), ['version'])
        with mock.patch.object(e.Setup, 'werkzeuge', lambda s: None):
            self.assertEqual(plan(rust=lambda s: 'missing'), ['tools', 'wine-hybrid', 'version'])
        with mock.patch.object(e.Setup, 'fertig', lambda s: 'version1'):
            self.assertEqual(plan(), [])
        self.assertLessEqual(set(e.ZEILE.values()), {*e.ZEILEN, 'gptk'})

    def test_fehler_nennt_sein_protokoll(self):
        s = e.Setup(e.Reden(True))
        with self.assertRaises(e.Abbruch) as x:
            s.rufe(['/bin/sh', '-c', 'echo so geht das nicht; exit 3'], e.SYSENV, 'probe')
        self.assertIn('so geht das nicht', Path(x.exception.protokoll).read_text())
        with mock.patch.object(e, 'tun', side_effect=x.exception), redirect_stdout(io.StringIO()) as aus, mock.patch.object(sys, 'argv', ['einrichten.py', 'run', '--json']):
            self.assertEqual(e.main(), 1)
        z = json.loads(aus.getvalue())
        self.assertEqual((z['art'], z['protokoll']), ('error', str(x.exception.protokoll)))

    def test_dateien_des_originals(self):
        """Aus dem privaten Ordner, einem Original oder nach EINER Frage geladen; nur mit der richtigen Pruefsumme und mit unserer Aenderung"""
        self.original_da, alt, neu, tabelle = False, b'eins\nzwei\ndrei\n', b'eins\nzwei und mehr\ndrei\n', bytes(range(256))
        sha = lambda x: e.hashlib.sha256(x).hexdigest()
        with tempfile.TemporaryDirectory() as t:
            baum, zustand, eigene = Path(t)/'baum', Path(os.environ['WINMAC_HYBRID_PFADE']).parent, Path(t)/'eigene'
            for o in (baum, eigene):
                o.mkdir()
            (eigene/'titel.toml').write_text('')
            (baum/'Cargo.lock').write_text('')
            (baum/'rust-toolchain.toml').write_text('')
            (Path(t)/'a.patch').write_text('--- a/x/a.rs\n+++ b/x/a.rs\n@@ -2 +2 @@\n-zwei\n+zwei und mehr\n')
            dinge = {'x/a.rs': alt, 'y/b.bin': tabelle}
            (Path(t)/'original.json').write_text(json.dumps([dict(path='x/a.rs', bytes=len(alt), sha256=sha(alt), patch=str(Path(t)/'a.patch'), sha256_danach=sha(neu)),
                                                             dict(path='y/b.bin', bytes=256, sha256=sha(tabelle), patch=None, sha256_danach=sha(tabelle))]))
            fertig = lambda: {n: (baum/n).read_bytes() if (baum/n).exists() else None for n in dinge} == {'x/a.rs': neu, 'y/b.bin': tabelle}

            def leg(ort, **anders):
                for n, x in dict(dinge, **anders).items():
                    (ort/n).parent.mkdir(parents=True, exist_ok=True)
                    (ort/n).write_bytes(x)

            def rufe(s, cmd, env, was):
                self.assertRegex(cmd[-1], r'^https://raw\.githubusercontent\.com/sahib453/WinMac/v[\d.]+/\w')
                Path(cmd[cmd.index('--output')+1]).write_bytes(self.netz[cmd[-1][len(e.original_ort()):]])
            with mock.patch.multiple(e, REPO=baum, ORIGINAL=Path(t)/'original.json'), mock.patch.object(Fehlendes, 'rufe', rufe, create=True):
                code, z, gebaut = self.setup(antwort='no\n')
                fragen = [x for x in z if x['art'] == 'question']
                self.assertEqual((code, gebaut, len(fragen), [(x['id'], len(x['dateien'])) for x in fragen[0]['posten']]), (4, [], 1, [('original', 2)]))
                for ort, worte in ((zustand/'nur-lokal/original', ()), (eigene/'original', ('--title', str(eigene))), (zustand/'original/v0.1.1', ())):
                    leg(ort, **{'y/b.bin': b'fremd'})
                    self.assertEqual(self.setup(*worte, antwort='no\n')[0], 4, 'falsche Pruefsumme')
                    leg(ort)
                    code, z, gebaut = self.setup(*worte)
                    self.assertEqual((code, fertig(), any(x['art'] == 'question' for x in z)), (0, True, False), (ort, z))
                    e.shutil.rmtree(ort)
                    for n in dinge:
                        (baum/n).unlink()
                for self.netz, soll in (dict(dinge, **{'y/b.bin': b'fremd'}), 1), (dinge, 0):
                    code, z, gebaut = self.setup(antwort='yes\n')
                    self.assertEqual((code, fertig()), (soll, not soll), z)
                for n in dinge:
                    (baum/n).unlink()
                leg(zustand/'nur-lokal/original', **{'y/b.bin': b'fremd'})                                  # eine andere Fassung im privaten Ordner wird umbenannt, nicht ueberschrieben
                self.assertEqual((self.setup(antwort='yes\n')[0], fertig(), [p.read_bytes() for p in (zustand/'nur-lokal/original/y').glob('b.bin.before-*')]), (0, True, [b'fremd']))
                (baum/'x/a.rs').write_bytes(b'von Hand')
                code, z, gebaut = self.setup()
                self.assertEqual((code, (baum/'x/a.rs').read_bytes()), (1, b'von Hand'))
                self.assertIn('changed by hand', z[-1]['text'])

    def test_privater_ordner(self):
        """Hinlegen genuegt, ohne Schalter: Einrichten und Starter finden im Ordner nur-lokal dieselben Teile"""
        sys.path.insert(0, str(REPO/'tools/starter'))
        from kern import orte
        p = Path(os.environ['WINMAC_HYBRID_PFADE']).parent/'nur-lokal'
        zeile = lambda **k: next(x for x in self.setup(tun='check', **k)[1][0]['teile'] if x['id'] == 'private')
        self.assertEqual((e.nur_lokal(p), zeile()['stand']), ({}, 'optional'))
        for datei, teile in (('schattenliste.txt', []), ('titel.toml', ['titel']), ('ersatz/0.compute.views', ['titel']), ('ersatz/0.compute.dxil', ['titel', 'ersatz']),
                             ('fsr4/src/x', ['titel', 'ersatz']), ('fsr4/build/a/bindings.json', ['titel', 'ersatz', 'fsr4']), ('original/a', ['titel', 'ersatz', 'fsr4'])):
            (p/datei).parent.mkdir(parents=True, exist_ok=True)
            (p/datei).write_text('')
            self.assertEqual((list(e.nur_lokal(p)), e.nur_lokal(p)), (teile, orte.privates(p)), datei)
        self.assertEqual(zeile()['text'], 'Private folder found: title notes, ray tracing programs, FSR 4 runtime, files of the original.')
        for mac in ('Apple M5 Max,64,27.2.1', 'Apple M4 Max,64,27.2.1', 'Apple M1,16,27.2.1'):      # FSR 4 wird auf jedem Chip eingebaut, benutzt nur, wer es einschaltet
            self.assertEqual((self.setup(mac=mac)[0], self.mit_fsr4), (0, (p/'fsr4').resolve()), mac)

    def test_eigene_shader(self):
        """nativ/bridge.patch.gz: neu hingelegt oder geaendert heisst neu bauen, sonst nicht"""
        p, k, da = Path(os.environ['WINMAC_HYBRID_PFADE']).parent, 'version1', dict(hybrid=True, wine=dict(hybrid='w1'))
        zeile = lambda: next(x['text'] for x in self.setup(tun='check')[1][0]['teile'] if x['id'] == 'private')
        e.schreib_json(p/'fassungen'/k/'fassung.json', da)
        with mock.patch.multiple(e, fassung_ganz=lambda o: True, baum_kennung=lambda: k), mock.patch.object(e.Mac, 'wine_da', lambda s, art, kennung=None: Path('/wine/w1')), \
                mock.patch.object(e.Setup, 'profil', lambda s, w: w):
            for inhalt in (None, b'eins', b'zwei'):
                if inhalt:
                    (p/'nur-lokal/nativ').mkdir(parents=True, exist_ok=True)
                    (p/'nur-lokal/nativ/bridge.patch.gz').write_bytes(inhalt)
                self.assertEqual('hand-written shaders' in zeile(), bool(inhalt))
                s = e.Setup(e.Reden(True))
                self.assertEqual(s.umgebung().get('WINMAC_BRIDGE_PATCH'), str(p/'nur-lokal/nativ/bridge.patch.gz') if inhalt else None)
                self.assertEqual(s.fertig(), None if inhalt else k)
                e.schreib_json(p/'fassungen'/k/'fassung.json', dict(da, eigene_shader=s.eigene_summe()))
                self.assertEqual(s.fertig(), k)
            for anders in (dict(hybrid=False, klassisch=True), dict(wine=dict(hybrid='w0')), dict(wine=dict(klassisch='w1'))):      # nur mit genau diesem Hybrid ist sie fertig
                e.schreib_json(p/'fassungen'/k/'fassung.json', dict(da, eigene_shader=s.eigene_summe(), **anders))
                self.assertIsNone(s.fertig(), anders)

    def test_zurueckgegangen_und_wieder_vor(self):
        """"Go back to previous version" legt die neuere Fassung beiseite (update.py, WEG). Kommt ihr Quelltext wieder, nimmt Setup sie, wie sie ist"""
        f, k = Path(os.environ['WINMAC_HYBRID_PFADE']).parent/'fassungen', 'version1'
        e.schreib_json(f/(k+'.left')/'fassung.json', dict(hybrid=True, wine=dict(hybrid='w1')))
        with mock.patch.multiple(e, fassung_ganz=lambda o: (o/'fassung.json').is_file(), baum_kennung=lambda: k), \
                mock.patch.object(e.Mac, 'wine_da', lambda s, art, kennung=None: Path('/wine/w1')), mock.patch.object(e.Setup, 'profil', lambda s, w: w):
            for _ in range(2):
                self.assertEqual((e.Setup(e.Reden(True)).fertig(), [x.name for x in f.iterdir()]), (k, [k]))

    def test_halb_zurueckgegangen(self):
        """"Go back to previous version" blieb in der Mitte stehen und geht noch nicht zu Ende (update.py antwortet mit 5): Hier liegt der Quelltext von zwei Versionen. Daraus baut
        Setup nichts und sagt den Grund. Liegt nur noch der Zettel da, stoert er nicht"""
        with tempfile.TemporaryDirectory() as t, mock.patch.object(e, 'REPO', Path(t)):
            for name in ('aus/zurueck/plan.json', 'tools/update/update.py'):
                (Path(t)/name).parent.mkdir(parents=True)
                (Path(t)/name).touch()
            for code in (5, 0):
                (Path(t)/'tools/update/update.py').write_text('import sys\nprint("The disk is full.")\nsys.exit(%d)\n' % code)
                with redirect_stdout(io.StringIO()) as aus, mock.patch.object(sys, 'argv', ['einrichten.py', 'versions', '--json']), mock.patch.object(e, 'tun') as tun:
                    self.assertEqual((e.main(), tun.called), (1, False) if code else (0, True))
                self.assertEqual([(z['art'], z['text']) for z in map(json.loads, aus.getvalue().splitlines())], [('error', 'The disk is full.')] if code else [])

    def test_falsche_ordner(self):
        with tempfile.TemporaryDirectory() as t:
            for wort, satz in (('--fsr4', 'There is no FSR 4 runtime in'), ('--title', 'titel.toml'), ('--replacements', '*.dxil')):
                code, z, gebaut = self.setup(wort, t)
                self.assertEqual((code, gebaut), (1, []), wort)
                self.assertIn(satz, z[-1]['text'])
        self.assertIn('nothing at the place', self.setup('--gptk', '/gibt/es/nicht.dmg')[1][-1]['text'])


class EineFrage(Ausgedacht):
    """Vom leeren Mac bis zum Update: Die eine Frage nennt genau das, was danach geladen wird. Die Liste, die schon die erste Seite der App zeigt, deckt
    sie, damit niemand zweimal gefragt wird. Und jede Zeile mit Haken, die drankommt, ist angekuendigt."""
    original_da = strahlen_da = klein_da = quellen_da = False
    ALLES = ['packages', 'rust', 'crates', 'original', 'wine-source-arm', 'wine-loader', 'raytracing', 'fixes', 'notes']
    MACS = {'Apple M5 Pro,24,27.2.1': [], 'Apple M1,16,27.2.1': ['raytracing']}      # und was es dort nicht gibt

    def setUp(self):
        super().setUp()
        self.heim, self.da, self.geladen = Path(os.environ['WINMAC_HYBRID_PFADE']).parent, set(), []      # da: was dieser Mac schon hat, geladen oder gebaut
        self.app = {x['id']: x['mb'] for x in e.posten()}             # so steht sie in der App (app/build.sh)
        regel = re.search(r'load\.mb <= \$0 \* ([\d.]+) \+ ([\d.]+)\b', (REPO/'tools/starter/app/Outside.swift').read_text(encoding='utf-8'))
        self.deckt = lambda liste: bool(liste) and all(x['id'] in self.app and x['mb'] <= self.app[x['id']]*float(regel[1])+float(regel[2]) for x in liste)
        hat = lambda x: x in self.da

        def lade(*was):
            self.geladen += [x for x in was if not hat(x) and x not in self.geladen]
            self.da.update(was)

        def rufe(s, cmd, env, was, grenze=None):
            lade(*{'homebrew': ['packages'], 'rust': ['rust']}.get(was, ()))

        def wine(wird):
            (wird/'bin').mkdir(parents=True)
            (wird/'bin/wine').write_text('')
            self.da.add('hybrid')

        def fassung(s):
            lade(*['crates']*bool(s.online))
            s.wine()
            s.schritt('exe', 'Building the program', lambda: self.da.add('version'))
            return 'version1'
        laden = lambda s, pfad, byte, sha256, marke=None, was='original': lade(was) or Path(pfad)
        strahlen = lambda s, quelle: s.schritt('raytracing', 'Building the ray tracing programs', lambda: lade(*['raytracing']*(quelle == 'laden')))
        self.mac = dict(brew_fehlt=lambda s, eigen=False: [] if hat('packages') else ['llvm'], rust=lambda s: '' if hat('rust') else 'missing', crossover=lambda s: (None, ''),
                        wine_da=lambda s, art, kennung=None: Path('/wine') if hat(art) else None, strahlen=lambda s: 'gebaut' if hat('raytracing') else 'fehlt',
                        korrekturen=lambda s: 'gebaut' if hat('fixes') else 'fehlt', notizen=lambda s: 'gebaut' if hat('notes') else 'fehlt')
        for m in (mock.patch.multiple(EineFrage, create=True, rufe=rufe, fassung=fassung),
                  mock.patch.multiple(e.Setup, kisten_da=lambda s: hat('crates'), quelltext_da=lambda s: hat('wine-source-arm'), starter_da=lambda s: hat('wine-loader'), original_laden=laden,
                                      original_offen=lambda s: [] if hat('original') else [(x, None) for x in e.lies_json(e.ORIGINAL)], original_einsetzen=lambda *_: None, strahlen_bauen=strahlen,
                                      wine_holen=lambda s: lade('wine-source-arm', 'wine-loader'), fertig=lambda s: 'version1' if hat('version') else None, umschalten=lambda s, k: False),
                  mock.patch.object(wine_bau, 'eigen', lambda *w: wine(w[-1])),
                  mock.patch.object(korrekturen, 'machen', lambda *_: None), mock.patch.object(notizen, 'machen', lambda *_: None)):
            m.start()
            self.addCleanup(m.stop)

    def lauf(self, tun, antwort='', mac='Apple M5 Pro,24,27.2.1'):
        """(Code, was in der Frage steht oder None, was geladen wurde, Meldungen). In jedem Lauf stimmt: hoechstens eine Frage, die Liste der App deckt sie,
        und der Plan nennt genau die Zeilen, die dann drankommen"""
        self.geladen.clear()
        code, z, _ = self.setup(tun=tun, antwort=antwort, mac=mac, **self.mac)
        fragen, plan = [x for x in z if x['art'] == 'question'], [x for x in z if x['art'] == 'plan']
        self.assertLessEqual(len(fragen), 1, z)
        self.assertTrue(all(self.deckt(x.get('posten')) for x in fragen), fragen)
        if code == 0:
            self.assertEqual([x['id'] for p in plan for x in p['teile']], list(dict.fromkeys(x['teil'] for x in z if x['art'] == 'step')), z)
        return code, [x['id'] for x in fragen[0]['posten']] if fragen else None, list(self.geladen), z

    def fehlt(self, *was, gebaut=()):
        """Ein Mac, auf dem alles ist ausser diesen Dateien. Gebaut ist nur, was hier steht"""
        self.da.clear()
        self.da.update({*self.ALLES, *gebaut}-set(was))
        (self.heim/'einrichten.json').unlink(missing_ok=True)

    def test_leerer_mac(self):
        """Auf jedem Mac, von Setup und vom Update gerufen"""
        for mac, nie in self.MACS.items():
            soll = [x for x in self.ALLES if x not in nie]
            for tun in ('run', 'build'):
                self.fehlt(*self.ALLES)
                self.assertEqual(self.lauf(tun, 'no\n', mac)[:3], (4, soll, []))
                code, frage, geladen, z = self.lauf(tun, 'yes\n', mac)
                self.assertEqual((code, frage, sorted(geladen)), (0, soll, sorted(soll)), z)
                text = next(x['text'] for x in z if x['art'] == 'question')
                self.assertEqual((text.count('\n- '), 'about 1 MB' in text), (len(soll), False), text)
                self.assertEqual(self.lauf(tun, '', mac)[:3], (0, None, []))                    # beim naechsten Mal ist nichts mehr zu tun

    def test_was_noch_fehlt(self):
        """Fehlt nur, was niemand braucht, haelt ein Nein nichts auf. Sonst wird ohne Ja nichts geladen"""
        braucht_niemand = {'raytracing', *e.KLEIN}
        for was in (['raytracing'], ['fixes'], ['notes'], ['raytracing', 'notes'], ['fixes', 'notes'], ['raytracing', 'fixes', 'notes'], ['wine-source-arm', 'fixes'], ['rust', 'crates', 'notes'],
                    ['wine-source-arm', 'wine-loader', 'fixes', 'notes'], ['original', 'raytracing'], ['crates', 'raytracing', 'fixes']):
            for gebaut in [(), ('hybrid',)]+[('hybrid', 'version')]*(set(was) <= braucht_niemand):      # auch: nur noch das fehlt
                self.fehlt(*was, gebaut=() if set(was)-braucht_niemand else gebaut)
                code, frage, geladen, z = self.lauf('run', 'no\n')
                self.assertEqual((code, frage, geladen), (4 if set(was)-braucht_niemand else 0, was, []), z)
                self.fehlt(*was, gebaut=() if set(was)-braucht_niemand else gebaut)
                code, frage, geladen, z = self.lauf('run', 'yes\n')
                self.assertEqual((code, frage, sorted(geladen)), (0, was, sorted(was)), z)
                self.assertEqual(self.lauf('run')[:3], (0, None, []))

    def test_update(self):
        """Wer schon einmal Ja gesagt hat, bekommt die kleinen Dateien ohne Frage und mit Ansage; nach einem Nein kommen sie nicht, und dann steht es da"""
        for was in (['fixes'], ['notes'], ['fixes', 'notes']):
            for gebaut in ((), ('hybrid',), ('hybrid', 'version')):
                for nein in (False, True):
                    self.fehlt(*was, gebaut=gebaut)
                    e.schreib_json(self.heim/'einrichten.json', dict(raytracing='no' if nein else 'yes'))
                    code, frage, geladen, z = self.lauf('build')
                    self.assertEqual((code, frage, geladen), (0, None, []) if nein else (0, None, was), z)
                    for n in was:
                        dateien = ', '.join(Path(p).name for p, _, _ in e.KLEIN[n][0].quellen())
                        self.assertEqual([dateien in x['text'] and 'from its author on GitHub' in x['text'] for x in z if x['art'] == 'step' and x['schritt'] == n], [] if nein else [True], z)
                        self.assertEqual(any(e.KLEIN[n][1]+' are left out' in x['text'] for x in z), nein, z)

    def test_volle_platte(self):
        """Eine kleine Datei laesst sich nicht schreiben: ein Satz dazu, alles andere wird fertig. Hoert niemand mehr zu, ist Schluss"""
        for n, (modul, name, _, trost, _) in e.KLEIN.items():
            for fehler, satz in ((OSError(28, 'No space left on device', str(Path.home()/'x.txt')), 'No space left on device (~/x.txt)'), (PermissionError(13, 'Permission denied'), 'Permission denied')):
                def machen(*_):
                    raise fehler
                self.fehlt('fixes', 'notes')
                e.schreib_json(self.heim/'einrichten.json', dict(raytracing='yes'))      # schon einmal gefragt: Das Update fragt nicht
                with mock.patch.object(modul, 'machen', machen):
                    code, _, _, z = self.lauf('build')
                self.assertEqual((code, z[-1]['art'], [(x['id'], x['text']) for x in z if x['art'] == 'you' and x['id'] != 'loaded']), (0, 'done', [      # die andere kam
                    (n, 'The %s are missing for now. A file could not be read or written: %s. %s The next update or Setup tries again.' % (name, satz, trost))]), z)
            fehler = BrokenPipeError(32, 'Broken pipe')
            self.fehlt('fixes', 'notes')
            e.schreib_json(self.heim/'einrichten.json', dict(raytracing='yes'))      # schon einmal gefragt: Das Update fragt nicht
            with mock.patch.object(modul, 'machen', machen), self.assertRaises(BrokenPipeError):
                self.lauf('build')

    def test_abgebrochen_und_wieder_geoeffnet(self):
        """Ging der Mac in irgendeinem Schritt aus, fehlt manches noch. Setup fragt danach, aber mit seiner Liste: Die App weiss dann, dass sie das Ja
        schon hat, und antwortet selbst"""
        schritt = e.Setup.schritt
        for mac, nie in self.MACS.items():
            for bei in ('packages', 'rust', 'original', 'wine-load', 'wine-own', 'exe', 'fixes', 'notes', 'raytracing'):
                def aus(s, name, titel, tun):
                    if name == bei:
                        raise KeyboardInterrupt
                    return schritt(s, name, titel, tun)
                self.fehlt(*self.ALLES)
                with mock.patch.object(e.Setup, 'schritt', aus):
                    self.assertEqual(self.lauf('run', 'yes\n', mac)[0], 0 if bei in nie else 3, (mac, bei))
                code, frage, geladen, z = self.lauf('run', 'yes\n', mac)
                self.assertEqual((code, set(frage or ()) <= set(geladen), set(self.ALLES)-set(nie)-self.da), (0, True, set()), (mac, bei, z))


class EigenesWine(Ausgedacht):
    """Hybrid ohne CrossOver: Wines Quelltext und ein kleines unterschriebenes Startprogramm, beides erst nach einer Frage"""
    OHNE = dict(crossover=lambda s: (None, 'It is not on this Mac.'))
    quellen_da = False

    def setUp(self):
        super().setUp()
        self.heim, self.vorrat = Path(os.environ['WINMAC_HYBRID_PFADE']).parent, None
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.t, self.quelle = Path(t.name).resolve(), b'Wines Quelltext'*1000
        self.app = {n: ('%s hier' % n).encode() for n in lader.DATEIEN}
        gleich = lambda *w: sp.CompletedProcess(w, 0, lader.BERECHTIGUNG, 'TeamIdentifier='+lader.TEAM)
        for m in (mock.patch.object(wine_bau, 'bauordner', lambda: self.t/'cache'), mock.patch.object(lader, 'codesign', gleich),
                  mock.patch.dict(wine_bau.QUELLTEXT, sha256=e.hashlib.sha256(self.quelle).hexdigest(), byte=len(self.quelle)),
                  mock.patch.dict(lader.DATEIEN, {n: (len(x), e.hashlib.sha256(x).hexdigest()) for n, x in self.app.items()})):
            m.start()
            self.addCleanup(m.stop)

    def leg_app(self, ort, **anders):
        for n, x in dict(self.app, **anders).items():
            (ort/n).parent.mkdir(parents=True, exist_ok=True)
            (ort/n).write_bytes(x)
            (ort/n).chmod(0o755 if n == lader.PROGRAMM else 0o644)
        return ort

    def leg_vorrat(self):
        self.leg_app(wine_bau.vorrat()/'wine.app')
        (wine_bau.vorrat()/wine_bau.QUELLTEXT['datei']).write_bytes(self.quelle)

    def fragen(self, z):
        """Was in der einen Frage steht"""
        fragen = [x for x in z if x['art'] == 'question']
        self.assertLessEqual(len(fragen), 1)
        return [x['id'] for x in fragen[0]['posten']] if fragen else []

    def test_ohne_crossover(self):
        code, z, gebaut = self.setup(antwort='yes\n', **self.OHNE)
        self.assertEqual((code, gebaut, self.fragen(z)), (0, ['hybrid'], ['wine-source-arm', 'wine-loader']), z)
        self.assertNotIn('CrossOver', json.dumps(z))                                             # kein Satz, der wie ein Fehler klingt oder danach verlangt
        for x, ort in zip(next(x for x in z if x['art'] == 'question')['posten'], ('dl.winehq.org', 'github.com')):
            self.assertIn(ort, x['woher'])
            self.assertTrue(x['dateien'][0]['adresse'].startswith('https://') and x['dateien'][0]['byte'])
        self.leg_vorrat()                                                                        # liegt beides schon da, fragt niemand
        self.assertEqual(self.fragen(self.setup(**self.OHNE)[1]), [])
        x = next(x for x in self.setup(tun='check', **self.OHNE)[1][0]['teile'] if x['id'] == 'wine-hybrid')
        self.assertEqual((x['stand'], x['aus'], 'CrossOver' in x['text']), ('missing', 'own', False))

    def test_crossover_bleibt_liegen(self):
        """Ist CrossOver auf dem Mac, geschieht genau dasselbe wie ohne: dieselbe Frage, dasselbe Wine, und kein Wort davon"""
        code, z, gebaut = self.setup(antwort='yes\n')
        self.assertEqual((code, gebaut, self.fragen(z), 'CrossOver' in json.dumps(z)), (0, ['hybrid'], ['wine-source-arm', 'wine-loader'], False), z)
        x = next(x for x in self.setup(tun='check')[1][0]['teile'] if x['id'] == 'wine-hybrid')
        self.assertEqual((x['stand'], x['aus'], 'CrossOver' in x['text']), ('missing', 'own', False))

    def test_nein_heisst_nein(self):
        for antwort in ('no\n', ''):
            code, z, gebaut = self.setup(antwort=antwort, **self.OHNE)
            self.assertEqual((code, gebaut, len(self.fragen(z))), (4, [], 2))
            self.assertIn('missing: the source code of Wine for Hybrid, its start program.', z[-1]['text'])

    def test_freetype_nur_dafuer(self):
        fehlt = dict(brew_fehlt=lambda s, eigen=False: ['freetype']*eigen)
        self.assertEqual(self.fragen(self.setup(antwort='no\n', **fehlt, **self.OHNE)[1]), ['packages', 'wine-source-arm', 'wine-loader'])
        self.assertEqual(self.fragen(self.setup('--wine', 'crossover', **fehlt)[1]), [])

    def test_wer_crossover_waehlt_bekommt_es(self):
        """Die Wahl gilt bis zur naechsten, auch fuer das Update. Ohne eine Wahl nimmt Setup nichts von dort"""
        aus = lambda **k: next(x for x in self.setup(tun='check', **k)[1][0]['teile'] if x['id'] == 'wine-hybrid')['aus']
        self.leg_vorrat()
        code, z, gebaut = self.setup()
        self.assertEqual((code, gebaut, self.fragen(z), aus()), (0, ['hybrid'], [], 'own'))
        self.assertEqual((self.setup('--wine', 'crossover')[0], aus(), aus(**self.OHNE)), (0, 'crossover', 'own'))
        self.assertEqual((self.setup('--wine', 'own')[0], aus(), aus(**self.OHNE)), (0, 'own', 'own'))
        code, z, gebaut = self.setup('--wine', 'crossover', **self.OHNE)
        self.assertEqual((code, gebaut), (1, []))
        self.assertIn('Leave the option out', z[-1]['text'])

    def test_wine_fragt_nie_nach_dem_netz(self):
        """Ein einziger Start von Wine ohne Zaun, und macOS fragt nach Geraeten im lokalen Netz und haelt ihn 35 s auf. Das gilt auch fuer Wines Server."""
        nc = '/usr/bin/nc -w 1 -U /var/run/mDNSResponder </dev/null >/dev/null 2>&1'
        if sp.run(['/bin/sh', '-c', nc]).returncode:
            self.skipTest('the name service cannot be reached from here anyway')
        w = self.t/'w/bin'
        w.mkdir(parents=True)
        for n in ('wine', 'wineserver'):
            (w/n).write_text('#!/bin/sh\n%s && zaun=offen\necho "%s $1 ${zaun:-zu}" >> "$HOME/gerufen"\n' % (nc, n))
            (w/n).chmod(0o755)
        self.assertEqual(wine_bau.start(self.t/'w', self.t/'prefix', self.heim, 'x.exe').returncode, 0)
        self.assertEqual((self.heim/'wine-heim/gerufen').read_text().splitlines(), ['wine x.exe zu', 'wineserver -k zu', 'wineserver -w zu'])

    def test_probe_laedt_die_bruecke(self):
        """Ein Wine, in dem unser Programm antwortet, reicht nicht: Setup nimmt eine Fassung erst, wenn es darin auch seine Bruecke laedt. Beides ohne Fenster und
        in einer Kopie des Profils, von der nichts bleibt"""
        w, prefix, bruecke = self.t/'w/bin', self.heim/'prefix/hybrid', self.t/'neue Fassung.wird/bruecke-arm'
        for o in (w, prefix/'drive_c'):
            o.mkdir(parents=True)
        antwort = """#!/bin/sh
printf '%%s\\n' "$2 ${WINMAC_GPU:-ohne} $WINEDLLPATH $WINMAC_METAL_DLL ${WINEPREFIX##*/} $WINEDLLOVERRIDES" >> "$HOME/gerufen"
case $2 in --version) echo "winmac 0.1.1";; gpu-check) %s;; esac
"""
        (w/'wineserver').write_text('#!/bin/sh\n')
        (w/'wineserver').chmod(0o755)
        gerufen = self.heim/'wine-heim/gerufen'
        for tut, grund in (('echo "Metal bridge: loaded"', ''), ('echo "no Metal backend: winmac_metal.dll did not load" >&2; exit 1', 'the graphics bridge does not load, code 1: no Metal backend: winmac_metal.dll did not load'),
                           ('echo "Mesh shaders: supported"', 'the graphics bridge does not load, code 0: Mesh shaders: supported'),
                           ('echo "Metal bridge: loaded"; exit 5', 'the graphics bridge does not load, code 5: Metal bridge: loaded')):
            (w/'wine').write_text(antwort % tut)
            (w/'wine').chmod(0o755)
            self.assertEqual(wine_bau.antwortet(self.t/'w', prefix, self.heim, 'winmac.exe', bruecke), grund)
            version, karte = gerufen.read_text().splitlines()
            self.assertTrue(version.startswith('--version ohne '), version)
            self.assertTrue(karte.startswith('gpu-check metal %s Z:%s hybrid.probe winemac.drv,' % (bruecke, str(bruecke/'x86_64-windows/winmac_metal.dll').replace('/', '\\'))), karte)
            self.assertEqual([p.name for p in prefix.parent.iterdir()], ['hybrid'])
            gerufen.unlink()
        (w/'wine').write_text('#!/bin/sh\nexit 53\n')
        self.assertEqual(wine_bau.antwortet(self.t/'w', prefix, self.heim, 'winmac.exe', bruecke), 'code 53: no output')

    def test_controller_ueber_wine(self):
        """Der Weg ueber Wine braucht SDL oder Apples GameController in Wines winebus. Fehlt beides, sagt Setup es am Ende in einem Satz"""
        p = self.t/'w/lib/wine/aarch64-unix/winebus.so'
        p.parent.mkdir(parents=True)
        (self.heim/'pfade.json').write_text(json.dumps(dict(hybrid=dict(wine=str(self.t/'w')))))
        for inhalt, soll in ((b'iohid_bus_init', 1), (b'x libSDL2-2.0.0.dylib x', 0), (b'x _OBJC_CLASS_$_GCController x', 0)):
            p.write_bytes(inhalt)
            with mock.patch.multiple(e.Setup, bauen=lambda s, nochmal: 'version1', umschalten=lambda s, k: False):
                code, z, _ = self.setup(tun='run', **self.OHNE)
            self.assertEqual((code, z[-1]['art'], sum('This Wine knows no controllers itself' in x['text'] for x in z)), (0, 'done', soll), z)
        (self.heim/'pfade.json').write_text('{}')                                                          # das Wine fehlt: kein Satz und kein Absturz
        with mock.patch.multiple(e.Setup, bauen=lambda s, nochmal: 'version1', umschalten=lambda s, k: False):
            code, z, _ = self.setup(tun='run', **self.OHNE)
        self.assertEqual((code, [x['art'] for x in z]), (0, ['done']), z)

    def test_crossover_darf_danach_weg(self):
        """Das frueher daraus gemachte Wine bleibt, solange es passt, auch wenn CrossOver weg oder neuer ist: Es weiss, aus welcher Fassung es kommt. Niemand muss
        es mit einem Update neu bauen"""
        mit = dict(crossover=lambda s: (Path('/gibt/es/nicht.app'), '20261211'), toolkit=lambda s, o=None: (Path('/toolkit'), '4'))
        neuer = dict(crossover=lambda s: (Path('/gibt/es/nicht.app'), '20270101'))
        with mock.patch.multiple(e.Mac, **mit):
            self.assertEqual((e.Mac().wine_aus(), e.Mac().wine_da('hybrid')), ('own', None))      # noch keines da
            o = e.Mac(dict(wine='crossover')).wine_ordner('hybrid')
            (o/'bin').mkdir(parents=True)
            (o/'bin/wine').write_text('')
            (o/'fertig.json').write_text('{"art": "hybrid"}')                                     # so sah sie bisher aus
            self.assertEqual(e.Mac().wine_aus(), 'crossover')
            self.assertEqual(e.Setup(e.Reden(True)).wine(), o)                                    # traegt die Fassung nach
        for heute in (self.OHNE, neuer):
            with mock.patch.multiple(e.Mac, **dict(mit, **heute)):
                self.assertEqual((e.Mac().wine_aus(), e.Mac().wine_da('hybrid')), ('crossover', o))
                self.assertEqual(e.Mac(dict(wine='own')).wine_aus(), 'own')
        with mock.patch.multiple(e.Mac, **dict(mit, toolkit=lambda s, o=None: (Path('/toolkit'), '5'))):      # passt nicht mehr: dann das eigene, nicht noch einmal CrossOvers
            self.assertEqual((e.Mac().wine_aus(), e.Mac().wine_da('hybrid')), ('own', None))
        with mock.patch.multiple(e.Mac, **dict(mit, **self.OHNE)):
            (o/'fertig.json').write_text('{"art": "hybrid"}')
            self.assertEqual((e.Mac().wine_aus(), e.Mac().wine_da('hybrid')), ('own', None))

    def test_zwei_wine_aus_crossover(self):
        """CrossOver wurde zwischen zwei Laeufen von Setup neuer, und beide Wine liegen noch da: Es zaehlt das zur App von heute, ohne sie das letzte. Der Satz nennt
        die Fassung, aus der es kommt, nicht die der App"""
        app = lambda v: dict(crossover=lambda s: (Path('/gibt/es/nicht.app'), v) if v else (None, ''), toolkit=lambda s, o=None: (Path('/toolkit'), '4'))
        for i in range(6):                                            # die Ordner heissen nach Pruefsummen: Mal steht der aeltere vorn, mal der neuere
            alt, neu, ordner = '2026110%d' % i, '2026120%d' % i, {}
            for n, v in enumerate((alt, neu)):
                with mock.patch.multiple(e.Mac, **app(v)):
                    o = ordner[v] = e.Mac(dict(wine='crossover')).wine_ordner('hybrid')
                (o/'bin').mkdir(parents=True)
                (o/'bin/wine').write_text('')
                (o/'fertig.json').write_text(json.dumps(dict(art='hybrid', crossover=[v, ''])))
                os.utime(o/'fertig.json', (1e9+n, 1e9+n))
            for heute, soll in ((alt, alt), (neu, neu), ('20270101', neu), ('', neu)):
                with mock.patch.multiple(e.Mac, **app(heute)):
                    m = e.Mac()
                    self.assertEqual((m.wine_aus(), m.wine_da('hybrid')), ('crossover', ordner[soll]), (heute, soll))
                    self.assertTrue(m.wine_satz('crossover').startswith('Taken from your CrossOver Preview %s, which we have not tested (we used 20261211).' % soll), m.wine_satz('crossover'))
            shutil.rmtree(self.heim/'wine-arm')

    def test_update_mit_nur_classic(self):
        """Wer vor dem 24.12.2026 abends ohne CrossOver eingerichtet hat, hat nur Classic. Das Update baut jetzt den Hybrid und fragt vorher einmal, bevor es etwas
        laedt. Ohne ein Ja bleibt alles, wie es war."""
        for da in (dict(klassisch=True, hybrid=False), dict(klassisch=True, hybrid=True)):      # auch wer den Hybrid schon hatte, aber mit CrossOvers Wine
            for n in ('winmac.exe', 'fassung.json'):
                (self.heim/'fassungen/alt'/n).parent.mkdir(parents=True, exist_ok=True)
                (self.heim/'fassungen/alt'/n).write_text(json.dumps(da))
            (self.heim/'pfade.json').write_text(json.dumps(dict(v=1, fassung='alt', klassisch=dict(wine='/w'))))
            stand = lambda: {p: p.read_bytes() for o in ('fassungen', 'pfade.json') for p in [self.heim/o, *(self.heim/o).rglob('*')] if p.is_file()}
            vorher = stand()
            for antwort in ('no\n', ''):
                code, z, gebaut = self.setup(antwort=antwort, **self.OHNE)
                self.assertEqual((code, gebaut, self.fragen(z), stand() == vorher), (4, [], ['wine-source-arm', 'wine-loader'], True), z)
            code, z, gebaut = self.setup(antwort='yes\n', **self.OHNE)
            self.assertEqual((code, gebaut, self.fragen(z), stand() == vorher), (0, ['hybrid'], ['wine-source-arm', 'wine-loader'], True), z)      # umgeschaltet wird erst danach, vom Update
            self.assertEqual(('Classic' in json.dumps(z), [x for x in z if x.get('id') == 'add-hybrid']), (False, []))

    def holen(self, *stuecke):
        """wine_holen() mit einem Netz, das je Aufruf eins der Stuecke liefert. Rueckgabe: was curl jedes Mal schon vorfand"""
        da, liste = [], list(stuecke)

        def rufe(s, cmd, env, was):
            ziel = Path(cmd[cmd.index('--output')+1])
            self.assertEqual((cmd[-1], cmd[cmd.index('--proto')+1], '--continue-at' in cmd), (wine_bau.QUELLTEXT['adresse'], '=https', True))
            da.append(ziel.stat().st_size if ziel.is_file() else 0)
            x = liste.pop(0)
            with open(ziel, 'ab') as f:
                f.write(x or b'')
            if x is None:
                raise e.Abbruch('no net')
        with mock.patch.object(e.Setup, 'rufe', rufe), mock.patch.object(lader, 'holen', self.leg_app), redirect_stdout(io.StringIO()):
            e.Setup(e.Reden(True)).wine_holen()
        return da

    def test_abgebrochener_download_geht_weiter(self):
        s, q, ziel = e.Setup(e.Reden(True)), self.quelle, wine_bau.vorrat()/wine_bau.QUELLTEXT['datei']
        teil = ziel.with_name(ziel.name+'.teil')
        with self.assertRaises(e.Abbruch):
            self.holen(None)
        teil.write_bytes(q[:4000])
        self.assertEqual((self.holen(q[4000:]), s.quelltext_da(), teil.exists()), ([4000], ziel, False))
        self.assertEqual(self.holen(), [])                                                       # nichts wird zweimal geladen
        ziel.unlink()
        teil.write_bytes(b'x'*4000)                                                              # ein altes halbes Stueck, das nicht mehr passt
        self.assertEqual((self.holen(q[4000:], q), s.quelltext_da()), ([4000, 0], ziel))
        ziel.unlink()
        with self.assertRaisesRegex(e.Abbruch, 'wrong checksum'):
            self.holen(b'x'*len(q), b'y'*len(q))
        self.assertFalse(ziel.exists() or teil.exists())

    def test_vorhandenes_paket_mit_falscher_pruefsumme(self):
        """Ein Quellpaket, das schon da liegt, zaehlt nur mit der richtigen Pruefsumme: sonst steht es wieder in der Frage und wird ersetzt"""
        self.leg_vorrat()
        ziel = wine_bau.vorrat()/wine_bau.QUELLTEXT['datei']
        self.assertEqual(self.fragen(self.setup(**self.OHNE)[1]), [])
        ziel.write_bytes(self.quelle[:-1]+b'!')
        self.assertIsNone(e.Setup(e.Reden(True)).quelltext_da())
        self.assertEqual(self.fragen(self.setup(antwort='no\n', **self.OHNE)[1]), ['wine-source-arm'])
        self.assertEqual((self.holen(self.quelle), ziel.read_bytes()), ([0], self.quelle))

    def test_was_zum_wine_zaehlt(self):
        """Eine Aenderung an einem Patch, ein neuer Patch und ein anderes Bauskript ergeben ein anderes Wine, das Setup neu baut. Alles andere nicht"""
        r, arm = self.t/'repo', self.t/'arm'
        zaehlt = [arm/'patches-arm64/10-a.patch', arm/'patches-arm64/20-neu.patch', arm/'build-wine-arm64.sh', r/'tools/hybrid/wine.c']
        andere = [r/'README.md', *(r/'tools/macos'/n for n in ('patches/10-a.patch', 'build-crossover-wine.sh', 'build-deps.sh'))]      # damit baut Setup nichts
        for p in (*zaehlt, *andere):
            p.parent.mkdir(parents=True, exist_ok=True)
            if p != zaehlt[1]:
                p.write_text('a')
        with mock.patch.object(e, 'REPO', r), mock.patch.multiple(wine_bau, PATCHES_ARM=arm/'patches-arm64', BAU_ARM=arm/'build-wine-arm64.sh'), mock.patch.multiple(e.Mac, **self.OHNE):
            stand = [e.Mac().wine_kennung()]
            for p in andere:
                p.write_text('b')
                self.assertEqual(e.Mac().wine_kennung(), stand[0], p.name)
            for p in zaehlt:
                p.write_text('b')
                self.assertNotIn(e.Mac().wine_kennung(), stand, p.name)
                stand.append(e.Mac().wine_kennung())

    def test_patches_stehen_in_notice(self):
        """NOTICE sagt von jedem Patch, von wem er ist: dasselbe wie der Kopf der Datei"""
        text, stand = ' '.join((REPO/'NOTICE').read_text(encoding='utf-8').split()), {'fremd': [], 'beides': [], 'unser': []}
        for p in sorted(wine_bau.PATCHES_ARM.glob('*.patch')):
            kopf = p.read_text(encoding='utf-8').split('\n--- ')[0]
            woher = ' '.join(re.search(r'^From: +(.*?)^Changed: ', kopf, re.S | re.M)[1].split())
            self.assertRegex(kopf, r'(?m)^Licence: +LGPL-2\.1-or-later, like Wine$', p.name)
            stand['unser' if woher == 'WinMac Hybrid' else 'beides' if woher.startswith('WinMac Hybrid') else 'fremd'].append(p.name[:2])
            self.assertEqual('the original WinMac (https://github.com/' in woher, woher != 'WinMac Hybrid', p.name)
        m = re.search(r'patches-arm64/: changes to Wine (\S+) for .*?as Wine\)\. (.*?) are patches of the original WinMac .*?; (\d\d) builds on one of its sound patches; (.*?) are ours\.', text)
        self.assertEqual((m[1], *(re.findall(r'\d\d', x) for x in m.groups()[1:])), (wine_bau.QUELLTEXT['version'], *stand.values()))
        for n in re.findall(r'(?:tools/macos/patches/|patches in tools/macos/patches, )([\w-]+\.patch)', text):
            self.assertTrue((REPO/'tools/macos/patches'/n).is_file(), n)

    def test_startprogramm_von_vorhandenem_wine(self):
        """Wurde der Vorrat geleert, liegt das Startprogramm noch im gebauten Wine. Ein veraendertes nimmt niemand."""
        s, o = e.Setup(e.Reden(True)), self.heim/'wine-arm/w1/lib/wine/aarch64-unix/wine.app'
        self.leg_app(o)
        self.assertEqual(s.starter_da(), o)
        self.leg_app(o, **{lader.PROGRAMM: b'anders'})
        self.assertIsNone(s.starter_da())

    def test_zusammensetzen(self):
        """eigen() mit einem Bauskript, das nur Dateien anlegt. Ein Abbruch laesst den Arbeitsordner liegen, ein guter Bau raeumt ihn weg."""
        self.leg_vorrat()
        tk, bau = self.t/'toolkit', self.t/'bau.sh'
        for n in ('external/CrossArchitecture.framework/x', 'wine/aarch64-unix/libcrossarchitecture.so', 'wine/aarch64-windows/libcrossarchitecture.dll'):
            (tk/n).parent.mkdir(parents=True, exist_ok=True)
            (tk/n).write_text(n)
        ganz = ('echo "building Wine"; mkdir -p "$3"/bin "$3"/lib/wine/aarch64-unix "$3"/lib/wine/aarch64-windows "$3"/share/wine/nls "$3"/share/wine/fonts\n'
                'touch "$3"/bin/wineserver "$3"/lib/wine/aarch64-unix/ntdll.so "$3"/share/wine/wine.inf; [ -f "$1" ] && echo weiter >> "$2/stand"; %s\ntouch "$3"/lib/wine/aarch64-windows/ntdll.dll\n')

        def rufe(s, cmd, env, was, echt=e.Setup.rufe):
            if was != 'helpers':
                return echt(s, cmd, env, was)
            for n in ('wine', 'wine-app'):
                (Path(env['AUS'])/'helfer').mkdir(parents=True, exist_ok=True)
                (Path(env['AUS'])/'helfer'/n).write_text(n)
        with mock.patch.multiple(e.Mac, toolkit=lambda s, o=None: (tk, '4'), **self.OHNE), mock.patch.object(wine_bau, 'BAU_ARM', bau), mock.patch.object(e.Setup, 'rufe', rufe), \
                mock.patch.object(wine_bau, 'lauf', lambda *a, echt=wine_bau.lauf: echt(*a) if 'codesign' not in a[0] else sp.CompletedProcess(a, 0, '', '')), redirect_stdout(io.StringIO()) as aus:
            s = e.Setup(e.Reden(True))
            for ende, grund, laeufe in (('exit 0', 'not complete', 1), ('exit 3', 'failed', 1), ('exit 3', 'failed', 2)):
                bau.write_text(ganz % ende)
                with self.assertRaisesRegex(e.Abbruch, grund):
                    s.wine()
                self.assertIsNone(s.m.wine_da('hybrid'))
                stand = list((self.t/'cache/wine-arm64').glob('*/bau/stand'))                     # anderes Bauskript: neuer Arbeitsordner, der alte ist weg. Dasselbe: es geht weiter
                self.assertEqual([p.read_text() for p in stand], ['weiter\n'*laeufe])
            bau.write_text(ganz % '')
            for app in ('lib/wine/aarch64-unix/wine.app', 'spiel/wine.app'):                      # kommt eine der beiden Kopien veraendert an, nimmt dieses Wine niemand
                def klonen(quelle, ziel, app=app, echt=wine_bau.klonen):
                    echt(quelle, ziel)
                    if ziel.as_posix().endswith(app):
                        (ziel/lader.PROGRAMM).write_bytes(b'anders')
                with mock.patch.object(wine_bau, 'klonen', klonen), self.assertRaisesRegex(e.Abbruch, 'start program of Wine was changed while it was copied'):
                    s.wine()
                self.assertIsNone(s.m.wine_da('hybrid'))
            o = s.wine()
            self.assertEqual((s.m.wine_da('hybrid'), s.wine()), (o, o))
        self.assertIn('building Wine', aus.getvalue())
        self.assertFalse((self.t/'cache/wine-arm64').exists() and any((self.t/'cache/wine-arm64').iterdir()))
        self.assertTrue((wine_bau.vorrat()/wine_bau.QUELLTEXT['datei']).is_file())                # fuer das naechste Mal
        for app in ('lib/wine/aarch64-unix/wine.app', 'spiel/wine.app'):
            self.assertEqual(lader.pruefen(o/app), '')
        self.assertTrue((o/'spiel/ntdll.so').samefile(o/'lib/wine/aarch64-unix/ntdll.so'))
        self.assertTrue(all((o/n).exists() for n in ('bin/wine', 'bin/wine-app', 'bin/wineserver', 'lib/external/CrossArchitecture.framework', 'lib/wine/aarch64-unix/libcrossarchitecture.so',
                                                     'lib/wine/aarch64-windows/libcrossarchitecture.dll', 'share/wine/wine.inf', 'share/wine/nls')))


KENNT, BEKANNT, RUFE = laufzeit.kennt, laufzeit.bekannt, e.Setup.rufe    # die echten, in den meisten Tests durch Attrappen ersetzt


class FSR4(Ausgedacht):
    """Die Laufzeit fuer FSR 4 aus einem WinMac auf diesem Mac oder aus einem genannten Ordner: kopieren, auf der Karte proben, einbauen"""
    MODELL = 'die Zahlen des Modells'

    def setUp(self):
        super().setUp()
        self.heim = Path(os.environ['WINMAC_HYBRID_PFADE']).parent
        self.ziel, self.winmac, self.port = self.heim/'nur-lokal/fsr4', self.heim/'Library/WinMac', self.heim/'Library/fsr4-native-macos'
        self.proben, self.geht = [], True
        for m in (mock.patch.object(laufzeit, 'bekannt', lambda o: True), mock.patch.object(laufzeit, 'kennt', lambda o: 'fremd' not in (Path(o)/'src/fsr411_runtime.h').read_text())):
            m.start()
            self.addCleanup(m.stop)

    def laufzeit(self, o, text='3.2', stufen=('1080', '2160'), ort=None):
        """Eine nachgebaute Laufzeit, wie der Port sie ablegt. Rueckgabe: ihr Ordner"""
        b, plan = o/'build', json.dumps(dict(initializer=str(ort or o/'build/fsr412_model/initializers-lite.bin'), initializer_sha256=hashlib.sha256(self.MODELL.encode()).hexdigest(), x=1,
                                             kernels=dict(graph=dict(library='graph.metallib'))))
        dinge = {'src/fsr411_runtime.h': text, 'src/a.metal': 'a', 'build/fsr412_model/initializers-lite.bin': self.MODELL, 'build/fsr412_model/alles.onnx': 'gross',
                 'build/fsr411_1080_alt/bindings.json': '{}', 'bin/programm': 'x', 'README.md': 'x'}
        for s in stufen:
            dinge.update({'build/fsr412_native_%s/w.bin' % s: s, **{'build/fsr412_%s_di1_lm1_jm0_cs0_ae%d_o1_up0_pc1_v3%s/%s' % (s, a, x, n): t for a in (0, 1) for x in ('', '_px2')
                                                                   for n, t in (('bindings.json', plan), ('graph.metallib', 'g'))}})
        for n, x in dinge.items():
            (o/n).parent.mkdir(parents=True, exist_ok=True)
            (o/n).write_text(x)
        self.assertTrue(b.is_dir())
        return o

    def rufe(setup, cmd, env, was, grenze=None):
        """Steht fuer die Probe auf der Grafikkarte: Alles, was sie laese, muss da sein"""
        s = FSR4.jetzt
        o = Path(env['WINMAC_FSR4_ROOT'])
        s.assertEqual((was, cmd[1], env['WINMAC_BRIDGE_ARCH'], o.name, grenze), ('fsr4-test', e.FSR4_PROBE, 'arm64', 'fsr4.wird', e.FSR4_PROBE_S))
        s.assertTrue(Path(cmd[1]).is_file())
        for _, plan in laufzeit.plaene(o):
            s.assertEqual(Path(plan['initializer']), o/'build/fsr412_model/initializers-lite.bin')
            s.assertEqual(Path(plan['initializer']).read_text(), s.MODELL)
        s.proben.append((o/'src/fsr411_runtime.h').read_text())
        if not s.geht:
            raise e.Abbruch('Step "fsr4-test" failed (code 1): failed line 1')

    def lauf(self, *worte, tun='build', **anders):
        FSR4.jetzt, vorher = self, self.stand()
        code, z, gebaut = self.setup(*worte, tun=tun, **anders)
        self.assertEqual(self.stand(), vorher)                        # an der Quelle aendert sich nie etwas
        self.assertFalse(os.path.lexists(self.heim/'nur-lokal/fsr4.wird'))
        self.assertFalse(list(self.heim.rglob('*.neu')))
        return code, z, gebaut

    def stand(self):
        return {p: (p.read_bytes(), p.stat().st_mtime_ns) for o in (self.heim/'Library', self.heim/'dort') for p in o.rglob('*') if p.is_file()}

    def eingerichtet(self, **mehr):
        """Eine fertige Fassung, damit der Befehl fsr4 gleich einbaut"""
        o = self.heim/'fassungen/version1'
        o.mkdir(parents=True, exist_ok=True)
        (o/'winmac.exe').write_text('x')
        (o/'fassung.json').write_text(json.dumps(dict(hybrid=True)))
        (self.heim/'pfade.json').write_text(json.dumps(dict(v=1, fassung='version1', **mehr)))

    def test_von_selbst(self):
        """Jeder Lauf und jedes Update nimmt sie, wenn WinMac sie hat: eine Kopie nur aus dem, was gebraucht wird, die ohne WinMac auskommt"""
        o = self.laufzeit(self.winmac/'fsr4-native-macos-v3.2')
        code, z, gebaut = self.lauf()
        self.assertEqual((code, gebaut, self.proben, self.mit_fsr4), (0, ['hybrid'], ['3.2'], self.ziel.resolve()), z)
        self.assertTrue(any('FSR 4 was copied from the WinMac on this Mac' in x.get('text', '') for x in z), z)
        self.assertTrue(any(x['art'] == 'step' and x['text'].startswith('Testing FSR 4') for x in z))
        namen = {'fsr412_%s_di1_lm1_jm0_cs0_ae%d_o1_up0_pc1_v3' % (s, a) for s in (1080, 2160) for a in (0, 1)} | {'fsr412_native_1080', 'fsr412_native_2160', 'fsr412_model'}
        self.assertEqual({p.name for p in (self.ziel/'build').iterdir()}, namen)
        self.assertEqual({p.name for p in self.ziel.iterdir()}, {'src', 'build'})
        self.assertEqual([p.name for p in (self.ziel/'build/fsr412_model').iterdir()], ['initializers-lite.bin'])
        for _, plan in laufzeit.plaene(self.ziel):
            self.assertEqual((plan['initializer'], plan['x']), (str(self.ziel/'build/fsr412_model/initializers-lite.bin'), 1))
        e.shutil.rmtree(o)                                            # WinMac kommt weg, FSR 4 bleibt
        code, z, _ = self.lauf()
        self.assertEqual((code, len(self.proben), self.mit_fsr4), (0, 1, self.ziel.resolve()), z)

    def test_im_winmac_genannt(self):
        """Wer --fsr4 auf den Ordner im WinMac gesetzt hat, bekommt beim naechsten Update auch eine Kopie, sonst waere FSR 4 mit WinMac weg"""
        o = self.laufzeit(self.winmac/'fsr4-native-macos-v3.2')
        gemerkt = lambda: json.loads((self.heim/'pfade.json').read_text()).get('fsr4')
        self.eingerichtet(fsr4=str(o))
        self.lauf()
        self.assertEqual((self.proben, self.mit_fsr4, gemerkt()), (['3.2'], self.ziel.resolve(), None))
        self.eingerichtet(fsr4=str(o))                                # liegt dieselbe schon hier, braucht es keine zweite
        self.lauf()
        self.assertEqual((self.proben, self.mit_fsr4, gemerkt()), (['3.2'], self.ziel.resolve(), None))
        e.shutil.rmtree(o)
        self.lauf()
        self.assertEqual((self.proben, self.mit_fsr4), (['3.2'], self.ziel.resolve()))
        e.shutil.rmtree(self.ziel)
        woanders = self.laufzeit(self.heim/'dort/meine', '4.8')       # ein eigener Ordner bleibt, wo er ist
        self.laufzeit(o)
        self.eingerichtet(fsr4=str(woanders))
        self.lauf()
        self.assertEqual((self.proben, self.mit_fsr4, gemerkt(), self.ziel.exists()), (['3.2'], woanders.resolve(), str(woanders), False))
        self.lauf('--fsr4', str(o), tun='run')                        # gerade erst genannt
        self.assertEqual((self.proben, self.mit_fsr4, gemerkt()), (['3.2', '3.2'], self.ziel.resolve(), None))

    def test_im_winmac_genannt_und_keine_kopie(self):
        """Geht die Kopie nicht, bleibt alles, wie es war, und das sagt es einmal"""
        o = self.laufzeit(self.winmac/'fsr4-native-macos-v3.2')
        self.eingerichtet(fsr4=str(o))
        self.geht = False
        for mal in (True, False):
            code, z, _ = self.lauf()
            self.assertEqual((code, self.mit_fsr4, json.loads((self.heim/'pfade.json').read_text())['fsr4'], self.ziel.exists()), (0, o.resolve(), str(o), False), z)
            self.assertEqual(any('It is used where it is, so keep that folder.' in x.get('text', '') for x in z), mal, z)

    def test_den_genannten_ordner_gibt_es_nicht_mehr(self):
        """Dann zaehlt er nicht mehr, sobald eine andere da ist: die in WinMac oder die Kopie hier"""
        gemerkt = lambda: json.loads((self.heim/'pfade.json').read_text()).get('fsr4')
        self.eingerichtet(fsr4='/weg/fsr4')
        code, z, _ = self.lauf()
        self.assertEqual((code, self.mit_fsr4, gemerkt()), (0, None, '/weg/fsr4'), z)
        self.assertTrue(any('The FSR 4 runtime in /weg/fsr4 cannot be used' in x.get('text', '') for x in z), z)
        self.laufzeit(self.winmac/'fsr4-native-macos-v3.2')
        self.assertIn('Setup copies the runtime from the WinMac', next(x['text'] for x in self.lauf(tun='check')[1][0]['teile'] if x['id'] == 'fsr4'))
        for _ in range(2):
            code, z, _ = self.lauf()
            self.assertEqual((code, self.proben, self.mit_fsr4, gemerkt()), (0, ['3.2'], self.ziel.resolve(), None), z)
            self.assertFalse(any('cannot be used' in x.get('text', '') for x in z), z)
            self.eingerichtet(fsr4='/weg/fsr4')

    def test_die_erste_veraendert(self):
        """An der neuesten im WinMac ist etwas geaendert: Dann nimmt auch ein Update die naechste gute. Gibt es keine, sagt es das einmal"""
        self.laufzeit(self.winmac/'fsr4-native-macos-v4.8', 'fremd')
        for mal in (True, False):
            code, z, _ = self.lauf()
            self.assertEqual((code, self.proben, self.mit_fsr4), (0, [], None), z)
            self.assertEqual(any('Some of its files were changed.' in x.get('text', '') for x in z), mal, z)
        self.laufzeit(self.port)
        self.assertIn('Library/fsr4-native-macos)', next(x['text'] for x in self.lauf(tun='check')[1][0]['teile'] if x['id'] == 'fsr4'))
        self.lauf()
        self.assertEqual((self.proben, self.mit_fsr4), (['3.2'], self.ziel.resolve()))

    def test_check_sagt_es_vorher(self):
        zeile = lambda **k: next((x['stand'], x['text']) for x in self.lauf(tun='check', **k)[1][0]['teile'] if x['id'] == 'fsr4')
        self.assertIn('./Start.command fsr4 FOLDER', zeile()[1])
        self.laufzeit(self.winmac/'fsr4-native-macos-v3.2')
        self.assertEqual(zeile()[0], 'optional')
        self.assertIn('Setup copies the runtime from the WinMac on this Mac', zeile()[1])
        for chip in ('Apple M1,16', 'Apple M2 Max,32', 'Apple M3 Pro,18', 'Apple M4 Max,64'):         # wer es will, bekommt es auch vor dem M5
            self.assertEqual(zeile(mac=chip+',27.2.1'), zeile(), chip)
        self.assertEqual(zeile(mac='Apple M5 Pro,24,15.6'), ('blocked', 'Needs macOS 26.'))
        self.lauf()
        self.assertEqual(zeile(), ('ok', 'Your runtime folder is there.'))
        (self.ziel/'src/fsr411_runtime.h').write_text('fremd')
        self.assertIn('a version HybridMac does not know', zeile()[1])

    def test_die_probe_scheitert(self):
        """Dann wird alles ohne FSR 4 fertig, ein Update versucht es nicht jedes Mal neu, ein Setup-Lauf schon"""
        davor = 0
        self.eingerichtet()
        self.laufzeit(self.port)
        self.geht = False
        for tun, proben in (('build', 1), ('build', 1), ('run', 2), ('build', 2)):
            code, z, gebaut = self.lauf(tun=tun)
            self.assertEqual((code, len(self.proben), self.mit_fsr4, len(gebaut)), (0, proben, None, 1), (tun, z))
            self.assertEqual(any('goes on without FSR 4' in x.get('text', '') for x in z), proben > davor, z)
            davor = proben
            self.assertFalse(self.ziel.exists())
        self.laufzeit(self.winmac/'fsr4-native-macos-v4.8', '4.8')     # eine andere Fassung bekommt ihren eigenen Versuch
        self.geht = True
        self.lauf()
        self.assertEqual((self.proben[-1], self.mit_fsr4), ('4.8', self.ziel.resolve()))

    def test_die_probe_bricht_ab(self):
        """Code 134: Metal beendet die Probe mittendrin, und fangen kann das niemand. Ein Satz sagt, bei welchem Bild und warum, und alles andere wird fertig. Hier endet nur die Shell
        mit dieser Zahl: Ein echter Abbruch legte bei jedem Lauf Absturzberichte in ~/Library/Logs ab. Den gibt es in tools/macos/tests/fsr4-probe.sh"""
        self.assertIn('#define NOT_HERE "%s"' % e.FSR4_NEIN, e.FSR4_PROBE.read_text(encoding='utf-8'))
        probe, gemalt, nein = self.heim/'smoke.sh', 'frame 1 dark/bright samples (binary16) = 3000/3c00', e.FSR4_NEIN+'picture 3 of 6, '
        metall = ("-[X validate]:12: failed assertion `Texture Descriptor Validation", 'MTLTextureDescriptor has width of zero.', "'", nein+'Metal or macOS ended the test (code 134)')
        self.eingerichtet()
        self.laufzeit(self.port)
        for zeilen, ende, soll in (
                ((gemalt, *metall), 'exit 134', "graphics chip: picture 3 of 6, Metal or macOS ended the test (code 134) "
                                                "(-[X validate]:12: failed assertion `Texture Descriptor Validation MTLTextureDescriptor has width of zero. '). The whole output is in "),
                ((gemalt, 'winmac_fsr4: fallback (no such thing)', nein+'FSR 4 did not take it'), 'exit 1', 'graphics chip: picture 3 of 6, FSR 4 did not take it (winmac_fsr4: fallback (no such thing)). The'),
                ((e.FSR4_NEIN+'before the first picture, there is no graphics chip',), 'exit 1', 'graphics chip: before the first picture, there is no graphics chip. The'),
                (("*** Terminating app due to uncaught exception 'X', reason: 'no such thing'", '(', '0 CoreFoundation 0x1 y + 1', ')', nein+'X: no such thing'), 'exit 1',
                 'graphics chip: picture 3 of 6, X: no such thing. The whole'),
                (('dyld[7]: Symbol not found: _x',), 'exit 134', 'Step "fsr4-test" failed (code 134): dyld[7]: Symbol not found: _x')):       # so weit, dass sie etwas sagen koennte, kam sie nicht
            probe.write_text('set -e\ncat >&2 <<"ENDE"\n%s\nENDE\n%s\n' % ('\n'.join(zeilen), ende))
            with self.subTest(soll), mock.patch.object(FSR4, 'rufe', RUFE), mock.patch.object(e, 'FSR4_PROBE', probe):
                code, z, gebaut = self.lauf(tun='run')
                satz = next(x['text'] for x in z if x.get('id') == 'fsr4')
                self.assertEqual((code, z[-1]['art'], len(gebaut), self.mit_fsr4, self.ziel.exists()), (0, 'done', 1, None, False), z)
                self.assertRegex(satz, r'^The FSR 4 runtime of the WinMac on this Mac \(.*\) does not work here, so this goes on without FSR 4\. ')
                self.assertIn(soll, satz)
                code, z, gebaut = self.lauf(tun='fsr4')                # der Knopf: Es bleibt, wie es war, und genau das steht da
                self.assertEqual((code, z[-1]['art'], gebaut, self.ziel.exists()), (1, 'error', [], False), z)
                self.assertTrue(z[-1]['text'].startswith('FSR 4 was not built in, everything else stays as it was. ') and soll in z[-1]['text'], z[-1])

    def test_die_wege_im_quelltext(self):
        """Jeder unserer Wege kommt ganz in die Kopie der Laufzeit oder gar nicht. Sieht eine Zeile dort anders aus, fehlt nur dieser Name"""
        sys.path.append(str(e.FSR4_MESSEN.parent))
        self.addCleanup(sys.path.remove, str(e.FSR4_MESSEN.parent))
        import ways
        o, alle = self.heim/'kopie', ['out_tile', 'in_tile', 'in_once', 'in_direct']
        o.mkdir()

        def lauf(ohne='', mehr=()):
            stellen = {}
            for datei, alt, _ in (x for y in ways.edits('').values() for x in y):
                if alt not in stellen.setdefault(datei, []) and alt != ohne:
                    stellen[datei].append(alt)
            for datei in (ways.RUNTIME, ways.SESSION):
                (o/datei).write_text('\n'.join(stellen.get(datei, [])))
            namen = ways.apply(o, mehr)
            self.assertIn('#define WINMAC_FSR4_KNOWN "%s"\n' % ','.join(namen), (o/'winmac_ways.h').read_text())
            return namen, ''.join((o/n).read_text() for n in (ways.RUNTIME, ways.SESSION))
        self.assertEqual(lauf()[0], alle)
        self.assertEqual(lauf(mehr=['net7'])[0], alle+['net7'])       # so erfaehrt der Messlauf auch die Namen aus net.py
        for name, stellen in ways.edits('').items():
            namen, text = lauf(stellen[-1][1])
            self.assertEqual(namen, [n for n in alle if n != name and not (name == 'out_tile' and n == 'in_direct') and not (name == 'in_tile' and n == 'in_direct')], name)
            self.assertNotIn(dict(in_once='winmac_once(', in_direct='winmac_direct(').get(name, 'winmac_way("%s")' % name), text)
        (o/ways.SESSION).unlink()                                     # so sieht v3.2 aus: alles in einer Datei, die wir hier nicht kennen
        (o/ways.RUNTIME).write_text('ganz anders')
        self.assertEqual((ways.apply(o), (o/ways.RUNTIME).read_text(), (o/ways.SESSION).exists()), ([], 'ganz anders', False))

    def test_die_wege_gemessen(self):
        """Welche unserer Wege durch FSR 4 schneller sind, misst nur ein Mac vor dem M5. Was dabei schiefgeht, haelt den Bau nicht auf"""
        wird = self.heim/'x.wird'
        wird.mkdir()
        datei, gerufen = wird/e.FSR4_WEGE, []

        def rufe(s, cmd, env, was, grenze=None):
            gerufen.append((cmd[1:], env.get('WINMAC_FSR4_BACKEND'), env['WINMAC_BRIDGE_ARCH'], was, grenze))
            datei.write_text('halb')
            if self.geht is not True:
                raise self.geht
        soll = lambda simd=None: [([e.FSR4_MESSEN, datei], simd, 'arm64', 'fsr4-ways', e.FSR4_PROBE_S)]
        fam = lambda n: mock.patch.object(e.Mac, 'geraet', lambda s: dict(geraet=dict(familie=n)))
        s = e.Setup(e.Reden(True))
        self.assertTrue(e.FSR4_MESSEN.is_file())
        with redirect_stdout(io.StringIO()), mock.patch.object(e.Setup, 'rufe', rufe), mock.patch.object(e.Setup, 'fsr4', lambda s: self.heim), mock.patch.dict(os.environ):
            os.environ.pop('WINMAC_FSR4_BACKEND', None)
            for familie, geht, mal, da in ((1010, True, 0, False), (1011, True, 0, False), (None, True, 0, False), (1007, True, 1, True), (1009, True, 1, True),
                                           (1009, e.Abbruch('code 1'), 1, False), (1009, OSError('weg'), 1, False)):
                self.geht = geht
                gerufen.clear()
                datei.unlink(missing_ok=True)
                with fam(familie):
                    s.fsr4_messen(wird)
                self.assertEqual((gerufen, datei.exists()), (soll()*mal, da), (familie, geht))
            os.environ['WINMAC_FSR4_BACKEND'] = 'simd'                # zum Pruefen auch auf einem M5
            self.geht = True
            gerufen.clear()
            with fam(1010):
                s.fsr4_messen(wird)
            self.assertEqual(gerufen, soll('simd'))
            with mock.patch.object(e.Setup, 'fsr4', lambda s: None), fam(1009):
                gerufen.clear()
                s.fsr4_messen(wird)
            self.assertEqual(gerufen, [])
            os.environ.pop('WINMAC_FSR4_BACKEND')
            with mock.patch.object(e.Mac, 'geraet', side_effect=e.Abbruch('The device check failed')):      # auch das haelt den fertigen Bau nicht auf
                s.fsr4_messen(wird)
            self.assertEqual(gerufen, [])

    def test_die_probe_haengt(self):
        """Antwortet die Grafikkarte nicht, gilt der Schritt nach der Grenze als gescheitert, und nichts davon laeuft weiter"""
        s = e.Setup(e.Reden(True))
        with redirect_stdout(io.StringIO()), self.assertRaisesRegex(e.Abbruch, r'"haengt" failed \(not finished after 0.5 s\): \d+  The whole'):
            s.rufe(['/bin/sh', '-c', 'sleep 60 & echo $!; wait'], dict(e.SYSENV), 'haengt', .5)
        kind = int((self.heim/'protokolle/haengt.log').read_text())
        for _ in range(100):
            if not sp.run(['/bin/ps', '-p', str(kind)], capture_output=True).stdout.count(b'sleep'):
                break
            time.sleep(.05)
        else:
            self.fail('still running')
        with redirect_stdout(io.StringIO()), self.assertRaisesRegex(e.Abbruch, r'\(code 3\)'):
            s.rufe(['/bin/sh', '-c', 'exit 3'], dict(e.SYSENV), 'kurz', 20)

    def test_auf_jedem_chip_und_nur_ganze(self):
        self.laufzeit(self.winmac/'fsr4-native-macos-v3.2')
        for mac in ('Apple M4 Max,64,27.2.1', 'Apple M1,16,27.2.1'):   # auch vor dem M5, geprobt auf der eigenen Grafikkarte
            self.assertEqual((self.lauf(mac=mac)[0], self.proben, self.ziel.exists()), (0, ['3.2'], True), mac)
            e.shutil.rmtree(self.ziel)
            self.proben.clear()
        e.shutil.rmtree(self.winmac/'fsr4-native-macos-v3.2/build')    # nur der Quelltext
        self.assertEqual((self.lauf()[0], self.proben, self.ziel.exists()), (0, [], False))

    def test_die_neueste_zuerst(self):
        for v in ('3.2', '4.10', '4.7', '4.8'):
            self.laufzeit(self.winmac/('fsr4-native-macos-v'+v), v)
        self.laufzeit(self.port, 'port')
        self.lauf()
        self.assertEqual(self.proben, ['4.10'])

    def test_ein_genannter_ordner(self):
        """Die Laufzeit selbst, src oder build darin, der Ordner darum, ein WinMac, das sich ihren Ort gemerkt hat, oder der private Ordner eines anderen Macs"""
        d = self.heim/'dort'
        o = self.laufzeit(d/'port/fsr4-native-macos-v4.8', '4.8')
        for ort in ('target/metal-fsr4', 'target/metal-arm64-fsr4'):
            (d/ort.split('/')[1]/ort).mkdir(parents=True)
            (d/ort.split('/')[1]/ort/'fsr4-root').write_text(str(o)+'\n')
        fremd = self.laufzeit(d/'Mac/WinMac-Hybrid/nur-lokal/fsr4', '4.8', ort=Path('/anderer/Mac/build/fsr412_model/initializers-lite.bin'))
        self.eingerichtet(fsr4='/alter/Ort')
        for ort in (o, o/'src', o/'build', o.parent, d/'metal-fsr4', d/'metal-arm64-fsr4', fremd, fremd.parent, fremd.parents[1], fremd.parents[2]):
            code, z, gebaut = self.lauf(str(ort), tun='fsr4')
            self.assertEqual((code, z[-1]['art'], z[-1]['setup'], gebaut), (0, 'done', False, ['hybrid']), (ort, z))
            self.assertIn('FSR 4 is built in', z[-1]['text'])
            self.assertNotIn('in use now', z[-1]['text'])
            self.assertEqual((self.proben.pop(), self.proben, self.mit_fsr4), ('4.8', [], self.ziel.resolve()))
            self.assertNotIn('fsr4', json.loads((self.heim/'pfade.json').read_text()))
            e.shutil.rmtree(self.ziel)

    def test_der_knopf_ohne_ordner(self):
        self.eingerichtet()
        code, z, gebaut = self.lauf(tun='fsr4')
        self.assertEqual((code, z[-1]['art'], gebaut), (4, 'you', []))
        self.assertIn('There is no WinMac with FSR 4 on this Mac', z[-1]['text'])
        self.laufzeit(self.port)
        code, z, gebaut = self.lauf(tun='fsr4')
        self.assertEqual((code, len(gebaut), self.proben), (0, 1, ['3.2']), z)
        self.assertIn('needs title notes', z[-1]['text'])
        (self.heim/'nur-lokal/titel.toml').write_text('x')
        code, z, gebaut = self.lauf(tun='fsr4')                       # liegt schon da: nur noch einbauen, ohne neue Probe
        self.assertEqual((code, len(gebaut), self.proben, 'title notes' in z[-1]['text']), (0, 1, ['3.2'], False), z)

    def test_nach_dem_zurueckgehen(self):
        """Wer vorher zur alten Fassung zurueckging, erfaehrt, dass jetzt wieder die neue gilt und was das heisst"""
        self.eingerichtet()
        for name, shader in (('version0', 'alt'), ('version1', 'neu')):
            (self.heim/'fassungen'/name).mkdir(exist_ok=True)
            (self.heim/'fassungen'/name/'winmac.exe').write_text('x')
            (self.heim/'fassungen'/name/'fassung.json').write_text(json.dumps(dict(hybrid=True, shader_schluessel=shader)))
        (self.heim/'pfade.json').write_text(json.dumps(dict(v=1, fassung='version0')))
        self.laufzeit(self.port)
        code, z, _ = self.lauf(tun='fsr4')
        self.assertEqual(code, 0, z)
        self.assertIn('It counts from the next start on. Version version1 is in use now. The shaders have to be prepared again. With Series X', z[-1]['text'])

    def test_weggelegtes_zaehlt_nicht(self):
        """Im privaten Ordner liegen auch die Laufzeiten von frueher und halbe Kopien. Genommen wird nur die, die gilt"""
        d = self.heim/'dort/nur-lokal'
        for name, text in (('fsr4', 'gilt'), ('fsr4.before-20261224-232456', 'alt'), ('fsr4.wird', 'halb')):
            self.laufzeit(d/name, text)
        self.assertEqual([(o/'src/fsr411_runtime.h').read_text() for o in laufzeit.aus(d) if laufzeit.fassung(o)], ['gilt'])

    def test_vor_dem_ersten_setup(self):
        self.laufzeit(self.port)
        code, z, gebaut = self.lauf(tun='fsr4')
        self.assertEqual((code, z[-1]['setup'], gebaut, self.ziel.is_dir()), (0, True, [], True), z)
        self.assertIn('Next: run Setup', z[-1]['text'])

    def test_ein_anderes_an_seiner_stelle(self):
        """Was vorher da lag, wird umbenannt. Dasselbe noch einmal genannt aendert nichts"""
        self.eingerichtet()
        self.laufzeit(self.ziel, 'meins')
        o = self.laufzeit(self.heim/'dort/fsr4-native-macos-v4.8', '4.8')
        code, z, _ = self.lauf(str(o), tun='fsr4')
        alt = list((self.heim/'nur-lokal').glob('fsr4.before-*'))
        self.assertEqual((code, len(alt), (alt[0]/'src/fsr411_runtime.h').read_text(), (self.ziel/'src/fsr411_runtime.h').read_text()), (0, 1, 'meins', '4.8'), z)
        self.assertTrue(any('nothing was deleted' in x.get('text', '') for x in z), z)
        for ort in (o, self.ziel, self.heim):
            self.assertEqual((self.lauf(str(ort), tun='fsr4')[0], self.proben, len(list((self.heim/'nur-lokal').glob('fsr4.before-*')))), (0, ['4.8'], 1), ort)

    def test_was_nicht_geht(self):
        """Jeder Grund steht in einem Satz, und was schon da ist, bleibt"""
        self.eingerichtet()
        d = self.heim/'dort'
        self.laufzeit(d/'neu', 'fremd')
        self.laufzeit(d/'roh/fsr4', '4.8')
        e.shutil.rmtree(d/'roh/fsr4/build')
        kaputt = self.laufzeit(d/'kaputt', '4.8')
        (kaputt/'build/fsr412_model/initializers-lite.bin').write_text('anders')
        self.laufzeit(self.ziel, 'meins')
        (d/'gemerkt/target/metal-fsr4').mkdir(parents=True)
        (d/'gemerkt/target/metal-fsr4/fsr4-root').write_bytes(b'/a\0b')      # kein moeglicher Ort
        for ort, satz in ((d/'fehlt', 'nothing at this place'), (d/'gemerkt', 'There is no FSR 4 runtime in'), (d/'neu', 'does not know this version'), (d/'roh', 'not prepared yet'), (d/'roh/fsr4/src', 'not prepared yet'),
                          (kaputt, 'incomplete: initializers-lite.bin'), (self.heim/'fassungen', 'There is no FSR 4 runtime in')):
            code, z, gebaut = self.lauf(str(ort), tun='fsr4')
            self.assertEqual((code, z[-1]['art'], satz in z[-1]['text'], gebaut), (1, 'error', True, []), (ort, z))
            self.assertEqual((self.ziel/'src/fsr411_runtime.h').read_text(), 'meins')
        with mock.patch.object(laufzeit, 'kennt', lambda o: False), mock.patch.object(laufzeit, 'nur_ab_m5', lambda o: True):      # so sagt es ein M4, dem das Programm fehlt
            code, z, gebaut = self.lauf(str(self.laufzeit(d/'klein', '4.8')), tun='fsr4', mac='Apple M4 Max,64,27.2.1')
            self.assertEqual((code, z[-1]['text'], gebaut), (1, laufzeit.NUR_M5, []))
        self.geht = False
        code, z, gebaut = self.lauf(str(self.laufzeit(d/'gut', '4.8')), tun='fsr4')
        self.assertEqual((code, gebaut, (self.ziel/'src/fsr411_runtime.h').read_text()), (1, [], 'meins'), z)

    def test_eine_unlesbare_beschreibung(self):
        """Sie haelt kein Update auf, der Knopf nennt sie in einem Satz, und ist die Kopie hier kaputt, kommt eine neue"""
        self.eingerichtet()
        o = self.laufzeit(self.winmac/'fsr4-native-macos-v3.2')
        p = laufzeit.plaene(o)[0][0]
        gut = p.read_bytes()
        for kaputt in (b'', b'[]', b'null', b'{"initializer": "', b'\xff\xfe'):
            p.write_bytes(kaputt)
            code, z, gebaut = self.lauf(tun='fsr4')
            self.assertEqual((code, z[-1]['art'], gebaut, self.ziel.exists()), (1, 'error', [], False), (kaputt, z))
            self.assertRegex(z[-1]['text'], r'incomplete: build/\S+/bindings.json cannot be read')
        p.write_text(json.dumps({n: x for n, x in json.loads(gut).items() if n != 'initializer'}))      # lesbar, nennt aber den Ort der Gewichte nicht
        self.assertIn('incomplete: the place of its weights is missing or was changed.', self.lauf(tun='fsr4')[1][-1]['text'])
        code, z, gebaut = self.lauf()
        self.assertEqual((code, len(gebaut), self.mit_fsr4, self.proben), (0, 1, None, []), z)
        self.assertTrue(any('goes on without FSR 4' in x.get('text', '') for x in z), z)
        p.write_bytes(gut)
        self.assertEqual((self.lauf(str(o), tun='fsr4')[0], self.proben), (0, ['3.2']))
        laufzeit.plaene(self.ziel)[0][0].write_bytes(b'')
        self.assertEqual((self.lauf(str(o), tun='fsr4')[0], self.proben, len(laufzeit.plaene(self.ziel))), (0, ['3.2', '3.2'], 4))

    def test_der_knopf_repariert(self):
        """Fehlen der Kopie hier die Zahlen des Modells oder gebaute Programme, holt der Knopf eine neue, statt die halbe noch einmal einzubauen"""
        self.eingerichtet()
        o = self.laufzeit(self.port)
        zahlen = self.ziel/'build/fsr412_model/initializers-lite.bin'
        self.lauf(tun='fsr4')
        gebaut = laufzeit.plaene(self.ziel)[0][0].with_name('graph.metallib')
        for worte, wie in (((), zahlen.unlink), ((), lambda: zahlen.write_text('anders')), ((), gebaut.unlink), ((str(o),), zahlen.unlink),
                           ((str(o),), (self.ziel/'src/a.metal').unlink), ((str(o),), (self.ziel/'build/fsr412_native_1080/w.bin').unlink)):
            wie()
            self.proben.clear()
            code, z, fassungen = self.lauf(*worte, tun='fsr4')
            self.assertEqual((code, self.proben, len(fassungen), zahlen.read_text()), (0, ['3.2'], 1, self.MODELL), z)
            self.assertTrue(all(p.is_file() for p in (self.ziel/'src/a.metal', self.ziel/'build/fsr412_native_1080/w.bin', gebaut)))
        e.shutil.rmtree(o)
        zahlen.unlink()
        code, z, fassungen = self.lauf(tun='fsr4')
        self.assertEqual((code, z[-1]['art'], fassungen), (4, 'you', []), z)

    def test_niemand_hoert_mehr_zu(self):
        """Ist das Fenster oder update.py mitten in der Probe weg, sagt das nichts ueber FSR 4: Der naechste Lauf versucht es wieder"""
        self.laufzeit(self.port)
        sag = e.Reden.sag

        def stumm(r, *worte, **mehr):
            if self.proben:
                raise BrokenPipeError(32, 'Broken pipe')
            return sag(r, *worte, **mehr)
        with mock.patch.object(e.Reden, 'sag', stumm), self.assertRaises(BrokenPipeError):
            self.lauf()
        self.proben.clear()
        code, z, _ = self.lauf()
        self.assertEqual((code, self.proben, self.mit_fsr4), (0, ['3.2'], self.ziel.resolve()), z)

    def test_im_finder_geschuetzt(self):
        """Geschuetzte Dateien bleiben es dort, die Kopien hier sind es nicht, sonst liesse sich nichts davon je ersetzen"""
        alle = [p for p in self.laufzeit(self.port).rglob('*') if p.is_file()]
        for p in alle:
            os.chflags(p, stat.UF_IMMUTABLE)
            self.addCleanup(os.chflags, p, 0)
        code, z, _ = self.lauf()
        self.assertEqual((code, self.proben, {p.stat().st_flags & stat.UF_IMMUTABLE for p in alle}), (0, ['3.2'], {stat.UF_IMMUTABLE}), z)
        self.assertEqual({p.stat().st_flags & stat.UF_IMMUTABLE for p in self.ziel.rglob('*')}, {0})

    def test_welche_steckt_in_der_fassung(self):
        """Eine Bruecke mit einem anderen FSR 4 wird neu gebaut, eine von frueher ohne Angabe nur, wenn gerade ein anderes kam"""
        self.laufzeit(self.ziel, 'jetzt')
        s = e.Setup(e.Reden(True))
        hier, ohne = laufzeit.fassung(self.ziel), e.Setup(e.Reden(True))
        ohne.m.privat = {}
        for f, soll in ((dict(fsr4=True, fsr4_laufzeit=hier), True), (dict(fsr4=True, fsr4_laufzeit='x'), False), (dict(fsr4=True), True), (dict(fsr4=False), False), ({}, False)):
            self.assertEqual(s.fsr4_passt(f), soll, f)
        self.assertEqual([ohne.fsr4_passt(f) for f in (dict(fsr4=True), dict(fsr4=False), {})], [False, True, True])
        s.fsr4_neu = True
        self.assertEqual([s.fsr4_passt(f) for f in (dict(fsr4=True, fsr4_laufzeit=hier), dict(fsr4=True))], [True, False])

    def test_nur_ab_m5(self):
        """Fehlt einem Chip vor dem M5 nur sein Rechenprogramm, sagt es genau das. Auf einem M5 fragt niemand danach"""
        o = self.laufzeit(self.heim/'dort/x')
        for satz, soll in (('src/fsr41x/shaders/fsr411_simd.metal', True), ('src/fsr411_simd.metal', True), ('src/fsr411_runtime.h', False)):
            antwort = e.sp.CompletedProcess([], 1, '', 'WinMac FSR4 needs a verified runtime source for %s\n' % satz)
            with mock.patch.object(laufzeit, '_pruefen', lambda o: antwort):
                self.assertEqual((laufzeit.nur_ab_m5(o), KENNT(o)), (soll, False))
        text = laufzeit.BAU.read_text()
        self.assertEqual(text.count('fsr411_simd.metal\\n'), 2)       # je Aufbau des Ports einmal, und nur unter before_m5()
        self.assertLess(text.index('if before_m5():'), text.index('fsr411_simd.metal\\n'))

    def test_build_sh_kennt_nur_echte(self):
        """Ohne Ersatz fuer die Pruefung: Eine nachgebaute Laufzeit faellt durch, und ein Ort mit Leerzeichen stoert nicht"""
        o = self.laufzeit(self.heim/'dort/mit Platz')
        self.assertFalse(KENNT(o) or BEKANNT(o))
        for v in ('3.2', '4.7', '4.8'):
            self.assertIn(v, laufzeit.BAU.read_text())


class EigenerOrdner(Ausgedacht):
    """Den privaten Ordner eines anderen Macs uebernehmen: zusammenfuehren, bei Unterschieden fragen, nie etwas ueberschreiben oder loeschen"""
    INHALT = {'titel.toml': 't', 'schattenliste.txt': 's', 'nativ/bridge.patch.gz': 'n', 'fsr4/src/a.metal': 'a', 'fsr4/build/x/bindings.json': '{"b": 1, "initializer": "/dort"}',
              'redstone/redstone.json': '{}', 'redstone/amd/model.bin': 'm',
              'korrekturen/korrekturen.txt': 'k', 'original/x/a.rs': 'r'}

    def setUp(self):
        super().setUp()
        self.heim = Path(os.environ['WINMAC_HYBRID_PFADE']).parent
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.aussen = Path(t.name).resolve()/'Mein WinMac fuer andere Macs'
        self.quelle, self.ziel = self.aussen/'WinMac-Hybrid/nur-lokal', self.heim/'nur-lokal'
        self.lege(self.quelle, self.INHALT)
        self.satz(self.quelle/'ersatz', 64, 'dort')

    @staticmethod
    def lege(ort, dinge):
        for n, x in dinge.items():
            (ort/n).parent.mkdir(parents=True, exist_ok=True)
            (ort/n).write_text(x)

    def satz(self, ort, n, text, gebaut=False):
        self.lege(ort, {'%d.compute%s' % (i, x): text for i in range(n) for x in ('.dxil', '.views')})
        if gebaut:
            e.schreib_json(ort/e.GEBAUT, dict(v=2, stand='x', dateien=e.satz(ort)))

    def alles(self, ort):
        return {p.relative_to(ort).as_posix(): p.read_text() for p in ort.rglob('*') if p.is_file()} if ort.is_dir() else {}

    def hole(self, ort=None, antwort='', toolkit=None, **anders):
        """(Code, letzte Meldung, Fragen). Prueft jedes Mal: Die Quelle bleibt, wie sie ist, und nichts Hiesiges geht verloren"""
        dort, hier = self.alles(self.aussen), sorted(self.alles(self.ziel).values())
        code, z, _ = self.setup(str(ort or self.aussen), tun='private', antwort=antwort, toolkit=toolkit or (lambda s, o=None: (None, '')), **anders)
        self.assertEqual(self.alles(self.aussen), dort)
        rest = sorted(self.alles(self.ziel).values())
        for x in hier:
            rest.remove(x)
        self.assertFalse([p for p in self.heim.rglob('*.neu')])
        return code, z[-1], [x for x in z if x['art'] == 'question']

    def test_jede_der_drei_ebenen(self):
        for ort in (self.quelle, self.quelle.parent, self.aussen, self.quelle/'fsr4', self.quelle/'titel.toml'):
            code, z, fragen = self.hole(ort)
            self.assertEqual((code, fragen, z['setup'], list(z['found'])), (0, [], True, list(eigenes.TEILE.values())), ort)
            self.assertIn('Taken over: title notes, list for the shadows, ray tracing programs, FSR 4 runtime, AMD Redstone, hand-written shaders, fixes for water and fog, files of the original WinMac.', z['text'])
            self.assertEqual(self.alles(self.ziel), self.alles(self.quelle))
            self.assertIn('Nothing was changed', self.hole(ort)[1]['text'])                      # noch einmal: es ist schon alles da
            e.shutil.rmtree(self.ziel)
        for ort in (self.ziel, self.heim):                                                       # der eigene Platz selbst
            self.lege(self.ziel, self.INHALT)
            self.assertIn('Nothing was changed', self.hole(ort)[1]['text'])

    def test_etwas_anderes(self):
        with tempfile.TemporaryDirectory() as t:
            for ort, satz in ((t, 'not a private folder'), (t+'/fehlt', 'nothing at this place')):
                code, z, _ = self.hole(ort)
                self.assertEqual((code, z['art'], satz in z['text']), (1, 'error', True), z)
        self.lege(self.aussen/'WinMac-Hybrid 2/nur-lokal', self.INHALT)
        code, z, _ = self.hole()
        self.assertEqual((code, 'WinMac-Hybrid, WinMac-Hybrid 2' in z['text']), (1, True), z)
        self.assertEqual(self.alles(self.ziel), {})

    def test_unterschiede(self):
        eigen = {'titel.toml': 'meins', 'schattenliste.txt': 's', 'fsr4/src/a.metal': 'meins', 'fsr4/src/nur-hier': 'h', 'fsr4/build/x/bindings.json': '{"b": 1, "initializer": "/hier"}', 'mein.txt': 'm'}
        self.lege(self.ziel, eigen)
        code, z, fragen = self.hole(antwort='no\n')
        self.assertEqual((code, len(fragen), fragen[0]['yes'], fragen[0]['no']), (0, 1, 'Take the chosen ones', 'Keep mine'))
        self.assertIn('not the same: title notes, FSR 4 runtime.', fragen[0]['text'])
        self.assertIn('Taken over: ray tracing programs, AMD Redstone, hand-written shaders, fixes for water and fog, files of the original WinMac. Kept as they are: title notes, FSR 4 runtime.', z['text'])
        self.assertEqual({k: v for k, v in self.alles(self.ziel).items() if k in eigen}, eigen)
        code, z, fragen = self.hole(antwort='yes\n')
        da = self.alles(self.ziel)
        self.assertEqual((len(fragen), {k: da[k] for k in self.INHALT}), (1, self.INHALT))
        self.assertIn('Taken over: title notes, FSR 4 runtime.', z['text'])
        self.assertNotIn('fsr4/src/nur-hier', da)                                                 # FSR 4 ist ganz das eine oder ganz das andere; das alte liegt daneben
        self.assertEqual(sorted(re.sub(r'\.before-[\d-]+', '.before', k) for k in da if '.before-' in k),
                         ['fsr4.before/build/x/bindings.json', 'fsr4.before/src/a.metal', 'fsr4.before/src/nur-hier', 'titel.toml.before'])
        self.assertEqual(self.hole()[2], [])                                                      # danach ist alles gleich

    def test_nur_der_ort_im_fsr4_ist_anders(self):
        self.lege(self.ziel, dict(self.INHALT, **{'fsr4/build/x/bindings.json': '{"b": 1, "initializer": "/hier"}'}))
        self.assertEqual(self.hole()[2], [])
        self.assertIn('/hier', self.alles(self.ziel)['fsr4/build/x/bindings.json'])

    def test_raytracing_programme(self):
        o = self.ziel/'ersatz'
        for n, gebaut, soll, fragen in ((64, True, 'dort', 0), (64, False, 'hier', 1), (3, False, 'hier', 1)):
            self.satz(o, n, 'hier', gebaut)
            code, z, f = self.hole(antwort='no\n')
            self.assertEqual((code, len(f), (o/'0.compute.dxil').read_text(), e.brauchbar(o)), (0, fragen, soll, 64), (n, gebaut, z))
            self.assertEqual(len(list(self.ziel.glob('ersatz.before-*'))), int(gebaut))           # der hier gebaute Satz macht Platz, ein eigener nie ungefragt
            e.shutil.rmtree(self.ziel)
        e.shutil.rmtree(self.quelle/'ersatz')
        for n, gebaut in ((3, False), (64, True)):                                                # ein halber oder dort gebauter Satz ersetzt keinen ganzen
            self.satz(self.quelle/'ersatz', n, 'dort', gebaut)
            self.satz(o, 64, 'hier', True)
            code, z, f = self.hole()
            self.assertEqual((code, f, (o/'0.compute.dxil').read_text(), list(self.ziel.glob('ersatz.before-*'))), (0, [], 'hier', []))
            e.shutil.rmtree(self.quelle/'ersatz')

    def test_toolkit_kommt_mit(self):
        def version(s, o=None):
            p = (o or s.apple)/'external/D3DMetal.framework/version'
            return (o or s.apple, p.read_text()) if p.is_file() else (None, '')

        def kopie(s, quelle):
            self.lege(s.m.apple, {'external/D3DMetal.framework/version': version(s.m, quelle)[1]})
        hier, dort = (o/'apple/gptk/lib/external/D3DMetal.framework/version' for o in (self.heim, self.quelle.parent))
        self.lege(self.quelle.parent, {'apple/gptk/lib/external/D3DMetal.framework/version': '4.0b4'})
        with mock.patch.object(e.Setup, 'toolkit_kopie', kopie):
            code, z, fragen = self.hole(toolkit=version)
            self.assertEqual((code, fragen, hier.read_text()), (0, [], '4.0b4'))
            self.assertIn("Apple's toolkit 4.0b4", z['text'])
            dort.write_text('5.0')
            for antwort, soll in (('no\n', '4.0b4'), ('yes\n', '5.0')):
                code, z, fragen = self.hole(toolkit=version, antwort=antwort)
                self.assertEqual((code, len(fragen), hier.read_text()), (0, 1, soll))
            self.assertEqual([p.read_text() for p in self.heim.glob('apple/gptk/lib.before-*/external/D3DMetal.framework/version')], ['4.0b4'])
            e.shutil.rmtree(self.quelle)                                                          # nur das Toolkit, sonst nichts
            e.shutil.rmtree(self.heim/'apple')
            self.assertIn("Taken over: Apple's toolkit 5.0.", self.hole(toolkit=version)[1]['text'])

    def test_muss_setup_noch_einmal(self):
        f = self.heim/'fassungen/alt/fassung.json'
        self.lege(self.heim, {'pfade.json': '{"fassung": "alt"}', 'fassungen/alt/winmac.exe': 'x', 'fassungen/alt/fassung.json': '{}'})
        with mock.patch.object(e, 'fassung_ganz', lambda o: True), mock.patch.object(e.Mac, 'wine_da', lambda s, art, kennung=None: Path('/wine')):
            code, z, _ = self.hole()
            self.assertEqual((z['setup'], 'Please run Setup once more: the hand-written shaders and FSR 4 have to be built in.' in z['text']), (True, True), z)
            f.write_text(json.dumps(dict(hybrid=True, fsr4=True, eigene_shader=e.pruefsumme(self.ziel/'nativ/bridge.patch.gz'))))
            code, z, _ = self.hole()
            self.assertEqual((z['setup'], 'does not have to run again' in z['text']), (False, True), z)
            code, z, _ = self.hole(mac='Apple M4 Pro,24,27.2.1')                                  # auch ein Chip vor dem M5 kann es benutzen
            self.assertNotIn('FSR 4 stays unused', z['text'])
            with mock.patch.object(e.Mac, 'wine_da', lambda s, art, kennung=None: None):          # das Wine mit dem heutigen Toolkit gibt es noch nicht
                code, z, _ = self.hole()
            self.assertEqual((z['setup'], "Please run Setup once more: Apple's toolkit has to be built in." in z['text']), (True, True), z)
            ganz, alt = json.loads(f.read_text()), 'HybridMac needs macOS 27. This Mac has macOS 26.4.'
            with mock.patch.object(e.Mac, 'wine_da', lambda s, art, kennung=None: None):          # eine Fassung von frueher, nur mit Classic: Sie braucht nichts davon
                for mac in ('Apple M5 Pro,24,27.2.1', 'Apple M5 Pro,24,26.4'):
                    f.write_text(json.dumps(dict(ganz, hybrid=False, klassisch=True)))
                    code, z, _ = self.hole(mac=mac)
                    self.assertEqual((z['setup'], 'does not have to run again' in z['text'], alt in z['text']), (False, True, False), z)
                f.write_text(json.dumps(dict(ganz, hybrid=False, klassisch=True, eigene_shader=None)))      # das muesste eingebaut werden, und hier baut Setup nichts mehr
                code, z, _ = self.hole(mac='Apple M5 Pro,24,26.4')
                self.assertEqual((z['setup'], alt in z['text'], 'run Setup' in z['text']), (False, True, False), z)

    def im_terminal(self, *antworten):
        """privat_anbieten() in einem gespielten Terminal. Rueckgabe: (Fragen, alles Gesagte)"""
        fragen, liste, s = [], list(antworten), e.Setup(e.Reden())
        with mock.patch.object(e, 'such_orte', lambda: [self.heim/'Downloads', self.heim/'Desktop']), mock.patch.object(e.Reden, 'terminal', lambda s: True), \
                mock.patch.object(e.Reden, 'gefragt', lambda s, k, text, **m: fragen.append((k, text)) or liste.pop(0)), redirect_stdout(io.StringIO()) as aus:
            s.m.fsr4_geht = False
            s.privat_anbieten()
        self.assertFalse(s.m.fsr4_geht)                               # was die Pruefung ueber den Chip weiss, bleibt
        return fragen, aus.getvalue()

    def test_beim_einrichten_von_selbst(self):
        """Liegt der Ordner in Downloads oder auf dem Schreibtisch, bietet Setup ihn an, solange er etwas hat, das hier fehlt"""
        self.assertEqual(self.im_terminal()[0], [])                   # nichts da: nur der Satz, warum macOS vielleicht fragt
        self.assertIn('If macOS asks', self.im_terminal()[1])
        for n in ('Downloads/nur-lokal', 'Downloads/nur lokal', 'Desktop/WinMac-Hybrid/nur-lokal', 'Desktop/Mein WinMac/WinMac-Hybrid/nur-lokal', 'Downloads/HybridMac-main/nur-lokal', 'Desktop/Fuer HybridMac/HybridMac/nur-lokal'):
            e.shutil.copytree(self.quelle, self.heim/n)
            fragen, text = self.im_terminal(True)
            self.assertEqual(([x[0] for x in fragen], eigenes.teile(self.ziel)), (['private-found'], list(eigenes.TEILE)), n)
            self.assertIn('Taken over: title notes', text)
            self.assertEqual(self.im_terminal()[0], [])               # beim naechsten Mal ist alles da
            for o in (self.ziel, self.heim/n):
                e.shutil.rmtree(o)
        self.lege(self.heim/'Downloads/nur-lokal', self.INHALT)
        self.lege(self.ziel, {'original/y': 'von Setup'})             # was Setup selbst dorthin legt, zaehlt nicht als eigener Ordner
        self.satz(self.ziel/'ersatz', 64, 'hier', gebaut=True)
        self.assertEqual((len(self.im_terminal(False)[0]), self.im_terminal()[0]), (1, []))      # ein Nein gilt fuer diesen Ordner auch beim naechsten Mal
        self.assertEqual(eigenes.teile(self.ziel), ['ersatz', 'original'])
        self.lege(self.heim/'Desktop/Bilder/nur-lokal', self.INHALT)
        self.assertEqual(self.im_terminal()[0], [])                   # in fremden Ordnern sucht Setup nicht

    def test_neben_allem_anderen(self):
        """Was sonst noch in dem Ordner liegt, bleibt, wie es ist, auch wenn es fast so heisst"""
        self.lege(self.ziel, {'titel.toml.neu': 'meins', 'notiz.txt': 'meins'})
        self.setup('--private', str(self.aussen), tun='run')
        self.assertEqual([(self.ziel/n).read_text() for n in ('titel.toml.neu', 'notiz.txt')], ['meins']*2)
        self.assertEqual((eigenes.teile(self.ziel), [p.name for p in self.ziel.rglob('.*')]), (list(eigenes.TEILE), []))

    def test_mit_schalter(self):
        code, z, _ = self.setup('--private', str(self.aussen), tun='run')
        self.assertTrue(any('Taken over: title notes' in x['text'] for x in z), z)
        self.assertEqual(eigenes.teile(self.ziel), list(eigenes.TEILE))
        code, z, _ = self.setup(tun='run', antwort='yes\n')           # als JSON (Update, Fenster) sucht Setup nicht in fremden Ordnern
        self.assertFalse([x for x in z if x['art'] == 'question'])


class Toolkit(Ausgedacht):
    """Apples Toolkit von selbst finden, darauf warten, und nie einen angefangenen Download anfassen"""
    FEHLT = dict(toolkit=lambda s, o=None: (None, ''))

    def setUp(self):
        super().setUp()
        self.heim = Path(os.environ['WINMAC_HYBRID_PFADE']).parent
        self.laden = self.heim/'Downloads'
        self.laden.mkdir()

    def datei(self, name, alt=3600, inhalt='x'):
        p = self.laden/name
        p.write_text(inhalt)
        os.utime(p, (p.stat().st_atime, p.stat().st_mtime-alt))
        return p

    def test_welche_datei(self):
        s = e.Setup(e.Reden(True))
        with mock.patch.object(e, 'such_orte', lambda: [self.laden, self.heim/'gibt es nicht']), mock.patch.object(e.time, 'sleep', lambda n: None):
            for n in ('Game_Porting_Toolkit_4.0_beta_4.dmg', 'Game_porting_toolkit_beta.dmg', 'Evaluation_environment_for_Windows_games_4.0.dmg', 'Game Porting Toolkit-4 (1).dmg'):
                p = self.datei(n)
                self.assertEqual(s.toolkit_dateien(), [p], n)
                p.unlink()
            for n in ('Game_Porting_Toolkit_4.0.dmg.download', 'Foto.dmg', 'Game_Porting_Toolkit_4.0.zip', 'Game_Porting_Toolkit_4.0.dmg.crdownload'):
                self.datei(n)
                self.assertEqual(s.toolkit_dateien(), [], n)
            p = self.datei('Game_Porting_Toolkit_4.0.dmg')
            self.assertEqual(s.toolkit_dateien(), [])                 # daneben liegt noch das halbe Stueck
            for q in self.laden.glob('*load'):
                q.unlink()
            neu = self.datei('Game_Porting_Toolkit_4.1.dmg', alt=60)
            self.assertEqual(s.toolkit_dateien(), [neu, p])           # die neueste zuerst
            neu.write_text('')
            self.assertEqual(s.toolkit_dateien(), [p])                # leer: Firefox legt den Namen vorher an
        with mock.patch.object(e.time, 'sleep', lambda n: neu.write_text('mehr'+neu.read_text())):
            self.assertFalse(e.ganz_geladen(neu))                     # sie waechst noch

    def test_gefunden_ohne_ziehen(self):
        self.datei('Game_Porting_Toolkit_4.0.dmg')
        genommen = []
        with mock.patch.object(e.Setup, 'toolkit_dmg', lambda s, p: genommen.append(p.name)):
            code, z, gebaut = self.setup(toolkit=lambda s, o=None: (Path('/toolkit'), '4.0b4') if genommen else (None, ''))
        self.assertEqual((code, genommen, len(gebaut), [x for x in z if x['art'] in ('question', 'you')]), (0, ['Game_Porting_Toolkit_4.0.dmg'], 1, []), z)

    def test_ohne_zuschauer(self):
        """Als JSON sieht niemand zu, der es laden koennte: ein Satz, kein Browser, kein Warten"""
        self.datei('Game_Porting_Toolkit_4.0.dmg')                    # heisst nur so
        with mock.patch.object(e.Setup, 'toolkit_dmg', side_effect=e.Abbruch('Game_Porting_Toolkit_4.0.dmg is not the toolkit.')):
            code, z, gebaut = self.setup(**self.FEHLT)
        self.assertEqual((code, gebaut, [(x['art'], x['id']) for x in z if 'id' in x], [a for a in self.gerufen if '/usr/bin/open' in a]),
                         (4, [], [('note', 'gptk'), ('you', 'gptk')], []))
        self.assertTrue(any('is not the toolkit' in x['text'] for x in z))

    def test_reihenfolge(self):
        """Erst die eine Frage, dann Apples Seite. Waehrend der Mensch laedt, installiert Setup schon das andere; dann geht es von selbst weiter"""
        ablauf, da = [], []

        def warte(s, sekunden):
            ablauf.append('wait')
            self.datei('Game_Porting_Toolkit_4.0.dmg')
        fehlt = dict(toolkit=lambda s, o=None: (Path('/toolkit'), '4.0b4') if da else (None, ''), rust=lambda s: 'missing')
        with mock.patch.multiple(e.Setup, werkzeuge=lambda s: ablauf.append('tools'), toolkit_dmg=lambda s, p: da.append(p), toolkit_bitten=lambda s: ablauf.append('page')), \
                mock.patch.multiple(e.Reden, terminal=lambda s: True, warte=warte, gefragt=lambda s, k, text, **m: ablauf.append(k) or True):
            code, z, gebaut = self.setup(**fehlt)
        self.assertEqual((code, ablauf, len(gebaut)), (0, ['downloads', 'page', 'tools', 'wait'], 1), z)
        for antwort, soll in (('', 4), (Path('/toolkit.dmg'), 0)):     # Return hoert auf, eine hineingezogene Datei geht auch
            for p in self.laden.iterdir():
                p.unlink()
            da.clear()
            with mock.patch.multiple(e.Setup, werkzeuge=lambda s: None, toolkit_nehmen=lambda s, p: da.append(p)), \
                    mock.patch.multiple(e.Reden, terminal=lambda s: True, warte=lambda s, n: antwort, gefragt=lambda s, k, text, **m: True):
                code, z, gebaut = self.setup(**fehlt)
            self.assertEqual((code, len(gebaut), da), (soll, int(not soll), [antwort]*(not soll)), z)
            seite = [a for a in self.gerufen if a[0] == '/usr/bin/open']
            self.assertEqual(seite, [('/usr/bin/open', e.GPTK_SEITE)])

    def test_vor_dem_fenster(self):
        """Hat die App Setup gerufen, sitzt jemand davor: Setup wartet auf das Toolkit, oeffnet aber selbst nichts. Eine falsche Datei haelt es nicht auf, der Grund
        steht dann in der Meldung"""
        ablauf, falsch, da = [], self.heim/'falsch.dmg', []
        falsch.write_text('x')

        def dmg(s, p):
            if 'falsch' in p.name or p.read_text() == 'falsch':
                raise e.Abbruch('%s is not the toolkit.' % p.name)
            da.append(p)

        def warte(s, sekunden):
            ablauf.append('wait')
            if len(ablauf) == 2:                                      # in Downloads liegt etwas, das nur so heisst
                self.datei('Game_Porting_Toolkit_1.dmg', inhalt='falsch')
            elif len(ablauf) == 4:                                    # dann waehlt der Mensch eine andere, auch falsch
                return falsch
            elif len(ablauf) == 5:
                self.datei('Game_Porting_Toolkit_4.0.dmg')
        fehlt = dict(toolkit=lambda s, o=None: (Path('/toolkit'), '4.0b4') if da else (None, ''), rust=lambda s: 'missing', frei_gb=lambda s: 100.0)
        with mock.patch.dict(os.environ, WINMAC_HYBRID_WINDOW='1'), mock.patch.multiple(e.Setup, werkzeuge=lambda s: ablauf.append('tools'), toolkit_dmg=dmg), \
                mock.patch.object(e.Reden, 'warte', warte):
            code, z, gebaut = self.setup(antwort='yes\n', **fehlt)
        self.assertEqual((code, len(gebaut), ablauf, [a for a in self.gerufen if '/usr/bin/open' in a]), (0, 1, ['tools']+['wait']*4, []), z)
        self.assertEqual([x['art'] for x in z if x['art'] in ('question', 'plan', 'you', 'waiting')], ['question', 'plan', 'you', *['waiting']*3])
        warten = "Waiting for Apple's toolkit in Downloads."
        self.assertEqual([(x['id'], x['text']) for x in z if x['art'] == 'waiting'],
                         [('gptk', t+warten) for t in ('', 'Game_Porting_Toolkit_1.dmg is not the toolkit. ', 'falsch.dmg is not the toolkit. ')])
        self.assertEqual([x['datei'] for x in z if x['art'] == 'note' and x.get('id') == 'gptk'], ['Game_Porting_Toolkit_1.dmg'])
        self.assertFalse([x for x in z if x['art'] != 'question' and any(w in x['text'] for w in ('Return', 'browser', 'Desktop'))])
        da.clear()                                                    # Fenster zu: Setup hoert auf, statt allein weiter zu warten
        for p in self.laden.iterdir():
            p.unlink()
        with mock.patch.dict(os.environ, WINMAC_HYBRID_WINDOW='1'), mock.patch.object(e.Setup, 'werkzeuge', lambda s: None), mock.patch.object(e.Reden, 'warte', lambda s, n: ''):
            self.assertEqual(self.setup(antwort='yes\n', **fehlt)[0], 4)

    def test_downloads_verboten(self):
        """macOS laesst uns nicht hineinsehen: Dann steht da, was hilft, statt dass Setup auf eine Datei wartet, die es nie sehen kann"""
        fehlt = dict(toolkit=lambda s, o=None: (None, ''), rust=lambda s: 'missing')
        self.laden.mkdir(exist_ok=True)
        self.laden.chmod(0)
        try:
            with mock.patch.dict(os.environ, WINMAC_HYBRID_WINDOW='1'), mock.patch.object(e.Setup, 'werkzeuge', lambda s: None), mock.patch.object(e.Reden, 'warte', lambda s, n: ''):
                z = self.setup(antwort='yes\n', **fehlt)[1]
        finally:
            self.laden.chmod(0o755)
        self.assertEqual([x['text'] for x in z if x['art'] == 'waiting'], ['macOS does not let HybridMac look into Downloads. Choose the file with the button.'])

    def test_platz_nach_einem_abbruch(self):
        """Am Anfang 20 GB. Bricht es ab, ist ein Teil davon schon mit unserer Arbeit belegt: Fuer den Rest genuegen 10"""
        fehlt = dict(rust=lambda s: 'missing')
        self.assertEqual(self.setup(antwort='yes\n', frei_gb=lambda s: 15.0, **fehlt)[0], 1)
        with mock.patch.object(e.Setup, 'werkzeuge', side_effect=e.Abbruch('no net')):
            self.assertEqual(self.setup(antwort='yes\n', frei_gb=lambda s: 22.0, **fehlt)[0], 1)
        with mock.patch.object(e.Setup, 'werkzeuge', lambda s: None):
            code, z, gebaut = self.setup(antwort='yes\n', frei_gb=lambda s: 15.0, **fehlt)
        self.assertEqual((code, len(gebaut)), (0, 1), z)
        code, z, _ = self.setup(antwort='yes\n', frei_gb=lambda s: 8.0, **fehlt)
        self.assertEqual((code, z[-1]['text']), (1, '8 GB free. The rest needs about 10 GB.'))

    def test_noch_einmal_geladen(self):
        """Eine Datei, die nicht taugt, sieht Setup kein zweites Mal an. Liegt unter ihrem Namen eine neue, dann schon"""
        s, gesehen = e.Setup(e.Reden(True)), []

        def nehmen(p):
            gesehen.append(p.read_text())
            if gesehen[-1] != 'gut':
                raise e.Abbruch('%s is not the toolkit.' % p.name)
        with mock.patch.object(e.Mac, 'toolkit', lambda s, o=None: (None, '')), mock.patch.object(e, 'such_orte', lambda: [self.laden]), \
                mock.patch.object(s, 'toolkit_nehmen', nehmen), redirect_stdout(io.StringIO()):
            self.datei('gptk.dmg', inhalt='halb')
            self.assertEqual([s.toolkit_suchen() for _ in range(3)], [False]*3)
            (self.laden/'gptk.dmg').unlink()
            self.datei('gptk.dmg', inhalt='gut')
            self.assertTrue(s.toolkit_suchen())
        self.assertEqual(gesehen, ['halb', 'gut'])

    def leg_toolkit(self, o, version, ganz=True):
        """So liegt es in Apples Abbild. Einem aelteren fehlen die Teile fuer ARM64"""
        for n in e.GPTK_TEILE if ganz else e.GPTK_TEILE[:1]:
            (o/n).parent.mkdir(parents=True, exist_ok=True)
            (o/n).write_bytes(plistlib.dumps(dict(CFBundleShortVersionString=version)))
        p = o/'external/D3DMetal.framework/Versions/A/Resources/libmetalirconverter.dylib'
        p.write_text(version)
        return o

    def test_zu_altes_toolkit(self):
        """Ein Toolkit, dem Teile fehlen, zaehlt nicht: weder in Downloads noch eines, das Setup frueher uebernommen hat. Das sagt es, bevor es etwas laedt oder
        baut, und nicht erst nach einer halben Stunde"""
        alt, echt = self.leg_toolkit(self.heim/'alt', '3.0', ganz=False), dict(toolkit=e.Mac.toolkit)
        satz = "Apple's toolkit %s. HybridMac needs parts that are not in it. Download the newest one from Apple's page (we used 4.0 beta 4)."
        for n in e.GPTK_TEILE[1:]:                                    # jedes einzelne Teil zaehlt
            o = self.leg_toolkit(self.heim/'fast', '4.0b1')
            self.assertEqual((e.Mac().toolkit(o)[0], e.Mac().toolkit_reicht_nicht('This Mac has', o)), (o, ''))
            (o/n).unlink()
            self.assertEqual((e.Mac().toolkit(o), e.Mac().toolkit_reicht_nicht('This Mac has', o)), ((None, ''), 'This Mac has '+satz % '4.0 beta 1'), n)
        s = e.Setup(e.Reden(True))
        for p in (alt, self.heim/'alt/redist/lib'):
            if p != alt:
                self.leg_toolkit(p, '3.0', ganz=False)
            with self.assertRaises(e.Abbruch) as c:
                s.toolkit_nehmen(alt)
            self.assertEqual(str(c.exception), 'The folder alt has '+satz % '3.0')
        aussen, innen = self.heim/'aussen', self.heim/'innen'                                             # das Abbild im Abbild, wie bei Apple
        self.leg_toolkit(innen/'redist/lib', '3.0', ganz=False)
        aussen.mkdir()
        (aussen/'Evaluation environment 3.0.dmg').write_text('x')
        with mock.patch.object(e.Setup, 'abbild', lambda s, datei, o: aussen if datei.name.startswith('Game') else innen), self.assertRaises(e.Abbruch) as c:
            s.toolkit_dmg(self.laden/'Game_Porting_Toolkit_3.0.dmg')
        self.assertEqual(str(c.exception), 'Game_Porting_Toolkit_3.0.dmg is '+satz % '3.0')
        self.leg_toolkit(self.heim/'apple/gptk/lib', '3.0', ganz=False)                                   # so blieb es bei manchen liegen
        x = next(x for x in self.setup(tun='check', **echt)[1][0]['teile'] if x['id'] == 'gptk')
        self.assertEqual((x['stand'], x['text']), ('you', 'This Mac has '+satz % '3.0'))
        code, z, gebaut = self.setup(**echt)
        self.assertEqual((code, gebaut, [(x['art'], x['text']) for x in z if x.get('id') == 'gptk'][0]), (4, [], ('note', 'This Mac has '+satz % '3.0')), z)
        self.assertNotIn('is missing', json.dumps(z))
        self.assertFalse((self.heim/'apple/gptk/lib').exists())       # eine aeltere App sieht nur nach D3DMetal: Laege es noch da, waere der Schritt fuer sie erledigt

    def test_privater_ordner_mit_zu_altem_toolkit(self):
        """Es kommt nicht mit, und der Satz am Ende sagt das, statt zu behaupten, es sei alles schon da"""
        ordner = self.heim/'WinMac-Hybrid vom alten Mac'
        self.leg_toolkit(ordner/'apple/gptk/lib', '3.0', ganz=False)
        with redirect_stdout(io.StringIO()):
            s = e.Setup(e.Reden(True))
            self.assertEqual(s.privat_holen(str(ordner)), 'Nothing was changed. The toolkit in it (3.0) was left out: HybridMac needs parts that are not in it.')
        self.assertEqual((s.m.toolkit(), s.m.apple.exists(), (ordner/'apple/gptk/lib'/e.GPTK_TEILE[0]).is_file()), ((None, ''), False, True))

    def test_neues_statt_dem_alten(self):
        """Vor dem Fenster, wie bei dem, der es gemeldet hat: Das alte ist schon uebernommen und liegt noch in Downloads. Setup nimmt es kein zweites Mal, wartet, nimmt
        das neue, legt es an die Stelle des alten und baut damit"""
        self.leg_toolkit(self.heim/'apple/gptk/lib', '3.0', ganz=False)
        self.datei('Game_Porting_Toolkit_3.0.dmg', inhalt='3.0')

        def dmg(s, p):                                                # das Abbild selbst: test_abbild
            o = self.leg_toolkit(self.heim/'offen'/p.stem, p.read_text(), ganz=p.read_text() != '3.0')
            grund = s.m.toolkit_reicht_nicht(p.name+' is', o)
            if grund:
                raise e.Abbruch(grund)
            s.toolkit_kopie(o)

        def lauf(*a, **k):
            return echt(*a, **k) if a[0] in ('/usr/bin/plutil', '/usr/bin/ditto') else sp.CompletedProcess(a, 0, '', '')
        echt, warte = e.lauf, lambda s, sekunden: self.datei('Game_Porting_Toolkit_4.0_beta_4.dmg', inhalt='4.0b4', alt=60) and None
        with mock.patch.dict(os.environ, WINMAC_HYBRID_WINDOW='1'), mock.patch.multiple(e.Setup, werkzeuge=lambda s: None, toolkit_dmg=dmg, fassung=lambda s: 'version1'), \
                mock.patch.object(e.Reden, 'warte', warte), mock.patch.object(e.Mac, 'toolkit', e.Mac.toolkit):
            s, aus = e.Setup(e.Reden(True, True)), io.StringIO()
            with mock.patch.object(e, 'such_orte', lambda: [self.laden]), mock.patch.object(e, 'lauf', lauf), redirect_stdout(aus):
                self.assertFalse(s.toolkit_suchen())
                s.toolkit_warten()
        z = [json.loads(x) for x in aus.getvalue().splitlines()]
        self.assertEqual([(x['art'], x.get('datei'), x['text'].split('. ')[0]) for x in z if x.get('id') == 'gptk'],
                         [('note', None, "This Mac has Apple's toolkit 3.0"), ('note', 'Game_Porting_Toolkit_3.0.dmg', "Game_Porting_Toolkit_3.0.dmg is Apple's toolkit 3.0"),
                          ('waiting', None, "Game_Porting_Toolkit_3.0.dmg is Apple's toolkit 3.0")], z)
        self.assertEqual((s.m.toolkit(), (s.m.apple/e.GPTK_TEILE[1]).exists()), ((s.m.apple, '4.0b4'), True))

    def test_app_ist_abgestuerzt(self):
        """Dann baut Setup nicht ohne Fenster weiter, und das naechste wartet kurz auf sein Ende, statt sich zu beschweren"""
        kind = ("import os, sys; sys.path[:0] = [%r]; import einrichten as e\n"
                "def tun(a, r, wahl):\n    s = e.Setup(r)\n    with e.allein(s.m):\n        print('ready', flush=True)\n        s.rufe(['/bin/sleep', '50.123'], e.SYSENV, 'probe')\n"
                "e.tun, sys.argv, os.environ['WINMAC_HYBRID_WINDOW'] = tun, ['einrichten.py', 'build', '--json'], '1'\ne.main()" % str(REPO/'tools/einrichten'))
        app = sp.Popen([sys.executable, '-I', '-B', '-c', "import subprocess, sys, time; subprocess.Popen([sys.executable, '-I', '-B', '-c', %r]); time.sleep(60)" % kind],
                       stdout=sp.PIPE, stderr=sp.DEVNULL, text=True)
        self.assertEqual(app.stdout.readline().strip(), 'ready')
        m = e.Mac()
        with self.assertRaisesRegex(e.Abbruch, 'already running'), e.allein(m):
            pass
        app.kill()
        with e.allein(m, 20):
            pass
        app.stdout.close()
        app.wait()
        self.assertEqual(sp.run(['/usr/bin/pgrep', '-f', 'sleep 50.123'], capture_output=True).returncode, 1)

    def test_was_das_fenster_schickt(self):
        """Ein Pfad ist eine ganze Zeile, auch mit Leerzeichen und Anfuehrungszeichen. Ist das Fenster zu, heisst das aufhoeren"""
        lesen, schreiben = os.pipe()
        with open(lesen, encoding='utf-8') as h, mock.patch.object(sys, 'stdin', h):
            r = e.Reden(True, True)
            self.assertIsNone(r.warte(0))
            os.write(schreiben, "/mein Ordner/Bob's.dmg\n".encode())
            self.assertEqual(r.warte(1), Path("/mein Ordner/Bob's.dmg"))
            os.close(schreiben)
            self.assertEqual(r.warte(1), '')
        self.assertEqual([e.Reden(*x).jemand() for x in ((True, True), (True, False), (False, True))], [True, False, False])      # ohne --json zaehlt nur ein Terminal

    def test_abbild(self):
        """Mit echten Abbildern: eins im anderen wie bei Apple, und das aeussere ist schon offen, weil Safari das von selbst tut"""
        bilder, offen = self.heim/'bilder', self.heim/'offen'
        for n in ('innen/redist/lib/external/D3DMetal.framework', 'aussen'):
            (bilder/n).mkdir(parents=True)
        offen.mkdir()
        (bilder/'innen/redist/lib/external/D3DMetal.framework/version').write_text('4.0b4')
        for a, b in (('innen', 'aussen/Evaluation environment 4.0.dmg'), ('aussen', '../Downloads/Game_Porting_Toolkit_4.0.dmg')):
            r = sp.run(['/usr/bin/hdiutil', 'create', '-quiet', '-srcfolder', str(bilder/a), '-volname', 'WinMacTest', '-format', 'UDZO', str(bilder/b)], capture_output=True, text=True)
            if r.returncode:
                self.skipTest('hdiutil: '+r.stderr.strip()[-200:])
        dmg, kopien = self.laden/'Game_Porting_Toolkit_4.0.dmg', []

        def version(s, o=None):
            p = (o or s.apple)/'external/D3DMetal.framework/version'
            return (o or s.apple, p.read_text()) if p.is_file() else (None, '')
        with mock.patch.object(e.Mac, 'toolkit', version), mock.patch.object(e.Setup, 'toolkit_kopie', lambda s, q: kopien.append(version(s.m, q)[1])), redirect_stdout(io.StringIO()):
            for schon in (False, True):
                if schon:
                    self.assertEqual(sp.run(['/usr/bin/hdiutil', 'attach', '-quiet', '-nobrowse', '-readonly', '-mountpoint', str(offen), str(dmg)], capture_output=True).returncode, 0)
                    self.assertEqual(e.offenes_abbild(dmg).resolve(), offen.resolve())
                try:
                    e.Setup(e.Reden(True)).toolkit_dmg(dmg)
                    self.assertEqual(os.path.ismount(offen), schon)                       # was schon offen war, bleibt offen
                finally:
                    if schon:
                        sp.run(['/usr/bin/hdiutil', 'detach', '-quiet', str(offen)], capture_output=True)
        self.assertEqual((kopien, e.offenes_abbild(dmg), list((self.heim/'apple').glob('*'))), (['4.0b4', '4.0b4'], None, []))


class DieFassung(unittest.TestCase):
    """fassung(): der Hybrid und sonst nichts. Misslingt ein Schritt, gibt es keine neue Fassung, und die alte bleibt in Benutzung"""

    def lauf(self, kaputt, vorher=None, fehlt=()):
        """fassung() mit gespieltem Bau; `kaputt` nennt den Schritt, der misslingt, `fehlt` eine Datei, die der Bau vergisst. (Grund, fassung.json, Schritte)"""
        with tempfile.TemporaryDirectory() as t, mock.patch.dict(os.environ, WINMAC_HYBRID_PFADE=str(Path(t).resolve()/'pfade.json')):
            heim, gerufen = Path(t).resolve(), []
            if vorher:
                e.schreib_json(heim/'pfade.json', dict(v=1, fassung='alt'))
                e.schreib_json(heim/'fassungen/alt/fassung.json', vorher)

            def scheitern(schritt):
                gerufen.append(schritt)
                if schritt == kaputt:
                    raise e.Abbruch('no luck with '+schritt)

            def rufe(s, cmd, env, was):
                scheitern(was)
                self.assertEqual(cmd, [e.BAUEN, was])
                for n in {'exe': ['winmac.exe'], 'bruecke-arm': ['bruecke-arm/aarch64-unix/winmac_metal.so', 'bruecke-arm/x86_64-windows/winmac_metal.dll']}[was]:
                    (Path(env['AUS'])/n).parent.mkdir(parents=True, exist_ok=True)
                    if n not in fehlt:
                        (Path(env['AUS'])/n).write_text('')
            with mock.patch.multiple(e.Setup, rufe=rufe, wine=lambda s: scheitern('wine') or heim/'wine-arm/w1', profil=lambda s, w: w), \
                    mock.patch.object(wine_bau, 'antwortet', lambda w, p, h, exe, b: gerufen.append('test') or ('silence' if kaputt == 'test' or b.name != 'bruecke-arm' else '')), \
                    mock.patch.object(e.Mac, 'toolkit', lambda s, o=None: (None, '')), mock.patch.object(e.Mac, 'wine_aus', lambda s: 'own'), \
                    mock.patch.object(e, 'shader_schluessel', lambda *a: 'x'), mock.patch.object(e, 'baum_kennung', lambda: 'neu'), redirect_stdout(io.StringIO()) as aus:
                s, grund = e.Setup(e.Reden(True)), ''
                s.online = {}
                try:
                    s.fassung()
                except e.Abbruch as err:
                    grund = str(err)
            self.assertNotIn('Classic', aus.getvalue())
            if vorher:
                self.assertEqual((e.lies_json(heim/'pfade.json'), e.lies_json(heim/'fassungen/alt/fassung.json')), (dict(v=1, fassung='alt'), vorher))
            f = heim/'fassungen/neu/fassung.json'
            self.assertEqual(sorted(p.name for p in f.parent.glob('*')), [] if grund else ['bruecke-arm', 'fassung.json', 'winmac.exe'])
            return grund, e.lies_json(f), gerufen

    def test_nur_der_hybrid(self):
        grund, f, gerufen = self.lauf(None)
        self.assertEqual((grund, gerufen), ('', ['wine', 'exe', 'bruecke-arm', 'test']))
        self.assertEqual({k: f[k] for k in ('klassisch', 'hybrid', 'wine', 'wine_aus')}, dict(klassisch=False, hybrid=True, wine=dict(hybrid='w1'), wine_aus='own'))      # klassisch: fuer Werkzeuge von frueher
        self.assertEqual(f['update'], json.loads((e.REPO/'tools/update/changes.json').read_text())['updates'][0]['id'])      # der Starter vergleicht es mit seinem
        with tempfile.TemporaryDirectory() as t, mock.patch.object(e, 'REPO', Path(t)):
            self.assertEqual(e.baum_update(), '')

    def test_etwas_klappt_nicht(self):
        for vorher in (None, dict(klassisch=True, hybrid=False), dict(klassisch=True, hybrid=True), dict(klassisch=False, hybrid=True)):
            for kaputt in ('wine', 'exe', 'bruecke-arm', 'test'):
                grund, f, gerufen = self.lauf(kaputt, vorher)
                self.assertIn('silence' if kaputt == 'test' else 'no luck with '+kaputt, grund)
                self.assertEqual((f, gerufen[-1]), (None, kaputt))      # danach geht nichts mehr weiter
            for n in ('bruecke-arm/aarch64-unix/winmac_metal.so', 'bruecke-arm/x86_64-windows/winmac_metal.dll'):
                self.assertEqual(self.lauf(None, vorher, (n,))[0], 'The graphics bridge for Hybrid is incomplete.')


class Arm64ec(Ausgedacht):
    shader_key = '0123456789abcdef'
    chpe = 'CHPEMetadata [\n CodeMap [\n 0x1000 - 0x2000 ARM64EC\n 0x2000 - 0x3000 X64\n ]\n]'

    def setUp(self):
        super().setUp()
        self.heim = e.heim()
        self.target = self.heim/'target'
        self.sdk = self.heim/'sdk'
        self.rust = self.heim/'rust'
        self.wine = self.heim/'wine-arm/w1'
        self.prefix = self.heim/'prefix/hybrid-w1'
        self.s = e.Setup(mock.Mock())
        self.s.r.gefragt.return_value = True
        self.s.m = mock.Mock()
        self.s.m.pfade = {'fassung': 'alt'}
        self.s.m.brew.return_value = None
        self.s.m.wine_da.return_value = self.wine
        self.s.m.wine_aus.return_value = 'own'
        self.s.wine = mock.Mock(return_value=self.wine)
        self.s.profil = mock.Mock(return_value=self.prefix)
        self.s.fsr4 = mock.Mock(return_value=None)
        self.s.eigene_summe = mock.Mock(return_value=None)
        self.s.toolkit_suchen = mock.Mock(return_value=True)
        self.s.fertig = mock.Mock(return_value=None)
        self.s.strahlen_lage = mock.Mock(return_value=None)
        self.s.klein_lage = mock.Mock(return_value={})
        self.s.fragen = mock.Mock(return_value=(None, {}))
        self.s.online = {}
        self.s.plan = mock.Mock(return_value=[])
        self.s.kisten_da = mock.Mock(return_value=True)
        self.s.umgebung = mock.Mock(side_effect=lambda **kw: dict(PATH='/bin', **kw))
        self.s.rufe = mock.Mock(side_effect=self.artifact)
        for name in ('haken', 'voraussetzungen', 'merke_wahl', 'privates', 'fsr4_suchen', 'werkzeuge', 'original', 'fsr4_messen'):
            setattr(self.s, name, mock.Mock())
        e.schreib_json(self.heim/'pfade.json', self.s.m.pfade)
        self.alt = self.heim/'fassungen/alt/winmac.exe'
        self.alt.parent.mkdir(parents=True)
        self.alt.write_text('working Hybrid')
        self.neu = self.heim/'fassungen/neu'
        for name in ('clang', 'arm64ec-w64-mingw32-clang', 'lld-link', 'llvm-readobj'):
            datei = self.target/'llvm-mingw/bin'/name
            datei.parent.mkdir(parents=True, exist_ok=True)
            datei.touch()
            datei.chmod(0o700)
        for name in ('crt/lib/arm64ec/msvcrt.lib', 'sdk/lib/ucrt/arm64/ucrt.lib', 'sdk/lib/um/arm64/kernel32.lib'):
            datei = self.sdk/name
            datei.parent.mkdir(parents=True, exist_ok=True)
            datei.touch()
        for arch in (e.ZIEL, e.ARM64EC):
            datei = self.target/arch/'release/build/winmac-shader-test/output'
            datei.parent.mkdir(parents=True)
            datei.write_text('WINMAC_SHADER_SOURCE_HASH='+self.shader_key)
        self.s.ziel = self.target
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(mock.patch.dict(os.environ, WINMAC_ARM64EC_TARGET_DIR=str(self.target),
                                            WINMAC_ARM64EC_SDK=str(self.sdk), WINMAC_LLVM_MINGW=str(self.target/'llvm-mingw')))
        stack.enter_context(mock.patch.object(e, 'rust_ordner', side_effect=lambda: self.rust))
        stack.enter_context(mock.patch.object(e, 'baum_kennung', return_value='neu'))
        self.readobj = stack.enter_context(mock.patch.object(e, 'lauf', return_value=sp.CompletedProcess([], 0, self.chpe, '')))
        self.smoke = stack.enter_context(mock.patch.object(wine_bau, 'antwortet', return_value=''))

    def artifact(self, cmd, env, was):
        if was == 'rust-arm64ec':
            return
        dateien = {'exe': ['winmac.exe'], 'exe-arm64ec': [e.ARM64EC_EXE],
                   'bruecke-arm': ['bruecke-arm/aarch64-unix/winmac_metal.so', 'bruecke-arm/x86_64-windows/winmac_metal.dll']}
        for name in dateien[was]:
            datei = Path(env['AUS'])/name
            datei.parent.mkdir(parents=True, exist_ok=True)
            datei.write_text(self.shader_key)

    def rust_targets(self, *targets):
        for arch in targets:
            (self.rust/'lib/rustlib'/arch).mkdir(parents=True, exist_ok=True)

    def test_only_missing_targets_need_consent_and_use_the_pinned_toolchain(self):
        arm, x64 = 'arm64ec-pc-windows-msvc', 'x86_64-pc-windows-msvc'
        for i, (installed, missing) in enumerate((((), (arm, x64)), ((arm,), (x64,)), ((x64,), (arm,)), ((arm, x64), ()))):
            with self.subTest(installed=installed):
                self.rust = self.heim/('rust%d' % i)
                self.rust_targets(*installed)
                ordner = self.heim/('version%d' % i)
                ordner.mkdir()
                self.s.r.gefragt.reset_mock()
                self.s.rufe.reset_mock()
                self.s.arm64ec_bauen(ordner, self.wine, self.shader_key)
                self.assertTrue((ordner/e.ARM64EC_EXE).is_file())
                if missing:
                    self.s.r.gefragt.assert_called_once()
                    self.assertEqual([p['was'] for p in self.s.r.gefragt.call_args.kwargs['posten']],
                                     ['Rust target '+arch for arch in missing])
                    cmd, _, was = self.s.rufe.call_args_list[0].args
                    self.assertEqual((Path(cmd[0]).name, cmd[1:], was),
                                     ('rustup', ['target', 'add', '--toolchain', e.rust_version(), *missing], 'rust-arm64ec'))
                else:
                    self.s.r.gefragt.assert_not_called()
                self.assertEqual([call.args[2] for call in self.s.rufe.call_args_list],
                                 ['rust-arm64ec', 'exe-arm64ec'] if missing else ['exe-arm64ec'])

    def test_ordinary_hybrid_does_not_require_the_extra_targets(self):
        self.assertEqual(self.s.bauen(), 'neu')
        self.s.r.gefragt.assert_not_called()
        self.s.kisten_da.assert_not_called()
        self.assertEqual([call.args[2] for call in self.s.rufe.call_args_list], ['exe', 'bruecke-arm'])
        self.assertFalse((self.neu/e.ARM64EC_EXE).exists())

    def test_declining_optional_downloads_in_fresh_setup_asks_once(self):
        self.s.merke(arm64ec=True)
        self.s.r.gefragt.return_value = False
        self.assertEqual(self.s.bauen(), 'neu')
        self.s.r.gefragt.assert_called_once()
        self.s.r.sag.assert_any_call('you', mock.ANY, id='arm64ec')
        self.assertEqual([call.args[2] for call in self.s.rufe.call_args_list], ['exe', 'bruecke-arm'])
        self.assertTrue(e.fassung_ganz(self.neu))
        self.assertFalse((self.neu/e.ARM64EC_EXE).exists())

    def test_declining_explicit_downloads_leaves_the_active_version(self):
        self.s.wahl['arm64ec'] = True
        self.s.r.gefragt.return_value = False
        with self.assertRaises(e.DuBistDran):
            self.s.bauen()
        self.s.r.gefragt.assert_called_once()
        self.assertFalse(self.neu.exists())
        self.assertEqual(self.alt.read_text(), 'working Hybrid')
        self.assertEqual(e.lies_json(self.heim/'pfade.json')['fassung'], 'alt')

    def test_successful_fresh_setup_validates_and_builds_once(self):
        self.s.wahl['arm64ec'] = True
        self.assertEqual(self.s.bauen(), 'neu')
        self.s.r.gefragt.assert_called_once()
        self.readobj.assert_called_once()
        self.assertEqual([call.args[3].name for call in self.smoke.call_args_list], ['winmac.exe', e.ARM64EC_EXE])
        self.assertTrue((self.neu/e.ARM64EC_EXE).is_file())
        self.assertTrue(e.lies_json(self.heim/'einrichten.json')['arm64ec'])

    def test_explicit_gpu_failure_does_not_publish_a_fresh_version(self):
        self.rust_targets(e.ARM64EC, 'x86_64-pc-windows-msvc')
        self.s.wahl['arm64ec'] = True
        self.smoke.side_effect = ['', 'GPU failed']
        with self.assertRaisesRegex(e.Abbruch, 'GPU failed'):
            self.s.bauen()
        self.assertFalse(self.neu.exists())
        self.assertEqual(e.lies_json(self.heim/'pfade.json')['fassung'], 'alt')
        self.assertFalse(e.lies_json(self.heim/'einrichten.json').get('arm64ec', False))
        self.assertEqual(self.smoke.call_count, 2)

    def test_existing_executable_is_revalidated_without_build_dependencies(self):
        self.neu.mkdir(parents=True)
        exe = self.neu/e.ARM64EC_EXE
        exe.write_text(self.shader_key)
        self.s.arm64ec_bauen(self.neu, self.wine, self.shader_key)
        self.s.r.gefragt.assert_not_called()
        self.s.rufe.assert_not_called()
        self.s.kisten_da.assert_not_called()
        self.readobj.assert_called_once_with(self.target/'llvm-mingw/bin/llvm-readobj', '--file-headers', '--coff-load-config', exe)
        self.smoke.assert_called_once_with(self.wine, self.prefix, self.heim, exe, self.neu/'bruecke-arm')
        self.assertEqual(exe.read_text(), self.shader_key)

    def test_existing_invalid_executable_is_taken_out_of_use(self):
        for check in ('architecture', 'shader key', 'GPU'):
            with self.subTest(check=check):
                ordner = self.heim/check
                ordner.mkdir()
                exe = ordner/e.ARM64EC_EXE
                content = 'wrong key' if check == 'shader key' else self.shader_key
                exe.write_text(content)
                self.readobj.return_value.stdout = '' if check == 'architecture' else self.chpe
                self.smoke.return_value = 'GPU failed'
                self.smoke.reset_mock()
                reason = 'CHPE code map' if check == 'architecture' else 'different shader keys' if check == 'shader key' else 'GPU failed'
                with self.assertRaisesRegex(e.Abbruch, reason):
                    self.s.arm64ec_bauen(ordner, self.wine, self.shader_key)
                self.assertFalse(exe.exists())
                self.assertEqual(exe.with_suffix('.exe.invalid').read_text(), content)
                self.assertEqual(self.smoke.call_count, int(check == 'GPU'))
        self.s.r.gefragt.assert_not_called()
        self.s.rufe.assert_not_called()

    def test_cancelling_revalidation_preserves_the_existing_executable(self):
        self.neu.mkdir(parents=True)
        exe = self.neu/e.ARM64EC_EXE
        exe.write_text(self.shader_key)
        self.smoke.side_effect = KeyboardInterrupt
        with self.assertRaises(KeyboardInterrupt):
            self.s.arm64ec_versuch(lambda: self.s.arm64ec_bauen(self.neu, self.wine, self.shader_key))
        self.assertTrue(exe.is_file())
        self.s.rufe.assert_not_called()


class Startprogramm(unittest.TestCase):
    """lader.py: nur die sechs Dateien, nur geprueft, nie etwas anderes"""

    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.t = Path(t.name).resolve()
        self.app = {n: os.urandom(3000)+n.encode() for n in lader.DATEIEN}
        self.zeichen = dict(verify=0, team=lader.TEAM, recht=lader.BERECHTIGUNG)
        for m in (mock.patch.dict(lader.DATEIEN, {n: (len(x), e.hashlib.sha256(x).hexdigest()) for n, x in self.app.items()}), mock.patch.object(lader.time, 'sleep', lambda s: None),
                  mock.patch.object(lader, 'codesign', lambda *w: sp.CompletedProcess(w, self.zeichen['verify'] if w[0] == '--verify' else 0, self.zeichen['recht'], 'TeamIdentifier=%s' % self.zeichen['team']))):
            m.start()
            self.addCleanup(m.stop)

    def archiv(self, art=8, **anders):                                # 8: Deflate, wie das veroeffentlichte
        import zipfile
        with zipfile.ZipFile(self.t/'a.zip', 'w', art) as z:
            for i in range(40):
                z.writestr('MetalSharp-Wine.app/Contents/anderes/%d.bin' % i, os.urandom(100000))
            for n, x in dict(self.app, **{'Contents/MacOS/._wine': b'finder'}, **anders).items():
                z.writestr(lader.INNEN+n, x)
        return (self.t/'a.zip').read_bytes()

    def netz(self, inhalt, stoerung=()):
        """Ein Server, der Teile liefert und weiterleitet. `stoerung`: was er bei den naechsten Anfragen stattdessen tut"""
        import http.server
        import threading
        stoerung, gefragt = list(stoerung), []

        class Server(http.server.BaseHTTPRequestHandler):
            protocol_version = 'HTTP/1.0'

            def log_message(self, *a):
                pass

            def do_HEAD(self):
                self.do_GET()

            def do_GET(self):
                if self.path == '/weiter':
                    self.send_response(302)
                    self.send_header('Location', '/datei')
                    return self.end_headers()
                was = stoerung.pop(0) if stoerung else ''
                r = re.fullmatch(r'bytes=(\d+)-(\d+)', self.headers.get('Range') or '')
                if was == 'fehler':
                    return self.send_error(503)
                if was == 'unsinn':
                    return self.wfile.write(b'kein HTTP\r\n\r\n')
                a, b = (int(r[1]), int(r[2])+1) if r and was != 'ganz' else (0, len(inhalt))
                self.send_response(206 if r and was != 'ganz' else 200)
                self.send_header('Content-Length', str(b-a))
                self.end_headers()
                if self.command == 'GET':
                    gefragt.append(b-a)
                    self.wfile.write(inhalt[a:b][:10 if was == 'abgerissen' else None])
        s = http.server.HTTPServer(('127.0.0.1', 0), Server)
        s.handle_error = lambda *a: None                                                          # wer mitten im Satz auflegt, ist hier kein Fehler
        threading.Thread(target=s.serve_forever, daemon=True).start()
        self.addCleanup(lambda: (s.shutdown(), s.server_close()))
        return lader.Fern('http://127.0.0.1:%d/weiter' % s.server_port), gefragt

    def test_nur_die_teile(self):
        x = self.archiv()
        f, gefragt = self.netz(x, ['', 'abgerissen', 'fehler'])
        n = lader.holen(self.t/'neu/wine.app', f)
        self.assertEqual((n, lader.pruefen(self.t/'neu/wine.app')), (f.geladen, ''))
        self.assertLess(n, len(x)/4)                                                              # von rund 4 MB nur ein Stueck
        self.assertEqual({p.relative_to(self.t/'neu/wine.app').as_posix(): p.read_bytes() for p in (self.t/'neu/wine.app').rglob('*') if p.is_file()}, self.app)
        self.assertTrue(os.access(self.t/'neu/wine.app'/lader.PROGRAMM, os.X_OK))
        self.assertEqual([p.name for p in (self.t/'neu').iterdir()], ['wine.app'])

    def test_stoerungen(self):
        x = self.archiv()
        for stoerung, grund in ((['']+['fehler']*9, 'could not be loaded'), (['']+['unsinn']*9, 'could not be loaded'), (['']+['abgerissen']*9, 'cut off'), (['', 'ganz'], 'single parts')):
            with self.assertRaisesRegex(lader.Fehler, grund):
                lader.holen(self.t/'neu/wine.app', self.netz(x, stoerung)[0])
        self.assertFalse(any((self.t/'neu').glob('*')))

    def test_etwas_anderes_wird_nie_genommen(self):
        gut, ort = self.archiv(), self.t/'neu/wine.app'
        faelle = [({lader.PROGRAMM: self.app[lader.PROGRAMM][:-1]+b'!'}, {}, 'wrong checksum'), ({lader.PROGRAMM: b'kurz'}, {}, 'other files'), ({'Contents/mehr': b'x'}, {}, 'other files'),
                  ({}, dict(verify=1), 'signature'), ({}, dict(team='ANDERE'), 'somebody else'), ({}, dict(recht=''), 'permission')]
        for anders, zeichen, grund in faelle:
            with mock.patch.dict(self.zeichen, zeichen), self.assertRaisesRegex(lader.Fehler, grund):
                lader.holen(ort, io.BytesIO(self.archiv(**anders)))
            self.assertFalse(ort.exists() or any(ort.parent.glob('*')), grund)
        mitte = gut.index(self.app['Contents/Resources/Assets.car'][:40])                          # Zufall laesst sich nicht packen, er steht dort wie er ist
        kaputt = [gut[:-3000], b'<html>'*900, gut[:mitte-3]+b'\xff'*3+gut[mitte:]]                  # abgerissen, etwas anderes, ein zerstoerter Datenstrom
        for flagge, wert in ((8, 1), (10, 99)):                                                    # im Verzeichnis: verschluesselt, unbekannt gepackt
            x = bytearray(gut)
            for stelle in [i.start() for i in re.finditer(re.escape(b'PK\x01\x02'), gut)]:
                x[stelle+flagge] = wert
            for stelle in [i.start() for i in re.finditer(re.escape(b'PK\x03\x04'), gut)]:
                x[stelle+flagge-2] = wert
            kaputt.append(bytes(x))
        name = (lader.INNEN+'Contents/Resources/Assets.car').encode()
        for art in (12, 14):                                                                       # bzip2 und LZMA melden Schaeden auf ihre eigene Art
            x = self.archiv(art)
            ab = x.index(name)+len(name)
            kaputt += [x[:ab+n]+bytes(b ^ 255 for b in x[ab+n:ab+n+8])+x[ab+n+8:] for n in (0, 4, 9, 40)]
        for x in kaputt:
            with self.assertRaisesRegex(lader.Fehler, 'could not be read'):
                lader.holen(ort, io.BytesIO(x))
            self.assertFalse(ort.exists() or any(ort.parent.glob('*')))
        self.assertTrue(all(b and re.fullmatch('[0-9a-f]{64}', s) for b, s in lader.DATEIEN.values()))

    def test_verweise(self):
        f = io.BytesIO(self.archiv())
        f.geladen = 0
        lader.holen(self.t/'wine.app', f)
        (self.t/'wine.app'/lader.PROGRAMM).chmod(0o644)
        self.assertIn('may not be started', lader.pruefen(self.t/'wine.app'))
        (self.t/'wine.app/Contents/Info.plist').rename(self.t/'plist')
        (self.t/'wine.app/Contents/Info.plist').symlink_to(self.t/'plist')
        self.assertIn('other files', lader.pruefen(self.t/'wine.app'))
        (self.t/'verweis.app').symlink_to(self.t/'wine.app')
        self.assertIsNone(lader.finden(self.t/'verweis.app', self.t/'gibt es nicht'))


class Bruecke(unittest.TestCase):
    """Eigene Teile fuer die Bruecken kommen nur in eine Abschrift. Passen sie nicht mehr, wird ohne sie gebaut."""

    def test_eigene_teile(self):
        text = ('#!/bin/sh\nset -eu\nh=$(dirname "$0")\n[ -f "$h/fsr4/x" ] && [ -f "$h/../metal/bridge/y.h" ] && [ -f "$h/dualsense.m" ] && [ -f "$h/redstone/engine.sh" ]\n'
                'echo eins > "$1/text"\n[ -z "${KAPUTT:-}" ]\n')
        with tempfile.TemporaryDirectory() as t:
            t = Path(t).resolve()
            for n, x in {'tools/macos/fsr4/x': '', 'tools/macos/redstone/engine.sh': '', 'tools/metal/bridge/y.h': '', 'tools/macos/dualsense.m': '', 'tools/macos/metal-bridge.sh': text,
                         'tools/bauen.sh': (REPO/'tools/bauen.sh').read_text(), 'brew/bin/x86_64-w64-mingw32-gcc': ''}.items():
                (t/n).parent.mkdir(parents=True, exist_ok=True)
                (t/n).write_text(x)
            (t/'brew/bin/x86_64-w64-mingw32-gcc').chmod(0o755)
            stand = lambda: {str(p): p.read_bytes() for p in (t/'tools').rglob('*') if p.is_file()}
            vorher = stand()
            for alt, soll, kaputt in ((None, 'eins', ''), (text, 'zwei', ''), (text.replace('$1/text', '$1/anders').replace('set', 'sat'), 'eins', ''), (text, None, '1')):
                e.shutil.rmtree(t/'aus', ignore_errors=True)
                env = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', HOMEBREW_PREFIX=str(t/'brew'), AUS=str(t/'aus'), KAPUTT=kaputt)
                if alt:
                    zeilen = difflib.unified_diff(alt.splitlines(True), alt.replace('eins', 'zwei').splitlines(True), 'a/tools/macos/metal-bridge.sh', 'b/tools/macos/metal-bridge.sh')
                    (t/'eigene.gz').write_bytes(gzip.compress(''.join(zeilen).encode()))
                    env['WINMAC_BRIDGE_PATCH'] = str(t/'eigene.gz')
                r = sp.run(['/bin/sh', str(t/'tools/bauen.sh'), 'bruecke'], env=env, capture_output=True, text=True, stdin=sp.DEVNULL)
                self.assertEqual(r.returncode, 0 if soll else 1, r.stderr)
                self.assertEqual((t/'aus/bruecke/text').read_text().strip() if soll else None, soll, r.stdout)
                self.assertEqual('do not fit' in r.stdout, bool(alt) and soll == 'eins', r.stdout)
                self.assertEqual([p.name for p in (t/'aus').iterdir()], ['bruecke'] if soll else [])           # keine Reste
                if soll:                                                                                       # was der Starter danach liest, mit der Summe des Zusatzes
                    self.assertEqual((e.eigene_teile(t/'aus/bruecke'), (t/'aus/bruecke/own-parts.txt').exists()), ({'zwei': 'built in', 'eins': 'do not fit'}[soll] if alt else '', bool(alt)))
                    self.assertTrue(not alt or (t/'aus/bruecke/own-parts.txt').read_text().split()[-1] == e.summe(t/'eigene.gz'))
            self.assertEqual(stand(), vorher)

    def test_setup_sagt_es(self):
        """Passen die eigenen Programme nicht mehr, steht es nicht nur im Protokoll: Setup sagt es, und die Fassung wird trotzdem fertig."""
        def rufe(s, cmd, env, was):
            if cmd[1] == 'exe':
                (env['AUS']/'winmac.exe').write_bytes(b'x')
                return
            for n, x in (('aarch64-unix/winmac_metal.so', ''), ('x86_64-windows/winmac_metal.dll', ''), ('own-parts.txt', wort+'\nsumme\n')):
                (env['AUS']/cmd[1]/n).parent.mkdir(parents=True, exist_ok=True)
                (env['AUS']/cmd[1]/n).write_text(x)
        for wort, gesagt in (('built in', False), ('do not fit', True)):
            with tempfile.TemporaryDirectory() as t, mock.patch.dict(os.environ, WINMAC_HYBRID_PFADE=str(Path(t).resolve()/'pfade.json')):
                zusatz = Path(t)/'nur-lokal/nativ/bridge.patch.gz'
                zusatz.parent.mkdir(parents=True)
                zusatz.write_bytes(b'x')
                with mock.patch.multiple(e.Setup, rufe=rufe, wine=lambda s: Path(t)/'w', profil=lambda s, w: None, umgebung=lambda s, **mehr: mehr, fsr4=lambda s: None), \
                        mock.patch.multiple(e, baum_kennung=lambda: 'k', shader_schluessel=lambda *a: ''), mock.patch.object(wine_bau, 'antwortet', lambda *a: ''), \
                        redirect_stdout(io.StringIO()) as aus:
                    s = e.Setup(e.Reden(True))
                    s.online = {}
                    self.assertEqual(s.fassung(), 'k')
                saetze = [json.loads(z) for z in aus.getvalue().splitlines()]
                self.assertEqual([z['art'] for z in saetze if z.get('id') == 'own-parts'], ['you'] if gesagt else [])
                self.assertTrue((Path(t).resolve()/'fassungen/k/fassung.json').is_file())


class Haken(unittest.TestCase):
    """Ein privater Ordner, der in den Klon geraten ist, laesst sich weder einchecken noch hochladen. Alles auf diesem Mac, mit einem nackten Repo als Gegenstelle."""
    PRIVAT = {'titel.toml': b'a = 1\n', 'ersatz/x.compute.dxil': b'DXBC', 'ersatz/x.compute.views': b'1 2 3\n', 'nativ/bridge.patch.gz': gzip.compress(b'x'), 'mein.hlsl': b'float4 main() { return 1; }'}

    def setUp(self):
        if not (REPO/'.git').exists():
            self.skipTest('not a Git checkout')
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.t = Path(t.name).resolve()
        self.heim, self.klon, self.fern = self.t/'heim', self.t/'klon', self.t/'fern.git'
        self.heim.mkdir()
        self.env = dict(PATH='/usr/bin:/bin', HOME=str(self.heim), GIT_CONFIG_NOSYSTEM='1')
        for m in (mock.patch.object(e, 'REPO', self.klon), mock.patch.dict(os.environ, HOME=str(self.heim), WINMAC_HYBRID_PFADE=str(self.t/'zustand/pfade.json'))):
            m.start()
            self.addCleanup(m.stop)

    def git(self, *worte, ort=None, ok=True):
        r = sp.run(['/usr/bin/git', '-c', 'user.name=WinMac-Hybrid', '-c', 'user.email=winmac-hybrid@localhost', '-c', 'commit.gpgsign=false', '-c', 'maintenance.auto=false', '-C', str(ort or self.klon), *worte],
                   env=self.env, capture_output=True, text=True, stdin=sp.DEVNULL)
        self.assertEqual(r.returncode == 0, ok, (worte, r.stdout, r.stderr))
        return (r.stdout if ok else r.stdout+r.stderr).strip()

    def haken(self):
        """Was Setup dazu sagt"""
        aus = io.StringIO()
        with redirect_stdout(aus):
            e.Setup(e.Reden(True)).haken()
        return [json.loads(z)['text'] for z in aus.getvalue().splitlines()]

    def test_nur_hier_und_nur_wo_nichts_steht(self):
        self.git('init', '--quiet', str(self.klon), ort=self.t)
        wert = lambda *wo: self.git('config', *wo, '--default', '-', '--get', 'core.hooksPath')
        self.assertIn('checks every commit', self.haken()[0])
        self.assertEqual((wert('--local'), self.haken(), (self.heim/'.gitconfig').exists()), ('.githooks', [], False))
        for vorher in (lambda: self.git('config', 'core.hooksPath', 'meine'), lambda: (self.heim/'.gitconfig').write_text('[core]\nhooksPath = /meine\n'),
                       lambda: (self.klon/'.git/hooks/pre-commit').write_text('#!/bin/sh\n')):
            self.git('config', '--unset', 'core.hooksPath')
            vorher()
            alt = wert('--local')
            self.assertIn('hooks of your own', self.haken()[0])
            self.assertEqual(wert('--local'), alt)
            (self.heim/'.gitconfig').unlink(missing_ok=True)
            self.git('config', 'core.hooksPath', 'x')
        with mock.patch.object(e, 'REPO', self.heim):                                                      # kein Klon: nichts zu tun
            self.assertEqual(self.haken(), [])

    def test_ein_fremder_git_ordner_bleibt_wie_er_ist(self):
        """Eine Kopie ohne eigenes Git (ZIP) mitten in einem Git-Ordner des Menschen. Auch ein halb kopiertes .git macht daraus keinen Klon."""
        fremd, kopie = self.t/'projekte', self.t/'projekte/WinMac-Hybrid-main'
        self.git('init', '--quiet', str(fremd), ort=self.t)
        (kopie/'.githooks').mkdir(parents=True)
        einstellung = lambda: (fremd/'.git/config').read_bytes()
        vorher = einstellung()
        with mock.patch.object(e, 'REPO', kopie):
            self.assertEqual((self.haken(), einstellung() == vorher), ([], True))
            (kopie/'.git').mkdir()
            self.assertEqual((self.haken(), einstellung() == vorher), ([], True))
            (kopie/'.git').rmdir()
            self.git('init', '--quiet', str(kopie), ort=self.t)                                            # ein echter Klon an derselben Stelle: nur er
            self.assertEqual((len(self.haken()), self.git('config', '--local', '--get', 'core.hooksPath', ort=kopie), einstellung() == vorher), (1, '.githooks', True))

    def test_auch_im_arbeitsbaum_eines_updates(self):
        """Ein Update ruft Setup aus einem Arbeitsbaum neben dem Klon. Der gehoert dazu, die Einstellung gilt also fuer den Klon."""
        self.git('init', '--quiet', str(self.klon), ort=self.t)
        self.git('commit', '--quiet', '--allow-empty', '-m', 'x')
        self.git('worktree', 'add', '--quiet', '--detach', str(self.t/'baum'))
        with mock.patch.object(e, 'REPO', self.t/'baum'):
            self.assertIn('checks every commit', self.haken()[0])
        self.assertEqual(self.git('config', '--local', '--get', 'core.hooksPath'), '.githooks')

    def test_privates_bleibt_hier(self):
        self.git('clone', '--quiet', '--bare', '--no-local', REPO.as_uri(), str(self.fern), ort=self.t)
        self.git('clone', '--quiet', self.fern.as_uri(), str(self.klon), ort=self.t)
        for n in ('.gitignore', '.githooks/pre-commit', '.githooks/pre-push', 'tools/sauber.py', 'tools/sauber.json'):      # der Stand, der hier geprueft wird
            e.shutil.copy(REPO/n, self.klon/n)
        self.haken()

        def lege(ordner):
            for n, x in self.PRIVAT.items():
                (self.klon/ordner/n).parent.mkdir(parents=True, exist_ok=True)
                (self.klon/ordner/n).write_bytes(x)
        kopf, fern = lambda: self.git('rev-parse', 'HEAD'), lambda: self.git('for-each-ref', ort=self.fern)
        self.git('add', '-A')
        if self.git('status', '--porcelain'):
            self.git('commit', '--quiet', '-m', 'The state under test')
        (self.klon/'docs/macos.md').write_text((self.klon/'docs/macos.md').read_text()+'\nOne more sentence.\n')
        self.git('commit', '--quiet', '-a', '-m', 'Something harmless goes through')
        self.git('push', '--quiet', 'origin', 'HEAD:refs/heads/probe')                                     # ein neuer Zweig: Hier kann main ein ganz anderer Stand sein
        da, oben = kopf(), fern()
        self.assertIn(da, oben)
        for ordner in ('nur-lokal', 'nur-lokal 2', 'tools/nur-lokal'):                                     # Git sieht ihn gar nicht erst
            lege(ordner)
            self.git('add', '-A')
            self.assertEqual(self.git('status', '--porcelain'), '', ordner)
        lege('mein Ordner')                                                                                # unter anderem Namen, und mit Gewalt
        for worte in (('mein Ordner',), ('-f', 'nur-lokal')):
            self.git('add', *worte)
            self.assertIn('NOT clean', self.git('commit', '-m', 'private', ok=False), worte)
            self.assertEqual(kopf(), da)
        self.git('reset', '--quiet')
        kennung = e.hashlib.sha256(b'made up').hexdigest()[:16]                                               # so heisst ein Programm; dieses gibt es nicht
        daten, macos = korrekturen.schreiben([(kennung, 64, 1, [(8, 16, [7])], None)]), self.klon/'docs/macos.md'
        for n, x in (('korrekturen.txt', daten), ('docs/notes.txt', daten), ('docs/macos.md', macos.read_text()+daten), ('water.rs', '// made up\n'),
                     ('crates/winmac-shader/src/emit/other.rs', '// %s: made up\n' % kennung)):            # die Korrekturen: weder als Datei noch in einer anderen
            with self.subTest(n=n):
                p = self.klon/n
                vorher = p.read_text() if p.is_file() else None
                p.write_text(x)
                self.assertEqual(p.name in self.git('status', '--porcelain'), p.name not in ('korrekturen.txt', 'water.rs'))
                if p.name != 'water.rs':                                                                   # nur ihr Name sagt es: Git sieht sie nicht, mehr braucht es nicht
                    self.git('add', '-f', n)
                    self.assertIn('NOT clean', self.git('commit', '-m', 'fixes', ok=False))
                    self.git('reset', '--quiet')
                p.unlink() if vorher is None else p.write_text(vorher)
        self.git('add', '-f', 'nur-lokal')
        self.git('commit', '--quiet', '--no-verify', '-m', 'private')
        self.assertIn('NOT clean', self.git('push', 'origin', 'HEAD:refs/heads/other', ok=False))
        self.assertEqual((fern(), kopf() == da), (oben, False))


class Strahlen(Ausgedacht):
    """Die Raytracing-Programme des Originals: eine Frage, eine Pruefsumme fuer den ganzen Ordner, hier gebaut. Eigenes bleibt unangetastet."""
    A, B, strahlen_da, ergebnis = 'a'*16+'.compute', 'b'*16+'.compute', False, ''
    STRAHL = '#include "../view_heap_layout.hlsli"\n// a line about q.TraceRayInline(s, f, m, r);\nRayDesc r = { o, 0.0f, d, t };\nq.TraceRayInline(s, A | B, m, r);\n'      # ausgedacht
    # Ebenso ausgedacht: eine Schleife ueber die moeglichen Treffer eines Strahls, die bei %s aufgibt, eine, in der die Bahnen reihum fertig werden, und eine, die selbst zaehlt
    TREFFER = 'while (q.Proceed())\n{\n    if (%s)\n    {\n        q.Abort();\n        capped = 1u;\n        break;\n    }\n    n += 1u;\n}\n'
    REIHUM = '    do\n    {\n        if (open)\n        {\n            open = turn();\n        }\n    } while (WaveActiveAnyTrue(open));\n'
    LEER = 'RayQuery<%s> q;\nwhile (q.Proceed())\n{\n}\n'                                                   # mit den Merkern der Abfrage: Legt sie nichts vor, endet das von selbst
    ZAEHLT = 'for (;;)\n{\n    uint k = j + 1u;\n    if (done() || k >= 4096u)\n    {\n        break;\n    }\n    j = k;\n}\n'

    def setUp(self):
        super().setUp()
        self.heim = Path(os.environ['WINMAC_HYBRID_PFADE']).parent
        self.q = self.heim/'quelle/shaders/replace'
        (self.q/'rt').mkdir(parents=True)
        for n, x in {self.A+'.hlsl': 'x', 'rt/%s.hlsl' % self.B: self.STRAHL, 'rt/%s.views' % self.B: 'v', 'view_heap_layout.hlsli': '#ifndef A\n#define A\n#endif\n', 'README.md': 'r'}.items():
            (self.q/n).write_text(x)
        for n, x in dict(BAUM=ersatz.git_summe(self.q), PROGRAMME=2).items():
            m = mock.patch.object(ersatz, n, x)
            m.start()
            self.addCleanup(m.stop)
        m = mock.patch.object(strahlen, 'STELLEN', {})                                                     # der ausgedachte Quelltext hat keine Schleife
        m.start()
        self.addCleanup(m.stop)

    def test_git_summe(self):
        git = lambda *w: sp.run(['/usr/bin/git', '-C', str(self.q), *w], capture_output=True, text=True, check=True).stdout.strip()
        git('init', '--quiet')
        git('add', '.')
        soll = git('write-tree')
        e.shutil.rmtree(self.q/'.git')
        self.assertEqual(ersatz.git_summe(self.q), soll)
        self.assertTrue(ersatz.echt(self.q))
        (self.q/'README.md').write_text('anders')
        self.assertFalse(ersatz.echt(self.q))

    def test_holen(self):
        """Nur dieser Ordner kommt an, und nur wenn seine Pruefsumme stimmt"""
        o = self.heim/'quelle'
        git = lambda ordner, *w: sp.run(['/usr/bin/git', '-c', 'user.name=a', '-c', 'user.email=a@a', '-C', str(ordner), *w], capture_output=True, text=True, check=True)
        (o/'anderes.txt').write_text('nicht holen')
        for w in (('init', '--quiet'), ('config', 'uploadpack.allowFilter', 'true'), ('config', 'uploadpack.allowAnySHA1InWant', 'true'), ('add', '.'), ('commit', '--quiet', '-m', 'x'), ('tag', 'v1')):
            git(o, *w)
        ziel = self.heim/'da/original/shaders/replace'
        ersatz.holen(git, o.as_uri(), 'v1', ziel)
        self.assertTrue(ersatz.echt(ziel))
        self.assertEqual([p.name for p in ziel.parent.iterdir()], ['replace'])
        with mock.patch.object(ersatz, 'BAUM', '0'*40), self.assertRaises(ersatz.Fehler):
            ersatz.holen(git, o.as_uri(), 'v1', self.heim/'falsch')
        self.assertFalse((self.heim/'falsch').exists())

    def test_umformen(self):
        """Jede Regel einmal, und einmal eine Stelle, die sie in Ruhe lassen muss. Die Texte sind ausgedacht."""
        for alt, neu in (
                ('a = view_shifts.Load<uint>(i * 4 + 0);', 'a = winmac_zero_shift(i * 4 + 0);'),
                ('ByteAddressBuffer tab : register(t252, space1);\nb = tab.Load3(i);', 'ByteAddressBuffer tab : register(t252, space1);\nb = winmac_table_list_load3(i);'),
                ('ByteAddressBuffer tab : register(t9, space1);\nb = tab.Load3(i);', None),
                ('c = uint2(p.Load<uint>(i * 4 + 0), p.Load<uint>((i + 1u) * 4 + 0));', 'c = p.Load2(i * 4 + 0);'),
                ('c = uint2(p.Load<uint>(i * 4 + 0), p.Load<uint>((i + 2u) * 4 + 0));', None),
                ('c = uint2(p.Load<uint>(i * 4 + 0), q.Load<uint>((i + 1u) * 4 + 0));', None),
                ('  uint a = rt_pool.Load(x + 12u);\n  uint b = rt_pool.Load(x + 16u);\n  uint c = rt_pool.Load(x + 20u);\n',
                 '  uint3 _fast_pool_0 = rt_pool.Load3(x + 12u);\n  uint a = _fast_pool_0.x;\n  uint b = _fast_pool_0.y;\n  uint c = _fast_pool_0.z;\n'),
                ('  uint a = rt_pool.Load(x + 12u);\n  uint b = rt_pool.Load(x + 16u);\n  uint c = rt_pool.Load(x + 24u);\n', None),
                ('groupshared uint _5[512];\n_5[i] = 7u;\nx = 1;\n', 'x = 1;\n'), ('groupshared uint _5[512];\n_5[i] = 7u;\nx = _5[0];\n', None),
                ('RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> q;\nwhile (q.Proceed())\n{\n}\n', 'RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> q;\nq.Proceed();\n'),
                ('RayQuery<RAY_FLAG_NONE> q;\nwhile (q.Proceed())\n{\n}\n', None),
                ('RayQuery<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> q;\nwhile (q.Proceed())\n{\n    n++;\n}\n', None),
                ('n = %s;' % ersatz.ZAEHLEN, 'n = WaveGetLaneIndex();')):
            self.assertEqual(ersatz.schneller(alt), alt if neu is None else neu)

    def test_schutz_um_jeden_strahl(self):
        """Jeder Aufruf bekommt ihn, genau einmal, und sonst aendert sich nichts. Was nicht aussieht wie erwartet, ist ein Fehler. Die Texte sind ausgedacht."""
        ein, mit = '#include "../view_heap_layout.hlsli"\n', lambda t: ein+t
        for alt, neu, n in (
                ('x = 1;\n', 'x = 1;\n', 0), ('// q.TraceRayInline(s, f, m, r);\n/* q.TraceRayInline(s,\nf, m, r); */\n', None, 0),
                (mit('q.TraceRayInline(s, F_A | F_B, 0xFFu, r);\n'), mit('q.TraceRayInline(s, F_A | F_B, 0xFFu, winmac_guarded_ray(r));\n'), 1),
                (mit('a[2].TraceRayInline(t[i, 1], f(1, 2), m, r); // q.TraceRayInline(\n'), mit('a[2].TraceRayInline(t[i, 1], f(1, 2), m, winmac_guarded_ray(r)); // q.TraceRayInline(\n'), 1),
                (mit('p.TraceRayInline(s, f, m, r);q.TraceRayInline(s,\n  f, m,\n  make(a, b));'), mit('p.TraceRayInline(s, f, m, winmac_guarded_ray(r));q.TraceRayInline(s,\n  f, m,\n  winmac_guarded_ray(make(a, b)));'), 2)):
            self.assertEqual(strahlen.abgesichert(alt), (alt if neu is None else neu, n))
        for t in ('q.TraceRayInline(s, f, r);', 'q.TraceRayInline(s, f, m, r, x);', 'q.TraceRayInline(s, f, m, );', 'q.TraceRayInline(s, f, m, r;', 'q.TraceRayInline (s, f, m, r);', '#define T TraceRayInline\n'):
            with self.assertRaisesRegex(ersatz.Fehler, 'does not look as expected', msg=t):
                strahlen.abgesichert(mit(t))
        for t in ('q.TraceRayInline(s, f, m, r);', '// '+ein+'q.TraceRayInline(s, f, m, r);'):
            with self.assertRaisesRegex(ersatz.Fehler, 'does not include'):
                strahlen.abgesichert(t)

    def test_grenze_in_jeder_schleife(self):
        """Jede Form einmal: Eine Schleife, deren Grenze fest ist, bleibt, wie sie ist. Jede andere bekommt eine, und sonst aendert sich nichts"""
        hits, wert = self.TREFFER, 'uint cap = load(4u).w; // the cap = 7\n'
        for alt in ('x = 1;\n', '// for (;;) {}\n/* while (true)\n{} */\n', self.ZAEHLT, self.ZAEHLT.replace('done() || k >= 4096u', '!(k < 4096u)'), self.ZAEHLT.replace('done()', 'q.Proceed()'),
                    'for (uint i = 0u; i < 4u; ++i)\n    x += i;\n', 'for (int i = 0; i < 6; ++i) { x += i; }\n', 'const int n = min(m, 4096);\nfor (int i = 0; i < n; ++i)\n{\n}\n',
                    'while (mask != 0u)\n{\n    mask &= mask - 1u;\n}\n', self.LEER % 'RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES',
                    self.LEER.replace('while (q.Proceed())\n{\n}', 'do\n{\n    x = q.Proceed();\n} while (x);') % 'RAY_FLAG_CULL_NON_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES',
                    *(hits % x for x in ('!(65535u > n)', '65535u <= n', 'n > 65534u', '!(n < 65535u)', 'n == 512u')),
                    hits.replace('n += 1u;', 'n = n + 1u;\n    if (skip)\n    {\n        continue;\n    }') % 'n > 65534u', wert):
            self.assertEqual(strahlen.begrenzt(alt), (alt, {}))
        for alt, neu, zahl in (
                (hits % 'n == 4294967295u', hits % 'n >= 65535u', {'limit too high': 1}), (hits % '!(65536u > n)', hits % 'n >= 65535u', {'limit too high': 1}),
                (wert+hits % 'cap <= n'+hits % '!(cap > n)'+'bool late = cap <= n;\n', wert.replace('load(4u).w;', 'min(load(4u).w, 65535u);')+hits % 'cap <= n'+hits % '!(cap > n)'+'bool late = cap <= n;\n',
                 {'limit from memory': 1}),
                ('uint n = load(0u);\nfor (uint i = t; i < n; i += 256u)\n{\n}\nfor (uint i = t; i < n; i += 256u)\n    x += i;\n',
                 'uint n = min(load(0u), 1048576u);\nfor (uint i = t; i < n; i += 256u)\n{\n}\nfor (uint i = t; i < n; i += 256u)\n    x += i;\n', {'limit from memory': 1}),
                ('uint n = t >> 4u;\nfor (uint i = 0u; i < n; ++i)\n    x += i;\n', 'uint n = min(t >> 4u, 4096u);\nfor (uint i = 0u; i < n; ++i)\n    x += i;\n', {'limit from memory': 1}),
                (self.REIHUM*2, ''.join('    uint winmac_rounds_%d = 0u;\n' % i+self.REIHUM.replace('    } while (WaveActiveAnyTrue(open));', '        ++winmac_rounds_%d;\n    } while (any(WaveActiveBallot(open) '
                 '!= 0u) && winmac_rounds_%d < 64u);' % (i, i)) for i in (0, 1)), {'no limit': 2}),
                ('const int  best = select(a != -1, a, b);\nint id = select(k == 0u, top.x,\n    select(k == 1u, top.y, best));\nfloat w = 0.0f;\nbool use = select(k == 2u, s == 0.0f, w > 0.0f);\n'
                 'far = asuint(best) << 3u;\n    raw = list.Load3(raw_off(base, asuint(best) * 12u));\n',
                 'const int  best = select(a != -1, a, b);\nint id = select(k == 0u, top.x,\n    select(k == 1u, top.y, best));\nfloat w = 0.0f;\nbool use = (id != -1) & select(k == 2u, s == 0.0f, w > 0.0f);\n'
                 'far = asuint(best) << 3u;\n    if (best != -1) raw = list.Load3(raw_off(base, asuint(best) * 12u));\n', {'no probe': 2})):
            self.assertEqual(strahlen.begrenzt(alt), (neu, zahl))

    def test_unbekannte_schleife_ist_ein_fehler(self):
        """Keine darf still ohne Grenze bleiben, auch keine, die nur beinahe aussieht wie eine bekannte"""
        hits, wert = self.TREFFER, 'uint cap = load(4u).w;\n'
        for t in ('while (true)\n{\n}\n', 'while (x != 0u)\n{\n    x = next(x);\n}\n', 'do\n{\n    x = turn();\n} while (x);\n', 'do x = turn(); while (x);\n', 'for (;;)\n{\n    if (done()) break;\n}\n',
                  self.ZAEHLT.replace('4096u', '8192u'), self.ZAEHLT.replace('j + 1u', 'j - 1u'), self.ZAEHLT.replace('j = k;', 'j = 0u;'), self.ZAEHLT.replace('    j = k;', 'for (;;) {}\n    j = k;'), self.ZAEHLT[:-3],
                  self.REIHUM.replace('AnyTrue(open)', 'AnyTrue(open) || x'), self.REIHUM.replace('AnyTrue', 'AllTrue'),
                  'for (uint i = 0u; i < 8192u; ++i)\n    x += i;\n', 'for (uint i = 0u; i <= n; ++i)\n    x += i;\n', 'for (uint i = n; i > 0u; --i)\n    x += i;\n', 'for (uint i = 0u; i < n; ++i)\n    x += i;\n',
                  'int n = load(0u);\nfor (int i = 0; i < n; ++i)\n    x += i;\n', 'const int n = min(m, 8192);\nfor (int i = 0; i < n; ++i)\n    x += i;\n', 'uint n = load(0u);\nn += 5u;\nfor (uint i = 0u; i < n; ++i)\n    x += i;\n',
                  hits % 'cap <= n', wert*2+hits % 'cap <= n', wert+hits % 'cap >= n', wert+hits % '!(cap <= n)', wert+hits % 'cap > n', hits % 'n < 65535u', hits % '!(n > 65534u)', hits % 'n > 65534u || x', hits % 'm > 65534u',
                  *((hits % 'n > 65534u').replace(*x) for x in (('n += 1u;', 'n += 2u;'), ('n += 1u;', ''), ('n += 1u;', 'n += 1u;\n    n = 0u;'), ('n += 1u;', 'if (skip) continue;\n    n += 1u;'), ('q.Abort();', ''), ('break;', ''), ('n += 1u;', 'if (x) n += 1u;'),
                                                               ('n += 1u;', 'if (x)\n    {\n        n += 1u;\n    }'), ('    if (n', '    if (x)\n    {\n    }\n    else if (n'), ('    if (n', '    if (skip) continue;\n    if (n'),
                                                               ('n += 1u;', 'n += 1u;\n    while (q.Proceed()) {}'))),
                  'while (q.Proceed())\n{\n    look();\n}\n', 'while (q.Proceed())\n{\n}\n', self.LEER.replace('<%s> q;', '<RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES> p;'),
                  *(self.LEER % x for x in ('RAY_FLAG_NONE', 'RAY_FLAG_FORCE_OPAQUE', 'RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES', 'RAY_FLAG_FORCE_NON_OPAQUE | RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES'))):
            with self.assertRaisesRegex(ersatz.Fehler, 'A loop in the source does not look as expected', msg=t):
                strahlen.begrenzt(t)

    def test_grenze_rechnet_richtig(self):
        """Dieselben Schleifen, Wort fuer Wort, auf dem Prozessor: Wer von selbst fertig wird, hoert in derselben Runde auf wie vorher, und keine laeuft endlos"""
        t = {n: 'uint cap = load();\n'+self.TREFFER % b+'late = cap <= n;\n' for n, b in (('a', 'cap <= n'), ('b', '!(cap > n)'), ('c', 'n == 4294967295u'))}
        t.update(d='bool open = turn();\n'+self.REIHUM.replace('turn();', 'turn(); n += 1u;'))
        c = self.heim/'schleife.c'
        c.write_text('#include <stdbool.h>\ntypedef unsigned uint;\nstatic uint left, limit;\nstatic bool more(void) { return left ? left != ~0u ? left-- : true : false; }\nstatic void stop(void) { left = 0; }\n'
                     'static const struct { bool (*Proceed)(void); void (*Abort)(void); } q = { more, stop };\nstatic uint load(void) { return limit; }\nstatic bool turn(void) { return more(); }\n'
                     '#define min(a, b) ((a) < (b) ? (a) : (b))\n#define any(x) (x)\n#define WaveActiveBallot(x) (x)\n#define WaveActiveAnyTrue(x) (x)\n'
                     +''.join('void %s_%s(uint hits, uint to, uint *out) { uint n = 0u, capped = 0u, late = 0u; left = hits; limit = to; %s out[0] = n; out[1] = capped; out[2] = late; }\n' % (n, w, x)
                              for n, y in t.items() for w, x in (('alt', y), ('neu', strahlen.begrenzt(y)[0]))))
        sp.run(['/usr/bin/clang', '-O1', '-dynamiclib', '-o', str(c.with_suffix('.dylib')), str(c)], check=True, capture_output=True)
        lib, endlos = ctypes.CDLL(str(c.with_suffix('.dylib'))), 2**32-1

        def lauf(name, *werte):
            aus = (ctypes.c_uint*3)()
            getattr(lib, name)(*map(ctypes.c_uint, werte), aus)
            return tuple(aus)
        for n in 'abc':
            for hits in (0, 1, 7, 300, 65534, 65535):
                for grenze in (0, 1, 8, 512, 65534, 65535, 65536, endlos):
                    self.assertEqual(lauf(n+'_neu', hits, grenze)[:2], lauf(n+'_alt', hits, grenze)[:2], (n, hits, grenze))
            self.assertEqual([lauf(n+'_neu', hits, endlos)[:2] for hits in (65536, 70000, endlos)], [(65535, 1)]*3)
        self.assertEqual([lauf(n+'_neu', endlos, endlos)[2] for n in 'ab'], [1, 1])                         # auch wer nach der Schleife fragt, erfaehrt vom Abbruch
        self.assertEqual([lauf('d_neu', runden, 0) for runden in range(33)], [lauf('d_alt', runden, 0) for runden in range(33)])
        self.assertEqual(lauf('d_neu', endlos, 0)[0], 64)

    def test_abgesicherte_kopie(self):
        """Der ganze Ordner: Die Hilfe steht einmal in der gemeinsamen Kopfdatei, das Original bleibt, wie es ist, und die schnellere Fassung ist dieselbe Umschreibung"""
        o, vorher = self.heim/'kopie', ersatz.git_summe(self.q)
        (self.q/('rt/%s.hlsl' % ('c'*16+'.compute'))).write_text(self.STRAHL*2+'n = %s;\n' % ersatz.ZAEHLEN+self.REIHUM)
        for i, falsch in enumerate(({}, {'no limit': 2}, {'no limit': 1, 'no probe': 1})):                  # eine Stelle mehr oder weniger als gezaehlt: laut
            with mock.patch.object(strahlen, 'STELLEN', falsch), self.assertRaisesRegex(ersatz.Fehler, r'other limits than expected \(no limit 1 instead of '):
                strahlen.absichern(self.q, self.heim/('falsch%d' % i))
        with mock.patch.object(strahlen, 'STELLEN', {'no limit': 1}):
            self.assertEqual(strahlen.absichern(self.q, o), {'rt/%s.hlsl' % self.B: 1, 'rt/%s.compute.hlsl' % ('c'*16): 2})
        kopf = (o/strahlen.KOPF).read_text()
        self.assertEqual((kopf.count('RayDesc winmac_guarded_ray(RayDesc ray)'), kopf.startswith('#ifndef A\n#define A\n'), kopf.endswith('}\n#endif\n')), (1, True, True))
        self.assertEqual({p.name for p in o.rglob('*')}, {p.name for p in self.q.rglob('*')})
        for p in self.q.rglob('*.hlsl'):
            t = p.read_text()
            self.assertEqual(ersatz.schneller((o/p.relative_to(self.q)).read_text()), strahlen.begrenzt(strahlen.abgesichert(ersatz.schneller(t))[0])[0])
        (self.q/('rt/%s.hlsl' % ('c'*16+'.compute'))).unlink()
        self.assertEqual(ersatz.git_summe(self.q), vorher)
        (self.q/strahlen.KOPF).write_text('leer')
        with self.assertRaisesRegex(ersatz.Fehler, 'does not look as expected'):
            strahlen.absichern(self.q, self.heim/'ohne')
        (self.q/strahlen.KOPF).write_text('#endif')
        (self.q/('rt/%s.hlsl' % self.B)).write_text('y')
        with self.assertRaisesRegex(ersatz.Fehler, 'Only 0 of 0'):
            strahlen.absichern(self.q, self.heim/'keine')

    def test_schutz_rechnet_richtig(self):
        """Die Hilfe, Wort fuer Wort, auf dem Prozessor: Jeder brauchbare Strahl bleibt Bit fuer Bit, jeder andere endet nach dem ersten Kasten. Auch mit schneller
        Gleitkommarechnung, bei der ein Uebersetzer annehmen darf, dass es NaN und Unendlich nicht gibt"""
        c = self.heim/'hilfe.c'
        c.write_text('#include <string.h>\ntypedef unsigned uint;\ntypedef struct { float x, y, z; } float3;\ntypedef struct { float3 Origin; float TMin; float3 Direction; float TMax; } RayDesc;\n'
                     'static float dot(float3 a, float3 b) { return a.x*b.x+a.y*b.y+a.z*b.z; }\nstatic uint asuint(float f) { uint u; memcpy(&u, &f, 4); return u; }\n'
                     '#define float3(a, b, c) ((float3){a, b, c})\n%s\nvoid viele(RayDesc *r, int n) { for (int i = 0; i < n; i++) r[i] = winmac_guarded_ray(r[i]); }\n' % strahlen.SCHUTZ)
        inf, nan, winzig = float('inf'), float('nan'), 1e-45
        gut = [(-1, 2, -3, 0, .6, -.8, .1, inf), (5.7e6, 5.7e6, -5.7e6, 1, 0, 0, 0, 5), (9.99e6, 0, 0, 0, 0, -1, 0, 5), (winzig, -0.0, 0, 9e5, 0, 0, 0, 5), (1, 1, 1, 1e-15, 0, 0, 0, 1), (0, 0, 0, 1, winzig, -0.0, 0, nan)]
        schlecht = [(1.01e7, 0, 0, 0, 0, 1, 0, 5), (6e6, 6e6, 6e6, 0, 0, 1, 0, 5), (3e38, 0, 0, 0, 0, 1, 0, 5), (0, 0, 0, 0, 0, 0, 0, 5), (0, 0, 0, -0.0, 0, 0, 0, 5), (0, 0, 0, 0, 1.01e6, 0, 0, 5), (0, 0, 0, 3e38, 0, 0, 0, 5)]
        schlecht += [tuple(x if i == j else y for j, y in enumerate((1, 2, 3, 0, 0, 1, 0, 5))) for i in range(6) for x in (inf, -inf, nan, -nan)]
        strahl = lambda r: struct.pack('8f', *r[:3], r[6], *r[3:6], r[7])
        z = random.Random(1)
        gut += [tuple(z.uniform(-5e6, 5e6) for _ in range(3))+tuple(z.uniform(-5e5, 5e5) for _ in range(3))+(0, z.uniform(0, 1e5)) for _ in range(2000)]
        tot = strahl((5e6, 5e6, 5e6, 1, 1, 1, 0, 1e-3))
        for schalter in (['-O0'], ['-O3', '-ffast-math']):
            sp.run(['/usr/bin/clang', *schalter, '-dynamiclib', '-o', str(c.with_suffix('.dylib')), str(c)], check=True, capture_output=True)
            viele, daten = ctypes.CDLL(str(c.with_suffix('.dylib'))).viele, ctypes.create_string_buffer(b''.join(map(strahl, gut+schlecht)))
            viele(daten, len(gut+schlecht))
            aus = [daten.raw[i:i+32] for i in range(0, 32*len(gut+schlecht), 32)]
            self.assertEqual([r for r, x in zip(gut, aus) if strahl(r) != x], [], schalter)
            self.assertEqual([r for r, x in zip(schlecht, aus[len(gut):]) if x != tot], [], schalter)
            c.with_suffix('.dylib').unlink()

    def test_update_mit_fertigem_satz(self):
        """Eine neue Fassung bringt den Schutz: Setup baut aus dem Quelltext, der schon hier liegt, ohne Frage und ohne Laden. Danach ist nur das Programm mit Strahlen
        anders, und nur das zaehlt einzeln. Fehlt der Quelltext, bleibt alles, wie es ist"""
        ziel, quelle, uebersetzer = self.bauen_lassen(), self.heim/'nur-lokal/original'/ersatz.PFAD, self.uebersetzer
        echt = '#!/bin/sh\nwhile [ "$1" != -Fo ]; do shift; done\ngrep -v "^#" "$3" > "$2"\n'                  # uebernimmt den Text, also auch den Schutz

        def abschreiben(*a):
            p = uebersetzer(*a)
            p.write_text(echt)
            return p
        with mock.patch.object(self, 'uebersetzer', abschreiben), mock.patch.object(Strahlen, 'uebersetzer', lambda s, *a: abschreiben(*a)):
            with mock.patch.object(strahlen, 'absichern', lambda q, z: e.shutil.copytree(q, z)), mock.patch.object(e.Mac, 'strahlen_stand', lambda s: 'davor'):
                self.assertEqual(self.setup()[0], 0)
            vorher, inhalt = e.satz(ziel), {p.name: p.read_bytes() for p in ziel.iterdir()}
            self.assertFalse(any(b'winmac_guarded_ray' in x for x in inhalt.values()))
            self.assertEqual(e.Mac({}).strahlen(), 'alt')
            weg = quelle.rename(self.heim/'weg')
            e.schreib_json(self.heim/'einrichten.json', dict(e.lies_json(self.heim/'einrichten.json', {}), raytracing='no'))
            code, z, _ = self.setup(tun='build')
            self.assertEqual((code, [x for x in z if x['art'] == 'question'], {p.name: p.read_bytes() for p in ziel.iterdir()} == inhalt), (0, [], True), z)
            weg.rename(quelle)
            with mock.patch.object(ersatz, 'holen', side_effect=AssertionError('loaded')):
                code, z, _ = self.setup(tun='build')
            self.assertEqual((code, [x for x in z if x['art'] == 'question'], 'raytracing' in [x.get('schritt') for x in z]), (0, [], True), z)
            code, z, _ = self.setup(tun='build')                                                           # und beim naechsten Mal ist nichts mehr zu tun
            self.assertEqual((code, 'raytracing' in [x.get('schritt') for x in z]), (0, False), z)
        neu, marke = e.satz(ziel), e.lies_json(ziel/e.GEBAUT)
        self.assertEqual(sorted(n for n in neu if neu[n] != vorher.get(n)), [self.B+'.dxil', self.B+'.m5opt.dxil'])
        self.assertEqual([(ziel/(self.B+x)).read_text().count('m, winmac_guarded_ray(r));') for x in ('.dxil', '.m5opt.dxil')], [1, 1])
        self.assertEqual((sorted(neu), marke['basis']['dateien']), (sorted(vorher), vorher))
        self.assertTrue(ersatz.echt(quelle))                                                               # der Quelltext selbst bleibt, wie er war
        self.assertEqual(list((self.heim/'nur-lokal').rglob('*.wird')), [])

    def uebersetzer(self, code=0):
        """Ein Schein-Uebersetzer: schreibt seine Schalter in die verlangte Datei, oder jedes Mal dasselbe `ergebnis`"""
        p = self.heim/'dxc'
        p.write_text('#!/bin/sh\nwhile [ "$1" != -Fo ]; do shift; done\necho "%s" > "$2"\necho "no luck" >&2\nexit %d\n' % (self.ergebnis or '$@', code))
        p.chmod(0o755)
        return p

    def test_bauen(self):
        ziel = self.heim/'fertig'
        self.assertEqual(ersatz.bauen(self.q, ziel, self.uebersetzer()), 2)
        self.assertEqual(sorted(p.name for p in ziel.iterdir()), sorted([self.A+'.dxil', self.A+'.m5opt.dxil', self.B+'.dxil', self.B+'.m5opt.dxil', self.B+'.views']))
        for n, schnell in ((self.A+'.dxil', False), (self.A+'.m5opt.dxil', True)):
            self.assertEqual('WINMAC_FAST_TABLES' in (ziel/n).read_text(), schnell)
            self.assertIn('-DWINMAC_VIEW_HEAP_SIZE=%du' % ersatz.HALDE, (ziel/n).read_text())
        with self.assertRaisesRegex(ersatz.Fehler, 'no luck'):
            ersatz.bauen(self.q, self.heim/'kaputt', self.uebersetzer(1))

    def test_ablauf(self):
        """Nein heisst: ohne Raytracing weiter. Ein Update fragt danach nicht noch einmal, Setup schon."""
        fragen = lambda z: [y for x in z if x['art'] == 'question' for y in [x['id'], *(p['id'] for p in x['posten'])]]
        zeile = lambda: next(x['stand'] for x in self.setup(tun='check')[1][0]['teile'] if x['id'] == 'raytracing')
        ziel, soll = self.heim/'nur-lokal/ersatz', ['hybrid']

        def rufe(s, cmd, env, was):
            self.assertEqual(was, 'dxc')
            cmd[-1].parent.mkdir(parents=True, exist_ok=True)
            e.shutil.copy(self.uebersetzer(), cmd[-1])
        with mock.patch.dict(os.environ, CARGO_TARGET_DIR=str(self.heim/'ziel')), mock.patch.object(Strahlen, 'rufe', rufe, create=True):
            code, z, gebaut = self.setup(antwort='no\n')
            self.assertEqual((code, fragen(z), gebaut, zeile()), (0, ['raytracing']*2, soll, 'optional'))      # mit der Zeile der Liste: Die App fragt nicht nach, was dort schon stand
            self.assertEqual(fragen(self.setup(antwort='yes\n')[1]), [])
            code, z, gebaut = self.setup(mac='Apple M2 Max,64,27.2.1')                                     # kann es nicht: keine Frage
            self.assertEqual((code, fragen(z), gebaut), (0, [], soll))
            e.schreib_json(self.heim/'einrichten.json', {})
            z = self.setup(antwort='no\n', rust=lambda s: 'target')[1]                                     # fehlt mehr, stehen sie mit in der einen Liste
            self.assertEqual(fragen(z), ['downloads', 'rust', 'crates', 'raytracing'] if 'crates' in fragen(z) else ['downloads', 'rust', 'raytracing'])
            with mock.patch.object(ersatz, 'holen', side_effect=ersatz.Fehler('no net')):
                code, z, gebaut = self.setup(antwort='yes\n')                                              # misslingt das Laden, wird der Rest trotzdem fertig
            self.assertEqual((code, gebaut, ziel.exists(), list((self.heim/'nur-lokal').rglob('*.wird'))), (0, soll, False, []))
            self.assertTrue(any(x['art'] == 'you' and 'no net' in x['text'] for x in z), z)
            e.shutil.copytree(self.q, self.heim/'nur-lokal/original'/ersatz.PFAD)                          # liegt der Quelltext schon da, wird nur gebaut
            code, z, gebaut = self.setup()
            self.assertEqual((code, fragen(z), zeile(), len(list(ziel.glob('*.dxil')))), (0, [], 'ok', 4), z)
            stand = {p.name: p.stat().st_mtime_ns for p in ziel.iterdir()}
            self.setup()
            self.assertEqual({p.name: p.stat().st_mtime_ns for p in ziel.iterdir()}, stand)                # nichts doppelt
            with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: 'neu'):                             # eine neue Fassung baut sie neu
                self.assertTrue(any(x.get('schritt') == 'raytracing' for x in self.setup()[1]))
            (ziel/e.GEBAUT).unlink()                                                                       # ohne unsere Marke gehoeren sie dem Menschen
            for p in ziel.iterdir():
                p.write_text('eigene')
            self.setup()
            self.assertEqual({p.read_text() for p in ziel.iterdir()}, {'eigene'})

    def bauen_lassen(self):
        """Der Quelltext liegt da, Setup kann also ohne Frage bauen"""
        def rufe(s, cmd, env, was):
            cmd[-1].parent.mkdir(parents=True, exist_ok=True)
            e.shutil.copy(self.uebersetzer(), cmd[-1])
        for m in (mock.patch.dict(os.environ, CARGO_TARGET_DIR=str(self.heim/'ziel')), mock.patch.object(Strahlen, 'rufe', rufe, create=True)):
            m.start()
            self.addCleanup(m.stop)
        if not (self.heim/'nur-lokal/original').exists():
            e.shutil.copytree(self.q, self.heim/'nur-lokal/original'/ersatz.PFAD)
        return self.heim/'nur-lokal/ersatz'

    def test_neubau_mit_gleichem_ergebnis(self):
        """Ein Update baut die Programme noch einmal, und Byte fuer Byte kommt dasselbe heraus: Dann bleibt der Ordner, wie er ist, auch die Marke. Sie zaehlt in
        die Kennung der Shader, die mit der ersten Fassung vorbereitet wurden. Mit einer neuen muessten alle noch einmal vorbereitet werden."""
        ziel, self.ergebnis = self.bauen_lassen(), 'eins'
        inhalt = lambda: {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in ziel.iterdir()}
        gebaut, alte = lambda z: any(x.get('schritt') == 'raytracing' for x in z), lambda: list(ziel.parent.glob('ersatz.before-*'))
        zeile = lambda: next(x['text'] for x in self.setup(tun='check')[1][0]['teile'] if x['id'] == 'raytracing')
        for v in (1, 2):
            self.ergebnis = 'eins'
            for o in (ziel, *alte()):
                e.shutil.rmtree(o, ignore_errors=True)
            self.assertTrue(gebaut(self.setup()[1]))
            if v == 1:                                                                                     # so schrieb die erste Fassung die Marke
                e.schreib_json(ziel/e.GEBAUT, dict(v=1, stand=e.lies_json(ziel/e.GEBAUT)['stand']))
            vorher = inhalt()
            for stand in ('neu', 'noch neuer'):
                with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: stand):
                    self.assertEqual(e.Mac({}).strahlen(), 'alt')
                    code, z, _ = self.setup()
                    self.assertEqual((code, gebaut(z), inhalt() == vorher, alte()), (0, True, True, []), z)
                    self.assertEqual((e.Mac({}).strahlen(), gebaut(self.setup()[1])), ('gebaut', False))   # und beim naechsten Mal ist nichts mehr zu tun
            self.assertEqual((zeile(), gebaut(self.setup()[1]), inhalt() == vorher), ('Built on this Mac.', False, True))      # auch mit der alten Fassung nicht
            self.ergebnis = 'zwei'                                                                         # jetzt kommt etwas anderes heraus
            with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: 'anders'):
                self.assertTrue(gebaut(self.setup()[1]))
                self.assertEqual((e.Mac({}).strahlen(), e.lies_json(ziel/e.GEBAUT)['stand'], len(alte())), ('gebaut', 'anders', 1))
            self.assertEqual({p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in alte()[0].iterdir()}, vorher)
            with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: 'noch neuer'):
                self.assertEqual(e.Mac({}).strahlen(), 'alt')                                              # das galt fuer den Satz davor
                e.shutil.rmtree(ziel)                                                                      # legt der Mensch den Ordner weg, gilt der naechste gleich
                self.assertEqual((gebaut(self.setup()[1]), e.Mac({}).strahlen()), (True, 'gebaut'))

    def test_neubau_mit_anderem_ergebnis(self):
        """Kommt etwas anderes heraus, merkt sich die neue Marke den Satz, zu dem die vorbereiteten Shader dieses Macs gehoeren. Die Kennung aller uebrigen
        bleibt damit, wie sie war, auch nach mehreren Updates. Gezaehlt wird wie in der Werkstatt"""
        ziel, self.ergebnis = self.bauen_lassen(), 'eins'
        self.setup()
        s = importlib.util.spec_from_file_location('werkstatt_kern', e.REPO/'tools/shader-werkstatt/kern.py')
        kern = importlib.util.module_from_spec(s)
        s.loader.exec_module(kern)

        class Schein(kern.Werkstatt):
            def __init__(self):
                self.fest = dict(WINMAC_SHADER_REPLACE_DIR=kern.fensterpfad(ziel))
        zaehlt, erste = lambda: Schein().schalter_kennung()['WINMAC_SHADER_REPLACE_DIR'], e.satz(ziel)
        self.assertNotIn('basis', e.lies_json(ziel/e.GEBAUT))
        kennung = zaehlt()
        self.assertEqual((kennung, Schein().raytracing()), (kern.inhalt(ziel), {}))
        anders = {}
        for ergebnis in ('zwei', 'drei'):
            self.ergebnis = ergebnis
            with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: ergebnis):
                self.assertEqual(self.setup()[0], 0)
                self.assertEqual(e.Mac({}).strahlen(), 'gebaut')
            marke = e.lies_json(ziel/e.GEBAUT)
            self.assertEqual((marke['basis']['kennung'], marke['basis']['dateien'], marke['dateien']), (kennung, erste, e.satz(ziel)))
            self.assertEqual((zaehlt(), sorted(Schein().raytracing())), (kennung, [self.A[:16], self.B[:16]]))
            anders[ergebnis] = Schein().raytracing()
        self.assertNotEqual(anders['zwei'], anders['drei'])
        for p in ziel.glob(self.A+'*'):                                                                    # ist ein Programm wieder wie am Anfang, zaehlt es nicht mehr einzeln
            p.write_bytes(next(o/p.name for o in sorted(ziel.parent.glob('ersatz.before-*')) if e.summe(o/p.name) == erste[p.name]).read_bytes())
        self.assertEqual((zaehlt(), list(Schein().raytracing())), (kennung, [self.B[:16]]))
        self.lege(ziel, 64)                                                                                # ein eigener Satz darueber: Setup laesst ihn liegen, und jede Datei darin zaehlt
        self.assertEqual((e.Mac({}).strahlen(), len(Schein().raytracing())), ('eigene', 65))

    def test_neubau_gilt_erst_mit_dem_wechsel(self):
        """Ein Update baut die Programme neu, und danach besteht es seine Pruefung nicht, oder jemand haelt es an: Neben der Fassung, die weiter laeuft, hat sich nichts
        geaendert. Sonst muesste sie alle Shader noch einmal vorbereiten, denn wer `basis` noch nicht kennt, zaehlt jede Datei hier in deren Kennung"""
        ziel, self.ergebnis = self.bauen_lassen(), 'eins'
        self.setup()
        inhalt = lambda: {p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in ziel.iterdir()}
        alte, vorher, erste, fassung = lambda: list(ziel.parent.glob('ersatz.before-*')), inhalt(), e.satz(ziel), self.heim/'fassungen/version1'
        for o in (fassung, fassung.with_name('version0')):
            o.mkdir(parents=True)
            e.schreib_json(o/'fassung.json', {})
        e.schreib_json(self.heim/'pfade.json', dict(v=1, fassung='version0'))
        self.ergebnis = 'zwei'
        with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: 'neu'), mock.patch.multiple(e, fassung_ganz=lambda o: True, baum_kennung=lambda: 'version1'):
            for _ in range(2):                                                                             # auch beim naechsten Versuch
                code, z, _ = self.setup()
                self.assertEqual((code, any(x.get('schritt') == 'raytracing' for x in z), inhalt() == vorher, alte()), (0, True, True, []), z)
            self.assertEqual((self.setup('version0', tun='switch')[0], inhalt() == vorher), (0, True))      # zurueck auf die von vorher: Sie bekommt sie nicht
            rename = os.rename

            def fest(a, b):
                raise PermissionError(1, 'Operation not permitted', str(a)) if Path(a) == ziel else rename(a, b)
            with mock.patch.object(os, 'rename', fest), mock.patch.object(e, 'STRAHLEN', 1):               # klemmt nur das, gilt der Wechsel trotzdem
                code, z, _ = self.setup('version1', tun='switch')
            self.assertEqual((code, z[-1]['art'], inhalt() == vorher, e.lies_json(self.heim/'pfade.json')['fassung']), (0, 'done', True, 'version1'), z)
            self.assertIn('the ones you have stay in use', next(x['text'] for x in z if x['art'] == 'you'))
            code, z, _ = self.setup('version1', tun='switch')
            self.assertEqual((code, e.Mac({}).strahlen(), e.lies_json(ziel/e.GEBAUT)['basis']['dateien'], len(alte())), (0, 'gebaut', erste, 1), z)
            self.assertEqual({p.name: (p.read_bytes(), p.stat().st_mtime_ns) for p in alte()[0].iterdir()}, vorher)
        self.assertEqual(sorted(p.name for p in ziel.parent.iterdir()), sorted(['ersatz', alte()[0].name, 'original']))
        with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: 'noch neuer'):                          # die laufende Fassung selbst bekommt sie gleich
            self.ergebnis = 'drei'
            self.assertEqual((self.setup()[0], e.Mac({}).strahlen()), (0, 'gebaut'))

    def test_volle_platte(self):
        """Auch dann wird alles andere fertig, und nichts Halbes bleibt liegen"""
        ziel = self.bauen_lassen()

        def voll(*_, **__):
            raise OSError(28, 'No space left on device', str(ziel/'x.dxil'))
        with mock.patch.object(ersatz, 'bauen', voll):
            code, z, gebaut = self.setup()
        self.assertEqual((code, gebaut, [p.name for p in ziel.parent.iterdir()]), (0, ['hybrid'], ['original']), z)
        self.assertIn('Ray tracing stays off for now. A file could not be read or written: No space left on device (', next(x['text'] for x in z if x['art'] == 'you'))
        self.setup()
        self.assertEqual(len(list(ziel.glob('*.dxil'))), 4)
        inhalt = {p.name: p.read_bytes() for p in ziel.iterdir()}
        with mock.patch.object(ersatz, 'bauen', voll), mock.patch.object(e.Mac, 'strahlen_stand', lambda s: 'neu'), mock.patch.object(e, 'STRAHLEN', 1):
            code, z, _ = self.setup()                                                                      # beim Update bleibt der Satz von vorher, und Raytracing bleibt an
        self.assertEqual((code, {p.name: p.read_bytes() for p in ziel.iterdir()} == inhalt), (0, True), z)
        self.assertIn('the ones you have stay in use. A file could not be read or written: No space left on device (', next(x['text'] for x in z if x['art'] == 'you'))

    def test_zwischenordner_liegen_im_platz_fuer_das_neue(self):
        """Faellt mitten im Bauen oder Laden der Strom aus, findet der naechste Lauf alles unter einem Namen, den er kennt"""
        ziel, orte, echt, holen = self.bauen_lassen(), [], tempfile.TemporaryDirectory, ersatz.holen
        with mock.patch.object(ersatz.tempfile, 'TemporaryDirectory', lambda **k: orte.append(str(Path(k['dir']).relative_to(self.heim/'nur-lokal'))) or echt(**k)):
            self.setup()
            self.assertEqual(len(list(ziel.glob('*.dxil'))), 4)
            for o in (ziel, self.heim/'nur-lokal/original'):
                e.shutil.rmtree(o)
            with mock.patch.object(ersatz, 'holen', lambda git, *worte: holen(mock.Mock(), *worte)):       # ein Git, das nichts bringt
                z = self.setup(antwort='yes\n')[1]
        self.assertTrue(any('not the expected one' in x['text'] for x in z), z)
        self.assertEqual((orte, list((self.heim/'nur-lokal').rglob('*.wird'))), (['ersatz.wird', 'original/shaders/replace.wird'], []))

    def lege(self, ziel, n, text='eigene'):
        """n ganze Programme, wie ein Mensch sie hineinkopiert"""
        ziel.mkdir(parents=True, exist_ok=True)
        for i in range(n):
            for art in ('dxil', 'views'):
                (ziel/('%016x.compute.%s' % (i, art))).write_text(text)

    def test_nichts_wird_geloescht(self):
        """Was im Weg liegt, bekommt einen anderen Namen: eigene Dateien ohne Programme, Programme im Unterordner, unsere Marke neben zu wenigen eigenen, ein Verweis"""
        ziel = self.bauen_lassen()

        def marke():
            e.schreib_json(ziel/e.GEBAUT, dict(v=1, stand='alt'))
            (ziel/(self.A+'.dxil')).write_text('mein')

        def verweis():
            (self.heim/'anderswo').mkdir()
            (self.heim/'anderswo/x.txt').write_text('mein')
            ziel.rmdir()
            ziel.symlink_to(self.heim/'anderswo')
        for name, lege in (('mein.hlsl', lambda: (ziel/'mein.hlsl').write_text('mein')), ('rt/a.compute.dxil', lambda: ((ziel/'rt').mkdir(), (ziel/'rt/a.compute.dxil').write_text('mein'))),
                           (self.A+'.dxil', marke), ('x.txt', verweis)):
            e.shutil.rmtree(ziel, ignore_errors=True)
            ziel.mkdir(parents=True)
            lege()
            code, z, _ = self.setup()
            alt = list(ziel.parent.glob('ersatz.before-*'))
            self.assertEqual((code, len(alt), (alt[0]/name).read_text(), len(list(ziel.glob('*.dxil')))), (0, 1, 'mein', 4), (name, z))
            self.assertTrue(any('nothing was deleted' in x['text'] and x['text'].endswith(alt[0].name) for x in z), z)
            self.assertRegex(alt[0].name, r'^ersatz\.before-\d{8}-\d{6}$')
            alt[0].unlink() if alt[0].is_symlink() else e.shutil.rmtree(alt[0])
        self.assertEqual((self.heim/'anderswo/x.txt').read_text(), 'mein')
        for i in range(3):                                                                                 # auch dreimal in derselben Sekunde geht nichts verloren
            (self.heim/'p').write_text(str(i))
            with mock.patch.object(e.time, 'strftime', lambda *a: '20270101-000000'):
                e.beiseite(self.heim/'p')
        self.assertEqual({p.name: p.read_text() for p in self.heim.glob('p.*')}, {'p.before-20270101-000000': '0', 'p.before-20270101-000000-2': '1', 'p.before-20270101-000000-3': '2'})
        self.assertIsNone(e.beiseite(self.heim/'gibt es nicht'))

    def test_zusammenfuehren(self):
        """Erst eingerichtet, dann den eigenen Ordner darueber kopiert ("Zusammenfuehren"): der eigene Satz gewinnt, auch bei jedem spaeteren Update"""
        ziel, inhalt = self.bauen_lassen(), lambda: {p.name: p.read_bytes() for p in ziel.iterdir()}
        gebaut = lambda z: any(x.get('schritt') == 'raytracing' for x in z)
        for v in (1, 2):                                                                                   # 1: so schrieb die erste Fassung die Marke, ohne Pruefsummen
            e.shutil.rmtree(ziel, ignore_errors=True)
            self.assertTrue(gebaut(self.setup()[1]))
            d = e.lies_json(ziel/e.GEBAUT)
            self.assertEqual((d['v'], sorted(d['dateien'])), (2, sorted(p.name for p in ziel.iterdir() if p.name != e.GEBAUT)))
            if v == 1:
                e.schreib_json(ziel/e.GEBAUT, dict(v=1, stand=d['stand']))
            for stand in (d['stand'], 'neu'):
                with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: stand):
                    self.assertEqual(e.Mac({}).strahlen(), 'gebaut' if stand == d['stand'] else 'alt')     # noch hat niemand etwas hingelegt
            e.time.sleep(0.02)
            self.lege(ziel, 64)
            vorher = inhalt()
            for stand in (d['stand'], 'neu'):
                with mock.patch.object(e.Mac, 'strahlen_stand', lambda s: stand):
                    code, z, _ = self.setup()
                    self.assertEqual((code, gebaut(z), inhalt() == vorher, e.Mac({}).strahlen()), (0, False, True, 'eigene'), z)
            self.assertEqual(list(ziel.parent.glob('ersatz.before-*')), [])

    def test_halber_eigener_satz(self):
        """Ein eigener Ordner ohne unsere Marke bleibt liegen, wie er ist. Fehlt darin etwas, sagt Setup es, statt etwas zu versprechen."""
        ziel = self.bauen_lassen()
        zeile = lambda: next(x for x in self.setup(tun='check')[1][0]['teile'] if x['id'] == 'raytracing')
        for n, soll in ((63, 'optional'), (64, 'ok')):
            self.lege(ziel, n)
            code, z, _ = self.setup()
            self.assertEqual((code, len(list(ziel.iterdir())), zeile()['stand']), (0, 2*n, soll), z)
            self.assertEqual(any('not complete: 63 of 64' in x['text'] for x in z), n == 63, z)
            self.assertEqual('63 of 64' in zeile()['text'], n == 63)

    def test_eigener_quelltext(self):
        """Ein veraenderter Quelltext wird fuer den geladenen beiseite gelegt"""
        ziel, q = self.bauen_lassen(), self.heim/'nur-lokal/original'/ersatz.PFAD
        (q/'README.md').write_text('mein')
        with mock.patch.object(ersatz, 'holen', lambda git, adresse, marke, wohin: e.shutil.copytree(self.q, wohin)):
            code, z, _ = self.setup(antwort='yes\n')
        self.assertEqual((code, len(list(ziel.glob('*.dxil'))), ersatz.echt(q), [(p/'README.md').read_text() for p in q.parent.glob('replace.before-*')]), (0, 4, True, ['mein']), z)


@unittest.skipUnless(os.environ.get('WINMAC_RT_QUELLE'), 'nur mit WINMAC_RT_QUELLE=.../shaders/replace, dem Quelltext der Raytracing-Programme')
class EchterQuelltext(unittest.TestCase):
    """Von Hand nach jeder Aenderung an strahlen.py, ersatz.py oder ersatz.BAUM: Alle Stellen finden sich, und die schnellere Fassung ist dieselbe Umschreibung"""
    def test_jede_stelle(self):
        q = Path(os.environ['WINMAC_RT_QUELLE'])
        self.assertTrue(ersatz.echt(q))
        with tempfile.TemporaryDirectory() as o:
            strahlen.absichern(q, Path(o)/'q')
            for p in q.rglob('*.hlsl'):
                gesichert = (Path(o)/'q'/p.relative_to(q)).read_text(encoding='utf-8')
                self.assertEqual(ersatz.schneller(gesichert), strahlen.begrenzt(strahlen.abgesichert(ersatz.schneller(p.read_text(encoding='utf-8')))[0])[0], p.name)


class Korrekturen(Ausgedacht):
    """Die Korrekturen fuer Wasser und Nebel: eine kleine Datei des Originals. Beim Einrichten gehoert sie zu der Frage nach den Raytracing-Programmen, beim
    Update kommt sie ohne Frage und mit Ansage. Fehlt sie, geht alles andere weiter. Ihr Inhalt ist hier erfunden."""
    klein_da, QUELLE = False, test_korrekturen.RUST.encode()

    def setUp(self):
        super().setUp()
        self.heim = Path(os.environ['WINMAC_HYBRID_PFADE']).parent
        self.datei, self.original = self.heim/'nur-lokal/korrekturen/korrekturen.txt', self.heim/'nur-lokal/original'/korrekturen.PFAD
        self.text, self.netz, self.geladen = korrekturen.umwandeln(test_korrekturen.RUST), self.QUELLE, 0
        summe = lambda b: e.hashlib.sha256(b).hexdigest()

        def rufe(s, cmd, env, was, echt=e.Setup.rufe):
            self.assertEqual((was, cmd[0], cmd[-1], cmd[cmd.index('--proto')+1]), ('fixes', '/usr/bin/curl', 'https://raw.githubusercontent.com/sahib453/WinMac/%s/%s' % (korrekturen.MARKE, korrekturen.PFAD), '=https'))
            self.geladen += 1
            if self.netz is None:
                return echt(s, ['/bin/sh', '-c', 'echo "curl: (6) Could not resolve host"; exit 6'], env, was)
            Path(cmd[cmd.index('--output')+1]).write_bytes(self.netz)
        for m in (mock.patch.multiple(korrekturen, SUMME=summe(self.QUELLE), ERGEBNIS=summe(self.text.encode()), BYTE=len(self.QUELLE)), mock.patch.object(Korrekturen, 'rufe', rufe, create=True),
                  mock.patch.object(e.Mac, 'notizen', lambda s: 'eigene')):
            m.start()
            self.addCleanup(m.stop)
        self.merke(raytracing='yes')

    def lauf(self, tun='build', antwort='', **anders):
        """(Meldungen, Fragen, ob die Datei danach die richtige ist). Der Rest von Setup wird immer fertig."""
        self.geladen = 0
        code, z, gebaut = self.setup(tun=tun, antwort=antwort, **anders)
        self.assertEqual((code, len(gebaut)), (0, 1), z)
        self.assertFalse([p for p in self.heim.rglob('*') if p.name.endswith(('.neu', '.wird'))])
        return z, [(x['id'], *(p['id'] for p in x['posten'] if x['id'] == 'downloads')) for x in z if x['art'] == 'question'], self.datei.is_file() and self.datei.read_text() == self.text

    def merke(self, **was):
        e.schreib_json(self.heim/'einrichten.json', was)

    def gemerkt(self):
        d = e.lies_json(self.heim/'einrichten.json', {}) or {}
        return d.get('raytracing'), d.get('fixes')

    def zeile(self, id='fixes'):
        return next(x for x in self.setup(tun='check')[1][0]['teile'] if x['id'] == id)

    def test_beim_update_ohne_frage(self):
        """Wer schon eingerichtet hat, bekommt sie beim naechsten Update: Der Schritt sagt, was woher kommt, gefragt wird nicht. Das steht auch in der Hilfe"""
        self.assertIn('An update gets these ten without asking again and says so. Whoever once said no to such a download does not get them; whoever was never asked is asked once.', ' '.join(e.__doc__.split()))
        for vorher in (dict(raytracing='yes'), dict(raytracing='no', fixes='yes')):
            self.merke(**vorher)
            z, fragen, da = self.lauf()
            self.assertEqual((fragen, da, self.geladen), ([], True, 1), z)
            self.assertEqual([x['text'] for x in z if x.get('schritt') == 'fixes' and x['art'] == 'step'],
                             ['Adding the fixes for water and fog: one file of the original WinMac %s (water.rs, %s), from its author on GitHub' % (korrekturen.MARKE, e.groesse(len(self.QUELLE)))])
            self.assertEqual([x['text'] for x in z if x['art'] == 'you'], ['Loaded with this update, from the author of the original WinMac on GitHub: water.rs (%s).' % e.groesse(len(self.QUELLE))])      # nur solche Saetze laesst update.py stehen
            self.assertEqual(e.lies_json(self.datei.with_name(e.GEBAUT)), dict(v=1, sha256=korrekturen.ERGEBNIS))      # daran erkennt Setup spaeter, was es selbst gemacht hat
            self.assertEqual((self.zeile()['stand'], self.lauf()[1:], self.geladen), ('ok', ([], True), 0))        # und beim naechsten Mal ist nichts mehr zu tun
            e.shutil.rmtree(self.heim/'nur-lokal')

    def test_wer_nie_gefragt_wurde(self):
        """M1 und M2 (kein Raytracing) und ein eigener Satz Raytracing: Dann fragt auch das Update, einmal, und ein Nein haelt es nicht auf"""
        for antwort, soll in (('no\n', 'no'), ('', 'no'), ('yes\n', 'yes')):
            self.merke()
            z, fragen, da = self.lauf(antwort=antwort)
            self.assertEqual((fragen, da, self.geladen, self.gemerkt()), ([('fixes',)], soll == 'yes', int(soll == 'yes'), (None, soll)), z)
            self.assertEqual(self.lauf()[1:], ([], soll == 'yes'))

    def test_wer_nein_gesagt_hat(self):
        """bekommt beim Update nichts geladen und einen Satz dazu. Setup fragt noch einmal, und die Antwort darauf gilt"""
        for vorher in (dict(raytracing='no'), dict(raytracing='yes', fixes='no')):
            self.merke(**vorher)
            z, fragen, da = self.lauf()
            self.assertEqual((fragen, da, self.geladen), ([], False, 0), z)
            self.assertTrue(any('you did not allow such a download' in x['text'] for x in z), z)
        k = lambda s, x: False
        with mock.patch.multiple(e.Setup, umschalten=k):
            for antwort, soll in (('no\n', 'no'), ('', 'no'), ('yes\n', 'yes')):
                z, fragen, da = self.lauf('run', antwort)
                self.assertEqual((fragen, da, self.geladen, self.gemerkt()), ([('fixes',)], soll == 'yes', int(soll == 'yes'), ('yes', soll)), z)
                frage = next(x['text'] for x in z if x['art'] == 'question')
                self.assertTrue(all(x in frage for x in ('water.rs', korrekturen.MARKE, e.groesse(len(self.QUELLE)), 'github.com', 'This repository does not contain them')), frage)
                self.assertEqual(any('The game runs without them' in x['text'] for x in z if x['art'] == 'note'), soll == 'no')
            self.assertEqual(self.lauf('run')[1:], ([], True))

    def test_eine_frage_mit_dem_raytracing(self):
        """Fehlt beides, ist es eine Frage, und ihre Antwort gilt fuer beides, auch in der grossen Liste"""
        self.strahlen_da, gebaut = False, []
        with mock.patch.multiple(e.Setup, strahlen_lage=lambda s, nochmal: 'fragen', strahlen_bauen=lambda s, q: gebaut.append(q), umschalten=lambda s, k: False, werkzeuge=lambda s: None):
            for tun in ('run', 'build'):
                for antwort, soll in (('no\n', 'no'), ('yes\n', 'yes')):
                    self.merke()
                    z, fragen, da = self.lauf(tun, antwort)
                    self.assertEqual((fragen, da, gebaut, self.gemerkt()), ([('raytracing',)], soll == 'yes', ['laden']*(soll == 'yes'), (soll, soll)), z)
                    frage = next(x['text'] for x in z if x['art'] == 'question')
                    self.assertTrue(all(x in frage for x in ('ray tracing', 'water.rs', 'water and fog')), frage)
                e.shutil.rmtree(self.heim/'nur-lokal')
                gebaut.clear()
                self.merke()
                z, fragen, da = self.lauf(tun, 'yes\n', rust=lambda s: 'missing')
                self.assertEqual((len(fragen), fragen[0][0], fragen[0][-2:], da, gebaut, self.gemerkt()), (1, 'downloads', ('raytracing', 'fixes'), True, ['laden'], ('yes', 'yes')), z)
                e.shutil.rmtree(self.heim/'nur-lokal')
                gebaut.clear()

    def test_in_der_grossen_liste(self):
        """Muss ohnehin etwas anderes geladen werden, steht sie mit in der Liste, auch beim Update"""
        with mock.patch.multiple(e.Setup, umschalten=lambda s, k: False, werkzeuge=lambda s: None):
            for tun in ('run', 'build'):
                self.merke(raytracing='yes')
                z, fragen, da = self.lauf(tun, 'yes\n', rust=lambda s: 'missing')
                self.assertEqual((len(fragen), fragen[0][0], fragen[0][-1], da), (1, 'downloads', 'fixes', True), z)
                self.assertRegex(next(x['text'] for x in z if x['art'] == 'question'), r'\n- The fixes for water and fog from the original WinMac v[\d.]+ \(water\.rs\), from its author on GitHub, ')
                e.shutil.rmtree(self.heim/'nur-lokal')
            code, z, gebaut = self.setup(antwort='no\n', rust=lambda s: 'missing')
            self.assertEqual((code, gebaut, self.datei.exists()), (4, [], False))
            self.assertIn('the fixes for water and fog. Run Setup again', z[-1]['text'])

    def test_ohne_netz(self):
        """Ohne Netz und mit der falschen Datei: ein klarer Satz, alles andere wird fertig, und das naechste Update versucht es wieder"""
        for self.netz, satz in ((None, 'GitHub could not be reached. The game runs without them, as before. The next update or Setup tries again.'), (b'// etwas anderes', 'not the expected file (wrong checksum)'),
                                (self.QUELLE+b' ', 'wrong checksum')):
            z, fragen, da = self.lauf()
            self.assertEqual((fragen, da, self.datei.exists(), self.original.exists(), self.geladen), ([], False, False, False, 1), z)
            self.assertEqual([(x['id'], satz in x['text']) for x in z if x['art'] == 'you'], [('fixes', True)], z)
            self.assertNotIn('code 6', json.dumps(z))
            self.assertEqual(self.zeile()['stand'], 'optional')
        self.netz = self.QUELLE
        self.assertEqual(self.lauf()[1:], ([], True))

    def test_ohne_rechte(self):
        """Laesst der private Ordner nichts hinein, wird alles andere fertig, und das naechste Update versucht es wieder"""
        self.lauf()
        e.shutil.rmtree(self.datei.parent)
        (self.heim/'nur-lokal').chmod(0o500)
        try:
            z, fragen, da = self.lauf()
        finally:
            (self.heim/'nur-lokal').chmod(0o700)
        self.assertEqual((fragen, da, [(x['id'], 'Permission denied' in x['text']) for x in z if x['art'] == 'you']), ([], False, [('fixes', True)]), z)
        self.assertEqual(self.lauf()[1:], ([], True))

    def test_andere_datei_in_anderer_form(self):
        """Stimmt die Summe, kommt aber etwas anderes heraus, wird nichts geschrieben. Das faengt einen Fehler in unserem eigenen Programm"""
        with mock.patch.object(korrekturen, 'ERGEBNIS', '0'*64):
            z, _, _ = self.lauf()
            self.assertEqual(self.datei.exists(), False)
            self.assertTrue(any(x['art'] == 'you' and 'did not come out as expected' in x['text'] for x in z), z)

    def test_liegt_schon_da(self):
        """Im privaten Ordner oder in einem Original daneben: Dann braucht es kein Netz und keine Frage, auch nach einem Nein"""
        self.netz = None
        for ort in (self.original, self.heim/'original/v0.1.15'/korrekturen.PFAD):
            for vorher in ({}, dict(raytracing='no')):
                self.merke(**vorher)
                ort.parent.mkdir(parents=True, exist_ok=True)
                ort.write_bytes(b'eine andere Fassung')
                self.lauf()
                self.assertFalse(self.datei.exists())
                for p in self.heim.rglob('*.before-*'):
                    p.unlink()
                ort.write_bytes(self.QUELLE)
                z, fragen, da = self.lauf()
                self.assertEqual((fragen, da, self.geladen, ort.read_bytes()), ([], True, 0, self.QUELLE), z)
                self.assertTrue(any(x['text'] == 'Adding the fixes for water and fog of the original WinMac' for x in z), z)
                e.shutil.rmtree(self.datei.parent)
            ort.unlink()

    def leg(self, text, ort=None, gebaut=False):
        p = ort or self.datei
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)
        (p.parent/e.GEBAUT).unlink(missing_ok=True)
        if gebaut:
            e.schreib_json(p.parent/e.GEBAUT, dict(v=1, sha256=e.summe(p)))

    def test_eigene_datei(self):
        """Eine eigene bleibt, wie sie ist, auch wenn sie nichts taugt; dann steht da, warum. Eine von einem frueheren Setup macht der neuen Platz"""
        eigene = korrekturen.schreiben(test_korrekturen.PROGRAMME[:2])
        for text, stand, satz in ((eigene, 'ok', 'Your own file is used.'), (eigene[:-22], 'optional', 'cannot be used: its last line, the sum, is missing'), (eigene.replace('replace 8', 'replace 9'), 'optional', 'cannot be used: line')):
            self.leg(text)
            z, fragen, da = self.lauf()
            self.assertEqual((fragen, self.geladen, self.datei.read_text(), self.zeile()['stand']), ([], 0, text, stand), z)
            self.assertIn(satz, self.zeile()['text'])
            self.assertIn('fixes for water and fog', self.zeile('private')['text'])
            self.assertEqual(any('cannot be used' in x['text'] for x in z), stand != 'ok', z)
        self.leg(eigene, gebaut=True)
        self.assertIn('again for this version', self.zeile()['text'])
        z, fragen, da = self.lauf()
        self.assertEqual((fragen, da, self.geladen, list(self.heim.rglob('*.before-*'))), ([], True, 1, []), z)
        self.assertEqual((self.zeile()['text'], self.zeile('private')['stand']), ('There, from the original WinMac %s.' % korrekturen.MARKE, 'ok'))      # der Ordner original gehoert zum privaten

    def test_privater_ordner(self):
        """Er darf die fertige Datei mitbringen, dann braucht es kein Netz. Was Setup gemacht hat, macht einer eigenen Platz; zwischen zwei eigenen entscheidet der Mensch"""
        eigene, andere = korrekturen.schreiben(test_korrekturen.PROGRAMME[:1]), korrekturen.schreiben(test_korrekturen.PROGRAMME[1:])
        self.netz = None
        with tempfile.TemporaryDirectory() as t:
            dort = Path(t).resolve()/'nur-lokal'
            for hier, da, antwort, soll, fragen, beiseite in (
                    (None, self.text, '', self.text, 0, 0), (None, eigene, '', eigene, 0, 0), ((self.text, True), eigene, '', eigene, 0, 1), ((self.text, True), 'kaputt', '', self.text, 0, 0),
                    ((andere, True), self.text, '', andere, 0, 0), ((eigene, False), self.text, '', eigene, 0, 0), ((eigene, False), andere, 'no\n', eigene, 1, 0), ((eigene, False), andere, 'yes\n', andere, 1, 1)):
                e.shutil.rmtree(self.heim/'nur-lokal', ignore_errors=True)
                if hier:
                    self.leg(hier[0], gebaut=hier[1])
                self.leg(da, dort/'korrekturen/korrekturen.txt', gebaut=da == self.text)
                code, z, _ = self.setup(str(dort), tun='private', antwort=antwort)
                self.assertEqual((code, self.datei.read_text(), sum(x['art'] == 'question' for x in z), len(list(self.heim.rglob('*.before-*')))), (0, soll, fragen, beiseite), (hier, da, z))
                self.assertEqual((self.lauf()[1], self.datei.read_text(), self.geladen), ([], soll, 0)) if (soll, hier) != (andere, (andere, True)) else None
            with mock.patch.object(e.Reden, 'terminal', lambda s: True), mock.patch.object(e.Reden, 'gefragt', lambda *w, **k: self.fail('asked')), redirect_stdout(io.StringIO()):
                e.shutil.rmtree(self.heim/'nur-lokal')
                self.leg(self.text, self.heim/'Downloads/nur-lokal/korrekturen/korrekturen.txt', gebaut=True)
                with mock.patch.object(e, 'such_orte', lambda: [self.heim/'Downloads']):
                    e.Setup(e.Reden()).privat_anbieten()                                                   # nur die Datei, die Setup selbst macht: kein Grund zu fragen

    def test_nur_ein_kleiner_teil_fehlt(self):
        """Nach dem Umschalten sagt Setup, wenn nur die Shader mit Korrekturen oder die gepackte Datei fehlen oder manche schneller gehen. Alles andere sagt weiter die Werkstatt selbst"""
        self.heim.mkdir(parents=True, exist_ok=True)

        def sage(aus, da=True):
            (self.heim/'pfade.json').write_text(json.dumps(dict(hybrid=dict(warmcache='x') if da else dict(exe='x'))))
            gerufen = []
            with mock.patch.object(e, 'lauf', lambda *a, **k: gerufen.append(a) or sp.CompletedProcess(a, 0, aus, '')), redirect_stdout(io.StringIO()) as h:
                e.Setup(e.Reden(True)).rest_der_shader()
            return [(x['art'], x['id'], x['text']) for x in map(json.loads, h.getvalue().splitlines())], [Path(a[3]).name for a in gerufen]
        for art in ('klein', 'schneller'):
            z = json.dumps({'v': 1, 'art': 'status', 'text': 'There is something to do.', art: True})
            self.assertEqual(sage(z), ([('you', 'shaders', 'There is something to do.')], ['werkstatt.py']))
            self.assertEqual(sage(z, da=False), ([], []))              # ohne einen fertigen Speicher gibt es nichts zu ergaenzen
            # startet das Spiel erst danach, sagt es das, und welcher Knopf es ist
            z = json.dumps({'v': 1, 'art': 'status', 'text': 'There is something to do.', art: True, 'noetig': True, 'warum': 'Before you play, this Mac has to make new shaders.'})
            self.assertEqual(sage(z)[0], [('you', 'shaders', 'Before you play, this Mac has to make new shaders. Please click "Make native".')])
        for aus in (json.dumps(dict(v=1, text='x', klein=False)), json.dumps(dict(v=1, text='x')), '', 'kein JSON', '[1]'):
            self.assertEqual(sage(aus)[0], [], aus)

    def test_wann_es_den_kleinen_teil_nennt(self):
        """Nach dem Einrichten, dem Umschalten und einem privaten Ordner, kurz vor dem letzten Satz. Ein Bau allein aendert noch nichts, also sagt er nichts"""
        FSR4.eingerichtet(self)
        self.leg(self.text, self.heim/'dort/nur-lokal/korrekturen/korrekturen.txt', gebaut=True)
        for tun, worte, soll in (('run', (), True), ('build', (), False), ('switch', ('version1',), True), ('private', (str(self.heim/'dort'),), True), ('private', (), False)):
            with mock.patch.object(e.Setup, 'rest_der_shader', lambda s: s.r.sag('you', 'Only a small part is missing.', id='shaders')):
                code, z, _ = self.setup(*worte, tun=tun)
            self.assertEqual((code, z[-1]['art'], [x.get('id') for x in z].count('shaders'), z[-2].get('id') == 'shaders' if len(z) > 1 else False), (0, 'done', int(soll), soll), (tun, worte, z))


class Notizen(Ausgedacht):
    """Die Angaben zum Spiel fuer Series X: acht kleine Dateien des Originals, geholt wie die Korrekturen. Eine eigene titel.toml geht immer vor, und
    Setup legt seine nie an deren Platz. Was GitHub hier hat, ist erfunden."""
    klein_da = False
    lauf, merke, zeile = Korrekturen.lauf, Korrekturen.merke, Korrekturen.zeile

    def setUp(self):
        super().setUp()
        self.heim = Path(os.environ['WINMAC_HYBRID_PFADE']).parent
        self.eigene, self.datei = self.heim/'nur-lokal/titel.toml', self.heim/'nur-lokal/notizen/titel.toml'
        self.text, self.geladen = notizen.umwandeln(*test_notizen.DATEIEN, notizen.bau()), 0
        summe = lambda b: e.hashlib.sha256(b).hexdigest()
        self.dort = {p: x.encode() for (p, _, _), x in zip(notizen.QUELLEN, test_notizen.DATEIEN)}
        self.netz = dict(self.dort)

        def rufe(s, cmd, env, was, echt=e.Setup.rufe):
            ort = 'https://raw.githubusercontent.com/sahib453/WinMac/%s/' % notizen.MARKE
            pfad = cmd[-1].replace(ort, '')
            self.assertEqual((was, cmd[0], cmd[-1], cmd[cmd.index('--proto')+1], cmd[cmd.index('--max-filesize')+1]), ('notes', '/usr/bin/curl', ort+pfad, '=https', len(self.dort[pfad])))
            self.geladen += 1
            if pfad not in self.netz:
                return echt(s, ['/bin/sh', '-c', 'echo "curl: (6) Could not resolve host"; exit 6'], env, was)
            Path(cmd[cmd.index('--output')+1]).write_bytes(self.netz[pfad])
        for m in (mock.patch.multiple(notizen, QUELLEN=tuple((p, len(b), summe(b)) for p, b in self.dort.items()), ERGEBNIS=summe(self.text.encode())),
                  mock.patch.object(Notizen, 'rufe', rufe, create=True), mock.patch.object(e.Mac, 'korrekturen', lambda s: 'eigene')):
            m.start()
            self.addCleanup(m.stop)
        self.merke(raytracing='yes')

    def test_beim_update_ohne_frage(self):
        """Wer schon eingerichtet hat, bekommt sie beim naechsten Update. Der Schritt sagt, was woher kommt"""
        for vorher in (dict(raytracing='yes'), dict(raytracing='no', fixes='yes'), dict(fixes='no', notes='yes')):
            self.merke(**vorher)
            z, fragen, da = self.lauf()
            self.assertEqual((fragen, da, self.geladen, self.eigene.exists()), ([], True, 9, False), z)
            self.assertEqual([x['text'] for x in z if x.get('schritt') == 'notes' and x['art'] == 'step'],
                             ['Adding the title notes for Series X: 9 files of the original WinMac %s (title_fixes.rs, upscaler.rs, play-main-mac.sh, hooks.rs, firstperson.rs, run.rs, prompts.rs, title_controls.rs, vehicle_brake.rs, %s), from its author on GitHub' % (notizen.MARKE, e.groesse(sum(map(len, self.dort.values()))))])
            self.assertEqual((self.zeile('notes'), self.lauf()[1:], self.geladen),
                             (dict(id='notes', name='Title notes for Series X', stand='ok', text='There, from the original WinMac %s.' % notizen.MARKE), ([], True), 0))
            e.shutil.rmtree(self.heim/'nur-lokal')

    def test_wer_nein_gesagt_hat(self):
        """bekommt beim Update nichts geladen und einen Satz dazu. Setup fragt noch einmal, und die Antwort darauf gilt"""
        for vorher in (dict(raytracing='no'), dict(raytracing='yes', fixes='no'), dict(raytracing='yes', fixes='yes', notes='no')):
            self.merke(**vorher)
            z, fragen, da = self.lauf()
            self.assertEqual((fragen, da, self.geladen), ([], False, 0), z)
            self.assertIn('The title notes for Series X are left out, because you did not allow such a download before. Setup asks again.', [x['text'] for x in z])
        with mock.patch.multiple(e.Setup, umschalten=lambda s, k: False):
            for antwort, soll in (('no\n', 'no'), ('yes\n', 'yes')):
                z, fragen, da = self.lauf('run', antwort)
                self.assertEqual((fragen, da, self.geladen, e.lies_json(self.heim/'einrichten.json')['notes']), ([('notes',)], soll == 'yes', 9*(soll == 'yes'), soll), z)
                self.assertEqual(next(x['text'] for x in z if x['art'] == 'question'),
                                 'Download 9 small files (title_fixes.rs, upscaler.rs, play-main-mac.sh, hooks.rs, firstperson.rs, run.rs, prompts.rs, title_controls.rs, vehicle_brake.rs) of the original WinMac %s with its title notes for Series X? This repository does not contain them; without them '
                                 'the game uses its own upscaler with Series X, not FSR 4 or MetalFX, every frame takes 1 to 2 ms longer, there are no first person and no other button symbols, and in a car W is gas only after G. Source: its author on GitHub (github.com), %s.' % (notizen.MARKE, e.groesse(sum(map(len, self.dort.values())))))

    def test_eine_frage_fuer_alles(self):
        """Raytracing, Korrekturen und Notizen: eine Frage, eine Antwort fuer alle drei. In der grossen Liste hat jedes seine Zeile"""
        self.strahlen_da, gebaut = False, []
        with mock.patch.multiple(e.Setup, strahlen_lage=lambda s, nochmal: 'fragen', strahlen_bauen=lambda s, q: gebaut.append('raytracing'), klein_machen=lambda s, n, laden: gebaut.append((n, laden)),
                                 umschalten=lambda s, k: False, werkzeuge=lambda s: None), mock.patch.object(e.Mac, 'korrekturen', lambda s: 'fehlt'):
            for anders, antwort, soll in ((dict(), 'no\n', 'no'), (dict(), 'yes\n', 'yes'), (dict(rust=lambda s: 'missing'), 'yes\n', 'yes')):
                self.merke()
                gebaut.clear()
                z, fragen, _ = self.lauf('run', antwort, **anders)
                text = next(x['text'] for x in z if x['art'] == 'question')
                self.assertEqual((len(fragen), sorted(e.lies_json(self.heim/'einrichten.json').items())), (1, [('fixes', soll), ('notes', soll), ('platz', True), ('raytracing', soll)]), z)
                self.assertEqual(gebaut, [('fixes', True), ('notes', True), 'raytracing'] if soll == 'yes' else [])
                if anders:
                    self.assertEqual(fragen[0][-3:], ('raytracing', 'fixes', 'notes'))
                else:
                    self.assertIn('and 10 small files (water.rs, title_fixes.rs, upscaler.rs, play-main-mac.sh, hooks.rs, firstperson.rs, run.rs, prompts.rs, title_controls.rs, vehicle_brake.rs, v0.1.15) with its fixes for water and fog and its title notes for Series X? This repository does not contain them; '
                                  'without them ray tracing stays off, coloured specks can show at the edges of water and the game uses its own upscaler with Series X, not FSR 4 or MetalFX, every frame takes 1 to 2 ms longer, there are no first person and no other button symbols, and in a car W is gas only after G.', text)
        with mock.patch.multiple(e.Setup, strahlen_lage=lambda s, nochmal: None, umschalten=lambda s, k: False, werkzeuge=lambda s: None):
            self.merke(raytracing='yes')
            z, fragen, da = self.lauf('build', 'yes\n', rust=lambda s: 'missing')
            self.assertEqual((len(fragen), fragen[0][-1], da), (1, 'notes', True), z)
            self.assertRegex(next(x['text'] for x in z if x['art'] == 'question'), r'\n- The title notes for Series X from the original WinMac v[\d.]+ \(title_fixes\.rs, upscaler\.rs, play-main-mac\.sh, hooks\.rs, firstperson\.rs, run\.rs, prompts\.rs, title_controls\.rs, vehicle_brake\.rs\), from its author on GitHub, ')

    def test_aufzaehlung(self):
        """Fehlt nur der Quelltext der Raytracing-Programme, ist die Liste der kleinen Dateien leer"""
        self.assertEqual([e.und(x) for x in ((), ('a',), ('a', 'b'), ('a', 'b', 'c'), iter('ab'))], ['', 'a', 'a and b', 'a, b and c', 'a and b'])

    def test_eigene_geht_vor(self):
        """Hat jemand eine eigene titel.toml, wird nichts gefragt und nichts geladen, und sie bleibt, wie sie ist"""
        with tempfile.TemporaryDirectory() as o:
            (Path(o)/'titel.toml').write_text('woanders')
            for wie in ('nur-lokal', 'pfade.json', '--title'):
                self.merke()
                if wie == 'nur-lokal':
                    self.eigene.parent.mkdir(parents=True)
                    self.eigene.write_text('meine')
                elif wie == 'pfade.json':
                    e.schreib_json(self.heim/'pfade.json', dict(v=1, titel=o))
                code, z, gebaut = self.setup(*['--title', o]*(wie == '--title'))
                self.assertEqual((code, self.geladen, self.datei.exists(), [x for x in z if x['art'] in ('question', 'you') or 'title notes' in x['text']]), (0, 0, False, []), (wie, z))
                if wie == 'nur-lokal':
                    self.assertEqual((self.eigene.read_text(), self.zeile('notes')['text']), ('meine', 'Your own are used.'))
                    self.eigene.unlink()
                (self.heim/'pfade.json').unlink(missing_ok=True)
        self.merke(raytracing='yes')
        e.schreib_json(self.heim/'pfade.json', dict(v=1, titel=o))                                          # dieser Ort ist weg: Dann hilft die geholte, bis er wieder da ist
        self.assertEqual(self.lauf()[1:], ([], True))
        self.eigene.write_text('meine')                                                                      # kommt die eigene spaeter dazu, bleibt die geholte liegen und schadet nicht
        (self.heim/'pfade.json').unlink()
        self.assertEqual((self.lauf()[1:], self.geladen, self.eigene.read_text(), self.zeile('notes')['text']), (([], True), 0, 'meine', 'Your own are used.'))

    def test_ohne_netz(self):
        """Ein klarer Satz, alles andere wird fertig, und das naechste Update versucht es wieder. Was schon geladen ist, wird nicht noch einmal geholt"""
        erste, *andere = self.dort
        for self.netz, geladen, satz in (({}, 1, 'GitHub could not be reached. With Series X the game uses its own upscaler, as before. The next update or Setup tries again.'),
                                         ({erste: b'etwas anderes'}, 1, 'title_fixes.rs is not the expected file (wrong checksum)'), ({erste: self.dort[erste]}, 2, 'GitHub could not be reached.')):
            z, fragen, da = self.lauf()
            self.assertEqual((fragen, da, self.datei.exists(), self.geladen), ([], False, False, geladen), z)
            self.assertEqual([(x['id'], x['text'].startswith('The title notes for Series X are missing for now. '), satz in x['text']) for x in z if x['art'] == 'you'], [('notes', True, True)], z)
            self.assertNotIn('code 6', json.dumps(z))
            self.assertEqual(self.zeile('notes')['stand'], 'optional')
        self.netz = {p: self.dort[p] for p in andere}
        self.assertEqual((self.lauf()[1:], self.geladen, list(self.heim.rglob('*.before-*'))), (([], True), len(andere), []))

    def test_alte_bleiben_ohne_netz(self):
        """Wer schon welche von einer frueheren Fassung hat, behaelt sie, wenn die neuen nicht zu holen sind, und das Spiel nimmt sie weiter. Der Satz sagt genau
        das, und nicht, dass sie fehlen und das Spiel jetzt seinen eigenen Skalierer nimmt"""
        self.datei.parent.mkdir(parents=True)
        self.datei.write_text('alt')
        e.schreib_json(self.datei.with_name(e.GEBAUT), dict(v=1, sha256=e.summe(self.datei)))
        letzte = [*self.dort][-1]
        for self.netz, grund in (({}, 'GitHub could not be reached.'), (dict(self.dort, **{letzte: self.dort[letzte][:9]}), 'The loaded vehicle_brake.rs is not the expected file (wrong checksum). It is not used.')):
            z, fragen, neu = self.lauf()
            self.assertEqual((fragen, neu, self.datei.read_text()), ([], False, 'alt'), z)
            self.assertEqual([x['text'] for x in z if x['art'] == 'you'],
                             ['The title notes for Series X could not be renewed. %s The ones you have go on working, but in a car W is gas only after G. The next update or Setup tries again.' % grund], z)
        self.netz = dict(self.dort)
        self.assertEqual((self.lauf()[1:], self.geladen, list(self.heim.rglob('*.before-*'))), (([], True), 1, []))

    def test_genannt_wird_nur_was_noch_kommt(self):
        """Wer die Angaben von einer frueheren Fassung hat, hat auch deren drei Dateien noch. Geladen werden die fuenf neuen, und nur sie stehen mit ihrer Groesse im
        Schritt und in dem Satz danach"""
        for p in [*self.dort][:3]:
            q = self.heim/'nur-lokal/original'/p
            q.parent.mkdir(parents=True, exist_ok=True)
            q.write_bytes(self.dort[p])
        z, fragen, da = self.lauf()
        self.assertEqual((fragen, da, self.geladen), ([], True, 6), z)
        gross = e.groesse(sum(len(self.dort[p]) for p in [*self.dort][3:]))
        self.assertEqual([x['text'] for x in z if x.get('schritt') == 'notes' and x['art'] == 'step' or x.get('id') == 'loaded'],
                         ['Adding the title notes for Series X: 6 files of the original WinMac %s (hooks.rs, firstperson.rs, run.rs, prompts.rs, title_controls.rs, vehicle_brake.rs, %s), from its author on GitHub' % (notizen.MARKE, gross),
                          'Loaded with this update, from the author of the original WinMac on GitHub: hooks.rs, firstperson.rs, run.rs, prompts.rs, title_controls.rs, vehicle_brake.rs (%s).' % gross], z)

    def test_andere_fassung_des_spiels(self):
        """Nennt unser Programm keine Fassung des Spiels oder kommt etwas anderes heraus, gibt es keine Notiz, sondern einen Satz"""
        with tempfile.TemporaryDirectory() as o:
            (Path(o)/'hooks.rs').write_text('// nichts\n')
            for anders, satz in ((dict(BAU=Path(o)/'hooks.rs'), 'does not say which version of the game the notes are for'), (dict(ERGEBNIS='0'*64), 'did not come out as expected')):
                with mock.patch.multiple(notizen, **anders):
                    z, _, _ = self.lauf()
                    self.assertFalse(self.datei.exists())
                    self.assertTrue(any(x['art'] == 'you' and satz in x['text'] for x in z), z)

    def test_unser_ordner(self):
        """Eine von einem frueheren Setup macht der neuen Platz. Hat dort jemand etwas geaendert, wird es umbenannt, nicht geloescht"""
        for gebaut, beiseite in ((True, []), (False, ['alt'])):
            self.datei.parent.mkdir(parents=True, exist_ok=True)
            self.datei.write_text('alt')
            e.schreib_json(self.datei.with_name(e.GEBAUT), dict(v=1, sha256=e.summe(self.datei) if gebaut else '0'))
            self.assertIn('again for this version', self.zeile('notes')['text'])
            z, fragen, da = self.lauf()
            self.assertEqual((fragen, da, [p.read_text() for p in self.heim.rglob('*.before-*')]), ([], True, beiseite), z)

    def test_privater_ordner(self):
        """Der private Ordner eines anderen Macs bringt nur die eigene titel.toml mit. Was Setup dort geholt hat, holt es hier selbst"""
        with tempfile.TemporaryDirectory() as t:
            dort = Path(t).resolve()/'nur-lokal'
            (dort/'notizen').mkdir(parents=True)
            (dort/'notizen/titel.toml').write_text(self.text)
            self.assertEqual((self.setup(str(dort), tun='private')[0], self.datei.exists()), (1, False))
            (dort/'titel.toml').write_text('meine')
            code, z, _ = self.setup(str(dort), tun='private')
            self.assertEqual((code, z[-1]['found'], self.eigene.read_text(), self.datei.exists()), (0, ['title notes'], 'meine', False), z)

    def test_nie_an_den_platz_der_eigenen(self):
        self.assertEqual((notizen.ORDNER, self.datei), ('notizen', e.Mac({}).notizen_datei))
        self.assertNotEqual(self.datei, self.eigene)
        self.assertNotIn(notizen.ORDNER, eigenes.TEILE)
        self.assertEqual(korrekturen.MARKE, notizen.MARKE)                                                   # eine Frage nennt beide


if __name__ == '__main__':
    unittest.main()
