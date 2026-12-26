# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Session log: Nichts Persoenliches verlaesst den Mac (mit Koederwerten), die Datei bleibt klein, die Zahlen stimmen, und der
Auswerter liest sie.   /usr/bin/python3 -I -B test_protokoll.py"""
import csv
import io
import json
import random
import re
import shutil
import subprocess as sp
import sys
import tempfile
import time
import unittest
import urllib.parse
import zipfile
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import GERAET, STARTER, mac_bauen, spiel_bauen          # noqa: E402
from kern import bericht, lauf, nachher, nebenbei, optionen as o, privat, protokoll, rohlog      # noqa: E402
from kern.orte import Orte                                     # noqa: E402

AUSWERTER = HIER.parents[1]/'logs/analyze.py'
# Die Optionen der ersten Fassung
ERSTE = 'version console controller display output inner fsr4 sharpness raytracing draw_distance pedestrians traffic prewarmed hud log log_level'.split()
MAC = {'<USER>': ['Karla Koeder', 'Karla', 'Koeder', 'kkoeder'], '<MAC NAME>': ['Karlas MacBook Pro', 'Karlas-MacBook-Pro.local', 'Karlas-MacBook-Pro'],
       '<ID>': ['C02KOEDER123', '9A1B2C3D-0000-1111-2222-333344445555'], '<GITHUB>': ['karla-koeder'], '<DISK>': ['Karlas Platte']}
# Erfundene Angaben. Zerschnitten sind sie, damit tools/sauber.py sie nicht fuer echte haelt.
HAUS = '/Users/'+'kkoeder'
KOEDER = [HAUS+'/Library', 'Z:'+HAUS.replace('/', '\\')+'\\Desktop\\x', 'Z:'+HAUS.replace('/', '\\\\')+'\\\\y', '/Users/'+'anderer/Bilder', 'Karlas MacBook Pro',
          'KARLAS-MACBOOK-PRO', 'karla.koeder'+'@beispiel.org', '192.168.178.44', 'fe80::1c2d:3e4f:aabb:ccdd%en0', '2001:db8:0:1:2:3:4:5', 'a4:83:e7:00:11:22',
          'C02KOEDER123', '9A1B2C3D-0000-1111-2222-333344445555', 'https://github.com/karla-koeder/WinMac-Hybrid', 'gh'+'p_abcdefghijklmnopqrstuvwxyz0123456789',
          'github'+'_pat_11ABCDEFG0abcdefghijkl', 'Authorization: Bearer abcdefghijklmnop123456', '"crashReporterKey" : "11112222-3333-4444-5555-666677778888"',
          '"bootSessionUUID" : "12121212-3434-5656-7878-909090909090"', '"deviceIdentifierForVendor" : "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE"',
          '/Volumes/'+'Karlas Platte/Spiel',
          # mit einem Zeichen daran, zwischen Unterstrichen, vor dem Punkt am Satzende, mit :: gekuerzt, klein geschrieben
          'Karlas iPhone', 'kkoeder1', 'Akkoeder', 'com.kkoeders.app', 'at 192.168.178.44.', '_192.168.178.44_', 'log_192.168.178.44_x.txt', '192.168.178.44:8080',
          '2001:db8:85a3::8a2e:370:7334', '2001:db8::1', '_2001:db8:0:1:2:3:4:5_', '_2001:db8::17_', '_fe80::1c2d:3e4f:aabb:ccdd_', '::ffff:192.168.178.44',
          '_a4:83:e7:00:11:22_', '/users/'+'anderer/Bilder', 'C:\\users\\'+'anderer\\x']
DUERFEN = ['WINMAC_OUTPUT=1920x1080', 'frame=1234 ms=52', '27.2.1', 'd3d12.dll', '0.1.1', 'https://github.com/sahib453/WinMac', '12:34:56', 'C:\\users\\crossover\\AppData',
           '/Users/Shared/x', '16.9 GB', '16:9', 'winmac_gpu::pipeline::make', 'abc::def', 'std::fmt::Debug for a::b', 'Version 27.2.1.', '12:34:56.789',
           '1.2.3.4.5', '0x12:0x34', 'frames 10..20']


class Privat(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.TemporaryDirectory()
        self.addCleanup(self.d.cleanup)
        w = Path(self.d.name).resolve()
        self.exe = spiel_bauen(w/'Karlas Spiel (1)')
        self.orte = Orte(dict(spiel=str(self.exe.parent), spiel_exe=self.exe.name), w/'zustand')
        self.sauber = privat.Sauber(self.orte, mac=MAC, haus=HAUS)

    def test_koeder(self):
        verraeter = ('koeder', 'karla', 'anderer', '192.168', 'fe80', '2001:db8', 'a4:83', 'C02', '9A1B', 'ghp_', 'github_pat', 'abcdefghijklmnop', '11112222', 'Platte')
        for k in KOEDER:
            t = self.sauber('vorher '+k+' nachher')
            self.assertFalse([v for v in verraeter if v.lower() in t.lower()], (k, t))
            self.assertTrue(t.startswith('vorher ') and t.endswith('nachher'), t)
            self.assertTrue(self.sauber.reste(k), k)
            self.assertEqual(self.sauber.reste(t), [], t)

    def test_kurze_namen_und_umlaute(self):
        """Ein kurzer Name verschwindet nur fuer sich. Wer wie einer unserer Platzhalter heisst, kann trotzdem packen."""
        s = privat.Sauber(mac={'<USER>': ['Jan Öd', 'Jan', 'user'], '<MAC NAME>': ['Jans Möhre']}, haus=HAUS)
        for text, soll in (('Jan', '<USER>'), ('Jans Mac', '<USER>s Mac'), ('x_jan_1', 'x_<USER>_1'), ('jan42', '<USER>42'), ('January', 'January'), ('Trojan', 'Trojan'),
                           ('jans-mo\u0308hre', '<USER>s-mo\u0308hre'), ('Jan O\u0308d', '<USER>'), ('user=5', 'user=5')):
            self.assertEqual(s(text), soll)
            self.assertEqual(s.reste(s(text)), [])

    def test_wer_wie_sein_mac_heisst(self):
        """Heisst das Konto oder der Mac nur "MacBook", bleibt das Wort stehen. Der Benutzerordner verschwindet trotzdem, und ein Mac mit einem Namen darin auch."""
        class Konto:
            pw_gecos, pw_name = 'MacBook Pro,,,', 'macbook'
        with mock.patch.object(privat.pwd, 'getpwuid', lambda _: Konto), mock.patch.object(privat, '_aus', lambda *b: 'MacBook-Pro-2.local\n' if '--get' in b else ''):
            mac = privat.dieser_mac()
        self.assertEqual((mac['<USER>'], mac['<MAC NAME>']), (['MacBook Pro', 'macbook'], ['MacBook-Pro-2.local']*3))
        haus = '/Users/'+'macbook'
        s = privat.Sauber(mac=mac, haus=haus)
        for text, soll in (('Mac  Apple M4 Max (MacBook Pro 16)', None), ('"model": "MacBook Pro"', None), (haus+'/x', '~/x'), ('C:\\users\\'+'macbook\\x', 'C:~\\x'),
                           ('Z:'+haus.replace('/', '\\')+'\\y', 'Z:~\\y'), (haus+'2/x', '/Users/<USER>/x')):
            self.assertEqual(s(text), soll or text)
            self.assertEqual(s.reste(s(text)), [])
        s = privat.Sauber(mac={'<USER>': ['Max', 'mini', 'macey', 'Pro'], '<MAC NAME>': ['Karlas MacBook Pro', 'macbook-karla']}, haus=HAUS)
        for text in ('Max', 'mini', 'macey', 'Pro', 'Karlas MacBook Pro', 'macbook-karla'):
            self.assertRegex(s('x '+text+' y'), '^x <(USER|MAC NAME)> y$')

    def test_spielpfad_in_jeder_schreibweise(self):
        p = str(self.exe)
        for form in (p, 'Z:'+p.replace('/', '\\'), ('Z:'+p.replace('/', '\\')).replace('\\', '\\\\'), p.replace(' ', '%20'), p.upper()):
            t = self.sauber(form)
            self.assertIn('<GAME', t)
            self.assertNotIn('spiel', t.lower())

    def test_harmloses_bleibt(self):
        for t in DUERFEN:
            self.assertEqual(self.sauber(t), t)


class MitLauf(unittest.TestCase):
    """Ein nachgebauter Mac, dazu Laufordner nach Wunsch."""

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.w = Path(d.name).resolve()
        self.pfade = mac_bauen(self.w)
        self.orte = Orte.lesen(self.pfade)

    def lauf(self, bilder=6000, mhz=(1600, 1600), code=0, stufe='high', name='20261224-100000-000001_Hybrid_1', muell=0, menge=1, zwischen=10**9, jedes=50, leer=.1, gehoben=0, **mehr):
        """Ein Laufordner, wie ihn eine Fahrt hinterlaesst: 20 Bilder je Sekunde, jedes 100. dauert 80 ms, die Karte rechnet 90 %, in `menge` Auftraegen je
        Bild. Ab dem Bild `zwischen` steht vor jedem echten Bild ein erzeugtes (Frame generation). `jedes`: ms je Bild, ausser 50 ohne Ausreisser, `leer`: so lange davon wartet die Karte,
        `gehoben`: nach diesem Bild sagt das Programm, dass die gewaehlte Grenze jetzt gilt, `mehr`: andere Einstellungen."""
        run = self.w/'Laeufe.noindex'/name
        run.mkdir(parents=True)
        t, start = 10**12, 10**12
        z = random.Random(1)
        with (run/'Spiel.log').open('w') as log:
            for i in range(1, bilder+1):
                ms = 80 if i % 100 == 0 and jedes == 50 else jedes
                log.write(menge*('GPUCLOCK 4 %d %d %d %d %d 1\n' % (i, t+10**6, t+int(ms*leer*1e6), t+int(ms*1e6)-1000, t+int(ms*1e6))))
                t += int(ms*1e6)
                if i >= zwischen:
                    log.write('GPUCLOCK g %d %d %d %d %d 1\n' % (i, t-9000, t-5000, t-3000, t))
                log.write('GPUCLOCK p %d %d %d %d %d 1\n' % (i, t-2000, t-900, t, t+10))
                if i == gehoben:
                    log.write('2026-12-24T10:00:00Z  INFO \x1b[2mwinmac_gpu::frame\x1b[0m\x1b[2m:\x1b[0m frame interval raised \x1b[3minterval\x1b[0m\x1b[2m=\x1b[0m8.333ms\n')
                if ms == 80:
                    log.write('2026-12-24T10:00:00Z  WARN \x1b[2mm\x1b[0m: metal hitch: lange frame=%d ms=80 guard_wait_ms=1 submit_ms=2 gpu_ms=70 upload_ms=1 '
                              'new_pipelines=[0, 0]\n' % i)
            log.write('2026-12-24T10:00:01Z  WARN x: nicht da %s/geheim und %s\n' % (HAUS, self.orte.spiel))
            for _ in range(muell):
                log.write('%030x\n' % z.getrandbits(120)*32)
        kopf = 'monotonic_ns fp_B peak_B swap_B compressor_B pressure thermal game_cores background_cores busy_pct'.split()
        sekunden = int((t-start)/1e9)
        with (run/'ram.tsv').open('w') as h:
            h.write('\t'.join(kopf)+'\n'+''.join('%d\t%d\t%d\t0\t0\t1\t0\t4.0\t0.5\t40\n' % (start+i*10**9, 15*2**30, 16*2**30) for i in range(sekunden+1)))
        with (run/'takt.tsv').open('w') as h:
            h.write('monotonic_ns\tgame_cpu_mhz\tgame_fast_core_pct\tgame_cpu_W\tgpu_mhz\tgpu_active_pct\tgpu_W\n')
            h.write(''.join('%d\t4000\t90\t8\t%d\t95\t20\n' % (start+i*10**9, mhz[0]+(mhz[1]-mhz[0])*i//max(sekunden, 1)) for i in range(sekunden+1)))
        with (run/'faeden.tsv').open('w') as h:
            h.write('monotonic_ns\ttid\tname\tcpu_ns\n'+''.join('%d\t7\tRender\t900000000\n' % (start+i*10**9) for i in range(sekunden+1)))
        wahl = dict(o.STANDARD, log='on', log_level=stufe, **mehr)
        (run/'env.json').write_text(json.dumps({'WINMAC_OUTPUT': '1920x1080', 'HOME': HAUS, 'GH_TOKEN': 'ghp_'+'a'*30}))
        (run/'Start.json').write_text(json.dumps(dict(starter='WinMac Hybrid', wahl=wahl, angaben=dict(innen=[1280, 720], ausgabe=[1920, 1080]), geraet=GERAET,
                                                      start_utc='2026-12-24T10:00:00+00:00', monotonic_ns=start, fremdlast={})))
        (run/'Ende.json').write_text(json.dumps(dict(game_exit=code, exit_utc='2026-12-24T10:05:00+00:00', belege=dict(console=True),
                                                     protokoll=dict(schutz=True, innen=[1280, 720], skalierer='FSR 4'), wache=dict(laengste_pause_s=.2, auftraege=1))))
        return run

    def auswerten(self, *worte):
        r = sp.run([sys.executable, '-I', '-B', str(AUSWERTER), *map(str, worte)], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout


class Paket(MitLauf):
    def test_zahlen_stufen_und_auswerter(self):
        a = protokoll.packen(self.lauf(), self.orte, 'Es ruckelt am Strand')
        with zipfile.ZipFile(a['path']) as z:
            namen = set(z.namelist())
            s = json.loads(z.read('summary.json'))
            bilder = list(csv.DictReader(io.StringIO(z.read('frames.csv').decode())))
            alles = b''.join(z.read(n) for n in namen)
        self.assertEqual(namen, {'summary.txt', 'summary.json', 'seconds.csv', 'frames.csv', 'threads.csv', 'buffers.csv', 'game.log'})
        self.assertAlmostEqual(s['performance']['average_fps'], 1000/50.3, 1)
        self.assertAlmostEqual(s['performance']['slowest_1pct_fps'], 12.5, 1)
        self.assertEqual((s['performance']['limited_by'], s['stutters']['by_cause']), ('graphics chip', {'graphics chip': 45}))
        self.assertEqual({b['cause'] for b in bilder if float(b['interval_ms']) > 70}, {'graphics chip'})
        for verraeter in (b'kkoeder', b'ghp_', str(self.w/'spiel').encode()):
            self.assertNotIn(verraeter, alles)
        self.assertIn(b'<GAME>', alles)
        text = self.auswerten(a['path'])
        self.assertIn('Es ruckelt am Strand', text)
        self.assertIn('Limited by the graphics chip', text)
        self.assertIn('Render', text)
        self.assertIn('Nothing unusual', text)
        leise = protokoll.packen(self.lauf(stufe='low', name='20261224-110000-000001_Hybrid_1'), self.orte)
        with zipfile.ZipFile(leise['path']) as z:
            self.assertEqual(set(z.namelist()), {'summary.txt', 'summary.json', 'seconds.csv', 'game.log'})
        v = self.auswerten(a['path'], leise['path'])
        self.assertIn('log_level                        high -> low', v)
        daten = json.loads(self.auswerten('--json', a['path']))[0]
        self.assertEqual(daten['notable'], [])

    def test_echte_und_erzeugte_bilder_getrennt(self):
        """Mit Frame generation bleibt jede Bildrate die der echten Bilder. Die erzeugten stehen daneben, nie darin."""
        ohne = protokoll.packen(self.lauf(name='20261224-120000-000001_Hybrid_1'), self.orte)
        run = self.lauf(zwischen=3001)
        mit = protokoll.packen(run, self.orte)
        zahlen = []
        for a in (ohne, mit):
            with zipfile.ZipFile(a['path']) as z:
                zahlen.append((json.loads(z.read('summary.json'))['performance'], list(csv.DictReader(io.StringIO(z.read('frames.csv').decode()))),
                               list(csv.DictReader(io.StringIO(z.read('seconds.csv').decode())))))
        (p, _, sek), (q, bilder, sek_mit) = zahlen
        gleich = ('frames', 'average_fps', 'slowest_1pct_fps', 'median_ms', 'p99_ms', 'limited_by')
        self.assertEqual([q[n] for n in gleich], [p[n] for n in gleich])
        self.assertNotIn('generated_fps', p)
        self.assertEqual(q['generated_frames'], 3000)                                   # von 4500 gezaehlten echten
        self.assertAlmostEqual(q['generated_fps'], 3000/4500*1000/50.3, 1)
        self.assertEqual([x['generated'] for x in bilder[2990:3010]], ['0']*9+['1']*11)      # das erste Bild hat keinen Abstand
        self.assertEqual([z['fps'] for z in sek], [z['fps'] for z in sek_mit])
        self.assertEqual({z['generated_fps'] for z in sek}, {'0.0'})
        self.assertGreater(float(sek_mit[-3]['generated_fps']), 15)
        self.assertNotIn('Frame generation showed', ohne['summary'])
        self.assertIn('These are real frames. Frame generation showed 13.3 more per second in between.', mit['summary'])
        r = nachher.bildrate(run/'Spiel.log')
        self.assertEqual((r['fps'], r['erzeugt']), (nachher.bildrate(self.w/'Laeufe.noindex/20261224-120000-000001_Hybrid_1/Spiel.log')['fps'], 3000))
        self.assertIn('Generated on top, not real (FPS)', self.auswerten(mit['path']))
        self.assertNotIn('Generated on top', self.auswerten(ohne['path']))

    def test_belege_fuer_zwischenbilder(self):
        """Dass sie gewaehlt waren, beweist nichts. Ist kein erzeugtes Bild fertig geworden, sagt der Starter das, mit dem Grund aus dem Protokoll."""
        p, an = self.w/'x.log', dict(o.STANDARD, frame_generation='on')
        p.write_text('GPUCLOCK p 1 1 1 1 1 1\nwinmac_metal: frame generation makes no frame: no depth and motion\n')
        ja, mehr = nachher.belege(p, an)
        self.assertEqual((ja['frame_generation'], mehr['keine_zwischenbilder']), (False, 'no depth and motion'))
        self.assertNotIn('frame_generation', nachher.belege(p, o.STANDARD)[0])          # aus gewaehlt, mit F10 angeschaltet: kein Fehler
        with p.open('a') as h:
            h.write('GPUCLOCK g 2 1 1 1 1 1\n')
        ja, mehr = nachher.belege(p, an)
        self.assertEqual((ja['frame_generation'], mehr['keine_zwischenbilder']), (True, ''))

    def test_belege_fuer_den_controller(self):
        """Der direkte Weg nimmt inzwischen jeden Controller und heisst darum im Protokoll nicht mehr "the native DualSense". Aeltere Protokolle gelten weiter"""
        p, direkt = self.w/'x.log', ', XInput is never called (WINMAC_CONTROLLER=dualsense)'
        for zeile, soll in (('the native way alone'+direkt, (True, False, False)), ('the native DualSense alone'+direkt, (True, False, False)),
                            ('XInput alone, the native DualSense way does not start (WINMAC_CONTROLLER=xbox)', (False, True, True)),
                            ('the native way takes every controller macOS has, a DualSense first (WINMAC_NATIVE_PADS=any)', (False, False, False))):
            p.write_text('2026-12-26T10:00:00.000Z  INFO winmac_hle::modules::gameinput_controller: controller: %s\n' % zeile)
            self.assertEqual(tuple(nachher.belege(p, dict(o.STANDARD, controller=c))[0]['controller'] for c in ('dualsense', 'xbox', 'keyboard')), soll, zeile)

    def test_notiz_bleibt_sauber(self):
        a = protokoll.packen(self.lauf(bilder=400), self.orte)
        self.assertIn('did not run long enough', a['summary'])
        b = protokoll.notiz_dazu(Path(a['path']), self.orte, 'Schreib an karla'+'@beispiel.org\nzweite Zeile')
        self.assertIn('What happened: Schreib an <EMAIL>', b['summary'])
        self.assertEqual({f['name'] for f in a['files']}, {f['name'] for f in b['files']})

    def test_bleibt_klein_und_nur_zehn(self):
        self.assertEqual(protokoll.ZIP_MAX, 25*2**20)
        self.addCleanup(setattr, protokoll, 'ZIP_MAX', protokoll.ZIP_MAX)
        protokoll.ZIP_MAX = 100_000                                             # hier kleiner, damit die Pruefung kurz bleibt
        a = protokoll.packen(self.lauf(bilder=100, muell=6000), self.orte)      # 6 MB Text, gepackt rund 130 KB
        self.assertLess(a['bytes'], protokoll.ZIP_MAX)
        with zipfile.ZipFile(a['path']) as z:
            self.assertIn(b'MB left out here', z.read('game.log'))
        for i in range(11):
            protokoll.packen(self.lauf(bilder=5, name='20261225-1000%02d-000001_Hybrid_1' % i), self.orte)
        self.assertEqual(len(protokoll.alle(self.orte)), 10)
        self.assertNotIn(a['name'], [p.name for p in protokoll.alle(self.orte)])
        # Bis zum 26.12.2026 hiessen sie winmac-log-... Solche bleiben sichtbar, nach der Zeit geordnet und nicht nach dem Namen
        neu = protokoll.alle(self.orte)[0]
        self.assertRegex(neu.name, r'^hybridmac-log-\d{8}-\d{6}-hybrid-\w+\.zip$')
        alt = neu.with_name('winmac-log-20261225-100009-hybrid-saved.zip')
        alt.write_bytes(neu.read_bytes())
        self.assertEqual([p.name.split('-log-')[1][:15] for p in protokoll.alle(self.orte)], sorted((p.name.split('-log-')[1][:15] for p in neu.parent.glob('*.zip')), reverse=True))
        self.assertIn(alt, protokoll.alle(self.orte))
        alt.unlink()
        self.assertGreater(protokoll.loeschen(self.orte), 0)
        self.assertEqual((protokoll.alle(self.orte), protokoll.unsere_laeufe(self.orte)), ([], []))

    def test_ordner_der_ersten_fassung(self):
        """Nach einem Absturz und einem Update liegt noch ein Laufordner der Fassung davor da. Der Knopf und der naechste Start packen auch ihn.
        Was es damals nicht gab, gilt als Vorgabe."""
        soll = {n: x for n, x in dict(o.STANDARD, log='on', log_level='high').items() if n != 'm5_shaders'}      # die Einstellung hat ein M5 nicht
        for packen in (lambda run: protokoll.packen(run, self.orte), lambda run: lauf.nachholen(self.orte)):
            run = self.lauf(bilder=400, code=5)
            start = json.loads((run/'Start.json').read_text())
            (run/'Start.json').write_text(json.dumps(dict(start, wahl={n: start['wahl'][n] for n in ERSTE}, command=['wine'])))
            packen(run)
            (log,) = protokoll.alle(self.orte)
            with zipfile.ZipFile(log) as z:
                s = json.loads(z.read('summary.json'))
            self.assertEqual((s['profile'], s['settings']), ('Standard', soll))
            log.unlink()
            shutil.rmtree(run, ignore_errors=True)

    def test_fremde_ordner_bleiben(self):
        fremd = self.w/'Laeufe.noindex/20261224-100000-000001_Testmission_1'
        fremd.mkdir(parents=True)
        (fremd/'Start.json').write_text('{}')
        self.assertEqual(protokoll.unsere_laeufe(self.orte), [])
        protokoll.loeschen(self.orte)
        self.assertTrue(fremd.is_dir())


class Benchmark(MitLauf):
    """Der Text fuer andere: die Zahlen aller echten Bilder nach dem Aufwaermen, so geschrieben, wie der Auswerter von MetalWatch VI sie liest."""

    def zip_aendern(self, pfad, tun):
        with zipfile.ZipFile(pfad) as z:
            teile = {n: z.read(n) for n in z.namelist()}
        s = json.loads(teile['summary.json'])
        tun(s, teile)
        with zipfile.ZipFile(pfad, 'w') as z:
            for n, inhalt in dict(teile, **{'summary.json': json.dumps(s).encode()}).items():
                z.writestr(n, inhalt)

    def test_zahlen_und_schreibweise(self):
        run = self.lauf(bilder=9000, stufe='medium', mhz=(1600, 800))
        with (run/'Spiel.log').open('a') as h:
            h.write('GPUCLOCK 4 9001 5 0 0 5 0\n')      # ein Auftrag mit Fehler
        a = protokoll.packen(run, self.orte)
        self.assertEqual((a['benchmark']['reason'], [x['id'] for x in a['benchmark']['scenes']]), ('', list(bericht.SZENEN)))
        r = bericht.machen(Path(a['path']), self.orte, 'world', 'abends am Strand,\n karla'+'@beispiel.org')
        t = r['text']
        gemessen = 9000*50.3/1000-1500*50.3/1000-120         # ohne das Laden, ohne die zwei Minuten
        for stueck in ('fg=OFF', 'commit=unknown', 'Chip: Apple M5 Pro | GPU: 16c | RAM: 24 GB | macOS: 27.2.1', 'what: abends am Strand, <EMAIL>', bericht.SZENEN['world'],
                       'profile: Xbox Series X | res: 1280x720 -> 1920x1080, FSR 4, draw distance 70 %, pedestrians 50 %, traffic 50 % |', 'gpu_errors=1',
                       'duration=%dm n=%d min=19.9 ' % (gemessen//60, gemessen//5.03), ' med=19.9 mean=19.9 >=20:0%', 'native_fps=19.88 median_fps=20.0 frame_ms=50.0 gpu_ms=45.0'):
            self.assertIn(stueck, t)
        zeilen = [z.split() for z in t.split('\n\n')[1].split('\n')[1:]]
        self.assertEqual([z[0] for z in zeilen], ['0', '1', '2', '3', '4'])       # die letzte ist angebrochen
        self.assertEqual({(z[1], z[2], z[3]) for z in zeilen}, {('19.9', '50.0', '90')})
        self.assertEqual(sorted((int(z[4]) for z in zeilen), reverse=True), [int(z[4]) for z in zeilen])       # der Takt faellt, und man sieht es
        # Daran erkennt der Auswerter andere Fassungen, Zwischenbilder und Fehler. Nichts davon darf zufaellig dastehen.
        for falsch in ('winmac', 'macbox', 'frame generation on', 'interpolation', 'cpu_union', 'lock_held', 'working_set', 'bvh', 'code 3', 'code 4'):
            self.assertNotIn(falsch, t.lower())

    def test_mehr_als_30_verlangt_das_spiel_nicht(self):
        """Wer alle 30 Bilder macht, den bremst nur das Spiel selbst, auch wenn die Karte dabei fast voll ist. Der Text sagt es, sonst saehen alle schnellen Macs
        gleich aus. Und er sagt, wenn das Spiel im Benchmark nicht vorn war."""
        zahlen = lambda ms, karte: bericht.zaehlen([(i, int(i*ms*1e6), ms, karte, ms-karte, 0, 5, 0) for i in range(7200)])
        for ms, karte, grenze in ((33.34, 30, '30 FPS limit'), (33.34, 15, '30 FPS limit'), (33.7, 31, '30 FPS limit'), (33.9, 20, '30 FPS limit'), (33.95, 33, 'graphics chip'), (40, 39, 'graphics chip'),
                                  (40, 20, 'processor'), (20, 19, 'graphics chip')):
            self.assertEqual(zahlen(ms, karte)['limited_by'], grenze, (ms, karte))
        s, voll = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']))[0], zahlen(33.34, 29.7)
        t = bericht.text(s, voll, 'world')
        for stueck in ('p5=30.0', '>=30:100%', 'gpu_ms=29.7', 'asks for 30 frames per second and no more'):
            self.assertIn(stueck, t)
        self.assertNotIn('no more', bericht.text(s, s['benchmark'], 'world'))
        for ms, karte, satz in ((33.34, 29.7, 'no more. The graphics chip needed **29.7 of the 33.3 ms** it has for each.'),       # auf der Seite mit dem Ergebnis im Fenster
                                (40, 39, '**39.0 of the 40.0 ms** from one frame to the next. It is what'), (40, 20, '**20.0 of the 40.0 ms** from one frame to the next. The processor is what')):
            self.assertIn(satz, bericht.zahlen(dict(benchmark_run=dict(finished=True), benchmark=zahlen(ms, karte)))['text'])
        for anteil, gesagt in ((None, False), (100, False), (95, False), (94, True), (1, True)):
            t = bericht.text(dict(s, benchmark_run=dict(profile='x', differs=[], finished=True, front_pct=anteil)), voll, 'world')
            self.assertEqual('please note: the game was in front for only %s %% of the time' % anteil in t, gesagt)
            self.assertNotIn('winmac', t.lower())
        self.assertEqual(bericht.nicht_vorn(dict(front_pct=0)), 'the game was never in front, and Game Mode needs that')

    def test_womit_auf_m3_und_m4_gefahren_wurde(self):
        """Die Stufe des Selbstschutzes steht in der Zusammenfassung und im Bericht, mit den Schaltern dazu. Auf anderen Chips und in Logs von frueher steht nichts davon"""
        s, zahlen = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']))[0], bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        schalter = dict(WINMAC_M4_VIS_ALIAS='0', WINMAC_M4_RT_QUEUE2='0', WINMAC_METAL_BUF_HEAP_MB='64')
        for stufe, soll in ((None, ''), (0, 'step 0 of 2: VIS_ALIAS=0'), (1, 'step 1 of 2: VIS_ALIAS=0'), ('own', 'chosen by hand: VIS_ALIAS=0'),
                            (2, 'step 2 of 2: VIS_ALIAS=0, RT_QUEUE2=0, METAL_BUF_HEAP_MB=64')):
            neu = dict(s, guard=dict(s['guard'], step=stufe), switches=dict(s['switches'], **schalter))
            t, kurz = bericht.text(neu, zahlen, 'world'), protokoll.als_text(neu)
            self.assertEqual((re.findall('precautions against hangs, (.*)', t), re.findall('Precaution (.*)', kurz.replace('WINMAC_M4_', '').replace('WINMAC_', ''))), ([soll]*bool(soll),)*2)
            self.assertNotIn('winmac', t.lower())
        alt = dict(s, guard={n: x for n, x in s['guard'].items() if n != 'step'})
        self.assertEqual((s['guard']['step'], 'against hangs' in bericht.text(alt, zahlen, 'world'), 'Precaution' in protokoll.als_text(alt)), (None, False, False))

    def test_strom_und_waerme(self):
        """Strom oder Akku, Energiemodus und Waermestufe am Anfang und am Ende. Ein Lauf von frueher hat nichts davon, und dann steht auch nichts da."""
        batt = "Now drawing from '%s Power'\n -InternalBattery-0 (id=1)\t%s%%; %s; 3:02 remaining present: true\n"
        def mac(batterie, zeilen, warm):
            sagt = {'batt': batterie, '-g': 'Currently in use:\n hibernatemode        3\n'+zeilen, 'com.apple.system.thermalpressurelevel': warm}
            with mock.patch.object(nebenbei, 'ausgabe', lambda *b, zeit=8: sagt[b[-1]]):
                return nebenbei.strom()
        netz = mac(batt % ('AC', 100, 'charged'), ' powermode            2\n womp 1\n', 'com.apple.system.thermalpressurelevel 0\n')
        akku = mac(batt % ('Battery', 63, 'discharging'), ' lowpowermode         1\n', 'com.apple.system.thermalpressurelevel 2\n')
        self.assertEqual((netz, akku), (dict(source='power adapter', battery_pct=100, mode='high power', heat=0), dict(source='battery', battery_pct=63, mode='low power', heat=2)))
        self.assertEqual(mac("Now drawing from 'AC Power'\n", ' powermode 0\n lowpowermode 1\n', ''), dict(source='power adapter', mode='automatic'))       # ohne Akku
        self.assertEqual(mac('', '', ''), {})
        run = self.lauf(bilder=9000)
        s, zahlen = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0], bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        self.assertEqual((s['power'], 'Power: ' in protokoll.als_text(s), 'power: ' in bericht.text(s, zahlen, 'world')), (dict(start={}, end={}), False, False))
        for name, x in (('Start.json', netz), ('Ende.json', akku)):
            (run/name).write_text(json.dumps(dict(json.loads((run/name).read_text()), strom=x)))
        s = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]
        a, z = 'power adapter, energy mode high power, heat level 0', 'battery (63 %), energy mode low power, heat level 2'
        for power, soll in ((s['power'], a+' at the start; '+z+' at the end'), (dict(start=netz, end=netz), a+' at the start and at the end'), (dict(start=akku, end={}), z+' at the start')):
            neu = dict(s, power=power)
            self.assertEqual((re.findall('(?m)^Power: (.*)$', protokoll.als_text(neu)), re.findall('(?m)^power: (.*)$', bericht.text(neu, zahlen, 'world'))), ([soll],)*2)
        self.assertNotIn('Power: ', protokoll.als_text({n: x for n, x in s.items() if n != 'power'}))

    def test_eine_andere_grenze(self):
        """Erkannt wird nur die eingestellte. Ohne Grenze gibt es keine des Spiels mehr, dafuer die des Bildschirms, bei 60 oder 120 und nur, wenn die Karte Zeit hat."""
        bilder = lambda ms, karte, n=9000, menge=5: [(i, int(i*ms*1e6), ms, karte, ms-karte, 0, menge, 0) for i in range(n)]
        for ziel, faelle in ((40, ((25., 24.5, '40 FPS limit'), (25.3, 10, '40 FPS limit'), (25.45, 25, 'graphics chip'), (25.6, 10, 'processor'), (33.34, 20, 'processor'), (33.34, 33, 'graphics chip'))),
                             (60, ((16.67, 16, '60 FPS limit'), (16.67, 5, '60 FPS limit'), (16.96, 16.9, 'graphics chip'), (17.2, 8, 'processor'), (25, 10, 'processor'), (33.34, 20, 'processor'))),
                             (None, ((16.67, 10, 'the screen'), (16.9, 10, 'the screen'), (8.33, 5, 'the screen'), (16.67, 16, 'graphics chip'), (8.33, 8, 'graphics chip'), (17.1, 10, 'processor'),
                                     (16.3, 10, 'processor'), (20, 10, 'processor'), (33.34, 15, 'processor'), (33.34, 30, 'graphics chip'), (25, 20, 'processor'))),
                             (30, ((33.34, 30, '30 FPS limit'), (25, 10, 'processor'), (16.67, 10, 'processor')))):
            for ms, karte, grenze in faelle:
                self.assertEqual(protokoll.werte(bilder(ms, karte), ziel)['limited_by'], grenze, (ziel, ms, karte))
        self.assertEqual(protokoll.werte(bilder(33.34, 30)), protokoll.werte(bilder(33.34, 30), 30))
        # Menues bleiben bei 30. In den Zahlen stehen sie, aber sie sagen nichts darueber, was in der Welt bremst
        pause = bilder(33.34, 4, 3000, 4)
        z = bericht.zaehlen(bilder(16.67, 10)+pause, (), 60)
        self.assertEqual((z['limited_by'], round(z['average_fps'])), ('60 FPS limit', 48))
        self.assertEqual(bericht.ergebnis(z), '48.0 FPS on average, 60.0 in the median')
        self.assertEqual([protokoll.werte(bilder(ms, karte)+pause, None)['limited_by'] for ms, karte in ((20, 19), (20, 10), (8.33, 5))], ['graphics chip', 'processor', 'the screen'])
        # Die erste gute Minute in der Welt laeuft noch mit 30
        anlauf = [x for x in bilder(33.34, 29) if 1500 <= x[0] < 3600]
        self.assertEqual([protokoll.werte(anlauf+bilder(16.67, 10)[3600:], ziel)['limited_by'] for ziel in (60, None)], ['60 FPS limit', 'the screen'])
        self.assertEqual(protokoll.werte(bilder(16.67, 10, menge=2), 60)['limited_by'], '60 FPS limit')       # keine Welt zu sehen: dann zaehlen alle
        # Wer vorher aufhoert, den haben noch die 30 des Spiels gebremst und nicht der Prozessor
        self.assertEqual([protokoll.werte(bilder(ms, 20, 3700), ziel)['limited_by'] for ms in (33.34, 40) for ziel in (40, 60, None)], ['30 FPS limit']*3+['processor']*3)

    def test_alte_logs_sind_30(self):
        for wahl, soll in (({}, 30), (dict(frame_rate='30'), 30), (dict(frame_rate='40'), 40), (dict(frame_rate='60'), 60), (dict(frame_rate='max'), None),
                           (dict(frame_rate='60', version='original'), 30)):       # das Original hat die Einstellung nicht
            self.assertEqual(bericht.ziel(wahl), soll, wahl)
        self.assertEqual((bericht.andere_grenze({}), bericht.andere_grenze(dict(frame_rate='30'))), ([], []))

    def test_die_grenze_steht_dabei(self):
        """Wer vergleicht, muss wissen, dass die Bildrate nicht bei 30 enden musste. Und umgekehrt: Bei 30 steht davon nichts da."""
        gewaehlt = 'frame limit: %d FPS, set in the starter; the game itself asks for 30'
        for nr, (rate, jedes, leer, grenze, satz, kurz, schneller, liest) in enumerate((
                ('30', 33.34, .1, '30 FPS limit', '', 'the limit of the game', 'the game itself asks for 30 frames per second and no more, so this Mac may be faster', 'Runs at the 30 FPS limit.'),
                ('40', 25., .1, '40 FPS limit', gewaehlt % 40, 'the limit you chose', '40 frames per second is the limit you chose, so this Mac may be faster', 'Runs at the 40 FPS limit.'),
                ('60', 16.667, .1, '60 FPS limit', gewaehlt % 60, 'the limit you chose', '60 frames per second is the limit you chose, so this Mac may be faster', 'Runs at the 60 FPS limit.'),
                ('max', 16.667, .5, 'the screen', 'no frame limit', 'the limit of the screen', 'the screen shows no more frames per second, so this Mac may be faster', 'Limited by the screen.'),
                ('max', 20., .1, 'graphics chip', 'no frame limit', '', '', 'Limited by the graphics chip.'))):
            run = self.lauf(bilder=int(400000/jedes), name='20261224-10000%d-000001_Hybrid_1' % nr, stufe='medium', menge=4, jedes=jedes, leer=leer, frame_rate=rate)
            p = Path(protokoll.packen(run, self.orte)['path'])
            s, text, _ = protokoll.lesen(p)
            r = bericht.machen(p, self.orte, 'world')
            metrik = urllib.parse.parse_qs(urllib.parse.urlsplit(r['link']).query)['metrics'][0]
            self.assertEqual((s['performance']['limited_by'], s['benchmark']['limited_by']), (grenze, grenze), rate)
            self.assertIn('limited by: '+grenze+'\n', r['text'])
            self.assertEqual('limited by: %s\n  %s\n' % (grenze, satz) in text, bool(satz), text)
            self.assertEqual((r['text'].count('\n'+satz+'\n'), metrik.endswith('frame generation off, '+satz)) if satz else ('frame limit' in r['text'], 'limit' in metrik),
                             (1, True) if satz else (False, False), r['text'])
            self.assertEqual(('Menus count too, and they always run at 30.' in r['text'], bericht.ANFANG in text), (bool(satz),)*2)
            self.assertEqual('may be faster' in r['text'], bool(schneller))
            self.assertIn(schneller, r['text'])
            self.assertEqual(r['line'].partition('median')[2], ', '+kurz if kurz else '')
            if satz:        # wer den Text mit einem Programm liest, findet zuerst die Bildrate
                self.assertLess(r['text'].index('native_fps='), r['text'].index(satz))
            aus = self.auswerten(p)
            self.assertIn('\n'+liest+'\n', aus)
            self.assertEqual([z for z in aus.split('\n') if 'rame limit' in z], [satz[0].upper()+satz[1:]+'.'] if satz else [])
            self.assertEqual(json.loads(self.auswerten('--json', p))[0]['frame_limit'], None if rate == 'max' else int(rate))
        alt = protokoll.alle(self.orte)[-1]     # das mit 30. So sieht eines aus, das die Einstellung noch nicht kannte
        self.zip_aendern(alt, lambda s, teile: s['settings'].pop('frame_rate'))
        self.assertRegex(self.auswerten(alt, p), r'frame_rate +30 -> max')
        self.assertIn('Runs at the 30 FPS limit.', self.auswerten(alt))
        self.assertEqual(bericht.machen(alt, self.orte, 'world')['line'], '30.0 FPS on average, 30.0 in the median, the limit of the game')

    def test_ab_wann_die_andere_grenze_galt(self):
        """Das steht im Log des Spiels, meist lange vor dem spaetesten Bild. Eine kurze Sitzung ohne Grenze, in der die Karte voll war, hing nicht an den 30"""
        for nr, (gehoben, grenze) in enumerate(((0, '30 FPS limit'), (2071, 'graphics chip'), (3200, '30 FPS limit'))):      # 3200: danach kamen zu wenige Bilder
            run = self.lauf(bilder=3300, name='20261224-12000%d-000001_Hybrid_1' % nr, stufe='medium', menge=4, jedes=32.5, leer=.03, gehoben=gehoben, frame_rate='max')
            self.assertEqual(protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]['performance']['limited_by'], grenze)

    def test_eine_grenze_die_nie_stieg(self):
        """Sagt das Log des Spiels, dass die gewaehlte Grenze nie galt, haben die 30 des Spiels gebremst. Dass sie nicht galt, steht dabei"""
        for nr, (belege, grenze) in enumerate(((dict(frame_rate=False), '30 FPS limit'), (dict(frame_rate=True), 'processor'), ({}, 'processor'))):
            run = self.lauf(bilder=12000, name='20261224-11000%d-000001_Hybrid_1' % nr, stufe='medium', menge=4, jedes=33.34, leer=.4, frame_rate='60')
            ende = json.loads((run/'Ende.json').read_text())
            (run/'Ende.json').write_text(json.dumps(dict(ende, belege=dict(console=True, **belege))))
            p = Path(protokoll.packen(run, self.orte)['path'])
            s, text, _ = protokoll.lesen(p)
            self.assertEqual(s['performance']['limited_by'], grenze)
            self.assertIn('limited by: %s\n  frame limit: 60 FPS, set in the starter; the game itself asks for 30\n  %s\n' % (grenze, bericht.ANFANG), text)
            self.assertEqual("Not confirmed by the game's log: Frame rate" in text, belege.get('frame_rate') is False)

    def test_pause_am_ende_ist_nicht_langsamer(self):
        """Menues bleiben bei 30. Wer mit 60 spielt und zum Schluss darin steht, dessen Spiel wurde nicht langsamer. Wird es wirklich langsamer, ist die Karte voll."""
        p = Path(protokoll.packen(self.lauf(bilder=24000, stufe='medium', menge=4, jedes=16.667, frame_rate='60'), self.orte)['path'])

        def ende(fps, voll, rate):
            def tun(s, teile):
                s['settings']['frame_rate'] = rate
                kopf, *z = csv.reader(io.StringIO(teile['seconds.csv'].decode()))
                for x in z[-90:]:
                    x[kopf.index('fps')], x[kopf.index('gpu_busy_pct')] = fps, voll
                teile['seconds.csv'] = protokoll.tabelle(kopf, z).encode()
            self.zip_aendern(p, tun)
            return 'It gets slower over time' in self.auswerten(p)
        self.assertEqual([ende(*x) for x in ((30., 13., '60'), (30., 13., 'max'), (30., 97., '60'), (45., 97., 'max'), (30., 13., '30'))], [False, False, True, True, True])

    def test_oeffentlich_ohne_das_spiel(self):
        """Nach dem eingebauten Benchmark kommt das Paket in eine Meldung, die jeder lesen kann: ohne game.log, ohne die Namen anderer Programme. Wurde er
        nicht fertig, ist es ein gewoehnliches Log. Zu einer eigenen Sitzung gehoert nur der Text."""
        def fahrt(name, bilder, fest):
            run = self.lauf(bilder=bilder, name=name, menge=5 if fest else 1)       # so viele sind es in der Welt
            start = json.loads((run/'Start.json').read_text())
            start.update(fremdlast=dict(summe_kerne=1.5, programme={'Mein Tagebuch': 1.4}), **dict(benchmark=dict(profile='x', differs=[])) if fest else {})
            (run/'Start.json').write_text(json.dumps(start))
            p = Path(protokoll.packen(run, self.orte)['path'])
            with zipfile.ZipFile(p) as z:
                return p, set(z.namelist()), json.loads(z.read('summary.json')), b''.join(z.read(n) for n in z.namelist())
        p, namen, s, alles = fahrt('20261224-100000-000001_Hybrid_1', 6100, True)
        self.assertEqual((namen, s['benchmark_run']['finished'], s['other_programs']),
                         ({'summary.txt', 'summary.json', 'seconds.csv', 'frames.csv', 'threads.csv', 'buffers.csv'}, True, dict(summe_kerne=1.5)))
        self.assertNotIn(b'Tagebuch', alles)
        z = protokoll.angaben(p)['benchmark']['numbers']            # die Strasse und die Tabelle im Fenster
        self.assertEqual((z['chip'], z['next'], len(z['rows']), z['rows'][0]), (45.0, 50.0, 4, [19.9, 50.0, 90]))
        r = bericht.machen(p, self.orte, '')
        self.assertTrue(r['attach'])
        self.assertIn('Please drag this file in here', urllib.parse.unquote(r['issue']))
        self.assertIn('To repeat it: this commit (its save works until 14 Jan 2027), shaders prepared', r['text'])
        self.zip_aendern(p, lambda s, teile: s['switches'].update(WINMAC_CLOCK_START='1'))      # die Uhr im Spiel steht fest: Er laeuft nie ab
        self.assertIn('To repeat it: this commit, shaders prepared', bericht.machen(p, self.orte, '')['text'])
        self.assertIn('Limited by the graphics chip', self.auswerten(p))
        for name, bilder, fest in (('20261224-110000-000001_Hybrid_1', 400, True), ('20261224-120000-000001_Hybrid_1', 9000, False)):
            p, namen, s, alles = fahrt(name, bilder, fest)
            self.assertIn('game.log', namen)
            self.assertIn(b'Tagebuch', alles)
            self.assertIsNone(protokoll.angaben(p)['benchmark']['numbers'])
        r = bericht.machen(p, self.orte, 'world')
        self.assertFalse(r['attach'])
        self.assertNotIn('drag', urllib.parse.unquote(r['issue']))

    def test_eigene_aenderungen_am_quelltext(self):
        """Sie haengen am Commit, und der Text verschweigt sie nicht: Mit dem Commit allein bekaeme niemand dieselben Zahlen."""
        p = Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path'])
        for stand, satz in (('abc'*4, 'To repeat it: this commit, these settings'), ('abc'*4+'-1a2b3c', 'To repeat it: this commit, with the changes of its own it ran with, these')):
            self.zip_aendern(p, lambda s, teile: s['version'].update(commit=stand))
            t = bericht.machen(p, self.orte, 'world')['text']
            self.assertIn('commit=%s source' % stand, t)
            self.assertIn(satz, t)

    def test_was_im_ergebnis_steht(self):
        """Wer am Anschlag des Spiels ankommt, liest es gleich in der ersten Zeile. Und der Skalierer des Spiels heisst so, dass ihn auch andere verstehen."""
        for ms, karte, satz in ((33.34, 29.7, '30.0 FPS on average, 30.0 in the median, the limit of the game'), (34.5, 20, '29.0 FPS on average, 29.0 in the median'),
                                (33.34*.9, 29.9, '33.3 FPS on average, 33.3 in the median')):
            self.assertEqual(bericht.ergebnis(bericht.zaehlen([(i, int(i*ms*1e6), ms, karte, ms-karte, 0, 5, 0) for i in range(7200)])), satz)
        self.assertEqual(bericht.ergebnis({}), '')
        p = Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path'])
        self.zip_aendern(p, lambda s, teile: s.update(upscaler='game'))
        self.assertIn("1920x1080, the game's own upscaler, draw", bericht.machen(p, self.orte, 'world')['text'])

    def test_m5_beschleunigungen_stehen_dabei(self):
        """Im Log nur auf M3 und M4, denn sonst gibt es die Einstellung nicht. Im Text fuer andere nur, wenn sie an ist. In aelteren Logs fehlt sie, dort war sie aus"""
        pfade = []
        for nr, (familie, wert, soll) in enumerate(((1010, 'off', None), (1009, 'off', 'off'), (1009, 'on', 'on'))):
            run = self.lauf(bilder=9000, stufe='low', name='20261224-10000%d-000001_Hybrid_1' % nr, m5_shaders=wert)
            p = run/'Start.json'
            p.write_text(json.dumps(dict(json.loads(p.read_text()), geraet=dict(GERAET, familie=familie))))
            a = protokoll.packen(run, self.orte)
            pfade.append(Path(a['path']))
            self.assertEqual(protokoll.lesen(pfade[-1])[0]['settings'].get('m5_shaders'), soll)
            self.assertEqual('M3/M4 Experimental Shader Speedup' in a['summary'], soll is not None)
            self.assertEqual('prepared shaders, M3/M4 Experimental Shader Speedup on\n' in bericht.machen(pfade[-1], self.orte, 'world')['text'], wert == 'on')
        self.zip_aendern(pfade[1], lambda s, teile: s['settings'].pop('m5_shaders'))
        self.assertRegex(self.auswerten(*pfade[1:]), r'm5_shaders +off -> on')

    def test_logs_der_fassung_davor(self):
        """Sie haben die Zahlen nicht in der Zusammenfassung und keine Spalte fuer erzeugte Bilder, aber eine Zeile je Bild."""
        a = protokoll.packen(self.lauf(bilder=9000, stufe='medium', mhz=(1600, 800)), self.orte)
        p = Path(a['path'])
        neu = bericht.machen(p, self.orte, 'cell')

        def frueher(s, teile):
            del s['benchmark'], s['gpu_errors'], s['mac']['model_id']
            teile['frames.csv'] = b'\n'.join(z.rsplit(b',', 1)[0] for z in teile['frames.csv'].split(b'\n'))
        self.zip_aendern(p, frueher)
        self.assertEqual(protokoll.angaben(p)['benchmark']['reason'], '')
        self.assertEqual(bericht.machen(p, self.orte, 'cell')['text'].split('\n')[7:9], neu['text'].split('\n')[7:9])
        self.zip_aendern(p, lambda s, teile: teile.pop('frames.csv'))
        self.assertIn('no line per frame', protokoll.angaben(p)['benchmark']['reason'])

    def test_was_keinen_gibt(self):
        kurz = protokoll.packen(self.lauf(bilder=6000), self.orte)
        self.assertIn('Too short', kurz['benchmark']['reason'])
        mit = protokoll.packen(self.lauf(bilder=9000, name='20261224-110000-000001_Hybrid_1'), self.orte)
        self.zip_aendern(mit['path'], lambda s, teile: s['settings'].update(frame_generation='on'))
        self.assertIn('Frame generation was on', protokoll.angaben(Path(mit['path']))['benchmark']['reason'])
        for a, szene in ((kurz, 'world'), (mit, 'world')):
            with self.assertRaises(ValueError):
                bericht.machen(Path(a['path']), self.orte, szene)
        # ohne Aufzeichnung je Bild reicht es auch, aber ohne Szene nicht
        leise = Path(protokoll.packen(self.lauf(bilder=9000, stufe='low', name='20261224-120000-000001_Hybrid_1'), self.orte)['path'])
        self.assertIn('native_fps=19.88', bericht.machen(leise, self.orte, 'water')['text'])
        with self.assertRaisesRegex(ValueError, 'which scene'):
            bericht.machen(leise, self.orte, '')

    def test_formular(self):
        """Der Link fuellt jedes Feld aus und bleibt kurz genug fuer GitHub, auch nach Stunden und mit einer Notiz voller Bildchen."""
        p, stand = Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']), 'abc'*4
        self.zip_aendern(p, lambda s, teile: s['version'].update(commit=stand))
        for notiz, ganz in (('', True), ('\u6d77'*200, False)):
            r = bericht.machen(p, self.orte, 'street', notiz)
            self.assertLessEqual(len(urllib.parse.quote(r['link'], safe='')), 6845)      # so lang war die laengste Adresse, die GitHubs Anmeldeseite noch nahm
            teile = urllib.parse.urlsplit(r['link'])
            f = {k: v[0] for k, v in urllib.parse.parse_qs(teile.query, strict_parsing=True).items()}
            self.assertEqual((teile.netloc, teile.path), ('github.com', '/metalwatch-vi/metalwatch-vi.github.io/issues/new'))
            self.assertEqual((f['template'], f['profile'], f['scene'], f['ray_tracing'], f['track']),
                             ('benchmark_report.yml', 'Xbox Series X', bericht.SZENEN['street'], bericht.STRAHLEN['on'], bericht.ART))
            self.assertEqual(f['title'], '[Mac Test] HybridMac on M5 Pro / 24 GB: Prologue, 19.9 native FPS')
            self.assertTrue(f['source_url'].endswith('/HybridMac (commit %s)' % stand[:7]))
            self.assertIn('19.9 native FPS avg, 20.0 median (50.0 ms)', f['metrics'])
            self.assertIn('commit='+stand, f['notes'])
            self.assertEqual('minute' in f['notes'], ganz)
        lang = bericht.messen([(i, i*33*10**6, 33.3, 30., 3.3, 0, 1, 0) for i in range(3*108000)])
        self.assertEqual((len(lang['rows']), lang['minutes_per_row'], lang['windows']['n']), (12, 15, (3*108000-1500-3604)//151))        # 151 Bilder sind fuenf Sekunden

    def test_im_terminal(self):
        a = protokoll.packen(self.lauf(bilder=9000), self.orte)
        r = sp.run([sys.executable, '-I', '-B', str(HIER/'bausteine.py'), str(STARTER), '--pfade', str(self.pfade), 'logs', 'report', a['name'], '--scene', 'menu',
                    '--text=- nur das Menue', '--json'], capture_output=True, text=True)
        z = json.loads(r.stdout.strip().split('\n')[-1])
        self.assertEqual((r.returncode, z['name']), (0, 'hybridmac-benchmark-20261224-100000.txt'), r.stderr)
        self.assertIn('what: - nur das Menue', z['text'])


class LangeSitzung(MitLauf):
    """Das rohe Protokoll darf waehrend des Spiels nicht ueber seine Grenze wachsen. Hier mit einer kleinen Grenze."""

    def setUp(self):
        super().setUp()
        for name, wert in (('HOECHSTENS', 2*2**20), ('KOPF', 2**19), ('ENDE', 2**19)):
            self.addCleanup(setattr, rohlog, name, getattr(rohlog, name))
            setattr(rohlog, name, wert)

    def test_grenze(self):
        self.doCleanups()       # die echten Werte
        self.assertLessEqual(rohlog.HOECHSTENS, 200*2**20)
        self.assertLess(rohlog.KOPF+rohlog.ENDE, rohlog.HOECHSTENS)

    def test_neben_einem_schreibenden_programm(self):
        p = self.w/'Spiel.log'
        schreiber = 'import sys, time\nfor i in range(200000):\n    sys.stdout.write("Zeile %07d %s\\n" % (i, "x"*40))\n    i % 2000 or time.sleep(.01)\n'
        with p.open('xb') as h:
            job = sp.Popen([sys.executable, '-I', '-S', '-c', schreiber], stdout=h)
        gekuerzt, groesste = 0, 0
        while job.poll() is None:
            gekuerzt += rohlog.kuerzen(p)
            groesste = max(groesste, p.stat().st_blocks*512)
            time.sleep(.02)
        self.assertEqual((job.returncode, p.stat().st_size), (0, 200000*55))
        self.assertGreater(gekuerzt, 1)
        self.assertLess(groesste, 6*2**20)
        weg = rohlog.glaetten(p)
        zeilen = p.read_bytes().split(b'\n')
        self.assertLess(p.stat().st_size, 6*2**20)
        self.assertGreater(weg, 4*2**20)
        schnitt = [i for i, z in enumerate(zeilen) if z.startswith(rohlog.LUECKE)]
        self.assertEqual(len(schnitt), 1)
        davor, danach = zeilen[:schnitt[0]-1], zeilen[schnitt[0]+1:-1]      # davor ist die letzte Zeile angeschnitten
        nummern = lambda z: [int(x.split()[1]) for x in z]
        self.assertEqual(nummern(davor), list(range(len(davor))))
        self.assertEqual(nummern(danach), list(range(200000-len(danach), 200000)))
        self.assertEqual(rohlog.glaetten(p), 0)         # jetzt ist es eine gewoehnliche Datei

    def test_die_zahlen_bleiben_richtig(self):
        run = self.lauf(bilder=20000)
        self.assertTrue(rohlog.kuerzen(run/'Spiel.log'))
        a = protokoll.packen(run, self.orte)
        with zipfile.ZipFile(a['path']) as z:
            s, text = json.loads(z.read('summary.json')), z.read('game.log')
            bilder = list(csv.DictReader(io.StringIO(z.read('frames.csv').decode())))
            sek = list(csv.DictReader(io.StringIO(z.read('seconds.csv').decode())))
        self.assertGreater(s['left_out_MB'], .5)
        self.assertIn('were left out', a['summary'])
        self.assertIn(rohlog.LUECKE, text)
        self.assertLess(max(float(b['interval_ms']) for b in bilder), 90)       # die Luecke ist kein Ruckler
        self.assertAlmostEqual(s['performance']['average_fps'], 1000/50.3, 1)
        self.assertAlmostEqual(nachher.bildrate(run/'Spiel.log')['fps'], 1000/50.3, 1)
        leer = [i for i, z in enumerate(sek) if z['fps'] == '']
        self.assertEqual(leer, list(range(leer[0], leer[-1]+1)))                # ein Stueck am Stueck
        self.assertFalse([z for z in sek[2:-2] if z['fps'] not in ('',) and float(z['fps']) < 10])
        self.assertTrue(all(z['memory_GB'] for z in sek))
        p, vorher = run/'Spiel.log', nachher.bildrate(run/'Spiel.log')
        p.write_bytes(p.read_bytes().replace(rohlog.LUECKE, rohlog.LUECKEN[1]))     # dieselbe Fahrt, aufgezeichnet von einer Fassung vor dem neuen Namen
        self.assertEqual(nachher.bildrate(p), vorher)
        with zipfile.ZipFile(protokoll.packen(run, self.orte)['path']) as z:
            alt = json.loads(z.read('summary.json'))
        self.assertEqual((alt['left_out_MB'], alt['performance']), (s['left_out_MB'], s['performance']))


class Gebremst(unittest.TestCase):
    """Hat macOS die Grafikkarte im Spiel gebremst, steht es nach dem Spiel da"""

    def liste(self, langsam, weg=()):
        """100 Fenster zu 10 s, 30 Bilder je Sekunde. In den Fenstern `langsam` dauert alles doppelt so lang, die Fenster `weg` fehlen."""
        aus = []
        for nr in (nr for nr in range(100) if nr not in weg):
            mal = 2 if nr in langsam else 1
            for i in range(300//mal):
                a = 1+(nr*300+i*mal)*10**9//30
                aus += [(a, a+30*10**6*mal, False), (a+30*10**6*mal, a+30_700_000*mal, True)]
        return aus

    def test_die_regel(self):
        r = nachher.gebremst
        self.assertEqual(r(self.liste({60, 61, 62})), dict(ab_s=600, mal=2.0))
        self.assertEqual(r(self.liste(range(60, 100))), dict(ab_s=600, mal=2.0))
        for langsam, weg in (((), ()), ({60, 61}, ()), ({49, 60, 61}, range(50, 60)), (range(100), ())):      # kurz; um eine Luecke herum; von Anfang an gleich
            self.assertEqual(r(self.liste(langsam, weg)), {}, (langsam, weg))
        self.assertEqual(r([]), {})
        # Nur eine wirkliche Bremse verlaengert alles im selben Mass. Zwischenbilder (F10), ein groesseres Fenster oder ein zweites Programm tun es nicht.
        laenger = lambda langsam: [(a, b+20*10**6*(p and 600 <= a//10**9 < 630), p) for a, b, p in self.liste(langsam)]
        self.assertEqual((r(laenger(())), r(laenger({60, 61, 62}))), ({}, {}))
        self.assertEqual(r([(a, a+(b-a)*(1 if p else 2)//(1 if p else 4), p) for a, b, p in self.liste({60, 61, 62})]), {})      # die Karte hatte nichts zu tun

    def test_aus_dem_protokoll(self):
        """Dort stehen die Auftraege nach ihrem Ende, manche ueberschneiden sich, und einer kann misslungen sein."""
        with tempfile.TemporaryDirectory() as d:
            p, liste = Path(d)/'Spiel.log', self.liste({60, 61, 62})
            zeile = lambda a, b, art, gut=1: 'GPUCLOCK %s 7 %d %d %d %d %d\n' % (art, a, a, b, b, gut)
            p.write_text('etwas anderes\n'+zeile(1, 9, 'x', 0)+''.join(zeile(a, b, 'p' if q else '4') for a, b, q in sorted(liste, key=lambda x: x[1])))
            self.assertEqual(list(nachher.auftraege(p)), liste)
            self.assertEqual(nachher.gebremst(nachher.auftraege(p)), dict(ab_s=600, mal=2.0))
            p.write_text(zeile(20, 25, '4')+zeile(10, 30, '4'))
            self.assertEqual(list(nachher.auftraege(p)), [(10, 30, False), (20, 25, False)])
            p.write_text('')
            self.assertEqual(list(nachher.auftraege(p)), [])

    def test_der_satz(self):
        def saetze(**mehr):
            with mock.patch.object(lauf.wache, 'sagen') as s:
                lauf.abschluss(None, dict(o.STANDARD, **mehr), dict(wache=dict(bilder=9), gebremst=dict(ab_s=130, mal=1.8)))
            return ' '.join(x[0][0] for x in s.call_args_list)
        self.assertIn('From minute 3 on the graphics chip needed 1.8 times as long', saetze())
        self.assertIn('choose Screen: Window', saetze())
        self.assertNotIn('choose Screen', saetze(display='window')+saetze(display='fullscreen'))


class Hochladen(unittest.TestCase):
    """Mit einem nachgestellten gh. Es darf nur in ein eigenes, privates Repo mit Schreibrecht."""

    def antwort(self, **z):
        class R:
            returncode, stdout, stderr = 0, json.dumps(z), ''
        alt = protokoll.gh
        protokoll.gh = lambda *a, **k: R
        self.addCleanup(setattr, protokoll, 'gh', alt)
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        (Path(d.name)/'.git').mkdir()
        (Path(d.name)/'.git/config').write_text('[remote "origin"]\n\turl = https://github.com/a/b.git\n')
        repo = privat.REPO
        privat.REPO = Path(d.name)
        self.addCleanup(setattr, privat, 'REPO', repo)
        return protokoll.eigenes_repo()

    def test_nur_privat_und_mit_schreibrecht(self):
        self.assertEqual(self.antwort(isPrivate=True, viewerPermission='ADMIN', nameWithOwner='a/b'), ('a/b', ''))
        self.assertIn('public', self.antwort(isPrivate=False, viewerPermission='ADMIN', nameWithOwner='a/b')[1])
        self.assertIn('may not write', self.antwort(isPrivate=True, viewerPermission='READ', nameWithOwner='a/b')[1])


if __name__ == '__main__':
    unittest.main(verbosity=1)
