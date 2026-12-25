# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Updates mit oertlichen Test-Repos, ohne Netz und ohne echten Bau: neu, nichts Neues, kein Netz, kein Zugang, eigene
Aenderung, abgebrochener Bau, Fassung ohne Schutz, neuer Shader-Schluessel, Rueckweg, das Original daneben, Zusammenfuehren zur Probe.
   /usr/bin/python3 -I -B test_update.py [Klasse]"""
import contextlib
import hashlib
import io
import json
import os
import re
import shutil
import signal
import subprocess as sp
import sys
import tempfile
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
        self.assertEqual((z['art'], z['base'], z['original']['ready']), ('status', 'v0.1.1', False))
        self.assertNotIn(os.path.expanduser('~'), aus.getvalue())


if __name__ == '__main__':
    unittest.main(verbosity=1)
