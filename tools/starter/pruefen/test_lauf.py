# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Der ganze Weg eines Starts mit einem Scheinprogramm statt Wine: Kopien, Zaun, Wache, Notbremse, Abbruch, Spielstand, Session
log, Aufraeumen, Rettung nach einem Stromausfall und das Original.   /usr/bin/python3 -I -B test_lauf.py [Klasse]"""
import contextlib
import errno
import json
import os
import pty
import re
import shutil
import signal
import subprocess as sp
import sys
import tempfile
import time
import types
import unittest
import zipfile
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import GERAET, NAMEN, STARTER, bruecke_bauen, mac_bauen, original_bauen, redstone_legen, uebrig, werkstatt_legen      # noqa: E402
from kern import benchmark, bericht, controller, fenster, haengt, kopie, lauf, nachher, optionen as o, popups, quelle, umgebung, umstieg, wache, zaun, zweimal     # noqa: E402
from kern.lage import Lage, laufzeit, redstone                                          # noqa: E402
from kern.orte import AELTER, OHNE_REDSTONE, SCHUTZ, Orte                               # noqa: E402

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
        self.wahl = dict(o.STANDARD, version=self.fassung, log='off', hdr='off', anti_lag='off')         # das nachgestellte Programm kennt beides nicht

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
        """Startet den echten Starter als eigenes Programm. Rueckgabe: (Code, Meldungen, Laufordner oder None). Ohne Log, solange `mehr` nichts anderes sagt: Mit
        einem ist der Laufordner danach weg"""
        self.drehbuch(art)
        if not {'--log', '--benchmark'}.intersection(mehr):
            mehr = (*mehr, '--log', 'off')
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

    def fest(self, art, nach=None):
        """Ein Spiel, dessen Prozess auch nach SIGKILL noch da ist. Rueckgabe: (Code, Meldungen, summary.json, summary.txt)"""
        with mock.patch.dict(os.environ, WINMAC_PRUEFUNG_FEST='1', WINMAC_PRUEFUNG_KARTE='5'):
            code, zeilen, _ = self.starten('--log', 'on', art=art, nach=nach)
        pid = next((z['pid'] for z in zeilen if z['art'] == 'running'), None) or self.pid
        self.assertNotIn('caffeinate -d -i -w %d\n' % pid, sp.run(['/bin/ps', '-axo', 'command='], capture_output=True, text=True).stdout)      # sonst bliebe der Bildschirm an
        self.assertTrue(uebrig(self.w), 'the game that nobody can end was gone')        # und beendet es
        with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as paket:
            return code, zeilen, json.loads(paket.read('summary.json')), paket.read('summary.txt').decode()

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

    def test_f10_gilt_auch_beim_naechsten_start(self):
        """Was das Spiel nach settings.ini schreibt, ist beim naechsten Start im Fenster oder wieder dort"""
        menue, ist, auswahl = self.w/'spiel/f10', [], lambda: json.loads((self.w/'zustand/auswahl.json').read_text())
        (self.w/'hybrid/probe.exe').write_text('exe WINMAC_CLOCK_START launcher_asked')       # ein aelteres bekaeme den Hochrechner nicht (orte.py, hochrechner_bleibt)

        def start(*mehr, **wie):
            code, zeilen, _ = self.starten(*mehr, **wie)
            with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as paket:
                anfang = re.search(r'(?m)^f10 (.*)$', paket.read('game.log').decode())[1].strip()
            return code, anfang, [z for z in self.art(zeilen, 'note') if 'F10' in z], [z for z in self.art(zeilen, 'note') if 'does not show these settings' in z and 'FSR 4' in z] != []
        for text in ('[picture]\nframe_generation = metalfx\nupscaler = spatial\n[controls]\nmouse_speed = 2x\n', '[picture]\nupscaler = spatial\n[controls]\nmouse_speed = 2x\n'):
            menue.write_text(text)
            ist.append((*start('--log', 'on'), auswahl()['frame_generation']))
        self.assertEqual(ist, [
            (0, '0:', ['What you changed in the F10 menu also counts for the next start. Frame generation: Apple MetalFX, Mouse look speed: 2×, Upscaler: spatial.'], True, 'on'),
            (0, '1: [picture] upscaler = spatial [controls]', ['Still set from the F10 menu in the game: Upscaler spatial. Choose "default" there to take it back.'], False, 'on')])
        fsr4 = next(x for x in json.loads(self.rufen('state', '--json')[1])['options'] if x['id'] == 'fsr4')
        self.assertIn('"Upscaler: spatial" in the F10 menu', next(w['text'] for w in fsr4['values'] if w['id'] == fsr4['value']))

    def test_ohne_log_bleibt_nichts_liegen(self):
        code, zeilen, run = self.starten()
        self.assertEqual((code, run), (0, None), zeilen)
        self.assertFalse(self.art(zeilen, 'log'))
        self.assertFalse((self.w/'zustand/Session Logs').exists())

    def test_logs_gehen_nach_72_stunden(self):
        """Vor jedem Start, nach dem Packen, und wenn das Fenster nachsieht"""
        ordner, frueher = self.w/'zustand/Session Logs', time.time()-73*3600
        self.assertEqual(self.starten('--log', 'on')[0], 0)
        erstes = next(ordner.iterdir()).rename(ordner/'hybridmac-log-20261224-100000-hybrid-medium.zip')      # das naechste beginnt hier oft in derselben Sekunde und hiesse genauso
        os.utime(erstes, (frueher, frueher))
        self.assertEqual(self.starten('--log', 'on')[0], 0)
        self.assertFalse(erstes.exists())
        zweites = next(ordner.iterdir())
        self.assertEqual(len(json.loads(self.rufen('state', '--json')[1].splitlines()[-1])['logs']['list']), 1)
        os.utime(zweites, (frueher, frueher))
        self.assertEqual(json.loads(self.rufen('state', '--json')[1].splitlines()[-1])['logs']['list'], [])
        self.assertFalse(zweites.exists())

    def test_ein_halbes_log_haelt_nichts_auf(self):
        """Geht der Mac aus, waehrend eines geschrieben wird, ist es vielleicht leer oder halb. Das Fenster zeigt dann die anderen, und gespielt wird auch"""
        ordner = self.w/'zustand/Session Logs'
        self.assertEqual(self.starten('--log', 'on')[0], 0)
        ganz = next(ordner.iterdir())
        for nr, inhalt in enumerate((b'', ganz.read_bytes()[:300], b'kein ZIP')):
            (ordner/('hybridmac-log-20261224-10000%d-hybrid-medium.zip' % nr)).write_bytes(inhalt)
        (ordner/'hybridmac-log-20261224-100003-hybrid-medium.zip').symlink_to(self.w/'nirgends')
        for worte, liste in ((('state', '--json'), lambda z: z['logs']['list']), (('logs', 'list', '--json'), lambda z: z)):
            code, text = self.rufen(*worte)
            self.assertEqual((code, [x['name'] for x in liste(json.loads(text.splitlines()[-1]))]), (0, [ganz.name]), text)
        code, zeilen, _ = self.starten('--log', 'on')
        self.assertEqual((code, len(self.art(zeilen, 'log')), len(list(ordner.iterdir()))), (0, 1, 6), zeilen)

    def test_im_terminal_nur_mit_log(self):
        """Wie man es teilt, steht nach dem Spiel nur da, wenn es eines gibt. Sonst naehme der Befehl das Log einer Sitzung davor"""
        ordner = self.w/'zustand/Session Logs'
        self.drehbuch('gut')
        for da in (True, False):
            code, text = self.rufen('start', '--version', self.fassung, '--log', 'on')
            self.assertEqual((code, 'logs share' in text, 'could not be saved' in text), (0, da, not da), text)
            if da:
                shutil.rmtree(ordner)
                ordner.write_text('im Weg')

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
        self.assertIn('Not on this Mac yet', grund())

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

    def test_eigene_tasten_kommen_an(self):
        """Als Datei im Laufordner, die das Spiel lesen darf und nicht aendern. Ohne eigene ist sie leer: Dann ist alles wie immer, und umstellen geht trotzdem, waehrend es
        laeuft. Ein Programm ohne den Schalter bekommt sie nicht. Im Log steht nur, wie viele es sind."""
        exe = self.w/'hybrid/probe.exe'

        def lesen():
            code, zeilen, run = self.starten('--log', 'on')
            self.assertEqual(code, 0, zeilen)
            with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
                teile = {n: paket.read(n).decode(errors='replace') for n in paket.namelist() if not n.endswith('/')}
            self.assertEqual([n for n, text in teile.items() if n != 'game.log' and ('Mouse4' in text or 'tasten' in n)], [])
            alles = '\n'.join(teile.values())
            return [z for z in teile['game.log'].splitlines() if z.startswith('keys')], '1 action on other keys' in alles
        self.assertEqual(lesen(), ([], False))
        exe.write_text('exe WINMAC_KEY_BINDINGS')
        self.rufen('keys', 'set', 'foot.jump', 'Mouse4')
        self.assertEqual(lesen(), (['keys: foot.jump=Mouse4 '], True))
        exe.write_text('exe')           # nach "Go back": Die Datei liegt da, und nichts davon gilt
        self.assertEqual(lesen(), ([], False))
        exe.write_text('exe WINMAC_KEY_BINDINGS')
        self.rufen('keys', 'reset')
        self.assertEqual(lesen(), (['keys: '], False))
        (self.w/'zustand/tasten.json').write_text('kaputt')         # damit startet es auch
        self.assertEqual(lesen(), (['keys: '], False))

    def test_gepackte_shader_kommen_an(self):
        """Die Werkstatt legt sie neben den vorgewaermten Speicher. Das Spiel bekommt sie ohne Einstellung und darf sie durch den Zaun lesen, nicht aendern.
        Ein Eintrag in pfade.json geht vor. Etwas anderes unter dem Namen bekommt es nicht. Ohne sie laeuft es auch."""
        daneben, daten = self.w/'hybrid/code.pack', json.loads(self.pfade.read_text())

        def lesen():
            self.neu_lesen()
            code, zeilen, _ = self.starten('--log', 'on')
            self.assertEqual(code, 0, zeilen)
            env = json.loads(self.rufen('env', '--json', '--fitted')[1].splitlines()[-1])
            with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
                gelesen = [z for z in paket.read('game.log').decode().splitlines() if z.startswith('packed shaders')]
            return gelesen, env.get('WINMAC_DXIL_PACK')
        fuer_wine = lambda p: 'Z:'+str(p).replace('/', '\\')
        self.assertEqual(lesen(), ([], None))
        daneben.write_bytes(b'something else')
        self.assertEqual(lesen(), ([], None))
        daneben.write_bytes(b'DXILPK01')
        daneben.chmod(0o400)
        self.assertEqual(lesen(), (['packed shaders: read'], fuer_wine(daneben)))
        self.assertEqual(daneben.read_bytes(), b'DXILPK01')
        eigene = self.w/'privat.pack'
        eigene.write_bytes(b'DXILPK01')
        self.pfade.write_text(json.dumps(dict(daten, paket=str(eigene))))
        self.assertEqual(lesen(), (['packed shaders: read'], fuer_wine(eigene)))
        eigene.unlink()                                             # der Eintrag zeigt ins Leere: dann gilt wieder die daneben
        self.assertEqual(lesen(), (['packed shaders: read'], fuer_wine(daneben)))

    def test_programme_bleiben_auf_der_platte(self):
        """Ein Mac mit 24 GB: Was unser Programm in einem Lauf auf die Platte legt, findet es beim naechsten Start vor, auch nach einem Absturz. Ein aelteres
        winmac.exe bekommt den Schalter dort nicht, und dann entsteht auch nichts"""
        hier = kopie.programme_ort(self.lage.orte)

        def spielen(**mehr):
            self.neu_lesen()
            code, zeilen, _ = self.starten('--log', 'on', **mehr)
            with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
                text = paket.read('game.log').decode()
            self.assertNotIn('ZAUN OFFEN', text)
            return code, [z.split(':')[1] for z in text.splitlines() if z.startswith('programsthere:')], hier.exists() and (hier/'programs.idx').read_text().count('x')
        self.assertEqual(spielen(), (0, [], False))
        (self.w/'hybrid/probe.exe').write_text('exe programs.idx')
        self.assertEqual(spielen(), (0, ['0'], 1))
        self.assertEqual(spielen(art='absturz'), (5, ['1'], 2))
        self.assertEqual(spielen(), (0, ['2'], 3))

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

    def test_redstone(self):
        """AMDs Zwischenbilder: gesperrt, bis Setup ihren Ordner gemacht hat, mit dem Grund. Dann darf das Spiel genau ihn durch den Zaun lesen, auch wenn sie aus sind,
        denn F10 schaltet im Spiel um. Vorher steht kein Schalter davon da"""
        so, daten = self.w/'hybrid'/'bruecke/aarch64-unix/winmac_metal.so', lambda *worte: json.loads(self.rufen('env', '--json', '--frame-generation', 'off', *worte)[1].splitlines()[-1])
        grund = lambda w='redstone': (self.neu_lesen(), self.lage.sperre('frame_generation', w, self.wahl))[1]
        schalter = lambda *worte: {n: w for n, w in daten(*worte).items() if 'REDSTONE' in n}
        erste = lambda: json.loads(self.rufen('state', '--json')[1].splitlines()[-1])
        self.assertEqual((grund(), grund('on'), schalter(), erste()['wish']['frame_generation']), (OHNE_REDSTONE % 'Get AMD Redstone', '', {}, 'off'))
        ohne = daten()
        ort = redstone_legen(self.w/'zustand')
        self.assertEqual([grund(w) for w in ('on', 'redstone')], ['']*2)
        z = erste()                                 # noch ist nichts gespeichert: Auf einem M5 beginnt es damit, und es ist trotzdem "Standard"
        self.assertEqual((z['wish']['frame_generation'], z['choice']['frame_generation'], z['profile'], (self.w/'zustand/auswahl.json').exists()), ('redstone', 'redstone', 'standard', False))
        self.assertEqual(daten(), dict(ohne, WINMAC_REDSTONE_FG='0', WINMAC_REDSTONE_ROOT=str(ort)))
        for wahl, fg, zeilen_soll in (('off', '0', ['redstone: read']), ('redstone', '1', ['redstone: read', 'winmac_metal: first Redstone intermediate completed on GPU'])):
            code, zeilen, _ = self.starten('--frame-generation', wahl, '--log', 'on')
            self.assertEqual(code, 0, zeilen)
            with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
                log, s = paket.read('game.log').decode(), json.loads(paket.read('summary.json'))
            self.assertEqual(([z for z in log.splitlines() if 'edstone' in z], 'ZAUN OFFEN' in log), (zeilen_soll, False))
            self.assertEqual((s['settings']['frame_generation'], s['confirmed_by_log'].get('frame_generation')), (wahl, True if fg == '1' else None))
            self.assertEqual(erste()['wish']['frame_generation'], wahl)         # jetzt ist es gespeichert, und dabei bleibt es
        bruecke_bauen(so, namen=[n for n in NAMEN if 'REDSTONE' not in n])       # eine Bruecke von vorher
        self.assertEqual((grund(), grund('on'), daten()), (AELTER, '', ohne))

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

    def test_der_knopf_fuer_fsr4_und_redstone(self):
        """Ein Knopf holt, was fehlt. Er steht bei FSR 4, solange das fehlt, sonst bei den Zwischenbildern, und wer beides hat, sieht ihn nirgends. In `buttons` steht er
        nicht: Bei dem Fenster der Fassung davor holt jeder Knopf dort FSR 4 aus einem WinMac"""
        def titel():
            self.neu_lesen()
            je = {x['id']: x['get'] for x in fenster.aufbauen(self.lage, self.wahl)['options']}
            self.assertFalse({n for n, t in je.items() if t}-{'fsr4', 'frame_generation'})
            return je['fsr4'], je['frame_generation']
        def beide(umwandler):
            with mock.patch.object(redstone, 'moeglich', lambda: umwandler):
                return titel()
        self.assertEqual((beide(True), beide(False)), ((None, 'Get AMD Redstone'), (None, None)))
        with mock.patch.object(redstone, 'moeglich', lambda: True):
            self.assertIsNone(self.lage.amd_knopf('frame_generation', dict(self.wahl, version='original')))
        os.rename(self.w/'fsr4/build', self.w/'fsr4/weg')
        self.assertEqual((beide(True), beide(False)), (('Get FSR 4 and Redstone', None), ('Get FSR 4', None)))
        redstone_legen(self.w/'zustand')
        self.assertEqual(beide(True), ('Get FSR 4', None))
        os.rename(self.w/'fsr4/weg', self.w/'fsr4/build')
        self.assertEqual(beide(True), (None, None))

    def test_der_knopf_neben_setup(self):
        """Fehlt etwas, holt er es wie der Knopf bei den Optionen. Ist alles da, holt er es ganz neu: Das ist der Ausweg, wenn FSR 4 oder Redstone nicht tut, was es soll"""
        def knopf(umwandler=True):
            self.neu_lesen()
            with mock.patch.object(redstone, 'moeglich', lambda: umwandler):
                return fenster.aufbauen(self.lage, self.wahl)['setup']['amd']
        self.assertEqual((knopf(), knopf(False)), (dict(title='Get AMD Redstone', again=False), dict(title='Reinstall FSR 4', again=True)))
        redstone_legen(self.w/'zustand')
        self.assertEqual(knopf(), dict(title='Reinstall FSR 4 and Redstone', again=True))
        os.rename(self.w/'fsr4/build', self.w/'fsr4/weg')
        self.assertEqual(knopf(), dict(title='Get FSR 4', again=False))
        with mock.patch.object(Lage, '_vom_chip', lambda s, name, wert: 'Not on this chip.' if name == 'fsr4' else ''):
            self.assertIsNone(knopf())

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
        self.assertEqual(s['left_out_MB'], 0)
        self.assertGreater(s['frames_only_counted']['frames'], 1000)
        self.assertTrue(s['guard']['confirmed'])                    # der Anfang mit den Einstellungen ist noch da
        self.assertTrue(s['confirmed_by_log']['traffic'])
        self.assertAlmostEqual(s['performance']['average_fps'], 1000/35, 1)
        self.assertFalse([x for x in zeilen if x['art'] == 'hang'])

    def test_gebremste_karte_steht_da(self):
        """Nur wenn auch der Takt der Karte fiel. Blieb er gleich, war es mehr Arbeit, und niemand hat sie gebremst"""
        for spaeter, satz in (('700', True), ('1400', False)):
            with self.subTest(spaeter), mock.patch.dict(os.environ, WINMAC_PRUEFUNG_TAKT=spaeter):
                code, zeilen, run = self.starten('--log', 'on', art='gebremst')
                self.assertEqual('From minute 2 on the graphics chip needed 2.0 times as long' in ' '.join(self.art(zeilen, 'note')), satz)
                with zipfile.ZipFile(next(x for x in zeilen if x['art'] == 'log')['log']['path']) as paket:
                    self.assertEqual(json.loads(paket.read('summary.json'))['slowed_down'], dict(ab_s=60, mal=2.0) if satz else {})
                    self.assertEqual('Slowed down: from minute 2 on' in paket.read('summary.txt').decode(), satz)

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

    def test_ein_fehler_der_karte_schaltet_auch_das_schnellere_metalfx_aus(self):
        """"Experimental faster MetalFX" gibt es nur auf einem M1. Es geht denselben Weg wie die Option davor, wenn MetalFX wirklich damit rechnete: nicht mit FSR 4 und nicht ab dem M2, der es von
        selbst so macht. Waeren einmal beide an, nennt der Satz beide, und beide sind aus"""
        os.environ['WINMAC_PRUEFUNG_M1'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M1')
        datei = self.w/'zustand/auswahl.json'
        gemerkt = lambda: tuple(json.loads(datei.read_text())[n] for n in ('metalfx_direct', 'm5_shaders'))
        andere = '"M3/M4 Experimental Shader Speedup" was on. It is off again now.'
        eins, beide = '"Experimental faster MetalFX" was on. It is off again now.', '"M3/M4 Experimental Shader Speedup" and "Experimental faster MetalFX" were on. They are off again now.'
        code, zeilen, _ = self.starten('--fsr4', 'off', '--metalfx-direct', 'on')
        self.assertEqual((code, gemerkt(), eins in str(zeilen)), (0, ('on', 'off'), False))
        self.assertIn(', Experimental faster MetalFX on', str(zeilen))
        code, zeilen, _ = self.starten('--fsr4', 'off', '--metalfx-direct', 'on', art='karte')
        self.assertNotEqual(code, 0)
        self.assertEqual((gemerkt(), self.art(zeilen, 'hang')[-1].count(eins)), (('off', 'off'), 1))
        an = dict(WINMAC_METALFX_DIRECT='1', WINMAC_FSR4='0', WINMAC_METAL_GPU_FAMILY='1007', WINMAC_METAL_BOUNDS='1')
        vorher = json.dumps(dict(json.loads(datei.read_text()), metalfx_direct='on', m5_shaders='on'))
        for i, (mehr, satz, danach) in enumerate((({}, eins, ('off', 'on')), (dict(WINMAC_METAL_BOUNDS='0'), beide, ('off', 'off')), (dict(WINMAC_METAL_GPU_FAMILY='1008'), '', ('on', 'on')),
                                                  (dict(WINMAC_FSR4='412'), '', ('on', 'on')), (dict(WINMAC_METAL_GPU_FAMILY='1009'), '', ('on', 'on')),
                                                  (dict(WINMAC_METAL_GPU_FAMILY='1009', WINMAC_METAL_BOUNDS='0'), andere, ('on', 'off')), (dict(WINMAC_METAL_GPU_FAMILY='1010'), '', ('on', 'on')), (dict(WINMAC_METAL_GPU_FAMILY=''), '', ('on', 'on')),
                                                  (dict(WINMAC_METALFX_DIRECT='0'), '', ('on', 'on')))):
            run = self.w/('lauf-%d' % i)
            run.mkdir()
            (run/'env.json').write_text(json.dumps(dict(an, **mehr)))
            datei.write_text(vorher)
            self.assertEqual(([wache.zurueck(self.lage.orte, run).strip() for _ in 'ab'], gemerkt()), ([satz, ''], danach), mehr)
        datei.unlink()
        (self.w/'lauf-3/env.json').write_text(json.dumps(an))
        self.assertEqual(wache.zurueck(self.lage.orte, self.w/'lauf-3').strip(), '"Experimental faster MetalFX" was on. Please turn it off.')

    def test_amds_netze_auf_der_neural_engine_nach_einem_haenger(self):
        """Auch das geht nach einem Haenger bald nach dem Start von selbst aus. Der Schalter steht nur in der Umgebung, wenn es an war und AMD Redstone gewaehlt"""
        datei = self.w/'zustand/auswahl.json'
        datei.parent.mkdir(exist_ok=True)
        for i, (e, satz, danach) in enumerate((({'WINMAC_REDSTONE_NEURAL': '1'}, '"Redstone on the Neural Engine (experimental)" was on. It is off again now.', 'off'), ({}, '', 'on'))):
            run = self.w/('neural-%d' % i)
            run.mkdir()
            (run/'env.json').write_text(json.dumps(e))
            datei.write_text(json.dumps(dict(redstone_neural='on')))
            umgebung.versuch_merken('neural', self.lage.orte)           # "trial neural" ist dasselbe: Auch das stuende sonst beim naechsten Start wieder an
            self.assertEqual((wache.zurueck(self.lage.orte, run).strip(), json.loads(datei.read_text())['redstone_neural']), (satz, danach))
            self.assertEqual(umgebung.versuch_gewaehlt(self.lage.orte), 'neural'*(not satz))
            umgebung.versuch_merken('wait', self.lage.orte)             # ein anderer Versuch bleibt
            (run/'m5_aus').unlink(missing_ok=True)
            self.assertEqual((wache.zurueck(self.lage.orte, run).strip(), umgebung.versuch_gewaehlt(self.lage.orte)), (satz, 'wait'))
            umgebung.versuch_datei(self.lage.orte).unlink()

    def test_drei_und_vier_bilder_nach_einem_haenger(self):
        """3× und 4× gehen dann auf 2× zurueck. Ein Versuch bleibt, wie er war. Ging der ganze Mac aus, tut es der naechste Start"""
        datei, beide = self.w/'zustand/auswahl.json', '"Redstone on the Neural Engine (experimental)" and "Frame multiplier 3×" were on. They are off again now.'
        datei.parent.mkdir(exist_ok=True)
        for i, (e, satz, danach) in enumerate((({'WINMAC_FG_LATE': '1', 'WINMAC_FG_PICTURES': '4'}, '"Frame multiplier 4×" was on. It is off again now.', ('on', '2')),
                                               ({'WINMAC_FG_LATE': '1', 'WINMAC_FG_PICTURES': '3', 'WINMAC_REDSTONE_NEURAL': '1'}, beide, ('off', '2')), ({'WINMAC_FG_LATE': '1'}, '', ('on', '4')),
                                               ({'WINMAC_FG_LATE': '0', 'WINMAC_FG_PICTURES': '4'}, '', ('on', '4')))):        # so macht die Bruecke nur eines
            run = self.w/('vielfach-%d' % i)
            run.mkdir()
            (run/'env.json').write_text(json.dumps(e))
            datei.write_text(json.dumps(dict(redstone_neural='on', frame_multiplier='4')))
            umgebung.versuch_merken('wait', self.lage.orte)
            self.assertEqual([wache.zurueck(self.lage.orte, run).strip() for _ in 'ab'], [satz, ''])
            gemerkt = json.loads(datei.read_text())
            self.assertEqual(((gemerkt['redstone_neural'], gemerkt['frame_multiplier']), umgebung.versuch_gewaehlt(self.lage.orte)), (danach, 'wait'))
            self.assertEqual(o.ohne_experimente(wache.experimente(run)), {n: w for n, w, alt in zip(('redstone_neural', 'frame_multiplier'), danach, ('on', '4')) if w != alt})
        umgebung.versuch_datei(self.lage.orte).unlink()

    def test_die_neural_engine_vor_dem_start(self):
        """Setup kommt nur, wenn hier noch nichts geprobt ist. Danach beginnt das Spiel auf jeden Fall, und ohne eine gute Probe hier ohne den Schalter. Wer ihn nicht hat, merkt von alldem nichts"""
        wahl = dict(lauf.o.STANDARD, output='4k', inner='960x544', frame_generation='redstone')         # die Zwischenbilder entstehen dann bei 1440p
        lage = types.SimpleNamespace(redstone=Path('/r'), geraet=dict(chip='Apple M4', build='26C1'), orte=types.SimpleNamespace(ordner=Path('/z')))
        gut, nein, offen, bleibt = ('gut', ''), ('nein', 'the numbers are too far off'), ('offen', ''), 'AMD Redstone stays on the graphics chip: %s.'
        for folge, geht, setup, saetze in (([gut], True, 0, []), ([nein], False, 0, [bleibt % nein[1]]), ([offen, gut], True, 1, []), ([offen, nein], False, 1, [bleibt % nein[1]]),
                                           ([offen, offen], False, 1, [bleibt % 'Setup could not prepare it for the Neural Engine'])):
            for fehler, versuch in ((None, ''), (sp.TimeoutExpired('x', 1), 'neural'), (OSError(), 'wait')):
                e, angaben = dict(WINMAC_REDSTONE_NEURAL='1', A='b'), dict(versuch=versuch)
                with mock.patch.object(lauf, 'neural_stand', side_effect=folge) as stand, mock.patch.object(lauf.sp, 'run', side_effect=fehler) as run, mock.patch.object(wache, 'sagen') as sagt:
                    lauf.neural_bereiten(lage, wahl, e, angaben)
                self.assertEqual((e, angaben), (dict(A='b', **({'WINMAC_REDSTONE_NEURAL': '1'} if geht else {})), dict(versuch=versuch if geht or versuch == 'wait' else '')), folge)
                self.assertEqual({x.args for x in stand.call_args_list}, {(Path('/r'), '2560x1440', 'Apple M4', '26C1')})
                self.assertEqual([x.args[0] for x in sagt.call_args_list if x.args[1] == 'note'], saetze)
                self.assertEqual([x.args[1] for x in sagt.call_args_list if x.args[1] != 'note'], ['step']*setup)
                self.assertEqual([x.args[0][3:] for x in run.call_args_list], [[str(lauf.EINRICHTEN), 'neural', '2560x1440', '--json']]*setup)
                self.assertEqual([x.kwargs['env']['WINMAC_HYBRID_PFADE'] for x in run.call_args_list], ['/z/pfade.json']*setup)
        with mock.patch.object(lauf, 'neural_stand', return_value=('gut', '')) as stand, mock.patch.object(wache, 'sagen') as sagt:
            lauf.neural_bereiten(lage, wahl, {}, {})
            # "trial neural" und --set schalten sie auch ein, wo es die Dateien von AMD Redstone gar nicht gibt. Dann ist nichts vorzubereiten und nichts zu sagen
            e = {'WINMAC_REDSTONE_NEURAL': '1'}
            lauf.neural_bereiten(types.SimpleNamespace(redstone=None, geraet=lage.geraet, orte=lage.orte), dict(wahl, frame_generation='off'), e, {})
            self.assertEqual((e, stand.called, sagt.called), ({'WINMAC_REDSTONE_NEURAL': '1'}, False, False))
            # Gibt es sie, wird auch mit MetalFX vorbereitet: F10 kann im Spiel zu AMD Redstone wechseln, und die Bruecke oeffnet nur, was hier geprobt ist
            lauf.neural_bereiten(lage, dict(wahl, frame_generation='on'), e, {})
            self.assertTrue(stand.called)
        self.assertTrue(lauf.EINRICHTEN.is_file())
        quelle = Path(lauf.__file__).read_text(encoding='utf-8')
        self.assertLess(quelle.index('umgebung.bauen(wahl, lage, run, gesetzt)'), quelle.index('        neural_bereiten(lage, wahl, e, angaben)\n'))
        self.assertLess(quelle.index('        neural_bereiten(lage, wahl, e, angaben)\n'), quelle.index('        run.mkdir(mode=0o700, parents=True)\n'))

    def test_setup_macht_die_netze_fuer_jede_neue_groesse(self):
        """Andere Ausgabe, anderes Bildformat: Vor dem naechsten Start macht Setup die Netze dafuer, genau fuer die Groesse, die das Spiel bekommt. Zurueck zur alten Groesse kommt es nicht noch einmal.
        Jede Groesse, die das Fenster anbietet, haben die Netze"""
        d, chip, build = self.w/'redstone', 'Apple M4', '26C1'
        lage = types.SimpleNamespace(redstone=d, geraet=dict(chip=chip, build=build), orte=types.SimpleNamespace(ordner=self.w))
        fertig, gemacht, kommt = types.SimpleNamespace(returncode=0), [], []

        def macht(befehl, **_):
            if befehl[3:5] != [str(lauf.EINRICHTEN), 'neural']:
                return fertig                               # der Schreiber sagt: Die Dateien passen
            gemacht.append(befehl[5])
            o_ = d/'neural'/befehl[5]
            o_.mkdir(parents=True)
            (o_/'redstone.json').write_text(json.dumps(dict(tested=dict(ok=True, chip=chip, build=build))))
            return fertig
        hier = [(f, a, i) for f in o.FORMATE for a in o.AUSGABE for i in ('1280x720', '1920x1080')]        # aus dem kleineren entstehen die Bilder fuer 4K bei 1440p
        with mock.patch.object(lauf.sp, 'run', side_effect=macht), mock.patch.object(wache, 'sagen'):
            for f, a, i in hier+hier[::-1]:                 # hin und wieder zurueck
                wahl = o.angepasst(dict(o.STANDARD, frame_generation='redstone', aspect=f, output=a, inner=i))[0]
                e = {'WINMAC_REDSTONE_NEURAL': '1'}
                lauf.neural_bereiten(lage, wahl, e, {})
                self.assertEqual((e, wahl['frame_generation']), ({'WINMAC_REDSTONE_NEURAL': '1'}, 'redstone'), (f, a, i))
                kommt.append('%dx%d' % o.ausgabe(wahl, o.skaliert_auf(wahl)))
        self.assertEqual(gemacht, sorted(set(kommt), key=kommt.index))
        sys.path.insert(0, str(lauf.EINRICHTEN.parents[1]/'macos/redstone'))
        self.addCleanup(sys.path.pop, 0)
        import layout
        self.assertEqual(set(gemacht), {'%dx%d' % x for x in layout.DISPLAYS})

    def test_setup_laeuft_waehrend_der_starter_seine_sperre_haelt(self):
        """neural_bereiten ruft Setup mitten im Start. Setup laesst die Sperre dann gelten, weil der Starter es selbst rief. Von jemand anderem gerufen, wartet es nicht und sagt, warum"""
        orte = self.lage.orte
        kind = ('import pathlib, sys, types\nsys.path.insert(0, %r)\nimport einrichten\ntry:\n    with einrichten.allein(types.SimpleNamespace(heim=pathlib.Path(%r), pfade={})): print("in")\n'
                'except einrichten.Abbruch as e: print(e)' % (str(lauf.EINRICHTEN.parent), str(orte.ordner)))
        ruft = lambda: sp.run([sys.executable, '-I', '-B', '-c', kind], capture_output=True, text=True, timeout=30)
        with lauf.allein(orte):
            r = ruft()
            self.assertEqual((r.stdout, r.stderr), ('in\n', ''))
        haelt = 'import fcntl, sys\nf = open(%r, "rb"); fcntl.flock(f, fcntl.LOCK_EX); print("has it", flush=True); sys.stdin.read()' % str(orte.ordner/'starter.lock')
        with sp.Popen([sys.executable, '-I', '-B', '-c', haelt], stdin=sp.PIPE, stdout=sp.PIPE, text=True) as fremd:
            self.assertEqual(fremd.stdout.readline(), 'has it\n')
            self.assertEqual(ruft().stdout, 'The game is running. Please quit it first.\n')
            fremd.stdin.close()

    def test_die_grenze_steht_in_der_uebersicht(self):
        """Nur wenn sie eine andere ist als die des Spiels."""
        for rate, ende in (('30', 'traffic 50 %'), ('40', 'traffic 50 %, frame limit 40 FPS'), ('60', 'traffic 50 %, frame limit 60 FPS'), ('max', 'traffic 50 %, no frame limit')):
            with mock.patch.object(wache, 'sagen') as s, mock.patch.object(lauf.passt, 'hinweis', lambda lage, wahl: None), mock.patch.object(lauf.nebenbei, 'speicher_knapp', lambda: False):
                lauf.uebersicht(self.lage, dict(self.wahl, frame_rate=rate), dict(ausgabe=(1920, 1080), innen=(1280, 720)), [])
            self.assertTrue(s.call_args_list[0][0][0].endswith(ende), s.call_args_list[0])

    def test_der_weg_des_bildes_steht_in_der_uebersicht(self):
        """Was fuer 4K zu klein ist, geht ueber 1440p, und dann steht das auch da"""
        for mehr, soll in ((dict(output='4k', inner='960x544'), '960 × 544 → 2560 × 1440 → 3840 × 2160'), (dict(output='4k', inner='1920x1080'), '1920 × 1080 → 3840 × 2160'),
                           (dict(output='1440p', inner='960x544'), '960 × 544 → 2560 × 1440')):
            wahl = dict(self.wahl, **mehr)
            weg = dict(ausgabe=lauf.o.AUSGABE[wahl['output']], skaliert=lauf.o.AUSGABE[lauf.o.skaliert_auf(wahl)], innen=lauf.o.INNEN[wahl['inner']])
            with mock.patch.object(wache, 'sagen') as s, mock.patch.object(lauf.passt, 'hinweis', lambda lage, wahl: None), mock.patch.object(lauf.nebenbei, 'speicher_knapp', lambda: False):
                lauf.uebersicht(self.lage, wahl, weg, [])
            self.assertIn(', %s, FSR 4' % soll, s.call_args_list[0][0][0])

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

    def test_macos_haelt_den_prozess_nach_der_notbremse_fest(self):
        code, zeilen, s, text = self.fest('fest_bremse')
        self.assertEqual((code, self.art(zeilen, 'hang'), s['ended'], s['held_by_macos']), (1, [], 'hang', True), zeilen)
        ende = self.art(zeilen, 'end')
        self.assertEqual(len(ende), 1)
        self.assertRegex(ende[0], r'(?s)The chip is free again, so you can start the game again right away.*macOS still holds on to the old process of the game')
        self.assertNotIn('Please restart your Mac', ' '.join(z['text'] for z in zeilen))
        self.assertFalse(wache.merkdatei(self.lage.orte).exists())

    def test_ein_fehler_und_es_geht_weiter(self):
        code, zeilen, run = self.starten(art='weiter')
        self.assertEqual((code, self.art(zeilen, 'end'), self.art(zeilen, 'hang')), (0, ['The game has ended.'], []), zeilen)
        self.assertEqual(len([z for z in self.art(zeilen, 'note') if 'dropped out for a moment' in z]), 1)
        self.assertEqual([(z.split(' in this session')[0], 'ray tracing' in z) for z in self.art(zeilen, 'dropout')], [('It dropped out once', False)])
        self.assertFalse(wache.gesperrt(self.lage.orte))
        self.assertEqual({n: json.loads((run/'env.json').read_text()).get(n) for n in umgebung.WEITER}, dict(WINMAC_M4_WEITER='10', WINMAC_M4_NEW_QUEUE='20', WINMAC_M4_ERHOLUNG='1'))
        self.assertIn(wache.WEITER.decode(), (run/'Wache.txt').read_text())
        self.assertEqual(json.loads((run/'Ende.json').read_text())['wache']['weiter'], 1)
        gelernt = kopie.gelernt_ordner(self.lage.orte, 1010)                 # danach ging es weiter wie sonst: Die neuen Shader bleiben, und das Protokoll auch
        self.assertEqual({p.name for p in gelernt.rglob('*') if p.is_file()}, {'early-pipelines.txt', 'neues', 'pipelines-delta-late-1-2.metallib'})
        self.assertEqual(('by hand' in str(zeilen), (self.w/'zustand/vis-alias-dropout').exists()), (False, False))      # das gibt es nur auf M3 und M4
        aus = self.rufen('logs', 'pack', '--json')[1]
        self.assertIn('Dropouts   1 of the graphics chip, the game went on\n', json.loads(aus)['summary']+'\n', aus)
        self.assertEqual([z.split('.')[0] for z in self.art(zeilen, 'log')], ['The graphics chip dropped out in this session, and the game went on'])

    def test_der_grafikspeicher_war_voll(self):
        """Lief der Speicher des Grafikchips voll, sagt es ein Satz nach dem Spiel, und sonst keiner. Was andere Programme belegen, ist eine andere Sache mit einem eigenen Satz"""
        with mock.patch.dict(os.environ, WINMAC_PRUEFUNG_OFFEN='Something Big=9.5'):          # siehe bausteine.py
            for art, mal in (('voll', 1), ('gut', 0)):
                code, zeilen, run = self.starten(art=art)
                self.assertEqual([sum(z.startswith(satz) for z in self.art(zeilen, 'note')) for satz in
                                  ('The graphics memory was full, and the graphics chip dropped work.', 'The game needs about 15 GB, and that does not fit next to what is open: Something Big (9.5 GB).')], [mal, 1], zeilen)

    def test_vor_dem_start_ist_der_speicher_voll(self):
        """Was die App beim Klick auf "Start game" fragt, und was davon danach im Protokoll steht: nie ein Name"""
        fragen = lambda *mehr: json.loads(self.rufen('room', '--json', *mehr)[1])['popup']
        self.assertIsNone(fragen())
        with mock.patch.dict(os.environ, WINMAC_PRUEFUNG_OFFEN='Secret Diary=5.5,Something Big=4'):
            p = fragen()
            self.assertEqual((p['id'], [a['name'] for a in p['memory']['apps']], [b['id'] for b in p['buttons']]), ('memory-before', ['Secret Diary', 'Something Big'], ['quit', 'anyway', 'no', 'never']))
            for was, satz in ((None, None), ('quit', 'and some of them were quit then'), ('anyway', 'said before the start that it would not fit')):
                code, zeilen, _ = self.starten(*('--warned', was)*bool(was), '--log', 'on', art='gut')
                self.assertEqual((code, len([z for z in self.art(zeilen, 'note') if 'does not fit next to' in z])), (0, 0 if was else 1), zeilen)      # im Fenster stand es gerade erst
                with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as paket:
                    alles, text = [paket.read(n).decode('utf-8', 'replace') for n in paket.namelist()], paket.read('summary.txt').decode()
                    self.assertEqual(json.loads(paket.read('summary.json'))['other_programs'].get('memory_warning'), was)
                self.assertFalse([t for t in alles if 'Secret Diary' in t])
                self.assertEqual((satz or 'would not fit') in text, bool(was), text)
            self.assertIsNone(fragen('--never'))
            self.assertIsNone(fragen())                         # nie wieder
            code, zeilen, run = self.starten(art='gut')
            self.assertEqual([z for z in self.art(zeilen, 'note') if 'does not fit' in z and 'Secret Diary (5.5 GB), Something Big (4.0 GB)' in z][1:], [])      # im Terminal steht es weiter, einmal

    def test_ein_verweis_zweimal_zurueckgegeben(self):
        """Wie oft das Programm das abfing (WINMAC_REFERENCE_FIX, sonst stuerzt das Spiel daran ab), steht im Log und in der Meldung, und sonst steht nirgends etwas davon"""
        text = (HIER.parents[2]/'apps/winmac/src/references.rs').read_text(encoding='utf-8')
        self.assertIn('tracing::warn!(times, taken, asked, "references: an entry was to be given back that was no longer there, so nothing was done ({SWITCH})");', text)
        self.assertIn('if times <= 16 || times.is_power_of_two()', text)
        code, zeilen, run = self.starten('--log', 'on', art='verweis')
        satz = 'Caught     an error of the game itself that can end it, 2 times: two of its threads cleared the same thing away (WINMAC_REFERENCE_FIX), and 1 time it was something else by then\n'
        self.assertEqual(code, 0, zeilen)
        with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as z:
            self.assertIn(satz, z.read('summary.txt').decode())
            s = json.loads(z.read('summary.json'))
        self.assertEqual(s['given_twice'], {'times': 2, 'taken': 1})
        self.assertIn(satz.rstrip(), bericht.eckdaten(s))
        code, zeilen, run = self.starten('--log', 'on', art='gut')
        with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as z:
            self.assertNotIn('WINMAC_REFERENCE_FIX)', z.read('summary.txt').decode())
            self.assertEqual(json.loads(z.read('summary.json'))['given_twice'], {})
        self.assertEqual([zweimal.zeilen(x) for x in (None, {}, {'times': 0})], [[]]*3)
        self.assertEqual([x.split(': two')[0].split(', ')[1] for n in (1, 16, 32) for x in zweimal.zeilen({'times': n})], ['1 time', '16 times', '32 times or more'])

    def test_ein_fehler_des_spiels_und_es_geht_weiter(self):
        """Kehrt das Spiel aus einem Aufruf zurueck, der es sonst beendet haette (WINMAC_TRAP_RETURNS), erfaehrt der Spieler es, und das Protokoll bleibt da, auch wenn er keins bestellt hat"""
        text = (HIER.parents[2]/'crates/winmac-loader/src/trap_returns.rs').read_text(encoding='utf-8')
        self.assertIn('the call returns 0 and the title goes on (WINMAC_TRAP_RETURNS)"', text)
        code, zeilen, run = self.starten(art='falle')
        self.assertEqual((code, self.art(zeilen, 'end'), self.art(zeilen, 'hang')), (0, ['The game has ended.'], []), zeilen)
        self.assertEqual([z for z in self.art(zeilen, 'note') if 'error of its own' in z], ['The game had an error of its own that would have ended it, once, and went on. If something is wrong with '
                         'your progress now, choose the save from before this session under "Go back…".'])
        self.assertEqual([z.split(' You can')[0] for z in self.art(zeilen, 'log')], ['The game went on after an error of its own in this session.'])
        self.assertTrue((run/'Spiel.log').is_file())
        satz = 'Went on    after 1 error of the game itself that would have ended it (WINMAC_TRAP_RETURNS)\n'
        self.assertIn(satz, json.loads(self.rufen('logs', 'pack', '--json')[1])['summary']+'\n')
        code, zeilen, run = self.starten('--log', 'on', art='falle')
        with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as z:
            self.assertIn(satz, z.read('summary.txt').decode())
            self.assertEqual(json.loads(z.read('summary.json'))['went_on'], 1)
        code, zeilen, run = self.starten(art='gut')         # sonst steht nirgends etwas davon
        self.assertEqual(([z for z in zeilen if 'error of its own' in z['text']], self.art(zeilen, 'log')), ([], []))

    def test_dateien_die_nicht_mehr_zu_lesen_sind(self):
        """Ein Spiel ging nach 3.568 misslungenen Lesestellen von selbst zu (dstorage.rs, read_again). Nun steht im Log, woran es lag, und der Spieler erfaehrt es auch. Ging es beim zweiten Mal gut, steht es nur im Log"""
        text = (HIER.parents[2]/'crates/winmac-hle/src/modules/dstorage.rs').read_text(encoding='utf-8')
        for zeile in "%error, lost, \"dstorage: a file of the title's cannot be read any more\"", '"dstorage: a read failed at first and went well when it was tried again"':
            self.assertIn(zeile, text)
        einmal = 'Files      1 read went well only when tried again\n'
        for art, ende, saetze, drin in (('dateien', 3, ['The game could not read its own files any more: the disk they are on was not there. It closes then. If they are on an external disk, see that it stays connected.'],
                                         'Files      could not be read any more, 3000 times or more: the disk they are on was not there (21)\n'+einmal), ('dateien_gut', 0, [], einmal)):
            code, zeilen, run = self.starten('--log', 'on', art=art)
            self.assertEqual((code, [z for z in self.art(zeilen, 'note') if 'its own files' in z]), (ende, saetze), zeilen)
            with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as z:
                self.assertIn('\n'+drin, z.read('summary.txt').decode())
                self.assertIn('\n'+drin, z.read('issue.txt').decode() if 'issue.txt' in z.namelist() else '\n'+drin)

    def test_nach_einem_aussetzer_bleibt_alles_eingestellt(self):
        """Auf M3 und M4: Ein Aussetzer, den das Spiel uebersteht, stellt nichts um, auch nicht, wenn es danach aus einem anderen Grund endet. Das naechste Spiel beginnt genauso"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        ist = []
        for art, wo, ende in (('weiter', 'dropout', 0), ('strahlen', 'dropout', 0), ('weiter_absturz', 'end', 5), ('weiter', 'dropout', 0)):
            code, zeilen, run = self.starten('--m5-shaders', 'on', art=art)
            self.assertEqual((code, self.art(zeilen, 'hang')), (ende, []), zeilen)
            self.assertEqual([z.count('dropped out') for z in self.art(zeilen, wo)], [1])
            self.assertEqual([str(zeilen).count(x) for x in ('It is off again now', 'by hand', 'From now on')], [0, 0, 0])
            e = json.loads((run/'env.json').read_text())
            ist.append((e['WINMAC_M4_VIS_ALIAS'], e['WINMAC_METAL_BOUNDS'], json.loads((self.w/'zustand/auswahl.json').read_text())['m5_shaders'],
                        sorted(p.name for p in (self.w/'zustand').glob('vis-alias*'))))
        self.assertEqual(ist, [('3', '0', 'on', [])]*4)

    def test_was_fruehere_fassungen_umstellten_kommt_weg(self):
        """Lag noch eine Datei aus der Zeit da, als ein Aussetzer den Wert auf 0 stellte, oder eine, in der jemand mit einer Fassung bis 2026-12-28-3 selbst einen Wert gesetzt hat:
        Schon der naechste Start nimmt den Wert fuer den Chip, danach ist sie weg, und ein Satz sagt es einmal"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        namen = ('vis-alias-dropout', 'vis-alias-dropout-2', 'vis-alias')

        def start():
            code, zeilen, run = self.starten(art='weiter')         # danach bleibt der Ordner der Sitzung liegen, darin steht die Umgebung
            self.assertEqual(code, 0, zeilen)
            return (json.loads((run/'env.json').read_text())['WINMAC_M4_VIS_ALIAS'], ['by hand' in z for z in self.art(zeilen, 'note') if 'It is back to the usual value now' in z],
                    [n for n in namen if (self.w/'zustand'/n).exists()])
        (self.w/'zustand').mkdir(exist_ok=True)
        for liegt in (namen[:1], namen[:2], namen[2:], namen):
            for n in liegt:
                (self.w/'zustand'/n).write_text('1\n')
            self.assertEqual(start(), ('3', ['vis-alias' in liegt], []), liegt)
        self.assertEqual(start(), ('3', [], []))

    def test_versuch_gilt_im_spiel(self):
        """Was "trial" sagt, kommt beim Spiel an, und das Protokoll der Sitzung nennt es. Danach und nach "off" ist es wieder wie vorher. Mit "as-before" sind HDR und Anti-lag aus:
        So steht es dann auch im Protokoll, und gespeichert bleibt die eigene Wahl"""
        (self.w/'hybrid/probe.exe').write_text('exe WINMAC_CLOCK_START WINMAC_M4_ERHOLUNG WINMAC_HDR WINMAC_INPUT_FRESH')
        ist, wahl = [], []
        for wort in ((), ('wait',), ('as-before',), ('off',)):
            if wort:
                self.assertEqual(self.rufen('trial', *wort)[0], 0)
            code, zeilen, run = self.starten(art='weiter')         # danach bleibt der Ordner der Sitzung liegen, bis das Protokoll gepackt ist
            self.assertEqual(code, 0, zeilen)
            e, gespielt, gemerkt = (json.loads(p.read_text()) for p in (run/'env.json', run/'Start.json', self.w/'zustand/auswahl.json'))
            text = json.loads(self.rufen('logs', 'pack', '--json')[1])['summary']
            ist.append((e['WINMAC_DRAIN_BEFORE'], [z[:47] for z in text.split('\n') if z.startswith('On trial')]))
            wahl.append((e.get('WINMAC_HDR', '0'), e['WINMAC_ANTI_LAG'], *(x[n] for x in (gespielt['wahl'], gemerkt) for n in ('hdr', 'anti_lag'))))
        self.assertEqual(ist, [('4fb41636:cut', []), ('4fb41636', ['On trial   wait: WINMAC_DRAIN_BEFORE=4fb41636']),
                               ('4fb41636:cut', ['On trial   as-before, but the shaders are not m']), ('4fb41636:cut', [])])
        wie_immer = ('1', '1', *['on']*4)
        self.assertEqual(wahl, [wie_immer, wie_immer, ('0', '0', 'off', 'off', 'on', 'on'), wie_immer])

    def test_schalter_von_hand_im_spiel(self):
        """--set kommt beim Spiel an, das Protokoll und die Meldung nennen es, und beim naechsten Start ist es weg. Gemerkt wird davon nichts, auch nicht in der Wahl"""
        (self.w/'hybrid/probe.exe').write_text('exe WINMAC_CLOCK_START WINMAC_M4_ERHOLUNG WINMAC_HDR WINMAC_INPUT_FRESH WINMAC_M4_WAKE WINMAC_M4_TURNS')
        ist = []
        for worte in (('--set', 'WINMAC_M4_WAKE=7', '--set', 'WINMAC_M4_TURNS=0'), ()):
            code, zeilen, run = self.starten(*worte, art='weiter')
            self.assertEqual(code, 0, zeilen)
            e, gemerkt = (json.loads(p.read_text()) for p in (run/'env.json', self.w/'zustand/auswahl.json'))
            z = json.loads(self.rufen('logs', 'pack', '--json')[1])
            meldung = json.loads(self.rufen('logs', 'share', z['path'], '--json')[1])['text']
            with zipfile.ZipFile(z['path']) as h:
                s = json.loads(h.read(next(n for n in h.namelist() if n.endswith('summary.json'))))
            ist.append((e.get('WINMAC_M4_WAKE') == '7', s['set_by_hand'], *(re.findall('(?m)^By hand    (.+)$', t) for t in (z['summary'], meldung)),
                        [x for x in self.art(zeilen, 'note') if 'by hand' in x], 'WINMAC_M4' in json.dumps(gemerkt)))
        text = 'WINMAC_M4_TURNS=0, WINMAC_M4_WAKE=7'          # in der Datei nach dem Namen
        self.assertEqual(ist, [(True, dict(WINMAC_M4_WAKE='7', WINMAC_M4_TURNS='0'), [text], [text], ['Set by hand, for this one time only: WINMAC_M4_WAKE=7, WINMAC_M4_TURNS=0.'], False), (False, {}, [], [], [], False)])

    def test_drei_und_vier_bilder_im_spiel(self):
        """Was gewaehlt ist, kommt beim Spiel an und steht im Protokoll und in der Meldung bei AMD Redstone. Mit einem Versuch gilt und steht dort seines, und gespeichert bleibt die eigene Wahl"""
        bruecke_bauen(self.w/'hybrid/bruecke/aarch64-unix/winmac_metal.so', namen=(*NAMEN, 'WINMAC_M4_WEITER', 'WINMAC_FG_LATE', 'WINMAC_FG_PICTURES'))
        redstone_legen(self.w/'zustand')
        ist = []
        for versuch, mal in (('off', '3'), ('off', '2'), ('old-pacing', '4')):
            self.assertEqual(self.rufen('trial', versuch)[0], 0)
            code, zeilen, run = self.starten('--frame-generation', 'redstone', '--frame-multiplier', mal, art='weiter')
            self.assertEqual(code, 0, zeilen)
            e, gemerkt = (json.loads(p.read_text()) for p in (run/'env.json', self.w/'zustand/auswahl.json'))
            z = json.loads(self.rufen('logs', 'pack', '--json')[1])
            meldung = json.loads(self.rufen('logs', 'share', z['path'], '--json')[1])['text']
            ist.append((e.get('WINMAC_FG_LATE'), e.get('WINMAC_FG_PICTURES'), gemerkt['frame_multiplier'], re.search('(?m)^  Frame generation +(.+)$', z['summary'])[1],
                        re.search('Frame generation ([^,\n]+)', meldung)[1], 'multiplier' in meldung or '  Frame multiplier' in z['summary']))
        self.assertEqual(ist, [('1', '3', '3', *['AMD Redstone 3×']*2, False), ('1', None, '2', *['AMD Redstone']*2, False), ('0', None, '4', *['AMD Redstone']*2, False)])

    def test_versuch_endet_mit_dem_update(self):
        """Der erste Start nach einem Update sagt einmal, dass er zu Ende ist, und spielt ohne ihn"""
        datei, ist = self.w/'zustand/trial', []
        self.assertEqual(self.rufen('trial', 'wait')[0], 0)
        name, update = datei.read_text().split()
        for text in (datei.read_text(), 'wait 2020-01-01\n', None):
            if text:
                datei.write_text(text)
            code, zeilen, run = self.starten(art='weiter')
            self.assertEqual(code, 0, zeilen)
            ist.append((json.loads((run/'env.json').read_text())['WINMAC_DRAIN_BEFORE'], sum('is no longer on trial' in z for z in self.art(zeilen, 'note')), datei.exists()))
            self.rufen('logs', 'pack', '--json')
        self.assertEqual((name, ist), ('wait', [('4fb41636', 0, True), ('4fb41636:cut', 1, False), ('4fb41636:cut', 0, False)]))

    def test_dateien_zu_einem_haenger(self):
        """`hanglog on`: Die Bruecke schreibt durch den Zaun in einen Ordner, den jeder Start neu bekommt. Ins Protokoll kommen nur die Texte, ohne das, was das Spiel seinen Programmen mitgab, auch wenn es
        das Protokoll erst spaeter gibt. Was sonst dabeilag, ist gleich nach dem Spiel weg. Ohne `hanglog on` gibt es keinen Ordner"""
        bruecke_bauen(self.w/'hybrid/bruecke/aarch64-unix/winmac_metal.so', namen=(*NAMEN, 'WINMAC_M4_WEITER', 'WINMAC_M4_PROF_LOG', umgebung.HANGORDNER))
        self.neu_lesen()
        self.assertEqual(self.rufen('hanglog', 'on')[0], 0)

        def drin(pfad):
            with zipfile.ZipFile(pfad) as z:
                self.assertEqual([n for n in z.namelist() if b'aus dem Spiel' in z.read(n)], [])
                self.assertEqual((z.read('game.log').count(b'hang folder: 0 files before'), b'\nHang files 1 in hangs/' in z.read('summary.txt')), (1, 'hangs/hang-7.txt' in z.namelist()))
                return {n: z.read(n).decode().split('\n')[1:] for n in z.namelist() if n.startswith('hangs/')}
        soll = {'hangs/hang-7.txt': ['call 1 | 5 | 1 | 1 | abababababababab | groups 1 1 1 | 8 8 1 | 0 (0) | - | 8 bytes', '']}
        code, zeilen, run = self.starten('--log', 'on', art='weiter')
        self.assertEqual((code, run), (0, None), zeilen)
        self.assertEqual(drin(next(x for x in zeilen if x['art'] == 'log')['log']['path']), soll)
        code, zeilen, run = self.starten(art='weiter')          # ohne Protokoll: Der Ordner der Sitzung bleibt nach einem Aussetzer liegen
        self.assertEqual((code, [str(p.relative_to(run)) for p in run.rglob('hang*')], (run/'Spielkopie').exists()), (0, ['hang', 'hang/hang-7.txt'], False), zeilen)
        self.assertEqual(json.loads((run/'env.json').read_text())[umgebung.HANGORDNER], str(run/'Spielkopie/hang'))
        self.assertEqual(drin(json.loads(self.rufen('logs', 'pack', '--json')[1])['path']), soll)
        # Der Mac ging zweimal mitten im Spiel aus: Auch dann bleiben die Texte, vom aelteren Lauf wie vom juengsten
        self.assertEqual(self.starten(art='weiter')[0], 0)
        run = self.runs()[-1]
        aelter = run.with_name('20261224-100000-000001_Hybrid_1')
        shutil.copytree(run, aelter)
        for p in (run, aelter):
            (p/'Spielkopie').mkdir()
            (p/'hang').rename(p/'Spielkopie/hang')
            (p/'Spielkopie/hang/hang-7.pages').write_text('aus dem Spiel')
            (p/'fertig').unlink()
            (p/'Ende.json').unlink()
        with mock.patch.object(wache, 'sagen'):
            lauf.nachholen(self.lage.orte)
        self.assertEqual([sorted(str(q.relative_to(p)) for q in p.rglob('hang*')) for p in (run, aelter)], [['hang', 'hang/hang-7.txt']]*2)
        # Auch wenn die Spielkopie liegen bleibt, weil sich der Spielstand nicht retten liess. Zeigt der Ordner woandershin, gehoert nichts darin uns
        lose, fremd = self.w/'lose', self.w/'fremd'
        for ordner in (lose/'Spielkopie/hang', fremd):
            ordner.mkdir(parents=True)
            for n in ('hang-8.txt', 'hang-8.pages'):
                (ordner/n).write_text('x')
        inhalt = lambda ordner: sorted(str(q.relative_to(ordner)) for q in ordner.rglob('*'))
        lauf.hang_dateien(lose)
        self.assertEqual(inhalt(lose), ['Spielkopie', 'hang', 'hang/hang-8.txt'])
        (lose/'Spielkopie/hang').symlink_to(fremd)
        lauf.hang_dateien(lose)
        self.assertEqual((inhalt(lose)[2:], inhalt(fremd)), (['hang', 'hang/hang-8.txt'], ['hang-8.pages', 'hang-8.txt']))
        self.assertEqual(self.rufen('hanglog', 'off')[0], 0)
        code, zeilen, run = self.starten(art='weiter')
        self.assertEqual((code, list(run.rglob('hang*')), umgebung.HANGORDNER in json.loads((run/'env.json').read_text()), b'hang folder' in (run/'Spiel.log').read_bytes()), (0, [], False, False), zeilen)

    def test_ohne_strahlen_geht_es_auch_weiter(self):
        """Der zweite Fehler traf Auftraege, die Strahlenstrukturen bauten: zwei Aussetzer, und danach steht da, dass die Strahlen seitdem fehlten"""
        code, zeilen, run = self.starten(art='strahlen')
        self.assertEqual((code, self.art(zeilen, 'end'), self.art(zeilen, 'hang')), (0, ['The game has ended.'], []), zeilen)
        self.assertEqual([(z.split(' in this session')[0], 'without ray tracing' in z) for z in self.art(zeilen, 'dropout')], [('It dropped out 2 times', True)])
        w = json.loads((run/'Ende.json').read_text())['wache']
        self.assertEqual((w['weiter'], w['ohne_strahlen'], w['schlangen'], w['haenger']), (2, True, {'second': 1}, None))
        text = json.loads(self.rufen('logs', 'pack', '--json')[1])['summary']
        self.assertIn('Dropouts   2 of the graphics chip, the game went on, from one on without ray tracing', text)
        self.assertIn('Queues     macOS did nothing more of the second queue of the graphics chip, so a new one took its place', text)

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
        self.assertEqual((s['hang'], s['ended']), ('', 'stopped by you'))
        self.assertNotEqual(s['exit_code'], 0)
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text().count('gespielt'), 1)
        gelernt = kopie.gelernt_ordner(self.lage.orte, 1010)        # so hoeren fast alle auf: Der naechste Start hat die neuen Shader, und nichts halb Geschriebenes
        self.assertEqual({p.name for p in gelernt.rglob('*') if p.is_file()}, {'early-pipelines.txt', 'neues', 'pipelines-delta-late-1-2.metallib'})

    def test_macos_haelt_den_prozess_fest(self):
        """Auf einem M4 Pro blieb das Spiel nach dem Beenden in macOS haengen, auch nach SIGKILL. Der Starter wartete ohne Ende, und es gab kein Protokoll"""
        def nach(p):
            z = ''
            while '"running"' not in z:
                z = p.stdout.readline()
            self.pid = json.loads(z)['pid']
            for _ in range(600):
                if any('gespielt' in x.read_text() for x in self.w.glob('Laeufe.noindex/**/Slot~1/daten')):
                    break
                time.sleep(.05)
            time.sleep(1)
            self.ab = time.monotonic()
            p.send_signal(signal.SIGINT)
        code, zeilen, s, text = self.fest('fest', nach)
        self.assertLess(time.monotonic()-self.ab, 25)
        self.assertEqual((code, self.art(zeilen, 'hang'), s['ended'], s['exit_code'], s['held_by_macos'], s['hang']), (1, [], 'stopped by you', None, True, ''))
        self.assertIn('Ended      stopped by you, but macOS held on to its process', text)
        ende = self.art(zeilen, 'end')
        self.assertEqual(len(ende), 1)
        self.assertRegex(ende[0], '^The game was closed, but macOS still holds on to its process.*only goes away when you restart your Mac. You can do that whenever it suits you.$')
        self.assertFalse(wache.merkdatei(self.lage.orte).exists())                      # und man darf wieder spielen
        self.assertEqual((self.stand_ordner/'current/Slot~1/daten').read_text().count('gespielt'), 1)
        self.assertEqual(self.runs(), [])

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

    def test_das_loeschen_darf_zu_ende_kommen(self):
        """Den Laufordner loescht ein eigener Prozess, auf den niemand wartet. Auf einem Mac, der viel zu tun hat, lief er am Ende einer Pruefung manchmal noch, und die war dann rot"""
        ordner = self.lage.orte.laeufe/'viel'
        for i in range(40):
            (ordner/str(i)).mkdir(parents=True)
            for k in range(100):
                (ordner/str(i)/str(k)).touch()
        lauf.wegwerfen(self.lage.orte, ordner)
        self.assertEqual((uebrig(self.w), list(self.lage.orte.laeufe.iterdir())), ([], []))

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


class Trigger(Basis):
    """Wie auch immer das Spiel endet: Der Starter laesst die Trigger des DualSense los (loslassen.py), wartet nicht darauf, und was dabei schiefgeht, merkt niemand"""
    def losgelassen(self, wie_oft=1, wartet=10):
        p, bis = self.w/'losgelassen', time.monotonic()+wartet
        while (not p.is_file() or len(p.read_text()) < wie_oft) and time.monotonic() < bis:
            time.sleep(.02)
        return len(p.read_text()) if p.is_file() else 0

    def test_nach_jedem_ende(self):
        def abbrechen(p):
            while '"running"' not in p.stdout.readline():
                pass
            self.assertEqual(self.losgelassen(wartet=.3), i-1)       # erst danach
            os.killpg(p.pid, signal.SIGINT)
        for i, (art, nach) in enumerate((('gut', None), ('absturz', None), ('laeuft', abbrechen)), 1):
            with self.subTest(art):
                self.starten(art=art, nach=nach)
                self.assertEqual(self.losgelassen(i), i)

    def test_auch_wenn_macos_den_prozess_festhaelt(self):
        def nach(p):
            z = ''
            while '"running"' not in z:
                z = p.stdout.readline()
            self.pid = json.loads(z)['pid']
            time.sleep(1)
            p.send_signal(signal.SIGINT)
        self.fest('fest', nach)
        self.assertEqual(self.losgelassen(), 1)

    def test_nicht_wo_es_nichts_zu_tun_gibt(self):
        for controller_ in ('keyboard', 'xbox'):
            code, zeilen, _ = self.starten('--controller', controller_)
            self.assertEqual((code, self.losgelassen(wartet=.5)), (0, 0), zeilen)

    def test_es_haelt_nichts_auf(self):
        """Es haengt oder geht nicht: Das Spiel endet genauso, mit denselben Meldungen, und der Starter ist fertig, waehrend es noch haengt"""
        def lauf_(text):
            (self.w/'loslassen.py').write_text(text)
            code, zeilen, _ = self.starten()
            self.assertEqual(self.art(zeilen, 'raw'), [])
            return code, self.art(zeilen, 'end')
        self.assertEqual(lauf_('das ist kein Python'), (0, ['The game has ended.']))
        self.assertEqual(lauf_('import os, pathlib, time; pathlib.Path(__file__).with_name("haengt").write_text(str(os.getpid())); time.sleep(300)'), (0, ['The game has ended.']))
        os.kill(int((self.w/'haengt').read_text()), signal.SIGKILL)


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
        for stueck in ('fresh copies of the Wine profile, the save of the benchmark', "Look for Raul's mission on the game's map", 'running, for 4 minutes', 'is done. The game closes by itself'):
            self.assertIn(stueck, schritte)
        self.assertIn('Benchmark: 28.6 real frames per second on average, 28.6 in the median, over 4 minutes.', self.art(zeilen, 'note'))
        self.assertEqual((s['ended'], s['performance']['seconds'], s['benchmark_run']), ('benchmark finished', 240, dict(
            profile='s', differs=['own title notes', 'no fixes for water and fog', 'no packed shader file', 'not known whether the shaders are prepared'], save=benchmark.SUMME[:8],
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
        """Etwa nach einem neuen macOS: Das Ergebnis ist dann zu niedrig, und das steht dabei. Weiss die Werkstatt nichts, steht auch das da. Koennte sie manche
        schneller machen, fehlt keiner, vergleichbar ist das Ergebnis aber nicht ganz."""
        stand, angaben = dict(ok=True, done=False, small=False, faster=False, ready=9, total=12), dict(titel=True, korrekturen=True, eigene_shader=False, paket=False, vorsicht=None, hanglog=False, speedlog=False, versuch='')
        for mehr, soll in (({}, ['Shaders 9 of 12 prepared']), (dict(done=True), []), (dict(small=True), []), (dict(ok=False, ready=0, total=0), ['not known whether the shaders are prepared']),
                           (dict(faster=True, ready=12), ['shaders from an earlier version'])):
            with mock.patch.object(benchmark.werkstatt, 'stand', lambda orte: dict(stand, **mehr)):
                self.assertEqual([x for x in benchmark.dazu(self.lage, angaben) if 'haders' in x], soll)
        self.assertEqual(benchmark.ohne_shader(dict(stand, faster=True)), [])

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

    def test_wann_shader_bleiben(self):
        """Nach jedem guten Ende, auch wenn der Spieler das Spiel schliesst (Code 58 oder -9). Nach einem Haenger, einem Absturz oder einem Benchmark nicht."""
        gut = dict(game_exit=0, protokoll=dict(schutz=True), wache={})
        for bleibt, ende, mehr in ((1, {}, {}), (1, dict(game_exit=58, abbruch='22:00:00'), {}), (1, dict(game_exit=-9, abbruch='22:00:00'), {}), (0, dict(game_exit=58), {}), (0, dict(game_exit=None), {}),
                                   (0, dict(game_exit=97, abbruch='22:00:00', wache=dict(haenger='x')), {}), (0, dict(game_exit=-9, abbruch='22:00:00', rest_laeuft=True), {}),
                                   (0, dict(game_exit=-9, abbruch='22:00:00', protokoll=dict(absturz_programm=True)), {}), (0, dict(game_exit=-9, abbruch='22:00:00', protokoll=None), {}),
                                   (0, dict(game_exit=58, abbruch='22:00:00'), dict(benchmark=dict(profile='x')))):
            with self.subTest(ende=ende, mehr=mehr), mock.patch.object(kopie, 'lernen', return_value=(0, '')) as gemerkt:
                lauf.lernen(self.w, self.lage, self.wahl, dict(kopie=dict(vorgewaermt=True), **mehr), dict(gut, **ende))
                self.assertEqual(gemerkt.call_count, bleibt)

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

    def test_ohne_die_wahl_unter_f10(self):
        """Ein Benchmark beginnt ohne das, was jemand im Spiel unter F10 eingestellt hat, und aendert daran nichts"""
        self.assertEqual(self.rufen('state', '--save', '--choice', '{"traffic": 0.8}', '--json')[0], 0)
        (self.w/'zustand/f10.json').write_text('{"lines": {"present_filter": "linear"}, "beside": {}}')
        (self.w/'spiel/f10').write_text('[picture]\nupscaler = bilinear\nanti_lag = off\n[controls]\ncontrol_scheme = classic\n')
        gespeichert = lambda: [(self.w/'zustand'/n).read_text() for n in ('auswahl.json', 'f10.json')]
        vorher = gespeichert()
        code, zeilen, _, text = self.fahren('kurz', '--benchmark', 'x')
        self.assertEqual((code, [z for z in zeilen if 'F10' in z.get('text', '')], gespeichert()), (0, [], vorher), zeilen)
        self.assertIn('\nf10 0: \n', text)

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
        fest = dict(output='1080p', inner='1280x720', fsr4='on', sharpness='game', texture_filter='game', heat_haze='on', distance_blur='on', depth_of_field='on', vignette=100, raytracing='on', draw_distance=.7, pedestrians=.5, traffic=.5, prewarmed='on', log='on', log_level='medium',
                    frame_rate='30', hdr='off', anti_lag='off', first_person='off', input_guide='off', redstone_neural='off')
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

    def test_das_blatt_bleibt_niedrig(self):
        """Bis 125 Zeichen hat ein Schritt im Fenster zwei Zeilen, von 80 bis 160 Prozent Groesse. Mit einer dritten wird das Blatt hoeher, und es rollt nicht"""
        self.assertEqual([x for x in benchmark.SCHRITTE if len(x) > 125], [])

    def test_keine_eigene_wahl_veraendert_ihn(self):
        """Was jemand auch eingestellt hat, der Benchmark faehrt gleich. Kommt eine Option dazu, faellt dieser Test durch, bis feststeht, ob sie ihn veraendern darf"""
        werte = lambda x: [w.id for w in x.werte]+([x.regler.von, x.regler.bis] if x.regler else [])
        for art in 'xs':
            soll = benchmark.wunsch(art, o.STANDARD)
            anders = {x.id for x in o.OPTIONEN for w in werte(x) if benchmark.wunsch(art, dict(o.STANDARD, **{x.id: w})) != soll}
            self.assertEqual(anders, set(benchmark.EIGEN)-{'version'})      # das Original kann ihn nicht fahren, da nimmt er den Hybrid
        self.assertEqual({n: soll[n] for n in ('first_person', 'input_guide', 'frame_rate_shown')}, dict(first_person='off', input_guide='off', frame_rate_shown='max'))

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

    def test_immer_in_16_9(self):
        """In einem anderen Format hat das Bild mehr Pixel, dann waeren die Ergebnisse nicht zu vergleichen. Wer eines gewaehlt hat, liest es, und seine Wahl bleibt"""
        self.lage.merker['bildformate'] = {'16x10', '21x9'}
        ohne = benchmark.anzeige(self.lage, self.wahl)
        for k, name in (('16x10', '16:10'), ('21x9', '21:9')):
            a, eigener = benchmark.anzeige(self.lage, dict(self.wahl, aspect=k)), dict(self.wahl, aspect=k)
            self.assertEqual(a, dict(ohne, settings=ohne['settings']+' The picture is always 16:9 here, not your %s.' % name))
            for art in 'xs':
                self.assertEqual((benchmark.wunsch(art, eigener)['aspect'], eigener['aspect']), ('16x9', k))
        self.assertNotIn('16:9', ohne['settings'])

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


class ErstNative(Basis):
    """Ein Update braucht neue Shader: Dann startet das Spiel erst nach "Make native". Ob es so ist, sagt nur die Werkstatt, und die spielt hier bausteine.py"""
    WARUM = 'Before you play, this Mac has to make new shaders. It takes about 3 min on this Mac.'

    def sagt(self, warum=WARUM, noetig=True, **mehr):
        werkstatt_legen(self.w, **dict(dict(art='status', noetig=noetig, warum=warum, fassung='f1', gesamt=9), **mehr))

    def gefragt(self):
        p = self.w/'werkstatt.gefragt'
        return p.read_text().split() if p.exists() else []

    def los(self, *worte):
        """(Code, die letzte Meldung, lief das Spiel?), wie im Fenster"""
        r = sp.run(self.befehl('start', '--version', self.fassung, '--for-app', *worte), capture_output=True, text=True, timeout=60)
        zeilen = [json.loads(z) for z in r.stdout.splitlines()]
        return r.returncode, zeilen[-1], bool(self.art(zeilen, 'running'))

    def test_das_spiel_wartet(self):
        """Im Fenster, auch auf einem Weg am grossen Knopf vorbei, und fuer den Benchmark. Die Auswahl ist trotzdem gemerkt, und nichts wurde angelegt"""
        self.sagt()
        soll = dict(art='error', must=True, text=self.WARUM+' Please click "Make native" first.')
        self.assertEqual(self.los('--log', 'off', '--traffic', '0.8'), (wache.ERST_NATIVE, soll, False))
        self.assertEqual(self.los('--benchmark', 'x'), (79, soll, False))
        self.assertEqual(json.loads((self.w/'zustand/auswahl.json').read_text())['traffic'], .8)
        self.assertEqual((self.runs(), (self.w/'zustand/Session Logs').exists(), self.stand_ordner.exists(), self.gefragt()), ([], False, False, ['stand']*2))

    def test_im_terminal(self):
        """Derselbe Satz, und wie es dort geht. Vor einem Benchmark fragt dann auch niemand erst, ob es losgehen soll"""
        self.sagt()
        for worte in ((), ('--benchmark', 's')):
            code, text = self.rufen('start', '--version', self.fassung, *worte)
            self.assertEqual((code, text.count(self.WARUM), text.count('./Start.command shaders all')), (79, 1, 1), text)
            self.assertNotIn('the result is too low', text)
        code, text = self.rufen('check', '--version', self.fassung)
        self.assertEqual((code, self.WARUM in text), (1, True), text)
        code, text = self.rufen('check', '--version', self.fassung, '--json')
        self.assertIn(self.WARUM, json.loads(text.splitlines()[-1])['missing'])
        code, text = self.rufen('shaders', 'status')
        self.assertEqual((code, text.splitlines()[-1]), (0, self.WARUM), text)

    def test_mit_dem_schalter_startet_es_doch(self):
        """Fuer die Fehlersuche und fuer Pruefungen. Dann fragt es die Werkstatt gar nicht erst"""
        self.sagt()
        self.assertEqual(self.los('--log', 'off', '--skip-native')[::2], (0, True))
        self.assertEqual(self.gefragt(), [])
        self.assertRegex(re.sub(r'\s+', ' ', self.rufen('start', '--help')[1]), r'--skip-native start even if this version needs "Make native" first')
        self.drehbuch('benchmark')
        self.assertEqual(self.los('--benchmark', 's', '--skip-native')[::2], (0, True))

    def test_nach_einem_haenger_fragt_es_noch_einmal(self):
        """Ging der Mac mit "M3/M4 Experimental Shader Speedup" aus, schaltet der naechste Start es wieder aus und braucht dann andere Shader. Fehlen die, wartet schon dieser Start"""
        os.environ['WINMAC_PRUEFUNG_M4'] = '1'          # siehe bausteine.py
        self.addCleanup(os.environ.pop, 'WINMAC_PRUEFUNG_M4')
        self.sagt()
        (self.w/'werkstatt.py').write_text('import json, os\nwith open(os.path.dirname(os.path.abspath(__file__))+"/zustand/auswahl.json") as h:\n    aus = json.load(h)["m5_shaders"] == "off"\n'
                                           'print(json.dumps(dict(v=1, art="status", noetig=aus, warum=%r*aus, fassung="f1", gesamt=9)))\n' % self.WARUM)      # nur der Satz ohne die Option fehlt
        for mehr, soll in (((), (79, False)), (('--skip-native',), (0, True))):
            self.drehbuch('laeuft')
            p = sp.Popen(self.befehl('start', '--version', self.fassung, '--for-app', '--log', 'off', '--m5-shaders', 'on'), stdout=sp.PIPE, stderr=sp.DEVNULL, text=True, start_new_session=True)
            while '"running"' not in p.stdout.readline():
                self.assertIsNone(p.poll())
            os.killpg(p.pid, signal.SIGKILL)            # der Strom ist weg
            p.communicate()
            uebrig(self.w)
            self.drehbuch('gut')
            code, letzte, lief = self.los(*mehr)
            self.assertEqual((code, lief, json.loads((self.w/'zustand/auswahl.json').read_text())['m5_shaders']), (*soll, 'off'), letzte)
            if not lief:
                self.assertEqual(letzte, dict(art='error', must=True, text=self.WARUM+' Please click "Make native" first.'))

    def test_wann_es_nicht_wartet(self):
        """Weiss die Werkstatt nichts, stuerzt sie ab oder fehlt nur etwas, das nicht sein muss, startet das Spiel wie immer"""
        for mehr in (dict(noetig=False, warum=''), dict(art='error', text='x')):
            self.sagt(**mehr)
            self.assertEqual(self.los('--log', 'off')[::2], (0, True), mehr)
        (self.w/'werkstatt.json').write_text('kaputt')
        self.assertEqual(self.los('--log', 'off')[::2], (0, True))
        self.assertEqual(len(self.gefragt()), 2)

    def test_wer_noch_nie_fertig_war_wartet_nicht(self):
        """Beim ersten Mal empfiehlt es das Fenster nur. Dann kostet es auch keine Zeit: Niemand fragt die Werkstatt"""
        self.sagt()
        (self.w/'hybrid/warm/WERKSTATT.json').unlink()
        self.assertEqual((self.los('--log', 'off')[::2], self.gefragt()), ((0, True), []))

    def test_nach_zwei_fehlern_von_uns(self):
        """Dann sagt die Werkstatt, dass es ohne geht, und der Start sagt es dazu"""
        satz = 'You can play without "Make native": it stopped with an error of HybridMac twice in a row.'
        self.sagt(satz, noetig=False)
        code, zeilen, _ = self.starten()
        self.assertEqual((code, self.art(zeilen, 'note').count(satz)), (0, 1), zeilen)

    def test_volle_platte_und_wenn_es_gerade_laeuft(self):
        """Es bleibt dabei, nur der Satz ist ein anderer: Der Knopf hilft dann noch nicht"""
        voll = 'That needs 2.6 GB of free space, and 1.2 GB are free. Please free up 1.4 GB more.'
        self.sagt(voll, hilft='platz')
        self.assertEqual(self.los(), (79, dict(art='error', must=True, text=voll+' The game itself needs 17 GB of free space to start.'), False))
        self.sagt('Run Setup.', hilft='setup')
        self.assertEqual(self.los()[1]['text'], 'Run Setup.')
        self.sagt(laeuft=True)
        self.assertEqual(self.los(), (79, dict(art='error', must=True, text='The shaders are being made right now. The game can start when that is done.'), False))

    def test_das_original_wartet_nie(self):
        """Es hat seine eigenen Shader"""
        original_bauen(self.w/'zustand')
        self.sagt()
        self.fassung = 'original'
        self.assertEqual((self.los('--log', 'off')[::2], self.gefragt()), ((0, True), []))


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

    def test_was_ein_neuer_shader_ist(self):
        """Was schon vorbereitet oder aufgehoben ist, zaehlt nicht noch einmal, ein gleicher Name in einem anderen Ordner schon, und halb Geschriebenes nie"""
        ir = 'metal-cache-v1-f7/ir/'
        for ordner, namen in ((self.warm, (ir+'ab/alt', 'shaders/x')), (self.gelernt, (ir+'ab/gemerkt', 'shaders/ab/y')),
                              (self.lauf, (ir+'ab/alt', ir+'ab/gemerkt', ir+'ab/neu', ir+'alt', ir+'cd/neu', ir+'cd/halb.tmp.3', 'metal-cache-v1-f7/anderes', 'shaders/x', 'shaders/y', 'shaders/ab/y'))):
            for name in namen:
                (ordner/name).parent.mkdir(parents=True, exist_ok=True)
                (ordner/name).write_text(ordner.name)
        (self.lauf/'shaders/verweis').symlink_to(self.warm/'shaders/x')
        self.schreiben(self.lauf, range(3))
        self.assertEqual(sorted(kopie.neue_dateien(self.lauf, (self.warm, self.gelernt))), [ir+'ab/neu', ir+'alt', ir+'cd/neu', 'shaders/y'])
        self.assertEqual(kopie.lernen(self.lauf, self.warm, self.gelernt), (4, ''))
        self.assertEqual((kopie.lernen(self.lauf, self.warm, self.gelernt), (self.gelernt/ir/'ab/gemerkt').read_text()), ((0, ''), 'gelernt'))
        self.assertEqual(len(kopie.neue_dateien(self.lauf, (self.warm, self.w/'gibt es nicht'))), 6)        # der allererste Start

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


class Programme(unittest.TestCase):
    """Die Programme, die das Spiel uebergibt, in der einen Datei auf der Platte: Sie ueberleben den Lauf, und geschrieben wird nur, was dazukommt"""
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.w = Path(t.name).resolve()
        self.orte, self.hier = mock.Mock(ordner=self.w), self.w/'Gelernt.noindex/programs'

    def lauf(self, dazu, idx=None):
        """Ein Lauf: Was war schon da, und was schreibt das Spiel dahinter? Rueckgabe: (kam mit, aufgehoben)"""
        c = self.w/'cache'
        shutil.rmtree(c, ignore_errors=True)
        c.mkdir()
        kam = kopie.programme_dazu(c, self.orte)
        (c/'shader-containers').mkdir(exist_ok=True)
        for n in kopie.PROGRAMME:
            with (c/n).open('ab') as h:
                h.write(dazu)
        if idx is not None:
            (c/kopie.PROGRAMME[1]).write_bytes(idx)
        return kam, kopie.programme_aufheben(c, self.orte)

    def lesen(self):
        return [(self.hier/n).read_bytes() for n in ('programs.bin', 'programs.idx')]

    def test_nur_was_neu_ist(self):
        self.assertEqual((self.lauf(b'eins '), self.lesen()), ((False, True), [b'eins ']*2))
        nr = (self.hier/'programs.bin').stat().st_ino
        self.assertEqual((self.lauf(b''), (self.hier/'programs.bin').stat().st_ino), ((True, False), nr))      # nichts dazu: nichts angefasst
        self.assertEqual((self.lauf(b'zwei '), self.lesen()), ((True, True), [b'eins zwei ']*2))
        self.assertEqual(sorted(p.name for p in self.hier.iterdir()), ['programs.bin', 'programs.idx'])

    def test_faellt_weg_was_nicht_ganz_da_ist(self):
        self.lauf(b'eins ')
        for n in ('programs.bin', 'programs.idx'):
            (self.hier/n).unlink()
            self.assertEqual((self.lauf(b'neu '), self.lesen()), ((False, True), [b'neu ']*2))
        self.assertEqual((self.lauf(b'', idx=b'kurz'), self.lesen()[1]), ((True, True), b'kurz'))      # der Rechner ging mitten im Schreiben aus: Unser Programm sieht selbst nach
        c = self.w/'cache'
        shutil.rmtree(c)
        c.mkdir()
        self.assertFalse(kopie.programme_aufheben(c, self.orte))       # der Schalter war aus

    def test_ein_verweis_wird_nie_benutzt(self):
        (self.w/'fremd').mkdir()
        self.hier.parent.mkdir()
        self.hier.symlink_to(self.w/'fremd')
        self.assertEqual((self.lauf(b'x'), list((self.w/'fremd').iterdir())), ((False, False), []))


class Hybrid(Basis):
    def test_abgestuerzt_und_noch_einmal(self):
        code, zeilen, run = self.starten(art='absturz')
        self.assertEqual(code, 5, zeilen)
        self.assertTrue(json.loads((run/'Start.json').read_text())['command'][3].endswith('/wine/bin/wine-app'))
        ton = {n: w for n, w in json.loads((run/'env.json').read_text()).items() if n.startswith('WINMAC_TON_')}        # ohne sie setzt der Ton mit AirPods jede Sekunde aus
        self.assertEqual(ton, dict(WINMAC_TON_POLSTER_MS='20', WINMAC_TON_TAKT='2', WINMAC_TON_TAKT_RT='1', WINMAC_TON_VOLL='1', WINMAC_TON_WACHE='1', WINMAC_TON_WAISE='1', WINMAC_TON_ZAEHLER='60'))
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

    def test_eigene_controller_einstellungen(self):
        """Das Spiel bekommt sie in seinen Laufordner, auch wenn nichts umgestellt ist. Ein aelteres Programm, das sie nicht kennt, startet wie bisher"""
        def start(*worte):
            _, zeilen, run = self.starten(*worte, art='absturz')         # nach einem guten Ende waere der Laufordner weg
            self.assertTrue(run, zeilen)
            datei = run/controller.FUERS_SPIEL
            return datei.read_text() if datei.exists() else None, json.loads((run/'env.json').read_text()).get(controller.SCHALTER), run
        self.assertEqual(start()[:2], (None, None))
        (self.w/'hybrid'/'probe.exe').write_text('exe WINMAC_PAD_SETTINGS')
        text, wert, run = start()
        self.assertEqual((text, wert), ('', umgebung.win(run/controller.FUERS_SPIEL)))
        controller.umstellen(self.lage.orte, ['dualsense.R1=RT', 'dualsense.vibration=80'])
        self.assertEqual(start()[0], 'dualsense.both.R1=RT\ndualsense.vibration=80\n')
        self.assertEqual(start('--controller', 'keyboard')[:2], (None, None))
        zeilen = self.starten('--log', 'on', '--controller', 'dualsense')[1]
        with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as paket:
            self.assertRegex(paket.read('summary.txt').decode(), r'(?m)^  Controller settings +DualSense: 1 button of your own, vibration 80 %$')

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

    def test_wenn_es_sich_nicht_beenden_laesst(self):
        """Dann kommt vielleicht nie ein Ende und auch kein Log. Darum steht in der Meldung now, und das Fenster sagt es sofort"""
        gesagt, run = [], self.w/'lauf'
        run.mkdir()
        w = wache.Wache(self.lage.orte, run, mock.Mock(returncode=None), lambda: None, geduld=.3)
        self.addCleanup(w.buch.close)
        w.haenger = 'no finished command buffer'
        with mock.patch.object(wache, 'sagen', lambda text, art='text', **mehr: gesagt.append((art, 'Please restart your Mac now' in text, mehr))):
            w.eingreifen()
        self.assertEqual(gesagt, [('step', False, {}), ('hang', True, dict(now=True))])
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

    def test_spaeter_haenger_laesst_die_beschleunigung_an(self):
        """"M3/M4 Experimental Shader Speedup" geht nur aus, wenn die Karte bald nach dem Start haengt (FRUEH). Danach entscheidet lauf.py: Nur wenn der Mac neu starten muss"""
        umwelt, gewaehlt = self.w/'env.json', self.lage.orte.ordner/'auswahl.json'
        umwelt.write_text('{"WINMAC_METAL_BOUNDS": "0"}')
        for frueh, soll in ((600, ('off', 1)), (0, ('on', 0))):
            gewaehlt.write_text(json.dumps(dict(o.STANDARD, m5_shaders='on')))
            wache.merkdatei(self.lage.orte).unlink(missing_ok=True)
            with mock.patch.object(wache, 'FRUEH', frueh):
                _, u, gesperrt = self.nachsichtig("cp '%s' '%s'; " % (umwelt, self.w/'lauf')+self.FEHLER+'exec sleep 30')
            self.assertEqual((bool(u['haenger']), gesperrt), (True, True))
            self.assertEqual((json.loads(gewaehlt.read_text())['m5_shaders'], u['zurueck'].count('It is off again now.')), soll)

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
        for zeile, laeuft in (('S+   C:\\spiel\\probe.exe', True), ('Rs   /x y/probe.exe', True), ('U    probe.exe', True), ('?N   /x/probe.exe', False), ('?    (probe.exe)', False),
                              ('UE   /x/probe.exe', False), ('Z    <defunct>', False), ('S    /x/andere-probe.exe', False)):
            with mock.patch.object(lauf.sp, 'run', lambda *a, **k: sp.CompletedProcess(a, 0, 'Ss   /sbin/launchd\n%s\n' % zeile, '')):
                self.assertEqual(LAEUFT_SCHON(['probe.exe']), laeuft, zeile)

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
        with self.assertRaisesRegex(ValueError, r"cannot read the game's own program \(probe_titel\.exe\), so nothing starts \(code 6\)"):
            zaun.bauen(run, self.lage, self.wahl)
        self.assertIn('does not let the starter read', self.lage.start_fehlt(self.wahl))

    def test_code_6_sagt_woran_es_liegt(self):
        """Der Rat muss zum Grund passen: Weg ist weg, Rechte sind Rechte, und nur bei einer Sperre von macOS helfen dessen Einstellungen, dort fuer das Programm, von dem alles ausging"""
        def grund(p):
            run = self.w/'lauf'
            shutil.rmtree(run, ignore_errors=True)
            (run/'Spielkopie').mkdir(parents=True)
            with self.assertRaisesRegex(ValueError, r'%s\), so nothing starts \(code 6\)\. ' % re.escape(p.name)) as fehler:
                zaun.bauen(run, self.lage, self.wahl)
            return str(fehler.exception).split('(code 6). ')[1]
        exe, so = self.lage.orte.spiel_exe, self.lage.orte.hybrid.so
        exe.chmod(0)
        self.assertIn('Sharing & Permissions', grund(exe))
        with mock.patch.object(zaun, 'open', mock.Mock(side_effect=PermissionError(errno.EPERM, 'x')), create=True):
            for umgebung_, wer in (({popups.KNOEPFE: 'amd'}, 'HybridMac'), ({}, 'Terminal')):
                with mock.patch.dict(os.environ, umgebung_):
                    self.assertRegex(grund(exe), r'^Give %s .*access to it: System Settings, Privacy & Security, Files & Folders\.' % wer)
        exe.chmod(0o600)
        so.rename(so.with_name('weg'))
        self.assertIn('not there any more', grund(so))
        so.with_name('weg').rename(so)
        pfade, anders = json.loads(self.pfade.read_text()), str(Path('/System/Volumes')/'Data')      # davor geschrieben ist es derselbe Ordner, aber so kennt ihn der Zaun nicht
        for neu, datei, umziehen in ((dict(spiel=anders+pfade['spiel']), exe, True), (dict(hybrid=dict(pfade['hybrid'], bruecke=anders+pfade['hybrid']['bruecke'])), so, False)):
            self.pfade.write_text(json.dumps(dict(pfade, **neu)))
            self.neu_lesen()
            self.assertEqual(self.lage.start_fehlt(self.wahl), '')
            satz = grund(datei)
            self.assertIn('not from inside the sandbox', satz)
            self.assertEqual('put the game into a folder of its own' in satz, umziehen)              # wo das Spiel liegt, aendert an der Bruecke nichts

    def test_der_zaun_kennt_jede_schreibweise(self):
        """Ein Umlaut in einem Stueck oder zerlegt, gross statt klein, Leerzeichen und Klammern: macOS meint damit denselben Ordner, und der Zaun auch"""
        for auf_der_platte, gewaehlt in (('M\xfcll', 'Mu\u0308ll'), ('Mu\u0308ll', 'M\xfcll'), ('Mein Spiel (1)', 'MEIN SPIEL (1)')):
            with self.subTest(gewaehlt):
                ordner, run = self.lage.orte.spiel.rename(self.w/auf_der_platte), self.w/'lauf'
                shutil.rmtree(run, ignore_errors=True)
                (run/'Spielkopie').mkdir(parents=True)
                self.pfade.write_text(json.dumps(dict(json.loads(self.pfade.read_text()), spiel=str(ordner.with_name(gewaehlt)))))
                self.neu_lesen()
                self.assertEqual((self.lage.start_fehlt(self.wahl), zaun.bauen(run, self.lage, self.wahl)[0]), ('', '/usr/bin/sandbox-exec'))

    def test_der_zaun_laesst_fotos_in_ihren_ordner_und_nirgends_sonst(self):
        """Mit dem echten Zaun, in einem Ordner nur fuer diese Pruefung: Das Spiel legt den Ordner selbst an, und daneben schreibt es nichts"""
        run, bilder = self.w/'lauf', self.w/'Pictures'
        (run/'Spielkopie').mkdir(parents=True)
        bilder.mkdir()
        orte = self.lage.orte
        with mock.patch.object(type(orte), 'fotos', bilder/'HybridMac'):
            args, e = zaun.bauen(run, self.lage, self.wahl), umgebung.bauen(self.wahl, self.lage, run)[0]
        self.assertEqual(e['WINMAC_PHOTOS'], str(bilder/'HybridMac'))
        sh = lambda befehl: sp.run(args+['/bin/sh', '-c', befehl], cwd=bilder, stderr=sp.DEVNULL).returncode
        self.assertEqual(sh('/bin/mkdir HybridMac && : > HybridMac/.x.part && /bin/mv HybridMac/.x.part "HybridMac/x y.png"'), 0)
        for verboten in (': > x.png', '/bin/mkdir anders', ': > HybridMacs', '/bin/mv "HybridMac/x y.png" x.png', '/bin/cat "HybridMac/x y.png"'):
            self.assertNotEqual(sh(verboten), 0, verboten)
        self.assertEqual(sorted(str(p.relative_to(bilder)) for p in bilder.rglob('*')), ['HybridMac', 'HybridMac/x y.png'])
        # Ohne einen Ort dafuer steht nichts davon da, und das Spiel sagt, dass es nicht speichern darf
        (run/'Spiel.sb').unlink()
        with mock.patch.object(type(orte), 'fotos', None):
            zaun.bauen(run, self.lage, self.wahl)
            self.assertNotIn('WINMAC_PHOTOS', umgebung.bauen(self.wahl, self.lage, run)[0])
        self.assertNotIn('HybridMac"', (run/'Spiel.sb').read_text())
        self.assertNotIn('WINMAC_PHOTOS', umgebung.bauen(self.wahl, self.lage)[0])         # Die Werkstatt fragt ohne einen Lauf: Fuer die Shader zaehlt er nicht

    def test_der_zaun_laesst_die_controller_einstellungen_lesen(self):
        """Mit dem echten Zaun: Das Spiel liest sie in seinem Laufordner, auch nachdem der Starter sie mitten im Spiel ausgetauscht hat, und schreibt sie nie"""
        run = self.w/'lauf'
        (run/'Spielkopie').mkdir(parents=True)
        controller.mitgeben(self.lage.orte, run)
        args, datei = zaun.bauen(run, self.lage, self.wahl), run/controller.FUERS_SPIEL
        sh = lambda befehl: sp.run(args+['/bin/sh', '-c', befehl], stdout=sp.PIPE, stderr=sp.DEVNULL, text=True)
        self.assertEqual(sh('/bin/cat "%s"' % datei).returncode, 0)
        controller.in_einem_zug(datei, 'dualsense.both.R1=RT\n')
        self.assertEqual(sh('/bin/cat "%s"' % datei).stdout, 'dualsense.both.R1=RT\n')
        self.assertNotEqual(sh(': > "%s"' % datei).returncode, 0)
        self.assertEqual(datei.read_text(), 'dualsense.both.R1=RT\n')

    def test_wo_die_fotos_hinkommen(self):
        """In den Ordner Bilder, auch wenn der auf einer anderen Platte liegt. Nie dorthin, wohin ein Verweis zeigt, der selbst HybridMac heisst: Der koennte auf alles zeigen"""
        fotos, haus = lambda: self.lage.orte.fotos, self.w/'haus'
        (haus/'Pictures').mkdir(parents=True)
        with mock.patch.object(Path, 'home', return_value=haus):
            self.assertEqual(fotos(), haus/'Pictures/HybridMac')
            self.assertFalse(fotos().exists())
            fotos().symlink_to('/')
            self.assertIsNone(fotos())
            (haus/'Pictures/HybridMac').unlink()
            (haus/'Pictures').rename(self.w/'Meine Bilder')
            (haus/'Pictures').symlink_to(self.w/'Meine Bilder')
            self.assertEqual(fotos(), self.w/'Meine Bilder/HybridMac')
            (haus/'Pictures').unlink()
            (self.w/'Meine Bilder').rename(self.w/'Meine "Bilder"')
            (haus/'Pictures').symlink_to(self.w/'Meine "Bilder"')
            self.assertIsNone(fotos())

    def test_nach_dem_spiel_steht_da_wo_die_fotos_sind(self):
        ordner, gesagt = self.w/'Pictures/HybridMac', []
        with mock.patch.object(type(self.lage.orte), 'fotos', ordner), mock.patch.object(wache, 'sagen', lambda *a, **k: gesagt.append((a, k))):
            lauf.fotos_sagen(self.lage.orte, 0)         # nie ein Foto gemacht: Den Ordner gibt es nicht, und niemand liest etwas davon
            ordner.mkdir(parents=True)
            for name, wann in (('HybridMac 2026-12-28 at 10.00.00.png', 1000), ('HybridMac 2026-12-29 at 04.50.12 2.png', 3000), ('HybridMac 2026-12-29 at 04.50.12.png', 2000),
                               ('Urlaub.png', 3000), ('HybridMac 2026-12-29 at 04.50.12.jpg', 3000), ('.HybridMac 2026-12-29 at 04.50.13.png.part', 3000), ('.anderes.part', 3000)):
                (ordner/name).write_text('x')
                os.utime(ordner/name, (wann, wann))
            lauf.fotos_sagen(self.lage.orte, 4000)
            self.assertEqual(gesagt, [])
            lauf.fotos_sagen(self.lage.orte, 1500)
            lauf.fotos_sagen(self.lage.orte, 2500)
        zweites = str(ordner/'HybridMac 2026-12-29 at 04.50.12 2.png')
        self.assertEqual(gesagt, [(('2 photos saved in Pictures > HybridMac.', 'photos'), dict(title='2 photos saved', photo=zweites)),
                                  (('1 photo saved in Pictures > HybridMac.', 'photos'), dict(title='1 photo saved', photo=zweites))])
        self.assertEqual({p.name for p in ordner.iterdir() if p.name.startswith('.')}, {'.anderes.part'})       # nur was von uns uebrig war, ist weg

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
        with self.assertRaisesRegex(ValueError, r'read the fixes for water and fog \(korrekturen\.txt\), .* \(code 6\)'):
            zaun.bauen(run, self.lage, self.wahl)


class ZweiOrdner(Basis):
    """Zwei Ordner mit HybridMac nehmen dieselbe Fassung. Nach einem Update in dem einen startete der Starter in dem anderen das neue Programm mit seinen alten Schaltern, auf einem
    M4 Pro, und niemand merkte es"""
    NEUER = dict(commit='a'*12, update='2099-01-01-2')

    def setUp(self):
        super().setUp()
        self.hier = lauf.protokoll.dieses_update()
        self.assertTrue(self.hier, 'changes.json names no update')

    def zettel(self, inhalt):
        (self.w/'hybrid/fassung.json').write_text(inhalt if isinstance(inhalt, str) else json.dumps(inhalt))

    def satz(self):
        return self.lage.start_fehlt(self.wahl), self.lage.orte.hybrid.starter_zu_alt()[1]

    def test_ein_aelterer_starter_startet_nicht(self):
        dort = self.w/'Zweiter Ordner'
        dort.mkdir()
        self.zettel(dict(self.NEUER, ordner=str(dort)))
        self.assertRegex(self.satz()[0], r'^This HybridMac is older \(update %s\) than the program it would start \(2099-01-01-2\).* Click "Check for updates"\.$' % self.hier)     # dort ist nichts mehr
        (dort/'Start.command').write_text('')
        code, zeilen, run = self.starten()
        fehler = self.art(zeilen, 'error')
        self.assertEqual((code, run, self.art(zeilen, 'running'), len(fehler)), (1, None, [], 1), zeilen)
        self.assertIn('Quit it and open Start.command in %s: ' % str(dort).replace(str(Path.home()), '~'), fehler[0])
        start = json.loads(self.rufen('state', '--json')[1].splitlines()[-1])['start']
        self.assertEqual((start['ok'], start['reason']), (False, fehler[0]))
        self.wahl = dict(self.wahl, version='original')       # das hat mit unserer Fassung nichts zu tun
        self.assertNotIn('older', self.satz()[0])

    def test_kein_falscher_alarm(self):
        for was in (dict(commit='a'*12), dict(commit='a'*12, update=self.hier), dict(commit='a'*12+'-123456', update=self.hier), dict(commit='a'*12, update='2026-12-01'), dict(update=''),
                    dict(update=None), dict(update='next'), dict(update=[1]), 'kaputt', '[]', '{}'):
            self.zettel(was)
            self.assertEqual(self.satz(), ('', ''), was)
        (self.w/'hybrid/fassung.json').unlink()                # selbst gebaut und hingelegt
        self.assertEqual(self.satz(), ('', ''))
        self.zettel(self.NEUER)
        self.assertNotEqual(self.satz(), ('', ''))
        for liste in (None, 'x', '{}', '[]', '{"updates": []}', '{"updates": [{"id": "soon"}]}', '{"updates": [{"id": null}]}'):     # und wenn dieser Starter nicht weiss, woher er kommt
            p = self.w/'changes.json'
            p.unlink(missing_ok=True)
            if liste:
                p.write_text(liste)
            with mock.patch('kern.orte.UPDATES', p):
                self.assertEqual(self.satz(), ('', ''), liste)

    def test_nummern(self):
        reihe = ['2026-12-28', '2026-12-28-2', '2026-12-28-9', '2026-12-28-10', '2026-12-29', '2027-01-02']
        for i, eigene in enumerate(reihe):
            with mock.patch('kern.orte.dieses_update', lambda: eigene):
                for j, andere in enumerate(reihe):
                    self.zettel(dict(self.NEUER, update=andere))
                    self.assertEqual(bool(self.satz()[0]), j > i, (eigene, andere))

    def test_ein_bau_mit_eigenen_aenderungen_bekommt_nur_einen_satz(self):
        """Und das Log nennt beide"""
        self.zettel(dict(self.NEUER, commit='a'*12+'-123456'))
        code, zeilen, _ = self.starten('--log', 'on')
        self.assertEqual((code, len([z for z in self.art(zeilen, 'note') if z.startswith('This HybridMac is older')])), (0, 1), zeilen)
        with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as paket:
            s, text = json.loads(paket.read('summary.json')), paket.read('summary.txt').decode()
        self.assertEqual((s['version']['commit'], s['version']['update'], s['launcher']['update']), ('a'*12+'-123456', '2099-01-01-2', self.hier))
        if s['launcher']['commit']:                             # sonst kam dieser Ordner ohne Git-Daten
            for was in (text, '\n'.join(bericht.eckdaten(s))):
                self.assertRegex(was, r'\nNOT A PAIR The launcher is older than the program, so it may have set wrong switches\.\n'
                                      r'Version    Hybrid, build a{12}-123456, update 2099-01-01-2\nLauncher   build [0-9a-f]{12,}, update '+re.escape(self.hier)+r'\n')

    def test_das_log_eines_alten_fensters(self):
        """Von der Umgebung des Fensters bis in das Log: dass es nicht passt, und warum nicht. Ob hier gerade ein richtiges liegt, haengt an diesem Mac"""
        for umgebung, soll in ((dict(WINMAC_HYBRID_WINDOW='a'*12), ('other', quelle.warum(dict(WINMAC_HYBRID_WINDOW='a'*12)))), (dict(WINMAC_HYBRID_WINDOW=quelle.quelle()), ('same', ''))):
            with mock.patch.dict(os.environ, umgebung):
                zeilen = self.starten('--log', 'on')[1]
            with zipfile.ZipFile(next(z for z in zeilen if z['art'] == 'log')['log']['path']) as paket:
                s, text = json.loads(paket.read('summary.json'))['launcher'], paket.read('summary.txt').decode()
            self.assertEqual((s['window'], s['window_why'], 'NOT A PAIR The window' in text), (*soll, soll[0] == 'other'))
            self.assertIn(soll[1], ('open', 'disk') if soll[0] == 'other' else ('',))

    def test_ein_fenster_aus_einer_anderen_fassung(self):
        """/Applications/HybridMac.app kann aelter sein als der Ordner, zu dem es gehoert. Das Fenster sagt, aus welchem Quelltext es ist, und das Log, ob das passt"""
        ort = self.w/'app'
        ort.mkdir()
        (ort/'A.swift').write_text('1')
        summe = quelle.quelle(ort)
        self.assertRegex(summe, r'^[0-9a-f]{12}$')
        wie = lambda **e: quelle.vom_fenster(dict(e, HOME='x'), ort)
        self.assertEqual([wie(), wie(WINMAC_HYBRID_BUTTONS='amd'), wie(WINMAC_HYBRID_BUTTONS='amd', WINMAC_HYBRID_WINDOW=summe), wie(WINMAC_HYBRID_BUTTONS='amd', WINMAC_HYBRID_WINDOW='')],
                         ['', 'other', 'same', 'other'])
        for tun in (lambda: (ort/'A.swift').write_text('2'), lambda: (ort/'A.swift').write_text('1') and (ort/'B.swift').write_text(''), lambda: (ort/'B.swift').rename(ort/'C.swift')):
            tun()
            self.assertEqual(wie(WINMAC_HYBRID_WINDOW=summe), 'other')
            self.assertNotEqual(quelle.quelle(ort), summe)
        app = Path(quelle.__file__).resolve().parents[1]/'app'
        self.assertIn('plutil -insert HybridMacSource -string "$(/usr/bin/python3 -I -B -S "$ROOT/tools/starter/kern/quelle.py")"', (app/'build.sh').read_text())
        kern = (app/'Core.swift').read_text()
        self.assertIn('forInfoDictionaryKey: "HybridMacSource"', kern)
        self.assertIn('"WINMAC_HYBRID_WINDOW": Core.source', kern)
        self.assertEqual(sp.run([sys.executable, '-I', '-B', '-S', quelle.__file__], capture_output=True, text=True).stdout, quelle.quelle()+'\n')
        s = dict(version=dict(name='Hybrid', commit='a'*12, update='2026-12-28'))
        zeilen = lambda **x: [z for z in bericht.fassungs_zeilen(dict(s, launcher=x))]
        self.assertEqual(zeilen(commit='a'*12, update='2026-12-28', note='', window='same'),
                         ['Version    Hybrid, build aaaaaaaaaaaa, update 2026-12-28', 'Launcher   build aaaaaaaaaaaa, update 2026-12-28, with its own window'])
        self.assertEqual([z[:21] for z in zeilen(commit='', update='', note='', window='other')], ['NOT A PAIR The window', 'Version    Hybrid, bu'])
        self.assertEqual(bericht.fassungs_zeilen(dict(version=dict(name='Hybrid', commit=''))), ['Version    Hybrid'])       # ein Log von frueher

    def test_was_das_log_dazu_sagt(self):
        p, sagt = lauf.protokoll, lambda *x: lauf.protokoll.verschieden(*(dict(commit=c, update=u) for c, u in x))
        self.assertEqual({sagt(('a'*12+eigen, u), ('a'*n, u)) for eigen in ('', '-123456') for n in (12, 14) for u in ('', '2026-12-28')}, {''})
        self.assertEqual({sagt(('', '2099-01-01'), ('b'*12, '2026-12-28')), sagt(('a'*12, '2099-01-01'), ('', '2026-12-28')), p.verschieden({}, {})}, {''})
        for programm, starter, wort in (('2026-12-28-4', '2026-12-28', 'older than'), ('2026-12-28', '2026-12-28-4', 'newer than'), ('2026-12-28', '2026-12-28', 'from another version'), ('', '2026-12-28', 'from another version')):
            self.assertIn('The launcher is '+wort, sagt(('a'*12, programm), ('b'*12, starter)))

    def test_das_log_nennt_die_fassungen_vom_start(self):
        """Kam der Start vor einem Update und das Packen danach, stimmten sonst weder Programm noch Vergleich"""
        self.zettel(dict(commit='c'*12, update='2026-12-01'))
        f = lauf.protokoll.fassungen(self.lage.orte, 'hybrid')
        self.zettel(self.NEUER)
        run = self.w/'20261224-100000-000000_Hybrid_1'
        run.mkdir()
        (run/'Spiel.log').write_text('')
        for fassungen, programm, satz in ((dict(f, starter=dict(commit='d'*12, update=self.hier)), 'c'*12, 'The launcher is newer than the program'), (None, 'a'*12, '')):      # None: ein Lauf von frueher
            (run/'Start.json').write_text(json.dumps(dict(wahl=self.wahl, geraet=GERAET, fassungen=fassungen)))
            with zipfile.ZipFile(lauf.protokoll.packen(run, self.lage.orte)['path']) as paket:
                s = json.loads(paket.read('summary.json'))
            self.assertEqual((s['version']['commit'], s['launcher']['note'].split(',')[0]), (programm, satz))


if __name__ == '__main__':
    unittest.main(verbosity=1)
