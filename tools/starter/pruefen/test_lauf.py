# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Der ganze Weg eines Starts mit einem Scheinprogramm statt Wine: Kopien, Zaun, Wache, Notbremse, Abbruch, Spielstand, Session
log, Aufraeumen, Rettung nach einem Stromausfall und das Original.   /usr/bin/python3 -I -B test_lauf.py [Klasse]"""
import contextlib
import itertools
import json
import os
import pty
import re
import resource
import shutil
import signal
import subprocess as sp
import sys
import tempfile
import time
import unittest
import zipfile
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import GERAET, NAMEN, STARTER, bruecke_bauen, mac_bauen, original_bauen, uebrig      # noqa: E402
from kern import benchmark, bericht, fenster, haengt, kopie, lauf, nachher, optionen as o, umgebung, umstieg, wache, zaun     # noqa: E402
from kern.lage import Lage, laufzeit                                                    # noqa: E402
from kern.orte import SCHUTZ, Orte                                                      # noqa: E402

LAEUFT_SCHON = lauf.laeuft_schon


class Basis(unittest.TestCase):
    fassung = 'hybrid'

    def setUp(self):
        # Im Benutzerordner, denn nur dort (und auf anderen Laufwerken) sperrt der Zaun das Lesen.
        self.ort = tempfile.TemporaryDirectory(prefix='.winmac-pruefung-', dir=Path.home()/'Library/Caches')
        self.addCleanup(self.ort.cleanup)
        self.w = Path(self.ort.name).resolve()
        self.addCleanup(lambda: self.assertEqual(uebrig(self.w), [], 'still running after the test'))
        self.pfade = mac_bauen(self.w)
        fremd = mock.patch.object(lauf, 'laeuft_schon', lambda namen: False)      # wie in bausteine.py: ein fremdes probe.exe geht die Pruefung nichts an
        fremd.start()
        self.addCleanup(fremd.stop)
        self.neu_lesen()
        self.wahl = dict(o.STANDARD, version=self.fassung)

    def neu_lesen(self):
        self.lage = Lage(Orte.lesen(self.pfade), dict(geraet=GERAET, optionen={}))

    def drehbuch(self, art):
        (self.w/'spiel/drehbuch').write_text(art)

    def befehl(self, *worte):
        return [sys.executable, '-I', '-B', '-S', '-u', str(HIER/'bausteine.py'), str(STARTER), '--pfade', str(self.pfade), *worte]

    def runs(self):
        o_ = self.w/'Laeufe.noindex'
        return sorted(p for p in o_.glob('2*_*')) if o_.is_dir() else []

    def starten(self, *mehr, art='gut', nach=None):
        """Startet den echten Starter als eigenes Programm. Rueckgabe: (Code, Meldungen, Laufordner oder None)"""
        self.drehbuch(art)
        p = sp.Popen(self.befehl('start', '--profile', 'standard', '--version', self.fassung, '--for-app', *mehr), stdout=sp.PIPE,
                     stderr=sp.STDOUT, text=True, start_new_session=True)
        if nach:
            nach(p)
        aus = p.communicate(timeout=60)[0]
        zeilen = [json.loads(z) if z.startswith('{') else dict(art='raw', text=z) for z in aus.splitlines()]
        return p.returncode, zeilen, self.runs()[-1] if self.runs() else None

    def rufen(self, *worte):
        r = sp.run(self.befehl(*worte), capture_output=True, text=True, timeout=30)
        return r.returncode, r.stdout+r.stderr

    def art(self, zeilen, art):
        return [z['text'] for z in zeilen if z['art'] == art]

    def eingezaeunt(self, run):
        """Das Spiel und auch der Wine-Server am Ende: Ein einziger Start ohne Zaun, und macOS fragt nach Geraeten im lokalen Netz"""
        self.assertNotIn(b'ZAUN OFFEN', (run/'Spiel.log').read_bytes()+(run/'Monitor.log').read_bytes())
        self.assertEqual(json.loads((run/'Ende.json').read_text())['server_exit'], 0)

    @property
    def stand_ordner(self):
        return self.w/'zustand/Saves/0000BEEF'


class Lauf(Basis):
    def test_gutes_ende_und_spielstand(self):
        vorher = {p: p.read_bytes() for p in self.w.rglob('*') if p.is_file() and 'zustand' not in p.parts}
        code, zeilen, run = self.starten('--log', 'on', '--log-level', 'low')
        self.assertEqual(code, 0, zeilen)
        self.assertEqual(len(self.art(zeilen, 'running')), 1)
        self.assertEqual(self.art(zeilen, 'end'), ['The game has ended.'])
        self.assertFalse(self.art(zeilen, 'raw'))
        self.assertIsNone(run)                      # nach dem Packen ist der Laufordner weg
        self.assertEqual(vorher, {p: p.read_bytes() for p in vorher if p.is_file()})      # die Originale sind unberuehrt
        # Der Fortschritt ist aufgehoben, der naechste Start macht dort weiter
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text().count('gespielt'), 1)
        gelernt = kopie.gelernt_ordner(self.lage.orte, 1010)
        self.assertEqual({str(p.relative_to(gelernt)) for p in gelernt.rglob('*') if p.is_file()},
                         {'early-pipelines.txt', 'metal-cache-v1-f1010/ir/neues', 'metal-cache-v1-f1010/pipelines-delta-late-1-2.metallib'})
        z = next(x for x in zeilen if x['art'] == 'log')['log']
        with zipfile.ZipFile(z['path']) as paket:
            self.assertNotIn(b'ZAUN OFFEN', paket.read('game.log'))
            s = json.loads(paket.read('summary.json'))
        self.assertTrue(s['guard']['confirmed'])
        self.assertEqual(s['settings']['log_level'], 'low')
        self.assertEqual(self.starten()[0], 0)
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text().count('gespielt'), 2)
        frueher = list((self.stand_ordner/'earlier').iterdir())
        self.assertEqual(len(frueher), 1)
        self.assertEqual((frueher[0]/'Slot~1/daten').read_text().count('gespielt'), 1)
        self.assertEqual((self.w/'stand/Slot~1/daten').read_text(), 'Spielstand\n')

    def test_ohne_log_bleibt_nichts_liegen(self):
        code, zeilen, run = self.starten()
        self.assertEqual((code, run), (0, None), zeilen)
        self.assertFalse(self.art(zeilen, 'log'))
        self.assertFalse((self.w/'zustand/Session Logs').exists())

    def test_privater_ordner_vom_anderen_mac(self):
        """Nur nach nur-lokal kopiert, kein Schalter, kein Eintrag. Die Plaene von FSR 4 nennen noch die Orte des anderen Macs."""
        nur, daten = self.w/'zustand/nur-lokal', json.loads(self.pfade.read_text())
        nur.mkdir()
        for feld in ('ersatz', 'fsr4'):
            os.rename(daten.pop(feld), nur/feld)
        os.rename(Path(daten.pop('titel'))/'titel.toml', nur/'titel.toml')
        self.pfade.write_text(json.dumps(daten))
        self.neu_lesen()
        self.assertEqual([self.lage.sperre(n, 'on', self.wahl) for n in ('fsr4', 'raytracing')], ['', ''])
        m4 = Lage(self.lage.orte, dict(geraet=dict(GERAET, chip='Apple M4 Max', familie=1009), optionen={}))
        self.assertEqual([m4.sperre(n, 'on', self.wahl) for n in ('fsr4', 'raytracing')], ['', ''])
        plan, soll = nur/'fsr4/build/fsr412_1080/bindings.json', str(nur/'fsr4/build/modell/gewichte.bin')
        code, text = self.rufen('check')
        self.assertEqual(code, 0, text)
        self.assertIn('Private folder found: title notes, ray tracing programs, FSR 4 runtime\n', text)
        self.assertNotEqual(json.loads(plan.read_text())['initializer'], soll)          # "check" aendert nichts
        code, zeilen, _ = self.starten('--log', 'on')
        self.assertEqual(code, 0, zeilen)
        self.assertEqual(json.loads(plan.read_text())['initializer'], soll)
        with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
            self.assertIn(b'FSR 4: Gewichte gelesen', paket.read('game.log'))

    def test_privater_ordner_unvollstaendig(self):
        nur, daten = self.w/'zustand/nur-lokal', json.loads(self.pfade.read_text())
        nur.mkdir()
        grund = lambda: (self.neu_lesen(), self.lage.sperre('fsr4', 'on', self.wahl))[1]
        os.rename(daten.pop('fsr4'), nur/'fsr4')
        self.pfade.write_text(json.dumps(daten))
        self.assertEqual(grund(), '')
        (nur/'fsr4/build/modell/gewichte.bin').write_text('andere')
        self.assertIn('weights that are not on this Mac', grund())
        (nur/'fsr4/src').rmdir()
        self.assertIn("Needs AMD's FSR 4 runtime", grund())

    def test_korrekturen_kommen_an(self):
        """Die Korrekturen fuer Wasser und Nebel: Setup legt sie in den privaten Ordner. Das Spiel bekommt sie und darf sie durch den Zaun lesen, auch wenn der
        Ordner ein Verweis ist. Eine Version, die den Schalter nicht kennt, bekommt ihn nicht. Die Werkstatt hat dieselbe Umgebung."""
        p, exe = self.w/'zustand/nur-lokal/korrekturen/korrekturen.txt', self.w/'hybrid'/'probe.exe'
        (self.w/'privat').mkdir()
        (self.w/'zustand/nur-lokal').symlink_to(self.w/'privat')

        def lesen():
            code, zeilen, _ = self.starten('--log', 'on')
            self.assertEqual(code, 0, zeilen)
            env = json.loads(self.rufen('env', '--json', '--fitted')[1].splitlines()[-1])
            with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
                return [z for z in paket.read('game.log').decode().splitlines() if z.startswith('fixes')], env.get('WINMAC_CODE_FIXES')
        self.assertEqual(lesen(), ([], None))
        p.parent.mkdir()
        p.write_text('x')
        self.assertEqual(lesen(), ([], None))
        exe.write_text('exe WINMAC_CODE_FIXES')
        self.assertEqual(lesen(), (['fixes: read'], 'Z:'+str(self.w/'privat/korrekturen/korrekturen.txt').replace('/', '\\')))
        p.unlink()
        self.assertEqual(lesen(), ([], None))

    def test_notizen_kommen_an(self):
        """Die Angaben zum Spiel, die Setup holt: Das Spiel darf sie durch den Zaun lesen, und mit ihnen laeuft FSR 4 auch bei Series X. Eine eigene titel.toml
        geht vor. Die Werkstatt bekommt dieselbe Umgebung"""
        daten, nur = json.loads(self.pfade.read_text()), self.w/'zustand/nur-lokal'
        eigene = Path(daten.pop('titel'))/'titel.toml'
        eigene.write_text('title notes: own\n')
        (self.w/'hybrid'/'probe.exe').write_text('exe WINMAC_METAL_BARRIER_AFTER_LOCKS, a direct call of another program waits')      # ein aelteres liesse mehr Rechenschritte warten (umgebung.py)
        self.pfade.write_text(json.dumps(daten))
        (nur/'notizen').mkdir(parents=True)

        def lesen():
            self.neu_lesen()
            code, zeilen, _ = self.starten('--log', 'on')
            self.assertEqual(code, 0, zeilen)
            env = json.loads(self.rufen('env', '--json', '--fitted')[1].splitlines()[-1])
            self.assertEqual(env['WINMAC_SERIES_X_TEMPORAL'], '1')             # nur bei Series X
            with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
                gelesen = [z for z in paket.read('game.log').decode().splitlines() if z.startswith(('title notes', 'FSR 4'))]
            return gelesen, *(env.get('WINMAC_'+n, '').rsplit('nur-lokal', 1)[-1] for n in ('TITLE_PROFILE', 'METAL_SERIAL_COMPUTE', 'FSR4'))
        self.assertEqual(lesen(), ([], '', 'direct', '0'))
        (nur/'notizen/titel.toml').write_text('title notes: from Setup\nbarrier_after = []\n')
        self.assertEqual(lesen(), (['FSR 4: Gewichte gelesen', 'title notes: from Setup'], '\\notizen\\titel.toml', '0', '412'))
        os.rename(eigene, nur/'titel.toml')
        self.assertEqual(lesen(), (['FSR 4: Gewichte gelesen', 'title notes: own'], '\\titel.toml', '0', '412'))

    def test_bruecke_ohne_fsr4(self):
        bruecke_bauen(self.w/'hybrid'/'bruecke/aarch64-unix/winmac_metal.so', namen=SCHUTZ)
        self.neu_lesen()
        self.assertIn('built without FSR 4', self.lage.sperre('fsr4', 'on', self.wahl))
        self.assertEqual(self.lage.sperre('fsr4', 'off', self.wahl), '')

    def test_zwischenbilder_nur_mit_der_neuen_bruecke(self):
        """"Go back to previous version" nimmt die fruehere Bruecke, dort laufen sie noch an der Notbremse vorbei. Dann sind sie grau, und der Start laesst sie weg"""
        grund = lambda: (self.neu_lesen(), self.lage.sperre('frame_generation', 'on', self.wahl))[1]
        so = self.w/'hybrid'/'bruecke/aarch64-unix/winmac_metal.so'
        self.assertNotIn('does not have it yet', grund())
        bruecke_bauen(so, namen=(*SCHUTZ, 'WINMAC_FSR4_ROOT'))
        self.assertEqual(grund(), 'The version in use does not have it yet.')

    def test_protokolle_loeschen_nimmt_nichts_weg(self):
        """Waehrend gespielt wird, geht es nicht. Und was ein abgerissener Lauf noch hat, wird vorher gerettet"""
        with lauf.allein(self.lage.orte):
            code, text = self.rufen('logs', 'delete', '--yes')
        self.assertEqual((code, 'running already' in text), (1, True), text)
        code, zeilen, run = self.starten()
        self.assertEqual(code, 0, zeilen)
        gespielt = (self.stand_ordner/'current/Slot~1/daten').read_text().count('gespielt')
        self.drehbuch('laeuft')         # und jetzt ist mitten im Spiel der Strom weg
        p = sp.Popen(self.befehl('start', '--profile', 'standard', '--version', self.fassung, '--for-app'), stdout=sp.DEVNULL, stderr=sp.DEVNULL,
                     start_new_session=True)
        time.sleep(4)
        os.killpg(p.pid, signal.SIGKILL)
        p.wait()
        time.sleep(1.5)
        self.assertEqual(len(self.runs()), 1)
        code, text = self.rufen('logs', 'delete', '--yes')
        self.assertEqual((code, self.runs()), (0, []), text)
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text().count('gespielt'), gespielt+1)

    def test_die_knoepfe_unter_fsr4(self):
        """Fehlt etwas an der Laufzeit selbst, hilft nur eine andere. Fehlt es an der Bruecke, baut Setup sie ein"""
        plan = self.w/'fsr4/build/fsr412_1080/bindings.json'

        def lage():
            self.neu_lesen()
            return self.lage.sperre('fsr4', 'on', self.wahl), [w['title'] for w in self.lage.fsr4_wege(self.wahl)]
        with mock.patch.object(laufzeit, 'hier', lambda: []):
            self.assertEqual(lage(), ('', []))
            plan.write_text(json.dumps(dict(json.loads(plan.read_text()), kernels=dict(ae=dict(library='ae.metallib')))))
            self.assertEqual(lage(), ('FSR 4 is not fully built.', ['Choose FSR 4 folder…']))
            plan.with_name('ae.metallib').write_text('x')
            self.assertEqual(lage(), ('', []))
            bruecke_bauen(self.w/'hybrid'/'bruecke/aarch64-unix/winmac_metal.so', namen=SCHUTZ)
            self.assertEqual(lage()[1], ['Build FSR 4 in'])
            (self.w/'fsr4/src/fsr411_runtime.h').write_text('eine Fassung, die build.sh nicht nennt')
            self.assertEqual((lage()[0][:42], lage()[1]), ('HybridMac does not know this version of th', ['Choose FSR 4 folder…']))
            bruecke_bauen(self.w/'hybrid'/'bruecke/aarch64-unix/winmac_metal.so')
            self.assertEqual(lage(), ('', []))                        # eingebaut ist eingebaut

    def test_eine_andere_laufzeit_in_der_bruecke(self):
        """Kam eine andere Fassung von FSR 4, und der Bau danach brach ab, passen Bruecke und Laufzeit nicht zusammen: Das Fenster sagt es und bietet den Bau an"""
        kopf, zettel = self.w/'fsr4/src/fsr411_runtime.h', self.w/'hybrid'/'fassung.json'
        kopf.write_text('neu')

        def lage():
            self.neu_lesen()
            return self.lage.sperre('fsr4', 'on', self.wahl), [w['title'] for w in self.lage.fsr4_wege(self.wahl)]
        for da in (dict(fsr4=True), dict(fsr4=True, fsr4_laufzeit=laufzeit.fassung(self.w/'fsr4')), []):
            zettel.write_text(json.dumps(da))
            self.assertEqual(lage(), ('', []), da)
        zettel.write_text(json.dumps(dict(fsr4=True, fsr4_laufzeit='die von vorher')))
        with mock.patch.object(laufzeit, 'bekannt', lambda o: True):
            self.assertEqual(lage(), ('This graphics bridge was built with another version of FSR 4. Please run Setup again.', ['Build FSR 4 in']))

    def test_nicht_ganz_eingerichtet(self):
        """Der Hybrid ist hier nur halb da. Mit FSR 4 aus dem privaten Ordner ging das Fenster dann nicht auf."""
        p = self.w/'zustand/pfade.json'
        z = json.loads(p.read_text())
        del z['hybrid']['wine']
        p.write_text(json.dumps(z))
        self.neu_lesen()
        self.assertEqual(self.lage.sperre('fsr4', 'on', self.wahl), '')
        for befehl in ('state', '--json'), ('state', '--json', '--choice', json.dumps(dict(version='hybrid'))):
            code, text = self.rufen(*befehl)
            self.assertEqual(code, 0, text)
            self.assertIn('Not set up yet, Wine is missing.', text)

    def test_langes_protokoll_wird_kurz_gehalten(self):
        os.environ['WINMAC_PRUEFUNG_ROHLOG'] = '1'      # kleine Grenzen, siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_ROHLOG')
        code, zeilen, run = self.starten('--log', 'on', art='viel')
        self.assertEqual((code, run), (0, None), zeilen)
        with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
            s = json.loads(paket.read('summary.json'))
        self.assertGreater(s['left_out_MB'], 1)
        self.assertTrue(s['guard']['confirmed'])                    # der Anfang mit den Einstellungen ist noch da
        self.assertTrue(s['confirmed_by_log']['traffic'])
        self.assertAlmostEqual(s['performance']['average_fps'], 1000/35, 1)
        self.assertFalse([x for x in zeilen if x['art'] == 'hang'])

    def test_gebremste_karte_steht_da(self):
        code, zeilen, run = self.starten('--log', 'on', art='gebremst')
        self.assertIn('From minute 2 on the graphics chip needed 2.0 times as long', ' '.join(self.art(zeilen, 'note')))
        with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
            self.assertEqual(json.loads(paket.read('summary.json'))['slowed_down'], dict(ab_s=60, mal=2.0))
            self.assertIn('Slowed down: from minute 2 on', paket.read('summary.txt').decode())

    def test_absturz_ist_kein_haenger(self):
        code, zeilen, run = self.starten(art='absturz')
        self.assertEqual(code, 5)
        self.assertFalse(wache.merkdatei(self.lage.orte).exists())
        self.assertIn('code 5', self.art(zeilen, 'end')[0])
        self.assertFalse((self.w/'zustand/Gelernt.noindex').exists())       # gelernt wird nur nach einem sauberen Lauf
        # Der Lauf bleibt ohne seine Kopien liegen, das Log laesst sich noch sichern
        self.assertEqual([z['offer'] for z in zeilen if z['art'] == 'log'], [str(run)])
        self.assertFalse((run/'Spielkopie').exists())
        code, aus = self.rufen('logs', 'pack', '--text', 'es ging einfach aus', '--json')
        z = json.loads(aus)
        self.assertEqual(code, 0, aus)
        self.assertIn('es ging einfach aus', z['summary'])
        self.assertIn('exit code 5' if 'exit code 5' in z['summary'] else 'code 5', z['summary'])
        self.assertFalse(run.exists())

    def test_notbremse_sperrt_bis_zum_neustart(self):
        code, zeilen, run = self.starten(art='bremse')
        self.assertEqual(code, 97)
        self.assertIn('Please restart your Mac', self.art(zeilen, 'hang')[-1])
        self.assertTrue(wache.merkdatei(self.lage.orte).is_file())
        code, zeilen, _ = self.starten()                # der naechste Start wird abgelehnt
        self.assertEqual(code, wache.GESPERRT)
        self.assertIn('does not start right now', self.art(zeilen, 'hang')[0])
        self.assertEqual(len(self.runs()), 1)
        m = json.loads(wache.merkdatei(self.lage.orte).read_text())      # ein Merker von einem frueheren Mac-Start gilt nicht mehr
        wache.merkdatei(self.lage.orte).write_text(json.dumps(dict(m, mac_start='ANDERER-START')))
        self.assertEqual(self.starten()[0], 0)

    def test_fehlerzeile_der_karte_beendet_das_spiel(self):
        t0 = time.monotonic()
        code, zeilen, run = self.starten(art='karte')
        self.assertLess(time.monotonic()-t0, 40)
        self.assertNotEqual(code, 0)
        self.assertIn('graphics error', json.loads((run/'Ende.json').read_text())['wache']['haenger'])
        self.assertTrue(wache.merkdatei(self.lage.orte).is_file())
        self.assertNotIn('M5 shader', str(zeilen))

    def test_ein_fehler_der_karte_schaltet_die_m5_beschleunigungen_aus(self):
        """Auf M3 und M4: Endete das Spiel damit mit einem Fehler der Karte, oder ging der Mac dabei aus, ist "M3/M4 Experimental Shader Speedup" danach aus, und ein Satz sagt es.
        Nach einem gewoehnlichen Ende bleibt es an. Gesperrt wird wie immer"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        satz, gemerkt = '"M3/M4 Experimental Shader Speedup" was on. It is off again now.', lambda: json.loads((self.w/'zustand/auswahl.json').read_text())['m5_shaders']

        def protokolliert(zeilen):
            with zipfile.ZipFile([z for z in zeilen if z['art'] == 'log'][-1]['log']['path']) as paket:      # davor kann noch das der abgerissenen Sitzung kommen
                s = json.loads(paket.read('summary.json'))
            return s['settings']['m5_shaders'], s['confirmed_by_log'].get('m5_shaders')
        code, zeilen, _ = self.starten('--m5-shaders', 'on', '--log', 'on')
        self.assertEqual((code, gemerkt(), protokolliert(zeilen), satz in str(zeilen)), (0, 'on', ('on', True), False))
        self.assertIn(', M3/M4 Experimental Shader Speedup on', str(zeilen))
        self.drehbuch('laeuft')
        p = sp.Popen(self.befehl('start', '--for-app'), stdout=sp.PIPE, stderr=sp.DEVNULL, text=True, start_new_session=True)
        while '"running"' not in p.stdout.readline():
            pass
        os.killpg(p.pid, signal.SIGKILL)                # der Strom ist weg
        p.communicate()
        uebrig(self.w)
        self.assertEqual(gemerkt(), 'on')
        code, zeilen, _ = self.starten('--log', 'on')   # schon dieser Start laeuft ohne
        self.assertEqual((code, gemerkt(), protokolliert(zeilen)), (0, 'off', ('off', None)))
        self.assertIn(satz, self.art(zeilen, 'note'))
        code, zeilen, _ = self.starten('--m5-shaders', 'on', art='karte')
        self.assertNotEqual(code, 0)
        self.assertEqual((gemerkt(), self.art(zeilen, 'hang')[-1].count(satz)), ('off', 1))
        code, zeilen, _ = self.starten()
        self.assertEqual((code, satz in str(zeilen)), (wache.GESPERRT, False))
        # Einmal je Sitzung: Bleibt ihr Ordner liegen, weil der Fortschritt nicht zu retten war, darf man es trotzdem wieder einschalten
        (self.w/'env.json').write_text('{"WINMAC_METAL_BOUNDS": "0"}')
        self.assertEqual([wache.zurueck(self.lage.orte, self.w).strip() for _ in 'ab'], [satz, ''])

    def test_die_grenze_steht_in_der_uebersicht(self):
        """Nur wenn sie eine andere ist als die des Spiels."""
        for rate, ende in (('30', 'traffic 50 %'), ('40', 'traffic 50 %, frame limit 40 FPS'), ('60', 'traffic 50 %, frame limit 60 FPS'), ('max', 'traffic 50 %, no frame limit')):
            with mock.patch.object(wache, 'sagen') as s, mock.patch.object(lauf.nebenbei, 'grosse_programme', lambda: []), mock.patch.object(lauf.nebenbei, 'speicher_knapp', lambda: False):
                lauf.uebersicht(self.lage, dict(self.wahl, frame_rate=rate), dict(ausgabe=(1920, 1080), innen=(1280, 720)), [])
            self.assertTrue(s.call_args_list[0][0][0].endswith(ende), s.call_args_list[0])

    def test_series_s_kommt_an(self):
        code, zeilen, run = self.starten('--console', 's', '--log', 'on', art='gut')
        self.assertEqual(code, 0, zeilen)
        s = json.loads(zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']).read('summary.json'))
        self.assertTrue(s['confirmed_by_log']['console'])
        self.assertEqual(s['settings']['console'], 's')


class Weiter(Basis):
    """Bruecke und Programm kennen WINMAC_M4_WEITER und WINMAC_M4_ERHOLUNG: Ein Fehler, nach dem die Karte weiterarbeitet, beendet das Spiel nicht mehr, und neu
    starten muss man den Mac nur, wenn sie nicht frei wird. Alle anderen Pruefungen hier laufen ohne, also so streng wie bisher"""

    def setUp(self):
        super().setUp()
        bruecke_bauen(self.w/'hybrid/bruecke/aarch64-unix/winmac_metal.so', namen=(*NAMEN, 'WINMAC_M4_WEITER'))
        (self.w/'hybrid/probe.exe').write_text('exe WINMAC_CLOCK_START WINMAC_M4_ERHOLUNG')
        self.neu_lesen()
        self.karte('0')

    def karte(self, prozent, **mehr):
        p = mock.patch.dict(os.environ, WINMAC_PRUEFUNG_KARTE=prozent, **mehr)
        p.start()
        self.addCleanup(p.stop)

    def schalter(self):
        return {n: w for n, w in umgebung.bauen(self.wahl, self.lage)[0].items() if n in umgebung.WEITER}

    def test_ein_fehler_und_es_geht_weiter(self):
        code, zeilen, run = self.starten(art='weiter')
        self.assertEqual((code, self.art(zeilen, 'end'), self.art(zeilen, 'hang')), (0, ['The game has ended.'], []), zeilen)
        self.assertEqual(len([z for z in self.art(zeilen, 'note') if 'dropped out for a moment' in z]), 1)
        self.assertEqual([(z.split(' in this session')[0], 'ray tracing' in z) for z in self.art(zeilen, 'dropout')], [('It dropped out once', False)])
        self.assertFalse(wache.gesperrt(self.lage.orte))
        self.assertEqual({n: json.loads((run/'env.json').read_text()).get(n) for n in umgebung.WEITER}, dict(WINMAC_M4_WEITER='5', WINMAC_M4_ERHOLUNG='1'))
        self.assertIn(wache.WEITER.decode(), (run/'Wache.txt').read_text())
        self.assertEqual(json.loads((run/'Ende.json').read_text())['wache']['weiter'], 1)
        gelernt = kopie.gelernt_ordner(self.lage.orte, 1010)                 # danach ging es weiter wie sonst: Die neuen Shader bleiben, und das Protokoll auch
        self.assertEqual({p.name for p in gelernt.rglob('*') if p.is_file()}, {'early-pipelines.txt', 'neues', 'pipelines-delta-late-1-2.metallib'})
        self.assertEqual(('alias auto' in str(zeilen), (self.w/'zustand/vis-alias-dropout').exists()), (False, False))      # das gibt es nur auf M3 und M4
        aus = self.rufen('logs', 'pack', '--json')[1]
        self.assertIn('Dropouts   1 of the graphics chip, the game went on\n', json.loads(aus)['summary']+'\n', aus)
        self.assertEqual([z.split('.')[0] for z in self.art(zeilen, 'log')], ['The graphics chip dropped out in this session, and the game went on'])

    def test_nach_einem_aussetzer_ist_m5_shader_speedups_aus(self):
        """Auf M3 und M4: Dieses Spiel läuft damit weiter, das nächste ohne, und danach steht es einmal da"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        code, zeilen, run = self.starten('--m5-shaders', 'on', art='weiter')
        self.assertEqual((code, self.art(zeilen, 'hang')), (0, []), zeilen)
        self.assertEqual([z.count('"M3/M4 Experimental Shader Speedup" was on. It is off again now.') for z in self.art(zeilen, 'dropout')], [1])
        self.assertEqual(json.loads((self.w/'zustand/auswahl.json').read_text())['m5_shaders'], 'off')

    def test_nach_einem_aussetzer_ohne_das_alias_bit(self):
        """Auf M3 und M4: Das nächste Spiel beginnt mit 0, gesagt wird es einmal. Wer selbst gewählt hat, behält seinen Wert"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        def lauf_mit():
            code, zeilen, run = self.starten(art='weiter')
            self.assertEqual(code, 0, zeilen)
            return (json.loads((run/'env.json').read_text())['WINMAC_M4_VIS_ALIAS'], [z.count('starts without a setting that may be the reason') for z in self.art(zeilen, 'dropout')],
                    (self.w/'zustand/vis-alias-dropout').exists())
        gewaehlt = self.w/'zustand/vis-alias'
        gewaehlt.write_text('2')
        self.assertEqual(lauf_mit(), ('2', [0], False))
        gewaehlt.unlink()
        self.assertEqual(lauf_mit(), ('2', [1], True))
        self.assertEqual(lauf_mit(), ('0', [0], True))

    def test_die_zweite_stufe(self):
        """Auf M3 und M4: Setzt die Karte auch mit 0 aus, beginnt das naechste Spiel mit den vorsichtigsten Einstellungen. Der Satz dazu kommt einmal und bittet um das Protokoll,
        und jedes Protokoll und jeder Bericht nennt die Stufe, mit der dieses Spiel lief. Tempo kosten sie nur mit Raytracing, denn ohne aendert sich nur die Groesse der Haufen"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        normal, ist = {n: {**umgebung.GRUND['umbauten'], **umgebung.GRUND['strahlen']}[n] for n in umgebung.VORSICHTIG}, []
        for _ in range(4):
            code, zeilen, _ = self.starten('--log', 'on', art='weiter')
            self.assertEqual(code, 0, zeilen)
            with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as paket:
                s, text = json.loads(paket.read('summary.json')), paket.read('summary.txt').decode()
            satz, = self.art(zeilen, 'dropout')
            ist.append((s['guard']['step'], s['switches']['WINMAC_M4_VIS_ALIAS'], {n: s['switches'][n] for n in normal}, re.findall('Precaution (.*)', text)[0].split(',')[0],
                        [satz.count(x) for x in ('may be the reason', 'most careful settings', 'With ray tracing they cost some speed', 'share the session log', 'send us the session log')],
                        sorted(p.name for p in (self.w/'zustand').glob('vis-alias*'))))
        eins, zwei = 'vis-alias-dropout', 'vis-alias-dropout-2'
        self.assertEqual(ist, [(0, '2', normal, 'step 0 of 2: WINMAC_M4_VIS_ALIAS=2', [1, 0, 0, 0, 1], [eins]),
                               (1, '0', normal, 'step 1 of 2: WINMAC_M4_VIS_ALIAS=0', [0, 1, 1, 1, 0], [eins, zwei]),
                               (2, '0', umgebung.VORSICHTIG, 'step 2 of 2: WINMAC_M4_VIS_ALIAS=0', [0, 0, 0, 0, 1], [eins, zwei]),
                               (2, '0', umgebung.VORSICHTIG, 'step 2 of 2: WINMAC_M4_VIS_ALIAS=0', [0, 0, 0, 0, 1], [eins, zwei])])
        self.assertIn('Precaution step 2 of 2: WINMAC_M4_VIS_ALIAS=0, WINMAC_M4_RT_QUEUE2=0, WINMAC_M4_RT_NEBEN=0, WINMAC_M4_RT_TOPS=0, WINMAC_M4_RT_KETTE=0, WINMAC_METAL_BUF_HEAP_MB=64\n', text)
        (self.w/'zustand/vis-alias').write_text('1')    # selbst gewaehlt: Das geht vor, und keine Stufe wirkt
        code, zeilen, run = self.starten('--log', 'off', art='weiter')
        e = json.loads((run/'env.json').read_text())
        self.assertEqual((e['WINMAC_M4_VIS_ALIAS'], {n: e[n] for n in normal}, json.loads((run/'Start.json').read_text())['angaben']['vorsicht']), ('1', normal, 'own'))

    def test_die_zweite_stufe_nach_einem_haenger_und_nach_einer_abgerissenen_sitzung(self):
        """Wie bei der ersten: Es gilt auch, wenn das Spiel beendet werden musste, und stand gleich der ganze Mac, holt es der naechste Start nach und laeuft schon damit"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        eins, zwei = (umgebung.alias_aussetzer(self.lage.orte, n) for n in (1, 2))
        eins.touch()
        code, zeilen, run = self.starten(art='karte')
        self.assertEqual((json.loads((run/'env.json').read_text())['WINMAC_M4_VIS_ALIAS'], zwei.exists(), str(zeilen).count('most careful settings')), ('0', True, 1), zeilen)
        zwei.unlink()
        self.drehbuch('laeuft')
        p = sp.Popen(self.befehl('start', '--for-app'), stdout=sp.PIPE, stderr=sp.DEVNULL, text=True, start_new_session=True)
        while '"running"' not in p.stdout.readline():
            pass
        os.killpg(p.pid, signal.SIGKILL)                # der Strom ist weg
        p.communicate()
        uebrig(self.w)
        self.assertFalse(zwei.exists())
        code, zeilen, run = self.starten(art='weiter')
        e = json.loads((run/'env.json').read_text())
        self.assertEqual((code, zwei.exists(), {n: e[n] for n in umgebung.VORSICHTIG}), (0, True, umgebung.VORSICHTIG), zeilen)
        self.assertEqual([len([z for z in self.art(zeilen, a) if 'most careful settings for an M3 or M4' in z]) for a in ('note', 'dropout')], [1, 0])

    def test_ohne_das_alias_bit_auch_nach_mehreren_und_nach_einem_absturz(self):
        """Mit "M3/M4 Experimental Shader Speedup" zusammen steht jeder Satz genau einmal da: nach zwei Aussetzern, und wenn das Spiel danach aus einem anderen Grund endet"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        for art, wo, ende in (('strahlen', 'dropout', 0), ('weiter_absturz', 'end', 5)):
            with self.subTest(art=art):
                code, zeilen, _ = self.starten('--m5-shaders', 'on', art=art)
                self.assertEqual(code, ende, zeilen)
                self.assertEqual([(z.count('It is off again now.'), z.count('may be the reason on an M3 or M4'), z.count('dropped out')) for z in self.art(zeilen, wo)], [(1, 1, 1)])
                self.assertEqual([str(zeilen).count(s) for s in ('It is off again now.', 'alias auto')], [1, 1])
                (self.w/'zustand/vis-alias-dropout').unlink()

    def test_ohne_das_alias_bit_nach_einer_abgerissenen_sitzung(self):
        """Stand gleich der ganze Mac, kam die Wache nicht dazu: Dann geschieht es beim naechsten Start und gilt schon fuer ihn. Bleibt der Ordner der Sitzung liegen,
        darf man es trotzdem zuruecknehmen"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        self.drehbuch('laeuft')
        p = sp.Popen(self.befehl('start', '--for-app'), stdout=sp.PIPE, stderr=sp.DEVNULL, text=True, start_new_session=True)
        while '"running"' not in p.stdout.readline():
            pass
        os.killpg(p.pid, signal.SIGKILL)                # der Strom ist weg
        p.communicate()
        uebrig(self.w)
        abgerissen, datei = self.runs()[0], self.w/'zustand/vis-alias-dropout'
        self.assertFalse(datei.exists())
        self.assertEqual([bool(wache.ohne_alias(self.lage.orte, abgerissen)) for _ in 'ab'], [True, False])
        datei.unlink()                                  # alias auto
        self.assertEqual((wache.ohne_alias(self.lage.orte, abgerissen), datei.exists()), ('', False))
        (abgerissen/'alias_aus').unlink()
        code, zeilen, run = self.starten(art='weiter')
        self.assertEqual((code, json.loads((run/'env.json').read_text())['WINMAC_M4_VIS_ALIAS'], datei.exists()), (0, '0', True), zeilen)
        self.assertEqual([len([z for z in self.art(zeilen, a) if 'may be the reason on an M3 or M4' in z]) for a in ('note', 'dropout')], [1, 0])

    def test_ohne_strahlen_geht_es_auch_weiter(self):
        """Der zweite Fehler traf Auftraege, die Strahlenstrukturen bauten: zwei Aussetzer, und danach steht da, dass die Strahlen seitdem fehlten"""
        code, zeilen, run = self.starten(art='strahlen')
        self.assertEqual((code, self.art(zeilen, 'end'), self.art(zeilen, 'hang')), (0, ['The game has ended.'], []), zeilen)
        self.assertEqual([(z.split(' in this session')[0], 'without ray tracing' in z) for z in self.art(zeilen, 'dropout')], [('It dropped out 2 times', True)])
        w = json.loads((run/'Ende.json').read_text())['wache']
        self.assertEqual((w['weiter'], w['ohne_strahlen'], w['haenger']), (2, True, None))
        self.assertIn('Dropouts   2 of the graphics chip, the game went on, from one on without ray tracing', json.loads(self.rufen('logs', 'pack', '--json')[1])['summary'])

    def test_beendet_bevor_die_bruecke_urteilt(self):
        """Der Mensch beendet das Spiel in der ersten Sekunde nach einem Aussetzer: Dann hat nicht der Schutz es geschlossen, und das steht auch nicht da. Gesperrt bleibt es
        nur, wenn die Karte danach nicht frei wird"""
        def nach(p):
            while '"running"' not in p.stdout.readline():
                pass
            while not self.runs() or b'failed: code' not in (self.runs()[-1]/'Spiel.log').read_bytes():
                time.sleep(.02)
            os.killpg(p.pid, signal.SIGINT)
        code, zeilen, run = self.starten(art='zuletzt', nach=nach)
        self.assertEqual((self.art(zeilen, 'end'), self.art(zeilen, 'hang')), (['The game has ended.'], []), zeilen)
        satz, = self.art(zeilen, 'dropout')
        self.assertTrue(satz.startswith('It dropped out once in this session, right before the game ended. The chip is free again, so you can start the game again right away. '
                                        'Your progress is saved.'), satz)
        self.assertNotRegex(str(zeilen), 'closed right away|had an error')
        w = json.loads((run/'Ende.json').read_text())['wache']
        self.assertEqual((w['haenger'], w['weiter'], w['zuletzt'], wache.gesperrt(self.lage.orte)), (None, 1, True, ''))
        self.assertIn('The graphics chip dropped out in this session. You can still save its log', self.art(zeilen, 'log')[-1])
        self.assertIn('Dropouts   1 of the graphics chip, the last one right before the game was quit\n', json.loads(self.rufen('logs', 'pack', '--json')[1])['summary']+'\n')
        self.karte('100')
        code, zeilen, run = self.starten(art='zuletzt', nach=nach)
        satz, = self.art(zeilen, 'hang')
        self.assertTrue(satz.startswith('The graphics chip dropped out right before the game ended, and it does not look free yet.'), satz)
        self.assertIn('Please restart your Mac', satz)
        self.assertEqual((self.art(zeilen, 'dropout'), self.starten()[0]), ([], wache.GESPERRT))

    def test_beendet_aber_die_karte_ist_wieder_frei(self):
        for art in ('bremse', 'karte'):         # die Bruecke beendet es selbst; sie sagt gar nichts mehr, dann tut es die Wache
            with self.subTest(art=art):
                code, zeilen, run = self.starten(art=art)
                self.assertNotEqual(code, 0)
                self.assertEqual(self.art(zeilen, 'hang'), [])
                self.assertIn('you can start the game again right away', self.art(zeilen, 'end')[-1])
                self.assertNotEqual([z['code'] for z in zeilen if z['art'] == 'end'][-1], 0)        # daran erkennt es die App
                self.assertIn('can be started again', (run/'Wache.txt').read_text())
                self.assertEqual(self.starten()[0], 0)

    def test_bleibt_die_karte_beschaeftigt_muss_der_mac_neu_starten(self):
        self.karte('100')
        code, zeilen, _ = self.starten(art='bremse')
        self.assertIn('Please restart your Mac', self.art(zeilen, 'hang')[-1])
        self.assertEqual(self.starten()[0], wache.GESPERRT)

    def test_nicht_lesbar_oder_noch_da_bleibt_gesperrt(self):
        run = self.w/'lauf'
        run.mkdir()
        gesperrt = lambda last, weg: nachher.nach_haenger(run, time.time(), 'x', weg, last=lambda: last, pause=0)['gesperrt']
        self.assertEqual([gesperrt(0, True), gesperrt(-1, True), gesperrt(50, True), gesperrt(0, False)], [False, True, True, True])

    def test_streng_bleibt_es_wenn_man_will_oder_ein_teil_aelter_ist(self):
        self.assertEqual(self.schalter(), umgebung.WEITER)
        self.karte('0', WINMAC_M4_WEITER='0')
        self.neu_lesen()
        self.assertEqual(self.schalter(), {})
        code, zeilen, run = self.starten(art='weiter')
        self.assertNotEqual(code, 0)
        self.assertIn('Please restart your Mac', self.art(zeilen, 'hang')[-1])
        self.karte('0', WINMAC_M4_WEITER='600')         # von aussen geht es nur strenger
        self.neu_lesen()
        self.assertEqual(self.schalter(), umgebung.WEITER)
        for datei, inhalt in ((self.w/'hybrid/probe.exe', b'exe'), (self.lage.orte.hybrid.so, b'WINMAC_M4_NOTBREMSE')):
            gut = datei.read_bytes()
            datei.write_bytes(inhalt)
            self.neu_lesen()
            self.assertEqual(self.schalter(), {}, datei)
            datei.write_bytes(gut)


class Abbruch(Basis):
    def test_abbruch_aus_der_app(self):
        def nach(p):
            while '"running"' not in p.stdout.readline():
                pass
            for _ in range(600):                    # bis das Spiel wirklich spielt: Auf einem beschaeftigten Mac dauert das
                if any('gespielt' in x.read_text() for x in self.w.glob('Laeufe.noindex/**/Slot~1/daten')):
                    break
                time.sleep(0.05)
            time.sleep(1)
            p.send_signal(signal.SIGINT)
        code, zeilen, run = self.starten('--log', 'on', art='laeuft', nach=nach)
        self.assertFalse(wache.merkdatei(self.lage.orte).exists())
        self.assertIn('has ended', self.art(zeilen, 'end')[0])
        s = json.loads(zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']).read('summary.json'))
        self.assertEqual(s['hang'], '')
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text().count('gespielt'), 1)

    def test_abbruch_im_ersten_augenblick(self):
        """"Quit game" sofort nach dem Start: Die Begleiter des Spiels sind noch nicht alle da. Es ist trotzdem ein gewoehnliches Ende."""
        for ms in (0, 2, 8, 20, 50):
            def nach(p):
                while '"running"' not in p.stdout.readline():
                    pass
                time.sleep(ms/1000)
                os.killpg(p.pid, signal.SIGINT)         # so schickt es die App: an alle Prozesse des Starters
            code, zeilen, run = self.starten(art='laeuft', nach=nach)
            with self.subTest(ms=ms):
                self.assertIn('has ended', ' '.join(self.art(zeilen, 'end')), zeilen)
                self.assertIsNone(run)                  # alles abgeschlossen und weggeraeumt
                self.assertEqual(uebrig(self.w), [])

    def test_abbruch_vor_dem_spiel(self):
        """Noch beim Kopieren abgebrochen: Das Spiel startet nicht, und der naechste Start raeumt den angefangenen Ordner weg."""
        def nach(p):
            while 'fresh copies' not in p.stdout.readline():
                pass
            os.killpg(p.pid, signal.SIGINT)
        code, zeilen, run = self.starten(art='laeuft', nach=nach)
        self.assertEqual((code, self.art(zeilen, 'running'), self.art(zeilen, 'hang')), (130, [], []), zeilen)
        self.assertEqual(uebrig(self.w), [])
        self.assertEqual(self.starten()[0], 0)
        self.assertEqual(self.runs(), [])

    def test_app_zu_waehrend_das_spiel_laeuft(self):
        """Schliesst jemand die App, laeuft die Wache weiter, und der Lauf wird sauber abgeschlossen."""
        self.drehbuch('laeuft')
        p = sp.Popen(self.befehl('start', '--profile', 'standard', '--version', self.fassung, '--for-app'), stdout=sp.PIPE, stderr=sp.DEVNULL,
                     start_new_session=True)
        time.sleep(3)
        p.stdout.close()
        time.sleep(1)
        p.send_signal(signal.SIGTERM)
        p.wait(60)
        self.assertEqual(self.runs(), [])
        self.assertTrue((self.stand_ordner/'current/Slot~1/daten').is_file())

    def test_strom_weg_mitten_im_spiel(self):
        """Alles stirbt auf einen Schlag. Der naechste Start rettet den Spielstand und raeumt auf."""
        self.drehbuch('laeuft')
        p = sp.Popen(self.befehl('start', '--profile', 'standard', '--version', self.fassung, '--for-app'), stdout=sp.DEVNULL, stderr=sp.DEVNULL,
                     start_new_session=True)
        time.sleep(4)
        os.killpg(p.pid, signal.SIGKILL)
        p.wait()
        time.sleep(1.5)
        self.assertEqual(len(self.runs()), 1)
        self.assertFalse(self.stand_ordner.exists())
        # Dazu ein juengerer Ordner, in dem es schon beim Kopieren endete: Er darf den echten Lauf nicht verdraengen.
        neuer = self.w/'Laeufe.noindex/20991231-235959-000000_Hybrid_1'
        (neuer/'Spielkopie').mkdir(parents=True)
        (neuer/'Start.json').write_text(json.dumps(dict(starter=lauf.WIR)))
        code, zeilen, _ = self.starten()
        self.assertFalse(neuer.exists())
        self.assertEqual(code, 0, zeilen)
        self.assertIn('cut off', self.art(zeilen, 'step')[0])
        self.assertIn('Your progress is saved', ' '.join(self.art(zeilen, 'note')))
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text().count('gespielt'), 2)

    def test_zweiter_start_wird_abgelehnt(self):
        with lauf.allein(self.lage.orte):
            code, zeilen, run = self.starten()
        self.assertEqual((code, run), (1, None))
        self.assertEqual(zeilen[-1]['art'], 'error')
        self.assertIn('running already', zeilen[-1]['text'])

    def test_werkstatt_und_spiel_schliessen_sich_aus(self):
        s = self.w/'zustand/speicher/Karte/werkstatt'
        s.mkdir(parents=True)
        import fcntl
        with (s/'sperre').open('w') as h:
            fcntl.flock(h, fcntl.LOCK_EX)
            with self.assertRaisesRegex(ValueError, 'running already'):
                with lauf.allein(self.lage.orte):
                    pass
        with lauf.allein(self.lage.orte):
            pass


class Benchmark(Basis):
    """Der eingebaute Benchmark: eigener Spielstand, feste Einstellungen, 4 Minuten, und das Spiel geht von selbst zu. Vom Menschen vor dem Mac bleibt alles, wie es war."""

    def fahren(self, art, *mehr):
        """(Code, Meldungen, Zusammenfassung, Protokoll). Nach einem fertigen Benchmark ist kein Protokoll dabei"""
        self.drehbuch(art)
        p = sp.run(self.befehl('start', '--version', self.fassung, '--for-app', *mehr), capture_output=True, text=True, timeout=25)
        zeilen = [json.loads(z) for z in p.stdout.splitlines()]
        log = next((z['log'] for z in zeilen if z.get('log')), None)
        if not log:
            return p.returncode, zeilen, None, ''
        with zipfile.ZipFile(log['path']) as paket:
            text = paket.read('game.log').decode() if 'game.log' in paket.namelist() else None
            return p.returncode, zeilen, dict(json.loads(paket.read('summary.json')), log=log), text

    def test_vier_minuten(self):
        code, zeilen, s, text = self.fahren('benchmark', '--benchmark', 's')
        self.assertEqual(code, 0, zeilen)
        self.assertEqual(self.art(zeilen, 'end'), ['The game has ended.'])
        schritte = ' '.join(self.art(zeilen, 'step'))
        for stueck in ('fresh copies of the Wine profile, the save of the benchmark', "Raul's mission is right next to you", 'running, for 4 minutes', 'is done. The game closes by itself'):
            self.assertIn(stueck, schritte)
        self.assertIn('Benchmark: 28.6 real frames per second on average, 28.6 in the median, over 4 minutes.', self.art(zeilen, 'note'))
        self.assertEqual((s['ended'], s['performance']['seconds'], s['benchmark_run']), ('benchmark finished', 240, dict(
            profile='s', differs=['own title notes', 'no fixes for water and fog', 'not known whether the shaders are prepared'], save=benchmark.SUMME[:8],
            finished=True, front_pct=None)))
        self.assertEqual((s['log']['benchmark']['builtin'], s['log']['benchmark']['reason']), ('Xbox Series S', ''))
        self.assertIn('\ndifferent on this Mac: own title notes, ', bericht.text(s, s['benchmark'], 'world'))
        self.assertIsNone(text)             # dieses Paket kommt in eine oeffentliche Meldung
        self.assertEqual((self.w/'nach vorn').read_text(), '..')        # vor dem Spiel, und danach, weil das Ergebnis aufgeht
        self.assertEqual(s['switches'][benchmark.UHR], str(benchmark.gespeichert()+3600))       # im Spiel ist es eine Stunde nach dem Speichern
        # nichts davon bleibt haengen: kein Spielstand, keine Einstellung, keine gelernten Shader
        self.assertEqual({p.name for p in (self.w/'zustand').iterdir()}, {'pfade.json', 'starter.lock', 'Session Logs'})
        self.assertEqual((self.w/'stand/Slot~1/daten').read_text(), 'Spielstand\n')
        self.assertEqual(self.runs(), [])
        code, text = self.rufen('logs', 'report')
        self.assertEqual(code, 0, text)
        self.assertIn('https://github.com/TheHandsomeShr3k/HybridMac/issues/new?title=Benchmark%20Series%20S%3A%2028.6%20FPS%20on%20M5%20Pro%2C%2024%20GB&body=', text)

    def test_shader_fehlen_noch(self):
        """Etwa nach einem neuen macOS: Das Ergebnis ist dann zu niedrig, und das steht dabei. Weiss die Werkstatt nichts, steht auch das da."""
        stand = dict(ok=True, done=False, small=False, ready=9, total=12)
        for mehr, soll in (({}, ['Shaders 9 of 12 prepared']), (dict(done=True), []), (dict(small=True), []), (dict(ok=False, ready=0, total=0), ['not known whether the shaders are prepared'])):
            with mock.patch.object(benchmark.werkstatt, 'stand', lambda orte: dict(stand, **mehr)):
                self.assertEqual(benchmark.ohne_shader(self.lage.orte), soll)

    def test_war_das_spiel_vorn(self):
        """Gefragt wird nur, solange gezaehlt wird, und das Ergebnis sagt es, wenn etwas davor war."""
        a, stufen, job = benchmark.Ablauf(None), iter((0, 1, 2, 2, 2, 2, 3)), mock.Mock(pid=7)

        def poll():
            a.stufe = next(stufen)
        job.poll = poll
        with mock.patch.object(wache, 'vorn', side_effect=[(7, 'spiel'), (7, 'spiel'), (9, 'Fenster davor'), (0, '')]):
            a.vorn_zaehlen(job, 0)
        self.assertEqual(a.vorn, [True, True, False, False])
        for k in range(7201+3000):
            for art in '4444p':
                a.zeile(b'GPUCLOCK %c %d %d %d %d %d 1' % (ord(art), k, k*33340000, k*33340000+10**6, k*33340000+30*10**6, k*33340000+31*10**6))
        z = a.ergebnis()
        self.assertEqual((z['fertig'], z['vorn_pct'], z['limited_by']), (True, 50, '30 FPS limit'))
        for stueck in ('30.0 real frames per second', 'The game itself asks for 30 and no more. The graphics chip needed 29.0 of the 33.3 ms', 'in front for only 50 % of the time', 'Better do it once more'):
            self.assertIn(stueck, benchmark.satz(z))
        self.assertNotIn('in front', benchmark.satz(dict(z, vorn_pct=100)))

    def test_sekunde_fuer_sekunde(self):
        """Wie im Spiel: Jede Sekunde kommen 30 Bilder dazu. Ein Menue mit vier Auftraegen ist nicht die Welt, und zu geht das Spiel erst nach vollen 4 Minuten."""
        zu = []
        a = benchmark.Ablauf(lambda: zu.append(1))
        with mock.patch.object(wache, 'sagen'):
            for i in range(1, 12000):
                for k in range(4 if i <= 1000 else 8, 0, -1):
                    a.zeile(b'GPUCLOCK %s %d %d %d %d 0 1' % (b'p' if k == 1 else b'4', i, i*33*10**6, i*33*10**6+1, i*33*10**6+30*10**6))
                if i % 30 == 0:
                    a.blick()
                if zu:
                    break
        self.assertEqual(a.da, 986*33*10**6+30*10**6)       # 135 von 150 Bildern reichen
        self.assertTrue(a.ergebnis()['fertig'])

    def test_fenster_verdeckt(self):
        """Fehlen Bilder, gibt es keine Zahl. Und selbst ein Fehler beim Packen haelt den naechsten Start nicht auf."""
        bilder, t = [], 0
        for i in range(2000):
            ms = 245000 if i == 1745 else 35
            t += ms
            bilder.append((i, t*10**6, ms, 30., 5., 0., 8))
        self.assertEqual(bericht.strecke(bilder), [])
        run = self.w/'Laeufe.noindex/20261225-100000-000000_Hybrid_1'
        run.mkdir(parents=True)
        (run/'Start.json').write_text(json.dumps(dict(starter=lauf.WIR, command=['wine'], wahl=dict(self.wahl, log='on'))))
        with mock.patch.object(lauf.protokoll, 'packen', side_effect=IndexError), mock.patch.object(wache, 'sagen'):
            lauf.nachholen(self.lage.orte)
        self.assertTrue((run/'fertig').exists())

    def test_nichts_bleibt_und_nichts_wird_gelesen(self):
        meta = dict(benchmark=dict(profile='x', differs=[]), kopie=dict(vorgewaermt=True))
        ende = dict(game_exit=0, abbruch='15:11:25', protokoll=dict(schutz=True))      # so endet das echte Spiel, wenn der Starter es schliesst
        with mock.patch.object(kopie, 'lernen', side_effect=AssertionError('learned')), mock.patch.object(lauf, 'Staende', side_effect=AssertionError('read')):
            lauf.lernen(self.w, self.lage, self.wahl, meta, ende)
            lauf.vorbedingungen(self.lage, self.wahl, 'x')

    def test_haenger_beim_schliessen(self):
        """Haengt die Grafikkarte, waehrend der fertige Benchmark das Spiel schliesst, bleibt es ein Haenger und wird kein gutes Ende."""
        def spielen(*args):
            args[-1].update(gestartet=True, game_exit=97, abbruch='15:11:25', wache=dict(bilder=9000, haenger='no finished command buffer for 6 s'),
                            benchmark=dict(fertig=True, sekunden=240, average_fps=30., median_fps=30., gpu_ms=29., limited_by='30 FPS limit', vorn_pct=None))
        with mock.patch.object(lauf, 'spielen', spielen), mock.patch.object(lauf, 'bereiten'), mock.patch.object(zaun, 'bauen', lambda *a: []), \
                mock.patch.object(lauf.nebenbei, 'Fremdlast'), mock.patch.object(lauf, 'aufheben'), mock.patch.object(lauf, 'schreiben'), mock.patch.object(wache, 'zeichen_an'), mock.patch.object(wache, 'sagen'):
            self.assertEqual(lauf.starten(self.lage, self.wahl, bench='x'), 97)

    def test_fertig_nach_einem_aussetzer(self):
        """Die Grafikkarte setzte aus, es ging weiter, und der Benchmark wurde fertig: ein gutes Ende. Sagte niemand, dass es weitergeht, ist es keines"""
        for weiter, haenger, code in ((1, None, 0), (0, None, 1), (1, 'graphics error: x', 1)):
            def spielen(*args):
                args[-1].update(gestartet=True, game_exit=-9, abbruch='15:11:25', wache=dict(bilder=9000, haenger=haenger, weiter=weiter, zurueck=''), protokoll=dict(fehler_karte=True),
                                benchmark=dict(fertig=True, sekunden=240, average_fps=30., median_fps=30., gpu_ms=29., limited_by='30 FPS limit', vorn_pct=None))
            with mock.patch.object(lauf, 'spielen', spielen), mock.patch.object(lauf, 'bereiten'), mock.patch.object(zaun, 'bauen', lambda *a: []), \
                    mock.patch.object(lauf.nebenbei, 'Fremdlast'), mock.patch.object(lauf, 'aufheben'), mock.patch.object(lauf, 'schreiben'), mock.patch.object(wache, 'zeichen_an'), \
                    mock.patch.object(wache, 'sagen'), mock.patch.object(wache, 'sichern'), mock.patch.object(wache, 'kartenberichte'):
                self.assertEqual(lauf.starten(self.lage, self.wahl, bench='x'), code, (weiter, haenger))

    def test_zu_frueh_beendet(self):
        code, zeilen, s, text = self.fahren('kurz', '--benchmark', 'x')
        self.assertEqual((code, s['ended'], s['benchmark'], s['benchmark_run']['finished']), (0, 'normal', {}, False), zeilen)
        self.assertIn('The benchmark was not finished: the game closed after 31 of its 240 seconds.', ' '.join(self.art(zeilen, 'note')))
        self.assertEqual((self.w/'nach vorn').read_text(), '.')
        # der Spielstand kam mit seinen Zeiten an
        with zipfile.ZipFile(benchmark.DATEI) as z:
            soll = {'save: ./%s %d %s' % (i.filename, i.file_size, i.comment.decode()) for i in z.infolist()}
        self.assertLessEqual(soll, set(text.splitlines()))
        self.assertNotIn('ZAUN OFFEN', text)
        self.assertFalse(self.stand_ordner.exists())
        code, text = self.rufen('logs', 'report')
        self.assertEqual(code, 1)
        self.assertIn('was not finished, so there is no result', text)

    def test_seine_einstellungen_gelten(self):
        """Die Vorgabe steht hier noch einmal. Aenderte sonst jemand die beiden Profile, liessen sich neue Ergebnisse still nicht mehr mit den alten
        vergleichen."""
        fest = dict(output='1080p', inner='1280x720', fsr4='on', sharpness='game', raytracing='on', draw_distance=.7, pedestrians=.5, traffic=.5, prewarmed='on', log='on', log_level='medium',
                    frame_rate='30')
        rate = o.Option('frame_rate', 'Frame rate', 'picture', tuple(o.Wert(x, x) for x in ('30', '40', '60', 'max')), '', ())
        for art in 'xs':
            for x in ('30', '40', '60', 'max'):
                with mock.patch.dict(o.NACH_ID, frame_rate=rate):
                    w = benchmark.wunsch(art, dict(o.STANDARD, controller='xbox', version='original', output='1440p', traffic=1.5, fsr4='off', log='off', frame_rate=x))
                self.assertEqual(w, dict(o.STANDARD, console=art, controller='xbox', version='hybrid', **fest))
                self.assertEqual((o.groesse(w), bericht.ziel(w)), (((1920, 1080), (1280, 720)), 30))
        with mock.patch.dict(o.NACH_ID):        # kennt die Liste der Optionen sie nicht, fehlt sie einfach, und auch das heisst 30
            o.NACH_ID.pop('frame_rate', None)
            w = benchmark.wunsch('x', {n: x for n, x in o.STANDARD.items() if n != 'frame_rate'})
            self.assertEqual((bericht.ziel(w), benchmark.anders('x', w)), (30, []))
        self.assertEqual((bericht.WEG_S, bericht.MESSEN_S), (60, 240))
        for mehr in (('--fsr4', 'off'), ('--profile', 'max'), ('--version', 'original'), *[('--frame-rate', '60')]*('frame_rate' in o.NACH_ID)):
            code, text = self.rufen('start', '--benchmark', 'x', *mehr)
            self.assertEqual(code, 1)
            self.assertIn('always uses its own settings', text)

    def test_was_ein_mac_nicht_kann(self):
        klein = Lage(self.lage.orte, dict(geraet=dict(GERAET, chip='Apple M4', familie=1009, ram_gib=16), optionen={}))
        a = benchmark.anzeige(klein, self.wahl)
        x, s = a['values']
        self.assertEqual((a['chosen'], a['reason'], s['blocked']), ('s', '', ''))
        self.assertRegex(x['blocked'], r'^Series X: Needs \d+ GB of memory')
        self.assertNotIn('FSR 4', s['text'])        # auch vor dem M5 dieselben Einstellungen, wenn die Laufzeit da ist
        self.assertEqual(benchmark.anders('s', o.angepasst(benchmark.wunsch('s', self.wahl), klein)[0]), ['Start prewarmed Off'])
        self.assertNotIn('M5 shader', s['text'])
        # Wer "M3/M4 Experimental Shader Speedup" an hat, faehrt auch den Benchmark damit. Das steht vorher da und im Ergebnis
        an = dict(self.wahl, m5_shaders='on')
        self.assertIn('"M3/M4 Experimental Shader Speedup" is on, and the result will say so.', benchmark.anzeige(klein, an)['values'][1]['text'])
        self.assertIn('M3/M4 Experimental Shader Speedup On', benchmark.anders('s', o.angepasst(benchmark.wunsch('s', an), klein)[0]))
        alt = Lage(self.lage.orte, dict(geraet=GERAET, optionen=dict(metal4=dict(geht='nein', grund='Metal says this Mac has no Metal 4.'))))
        self.assertIn('needs Metal 4', benchmark.anzeige(alt, self.wahl)['reason'])
        self.assertEqual(a['settings'], 'Always the same settings: 1280 × 720 shown at 1920 × 1080, FSR 4, ray tracing, draw distance 70 %, pedestrians and traffic 50 %, at most 30 frames per second.')

    def test_zu_wenig_speicher_fuer_beide(self):
        """Genannt wird die Konsole, die weniger braucht. Sonst stehen im selben Fenster zwei Zahlen."""
        nein = {'series_'+k: dict(id='series_'+k, geht='nein', grund='Needs %d GB of memory.' % gb) for k, gb in (('x', 24), ('s', 16))}
        klein = Lage(self.lage.orte, dict(geraet=dict(GERAET, chip='Apple M1', familie=1007, ram_gib=8), optionen=nein))
        self.assertIn('Needs 16 GB', benchmark.anzeige(klein, self.wahl)['reason'])

    def test_frage_im_terminal(self):
        """Ohne vorbereitete Shader steht vor dem Start, dass das Ergebnis zu niedrig wird. Strg+D an der Frage ist kein Absturz."""
        pfade = json.loads(self.pfade.read_text())
        pfade['hybrid'].pop('warmcache')
        self.pfade.write_text(json.dumps(pfade))
        befehl, text = self.befehl('start', '--version', 'hybrid', '--benchmark', 'X'), b''
        pid, fd = pty.fork()
        if not pid:
            os.execv(befehl[0], befehl)
        with contextlib.suppress(OSError), open(fd, 'r+b', 0) as h:
            while neu := h.read(9999):
                text += neu
                if b'to leave' in neu:
                    h.write(b'\x04')
        self.assertEqual(os.waitpid(pid, 0)[1] >> 8, 130, text.decode())
        self.assertIn(b'the result is too low', text)
        self.assertNotIn(b'Traceback', text)

    def test_der_spielstand_laeuft_ab(self):
        """Drei Wochen nach dem Speichern begaenne das Spiel woanders. Nur wenn winmac.exe die Uhr stellen kann, gilt der Spielstand fuer immer."""
        spaet = benchmark.gespeichert()+20*86400
        for exe, jetzt, geht in (('exe', spaet-1, True), ('exe', spaet, False), ('exe '+benchmark.UHR, spaet, True)):
            (self.w/'hybrid'/'probe.exe').write_text(exe)
            self.neu_lesen()
            with mock.patch.object(benchmark.time, 'time', lambda: jetzt):
                grund = benchmark.anzeige(self.lage, self.wahl)['reason']
            self.assertEqual(grund.partition(' from ')[0], '' if geht else 'The save of this benchmark is')
            if not geht:        # im Terminal fragt niemand vorher, da muss es der Start selbst merken
                with mock.patch.object(benchmark.time, 'time', lambda: jetzt), mock.patch.object(wache, 'zeichen_an'), self.assertRaisesRegex(ValueError, 'too old by now'):
                    lauf.starten(self.lage, self.wahl, bench=self.wahl['console'])

    def test_falscher_spielstand(self):
        falsch = self.w/'save.zip'
        self.assertNotEqual(benchmark.packen(self.w/'stand', falsch), benchmark.SUMME)
        with mock.patch.object(benchmark, 'DATEI', falsch), self.assertRaisesRegex(ValueError, 'not the right one'):
            benchmark.auspacken(self.w/'neu')
        with mock.patch.object(benchmark, 'DATEI', falsch), mock.patch.object(benchmark, 'SUMME', benchmark.packen(self.w/'stand', falsch)):
            self.assertEqual(kopie.abdruck(benchmark.auspacken(self.w/'neu')), kopie.abdruck(self.w/'stand'))

    def test_strom_weg_im_benchmark(self):
        """Der Spielstand des Benchmarks darf nie zum eigenen werden, und ein eigener Lauf davor wird trotzdem gerettet."""
        for tag, bench in (('20261224', {}), ('20261225', dict(benchmark=dict(profile='x', differs=[])))):
            run = self.w/('Laeufe.noindex/%s-100000-000000_Hybrid_1' % tag)
            hier = kopie.im_profil(self.w/'hybrid'/'prefix', lauf.Staende(self.lage.orte).ziel).relative_to(self.w/'hybrid')
            (run/'Spielkopie'/hier/'Slot~1').mkdir(parents=True)
            (run/'Spielkopie'/hier/'Slot~1/daten').write_text('vom '+tag)
            (run/'Start.json').write_text(json.dumps(dict(starter=lauf.WIR, command=['wine'], wahl=self.wahl, **bench)))
        lauf.nachholen(self.lage.orte)
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text(), 'vom 20261224')
        self.assertFalse((self.stand_ordner/'earlier').exists())


class Gelernt(unittest.TestCase):
    """Die Liste der gebrauchten Pipelines: ohne neue Dateien, bei voller Liste und mit einem spaeter neu vorbereiteten Speicher."""
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.w = Path(t.name).resolve()
        self.warm, self.lauf, self.gelernt = self.w/'warm', self.w/'lauf', self.w/'gelernt'
        self.schreiben(self.warm, range(3))

    def schreiben(self, ordner, nummern):
        p = ordner/kopie.LISTE
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(''.join('%032x\n' % n for n in nummern))

    def lesen(self, p):
        return [int(x, 16) for x in kopie.liste_lesen(p)]

    def neuer_lauf(self, gespielt):
        """Ein Start mit frischer Kopie. Das Spiel schreibt am Ende, was es brauchte, vor den Rest."""
        if self.lauf.exists():
            shutil.rmtree(self.lauf)
        shutil.copytree(self.warm, self.lauf)
        kopie.gelerntes_dazu(self.lauf, self.gelernt)
        vorher = self.lesen(self.lauf/kopie.LISTE)
        self.schreiben(self.lauf, list(dict.fromkeys([*gespielt, *vorher]))[:kopie.LISTE_MAX])
        return vorher, kopie.lernen(self.lauf, self.warm, self.gelernt)

    def test_liste_bleibt_ohne_neue_dateien(self):
        self.assertEqual(self.neuer_lauf([50, 51, 1]), ([0, 1, 2], (0, '')))
        self.assertEqual({p.name for p in self.gelernt.rglob('*')}, {'early-pipelines.txt'})
        vorher, _ = self.neuer_lauf([60])
        self.assertEqual(vorher, [50, 51, 1, 0, 2])                       # der zweite Start laedt gleich, was der erste brauchte
        self.assertEqual(self.lesen(self.gelernt/'early-pipelines.txt'), [60, 50, 51, 1, 0, 2])
        self.assertEqual(self.lesen(self.warm/kopie.LISTE), [0, 1, 2])

    def test_nichts_neues_schreibt_nichts(self):
        self.assertEqual(self.neuer_lauf([2, 0])[1], (0, ''))
        self.assertFalse(self.gelernt.exists())

    def test_volle_liste(self):
        """Ist kein Platz mehr, geht das am laengsten Ungebrauchte, und die gelernte Liste gilt trotzdem."""
        self.schreiben(self.warm, range(kopie.LISTE_MAX))
        self.neuer_lauf(range(90000, 90010))
        vorher, _ = self.neuer_lauf([90003])
        self.assertEqual((len(vorher), vorher[:10]), (kopie.LISTE_MAX, list(range(90000, 90010))))

    def test_neu_vorbereitete_shader(self):
        """Der neue Speicher bringt eine laengere Liste mit: Nichts daraus geht verloren, das Gebrauchte bleibt vorn."""
        self.neuer_lauf([50])
        self.schreiben(self.warm, [0, 1, 2, 70, 71])
        self.assertEqual(self.neuer_lauf([50])[0], [50, 0, 1, 2, 70, 71])

    def test_kaputte_oder_leere_liste(self):
        self.neuer_lauf([50])
        (self.gelernt/'early-pipelines.txt').write_text('Unsinn\n%032x\n../x\n' % 5)
        self.assertEqual(self.neuer_lauf([5])[0], [5, 0, 1, 2])
        (self.gelernt/'early-pipelines.txt').write_text('')
        self.assertEqual(self.neuer_lauf([9])[0], [0, 1, 2])
        (self.lauf/kopie.LISTE).unlink()
        self.assertEqual(kopie.lernen(self.lauf, self.warm, self.gelernt), (0, ''))
        self.assertEqual(self.lesen(self.gelernt/'early-pipelines.txt'), [9, 0, 1, 2])


class Hybrid(Basis):
    def test_abgestuerzt_und_noch_einmal(self):
        code, zeilen, run = self.starten(art='absturz')
        self.assertEqual(code, 5, zeilen)
        self.assertTrue(json.loads((run/'Start.json').read_text())['command'][3].endswith('/wine/bin/wine-app'))
        self.assertLessEqual(umgebung.GRUND['ton'].items(), json.loads((run/'env.json').read_text()).items())
        self.eingezaeunt(run)
        self.assertEqual(self.starten()[0], 0)

    def test_umstieg_von_xbox(self):
        """Mit einem "Xbox" von frueher startet das Spiel auf dem direkten Weg. Den Satz dazu gibt es auch, wenn der Start gleich danach scheitert, denn gespeichert ist
        der Umstieg da schon. Wer danach selbst den Weg ueber Wine waehlt, behaelt ihn. Ein aelteres Programm naehme auf dem direkten Weg nur einen DualSense:
        Damit bleibt alles, wie es war, bis das neue benutzt wird."""
        auswahl, merker, drehbuch = self.w/'zustand/auswahl.json', self.w/'zustand/controller-umgestellt', self.w/'spiel/probe_titel.exe'

        def start(*worte):
            _, zeilen, run = self.starten(*worte, art='absturz')
            e = json.loads((run/'env.json').read_text()) if run else {}
            return ([z['text'] for z in zeilen].count(umstieg.SATZ), e.get('WINMAC_CONTROLLER'), e.get('WINMAC_NATIVE_PADS'), json.loads(auswahl.read_text())['controller'], merker.exists())
        auswahl.write_text(json.dumps(dict(self.wahl, controller='xbox')))
        self.assertEqual(start(), (0, 'xbox', None, 'xbox', False))
        (self.w/'hybrid'/'probe.exe').write_text('exe WINMAC_NATIVE_PADS')
        self.assertEqual(start(), (1, 'dualsense', 'any', 'dualsense', True))
        self.assertEqual(start(), (0, 'dualsense', 'any', 'dualsense', True))
        self.assertEqual([start(*w) for w in (('--controller', 'xbox'), ())], [(0, 'xbox', None, 'xbox', True)]*2)
        merker.unlink()
        for run in self.runs():
            shutil.rmtree(run)
        drehbuch.rename(drehbuch.with_suffix('.weg'))
        self.assertEqual(start(), (1, None, None, 'dualsense', True))

    def test_falsche_bruecke(self):
        bruecke_bauen(self.w/'hybrid/bruecke/aarch64-unix/winmac_metal.so', 'x86_64')
        self.assertIn('not built for this version', self.lage.orte.hybrid.fehlt())

    def test_bruecke_ohne_schutz(self):
        bruecke_bauen(self.w/'hybrid/bruecke/aarch64-unix/winmac_metal.so', 'arm64', ('WINMAC_M4_FLUG',))
        self.assertIn('no hang protection', self.lage.orte.hybrid.fehlt())
        code, zeilen, run = self.starten()
        self.assertEqual((code, run), (1, None))
        self.assertIn('no hang protection', zeilen[-1]['text'])

    def test_nur_die_fruehere_fassung(self):
        """Ein Mac, auf dem nur Classic eingerichtet ist: Nichts startet, auch nicht das Original, und der Satz nennt Setup"""
        original_bauen(self.w/'zustand')
        pfade = json.loads(self.pfade.read_text())
        pfade['klassisch'] = pfade.pop('hybrid')
        self.pfade.write_text(json.dumps(pfade))
        (self.w/'zustand/auswahl.json').write_text(json.dumps(dict(self.wahl, version='classic', draw_distance=.6)))
        self.neu_lesen()
        self.assertEqual((self.lage.orte.da, self.rufen('ready')[0]), (False, 1))
        satz = 'This Mac was set up with Classic, which is no longer part of HybridMac. Run Setup once'
        p = sp.run(self.befehl('start', '--for-app'), capture_output=True, text=True, timeout=30)
        self.assertEqual((p.returncode, self.runs()), (1, []), p.stdout+p.stderr)
        self.assertIn(satz, json.loads(p.stdout.splitlines()[-1])['text'])
        z = json.loads(self.rufen('state', '--json')[1].splitlines()[-1])
        self.assertEqual((z['choice']['version'], z['choice']['draw_distance'], z['start']['ok']), ('hybrid', .6, False))
        self.assertIn(satz, z['start']['reason'])

    def test_logs_der_frueheren_fassung(self):
        """Ging der Mac mitten in einem Lauf mit Classic aus, rettet auch diese Fassung den Spielstand und das Log. Das Log nennt weiter seinen Namen"""
        run = self.w/'Laeufe.noindex/20261225-100000-000000_Classic_1'
        hier = kopie.im_profil(self.w/'hybrid'/'prefix', lauf.Staende(self.lage.orte).ziel).relative_to(self.w/'hybrid')
        (run/'Spielkopie'/hier/'Slot~1').mkdir(parents=True)
        (run/'Spielkopie'/hier/'Slot~1/daten').write_text('mit Classic')
        (run/'Spiel.log').write_text('winmac 0.1.1\n')
        (run/'Start.json').write_text(json.dumps(dict(starter=lauf.WIR, command=['wine'], wahl=dict(self.wahl, version='classic', log='on'))))
        lauf.nachholen(self.lage.orte)
        self.assertEqual([lauf.protokoll.angaben(p)['version'] for p in lauf.protokoll.alle(self.lage.orte)], ['Classic'])
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text(), 'mit Classic')


class Original(Basis):
    def setUp(self):
        super().setUp()
        self.baum = original_bauen(self.w/'zustand')
        self.fassung = 'original'

    def test_eigene_welt(self):
        code, zeilen, run = self.starten('--log', 'on')
        self.assertEqual(code, 0, zeilen)
        self.assertIn('no protection against a hanging', ' '.join(self.art(zeilen, 'note')))
        umg = dict(z.split('=', 1) for z in (self.baum/'tools/macos/umgebung').read_text().splitlines() if '=' in z)
        self.assertEqual(sorted(k for k in umg if k.startswith('WINMAC_')), ['WINMAC_CONSOLE', 'WINMAC_DATA_DIR', 'WINMAC_METALFX_FG', 'WINMAC_METALFX_FG_CLEAN'])
        self.assertEqual((umg['WINMAC_CONSOLE'], umg['WINMAC_METALFX_FG']), ('series-x', '0'))       # von sich aus haette es Zwischenbilder an
        # eigener Ort fuer Spielstaende, mit einer Kopie begonnen; unser eigener Stand bleibt unberuehrt
        self.assertEqual(next((self.w/'zustand/original/data').rglob('daten')).read_text(), 'Spielstand\n')
        self.assertFalse(self.stand_ordner.exists())
        paket = zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path'])
        self.assertNotIn(b'ZAUN OFFEN', paket.read('game.log'))
        s = json.loads(paket.read('summary.json'))
        self.assertEqual(s['version']['name'], 'Original v0.1.1')
        self.assertEqual(s['performance']['average_fps'], 30.14)

    def test_grafikfehler_beendet_auch_das_original(self):
        code, zeilen, run = self.starten(art='karte')
        self.assertNotEqual(code, 0)
        self.assertTrue(self.art(zeilen, 'hang'))
        self.assertTrue(wache.merkdatei(self.lage.orte).is_file())
        self.eingezaeunt(run)

    def test_nicht_installiert(self):
        (self.w/'zustand/original/original.json').unlink()
        code, zeilen, run = self.starten()
        self.assertEqual(code, 1)
        self.assertIn('Not installed', zeilen[-1]['text'])

    def test_nur_zur_wahl_wenn_es_da_ist(self):
        def zur_wahl(version):
            return [w['id'] for w in fenster.option(o.NACH_ID['version'], dict(o.STANDARD, version=version), self.lage)['values']]
        self.assertEqual(zur_wahl('hybrid'), ['hybrid', 'original'])
        (self.w/'zustand/original/original.json').unlink()
        self.assertEqual(zur_wahl('hybrid'), ['hybrid'])
        self.assertEqual(zur_wahl('original'), ['hybrid', 'original'])        # gewaehlt und danach geloescht: grau, mit dem Grund


class Wachen(Basis):
    """Die Regel "10 s kein Auftrag bei voller Karte" mit einer gestellten Uhr und gestellter Auslastung."""

    def regel(self, last, zeilen=(b'winmac_metal: Waechter an: x, Flugschreiber an', b'GPUCLOCK p 1')):
        self.t = 0.
        r = haengt.Haengt(uhr=lambda: self.t, last=lambda: last(self.t))
        for z in zeilen:
            r.zeile(z)
        return r

    def bis(self, r, ende, je_sekunde=lambda r, t: r.zeile(b'ton lebt')):
        while self.t < ende:
            self.t += 1
            je_sekunde(r, self.t)
            grund = r.blick()
            if grund:
                return self.t, grund
        return None, None

    def test_voller_haenger_loest_nach_zehn_sekunden_aus(self):
        r = self.regel(lambda t: 100)
        r.zeile(b'winmac_metal: FLUG seit 3.0 s kein Auftrag fertig, 2 offen, Karte zu 100 %')
        t, grund = self.bis(r, 30)
        self.assertEqual(t, 10)
        self.assertIn('no finished command buffer', grund)

    def test_leere_karte_und_fehlender_flugschreiber_loesen_nicht_aus(self):
        self.assertEqual(self.bis(self.regel(lambda t: 20), 60), (None, None))
        self.assertEqual(self.bis(self.regel(lambda t: -1), 60), (None, None))
        self.assertEqual(self.bis(self.regel(lambda t: 100), 60), (None, None))     # Flugschreiber an, aber keine Zeile von ihm

    def test_schlaf_und_spielende_loesen_nicht_aus(self):
        r = self.regel(lambda t: 100)
        r.zeile(b'winmac_metal: FLUG seit 3.0 s kein Auftrag fertig, 2 offen, Karte zu 100 %')
        self.t = 100                        # der Mac hat geschlafen
        self.assertIsNone(r.blick())
        r = self.regel(lambda t: 100)
        self.assertEqual(self.bis(r, 60, lambda r, t: None), (None, None))          # es kommt gar keine Zeile mehr

    def test_ohne_das_alias_bit_wenn_das_schreiben_scheitert(self):
        """Volle Platte, kein Ordner, unlesbare env.json: nie ein Fehler, der die Wache mitnaehme, und den Satz gibt es genau dann, wenn auch die Datei da ist"""
        orte, run, gut = self.lage.orte, self.w/'lauf', dict(WINMAC_M4_VIS_ALIAS='2', WINMAC_METAL_GPU_FAMILY='1009')
        def danach(env, orte=orte):
            shutil.rmtree(run, ignore_errors=True)
            umgebung.alias_aussetzer(orte).unlink(missing_ok=True)
            run.mkdir()
            if env is not None:
                (run/'env.json').write_bytes(env if isinstance(env, bytes) else json.dumps(env).encode())
            return lambda: (bool(wache.ohne_alias(orte, run)), umgebung.alias_aussetzer(orte).exists())
        self.assertEqual(danach(gut)(), (True, True))
        for env in (None, b'', b'{', b'\xff', [], '2', None, dict(gut, WINMAC_M4_VIS_ALIAS='1'), dict(gut, WINMAC_METAL_GPU_FAMILY='1010')):       # 1010: ein M5 mit eigener Wahl
            self.assertEqual(danach(env)(), (False, False), env)
        voll, grenze = danach(gut), resource.getrlimit(resource.RLIMIT_FSIZE)
        resource.setrlimit(resource.RLIMIT_FSIZE, (0, grenze[1]))       # wie eine volle Platte: Anlegen geht, Schreiben nicht
        try:
            ist = voll()
        finally:
            resource.setrlimit(resource.RLIMIT_FSIZE, grenze)
        self.assertEqual(ist, (True, True))
        weg = mock.Mock(ordner=self.w/'gibt es nicht')
        self.assertEqual(danach(gut, weg)(), (False, False))

    def test_die_zweite_stufe_nur_nach_der_ersten(self):
        """Mit einem Wert fuer M3 und M4 (MIT_BIT) geht es auf die erste Stufe und nie gleich auf die zweite, auch wenn deren Datei noch daliegt. Auf die zweite nur nach
        einem Spiel, das schon mit 0 lief, auch bei voller Platte. Danach kommt nichts mehr"""
        orte, run = self.lage.orte, self.w/'lauf'
        def danach(wert, stufe, familie='1009', eigene=None, liegt=()):
            shutil.rmtree(run, ignore_errors=True)
            run.mkdir()
            for n in (1, 2):
                umgebung.alias_aussetzer(orte, n).unlink(missing_ok=True)
                if n <= stufe or n in liegt:
                    umgebung.alias_aussetzer(orte, n).touch()
            umgebung.alias_datei(orte).unlink(missing_ok=True)
            if eigene:
                umgebung.alias_datei(orte).write_text(eigene)
            (run/'env.json').write_text(json.dumps(dict(WINMAC_M4_VIS_ALIAS=wert, WINMAC_METAL_GPU_FAMILY=familie)))
            voll, grenze = wert == '0', resource.getrlimit(resource.RLIMIT_FSIZE)
            if voll:
                resource.setrlimit(resource.RLIMIT_FSIZE, (0, grenze[1]))       # wie eine volle Platte: Anlegen geht, Schreiben nicht
            try:
                satz, ist = wache.ohne_alias(orte, run), umgebung.aussetzer_stufe(orte)
            finally:
                resource.setrlimit(resource.RLIMIT_FSIZE, grenze)
            if ist > stufe:                             # einmal je Lauf: Wer es zuruecknimmt, will es so, auch wenn der Ordner der Sitzung noch daliegt
                umgebung.alias_aussetzer(orte, ist).unlink()
                self.assertEqual((wache.ohne_alias(orte, run), umgebung.aussetzer_stufe(orte)), ('', stufe))
            return bool(satz), 'most careful' in satz, ist
        for wert in umgebung.MIT_BIT:
            self.assertEqual([danach(wert, n) for n in (0, 1, 2)], [(True, False, 1), (False, False, 1), (False, False, 2)], wert)
            self.assertEqual((danach(wert, 0, liegt=(2,)), danach('0', 0, liegt=(2,))), ((True, False, 1), (False, False, 0)), wert)
        self.assertEqual([danach('0', n) for n in (0, 1, 2)], [(False, False, 0), (True, True, 2), (False, False, 2)])
        for wert, stufe, familie, eigene in (('0', 1, '1009', '0'), ('0', 1, '1010', None), ('0', 1, None, None), ('1', 1, '1009', None), ('', 1, '1009', None), (None, 1, '1009', None), (umgebung.MIT_BIT[-1], 0, '1009', '2')):
            self.assertEqual(danach(wert, stufe, familie, eigene), (False, False, stufe), (wert, stufe, familie, eigene))

    def wachen(self, skript, wer, grenze, mit=None):
        run = self.w/'lauf'
        run.mkdir()
        log = (run/'Spiel.log').open('wb', buffering=0)
        self.addCleanup(log.close)
        job = sp.Popen(['/bin/bash', '-c', skript], stdout=log)
        w = wache.Wache(self.lage.orte, run, job, job.kill, takt=.2, regel=haengt.Haengt(grenze=grenze, last=lambda: 100),
                        wer=lambda: (wer(job), 'x'), geduld=3, mit=mit)
        w.start()
        return run, job.wait(40), w

    def test_wache_beendet_ein_haengendes_spiel(self):
        run, code, w = self.wachen('echo "winmac_metal: Waechter an: x, Flugschreiber an"; echo "GPUCLOCK p 1"; echo "winmac_metal: FLUG seit '
                                   '3.0 s kein Auftrag fertig, 2 offen, Karte zu 100 %"; while :; do echo ton; sleep .3; done', lambda j: j.pid, 5.)
        self.assertEqual(code, -signal.SIGKILL)
        self.assertIn('no finished command buffer', w.urteil(code)['haenger'])
        self.assertTrue(wache.gesperrt(self.lage.orte))

    def test_ein_fehler_im_benchmark_laesst_den_schutz_stehen(self):
        kaputt = mock.Mock()
        kaputt.zeile.side_effect = ZeroDivisionError
        run, code, w = self.wachen('echo "GPUCLOCK p 1"; echo "winmac_metal: Metal 4 frame failed: code 3, Hang"; exec sleep 30', lambda j: j.pid, 5.,
                                   mit=kaputt)
        self.assertEqual((code, kaputt.zeile.call_count), (-signal.SIGKILL, 1))
        self.assertIn('graphics error', w.urteil(code)['haenger'])
        self.assertIn('the benchmark failed: ZeroDivisionError()', (run/'Wache.txt').read_text())

    FEHLER = 'echo "winmac_metal: MTL4 command buffer 7 failed: code 1, Lost"; '
    WEITER = 'echo "%s (submission 7, code 1, 1 lost; number 1 of this session)"; ' % wache.WEITER.decode()

    def nachsichtig(self, skript, code=None, berichte=(), abbruch=False, urteilt=True):
        """Eine Bruecke, die selbst urteilt und das am Anfang sagt"""
        with mock.patch.object(wache, 'kartenberichte', lambda *_: list(berichte)), mock.patch.object(wache, 'NACHSICHT', 1.5):
            run, ende, w = self.wachen('echo "%s5: ..."; ' % wache.URTEILT.decode()*urteilt+'echo "GPUCLOCK p 1"; '+skript, lambda j: j.pid, 5.)
            u = w.urteil(ende if code is None else code, abbruch)
        shutil.rmtree(run)
        return ende, u, wache.merkdatei(self.lage.orte).exists()

    def test_die_platte_war_im_spiel_voll(self):
        """Auf einer ganz vollen APFS-Platte geht auch keine leere Datei mehr. Ist nach dem Spiel wieder Platz, kommt die Stufe doch noch: einmal, und mit ihrem Satz"""
        orte, umwelt = self.lage.orte, self.w/'env.json'
        self.addCleanup(orte.ordner.chmod, 0o700)

        def wieder_platz():                             # `berichte`: Danach sieht die Wache zuerst, wenn das Spiel zu ist
            orte.ordner.chmod(0o700)
            yield from ()
        for (wert, stufe, soll), (wie, haengt_) in itertools.product((('2', 0, 1), ('0', 1, 2), ('0', 0, 0)), ((self.WEITER+'sleep 1', False), ('exec sleep 30', True))):
            for n in (1, 2):
                umgebung.alias_aussetzer(orte, n).unlink(missing_ok=True)
                if n <= stufe:
                    umgebung.alias_aussetzer(orte, n).touch()
            wache.merkdatei(orte).unlink(missing_ok=True)
            umwelt.write_text(json.dumps(dict(WINMAC_M4_VIS_ALIAS=wert, WINMAC_METAL_GPU_FAMILY='1009')))
            _, u, _ = self.nachsichtig("cp '%s' '%s'; chmod 500 '%s'; " % (umwelt, self.w/'lauf', orte.ordner)+self.FEHLER+wie, berichte=wieder_platz())
            self.assertEqual((bool(u['haenger']), umgebung.aussetzer_stufe(orte), u['zurueck'].count('./Start.command alias auto')), (haengt_, soll, soll-stufe), (wert, stufe))

    def test_mehrere_auftraege_aus_einem_fehler_sind_einer(self):
        ende, u, gesperrt = self.nachsichtig(self.FEHLER+self.WEITER+'sleep .4; '+self.FEHLER+self.WEITER+'sleep 3')
        self.assertEqual((ende, u['haenger'], u['weiter'], gesperrt), (0, None, 1, False))

    def test_ohne_antwort_zaehlt_ob_die_karte_fertig_wird(self):
        ende, u, gesperrt = self.nachsichtig(self.FEHLER+'for i in $(seq 15); do echo "GPUCLOCK 4 $i"; sleep .2; done')
        self.assertEqual((ende, u['haenger'], u['weiter'], gesperrt), (0, None, 1, False))

    def test_eine_bruecke_die_nicht_urteilt(self):
        """Der Schalter allein genuegt nicht: Sagt die Bruecke nicht, dass sie urteilt, beendet jeder Fehler das Spiel, wie bisher"""
        ende, u, gesperrt = self.nachsichtig(self.FEHLER+'exec sleep 30', urteilt=False)
        self.assertEqual((ende, u['fehler'], u['weiter'], gesperrt), (-signal.SIGKILL, True, 0, True))

    def test_ohne_antwort_beendet_es_die_wache(self):
        ende, u, gesperrt = self.nachsichtig(self.FEHLER+'exec sleep 30')
        self.assertEqual((ende, u['fehler'], u['weiter'], gesperrt), (-signal.SIGKILL, True, 0, True))
        self.assertIn('graphics error', u['haenger'])

    def test_zu_ende_bevor_die_bruecke_antwortet(self):
        ende, u, gesperrt = self.nachsichtig(self.FEHLER+'exit 0')
        self.assertEqual((ende, gesperrt, u['zuletzt']), (0, True, True))       # ob es gesperrt bleibt, sagt erst der Blick auf die Karte
        self.assertIn('graphics error', u['haenger'])
        for skript, code, abbruch, urteilt in (('exit 0', 5, False, True), ('exit 0', None, False, False)):      # abgestuerzt; eine Bruecke, die nicht urteilt
            self.assertFalse(self.nachsichtig(self.FEHLER+skript, code, abbruch=abbruch, urteilt=urteilt)[1]['zuletzt'])

    def test_ein_bericht_von_macos_allein_sperrt_dann_nicht(self):
        gut = self.FEHLER+self.WEITER
        for skript, code, abbruch, haengt_ in (('', 0, False, False), ('', 1, True, False), (gut, 5, False, False), ('', 5, False, True)):
            with self.subTest(skript=skript, code=code, abbruch=abbruch):
                _, u, gesperrt = self.nachsichtig(skript, code, ['gpuEvent-x.ips'], abbruch)
                self.assertEqual((bool(u['haenger']), u['nur_bericht'], gesperrt, u['berichte']), (haengt_, haengt_, haengt_, ['gpuEvent-x.ips']))

    def test_nicht_vorn_wird_nur_gemeldet(self):
        run, code, w = self.wachen('echo "GPUCLOCK p 1"; for i in $(seq 40); do echo ton; sleep .3; done', lambda j: 1, 4.)
        self.assertEqual(code, 0)
        self.assertIsNone(w.urteil(0)['haenger'])
        self.assertIn('suspected, not stopped', (run/'Wache.txt').read_text())


class Merker(Basis):
    def test_laeuft_schon(self):
        self.assertEqual([LAEUFT_SCHON(n) for n in (['launchd'], ['LAUNCHD', 'x'], ['launch'], ['gibt-es.exe'], [])], [True, True, False, False, False])

    def test_merkdatei_eines_anderen_pakets_sperrt_bis_zum_neustart(self):
        fremd = self.w/'gemeinsam'
        self.lage.orte.neustart_merker = [fremd]
        self.assertFalse(wache.gesperrt(self.lage.orte))
        fremd.write_text('hing')
        self.assertIn('does not start right now', wache.gesperrt(self.lage.orte))
        start = wache.mac_start()[0]
        os.utime(fremd, (start-60, start-60))       # von vor dem letzten Mac-Start
        self.assertFalse(wache.gesperrt(self.lage.orte))

    def test_ein_haenger_wird_auch_den_anderen_gesagt(self):
        fremd = self.w/'gemeinsam'
        self.lage.orte.neustart_merker = [fremd]
        wache.merken(self.lage.orte, 'LAUF', 'Grund')
        self.assertIn('LAUF: Grund', fremd.read_text())
        self.assertEqual(json.loads(wache.merkdatei(self.lage.orte).read_text())['mac_start'], wache.mac_start()[1])

    def test_ganzer_benutzerordner_wird_abgelehnt(self):
        self.lage.orte.spiel = Path.home().resolve()
        with self.assertRaisesRegex(ValueError, 'whole home folder'):
            zaun.pfade_ok(self.lage, self.wahl)

    def test_nicht_lesbares_spiel_haelt_den_start_auf(self):
        run = self.w/'lauf'
        (run/'Spielkopie').mkdir(parents=True)
        (self.w/'spiel/probe_titel.exe').chmod(0)
        with self.assertRaisesRegex(ValueError, 'sandbox'):
            zaun.bauen(run, self.lage, self.wahl)
        self.assertIn('does not let the starter read', self.lage.start_fehlt(self.wahl))

    def test_nicht_lesbare_korrekturen_halten_den_start_auf(self):
        """Das Spiel liefe sonst ohne sie, und niemand merkte es: Die Probe im Zaun liest auch diese Datei, bevor etwas startet"""
        run, p = self.w/'lauf', self.w/'zustand/nur-lokal/korrekturen/korrekturen.txt'
        (run/'Spielkopie').mkdir(parents=True)
        p.parent.mkdir(parents=True)
        p.write_text('x')
        self.neu_lesen()
        zaun.bauen(run, self.lage, self.wahl)
        (run/'Spiel.sb').unlink()
        p.chmod(0)
        with self.assertRaisesRegex(ValueError, r'sandbox .* \(code 6\)'):
            zaun.bauen(run, self.lage, self.wahl)


if __name__ == '__main__':
    unittest.main(verbosity=1)
