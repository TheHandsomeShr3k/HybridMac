# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Updates mit oertlichen Test-Repos, ohne Netz und ohne echten Bau: neu, nichts Neues, kein Netz, kein Zugang, eigene
Aenderung, abgebrochener Bau, Fassung ohne Schutz, neuer Shader-Schluessel, Rueckweg, die Suche von selbst, das Original daneben,
Zusammenfuehren zur Probe.
   /usr/bin/python3 -I -B test_update.py [Klasse]"""
import contextlib
import hashlib
import http.server
import io
import json
import os
import re
import shutil
import signal
import subprocess as sp
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent), str(HIER.parents[1]/'update')]
import update                                              # noqa: E402
from bausteine import bruecke_bauen                        # noqa: E402
from kern import lauf, original                            # noqa: E402
from kern.orte import SCHUTZ, Orte                         # noqa: E402

# Spielt tools/einrichten/einrichten.py mit denselben Befehlen und Antworten. "baustoff" im Repo sagt, was beim Bau passiert.
EINRICHTEN = r'''
import json, os, shutil, subprocess, sys
from pathlib import Path
hier = Path(__file__).resolve().parents[2]
heim = Path(os.environ['WINMAC_HYBRID_PFADE']).parent
art, _, schluessel = (hier/'baustoff').read_text().strip().partition(' ')
pfade = json.loads((heim/'pfade.json').read_text())
if sys.argv[1] == 'umschalten':
    pfade['fassung'] = sys.argv[2]
    (heim/'pfade.json').write_text(json.dumps(pfade))
    print(json.dumps(dict(v=1, art='done', text='switched', shaders_again=False)))
    sys.exit()
print(json.dumps(dict(v=1, art='progress', text='Building', fertig=1, gesamt=2)), flush=True)
if art == 'frage':
    print(json.dumps(dict(v=1, art='question', id='crates', text='May Cargo load 22 MB from crates.io?')), flush=True)
    if sys.stdin.readline().strip() != 'yes':
        print(json.dumps(dict(v=1, art='you', text='Nothing was downloaded. This step needs your yes.')))
        sys.exit(4)
if art == 'kaputt':
    print(json.dumps(dict(v=1, art='error', text='The build failed: cargo.')))
    sys.exit(1)
if art == 'langsam':
    (heim/'baut').write_text(str(os.getpid()))
    __import__('time').sleep(3)
commit = subprocess.run(['/usr/bin/git', 'rev-parse', 'HEAD'], cwd=hier, capture_output=True, text=True).stdout.strip()[:12]
f = heim/'fassungen'/commit
(f/'bruecke-arm/aarch64-unix').mkdir(parents=True)
(f/'winmac.exe').write_text('exe')
shutil.copy(heim/('ohne.so' if art == 'schutzlos' else 'mit.so'), f/'bruecke-arm/aarch64-unix/winmac_metal.so')
nr = len(list((heim/'fassungen').iterdir()))
(f/'fassung.json').write_text(json.dumps(dict(commit=commit, gebaut='2026-12-24T10:0%d' % nr, shader_schluessel=schluessel)))
print(json.dumps(dict(v=1, art='done', id=commit, text='built')))
'''


def git(ort, *worte):
    return sp.run(['/usr/bin/git', '-c', 'user.name=t', '-c', 'user.email=t@localhost', '-c', 'init.defaultBranch=main', '-c', 'commit.gpgsign=false',
                   '-C', str(ort), *worte], check=True, capture_output=True, text=True).stdout.strip()


class Basis(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        w = self.w = Path(d.name).resolve()
        for name in ('fern', 'heim'):
            (w/name).mkdir()
        git(w/'fern', 'init', '-q')
        self.schreiben(w/'fern', {'baustoff': 'gut key1', 'tools/einrichten/einrichten.py': EINRICHTEN}, 'Erster Stand')
        git(w, 'clone', '-q', str(w/'fern'), str(w/'repo'))
        self.repo = w/'repo'
        bruecke_bauen(w/'heim/mit.so', 'arm64')
        bruecke_bauen(w/'heim/ohne.so', 'arm64', SCHUTZ[:1])
        (w/'heim/pfade.json').write_text('{"v": 1}')
        self.orte = Orte.lesen(w/'heim/pfade.json')
        self.sagt = []
        # Nur hier duerfen es oertliche Ordner statt github.com sein
        for name, wert in (('EIGENE_ADRESSE', re.compile('.*')), ('NUR', ('-c', 'protocol.file.allow=always')),
                           ('BASIS', dict(update.BASIS, upstream=str(w/'original'))), ('melden', lambda art, text, **m: self.sagt.append(dict(m, art=art, text=text)))):
            alt = getattr(update, name)
            setattr(update, name, wert)
            self.addCleanup(setattr, update, name, alt)

    @staticmethod
    def schreiben(ort, dateien, betreff):
        for name, text in dateien.items():
            (ort/name).parent.mkdir(parents=True, exist_ok=True)
            (ort/name).write_text(text)
        git(ort, 'add', '-A')
        git(ort, 'commit', '-q', '-m', betreff)

    def fassung(self):
        return json.loads((self.w/'heim/pfade.json').read_text()).get('fassung', '')


class Eigenes(Basis):
    def test_nichts_neues_und_dann_neu(self):
        self.assertEqual(update.nachsehen(self.repo)['state'], 'current')
        self.schreiben(self.w/'fern', {'a': '1'}, 'Zweiter Stand')
        self.schreiben(self.w/'fern', {'a': '2'}, 'Boese \x1b[31mFarbe\x07')
        z = update.nachsehen(self.repo)
        self.assertEqual((z['state'], z['count']), ('new', 2))
        self.assertEqual(z['subjects'][1], 'Zweiter Stand')
        self.assertNotRegex(z['subjects'][0], r'[\x00-\x1f]')
        self.assertFalse((self.repo/'a').exists())          # nachsehen veraendert nichts

    def test_eigene_aenderung_wird_nicht_ueberschrieben(self):
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        (self.repo/'baustoff').write_text('von Hand')
        self.assertEqual(update.nachsehen(self.repo)['state'], 'local')
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 1)
        self.assertEqual((self.repo/'baustoff').read_text(), 'von Hand')
        self.assertFalse((self.w/'heim/fassungen').exists())

    def ohne_git(self, name, zip=True):
        """Der heutige Stand als Ordner ohne Git-Daten: so, wie GitHub ihn als ZIP verpackt, oder einfach kopiert"""
        o = self.w/name
        o.mkdir()
        if zip:
            tar = sp.run(['/usr/bin/git', '-C', str(self.w/'fern'), 'archive', 'HEAD'], check=True, capture_output=True).stdout
            sp.run(['/usr/bin/tar', '-x', '-C', str(o)], input=tar, check=True)
        else:
            sp.run(['/bin/cp', '-R', str(self.w/'fern')+'/', str(o)], check=True)
            sp.run(['/bin/rm', '-rf', str(o/'.git')], check=True)
        return o

    def test_ordner_ohne_git(self):
        """Als ZIP geladen oder kopiert: Update holt die Git-Daten nach einer Frage. Eigene Dateien bleiben, geaenderte auch."""
        self.schreiben(self.w/'fern', {'.gitattributes': update.ARCHIV+' export-subst\n', '.gitignore': 'aus/\n', update.ARCHIV: '$Format:%H %cs$\n',
                                       'install.sh': 'source=${WINMAC_HYBRID_SOURCE:-%s}\n' % (self.w/'fern'), 'a': '1'}, 'Verpackt')
        stand = git(self.w/'fern', 'rev-parse', 'HEAD')
        alles = lambda o: {p.relative_to(o).as_posix(): p.read_bytes() for p in o.rglob('*') if p.is_file() and '.git' not in p.relative_to(o).parts}
        for name, zip in (('als-zip', True), ('kopiert', False)):
            o = self.ohne_git(name, zip)
            self.assertEqual(update.archiv_stand(o)[0], stand if zip else '')
            self.assertEqual(update.stand(self.orte, o)['commit'], stand[:7] if zip else '')
            (o/'aus').mkdir()
            (o/'aus/gebaut').write_text('x')
            vorher, z = alles(o), update.nachsehen(o)
            self.assertEqual((z['state'], 'asks first' in z['text'], (o/'.git').exists()), ('new', True, False))
            with mock.patch.object(update, 'fragen', lambda k, t: False), self.assertRaisesRegex(update.Kein, 'Nothing was downloaded'):
                update.einbauen(self.orte, repo=o)
            self.assertEqual((alles(o), sorted(p.name for p in o.iterdir() if p.name.startswith('.git-'))), (vorher, []))
            gefragt = []
            with mock.patch.object(update, 'fragen', lambda k, t: gefragt.append((k, t)) or True):
                self.assertEqual(update.einbauen(self.orte, repo=o), 0, self.sagt)
            self.assertEqual((len(gefragt), gefragt[0][0], 'MB' in gefragt[0][1], self.sagt[-1]['state']), (1, 'git-data', True, 'current'))
            self.assertEqual((git(o, 'rev-parse', 'HEAD'), git(o, 'status', '--porcelain'), git(o, 'symbolic-ref', '--short', 'HEAD')), (stand, '', 'main'))
            self.assertEqual({k: v for k, v in alles(o).items() if k != update.ARCHIV}, {k: v for k, v in vorher.items() if k != update.ARCHIV})
            self.assertEqual(update.nachsehen(o)['state'], 'current')
        geaendert, fremd = self.ohne_git('zip-geaendert'), self.ohne_git('kopie-geaendert', False)
        for o in (geaendert, fremd):
            (o/'a').write_text('von Hand')
            (o/'mein.txt').write_text('meins')
        with mock.patch.object(update, 'fragen', lambda k, t: True):
            update.anschliessen(geaendert)                                       # der Commit steht im ZIP, also bleibt die Aenderung als Aenderung stehen
            with self.assertRaisesRegex(update.Kein, 'differ from every published version'):
                update.anschliessen(fremd)
        self.assertEqual((git(geaendert, 'rev-parse', 'HEAD'), git(geaendert, 'status', '--porcelain').splitlines()), (stand, ['M a', '?? mein.txt']))
        for o in (geaendert, fremd):
            self.assertEqual(((o/'a').read_text(), (o/'mein.txt').read_text(), [p.name for p in o.iterdir() if p.name.startswith('.git-')]), ('von Hand', 'meins', []))
        self.assertFalse((fremd/'.git').exists())
        self.schreiben(self.w/'fern', {'a': '2'}, 'Neu')                         # und danach kommt das naechste Update wie ueberall
        self.assertEqual(update.einbauen(self.orte, repo=self.w/'als-zip'), 0, self.sagt)
        self.assertEqual((self.w/'als-zip/a').read_text(), '2')
        self.assertEqual(update.nachsehen(geaendert)['state'], 'local')

    def neu_geschrieben(self, dateien):
        """Der Zweig auf GitHub hat eine neue Geschichte, die mit der alten nicht mehr zusammenhaengt."""
        git(self.w/'fern', 'checkout', '-q', '--orphan', 'neu')
        self.schreiben(self.w/'fern', dateien, 'First public version')
        git(self.w/'fern', 'branch', '-M', 'neu', 'main')
        return git(self.w/'fern', 'rev-parse', 'HEAD')

    def test_neu_geschriebene_geschichte(self):
        """Wer selbst nichts eingecheckt hat, kommt trotzdem mit: beim ersten Nachsehen, beim zweiten und wenn schon jemand anders geholt hat."""
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu 1')
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        erste = self.fassung()
        commit = self.neu_geschrieben({'a': '2', 'neu': 'x'})
        for _ in range(2):
            z = update.nachsehen(self.repo)
            self.assertEqual((z['state'], z['rewritten'], z['subjects']), ('new', True, ['First public version']))
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertEqual((git(self.repo, 'rev-parse', 'HEAD'), git(self.repo, 'status', '--porcelain'), (self.repo/'a').read_text()), (commit, '', '2'))
        self.assertEqual((self.fassung(), git(self.repo, 'symbolic-ref', '--short', 'HEAD')), (commit[:12], 'main'))
        self.assertEqual(update.nachsehen(self.repo)['state'], 'current')
        self.assertEqual((update.zurueck(self.orte, self.repo), self.fassung()), (0, erste))
        self.neu_geschrieben({'a': '3'})
        git(self.repo, 'fetch', '-q', 'origin')         # zum Beispiel GitHub Desktop
        self.assertEqual(update.nachsehen(self.repo)['state'], 'new')

    def test_neu_geschriebene_geschichte_und_eigenes(self):
        """Eigene Commits, geaenderte und dazugelegte Dateien bleiben auch dann, wie sie sind."""
        (self.repo/'neu').write_text('von Hand dazugelegt')
        vorher = git(self.repo, 'rev-parse', 'HEAD')
        self.neu_geschrieben({'neu': 'x'})
        self.assertEqual(update.nachsehen(self.repo)['state'], 'new')
        with self.assertRaises(update.Kein):
            update.einbauen(self.orte, repo=self.repo)
        self.assertEqual((git(self.repo, 'rev-parse', 'HEAD'), (self.repo/'neu').read_text(), self.fassung()), (vorher, 'von Hand dazugelegt', ''))
        (self.repo/'baustoff').write_text('von Hand')
        self.assertRegex(update.nachsehen(self.repo)['text'], 'files in this copy were changed')
        git(self.repo, 'commit', '-q', '-am', 'Mein Commit')
        z = update.nachsehen(self.repo)
        self.assertEqual((z['state'], z['rewritten']), ('local', False))
        self.assertRegex(z['text'], 'commits of its own')
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 1)
        self.assertEqual(git(self.repo, 'log', '-1', '--format=%s'), 'Mein Commit')

    def test_nur_der_verlauf_ist_neu(self):
        """Neu geschrieben, oder dazu und wieder weg, und jede Datei ist wie hier: Das ist kein Update. Es geht erst weiter, wenn sich etwas aendert"""
        def lage():
            z = update.nachsehen(self.repo)
            return z['state'], z['count'], update.wartet(self.orte, self.repo)
        self.neu_geschrieben({'a': '1'})
        self.assertEqual((lage()[:2], update.einbauen(self.orte, repo=self.repo), lage()), (('new', 1), 0, ('current', 0, None)))
        for dateien, danach in (({'a': '1'}, ('current', 0, None)), ({'a': '2'}, ('new', 1, dict(subjects=['First public version'], updates=[])))):
            self.neu_geschrieben(dateien)
            self.assertEqual(lage(), danach)
        self.assertEqual((update.einbauen(self.orte, repo=self.repo), (self.repo/'a').read_text()), (0, '2'))
        for a in '32':
            self.schreiben(self.w/'fern', {'a': a}, 'Dazu und wieder weg')
        self.assertEqual(lage(), ('current', 0, None))

    def test_einbauen_und_zurueck(self):
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu 1')
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        erste = self.fassung()
        self.assertEqual(git(self.repo, 'rev-parse', '--short=12', 'HEAD'), erste)      # der Quelltext ist mitgezogen
        self.assertEqual(self.sagt[-1]['art'], 'done')
        self.schreiben(self.w/'fern', {'a': '2'}, 'Neu 2')
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        zweite = self.fassung()
        self.assertNotEqual(erste, zweite)
        self.assertEqual(update.stand(self.orte, self.repo)['previous'], erste)
        self.assertEqual(update.zurueck(self.orte, self.repo), 0)
        self.assertEqual(self.fassung(), erste)
        self.assertEqual(list((self.w/'heim/updates').glob('*')), [])       # der Bauordner ist wieder weg
        self.assertEqual(git(self.repo, 'worktree', 'list').count('\n'), 0)

    def test_zurueck_nach_dem_knopf(self):
        """Der Knopf "Build FSR 4 in" laesst Setup selbst umschalten, update.json erfaehrt davon nichts. Zurueck geht es trotzdem."""
        fassungen = []
        for n in '12':
            self.schreiben(self.w/'fern', {'a': n}, 'Neu '+n)
            self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
            fassungen.append(self.fassung())
        self.assertEqual((update.zurueck(self.orte, self.repo), self.fassung()), (0, fassungen[0]))
        self.assertEqual(update.stand(self.orte, self.repo)['previous'], fassungen[1])
        p = self.w/'heim/pfade.json'
        p.write_text(json.dumps(dict(json.loads(p.read_text()), fassung=fassungen[1])))     # das macht einrichten.py nach seinem Bau
        self.assertEqual(update.stand(self.orte, self.repo)['previous'], fassungen[0])
        for erwartet in (fassungen[0], fassungen[1]):
            self.assertEqual((update.zurueck(self.orte, self.repo), self.fassung()), (0, erwartet))
            self.assertRegex(self.sagt[-1]['text'], 'is in use now')
        z = self.w/'heim/fassungen'/fassungen[0]/'fassung.json'
        for hybrid in (True, False):                                                        # die Fassung davor konnte nur Classic: Dorthin fuehrt kein Knopf
            z.write_text(json.dumps(dict(json.loads(z.read_text()), klassisch=True, hybrid=hybrid)))
            self.assertEqual(update.stand(self.orte, self.repo)['previous'], fassungen[0] if hybrid else '')
        shutil.rmtree(self.w/'heim/fassungen'/fassungen[0])
        self.assertEqual(update.stand(self.orte, self.repo)['previous'], '')
        with self.assertRaisesRegex(ValueError, 'no version before this one'):
            update.zurueck(self.orte, self.repo)

    def test_das_terminalfenster_geht_zu(self):
        """Dann endet auch der Bau, und der naechste Lauf kann sofort beginnen. Mit nohup geht das Update dagegen zu Ende."""
        self.schreiben(self.w/'fern', {'baustoff': 'langsam key1'}, 'Neu')
        code = ('import re, sys\nfrom pathlib import Path\nsys.path[:0] = %r\nimport update\nupdate.EIGENE_ADRESSE, update.NUR = re.compile(".*"), ("-c", "protocol.file.allow=always")\n'
                'update.einbauen.__defaults__ = (False, Path(%r))\nsys.exit(update.main(["--pfade", %r, "install"]))' %
                ([str(Path(update.__file__).parent)], str(self.repo), str(self.w/'heim/pfade.json')))
        marke = self.w/'heim/baut'
        for davor, soll in (([], 3), (['/usr/bin/nohup'], 0)):
            marke.unlink(missing_ok=True)
            p = sp.Popen([*davor, sys.executable, '-I', '-B', '-c', code], stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
            self.addCleanup(p.kill)
            ende = time.monotonic()+30
            while not (marke.exists() and marke.read_text()) and p.poll() is None and time.monotonic() < ende:
                time.sleep(0.05)
            self.assertTrue(marke.exists(), 'der Bau hat nicht angefangen: %s' % (p.stdout.read() if p.poll() is not None else 'er laeuft noch'))
            p.send_signal(signal.SIGHUP)
            text = p.communicate(timeout=60)[0]
            self.assertEqual((p.returncode, bool(self.fassung())), (soll, soll == 0), text)
            if soll:
                with self.assertRaises(ProcessLookupError):
                    os.kill(int(marke.read_text()), 0)
                self.assertEqual(list((self.w/'heim/updates').glob('*')), [])

    def test_reste_eines_abgebrochenen_updates(self):
        """Der Strom fiel mitten im letzten Update aus: Sein Ordner geht beim naechsten weg, Fremdes daneben bleibt"""
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu 1')
        o_ = self.orte.ordner/'updates'
        for x in ('0'*12, 'upstream-check.git', 'notizen'):
            (o_/x).mkdir(parents=True)
            (o_/x/'datei').write_text('x')
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertEqual(sorted(p.name for p in o_.iterdir()), ['notizen', 'upstream-check.git'])

    def test_arbeitsbaeume_des_menschen(self):
        """Bei git meldet das Update nur seine eigenen Ordner ab. Ein Arbeitsbaum, dessen Platte gerade nicht angesteckt ist, bleibt einer."""
        platte, weg, o_ = self.w/'platte', self.w/'abgezogen', self.orte.ordner/'updates'
        git(self.repo, 'worktree', 'add', '-q', '-b', 'meins', str(platte/'baum'))
        platte.rename(weg)
        alt = git(self.repo, 'rev-parse', '--short=12', 'HEAD')
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu 1')
        neu = git(self.w/'fern', 'rev-parse', '--short=12', 'HEAD')
        git(self.repo, 'fetch', '-q', 'origin')
        for x in (alt, neu):                                # zwei abgebrochene Updates, bei denen git noch am Anlegen war (gesperrt)
            git(self.repo, 'worktree', 'add', '-q', '--detach', '--lock', str(o_/x), x)
        shutil.rmtree(o_/neu)                               # von dem einen ist nur noch der Eintrag in git da
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertEqual((self.fassung(), list(o_.iterdir())), (neu, []))
        weg.rename(platte)
        self.assertEqual(git(platte/'baum', 'status', '--short', '--branch'), '## meins')
        self.assertEqual(git(self.repo, 'worktree', 'list').count('\n'), 1)

    def test_abgebrochener_bau_laesst_alles_beim_alten(self):
        kopf = git(self.repo, 'rev-parse', 'HEAD')
        self.schreiben(self.w/'fern', {'baustoff': 'kaputt'}, 'Kaputt')
        with self.assertRaisesRegex(ValueError, 'The build failed'):
            update.einbauen(self.orte, repo=self.repo)
        self.assertEqual((git(self.repo, 'rev-parse', 'HEAD'), self.fassung()), (kopf, ''))
        self.assertEqual(git(self.repo, 'worktree', 'list').count('\n'), 0)

    def test_bruecke_ohne_schutz_wird_nie_benutzt(self):
        kopf = git(self.repo, 'rev-parse', 'HEAD')
        self.schreiben(self.w/'fern', {'baustoff': 'schutzlos key1'}, 'Ohne Schutz')
        with self.assertRaisesRegex(ValueError, 'no hang protection'):
            update.einbauen(self.orte, repo=self.repo)
        self.assertEqual((git(self.repo, 'rev-parse', 'HEAD'), self.fassung()), (kopf, ''))

    def test_herunterladen_nur_mit_ja(self):
        self.schreiben(self.w/'fern', {'baustoff': 'frage key1'}, 'Braucht neue Pakete')
        fragen, alt = [], update.fragen
        self.addCleanup(setattr, update, 'fragen', alt)
        update.fragen = lambda kennung, text: fragen.append((kennung, text))      # None: niemand sagt ja
        with self.assertRaisesRegex(ValueError, 'Nothing was downloaded'):
            update.einbauen(self.orte, repo=self.repo)
        self.assertEqual((fragen, self.fassung()), ([('crates', 'May Cargo load 22 MB from crates.io?')], ''))
        update.fragen = lambda kennung, text: True
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertTrue(self.fassung())

    def test_frage_ohne_antwort_heisst_nein(self):
        for eingabe, ja in (('yes\n', True), ('no\n', False), ('', False)):
            alt, sys.stdin, update.ALS_JSON = sys.stdin, io.StringIO(eingabe), True
            try:
                self.assertEqual(update.fragen('x', 'Laden?'), ja)
            finally:
                sys.stdin, update.ALS_JSON = alt, False
        self.assertFalse(update.fragen('x', 'Laden?'))      # im Terminal ohne jemanden davor

    def test_neuer_shader_schluessel_fragt_vorher(self):
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu 1')
        update.einbauen(self.orte, repo=self.repo)
        erste = self.fassung()
        self.schreiben(self.w/'fern', {'baustoff': 'gut key2'}, 'Uebersetzer geaendert')
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 4)
        self.assertEqual(self.sagt[-1]['art'], 'confirm')
        self.assertIn('have to be prepared again', self.sagt[-1]['text'])
        self.assertNotIn('minutes', self.sagt[-1]['text'])      # ohne eigene Messung keine Zahl
        self.assertEqual(self.fassung(), erste)
        self.assertEqual(update.umschalten(self.orte, self.sagt[-1]['id'], ja=True, repo=self.repo), 0)
        self.assertNotEqual(self.fassung(), erste)

    def test_nie_neben_dem_spiel(self):
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        with lauf.allein(self.orte), self.assertRaisesRegex(RuntimeError, 'running already'):
            update.einbauen(self.orte, repo=self.repo)

    def test_kein_netz_und_kein_zugang(self):
        for text, art in (("fatal: unable to access 'https://github.com/x/y/': Could not resolve host: github.com", 'offline'),
                          ("fatal: unable to access 'https://github.com/x/y/': Failed to connect to github.com port 443", 'offline'),
                          ('ssh: connect to host github.com port 22: Operation timed out', 'offline'),
                          ('remote: Repository not found.\nfatal: repository not found', 'no-access'),
                          ("fatal: could not read Username for 'https://github.com': terminal prompts disabled", 'no-access'),
                          ('git@github.com: Permission denied (publickey).', 'no-access')):
            self.assertEqual(update.grund(text)[0], art, text)
        git(self.repo, 'remote', 'set-url', 'origin', str(self.w/'gibtsnicht'))
        with self.assertRaises(update.Kein) as err:
            update.nachsehen(self.repo)
        self.assertEqual(err.exception.art, 'no-access')

    def test_anmeldung_von_gh(self):
        echt, rufe = update.git, []

        def erst_kein_zugang(*worte, **mehr):
            if 'fetch' in worte:
                rufe.append(worte)
                if len(rufe) == 1:
                    raise update.Kein('no-access', 'x')
                worte = worte[worte.index('fetch'):]
            return echt(*worte, **mehr)
        helfer = 'credential.https://github.com.helper='
        with mock.patch.multiple(update, git=erst_kein_zugang, GH='/x/gh'):
            self.assertEqual(update.nachsehen(self.repo)['state'], 'current')
        self.assertEqual([r[:4] for r in rufe[1:]], [('-c', helfer, '-c', helfer+'!/x/gh auth git-credential')])
        del rufe[:]
        with mock.patch.multiple(update, git=erst_kein_zugang, GH=''), self.assertRaises(update.Kein):
            update.nachsehen(self.repo)         # ohne gh bleibt es beim klaren Satz
        self.assertEqual(len(rufe), 1)

    def test_nur_github(self):
        muster = re.compile(r'(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)')
        quelle = (HIER.parents[1]/'update/update.py').read_text(encoding='utf-8')
        self.assertIn('protocol.allow=never', quelle)
        self.assertEqual(json.loads((HIER.parents[1]/'update/base.json').read_text())['upstream'], 'https://github.com/sahib453/WinMac')
        update.EIGENE_ADRESSE = re.compile(re.search(r"EIGENE_ADRESSE = re\.compile\(r'(.+)'\)", quelle)[1])
        for gut in ('https://github.com/a/b', 'https://github.com/a/b.git', 'git@github.com:a/b.git'):
            self.assertTrue(update.EIGENE_ADRESSE.fullmatch(gut) and muster.match(gut))
        for falsch in ('https://github.com.evil.org/a/b', 'https://example.org/a/b', 'http://github.com/a/b', '/tmp/x', 'ext::sh -c x'):
            self.assertIsNone(update.EIGENE_ADRESSE.fullmatch(falsch), falsch)


def eintrag(kennung, *texte, chips='all', **mehr):
    """Ein Update, wie es in changes.json steht"""
    return dict(dict(id=kennung, changes=[dict(text=t, chips=chips) for t in texte], recommended=dict(chips='all', why='Darum.')), **mehr)


def liste(*eintraege):
    return {update.NEUES: json.dumps(dict(v=1, updates=eintraege))}


class VonSelbst(Basis):
    """Die Suche, wenn das Fenster aufgeht, und das Update, auf das es dann hinweist"""
    def setUp(self):
        super().setUp()
        self.orte.da, self.jetzt = True, time.time()

    def um(self, stunden):
        return mock.patch.object(update.time, 'time', return_value=self.jetzt+3600*stunden)

    def suchen(self, stunden=0):
        with self.um(stunden):
            return update.von_selbst(self.orte, self.repo)['state']

    def wartet(self, stunden=0):
        """Die Titel seiner Commits, None = es gibt keines"""
        with self.um(stunden):
            return (update.wartet(self.orte, self.repo) or {}).get('subjects')

    def test_neues_hoechstens_alle_drei_stunden(self):
        self.assertEqual((self.wartet(), self.suchen(), self.wartet()), (None, 'current', None))
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        stand = git(self.repo, 'rev-parse', 'HEAD')
        self.assertEqual((self.suchen(2.9), self.wartet(2.9)), ('quiet', None))
        with self.um(3.1):
            z = update.von_selbst(self.orte, self.repo)
        self.assertEqual((z['state'], z['count'], z['subjects'], self.wartet(3.1)), ('new', 1, ['Neu'], ['Neu']))
        self.assertEqual((git(self.repo, 'rev-parse', 'HEAD'), git(self.repo, 'status', '--porcelain'), (self.repo/'a').exists()), (stand, '', False))      # nur geholt
        self.assertEqual((self.suchen(3.2), self.wartet(3.2), self.wartet(300)), ('quiet', ['Neu'], ['Neu']))       # es wartet weiter, auch ohne neue Suche
        self.assertEqual(self.suchen(-5), 'new')                                # die Uhr ging vor
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertEqual((self.wartet(6), self.suchen(6)), (None, 'current'))

    def test_abgeschaltet(self):
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        self.assertEqual((update.stand(self.orte, self.repo)['auto'], self.suchen(), self.wartet()), (True, 'new', ['Neu']))
        update.merken(self.orte, auto=False)
        with mock.patch.object(update, 'git', side_effect=AssertionError('Auch ohne Netz wird nichts gefragt')):
            self.assertEqual((self.suchen(9), self.wartet(9)), ('quiet', None))
        self.assertEqual((update.stand(self.orte, self.repo)['auto'], update.nachsehen(self.repo)['state']), (False, 'new'))        # wer selbst klickt, bekommt eine Antwort
        update.merken(self.orte, auto=None)
        self.assertEqual((self.suchen(9), self.wartet(9)), ('new', ['Neu']))

    def test_stoert_nie(self):
        """Spiel, Setup, Shader und Updates halten dieselbe Sperre. Dabei und in jedem anderen Fall wird nicht einmal git gefragt"""
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        (self.w/'ohne').mkdir()
        with mock.patch.object(update, 'git', side_effect=AssertionError('git')):
            with lauf.allein(self.orte):
                self.assertEqual(self.suchen(), 'quiet')
            self.orte.da = False
            self.assertEqual(self.suchen(), 'quiet')
            self.orte.da = True
            self.assertEqual((update.von_selbst(self.orte, self.w/'ohne')['state'], update.wartet(self.orte, self.w/'ohne')), ('quiet', None))
        for fehler in (OSError('voll'), sp.TimeoutExpired('git', 60), ValueError('x'), update.Kein('error', 'x')):
            with mock.patch.object(update, 'git', side_effect=fehler):
                self.assertEqual((self.suchen(), self.wartet()), ('quiet', None), fehler)
        self.assertNotIn('looked', update.zustand(self.orte))
        self.assertEqual(self.suchen(), 'new')

    def test_ohne_netz_und_gleich_danach(self):
        """Eine Suche ohne Antwort zaehlt nicht: Beim naechsten Oeffnen geht es weiter, nicht erst nach drei Stunden"""
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        (self.w/'fern').rename(self.w/'weg')
        self.assertEqual((self.suchen(), self.wartet()), ('quiet', None))
        (self.w/'weg').rename(self.w/'fern')
        self.assertEqual((self.suchen(.1), self.wartet(.1)), ('new', ['Neu']))
        (self.w/'fern').rename(self.w/'weg')
        self.assertEqual((self.suchen(4), self.wartet(4)), ('quiet', ['Neu']))          # was schon geholt ist, bleibt bekannt

    def test_eigenes(self):
        """Wer selbst etwas geaendert oder eingecheckt hat, bekommt kein Fenster. Ein Klick sagt ihm weiter, warum"""
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        (self.repo/'baustoff').write_text('von Hand')
        self.assertEqual((self.suchen(), self.wartet(), update.nachsehen(self.repo)['state']), ('quiet', None, 'local'))
        git(self.repo, 'commit', '-q', '-am', 'Mein Commit')
        self.assertEqual((self.suchen(4), self.wartet(4)), ('quiet', None))
        git(self.repo, 'reset', '-q', '--hard', 'HEAD~1')
        self.assertEqual(self.wartet(4), ['Neu'])

    def test_nur_von_github(self):
        """Eine Kopie von woanders sucht nicht von selbst und wirbt fuer nichts, auch wenn sie dort schon etwas geholt hat"""
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        self.assertEqual((self.suchen(), self.wartet()), ('new', ['Neu']))
        with mock.patch.object(update, 'EIGENE_ADRESSE', re.compile('https://github[.]com/.*')):
            self.assertEqual((self.suchen(4), self.wartet(4)), ('quiet', None))

    def test_fragt_nie_nach_einer_anmeldung(self):
        """GitHub will eine Anmeldung, und git kennt einen Helfer dafuer, wie den Schluesselbund: Von selbst wird er nie gerufen, bei einem Klick schon."""
        class Verlangt(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(401)
                self.send_header('WWW-Authenticate', 'Basic realm="x"')
                self.end_headers()

            def log_message(self, *a):
                pass
        with http.server.HTTPServer(('127.0.0.1', 0), Verlangt) as server:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            self.addCleanup(server.shutdown)
            marke = self.w/'gefragt'
            (self.w/'.gitconfig').write_text('[credential]\n\thelper = "!f() { echo x >> \'%s\'; }; f"\n' % marke)
            git(self.repo, 'remote', 'set-url', 'origin', 'http://127.0.0.1:%d/a/b' % server.server_port)
            with mock.patch.dict(os.environ, HOME=str(self.w)), mock.patch.multiple(update, NUR=('-c', 'protocol.http.allow=always'), GH=''):
                self.assertEqual((self.suchen(), marke.exists()), ('quiet', False))
                with self.assertRaises(update.Kein) as err:
                    update.nachsehen(self.repo)
            self.assertEqual((err.exception.art, marke.exists()), ('no-access', True))
            server.shutdown()

    def test_auch_nicht_ueber_ssh_oder_gh(self):
        offen = 'https://github.com/a/b'
        for adresse in ('git@github.com:a/b', 'ssh://git'+'@github.com/a/b', offen):
            git(self.repo, 'remote', 'set-url', 'origin', adresse)
            with mock.patch.object(update, 'GH', '/x/gh'), mock.patch.object(update, 'rufen', return_value=(128, ['fatal: Authentication failed'])) as netz:
                self.assertEqual(self.suchen(), 'quiet')
            [(worte, _)] = netz.call_args_list          # ein Versuch, kein zweiter mit gh
            self.assertEqual([w in worte[0] for w in (offen, 'credential.helper=', 'protocol.ssh.allow=never')], [True]*3)

    def test_abgebrochen(self):
        """Die App beendet die Suche bei jedem Klick. Stockt gerade das Netz, endet sie trotzdem gleich, und kein Helfer von git wartet allein weiter"""
        aufgelegt = threading.Event()

        class Stockt(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                time.sleep(.3)                          # bis dahin wartet die Suche sicher auf die Antwort
                os.kill(os.getpid(), signal.SIGINT)
                with contextlib.suppress(OSError):
                    self.connection.recv(1)             # kommt erst zurueck, wenn niemand mehr in der Leitung ist
                aufgelegt.set()
        self.addCleanup(signal.signal, signal.SIGINT, signal.signal(signal.SIGINT, signal.default_int_handler))
        with http.server.HTTPServer(('127.0.0.1', 0), Stockt) as server:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            self.addCleanup(server.shutdown)
            git(self.repo, 'remote', 'set-url', 'origin', 'http://127.0.0.1:%d/a/b' % server.server_port)
            with mock.patch.object(update, 'NUR', ('-c', 'protocol.http.allow=always')), self.assertRaises(KeyboardInterrupt):
                self.suchen()
            self.assertTrue(aufgelegt.wait(10))         # von selbst gibt git erst nach 15 Sekunden auf
            server.shutdown()
        self.assertNotIn('looked', update.zustand(self.orte))

    def test_der_zeiger_kommt_zuletzt(self):
        """Solange git im Netz ist, wo der Abbruch es meistens trifft, haelt es keine Sperre und stellt nichts um"""
        netz, staende = update.rufen, []

        def im_netz(*worte, **mehr):
            staende.append(git(self.repo, 'for-each-ref'))
            code = netz(*worte, **mehr)
            staende.append(git(self.repo, 'for-each-ref'))
            return code
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        with mock.patch.object(update, 'rufen', im_netz):
            self.assertEqual((self.suchen(), self.wartet()), ('new', ['Neu']))
        self.assertEqual((len(staende), staende[0]), (2, staende[-1]))

    def test_git_startet_nichts(self):
        """Nach dem Holen raeumt git sonst auf, losgeloest im Hintergrund, also auch neben einem Spiel, das gerade startet. Und Haken ruft es hier keine"""
        spur, umgebung, haken = self.w/'spur', update.umgebung, self.repo/'.git/hooks/reference-transaction'
        haken.parent.mkdir(exist_ok=True)
        haken.write_text('#!/bin/sh\n')
        haken.chmod(0o755)
        with mock.patch.object(update, 'umgebung', lambda **m: umgebung(GIT_TRACE=str(spur), **m)):
            for name, suchen in (('still', self.suchen), ('geklickt', lambda: update.nachsehen(self.repo)['state'])):
                self.schreiben(self.w/'fern', {'a': name}, name)
                spur.write_text('')
                self.assertEqual(suchen(), 'new')
                self.assertIn('git fetch', spur.read_text())
                self.assertNotRegex(spur.read_text(), 'maintenance|'+haken.name)

    def test_zwei_suchen_zugleich(self):
        with update.nacheinander(self.repo/'.git'):
            self.assertEqual(self.suchen(), 'quiet')
            faden = threading.Thread(target=lambda: self.sagt.append(update.nachsehen(self.repo)['state']))
            faden.start()
            faden.join(.5)
            self.assertEqual((faden.is_alive(), self.sagt), (True, []))         # der Klick wartet
        faden.join(30)
        self.assertEqual(self.sagt, ['current'])

    def test_spaeter(self):
        """Gilt fuer genau diesen Stand und einen Tag"""
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        self.assertEqual((self.suchen(), self.wartet()), ('new', ['Neu']))
        with self.um(0):
            update.spaeter(self.orte, self.repo)
        self.assertEqual([self.wartet(h) for h in (0, 23.9, 24.1, -1)], [None, None, ['Neu'], ['Neu']])
        self.schreiben(self.w/'fern', {'a': '2'}, 'Noch eins')
        self.assertEqual((self.suchen(4), self.wartet(4)), ('new', ['Noch eins', 'Neu']))
        with self.um(4):
            update.spaeter(self.orte, self.repo)
        self.assertEqual((self.wartet(27.9), self.wartet(28.1)), (None, ['Noch eins', 'Neu']))
        self.assertEqual(update.zustand(self.orte)['looked'], int(self.jetzt+4*3600))        # und nichts anderes in der Datei geht verloren

    def test_unlesbarer_zustand(self):
        self.schreiben(self.w/'fern', {'a': '1'}, 'Neu')
        for text in ('', '[]', '{"looked": "x", "later": 3, "later_at": [], "auto": 0}', '{"looked": NaN, "later_at": 1e999}'):
            (self.w/'heim/update.json').write_text(text)
            self.assertEqual((self.suchen(), self.wartet()), ('new', ['Neu']), text)

    def neues(self):
        self.assertEqual(self.suchen(), 'new')
        (self.w/'heim/update.json').unlink()
        return update.wartet(self.orte, self.repo)

    def test_uebersprungene_updates(self):
        """Neu ist, was in der eigenen Liste fehlt, alle uebersprungenen zusammen und die neuesten zuerst"""
        a, b, c, d = eintrag('2026-12-26-2', 'A'), eintrag('2026-12-26-10', 'B'), eintrag('2026-12-27', 'C1', 'C2', chips=['M3', 'M4']), eintrag('2027-01-02', 'D')
        self.schreiben(self.w/'fern', liste(a), 'Liste')
        git(self.repo, 'pull', '-q')
        self.schreiben(self.w/'fern', {'a': '1'}, 'Ohne Eintrag')
        self.assertEqual(self.neues(), dict(subjects=['Ohne Eintrag'], updates=[]))
        self.schreiben(self.w/'fern', liste(b, a), 'Zwei')
        self.schreiben(self.w/'fern', liste(a, b, d, c), 'Drei')
        z = self.neues()
        self.assertEqual([[c['text'] for c in x['changes']] for x in z['updates']], [['D'], ['C1', 'C2'], ['B']])
        self.assertEqual((z['updates'][1]['changes'][0]['chips'], z['updates'][0]['recommended']), (['M3', 'M4'], dict(chips='all', why='Darum.')))
        self.assertEqual(z['subjects'], ['Drei', 'Zwei', 'Ohne Eintrag'])
        (self.repo/update.NEUES).unlink()
        git(self.repo, 'update-index', '--assume-unchanged', update.NEUES)          # die eigene fehlt: Dann weiss niemand, was davon neu ist
        self.assertEqual(self.neues()['updates'], [])

    def test_kaputte_liste(self):
        """Dann bleiben die Titel der Commits. Auch halb wird sie nicht genommen"""
        gut = eintrag('2026-12-26-2', 'A')
        self.schreiben(self.w/'fern', liste(gut), 'Liste')
        git(self.repo, 'pull', '-q')
        self.schreiben(self.w/'fern', {update.NEUES: '{"v": 1, "updates": ['}, 'Kaputt')
        self.assertEqual(self.neues(), dict(subjects=['Kaputt'], updates=[]))
        (self.w/'fern'/update.NEUES).unlink()
        self.schreiben(self.w/'fern', {}, 'Weg')
        self.assertEqual(self.neues(), dict(subjects=['Weg', 'Kaputt'], updates=[]))
        neu = eintrag('2027-01-01', 'Neu')
        kaputt = ['', 'x', '[]', '{}', '3', 'null', '['*100000, json.dumps(dict(v=2, updates=[neu])), json.dumps(dict(v=1)), json.dumps(dict(v=1, updates=None)),
                  json.dumps(dict(v=1, updates=[neu], x='x'*2**20))]
        for falsch in (3, None, [], 'x', {}, dict(neu, id='../x'), dict(neu, id='2027-1-1'), dict(neu, id=5), dict(neu, changes=None), dict(neu, changes={}), dict(neu, changes=['x']),
                       dict(neu, changes=[dict(text='ohne Chips')]), dict(neu, changes=[dict(chips='all')]), dict(neu, changes=[dict(text=5, chips='all')]),
                       dict(neu, changes=[dict(text=['x'], chips='all')]), dict(neu, changes=[dict(text='x', chips='M4')]), dict(neu, changes=[dict(text='x', chips=[4])]),
                       dict(neu, recommended='all'), dict(neu, recommended=dict(chips='all')), dict(neu, recommended=dict(chips=None, why='x'))):
            kaputt.append(json.dumps(dict(v=1, updates=[neu, falsch])))
        for text in kaputt:
            with mock.patch.object(update, 'git', return_value=text):
                self.assertEqual(update.dazugekommen(self.repo, 'x'), [], text[:200])
        with mock.patch.object(update, 'git', return_value=json.dumps(dict(v=1, updates=[dict(neu, spaeter='kommt vielleicht ein Feld dazu')], x=1))):
            self.assertEqual([x['id'] for x in update.dazugekommen(self.repo, 'x')], ['2027-01-01-001'])
        with mock.patch.object(update, 'git', return_value=json.dumps(dict(v=1, updates=[dict(id='2027-01-01', changes=[])]))):        # nichts empfohlen ist erlaubt
            self.assertEqual(update.dazugekommen(self.repo, 'x')[0]['recommended'], dict(chips=[], why=''))

    def test_boese_texte(self):
        """Sie werden nur gezeigt: ohne Steuerzeichen, ohne unsichtbare und umgedrehte Schrift, kurz, und hoechstens so viele"""
        boese = 'Gut \x1b[31mrot\x07\r\n\t\u202eknil\u200b\u2066 \x9b2J <b>x</b> https://example.org/ $(id) '+'y'*1000
        z = update.aenderungen(json.dumps(dict(v=1, updates=[eintrag('2027-01-01', *[boese]*300, recommended=dict(chips=['M4\x1b'], why=boese))])))[0]
        self.assertEqual((len(z['changes']), z['recommended']['chips']), (50, ['M4']))
        for text in (z['changes'][0]['text'], z['recommended']['why']):
            self.assertTrue(text.isprintable() and len(text) == 200 and text.startswith('Gut  [31mrot'), text)


class Fremdes(Basis):
    """Das Original als oertliches Repo mit zwei Marken."""

    def setUp(self):
        super().setUp()
        o_ = self.original = self.w/'original'
        o_.mkdir()
        git(o_, 'init', '-q')
        self.schreiben(o_, {'crates/winmac-shader/src/lib.rs': 'eins\n', 'apps/main.rs': 'a\n\n\n\nb\n', 'shaders/replace/geheim.hlsl': 'x',
                            'apps/winmac/src/mips.rs': 'nachgeschrieben\n', 'tools/macos/repro-native.sh': '#!/bin/bash\n', 'setup.sh': '#!/bin/zsh\nprint -P "%F{cyan}==>%f building"\n[[ -f kaputt ]] && exit 1\nexit 0\n'},
                       'v0.1.1')
        git(o_, 'tag', 'v0.1.1')
        self.schreiben(o_, {'crates/winmac-shader/src/lib.rs': 'zwei\n', 'apps/main.rs': 'a2\n\n\n\nb\n', 'shaders/replace/geheim.hlsl': 'y',
                            'apps/winmac/src/mips.rs': 'neu nachgeschrieben\n'}, 'Besserer Uebersetzer')
        git(o_, 'tag', '-a', 'v0.1.2', '-m', 'v0.1.2')
        self.schreiben(o_, {'apps/main.rs': 'halbfertig\n'}, 'Versuch')
        git(o_, 'tag', 'v0.2.0-rc1')

    def test_was_ist_neu(self):
        z = update.original_stand(self.orte)
        self.assertEqual((z['newest'], z['base'], z['subjects'], z['installed']), ('v0.1.2', 'v0.1.1', ['Besserer Uebersetzer'], ''))
        self.assertIn('Based on v0.1.1 with our own changes', z['text'])
        self.assertEqual(z['commit'], git(self.original, 'rev-parse', 'v0.1.2^{commit}'))

    def test_daneben_installieren(self):
        self.assertEqual(update.original_einrichten(self.orte), 0, self.sagt)
        z = original.stand(self.orte)
        self.assertEqual((z['tag'], z['fertig'], z['commit']), ('v0.1.2', True, git(self.original, 'rev-parse', 'v0.1.2^{commit}')))
        self.assertIn('building', [x['text'] for x in self.sagt])
        self.assertEqual(self.fassung(), '')                    # unsere Fassung ist unberuehrt
        self.assertIn('incomplete', original.fehlt(self.orte))   # ohne Wine und Bruecke wird es nie als startbar angeboten

    def test_setup_scheitert(self):
        self.schreiben(self.original, {'setup.sh': '#!/bin/zsh\nprint -P "%F{red}error:%f Homebrew is missing."\nexit 1\n'}, 'x')
        git(self.original, 'tag', 'v0.1.3')
        with self.assertRaisesRegex(ValueError, 'Homebrew is missing'):
            update.original_einrichten(self.orte)
        self.assertFalse(original.stand(self.orte)['fertig'])
        self.assertIn('not finished', original.fehlt(self.orte))

    def test_zusammenfuehren_zur_probe(self):
        """Unser Repo beginnt mit dem Original ohne dessen Ersatz-Shader und ohne die Dateien, die das Einrichten holt. Die Probe
        aendert hier nichts und holt nichts davon herein."""
        liste = self.w/'original.json'
        liste.write_text(json.dumps([dict(path='apps/winmac/src/mips.rs', sha256=hashlib.sha256(b'nachgeschrieben\n').hexdigest())]))
        self.addCleanup(setattr, update, 'VOM_ORIGINAL', update.VOM_ORIGINAL)
        update.VOM_ORIGINAL = liste
        unser = self.w/'unser'
        git(self.w, 'clone', '-q', str(self.original), str(unser))
        git(unser, 'checkout', '-q', '--orphan', 'neu', 'v0.1.1')
        git(unser, 'rm', '-rqf', '--cached', 'shaders/replace', 'apps/winmac/src/mips.rs')
        git(unser, 'commit', '-q', '-m', 'Grundlage')
        git(unser, 'clean', '-fdq')
        self.schreiben(unser, {'apps/main.rs': 'a\n\n\n\nb von uns\n'}, 'Unser Umbau')
        vorher = git(unser, 'rev-parse', 'HEAD'), git(unser, 'for-each-ref')
        self.assertEqual(update.upstream_pruefen(self.orte, repo=unser), 0, self.sagt)
        z = self.sagt[-1]
        self.assertEqual((z['conflicts'], z['key_files'], z['fetched_changed']), ([], ['crates/winmac-shader/src/lib.rs'], ['apps/winmac/src/mips.rs']))
        self.assertIn('Setup keeps getting the old one: apps/winmac/src/mips.rs', z['text'])
        drin = git(self.w/'heim/updates/upstream-check.git', 'ls-tree', '-r', '--name-only', 'refs/heads/upstream-v0.1.2')
        self.assertNotIn('shaders/', drin)
        self.assertNotIn('mips.rs', drin)
        self.schreiben(unser, {'apps/main.rs': 'von uns\n\n\n\nb\n'}, 'Gleiche Stelle')
        self.assertEqual(update.upstream_pruefen(self.orte, repo=unser), 1)
        self.assertEqual(self.sagt[-1]['conflicts'], ['apps/main.rs'])
        self.assertEqual(git(unser, 'status', '--porcelain'), '')
        self.assertEqual(vorher[1].replace(vorher[0], git(unser, 'rev-parse', 'HEAD')), git(unser, 'for-each-ref'))


class Aufruf(unittest.TestCase):
    def test_status_ohne_netz(self):
        with tempfile.TemporaryDirectory() as d:
            aus = io.StringIO()
            with contextlib.redirect_stdout(aus):
                self.assertEqual(update.main(['--json', '--pfade', d+'/pfade.json', 'status']), 0)
        z = json.loads(aus.getvalue())
        self.assertEqual((z['art'], z['base'], z['original']['ready'], z['auto']), ('status', 'v0.1.1', False, True))
        self.assertNotIn(os.path.expanduser('~'), aus.getvalue())

    def test_an_und_aus(self):
        with tempfile.TemporaryDirectory() as d:
            def ruf(*worte):
                with contextlib.redirect_stdout(io.StringIO()) as aus:
                    self.assertEqual(update.main(['--pfade', d+'/pfade.json', *worte]), 0)
                return aus.getvalue()
            js = lambda *worte: json.loads(ruf('--json', *worte))
            self.assertEqual([js('auto', *w)['auto'] for w in ((), ('off',), (), ('on',), ())], [True, False, False, True, True])
            js('auto', 'off')
            with mock.patch.object(update, 'git', side_effect=AssertionError('git')):
                z = js('check', '--auto')
                self.assertEqual((z['art'], z['state'], z['text'], ruf('check', '--auto')), ('done', 'quiet', '', ''))
            self.assertRegex(ruf('auto'), 'does not look for updates by itself')

    def test_ein_klick_zaehlt_als_suche(self):
        """Wer gerade selbst nachgesehen hat, fuer den sucht das Fenster nicht gleich noch einmal. Ein Klick ohne Antwort zaehlt nicht"""
        with tempfile.TemporaryDirectory() as d, contextlib.redirect_stdout(io.StringIO()):
            looked = lambda: json.loads((Path(d)/'update.json').read_text())['looked'] if (Path(d)/'update.json').exists() else None
            for ergebnis, code in ((update.Kein('offline', 'x'), 1), (dict(state='current', text='x', subjects=[]), 0)):
                with mock.patch.object(update, 'nachsehen', side_effect=[ergebnis]):
                    self.assertEqual((looked(), update.main(['--json', '--pfade', d+'/pfade.json', 'check'])), (None, code))
            self.assertTrue(update.vor_kurzem(looked(), 60))


if __name__ == '__main__':
    unittest.main(verbosity=1)
