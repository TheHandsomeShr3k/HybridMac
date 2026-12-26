# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Der Erststart der App ohne Fenster (First.swift): jeder Knopf, aber an einem nachgebauten Mac. Jedes Programm, das etwas laden, installieren oder
oeffnen wuerde, ist eine Attrappe; geladen wird nur von einem kleinen Server auf diesem Mac. Braucht die Command Line Tools, rund eine Minute.
   /usr/bin/python3 -I -B test_erststart.py [Klasse[.test]]"""
import contextlib
import getpass
import json
import os
import plistlib
import re
import select
import shutil
import signal
import subprocess as sp
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HIER = Path(__file__).resolve().parent
REPO = HIER.parents[2]
sys.path[:0] = [str(HIER), str(HIER.parent), str(REPO/'tools/einrichten'), str(REPO/'tools/update')]
import einrichten                                                    # noqa: E402

APP = HIER.parent/'app'
# Jede Attrappe schreibt ihren Aufruf nach $D/log. Die Datei des Pakets sagt mit ihrem ersten Wort, wie ihre Unterschrift aussieht.
ATTRAPPEN = {
    'xcode-select': 'if [ "$1" = -p ]; then [ -e "$D/tools" ] && echo "$D/tools" || { echo "xcode-select: error: unable to get active developer directory" >&2; exit 2; }; fi',
    'xcrun': '[ -e "$D/licence" ] && { echo "You have not agreed to the Xcode license agreements." >&2; exit 69; }; cat "$D/sdk" 2> /dev/null',
    'softwareupdate': 'echo "softwareupdate $*" >> "$D/log"; [ -e "$D/offline" ] && { echo "Installing failed" >&2; exit 1; }; touch "$D/rosetta"',
    'pkgutil': '''if [ "$1" = --pkg-info ]; then [ -e "$D/receipt" ]; exit; fi
echo "pkgutil" >> "$D/log"
echo 'Package "Homebrew.pkg":'
team=927JGANW46
case "$(head -c 5 "$2")" in
  other) team=ABCDE12345;;
  plain) echo "   Status: no signature"; exit 1;;
  trick) printf "   Status: signed by untrusted certificate\\n   Status: signed by a developer certificate issued by Apple for distribution\\n    1. Developer ID Installer: Somebody ($team)\\n"; exit 1;;
  trust) printf "   Status: signed by a certificate trusted for current user\\n    1. Developer ID Installer: Somebody ($team)\\n"; exit 0;;
  right) ;;
  *) echo "Could not open package: $2"; exit 1;;
esac
printf "   Status: signed by a developer certificate issued by Apple for distribution\\n   Notarization: trusted by the Apple notary service\\n   Certificate Chain:\\n"
printf "    1. Developer ID Installer: Somebody ($team)\\n       Expires: 2031-01-01\\n    2. Developer ID Certification Authority\\n"''',
    'curl': 'echo curl >> "$D/log"; exec /usr/bin/curl "$@"',
    'git': 'echo "git $1" >> "$D/log"; [ -e "$D/offline" ] && { echo "fatal: unable to access" >&2; exit 128; }; exec /usr/bin/git "$@"',
    'open': 'echo "open $*" >> "$D/log"',
    'zsh': 'echo "zsh ${1##*/}" >> "$D/log"; exec /bin/zsh "$@"',
}
ATTRAPPEN = {n: t if n != 'xcode-select' else t.replace('fi', 'else echo "xcode-select $*" >> "$D/log"; fi') for n, t in ATTRAPPEN.items()}

STAND = dict(mac=dict(line='Test', missing=[]), profile='standard', recommended='standard', recommendation='', profiles=[], game=dict(ok=False, reason='', folder='', file=''),
             choice={}, notes=[], options=[], size='', saves=None, guard=dict(on=True, text=''), start=dict(ok=False, reason=''), blocked='', running=False,
             benchmark=dict(values=[], steps=[], chosen='', reason='', settings='', shaders=''), logs=dict(list=[], bytes=0, unsaved=''), updates=None)
# Spielt starter.py. Was "setup" tut, steht Zeile fuer Zeile in $D/play; jede ist ein Wort und ein Wert.
STARTER = r'''
import json, os, select, sys, time
from pathlib import Path
D = Path(os.environ['D'])
def log(*w):
    with open(D/'log', 'a') as h: h.write(' '.join(w)+'\n')
def sag(art, text='', **m): print(json.dumps(dict(m, v=1, art=art, text=text)), flush=True)
log('starter', *sys.argv[1:], *['window']*(os.environ.get('WINMAC_HYBRID_WINDOW') == '1'))
if sys.argv[1] == 'state':
    stand = {} if (D/'newer').exists() else %r
    popup = dict(id='m5_shaders', title='x', text='x', points=[], advice=None, wait=3, buttons=[dict(id='no', title='Not now', main=False, go='')])
    da = (D/'finished').exists()
    print(json.dumps(dict(stand, setup=dict(done=da, possible=True, hybrid=False, own=''), popups=[popup]*da))); sys.exit()
if sys.argv[1] == 'shaders':
    print(json.dumps(dict(ok=False, done=False, running=False, ready=0, total=0, text=''))); sys.exit()
try:
    for wort, wert in json.loads((D/'play').read_text()):
        if wort == 'plan': sag('plan', 'x', teile=[dict(id=t, text='The '+t) for t in wert])
        elif wort == 'step': sag('step', 'Now '+wert, schritt=wert, teil=wert)
        elif wort == 'you': sag('you', wert)
        elif wort == 'until':                                   # wartet auf eine Datei, so lange dauert der Schritt
            while not (D/wert).exists(): time.sleep(0.02)
        elif wort == 'ask':
            sag('question', 'Setup needs to download this, once.', id='downloads', posten=wert)
            ja = sys.stdin.readline().strip()
            log('answer', ja)
            if ja != 'yes': sag('you', 'Nothing was downloaded.'); sys.exit(4)
        elif wort == 'toolkit':
            nein = {}
            sag('you', 'missing', id='gptk')
            while not (D/'apple').exists():
                sag('waiting', ' '.join([*nein.values(), 'Waiting.']), id='gptk')
                alt = len(nein)
                while len(nein) == alt and not (D/'apple').exists():
                    da = [p for p in (D/'heim/Downloads').glob('*.dmg') if p not in nein]
                    if select.select([sys.stdin], [], [], 0.05)[0]:
                        zeile = sys.stdin.readline().rstrip('\n')
                        if not zeile: sag('you', 'Setup needs it.'); sys.exit(4)
                        log('path', zeile)
                        da = [Path(zeile)]
                    for p in da:
                        sag('step', 'Taking it over', schritt='gptk', teil='gptk')
                        if p.read_text() == 'toolkit': (D/'apple').touch()
                        else: nein[p] = p.name+' is not it.'
                        if p in nein and p.parent.name == 'Downloads': sag('note', nein[p], id='gptk', datei=p.name)
        elif wort == 'refuse': sag('step', 'Taking it over', schritt='gptk', teil='gptk'); sag('note', wert+' is not it.', id='gptk', datei=wert)
        elif wort == 'fail':
            (D/'setup.log').write_text('the whole story')
            sag('error', 'Step "x" failed (code 2): blah | blah', protokoll=str(D/'setup.log')); sys.exit(1)
        elif wort == 'error': sag('error', wert); sys.exit(1)
    (D/'finished').touch()
    sag('done', 'Setup finished.')
except KeyboardInterrupt:
    log('stopped')
    sag('paused', 'Stopped.')
    sys.exit(3)
''' % STAND
# Steht an der Stelle von einrichten.py und ruft das echte, auf einem Mac, auf dem noch nichts ist. Nur was es laden und bauen wuerde, ist ausgedacht.
ECHT = r"""
import os, sys
from pathlib import Path
from unittest import mock
sys.path[:0] = [%r]
import einrichten as e, geraet
D, heim, fehlt = Path(os.environ['D']), e.heim(), {'packages', 'rust', 'original', 'wine-load'}
d3d, g, schritt = heim/'apple/gptk/lib/external/D3DMetal.framework', geraet.angenommen('Apple M5 Pro,24,27.2.1'), e.Setup.schritt
def schein(s, name, titel, tun):
    def tun_als_ob():
        fehlt.discard(name)
        neu = [o/n for o in (heim/'fassungen').glob('*.wird') for n in ('winmac.exe', 'bruecke-arm/aarch64-unix/winmac_metal.so', 'bruecke-arm/x86_64-windows/winmac_metal.dll')]
        if name == 'wine-own':
            neu.append(s.m.wine_ordner('hybrid').with_name(s.m.wine_ordner('hybrid').name+'.wird')/'bin/wine')
        for p in neu:
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text('x')
    return schritt(s, name, titel, tun if name == 'gptk' else tun_als_ob)
def dmg(s, p):
    if p.read_text() != 'toolkit':
        raise e.Abbruch("%%s is not Apple's Game Porting Toolkit." %% p.name)
    d3d.mkdir(parents=True)
for wo, was in ((e.Mac, dict(geraet=lambda s: dict(geraet=g, optionen=geraet.optionen(g)), sdk=lambda s: ('27.3', ''), rosetta=lambda s: True, brew=lambda s: Path('/nowhere/bin/brew'),
                             brew_fehlt=lambda s, eigen=False: [*e.BREW, *e.BREW_EIGEN] if 'packages' in fehlt else [], rust=lambda s: 'missing' if 'rust' in fehlt else '', frei_gb=lambda s: 100.0,
                             wine_aus=lambda s: 'own', toolkit=lambda s, o=None: (s.apple, '4.0b4') if d3d.exists() and o in (None, s.apple) else (None, ''))),
                (e.Setup, dict(schritt=schein, toolkit_dmg=dmg, haken=lambda s: None, kisten_da=lambda s: False, strahlen_lage=lambda s, nochmal: 'fragen',
                               original_offen=lambda s: [(x, None) for x in e.lies_json(e.ORIGINAL)] if 'original' in fehlt else [], quelltext_da=lambda s: 'wine-load' not in fehlt,
                               starter_da=lambda s: 'wine-load' not in fehlt, strahlen_bauen=lambda s, q: s.schritt('raytracing', 'Building the ray tracing programs for this Mac', None),
                               rufe=lambda s, cmd, env, was: sys.exit('started: '+was))),
                (e, dict(baum_kennung=lambda: 'version1', shader_schluessel=lambda *a: 'key')), (e.wine_bau, dict(bauordner=lambda: D/'build', andere_controller=lambda w: True))):
    mock.patch.multiple(wo, **was).start()
sys.exit(e.main())
"""
PLAN = ['tools', 'wine-hybrid', 'version']
GANZ = [['plan', PLAN], *[['step', t] for t in PLAN]]


def git(ort, *worte):
    """Ohne das Aufraeumen nach einem Commit: Es laeuft im Hintergrund weiter und nimmt der App die Dateien weg, die sie gerade kopiert"""
    return sp.run(['/usr/bin/git', '-c', 'user.name=t', '-c', 'user.email=t@localhost', '-c', 'init.defaultBranch=main', '-c', 'commit.gpgsign=false',
                   '-c', 'gc.auto=0', '-c', 'maintenance.auto=false', '-C', str(ort), *worte], check=True, capture_output=True, text=True).stdout.strip()


class Paket(BaseHTTPRequestHandler):
    """Homebrews Server: kann weiterladen, mittendrin abreissen, warten und nein sagen"""
    protocol_version = 'HTTP/1.1'

    def do_GET(self):
        s = self.server
        ab = int((re.match(r'bytes=(\d+)-', self.headers.get('Range') or '') or [0, 0])[1])
        s.anfragen.append(ab)
        if s.nein:
            return self.antwort(s.nein, b'')
        if ab and not s.stueckweise:
            return self.antwort(200, s.inhalt)
        if ab > len(s.inhalt):
            return self.antwort(416, b'')
        rest = s.inhalt[ab:]
        reisst = s.reisst.pop(0) if s.reisst else None
        self.send_response(206 if ab else 200)
        self.send_header('Content-Length', str(len(rest)))
        if ab:
            self.send_header('Content-Range', 'bytes %d-%d/%d' % (ab, len(s.inhalt)-1, len(s.inhalt)))
        self.end_headers()
        self.wfile.write(rest[:reisst])
        self.wfile.flush()
        if reisst is not None:
            s.weiter.wait(20)
            self.close_connection = True
            self.connection.close()

    def antwort(self, code, text):
        self.send_response(code)
        self.send_header('Content-Length', str(len(text)))
        self.end_headers()
        self.wfile.write(text)

    def log_message(self, *_):
        pass


class App:
    """Die laufende App. `sag` ist ein Klick, `bis` wartet auf etwas, das die Seite zeigt."""

    def __init__(self, d, programm, *worte):
        self.p = sp.Popen([str(programm), *worte], start_new_session=True, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE, text=True, cwd='/', env=dict(
            PATH='/usr/bin:/bin:/usr/sbin:/sbin', HOME=str(d/'heim'), D=str(d), PACKAGE=(d/'address').read_text(), WINMAC_HYBRID_APPS=str(d/'apps')))      # nie nach /Applications
        self.z = self.sag()

    def sag(self, was='state'):
        with contextlib.suppress(BrokenPipeError):
            self.p.stdin.write(was+'\n')
            self.p.stdin.flush()
        if not select.select([self.p.stdout], [], [], 20)[0]:
            raise AssertionError('no answer to %s' % was)
        z = self.p.stdout.readline()
        if not z:
            raise AssertionError('the app has crashed: %s' % self.p.stderr.read()[-2000:])
        self.z = json.loads(z)
        return self.z

    def bis(self, was, wahr, frist=20):
        ende = time.monotonic()+frist
        while time.monotonic() < ende:
            z = self.sag()
            if z.get('quit') or wahr(z):
                return z
            time.sleep(0.02)
        raise AssertionError('%s did not happen: %s' % (was, json.dumps(self.z, indent=1)))

    def ende(self, frist=20):
        """Sie hat sich selbst beendet"""
        self.bis('quitting', lambda z: False, frist)
        return self.p.wait(10)

    def tot(self):
        """Strom weg: auch alles, was sie gestartet hat"""
        os.killpg(self.p.pid, signal.SIGKILL)
        self.zu()

    def zu(self):
        self.p.wait(20)
        for h in (self.p.stdin, self.p.stdout, self.p.stderr):
            with contextlib.suppress(BrokenPipeError):
                h.close()


@unittest.skipUnless(sys.platform == 'darwin', 'only on a Mac')
class Erststart(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.bau = tempfile.TemporaryDirectory(prefix='.winmac-pruefung-', dir=Path.home()/'Library/Caches')
        cls.addClassCleanup(cls.bau.cleanup)
        w = Path(cls.bau.name).resolve()
        cls.programm = w/'First'
        r = sp.run(['/usr/bin/xcrun', 'swiftc', '-swift-version', '6', '-parse-as-library', '-target', 'arm64-apple-macos15.0', '-module-cache-path', str(w/'cache'),
                    '-o', str(cls.programm), *[str(p) for p in APP.glob('*.swift') if p.name != 'App.swift'], str(HIER/'First.swift')], capture_output=True, text=True)
        if r.returncode:
            raise AssertionError(r.stderr[-4000:])
        cls.liste = json.loads(sp.run([sys.executable, '-I', '-B', str(REPO/'tools/einrichten/einrichten.py'), 'downloads', '--json'], check=True, capture_output=True, text=True).stdout)
        (w/'downloads.json').write_text(json.dumps(cls.liste))                   # wie in der App (app/build.sh)

    def setUp(self):
        self.d = Path(tempfile.mkdtemp(prefix='erststart ', dir=self.bau.name)).resolve()       # auch mit Leerzeichen im Pfad
        self.addCleanup(shutil.rmtree, self.d, True)
        for n in ('heim/Downloads', 'bin', 'apps'):
            (self.d/n).mkdir(parents=True)
        for name, tun in ATTRAPPEN.items():
            (self.d/'bin'/name).write_text('#!/bin/sh\n'+tun+'\n')
            (self.d/'bin'/name).chmod(0o755)
        self.quelle(self.d/'source')
        self.spiel(*GANZ)
        s = self.server = ThreadingHTTPServer(('127.0.0.1', 0), Paket)
        s.handle_error = lambda *_: None                                          # der Gegenueber wurde beendet
        s.daemon_threads, s.inhalt, s.anfragen, s.nein, s.reisst, s.stueckweise, s.weiter = True, b'right'+b'x'*400_000, [], None, [], True, threading.Event()
        threading.Thread(target=s.serve_forever, daemon=True).start()
        self.addCleanup(s.server_close)
        self.addCleanup(s.shutdown)
        self.addCleanup(s.weiter.set)
        (self.d/'address').write_text('http://127.0.0.1:%d/Homebrew.pkg' % s.server_port)
        self.offen = []
        self.addCleanup(self.aufraeumen)

    def aufraeumen(self):
        for a in self.offen:
            if a.p.poll() is None:
                a.tot()
            elif not a.p.stdout.closed:
                a.zu()
        sp.run(['/usr/bin/pkill', '-f', str(self.d)])                             # was die Attrappen noch laufen haben

    def quelle(self, ort):
        """Dieses Projekt auf GitHub"""
        for name, text in {'tools/starter/starter.py': STARTER, 'tools/starter/app/applications.sh': 'mkdir -p "$D/apps/HybridMac.app"\necho "It is there."\necho "$D/apps/HybridMac.app"'}.items():
            (ort/name).parent.mkdir(parents=True, exist_ok=True)
            (ort/name).write_text(text)
        git(ort, 'init', '-q')
        git(ort, 'add', '-A')
        git(ort, 'commit', '-qm', 'First')

    def spiel(self, *zeilen):
        (self.d/'play').write_text(json.dumps(zeilen))

    def app(self, programm=None):
        a = App(self.d, programm or self.programm)
        self.offen.append(a)
        a.bis('a page', lambda z: z['page'] in ('question', 'steps'))
        return a

    def gebaut(self, ordner):
        """Die App, wie sie hier gebaut wird: Sie kennt ihr Projekt"""
        repo, app = self.d/'heim/WinMac-Hybrid', self.d/ordner/'HybridMac.app/Contents'
        if not repo.exists():
            git(self.d, 'clone', '-q', str(self.d/'source'), str(repo))
        for n, wo in (('First', 'MacOS'), ('downloads.json', 'Resources')):
            (app/wo).mkdir(parents=True)
            shutil.copy(self.programm.parent/n, app/wo)
        (app/'Info.plist').write_bytes(plistlib.dumps(dict(CFBundleExecutable='First', CFBundleIdentifier='local.winmac-hybrid.test', CFBundlePackageType='APPL', WinMacRepo=str(repo))))
        return app/'MacOS/First'

    def da(self, *was):
        for w in was:
            {'tools': self.werkzeuge, 'homebrew': self.brew}.get(w, lambda w=w: (self.d/dict(rosetta='rosetta', toolkit='apple')[w]).touch())()
            if w == 'toolkit':
                for n in ('D3DMetal', 'CrossArchitecture'):
                    (self.d/('heim/Library/Application Support/WinMac-Hybrid/apple/gptk/lib/external/%s.framework' % n)).mkdir(parents=True)

    def werkzeuge(self, sdk='27.0'):
        for n in ('git', 'python3'):
            (self.d/'tools/usr/bin').mkdir(parents=True, exist_ok=True)
            (self.d/'tools/usr/bin'/n).write_text('')
            (self.d/'tools/usr/bin'/n).chmod(0o755)
        (self.d/'sdk').write_text(sdk)

    def brew(self, fertig=True):
        (self.d/'brew/bin').mkdir(parents=True, exist_ok=True)
        (self.d/'brew/bin/brew').write_text('')
        (self.d/'brew/bin/brew').chmod(0o755)
        if fertig:
            (self.d/'receipt').touch()

    def laden(self, name='Game_Porting_Toolkit_4.0_beta_4.dmg', inhalt='toolkit'):
        (self.d/'heim/Downloads'/name).write_text(inhalt)
        return self.d/'heim/Downloads'/name

    def log(self, *worte):
        """Die Aufrufe der Attrappen, auf Wunsch nur die mit diesen ersten Worten"""
        p = self.d/'log'
        z = p.read_text().splitlines() if p.is_file() else []
        return [x for x in z if not worte or x.split()[0] in worte]

    def fertig(self, a, frist=20):
        self.assertEqual(a.ende(frist), 0)
        self.assertEqual(self.log()[-2:], ['zsh applications.sh', 'open -n %s/apps/HybridMac.app' % self.d])
        z = json.loads((self.d/'heim/Library/Application Support/WinMac-Hybrid/install.json').read_text())
        self.assertEqual((z['yes'], z['downloads']), (False, {}))                 # das Ja galt nur fuer diese Installation
        self.assertFalse(list((self.d/'heim/Library/Caches').rglob('Homebrew*')))

    # ---- Der ganze Weg --------------------------------------------------------------------------------------------------------------

    def test_leerer_mac(self):
        """Eine Frage, vier Handgriffe in beliebiger Reihenfolge, der Rest von allein"""
        self.spiel(['ask', self.liste['posten']], ['plan', PLAN], ['step', 'tools'], ['toolkit', None], ['step', 'wine-hybrid'], ['until', 'go'], ['step', 'version'])
        a = self.app()
        self.assertEqual((a.z['page'], a.z['downloads'][:4]), ('question', ['tools', 'rosetta', 'homebrew', 'files']))
        self.assertEqual(a.z['downloads'][4:], [x['id'] for x in self.liste['posten']])
        time.sleep(0.3)
        self.assertEqual((self.log(), [str(p) for p in (self.d/'heim').rglob('*')]), ([], [str(self.d/'heim/Downloads')]))      # vor dem Ja geschieht nichts
        a.sag('agree')
        z = a.bis('the package', lambda z: z['steps']['homebrew'] == 'yours')
        self.assertEqual([z['steps'][n] for n in ('tools', 'rosetta', 'toolkit', 'files', 'setup', 'app')], ['yours', 'yours', 'yours', 'waiting', 'waiting', 'waiting'])
        self.assertEqual(sorted(self.log()), ['curl', 'pkgutil', 'xcode-select --install'])             # nichts davon stimmt fuer den Nutzer etwas zu oder oeffnet etwas anderes

        a.sag('press rosetta')
        a.bis('Rosetta', lambda z: z['steps']['rosetta'] == 'done')
        self.assertEqual(self.log('softwareupdate'), ['softwareupdate --install-rosetta --agree-to-license'])
        a.sag('press homebrew')
        a.bis('Apple\'s Installer', lambda z: self.log('open'))
        self.assertEqual(self.log('open'), ['open %s/heim/Library/Caches/winmac-hybrid/Homebrew.pkg' % self.d])
        self.assertIn('com.apple.quarantine', sp.run(['/usr/bin/xattr', self.d/'heim/Library/Caches/winmac-hybrid/Homebrew.pkg'], capture_output=True, text=True).stdout)
        self.brew()
        a.bis('Homebrew', lambda z: z['steps']['homebrew'] == 'done')

        self.assertFalse(self.log('git', 'starter'))                                                     # ohne die Werkzeuge waeren git und python3 nur ein Fenster von macOS
        self.werkzeuge()
        z = a.bis('Setup waits for the toolkit', lambda z: not z['goesOn'] and z['parts'])
        self.assertEqual((z['parts'], z['steps']['toolkit'], z['question']), ([['tools', 'done'], ['wine-hybrid', 'waiting'], ['version', 'waiting']], 'yours', ''))
        self.assertEqual([x for x in self.log() if x.startswith(('starter setup', 'answer'))], ['starter setup --json window', 'answer yes'])
        a.sag('press toolkit')
        a.bis('Apple\'s page', lambda z: len(self.log('open')) == 2)
        self.assertEqual(self.log('open')[1], 'open '+einrichten.GPTK_SEITE)
        self.laden()
        z = a.bis('the toolkit', lambda z: dict(z['parts'])['wine-hybrid'] == 'working')
        self.assertEqual((z['steps']['toolkit'], z['goesOn'], z['hint'], z['saying']), ('done', True, '', 'Now wine-hybrid'))
        self.assertEqual(self.log('xcode-select'), ['xcode-select --install'])
        (self.d/'go').touch()
        self.fertig(a)
        self.assertEqual(sorted(p.name for p in (self.d/'heim').iterdir()), ['Downloads', 'Library', 'WinMac-Hybrid'])
        self.assertEqual(self.log('git'), ['git clone'])

    def test_alles_da(self):
        """Auf dem Mac ist schon alles ausser diesem Projekt: Dann bleibt nur die Frage"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        a = self.app()
        self.assertEqual((a.z['page'], a.z['downloads'][:2]), ('question', ['files', 'packages']))
        a.sag('agree')
        self.fertig(a)
        self.assertFalse(self.log('xcode-select', 'softwareupdate', 'curl', 'pkgutil'))

    def test_vom_abbild(self):
        """Gleich aus der .dmg geoeffnet, ohne sie in Programme zu ziehen. Dort und in Downloads fuehrt macOS sie von einem Ort aus, an dem sie nichts schreiben kann"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        ort, voll = self.d/'volume', self.d/'image'
        for o in (ort, voll):
            o.mkdir()
        for n in ('First', 'downloads.json'):
            shutil.copy(self.programm.parent/n, voll)
        sp.run(['/usr/bin/hdiutil', 'create', '-quiet', '-srcfolder', str(voll), '-volname', 'Test', '-format', 'UDRO', str(self.d/'test.dmg')], check=True)
        sp.run(['/usr/bin/hdiutil', 'attach', '-quiet', '-readonly', '-nobrowse', '-noautoopen', '-mountpoint', str(ort), str(self.d/'test.dmg')], check=True)
        try:
            a = self.app(ort/'First')
            self.assertEqual(a.z['downloads'][0], 'files')
            a.sag('agree')
            self.fertig(a)
            a.zu()
        finally:
            sp.run(['/usr/bin/hdiutil', 'detach', '-quiet', '-force', str(ort)], check=True)

    def test_eines_fehlt(self):
        alle = ('tools', 'rosetta', 'homebrew', 'toolkit')
        for fehlt in alle:
            with self.subTest(fehlt):
                self.da(*[n for n in alle if n != fehlt])
                self.spiel(*([['toolkit', None]] if fehlt == 'toolkit' else []), *GANZ)
                a = self.app()
                self.assertEqual((fehlt in a.z['downloads'], [n for n in alle if n != fehlt and n in a.z['downloads']]), (fehlt != 'toolkit', []))
                a.sag('agree')
                z = a.bis('the turn of the user', lambda z: z['steps'][fehlt] == 'yours' and not z['goesOn'])
                self.assertEqual([n for n in alle if z['steps'][n] != 'done'], [fehlt])
                self.da(fehlt)
                self.fertig(a)
                self.tearDownClean()

    def tearDownClean(self):
        """Derselbe Mac noch einmal leer"""
        for a in self.offen:
            a.zu()
        self.offen.clear()
        for n in ('heim', 'tools', 'brew'):
            shutil.rmtree(self.d/n, True)
        for n in ('log', 'rosetta', 'receipt', 'apple', 'finished'):
            (self.d/n).unlink(missing_ok=True)
        (self.d/'heim/Downloads').mkdir(parents=True)

    def test_repo_ist_schon_da(self):
        """Wer das Projekt schon hat, laedt es nicht noch einmal; und wo alles fertig ist, kommt nicht einmal die Frage"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        git(self.d, 'clone', '-q', str(self.d/'source'), str(self.d/'heim/WinMac-Hybrid'))
        a = self.app()
        self.assertEqual((a.z['page'], a.z['steps']['files'], 'files' in a.z['downloads']), ('question', 'done', False))
        a.sag('agree')
        self.fertig(a)
        (self.d/'log').unlink()
        b = App(self.d, self.programm)                                            # die geladene App noch einmal geoeffnet: sie gibt gleich ab
        self.offen.append(b)
        self.assertEqual(b.ende(), 0)
        self.assertEqual([x for x in self.log() if not x.startswith('starter')], ['zsh applications.sh', 'open -n %s/apps/HybridMac.app' % self.d])

    def test_halb_geladen(self):
        """Strom weg mitten im Laden: Was erst halb da ist, haelt niemand fuer das Projekt, und es bleibt nicht liegen"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        (self.d/'bin/git').write_text('#!/bin/sh\nfor ort; do :; done\nmkdir -p "$ort/tools/starter"\necho "raise SystemExit(9)" > "$ort/tools/starter/starter.py"\n'
                                      'touch "$D/half"\nexec sleep 30\n')
        a = self.app()
        a.sag('agree')
        a.bis('half of it', lambda z: (self.d/'half').exists())
        a.tot()
        (self.d/'bin/git').write_text('#!/bin/sh\n'+ATTRAPPEN['git']+'\n')
        a = App(self.d, self.programm)
        self.offen.append(a)
        self.fertig(a)
        self.assertEqual(sorted(p.name for p in (self.d/'heim').iterdir()), ['Downloads', 'Library', 'WinMac-Hybrid'])
        self.assertFalse((self.d/'heim/Library/Application Support/WinMac-Hybrid/loading.noindex').exists())

    def test_projekt_da_werkzeuge_weg(self):
        """Ein Update von macOS kann Apples Werkzeuge entfernen. Auch wo sonst alles fertig ist, ruft dann keine der beiden Apps python3 oder git"""
        self.da('rosetta', 'homebrew', 'toolkit')
        (self.d/'finished').touch()
        for programm in (self.gebaut('apps'), self.programm):
            a = self.app(programm)
            self.assertEqual((a.z['page'], a.z['steps']['files'], a.z['steps']['tools']), ('question', 'done', 'yours'))
            a.sag('agree')
            time.sleep(0.3)
            self.assertEqual((a.sag()['steps']['tools'], self.log('git', 'starter', 'zsh')), ('yours', []))
            a.tot()
            (self.d/'heim/Library/Application Support/WinMac-Hybrid/install.json').unlink()

    def test_projekt_der_ersten_fassung(self):
        """Es baut seine App selbst und kennt "Programme" noch nicht. Dann geht die auf, dort ist der Knopf fuer Updates"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        (self.d/'finished').touch()
        git(self.d, 'clone', '-q', str(self.d/'source'), str(self.d/'heim/WinMac-Hybrid'))
        app = self.d/'heim/WinMac-Hybrid/tools/starter/app'
        (app/'applications.sh').unlink()
        (app/'build.sh').write_text('mkdir -p "$D/aus/WinMac Hybrid.app"\necho "$D/aus/WinMac Hybrid.app"')
        a = App(self.d, self.programm)
        self.offen.append(a)
        self.assertEqual((a.ende(), self.log()[-2:]), (0, ['zsh build.sh', 'open -n %s/aus/WinMac Hybrid.app' % self.d]))

    def test_projekt_ist_neuer(self):
        """Wer die App laedt, bekommt vielleicht eine aeltere als das Projekt, das sie dann holt. Sie braucht davon nur, ob Setup fertig ist"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        (self.d/'newer').touch()
        a = self.app()
        a.sag('agree')
        self.fertig(a)
        b = App(self.d, self.programm)
        self.offen.append(b)
        self.assertEqual((b.ende(), self.log('git')), (0, ['git clone']))

    # ---- Was schiefgehen kann -------------------------------------------------------------------------------------------------------

    def test_nein(self):
        """Ohne Ja wird nichts geladen und nichts geschrieben. Auch nicht, was Setup spaeter zusaetzlich will"""
        a = self.app()
        a.sag('close')
        self.assertEqual((a.p.wait(10), self.log(), list((self.d/'heim').iterdir())), (0, [], [self.d/'heim/Downloads']))
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        mehr = [dict(self.liste['posten'][0], mb=9000), self.liste['posten'][1]]       # viel groesser als in der Liste, der er zugestimmt hat
        self.spiel(['ask', mehr], *GANZ)
        a = self.app()
        a.sag('agree')
        a.bis('the question', lambda z: z['question'])
        z = a.sag('answer no')
        z = a.bis('the end of Setup', lambda z: z['steps']['setup'].startswith('failed'))
        self.assertEqual((z['steps']['setup'], self.log('answer')), ('failed: Nothing was downloaded.', ['answer no']))
        a.sag('again setup')
        a.bis('the same question', lambda z: z['question'])
        a.sag('answer yes')
        self.fertig(a)

    def test_zu_altes_macos(self):
        """Dort wird nichts geladen, auch nicht fuer den, der in einer frueheren Version schon Ja gesagt hat und nicht fertig wurde"""
        self.da('tools', 'rosetta', 'toolkit')
        a = self.app()
        a.sag('agree')
        a.bis("Homebrew's package", lambda z: z['steps']['homebrew'] == 'yours')
        a.tot()
        (self.d/'log').unlink()
        (self.d/'macos').write_text('26')
        a = self.app()
        for was in ['agree']+['look']*10:
            z = a.sag(was)
            time.sleep(0.05)
        # Ob das Projekt beim Abbruch schon da war, ist Zufall. Ist es da, fragt die App es nach seinem Stand, und das laedt nichts
        gerufen = [x for x in self.log('curl', 'pkgutil', 'git', 'starter', 'open') if x != 'starter state --json']
        self.assertEqual((z['page'], gerufen), ('question', []))
        a.tot()
        (self.d/'macos').write_text('27')                                         # nach dem Update von macOS geht es dort weiter
        self.assertEqual(self.app().z['page'], 'steps')

    def test_neues_auf_der_liste(self):
        """Etwas, das nicht auf der Liste stand, wird gefragt; dieselbe Liste nicht"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        self.spiel(['ask', self.liste['posten'][1:3]], ['ask', [dict(self.liste['posten'][0], id='new')]], *GANZ)
        a = self.app()
        a.sag('agree')
        a.bis('the question', lambda z: z['question'])
        self.assertEqual(self.log('answer'), ['answer yes'])
        a.sag('answer yes')
        self.fertig(a)

    def test_netz_weg(self):
        """Mitten im Laden. Danach geht es dort weiter, auch in einer neu geoeffneten App"""
        self.da('tools', 'rosetta', 'toolkit')
        self.server.reisst = [100_000, 100_000]                                   # curl schreibt in Bloecken, darum steht nie genau so viel da
        (self.d/'offline').touch()
        a = self.app()
        a.sag('agree')
        a.bis('a part of the file', lambda z: z['loaded'] > 90_000)
        self.server.weiter.set()
        z = a.bis('the two failures', lambda z: all(z['steps'][n].startswith('failed') for n in ('homebrew', 'files')))
        self.assertEqual((z['steps']['homebrew'], z['steps']['files']), ('failed: The download stopped. Is this Mac online?', 'failed: HybridMac could not be loaded. Is this Mac online?'))
        self.assertIn('fatal: unable to access', z['text'])
        self.assertIn(getpass.getuser(), Path(z['log']).read_text())              # wer das Protokoll aus dem Fenster weitergibt, nennt sich damit nicht
        self.assertNotIn(getpass.getuser(), z['text'])
        self.assertEqual([p.name for p in (self.d/'heim').iterdir()].count('WinMac-Hybrid'), 0)                      # nichts halb Fertiges
        (self.d/'offline').unlink()
        a.sag('again files')
        a.bis('the project', lambda z: z['steps']['files'] == 'done')
        self.server.weiter.clear()
        a.sag('again homebrew')
        a.bis('the next piece', lambda z: z['loaded'] > 190_000)
        a.tot()
        self.server.weiter.set()
        a = self.app()
        self.assertEqual(a.z['page'], 'steps')                                    # die Frage kommt nicht noch einmal
        a.bis('the package', lambda z: z['steps']['homebrew'] == 'yours')
        self.assertEqual((self.server.anfragen[:2], len(self.server.anfragen), self.server.anfragen[2] > 190_000), ([0, 100_000], 3, True))
        self.assertEqual((self.d/'heim/Library/Caches/winmac-hybrid/Homebrew.pkg').read_bytes(), self.server.inhalt)
        self.brew()
        self.fertig(a)

    def test_server_kann_nicht_weiterladen(self):
        for stueckweise, inhalt in ((False, b'right'+b'y'*300_000), (True, b'right')):       # antwortet mit allem; die Datei ist inzwischen eine kuerzere
            with self.subTest(stueckweise):
                teil = self.d/'heim/Library/Caches/winmac-hybrid/Homebrew.pkg.part'
                teil.parent.mkdir(parents=True, exist_ok=True)
                teil.write_bytes(b'other'+b'x'*1000)
                self.server.stueckweise, self.server.inhalt = stueckweise, inhalt
                self.da('tools', 'rosetta', 'toolkit')
                a = self.app()
                a.sag('agree')
                a.bis('the package', lambda z: z['steps']['homebrew'] == 'yours')
                self.assertEqual(teil.with_suffix('').read_bytes(), inhalt)
                self.assertFalse(teil.exists())
                a.tot()
                self.tearDownClean()

    def test_falsche_unterschrift(self):
        """Wird nie geoeffnet und nie behalten"""
        self.da('tools', 'rosetta', 'toolkit')
        paket = self.d/'heim/Library/Caches/winmac-hybrid/Homebrew.pkg'
        self.server.inhalt = b'other'
        a = self.app()
        a.sag('agree')
        for falsch in (b'other', b'plain', b'trick', b'trust', b'<html>'):      # trick: ein Name im Zertifikat enthaelt die gute Zeile; trust: nur dieser Mac traut ihm
            self.server.inhalt = falsch
            a.sag('again homebrew')
            z = a.bis('the refusal', lambda z: z['steps']['homebrew'].startswith('failed'))
            self.assertIn('not signed by its makers', z['steps']['homebrew'])
            self.assertFalse(paket.exists())
        self.server.inhalt = b'right one'
        a.sag('again homebrew')
        a.bis('the right one', lambda z: z['steps']['homebrew'] == 'yours')
        paket.write_bytes(b'other')                                               # vertauscht, bevor er klickt: wird neu geladen, nicht geoeffnet
        a.sag('press homebrew')
        a.bis('the right one again', lambda z: self.log('open'))
        self.assertEqual(paket.read_bytes(), b'right one')
        self.assertEqual(self.log()[-2:], ['pkgutil', 'open %s' % paket])
        self.brew()
        self.fertig(a)

    def test_homebrew_ist_noch_nicht_fertig(self):
        """bin/brew liegt schon da, bevor Apples Installer durch ist"""
        self.da('tools', 'rosetta', 'toolkit')
        a = self.app()
        a.sag('agree')
        a.bis('the package', lambda z: z['steps']['homebrew'] == 'yours')
        self.brew(fertig=False)
        time.sleep(0.5)
        self.assertEqual(a.sag()['steps']['homebrew'], 'yours')
        a.tot()
        a = self.app()
        a.bis('the same package', lambda z: z['steps']['homebrew'] == 'yours')
        self.assertEqual(self.log('curl'), ['curl'])
        (self.d/'receipt').touch()
        self.fertig(a)

    def test_kein_platz(self):
        (self.d/'free').write_text('21.5')
        a = self.app()
        self.assertFalse(a.z['space'])                                            # 20 GB, und 2 fuer die Werkzeuge
        self.assertEqual((a.sag('agree')['page'], self.log()), ('question', []))
        (self.d/'free').write_text('22.5')
        a.bis('room', lambda z: z['space'])
        self.assertEqual(a.sag('agree')['page'], 'steps')

    def test_der_name_ist_vergeben(self):
        """Etwas anderes in ~/WinMac-Hybrid bleibt, wie es ist, auch ein Verweis ins Leere"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        (self.d/'heim/WinMac-Hybrid').mkdir()
        (self.d/'heim/WinMac-Hybrid/mine.txt').write_text('mine')
        (self.d/'heim/WinMac-Hybrid-2').symlink_to(self.d/'nowhere')
        a = self.app()
        a.sag('agree')
        self.fertig(a)
        self.assertEqual([p.name for p in (self.d/'heim/WinMac-Hybrid').iterdir()], ['mine.txt'])
        self.assertTrue((self.d/'heim/WinMac-Hybrid-3/tools/starter/starter.py').is_file())
        self.assertFalse((self.d/'nowhere').exists())
        b = App(self.d, self.programm)                                            # und dort findet sie es wieder
        self.offen.append(b)
        self.assertEqual(b.ende(), 0)
        self.assertEqual(self.log('git'), ['git clone'])

    def test_ueberall_ausgeschaltet(self):
        """Strom weg in jedem Schritt: Beim naechsten Oeffnen geht es dort weiter, ohne neue Frage, und nichts wird zweimal geladen"""
        self.spiel(['ask', self.liste['posten']], ['plan', PLAN], ['step', 'tools'], ['toolkit', None], ['step', 'wine-hybrid'], ['until', 'go'], ['step', 'version'])
        self.server.reisst = [200_000]
        a = self.app()
        a.sag('agree')
        weg = [('loading', lambda z: z['loaded'] > 190_000, self.server.weiter.set),
               ('the package', lambda z: z['steps']['homebrew'] == 'yours', lambda: self.da('rosetta')),
               ('Rosetta', lambda z: z['steps']['rosetta'] == 'done', self.brew),
               ('Homebrew', lambda z: z['steps']['homebrew'] == 'done', self.werkzeuge),
               ('waiting for the toolkit', lambda z: z['parts'] and not z['goesOn'], self.laden),
               ('building', lambda z: dict(z['parts']).get('wine-hybrid') == 'working', (self.d/'go').touch)]
        for was, wahr, dann in weg:
            a.bis(was, wahr)
            a.tot()
            dann()
            a = App(self.d, self.programm)
            self.offen.append(a)
            self.assertNotEqual(a.bis('a page', lambda z: z['page'] in ('question', 'steps')).get('page'), 'question')
        self.fertig(a)
        self.assertEqual((self.server.anfragen[0], len(self.server.anfragen), self.server.anfragen[-1] > 190_000), (0, 2, True))
        self.assertEqual((self.log('git'), self.log('xcode-select')), (['git clone'], ['xcode-select --install']))
        self.assertEqual(self.log('answer'), ['answer yes']*len(self.log('answer')))

    def wach(self, a):
        """Haelt die App den Mac gerade wach?"""
        z = sp.run(['/usr/bin/pmset', '-g', 'assertions'], capture_output=True, text=True).stdout.splitlines()
        return any('pid %d(' % a.p.pid in x and 'SystemSleep' in x and 'Installing HybridMac' in x for x in z)

    def test_schliessen_und_anhalten(self):
        """Stop und Beenden halten Setup sauber an. Solange gebaut wird, schlaeft der Mac nicht ein, danach darf er wieder"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        self.spiel(['plan', PLAN], ['step', 'wine-hybrid'], ['until', 'go'], ['step', 'version'])
        a = self.app()
        a.sag('agree')
        a.bis('building', lambda z: dict(z['parts']).get('wine-hybrid') == 'working')
        self.assertTrue(self.wach(a))
        a.sag('stop')
        z = a.bis('the stop', lambda z: not z['working'])
        self.assertEqual((z['steps']['setup'], dict(z['parts'])['wine-hybrid'], z['stopped']), ('waiting', 'waiting', True))
        self.assertFalse(self.wach(a))
        time.sleep(0.3)
        self.assertEqual((a.sag()['steps']['setup'], self.log('stopped')), ('waiting', ['stopped']))      # es faengt nicht von selbst wieder an
        a.sag('go')
        a.bis('building again', lambda z: dict(z['parts']).get('wine-hybrid') == 'working')
        a.sag('close')
        self.assertEqual((a.p.wait(10), self.log('stopped')), (0, ['stopped']*2))
        (self.d/'go').touch()
        self.fertig(self.app())

    def test_anhalten_beim_laden(self):
        self.da('tools', 'rosetta', 'toolkit')
        self.server.reisst = [100_000]
        a = self.app()
        a.sag('agree')
        a.bis('a part of the file', lambda z: z['loaded'] > 90_000)
        a.sag('stop')
        z = a.bis('the stop', lambda z: not z['working'])
        self.assertEqual(z['steps']['homebrew'], 'waiting')
        a.sag('go')
        a.bis('the package', lambda z: z['steps']['homebrew'] == 'yours')
        self.assertEqual((len(self.server.anfragen), self.server.anfragen[1] > 90_000), (2, True))

    # ---- Apples Toolkit ----------------------------------------------------------------------------------------------------------------

    def test_toolkit_liegt_schon_da(self):
        """Der Knopf sieht zuerst nach, statt Apples Seite zu oeffnen"""
        self.da('rosetta')
        datei = self.laden('Evaluation environment for Windows games 4.0.dmg')
        a = self.app()
        a.sag('agree')
        time.sleep(0.3)
        self.assertEqual(a.sag()['steps']['toolkit'], 'yours')                    # vorher sieht die App nicht in Downloads: macOS wuerde aus dem Nichts fragen
        a.sag('press toolkit')
        z = a.bis('the toolkit', lambda z: z['steps']['toolkit'] == 'done')
        self.assertEqual((z['found'], self.log('open')), (datei.name, []))

    def test_nur_ganze_dateien(self):
        self.da('rosetta')
        for name in ('Game_Porting_Toolkit_4.dmg.download', 'notes about the gptk.dmg', 'gptk.zip'):
            self.laden(name)
        self.laden('Game Porting Toolkit.dmg'), self.laden('Game Porting Toolkit.dmg.crdownload')
        a = self.app()
        a.sag('agree')
        a.sag('press toolkit')
        a.bis('Apple\'s page', lambda z: self.log('open'))
        self.assertEqual(a.sag()['steps']['toolkit'], 'yours')
        (self.d/'heim/Downloads/Game Porting Toolkit.dmg.crdownload').unlink()
        self.assertEqual(a.bis('the file', lambda z: z['steps']['toolkit'] == 'done')['found'], 'Game Porting Toolkit.dmg')

    def test_falsche_datei(self):
        """Setup nimmt sie nicht: Dann steht der Grund da, und die naechste zaehlt"""
        self.da('tools', 'rosetta', 'homebrew')
        self.spiel(['toolkit', None], *GANZ)
        self.laden('gptk.dmg', 'something else')
        a = self.app()
        a.sag('agree')
        a.sag('press toolkit')
        z = a.bis('the reason', lambda z: 'gptk.dmg is not it.' in z['hint'])
        self.assertEqual(z['steps']['toolkit'], 'yours')
        (self.d/'by hand').write_text('no')
        a.sag('choose %s/by hand' % self.d)
        z = a.bis('the reason', lambda z: 'by hand is not it.' in z['hint'])
        self.assertEqual((z['steps']['toolkit'], self.log('path')), ('yours', ['path %s/by hand' % self.d]))
        (self.d/"Bob's.dmg").write_text('toolkit')
        a.sag("choose %s/Bob's.dmg" % self.d)
        self.fertig(a)

    def test_falsche_datei_frueh(self):
        """Setup sieht sie schon am Anfang an und baut dann lange. Sie bekommt keinen Haken, sonst ginge der Mensch weg"""
        self.da('tools', 'rosetta', 'homebrew')
        self.spiel(['refuse', 'gptk.dmg'], ['plan', PLAN], ['step', 'tools'], ['until', 'go'], ['toolkit', None], ['step', 'wine-hybrid'], ['step', 'version'])
        self.laden('gptk.dmg', 'something else')
        a = self.app()
        a.sag('agree')
        a.sag('press toolkit')
        a.bis('the build', lambda z: dict(z['parts']).get('tools') == 'working')
        time.sleep(0.4)                                                           # so oft sieht die App inzwischen selbst in Downloads nach
        z = a.sag()
        self.assertEqual((z['steps']['toolkit'], z['hint'], z['goesOn']), ('yours', 'gptk.dmg is not it.', True))
        self.assertEqual(a.sag('choose %s' % self.laden('mine.dmg'))['steps']['toolkit'], 'done')
        (self.d/'go').touch()
        self.fertig(a)
        self.assertEqual(self.log('path'), ['path %s/heim/Downloads/mine.dmg' % self.d])

    def test_vorher_gewaehlt(self):
        """Eine Datei von Hand, lange bevor Setup so weit ist, und dazwischen war die App zu"""
        self.spiel(['toolkit', None], *GANZ)
        (self.d/'by hand.dmg').write_text('toolkit')
        a = self.app()
        a.sag('agree')
        self.assertEqual(a.sag('choose %s/by hand.dmg' % self.d)['steps']['toolkit'], 'done')
        a.tot()
        self.da('tools', 'rosetta', 'homebrew')
        a = self.app()
        self.fertig(a)
        self.assertEqual(self.log('path'), ['path %s/by hand.dmg' % self.d])

    def test_downloads_ist_gesperrt(self):
        self.da('rosetta')
        a = self.app()
        a.sag('agree')
        (self.d/'heim/Downloads').chmod(0)
        try:
            a.sag('press toolkit')
            z = a.bis('the reason', lambda z: 'does not let HybridMac look into Downloads' in z['hint'])
            self.assertEqual(z['steps']['toolkit'], 'yours')
        finally:
            (self.d/'heim/Downloads').chmod(0o755)
        a.bis('no reason any more', lambda z: not z['hint'])

    # ---- Setup -------------------------------------------------------------------------------------------------------------------------

    def test_mit_allem_was_echt_ist(self):
        """Dieses Repo, wie es hier liegt: sein Starter, sein Setup, sein Bau der App. Was die App dem Menschen am Anfang gezeigt hat, genuegt Setup, es
        fragt nicht noch einmal; und am Ende liegt statt der geladenen App die hier gebaute in "Programme". Rund eine Minute, denn sie wird wirklich gebaut"""
        shutil.rmtree(self.d/'source')
        git(self.d, 'clone', '-q', str(REPO), 'source')
        for n in ('starter', 'einrichten', 'update'):
            shutil.rmtree(self.d/'source/tools'/n)
            shutil.copytree(REPO/'tools'/n, self.d/'source/tools'/n)
        (self.d/'source/tools/einrichten/einrichten.py').write_text(ECHT % str(REPO/'tools/einrichten'))
        git(self.d/'source', 'add', '-A')
        git(self.d/'source', 'commit', '-qm', 'As it is here')
        (self.d/'apps/HybridMac.app/Contents').mkdir(parents=True)                # so kommt sie aus der .dmg: ohne einen Ordner, zu dem sie gehoert
        (self.d/'apps/HybridMac.app/Contents/Info.plist').write_bytes(plistlib.dumps(dict(CFBundleIdentifier='local.winmac-hybrid.starter')))
        self.da('tools', 'rosetta', 'homebrew')
        self.laden('GPTK notes.dmg', 'something else')
        a = self.app()
        a.sag('agree')
        a.sag('press toolkit')
        z = a.bis('the reason', lambda z: "GPTK notes.dmg is not Apple's Game Porting Toolkit" in z['hint'] and not z['goesOn'] or z['question'])
        self.assertEqual((z['question'], z['steps']['toolkit'], z['goesOn'], z['parts']), ('', 'yours', False, [
            ['tools', 'done'], ['wine-hybrid', 'waiting'], ['version', 'waiting'], ['raytracing', 'waiting']]))
        (self.d/"Bob's.dmg").write_text('toolkit')
        a.sag("choose %s/Bob's.dmg" % self.d)
        self.fertig(a, 300)
        plist = plistlib.loads((self.d/'apps/HybridMac.app/Contents/Info.plist').read_bytes())
        self.assertEqual((plist['WinMacRepo'], [p.name for p in (self.d/'apps').iterdir()]), (str(self.d/'heim/WinMac-Hybrid'), ['HybridMac.app']))
        sp.run(['/usr/bin/codesign', '--verify', '--strict', str(self.d/'apps/HybridMac.app')], check=True)
        setup = [z.split(' Setup: ')[1] for z in (self.d/'heim/Library/Application Support/WinMac-Hybrid/protokolle/installation.log').read_text().splitlines() if ' Setup: ' in z]
        self.assertEqual([z.split(':')[0] for z in setup if not z.startswith('note')], ['step', 'question', 'plan', 'you', *['step']*3, 'waiting', *['step']*9, 'done'], setup)
        self.assertIn('Setup finished. HybridMac is ready', setup[-1])
        self.assertTrue(json.loads((self.d/'heim/Library/Application Support/WinMac-Hybrid/pfade.json').read_text())['hybrid'])

    def test_setup_scheitert_und_gelingt_dann(self):
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        self.spiel(['plan', PLAN], ['step', 'tools'], ['step', 'wine-hybrid'], ['fail', None])
        a = self.app()
        a.sag('agree')
        z = a.bis('the failure', lambda z: z['steps']['setup'].startswith('failed'))
        self.assertEqual(z['steps']['setup'], 'failed: The wine-hybrid did not work. If this Mac was offline, just try again.')
        self.assertEqual((z['text'], z['log']), ('the whole story', str(self.d/'setup.log')))
        self.assertEqual(z['parts'], [['tools', 'done'], ['wine-hybrid', 'waiting'], ['version', 'waiting']])
        self.spiel(['error', 'The disk is full.'])
        a.sag('again setup')
        z = a.bis('its own sentence', lambda z: z['steps']['setup'] == 'failed: The disk is full.')
        self.assertIn('Setup: error: The disk is full.', z['text'])
        self.spiel(*GANZ)
        a.sag('again setup')
        self.fertig(a)

    def test_was_setup_am_ende_sagt(self):
        """Etwa, dass Raytracing hier noch nicht ging: Das zeigt die App, die danach aufgeht"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        self.spiel(*GANZ, ['you', 'Ray tracing stays off for now.'])
        a = self.app()
        a.sag('agree')
        a.ende()
        z = json.loads((self.d/'heim/Library/Application Support/WinMac-Hybrid/install.json').read_text())
        self.assertEqual(z['notes'], ['Ray tracing stays off for now.'])

    def test_die_gebaute_app_richtet_selbst_ein(self):
        """Das Projekt und die daraus gebaute App sind da, nur Setup lief noch nie: Alles geschieht in diesem einen Fenster, keine zweite App geht auf. Was dort von
        selbst aufgehen soll, wartet, bis der letzte Satz von Setup gelesen ist"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        repo = self.d/'heim/WinMac-Hybrid'
        app = self.gebaut('apps')
        self.spiel(*GANZ, ['you', 'Ray tracing stays off for now.'])
        a = self.app(app)
        self.assertEqual((a.z['page'], a.z['repo']), ('question', str(repo)))
        bau = repo/'tools/starter/app/applications.sh'
        bau.write_text('until [ -e "$D/go" ]; do sleep 0.02; done\n'+bau.read_text())
        a.sag('agree')
        z = a.bis('the build of the app', lambda z: (z['steps']['setup'], z['steps']['app']) == ('done', 'working'))
        self.assertEqual((z['page'], z['due']), ('steps', ''))
        (self.d/'go').touch()
        z = a.bis('the window', lambda z: z['page'] == 'none')
        self.assertEqual((a.p.poll(), z['notice'], z['due'], self.log('open', 'git')), (None, 'Ray tracing stays off for now.', '', []))
        a.sag('read')
        self.assertEqual((a.z['notice'], a.z['due']), ('', 'm5_shaders'))
        a.tot()
        b = App(self.d, app)                                                      # beim naechsten Mal ist das Fenster gleich da, und der Satz kommt nicht noch einmal
        self.offen.append(b)
        self.assertEqual((b.z['page'], b.z['notice'], b.z['due'], self.log('open', 'git')), ('none', '', 'm5_shaders', []))

    def test_umgezogen(self):
        """Eine App, die noch im Projektordner liegt, zieht nach "Programme". Die dort sagt einmal, wo sie jetzt ist"""
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        a = App(self.d, self.gebaut('heim/WinMac-Hybrid/aus'))
        self.offen.append(a)
        self.assertEqual((a.z, a.p.wait(10)), (dict(quit=True), 0))
        self.assertEqual(self.log(), ['zsh applications.sh', 'open -n %s/apps/HybridMac.app --args --moved' % self.d])
        (self.d/'finished').touch()
        b = App(self.d, self.gebaut('apps'), '--moved')
        self.offen.append(b)
        self.assertEqual((b.z['page'], b.z['notice'].split('.')[0]), ('none', 'Open it there from now on'))

    # ---- Apples Werkzeuge ----------------------------------------------------------------------------------------------------------------

    def test_ende_der_app(self):
        """Uebergeben heisst: sich beenden, mitten in einer Aufgabe auf dem Hauptfaden. Ohne den Umweg in Outside.quit haengt die App dort fuer immer"""
        r = sp.run([str(self.programm), 'end'], capture_output=True, text=True, timeout=30)
        self.assertEqual((r.returncode, r.stdout, r.stderr), (0, '', ''))

    def test_werkzeuge(self):
        """Zu alt, ohne Zustimmung oder erst halb installiert: Bis sie taugen, faengt nichts an"""
        self.da('rosetta', 'homebrew', 'toolkit')
        self.werkzeuge('15.4')
        a = self.app()
        self.assertEqual((a.z['tools'], a.z['downloads'][0]), ('old', 'tools'))
        a.sag('agree')
        time.sleep(0.2)
        self.assertEqual(self.log(), [])                                          # Apples Fenster hilft hier nicht
        a.sag('press tools')
        a.bis('Software Update', lambda z: self.log())
        self.assertIn('Software-Update', self.log()[0])
        (self.d/'licence').touch()
        a.bis('the licence', lambda z: z['tools'] == 'licence')
        (self.d/'licence').unlink()
        (self.d/'sdk').unlink()
        a.bis('half installed', lambda z: z['tools'] == 'missing')
        self.assertFalse(self.log('git', 'starter'))
        self.werkzeuge()
        self.fertig(a)

    # ---- Danach ------------------------------------------------------------------------------------------------------------------------

    def test_update_danach(self):
        """Der geladene Ordner ist ein richtiger Klon, den tools/update aktualisieren kann"""
        import update
        self.da('tools', 'rosetta', 'homebrew', 'toolkit')
        a = self.app()
        a.sag('agree')
        self.fertig(a)
        klon = self.d/'heim/WinMac-Hybrid'
        self.assertEqual((git(klon, 'remote', 'get-url', 'origin'), git(klon, 'branch', '--show-current'), git(klon, 'status', '--porcelain')), (str(self.d/'source'), 'main', ''))
        (self.d/'source/new.txt').write_text('new')
        git(self.d/'source', 'add', '-A')
        git(self.d/'source', 'commit', '-qm', 'Second')
        git(klon, 'fetch', '-q')
        git(klon, 'merge', '-q', '--ff-only', 'origin/main')
        self.assertTrue((klon/'new.txt').is_file())
        adresse = re.search(r'var source = "(.*)"', (APP/'Outside.swift').read_text(encoding='utf-8'))[1]
        self.assertTrue(update.EIGENE_ADRESSE.fullmatch(adresse), adresse)

    def test_dieselben_angaben(self):
        """Was in der App und in Setup steht, ist dasselbe"""
        t = (APP/'Outside.swift').read_text(encoding='utf-8')
        self.assertIn('static let sdk = %d\n' % einrichten.SDK, t)
        self.assertRegex(t, r'static let space = %d\.0 ' % einrichten.PLATZ_GB)
        self.assertIn('static let toolkitPage = "%s"' % einrichten.GPTK_SEITE, t)
        muster = re.search(r'wholeMatch\(of: /(.*)/\.ignoresCase\(\)\)', t)[1]
        for name in ('Game_Porting_Toolkit_4.0_beta_4.dmg', 'game porting toolkit.dmg', 'GPTK 3.dmg', 'Evaluation environment for Windows games 4.0.dmg', 'my gptk.dmg', 'gptk.zip', 'gptk.dmg.download'):
            self.assertEqual(bool(re.fullmatch(muster, name, re.I)), bool(einrichten.GPTK_NAME.fullmatch(name)), name)


if __name__ == '__main__':
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    unittest.main()
