# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Fenster, die von selbst aufgehen: was darin steht, fuer welchen Chip, wann und wie oft. Ohne Netz und ohne die App.
   /usr/bin/python3 -I -B test_popups.py"""
import contextlib
import io
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent), str(HIER.parents[1]/'update')]
import starter                                              # noqa: E402
import test_update as tu                                    # noqa: E402
import update                                               # noqa: E402
from kern import benchmark, lauf, optionen as o, popups, profile, wache      # noqa: E402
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

    def test_unsere_liste(self):
        """tools/update/changes.json selbst: So steht es in DEVELOPING.md, und jedes Update passt ganz ins Fenster, auf jedem Chip"""
        daten = json.loads((REPO/update.NEUES).read_text(encoding='utf-8'))
        self.assertEqual(set(daten), {'v', 'updates'})
        for x in daten['updates']:
            self.assertEqual((set(x), [set(c) for c in x['changes']], set(x['recommended'])), ({'id', 'changes', 'recommended'}, [{'text', 'chips'}]*len(x['changes']), {'chips', 'why'}))
            self.assertRegex(x['id'], r'^\d{4}-\d\d-\d\d(-([2-9]|[1-9]\d+))?$')
            for chips in [c['chips'] for c in x['changes']]+[x['recommended']['chips']]:
                self.assertTrue(chips == 'all' or set(chips) <= {'M1', 'M2', 'M3', 'M4', 'M5'}, chips)
            for text in [c['text'] for c in x['changes']]+[x['recommended']['why']]:
                self.assertTrue(text == update.fremd(text) and len(text) < 140 and text[-1] == '.', text)
            for chip in (*CHIPS, *NEU, *FREMD):
                self.assertEqual(sorted(self.fenster(chip, neues(x))[0]), sorted(c['text'] for c in x['changes']), 'es passt nicht alles hinein')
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
        self.assertRegex(z['text']+' '.join(z['points']), 'M3/M4 Experimental Shader Speedup.*We recommend it for M3 and M4.*Nobody has tested it on your chip.*Medium.*screenshot.*restart the Mac.*turns itself off.*6 GB')

    def test_nicht_jetzt(self):
        """Eine Antwort genuegt fuer immer, und sie stellt nichts ein"""
        self.assertEqual((self.ids(), self.ids(), [p.name for p in self.d.iterdir()]), (['m5_shaders'],)*2+([],))        # nur ansehen schreibt nichts
        self.assertEqual((self.ids(*self.NEIN), self.ids(), [p.name for p in self.d.iterdir()]), ([], [], ['m5-gefragt']))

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
