# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Fenster, die von selbst aufgehen: was darin steht, fuer welchen Chip, wann und wie oft. Ohne Netz und ohne die App.
   /usr/bin/python3 -I -B test_popups.py"""
import contextlib
import datetime as dt
import io
import itertools
import json
import os
import re
import shutil
import subprocess as sp
import sys
import tempfile
import unittest
import urllib.parse
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent), str(HIER.parents[1]/'update')]
import starter                                              # noqa: E402
import test_optionen as to                                  # noqa: E402
import test_protokoll as tp                                 # noqa: E402
import test_update as tu                                    # noqa: E402
from bausteine import redstone_legen                        # noqa: E402
import update                                               # noqa: E402
from kern import benchmark, bericht, bildformat, karte_voll, lauf, optionen as o, orte, popups, profile, protokoll, umstieg, wache, werkstatt      # noqa: E402
from kern.lage import Lage                                  # noqa: E402
from kern.orte import Orte                                  # noqa: E402

REPO = HIER.parents[2]
CHIPS = {'Apple M1': 1007, 'Apple M2 Ultra': 1008, 'Apple M3 Pro': 1009, 'Apple M4': 1009, 'Apple M4 Max': 1009, 'Apple M5': 1010, 'Apple M5 Pro': 1010}
NEU, FREMD = {'Apple M6 Max': 1011, 'Apple M10': None}, {'Apple Z9': None, 'Apple processor': None, None: None}      # neuer als alles hier, und gar nicht zu erkennen


def mac(chip, familie=None, ordner='/nirgends', da=True):
    return Lage(Orte(dict(hybrid=dict(wine='/w')) if da else {}, Path(ordner)), dict(geraet=dict(chip=chip, familie=familie), optionen={}))


def neues(*eintraege, titel=()):
    return dict(subjects=list(titel), updates=update.aenderungen(json.dumps(dict(v=1, updates=eintraege))))


def nur(kennung, text, *chips, fuer=(), why='Darum.'):
    return dict(id=kennung, changes=[dict(text=text, chips=list(chips) or 'all')], recommended=dict(chips=fuer, why=why) if fuer else None)


class Rat(unittest.TestCase):
    """Was jemand vor dem Knopf erfaehrt: was sich geaendert hat, und ob es seinen Chip angeht"""
    def fenster(self, chip, neu, familie=None):
        [z] = popups.alle(mac(chip, {**CHIPS, **NEU, **FREMD}.get(chip, familie)), dict(o.STANDARD, m5_shaders='on'), neu)
        self.assertEqual((z['id'], z['title'], z['wait'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']]),
                         ('update', 'There is an update', 0, [('now', 'Update now', True, 'update'), ('later', 'Later', False, '')]))
        return z['points'], z['advice'] and (z['advice']['level'], z['advice']['text'])

    def test_fuer_alle(self):
        for chip in (*CHIPS, *NEU, *FREMD):
            name = chip[6:] if re.match(r'Apple M\d', chip or '') else 'Mac'
            self.assertEqual(self.fenster(chip, neues(nur('2027-01-01', 'A', fuer='all'))), (['A'], ('yes', 'Recommended for your %s. Darum.' % name)))
            self.assertEqual(self.fenster(chip, neues(nur('2027-01-01', 'A', fuer='all', why=''))), (['A'], ('yes', 'Recommended for your %s.' % name)))

    def test_nur_fuer_manche(self):
        """M3 und M4 haben dieselbe Familie, und M1 ist nicht M10. Von einem Chip, den es beim Schreiben noch nicht gab, behauptet das Fenster nichts"""
        for chip in (*CHIPS, *NEU, *FREMD):
            for chips in (['M1'], ['M3'], ['M3', 'M4'], ['M5'], ['M1', 'M2', 'M3', 'M4', 'M5']):
                generation = (re.match(r'Apple (M\d+)', chip or '') or ['', ''])[1]
                ja, ohne = (self.fenster(chip, neues(nur('2027-01-01', 'A', *chips, fuer=f))) for f in (chips, ()))
                name = str(chip)[6:]
                nein = ('no', 'Nothing in it is for your %s. You can skip it.' % name) if chip in CHIPS else None
                self.assertEqual((ja, ohne), ((['A'], ('yes', 'Recommended for your %s. Darum.' % name)), (['A'], None)) if generation in chips else
                                 ((['A'], nein), (['A'], nein)), (chip, chips))

    def test_eigenes_zuerst(self):
        neu = neues(dict(id='2027-01-02', changes=[dict(text=t, chips=c) for t, c in (('alle 2', 'all'), ('M1', ['M1']), ('M4', ['M3', 'M4']))]),
                    dict(id='2027-01-01', changes=[dict(text=t, chips=c) for t, c in (('M5', ['M5']), ('alle 1', 'all'), ('M4 davor', ['M4']), ('alle 2', 'all'))],
                         recommended=dict(chips=['M4', 'M5'], why='Alt.')))
        self.assertEqual(self.fenster('Apple M4 Max', neu), (['M4', 'M4 davor', 'alle 2', 'alle 1', 'M1', 'M5'], ('yes', 'Recommended for your M4 Max. Alt.')))
        self.assertEqual(self.fenster('Apple M3 Pro', neu), (['M4', 'alle 2', 'alle 1', 'M1', 'M5', 'M4 davor'], None))            # etwas ist dabei, empfohlen ist es nicht
        self.assertEqual(self.fenster(None, neu), (['alle 2', 'alle 1', 'M1', 'M4', 'M5', 'M4 davor'], None))
        self.assertEqual(self.fenster('Apple M5', neues(nur('2027-01-02', 'B', fuer=['M5'], why='Neu.'), nur('2027-01-01', 'A', fuer='all', why='Alt.')))[1][1],
                         'Recommended for your M5. Neu.')

    def test_ohne_liste(self):
        """Die Titel der Commits, wie im Reiter This Mac, und kein Rat: Fuer welchen Chip sie sind, steht nirgends"""
        for chip in ('Apple M4', 'Apple M1', None):
            self.assertEqual(self.fenster(chip, neues(titel=['Zwei', 'Eins'])), (['Zwei', 'Eins'], None))
            self.assertEqual(self.fenster(chip, neues()), ([], None))

    def test_passt_ohne_rollen(self):
        zeilen = lambda punkte: sum(-(-len(p)//popups.BREIT) for p in punkte)
        kurz, lang = ['Punkt %d' % i for i in range(50)], ['%02d ' % i+'x'*197 for i in range(50)]
        for viele in (kurz, lang, kurz[:3]+lang, lang[:1]+kurz):
            punkte = self.fenster('Apple M4', neues(titel=viele))[0]
            self.assertTrue(zeilen(punkte) <= popups.ZEILEN and punkte[:-1] == viele[:len(punkte)-1], punkte)
            self.assertEqual(punkte[-1], 'and %d more' % (len(viele)-len(punkte)+1))
        for genau in (kurz[:popups.ZEILEN], lang[:popups.ZEILEN//3], []):
            self.assertEqual(self.fenster('Apple M4', neues(titel=genau))[0], genau)
        self.assertEqual(self.fenster('Apple M4', neues(titel=['A', '', 'A']))[0], ['A'])

    def test_was_nur_andere_angeht_fehlt_zuerst(self):
        eintrag = lambda n: dict(id='2027-01-01', changes=[*[dict(text='Alle %d.' % i, chips='all') for i in range(n)], dict(text='Nur M5.', chips=['M5']), dict(text='Nur M4.', chips=['M4'])], recommended=None)
        self.assertEqual(self.fenster('Apple M4', neues(eintrag(6)))[0], ['Nur M4.', *['Alle %d.' % i for i in range(6)], 'Nur M5.'])
        self.assertEqual(self.fenster('Apple M4', neues(eintrag(7)))[0], ['Nur M4.', *['Alle %d.' % i for i in range(7)]])
        self.assertEqual(self.fenster('Apple M4', neues(eintrag(9)))[0], ['Nur M4.', *['Alle %d.' % i for i in range(6)], 'and 3 more'])

    def test_unsere_liste(self):
        """tools/update/changes.json selbst: So steht es in DEVELOPING.md, und jedes Update passt ganz ins Fenster, auf jedem Chip"""
        daten = json.loads((REPO/update.NEUES).read_text(encoding='utf-8'))
        self.assertEqual(set(daten), {'v', 'updates'})
        for x in daten['updates']:
            felder = {'id', 'changes', 'recommended', *['before']*(x is not daten['updates'][-1])} | {'withdrawn'} & set(x)       # nur vor der ersten gab es keine
            self.assertEqual((set(x), [set(c) for c in x['changes']], set(x['recommended'])), (felder, [{'text', 'chips'}]*len(x['changes']), {'chips', 'why'}))
            self.assertRegex(x['id'], r'^\d{4}-\d\d-\d\d(-([2-9]|[1-9]\d+))?$')
            for chips in [c['chips'] for c in x['changes']]+[x['recommended']['chips']]:
                self.assertTrue(chips == 'all' or set(chips) <= {'M1', 'M2', 'M3', 'M4', 'M5'}, chips)
            for text in [c['text'] for c in x['changes']]+[x['recommended']['why']]:
                self.assertTrue(text == update.fremd(text) and len(text) < 140 and text[-1] == '.', text)
            for chip in (*CHIPS, *NEU, *FREMD):         # alles, und reicht der Platz nicht, alles, was diesen Mac angeht
                m = (re.match(r'Apple (M\d+)', chip or '') or ['', ''])[1]
                da, alle = self.fenster(chip, neues(x))[0], [c['text'] for c in x['changes']]
                self.assertEqual(sorted(da), sorted(alle if len(alle) <= popups.ZEILEN else [c['text'] for c in x['changes'] if c['chips'] == 'all' or m in c['chips']]), 'es passt nicht alles hinein')
        self.assertEqual([x['id'] for x in daten['updates']], [x['id'] for x in sorted(daten['updates'], key=lambda x: update.aenderungen(json.dumps(dict(v=1, updates=[x])))[0]['id'], reverse=True)])
        self.assertEqual(len({x['id'] for x in daten['updates']}), len(daten['updates']))


def zustand(lage, *worte):
    """Was die App auf  starter.py state --json WORTE  bekommt"""
    with mock.patch.object(starter.Lage, 'lesen', return_value=lage), contextlib.redirect_stdout(io.StringIO()) as aus:
        assert starter.main(['state', '--json', *worte]) == 0
    [zeile] = aus.getvalue().splitlines()
    return json.loads(zeile)


class M5Shader(unittest.TestCase):
    """Der eine Hinweis auf M3 und M4, dass es dort etwas zum Ausprobieren gibt"""
    JA, NEIN = ('--popup', 'm5_shaders', '--button', 'on'), ('--popup', 'm5_shaders', '--button', 'no')

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.d = Path(d.name).resolve()
        p = mock.patch.object(update, 'wartet', return_value=None)
        self.wartet = p.start()
        self.addCleanup(p.stop)
        self.lage = mac('Apple M4 Max', 1009, self.d)

    def ids(self, *worte, lage=None):
        return [z['id'] for z in zustand(lage or self.lage, *worte)['popups']]

    def auswahl(self):
        return json.loads((self.d/'auswahl.json').read_text())

    def test_nur_auf_m3_und_m4(self):
        for chip, familie in {**CHIPS, **NEU, **FREMD, 'Apple M3': 1009, 'Apple M3 Ultra': 1009, 'Apple M4 Pro': 1009}.items():
            da = popups.alle(mac(chip, familie, self.d), o.STANDARD, None)
            self.assertEqual([z['title'] for z in da], ['HybridMac may run faster on your %s' % chip[6:]] if familie == 1009 else [], chip)
        [z] = popups.alle(self.lage, o.STANDARD, None)
        self.assertEqual((z['id'], z['wait'], z['advice'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']]),
                         ('m5_shaders', 3, dict(level='yes', text='Recommended for your M4 Max.'), [('on', 'Turn it on', True, 'shaders'), ('no', 'Not now', False, '')]))
        self.assertEqual((len(z['points']), popups.knapp(z['points'])), (4, z['points']))           # passt ohne Rollen
        self.assertRegex(z['text']+' '.join(z['points']), 'M3/M4 Experimental Shader Speedup.*I recommend it for M3 and M4.*for up to an hour at a time.*as some do without it.*Medium.*screenshot.*restart the Mac.*turns itself off.*6 GB')

    def test_nicht_jetzt(self):
        """Eine Antwort genuegt fuer immer, und sie stellt nichts ein"""
        self.assertEqual((self.ids(), self.ids(), [p.name for p in self.d.iterdir()]), (['m5_shaders'],)*2+([],))        # nur ansehen schreibt nichts
        self.assertEqual((self.ids(*self.NEIN), self.ids(), sorted(p.name for p in self.d.iterdir())), ([], [], ['fenster-heute', 'm5-gefragt']))

    def test_einschalten(self):
        """Der Knopf stellt die Option und das Log dazu ein, sonst nichts. Schaltet die Wache sie nach einem Haenger aus, wirbt niemand noch einmal dafuer"""
        vorher = dict(o.STANDARD, console='s', traffic=1.0, hud='bridge', controller='keyboard')
        (self.d/'auswahl.json').write_text(json.dumps(vorher))
        z = zustand(self.lage, *self.JA)
        soll = dict(vorher, m5_shaders='on', log='on', log_level='medium')
        self.assertEqual((z['popups'], z['wish'], self.auswahl()), ([], soll, soll))
        self.assertEqual(profile.profil_von(soll), profile.profil_von(vorher))
        run = self.d/'run'
        run.mkdir()
        (run/'env.json').write_text('{"WINMAC_METAL_BOUNDS": "0"}')
        self.assertIn('off again', wache.zurueck(self.lage.orte, run))
        self.assertEqual((self.auswahl()['m5_shaders'], self.ids()), ('off', []))

    def test_wer_sie_schon_kennt(self):
        """Wer sie selbst eingeschaltet hat, im Fenster oder im Terminal, wird nicht mehr gefragt, auch nicht nach dem Ausschalten"""
        self.assertEqual(self.ids('--choice', '{"hud": "off"}', '--save'), ['m5_shaders'])
        self.assertEqual(self.ids('--choice', '{"m5_shaders": "on"}'), [])
        self.assertEqual(self.ids(), ['m5_shaders'])                                       # das war nur zum Ansehen
        for wert in ('on', 'off'):
            self.assertEqual(self.ids('--choice', '{"m5_shaders": "%s"}' % wert, '--save'), [])
        (self.d/'m5-gefragt').unlink()
        starter.auswahl_merken(self.lage, dict(o.STANDARD, m5_shaders='on'))               # so merkt es sich auch ein Start aus dem Terminal
        starter.auswahl_merken(self.lage, o.STANDARD)
        self.assertEqual(self.ids(), [])

    def test_nur_in_ruhe(self):
        self.assertEqual(self.ids(lage=mac('Apple M4 Max', 1009, self.d, da=False)), [])          # Setup ist nicht fertig
        with lauf.allein(self.lage.orte):
            self.assertEqual(self.ids(), [])
        with mock.patch.object(wache, 'gesperrt', return_value='The graphics chip hung.'):
            self.assertEqual(self.ids(), [])
        self.assertEqual((popups.alle(self.lage, dict(o.STANDARD, version='original'), None), self.ids()), ([], ['m5_shaders']))       # das Original hat sie nicht

    def test_zuerst_dieser(self):
        """Kommt ein Update dazu, waehrend jemand liest, bleibt das Fenster dasselbe"""
        self.wartet.return_value = neues(titel=['Neu'])
        self.assertEqual((self.ids(), self.ids(*self.NEIN)), (['m5_shaders', 'update'], ['update']))

    def test_benchmark_und_profile_bleiben(self):
        """Der Benchmark hat seine eigenen Einstellungen, und kein Profil schaltet die Option oder das Log ein"""
        an = dict(o.STANDARD, **popups.STELLT_EIN['m5_shaders', 'on'])
        for art in benchmark.ART:
            aus, mit = benchmark.wunsch(art, o.STANDARD), benchmark.wunsch(art, an)
            self.assertEqual({n for n in aus if aus[n] != mit[n]}, {'m5_shaders'})
        for p in profile.PROFILE.values():
            self.assertFalse(set(p['settings']) & {'m5_shaders', 'log', 'log_level'})


class Redstone(unittest.TestCase):
    """Der eine Hinweis beim ersten Start: AMD Redstone gibt es jetzt, und derselbe Knopf wie unter der Option holt es"""
    JA, NEIN = ('--popup', 'redstone', '--button', 'get'), ('--popup', 'redstone', '--button', 'no')

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.d = Path(d.name).resolve()
        (self.d/'nur-lokal').mkdir()
        (self.d/'nur-lokal/titel.toml').touch()                      # ohne Angaben zum Spiel geht beides nicht
        for p in (mock.patch.object(update, 'wartet', return_value=None), mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd'})):
            p.start()
            self.addCleanup(p.stop)
        self.lage = mac('Apple M5 Pro', 1010, self.d)

    def ids(self, *worte, lage=None):
        return [z['id'] for z in zustand(lage or self.lage, *worte)['popups']]

    def dateien(self):
        return sorted(p.name for p in self.d.iterdir() if p.name not in ('nur-lokal', 'fenster-heute'))

    def test_auf_jedem_chip(self):
        """Ueberall als Erstes. Ab dem M5 mit unserem Rat, auf M1 und M2 mit dem, was es dort mehr kostet, und was wir nicht kennen, dem raten wir nichts. Auf M3 und M4 ist FSR 4
        empfohlen, und derselbe Klick holt es: Dann ist das der Rat, und was Redstone kostet, steht als Punkt da"""
        for chip, familie in {**CHIPS, **NEU, **FREMD}.items():
            z, *mehr = popups.alle(mac(chip, familie, self.d), o.STANDARD, None)
            self.assertEqual((z['id'], z['wait'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']], [x['id'] for x in mehr]),
                             ('redstone', 0, [('get', 'Get FSR 4 and Redstone', True, 'amd'), ('no', 'Not now', False, '')], ['m5_shaders']*(familie == 1009)), chip)
            rat = z['advice'] and (z['advice']['level'], z['advice']['text'])
            if (familie or 0) >= 1010:
                self.assertEqual(rat, ('yes', 'Recommended for your %s.' % chip[6:]))
            elif familie:
                self.assertEqual(rat[0] if familie < 1009 else rat, 'no' if familie < 1009 else ('yes', 'I recommend FSR 4 for your %s: it makes a sharp large picture out of a small one.' % chip[6:]))
                self.assertRegex(rat[1] if familie < 1009 else ''.join(p[14:] for p in z['points'] if p.startswith('AMD Redstone: ')), r'^Made for the M5\. Fastest here is frame generation off, then MetalFX\. .*\d ms longer than MetalFX \(estimated\)\.$')
            else:
                self.assertIsNone(rat, chip)
            self.assertEqual(popups.knapp(z['points']), z['points'])                  # passt ohne Rollen
        with mock.patch.object(Lage, '_fsr4', return_value=('', False)):              # wer FSR 4 schon hat, liest davon nichts
            [z] = popups.alle(self.lage, o.STANDARD, None)
        self.assertEqual((z['buttons'][0]['title'], 'FSR 4' in json.dumps(z)), ('Get AMD Redstone', False))
        with mock.patch.object(Lage, '_fsr4', return_value=('', False)):
            z = popups.alle(mac('Apple M4', 1009, self.d), o.STANDARD, None)[0]
        self.assertEqual((z['advice']['level'], 'FSR 4' in json.dumps(z), popups.knapp(z['points'])), ('no', False, z['points']))

    def test_was_danach_geschieht(self):
        """Ab dem M5 geht es an, sobald es da ist, wenn niemand selbst gewaehlt hat (kern/umstieg.py). Das und nur das sagt der Hinweis"""
        def sagt(lage, **mehr):
            return [p for p in popups.alle(lage, dict(o.STANDARD, m5_shaders='on', **mehr), None)[0]['points'] if p.startswith('When it is ready')]
        an, waehlen = ['When it is ready, HybridMac uses it from the next start on.'], ['When it is ready, choose it on the tab Picture under Frame generation.']
        self.assertEqual((sagt(self.lage), sagt(self.lage, frame_generation='on'), sagt(self.lage, hdr='on'), sagt(mac('Apple M4 Max', 1009, self.d))), (an, waehlen, an, waehlen))
        for form, satz in (('16x9', 'So far it was only played at 1080p, rendered at 1280 × 720.'), ('16x10', 'In 16:10 it ran for five minutes in a test drive so far.'),
                           ('21x9', 'So far it was only played in 16:9, at 1080p, rendered at 1280 × 720.')):
            z = popups.alle(self.lage, dict(o.STANDARD, m5_shaders='on', aspect=form), None)[0]
            self.assertEqual(([p for p in z['points'] if p.startswith('It works')], popups.knapp(z['points'])), (['It works with every output size. %s F10 switches it in the game.' % satz], z['points']))
        umstieg.redstone_merker(self.lage.orte).touch()
        self.assertEqual(sagt(self.lage), waehlen)

    def test_einmal(self):
        """Ansehen schreibt nichts. Eine Antwort genuegt fuer immer, und sie stellt nichts ein"""
        for antwort in (self.NEIN, self.JA):
            self.assertEqual((self.ids(), self.ids(), self.dateien()), (['redstone'],)*2+([],))
            self.assertEqual((self.ids(*antwort), self.ids(), self.dateien()), ([], [], ['redstone-gezeigt']))
            (self.d/'redstone-gezeigt').unlink()

    def test_das_fenster_von_vorher(self):
        """Gleich nach dem Update ist es noch offen. Es kennt den Knopf nicht, also bekommt es den Hinweis nicht, und er wartet auf das neue"""
        for alt in ({}, {popups.KNOEPFE: ''}, {popups.KNOEPFE: 'etwas'}):
            with mock.patch.dict(os.environ, alt):
                if not alt:
                    del os.environ[popups.KNOEPFE]
                self.assertEqual((self.ids(), self.dateien()), ([], []))
        self.assertEqual(self.ids(), ['redstone'])
        app = ''.join(p.read_text(encoding='utf-8') for p in (HIER.parent/'app').glob('*.swift'))
        self.assertEqual((app.count('"%s": "amd share use aspect frames ride crash"' % popups.KNOEPFE), app.count('if button.go == "amd" { getAMD() }')), (1, 1))

    def test_wer_es_nicht_braucht(self):
        self.assertEqual(self.ids(lage=mac('Apple M5 Pro', 1010, self.d, da=False)), [])          # Setup ist nicht fertig
        self.assertEqual(popups.alle(self.lage, dict(o.STANDARD, version='original'), None), [])
        self.assertEqual(self.ids('--choice', '{"frame_generation": "redstone"}', '--save'), ['redstone-instead-missing'])  # wer es selbst waehlt, kennt es, hat es aber noch nicht
        self.assertEqual(self.ids('--choice', '{"frame_generation": "off"}', '--save'), [])
        (self.d/'redstone-gezeigt').unlink()
        self.assertEqual(self.ids(), ['redstone'])
        redstone_legen(self.d)
        self.assertEqual(self.ids(lage=mac('Apple M5 Pro', 1010, self.d)), [])                    # es ist schon da


class StattRedstone(unittest.TestCase):
    """Wer AMD Redstone gewaehlt hat und stattdessen Apple MetalFX bekommt oder gar keine Zwischenbilder, erfaehrt es: je Ursache ein Mal, mit dem Knopf, der es behebt, wenn es einen gibt"""
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.d = Path(d.name).resolve()
        redstone_legen(self.d)
        for teil in ('fsr4/src', 'fsr4/build'):
            (self.d/'nur-lokal'/teil).mkdir(parents=True)
        (self.d/'nur-lokal/titel.toml').touch()
        self.fsr4 = '', False
        for p in (mock.patch.object(update, 'wartet', return_value=None), mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd use'}), mock.patch.object(Lage, '_fsr4', lambda lage: self.fsr4), mock.patch.object(popups, 'JE_TAG', 99)):
            p.start()
            self.addCleanup(p.stop)

    def mac(self, chip='Apple M5 Pro'):
        lage = mac(chip, CHIPS[chip], self.d)
        lage.merker.update(bildformate={'16x10', '21x9'}, **{n: '' for n in ('ohne_redstone', 'zwischenbilder', 'groessen', 'fsr4_nur_1080')})
        return lage

    def wahl(self, **mehr):
        w = dict(o.STANDARD, m5_shaders='on', frame_generation='redstone', **mehr)
        (self.d/'auswahl.json').write_text(json.dumps(w))
        return w

    def marke(self, **mehr):
        p = self.d/'nur-lokal/redstone/redstone.json'
        p.write_text(json.dumps(dict(json.loads(p.read_text()), **mehr)))

    def plan(self, *groessen):
        (self.d/'nur-lokal/redstone/plan.json').write_text(json.dumps(dict(displays={g: {} for g in groessen})))

    def zeigt(self, lage=None, **mehr):
        """(Kennung, Titel, Text, Punkte, Knoepfe) des einen Fensters, None = keines"""
        self.wahl(**mehr)
        z = zustand(lage or self.mac())
        self.assertLessEqual(len(z['popups']), 1)
        for f in z['popups']:
            self.assertEqual((z['wish']['frame_generation'], f['advice'], f['wait'], popups.knapp(f['points'])), ('redstone', None, 0, f['points']))
            self.assertNotRegex(' '.join([f['title'], f['text'], *f['points']]), r"(?i)\b(we|us|our|ours|let's)\b")
            return f['id'], f['title'], f['text'], f['points'], [(b['id'], b['title'], b['main'], b['go']) for b in f['buttons']]

    def klick(self, kennung, knopf):
        vorher = (self.d/'auswahl.json').read_text()
        z = zustand(self.mac(), '--popup', kennung, '--button', knopf)
        self.assertEqual((self.d/'auswahl.json').read_text(), vorher)           # umgestellt wird nichts
        return [x['id'] for x in z['popups']]

    def test_wer_es_nicht_braucht(self):
        self.assertIsNone(self.zeigt())                                          # es geht
        self.assertIsNone(self.zeigt(aspect='16x10'))
        for mehr in (dict(fsr4='off'), dict(output='1440p', inner='game')):      # das hat jemand selbst so eingestellt, und der Grund steht daneben
            self.assertIsNone(self.zeigt(**mehr), mehr)
        self.marke(made_by='x')
        self.assertEqual(popups.alle(self.mac(), dict(self.wahl(), version='original'), None), [])
        with mock.patch.dict(os.environ, {popups.KNOEPFE: ''}):                  # ein Fenster von frueher kennt den Knopf nicht: Es wartet auf das neue
            self.assertIsNone(self.zeigt())
        popups.redstone_gezeigt(self.mac().orte).touch()
        (self.d/'auswahl.json').write_text(json.dumps(dict(o.STANDARD, frame_generation='on')))
        self.assertEqual(zustand(self.mac())['popups'], [])

    def test_alte_dateien(self):
        """Aus der Zeit vor den neuen Groessen: Setup macht sie ohne Download neu, und der Knopf sagt das"""
        self.marke(made_by='x')
        kennung, titel, text, punkte, knoepfe = self.zeigt()
        self.assertRegex(kennung, r'^redstone-instead-old-[0-9a-f]{12}$')
        self.assertEqual((titel, text), ('Apple MetalFX stands in for AMD Redstone', 'You chose AMD Redstone for the pictures in between. It does not work on this Mac right now, so Apple MetalFX makes them.'))
        self.assertEqual(punkte, ['The Redstone files on this Mac belong to another version. Run Setup once, it makes them anew without a download.',
                                  'Your choice is kept. As soon as AMD Redstone works, HybridMac uses it again.', 'Setup asks first if it has to download anything.'])
        self.assertEqual(knoepfe, [('get', 'Make them again', True, 'amd'), ('no', 'Not now', False, '')])
        # Bei 4K aus mehr als 1280 x 720 macht auch Apple keine
        _, titel, text, _, _ = self.zeigt(output='4k', inner='1472x828')
        self.assertEqual((titel, text), ('AMD Redstone does not work on this Mac now', 'You chose AMD Redstone for the pictures in between. It does not work on this Mac right now, so there are none.'))
        for knopf in ('no', 'get'):
            self.assertEqual((self.klick(kennung, knopf), self.zeigt(), (self.d/'redstone-gezeigt').exists()), ([], None, True))
            (self.d/'redstone-statt-gesagt').unlink()

    def test_eine_groesse_fehlt(self):
        """Dagegen hilft hier kein Knopf. Also nur "OK", und in einer Groesse, die geht, kommt nichts"""
        self.plan('1920x1080', '2560x1440', '3840x2160')
        self.assertIsNone(self.zeigt())
        kennung, titel, text, punkte, knoepfe = self.zeigt(aspect='16x10')
        self.assertEqual((kennung, titel, punkte, knoepfe), ('redstone-instead-size', 'Apple MetalFX stands in for AMD Redstone', [
            'The Redstone files on this Mac make no pictures of 1920 × 1200.', 'Your choice is kept. At a size its files know, AMD Redstone makes them again.'], [('ok', 'OK', True, '')]))
        self.assertEqual((self.klick(kennung, 'ok'), self.zeigt(aspect='16x10'), self.zeigt(aspect='21x9')), ([], None, None))

    def test_jede_ursache_fuer_sich(self):
        """Wer eine weggeklickt hat, erfaehrt von einer anderen trotzdem"""
        def nun(tun):
            tun()
            return self.zeigt()
        self.assertEqual(nun(lambda: self.marke(tested=dict(ok=False)))[::4], ('redstone-instead-failed', [('get', 'Get AMD Redstone', True, 'amd'), ('no', 'Not now', False, '')]))
        self.klick('redstone-instead-failed', 'no')
        self.assertIsNone(self.zeigt())
        self.assertEqual(nun(lambda: (self.d/'nur-lokal/redstone/redstone.json').unlink())[::4], ('redstone-instead-missing', [('get', 'Get AMD Redstone', True, 'amd'), ('no', 'Not now', False, '')]))
        self.klick('redstone-instead-missing', 'no')
        self.assertIsNone(self.zeigt())
        redstone_legen(self.d)
        self.fsr4 = 'Not on this Mac yet.', True             # die Laufzeit fuer FSR 4 ist weg, Redstone selbst ist da
        kennung, _, _, punkte, knoepfe = self.zeigt()
        self.assertEqual((kennung, punkte[0], knoepfe[0]), ('redstone-instead-fsr4', 'It needs FSR 4, and that is not ready on this Mac.', ('get', 'Get FSR 4', True, 'amd')))
        self.klick(kennung, 'no')
        self.fsr4 = '', False
        alt = self.mac()
        alt.merker['ohne_redstone'] = 'The version in use does not know this yet. Run Setup once.'         # zurueck zu einer frueheren Version
        kennung, _, _, punkte, knoepfe = self.zeigt(lage=alt)
        self.assertEqual((kennung, punkte[0], knoepfe), ('redstone-instead-other', 'The version in use does not know this yet. Run Setup once.', [('ok', 'OK', True, '')]))
        self.assertEqual((self.d/'redstone-statt-gesagt').read_text().split(), ['redstone-instead-failed', 'redstone-instead-missing', 'redstone-instead-fsr4'])


class ZweiAmTag(unittest.TestCase):
    """Wer mehrere Fenster zu sehen bekaeme, bekommt sie nacheinander, zuerst das mit dem Bildformat, und nie mehr als zwei an einem Tag"""
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.d = Path(d.name).resolve()
        for teil in ('fsr4/src', 'fsr4/build'):
            (self.d/'nur-lokal'/teil).mkdir(parents=True)
        (self.d/'nur-lokal/titel.toml').touch()
        self.tag = dt.date(2026, 12, 30)
        for p in (mock.patch.object(update, 'wartet', return_value=None), mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd share use aspect', bildformat.SCHIRME: MACBOOK}),
                  mock.patch.object(popups, 'dt', mock.Mock(date=mock.Mock(today=lambda: self.tag)))):
            p.start()
            self.addCleanup(p.stop)

    def mac(self, *wer):
        lage = Lage(Orte(dict(hybrid=dict(wine='/w')), self.d), dict(geraet=to.von_chip(*wer), optionen={}))
        lage.merker.update(bildformate={'16x10', '21x9', '20x13'}, groessen_klein='')
        return lage

    def test_alles_auf_einmal(self):
        """Ein M4 Max nach dem Update: Bildformat, AMD Redstone mit FSR 4, die Option fuer M3 und M4, und danach die neue Empfehlung. Am ersten Tag zwei, am naechsten die anderen zwei"""
        wer = 'M4 Max', 40, 48
        (self.d/'auswahl.json').write_text(json.dumps(dict(profile.anwenden('metalfx-max', o.STANDARD), console='x')))
        ids = lambda *worte: [z['id'] for z in zustand(self.mac(*wer), *worte)['popups']]
        nein = lambda kennung: ids('--popup', kennung, '--button', 'no')
        self.assertEqual((ids(), nein('aspect'), nein('redstone'), ids()), (['aspect', 'redstone', 'm5_shaders'], ['redstone', 'm5_shaders'], [], []))
        with mock.patch.object(update, 'wartet', return_value=neues(titel=['Neu'])):          # ein Update zaehlt nicht dazu und wartet nicht
            self.assertEqual(ids(), ['update'])
        self.tag += dt.timedelta(1)
        self.assertEqual((ids(), nein('m5_shaders')), (['m5_shaders'], []))
        with mock.patch.object(Lage, '_fsr4', return_value=('', False)):
            self.assertEqual((ids(), nein('better-standard'), ids()), (['better-standard'], [], []))
        self.assertEqual((self.d/'fenster-heute').read_text().split(), ['2026-12-31', 'm5_shaders', 'better-standard'])
        self.tag += dt.timedelta(1)
        self.assertEqual(ids(), [])

    def test_was_vor_dem_bildformat_kommt(self):
        """Voller Grafikspeicher steht davor, und die Frage nach Aussetzern kommt allein: Beides geht um die Sitzung von eben. Voller Speicher wartet nie bis morgen, die Frage schon"""
        lage, voll, aus = self.mac('M4 Max', 40, 48), dict(id='memory-full-x'), dict(id=popups.AUSSETZER)
        def ids(voll=None, aus=None, neu=None):
            with mock.patch.object(popups.karte_voll, 'fenster', return_value=voll), mock.patch.object(popups, 'ohne_strahlen', return_value=aus):
                return [f['id'] for f in popups.alle(lage, dict(o.STANDARD), neu)]
        fragen = ['aspect', 'redstone', 'm5_shaders']
        self.assertEqual((ids(), ids(voll), ids(voll, aus), ids(None, aus)), (fragen, ['memory-full-x', *fragen], ['memory-full-x', *fragen], ['dropouts']))
        self.assertEqual(ids(None, aus, neues(titel=['Neu'])), [*fragen, 'update'])
        popups.heute_merken(lage.orte, 'dropouts')
        self.assertEqual(ids(), fragen)
        popups.heute_merken(lage.orte, 'aspect')
        self.assertEqual((ids(None, aus), ids(voll, aus)), ([], ['memory-full-x']))

    def test_auch_was_zu_redstone_zu_sagen_ist(self):
        """Dass AMD Redstone hier nicht geht, zaehlt zu den zweien und kommt dann einen Tag spaeter. Verloren geht es nie"""
        lage, statt = self.mac('M5 Pro', 16, 24), popups.STATT+'old-x'
        with mock.patch.object(popups, 'redstone_geht_nicht', return_value=dict(id=statt)):
            ids = lambda: [f['id'] for f in popups.alle(lage, dict(o.STANDARD, frame_generation='redstone'), None)]
            self.assertEqual(ids(), ['aspect', statt])
            for kennung in ('aspect', 'better-light'):
                popups.heute_merken(lage.orte, kennung)
            self.assertEqual(ids(), [])
            self.tag += dt.timedelta(1)
            self.assertEqual(ids(), ['aspect', statt])
            for kennung in (statt, 'aspect'):
                popups.heute_merken(lage.orte, kennung)
            self.assertEqual((popups.heute(lage.orte), ids()), ([statt, 'aspect'], []))

    def test_ein_drittes_wartet(self):
        """Auch das, was kommt, wenn sonst nichts ist, kommt nicht an die Stelle eines wartenden. Nur ansehen zaehlt nicht, und eine kaputte Datei haelt nichts auf"""
        orte = self.mac('M5 Pro', 16, 24).orte
        for kennung in ('update', 'updated', 'native-f1', 'memory-full-x', 'aspect'):
            popups.heute_merken(orte, kennung)
        self.assertEqual(popups.heute(orte), ['aspect'])
        popups.heute_merken(orte, 'aspect')
        popups.heute_merken(orte, 'better-light')
        self.assertEqual(popups.heute(orte), ['aspect', 'better-light'])
        for kaputt in ('', 'x', '2026-12-29\na\nb', '2026-12-31\na\nb'):          # auch keine von morgen, wenn jemand die Uhr zurueckstellt
            popups.heute_gefragt(orte).write_text(kaputt)
            self.assertEqual(popups.heute(orte), [])
        popups.heute_gefragt(orte).write_bytes(b'\xff\xfe')
        self.assertEqual(popups.heute(orte), [])

    def test_wenn_sich_nichts_merken_laesst(self):
        """Eine volle Platte oder ein Ordner, der nur lesbar ist: Das Fenster kommt beim naechsten Oeffnen noch einmal, und mehr geschieht nicht. Mit einem Fehler wuerde die App sagen, sie
        koenne die Einstellungen nicht lesen. Eine Wahl, die niemand behalten kann, ist einer"""
        wer, wahl = ('M4 Max', 40, 48), self.d/'auswahl.json'
        self.addCleanup(self.d.chmod, 0o700)
        for gespeichert in (json.dumps(dict(o.STANDARD, output='1440p')), None):
            if gespeichert:
                wahl.write_text(gespeichert)
            self.d.chmod(0o500)
            vorher = zustand(self.mac(*wer))
            for kennung in ('aspect', 'redstone', 'm5_shaders', popups.STATT+'missing', popups.AUSSETZER, 'better-standard', popups.LANG+'x'):
                z = zustand(self.mac(*wer), '--popup', kennung, '--button', 'no')
                self.assertEqual((z['wish'], [f['id'] for f in z['popups']]), (vorher['wish'], ['aspect', 'redstone', 'm5_shaders']), kennung)
            for kennung, knopf_ in (('aspect', '16x10'), ('aspect', '16x9'), ('m5_shaders', 'on')):
                with self.assertRaises(PermissionError):
                    zustand(self.mac(*wer), '--popup', kennung, '--button', knopf_)
            self.assertEqual((sorted(p.name for p in self.d.iterdir()), wahl.read_text() if gespeichert else None), (['auswahl.json']*bool(gespeichert)+['nur-lokal'], gespeichert))
            self.d.chmod(0o700)
            wahl.unlink(missing_ok=True)

    def test_das_format_bleibt(self):
        """Weder "Use them" noch ein anderes Profil noch der Knopf fuer M3 und M4 aendert das Bildformat"""
        with mock.patch.object(popups, 'JE_TAG', 99), mock.patch.object(Lage, '_fsr4', return_value=('', False)):
            for form in o.FORMATE:
                for wer, (alt, neu) in Bessere.WER.items():
                    (self.d/'bessere-gefragt').unlink(missing_ok=True)
                    w = dict(profile.anwenden(alt, o.STANDARD), aspect=form)
                    popups.format_gefragt(self.mac(*wer).orte).touch()
                    popups.redstone_gezeigt(self.mac(*wer).orte).touch()
                    popups.gefragt(self.mac(*wer).orte).touch()
                    (self.d/'auswahl.json').write_text(json.dumps(w))
                    [z] = zustand(self.mac(*wer))['popups']
                    self.assertEqual((z['id'], popups.knapp(z['points']), 'The numbers are for 16:9.' in z['text']), ('better-'+neu, z['points'], form != '16x9'))
                    if form != '16x9':
                        self.assertNotRegex(' '.join(z['points']), '960 × 544|1280 × 720')
                    nach = zustand(self.mac(*wer), '--popup', z['id'], '--button', 'use')
                    self.assertEqual((nach['wish']['aspect'], nach['choice']['aspect'], nach['profile'], nach['wish']), (form, form, neu, dict(w, **profile.PROFILE[neu]['settings'])), wer)
                    for p in profile.PROFILE:
                        self.assertEqual(zustand(self.mac(*wer), '--profile', p, '--save')['wish']['aspect'], form)
                self.assertFalse(any('aspect' in x for (f, _), x in popups.STELLT_EIN.items() if f != 'aspect') or any('aspect' in p['settings'] for p in profile.PROFILE.values()))


class KarteVoll(tp.MitLauf):
    """Ging dem Grafikchip in der letzten Sitzung der Speicher aus, sagt ein Fenster einmal, was hilft, und ein Knopf stellt es ein. Sonst erfaehrt niemand etwas davon"""
    GROSS = dict(o.STANDARD, console='s', output='1440p', inner='1472x828', raytracing='on')

    def setUp(self):
        super().setUp()
        p = mock.patch.object(update, 'wartet', return_value=None)
        p.start()
        self.addCleanup(p.stop)
        with self.orte.hybrid.exe.open('a') as h:            # ein Programm von heute: Es nimmt jede Groesse
            h.write(' WINMAC_RENDER_AT path as a Series S '+orte.KLEINER)
        self.lage = Lage(self.orte, dict(geraet=dict(chip='Apple M4', familie=1009, ram_gib=16), optionen={}))
        for f in (popups.redstone_gezeigt, popups.gefragt):          # diese Fenster kaemen sonst dazu
            f(self.orte).touch()

    def sitzung(self, wahl, verloren=131, name='20261224-100000-000001_Hybrid_1'):
        run = self.lauf(bilder=900, name=name, **{n: wahl[n] for n in ('console', 'output', 'inner', 'raytracing')})
        with (run/'Spiel.log').open('a') as h:
            h.write('GPUCLOCK 4 901 5 0 0 5 0 8\n'*verloren+'GPUCLOCK 4 901 5 0 0 5 0 3\n')
        return Path(protokoll.packen(run, self.orte)['path'])

    def test_was_darin_steht_und_was_der_knopf_tut(self):
        starter.auswahl_merken(self.lage, self.GROSS)
        p = self.sitzung(self.GROSS)
        [z] = zustand(self.lage)['popups']
        self.assertEqual((z['id'], z['title'], z['advice'], z['wait'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']]),
                         ('memory-full-'+p.name, 'The graphics memory was full', None, 0, [('use', 'Use 1080p', True, ''), ('no', 'Not now', False, '')]))
        self.assertIn('dropped 131 pieces of work.', z['text'])
        self.assertEqual(z['points'][:2], ['Output 1080p, rendered at 1280 × 720, needs about 1 GB less.', 'Ray tracing off needs less too.'])
        self.assertEqual(popups.knapp(z['points']), z['points'])           # passt ohne Rollen
        self.assertNotRegex(' '.join([z['title'], z['text'], *z['points']]), r"(?i)\b(we|us|our|ours|let's)\b")
        # Auch die Zusammenfassung und die fertige Nachricht sagen es, und was hilft
        s, text, _ = protokoll.lesen(p)
        zeile = 'Full       the graphics memory: 131 pieces of work lost. Output 1080p, rendered at 1280 × 720, needs about 1 GB less'
        self.assertIn('\n'+zeile+'\n', text)
        self.assertIn(zeile, bericht.eckdaten(s))
        z = zustand(self.lage, '--popup', z['id'], '--button', 'use')
        self.assertEqual((z['popups'], {n: z['wish'][n] for n in self.GROSS if z['wish'][n] != self.GROSS[n]}), ([], dict(output='1080p', inner='1280x720')))
        self.assertEqual({n: starter.auswahl_lesen(self.lage)[n] for n in ('console', 'output', 'inner', 'raytracing')}, dict(console='s', output='1080p', inner='1280x720', raytracing='on'))

    def test_es_zaehlt_womit_das_spiel_hier_startet(self):
        """Mit 16 GB laeuft auch die gewuenschte Series X, die Vorgabe, als Series S mit 1080p, und auf einem M2 gibt es kein Raytracing. Was schon so ist, bietet das Fenster nicht an: Der
        Knopf taete nichts"""
        m2 = Lage(self.orte, dict(geraet=dict(chip='Apple M2 Pro', familie=1008, ram_gib=16), optionen={}))
        x = dict(self.GROSS, console='x', output='1440p')
        for lage, wunsch, knoepfe in ((self.lage, x, ['ok']), (m2, x, ['ok']), (self.lage, self.GROSS, ['use', 'no']), (m2, self.GROSS, ['use', 'no'])):
            hier = o.angepasst(wunsch, lage)[0]
            starter.auswahl_merken(lage, wunsch)
            self.sitzung(hier)
            [z] = zustand(lage)['popups']
            self.assertEqual([k['id'] for k in z['buttons']], knoepfe, (lage.chip, wunsch))
            self.assertEqual('Ray tracing off' in ' '.join(z['points']), lage is not m2, lage.chip)
            shutil.rmtree(self.w/'Laeufe.noindex')
        # 4K geht hier nicht, bleibt aber gewuenscht: Der Knopf stellt nur um, was darauf steht
        gross = dict(self.GROSS, output='4k', inner='1920x1080')
        starter.auswahl_merken(self.lage, gross)
        self.sitzung(o.angepasst(gross, self.lage)[0])
        [z] = zustand(self.lage)['popups']
        self.assertEqual(z['buttons'][0]['title'], 'Use 1280 × 720')
        wunsch = zustand(self.lage, '--popup', z['id'], '--button', 'use')['wish']
        self.assertEqual({n: w for n, w in wunsch.items() if w != gross[n]}, dict(inner='1280x720'))

    def test_hoechstens_einmal_je_sitzung(self):
        starter.auswahl_merken(self.lage, self.GROSS)
        self.sitzung(self.GROSS)
        [z] = zustand(self.lage)['popups']
        self.assertEqual(zustand(self.lage, '--popup', z['id'], '--button', 'no')['popups'], [])
        self.assertEqual((zustand(self.lage)['popups'], starter.auswahl_lesen(self.lage)['output']), ([], '1440p'))
        p = self.sitzung(self.GROSS, 1, '20261224-120000-000001_Hybrid_1')            # die naechste, in der es wieder geschah
        [z] = zustand(self.lage)['popups']
        self.assertEqual(z['id'], 'memory-full-'+p.name)
        self.assertIn('dropped one piece of work.', z['text'])
        with lauf.allein(self.orte):
            self.assertEqual(zustand(self.lage)['popups'], [])            # nie im Spiel

    def test_wann_keines_kommt(self):
        starter.auswahl_merken(self.lage, self.GROSS)
        self.assertIsNone(karte_voll.fenster(self.orte, self.GROSS))                # noch kein Log
        p = self.sitzung(self.GROSS, 0)              # ein Fehler, aber ein anderer
        self.assertIsNone(karte_voll.fenster(self.orte, self.GROSS))
        self.assertNotRegex(protokoll.lesen(p)[1], '(?m)^Full ')
        p = self.sitzung(self.GROSS, 5, '20261224-110000-000001_Hybrid_1')
        self.assertIsNotNone(karte_voll.fenster(self.orte, self.GROSS))
        self.assertIsNone(karte_voll.fenster(self.orte, dict(self.GROSS, output='1080p', inner='1280x720')))        # hat es schon selbst umgestellt
        p.write_bytes(p.read_bytes()[:99])
        self.assertIsNone(karte_voll.fenster(self.orte, self.GROSS))
        self.sitzung(self.GROSS, 0, '20261224-120000-000001_Hybrid_1')
        self.assertIsNone(karte_voll.fenster(self.orte, self.GROSS))                # es zaehlt nur die letzte

    def test_der_speicher_des_macs_reichte_nicht(self):
        """War der Speicher des ganzen Macs so voll, dass es das Spiel bremste (speicher.knapp), sagt es dasselbe Fenster mit anderen Worten, und zwar einmal je Fassung"""
        starter.auswahl_merken(self.lage, self.GROSS)
        knapp = dict(seconds=722, world_seconds=2313, fps=7., other_fps=11.8, full_at_start=True, compressed_at_start_GB=5.9, swap_at_start_GB=2.9)
        def spielen(name, wahl=self.GROSS, verloren=0, **w):
            with mock.patch.object(protokoll.speicher, 'knapp', return_value=dict(knapp, **w)):
                return self.sitzung(wahl, verloren, name)
        fragen = lambda: [z for z in zustand(self.lage)['popups'] if z['id'].startswith(karte_voll.VOLL)]
        spielen('20261224-100000-000001_Hybrid_1')
        [z] = fragen()
        self.assertEqual((z['id'], z['title'], [(b['id'], b['title']) for b in z['buttons']]),
                         ('memory-full-short-'+orte.dieses_update(), 'Your Mac ran short of memory', [('use', 'Use 1080p'), ('no', 'Not now')]))
        self.assertEqual(z['text'], 'In your last session macOS had to make room in memory for 12 of 39 minutes. The game ran at 7.0 frames per second then, and at 11.8 in the rest of the time.')
        self.assertEqual(z['points'][:3], ['Other apps had filled it before the game started. Quit them first, above all the browser.',
                                           'Output 1080p, rendered at 1280 × 720, needs about 1 GB less.', 'Ray tracing off needs less too.'])
        self.assertEqual(sum('apps' in x for x in z['points']), 1)
        self.assertNotRegex(' '.join([z['title'], z['text'], *z['points']]), r"(?i)\b(we|us|our|ours|let's)\b")
        # Hat der Start gemessen, wer es war, steht es da
        for gb, satz in (({'browsers': 4.1, 'apps': 5., 'macOS': 3.}, 'Other programs held 9.1 GB before the game started, the browser 4.1 GB of it. Quit them first.'),
                         ({'Windows programs': 7.9, 'browsers': .4}, 'Other programs held 8.3 GB before the game started, a Windows program that was still running 7.9 GB of it. Quit them first.'),
                         ({'apps': 2.}, 'Other programs held 2.0 GB before the game started. Quit them first.'), ({'macOS': 6.}, z['points'][0])):
            self.assertEqual(karte_voll.vorher(dict(kinds={n: dict(GB=x) for n, x in gb.items()}, macos={})), satz)
        with mock.patch.object(protokoll.speicher, 'knapp', return_value=dict(knapp, fps=5.2, other_fps=None)):
            self.sitzung(self.GROSS, 0, '20261224-103000-000001_Hybrid_1')
        self.assertEqual(fragen()[0]['text'], 'In your last session macOS had to make room in memory all the time. The game ran at 5.2 frames per second.')
        klein = dict(self.GROSS, output='1080p', inner='960x544', raytracing='off')
        self.assertIsNone(karte_voll.fenster(self.orte, klein))                 # hat es schon selbst umgestellt
        zustand(self.lage, '--popup', z['id'], '--button', 'no')
        spielen('20261224-110000-000001_Hybrid_1')
        self.assertEqual(fragen(), [])                                          # in dieser Fassung nicht noch einmal
        spielen('20261224-120000-000001_Hybrid_1', verloren=3)
        self.assertEqual(fragen()[0]['title'], 'The graphics memory was full')  # das geht immer vor
        with mock.patch.object(karte_voll, 'dieses_update', return_value='2027-01-09'):
            spielen('20261224-130000-000001_Hybrid_1', klein, full_at_start=False)
            z = karte_voll.fenster(self.orte, klein)
            self.assertEqual((z['id'], [b['id'] for b in z['buttons']], z['points'][0]),
                             ('memory-full-short-2027-01-09', ['ok'], 'Other apps use the same memory. Close the ones you do not need, above all the browser.'))

    def test_ohne_die_zeiten_der_karte(self):
        """Fehlen im Log die Zeilen mit den Zeiten der Karte, weiss es nur der Blick am Ende (nachher.belege), und wie oft es geschah, sagt dann niemand"""
        starter.auswahl_merken(self.lage, self.GROSS)
        run = self.lauf(bilder=900, **{n: self.GROSS[n] for n in ('console', 'output', 'inner', 'raytracing')})
        ende = json.loads((run/'Ende.json').read_text(encoding='utf-8'))
        ende['protokoll']['karte_voll'] = True
        (run/'Ende.json').write_text(json.dumps(ende), encoding='utf-8')
        p = Path(protokoll.packen(run, self.orte)['path'])
        [z] = zustand(self.lage)['popups']
        self.assertIn('ran out of memory and dropped work.', z['text'])
        self.assertIn('\nFull       the graphics memory: work lost. Output 1080p', protokoll.lesen(p)[1])

    def test_was_am_meisten_bringt(self):
        """Je Einstellung: was der Knopf umstellt. Eine Zahl steht nur dort, wo sie gezaehlt ist, und wer schon alles klein hat, bekommt keinen Knopf"""
        for wahl, neu, knopf, zahl in ((dict(output='1440p', inner='game'), dict(output='1080p', inner='1280x720'), 'Use 1080p', True), (dict(output='4k', inner='1472x828'), dict(output='1080p', inner='1280x720'), 'Use 1080p', False),
                                       (dict(output='1440p', inner='960x544'), dict(output='1080p'), 'Use 1080p', False), (dict(output='1080p', inner='1920x1080'), dict(inner='1280x720'), 'Use 1280 × 720', False),
                                       (dict(console='x', output='1440p', inner='1472x828'), dict(console='s', output='1080p', inner='1280x720'), 'Use Series S at 1080p', False),
                                       (dict(output='1080p', inner='game'), {}, 'OK', False), (dict(output='1080p', inner='960x544'), {}, 'OK', False),
                                       (dict(aspect='16x10', output='1080p', inner='1280x720'), dict(aspect='16x9'), 'Use 1080p in 16:9', False), (dict(aspect='21x9', output='1080p', inner='960x544'), dict(aspect='16x9'), 'Use 1080p in 16:9', False),
                                       (dict(aspect='16x10', output='4k', inner='1920x1080'), dict(aspect='16x9', output='1080p', inner='1280x720'), 'Use 1080p in 16:9', False),
                                       (dict(aspect='16x10', console='x', output='1080p', inner='1280x720'), dict(console='s', aspect='16x9'), 'Use Series S at 1080p in 16:9', False)):
            wahl = dict(self.GROSS, **wahl)
            self.assertEqual(karte_voll.leichter(wahl), neu, wahl)
            self.sitzung(wahl)
            z = karte_voll.fenster(self.orte, wahl)
            self.assertEqual((z['buttons'][0]['title'], 'about 1 GB less' in z['points'][0], len(z['buttons'])), (knopf, zahl, 1+bool(neu)), wahl)
            self.assertEqual(('about 1 GB less' in karte_voll.satz(wahl), 'GB' in karte_voll.satz(wahl)), (zahl, zahl))
            shutil.rmtree(self.w/'Laeufe.noindex')
        self.assertEqual(karte_voll.leichter(dict(self.GROSS, version='original')), {})
        quelle_ = (REPO/'tools/metal/bridge/error-reason.h').read_text(encoding='utf-8')
        self.assertIn('case 8: return "%s";' % karte_voll.GRUND, quelle_)
        self.assertEqual(protokoll.GRUND[8], karte_voll.GRUND)
        self.assertIn('", inner %ld%s%s", code, name ? ", " : ""', quelle_)             # daraus wird karte_voll.ZEILE

    def test_was_vorher_geht(self):
        """Damit es nicht so weit kommt, geben winmac.exe und die Bruecke vorher her, was entbehrlich ist. Das prueft tight-memory.sh an ihrem Text und mit erfundenen Zahlen, ohne Karte"""
        r = sp.run(['/bin/sh', REPO/'tools/macos/tests/tight-memory.sh'], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stdout+r.stderr)

    def test_ansichten_gehen(self):
        """Und der Speicher des Macs waechst nicht mehr mit jeder Ansicht eines Puffers. Was Bruecke und winmac.exe dafuer einhalten muessen, prueft view-age.sh an ihrem Text, ohne Karte"""
        r = sp.run(['/bin/sh', REPO/'tools/macos/tests/view-age.sh'], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stdout+r.stderr)


class Karten(tp.MitLauf):
    """Was die Eintrittskarten nach einer Sitzung brauchen"""
    KANN = 'amd share use ride'
    def setUp(self):
        super().setUp()
        for p in (mock.patch.object(update, 'wartet', return_value=None), mock.patch.dict(os.environ, {popups.KNOEPFE: self.KANN}), mock.patch.object(popups, 'dieses_update', lambda: '2026-12-30')):
            p.start()
            self.addCleanup(p.stop)
        self.lage = Lage(self.orte, dict(geraet=dict(chip='Apple M5 Pro', familie=1010), optionen={}))
        popups.redstone_gezeigt(self.orte).touch()          # dieses Fenster kaeme sonst zuerst

    def sitzung(self, name='20261224-100000-000001_Hybrid_1', aendern=lambda s: None, **mehr):
        """Eine Sitzung, wie sie gepackt daliegt. Die 30 Minuten stehen nur in der Zusammenfassung, sonst dauerte jeder dieser Tests lange"""
        z = protokoll.packen(self.lauf(bilder=9000, name=name, **mehr), self.orte)
        def lang(s, teile):
            s['launcher']['update'], s['performance']['seconds'], s['performance']['menu_seconds'] = '2026-12-30', 1600, 200
            aendern(s)
        self.zip_aendern(z['path'], lang)
        return Path(z['path'])

    def karte(self):
        return next(iter(popups.alle(self.lage, o.STANDARD, None)), None)

    def ids(self, *worte):
        return [z['id'] for z in zustand(self.lage, *worte)['popups']]


class LangeSitzung(Karten):
    """Nach einer halben Stunde Spielzeit, die gut ausging, oder mehr als 35 echten Bildern je Sekunde ohne Zwischenbilder zeigt HybridMac eine Eintrittskarte und fragt, ob jemand sie mit MetalWatch
    teilen moechte: zu jeder Sitzung einmal. Ohne einen Klick wird nichts verschickt, und auch danach erst vom Menschen selbst"""
    def test_was_darin_steht(self):
        p = self.sitzung()
        z = self.karte()
        self.assertEqual((z['id'], z['log'], z['title'], z['ride']['now'], z['advice'], z['wait'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']]),
                         ('long-session-'+p.name, p.name, 'Enjoyed your last ride?', 'Enjoyed the ride?', None, 0,
                          [('share', 'Share my results', True, 'share'), ('no', 'Not now', False, ''), ('never', "Don't ask again", False, '')]))
        m = protokoll.lesen(p)[0]['mac']
        self.assertEqual({n: w for n, w in z['ride'].items() if n not in ('now', 'picture')},
                         dict(time='30 min', line='without a crash', fps='19.9', chip=m['chip'].replace('Apple ', ''), mac='%s GB, macOS %s' % (m['memory_GB'], m['macos'])))
        self.assertEqual(popups.knapp(z['points']), z['points'])
        alles = z['text']+' '.join(z['points'])
        self.assertRegex(alles, 'MetalWatch!.*opens MetalWatch right away.*Tick its two boxes and submit it with your GitHub account.*Nothing is sent before you do that')
        self.assertNotRegex(z['title']+alles, r"(?i)\b(we|us|our|ours|let's)\b")
        for welt, menue, zeit in ((3500, 99, '59 min'), (3500, 100, '1 h 0 min'), (12300, 600, '3 h 35 min')):
            self.zip_aendern(p, lambda s, teile: s['performance'].update(seconds=welt, menu_seconds=menue))
            self.assertEqual(self.karte()['ride']['time'], zeit)

    def test_schnell_ohne_zwischenbilder(self):
        """Mehr als 35 echte Bilder je Sekunde zeigen sie auch nach einer kuerzeren Sitzung, wenn mindestens fuenf Minuten davon gemessen sind. Mit Zwischenbildern zaehlt nur die halbe Stunde"""
        p = self.sitzung()
        teile = p.read_bytes()
        for fps, gemessen, fg, welt, soll in ((35.1, 300, 0, 420, '7 min'), (35.0, 300, 0, 420, None), (60.0, 299, 0, 420, None), (60.0, 300, 0, 3550, '59 min'), (60.0, 300, 41.2, 420, None),
                                              (60.0, 900, 41.2, 1799, None), (60.0, 900, 41.2, 1800, '30 min'), (12.0, 900, 0, 1800, '30 min')):
            def kurz(s, _):
                s['performance'].update(seconds=welt, menu_seconds=0, generated_frames=int(fg*gemessen))
                s['benchmark'].update(average_fps=fps, seconds=gemessen)
            self.zip_aendern(p, kurz)
            z = self.karte()
            self.assertEqual(z and (z['ride']['time'], z['ride']['fps']), soll and (soll, '%.1f' % fps), (fps, gemessen, fg, welt))
            p.write_bytes(teile)

    def test_wann_keine_kommt(self):
        """Zu kurz, schlecht ausgegangen, ein Benchmark, eine fruehere Fassung, ohne Zahlen, und nie neben einem anderen Fenster"""
        p = self.sitzung()
        teile = p.read_bytes()
        for was, tun in (('kurz', lambda s: s['performance'].update(seconds=1500, menu_seconds=299)), ('meist im Menue', lambda s: s['performance'].update(seconds=1199, menu_seconds=9000)),
                         ('Fehler', lambda s: s.update(ended='error', exit_code=3)), ('Haenger', lambda s: s.update(ended='hang', hang='x')), ('macOS haelt es', lambda s: s.update(held_by_macos=True)),
                         ('Aussetzer am Ende', lambda s: s['guard'].update(at_the_end=True)), ('oft ausgesetzt', lambda s: s['guard'].update(dropouts_survived=3)),
                         ('Benchmark', lambda s: s.update(benchmark_run=dict(profile='x', differs=[], finished=True))),
                         ('von davor', lambda s: s['launcher'].update(update='2026-12-29')), ('ganz alt', lambda s: s.pop('launcher')), ('ohne Zahlen', lambda s: s.update(benchmark={}))):
            self.zip_aendern(p, lambda s, _: tun(s))
            self.assertIsNone(self.karte(), was)
            p.write_bytes(teile)
        p.write_bytes(teile[:len(teile)//2])
        self.assertIsNone(self.karte())                 # halb geschrieben
        p.write_bytes(teile)
        for alt in ('', 'amd share use aspect'):        # das Fenster von vor dem Update kann sie nicht zeichnen
            with mock.patch.dict(os.environ, {popups.KNOEPFE: alt}):
                self.assertIsNone(self.karte())
        self.assertEqual(popups.alle(mac('Apple M5 Pro', 1010, self.orte.ordner, da=False), o.STANDARD, None), [])       # Setup ist nicht fertig
        with lauf.allein(self.orte):
            self.assertEqual(self.ids(), [])            # nie im Spiel
        self.assertEqual(self.ids(), ['long-session-'+p.name])

    def test_wie_es_zu_ende_ging(self):
        """Wer HybridMac hart beendet, sieht sie beim naechsten Oeffnen auch. Ohne ein richtiges Ende steht dort nichts von einem Absturz, weder ja noch nein. Ist der Mac seitdem neu gestartet oder war sein Speicher
        voll, blieb vielleicht etwas stehen: Dann fragt niemand, ob es schoen war"""
        VOLL = dict(seconds=99, world_seconds=3400, fps=9.1, other_fps=17.2, compressed_at_start_GB=9.5, swap_at_start_GB=6.1, full_at_start=True)
        p = self.sitzung()
        teile, an = p.read_bytes(), dt.datetime.fromisoformat(protokoll.lesen(p)[0]['started_utc']).timestamp()
        for (ende, code, voll), mac_an, soll in ((('normal', 0, {}), an+9, 'without a crash'), (('stopped by you', -9, {}), an+9, 'without a crash'), (('quit from outside', -15, {}), an+9, 'without a crash'),
                                                 (('error', -9, {}), an+9, 'on the road'), (('error', -9, VOLL), an-9, None), (('error', 58, {}), an-9, None),
                                                 (('still running or lost', None, {}), an-9, 'on the road'), (('still running or lost', None, {}), an+9, None), (('still running or lost', None, {}), 0, None)):
            self.zip_aendern(p, lambda s, _: (s.update(ended=ende, exit_code=code), s['memory'].update(short=voll)))
            with mock.patch.object(wache, 'mac_start', return_value=(mac_an, 'x')):
                z = popups.lange_sitzung(self.orte)
            self.assertEqual(z and z['ride']['line'], soll, (ende, code, voll))
            p.write_bytes(teile)
        self.zip_aendern(p, lambda s, _: s.update(ended='error', exit_code=-9))
        self.assertIn('closed by force, no crash in the log', bericht.machen(p, self.orte, 'world')['text']+urllib.parse.unquote(bericht.machen(p, self.orte, 'world')['link']))

    def test_je_sitzung_einmal(self):
        """Ansehen verbraucht nichts, jeder Knopf beantwortet diese eine Sitzung, und die naechste fragt wieder. Nach einer kurzen kommt noch die davor, nach einer schlechten nicht. Hoechstens zwei Fragen am Tag, das zaehlt
        hier nicht mit"""
        nach = lambda n: '20261224-1%d0000-000001_Hybrid_1' % n
        p = self.sitzung(nach(0))
        for knopf in ('no', 'share'):
            self.assertEqual((self.ids(), self.ids(), self.ids('--popup', popups.LANG+p.name, '--button', knopf), self.ids()), ([popups.LANG+p.name],)*2+([], []))
            popups.karte_gefragt(self.orte).unlink()
        self.sitzung(nach(1), lambda s: s['performance'].update(seconds=300))
        self.assertEqual(self.ids(), [popups.LANG+p.name])
        schlecht = self.sitzung(nach(2), lambda s: s.update(ended='hang', hang='x'))
        self.assertEqual(self.ids(), [])
        schlecht.unlink()
        for kennung in ('aspect', 'redstone'):
            popups.heute_merken(self.orte, kennung)
        neu = self.sitzung(nach(3))
        self.assertEqual((self.ids(), self.ids('--popup', popups.LANG+neu.name, '--button', 'no'), self.ids()), ([popups.LANG+neu.name], [], []))        # und die davor kommt nicht hinterher
        self.assertEqual(popups.heute(self.orte), ['aspect', 'redstone'])
        popups.karte_merken(self.orte, popups.LANG+p.name)           # eine von frueher macht das nicht rueckgaengig
        self.assertEqual((popups.karte_stand(self.orte)[0], self.ids()), (neu.name, []))
        letzte = self.sitzung(nach(4))
        for welches, danach in ((p, [popups.LANG+letzte.name]), (letzte, [])):       # wer genau diese Sitzung schon selbst teilt, muss nicht mehr gefragt werden
            with mock.patch.object(starter.Orte, 'lesen', return_value=self.orte), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(starter.main(['logs', 'report', str(welches), '--scene', 'world', '--json']), 0)
            self.assertEqual(self.ids(), danach)

    def test_nicht_mehr_fragen(self):
        p = self.sitzung()
        self.assertEqual((self.ids('--popup', popups.LANG+p.name, '--button', 'never'), popups.karte_stand(self.orte)[0]), ([], 'never'))
        self.sitzung('20261224-120000-000001_Hybrid_1')
        popups.karte_merken(self.orte, popups.LANG+p.name)
        self.assertEqual((self.ids(), popups.karte_stand(self.orte)[0]), ([], 'never'))

    def test_die_bilder(self):
        """Jedes einmal, bevor eines wiederkommt, nie zweimal dasselbe hintereinander, und zu derselben Sitzung immer dasselbe. Es sind genau die, die die App zeichnen kann"""
        def runde(ab):
            aus = []
            for i in range(ab, ab+18):
                log = 'hybridmac-log-202612%02d-%02d0000-hybrid-medium.zip' % (1+i//24, i % 24)
                bild = popups.karte_bild(log, popups.karte_stand(self.orte)[1])
                self.assertEqual(popups.karte_bild(log, popups.karte_stand(self.orte)[1]), bild)
                popups.karte_merken(self.orte, popups.LANG+log)
                aus.append(bild)
            return aus
        drei = [runde(i) for i in (0, 18, 36)]
        self.assertEqual([sorted(x) for x in drei], [sorted(popups.BILDER)]*3)
        self.assertEqual(len({tuple(x) for x in (*drei, popups.BILDER)}), 4)        # jede Runde in einer anderen Reihe
        self.assertFalse([1 for a, b in zip(sum(drei, []), sum(drei, [])[1:]) if a == b])
        app = (HIER.parent/'app/TicketScenes.swift').read_text(encoding='utf-8')
        self.assertEqual([b for b in popups.BILDER if 'func %s()' % b not in app or b != 'coast' and 'case "%s": c.%s()' % (b, b) not in app], [])
        for alt in ('long-session-2026-12-30', '', 'x y z'):         # die Datei einer frueheren Fassung oder eine kaputte: Dann hat noch niemand geantwortet
            popups.karte_gefragt(self.orte).write_text(alt)
            self.assertEqual(popups.karte_stand(self.orte), ('', []))
        popups.karte_gefragt(self.orte).write_bytes(b'\xff\xfe')
        self.assertEqual(popups.karte_stand(self.orte), ('', []))

    def test_nie_mit_einem_anderen(self):
        """Und auch nicht gleich danach: Erst wenn die App das naechste Mal fragt"""
        p = self.sitzung()
        update.wartet.return_value = neues(titel=['Neu'])
        self.assertEqual(self.ids(), ['update'])
        update.wartet.return_value = None
        self.assertEqual((self.ids('--popup', 'update', '--button', 'later'), self.ids()), ([], [popups.LANG+p.name]))

    def test_volle_platte(self):
        p = self.sitzung()
        with mock.patch.object(Path, 'write_text', side_effect=OSError(28, 'voll')):
            popups.karte_merken(self.orte, popups.LANG+p.name)
        self.assertEqual(self.ids(), [popups.LANG+p.name])

    def test_nichts_privates(self):
        """Weder auf der Karte noch im Formular, das "Share my results" oeffnet: kein Name, kein Ordner, kein anderes Programm, nichts aus der eigenen Notiz"""
        run = self.lauf(bilder=9000)
        start = json.loads((run/'Start.json').read_text())
        (run/'Start.json').write_text(json.dumps(dict(start, fremdlast=dict(programme=['Geheimprogramm'], cpu=5), command=[str(self.orte.spiel)])))
        with (run/'Spiel.log').open('a') as h:
            h.write('2026-12-24T10:00:01Z ERROR x: %s/geheim %s@beispiel.org C:\\users\\%s\\Desktop\n' % (tp.HAUS, 'karla', 'karla'))
        p = Path(protokoll.packen(run, self.orte, 'Karla war hier, %s/geheim' % tp.HAUS)['path'])
        self.zip_aendern(p, lambda s, _: (s['launcher'].update(update='2026-12-30'), s['performance'].update(seconds=1900)))
        z, r = self.karte(), bericht.machen(p, self.orte, 'world')
        for wo, t in (('Karte', json.dumps(z)), ('Text', r['text']), ('Formular', urllib.parse.unquote(r['link']))):
            for privat in (tp.HAUS, str(self.w), str(Path.home()), Path.home().name, str(self.orte.spiel), self.orte.exe_name, 'karla', 'geheim', '/Users/', 'C:\\'):
                self.assertNotIn(privat.lower(), t.lower(), wo)
        self.assertTrue(r['link'].startswith('https://github.com/metalwatch-vi/metalwatch-vi.github.io/issues/new?template=benchmark_report.yml&'))



class Absturz(Karten):
    """Nach einem Absturz fragt HybridMac mit so einer Karte nach dem Log: gleich danach oder beim naechsten Oeffnen, zu jedem einmal. Der Knopf oeffnet eine ausgefuellte Meldung bei uns, absenden kann nur der Mensch"""
    KANN = 'amd share use ride crash'
    NACH = staticmethod(lambda n: '20261224-1%d0000-000001_Hybrid_1' % n)
    KNALL = staticmethod(lambda s: s.update(ended='error', exit_code=3))
    VOLL = dict(seconds=99, world_seconds=3400, fps=9.1, other_fps=17.2, compressed_at_start_GB=9.5, swap_at_start_GB=6.1, full_at_start=True)

    def test_was_darin_steht(self):
        p = self.sitzung(aendern=lambda s: s.update(ended='hang', exit_code=97, hang='x'))
        z = self.karte()
        self.assertEqual((z['id'], z['log'], z['title'], z['ride']['now'], z['text'], z['advice'], z['wait'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']]),
                         ('crash-'+p.name, p.name, 'Crashed last time?', 'Crashed?', 'Share your log!', None, 0,
                          [('share', 'Share my log', True, 'report'), ('no', 'Not now', False, ''), ('never', "Don't ask again", False, '')]))
        m = protokoll.lesen(p)[0]['mac']
        self.assertEqual({n: w for n, w in z['ride'].items() if n not in ('now', 'picture')},
                         dict(time='30 min', line='and then it crashed', what='Graphics chip hung', fps='19.9', chip=m['chip'].replace('Apple ', ''), mac='%s GB, macOS %s' % (m['memory_GB'], m['macos'])))
        self.assertEqual(popups.knapp(z['points']), z['points'])
        self.assertRegex(' '.join(z['points']), 'where and why it stopped.*opens a message to HybridMac on GitHub.*copies the log.*press ⌘V.*Nothing is sent before you do that')
        self.assertNotRegex(z['title']+z['text']+' '.join(z['points']), r"(?i)\b(we|us|our|ours|let's)\b")
        for welt, menue, wach, zeit in ((0, 0, 20, '<1 min'), (30, 29, 59, '<1 min'), (30, 30, 20, '1 min'), (0, 0, 900, '15 min'), (12300, 600, 100, '3 h 35 min')):          # was laenger ist: gezaehlte Bilder oder Uhr
            self.zip_aendern(p, lambda s, _: (s['performance'].update(seconds=welt, menu_seconds=menue), s.update(awake_s=wach)))
            self.assertEqual(self.karte()['ride']['time'], zeit)
        self.zip_aendern(p, lambda s, _: s['performance'].pop('average_fps'))         # abgestuerzt, bevor die Welt da war
        self.assertEqual(self.karte()['ride']['fps'], '')

    def test_was_als_absturz_zaehlt(self):
        """Was jemand selbst beendet, auch hart, ist keiner, und was das Spiel uebersteht, auch nicht. Und nie kommen beide Karten zu einer Sitzung in Frage"""
        p = self.sitzung()
        teile, an = p.read_bytes(), dt.datetime.fromisoformat(protokoll.lesen(p)[0]['started_utc']).timestamp()
        for was, mac_an, soll in ((dict(ended='hang', exit_code=97, hang='x'), an-9, 'Graphics chip hung'), (dict(ended='hang', exit_code=97, hang='x', held_by_macos=True), an-9, 'Graphics chip hung'),
                                  (dict(ended='error', exit_code=3), an-9, 'Game closed by itself'), (dict(ended='error', exit_code=58), an-9, 'Game closed by itself'), (dict(ended='error', exit_code=-11), an-9, 'Game closed by itself'),
                                  (dict(ended='error', exit_code=-9, voll=self.VOLL), an-9, 'Memory ran out'), (dict(ended='error', exit_code=-9), an-9, None),
                                  (dict(ended='still running or lost', exit_code=None), an+9, 'The Mac restarted'), (dict(ended='still running or lost', exit_code=None), an-9, None), (dict(ended='still running or lost', exit_code=None), 0, None),
                                  (dict(ended='normal', exit_code=0), an+9, None), (dict(ended='stopped by you', exit_code=-9), an+9, None), (dict(ended='stopped by you', exit_code=58), an+9, None),
                                  (dict(ended='quit from outside', exit_code=-15), an+9, None), (dict(ended='benchmark finished', exit_code=-9), an+9, None), (dict(ended='normal', exit_code=0, held_by_macos=True), an-9, None),
                                  (dict(ended='normal', exit_code=0, ueberstanden=9), an-9, None)):
            def setzen(s, _):
                s['memory']['short'], s['guard']['dropouts_survived'] = was.get('voll', {}), was.get('ueberstanden', 0)
                s.update({n: w for n, w in was.items() if n not in ('voll', 'ueberstanden')})
            self.zip_aendern(p, setzen)
            with mock.patch.object(wache, 'mac_start', return_value=(mac_an, 'x')):
                z, fahrt = popups.absturz(self.orte), popups.lange_sitzung(self.orte)
            self.assertEqual(z and z['ride']['what'], soll, was)
            self.assertFalse(z and fahrt, was)
            p.write_bytes(teile)

    def test_nur_die_letzte_und_nur_diese_fassung(self):
        p = self.sitzung(self.NACH(0), self.KNALL)
        teile = p.read_bytes()
        self.assertEqual(self.ids(), ['crash-'+p.name])
        for was, tun in (('von davor', lambda s: s['launcher'].update(update='2026-12-29')), ('ganz alt', lambda s: s.pop('launcher')), ('das Original', lambda s: s['settings'].update(version='original'))):
            self.zip_aendern(p, lambda s, _: tun(s))
            self.assertIsNone(self.karte(), was)
            p.write_bytes(teile)
        p.write_bytes(teile[:len(teile)//2])
        self.assertIsNone(self.karte())                 # halb geschrieben
        p.write_bytes(teile)
        for alt in ('', 'amd share use aspect ride'):         # ein Fenster von davor kann ihn nicht
            with mock.patch.dict(os.environ, {popups.KNOEPFE: alt}):
                self.assertIsNone(self.karte())
        self.assertEqual(popups.alle(mac('Apple M5 Pro', 1010, self.orte.ordner, da=False), o.STANDARD, None), [])       # Setup ist nicht fertig
        with lauf.allein(self.orte):
            self.assertEqual(self.ids(), [])            # nie im Spiel
        gut = self.sitzung(self.NACH(1))            # danach lief es: Dann geht es um diese
        self.assertEqual(self.ids(), [popups.LANG+gut.name])

    def test_vor_allem_anderen_und_zu_jedem_einmal(self):
        """Ansehen verbraucht nichts, jeder Knopf beantwortet diesen einen Absturz. Danach kommt, was sonst noch zu fragen ist, und der naechste Absturz fragt wieder, auch am selben Tag"""
        popups.redstone_gezeigt(self.orte).unlink()
        p = self.sitzung(self.NACH(0), self.KNALL)
        for knopf in ('no', 'share'):
            self.assertEqual((self.ids(), self.ids(), self.ids('--popup', 'crash-'+p.name, '--button', knopf), self.ids()), (['crash-'+p.name],)*2+(['redstone'],)*2)
            popups.karte_gefragt(self.orte, popups.PANNE).unlink()
        popups.redstone_gezeigt(self.orte).touch()
        for kennung in ('aspect', 'redstone'):
            popups.heute_merken(self.orte, kennung)
        self.ids('--popup', 'crash-'+p.name, '--button', 'no')
        self.assertEqual((self.ids(), popups.heute(self.orte), popups.karte_stand(self.orte)), ([], ['aspect', 'redstone'], ('', [])))         # mit der anderen Karte hat es nichts zu tun
        neu = self.sitzung(self.NACH(1), self.KNALL)
        self.assertEqual(self.ids(), ['crash-'+neu.name])
        popups.karte_merken(self.orte, 'crash-'+p.name)           # eine Antwort zu einem von frueher macht das nicht rueckgaengig, und umgekehrt
        self.assertEqual(self.ids(), ['crash-'+neu.name])
        self.assertEqual((self.ids('--popup', 'crash-'+neu.name, '--button', 'never'), popups.karte_stand(self.orte, popups.PANNE)[0], popups.karte_stand(self.orte)[0]), ([], 'never', ''))
        self.sitzung(self.NACH(2), self.KNALL)
        self.assertEqual(self.ids(), [])
        gut = self.sitzung(self.NACH(3))
        self.assertEqual(self.ids(), [popups.LANG+gut.name])          # und nach einer guten fragt die andere weiter

    def test_wer_es_selbst_schickt(self):
        """Mit "Share log…" im Fenster oder im Terminal: Dann fragt niemand mehr danach. In der Meldung steht, wie die Datei hineinkommt: Das Fenster hat sie schon kopiert"""
        davor, p = (self.sitzung(self.NACH(n), self.KNALL) for n in (0, 1))
        def teilen(welches, *worte):
            with mock.patch.object(starter.Orte, 'lesen', return_value=self.orte), contextlib.redirect_stdout(io.StringIO()) as aus:
                self.assertEqual(starter.main(['logs', 'share', str(welches), '--json', *worte]), 0)
            return json.loads(aus.getvalue())
        self.assertIn('**Please drag this file into this box before you send it:** `%s`' % davor.name, teilen(davor)['text'])
        self.assertEqual(self.ids(), ['crash-'+p.name])         # das war ein anderes
        z = teilen(p, '--copied')
        self.assertIn('**Please click into this box and press ⌘V before you send it: the log is copied already.** `%s`\n' % p.name, z['text'])
        self.assertIn('drag the file in: “Show in Finder” in HybridMac finds it', z['text'])
        self.assertIn('press ⌘V', urllib.parse.parse_qs(urllib.parse.urlsplit(z['issue']).query)['body'][0])
        self.assertRegex(z['title'], r'^Game closed by itself \(code 3\) on M\d')
        self.assertEqual(self.ids(), [])

    def test_wenn_der_mac_ausging(self):
        """Dann hat die Sitzung noch kein Log. Das Fenster holt es beim Oeffnen nach, mit dem Fortschritt, und fragt danach"""
        run = self.lauf(bilder=9000, name=self.NACH(0))
        (run/'Ende.json').unlink()
        start = json.loads((run/'Start.json').read_text())
        (run/'Start.json').write_text(json.dumps(dict(start, command=['x'], fassungen=dict(starter=dict(commit='', update='2026-12-30')))))
        def retten():
            with mock.patch.object(starter.Orte, 'lesen', return_value=self.orte), contextlib.redirect_stdout(io.StringIO()) as aus, mock.patch.object(wache, 'FUER_APP', False):
                self.assertEqual(starter.main(['logs', 'rescue', '--json']), 0)
            return [json.loads(z) for z in aus.getvalue().splitlines()]
        self.assertEqual((self.ids(), zustand(self.lage)['logs']['lost']), ([], True))
        with lauf.allein(self.orte):            # sie laeuft noch
            self.assertEqual((zustand(self.lage)['logs']['lost'], retten()), (False, []))
        zeilen = retten()
        self.assertEqual(([z['text'] for z in zeilen][:1], [z['art'] for z in zeilen].count('log')), (['Your last session was cut off. Checking what can be saved …'], 1))
        [p] = protokoll.alle(self.orte)
        self.assertEqual((self.ids(), zustand(self.lage)['logs']['lost'], self.karte()['ride']['what'], self.karte()['ride']['time']), (['crash-'+p.name], False, 'The Mac restarted', '6 min'))
        self.assertEqual(retten(), [])          # und ein zweites Mal gibt es nichts zu holen

    def test_die_bilder(self):
        """Jedes einmal, bevor eines wiederkommt, und es sind genau die, die die App zeichnen kann. Jede der zwei Karten hat ihre eigenen"""
        gesehen = []
        for i in range(36):
            log = 'hybridmac-log-202612%02d-%02d0000-hybrid-medium.zip' % (1+i//24, i % 24)
            gesehen.append(popups.karte_bild(log, popups.karte_stand(self.orte, popups.PANNE)[1], popups.PANNE))
            popups.karte_merken(self.orte, 'crash-'+log)
        self.assertEqual([sorted(gesehen[:18]), sorted(gesehen[18:])], [sorted(popups.PANNEN)]*2)
        self.assertFalse({*popups.PANNEN} & {*popups.BILDER} or [1 for a, b in zip(gesehen, gesehen[1:]) if a == b])
        app = ''.join((HIER.parent/'app'/n).read_text(encoding='utf-8') for n in ('TicketScenes.swift', 'CrashScenes.swift'))
        self.assertEqual([b for b in popups.PANNEN if 'func %s()' % b not in app or 'case "%s": c.%s()' % (b, b) not in app], [])


class MehrBilder(unittest.TestCase):
    """Das Fenster mit dem Tacho: AMD Redstone zeigt jetzt bis zu vier Bilder je echtem. Einmal je Mac, ab dem M3 und mit einem Schirm, der mehr als 60 Hz hat"""
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.d, self.fsr4 = to.redstone_ordner(Path(d.name).resolve()), ('', False)
        for p in (mock.patch.object(update, 'wartet', return_value=None), mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd share use aspect frames ride', popups.HZ: '120'}),
                  mock.patch.object(Lage, '_fsr4', lambda lage: self.fsr4)):
            p.start()
            self.addCleanup(p.stop)

    def mac(self, name='M5 Pro 24'):
        return Lage(Orte(dict(hybrid=dict(wine='/w')), self.d), dict(geraet=to.geraet(name), optionen={}))

    def fenster(self, name='M5 Pro 24', **wahl):
        return popups.mehr_bilder(self.mac(name), dict(o.STANDARD, console='s', **wahl))

    def test_was_darin_steht(self):
        z = self.fenster()
        self.assertEqual((z['id'], z['title'], z['points'], z['wait'], z['frames']['chosen'], z['frames']['name'], z['frames']['soon']),
                         ('more-pictures', 'AMD Redstone: now up to 4×', [], 0, '4', 'Frame multiplier', ['MetalFX with more than 2×', 'Coming soon!']))
        self.assertEqual([(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']], [('2', 'Use 2×', False, ''), ('3', 'Use 3×', False, ''), ('4', 'Use 4×', False, ''), ('no', 'Not now', False, '')])
        self.assertEqual([(w['id'], w['name'], w['real'], w['shown']) for w in z['frames']['values']], [('2', '2×', 27, 54), ('3', '3×', 26, 78), ('4', '4×', 26, 102)])
        self.assertTrue(all(2*w['real'] <= w['shown'] <= int(w['id'])*w['real'] for w in z['frames']['values']))
        self.assertIn('The controls still follow the real pictures.', z['text'])
        self.assertNotIn('nobody', z['text'])
        self.assertNotRegex(json.dumps(z), r"(?i)\b(we|us|our|ours|let's)\b")
        alt = self.fenster('M4 Max 48')         # dort hat es noch niemand gemessen, also 3× und ein Satz dazu
        self.assertEqual((alt['frames']['chosen'], 'nobody has measured it on an M4 Max yet' in alt['text']), ('3', True))

    def test_wer_es_sieht(self):
        for name, soll in (('M1 16', False), ('M2 Max 32', False), ('M3 Pro 18', True), ('M4 Max 48', True), ('M5 Pro 24', True), ('M6 Max 64', True), ('unknown', False)):
            self.assertEqual(self.fenster(name) is not None, soll, name)
        for hz, soll in (('60', False), ('', False), ('x', False), ('75', True), ('240', True)):
            with mock.patch.dict(os.environ, {popups.HZ: hz}):
                self.assertEqual(self.fenster() is not None, soll, hz)
        with mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd share use aspect'}):       # das Fenster von vor dem Update kann den Tacho nicht zeichnen
            self.assertIsNone(self.fenster())
        for art, mal, soll in (('redstone', '2', True), ('on', '2', True), ('off', '2', True), ('redstone', '3', False), ('on', '3', True)):
            self.assertEqual(self.fenster(frame_generation=art, frame_multiplier=mal) is not None, soll, (art, mal))
        self.assertIsNone(self.fenster(fsr4='off'))                         # dort geht Redstone nicht
        self.assertIsNone(popups.mehr_bilder(self.mac(), dict(o.STANDARD, version='original')))
        lage = self.mac()
        lage.merker['ohne_vielfaches'] = 'x'                                # eine Bruecke von frueher
        self.assertIsNone(popups.mehr_bilder(lage, dict(o.STANDARD)))

    def test_ohne_amds_dateien(self):
        """Der Knopf holt, was fehlt, und der Satz sagt, wo man es danach waehlt. Wer noch nie von Redstone gehoert hat, sieht zuerst das andere Fenster"""
        shutil.rmtree(self.d/'nur-lokal/redstone')
        for self.fsr4, titel in ((('', False), 'Get AMD Redstone'), (('Fehlt.', True), 'Get FSR 4 and Redstone')):
            lage = self.mac()
            z = popups.mehr_bilder(lage, dict(o.STANDARD, console='s'))
            self.assertEqual([(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']], [('get', titel, True, 'amd'), ('no', 'Not now', False, '')])
            self.assertIn('choose 3× or 4× on the tab Picture', z['text'])
        popups.format_gefragt(lage.orte).touch()
        ids = lambda: [f['id'] for f in popups.alle(self.mac(), dict(o.STANDARD, console='s'), None)]
        self.assertEqual(ids(), ['redstone'])
        popups.redstone_gezeigt(lage.orte).touch()
        self.assertEqual(ids(), ['more-pictures'])
        redstone_legen(self.d)                      # nur FSR 4 fehlt noch: Dafuer gibt es einen Knopf an seiner Stelle, und hier hilft er nicht
        self.assertEqual(ids(), [])

    def test_die_antwort(self):
        """Ein Knopf stellt genau zwei Dinge, "Not now" keines, und danach kommt es nie wieder. Auch nicht, wenn jemand 3× oder 4× selbst waehlt"""
        lage, datei = self.mac(), self.d/'auswahl.json'
        for merker in (popups.format_gefragt, popups.redstone_gezeigt):
            merker(lage.orte).touch()
        for knopf in ('2', '3', '4', 'no'):
            datei.write_text(json.dumps(dict(o.STANDARD, console='s', frame_generation='off')))
            [z] = zustand(self.mac())['popups']
            self.assertEqual(z['id'], 'more-pictures')
            nach = zustand(self.mac(), '--popup', z['id'], '--button', knopf)
            soll = dict(o.STANDARD, console='s', **(dict(frame_generation='off') if knopf == 'no' else dict(frame_generation='redstone', frame_multiplier=knopf)))
            self.assertEqual((nach['popups'], {n: w for n, w in json.loads(datei.read_text()).items() if n in soll}, zustand(self.mac())['popups']), ([], soll, []), knopf)
            popups.mehr_gezeigt(lage.orte).unlink()
        zustand(self.mac(), '--choice', json.dumps(dict(frame_generation='redstone', frame_multiplier='3')), '--save')
        self.assertTrue(popups.mehr_gezeigt(lage.orte).exists())


class OhneStrahlen(tp.MitLauf):
    """Nach drei oder mehr Aussetzern auf M3 und M4, bei denen Arbeit mit Strahlen verloren ging, bietet HybridMac einmal an, Raytracing auszuschalten"""
    def setUp(self):
        super().setUp()
        for p in (mock.patch.object(update, 'wartet', return_value=None), mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd share use ride'})):
            p.start()
            self.addCleanup(p.stop)
        self.lage = self.auf('Apple M4 Max', 1009)
        popups.redstone_gezeigt(self.orte).touch()
        popups.gefragt(self.orte).touch()

    def auf(self, chip, familie):
        return Lage(self.orte, dict(geraet=dict(chip=chip, familie=familie), optionen={}))

    def sitzung(self, name='20261224-100000-000001_Hybrid_1', **guard):
        p = Path(protokoll.packen(self.lauf(bilder=300, name=name), self.orte)['path'])
        self.war(p, **guard)
        return p

    def war(self, p, **guard):
        self.zip_aendern(p, lambda s, _: (s['settings'].update(raytracing='on'), s['guard'].update(dict(dropouts_survived=3, lost_with_rays=3, lost_without_rays=0, trial=''), **guard)))

    def ids(self, *worte, lage=None):
        return [z['id'] for z in zustand(lage or self.lage, *worte)['popups']]

    def test_was_darin_steht(self):
        p = self.sitzung(dropouts_survived=12, lost_with_rays=14)
        [z] = popups.alle(self.lage, o.STANDARD, None)
        self.assertEqual((z['id'], z['title'], z['advice'], z['wait'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']]),
                         ('dropouts', 'The graphics chip stopped 12 times', None, 0, [('use', 'Turn it off', True, ''), ('no', 'Leave it on', False, '')]))
        self.assertEqual(popups.knapp(z['points']), z['points'])           # passt ohne Rollen
        alles = z['title']+' '+z['text']+' '+' '.join(z['points'])
        self.assertRegex(alles, r'in your last session\. All of the work it lost had ray tracing in it\..* I cannot promise .*nobody has measured it yet')
        self.assertNotRegex(alles, r"(?i)\b(we|us|our|ours|let's|recommend\w*|fix\w*)\b")
        self.zip_aendern(p, lambda s, _: s['guard'].update(lost_without_rays=2))
        self.assertIn('. Most of the work it lost had ray', popups.alle(self.lage, o.STANDARD, None)[0]['text'])
        # Return drueckt den Knopf nicht, der etwas umstellt, und das Fenster sagt, dass es das kann
        self.assertIn('button.id == "use" ? nil', (HIER.parent/'app/Popups.swift').read_text(encoding='utf-8'))

    def test_wann_keines_kommt(self):
        p = self.sitzung()
        for guard in (dict(dropouts_survived=2), dict(lost_with_rays=2), dict(lost_without_rays=2), dict(trial='compare')):
            self.war(p, **guard)
            self.assertEqual(self.ids(), [], guard)
        self.war(p)
        self.assertEqual(self.ids(), ['dropouts'])
        for chip, familie in (*CHIPS.items(), *NEU.items(), *FREMD.items()):
            self.assertEqual(self.ids(lage=self.auf(chip, familie)), ['dropouts'] if familie == 1009 else [], chip)
        for alt in ('', 'amd', 'amd share'):            # ein Fenster von vor dem Update: Dort drueckte Return den Knopf
            with mock.patch.dict(os.environ, {popups.KNOEPFE: alt}):
                self.assertEqual(self.ids(), [])
        for wahl in (dict(raytracing='off'), dict(version='original')):
            self.assertEqual(popups.alle(self.lage, dict(o.STANDARD, **wahl), None), [], wahl)
        update.wartet.return_value = neues(titel=['Neu'])
        self.assertEqual(self.ids(), ['update'])        # das Update zuerst
        update.wartet.return_value = None
        with lauf.allein(self.orte):
            self.assertEqual(self.ids(), [])            # nie im Spiel
        for aendern in (lambda s: s['settings'].update(raytracing='off'), lambda s: s['guard'].pop('lost_with_rays')):        # ohne Strahlen gespielt; eine Fassung von frueher
            self.war(p)
            self.zip_aendern(p, lambda s, _: aendern(s))
            self.assertEqual(self.ids(), [])
        self.war(p)
        self.assertEqual(self.ids(), ['dropouts'])
        self.sitzung('20261224-120000-000001_Hybrid_1', dropouts_survived=0, lost_with_rays=0)
        self.assertEqual(self.ids(), [])                # es zaehlt nur die letzte

    def test_die_knoepfe(self):
        """"Leave it on" laesst alles, wie es ist, und "Turn it off" aendert nur Raytracing. Danach fragt es nie wieder"""
        self.sitzung()
        wahl = lambda: zustand(self.lage)['wish']       # was gespeichert ist, auch das, was auf diesem Mac gerade nicht geht
        popups.ohne_strahlen_gefragt(self.orte).touch()
        zustand(self.lage, '--choice', '{"fsr4": "on", "frame_generation": "on", "m5_shaders": "on", "draw_distance": 1.0}', '--save')
        vorher = wahl()
        for knopf, soll in (('no', vorher), ('use', dict(vorher, raytracing='off'))):
            popups.ohne_strahlen_gefragt(self.orte).unlink()
            self.assertEqual((self.ids(), self.ids(), vorher['raytracing']), (['dropouts'], ['dropouts'], 'on'))       # nur ansehen verbraucht nichts
            self.assertEqual((self.ids('--popup', 'dropouts', '--button', knopf), wahl()), ([], soll))
        zustand(self.lage, '--choice', '{"raytracing": "on"}', '--save')
        self.assertEqual((wahl()['raytracing'], self.ids()), ('on', []))

    def test_nie_mit_einem_anderen(self):
        """Es kommt allein und vor allem, was HybridMac sonst anbietet, aber nie gleich nach der Antwort auf ein anderes: Erst wenn die App das naechste Mal fragt"""
        self.sitzung()
        update.wartet.return_value = neues(titel=['Neu'])
        self.assertEqual(self.ids(), ['update'])
        update.wartet.return_value = None
        self.assertEqual((self.ids('--popup', 'update', '--button', 'later'), self.ids()), ([], ['dropouts']))
        popups.redstone_gezeigt(self.orte).unlink()
        popups.gefragt(self.orte).unlink()
        self.assertEqual((self.ids(), self.ids('--popup', 'dropouts', '--button', 'no')), (['dropouts'], ['redstone', 'm5_shaders']))
        for datei in (popups.redstone_gezeigt(self.orte), popups.gefragt(self.orte)):
            datei.touch()
        popups.ohne_strahlen_gefragt(self.orte).unlink()
        for spaeter in ('bessere', 'lange_sitzung'):
            with mock.patch.object(popups, spaeter, return_value=dict(id='better-light')):
                self.assertEqual((self.ids(), self.ids('--popup', 'dropouts', '--button', 'no'), self.ids()), (['dropouts'], [], ['better-light']), spaeter)
            popups.ohne_strahlen_gefragt(self.orte).unlink()
        self.assertEqual(popups.alle(mac('Apple M4 Max', 1009, self.orte.ordner, da=False), o.STANDARD, None), [])       # Setup ist nicht fertig

    def test_volle_platte(self):
        """Laesst sich die Antwort nicht festhalten, bekommt die App trotzdem ihren Stand"""
        self.sitzung()
        with mock.patch.object(Path, 'touch', side_effect=OSError(28, 'voll')):
            self.assertEqual(self.ids('--popup', 'dropouts', '--button', 'no'), [])
        self.assertEqual(self.ids(), ['dropouts'])


class Bessere(tp.MitLauf):
    """Das eine Fenster fuer alle, die noch genau die Einstellungen haben, die hier frueher empfohlen waren. Umgestellt wird nur mit dem Knopf"""
    # (Chip, Kerne, GB) -> (was sie hatten, was jetzt kommt), und so viele Punkte stehen dann da
    WER = {('M3', 10, 16): ('metalfx', 'light'), ('M3 Pro', 14, 18): ('metalfx', 'light'), ('M4', 8, 16): ('metalfx', 'light'), ('M4', 10, 16): ('metalfx', 'light'), ('M4 Pro', 20, 24): ('metalfx', 'light'),
           ('M3 Max', 30, 36): ('metalfx-max', 'compact'), ('M3 Max', 40, 48): ('metalfx-max', 'standard'), ('M4 Max', 32, 36): ('metalfx-max', 'standard'), ('M3 Ultra', 60, 96): ('metalfx-max', 'standard'),
           ('M1', 8, 16): ('basic', 'basic-light'), ('M1 Pro', 16, 16): ('basic', 'basic-light'), ('M2 Pro', 19, 16): ('basic', 'basic-light'), ('M5', 8, 16): ('compact', 'light'), ('M5', 10, 24): ('compact', 'light')}
    NIE = {('M1 Max', 24, 32): 'basic', ('M2 Max', 38, 32): 'basic', ('M5 Pro', 16, 24): 'standard', ('M5 Max', 40, 64): 'max', ('M6', 12, 16): 'compact'}

    def setUp(self):
        super().setUp()
        for p in (mock.patch.object(update, 'wartet', return_value=None), mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd share use ride'}), mock.patch.object(popups, 'dieses_update', lambda: '2026-12-30'), mock.patch.object(popups, 'JE_TAG', 99)):       # wie viele an einem Tag: ZweiAmTag
            p.start()
            self.addCleanup(p.stop)
        d = self.orte.ordner/'nur-lokal'
        for teil in ('fsr4/src', 'fsr4/build'):
            (d/teil).mkdir(parents=True, exist_ok=True)
        (d/'titel.toml').touch()
        popups.redstone_gezeigt(self.orte).touch()          # diese kaemen sonst zuerst
        popups.dazu_merken(popups.statt_gesagt(self.orte), popups.STATT+'missing')
        popups.gefragt(self.orte).touch()

    def mac(self, chip, kerne, gb, fsr4=True):
        lage = Lage(self.orte, dict(geraet=to.von_chip(chip, kerne, gb), optionen={}))
        lage._fsr4 = lambda: ('', False) if fsr4 else ('Not on this Mac yet.', True)
        lage.merker['groessen_klein'] = ''        # sein Programm kennt die kleinen Groessen
        return lage

    def wahl(self, kennung, **mehr):
        w = dict(profile.anwenden(kennung, o.STANDARD), **mehr)
        self.orte.ordner.mkdir(parents=True, exist_ok=True)
        (self.orte.ordner/'auswahl.json').write_text(json.dumps(w))
        return w

    def test_wer_es_sieht(self):
        for (chip, kerne, gb), (alt, neu) in self.WER.items():
            lage, w = self.mac(chip, kerne, gb), self.wahl(alt)
            [z] = popups.alle(lage, w, None)
            self.assertEqual((z['id'], z['title'], z['advice'], z['wait'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']]),
                             ('better-'+neu, 'I have %s settings for your %s' % ('new' if neu == 'standard' else 'faster', chip), None, 0,
                              [('use', 'Use them', True, ''), ('no', 'Keep mine', False, '')]), chip)
            self.assertEqual(popups.knapp(z['points']), z['points'], 'es passt nicht ohne Rollen')
            alles = ' '.join([z['title'], z['text'], *z['points']])
            self.assertNotRegex(alles, r"(?i)\b(we|us|our|ours|let's)\b")
            # Es nennt jede Einstellung, die sich aendert, und keine andere
            a, b = (profile.PROFILE[k]['settings'] for k in (alt, neu))
            self.assertEqual({n for n in a if a[n] != b[n]}, {n for n, wort in (('console', 'Series S instead of Series X'), ('fsr4', 'FSR 4 instead of MetalFX'), ('inner', 'ered at 960 × 544 instead of 1280 × 720')) if wort in alles})
            self.assertIn('To go back: "%s" on the tab Game' % profile.name(alt), alles)
            self.assertEqual('nobody has measured' in alles.lower(), 'light' in neu, 'gerechnet ist gerechnet')
            # Eigene Einstellungen, das Original, und wer es schon hat: nichts
            for anders in (dict(traffic=0.55), dict(inner='1120x624'), dict(fsr4='off' if a['fsr4'] == 'on' else 'on'), dict(version='original'), b):
                self.assertEqual(popups.alle(lage, dict(w, **anders), None), [], (chip, anders))
        for wer, alt in self.NIE.items():
            self.assertEqual(popups.alle(self.mac(*wer), self.wahl(alt), None), [], wer)
        self.assertEqual({(profile.fruehere(to.von_chip(*k)), v[1]) for k, v in to.CHIPS.items() if v[0] != v[1]}, {*popups.NEUES}, 'jeder Wechsel hat seinen Text')

    def test_die_antwort(self):
        """Ansehen aendert nichts. "Keep mine" auch nicht, und danach fragt niemand mehr. "Use them" stellt nur um, was zum Profil gehoert"""
        for (chip, kerne, gb), (alt, neu) in self.WER.items():
            lage, eigen = self.mac(chip, kerne, gb), dict(hud='off', controller='xbox', mouse='off', anti_lag='off')
            for knopf in ('no', 'use'):
                w, merker = self.wahl(alt, **eigen), popups.bessere_gefragt(self.orte)
                merker.unlink(missing_ok=True)
                ids = lambda *worte: (lambda z: ([f['id'] for f in z['popups']], z['wish'], z['profile'], z['recommended']))(zustand(lage, *worte))
                self.assertEqual((ids(), ids(), merker.exists()), (([('better-'+neu)], w, alt, neu),)*2+(False,))
                soll = dict(w, **profile.PROFILE[neu]['settings']) if knopf == 'use' else w
                self.assertEqual((ids('--popup', 'better-'+neu, '--button', knopf), ids()), (([], soll, neu if knopf == 'use' else alt, neu),)*2, (chip, knopf))
                self.assertEqual((json.loads((self.orte.ordner/'auswahl.json').read_text()), merker.read_text()), (soll, 'better-%s\n' % neu))
        self.assertEqual([popups.stellt_ein(*x) for x in (('better-light', 'no'), ('better-weg', 'use'), ('better-fsr4', 'use'), (None, None), ('light', 'use'))], [{}]*5)
        self.assertEqual(popups.stellt_ein('m5_shaders', 'on'), popups.STELLT_EIN['m5_shaders', 'on'])

    def test_erst_fsr4_holen(self):
        """Fehlt nur FSR 4, stellt niemand etwas um: Der Knopf holt es, und erst danach fragt das andere Fenster. Mit MetalFX und weniger als 1280x720 spielt so niemand"""
        for (chip, kerne, gb), (alt, neu) in self.WER.items():
            ohne, mit, w = self.mac(chip, kerne, gb, fsr4=False), self.mac(chip, kerne, gb), self.wahl(alt)
            popups.bessere_gefragt(self.orte).unlink(missing_ok=True)
            if alt == 'basic':              # hier gehoert FSR 4 nicht dazu
                self.assertEqual([f['id'] for f in popups.alle(ohne, w, None)], ['better-'+neu])
                continue
            if w['fsr4'] == 'on':           # auf dem M5 ist es schon gewaehlt: Sobald es da ist, gilt es, und dann kommt das andere Fenster
                self.assertEqual((popups.alle(ohne, w, None), [f['id'] for f in popups.alle(mit, w, None)]), ([], ['better-'+neu]))
                continue
            [z] = popups.alle(ohne, w, None)
            self.assertEqual((z['id'], z['title'], [(b['id'], b['main'], b['go']) for b in z['buttons']]), ('better-fsr4', 'I recommend FSR 4 for your %s now' % chip, [('get', True, 'amd'), ('no', False, '')]))
            self.assertRegex(z['buttons'][0]['title'], '^Get FSR 4')
            self.assertEqual(popups.knapp(z['points']), z['points'])
            with mock.patch.dict(os.environ, {popups.KNOEPFE: 'share'}):
                self.assertEqual(popups.alle(ohne, w, None), [])           # das Fenster von frueher kennt den Knopf nicht
            nach = zustand(ohne, '--popup', 'better-fsr4', '--button', 'get')
            self.assertEqual((nach['popups'], nach['wish'], zustand(ohne)['popups'], [f['id'] for f in zustand(mit)['popups']]), ([], w, [], ['better-'+neu]))
        self.assertEqual(popups.alle(self.mac('M4', 10, 16, fsr4=False), self.wahl('light'), None), [])

    def test_nur_ein_nein(self):
        """Wer die neuen Einstellungen abgelehnt hat, wird auch dann nicht noch einmal gefragt, wenn FSR 4 spaeter fehlt, etwa nach "Go back to previous version". Umgekehrt schon: "Not now"
        hiess dort nur, FSR 4 jetzt nicht zu holen"""
        for wer, (alt, neu) in self.WER.items():
            if 'metalfx' not in alt:
                continue
            popups.bessere_gefragt(self.orte).unlink(missing_ok=True)
            self.wahl(alt)
            ids = lambda fsr4, *worte: [f['id'] for f in zustand(self.mac(*wer, fsr4=fsr4), *worte)['popups']]
            self.assertEqual((ids(False), ids(True), ids(True, '--popup', 'better-'+neu, '--button', 'no'), ids(True), ids(False)), (['better-fsr4'], ['better-'+neu], [], [], []), wer)
            popups.bessere_gefragt(self.orte).unlink()
            self.assertEqual((ids(False, '--popup', 'better-fsr4', '--button', 'no'), ids(False), ids(True)), ([], [], ['better-'+neu]), wer)

    def test_wer_es_gerade_selbst_waehlt(self):
        """Wer nach dem Update das fruehere Profil anklickt oder seine Werte einzeln zurueckstellt, hat gewaehlt. Sonst ginge gleich darauf das Fenster auf, das davon abraet"""
        for wer, (alt, neu) in self.WER.items():
            a, b = (profile.PROFILE[k]['settings'] for k in (alt, neu))
            einzeln = json.dumps({n: a[n] for n in a if a[n] != b[n]})
            for vorher, worte in ((neu, ('--profile', alt)), (neu, ('--choice', einzeln)), ('max', ('--profile', alt))):
                popups.bessere_gefragt(self.orte).unlink(missing_ok=True)
                self.wahl(vorher)
                z = zustand(self.mac(*wer), *worte, '--save')
                self.assertEqual((z['profile'], z['popups'], zustand(self.mac(*wer))['popups']), (alt, [], []), (wer, vorher))
            # Wer es schon vorher hatte und etwas anderes umstellt, hat dazu nichts gesagt. Und wer waehlt, was ohne FSR 4 empfohlen ist, hoert weiter, was es mit FSR 4 waere
            popups.bessere_gefragt(self.orte).unlink()
            self.wahl(alt)
            self.assertEqual([f['id'] for f in zustand(self.mac(*wer), '--choice', '{"controller": "xbox"}', '--save')['popups']], ['better-'+neu], wer)
            if 'metalfx' in alt:
                self.wahl('max')
                self.assertEqual([f['id'] for f in zustand(self.mac(*wer, fsr4=False), '--profile', alt, '--save')['popups']], ['better-fsr4'], wer)

    def test_wer_noch_nie_gespielt_hat(self):
        """Ohne gespeicherte Einstellung gibt es nichts von frueher. Ein neuer Spieler ohne FSR 4 las sonst, er spiele mit den Einstellungen, die hier bisher empfohlen waren"""
        for wer in self.WER:
            for fsr4 in (True, False):
                self.assertFalse((self.orte.ordner/'auswahl.json').exists())
                self.assertEqual(zustand(self.mac(*wer, fsr4=fsr4))['popups'], [], (wer, fsr4))

    def test_das_fenster_von_vorher(self):
        """Nach einem Update ist manchmal noch das alte offen, und dort drueckt Return auch "Use them". Dann wartet die Frage auf das neue Fenster, unbeantwortet"""
        lage = self.mac('M4 Pro', 16, 24)
        self.wahl('metalfx')
        for kennt, ids in (('', []), ('amd', []), ('amd share', []), ('amd share use', ['better-light'])):
            with mock.patch.dict(os.environ, {popups.KNOEPFE: kennt}):
                self.assertEqual(([f['id'] for f in zustand(lage)['popups']], popups.bessere_gefragt(self.orte).exists()), (ids, False), kennt)
        app = (HIER.parent/'app/Popups.swift').read_text(encoding='utf-8')
        self.assertIn('.keyboardShortcut(!awake || button.go == "share" || button.id == "use" ? nil : ', app)

    def test_jede_zahl_sagt_woher_sie_kommt(self):
        """Gemessen, gerechnet oder geschaetzt: Das steht im selben Satz wie die Zahl. Nur wie viele Pixel es weniger sind, ist keine Messung"""
        zahl, woher = re.compile(r'\d[\d.]* (%|more|frames)'), re.compile(r'[Mm]easured|calculated|estimate')
        for paar, (_, punkte) in popups.NEUES.items():
            saetze = [s for p in punkte for s in re.split(r'(?<=\.) ', p) if zahl.search(s) and 'fewer pixels' not in s]
            self.assertTrue(saetze, paar)
            for s in saetze:
                self.assertRegex(s, woher, paar)

    def test_wer_im_spiel_einen_anderen_hochrechner_gewaehlt_hat(self):
        """Unter F10 geht "spatial" oder "bilinear" FSR 4 und MetalFX vor. Das ist eine eigene Wahl: Gefragt wird nicht, und "FSR 4 stays on" waere falsch. Mit "default" dort ist es wieder wie zuvor"""
        for (chip, kerne, gb), (alt, neu) in self.WER.items():
            for ohne in (False, True):
                lage, w = self.mac(chip, kerne, gb, fsr4=not ohne), self.wahl(alt)
                vorher = [f['id'] for f in popups.alle(lage, w, None)]
                for upscaler in ('spatial', 'bilinear'):
                    (self.orte.ordner/'f10.json').write_text(json.dumps(dict(lines=dict(upscaler=upscaler), beside=dict(upscaler=w['fsr4']))))
                    self.assertEqual(popups.alle(lage, w, None), [], (chip, upscaler))
                (self.orte.ordner/'f10.json').write_text(json.dumps(dict(lines=dict(present_filter='linear'), beside={})))
                self.assertEqual([f['id'] for f in popups.alle(lage, w, None)], vorher)
                (self.orte.ordner/'f10.json').unlink()
            self.assertTrue(ohne or vorher, chip)

    def test_auch_der_andere_hinweis_bot_es_an(self):
        """Das Fenster mit AMD Redstone hat denselben Knopf. Wer dort geantwortet hat, wird nicht gleich noch einmal danach gefragt"""
        for wer, danach in ((('M4', 10, 16), ['better-fsr4']), (('M5 Pro', 16, 24), [])):
            popups.redstone_gezeigt(self.orte).unlink()
            popups.bessere_gefragt(self.orte).unlink(missing_ok=True)
            self.wahl(self.WER.get(wer, ('standard',))[0])
            ohne = self.mac(*wer, fsr4=False)
            self.assertEqual([f['id'] for f in zustand(ohne)['popups']], ['redstone'])
            self.assertEqual((zustand(ohne, '--popup', 'redstone', '--button', 'no')['popups'], zustand(ohne)['popups'], popups.bessere_beantwortet(self.orte)), ([], [], danach))

    def test_was_das_fenster_zu_redstone_verspricht(self):
        """Von selbst geht AMD Redstone nur in der Groesse an, in der es gespielt wurde. Mit Light auf dem einfachen M5 und mit Max auf dem M5 Max sagte das Fenster trotzdem, es laufe ab
        dem naechsten Start"""
        popups.redstone_gezeigt(self.orte).unlink()
        umstieg.groessen_merker(self.orte).touch()          # wie nach jedem Speichern
        redstone, verspricht = self.orte.ordner/'nur-lokal/redstone', 'When it is ready, HybridMac uses it from the next start on.'
        for wer, gespeichert, fsr4, an in ((('M5', 10, 16), None, True, False), (('M5', 10, 16), None, False, False), (('M5', 10, 16), 'compact', True, True), (('M5', 10, 16), 'light', True, False),
                                           (('M5 Pro', 16, 24), None, True, True), (('M5 Pro', 16, 24), None, False, True), (('M5 Max', 40, 64), None, True, False), (('M5 Max', 40, 64), 'standard', True, True),
                                           (('M6', 12, 16), None, True, True), (('M4 Pro', 16, 24), None, False, False), (('M4 Pro', 16, 24), 'metalfx', False, False)):
            (self.orte.ordner/'auswahl.json').unlink(missing_ok=True)
            if gespeichert:
                self.wahl(gespeichert)
            shutil.rmtree(redstone, ignore_errors=True)
            [z] = zustand(self.mac(*wer, fsr4=fsr4))['popups']
            self.assertEqual((z['id'], verspricht in z['points']), ('redstone', an), (wer, gespeichert, fsr4))
            redstone_legen(self.orte.ordner)
            self.assertEqual(zustand(self.mac(*wer))['choice']['frame_generation'], 'redstone' if an else 'off', (wer, gespeichert, fsr4))

    def test_nie_mit_einem_anderen(self):
        """Weder daneben noch gleich danach, und vor der Frage nach einer langen Sitzung"""
        lage = self.mac('M4 Pro', 16, 24)
        self.wahl('metalfx')
        ids = lambda *worte: [f['id'] for f in zustand(lage, *worte)['popups']]
        update.wartet.return_value = neues(titel=['Neu'])
        self.assertEqual(ids(), ['update'])
        update.wartet.return_value = None
        self.assertEqual((ids('--popup', 'update', '--button', 'later'), ids()), ([], ['better-light']))
        with mock.patch.object(popups, 'lange_sitzung', return_value=dict(id='long-session-x')):
            self.assertEqual((ids(), ids('--popup', 'better-light', '--button', 'no'), ids()), (['better-light'], [], ['long-session-x']))
        popups.bessere_gefragt(self.orte).unlink()
        with lauf.allein(self.orte):
            self.assertEqual(ids(), [])            # nie im Spiel
        self.assertEqual(popups.alle(Lage(Orte({}, self.orte.ordner), dict(geraet=lage.geraet, optionen={})), dict(o.STANDARD, **profile.PROFILE['metalfx']['settings']), None), [])      # Setup ist nicht fertig

    def test_wer_es_schon_gespielt_hat(self):
        """Liegt ein Log einer guten Sitzung oder eines Benchmarks mit einer der neuen Einstellungen da, kennt es der Spieler und will es nicht"""
        lage, w = self.mac('M4 Pro', 16, 24), self.wahl('metalfx')
        p = Path(protokoll.packen(self.lauf(bilder=300), self.orte)['path'])
        ids = lambda: [f['id'] for f in popups.alle(lage, w, None)]
        for einstellungen, ende, da in ((dict(w), 'normal', True), (dict(w, traffic=1.0), 'normal', True), (dict(w, fsr4='on'), 'normal', False), (dict(w, fsr4='on'), 'benchmark finished', False),
                                        (dict(w, inner='1120x624'), 'stopped by you', False), (dict(w, fsr4='on'), 'hang', True), (dict(w, fsr4='on'), 'error', True), ({}, 'normal', True)):
            self.zip_aendern(p, lambda s, _: s.update(settings=einstellungen, ended=ende))
            self.assertEqual(ids(), ['better-light']*da, (ende, da))
        p.write_bytes(p.read_bytes()[:99])
        self.assertEqual(ids(), ['better-light'])

    def test_zwischenbilder_bleiben(self):
        """Sie gehoeren zu keinem Profil, und der Knopf aendert nichts daran, was laeuft. Ohne FSR 4 machte Apple sie, auch wo noch AMD Redstone gespeichert war: Mit FSR 4 ginge sonst
        ungefragt Redstone an, das auf M3 und M4 mehr kostet. Und auf dem M5 ging es von selbst nur bei 1280x720 an: Dort bleibt es. Laeuft Redstone, sagt das Fenster, dass es in
        dieser Groesse noch niemand gespielt hat"""
        satz = 'AMD Redstone stays on. Nobody has played with it at this size yet.'
        for da in (True, False):
            if da:
                redstone_legen(self.orte.ordner)
            else:
                shutil.rmtree(self.orte.ordner/'nur-lokal/redstone')
            for wer, neu, gespeichert, laeuft, danach in (
                    (('M5', 10, 24), 'light', 'redstone', 'redstone', 'redstone'), (('M5', 10, 24), 'light', 'off', 'redstone', 'redstone'), (('M5', 10, 24), 'light', 'on', 'on', 'on'),
                    (('M4 Max', 32, 36), 'standard', 'redstone', 'on', 'on'), (('M4 Pro', 20, 24), 'light', 'redstone', 'on', 'on'), (('M3 Max', 30, 36), 'compact', 'redstone', 'on', 'on'),
                    (('M4 Pro', 20, 24), 'light', 'off', 'off', 'off')):
                if not da:              # was sich nicht machen laesst, macht MetalFX, und gespeichert bleibt der Wunsch
                    laeuft, danach = 'on' if laeuft == 'redstone' and gespeichert == 'redstone' else gespeichert.replace('redstone', 'on'), gespeichert
                popups.bessere_gefragt(self.orte).unlink(missing_ok=True)
                w = self.wahl(self.WER[wer][0], frame_generation=gespeichert)
                [z] = zustand(self.mac(*wer))['popups']
                self.assertEqual((z['id'], satz in z['points'], popups.knapp(z['points'])), ('better-'+neu, laeuft == 'redstone' and neu == 'light', z['points']), (da, wer, gespeichert))
                self.assertEqual(zustand(self.mac(*wer))['choice']['frame_generation'], laeuft, (da, wer, gespeichert))
                nach = zustand(self.mac(*wer), '--popup', 'better-'+neu, '--button', 'use')
                self.assertEqual((nach['choice']['frame_generation'], nach['wish']), (laeuft, dict(w, **profile.PROFILE[neu]['settings'], frame_generation=danach)), (da, wer, gespeichert))
                self.assertEqual(zustand(self.mac(*wer))['choice']['frame_generation'], laeuft, (da, wer, gespeichert))

    def test_volle_platte(self):
        self.wahl('metalfx')
        with mock.patch.object(Path, 'write_text', side_effect=OSError(28, 'voll')):
            popups.bessere_merken(self.orte, 'better-light')
        self.assertEqual([f['id'] for f in zustand(self.mac('M4', 10, 16))['popups']], ['better-light'])


MACBOOK, BREIT, FLACH = 'built-in 1512x982', 'external 3440x1440', 'external 1920x1080'


class Bildformat(unittest.TestCase):
    """Das eine Fenster mit den gezeichneten Schirmen: Wie soll das Bild den Schirm fuellen?"""
    NEIN = ('--popup', 'aspect', '--button', 'no')

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.d = Path(d.name).resolve()
        (self.d/'nur-lokal').mkdir()
        (self.d/'nur-lokal/titel.toml').touch()                  # Series X nimmt eine fremde Groesse nur mit den Angaben zum Spiel
        for p in (mock.patch.object(update, 'wartet', return_value=None), mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd aspect', bildformat.SCHIRME: MACBOOK})):
            p.start()
            self.addCleanup(p.stop)
        self.lage = self.mac()
        popups.redstone_gezeigt(self.lage.orte).touch()          # um Redstone geht es nur in test_reihenfolge

    def mac(self, chip='Apple M5 Pro', kann=True, **mehr):
        lage = mac(chip, CHIPS[chip], self.d, **mehr)
        lage.merker['bildformate'] = {'16x10', '21x9'} if kann else set()
        return lage

    def ids(self, *worte, lage=None):
        return [z['id'] for z in zustand(lage or self.lage, *worte)['popups']]

    def fenster(self, *schirme, lage=None, **mehr):
        with mock.patch.dict(os.environ, {bildformat.SCHIRME: ';'.join(schirme)}):
            return next((z for z in popups.alle(lage or self.lage, dict(o.STANDARD, **mehr), None) if z['id'] == 'aspect'), None)

    def dateien(self):
        return sorted(p.name for p in self.d.iterdir() if p.name not in ('redstone-gezeigt', 'nur-lokal', 'fenster-heute'))

    def auswahl(self):
        return json.loads((self.d/'auswahl.json').read_text())

    def test_was_darin_steht(self):
        """Mit dem Schirm eines MacBook zwei Bilder, mit einem breiten daneben drei, und vorgewaehlt ist, was den groessten fuellt. So hat es jemand abgesegnet. Die Saetze sagen, was man
        sieht, und einer darunter, was es kostet"""
        eins, zwei = ('On an M5 Pro, 16:10 takes about 1 ms longer per picture%s (calculated). A slower chip needs more.' % x for x in ('', ' and 21:9 about 3 ms'))
        z = self.fenster(MACBOOK)
        self.assertEqual((z['title'], z['text'], z['points'], z['advice'], z['wait']), ('How should the game fill your screen?', 'You can change this later on the tab Picture.', [], None, 0))
        self.assertEqual([(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']],
                         [('16x10', 'Use 16:10', True, ''), ('16x9', 'Use 16:9', False, ''), ('no', 'Keep 16:9', False, '')])
        self.assertEqual(z['shapes'], dict(screens=[dict(laptop=True, ratio=1.6)], chosen='16x10', note=eins, values=[
            dict(id='16x10', name='16:10', ratio=1.6, lead='Fills the whole screen', text='A ninth larger, with a tenth less at the sides.'),
            dict(id='16x9', name='16:9', ratio=16/9, lead="The game's own shape", text='Black bars stay above and below. It is less work for the graphics chip.')]))
        z = self.fenster(MACBOOK, BREIT)
        self.assertEqual([(b['title'], b['main']) for b in z['buttons']], [('Use 16:10', False), ('Use 16:9', False), ('Use 21:9', True), ('Keep 16:9', False)])
        self.assertEqual(z['shapes'], dict(screens=[dict(laptop=True, ratio=1.6), dict(laptop=False, ratio=64/27)], chosen='21x9', note=zwei, values=[
            dict(id='16x10', name='16:10', ratio=1.6, lead='Fills the MacBook', text='A ninth larger, with a tenth less at the sides. On the wide screen thick black bars stay.'),
            dict(id='16x9', name='16:9', ratio=16/9, lead="The game's own shape", text='Black bars stay on both screens. It is less work for the graphics chip.'),
            dict(id='21x9', name='21:9', ratio=64/27, lead='Fills the wide screen', text='A third more at the sides. On the MacBook thick black bars stay.')]))

    def test_auf_einem_imac(self):
        """Sein Schirm ist 16:9. Gefragt wird auch dort, hervorgehoben ist 16:9, und bei 16:10 stehen die Balken links und rechts und nicht oben und unten"""
        for schirm in ('built-in 2560x1440', 'external 1920x1080', 'built-in 2240x1260'):
            z = self.fenster(schirm)
            self.assertEqual([(b['title'], b['main']) for b in z['buttons']], [('Use 16:10', False), ('Use 16:9', True), ('Keep 16:9', False)])
            self.assertEqual((z['shapes']['screens'], z['shapes']['chosen'], [(w['lead'], w['text']) for w in z['shapes']['values']]), ([dict(laptop=False, ratio=16/9)], '16x9', [
                ('Narrower than 16:9', 'You see a tenth less at the sides. Thin black bars stay left and right.'),
                ('Fills the whole screen', "The game's own shape. It is less work for the graphics chip.")]))
        self.assertEqual([self.ids(*x) for x in ((), self.NEIN, ())], [['aspect'], [], []])

    def test_kosten(self):
        """Gerechnet fuer die innere Groesse, die eingestellt ist: Mehr Punkte kosten mehr. Die Zahlen dahinter stehen in bildformat.py"""
        def ms(**mehr):
            return [int(x) for x in re.findall(r'about (\d+) ms', self.fenster(MACBOOK, BREIT, **mehr)['shapes']['note'])]
        self.assertEqual([ms(output='1440p', inner=i) for i in ('960x544', '1280x720', '1472x828', '1664x936', '1920x1080')], [[1, 2], [1, 3], [1, 4], [2, 5], [2, 7]])
        # Zwei gibt es nur bei 16:9, die groesste und die des Spiels, zwei Drittel der Ausgabe. Jedes andere Format zeichnet dann weniger, und niemand sagt das Gegenteil. Bei 1080p nimmt das
        # Spiel selbst 1280 x 720
        for a, i, mehr in (('1440p', '2560x1440', False), ('4k', '2560x1440', False), ('1440p', 'game', False), ('4k', 'game', False), ('1080p', 'game', True), ('4k', '1920x1080', True)):
            for schirme in ([MACBOOK], [MACBOOK, BREIT], [FLACH]):
                z = self.fenster(*schirme, output=a, inner=i)['shapes']
                [satz] = [w['text'] for w in z['values'] if w['id'] == '16x9']
                self.assertEqual((bool(z['note']), 'less work' in satz, satz[-1]), (mehr, mehr, '.'), (a, i, schirme))

    def test_wenig_speicher(self):
        """Als Series S nimmt jedes andere Format mehr Speicher, und den hat ein Mac mit weniger als 24 GB vielleicht nicht. Dort ist 16:9 hervorgehoben, und der Grund steht dabei. Wer sie
        mit seiner Einstellung ohnehin schon braucht, liest davon nichts"""
        def satz(schirme):
            return ("On an M5 Pro, 16:10 takes about 1 ms longer per picture%s (calculated), here more. %s more memory. Your 16 GB can run out." % (
                (' and 21:9 about 3 ms', 'Both take') if BREIT in schirme else ('', '16:10 takes')))
        klein = self.mac()
        klein.geraet['ram_gib'] = 16
        for schirme in ([MACBOOK], [MACBOOK, BREIT]):
            for lage, mehr, knapp in ((klein, {}, True), (klein, dict(console='s'), True), (klein, dict(console='s', output='1440p'), False), (self.lage, dict(console='s'), False)):
                z = self.fenster(*schirme, lage=lage, **mehr)['shapes']
                self.assertEqual((satz(schirme) == z['note'], 'more memory' in z['note'], z['chosen']), (knapp, knapp, '16x9' if knapp else '21x9' if BREIT in schirme else '16x10'), (schirme, mehr))

    def test_welche_schirme(self):
        """Gefragt wird mit jedem Schirm, nur nicht, wenn niemand einen nennt. Breit ist einer ab 2,2, aussen und nicht gespiegelt. Gespiegelte und hochkant gestellte zaehlen erst, wenn es
        keinen anderen gibt"""
        gespiegelt, hoch, hochkant = BREIT+' mirrored', 'external 1920x1200', 'external 1440x3440'
        for schirme, soll in (([MACBOOK], '16x10'), ([MACBOOK, FLACH], '16x10'), ([MACBOOK, BREIT], '21x9'), ([BREIT, MACBOOK], '21x9'), ([BREIT], '21x9'), ([MACBOOK, gespiegelt], '16x10'),
                              ([MACBOOK, hochkant], '16x10'), ([hoch], '16x10'), ([FLACH, hoch], '16x10'), (['external 5120x1440'], '21x9'), (['external 2200x1000'], '21x9'), (['external 2199x1000'], '16x9'),
                              (['built-in 2240x1260'], '16x9'), (['built-in 2560x1440', FLACH], '16x9'), (['built-in 3440x1440'], '16x9'), ([FLACH], '16x9'), ([gespiegelt], '16x9'), ([hochkant], '16x10'), ([], None),
                              (['external 0x0'], None), (['external 3440 x 1440'], None), (['etwas'], None), (['built-in 1512x982 mirrored'], '16x10'), ([FLACH, gespiegelt], '16x9'), ([FLACH, hochkant], '16x9')):
            z = self.fenster(*schirme)
            self.assertEqual(z and (z['shapes']['chosen'], '21x9' in [w['id'] for w in z['shapes']['values']]), soll and (soll, soll == '21x9'), schirme)
        # Was nicht zaehlt, steht auch in keinem Satz: Neben dem MacBook ist da kein zweiter Schirm
        allein = self.fenster(MACBOOK)['shapes']
        for daneben in (gespiegelt, 'external 1920x1080 mirrored', hochkant, 'external 1080x1920'):
            self.assertEqual(self.fenster(MACBOOK, daneben)['shapes'], allein, daneben)
        # Gezeichnet werden hoechstens zwei, in ihrer Form. Auf 32:9 fuellt auch 21:9 nicht alles, und das steht da
        def gezeichnet(*schirme):
            return [(s['laptop'], round(s['ratio'], 2)) for s in self.fenster(*schirme)['shapes']['screens']]
        self.assertEqual([gezeichnet(*x) for x in ([MACBOOK, FLACH], [BREIT, MACBOOK, hoch], [BREIT], [hoch, FLACH], [MACBOOK, 'external 5120x1440'], ['external 9000x1000'], [FLACH], [hochkant])],
                         [[(True, 1.6)], [(True, 1.6), (False, 2.37)], [(False, 2.37)], [(False, 1.6)], [(True, 1.6), (False, 3.56)], [(False, 3.6)], [(False, 1.78)], [(False, 1.25)]])
        self.assertEqual([self.fenster(*x)['shapes']['values'][-1] for x in (['external 5120x1440'], [MACBOOK, 'external 5120x1440'])], [
            dict(id='21x9', name='21:9', ratio=64/27, lead='Wider than 16:9', text='A third more at the sides. Thick black bars stay left and right.'),
            dict(id='21x9', name='21:9', ratio=64/27, lead='Wider than 16:9', text='A third more at the sides. On every screen thick black bars stay.')])
        with mock.patch.dict(os.environ):
            del os.environ[bildformat.SCHIRME]
            self.assertEqual((self.ids(), self.dateien()), ([], []))

    def test_nur_eines_davon(self):
        """Kann das Programm nur 16:10, steht 21:9 auch mit einem breiten Schirm nicht da, und umgekehrt. Kann es keines, fragt niemand"""
        for kann, schirme, soll in (({'16x10'}, [MACBOOK, BREIT], ['16x10', '16x9']), ({'16x10'}, [BREIT], ['16x10', '16x9']), ({'21x9'}, [MACBOOK, BREIT], ['16x9', '21x9']), ({'21x9'}, [MACBOOK], None), (set(), [MACBOOK, BREIT], None)):
            lage = self.mac()
            lage.merker['bildformate'] = kann
            z = self.fenster(*schirme, lage=lage)
            self.assertEqual(z and [w['id'] for w in z['shapes']['values']], soll, (kann, schirme))
            if z:
                self.assertEqual((z['shapes']['chosen'], '16:10' in z['shapes']['note'], '21:9' in z['shapes']['note']), ('21x9' if '21x9' in soll else '16x10' if MACBOOK in schirme else '16x9', '16x10' in soll, '21x9' in soll))

    def test_nur_was_wirklich_passt(self):
        """"Fills the whole screen" steht genau dort, wo hoechstens 2 % des Schirms schwarz bleiben. Einer mit 4:3 oder 3:2, so auch ein iPad, ist hoeher als 16:10: Dort werden die
        Balken nur kleiner, und die Zeichnung zeigt ihn in seiner Form, also mit ihnen"""
        for schirm in ('1920x1200', '2560x1600', '1680x1050', '2560x1080', '3440x1440', '3840x1600', '5120x2160', '5120x1440', '3840x2560', '2160x1440', '1600x1200', '1280x1024', '1366x1024', '1194x834'):
            b, h = map(int, schirm.split('x'))
            z = self.fenster('external '+schirm)['shapes']
            for w in z['values']:
                rest = 1-min(b/h/w['ratio'], w['ratio']*h/b)
                self.assertEqual(w['lead'] == 'Fills the whole screen', rest < .02, (schirm, w['name']))
                self.assertEqual('stay' in w['text'], rest >= .02, (schirm, w['name']))
            [gezeichnet] = z['screens']
            self.assertLess(abs(gezeichnet['ratio']*h/b-1), .02, schirm)
        hoch = self.fenster('external 1600x1200')['shapes']['values']
        self.assertEqual([(w['lead'], w['text']) for w in hoch], [('Larger than 16:9', 'A ninth larger, with a tenth less at the sides. Smaller black bars stay above and below.'),
                                                                  ("The game's own shape", 'Black bars stay above and below. It is less work for the graphics chip.')])
        ipad = self.fenster(MACBOOK, 'external 1366x1024')['shapes']
        self.assertEqual((ipad['screens'], [(w['lead'], w['text']) for w in ipad['values']]), ([dict(laptop=True, ratio=1.6)], [
            ('Fills the MacBook', 'A ninth larger, with a tenth less at the sides. On the squarer screen smaller black bars stay.'), ("The game's own shape", 'Black bars stay on both screens. It is less work for the graphics chip.')]))

    def test_saetze_stimmen(self):
        """Fuer jede Mischung von Schirmen: Balken nennt der Satz genau dort, wo welche bleiben, und "fills" nur, wo keine bleiben"""
        namen, voll = bildformat.NAMEN, bildformat.FUELLT
        for n in range(1, 7):
            for da in itertools.combinations(('macbook', 'high', 'square', 'wide', 'ultra', 'flat'), n):
                for k in o.FORMATE:
                    kurz, satz = bildformat.saetze(k, da)
                    fuellt, balken = {a for a in da if a in voll[k]}, {a for a in da if a not in voll[k]}
                    self.assertEqual('ars stay' in satz, bool(balken), (da, k, satz))
                    self.assertEqual(kurz.startswith('Fills'), bool(fuellt) and (k != '16x9' or not balken), (da, k))
                    if len(da) == 1 and balken:          # wo sie sind: Ist der Schirm breiter als das Bild, links und rechts
                        schirm = dict(macbook=1.6, high=1.6, square=1.34, wide=2.37, ultra=3.56, flat=16/9)[da[0]]
                        self.assertIn('left and right' if schirm > {'16x9': 16/9, '16x10': 1.6, '21x9': 64/27, '20x13': 20/13}[k] else 'above and below', satz, (da, k))
                    self.assertEqual('larger' in satz, k == '16x10' and bool({*da} & {'macbook', 'high', 'square'}), (da, k))      # auf einem mit 16:9 wird nichts groesser
                    for a in fuellt:
                        self.assertNotIn(namen[a], satz, (da, k))
                        self.assertNotRegex(satz, 'every screen(?! that is not 16:9)|all screens', (da, k))
                    self.assertTrue(len(kurz) <= 26 and len(satz) <= 114, (len(satz), satz))

    def test_einmal(self):
        """Ansehen schreibt nichts. Jede Antwort genuegt fuer immer. Wer es wegklickt, behaelt 16:9 und alles, wie es war"""
        for schirme in (MACBOOK, MACBOOK+';'+BREIT):
            with mock.patch.dict(os.environ, {bildformat.SCHIRME: schirme}):
                self.assertEqual((self.ids(), self.ids(), self.dateien()), (['aspect'],)*2+([],))
                self.assertEqual((self.ids(*self.NEIN), self.ids(), self.dateien()), ([], [], ['bildformat-gefragt']))
            (self.d/'bildformat-gefragt').unlink()
        vorher = dict(o.STANDARD, console='s', traffic=1.0, hud='bridge', controller='keyboard')
        for k in ('16x10', '16x9', '21x9'):
            (self.d/'auswahl.json').write_text(json.dumps(vorher))
            z = zustand(self.lage, '--popup', 'aspect', '--button', k)
            self.assertEqual((z['popups'], z['wish'], self.auswahl(), self.ids()), ([], dict(vorher, aspect=k), dict(vorher, aspect=k), []))
            (self.d/'bildformat-gefragt').unlink()
        self.assertEqual(self.ids(), [])                                                   # 21:9 ist gewaehlt: Da ist nichts mehr zu fragen

    def test_wer_neu_ist(self):
        """Wer hier noch nie etwas eingestellt hat, waehlt nur das Format. Holt Setup danach FSR 4, gilt ab da, was damit empfohlen ist, genau wie ohne diese Frage, und niemand bietet es ihm
        als etwas Neues an. Gespeichert wird alles erst mit dem ersten Start oder dem ersten Klick im Fenster"""
        popups.redstone_gezeigt(self.lage.orte).unlink()
        for teil in ('fsr4/src', 'fsr4/build'):
            (self.d/'nur-lokal'/teil).mkdir(parents=True)
        for wer, vorher, nachher in ((('M1', 8, 16), 'basic-light', 'basic-light'), (('M3 Pro', 18, 18), 'metalfx', 'light'), (('M4', 10, 16), 'metalfx', 'light'), (('M4 Max', 40, 64), 'metalfx-max', 'standard'),
                                     (('M5', 10, 16), 'compact', 'light'), (('M5 Pro', 16, 24), 'standard', 'standard')):
            for knopf_, form in (('16x10', '16x10'), ('16x9', '16x9'), ('no', '16x9')):
                def hier(fsr4):
                    lage = Lage(Orte(dict(hybrid=dict(wine='/w')), self.d), dict(geraet=to.von_chip(*wer), optionen={}))
                    lage.merker.update(bildformate={'16x10', '21x9'}, fsr4=('', False) if fsr4 else ('Not here yet.', True), groessen_klein='')
                    return lage
                ohne = zustand(hier(True))
                z = zustand(hier(False), '--popup', 'aspect', '--button', knopf_)
                self.assertEqual((z['profile'], z['wish']['aspect'], self.dateien()), (vorher, form, ['bildformat-gefragt']), (wer, knopf_))
                with mock.patch.dict(os.environ, {popups.KNOEPFE: 'amd use aspect'}), mock.patch.object(popups, 'JE_TAG', 99):
                    z = zustand(hier(True))
                self.assertEqual((z['profile'], z['wish'], [f['id'] for f in z['popups'] if f['id'].startswith(('better', 'aspect'))]),
                                 (nachher, dict(ohne['wish'], aspect=form, frame_generation='off' if form != '16x9' else ohne['wish']['frame_generation']), []), (wer, knopf_))
                starter.auswahl_merken(hier(True), starter.auswahl_lesen(hier(True)))
                self.assertEqual(self.auswahl(), z['wish'])
                for datei in self.dateien():
                    (self.d/datei).unlink()

    def test_zurueck_und_wieder_vor(self):
        """Eine Fassung von frueher kennt das Bildformat nicht und laesst es weg, sobald sie etwas speichert. Kommt jemand wieder nach vorn, gilt, was er zuletzt gewaehlt hat"""
        for wahl in (['16x10'], ['16x10', '16x9'], ['16x9', '21x9'], ['21x9', '16x10']):
            zustand(self.lage, '--choice', '{"hud": "off"}', '--save')
            for i, k in enumerate(wahl):
                zustand(self.lage, *('--popup', 'aspect', '--button', k) if not i else ('--choice', '{"aspect": "%s"}' % k, '--save'))
            frueher = {n: w for n, w in self.auswahl().items() if n != 'aspect'}
            (self.d/'auswahl.json').write_text(json.dumps(dict(frueher, hud='bridge')))
            z = zustand(self.lage)
            self.assertEqual((z['wish']['aspect'], z['wish']['hud'], z['popups']), (wahl[-1], 'bridge', []))
            if wahl[-1] != '16x9':
                zustand(self.lage, '--popup', 'memory-full-x', '--button', 'use')          # dieses Fenster stellt auf 16:9 zurueck, und auch das ist die letzte Wahl
                self.assertEqual((self.auswahl()['aspect'], (self.d/'bildformat-gefragt').read_text()), ('16x9', '16x9'))
                (self.d/'auswahl.json').write_text(json.dumps(frueher))
                self.assertEqual(zustand(self.lage)['wish']['aspect'], '16x9')
            (self.d/'bildformat-gefragt').write_text('4x3')             # etwas, das es nicht gibt, gilt nicht
            self.assertEqual((zustand(self.lage)['wish']['aspect'], self.ids()), ('16x9', []))
            (self.d/'bildformat-gefragt').unlink()

    def test_wer_schon_gewaehlt_hat(self):
        """Im Reiter oder im Terminal, auch 16:9. Eine andere Einstellung zaehlt nicht, ein Profil auch nicht"""
        self.assertEqual(self.ids('--choice', '{"hud": "off"}', '--save'), ['aspect'])
        self.assertEqual(self.ids('--profile', 'metalfx', '--save'), ['aspect'])
        self.ids('--choice', '{"aspect": "16x9"}')
        self.assertEqual(self.ids(), ['aspect'])                                           # das war nur zum Ansehen
        for k in ('16x9', '16x10'):
            self.assertEqual(self.ids('--choice', '{"aspect": "%s"}' % k, '--save'), [])
            self.assertEqual(self.ids('--choice', '{"aspect": "16x9"}', '--save'), [])
            (self.d/'bildformat-gefragt').unlink()
        self.assertEqual(self.ids(), ['aspect'])

    def test_erst_wenn_das_programm_es_kann(self):
        """Heute kann es keines: Niemand wird gefragt, und die Frage ist nicht verbraucht"""
        self.assertEqual((self.ids(lage=self.mac(kann=False)), self.dateien()), ([], []))
        (self.d/'nur-lokal/titel.toml').rename(self.d/'nur-lokal/weg')           # ohne die Angaben zum Spiel auch nicht. Als Series S braucht es sie nicht
        self.assertEqual([bool(self.fenster(MACBOOK, lage=self.mac(), console=k)) for k in 'xs'], [False, True])
        (self.d/'nur-lokal/weg').rename(self.d/'nur-lokal/titel.toml')
        self.assertEqual(self.ids(lage=self.mac()), ['aspect'])

    def test_das_fenster_von_vorher(self):
        """Gleich nach dem Update ist es noch offen. Es kann die Schirme nicht zeichnen und nennt sie nicht, also wartet die Frage auf das neue"""
        for alt in ('', 'amd', 'aspects'):
            with mock.patch.dict(os.environ, {popups.KNOEPFE: alt}):
                self.assertEqual((self.ids(), self.dateien()), ([], []))
        self.assertEqual(self.ids(), ['aspect'])

    def test_nur_in_ruhe(self):
        self.assertEqual(self.ids(lage=self.mac(da=False)), [])                            # Setup ist nicht fertig
        with lauf.allein(self.lage.orte):
            self.assertEqual(self.ids(), [])
        with mock.patch.object(wache, 'gesperrt', return_value='The graphics chip hung.'):
            self.assertEqual(self.ids(), [])
        self.assertEqual((self.fenster(MACBOOK, version='original'), self.ids()), (None, ['aspect']))         # das Original hat seine eigenen Einstellungen

    def test_reihenfolge(self):
        """Zuerst das Format, dann alles andere, gleich was jemand waehlt"""
        popups.redstone_gezeigt(self.lage.orte).unlink()
        with mock.patch.object(update, 'wartet', return_value=neues(titel=['Neu'])):
            lage = self.mac('Apple M4 Max')
            self.assertEqual(self.ids(lage=lage), ['aspect', 'redstone', 'm5_shaders', 'update'])
            self.assertEqual(self.ids('--popup', 'aspect', '--button', '16x10', lage=lage), ['redstone', 'm5_shaders', 'update'])
            self.assertEqual(self.ids('--choice', '{"aspect": "16x9"}', '--save', lage=lage), ['redstone', 'm5_shaders', 'update'])


class Native(unittest.TestCase):
    """Eine Fassung braucht neue Shader, bevor das Spiel startet. Das Fenster dazu kommt mit dem Stand der Shader und nicht mit den anderen: Ihn zu holen dauert ein, zwei Sekunden"""
    WARUM = 'Before you play, this Mac has to make new shaders. It takes about 3 min on this Mac.'

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.d = Path(d.name).resolve()
        self.lage = mac('Apple M5 Pro', 1010, self.d)
        p = mock.patch.object(update, 'wartet', return_value=None)
        p.start()
        self.addCleanup(p.stop)
        popups.redstone_gezeigt(self.lage.orte).touch()

    def fenster(self, **mehr):
        """Was die App auf  starter.py shaders status --json  bekommt, wenn die Werkstatt das sagt"""
        sie = dict(dict(art='status', noetig=True, warum=self.WARUM, fassung='f1', text='x'), **mehr)
        (self.d/'w.py').write_text('print(%r)' % json.dumps(sie))
        with mock.patch.object(werkstatt, 'DATEI', self.d/'w.py'), mock.patch.object(starter.Orte, 'lesen', return_value=self.lage.orte), contextlib.redirect_stdout(io.StringIO()) as aus:
            self.assertEqual(starter.main(['shaders', 'status', '--json']), int(sie['art'] == 'error'))
        [zeile] = aus.getvalue().splitlines()
        return json.loads(zeile)['popups']

    def ids(self, **mehr):
        return [z['id'] for z in self.fenster(**mehr)]

    def test_was_darin_steht(self):
        [z] = self.fenster()
        self.assertEqual((z['id'], z['title'], z['text'], z['points'], z['advice'], z['wait'], [(b['id'], b['title'], b['main'], b['go']) for b in z['buttons']]),
                         ('native-f1', 'Your Mac needs new shaders', self.WARUM, [], None, 0, [('now', 'Make native', True, 'native'), ('no', 'Not now', False, '')]))
        app = ''.join(p.read_text(encoding='utf-8') for p in (HIER.parent/'app').glob('*.swift'))
        self.assertEqual(app.count('if button.go == "native" { prepareShaders(all: true) }'), 1)

    def test_volle_platte(self):
        """Dann hilft der Knopf noch nicht. Es steht da, wie viel fehlt, und dass auch das Spiel Platz braucht"""
        [z] = self.fenster(hilft='platz', warum='Please free up 1.4 GB more.')
        self.assertEqual((z['text'], [(b['title'], b['main'], b['go']) for b in z['buttons']]), ('Please free up 1.4 GB more.'+werkstatt.SPIEL_AUCH, [('OK', True, '')]))

    def test_einmal_je_fassung(self):
        """Ansehen schreibt nichts, und eine Antwort genuegt, gleich welche. Pflicht bleibt es danach trotzdem. Die naechste Fassung und das naechste macOS fragen wieder"""
        vorher, wunsch = sorted(p.name for p in self.d.iterdir()), zustand(self.lage)['wish']
        self.assertEqual((self.ids(), self.ids(), sorted(p.name for p in self.d.iterdir())), (['native-f1'], ['native-f1'], sorted([*vorher, 'w.py'])))
        for fassung, knopf in (('f1', 'no'), ('f2', 'now'), ('f3', 'gibt es nicht')):
            self.assertEqual(self.ids(fassung=fassung), ['native-'+fassung])
            z = zustand(self.lage, '--popup', 'native-'+fassung, '--button', knopf)
            self.assertEqual(([x['id'] for x in z['popups']], z['wish'], (self.d/'auswahl.json').exists()), ([], wunsch, False))
            self.assertEqual(self.ids(fassung=fassung), [])
        (self.d/'native-gezeigt').write_bytes(b'\xff')                 # nicht zu lesen: dann lieber noch einmal
        self.assertEqual(self.ids(), ['native-f1'])

    def test_ganz_volle_platte(self):
        """Geht nicht einmal der Vermerk noch darauf, antwortet der Kern trotzdem. Das Fenster fragt dann erst wieder, wenn jemand es neu oeffnet (app/Popups.swift, due)"""
        with mock.patch.object(Path, 'write_text', side_effect=OSError(28, 'No space left on device')):
            self.assertEqual(zustand(self.lage, '--popup', 'native-f1', '--button', 'no')['popups'], [])
        self.assertEqual(self.ids(hilft='platz'), ['native-f1'])

    def test_wann_keines_kommt(self):
        """Es ist nicht Pflicht, die Werkstatt weiss nichts, sie arbeitet schon, oder Setup muss zuerst etwas richten: Das steht dann oben im Fenster, mit seinem Knopf"""
        for mehr in (dict(noetig=False), dict(noetig=False, warum=''), dict(art='error'), dict(laeuft=True), dict(hilft='setup')):
            self.assertEqual(self.fenster(**mehr), [], mehr)
        self.assertEqual(popups.alle(self.lage, o.STANDARD, None), [])      # und nie bei den anderen, die ohne die Werkstatt auskommen


class Fenster(tu.Basis):
    """Der ganze Weg eines Updates, so wie ihn die App geht: suchen, zeigen, antworten"""
    def setUp(self):
        super().setUp()
        self.lage = mac('Apple M4 Max', 1009, self.w/'heim')
        popups.gefragt(self.lage.orte).touch()
        for name in ('stand', 'wartet', 'spaeter'):         # sie sehen sonst in diesem Repo nach
            p = mock.patch.object(getattr(update, name), '__defaults__', (self.repo,))
            p.start()
            self.addCleanup(p.stop)

    def fenster(self, *worte):
        return [z['id'] for z in zustand(self.lage, *worte)['popups']]

    def veroeffentlichen(self, kennung, chips='all'):
        self.schreiben(self.w/'fern', tu.liste(tu.eintrag(kennung, kennung, chips=chips)), kennung)
        self.assertEqual(update.von_selbst(self.lage.orte, self.repo)['state'], 'new')

    def test_ein_update(self):
        self.assertEqual(self.fenster(), [])
        self.veroeffentlichen('2027-01-01')
        self.assertEqual((self.fenster(), self.fenster()), (['update'], ['update']))          # bis jemand antwortet
        with lauf.allein(self.lage.orte):                                                    # Spiel, Setup, Shader, Update
            self.assertEqual(self.fenster(), [])
        with mock.patch.object(wache, 'gesperrt', return_value='The graphics chip hung.'):
            self.assertEqual(self.fenster(), [])
        self.lage.orte.da = False
        self.assertEqual(self.fenster(), [])
        self.lage.orte.da = True
        for i, knopf in enumerate(('later', 'now', 'gibt es nicht'), 2):
            self.assertEqual((self.fenster('--popup', 'update', '--button', knopf), self.fenster()), ([], []))
            update.merken(self.lage.orte, looked=None)
            self.veroeffentlichen('2027-01-%02d' % i)                                       # ein weiteres Update meldet sich wieder
            self.assertEqual(self.fenster('--popup', 'gibt es nicht', '--button', 'later'), ['update'])
        update.merken(self.lage.orte, auto=False)
        self.assertEqual(self.fenster(), [])

    def test_die_antwort_aendert_keine_einstellung(self):
        self.veroeffentlichen('2027-01-01')
        self.fenster('--popup', 'update', '--button', 'now')
        self.assertFalse((self.w/'heim/auswahl.json').exists())
        self.fenster('--choice', '{"hud": "apple"}', '--save')
        vorher = (self.w/'heim/auswahl.json').read_bytes()
        self.fenster('--popup', 'update', '--button', 'later')
        self.assertEqual((self.w/'heim/auswahl.json').read_bytes(), vorher)


if __name__ == '__main__':
    unittest.main()
