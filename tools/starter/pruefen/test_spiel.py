# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Spielauswahl und die Spielstaende.   /usr/bin/python3 -I -B test_spiel.py"""
import io
import json
import os
import re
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
from bausteine import platz_bauen, programm_bauen, spiel_bauen             # noqa: E402
import starter                                                              # noqa: E402
from kern import einfuhr, fenster, lauf, original, spiel, staende           # noqa: E402
from kern.orte import Orte                                                  # noqa: E402

SLOT = einfuhr.behaelter('Slot0001')


def lies(o, platz=SLOT):
    return (o/platz/'v3/0').read_text()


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
        self.assertEqual([(s.frueher/s.liste()[i]/'Slot~1/daten').read_text() for i in (0, -1)], ['zwei 11', 'zwei 1'])     # auch beim Umschalten geht nichts verloren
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

    def stand(self, ort, text='aus WinMac', titel='0000BEEF', wann=1766600000, plaetze=('Slot0001',)):
        """Ein Spielstand mit diesen Plaetzen und den Einstellungen dessen, dem er gehoert"""
        o = ort/('%s/saves/0009000000000001/00000000-0000-0000-0000-0000%s' % (titel, titel.lower()))
        for name in (*plaetze, 'Settings'):
            platz_bauen(o, name, 'Ein Platz' if name != 'Settings' else '', text, wann, 3)
        return o

    def winmac(self, ort, *was, **wie):
        return self.stand(ort/'target/wineprefix-play/drive_c/users/player/AppData/Local/winmac/data', *was, **wie)

    def gespielt(self, text='hier gespielt', **wie):
        """Eine Sitzung auf diesem Mac, die hier einen Spielstand hinterlassen hat"""
        profil = self.w/'profil'
        shutil.rmtree(profil, ignore_errors=True)
        self.stand(profil/'drive_c/users/player/AppData/Local/winmac/data', text, **wie)
        self.s.aufheben(profil, 'x')

    def tun(self, *worte):
        """Was `starter.py saves ...` sagt"""
        aus = io.StringIO()
        with redirect_stdout(aus):
            starter.main(['--pfade', str(self.pfade), 'saves', *map(str, worte)])
        return aus.getvalue()

    def inhalt(self, o):
        return {str(p.relative_to(o)): (p.read_bytes() if p.is_file() else None, *(getattr(p.stat(), n) for n in ('st_mtime_ns', 'st_mode', 'st_flags', 'st_ino'))) for p in [o, *o.rglob('*')]}

    def test_aus_jedem_ordner(self):
        """Der Spielstand selbst, ein Platz daraus, jeder Ordner darueber, ein ganzes WinMac und die Staende eines anderen HybridMac. Gelesen wird nur"""
        eins = self.winmac(self.w/'WinMac (alt) é')
        andere = self.w/'Stick/Saves/0000BEEF/current'
        andere.parent.mkdir(parents=True)
        self.stand(self.w/'x').rename(andere)
        (eins/SLOT/'v3').chmod(0o500)
        os.chflags(eins/SLOT/'v3/0', stat.UF_IMMUTABLE)              # im Finder geschuetzt
        self.addCleanup((eins/SLOT/'v3').chmod, 0o700)
        self.addCleanup(os.chflags, eins/SLOT/'v3/0', 0)
        vorher = [self.inhalt(self.w/n) for n in ('WinMac (alt) é', 'Stick')]
        for o in (eins/SLOT/'v3/0', eins/SLOT/'v3', eins/SLOT, eins, *list(eins.parents)[:13], andere, *list(andere.parents)[:3]):
            with self.subTest(o.name):
                self.assertEqual(self.s.uebernehmen(str(o)), 'The save from %s is copied. The next start begins with it.' % einfuhr.datum(1766600000))
                self.assertEqual([self.inhalt(self.w/n) for n in ('WinMac (alt) é', 'Stick')], vorher)
                q, art = self.s.quelle()
                self.assertEqual((art, q, lies(q)), ('original', (self.w/'zustand/Saves/0000BEEF/original').resolve(), 'aus WinMac'))
                self.assertEqual({p.stat().st_mode & 0o777 for p in (q, *q.rglob('*')) if p.is_dir()} | {p.stat().st_flags for p in q.rglob('*')}, {0o700, 0})
                self.assertEqual({(p.stat().st_mode & 0o777, p.stat().st_mtime) for p in q.rglob('*') if p.is_file()}, {(0o600, 1766600000)})
                self.assertEqual([p.name for p in q.parent.iterdir()], ['original'])
                self.assertEqual({p.name for p in q.iterdir()}, {SLOT} if SLOT in o.parts else {SLOT, einfuhr.behaelter('Settings')})      # genau das, worauf jemand zeigt
                shutil.rmtree(q.parent)

    def frueher(self, art=None):
        """Was in earlier/ liegt, das neueste zuerst"""
        return [lies(self.s.frueher/n) for n in self.s.liste() if art in (None, n[15:])]

    def test_nichts_geht_verloren(self):
        """Wer hier schon gespielt hat, macht dort weiter, bis er selbst umschaltet. Und wer den zweiten Stand uebernimmt, kann zum ersten zurueck: Vielleicht war das der
        eigene, vor dem Neueinrichten gesichert"""
        self.gespielt()
        eins, zwei = self.winmac(self.w/'eins', 'eins'), self.winmac(self.w/'zwei', 'zwei')
        self.assertTrue(self.s.uebernehmen(eins).endswith('the next start still continues from your last session.'))
        self.assertEqual((self.s.quelle()[1], lies(self.s.quelle()[0]), self.frueher()), ('session', 'hier gespielt', []))
        self.assertTrue(self.s.uebernehmen(zwei).endswith('your last session. The one you copied before is kept too, you can go back to it at any time.'))
        self.assertEqual((lies(self.s.quelle()[0]), lies(self.s.eigen), self.frueher()), ('hier gespielt', 'zwei', ['eins']))
        self.assertEqual(self.s.zuruecksetzen(), 'Starts from your original save.')
        self.assertEqual((lies(self.s.quelle()[0]), self.frueher(), self.frueher('-import')), ('zwei', ['hier gespielt', 'eins'], ['eins']))
        self.assertTrue(self.s.uebernehmen(zwei).endswith('The next start begins with it.'))             # derselbe noch einmal: nichts muss weichen
        self.assertEqual(len(self.s.liste()), 2)
        self.assertTrue(self.s.uebernehmen(eins).endswith('begins with it. The one you copied before is kept too, you can go back to it at any time.'))
        self.assertEqual((lies(self.s.quelle()[0]), self.frueher()), ('eins', ['zwei', 'hier gespielt', 'eins']))
        self.assertEqual([re.sub(r' \d\d .*', '', x['label']) for x in fenster.spielstaende(Orte.lesen(self.pfade))['earlier']],
                         ['Copied save, replaced on', 'Your progress until', 'Copied save, replaced on'])
        self.s.holen(self.s.liste()[0])
        self.assertEqual((self.s.quelle()[1], lies(self.s.quelle()[0])), ('session', 'zwei'))
        self.assertEqual({p.name for p in self.s.ort.iterdir()}, {'original', 'current', 'earlier'})
        self.assertEqual((lies(eins), lies(zwei)), ('eins', 'zwei'))

    def test_viele_verdraengen_keine_sitzung(self):
        """Zehn Sitzungen bleiben, auch wenn jemand danach zwoelfmal Plaetze dazulegt und zwoelf Staende uebernimmt. Die uebernommenen bleiben alle"""
        for i in range(11):
            self.gespielt('Sitzung %d' % i)
        sitzungen = ['Sitzung %d' % i for i in range(9, -1, -1)]
        self.assertEqual(self.frueher(), sitzungen)
        for i in range(12):
            einer = self.stand(self.w/('dazu %d' % i), 'dazu %d' % i, plaetze=('Slot%04d' % (i+2),))
            self.s.dazu(einer)
            self.assertEqual(self.frueher(''), sitzungen)
        self.assertEqual((len(self.frueher('-add')), len(list(self.s.jetzt.iterdir()))), (staende.MENGE, 14))
        self.assertEqual([sum('Slot' in p.name for p in (self.s.frueher/n).iterdir()) for n in self.s.liste()[:10]], list(range(12, 2, -1)))      # jedes Mal ein Platz weniger
        for i in range(12):
            self.s.uebernehmen(self.winmac(self.w/('neu %d' % i), 'neu %d' % i))
        self.assertEqual((self.frueher(''), self.frueher('-import')), (sitzungen, ['neu %d' % i for i in range(10, -1, -1)]))
        self.assertEqual([lies(self.s.jetzt), lies(self.s.eigen)], ['Sitzung 10', 'neu 11'])

    def test_was_jemand_verlaesst_bleibt(self):
        """"You can go back to it at any time" gilt nicht nur, bis zehn weitere kommen: fuer den eigenen Fortschritt, zwoelf Kapitel, die jemand nacheinander anspielt, und
        den, der selbst neu anfaengt und dann lange weiterspielt"""
        self.gespielt('meiner')
        for i in range(12):
            self.s.uebernehmen(self.winmac(self.w/('Kapitel %d' % i), 'Kapitel %d' % i), gleich=True)
            self.gespielt('in Kapitel %d' % i)
        self.s.zuruecksetzen()
        for i in range(12):
            self.gespielt('danach %d' % i)
        self.assertEqual({art: self.frueher(art) for art in staende.ARTEN}, {
            '': ['danach %d' % i for i in range(10, 0, -1)], '-add': [], '-import': ['Kapitel %d' % i for i in range(10, -1, -1)],
            '-own': ['in Kapitel %d' % i for i in range(11, -1, -1)]+['meiner']})

    def test_hin_und_zurueck(self):
        """Wer nur umschaltet oder nachsieht, was in den frueheren steckt, traegt nichts doppelt ein und verdraengt keine Sitzung. Wer mit einem frueheren weiterspielt,
        findet ihn danach ganz oben, wie jeden Stand vor einer Sitzung. Und wer ihn fuer einen Import verlaesst, dem bleibt auch er"""
        for i in range(11):
            self.gespielt('Sitzung %d' % i)
        sitzungen, fremd = self.frueher(), self.winmac(self.w/'x', 'fremd')
        for i in range(12):
            self.s.uebernehmen(fremd, gleich=True) if i % 2 else self.s.zuruecksetzen()
            self.assertNotEqual(self.s.quelle()[1], 'session')
            self.s.holen(self.s.liste()[0])
        for name in self.s.liste():
            self.s.holen(name)
        self.assertEqual((lies(self.s.jetzt), self.frueher()), ('Sitzung 0', ['Sitzung 10', *sitzungen]))
        self.gespielt('danach')
        self.assertEqual((self.frueher('')[0], self.frueher('-own')), ('Sitzung 0', ['Sitzung 10']))
        self.s.holen(next(n for n in self.s.liste() if lies(self.s.frueher/n) == 'Sitzung 5'))
        self.s.uebernehmen(fremd, gleich=True)
        for i in range(12):
            self.gespielt('zuletzt %d' % i)
        self.assertEqual(self.frueher('-own'), ['Sitzung 5', 'danach', 'Sitzung 10'])

    def test_ein_kaputter_haelt_nichts_auf(self):
        """In einem frueheren Stand liegt etwas, was dort nicht hingehoert: Der Fortschritt von heute wird trotzdem aufgehoben, und umschalten geht auch"""
        self.gespielt('eins')
        self.s.zuruecksetzen()
        (self.s.frueher/self.s.liste()[0]/'x').symlink_to(self.exe)
        self.gespielt('zwei')
        self.gespielt('drei')
        self.s.zuruecksetzen()
        self.assertEqual((self.s.quelle()[1], self.frueher()), ('new', ['drei', 'zwei', 'eins']))

    def test_das_fenster_sieht_dabei_nach(self):
        """Das Fenster fragt nach der Lage, waehrend ein Stand nach earlier/ wandert, und vielleicht liegt da schon der naechste: Dann gilt, was jetzt da ist"""
        jetzt, rglob = self.s.jetzt, Path.rglob
        for danach in ('new', 'session'):
            self.gespielt()

            def wandert(ordner, muster):
                for p in rglob(ordner, muster):
                    if jetzt in p.parent.parents and not (self.w/danach).exists():      # mitten darin
                        jetzt.rename(self.w/danach)
                        if danach == 'session':
                            platz_bauen(jetzt, 'Slot0002')
                    yield p
            with mock.patch.object(Path, 'rglob', wandert):
                self.assertEqual(self.s.quelle()[1], danach)
            self.assertTrue((self.w/danach).exists())

    def test_nach_einem_absturz(self):
        """Der Mac ging beim Spielen aus, und noch vor dem naechsten Start waehlt jemand einen anderen Stand. Damit beginnt der Start dann auch, der Fortschritt von vorher ist
        gerettet, und die App bekommt nur JSON"""
        fremd = self.stand(self.w/'x', 'fremd', plaetze=('Slot0001', 'Slot0007'))
        orte = Orte.lesen(self.pfade)
        for worte, art, text, oben in ((('take', fremd, '--play'), 'original', 'fremd', '-own'), (('take', fremd, '--add'), 'session', 'mittendrin', '-add'),
                                       (('original',), 'new', None, '-own'), (('restore', -1), 'session', 'Sitzung 0', '-own')):
            with self.subTest(worte[0], worte=worte[1:]), mock.patch.object(lauf, 'wegwerfen', lambda orte, ordner: shutil.rmtree(ordner)):
                for i in range(11):
                    self.gespielt('Sitzung %d' % i)
                run = orte.laeufe/'20261224-100000-000001_Hybrid_1'
                self.stand(run/'Spielkopie/prefix/drive_c/users/player/AppData/Local/winmac/data', 'mittendrin')
                (run/'Start.json').write_text(json.dumps(dict(starter=lauf.WIR, wahl=dict(log='off'), command=['x'])))
                zeilen = [json.loads(z) for z in self.tun(*(self.s.liste()[w] if w == -1 else w for w in worte), '--json').splitlines()]
                self.assertEqual((zeilen[0]['text'], zeilen[-1]['kind']), ('Your last session was cut off. Checking what can be saved …', art))
                lauf.nachholen(orte)                                    # das tut der naechste Start zuerst
                hier = self.s.quelle()[0]
                self.assertEqual((self.s.quelle()[1], hier and lies(hier), self.frueher(oben), self.frueher('')[0]), (art, text, ['mittendrin'], 'Sitzung 10'))
                self.assertEqual(bool(hier) and (hier/einfuhr.behaelter('Slot0007')).exists(), worte[0] == 'take')
                for o in (self.s.ort, run):
                    shutil.rmtree(o)

    def test_falsche_zeiten_werden_richtig(self):
        """Der Stand ist schon hier, aber mit der Zeit, zu der ihn jemand geladen hat. Noch einmal uebernommen, stimmt sie"""
        eins = self.winmac(self.w/'eins')
        self.s.uebernehmen(eins)
        for p in self.s.eigen.rglob('*'):
            os.utime(p, (1766700000, 1766700000))
        self.s.uebernehmen(eins)
        self.assertEqual({p.stat().st_mtime for p in self.s.eigen.rglob('*') if p.is_file()}, {1766600000})

    def test_nur_einstellungen(self):
        """Wer hier erst seine Einstellungen gemacht und noch keinen Platz hat, behaelt sie: "Your settings stay." """
        self.gespielt(plaetze=())
        self.assertEqual([p.name for p in self.s.jetzt.iterdir()], [einfuhr.behaelter('Settings')])
        einer = self.stand(self.w/'x', 'fremd')
        shutil.rmtree(einer/einfuhr.behaelter('Settings'))
        self.s.uebernehmen(einer, gleich=True)
        self.assertEqual({p.name.split('~')[0]: lies(self.s.quelle()[0], p.name) for p in self.s.quelle()[0].iterdir()}, dict(Slot0001='fremd', Settings='hier gespielt'))

    def test_gleich_damit_weiterspielen(self):
        """--play: der naechste Start beginnt mit dem neuen, und die eigene Sitzung laesst sich zurueckholen"""
        self.gespielt()
        satz = self.s.uebernehmen(self.winmac(self.w/'eins', 'eins'), gleich=True)
        self.assertTrue(satz.endswith('The next start begins with it. Your own session is not lost, you can go back to it at any time.'), satz)
        self.assertEqual((self.s.quelle()[1], lies(self.s.quelle()[0]), len(self.s.liste())), ('original', 'eins', 1))
        self.s.holen(self.s.liste()[0])
        self.assertEqual((self.s.quelle()[1], lies(self.s.quelle()[0])), ('session', 'hier gespielt'))

    def test_einzelne_plaetze(self):
        """Einstellungen und Profil bringen die meisten Dateien aus dem Netz nicht mit. Dann bleiben die eigenen, ob man damit weiterspielt oder nur Plaetze dazulegt"""
        self.gespielt(plaetze=('Slot0001', 'Slot0015'))
        einer = self.stand(self.w/'x', 'fremd', plaetze=('Slot0001', 'Slot0004'))
        shutil.rmtree(einer/einfuhr.behaelter('Settings'))
        neu = lambda name: lies(self.s.quelle()[0], einfuhr.behaelter(name))
        self.assertEqual([len(self.s.freie(x)) for x in self.s.andere(einer)], [1])
        self.assertEqual(self.s.dazu(einer), 'Added to your save: “Ein Platz”. One slot was left out, because you already use it.')
        self.assertEqual({n: neu(n) for n in ('Slot0001', 'Slot0015', 'Slot0004', 'Settings')}, dict(Slot0001='hier gespielt', Slot0015='hier gespielt', Slot0004='fremd', Settings='hier gespielt'))
        self.assertEqual((self.s.quelle()[1], [p.name for p in (self.s.frueher/self.s.liste()[0]).iterdir() if 'Slot0004' in p.name]), ('session', []))
        with self.assertRaisesRegex(ValueError, 'already has every one of these slots'):
            self.s.dazu(einer)
        self.assertEqual(len(self.s.liste()), 1)
        self.s.uebernehmen(einer, gleich=True)
        self.assertEqual({p.name.split('~')[0]: lies(self.s.quelle()[0], p.name) for p in self.s.quelle()[0].iterdir()}, dict(Slot0001='fremd', Slot0004='fremd', Settings='hier gespielt'))
        self.assertEqual(self.s.dazu(self.stand(self.w/'y', 'noch einer', plaetze=('Slot0007',))), 'Added to your save: “Ein Platz”.')      # ohne Sitzung: zum uebernommenen
        self.assertEqual((self.s.quelle()[1], neu('Slot0007'), neu('Slot0001'), neu('Settings')), ('session', 'noch einer', 'fremd', 'hier gespielt'))
        shutil.rmtree(self.s.ort)
        with self.assertRaisesRegex(ValueError, 'no save here yet'):
            self.s.dazu(einer)

    def test_was_keiner_ist(self):
        """Ein leerer Ordner, der Stand eines anderen Spiels, eine Datei, ein Verweis darin: ein Satz, und nichts bleibt liegen"""
        (self.w/'leer').mkdir()
        fremd, gut = self.winmac(self.w/'fremd', titel='0000CAFE'), self.winmac(self.w/'gut')
        for o, satz in ((self.w/'leer', 'There is no save of this game in it'), (self.w/'fremd', 'belongs to another game'), (fremd, 'belongs to another game'),
                        (self.exe, 'This is not a save'), (self.w/'gibt es nicht', 'nothing at this place any more')):
            with self.assertRaisesRegex(ValueError, satz):
                self.s.uebernehmen(o)
        with self.assertRaisesRegex(ValueError, 'No save was found in the usual places. Desktop, Documents and Downloads are not among them'):
            self.s.uebernehmen()
        (gut/SLOT/'v3/1').unlink()
        (gut/SLOT/'v3/1').symlink_to(self.exe)
        with self.assertRaisesRegex(ValueError, 'There is a link in the folder'):
            self.s.uebernehmen(gut)
        self.assertEqual(([p.name for p in (self.w/'zustand').rglob('*') if p.is_file()], self.s.quelle()), (['pfade.json'], (None, 'new')))

    def test_mittendrin_kaputt(self):
        """Faellt die Quelle beim Kopieren aus, bleibt alles, wie es war, und nichts Halbes liegt herum"""
        self.gespielt()
        eins = self.winmac(self.w/'eins', 'eins')
        vorher = self.inhalt(self.s.ort)
        with mock.patch.object(einfuhr, '_legen', side_effect=OSError(28, 'voll')), self.assertRaises(OSError):
            self.s.uebernehmen(eins, gleich=True)
        self.assertEqual({p: x[0] for p, x in self.inhalt(self.s.ort).items()}, {p: x[0] for p, x in vorher.items()})

    def test_beim_loeschen_geht_der_mac_aus(self):
        """Der elfte muss gehen, oder ein Stand, der schon in den frueheren liegt: Jeder ist danach noch ganz da oder ganz weg. Mit einem halben finge der naechste Start an"""
        def halb(ordner, **_):
            datei = next((p for p in Path(ordner).rglob('*') if p.is_file()), None)
            if datei:
                datei.unlink()
                raise KeyboardInterrupt
        for i in range(11):
            self.gespielt('Sitzung %d' % i)
        ganz = sorted(p.relative_to(self.s.jetzt) for p in self.s.jetzt.rglob('*'))
        for tun in (lambda: self.s.aufheben(self.w/'profil', 'x'), self.s.zuruecksetzen):
            self.s.holen(self.s.liste()[0])
            with mock.patch.object(staende.shutil, 'rmtree', halb), self.assertRaises(KeyboardInterrupt):
                tun()
            for o in (self.s.jetzt, *(self.s.frueher/n for n in self.s.liste())):
                self.assertIn(sorted(p.relative_to(o) for p in o.rglob('*')), ([], ganz))

    def test_was_das_fenster_anbietet(self):
        """Den neuesten Stand eines anderen Ports im Benutzerordner oder des Originals neben uns, solange niemand einen uebernommen hat. In Downloads sieht dafuer
        niemand nach, sonst fragte macOS mitten im Spielen um Erlaubnis"""
        heim = self.w/'heim'

        def bietet():
            z = fenster.spielstaende(Orte.lesen(self.pfade))
            return z['kind'], z['offer'] and (z['offer']['port'], Path(z['offer']['path']))
        self.winmac(heim/'Downloads/WinMac')
        self.winmac(self.w/'woanders')
        (heim/'WinMac-Verweis').symlink_to(self.w/'woanders')
        self.winmac(heim/'WinMac-fremd', titel='0000CAFE')
        self.assertEqual(bietet(), ('new', None))
        alt = self.winmac(heim/'WinMac', 'alt')
        self.assertEqual(bietet(), ('new', ('WinMac', alt)))
        neu = self.winmac(heim/'winmac-main', 'neu', wann=1766600100)
        self.assertEqual(bietet(), ('new', ('WinMac', neu)))
        darunter = self.winmac(heim/'Applications/AnderesMac', 'darunter', wann=1766600200)
        self.assertEqual(bietet(), ('new', ('AnderesMac', darunter)))
        daneben = self.stand(self.w/'zustand/original/data', 'daneben', wann=1766600300)
        self.assertEqual(bietet(), ('new', ('WinMac', daneben)))
        z = json.loads(self.tun('take', '--json'))
        self.assertEqual((z['kind'], z['offer'], z['text'], z['note']), ('original', None, 'Starts from your original save.', 'The save from %s is copied. The next start begins with it.' % einfuhr.datum(1766600300)))
        self.assertEqual(lies(self.s.quelle()[0]), 'daneben')
        shutil.rmtree(self.s.ort)
        self.pfade.write_text(json.dumps(dict(json.loads(self.pfade.read_text()), spielstand=str(alt))))
        self.assertEqual(bietet(), ('original', None))                 # wer seinen selbst in pfade.json eingetragen hat, hat schon einen

    def test_im_terminal(self):
        self.gespielt()
        o = self.winmac(self.w/'heim/WinMac', plaetze=('Slot0001', 'Slot0002'))
        self.assertIn('  WinMac, saved %s, 2 slots: Ein Platz, Ein Platz\n    %s\n' % (einfuhr.datum(1766600000), o), self.tun('list'))
        z = json.loads(self.tun('list', '--json'))['found']
        platz = dict(name='Ein Platz', label=einfuhr.datum(1766600000))
        self.assertEqual(z, [dict(path=str(o), port='WinMac', place='~/WinMac', label=einfuhr.datum(1766600000), slots=[platz, platz], free=1, settings=True, damaged=0)])
        self.assertEqual(json.loads(self.tun('list', o/SLOT, '--json'))['found'][0]['slots'], [platz])
        self.assertIn('To begin with the copied one:  ./Start.command saves original', self.tun('take', o))
        self.assertIn('Added to your save: “Ein Platz”.', self.tun('take', o, '--add'))
        self.assertNotIn('To begin', self.tun('take', o, '--play'))
        self.assertEqual(self.s.quelle()[1], 'original')
        self.assertRegex(self.tun('list'), r'\n  \d{8}-\d{6}-own      Your progress until \d\d .*\n  \d{8}-\d{6}-add      Before slots were added on \d\d ')
        self.assertIn('Continues from your last session.', self.tun('restore', self.s.liste()[1]))
        o.rename(self.w/'boese \x1b[2J')
        self.assertIn('boese ?[2J, saved', self.tun('list', self.w/'boese \x1b[2J'))

    def test_auch_fuer_das_original(self):
        """Das unveraenderte WinMac neben uns beginnt mit demselben Stand"""
        self.s.uebernehmen(self.winmac(self.w/'WinMac'))
        quelle, ziel = original.spielstand(Orte.lesen(self.pfade))
        self.assertEqual((quelle, ziel), (self.s.eigen.resolve(), self.w/'zustand/original/data'/self.s.ziel))


if __name__ == '__main__':
    unittest.main(verbosity=1)
