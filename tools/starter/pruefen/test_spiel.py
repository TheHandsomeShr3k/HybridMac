# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Spielauswahl und die Spielstaende.   /usr/bin/python3 -I -B test_spiel.py"""
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import programm_bauen, spiel_bauen             # noqa: E402
from kern import spiel, staende                                # noqa: E402
from kern.orte import Orte                                     # noqa: E402


class Einrichten(unittest.TestCase):
    def test_reicht_nur_weiter(self):
        """`private` und `setup` machen in tools/einrichten genau dasselbe, auch mit einem anderen Zustandsordner"""
        import starter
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


if __name__ == '__main__':
    unittest.main(verbosity=1)
