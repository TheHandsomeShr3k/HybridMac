# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Spielauswahl und die Spielstaende.   /usr/bin/python3 -I -B test_spiel.py"""
import io
import json
import os
import shutil
import stat
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import programm_bauen, spiel_bauen             # noqa: E402
import starter                                                 # noqa: E402
from kern import fenster, original, spiel, staende             # noqa: E402
from kern.orte import Orte                                     # noqa: E402


class Einrichten(unittest.TestCase):
    def test_reicht_nur_weiter(self):
        """`private` und `setup` machen in tools/einrichten genau dasselbe, auch mit einem anderen Zustandsordner"""
        for worte, soll in ((['private', '/Ordner mit Platz', '--json'], ['private', '/Ordner mit Platz', '--json']), (['private'], ['private']),
                            (['setup', '--json'], ['run', '--json']), (['setup', '--wine', 'own', '--only', 'hybrid'], ['run', '--wine', 'own', '--only', 'hybrid'])):
            with mock.patch.object(starter.os, 'execve') as x:
                starter.main(['--pfade', '/z/pfade.json', *worte])
            programm, alle, env = x.call_args[0]
            self.assertEqual((alle[-len(soll):], Path(alle[-len(soll)-1]).name, env['WINMAC_HYBRID_PFADE']), (soll, 'einrichten.py', '/z/pfade.json'))


class Basis(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.w = Path(d.name).resolve()
        self.exe = spiel_bauen(self.w/'Mein Spiel (Größe ß, 2) é')


class Auswahl(Basis):
    def test_gut(self):
        self.assertEqual(spiel.pruefen(self.exe), '')
        self.assertEqual(spiel.spielstand_ort(self.exe.parent),
                         Path('0000BEEF/saves/0009000000000001/00000000-0000-0000-0000-00000000beef'))      # nicht die auskommentierte Nummer

    def test_was_fehlt_steht_in_einem_satz(self):
        e = self.exe
        programm_bauen(e.with_name('pc.exe'), ('kernel32.dll', 'd3d12.dll'))
        programm_bauen(e.with_name('lib.exe'), dll=True)
        programm_bauen(e.with_name('alt.exe'), maschine=0x14c)
        e.with_name('text.exe').write_text('kein Programm')
        e.with_name('kaputt.exe').write_bytes(e.read_bytes()[:1030])
        for datei, wort in ((None, 'Choose the game first'), (e.with_name('weg.exe'), 'not there any more'), (e.parent, '.exe file'),
                            (e.with_name('drehbuch'), '.exe file'), (e.with_name('text.exe'), 'not a Windows program'), (e.with_name('kaputt.exe'), 'damaged'),
                            (e.with_name('alt.exe'), '64-bit'), (e.with_name('lib.exe'), 'library'), (e.with_name('pc.exe'), 'Xbox Series version')):
            satz = spiel.pruefen(datei)
            self.assertIn(wort, satz, datei)
            self.assertTrue(satz.endswith('.'))
        (e.parent/'appdata0.rpf').unlink()
        self.assertEqual(spiel.pruefen(e), 'The game is incomplete, next to it is missing: appdata0.rpf.')
        (e.parent/'MicrosoftGame.config').unlink()
        self.assertIn('are missing: MicrosoftGame.config, appdata0.rpf', spiel.pruefen(e))

    def test_ordner_ohne_leserecht(self):
        for recht in (0o300, 0o000):            # hinein, aber nicht auflisten / gar nicht
            self.exe.parent.chmod(recht)
            try:
                self.assertIn('does not let the starter read', spiel.pruefen(self.exe))
                with self.assertRaisesRegex(ValueError, 'does not let the starter read'):
                    spiel.merken(self.w/'zustand/pfade.json', self.exe)
            finally:
                self.exe.parent.chmod(0o700)
        self.exe.chmod(0)
        self.assertIn('does not let the starter read', spiel.pruefen(self.exe))

    def test_merken_laesst_den_rest_stehen(self):
        p = self.w/'zustand/pfade.json'
        spiel.merken(p, self.exe)
        self.assertEqual(json.loads(p.read_text()), dict(v=1, spiel=str(self.exe.parent), spiel_exe=self.exe.name))
        p.write_text(json.dumps(dict(v=1, hybrid=dict(exe='x'), fremd=1)))
        spiel.merken(p, self.exe)
        z = json.loads(p.read_text())
        self.assertEqual((z['hybrid'], z['fremd'], z['spiel_exe']), (dict(exe='x'), 1, self.exe.name))
        with self.assertRaises(ValueError):
            spiel.merken(p, self.exe.with_name('weg.exe'))
        self.assertEqual(json.loads(p.read_text()), z)
        self.assertFalse(Orte.lesen(self.w/'zustand/gibtsnicht.json').da)


class Staende(Basis):
    def setUp(self):
        super().setUp()
        (self.w/'alt/Slot~1').mkdir(parents=True)
        (self.w/'alt/Slot~1/daten').write_text('original')
        self.orte = Orte(dict(spiel=str(self.exe.parent), spiel_exe=self.exe.name, spielstand=str(self.w/'alt')), self.w/'zustand')

    def gespielt(self, text):
        profil = self.w/'profil'
        hier = profil/'drive_c/users/crossover/AppData/Local/winmac/data'/spiel.spielstand_ort(self.exe.parent)/'Slot~1'
        hier.mkdir(parents=True, exist_ok=True)
        (hier/'daten').write_text(text)
        return profil

    def test_weiterspielen_und_zurueck(self):
        s = staende.Staende(self.orte)
        self.assertEqual(s.quelle()[1], 'original')
        self.assertIn('saved', s.aufheben(self.gespielt('eins'), 'anderer Abdruck'))
        self.assertEqual((s.quelle()[1], (s.jetzt/'Slot~1/daten').read_text()), ('session', 'eins'))
        self.assertEqual(s.aufheben(self.gespielt('eins'), staende.kopie.abdruck(s.jetzt)), '')        # nichts gespeichert: nichts zu tun
        for i in range(12):
            s.aufheben(self.gespielt('zwei %d' % i), 'x')
        self.assertEqual(len(s.liste()), staende.MENGE)
        s.holen(s.liste()[-1])
        self.assertEqual((s.jetzt/'Slot~1/daten').read_text(), 'zwei 1')
        self.assertIn('original save', s.zuruecksetzen())
        self.assertEqual((self.w/'alt/Slot~1/daten').read_text(), 'original')
        self.assertEqual((s.frueher/s.liste()[0]/'Slot~1/daten').read_text(), 'zwei 1')     # auch beim Zuruecksetzen geht nichts verloren
        with self.assertRaises(ValueError):
            s.holen('../alt')

    def test_leerer_stand_loescht_nichts(self):
        s = staende.Staende(self.orte)
        s.aufheben(self.gespielt('eins'), 'x')
        leer = self.w/'leer/drive_c/users/crossover'
        leer.mkdir(parents=True)
        self.assertIn('Your last one stays', s.aufheben(self.w/'leer', 'x'))
        self.assertEqual((s.jetzt/'Slot~1/daten').read_text(), 'eins')


class Uebernehmen(Basis):
    """Ein Spielstand von woanders. Alle hier sind erfunden, aber so abgelegt, wie unser Programm es tut (xgamesave.rs)."""

    def setUp(self):
        super().setUp()
        (self.w/'heim').mkdir()
        x = mock.patch.dict(os.environ, HOME=str(self.w/'heim'))
        x.start()
        self.addCleanup(x.stop)
        self.pfade = self.w/'zustand/pfade.json'
        spiel.merken(self.pfade, self.exe)

    @property
    def s(self):
        return staende.Staende(Orte.lesen(self.pfade))

    def stand(self, ort, text='aus WinMac', titel='0000BEEF', wann=1766600000):
        v = ort/('%s/saves/0009000000000001/00000000-0000-0000-0000-0000%s' % (titel, titel.lower()))/'Slot~1/v3'
        v.mkdir(parents=True)
        for name, inhalt in (('manifest', 'Slot'), ('0', text)):
            (v/name).write_text(inhalt)
            os.utime(v/name, (wann, wann))
        return v.parents[1]

    def winmac(self, ort, *was, **wie):
        return self.stand(ort/'target/wineprefix-play/drive_c/users/player/AppData/Local/winmac/data', *was, **wie)

    def inhalt(self, o):
        return {str(p.relative_to(o)): (p.read_text() if p.is_file() else None, *(getattr(p.stat(), n) for n in ('st_mtime_ns', 'st_mode', 'st_flags', 'st_ino'))) for p in [o, *o.rglob('*')]}

    def test_aus_jedem_ordner(self):
        """Der Spielstand selbst, jeder Ordner darueber, ein ganzes WinMac und die Staende eines anderen HybridMac. Gelesen wird nur"""
        eins = self.winmac(self.w/'WinMac (alt) é')
        andere = self.w/'Stick/Saves/0000BEEF/current'
        andere.parent.mkdir(parents=True)
        (self.stand(self.w/'x')).rename(andere)
        (eins/'Slot~1/v3').chmod(0o500)
        os.chflags(eins/'Slot~1/v3/0', stat.UF_IMMUTABLE)              # im Finder geschuetzt
        self.addCleanup((eins/'Slot~1/v3').chmod, 0o700)
        self.addCleanup(os.chflags, eins/'Slot~1/v3/0', 0)
        vorher = [self.inhalt(self.w/n) for n in ('WinMac (alt) é', 'Stick')]
        for o in (eins/'Slot~1/v3', eins/'Slot~1', eins, *list(eins.parents)[:13], andere, *list(andere.parents)[:3]):
            with self.subTest(o.name):
                self.assertEqual(self.s.uebernehmen(str(o)), 'The save from %s is copied. The next start begins with it.' % staende.datum(eins))
                self.assertEqual([self.inhalt(self.w/n) for n in ('WinMac (alt) é', 'Stick')], vorher)
                q, art = self.s.quelle()
                self.assertEqual((art, q, (q/'Slot~1/v3/0').read_text()), ('original', (self.w/'zustand/Saves/0000BEEF/original').resolve(), 'aus WinMac'))
                self.assertEqual({p.stat().st_mode & 0o777 for p in (q, *q.rglob('*')) if p.is_dir()} | {p.stat().st_flags for p in q.rglob('*')}, {0o700, 0})
                self.assertEqual({p.stat().st_mode & 0o777 for p in q.rglob('*') if p.is_file()}, {0o600})
                self.assertEqual([p.name for p in q.parent.iterdir()], ['original'])
                shutil.rmtree(q.parent)

    def test_nichts_geht_verloren(self):
        """Wer hier schon gespielt hat, macht dort weiter, bis er selbst umschaltet. Ein frueher uebernommener Stand bleibt daneben liegen"""
        hier = self.stand(self.w/'profil/drive_c/users/player/AppData/Local/winmac/data', 'hier gespielt')
        self.s.aufheben(self.w/'profil', 'x')
        eins, zwei = self.winmac(self.w/'eins', 'eins'), self.winmac(self.w/'zwei', 'zwei')
        lies = lambda o: (o/'Slot~1/v3/0').read_text()
        self.assertIn('the next start still continues from your last session', self.s.uebernehmen(eins))
        self.assertEqual((self.s.quelle()[1], lies(self.s.quelle()[0]), lies(hier)), ('session', 'hier gespielt', 'hier gespielt'))
        self.assertEqual(self.s.zuruecksetzen(), 'Starts from your original save.')
        self.assertEqual((lies(self.s.quelle()[0]), lies(self.s.frueher/self.s.liste()[0])), ('eins', 'hier gespielt'))
        for neu, da in ((eins, {}), (zwei, {'original.before-1': 'eins'}), (zwei, {'original.before-1': 'eins'}), (eins, {'original.before-1': 'eins', 'original.before-2': 'zwei'})):
            self.s.uebernehmen(neu)
            self.assertEqual((lies(self.s.eigen), {p.name: lies(p) for p in self.s.ort.glob('original.before-*')}), (lies(neu), da))
        self.assertEqual({p.name for p in self.s.ort.iterdir()}, {'original', 'original.before-1', 'original.before-2', 'earlier'})
        self.assertEqual((lies(eins), lies(zwei)), ('eins', 'zwei'))

    def test_was_keiner_ist(self):
        """Ein leerer Ordner, der Stand eines anderen Spiels, eine Datei, ein Verweis darin: ein Satz, und nichts bleibt liegen"""
        (self.w/'leer').mkdir()
        fremd, gut = self.winmac(self.w/'fremd', titel='0000CAFE'), self.winmac(self.w/'gut')
        for o in (self.w/'leer', self.w/'fremd', fremd, self.exe, self.w/'gibt es nicht'):
            with self.assertRaisesRegex(ValueError, 'There is no save of this game in this folder'):
                self.s.uebernehmen(o)
        with self.assertRaisesRegex(ValueError, 'no WinMac with a save of this game in your home folder'):
            self.s.uebernehmen()
        (gut/'Slot~1/v3/1').symlink_to(self.exe)
        with self.assertRaisesRegex(ValueError, 'There is a link in the folder'):
            self.s.uebernehmen(gut)
        self.assertEqual(([p.name for p in (self.w/'zustand').rglob('*') if p.is_file()], self.s.quelle()), (['pfade.json'], (None, 'new')))

    def test_was_das_fenster_anbietet(self):
        """Den neuesten Stand eines WinMac im Benutzerordner oder des Originals neben uns, solange niemand einen uebernommen hat. In Downloads sieht dafuer niemand
        nach, sonst fragte macOS mitten im Spielen um Erlaubnis"""
        heim, bietet = self.w/'heim', lambda: (lambda z: (z['kind'], z['offer'] and Path(z['offer']['path'])))(fenster.spielstaende(Orte.lesen(self.pfade)))
        self.winmac(heim/'Downloads/WinMac')
        self.winmac(self.w/'woanders')
        (heim/'WinMac-Verweis').symlink_to(self.w/'woanders')
        self.winmac(heim/'WinMac-fremd', titel='0000CAFE')
        self.assertEqual(bietet(), ('new', None))
        alt = self.winmac(heim/'WinMac', 'alt')
        self.assertEqual(bietet(), ('new', alt))
        neu = self.winmac(heim/'winmac-main', 'neu', wann=1766700000)
        self.assertEqual(bietet(), ('new', neu))
        darunter = self.winmac(heim/'Applications/WinMac', 'darunter', wann=1766750000)
        self.assertEqual(bietet(), ('new', darunter))
        daneben = self.stand(self.w/'zustand/original/data', 'daneben', wann=1766800000)
        self.assertEqual(bietet(), ('new', daneben))
        aus = io.StringIO()
        with redirect_stdout(aus):
            starter.main(['--pfade', str(self.pfade), 'saves', 'take', '--json'])
        z = json.loads(aus.getvalue())
        self.assertEqual((z['kind'], z['offer'], z['text'], z['note']), ('original', None, 'Starts from your original save.', 'The save from %s is copied. The next start begins with it.' % staende.datum(daneben)))
        self.assertEqual((self.s.quelle()[0]/'Slot~1/v3/0').read_text(), 'daneben')
        shutil.rmtree(self.s.ort)
        self.pfade.write_text(json.dumps(dict(json.loads(self.pfade.read_text()), spielstand=str(alt))))
        self.assertEqual(bietet(), ('original', None))                 # wer seinen selbst in pfade.json eingetragen hat, hat schon einen

    def test_im_terminal(self):
        self.stand(self.w/'profil/drive_c/users/player/AppData/Local/winmac/data')
        self.s.aufheben(self.w/'profil', 'x')
        aus = io.StringIO()
        with redirect_stdout(aus):
            starter.main(['--pfade', str(self.pfade), 'saves', 'take', str(self.winmac(self.w/'WinMac'))])
        self.assertIn('To begin with the copied one:  ./Start.command saves original', aus.getvalue())

    def test_auch_fuer_das_original(self):
        """Das unveraenderte WinMac neben uns beginnt mit demselben Stand"""
        self.s.uebernehmen(self.winmac(self.w/'WinMac'))
        quelle, ziel = original.spielstand(Orte.lesen(self.pfade))
        self.assertEqual((quelle, ziel), (self.s.eigen.resolve(), self.w/'zustand/original/data'/self.s.ziel))


if __name__ == '__main__':
    unittest.main(verbosity=1)
