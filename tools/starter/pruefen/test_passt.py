# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Passt das Spiel neben das, was offen ist (kern/passt.py)? Was die App dazu fragt und was im Protokoll davon steht, prueft test_lauf.py.
   /usr/bin/python3 -I -B test_passt.py"""
import subprocess as sp
import sys
import tempfile
import time
import types
import unittest
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from kern import nebenbei, optionen as o, passt      # noqa: E402

LEICHT = dict(o.STANDARD, console='s', output='1080p', inner='1280x720', raytracing='off', frame_generation='off', aspect='16x9', draw_distance=.7, pedestrians=.5, traffic=.5)


def wahl(**w):
    return dict(LEICHT, **w)


def offen(macos=4., **apps):
    """Was nebenbei.belegt() dann sagte. Ein Name mit _ davor ist ein Browser"""
    return {('macOS', 'kernel_task'): [macos, 0.], **{('browsers' if n[0] == '_' else 'apps', n.strip('_')): [gb, 0.] for n, gb in apps.items()}}


class Namen(unittest.TestCase):
    def test_wie_sie_heissen(self):
        """Eine App mit einem Umlaut im Namen steht richtig im Fenster. Mit dem Namen, den ps sonst schreibt, findet und beendet sie niemand"""
        weg = '/Applications/Übung.app/Contents/MacOS/Übung'
        p = sp.Popen(['/bin/zsh', '-fc', 'exec -a "$0" /bin/sleep 30', weg])
        try:
            for _ in range(50):
                name = nebenbei.ausgabe('/bin/ps', '-p', str(p.pid), '-o', 'comm=').strip()
                if name.endswith('bung'):
                    break
                time.sleep(.1)
        finally:
            p.kill()
            p.wait()
        self.assertEqual(name, weg)
        self.assertEqual(nebenbei.wessen('1', weg), ('apps', 'Übung'))

    def test_was_ein_browser_ist(self):
        """In „knowledge" steckt „edge": Was zu macOS gehoert, ist kein Browser, nur Safari und seine Seiten"""
        for weg, wer in (('/usr/libexec/knowledge-agent', ('macOS', 'knowledge-agent')), ('/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge', ('browsers', 'Microsoft Edge')),
                         ('/Applications/Safari.app/Contents/MacOS/Safari', ('browsers', 'Safari')), ('/System/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari', ('browsers', 'Safari')),
                         ('/System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent', ('browsers', 'Safari'))):
            with self.subTest(weg=weg):
                self.assertEqual(nebenbei.wessen('1', weg), wer)


class Bedarf(unittest.TestCase):
    def mehr(self, von, **w):
        return round(passt.bedarf(dict(von, **w))-passt.bedarf(von), 2)

    def test_jede_einstellung_zaehlt(self):
        """Die Zahl im Fenster gilt fuer das, was eingestellt ist: Konsole, Groesse, Raytracing, Zwischenbilder und die drei Regler"""
        self.assertAlmostEqual(passt.bedarf(LEICHT), 12.4, 1)
        voll = wahl(raytracing='on', frame_generation='redstone')
        self.assertAlmostEqual(passt.bedarf(voll), 14.8, 1)
        self.assertEqual((self.mehr(LEICHT, console='x'), self.mehr(LEICHT, raytracing='on')), (1.2, 1.5))
        self.assertEqual((self.mehr(LEICHT, frame_generation='on'), self.mehr(LEICHT, frame_generation='redstone')), (.3, .9))
        self.assertEqual(self.mehr(voll, frame_multiplier='4'), 0)                          # gemessen: 3 und 4 Bilder brauchen nicht mehr als 2
        self.assertEqual(self.mehr(LEICHT, fsr4='off' if LEICHT['fsr4'] == 'on' else 'on'), 0)
        self.assertAlmostEqual(self.mehr(LEICHT, draw_distance=1., pedestrians=1., traffic=1.), 1.04, 2)
        self.assertAlmostEqual(self.mehr(LEICHT, draw_distance=.4, pedestrians=.15, traffic=.1), -.84, 2)

    def test_groesse(self):
        """Mit Redstone kostet eine groessere Ausgabe deutlich mehr als ohne, und 4K mit 1472 x 828 innen liegt da, wo es gemessen wurde"""
        redstone = wahl(raytracing='on', frame_generation='redstone')
        self.assertLess(self.mehr(LEICHT, output='1440p'), .1)
        self.assertAlmostEqual(self.mehr(redstone, output='1440p'), .4, 1)
        self.assertAlmostEqual(self.mehr(dict(redstone, output='1440p'), output='4k', inner='1472x828'), 1.3, 1)        # auf einer Fahrt waren es 1,8
        self.assertLess(self.mehr(LEICHT, inner='960x544'), 0)
        groessen = [passt.bedarf(dict(redstone, output=a)) for a in ('1080p', '1440p', '4k')]
        self.assertEqual(groessen, sorted(groessen))

    def test_jede_wahl_geht(self):
        """Fuer jede Einstellung, die der Starter kennt, kommt eine Zahl heraus, und nie eine unsinnige"""
        for name in ('console', 'output', 'inner', 'raytracing', 'frame_generation', 'frame_multiplier', 'aspect', 'fsr4', 'hdr'):
            for wert in o.NACH_ID[name].werte:
                w = wahl(**{name: getattr(wert, 'id', wert)})
                with self.subTest(name=name, wert=wert):
                    self.assertTrue(10 < passt.bedarf(w) < 22)
                    self.assertTrue(passt.womit(w).startswith('Series '))

    def test_was_da_steht(self):
        self.assertEqual(passt.womit(LEICHT), 'Series S, 1080p')
        self.assertEqual(passt.womit(wahl(console='x', output='1440p', raytracing='on', frame_generation='redstone', frame_multiplier='4', pedestrians=1.)), 'Series X, 1440p, ray tracing, AMD Redstone 4×, a busy city')

    def test_was_am_meisten_spart(self):
        self.assertEqual(passt.leichter(LEICHT), '')
        self.assertEqual(passt.leichter(wahl(raytracing='on', frame_generation='redstone')), 'To save more: ray tracing off (1.5 GB) or frame generation off (0.9 GB).')
        self.assertIn('output 1080p (', passt.leichter(wahl(output='4k', inner='1472x828', frame_generation='redstone')))
        self.assertEqual(passt.leichter(wahl(console='x', pedestrians=1., traffic=1.)), 'To save more: Series S (1.2 GB) or fewer cars and people (0.8 GB).')


class Regel(unittest.TestCase):
    def test_es_passt(self):
        for ram, da in ((32, offen(_Chrome=6.)), (24, offen(_Chrome=6.)), (None, offen(_Chrome=20.)), (16, {})):
            with self.subTest(ram=ram):
                self.assertIsNone(passt.rechnen(ram, LEICHT, da))

    def test_nichts_zu_beenden(self):
        """Ein Mac mit 16 GB ist auch ohne eine einzige App voll. Da gaebe es nichts zu tun, also fragt niemand"""
        self.assertIsNone(passt.rechnen(16, LEICHT, offen(5.4, Notes=.4, _Safari=.1)))
        self.assertIsNone(passt.rechnen(16, LEICHT, offen(5., _Safari=1.6)))
        self.assertIsNone(passt.rechnen(16, LEICHT, {**offen(5.), ('others', 'backupd'): [9., 0.]}))
        self.assertIsNone(passt.rechnen(16, LEICHT, offen(5., **{'HybridMac Test': 4.})))           # sich selbst beendet niemand

    def test_das_original(self):
        """Wie viel das Original braucht, ist nicht gemessen"""
        self.assertIsNone(passt.rechnen(16, dict(LEICHT, version='original'), offen(_Chrome=9.)))

    def test_es_passt_nicht(self):
        h = passt.rechnen(24, wahl(raytracing='on', frame_generation='redstone'), {**offen(4.6, Mail=.29, Discord=.7, _Chrome=3.31, Notes=.5, Code=1.2, Slack=.9, Zoom=.4), ('others', 'backupd'): [.6, 0.]})
        self.assertEqual((h['mac'], h['game'], h['macos']), (24, 14.8, 4.6))
        self.assertEqual([(a['name'], a['gb']) for a in h['apps']], [('Chrome', 3.3), ('Code', 1.2), ('Slack', .9), ('Discord', .7), ('Notes', .5)])       # die fuenf groessten
        self.assertAlmostEqual(h['other'], .6+.29+.4, 1)

    def test_die_einstellungen_entscheiden(self):
        """Derselbe Mac, dieselben Apps: Leicht passt es, mit allem nicht"""
        da = offen(5., _Chrome=3.)
        self.assertIsNone(passt.rechnen(24, LEICHT, da))
        self.assertTrue(passt.rechnen(24, wahl(console='x', raytracing='on', frame_generation='redstone', output='1440p'), da))


class Fenster(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.lage = types.SimpleNamespace(geraet=dict(ram_gib=16), orte=types.SimpleNamespace(ordner=Path(t.name)))

    def fenster(self, w, da):
        with mock.patch.object(passt.nebenbei, 'belegt', lambda: da):
            return passt.fenster(self.lage, w)

    def test_was_darin_steht(self):
        w = wahl(raytracing='on', frame_generation='redstone')
        p = self.fenster(w, offen(4., _Chrome=4.))
        self.assertEqual((p['id'], p['title'], p['wait']), ('memory-before', 'Too much luggage', 0))
        self.assertEqual(p['text'], 'With your settings (Series S, 1080p, ray tracing, AMD Redstone) the game needs about 15 of your 16 GB, and your apps are in its seat. Take some of them out, or it will stutter.')
        self.assertEqual(p['points'], ['It stays tight on this Mac. To save more: ray tracing off (1.5 GB) or frame generation off (0.9 GB).'])
        self.assertEqual([(b['id'], b['go'], b['main']) for b in p['buttons']], [('quit', 'play', True), ('anyway', 'play', False), ('no', '', False), ('never', 'play', False)])
        self.assertEqual(self.fenster(LEICHT, offen(3., _Chrome=4.))['points'], [])              # ohne Chrome passt es
        self.assertEqual(self.fenster(LEICHT, offen(5., _Chrome=4.))['points'], ['It stays tight on this Mac.'])
        self.assertIsNone(self.fenster(LEICHT, {}))

    def test_die_zahl_ist_ueberall_dieselbe(self):
        """Der Satz rundet wie das Fenster: 16,5 sind in beiden 17"""
        w = wahl()
        with mock.patch.object(passt, 'bedarf', lambda w: 16.5):
            p = self.fenster(w, offen(4., _Chrome=4.))
            self.assertIn(' about 17 of your 16 GB', p['text'])
            self.assertIn(' about 17 GB', passt.satz(p['memory']))

    def test_nie_wieder(self):
        da = offen(5., _Chrome=4.)
        self.assertTrue(self.fenster(LEICHT, da))
        passt.nie_wieder(self.lage.orte)
        self.assertIsNone(self.fenster(LEICHT, da))
        with mock.patch.object(passt.nebenbei, 'belegt', lambda: da):
            self.assertTrue(passt.hinweis(self.lage, LEICHT))                                  # im Terminal steht der Satz weiter
        self.lage.orte.ordner = Path('/dev/null/voll')
        passt.nie_wieder(self.lage.orte)                                                      # geht es nicht, geht nur das nicht

    def test_der_satz_im_terminal(self):
        self.assertEqual(passt.satz(None), '')
        self.assertEqual(passt.satz(dict(game=14.8, apps=[dict(name='Chrome', gb=3.3), dict(name='Mail', gb=.5)])),
                         'The game needs about 15 GB, and that does not fit next to what is open: Chrome (3.3 GB), Mail (0.5 GB). Quit what you do not need with Cmd+Q first, or it will stutter.')

    def test_im_protokoll_steht_was_er_tat(self):
        self.assertEqual(passt.gewarnt(None), '')
        self.assertEqual(len({passt.gewarnt(w) for w in passt.WARNUNG}), 2)


if __name__ == '__main__':
    unittest.main()
