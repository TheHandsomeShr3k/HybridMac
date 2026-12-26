# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Updates mit oertlichen Test-Repos, ohne Netz und ohne echten Bau: neu, nichts Neues, kein Netz, kein Zugang, eigene
Aenderung, abgebrochener Bau, Fassung ohne Schutz, neuer Shader-Schluessel, die Suche von selbst, der Rueckweg (auch mit den echten Versionen
von damals), das Original daneben, Zusammenfuehren zur Probe.
   /usr/bin/python3 -I -B test_update.py [Klasse]"""
import contextlib
import hashlib
import http.server
import importlib.util
import io
import itertools
import json
import os
import plistlib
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
import starter                                             # noqa: E402
import update                                              # noqa: E402
from bausteine import bruecke_bauen, mac_bauen             # noqa: E402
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
            (ort/name).chmod(0o755 if name.endswith('.sh') else 0o644)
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
        git(self.repo, '-c', 'gc.reflogExpireUnreachable=now', '-c', 'gc.reflogExpire=now', 'gc', '-q', '--prune=now')       # der Mensch raeumt auf: Der Weg zurueck bleibt
        self.assertEqual((update.zurueck(self.orte, self.repo), self.fassung(), git(self.repo, 'rev-parse', '--short=12', 'HEAD'), (self.repo/'a').read_text()), (0, erste, erste, '1'))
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

    def test_zurueck_wenn_setup_umgeschaltet_hat(self):
        """Nach einem git pull baut Setup und schaltet selbst um, update.json erfaehrt davon nichts. Zurueck geht es trotzdem. Solange Setup danach noch nicht lief,
        ist nur der Quelltext neu: Dann fuehrt der Weg zu der Fassung, die in Benutzung ist"""
        p, fassungen = self.w/'heim/pfade.json', []
        for n in '12':
            self.schreiben(self.w/'fern', {'a': n}, 'Neu '+n)
            self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
            fassungen.append(self.fassung())
        vorige = lambda: update.stand(self.orte, self.repo)['previous']
        self.assertEqual((vorige(), update.zurueck(self.orte, self.repo), self.fassung(), vorige()), (fassungen[0], 0, fassungen[0], ''))
        git(self.repo, 'pull', '-q')
        self.assertEqual((vorige(), update.zurueck(self.orte, self.repo), self.fassung(), git(self.repo, 'rev-parse', '--short=12', 'HEAD')), (fassungen[0], 0, *[fassungen[0]]*2))
        git(self.repo, 'pull', '-q')
        (self.w/'heim/fassungen'/(fassungen[1]+'.left')).rename(self.w/'heim/fassungen'/fassungen[1])
        p.write_text(json.dumps(dict(json.loads(p.read_text()), fassung=fassungen[1])))     # das macht einrichten.py nach seinem Bau
        self.assertEqual(vorige(), fassungen[0])
        z = self.w/'heim/fassungen'/fassungen[0]/'fassung.json'
        for hybrid in (True, False):                                                        # die Fassung davor konnte nur Classic: Dorthin fuehrt kein Knopf
            z.write_text(json.dumps(dict(json.loads(z.read_text()), klassisch=True, hybrid=hybrid)))
            self.assertEqual(vorige(), fassungen[0] if hybrid else '')
        shutil.rmtree(self.w/'heim/fassungen'/fassungen[0])
        self.assertEqual(vorige(), '')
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

    def test_der_vermerk_fuer_den_rueckweg_geht_nicht(self):
        """Er ist nur fuer spaeter. Ein Update haelt daran nicht an"""
        self.schreiben(self.w/'fern', {'x': '1'}, 'Neu')
        (self.repo/'.git/refs/hybridmac').mkdir()
        (self.repo/'.git/refs/hybridmac/before.lock').touch()
        self.assertEqual((update.einbauen(self.orte, repo=self.repo), (self.repo/'x').read_text(), git(self.repo, 'for-each-ref', update.VORHER)), (0, '1', ''))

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


# Statt des echten Starters und des echten Fensterbaus. Beide sagen nur, aus welcher Version sie sind
STARTER = "import json, sys\nprint(json.dumps(dict(version=%d, art='state')))\nsys.exit(%d)\n"
FENSTER = '''#!/bin/zsh
root="${0:A:h:h:h:h}" app="${1:-${0:A:h:h:h:h}/aus}/HybridMac.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources" && cd "$app" && echo %d > Resources/version && cp /usr/bin/true MacOS/HybridMac && plutil -create xml1 Info.plist && plutil -insert WinMacRepo -string "$root" Info.plist &&
plutil -insert CFBundleIdentifier -string local.winmac-hybrid.starter Info.plist && plutil -insert CFBundleExecutable -string HybridMac Info.plist
'''


class Strom(BaseException):
    """Er faellt aus: Danach raeumt niemand mehr auf"""


class MitZweiUpdates(Basis):
    """Zwei Updates sind eingebaut, das zweite gefaellt jemandem nicht"""
    def setUp(self):
        super().setUp()
        heim = mock.patch.dict(os.environ, HOME=str(self.w))
        heim.start()
        self.addCleanup(heim.stop)
        s = importlib.util.spec_from_file_location('werk', update.REPO/'tools/shader-werkstatt/kern.py')
        self.werk = importlib.util.module_from_spec(s)
        s.loader.exec_module(self.werk)
        self.app = (HIER.parent/'app/applications.sh').read_text(encoding='utf-8')
        self.privat = self.w/'heim/nur-lokal'
        for name, text in (('nur-lokal/titel.toml', 'meins'), ('auswahl.json', '{"console": "s"}'), ('speicher/karte/Warmcache/x', 'shader'), ('Saves/x', 'stand')):
            p = self.w/'heim'/name
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        self.neue_version(1)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        for p in (self.repo/'mein.txt', self.repo/'tools/starter/mein.txt', self.repo/'tools/nur2/mein.txt'):      # eigene Dateien, auch mitten im Quelltext
            p.parent.mkdir(exist_ok=True)
            p.write_text('meins')
        self.satz('alt')
        self.alt = self.alles()

    def neue_version(self, n, baustoff='gut key1', starter=0, fenster=None, **dateien):
        """Version n auf "GitHub": Jede hat Dateien, die es in den anderen nicht gibt, oben und in tools/"""
        for p in self.w.glob('fern/**/nur[0-9]'):
            shutil.rmtree(p)
        self.schreiben(self.w/'fern', {'.gitignore': 'aus/\n', 'baustoff': baustoff, 'oben': str(n), 'nur%d/x' % n: 'x', 'tools/nur%d/x' % n: 'x', 'tools/starter/starter.py': STARTER % (n, starter),
                                       'tools/starter/app/build.sh': FENSTER % (fenster or n), 'tools/starter/app/applications.sh': self.app, **dateien}, 'Version %d' % n)

    def satz(self, inhalt):
        """So baut Setup die Raytracing-Programme neu (einrichten.py, strahlen_bauen): Der alte Satz liegt danach daneben, und in der Marke steht, welcher zaehlt"""
        o, neu = self.privat/'ersatz', self.privat/'ersatz.neu'
        neu.mkdir()
        for name in ('1.compute.dxil', '1.compute.views', '2.compute.dxil'):
            (neu/name).write_text(inhalt if name[0] == '1' else 'gleich')
        b = self.werk.basis_fuer(o)
        self.werk.schreib_json(neu/'gebaut.json', dict(v=2, stand=inhalt, dateien=self.werk.satz(neu), **(dict(basis=b) if b else {})))
        if o.exists():
            o.rename(self.privat/('ersatz.before-20261226-0%d' % len(list(self.privat.glob('ersatz*')))))
        neu.rename(o)
        self.orte = Orte.lesen(self.w/'heim/pfade.json')

    def alles(self):
        """Was auf diesem Mac zusammenpassen muss: Quelltext, git, Fenster, gebaute Fassung, Raytracing-Programme. Und was dem Menschen gehoert"""
        def lesen(o, *ohne):
            return {p.relative_to(o).as_posix(): p.read_text() for p in sorted(o.rglob('*')) if p.is_file() and not set(p.relative_to(o).parts) & set(ohne)}
        app = self.repo/'aus/HybridMac.app/Contents'
        return dict(quelltext=lesen(self.repo, '.git', 'aus'), git=git(self.repo, 'rev-parse', '--abbrev-ref', 'HEAD', 'HEAD'), rest=git(self.repo, 'status', '--porcelain'),
                    fenster=(app/'Resources/version').read_text(), gehoert=plistlib.loads((app/'Info.plist').read_bytes())['WinMacRepo'] == str(self.repo),
                    aus=sorted(p.name for p in (self.repo/'aus').iterdir()), fassung=self.fassung(), satz=(self.privat/'ersatz/1.compute.dxil').read_text(),
                    meins=[(self.w/'heim'/x).read_text() for x in ('nur-lokal/titel.toml', 'auswahl.json', 'speicher/karte/Warmcache/x', 'Saves/x')])

    def zweites(self, strahlen=True, **mehr):
        """Das Update auf Version 2. Setup baut dabei auch die Raytracing-Programme neu"""
        self.neue_version(2, **mehr)
        self.assertEqual(update.einbauen(self.orte, ja=True, repo=self.repo), 0, self.sagt)
        if strahlen:
            self.satz('neu')
        z = self.alles()
        self.assertEqual((z['quelltext']['oben'], z['fenster'] != self.alt['fenster'] or bool(mehr), z['satz']), ('2', True, 'neu' if strahlen else 'alt'))
        return z

    def zurueck(self):
        self.assertEqual(update.zurueck(self.orte, self.repo), 0, self.sagt)
        return self.alles()

    def stand(self):
        return update.stand(self.orte, self.repo)

    def nur_umschalten(self, baum, orte, *worte, echt=update.einrichten):
        return echt(baum, orte, *worte) if worte[0] == 'umschalten' else dict(id=git(baum, 'rev-parse', '--short=12', 'HEAD'))

    def bereit(self):
        """Alles liegt bereit, umgestellt ist noch nichts"""
        ziel = update.rueckziel(self.orte, self.repo)
        with update.baum(self.orte, self.repo, ziel['commit']) as ort:
            update.bereitlegen(self.orte, self.repo, ort, ziel)

    def schritte(self, wirft):
        """Alles liegt bereit, und das Umstellen wird bei jedem seiner Schritte einmal gestoert: Vor der n-ten Zeile von update.stellen kommt `wirft`. Liefert n, bis
        es einmal ganz durchgeht"""
        w, sicher = self.w, self.w.with_name(self.w.name+'-sicher')
        self.bereit()
        sp.run(['/bin/cp', '-cRp', str(w), str(sicher)], check=True)
        self.addCleanup(shutil.rmtree, sicher)
        for n in itertools.count(1):
            zaehler = itertools.count(1)

            def zeile(rahmen, art, _):
                if art == 'line' and next(zaehler) == n:
                    sys.settrace(None)
                    raise wirft
                return zeile
            sys.settrace(lambda rahmen, *_: zeile if rahmen.f_code is update.stellen.__code__ else None)
            try:
                yield n
            finally:
                sys.settrace(None)
            if next(zaehler) <= n:
                return
            for name in ('repo', 'heim'):
                shutil.rmtree(w/name)
                sp.run(['/bin/cp', '-cRp', str(sicher/name), str(w/name)], check=True)
            p = self.repo/'aus/zurueck/plan.json'                           # die Kopien sind andere Ordner als die auf dem Zettel
            plan = json.loads(p.read_text())
            plan.update(teil=update.nummer(self.repo/'aus/zurueck/tools'), satz=[plan['satz'][0], update.nummer(self.privat/plan['satz'][0])])
            p.write_text(json.dumps(plan))

    def alles_da(self):
        """Wie alles(), auch wenn gerade kein Fenster dasteht"""
        if not (self.repo/'aus/HybridMac.app').exists():
            return dict(quelltext={p.relative_to(self.repo).as_posix(): p.read_text() for p in (self.repo/'tools').rglob('*') if p.is_file()})
        return self.alles()

    def suchen(self, wann):
        with mock.patch.object(update.time, 'time', return_value=wann):
            return update.von_selbst(self.orte, self.repo)['state']


class LetzteMeldung(MitZweiUpdates):
    def test_sie_sagt_was_zu_tun_ist(self):
        """Das Fenster zeigt nur die letzte Meldung, der Rest steht hinter "Show all". Also gehoert der Neustart des Fensters dort hinein, auch nach dem Ja zu neuen Shadern"""
        self.neue_version(2)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertRegex(self.sagt[-1]['text'], r'^Version \w+ is in use now\. Please quit and reopen HybridMac\.$')
        self.neue_version(3, baustoff='gut key2')
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 4, self.sagt)
        for zeichen in (signal.SIGTERM, signal.SIGHUP):                     # main stellt sie um
            self.addCleanup(signal.signal, zeichen, signal.getsignal(zeichen))
        with mock.patch.object(update, 'REPO', self.repo), mock.patch.object(update, 'ALS_JSON', False):
            self.assertEqual(update.main(['--pfade', str(self.w/'heim/pfade.json'), '--json', 'switch', self.sagt[-1]['id'], '--yes']), 0, self.sagt)
        self.assertRegex(self.sagt[-1]['text'], r'^Version \w+ is in use now\. Please quit and reopen HybridMac\. Please prepare the shaders again\.$')
        self.neue_version(4, baustoff='gut key2', **{'tools/starter/app/build.sh': '#!/bin/zsh\nprint kaputt >&2\nexit 1\n'})
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertRegex(self.sagt[-1]['text'], r'^Version \w+ is in use now\. The window could not be rebuilt, the old one keeps working\.$')
        self.assertRegex(self.sagt[-2]['text'], r'^The window could not be rebuilt, the old one keeps working: .')

    def test_auch_wenn_es_im_terminal_fragt(self):
        """Dort fragt es selbst, ob es umschalten soll. Der Satz zum Fenster steht auch dann in der letzten Meldung"""
        self.neue_version(2, baustoff='gut key2')
        for zeichen in (signal.SIGTERM, signal.SIGHUP):                     # main stellt sie um
            self.addCleanup(signal.signal, zeichen, signal.getsignal(zeichen))
        with mock.patch.object(update, 'REPO', self.repo), mock.patch.object(update.einbauen, '__defaults__', (False, self.repo)), \
                mock.patch.object(sys, 'stdin', mock.Mock(isatty=lambda: True)), mock.patch('builtins.input', return_value='y'):
            self.assertEqual(update.main(['--pfade', str(self.w/'heim/pfade.json'), 'install']), 0, self.sagt)
        self.assertRegex(self.sagt[-1]['text'], r'^Version \w+ is in use now\. Please quit and reopen HybridMac\. Please prepare the shaders again\.$')
        self.assertEqual((self.fassung(), self.stand()['unfinished']), (git(self.repo, 'rev-parse', '--short=12', 'HEAD'), ''))

    def test_auch_wenn_der_vermerk_nicht_mehr_passt(self):
        """Die neue Version ist schon in Benutzung, und erst dann ist die Platte voll: Das Update ist fertig, und der Rueckweg findet die davor trotzdem"""
        self.neue_version(2)
        with mock.patch.object(update, 'merken', side_effect=OSError(28, 'voll')):
            self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertRegex(self.sagt[-1]['text'], r'^Version \w+ is in use now\. Please quit and reopen HybridMac\.$')
        self.assertEqual(self.zurueck(), self.alt)


class Angehalten(MitZweiUpdates):
    """Jemand hielt das Update an, als der Quelltext schon der neue war und nur noch das Fenster und das Umschalten fehlten"""
    def anhalten(self, n=2, **mehr):
        self.neue_version(n, **mehr)
        vorher = self.fassung()
        with mock.patch.object(update, 'hinstellen', side_effect=KeyboardInterrupt), self.assertRaises(KeyboardInterrupt):
            update.einbauen(self.orte, repo=self.repo)
        self.assertEqual(((self.repo/'oben').read_text(), self.fassung(), update.nachsehen(self.repo)['state']), (str(n), vorher, 'current'))

    def fertig(self):
        """Danach ist alles neu, und niemand spricht mehr davon"""
        z = self.alles()
        self.assertEqual((git(self.repo, 'rev-parse', '--short=12', 'HEAD'), z['fenster'] != self.alt['fenster'], z['aus']), (z['fassung'], True, self.alt['aus']))
        self.assertEqual((self.stand()['unfinished'], update.gesucht(self.orte, self.repo)['text']), ('', 'You have the newest version.'))
        return z

    def test_es_steht_da_und_update_macht_es_fertig(self):
        self.anhalten()
        z = update.gesucht(self.orte, self.repo)
        self.assertEqual((z['state'], z['text'], z['subjects'], self.stand()['unfinished']), ('new', update.HALB, [], update.HALB))
        # ohne Netz, und ohne noch einmal zu bauen
        with mock.patch.object(update, 'holen', side_effect=update.Kein('offline', 'GitHub is not reachable.')), mock.patch.object(update, 'baum', side_effect=AssertionError('built again')):
            self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertIn('is in use now.', self.sagt[-1]['text'])
        self.fertig()
        self.assertEqual(self.zurueck(), self.alt)                       # und der Rueckweg fuehrt dorthin, wo es vorher war

    def test_gleich_wieder_zurueck(self):
        self.anhalten()
        self.assertEqual(self.zurueck(), self.alt)
        self.assertEqual((self.stand()['unfinished'], update.gesucht(self.orte, self.repo)['text']), ('', 'One new change.'))

    def test_inzwischen_gibt_es_noch_etwas_neueres(self):
        self.anhalten()
        self.neue_version(3)
        self.assertEqual((update.gesucht(self.orte, self.repo)['text'], self.stand()['unfinished']), ('One new change.', ''))
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertEqual(self.fertig()['quelltext']['oben'], '3')
        self.assertEqual(self.zurueck(), self.alt)

    def test_spaeter_gesagt(self):
        """Vor dem Umschalten fragt es, wenn die Shader neu vorbereitet werden muessen. Nach "Later" ist es genauso halb fertig, und beim naechsten Mal fragt es wieder"""
        self.neue_version(2, baustoff='gut key2')
        for ja, code in ((False, 4), (False, 4), (True, 0)):
            self.assertEqual(update.einbauen(self.orte, ja, self.repo), code, self.sagt)
            self.assertEqual(self.stand()['unfinished'], update.HALB if code else '')
        self.fertig()

    def test_nur_was_wirklich_halb_fertig_ist(self):
        self.assertEqual(self.stand()['unfinished'], '')
        self.anhalten()
        p = self.w/'heim/pfade.json'
        for fassung in (None, git(self.repo, 'rev-parse', '--short=12', 'HEAD')+'-abcdef'):      # Setup ist noch nicht fertig; gebaut mit eigenen Aenderungen aus genau diesem Stand
            p.write_text(json.dumps(dict(json.loads(p.read_text()), fassung=fassung)))
            self.assertEqual(self.stand()['unfinished'], '', fassung)

    def test_selbst_eine_andere_genommen(self):
        """Das neue war schon in Benutzung, und jemand nimmt im Terminal die gebaute Fassung davor: Das ist kein halbes Update"""
        davor = self.fassung()
        self.zweites(strahlen=False)
        self.assertEqual((update.umschalten(self.orte, davor, repo=self.repo), self.fassung(), self.stand()['unfinished']), (0, davor, ''))

    def test_stop(self):
        """Der ganze Weg, mit dem Zeichen, das die App schickt: Der Bau des Fensters endet mit, und die letzte Meldung sagt, was zu tun ist"""
        self.neue_version(2, **{'tools/starter/app/build.sh': '#!/bin/zsh\nprint $$ > %s\nexec sleep 30\n' % (self.w/'fenster-pid')})
        code = ('import re, sys\nfrom pathlib import Path\nsys.path[:0] = %r\nimport update\nupdate.EIGENE_ADRESSE, update.NUR = re.compile(".*"), ("-c", "protocol.file.allow=always")\n'
                'update.REPO = Path(%r)\nupdate.einbauen.__defaults__ = (False, update.REPO)\nsys.exit(update.main(["--pfade", %r, "--json", "install"]))' %
                ([str(Path(update.__file__).parent)], str(self.repo), str(self.w/'heim/pfade.json')))
        p = sp.Popen([sys.executable, '-I', '-B', '-c', code], stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.STDOUT, text=True)
        self.addCleanup(p.kill)
        marke, ende = self.w/'fenster-pid', time.monotonic()+60
        while not (marke.exists() and marke.read_text().strip()) and p.poll() is None and time.monotonic() < ende:
            time.sleep(.05)
        p.send_signal(signal.SIGTERM)
        aus = p.communicate(timeout=60)[0]
        z = json.loads(aus.splitlines()[-1])
        self.assertEqual((p.returncode, z['art'], z['text']), (3, 'paused', 'Stopped. The version you had stays in use. '+update.HALB), aus)
        with self.assertRaises(ProcessLookupError):
            os.kill(int(marke.read_text()), 0)
        self.assertEqual(self.stand()['unfinished'], update.HALB)

    def test_stop_waehrend_git_schreibt(self):
        """Dann zaehlt es erst danach: Der Quelltext ist ganz der neue, und "Update" macht den Rest"""
        self.addCleanup(signal.signal, signal.SIGINT, signal.signal(signal.SIGINT, signal.default_int_handler))      # im Hintergrund gestartet, uebergeht Python das Zeichen
        self.neue_version(2)
        with mock.patch.object(update, 'git', self.mit_stop(update.git, 'merge')), self.assertRaises(KeyboardInterrupt):
            update.einbauen(self.orte, repo=self.repo)
        self.assertEqual(((self.repo/'oben').read_text(), update.eigene_aenderungen(self.repo), self.stand()['unfinished']), ('2', False, update.HALB))
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.fertig()

    def test_stop_ganz_am_ende(self):
        """Das Umschalten dauert keine Sekunde. "Stop" haelt es nicht mehr an, und niemand sagt, die alte Version sei noch in Benutzung"""
        self.neue_version(2)
        with mock.patch.object(update, 'einrichten', self.mit_stop(update.einrichten, 'umschalten')), mock.patch.object(update, 'merken', self.mit_stop(update.merken)):
            self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertIn('is in use now.', self.sagt[-1]['text'])
        self.assertEqual(update.zustand(self.orte)['current'], self.fertig()['fassung'])

    @staticmethod
    def mit_stop(echt, wort=None):
        """Dasselbe, aber genau davor kommt das Zeichen von "Stop" """
        def tun(*worte, **mehr):
            if wort in (None, *worte):
                os.kill(os.getpid(), signal.SIGINT)
            return echt(*worte, **mehr)
        return tun


class Rueckweg(MitZweiUpdates):
    """Der Knopf "Go back to previous version", und was davor und danach dasteht"""
    def test_ein_klick_und_alles_ist_wie_vorher(self):
        """Fassung, Quelltext, Fenster und Raytracing-Programme, und das ohne Netz. Danach geht es genauso wieder nach vorn, ohne neuen Bau"""
        self.assertEqual(self.alt['quelltext']['tools/nur1/x'], 'x')
        neu = self.zweites()
        self.assertEqual(set(neu['quelltext']) ^ set(self.alt['quelltext']), {'nur1/x', 'nur2/x', 'tools/nur1/x', 'tools/nur2/x'})
        satz = self.stand()['note']
        self.assertRegex(satz, r'^"Go back" makes everything as it was with version [0-9a-f]{7} of \d{1,2} \w{3} \d{4}\. Your settings, saves and shaders stay\.$')
        self.assertIn(git(self.repo, 'rev-parse', '--short=7', 'HEAD~1'), satz)
        fern = (self.w/'fern').rename(self.w/'weg')
        self.assertEqual(self.zurueck(), self.alt)
        self.assertRegex(self.sagt[-1]['text'], '^You are back on version .* quit and reopen HybridMac .*"Check for updates"')
        self.assertEqual((self.sagt[-1]['shaders_again'], self.stand()['previous'], list((self.w/'heim/updates').iterdir())), (False, '', []))
        app = (self.repo/'aus/HybridMac.app').stat().st_ino                 # Start.command baut es danach nicht noch einmal
        self.assertEqual((update.hinstellen(self.orte, self.repo)[0], (self.repo/'aus/HybridMac.app').stat().st_ino), (0, app))
        self.assertEqual(git(self.repo, 'worktree', 'list').count('\n'), 0)
        fern.rename(self.w/'fern')
        (self.w/'heim/fassungen'/(neu['fassung']+'.left')).rename(self.w/'heim/fassungen'/neu['fassung'])         # das macht Setup (einrichten.py, fertig)
        with mock.patch.object(update, 'einrichten', self.nur_umschalten):
            self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.satz('neu')
        self.assertEqual(self.alles(), neu)
        self.assertEqual(self.zurueck(), self.alt)                          # und noch einmal

    def test_vorher_geht_etwas_schief(self):
        """Solange noch nichts umgestellt ist, aendert sich nichts, auch wenn jemand auf Stop drueckt. Beim Umstellen selbst zaehlt das nicht mehr"""
        neu = self.zweites()
        for name, fehler in (('selbsttest', ValueError('x')), ('selbsttest', KeyboardInterrupt()), ('tauschen', OSError(45, 'x')), ('rufen', KeyboardInterrupt()), ('nummer', Strom())):
            with mock.patch.object(update, name, side_effect=fehler), self.assertRaises((ValueError, KeyboardInterrupt, Strom)):
                update.zurueck(self.orte, self.repo)
            shutil.rmtree(self.repo/'aus/zurueck', ignore_errors=True)
            self.assertEqual((self.alles(), update.offen(self.repo)), (neu, None), name)
        for ziel, satz in (('x', 'does not start on this Mac'), ('build.sh', 'could not be built')):
            echt = update.rufen
            with mock.patch.object(update, 'rufen', lambda b, *a, **k: (1, ['kaputt']) if ('state' in b if ziel == 'x' else b[-2].endswith(ziel)) else echt(b, *a, **k)), \
                    self.assertRaisesRegex(ValueError, satz+'.*Nothing was changed'):
                update.zurueck(self.orte, self.repo)
            self.assertEqual(self.alles(), neu)
        self.addCleanup(signal.signal, signal.SIGINT, signal.signal(signal.SIGINT, signal.default_int_handler))
        echt = update.einrichten

        def stop(*worte):
            for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
                os.kill(os.getpid(), s)
            return echt(*worte)
        with mock.patch.object(update, 'einrichten', stop):
            self.assertEqual(self.zurueck(), self.alt)
        with self.assertRaises(KeyboardInterrupt):                          # danach gilt es wieder
            os.kill(os.getpid(), signal.SIGINT)
            time.sleep(1)

    def test_eigenes_bleibt(self):
        """Geaenderte Dateien, eigene Commits und Dateien, die im Weg laegen: Es sagt Nein und warum, und nichts ist angefasst"""
        neu = self.zweites()
        for weg, satz in (('oben', 'files in this copy were changed'), ('tools/starter/starter.py', 'files in this copy were changed'), ('nur1/x', 'Nothing was changed.*nur1/x'),
                          ('tools/nur1/x', 'Nothing was changed.*tools/nur1/x'), (None, 'commits of its own')):
            war = (self.repo/weg).read_text() if weg and (self.repo/weg).exists() else None
            if weg:
                (self.repo/weg).parent.mkdir(exist_ok=True)
                (self.repo/weg).write_text('von Hand')
            else:
                git(self.repo, 'commit', '-q', '--allow-empty', '-m', 'Mein Commit')
            vorher = self.alles()
            with self.assertRaisesRegex(update.Kein, '(?i)'+satz) as err:
                update.zurueck(self.orte, self.repo)
            self.assertEqual((err.exception.art, self.alles()), ('local', vorher))
            if weg:
                (self.repo/weg).unlink() if war is None else (self.repo/weg).write_text(war)
        git(self.repo, 'reset', '-q', '--hard', 'HEAD~1')
        self.assertEqual((self.alles(), self.zurueck()), (neu, self.alt))

    def test_eigenes_aus_der_zwischenzeit_bleibt(self):
        """Selbsttest und Fensterbau dauern Minuten, und solange arbeitet vielleicht jemand in diesem Ordner. Was er aendert oder eincheckt, ueberschreibt der Rueckweg
        nicht, und eine neue Datei kommt mit. Wird solange die Platte voll, faengt er gar nicht erst an"""
        neu, echt, vorher = self.zweites(), update.rufen, []

        def mittendrin(tun):
            def rufen(befehl, *a, **k):
                r = echt(befehl, *a, **k)
                if befehl[1].endswith('heim/updates/%s/tools/starter/app/build.sh' % self.alt['fassung']):      # gerade ist das Fenster gebaut
                    tun()
                    vorher.append(dict(self.alles(), aus=0))
                return r
            return mock.patch.object(update, 'rufen', rufen)

        def schreiben(name):
            (self.repo/name).parent.mkdir(exist_ok=True)
            (self.repo/name).write_text('von Hand')
        for name, satz in (('oben', 'files in this copy were changed'), ('tools/starter/starter.py', 'files in this copy were changed'), ('nur1/x', 'Nothing was changed.*nur1/x'),
                           (None, 'commits of its own')):
            with mittendrin(lambda: schreiben(name) if name else git(self.repo, 'commit', '-q', '--allow-empty', '-m', 'Mein Commit')), \
                    self.assertRaisesRegex(update.Kein, '(?i)'+satz):
                update.zurueck(self.orte, self.repo)
            self.assertEqual((dict(self.alles(), aus=0), update.offen(self.repo)), (vorher[-1], None))
            git(self.repo, 'checkout', '-q', '.')
            shutil.rmtree(self.repo/'nur1', ignore_errors=True)
        git(self.repo, 'reset', '-q', '--hard', 'HEAD~1')
        frei = iter((2**40, 2**29))
        with mock.patch.object(update.shutil, 'disk_usage', lambda p: mock.Mock(free=next(frei))), self.assertRaisesRegex(ValueError, 'needs 1 GB'):
            update.zurueck(self.orte, self.repo)
        self.assertEqual(self.alles(), neu)
        with mittendrin(lambda: schreiben('tools/starter/dazu')):
            self.assertEqual(self.zurueck()['quelltext'], dict(self.alt['quelltext'], **{'tools/starter/dazu': 'von Hand'}))

    def test_nicht_neben_etwas_anderem(self):
        """Spiel, Setup und Update halten dieselbe Sperre, die Shader-Werkstatt hat noch eine"""
        neu, werk = self.zweites(), self.w/'heim/speicher/karte/werkstatt/sperre'
        with lauf.allein(self.orte), self.assertRaisesRegex(RuntimeError, 'running already'):
            update.zurueck(self.orte, self.repo)
        werk.parent.mkdir()
        with werk.open('w') as h:
            update.fcntl.flock(h, update.fcntl.LOCK_EX)
            with self.assertRaisesRegex(ValueError, 'running already'):
                update.zurueck(self.orte, self.repo)
        self.assertEqual((self.alles(), self.zurueck()), (neu, self.alt))

    def test_nicht_von_selbst_wieder(self):
        """Das Update, von dem jemand zurueckging, bietet das Fenster nicht von selbst an, auch nicht mit neuer Geschichte. Ein neueres schon, und ein Klick findet beide"""
        neu, jetzt = self.zweites(), time.time()
        self.orte.da = True
        self.zurueck()
        suchen = lambda h: (self.suchen(jetzt+h*3600), bool(update.wartet(self.orte, self.repo)))
        self.assertEqual((suchen(4), update.nachsehen(self.repo)['state']), (('quiet', False), 'new'))
        self.assertRegex(self.stand()['note'], 'You went back to an older version.*"Check for updates"')
        git(self.w/'fern', 'checkout', '-q', '--orphan', 'neu')             # auf GitHub neu geschrieben, jede Datei wie vorher
        git(self.w/'fern', 'commit', '-q', '-m', 'First public version')
        git(self.w/'fern', 'branch', '-M', 'neu', 'main')
        self.assertEqual(suchen(8), ('quiet', False))
        self.neue_version(3)
        self.assertEqual(suchen(12), ('new', True))
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertEqual(((self.repo/'oben').read_text(), suchen(16)), ('3', ('current', False)))
        self.assertRegex(self.stand()['note'], '^"Go back" makes everything as it was with version '+self.alt['fassung'][:7])
        self.assertEqual((self.zurueck(), neu['fassung'] in str(self.stand())), (self.alt, False))

    def test_auch_das_fenster_von_damals_schweigt(self):
        """Sucht es schon selbst nach Updates, kennt `left` aber noch nicht, kennt es doch "Later": Einen Tag lang bietet es das verlassene nicht an, ein neueres schon"""
        neu, jetzt = self.zweites(), time.time()

        def fragt(stunden):
            z = json.loads((self.w/'heim/update.json').read_text())
            (self.w/'heim/update.json').write_text(json.dumps({k: v for k, v in z.items() if k not in ('left', 'back_to')}))      # was sie davon versteht
            with mock.patch.object(update.time, 'time', return_value=jetzt+stunden*3600):
                return bool(update.wartet(self.orte, self.repo))
        self.zurueck()
        self.assertEqual([fragt(h) for h in (1, 23, 25)], [False, False, True])
        (self.w/'heim/fassungen'/(neu['fassung']+'.left')).rename(self.w/'heim/fassungen'/neu['fassung'])
        with mock.patch.object(update, 'einrichten', self.nur_umschalten):
            self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.neue_version(3)
        update.nachsehen(self.repo)                                        # dieses hat es schon gefunden, bevor jemand zurueckgeht
        self.zurueck()
        self.assertTrue(fragt(1))

    def test_die_alte_version_bietet_nichts_halbes_an(self):
        """Ihr Fenster hat Knoepfe, die nur das Programm tauschen: "Use the new version" fuer die neueste gebaute, "Go back" fuer previous. Beide bleiben weg"""
        self.neue_version(2, baustoff='gut key2')                          # dieses Update kam nie in Benutzung ("Later")
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 4)
        z = self.stand()
        self.assertEqual((z['version'], z['previous'], z['versions'][0]['id'] == git(self.repo, 'rev-parse', '--short=12', 'HEAD')), (self.alt['fassung'],)*2+(True,))
        with mock.patch.object(update, 'einrichten', side_effect=AssertionError('einrichten')):      # sie laeuft ja schon. Setup setzte beim Umschalten ein, was erst zur neuen gehoert
            self.assertEqual(self.zurueck(), self.alt)
        self.neue_version(3)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertEqual(self.zurueck(), self.alt)
        z = json.loads((self.w/'heim/update.json').read_text())
        self.assertEqual((z.get('previous'), z['current'], [x['id'] for x in self.stand()['versions']][0]), (None, self.alt['fassung'], self.alt['fassung']))
        self.assertEqual(len(list((self.w/'heim/fassungen').glob('*.left'))), 2)

    def test_shader_noch_einmal(self):
        """Muss danach alles noch einmal vorbereitet werden, steht es vorher da und nachher. Der alte Satz Raytracing-Programme kommt nur zurueck, wenn es ihn noch gibt
        und die alte Version den neuen nicht versteht"""
        self.zweites(baustoff='gut key2')
        self.assertRegex(self.stand()['note'], 'Your settings and saves stay. Click "Make native" afterwards: the shaders have to be prepared again.$')
        self.assertEqual(self.zurueck()['satz'], 'alt')
        self.assertRegex(self.sagt[-1]['text'], 'Please click "Make native" once')
        self.neue_version(3)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0)
        self.satz('neu 3')
        alte = [p for p in self.privat.glob('ersatz.before-*') if (p/'1.compute.dxil').read_text() == 'alt']
        self.assertNotIn('Make native', self.stand()['note'])
        for p in alte:
            (p/'2.compute.dxil').write_text('von Hand')                    # nicht mehr der, zu dem die Shader gehoeren
        self.assertEqual((self.zurueck()['satz'], self.sagt[-1]['shaders_again']), ('neu 3', True))
        for p in alte:
            shutil.rmtree(p)
        self.neue_version(4)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0)
        self.assertIn('Make native', self.stand()['note'])

    def test_ein_schalter_den_die_alte_version_nicht_kennt(self):
        """Sie nimmt keinen Shader, der mit "M3/M4 Experimental Shader Speedup" vorbereitet ist, wenn sie diesen Schalter noch nicht hat. Auch das steht vorher da und nachher"""
        mit, wahl = {'tools/starter/kern/optionen.py': "Option('m5_shaders', 'M3/M4 Experimental Shader Speedup')\n"}, self.w/'heim/auswahl.json'
        self.zweites(**mit)
        for wert, noch_einmal in (('off', False), ('on', True)):
            wahl.write_text(json.dumps(dict(m5_shaders=wert)))
            self.assertEqual('Click "Make native" afterwards' in self.stand()['note'], noch_einmal)
        self.zurueck()
        self.assertEqual((self.sagt[-1]['shaders_again'], 'Please click "Make native" once' in self.sagt[-1]['text']), (True, True))
        for n in (3, 4):
            self.neue_version(n, **mit)
            self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0)
        self.assertRegex(self.stand()['note'], 'shaders stay.$')          # die davor kennt ihn
        wahl.write_text('[')
        self.assertRegex(self.stand()['note'], 'shaders stay.$')

    def test_neue_geschichte_und_spaeter(self):
        """Auf GitHub ist die Geschichte neu geschrieben, und das Update kam nie in Benutzung ("Later"): Es geht zu der Version, die laeuft, und nicht noch eine weiter"""
        zwei = self.zweites(strahlen=False)
        git(self.w/'fern', 'checkout', '-q', '--orphan', 'neu')
        self.neue_version(3, baustoff='gut key2')
        git(self.w/'fern', 'branch', '-M', 'neu', 'main')
        self.assertEqual((update.einbauen(self.orte, repo=self.repo), (self.repo/'oben').read_text(), self.fassung()), (4, '3', zwei['fassung']))
        self.assertEqual(self.stand()['previous'], zwei['fassung'])
        self.assertEqual(self.zurueck(), zwei)

    def test_die_alte_version_versteht_den_neuen_satz(self):
        """Dann bleibt er liegen: Sie weiss selbst, welche Shader damit noch gelten"""
        self.neue_version(2, **{'tools/shader-werkstatt/kern.py': 'def satz_basis(o):\n    pass\n'})
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0)
        self.neue_version(3)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0)
        self.satz('neu')
        self.assertNotIn('Make native', self.stand()['note'])
        self.assertEqual((self.zurueck()['satz'], self.sagt[-1]['shaders_again'], (self.repo/'oben').read_text()), ('neu', False, '2'))

    def test_ohne_git_daten(self):
        """Als ZIP geladen, und die Version davor ist noch gebaut da: Dann fragt es nach den Git-Daten, wie beim Update, und geht denselben Weg"""
        zip = {'.gitattributes': update.ARCHIV+' export-subst\n', update.ARCHIV: '$Format:%H %cs$\n', 'install.sh': 'source=${WINMAC_HYBRID_SOURCE:-%s}\n' % (self.w/'fern')}
        self.neue_version(1, **zip)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0)
        eins = self.fassung()
        self.neue_version(2, **zip)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0)
        o = self.w/'als-zip'
        o.mkdir()
        sp.run(['/usr/bin/tar', '-x', '-C', str(o)], input=sp.run(['/usr/bin/git', '-C', str(self.w/'fern'), 'archive', 'HEAD'], check=True, capture_output=True).stdout, check=True)
        z = update.stand(self.orte, o)
        self.assertEqual((z['previous'], 'as it was with version %s. ' % eins[:7] in z['note'], 'Make native' in z['note']), (eins, True, False))
        p = self.w/'heim/fassungen'/eins/'fassung.json'
        for anders in ('anders', 'key1'):
            p.write_text(json.dumps(dict(json.loads(p.read_text()), shader_schluessel=anders)))
            self.assertEqual('Make native' in update.stand(self.orte, o)['note'], anders == 'anders')
        with mock.patch.object(update, 'fragen', lambda k, t: False), self.assertRaisesRegex(update.Kein, 'Nothing was downloaded'):
            update.zurueck(self.orte, o)
        self.assertEqual(((o/'oben').read_text(), (o/'.git').exists(), self.fassung() != eins), ('2', False, True))
        gefragt = []
        with mock.patch.object(update, 'fragen', lambda k, t: gefragt.append(k) or True):
            self.assertEqual(update.zurueck(self.orte, o), 0, self.sagt)
        self.assertEqual((gefragt, (o/'oben').read_text(), (o/'tools/nur1/x').exists(), git(o, 'rev-parse', '--short=12', 'HEAD'), git(o, 'status', '--porcelain'), self.fassung()),
                         (['git-data'], '1', True, eins, '', eins))

    def test_gebaut_mit_eigenen_aenderungen(self):
        """Der Quelltext dazu ist nirgends mehr: Dorthin fuehrt kein Knopf. Auch nicht zu einem Stand, den git nicht kennt"""
        self.zweites()
        f = self.w/'heim/fassungen'
        for name in (self.alt['fassung']+'-abcdef', '0'*12):
            (f/self.alt['fassung']).rename(f/name)
            update.merken(self.orte, previous=name)
            self.assertEqual((self.stand()['previous'], self.stand()['note']), ('', ''))
            (f/name).rename(f/self.alt['fassung'])


class StromWeg(MitZweiUpdates):
    """Mitten im Rueckweg geht der Mac aus"""
    def test_der_strom_faellt_aus(self):
        """Bei jedem Schritt des Umstellens. In tools/ liegt danach immer eine Version ganz. Ist es noch die neue, macht sie es beim naechsten Oeffnen fertig"""
        neu, offen = self.zweites(), []
        werkzeug = lambda z: {p: t for p, t in z['quelltext'].items() if p.startswith('tools/')}
        for n in self.schritte(Strom()):
            with contextlib.suppress(Strom):
                update.umstellen(self.orte, self.repo)
            offen.append(bool(update.offen(self.repo)))
            self.assertEqual(werkzeug(self.alles_da()), werkzeug(neu if offen[-1] else self.alt), n)
            if offen[-1]:
                for p in ('index.lock', 'HEAD.lock', 'ORIG_HEAD.lock', 'refs/heads/main.lock'):      # git war gerade am Schreiben
                    (self.repo/'.git'/p).touch()
                with lauf.allein(self.orte):
                    self.assertFalse(update.weiter(self.repo))              # solange er noch laeuft, stoert ihn niemand
                self.assertTrue(update.weiter(self.repo))
            self.assertFalse(update.weiter(self.repo))
            shutil.rmtree(self.repo/'aus/zurueck', ignore_errors=True)      # nach dem letzten Schritt ist es nur noch Ballast
            self.assertEqual((self.alles(), list((self.repo/'.git').rglob('*.lock'))), (self.alt, []), n)      # eine Sperre, die liegen bliebe, hielte jedes spaetere Update auf
        self.assertGreater(len(offen), 15)
        self.assertEqual((offen, offen[0]), (sorted(offen, reverse=True), True))

    def test_der_strom_faellt_ganz_am_ende_aus(self):
        """tools/ ist getauscht, nur der Zettel liegt noch da: Es ist fertig, und niemand faengt noch einmal an, auch nicht nach dem naechsten Update"""
        self.zweites()
        self.bereit()
        with mock.patch.object(update, 'festhalten', side_effect=[None, Strom()]), self.assertRaises(Strom):
            update.umstellen(self.orte, self.repo)
        self.assertEqual((dict(self.alles(), aus=0), (self.repo/'aus/zurueck/plan.json').exists(), update.weiter(self.repo)), (dict(self.alt, aus=0), True, None))
        self.neue_version(3)
        self.assertEqual(update.einbauen(self.orte, repo=self.repo), 0, self.sagt)
        self.assertEqual((update.weiter(self.repo), (self.repo/'oben').read_text()), (None, '3'))
        self.assertEqual(self.zurueck(), self.alt)

    def test_erst_fest_dann_der_naechste_schritt(self):
        """Was der Zettel nennt, liegt sicher auf der Platte, bevor es ihn gibt, und er selbst, bevor sich etwas aendert. tools/ kommt erst, wenn alles andere fest ist"""
        self.zweites()
        folge, zettel = [], self.repo/'aus/zurueck/plan.json'

        def merke(name, echt=None):
            return mock.patch.object(update, name, lambda *a: (folge.append(name+' '*zettel.exists()), echt and echt(*a))[1])
        with merke('festhalten'), merke('tauschen', update.tauschen), merke('einrichten', update.einrichten):
            self.zurueck()
        self.assertEqual(folge, ['tauschen']*2+['festhalten', 'festhalten ', 'tauschen ', 'einrichten ', 'festhalten ', 'tauschen ', 'festhalten '])
        with mock.patch.object(update.ctypes, 'CDLL') as c, mock.patch.object(update.os, 'sync') as sync:
            for geht_nicht in (0, 1):
                c.return_value.sync_volume_np.return_value = geht_nicht
                update.festhalten(self.repo)
                c.return_value.sync_volume_np.assert_called_with(os.fsencode(self.repo), 3)      # wartet, bis alles dort ist
                self.assertEqual(sync.call_count, geht_nicht)

    def test_nach_dem_strom_ist_die_platte_voll(self):
        """Dann bleibt es bei der neuen Version, ganz. Klappt nicht einmal das, faengt nichts an, bis der Grund weg ist: Sonst liefe eine Mischung"""
        neu = self.zweites()
        self.bereit()
        with mock.patch.object(update, 'hinstellen', side_effect=Strom()), self.assertRaises(Strom):
            update.umstellen(self.orte, self.repo)
        with mock.patch.object(update, 'rufen', side_effect=OSError(28, 'voll')), self.assertRaisesRegex(update.Halb, 'only half done.* The disk is full. Please solve that'):
            update.weiter(self.repo)
        self.assertTrue(update.offen(self.repo))
        with mock.patch.object(update, 'hinstellen', return_value=(1, ['voll'])):
            self.assertFalse(update.weiter(self.repo))
        self.assertEqual((self.alles(), self.zurueck()), (neu, self.alt))


class PlatteVoll(MitZweiUpdates):
    """Ein Schritt des Rueckwegs geht nicht"""
    def test_die_platte_ist_voll(self):
        """Oder etwas anderes geht schief, bei jedem Schritt des Umstellens einmal: Dann ist alles wieder, wie es war"""
        neu, fehler, merk = self.zweites(), [], (self.w/'heim/update.json').read_text()
        for n in self.schritte(OSError(28, 'voll')):
            try:
                self.assertIsNone(update.umstellen(self.orte, self.repo))
                fehler.append(False)
            except ValueError as err:
                self.assertRegex(str(err), 'did not work, and everything is as it was before. The disk is full.')
                fehler.append(True)
            self.assertFalse((self.repo/'aus/zurueck/plan.json').exists(), n)
            shutil.rmtree(self.repo/'aus/zurueck', ignore_errors=True)
            self.assertEqual(self.alles(), neu if fehler[-1] else self.alt, n)      # auf einen leeren Ordner, der liegen bleibt, kommt es nicht an: Da geht es weiter
            self.assertEqual(json.loads((self.w/'heim/update.json').read_text()) == json.loads(merk), fehler[-1], n)
        self.assertGreater(sum(fehler), 15)
        self.assertLessEqual(len(fehler)-sum(fehler), 2)

    def test_nichts_geht_mehr(self):
        """Die Platte ist ganz voll: Auch nach vorn liesse sich nichts mehr schreiben. Das braucht es dann auch nicht, denn geaendert hat sich noch nichts"""
        neu = self.zweites()
        self.bereit()
        voll = {name: mock.Mock(side_effect=OSError(28, 'voll')) for name in ('einrichten', 'merken', 'rufen')}
        with mock.patch.multiple(update, **voll), self.assertRaisesRegex(ValueError, 'did not work, and everything is as it was before. The disk is full.'):
            update.umstellen(self.orte, self.repo)
        self.assertEqual((update.offen(self.repo), dict(self.alles(), aus=0)), (None, dict(neu, aus=0)))

    def test_was_es_dazu_sagt(self):
        self.zweites()
        with mock.patch.object(update, 'hinstellen', return_value=(1, ['No space left on device'])), self.assertRaisesRegex(
                ValueError, 'did not work, and everything is as it was before. The window could not be replaced. No space'):
            update.zurueck(self.orte, self.repo)


def bekannt(commit):
    """Fehlt in einem Ordner ohne Git-Daten oder ohne die ganze Geschichte"""
    return sp.run(['/usr/bin/git', '-C', str(update.REPO), 'cat-file', '-e', commit+'^{commit}'], capture_output=True).returncode == 0


# Von diesen kommen die ersten, die zurueckgehen koennen. Keine davon kennt den ganzen Rueckweg schon. Die neueste zuerst; sie sucht schon selbst nach Updates
ALTE = [v for v in ('8ee2ec4', '0ea09ef', 'e831103', '8ed66eb', 'd853e39') if bekannt(v)]


@unittest.skipUnless(ALTE, 'this copy does not have the versions of before in its history')
class MitAlten(unittest.TestCase):
    """Die echten Versionen von damals mit dem Zustandsordner, den die heutige beschrieben hat: der echte Klick, das echte Setup, der echte Starter. Nur Wine, das
    Fenster und der Bau sind nachgemacht"""
    def ruf(self, *worte, code=0, **env):
        r = sp.run([sys.executable, '-I', '-B', *map(str, worte)], capture_output=True, text=True, timeout=120, env=dict(os.environ, HOME=str(self.w), WINMAC_PRUEFUNG_M4='1', **env))
        self.assertEqual(r.returncode, code, r.stdout[-3000:]+r.stderr[-3000:])
        return r.stdout

    def starter(self, *worte, skript='tools/starter/starter.py', **mehr):
        """Der Starter, der gerade im Projektordner liegt, mit den Bausteinen seiner eigenen Pruefungen: Sie nennen ein festes Geraet, und ein Spiel, das sonst auf
        diesem Mac laeuft, geht sie nichts an. Ebenso `skript`"""
        return self.ruf(self.repo/'tools/starter/pruefen/bausteine.py', self.repo/skript, '--pfade', self.pfade, *worte, **mehr)

    def fassung(self, kennung, wann):
        """Eine gebaute Fassung mit ihrem Wine, so wie Setup sie ablegt"""
        o, mac = self.heim/'fassungen'/kennung, self.w/'mac/hybrid'
        o.mkdir(parents=True)
        shutil.copytree(mac/'bruecke', o/'bruecke-arm')
        shutil.copy(mac/'probe.exe', o/'winmac.exe')
        (o/'fassung.json').write_text(json.dumps(dict(v=1, commit=kennung, gebaut=wann, shader_schluessel='0'*16, wine=dict(hybrid='w'), wine_aus='own', hybrid=True, fsr4=False)))

    def aufbauen(self, version):
        d = tempfile.TemporaryDirectory(prefix='.winmac-pruefung-', dir=Path.home()/'Library/Caches')
        self.addCleanup(d.cleanup)
        w = self.w = Path(d.name).resolve()
        fern, self.repo = w/'fern', w/'repo'
        fern.mkdir()
        git(fern, 'init', '-q')

        def stand(quelle, betreff):
            for p in fern.iterdir():
                if p.name != '.git':
                    shutil.rmtree(p) if p.is_dir() else p.unlink()
            sp.run(['/usr/bin/tar', '-x', '-C', str(fern)], input=quelle, check=True)
            (fern/'tools/starter/pruefen/test_optionen.py').unlink()       # die Probe jeder Kombination dauert, und um sie geht es hier nicht
            (fern/'tools/starter/app/build.sh').write_text(FENSTER % len(betreff))
            git(fern, 'add', '-A', '-f')
            git(fern, 'commit', '-q', '-m', betreff)
            return git(fern, 'rev-parse', '--short=12', 'HEAD')
        hier = lambda *b, **k: sp.run(b, cwd=update.REPO, check=True, capture_output=True, **k).stdout
        alt = stand(hier('/usr/bin/git', 'archive', version), 'alt')
        git(w, 'clone', '-q', str(fern), str(self.repo))
        dateien = [n for n in hier('/usr/bin/git', 'ls-files', '-z', '-c', '-o', '--exclude-standard').split(b'\0') if n and (update.REPO/os.fsdecode(n)).exists()]
        neu = stand(hier('/usr/bin/tar', '-c', '--null', '-T', '-', input=b'\0'.join(dateien)), 'die von heute')
        self.pfade = mac_bauen(w/'mac')
        self.heim = self.pfade.parent
        for d in ('wine-arm/w', 'prefix'):
            (self.heim/d).mkdir(parents=True)
        shutil.copytree(w/'mac/hybrid/wine', self.heim/'wine-arm/w', dirs_exist_ok=True)
        (self.heim/'wine-arm/w/fertig.json').write_text('{}')
        shutil.copytree(w/'mac/hybrid/prefix', self.heim/'prefix/hybrid-w', symlinks=True)
        self.fassung(alt, '2026-12-25 10:00')
        self.fassung(neu, '2026-12-26 10:00')
        pfade = json.loads(self.pfade.read_text())
        shutil.rmtree(self.heim/'nur-lokal', ignore_errors=True)
        (self.heim/'nur-lokal').mkdir()
        Path(pfade.pop('ersatz')).rename(self.heim/'nur-lokal/ersatz')
        self.pfade.write_text(json.dumps(pfade))
        return alt, neu

    def neue_version(self, alt, neu):
        """Das Update, und was es und ein Tag damit in den Zustandsordner schreiben"""
        self.ruf(self.repo/'tools/einrichten/einrichten.py', 'switch', alt, WINMAC_HYBRID_PFADE=str(self.pfade))
        self.starter('state', '--json', '--choice', '{"console": "s", "traffic": 0.7}', '--save')
        git(self.repo, 'pull', '-q')
        self.ruf(self.repo/'tools/einrichten/einrichten.py', 'switch', neu, WINMAC_HYBRID_PFADE=str(self.pfade))
        sp.run(['/bin/zsh', str(self.repo/'tools/starter/app/applications.sh')], check=True, capture_output=True, env=dict(os.environ, HOME=str(self.w), WINMAC_HYBRID_PFADE=str(self.pfade)))
        self.starter('state', '--json', '--popup', 'm5_shaders', '--button', 'on')
        self.starter('state', '--json', '--choice', '{"console": "x", "controller": "xbox"}', '--save')
        (self.heim/'vis-alias-dropout').touch()
        (self.heim/'einrichten.json').write_text(json.dumps(dict(raytracing='yes', fixes='yes', notes='yes', platz=True, raytracing_gleich={'x': 'y'}, dauer_s=dict(exe=3.0))))
        z = dict(previous=alt, current=neu, switched='2026-12-26 10:00', looked=int(time.time()), later='0'*40, later_at=1, auto=False)
        (self.heim/'update.json').write_text(json.dumps(z))
        self.assertEqual((json.loads((self.heim/'auswahl.json').read_text()).get('m5_shaders'), (self.heim/'m5-gefragt').is_file()), ('on', True))      # neu seit damals
        o = self.heim/'nur-lokal/ersatz'
        s = importlib.util.spec_from_file_location('werk', update.REPO/'tools/shader-werkstatt/kern.py')
        werk = importlib.util.module_from_spec(s)
        s.loader.exec_module(werk)
        basis = werk.basis_fuer(o)
        shutil.copytree(o, o.with_name('ersatz.before-20261226-100000'))
        next(o.glob('*.dxil')).write_text('neu gebaut')
        werk.schreib_json(o/'gebaut.json', dict(v=2, stand='neue Marke', dateien=werk.satz(o), basis=basis))

    def heil(self, alt):
        """Die alte Version laeuft, mit allem, was der Mensch eingestellt hat, und bietet nichts Halbes an"""
        self.assertEqual((git(self.repo, 'rev-parse', '--short=12', 'HEAD'), git(self.repo, 'status', '--porcelain')), (alt, ''))
        z = json.loads(self.starter('state', '--json'))
        self.assertNotIn('note', z['updates'])                              # so antwortet nur die alte
        self.assertEqual((z['setup']['done'], z['start'], z['choice']['traffic'], z['choice']['console'], z['choice']['controller']), (True, dict(ok=True, reason=''), 0.7, 'x', 'xbox'))
        self.assertEqual((z['updates']['version'], z['updates']['previous'], [v['id'] for v in z['updates']['versions']]), (alt, '', [alt]))
        versteht = 'def satz_basis(' in (self.repo/'tools/shader-werkstatt/kern.py').read_text()                   # dann bleibt der neue Satz Raytracing-Programme liegen
        self.assertEqual((self.heim/'nur-lokal/ersatz/gebaut.json').exists(), versteht)
        self.assertIn('This copy: '+alt[:7], self.ruf(self.repo/'tools/update/update.py', '--pfade', self.pfade, 'status'))
        self.assertIn('* '+alt, self.ruf(self.repo/'tools/einrichten/einrichten.py', 'versions', WINMAC_HYBRID_PFADE=str(self.pfade)))
        self.assertEqual((self.repo/'aus/HybridMac.app/Contents/Resources/version').read_text(), '%d\n' % len('alt'))
        self.starter('start')                                               # eine ganze Sitzung mit dem Schein-Wine
        self.assertEqual({n: json.loads((self.heim/'update.json').read_text()).get(n) for n in ('current', 'auto', 'later')},
                         dict(current=alt, auto=False, later=git(self.repo, 'rev-parse', update.GEHOLT)))


class AlteVersionen(MitAlten):
    def test_starten_nach_dem_rueckweg(self):
        for version in ALTE:
            with self.subTest(version):
                alt, neu = self.aufbauen(version)
                self.neue_version(alt, neu)
                z = json.loads(self.starter('state', '--json'))['updates']
                kennt_ihn = "'m5_shaders'" in git(update.REPO, 'show', version+':tools/starter/kern/optionen.py')      # "M3/M4 Experimental Shader Speedup", hier an. Die ersten haben ihn noch nicht
                self.assertEqual((z['version'], z['previous'], 'with version '+alt[:7] in z['note'], 'Make native' in z['note']), (neu, alt, True, not kennt_ihn))
                aus = self.starter('back', skript='tools/update/update.py')
                self.assertIn('You are back on version '+alt[:7], aus)
                self.heil(alt)


class AlteVersionenOhneStrom(MitAlten):
    def test_der_strom_faellt_aus(self):
        """Mitten im Umstellen ist der Rechner weg. Der naechste, der irgendetwas aufruft, macht es fertig, und schon seine Antwort kommt von der alten Version"""
        alt, neu = self.aufbauen(ALTE[0])
        (self.w/'tod.py').write_text('import os, sys\nsys.path.insert(0, %r)\nimport update\nwann = iter((0, 0, 1))\nupdate.festhalten = lambda *o: next(wann) and os._exit(9)\n'
                                     'update.main(sys.argv[1:])\n' % str(self.repo/'tools/update'))
        # Setup ruft update.py selbst, hier mit den Bausteinen davor
        (self.w/'setup.py').write_text('import runpy, subprocess, sys\nskript, bausteine, pfade = sys.argv[1:4]\nsys.argv[:4], echt = [skript], subprocess.run\n'
                                       'subprocess.run = lambda b, **k: echt([*b[:3], bausteine, b[3], "--pfade", pfade, *b[4:]] if b[-1:] == ["status"] else b, **k)\n'
                                       'runpy.run_path(skript, run_name="__main__")\n')
        self.neue_version(alt, neu)
        sp.run(['/bin/cp', '-cRp', str(self.w), str(self.w)+'-sicher'], check=True)
        self.addCleanup(shutil.rmtree, str(self.w)+'-sicher')
        for wer in (lambda: self.starter('state', '--json'), lambda: self.starter('--json', 'status', skript='tools/update/update.py'),
                    lambda: self.ruf(self.w/'setup.py', self.repo/'tools/einrichten/einrichten.py', self.repo/'tools/starter/pruefen/bausteine.py', self.pfade, 'versions', '--json',
                                     WINMAC_HYBRID_PFADE=str(self.pfade)),
                    lambda: self.starter('--json', 'back', skript='tools/update/update.py')):
            self.starter('back', skript=self.w/'tod.py', code=9)
            self.assertEqual((git(self.repo, 'rev-parse', '--short=12', 'HEAD'), (self.repo/'aus/zurueck/plan.json').exists()), (alt, True))
            self.assertIn('def weiter(', (self.repo/'tools/update/update.py').read_text())        # was laeuft, ist noch ganz die neue
            z = json.loads(wer())
            self.assertNotIn('note', z.get('updates', z))
            if z.get('art') == 'done':                                      # "back" noch einmal: Es sagt, dass es geklappt hat, und geht nicht noch eine Version weiter
                self.assertIn('You are back on version '+alt[:7], z['text'])
            self.assertNotIn('def weiter(', (self.repo/'tools/update/update.py').read_text())
            self.heil(alt)
            shutil.rmtree(self.w)
            sp.run(['/bin/cp', '-cRp', str(self.w)+'-sicher', str(self.w)], check=True)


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

    def test_ein_abgebrochener_rueckweg_und_der_starter(self):
        """Er macht ihn zu Ende, bevor er antwortet. Fragt jemand gerade noch einmal nach dem Rueckweg, laesst er das update.py: Nur das sagt danach, dass es geklappt hat"""
        with tempfile.TemporaryDirectory() as d, mock.patch.object(starter, 'UPDATE', Path(d)/'tools/update/update.py'):
            (Path(d)/'aus/zurueck').mkdir(parents=True)
            (Path(d)/'aus/zurueck/plan.json').write_text('{}')
            for worte, hier in ((['state', '--json'], True), (['update', 'status'], True), (['update', 'back'], False)):
                with mock.patch.object(update, 'weiter', return_value=dict(id='x')) as weiter, mock.patch.object(starter.os, 'execv', side_effect=SystemExit) as execv, self.assertRaises(SystemExit):
                    starter.main(worte)
                self.assertEqual((weiter.called, str(HIER.parent/'starter.py' if hier else starter.UPDATE) in execv.call_args[0][1]), (hier, True), worte)
        with mock.patch.object(update, 'weiter', side_effect=update.Halb('x')), contextlib.redirect_stdout(io.StringIO()) as aus:
            self.assertEqual((update.main(['status']), aus.getvalue()), (5, 'x\n'))      # daran erkennt es Setup (einrichten.py)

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
