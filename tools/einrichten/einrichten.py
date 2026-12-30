#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""HybridMac setup: checks this Mac, builds HybridMac and remembers where everything is. On a Mac that cannot run it, for example
with a macOS older than 27, Setup says so at once and changes nothing.

  einrichten.py check    [--json]            what is there and what is missing; changes nothing
  einrichten.py run      [--json] [options]  the whole setup; can be run again at any time, finished steps are skipped
  einrichten.py build    [--json]            build the current source into a new version folder, without switching to it
  einrichten.py versions [--json]            list the built versions
  einrichten.py switch ID [--json]           use another built version
  einrichten.py remove ID [--json]           delete a built version that is not in use
  einrichten.py private [PATH] [--json]      take over the private folder of another Mac (or say what is in yours)
  einrichten.py amd [--json]                 get what is missing of FSR 4 and AMD Redstone from their makers, test it and build it in; asks first
  einrichten.py neural SIZE|off [--json]     write AMD Redstone's two networks for this Mac's Neural Engine too, for pictures of SIZE (2560x1440), and test them there
  einrichten.py fsr4 [PATH] [--json]         take over an FSR 4 runtime and build it in: from a WinMac on this Mac, or from the folder you name
  einrichten.py downloads [--json]           everything Setup loads on a Mac that has nothing yet; loads nothing

Options for run:
  --gptk PATH          Apple's Game Porting Toolkit, if it is neither in Downloads nor on the Desktop: the .dmg, or the opened
                       folder with redist/lib
  --wine own|crossover where HybridMac gets its Wine from: built here from Wine's own source code, or taken from your CrossOver Preview.
                       Without it: CrossOver Preview if you have it, otherwise the source code. Your choice is remembered.
  --crossover PATH     a CrossOver Preview app that is not in /Applications (optional; HybridMac does not need it)
  --private PATH       your private folder from another Mac (nur-lokal, or a folder around it), if you have one. Most people have none
  --fsr4 PATH          a prepared FSR 4 runtime folder of your own (optional)
  --title PATH         a private folder with titel.toml of your own (optional, never part of this repository)
  --replacements PATH  a private folder with replacement programs of your own (optional, never part of this repository)
The programs for ray tracing are built here from the source the author of the original publishes, if you allow the download. The same
question covers ten small files of that source: one with fixes for the game's water and fog (korrekturen.py), nine with the places in the
game that Series X needs for FSR 4 and MetalFX, with what makes every frame a little faster, with the place where the game chooses its
camera, for first person, with the way to its button symbols, with where it says who sits at the wheel, for W as gas in a car,
and with where it has what a DualSense's triggers do (notizen.py). An update gets these ten without asking again and says so. Whoever once said no to such a download does not get them;
whoever was never asked is asked once. "run" asks again.
FSR 4, title and replacements are also found without an option in ~/Library/Application Support/WinMac-Hybrid/nur-lokal. "private"
puts them there: it copies what is missing, asks where something differs, and never overwrites or deletes anything (README.md).
If a WinMac on this Mac has the FSR 4 runtime, Setup copies it by itself and tests it on your graphics chip before it is used. "amd" loads it
where there is none, and AMD Redstone. Nothing of either is part of this repository (fsr4_netz.py, redstone.py). After an update Setup makes the
Redstone files again from what is there, without a question and without a download. Those of "neural" it tests again on another chip and after an
update of macOS. If the test fails, the graphics chip goes on with all of it. Without "neural" nothing is written for the Neural Engine.

Nothing else is downloaded without your yes: one list names what, from where and how big, and asks once. Programs of Apple and others
are not part of this repository; they come from their makers or from your own installations. Apple's toolkit only you can download;
Setup finds it by itself in Downloads or on the Desktop. You choose your copy of the game in the starter.
With --json every line is one JSON object; a line with "art":"question" waits for "yes" or "no" on standard input. The app also sets
WINMAC_HYBRID_WINDOW=1: somebody is there. Then "art":"waiting" means that Setup waits for Apple's toolkit in Downloads, or for its path
on standard input, and "art":"plan" names the parts of the work that are left.
Exit codes: 0 done, 1 error, 3 stopped, 4 there is a step only you can do."""
import argparse
import contextlib
import ctypes
import fcntl
import hashlib
import importlib.util
import io
import json
import os
import re
import select
import shlex
import shutil
import signal
import struct
import subprocess as sp
import sys
import tempfile
import termios
import threading
import time
from pathlib import Path

HIER = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HIER))
import eigenes                                                       # noqa: E402
import ersatz                                                        # noqa: E402
import fsr4_netz                                                     # noqa: E402
import korrekturen                                                   # noqa: E402
import lader                                                         # noqa: E402
import laufzeit                                                      # noqa: E402
import notizen                                                       # noqa: E402
import redstone                                                      # noqa: E402
import strahlen                                                      # noqa: E402
import stuecke                                                       # noqa: E402
import wine_bau                                                      # noqa: E402

REPO = HIER.parents[1]
BAUEN = REPO/'tools/bauen.sh'
SYSENV = wine_bau.SYSENV
ZIEL = 'x86_64-pc-windows-gnullvm'
ARM64EC = 'arm64ec-pc-windows-msvc'
ARM64EC_TARGETS = ((ARM64EC, 'rust-arm64ec'), ('x86_64-pc-windows-msvc', 'rust-x86_64-msvc'))
ARM64EC_EXE = 'winmac-arm64ec.exe'
LLVM_MINGW = 'llvm-mingw-20261202-ucrt-macos-universal.tar.xz'
LLVM_MINGW_SHA = 'cbf33e0d169989c45f250c01e22f6db85471def1c53474a9b408419de2f2e4fa'
CROSSOVER_GEPRUEFT, GPTK_GEPRUEFT = '20261211', '4.0b4'
GPTK_SEITE, GPTK_NAME = 'https://developer.apple.com/games/game-porting-toolkit/', re.compile(r'(?i)(?:game.?porting.?toolkit|evaluation.environment|gptk).*\.dmg')
# Das braucht HybridMac daraus. Ein aelteres Toolkit heisst genauso, hat aber nur das Erste: Das muss Setup sagen, bevor es etwas baut
GPTK_TEILE = ('external/D3DMetal.framework/Versions/A/Resources/Info.plist', 'external/CrossArchitecture.framework',
              'wine/aarch64-unix/libcrossarchitecture.so', 'wine/aarch64-windows/libcrossarchitecture.dll')
SDK = 26                                                             # die Bruecke benutzt Metal 4 und MetalFX aus dem SDK von macOS 26
PLATZ_GB, PLATZ_BAU_GB = 20, 10                                      # beim ersten Mal, und fuer eine weitere Fassung
# MB auf der Platte, gemessen auf einem Mac am 24.12.2026. Wie viel davon geladen wird, zeigt Homebrew beim Laden.
BREW = {'rustup': 11, 'llvm': 1900, 'lld': 6, 'mingw-w64': 1400, 'bison': 4, 'flex': 2, 'pkgconf': 1}
BREW_EIGEN = {'freetype': 3}                                         # nur fuer das eigene ARM64-Wine, nicht fuer das aus CrossOver Preview
RUST_MB, RUST_ZIEL_MB, KISTEN_MB = 706, 137, 22
# Dateien des Originals, die der Bau braucht, die dieses Repo aber nicht enthaelt (NOTICE). Liste mit Pruefsummen und unseren Aenderungen
# als Patch; Git uebersieht die Dateien im Baum. [{path, bytes, sha256, patch, sha256_danach}]
ORIGINAL, URSPRUNG = HIER/'original.json', REPO/'tools/update/base.json'
ARCHIV = 'tools/update/archiv.txt'                                   # beim Verpacken traegt Git hier den Commit ein (.gitattributes)
WINE_AUS = {'own': 'Wine built here from its source code', 'crossover': 'Wine from your CrossOver Preview'}      # woher eine Fassung ihr Wine hat
GEBAUT = 'gebaut.json'                                                # liegt neben den Raytracing-Programmen, die wir selbst gebaut haben, mit ihren Pruefsummen
STRAHLEN = 64                                                        # so viele Programme braucht Raytracing, wie im Starter (kern/orte.py, ERSATZ_STRAHLEN)
SATZ = ('.dxil', '.views', '.interface')                             # nur diese Dateien machen den Satz aus
WARTET = 'ersatz.neu'                                                # neue Raytracing-Programme bis zum Wechsel auf die Fassung, mit der sie kamen
HAKEN = '.githooks'
FSR4_PROBE = REPO/'tools/macos/fsr4/smoke.sh'                         # rechnet sechs kleine Bilder auf der Grafikkarte, ohne Fenster
FSR4_PROBE_S = 180                                                   # so lange darf sie dauern; hier waren es 10 Sekunden
FSR4_NEIN = 'FSR 4 does not work here: '                             # damit beginnt ihre Zeile, wo und warum es nicht ging
FSR4_MESSEN = REPO/'tools/macos/fsr4/tune.sh'                         # misst, welche unserer Wege durch FSR 4 auf diesem Chip schneller sind, etwa 5 Sekunden
FSR4_WEGE = 'fsr4-ways.json'                                          # das Ergebnis, neben unserem Programm. Der Starter liest es (kern/messlauf.py)
REDSTONE_PROBE_S = 300                                               # die Probe von Redstone baut ein kleines Programm, uebersetzt einmal alle Rechenschritte und rechnet ein paar Bilder
NEURAL_PROBE_S = 120                                                 # und die der Neural Engine: 9 s auf einem M5 Pro. Auf sie wartet ein Start des Spiels (tools/starter/kern/lauf.py, neural_bereiten)
AMD_PLATZ_GB = 0.5                                                   # so viel braucht "amd" zwischendurch, danach bleiben rund 40 MB


# Zeilen mit Haken im Fenster der App, und welcher Schritt zu welcher gehoert. Was hier nicht steht, ist das Bauen selbst ('version').
ZEILEN = {'tools': 'Build tools', 'wine-hybrid': 'Wine for the Hybrid', 'version': 'HybridMac itself', 'raytracing': 'Ray tracing programs'}
ZEILE = {'packages': 'tools', 'rust': 'tools', 'original': 'tools', 'wine-load': 'wine-hybrid', 'wine-own': 'wine-hybrid', 'gptk': 'gptk', **{n: n for n in ZEILEN}}


class Abbruch(Exception):
    """Ein Grund in einem Satz, der so angezeigt werden kann. `protokoll`: wo die ganze Ausgabe steht"""

    def __init__(self, text, protokoll=None):
        super().__init__(text)
        self.protokoll = protokoll


class DuBistDran(Abbruch):
    """Ein Schritt, den nur der Mensch tun kann (Kennwort, Vertrag, Anmeldung, ein Ja). Danach Setup einfach noch einmal starten."""


def heim():
    p = os.environ.get('WINMAC_HYBRID_PFADE')                       # nur fuer Pruefungen und das Update: andere pfade.json
    return Path(p).expanduser().resolve().parent if p else Path.home()/'Library/Application Support/WinMac-Hybrid'


def lies_json(p, sonst=None):
    try:
        return json.loads(Path(p).read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return sonst


def schreib_json(p, d):
    p = Path(p)
    p.parent.mkdir(parents=True, exist_ok=True)
    t = p.with_name('%s.neu.%d' % (p.name, os.getpid()))
    t.write_text(json.dumps(d, ensure_ascii=False, indent=1)+'\n', encoding='utf-8')
    os.replace(t, p)


def lauf(*cmd, env=None, **mehr):
    try:
        return sp.run([str(c) for c in cmd], capture_output=True, text=True, env=env or SYSENV, errors='replace', **mehr)
    except (OSError, sp.SubprocessError) as e:
        return sp.CompletedProcess(cmd, 127, '', str(e))


def beiseite(p):
    """Im Ordner nur-lokal gehoert alles dem Menschen: Was im Weg liegt, wird umbenannt, nie geloescht und nie ueberschrieben. Rueckgabe: der neue
    Ort, None = da lag nichts. Ein Verweis wird selbst umbenannt, sein Ziel bleibt, wie es ist."""
    p, n = Path(p), 1
    if not os.path.lexists(p):
        return None
    neu = erst = p.with_name('%s.before-%s' % (p.name, time.strftime('%Y%m%d-%H%M%S')))
    while os.path.lexists(neu):
        n += 1
        neu = erst.with_name('%s-%d' % (erst.name, n))
    os.rename(p, neu)
    return neu


@contextlib.contextmanager
def im_bau(ziel):
    """Neben ziel ein Platz fuer etwas Neues, am Ende immer wieder weg. Faellt der Strom aus, raeumt ihn der naechste Lauf weg (reste_weg). Auch die
    Zwischenordner von ersatz.py liegen so darin, ohne dass sich an dieser Datei etwas aendert (strahlen_stand)."""
    wird = ziel.with_name(ziel.name+'.wird')
    shutil.rmtree(wird, ignore_errors=True)
    try:
        yield wird/'fertig'
    finally:
        shutil.rmtree(wird, ignore_errors=True)


def groesse(n):
    return '%.0f MB' % (n/1e6) if n >= 1e6 else '%.0f KB' % (n/1e3)


def und(worte):
    """a, b and c. Nichts bleibt leer"""
    worte = list(worte)
    return ' and '.join(filter(None, (', '.join(worte[:-1]), *worte[-1:])))


def kurz(p):
    return str(p).replace(str(Path.home()), '~', 1)


def als_satz(e):
    """Ein Fehler, wie er angezeigt wird. Fuer eine volle Platte oder fehlende Rechte hat Python nur eine Nummer und den ganzen Pfad"""
    return 'A file could not be read or written: %s%s.' % (e.strerror or e, ' (%s)' % kurz(e.filename) if e.filename else '') if isinstance(e, OSError) else str(e)


def dauer(s):
    return '%d s' % s if s < 90 else '%d min' % round(s/60) if s < 5400 else '%.1f h' % (s/3600)


def such_orte():
    """Wo etwas liegt, das ein Mensch gerade geladen oder von einem anderen Mac geholt hat"""
    return [Path.home()/'Downloads', Path.home()/'Desktop']


def ganz_geladen(p, pause=2):
    """Kein angefangener Download: Daneben laege noch ein Stueck mit anderer Endung, oder die Datei waechst noch"""
    try:
        if any(os.path.lexists(p.with_name(p.name+x)) for x in ('.download', '.crdownload', '.part', '.partial')):
            return False
        a = p.stat()
        if time.time()-a.st_mtime < 60:
            time.sleep(pause)
        b = p.stat()
        return a.st_size == b.st_size > 0 and a.st_mtime_ns == b.st_mtime_ns
    except OSError:
        return False


def offenes_abbild(p):
    """Wo dieses Abbild schon offen ist, sonst None: Safari oeffnet geladene Abbilder von selbst, und ein zweites Mal oeffnet macOS sie nicht"""
    import plistlib
    r = lauf('/usr/bin/hdiutil', 'info', '-plist', stdin=sp.DEVNULL, timeout=60)
    with contextlib.suppress(Exception):
        for x in plistlib.loads(r.stdout.encode()).get('images', ()):
            if os.path.realpath(x.get('image-path') or '') == os.path.realpath(p):
                return next((Path(y['mount-point']) for y in x.get('system-entities', ()) if y.get('mount-point')), None)
    return None


class Reden:
    """Alles Sichtbare geht hier durch: als Text im Terminal oder als eine JSON-Zeile je Meldung. `fenster`: Die App hat uns gerufen, und ein Mensch
    sitzt davor. Beim Update und in Skripten ist das nicht so."""

    def __init__(self, als_json=False, fenster=False):
        self.json, self.fenster = als_json, als_json and fenster

    def sag(self, art, text, **mehr):
        if self.json:
            print(json.dumps(dict(v=1, art=art, text=text, **mehr), ensure_ascii=False), flush=True)
        else:
            print({'step': '==> ', 'error': 'error: ', 'you': 'Your turn: ', 'done': ''}.get(art, '    ')+text, flush=True)

    def gefragt(self, kennung, text, **mehr):
        """Eine Frage mit Ja oder Nein. Antwortet niemand, heisst das nein."""
        if self.json:
            self.sag('question', text, id=kennung, **mehr)
            return sys.stdin.readline().strip().lower() in ('yes', 'y')
        return sys.stdin.isatty() and self.zeile('    %s [y/N] ' % text.replace('\n', '\n    ')).strip().lower() in ('y', 'yes')

    @staticmethod
    def verwerfen():
        """Was vorher getippt wurde (ein Enter zu viel), gehoert nicht zu dieser Frage"""
        with contextlib.suppress(termios.error, io.UnsupportedOperation):
            termios.tcflush(sys.stdin, termios.TCIFLUSH)

    def zeile(self, text):
        self.verwerfen()
        return input(text)

    def terminal(self):
        return not self.json and sys.stdin.isatty()

    def jemand(self):
        """Ist jemand da, der etwas laden, erlauben oder beantworten kann?"""
        return self.fenster or self.terminal()

    def warte(self, sekunden):
        """Wartet kurz, ob jemand im Terminal etwas eintippt oder hineinzieht: None = nein, '' = nur Enter, sonst ein Pfad. Das Fenster schickt den Pfad
        als eine Zeile; ist es zu, kommt nichts mehr, und das heisst aufhoeren."""
        if not select.select([sys.stdin], [], [], sekunden)[0]:
            return None
        zeile = sys.stdin.readline()
        if self.json:
            return Path(zeile.rstrip('\n')) if zeile.strip() else ''
        try:
            t = shlex.split(zeile)
        except ValueError:                                            # ein Name mit einem einzelnen Anfuehrungszeichen, von Hand getippt
            t = [zeile.strip()]
        return Path(t[0]).expanduser() if t else ''

    def abwarten(self, tun):
        """Fragt alle paar Sekunden, ob es so weit ist, und gibt die Antwort zurueck. Nur Return hoert auf (''), ein Pfad kommt als Pfad zurueck."""
        self.verwerfen()
        while True:
            da = tun()
            if da:
                return da
            x = self.warte(3)
            if x is not None:
                return x


# ---- Was der Quelltext verlangt -----------------------------------------------------------------------------------------
def rust_version():
    m = re.search(r'(?m)^channel\s*=\s*"([^"]+)"', (REPO/'rust-toolchain.toml').read_text(encoding='utf-8'))
    return m[1] if m else 'stable'


def rust_ordner():
    return Path(os.environ.get('RUSTUP_HOME') or Path.home()/'.rustup')/'toolchains'/('%s-aarch64-apple-darwin' % rust_version())


def posten(brew=(*BREW, *BREW_EIGEN), rust='missing', kisten=True, original=None, quelltext=True, starter=True, strahlen=True, klein=None):
    """Die Zeilen der einen Frage: was, woher, wie viel. Ohne Angaben fuer einen Mac, auf dem noch nichts ist. Diese Liste traegt die App in sich
    (app/build.sh): So kann sie schon fragen, bevor dieses Repo da ist, und muss es danach nicht noch einmal. `klein`: die kleinen Dateien (KLEIN),
    jede in ihrer eigenen Zeile. Die App vergleicht Zeile fuer Zeile (Outside.swift, covers), und auf einem Mac ohne Raytracing kommen sie allein."""
    aus, q = [], wine_bau.QUELLTEXT
    original = lies_json(ORIGINAL, []) if original is None else original

    def dazu(kennung, kurz, was, woher, mb, **mehr):
        aus.append(dict(id=kennung, kurz=kurz, was=was, woher=woher, mb=max(0.1, round(mb, 1)), **mehr))
    if brew:
        dazu('packages', 'Build tools', 'Build tools (%s)' % ', '.join(brew), 'Homebrew', brew_mb(brew), platte=True, dateien=list(brew))
    if rust:
        dazu('rust', 'Rust', 'Rust %s with the Windows target' % rust_version() if rust == 'missing' else "Rust's Windows target", 'static.rust-lang.org',
             RUST_MB if rust == 'missing' else RUST_ZIEL_MB, platte=True)
    if kisten:
        n = (REPO/'Cargo.lock').read_text(encoding='utf-8').count('\nsource = ')
        dazu('crates', 'Rust packages', 'Up to %d Rust packages, named with checksums in Cargo.lock' % n, 'crates.io', KISTEN_MB)
    if original:
        dazu('original', 'Files of the original WinMac', '%d file%s of the original WinMac (%s)' % (len(original), 's'*(len(original) > 1), ', '.join(Path(x['path']).name for x in original)),
             'its author on GitHub', sum(x['bytes'] for x in original)/1e6, dateien=[dict(datei=x['path'], adresse=original_ort()+x['path'], byte=x['bytes']) for x in original])
    if quelltext:
        dazu('wine-source-arm', 'Wine for the Hybrid', 'Source code of Wine %s for Hybrid' % q['version'], 'dl.winehq.org', q['byte']/1e6,
             dateien=[dict(datei=q['datei'], adresse=q['adresse'], byte=q['byte'])])
    if starter:
        dazu('wine-loader', 'Its start program', 'Start program for that Wine, signed with a special permission from Apple, so nobody can build it alone (%s)' % lader.NAME,
             lader.QUELLE.rsplit('/', 1)[0], lader.LADEN_MB, dateien=[dict(datei='wine.app', adresse=lader.ADRESSE, byte=sum(b for b, _ in lader.DATEIEN.values()))])
    if strahlen:
        dazu('raytracing', 'Ray tracing programs', 'Source of the %d ray tracing programs of the original WinMac' % ersatz.PROGRAMME, 'its author on GitHub', ersatz.LADEN_MB)
    for n in KLEIN if klein is None else klein:
        modul, name, *_ = KLEIN[n]
        dazu(n, name[0].upper()+name[1:], 'The %s from the original WinMac %s (%s)' % (name, modul.MARKE, ', '.join(Path(p).name for p, _, _ in modul.quellen())), 'its author on GitHub',
             sum(b for _, b, _ in modul.quellen())/1e6)
    return aus


def posten_satz(x):
    return '%s, from %s, %s%s' % (x['was'], x['woher'], mb(x['mb']), ' on disk' if x.get('platte') else '')


def summe(p):
    return hashlib.sha256(Path(p).read_bytes()).hexdigest() if Path(p).is_file() else ''


def datei_stand(p):
    """Woran man merkt, dass eine Datei neu ist, auch unter demselben Namen"""
    with contextlib.suppress(OSError):
        x = Path(p).stat()
        return x.st_ino, x.st_size, x.st_mtime_ns


def original_ort(marke=None):
    """Wo das Original seine Dateien veroeffentlicht: genau die Fassung, auf der dieses Repo steht, oder eine genannte"""
    b = lies_json(URSPRUNG)
    return '%s/%s/' % (b['upstream'].replace('https://github.com/', 'https://raw.githubusercontent.com/'), marke or b['tag'])


def git(*worte):
    return lauf('/usr/bin/git', '-C', REPO, *worte)


def mit_git():
    """Ein ZIP von GitHub und ein kopierter Ordner haben keine Git-Daten. Ein fremdes Git in einem Ordner darueber zaehlt nicht."""
    return (REPO/'.git').exists()


def baum_kennung():
    """Der Stand des Quelltexts: Commit, 12 Zeichen. Mit eigenen Aenderungen haengt eine Pruefsumme davon an. Ohne Git-Daten steht der Commit
    in ARCHIV, wenn der Ordner als ZIP kam; sonst zaehlt allein die Pruefsumme. Daran scheitert das Bauen nie."""
    r = git('rev-parse', '--short=12', 'HEAD') if mit_git() else None
    if r is None or r.returncode:
        s, m = baum_summe(), re.match('[0-9a-f]{40}', (REPO/ARCHIV).read_text(encoding='utf-8') if (REPO/ARCHIV).is_file() else '')
        if not m:
            return s[:12]
        d = lies_json(heim()/'einrichten.json', {}) or {}
        if m[0] not in d.setdefault('archiv', {}):                   # so sah das ZIP beim ersten Mal aus
            d['archiv'][m[0]] = s
            schreib_json(heim()/'einrichten.json', d)
        return m[0][:12]+('' if d['archiv'][m[0]] == s else '-'+s[:6])
    h, geaendert = hashlib.sha256(), False
    for n in sorted(set((git('diff', '--name-only', 'HEAD').stdout+git('ls-files', '--others', '--exclude-standard').stdout).split('\n'))):
        if n and not n.endswith('.md'):
            geaendert = True
            h.update(n.encode()+b'\0'+((REPO/n).read_bytes() if (REPO/n).is_file() else b'weg'))
    return '%s-%s' % (r.stdout.strip(), h.hexdigest()[:6]) if geaendert else r.stdout.strip()


def baum_update():
    """Das Update, zu dem dieser Quelltext gehoert, '' = steht nicht da. Das neueste steht oben. Der Starter vergleicht es mit seinem (kern/orte.py, starter_zu_alt)"""
    try:
        return str(lies_json(REPO/'tools/update/changes.json')['updates'][0]['id'])
    except (LookupError, TypeError):
        return ''


def baum_summe():
    """Pruefsumme des Quelltexts, aus dem gebaut wird, ohne reinen Text und ohne die Dateien des Originals, die Setup selbst dazulegt"""
    weg, h = {x['path'] for x in lies_json(ORIGINAL, [])}, hashlib.sha256()
    for teil in ('.cargo', 'apps', 'crates', 'tools', 'Cargo.lock', 'Cargo.toml', 'rust-toolchain.toml'):
        for p in sorted([REPO/teil] if (REPO/teil).is_file() else (REPO/teil).rglob('*')):
            n = p.relative_to(REPO).as_posix()
            if p.is_file() and p.suffix != '.md' and p.name != '.DS_Store' and n not in weg:
                h.update(n.encode()+b'\0'+hashlib.sha256(p.read_bytes()).digest())
    return h.hexdigest()


def pruefsumme(*teile):
    h = hashlib.sha256()
    for t in teile:
        for p in (sorted(x for x in ([t] if t.is_file() else t.rglob('*')) if x.is_file() and x.name != '.DS_Store') if isinstance(t, Path) else []):
            h.update(p.name.encode()+b'\0'+p.read_bytes())
        if not isinstance(t, Path):
            h.update(str(t).encode()+b'\0')
    return h.hexdigest()[:12]


def shader_schluessel(exe, ziel, arch=ZIEL):
    """Der Schluessel des Shader-Speichers, so wie dieser Bau ihn in sich traegt (crates/winmac-shader/build.rs)."""
    inhalt = Path(exe).read_bytes()
    for p in sorted(Path(ziel).glob('%s/release/build/winmac-shader-*/output' % arch), key=lambda q: q.stat().st_mtime, reverse=True):
        for k in re.findall(r'WINMAC_SHADER_SOURCE_HASH=([0-9a-f]{16})', p.read_text(encoding='utf-8', errors='replace')):
            if k.encode() in inhalt:
                return k
    raise Abbruch('The build does not name its shader key.')


def arm64ec_pruefen(exe, llvm):
    r = lauf(llvm/'bin/llvm-readobj', '--file-headers', '--coff-load-config', exe)
    chpe = re.search(r'CHPEMetadata \[.*?CodeMap \[(.*?)\]', r.stdout, re.S)
    if r.returncode or not chpe or not all(re.search(
            r'0x[0-9A-Fa-f]+ - 0x[0-9A-Fa-f]+\s+'+arch+r'\b', chpe[1]) for arch in ('ARM64EC', 'X64')):
        raise Abbruch('The ARM64EC executable has no valid mixed-architecture CHPE code map.')


# ---- Was ist da? --------------------------------------------------------------------------------------------------------
# Dateien fuer unser Programm, die Setup hier aus kleinen Dateien des Originals macht: (Modul, Name, was ohne sie ist, dasselbe als Trost, was denen
# von einer frueheren Fassung fehlt). Der Schluessel steht so auch in einrichten.json, mit der Antwort
KLEIN = {'fixes': (korrekturen, 'fixes for water and fog', 'coloured specks can show at the edges of water', 'The game runs without them, as before.', ''),
         'notes': (notizen, 'title notes for Series X', 'the game uses its own upscaler with Series X, not FSR 4 or MetalFX, every frame takes 1 to 2 ms longer, there are no first person and no other button symbols, and in a car W is gas only after G',
                   'With Series X the game uses its own upscaler, as before.', ', but in a car W is gas only after G')}
PRIVAT = {'titel': ('title', 'title notes'), 'ersatz': ('replacements', 'ray tracing programs'), 'fsr4': ('fsr4', 'FSR 4 runtime')}      # Feld in pfade.json: (Schalter, Name)


def geht_nicht(d):
    """Ein Satz dazu, warum dieser Mac HybridMac nicht kann, '' = er kann es. `d`: die Antwort von geraet.py"""
    x = next(x for x in d['optionen'] if x['id'] == 'hybrid')
    if x['geht'] != 'nein':
        return ''
    satz = 'HybridMac needs'+x['grund'][5:] if x['grund'].startswith('Needs') else 'HybridMac does not run on this Mac. '+x['grund']
    return satz+(' This Mac has macOS %s.' % d['geraet'].get('macos'))*satz.startswith('HybridMac needs macOS')


def nur_lokal(p):
    """Was im privaten Ordner ganz da ist: {Feld: Ort}. Dieselbe Regel wie im Starter (tools/starter/kern/orte.py, privates)."""
    return {feld: ort for feld, ort, da in (('titel', p, (p/'titel.toml').is_file()), ('ersatz', p/'ersatz', any((p/'ersatz').glob('*.dxil'))),
                                            ('fsr4', p/'fsr4', (p/'fsr4/src').is_dir() and (p/'fsr4/build').is_dir())) if da}


def satz(o):
    """{Name: Pruefsumme} der Raytracing-Programme in diesem Ordner"""
    return {p.name: summe(p) for p in sorted(o.glob('*')) if p.suffix in SATZ and p.is_file()}


def satz_basis(o):
    """Zu welchem Satz die vorbereiteten Shader dieses Macs gehoeren, wenn ein neuer den in diesem Ordner abloest. Wie er zaehlt, weiss die Werkstatt"""
    s = importlib.util.spec_from_file_location('werkstatt_kern', REPO/'tools/shader-werkstatt/kern.py')
    kern = importlib.util.module_from_spec(s)
    s.loader.exec_module(kern)
    return kern.basis_fuer(o)


def brauchbar(o):
    """Wie viele Programme fuer Strahlen ganz da sind. Unter STRAHLEN schaltet der Starter Raytracing nicht ein."""
    return sum((o/(p.name[:-len('.views')]+'.dxil')).is_file() for p in o.glob('*.compute.views'))


def fremdes(o, gebaut):
    """Liegt neben unserer Marke etwas, das wir nicht gebaut haben? Zum Beispiel weil jemand seinen Ordner darueber kopiert und im Finder
    "Zusammenfuehren" gewaehlt hat. Die Marken der ersten Fassung (v 1) nennen keine Pruefsummen. Sie wurden aber als Letztes geschrieben:
    Was danach in den Ordner kam, ist nicht von uns."""
    if isinstance(gebaut.get('dateien'), dict):
        return any(gebaut['dateien'].get(n) != s for n, s in satz(o).items())
    zuletzt = (o/GEBAUT).stat().st_ctime_ns
    return any(p.stat().st_ctime_ns > zuletzt for p in o.glob('*') if p.suffix in SATZ)


class Mac:
    """Alles, was ein Blick auf diesen Mac verraet. Startet, laedt und aendert nichts."""

    def __init__(self, wahl=None):
        self.heim, self.wahl = heim(), wahl or {}
        self.privat, self.fsr4_geht, self.strahlen_geht = nur_lokal(self.heim/'nur-lokal'), True, True
        p = self.heim/'nur-lokal/nativ/bridge.patch.gz'          # eigene Metal-Fassungen einzelner Programme, kommen in die Bruecken
        self.eigene_shader = p if p.is_file() else None
        self.pfade = lies_json(self.heim/'pfade.json', {}) or {}
        self.gemerkt = lies_json(self.heim/'einrichten.json', {}) or {}
        self.apple = self.heim/'apple/gptk/lib'

    def geraet(self):
        r = lauf(sys.executable, '-I', '-B', '-S', HIER/'geraet.py', '--json', timeout=60)
        try:
            return json.loads(r.stdout.strip().splitlines()[-1])
        except (ValueError, IndexError):
            raise Abbruch('The device check failed: %s' % (r.stderr.strip()[-200:] or 'no answer')) from None

    def brew(self):
        p = Path(os.environ.get('HOMEBREW_PREFIX') or '/opt/homebrew')/'bin/brew'
        return p if p.is_file() else None

    def brew_fehlt(self, eigen=False):
        """`eigen`: auch, was nur der Bau des eigenen ARM64-Wine braucht"""
        b = self.brew()
        return [f for f in (*BREW, *(BREW_EIGEN if eigen else ())) if not b or not (b.parents[1]/'opt'/f).exists()]

    def rust(self):
        o = rust_ordner()
        return 'missing' if not (o/'bin/cargo').is_file() else 'target' if not (o/'lib/rustlib'/ZIEL).is_dir() else ''

    def sdk(self):
        """(Version des SDK oder '', was zu tun ist)"""
        if lauf('/usr/bin/xcode-select', '-p').returncode:
            return '', 'Run in Terminal: xcode-select --install   (macOS opens a window and downloads them from Apple)'
        v = lauf('/usr/bin/xcrun', '--sdk', 'macosx', '--show-sdk-version', timeout=30).stdout.strip()
        if not v or int(v.split('.')[0]) < SDK:
            return '', 'They are too old (SDK %s, needed is %d). Update Xcode or the command line tools.' % (v or 'unknown', SDK)
        return v, ''

    def rosetta(self):
        return Path('/Library/Apple/usr/libexec/oah/libRosettaRuntime').exists()

    def crossover(self):
        """(App, Version) der eigenen CrossOver-Installation mit ARM64-Wine, sonst (None, was dazu zu sagen ist). Niemand braucht sie."""
        orte, grund = ['/Applications/CrossOver Preview.app', '/Applications/CrossOver.app'], 'It is not on this Mac.'
        if self.gemerkt.get('crossover'):
            orte.insert(0, self.gemerkt['crossover'])
        for o in map(Path, [self.wahl['crossover']] if self.wahl.get('crossover') else orte):
            if (o/'Contents/Info.plist').is_file():
                v = lauf('/usr/bin/plutil', '-extract', 'CFBundleShortVersionString', 'raw', o/'Contents/Info.plist').stdout.strip()
                if (o/'Contents/SharedSupport/CrossOver/lib/wine/aarch64-unix').is_dir():
                    return o, v
                grund = '%s %s has no ARM64 Wine in it.' % (o.name, v)
        return None, grund

    def aus_crossover(self):
        """(Version, Bau) des CrossOver, aus dem das Wine entstand, das hier schon liegt und noch passt, sonst None. Von mehreren zaehlt das letzte"""
        for p in sorted((self.heim/'wine-arm').glob('*/fertig.json'), key=lambda p: p.stat().st_mtime, reverse=True):
            x = (lies_json(p, {}) or {}).get('crossover')
            if isinstance(x, list) and p.parent.name == self.kennung_crossover(x):
                return tuple(x)
        return None

    def crossover_stand(self):
        """(Version, Bau) des CrossOver, aus dem das Wine kommt. Wer es ausdruecklich will, bekommt das der App. Allen anderen bleibt nur, was hier frueher schon
        daraus gemacht wurde: zuerst das zur App von heute, sonst das letzte, auch wenn die App inzwischen neuer oder weg ist."""
        app, v = self.crossover()
        stand = (v, lies_plist(app/'Contents/Info.plist').get('CFBundleVersion', '')) if app else None
        if stand and (self.wine_wahl() == 'crossover' or self.wine_da('hybrid', self.kennung_crossover(stand))):
            return stand
        return self.aus_crossover()

    def wine_wahl(self):
        """Was der Mensch gewaehlt hat, jetzt oder frueher: 'own', 'crossover' oder None"""
        return self.wahl.get('wine') or ('crossover' if self.wahl.get('crossover') else self.gemerkt.get('wine'))

    def wine_aus(self):
        """Woher HybridMac sein Wine bekommt: 'own' (hier aus Wines Quelltext gebaut) oder 'crossover' (aus der eigenen CrossOver Preview). CrossOver braucht
        niemand, und Setup greift nie von sich aus danach, auch wenn es auf dem Mac liegt: nur mit --wine crossover, das gilt dann auch beim naechsten Mal und beim
        Update. Wessen Wine frueher daraus entstand, behaelt es, solange es passt."""
        wahl = self.wine_wahl()
        if wahl == 'own' or self.wahl.get('wine') or self.wahl.get('crossover'):
            return wahl
        return 'crossover' if self.crossover_stand() else 'own'      # ein CrossOver, das nicht mehr da ist, haelt niemanden auf

    def toolkit(self, o=None):
        """(Ordner mit external/D3DMetal.framework, Version) des schon uebernommenen Toolkits, sonst (None, ''). Fehlt ihm ein Teil, zaehlt es nicht: Dann
        bittet Setup gleich am Anfang um ein anderes und legt es an dieselbe Stelle."""
        o = o or self.apple
        return (o, toolkit_version(o)) if all((o/n).exists() for n in GPTK_TEILE) else (None, '')

    def toolkit_reicht_nicht(self, wo, o=None):
        """Ein Satz, wenn hier Apples Toolkit liegt, aber eines, dem ein Teil fehlt, sonst ''. `wo` ist sein Anfang, etwa: This Mac has"""
        o = o or self.apple
        if self.toolkit(o)[0] or not (o/GPTK_TEILE[0]).is_file():
            return ''
        return "%s Apple's toolkit %s. HybridMac needs parts that are not in it. Download the newest one from Apple's page (we used %s)." % (
            wo, schoen(toolkit_version(o)), schoen(GPTK_GEPRUEFT))

    def frei_gb(self):
        p = self.heim
        while not p.exists():
            p = p.parent
        return shutil.disk_usage(p).free/1e9

    def spiel(self):
        s, e = self.pfade.get('spiel'), self.pfade.get('spiel_exe')
        if not s or not e:
            return False, 'Not chosen yet. Choose it in the starter ("Choose game…").'
        fehlt = [n for n in (e, 'shaders.rpf') if not (Path(s).expanduser()/n).is_file()]
        return not fehlt, 'Chosen.' if not fehlt else 'The chosen folder has no %s.' % ' and no '.join(fehlt)

    def wine_kennung(self):
        """Gleiche Kennung = das vorhandene Wine passt noch"""
        if self.wine_aus() == 'own':
            return pruefsumme(wine_bau.stand('eigen'), self.toolkit()[1], REPO/'tools/hybrid', wine_bau.PATCHES_ARM, wine_bau.BAU_ARM)
        return self.kennung_crossover(self.crossover_stand() or ('', ''))

    def kennung_crossover(self, stand):
        return pruefsumme(wine_bau.stand('hybrid'), self.toolkit()[1], REPO/'tools/hybrid', *stand)

    def wine_ordner(self, art, kennung=None):
        """Ohne `kennung`: der fuer das Wine von heute. Ein 'klassisch' haben nur Fassungen von frueher, und die nennen ihres selbst."""
        return self.heim/('wine' if art == 'klassisch' else 'wine-arm')/(kennung or self.wine_kennung())

    def wine_da(self, art, kennung=None):
        o = self.wine_ordner(art, kennung)
        return o if (o/'fertig.json').is_file() and (o/'bin/wine').is_file() else None

    def eigenes(self, feld):
        """Ort eines privaten Teils: der Schalter, dann pfade.json, dann der Ordner nur-lokal"""
        return self.wahl.get(PRIVAT[feld][0]) or self.pfade.get(feld) or self.privat.get(feld)

    def strahlen_stand(self):
        """Gleiche Kennung = die hier gebauten Raytracing-Programme passen noch. Jede Aenderung an den drei Dateien, auch an einem Kommentar, laesst
        jeden Mac die Programme noch einmal bauen."""
        return pruefsumme(ersatz.BAUM, self.toolkit()[1], HIER/'ersatz.py', HIER/'strahlen.py', REPO/'tools/macos/dxc-d3dmetal.sh')

    def strahlen(self):
        """Die Programme fuer Raytracing: 'eigene' (hat der Mensch hingelegt, auch ueber unsere darueber), 'halb' (nur eigene, aber zu wenige),
        'gebaut' (von uns, aktuell), 'alt' (unsere, fuer eine andere Fassung oder nicht mehr ganz) oder 'fehlt'. Ein brauchbarer eigener Satz
        gewinnt immer, und ein Ordner ohne unsere Marke bleibt liegen, wie er ist."""
        if self.wahl.get('replacements') or self.pfade.get('ersatz'):
            return 'eigene'
        o = self.heim/'nur-lokal/ersatz'
        if not any(o.glob('*.dxil')):
            return 'fehlt'
        gebaut, reicht = lies_json(o/GEBAUT), brauchbar(o) >= STRAHLEN
        if not isinstance(gebaut, dict):
            return 'eigene' if reicht else 'halb'
        if fremdes(o, gebaut):
            return 'eigene' if reicht else 'alt'
        passt = self.strahlen_stand()
        gleich = ((lies_json(self.heim/'einrichten.json', {}) or {}).get('raytracing_gleich') or {}).get(passt, passt)      # ein Neubau ergab schon genau diesen Satz (strahlen_bauen)
        return 'gebaut' if gebaut.get('stand') in (passt, gleich) and all((o/n).is_file() for n in gebaut.get('dateien') or ()) else 'alt'

    def halber_satz(self):
        o = self.heim/'nur-lokal/ersatz'
        return ('Your own set in %s is not complete: %d of %d. Ray tracing stays off. Copy the folder again, or move it away and run Setup again: then Setup builds a set here.' % (
            kurz(o), brauchbar(o), STRAHLEN))

    @property
    def korrekturen_datei(self):
        return self.heim/'nur-lokal'/korrekturen.ORDNER/korrekturen.DATEI

    def korrekturen(self):
        """Die Korrekturen fuer Wasser und Nebel: 'gebaut' (die Datei dieser Fassung), 'eigene' (eine andere, die der Mensch hingelegt hat), 'kaputt'
        (eine eigene, die unser Programm nicht nimmt), 'alt' (von einem frueheren Setup) oder 'fehlt'. Eigenes bleibt liegen, wie es ist."""
        p = self.korrekturen_datei
        s = summe(p)
        if not s:
            return 'fehlt'
        if s == korrekturen.ERGEBNIS:
            return 'gebaut'
        if s == (lies_json(p.with_name(GEBAUT), {}) or {}).get('sha256'):
            return 'alt'
        return 'kaputt' if self.kaputte_korrekturen() else 'eigene'

    def kaputte_korrekturen(self):
        """Ein Satz dazu, warum unser Programm die eigene Datei nicht nimmt, '' = es nimmt sie"""
        try:
            korrekturen.datei_lesen(self.korrekturen_datei)
            return ''
        except korrekturen.Fehler as e:
            return 'Your own %s cannot be used: %s. The game runs without it. Move it away and run Setup again: then Setup makes one.' % (kurz(self.korrekturen_datei), e)

    @property
    def notizen_datei(self):
        return self.heim/'nur-lokal'/notizen.ORDNER/notizen.DATEI

    def notizen(self):
        """Die Angaben zum Spiel fuer Series X: 'eigene' (eine titel.toml vom Menschen, sie geht immer vor), 'gebaut' (die dieser Fassung), 'alt' (eine
        andere in unserem eigenen Ordner) oder 'fehlt'"""
        eigen, s = self.eigenes('titel'), summe(self.notizen_datei)
        return 'eigene' if eigen and (Path(eigen)/'titel.toml').is_file() else 'gebaut' if s == notizen.ERGEBNIS else 'alt' if s else 'fehlt'

    def fsr4_ok(self, p):
        """Eine Fassung, die unser Teil nicht kennt, hielte sonst erst den Bau der Bruecken auf"""
        return bool(p) and (Path(p)/'src').is_dir() and any((Path(p)/'build').glob('*/bindings.json')) and laufzeit.kennt(Path(p))

    def fsr4_ort(self):
        """Der Ordner, den --fsr4 nennt oder einmal nannte, None = keiner, oder es gibt ihn nicht mehr"""
        p = self.wahl.get('fsr4') or self.pfade.get('fsr4')
        return Path(p).expanduser().resolve() if p and Path(p).expanduser().exists() else None

    def fsr4_dort(self, nein=()):
        """Die Laufzeit eines WinMac, von der Setup sich von selbst eine Kopie macht, solange hier noch keine liegt: die erste, an der nichts geaendert
        ist. Ein Ordner aus --fsr4 geht vor. Liegt er selbst im WinMac, kommt die Kopie von dort: Mit WinMac waere er sonst eines Tages weg."""
        ort = self.fsr4_ort()
        da = [o for o in laufzeit.hier() if laufzeit.fassung(o) not in nein and (o.resolve() == ort if ort else not os.path.lexists(self.heim/'nur-lokal/fsr4'))]
        return next((o for o in da if laufzeit.kennt(o)), next(iter(da), None))

    @property
    def redstone(self):
        return self.heim/'nur-lokal'/redstone.ORDNER

    def amd_fehlt(self):
        """Was "amd" holen wuerde: ['fsr4', 'redstone'], einer davon oder nichts. Redstone nur, wenn der Umwandler zu dieser Fassung gehoert."""
        return ['fsr4']*(not self.fsr4_ok(self.eigenes('fsr4')))+['redstone']*(redstone.moeglich() and not redstone.bereit(self.redstone))

    def liste(self):
        """Alle Pruefungen als [{id, name, stand: ok|missing|you|optional|blocked, text}]"""
        d = self.geraet()
        g, o, aus = d['geraet'], {x['id']: x for x in d['optionen']}, []

        def dazu(kennung, name, stand, text, **mehr):
            aus.append(dict(id=kennung, name=name, stand=stand, text=text, **mehr))
        dazu('mac', 'This Mac', 'ok' if g.get('familie') else 'blocked', '%s, %s GPU cores, %s GB, macOS %s' % (
            g.get('chip'), g.get('gpu_kerne') or '?', g.get('ram_gib') or '?', g.get('macos')), klasse=g.get('klasse'), familie=g.get('familie'))
        nicht = geht_nicht(d)
        dazu('hybrid', 'HybridMac on this Mac', 'blocked' if nicht else 'ok', nicht or o['hybrid']['grund'] or 'Works.')
        an = str(self.pfade.get('fassung') or '')
        ganz = bool(an) and fassung_ganz(self.heim/'fassungen'/an)
        weiter = bool((lies_json(self.heim/'einrichten.json', {}) or {}).get('platz'))      # war schon einmal genug: Ein Teil davon ist inzwischen belegt, von uns
        f, braucht = self.frei_gb(), PLATZ_BAU_GB if ganz or weiter else PLATZ_GB
        dazu('disk', 'Free space', 'ok' if f >= braucht else 'missing', '%.0f GB free. %s about %d GB.' % (
            f, 'A new version needs' if ganz else 'The rest needs' if weiter else 'Setup and shaders together need', braucht))
        v, tun = self.sdk()
        dazu('xcode', 'Xcode command line tools', 'ok' if v else 'you', tun or 'SDK for macOS %s.' % v)
        dazu('rosetta', 'Rosetta 2', 'ok' if self.rosetta() else 'you', 'Installed.' if self.rosetta() else
             'Run in Terminal: softwareupdate --install-rosetta   (Apple shows its licence there)')
        aus_wine, da = self.wine_aus(), self.wine_da('hybrid')
        b, fehlt = self.brew(), self.brew_fehlt(aus_wine == 'own' and not da and not nicht)
        dazu('homebrew', 'Homebrew', 'ok' if b else 'you', str(b) if b else 'Install it yourself from https://brew.sh (it asks for your password).')
        dazu('packages', 'Build tools from Homebrew', 'missing' if fehlt else 'ok', 'All there.' if not fehlt else
             'Missing: %s (about %s on disk).' % (', '.join(fehlt), mb(brew_mb(fehlt))))
        r = self.rust()
        dazu('rust', 'Rust %s' % rust_version(), 'missing' if r else 'ok', {'': 'Installed, with the Windows target.', 'target': 'The Windows target is missing (about %d MB on disk).' % RUST_ZIEL_MB,
             'missing': 'Missing (about %d MB on disk).' % RUST_MB}[r])
        t, v = self.toolkit()
        dazu('gptk', "Apple's Game Porting Toolkit", 'ok' if t else 'you', 'Version %s%s.' % (schoen(v), '' if v == GPTK_GEPRUEFT else ', not tested (we used %s)' % schoen(GPTK_GEPRUEFT)) if t else
             self.toolkit_reicht_nicht('This Mac has') or 'Download it yourself (any Apple account) from https://developer.apple.com/games/game-porting-toolkit/ (tested with %s). Setup then asks for the file.' % schoen(GPTK_GEPRUEFT))
        if not nicht:
            dazu('wine-hybrid', 'Wine for the Hybrid', 'ok' if da else 'missing', ('Built. ' if da else 'Not built yet. ')+self.wine_satz(aus_wine), aus=aus_wine)
        dazu('version', 'HybridMac itself', 'ok' if ganz else 'missing', 'Version %s is in use.' % an if ganz else 'Not built yet.')
        ok, text = self.spiel()
        dazu('game', 'Your copy of the game', 'ok' if ok else 'you', text)
        strahlen, self.strahlen_geht = self.strahlen(), o['hw_raytracing']['geht'] != 'nein'
        dazu('raytracing', 'Ray tracing programs', 'blocked' if not self.strahlen_geht else 'ok' if strahlen in ('eigene', 'gebaut') else 'optional',
             o['hw_raytracing']['grund'] if not self.strahlen_geht else {
                 'eigene': 'Your own are used.', 'gebaut': 'Built on this Mac.', 'alt': 'Setup builds them again for this version.',
                 'halb': self.halber_satz(),
                 'fehlt': 'Setup can build them here from the source the author of the original publishes. It asks first.'}[strahlen])
        fixes = self.korrekturen()
        dazu('fixes', 'Fixes for water and fog', 'ok' if fixes in ('eigene', 'gebaut') else 'optional', self.kaputte_korrekturen() if fixes == 'kaputt' else {
            'eigene': 'Your own file is used.', 'gebaut': 'There, from the original WinMac %s.' % korrekturen.MARKE, 'alt': 'Setup makes them again for this version.',
            'fehlt': 'Setup can get them from one file (%s) the author of the original publishes. Without them the game runs as before.' % groesse(korrekturen.BYTE)}[fixes])
        notiz = self.notizen()
        dazu('notes', 'Title notes for Series X', 'ok' if notiz in ('eigene', 'gebaut') else 'optional', {
            'eigene': 'Your own are used.', 'gebaut': 'There, from the original WinMac %s.' % notizen.MARKE, 'alt': 'Setup makes them again for this version.',
            'fehlt': 'Setup can get them from nine files (%s) the author of the original publishes. Without them the game uses its own upscaler with Series X, not FSR 4 or MetalFX, every frame takes 1 to 2 ms longer, there are no first person and no other button symbols, in a car W is gas only after G, and the triggers of a DualSense stay as they are.' % (
                groesse(sum(b for _, b, _ in notizen.quellen())))}[notiz])
        da = [name for feld, (_, name) in PRIVAT.items() if feld in self.privat and (feld != 'ersatz' or strahlen in ('eigene', 'halb'))]
        da += ['fixes for water and fog']*(fixes in ('eigene', 'kaputt'))
        da += ['hand-written shaders']*bool(self.eigene_shader)+['files of the original']*(self.heim/'nur-lokal/original').is_dir()
        dazu('private', 'Private folder (optional)', 'ok' if da else 'optional', 'Private folder found: %s.' % ', '.join(da) if da else
             'You have none, like most people. What it is and what goes without it: tools/einrichten/README.md.')
        fsr, self.fsr4_geht = self.eigenes('fsr4'), o['fsr4']['geht'] != 'nein'
        ok = self.fsr4_geht and self.fsr4_ok(fsr)
        dort = None if ok or not self.fsr4_geht else self.fsr4_dort()
        satz = ('Your runtime folder is there.' if ok else 'Setup copies the runtime from the WinMac on this Mac (%s).' % kurz(dort) if dort else
                'The runtime in %s cannot be used: it is not complete, or a version HybridMac does not know.' % kurz(fsr) if fsr else
                'Not there. ./Start.command amd gets it from AMD and the author of the Metal port and asks first. Or name a folder that has it: '
                './Start.command fsr4 FOLDER. Without it MetalFX or the game itself scales the picture.')
        mit, bereit = redstone.moeglich(), redstone.bereit(self.redstone)
        if mit:
            satz = 'FSR 4: %s Redstone: %s' % (satz[0].lower()+satz[1:] if satz.startswith(('Your', 'Not')) else satz, 'ready.' if bereit else
                                              'Setup makes it again for this version.' if redstone.pruefen(self.redstone) == 'alt' else
                                              'not there. ./Start.command amd gets it from AMD (%s) and asks first. Without it MetalFX makes the pictures in between.' % groesse(redstone.DLL.byte))
        dazu('fsr4', 'FSR 4 and Redstone (optional)' if mit else 'FSR 4 (optional)', 'blocked' if not self.fsr4_geht else 'ok' if ok and (bereit or not mit) else 'optional',
             satz if self.fsr4_geht else o['fsr4']['grund'], **(dict(redstone='ready' if bereit else 'missing') if mit else {}))
        return dict(v=1, geraet=g, optionen=d['optionen'], teile=aus)

    def wine_satz(self, aus):
        """Woher das Wine kommt. Wer noch das aus CrossOver hat, erfaehrt auch, wie er davon loskommt"""
        if aus == 'own':
            return "Setup builds it from Wine's own source code (%s)." % wine_bau.QUELLTEXT['version']
        v = (self.crossover_stand() or ('',))[0]                      # die Fassung, aus der es kommt, nicht die der App von heute
        neu = '' if v in ('', CROSSOVER_GEPRUEFT) else ', which we have not tested (we used %s)' % CROSSOVER_GEPRUEFT
        return "Taken from your CrossOver Preview%s%s. With --wine own Setup builds it from Wine's own source code instead." % (' '+v if v else '', neu)


def brew_mb(pakete):
    return sum(dict(BREW, **BREW_EIGEN)[n] for n in pakete)


def toolkit_version(o):
    return lauf('/usr/bin/plutil', '-extract', 'CFBundleShortVersionString', 'raw', o/GPTK_TEILE[0]).stdout.strip()


def schoen(version):
    """So steht sie auf Apples Seite: 4.0 beta 4 statt 4.0b4"""
    return re.sub(r'(?<=\d)b(?=\d+$)', ' beta ', version) or 'of an unknown version'


def mb(n):
    return '%.1f GB' % (n/1000) if n >= 1000 else '%d MB' % round(n) if n >= 1 else groesse(n*1e6)


def lies_plist(p):
    import plistlib
    try:
        return plistlib.loads(Path(p).read_bytes())
    except Exception:
        return {}


# ---- Fassungen: jede in ihrem eigenen Ordner ----------------------------------------------------------------------------
def eigene_teile(bruecke):
    """Was tools/bauen.sh neben der Bruecke ueber die eigenen Programme notiert hat: 'built in', 'do not fit' oder '' (es gab keine)"""
    try:
        return (bruecke/'own-parts.txt').read_text().split('\n')[0]
    except OSError:
        return ''


def fassung_ganz(o):
    return (o/'fassung.json').is_file() and (o/'winmac.exe').is_file()


def wine_herkunft(f):
    """'own', 'crossover' oder None (kein Hybrid). Fassungen von vor dem 24.12.2026 abends nennen es nicht: Damals gab es nur CrossOvers."""
    return (f.get('wine_aus') or 'crossover') if f.get('hybrid') else None


def fassungen(m):
    an, aus = m.pfade.get('fassung'), []
    for o in (m.heim/'fassungen').glob('*'):
        if o.is_dir() and not o.name.endswith('.wird'):
            f = lies_json(o/'fassung.json', {}) or {}
            aus.append(dict(id=o.name, an=o.name == an, ganz=fassung_ganz(o), gebaut=f.get('gebaut') or '', hybrid=bool(f.get('hybrid')),
                            klassisch=bool(f.get('klassisch')), fsr4=bool(f.get('fsr4')), shader_schluessel=f.get('shader_schluessel'),
                            wine_aus=wine_herkunft(f)))
    return sorted(aus, key=lambda x: x['gebaut'], reverse=True)


def fassung_satz(f):
    return ', '.join(['Hybrid (%s)' % WINE_AUS[f['wine_aus'] or 'own']]*f['hybrid']+['Classic']*f['klassisch'])      # ohne Hybrid nennt sie kein Wine


def vorfahren():
    """Prozessnummern der Programme, die uns gestartet haben"""
    aus, p = set(), os.getppid()
    while p > 1 and p not in aus:
        aus.add(p)
        t = lauf('/bin/ps', '-o', 'ppid=', '-p', p).stdout.strip()
        p = int(t) if t.isdigit() else 0
    return aus


def hat_offen(pid, datei):
    """Hat genau dieser Prozess die Datei offen? Fragt nur ihn: Ein Blick auf alle Prozesse (lsof) bleibt an einem laufenden Spiel haengen."""
    s, fds, info = os.stat(datei), ctypes.create_string_buffer(1 << 16), ctypes.create_string_buffer(1200)
    for i in range(0, max(0, wine_bau.LIB.proc_pidinfo(pid, 1, ctypes.c_uint64(0), fds, len(fds))), 8):        # PROC_PIDLISTFDS
        fd, art = struct.unpack_from('<iI', fds, i)
        if art == 1 and wine_bau.LIB.proc_pidfdinfo(pid, fd, 2, info, len(info)) == len(info):                   # eine Datei: PROC_PIDFDVNODEPATHINFO
            if struct.unpack_from('<I', info, 24)[0] == s.st_dev & 0xffffffff and struct.unpack_from('<Q', info, 32)[0] == s.st_ino:
                return True
    return False


def klon(a, b):
    """Eine Kopie, die auf derselben Platte keinen Platz kostet. False = ging nicht"""
    return wine_bau.LIB.clonefile(os.fsencode(a), os.fsencode(b), 0) == 0


def fenster_wache(fenster):
    """Ist die App weg, ohne uns zu beenden (abgestuerzt, sofort beendet), hoeren wir auf wie beim Knopf Stop, statt ohne sie weiterzubauen."""
    while os.getppid() == fenster:
        time.sleep(0.5)
    signal.pthread_kill(threading.main_thread().ident, signal.SIGINT)


@contextlib.contextmanager
def allein(m, geduld=0):
    """Nie zwei Einrichtungen zugleich und nie neben Spiel oder Shader-Werkstatt. Haelt das Update, das uns gerufen hat, die Sperre
    des Starters selbst, ist das in Ordnung. `geduld`: so viele Sekunden darf eine Einrichtung davor noch zu Ende gehen"""
    m.heim.mkdir(parents=True, exist_ok=True)
    speicher = Path(m.pfade.get('speicher') or m.heim/'speicher').expanduser()
    with contextlib.ExitStack() as stapel:
        for p, grund in [(m.heim/'einrichten.sperre', 'Setup is already running.'), (m.heim/'starter.lock', 'The game is running. Please quit it first.')]+[
                (q, 'The shaders are being prepared. Please stop that first.') for q in speicher.glob('*/werkstatt/sperre')]:
            d, ende = stapel.enter_context(open(p, 'a+')), time.monotonic()+(geduld if p.name == 'einrichten.sperre' else 0)
            while True:
                try:
                    fcntl.flock(d, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError as e:
                    if not any(hat_offen(x, p) for x in vorfahren()):
                        if time.monotonic() < ende:
                            time.sleep(0.3)
                            continue
                        raise Abbruch(grund) from e
                break
        yield


# ---- Die Schritte -------------------------------------------------------------------------------------------------------
class Setup:
    def __init__(self, reden, wahl=None):
        self.r, self.wahl, self.m = reden, wahl or {}, Mac(wahl)
        self.heim = self.m.heim
        self.ziel = Path(os.environ.get('CARGO_TARGET_DIR') or wine_bau.bauordner()/'target')
        self.hingesehen, self.kein_toolkit, self.verschlossen = False, {}, set()      # kein_toolkit: {Datei: (ihr Stand, warum nicht)}
        self.fsr4_hier = self.fsr4_neu = False                        # FSR 4 liegt jetzt in nur-lokal; es kam in diesem Lauf dorthin

    def schritt(self, name, titel, tun):
        """Fuehrt einen Schritt aus und merkt sich, wie lange er auf diesem Mac dauert."""
        p = self.heim/'einrichten.json'
        alt = ((lies_json(p, {}) or {}).get('dauer_s') or {}).get(name)
        self.r.sag('step', titel+(' (last time: %s)' % dauer(alt) if alt else ''), schritt=name, teil=ZEILE.get(name, 'version'))
        t = time.monotonic()
        try:
            x = tun()
        except (wine_bau.Kaputt, lader.Fehler, redstone.Fehler) as e:
            raise Abbruch(str(e)) from e
        sek = time.monotonic()-t
        d = lies_json(p, {}) or {}
        d.setdefault('dauer_s', {})[name] = round(sek, 1)
        schreib_json(p, d)
        self.r.sag('note', 'done in %s' % dauer(sek), schritt=name, sekunden=round(sek, 1))
        return x

    def rufe(self, cmd, env, was, grenze=None):
        """Laesst ein Bauprogramm laufen. Alles steht im Protokoll, die wichtigen Zeilen auch hier. Mit `grenze` endet es nach so vielen Sekunden."""
        log = self.heim/'protokolle'/('%s.log' % was)
        log.parent.mkdir(parents=True, exist_ok=True)
        with open(log, 'wb') as h:
            try:
                p = sp.Popen([str(c) for c in cmd], env=env, cwd=REPO, stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.STDOUT, start_new_session=True)
            except OSError as e:
                raise Abbruch('%s could not be started: %s' % (Path(str(cmd[0])).name, e)) from e
            uhr = threading.Timer(grenze or 0, os.killpg, (p.pid, signal.SIGKILL))
            if grenze:
                uhr.start()
            try:
                for z in p.stdout:
                    h.write(z)
                    t = z.decode('utf-8', 'replace').rstrip()
                    if t.startswith(('==>', 'building ', 'configuring ', 'downloading ', 'applying ')) and not t.startswith('==> /'):      # nur der Ort des Ergebnisses
                        self.r.sag('note', t.replace('==> ', ''))
                r = p.wait()
            except KeyboardInterrupt:
                with contextlib.suppress(OSError):
                    os.killpg(p.pid, signal.SIGTERM)
                p.wait()
                raise
            finally:
                uhr.cancel()
                p.stdout.close()
        if r:
            ende = [z.strip()[:200] for z in log.read_text(encoding='utf-8', errors='replace').splitlines() if z.strip()][-4:]
            raise Abbruch('Step "%s" failed (%s): %s  The whole output is in %s' % (
                was, 'not finished after %g s' % grenze if grenze and r == -signal.SIGKILL else 'code %d' % r, ' | '.join(ende), log), log)

    def umgebung(self, **mehr):
        e = dict(SYSENV, HOME=str(Path.home()), LC_ALL='en_US.UTF-8', PATH='/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin', CARGO_TARGET_DIR=str(self.ziel))
        e.update({n: os.environ[n] for n in ('RUSTUP_HOME', 'CARGO_HOME', 'HOMEBREW_PREFIX', 'TMPDIR', 'USER', 'LOGNAME', 'WINMAC_JOBS') if os.environ.get(n)})
        t, _ = self.m.toolkit()
        if t:
            e['WINMAC_D3DMETAL'] = str(t/'external/D3DMetal.framework')
        if self.fsr4():
            e.update(WINMAC_FSR4_ROOT=str(self.fsr4()), WINMAC_BUILD_FSR4='1')
        if self.m.eigene_shader:
            e['WINMAC_BRIDGE_PATCH'] = str(self.m.eigene_shader)
        e.update({k: str(v) for k, v in mehr.items()})
        return e

    def fsr4(self):
        """Der Ordner fuer FSR 4, wenn er vollstaendig ist und dieser Mac es kann"""
        p = self.m.eigenes('fsr4')
        return Path(p).expanduser().resolve() if self.m.fsr4_geht and self.m.fsr4_ok(p) else None

    # -- FSR 4: die Laufzeit, die ein WinMac auf diesem Mac schon hat, oder ein Ordner, den der Mensch nennt --
    def fsr4_nehmen(self, o):
        """Eine eigene Kopie nach nur-lokal/fsr4, aber erst, wenn sie auf dieser Grafikkarte richtig gerechnet hat"""
        ziel = self.heim/'nur-lokal/fsr4'
        wird = ziel.with_name('fsr4.wird')

        def tun():
            shutil.rmtree(wird, ignore_errors=True)
            laufzeit.kopieren(o, wird, klon)
            self.fsr4_proben(wird)
            laufzeit.einstellen(wird, ziel)
        try:
            self.schritt('fsr4', 'Testing FSR 4 on this graphics chip', tun)
            self.weglegen(ziel)
            os.rename(wird, ziel)
        finally:
            shutil.rmtree(wird, ignore_errors=True)
        self.m.privat, self.fsr4_neu = nur_lokal(self.heim/'nur-lokal'), True

    def fsr4_proben(self, o):
        """Geht es nicht, sagt eine Zeile der Probe, bei welchem Bild und warum, auch wenn Metal sie mittendrin beendet (Code 134). Was der Adapter oder Metal selbst dazu schrieb, steht davor"""
        try:
            self.rufe(['/bin/sh', FSR4_PROBE], self.umgebung(WINMAC_FSR4_ROOT=o, WINMAC_FSR4='1', WINMAC_BRIDGE_ARCH='arm64'), 'fsr4-test', FSR4_PROBE_S)
        except Abbruch as e:
            z = [x.strip() for x in e.protokoll.read_text(encoding='utf-8', errors='replace').splitlines() if x.strip()] if e.protokoll else []
            n = next((i for i, x in enumerate(z) if x.startswith(FSR4_NEIN)), None)
            if n is None:                                             # so weit kam sie gar nicht
                raise
            ab = next((i for i in reversed(range(n)) if 'failed assertion' in z[i]), max(n-1, 0))      # Metal schreibt mehrere Zeilen, der Adapter eine
            davor = ' '.join(z[ab:n]).strip(') ') and ' (%s)' % ' '.join(z[ab:n])[:300]      # nur eine Klammer: das Ende einer Aufrufliste
            raise Abbruch('It does not compute as expected on this graphics chip: %s%s. The whole output is in %s' % (z[n][len(FSR4_NEIN):], davor, e.protokoll), e.protokoll) from e

    def fsr4_messen(self, wird):
        """Nur auf Chips vor dem M5: Welche unserer Wege durch FSR 4 sind hier schneller? Gemessen wird mit genau dem Adapter dieser Fassung. Das Bild ist auf
        jedem Weg dasselbe, darum haelt nichts, was hier schiefgeht, den Bau auf: Ohne Ergebnis rechnet FSR 4 wie bisher."""
        simd = os.environ.get('WINMAC_FSR4_BACKEND') == 'simd'        # so laesst sich das auch auf einem M5 pruefen
        try:
            if not self.fsr4() or not (simd or (self.m.geraet()['geraet'].get('familie') or 1010) < 1010):
                return
        except Abbruch:                                               # der Chip laesst sich gerade nicht erfragen. Programm und Bruecke sind hier schon fertig gebaut
            return

        def tun():
            try:
                self.rufe(['/bin/sh', FSR4_MESSEN, wird/FSR4_WEGE], self.umgebung(WINMAC_BRIDGE_ARCH='arm64', **(dict(WINMAC_FSR4_BACKEND='simd') if simd else {})), 'fsr4-ways', FSR4_PROBE_S)
            except (Abbruch, OSError):                                # warum, steht in protokolle/fsr4-ways.log
                (wird/FSR4_WEGE).unlink(missing_ok=True)
        self.schritt('fsr4-ways', 'Measuring FSR 4 on this graphics chip', tun)

    def fsr4_suchen(self, nochmal):
        """Von selbst, in jedem Lauf und jedem Update. Klappt es nicht, wird alles ohne FSR 4 fertig, und erst ein neuer Setup-Lauf versucht es wieder."""
        if self.m.pfade.get('fsr4') and not self.m.fsr4_ort() and self.m.fsr4_geht and self.m.fsr4_ok(self.m.privat.get('fsr4')):
            self.fsr4_nur_hier()                                      # den Ordner gibt es nicht mehr, eine Kopie hier schon
        da, nein = self.m.eigenes('fsr4'), [] if nochmal else (lies_json(self.heim/'einrichten.json', {}) or {}).get('fsr4_nein') or []
        o = self.m.fsr4_dort(nein) if self.m.fsr4_geht else None
        if da and not o and self.m.fsr4_geht and not self.m.fsr4_ok(da):
            self.r.sag('note', 'The FSR 4 runtime in %s cannot be used, so this goes on without FSR 4: it is not complete, or a version HybridMac does not know.' % kurz(da), id='fsr4')
        if not o:
            return
        try:
            if not laufzeit.kennt(o):
                raise Abbruch(laufzeit.NUR_M5 if laufzeit.nur_ab_m5(o) else 'Some of its files were changed.')
            if not laufzeit.enthalten(o, self.heim/'nur-lokal/fsr4'):
                self.fsr4_nehmen(o)
                self.r.sag('note', 'FSR 4 was copied from the WinMac on this Mac (%s). Nothing was changed there.' % kurz(o), id='fsr4')
            self.fsr4_nur_hier()
        except BrokenPipeError:                                       # Fenster oder update.py ist weg, niemand hoert mehr zu: Das sagt nichts ueber FSR 4
            raise
        except (Abbruch, eigenes.Fehler, OSError, ValueError) as e:
            self.r.sag('note', ('Setup could not make its own copy of the FSR 4 runtime in the WinMac on this Mac (%s). It is used where it is, so keep that folder. %s' if self.fsr4() else
                                'The FSR 4 runtime of the WinMac on this Mac (%s) does not work here, so this goes on without FSR 4. %s') % (kurz(o), e), id='fsr4')
            self.merke(fsr4_nein=[*nein, laufzeit.fassung(o)])

    def fsr4_nur_hier(self):
        """Ab jetzt zaehlt die Kopie hier und kein Ort mehr, den --fsr4 einmal nannte. Das kommt sofort in pfade.json: Ein Update baut in einem Lauf und
        schaltet in einem anderen um."""
        d = lies_json(self.heim/'pfade.json', {}) or {}
        if d.pop('fsr4', None):
            schreib_json(self.heim/'pfade.json', d)
        for x in (self.wahl, self.m.pfade):
            x.pop('fsr4', None)

    def fsr4_einbauen(self, ort):
        """Der Knopf neben FSR 4: die Laufzeit aus `ort` nehmen, sonst die, die schon da und ganz ist, sonst die eines WinMac. Dann gleich einbauen.
        Rueckgabe: (ein Satz, muss Setup noch laufen?)"""
        grund = next(x['grund'] for x in self.m.liste()['optionen'] if x['id'] == 'fsr4')      # liste() sagt auch, was dieser Chip kann
        if not self.m.fsr4_geht:
            raise Abbruch('FSR 4 does not run on this Mac. %s' % grund)
        hier = self.heim/'nur-lokal/fsr4'
        if ort or not self.fsr4() or not laufzeit.ganz(self.fsr4()):
            da = laufzeit.aus(ort) if ort else laufzeit.hier()
            if not da:
                raise DuBistDran('There is no WinMac with FSR 4 on this Mac. ./Start.command amd gets it from its makers. Or name the folder of the runtime: ./Start.command fsr4 FOLDER')
            o = laufzeit.beste(da, kurz(ort or ''))
            if o.resolve() != hier.resolve() and not laufzeit.enthalten(o, hier):
                try:
                    self.fsr4_nehmen(o)
                except Abbruch as e:
                    raise Abbruch('FSR 4 was not built in, everything else stays as it was. %s' % e, e.protokoll) from e
            self.m.pfade.pop('fsr4', None)                            # ein Ort, den --fsr4 einmal nannte, gilt nicht mehr
            self.fsr4_hier = True
        if not fassung_ganz(self.heim/'fassungen'/str(self.m.pfade.get('fassung'))):
            return 'The FSR 4 runtime is ready. Next: run Setup. It builds it in.', True
        return 'FSR 4 is built in. It counts from the next start on.'+self.fsr4_dazu(), False

    def fsr4_dazu(self):
        """Den Adapter in die Bruecke bauen und umschalten. Rueckgabe: was dazu noch zu sagen ist"""
        vorher, k = self.m.pfade.get('fassung'), self.bauen()
        neu = self.umschalten(k)
        return '%s%s%s' % ('' if k == vorher else ' Version %s is in use now.' % k, ' The shaders have to be prepared again.' if neu else '',
                           '' if self.m.notizen() != 'fehlt' else ' With Series X the game also needs title notes for it: run Setup again, it can get them. With Series S it does not.')

    # -- FSR 4 und AMD Redstone von ihren Urhebern: ein Befehl, ein Knopf --
    @property
    def geladen(self):
        """Was "amd" gerade laedt. Bleibt nach einem Abbruch liegen, damit es dort weitergeht, und ist nach dem letzten Schritt wieder weg"""
        return self.heim/'geladen'

    @property
    def spirv_cross(self):
        return self.heim/'werkzeug/spirv-cross'

    def amd_posten(self, was):
        """Die Zeilen der Frage: was, woher, wie viel, wie in posten()"""
        zeile = lambda kennung, kurz, was, woher, x: dict(id=kennung, kurz=kurz, was=was, woher=woher, mb=max(0.1, round(stuecke.ladbar(x)/1e6, 1)), dateien=[
            dict(datei=s.name, adresse=s.adresse, byte=stuecke.laenge(s)) for s in x])
        return [zeile('amd-fsr4', 'FSR 4', "FSR 4: AMD's model and its Metal port", 'AMD and the author of the port on GitHub', fsr4_netz.alle())]*('fsr4' in was)+[
            x for x in (zeile('amd-redstone', 'AMD Redstone', "Redstone: the frame generation file of AMD's FidelityFX SDK", 'AMD on GitHub', [redstone.DLL, redstone.LIZENZ]),
                        *[zeile('spirv-cross', 'SPIRV-Cross', 'Source code of SPIRV-Cross, only if this Mac has none that fits', 'Khronos on GitHub', redstone.khronos())]*(not self.spirv_cross.is_file())) if 'redstone' in was]

    def amd_fragen(self, was, neu=False):
        """EINE Frage: was es ist, woher es kommt, wie gross es ist, unter welcher Lizenz es steht. True = ja"""
        liste, g = self.amd_posten(was), self.m.geraet()['geraet']
        gross = {x['id']: mb(x['mb']) for x in liste}
        zeilen = ['The files are loaded again. The ones you have stay until the new ones have passed their test on this graphics chip.']*neu
        if 'fsr4' in was:
            zeilen.append("FSR 4 makes a sharp large picture out of a small one. AMD's model comes from AMD, the Metal port from its author, both on GitHub, %s." % ('under 1 MB' if liste[0]['mb'] < 1 else gross['amd-fsr4']))
        if 'redstone' in was:
            zeilen.append('Redstone makes pictures in between with a neural network. It comes in one file from AMD on GitHub, %s. Setup converts what it needs for Metal on this Mac and deletes the file.%s' % (
                gross['amd-redstone'], " If the converter SPIRV-Cross is missing, its source comes from Khronos on GitHub, %s." % gross['spirv-cross'] if 'spirv-cross' in gross else ''))
        zeilen.append('HybridMac contains none of this. Licences: MIT for these files of AMD%s%s.%s' % (' and for the port'*('fsr4' in was), ', Apache 2.0 for SPIRV-Cross'*('spirv-cross' in gross), (
            " Some steps of the port were made from AMD's Windows driver, which has no open licence.")*('fsr4' in was)))
        if 'redstone' in was and (g.get('familie') or 1010) < 1010:
            zeilen.append('Your chip is older than the M5. Redstone takes much longer there for each picture in between.')
        name = und(['FSR 4']*('fsr4' in was)+['AMD Redstone']*('redstone' in was))
        return self.r.gefragt('amd', '\n\n'.join(zeilen), title='Reinstall %s?' % name if neu else 'Get %s?' % name, yes='Download', no='Not now', posten=liste)

    def amd_holen(self, neu=False):
        """Der Knopf "Get FSR 4 and Redstone": holt, was fehlt, prueft es auf der Karte und baut es ein. Geht eines nicht, wird das andere trotzdem fertig.
        `neu`, der Knopf "Reinstall FSR 4 and Redstone": holt beides, auch wenn es da ist, und nur von den Urhebern. Rueckgabe: (ein Satz, muss Setup noch laufen?)"""
        grund = next(x['grund'] for x in self.m.liste()['optionen'] if x['id'] == 'fsr4')      # liste() sagt auch, was dieser Chip kann
        if not self.m.fsr4_geht:
            raise Abbruch('FSR 4 and Redstone do not run on this Mac. %s' % grund)
        fehlt, fehler, netz = ['fsr4']+['redstone']*redstone.moeglich() if neu else self.m.amd_fehlt(), [], []
        if not fehlt:
            return 'FSR 4%s there already. Nothing was downloaded.' % (' and Redstone are' if redstone.moeglich() else ' is'), False
        dort = self.m.fsr4_dort() if 'fsr4' in fehlt and not neu else None
        dort = dort if dort and laufzeit.kennt(dort) else None        # ein WinMac auf diesem Mac hat FSR 4: eine Kopie statt eines Downloads
        hier = 'redstone' in fehlt and not neu and redstone.pruefen(self.m.redstone) in ('gut', 'alt')      # AMDs Teile liegen schon da, nur das Gemachte passt nicht
        laden = ['fsr4']*('fsr4' in fehlt and not dort)+['redstone']*('redstone' in fehlt and not hier)
        if laden:
            if self.m.frei_gb() < AMD_PLATZ_GB:
                raise Abbruch('%.1f GB free. This needs about %.1f GB for a moment. Nothing was downloaded.' % (self.m.frei_gb(), AMD_PLATZ_GB))
            if not self.amd_fragen(laden, neu):
                return 'Nothing was downloaded. The game runs as before.', False

        def versuche(name, tun, mit_netz):
            if mit_netz and netz:                                     # GitHub antwortete schon beim ersten nicht
                return False
            try:
                tun()
                return True
            except BrokenPipeError:                                   # Fenster ist weg, niemand hoert mehr zu
                raise
            except stuecke.Netz as e:
                netz.append('GitHub could not be reached. %s' % e)
            except (Abbruch, stuecke.Fehler, redstone.Fehler, eigenes.Fehler, OSError, ValueError) as e:
                fehler.append('%s: %s' % (name, als_satz(e).rstrip('.')+'.'))
                self.r.sag('note', fehler[-1], id='amd')
            return False
        fsr = 'fsr4' in fehlt and versuche('FSR 4', lambda: self.fsr4_holen(dort), not dort)
        rot = 'redstone' in fehlt and versuche('AMD Redstone', lambda: self.redstone_holen(hier), not hier)
        if rot:
            self.neural_erneuern()
        if not netz and not fehler:
            stuecke.weg(self.geladen)
        ganz = fassung_ganz(self.heim/'fassungen'/str(self.m.pfade.get('fassung')))
        satz = self.fsr4_dazu() if fsr and ganz else ''
        gut = und(['FSR 4']*bool(fsr)+['AMD Redstone']*bool(rot))
        fertig = '%s %s ready.' % (gut, 'are' if fsr and rot else 'is') if gut else ''
        if netz or fehler:
            ohne = len(self.m.amd_fehlt())                            # 0: Beim "Reinstall" bleibt, was vorher da war
            raise Abbruch(' '.join(filter(None, [fertig, *fehler, *netz, 'Nothing half finished is used.', 'Try again: it goes on where it stopped.' if netz else
                                                 'The game runs without %s.' % ('it' if ohne == 1 else 'them') if ohne else 'What was there before stays in use.'])))
        return fertig+(' Next: run Setup.' if not ganz else ' It counts from the next start on.' if not (fsr and rot) else ' They count from the next start on.')+satz, not ganz

    def amd_laden(self, name, titel, was):
        """Ein Schritt nur zum Laden. Was schon da ist, kommt nicht noch einmal. Ein Netzfehler bleibt einer (versuche)."""
        fehler, was = [], [s for s in was if not stuecke.da(self.geladen, s)]
        if not was:
            return

        def tun():
            try:
                stuecke.holen(was, self.geladen, lambda text: self.r.sag('note', text))
            except stuecke.Fehler as e:
                fehler.append(e)
        self.schritt(name, '%s (%s)' % (titel, mb(max(0.1, stuecke.ladbar(was)/1e6))), tun)
        if fehler:
            raise fehler[0]

    def fsr4_holen(self, dort):
        """Die Laufzeit aus dem WinMac `dort`, sonst von ihren Urhebern. Danach derselbe Weg: Kopie, Probe auf der Karte, umbenennen"""
        if not dort:
            self.amd_laden('fsr4-load', "Loading FSR 4 from AMD and the port's author", fsr4_netz.alle())
            dort = fsr4_netz.stellen(self.geladen, self.geladen/'fsr4', lambda text: self.r.sag('note', text))
            if not laufzeit.kennt(dort) or not laufzeit.ganz(dort):
                raise Abbruch('The loaded files do not fit together. They are not used.')
        self.fsr4_nehmen(dort)
        self.fsr4_nur_hier()                                          # ein Ort, den --fsr4 einmal nannte, gilt nicht mehr
        self.fsr4_hier = True

    def redstone_holen(self, hier):
        """Aus AMDs Datei, oder ohne Netz aus dem, was davon schon hier liegt"""
        if not hier:
            self.amd_laden('redstone-load', 'Loading AMD Redstone from AMD', [redstone.DLL, redstone.LIZENZ])
        quelle = self.m.redstone if hier else stuecke.ort(self.geladen, redstone.DLL)
        try:
            self.redstone_machen(quelle)
        except redstone.AndererUebersetzer:
            self.amd_laden('spirv-load', 'Loading the source of SPIRV-Cross from Khronos', redstone.khronos())
            self.schritt('spirv-cross', 'Building SPIRV-Cross', lambda: redstone.uebersetzer_bauen(self.geladen, self.spirv_cross, self.heim/'protokolle/spirv-cross.log'))
            self.redstone_machen(quelle)

    def redstone_machen(self, quelle):
        """Umwandeln, auf der Karte proben, dann erst bekommt der Ordner seinen Namen"""
        ziel, fremd = self.m.redstone, []
        wird = ziel.with_name(ziel.name+'.wird')

        def umwandeln():
            try:
                redstone.umwandeln(quelle, wird, self.spirv_cross)
                redstone.lizenz(self.geladen, ziel, wird)
            except redstone.AndererUebersetzer as e:
                fremd.append(e)
        try:
            wird.parent.mkdir(parents=True, exist_ok=True)
            self.schritt('redstone', 'Converting AMD Redstone for this Mac', umwandeln)
            if fremd:
                raise fremd[0]
            self.schritt('redstone-test', 'Testing AMD Redstone on this graphics chip', lambda: self.redstone_proben(wird))
            if redstone.pruefen(wird) != 'gut':
                raise Abbruch('The converted files are not complete. They are not used.')
            if os.path.lexists(ziel) and not (ziel/redstone.MARKE).is_file() and not (ziel/'amd/model.bin').is_file():
                self.weglegen(ziel)                                   # etwas anderes, das nur so heisst
            redstone.tauschen(wird, ziel)
        finally:
            shutil.rmtree(wird, ignore_errors=True)

    def redstone_proben(self, o):
        log, g = self.heim/'protokolle/redstone-test.log', self.m.geraet()['geraet']

        def antwort():
            try:
                return redstone.antwort(log.read_text(encoding='utf-8', errors='replace'))
            except OSError:
                return {}
        log.unlink(missing_ok=True)
        try:
            self.rufe(['/bin/sh', redstone.PROBE, o, '--json'], self.umgebung(), 'redstone-test', REDSTONE_PROBE_S)
        except Abbruch as e:
            raise Abbruch('It does not compute as expected on this graphics chip: %s' % antwort()['why'], log) if antwort().get('why') else e from e
        d = antwort()
        if d.get('ok') is not True:
            raise Abbruch('The test of AMD Redstone gave no result. See %s' % log, log)
        redstone.eintragen(o, dict({n: d[n] for n in ('ok', 'way', 'ms', 'build_s') if n in d}, chip=g.get('chip'), macos=g.get('macos')))

    def redstone_erneuern(self):
        """Nach jedem Setup-Lauf und jedem Update: Passt der Ordner nicht zu dieser Fassung, wird er aus amd/ neu gemacht, ohne Frage und ohne Netz. Kam er von
        einem anderen Mac, wird er hier einmal geprobt. Klappt das nicht, laeuft alles weiter, nur ohne Redstone."""
        ziel = self.m.redstone
        try:
            redstone.aufraeumen(ziel)
            if not redstone.moeglich() or not (ziel/'amd/model.bin').is_file():
                return
            lage, probe, chip = redstone.pruefen(ziel), redstone.lesen(ziel).get('tested') or {}, self.m.geraet()['geraet'].get('chip')
            if lage == 'gut' and probe.get('chip') == chip:
                return
            if lage == 'gut':
                try:
                    self.schritt('redstone-test', 'Testing AMD Redstone on this graphics chip', lambda: self.redstone_proben(ziel))
                except Abbruch as e:
                    redstone.eintragen(ziel, dict(ok=False, chip=chip, why=str(e)[:300]))
                    raise
                return
            self.redstone_machen(ziel)
        except BrokenPipeError:
            raise
        except redstone.AndererUebersetzer:
            self.r.sag('note', 'AMD Redstone has to be made again for this version, and the right SPIRV-Cross for that is missing. Get it with "Get AMD Redstone" or ./Start.command amd. Until then MetalFX makes the pictures in between.', id='redstone')
        except (Abbruch, redstone.Fehler, OSError, ValueError) as e:
            self.r.sag('note', 'AMD Redstone is not ready, everything else is. %s Until then MetalFX makes the pictures in between.' % (als_satz(e).rstrip('.')+'.'), id='redstone')

    def neural_proben(self, groesse):
        """Schreiben, wo etwas fehlt oder nicht mehr passt, von macOS neu uebersetzen lassen und proben: alles in neural.sh, das auch von Hand geht. Was dabei
        herauskommt, steht danach im Ordner, auch ein Nein: Von selbst wird es erst wieder versucht, wenn sich etwas geaendert hat."""
        ziel, log, g = self.m.redstone, self.heim/'protokolle/neural-test.log', self.m.geraet()['geraet']
        log.unlink(missing_ok=True)

        def antwort():
            try:
                return redstone.antwort(log.read_text(encoding='utf-8', errors='replace'))
            except OSError:
                return {}

        def tun():
            grund = None
            try:
                self.rufe(['/bin/sh', redstone.NEURAL_PROBE, ziel, '--size', groesse, '--seconds', 5, '--again', '--json'], self.umgebung(), 'neural-test', NEURAL_PROBE_S)
            except Abbruch as e:
                grund = e
            d, o = antwort(), redstone.neural_ort(ziel, groesse)
            gut = not grund and d.get('ok') is True
            if (o/redstone.MARKE).is_file():
                redstone.eintragen(o, dict({n: d[n] for n in ('ms', 'paced', 'off', 'mb') if n in d}, ok=gut, chip=g.get('chip'), macos=g.get('macos'), build=g.get('build'), **({} if gut else {'why': str(d.get('why') or grund or 'no result')[:300]})))
            if not gut:
                raise Abbruch('AMD Redstone\'s networks do not run on the Neural Engine of this Mac: %s' % d['why'] if d.get('why') else str(grund or 'The test on the Neural Engine gave no result. See %s' % log), log)
        self.schritt('neural-test', 'Testing AMD Redstone on the Neural Engine, for pictures of %s' % groesse.replace('x', ' × '), tun)

    def neural_erneuern(self):
        """Wo jemand die Neural Engine will, wird sie nach einem Update von HybridMac oder macOS und auf einem anderen Mac noch einmal geprobt. Wer sie nicht will oder im Fenster wieder
        ausgeschaltet hat, merkt davon nichts: Wieder eingeschaltet, probt sie der Starter vor dem naechsten Start. Geht es nicht, laeuft alles weiter, nur auf der Grafikkarte."""
        ziel = self.m.redstone
        groessen = redstone.neural_groessen(ziel)
        gewaehlt = lies_json(self.heim/'auswahl.json', {})
        if not groessen or isinstance(gewaehlt, dict) and gewaehlt.get('redstone_neural') == 'off' or not redstone.NEURAL_PROBE.is_file() or not redstone.bereit(ziel):
            return
        g = self.m.geraet()['geraet']
        for x in groessen:
            try:
                if redstone.neural_stand(ziel, x, g) == 'offen':
                    self.neural_proben(x)
            except BrokenPipeError:
                raise
            except (Abbruch, redstone.Fehler, OSError, ValueError) as e:
                self.r.sag('note', '%s The graphics chip goes on computing them.' % (als_satz(e).rstrip('.')+'.'), id='neural')

    def neural_holen(self, was):
        """Der Befehl "neural": fuer eine Ausgabe dazu, oder "off", und alles davon ist wieder weg. Fragt nichts und laedt nichts."""
        ziel = self.m.redstone
        if was == 'off':
            shutil.rmtree(ziel/redstone.NEURAL_ORDNER, ignore_errors=True)
            return 'Nothing is kept for the Neural Engine any more. The graphics chip computes AMD Redstone.'
        if not re.fullmatch(r'\d{3,5}x\d{3,5}', was or ''):
            raise Abbruch('Which size do the pictures have? For example: neural 2560x1440. "neural off" removes it.')
        if not redstone.bereit(ziel):
            raise Abbruch('AMD Redstone has to be ready first: ./Start.command amd')
        if redstone.neural_stand(ziel, was, self.m.geraet()['geraet']) != 'gut':
            self.neural_proben(was)
        d = redstone.lesen(redstone.neural_ort(ziel, was))['tested']
        return "AMD Redstone's networks run on the Neural Engine of this Mac%s." % (', %.1f ms for a picture of %s, in time for up to %d real frames a second' % (
            d['paced'], was.replace('x', ' × '), redstone.neural_bis(d['paced'])) if d.get('paced') else '')

    # -- Vorbedingungen und Downloads (jeder mit Frage) --
    def geeignet(self):
        """Kann dieser Mac HybridMac ueberhaupt? Das kommt vor allem anderen: Bis hier ist nichts gefragt, geladen oder geaendert."""
        grund = geht_nicht(self.m.geraet())
        if grund:
            raise Abbruch(grund+' The version you have stays in use.'*fassung_ganz(self.heim/'fassungen'/str(self.m.pfade.get('fassung'))))

    def voraussetzungen(self):
        lage = {x['id']: x for x in self.m.liste()['teile']}
        self.r.sag('note', lage['mac']['text'])
        if lage['mac']['stand'] == 'blocked':
            raise Abbruch('This Mac has no Apple graphics chip that HybridMac can use.')
        if self.m.wine_aus() == 'crossover' and not self.m.crossover_stand():
            raise Abbruch('--wine crossover needs a CrossOver Preview with an ARM64 Wine. %s Leave the option out: Setup then builds Wine from its own source code.' % self.m.crossover()[1])
        if self.wahl.get('fsr4') and not self.m.fsr4_ok(self.wahl['fsr4']):
            laufzeit.beste([Path(self.wahl['fsr4'])], kurz(self.wahl['fsr4']))      # nennt den Grund
        dran = [lage[k] for k in ('xcode', 'rosetta', 'homebrew') if lage[k]['stand'] == 'you']
        for x in dran:
            self.r.sag('you', '%s. %s' % (x['name'], x['text']), id=x['id'])
        if dran:
            raise DuBistDran('Please do the step%s above, then run Setup again.' % ('s' if len(dran) > 1 else ''))
        if lage['disk']['stand'] != 'ok':
            raise Abbruch(lage['disk']['text'])

    def fragen(self, strahlen=None, klein={}):
        """EINE Frage fuer alles, was geladen wird: was, woher, wie viel. Danach muss niemand mehr daneben sitzen. `strahlen` und `klein` wie von
        strahlen_lage() und klein_lage(); Rueckgabe: dasselbe, aber 'laden' statt 'fragen'."""
        klein = {n: 'fragen' if strahlen == 'fragen' and x == 'laden' else x for n, x in klein.items()}      # stehen in derselben Frage
        eigen = self.m.wine_aus() == 'own' and not self.m.wine_da('hybrid')
        self.brew_noetig = lambda: self.m.brew_fehlt(eigen)
        self.brew_fehlt, self.rust_fehlt, self.online = self.brew_noetig(), self.m.rust(), {}
        if self.rust_fehlt == 'missing' or not self.kisten_da():
            self.online = {'WINMAC_ONLINE': 1}
        liste = posten(self.brew_fehlt, self.rust_fehlt, self.online, [x for x, da in self.original_offen() if da is None],
                       eigen and not self.quelltext_da(), eigen and not self.starter_da(), strahlen == 'fragen', [n for n, x in klein.items() if x in ('laden', 'fragen')])
        if all(x['id'] in ('raytracing', *KLEIN) for x in liste):     # nur noch das, was niemand braucht: Da haelt ein Nein nichts auf
            self.merke(platz=True)
            return self.strahlen_fragen(strahlen, klein) if 'fragen' in (strahlen, *klein.values()) else (strahlen, klein)
        text = 'Setup needs to download this, once:\n%s\nTogether about %s. Everything else is built on this Mac. Download it?' % (
            '\n'.join('- '+posten_satz(x) for x in liste), mb(sum(x['mb'] for x in liste)))
        if not self.r.gefragt('downloads', text, posten=liste):
            raise DuBistDran('Nothing was downloaded. Without a yes HybridMac cannot be built here; missing: %s. Run Setup again whenever you like.' % (
                ', '.join({'packages': 'the build tools', 'rust': 'Rust', 'crates': 'the Rust packages', 'original': 'files of the original WinMac',
                           'wine-source-arm': 'the source code of Wine for Hybrid', 'wine-loader': 'its start program', 'raytracing': 'the ray tracing programs', **{n: 'the '+x[1] for n, x in KLEIN.items()}}[x['id']] for x in liste)))
        self.merke(platz=True, **{n: 'yes' for n, x in (('raytracing', strahlen), *klein.items()) if x == 'fragen'})
        return 'laden' if strahlen == 'fragen' else strahlen, {n: 'laden' if x == 'fragen' else x for n, x in klein.items()}

    def merke(self, **was):
        p = self.heim/'einrichten.json'
        schreib_json(p, dict(lies_json(p, {}) or {}, **was))

    def quelltext_da(self):
        p = wine_bau.vorrat()/wine_bau.QUELLTEXT['datei']
        return p if summe(p) == wine_bau.QUELLTEXT['sha256'] else None

    def starter_da(self):
        return lader.finden(wine_bau.vorrat()/'wine.app', *sorted((self.heim/'wine-arm').glob('*/lib/wine/aarch64-unix/wine.app')))

    def wine_holen(self):
        """Laedt Quelltext und Startprogramm fuer das eigene Wine, nach der Frage. Der Quelltext geht nach einem Abbruch dort weiter, wo er war."""
        o, q = wine_bau.vorrat(), wine_bau.QUELLTEXT
        o.mkdir(parents=True, exist_ok=True)
        ziel = o/q['datei']
        teil = ziel.with_name(ziel.name+'.teil')
        if not self.quelltext_da():
            self.r.sag('note', 'loading %s (%s)' % (q['datei'], groesse(q['byte'])))
            for nochmal in (True, False):
                if teil.is_file() and teil.stat().st_size > q['byte']:
                    teil.unlink()
                if not teil.is_file() or teil.stat().st_size < q['byte']:
                    self.rufe(['/usr/bin/curl', '--fail', '--silent', '--show-error', '--location', '--proto', '=https', '--max-filesize', q['byte'], '--connect-timeout', '20',
                               '--speed-limit', '1000', '--speed-time', '60', '--retry', '3', '--continue-at', '-', '--output', teil, q['adresse']], SYSENV, 'wine-source')
                if summe(teil) == q['sha256']:
                    os.replace(teil, ziel)
                    break
                teil.unlink(missing_ok=True)                         # ein altes halbes Stueck passt nicht mehr: einmal ganz von vorn
                if not nochmal:
                    raise Abbruch('The loaded %s is not the expected file (wrong checksum). It is not used.' % q['datei'])
        if not self.starter_da():
            self.r.sag('note', 'loading the start program of %s (about %d MB)' % (lader.NAME, lader.LADEN_MB))
            lader.holen(o/'wine.app')

    def kisten_da(self, arch=ZIEL):
        return not lauf(rust_ordner()/'bin/cargo', 'metadata', '--locked', '--offline', '--format-version', '1', '--filter-platform', arch, cwd=REPO, timeout=300,
                        env=self.umgebung(PATH='%s:/usr/bin:/bin' % (rust_ordner()/'bin'))).returncode

    def haken(self):
        """In diesem Klon vor jedem Einchecken und Hochladen tools/sauber.py laufen lassen, damit nichts Privates hinausgeht. Nur hier, nie fuer
        den ganzen Mac, und nur wo noch keine Haken eingestellt sind. Eine Kopie ohne eigenes Git (ZIP) kann in einem anderen Git-Ordner des
        Menschen liegen: Der bleibt, wie er ist."""
        if not mit_git():
            return
        hier = lambda *worte: lauf('/usr/bin/git', '-C', REPO, *worte, env=dict(SYSENV, HOME=str(Path.home())))      # mit HOME: sieht auch, was fuer alle Klone gilt
        da, ort, oben = hier('config', '--get', 'core.hooksPath'), hier('rev-parse', '--git-common-dir'), hier('rev-parse', '--show-toplevel').stdout.rstrip('\n')
        if ort.returncode or da.stdout.strip() == HAKEN or not oben or not os.path.samefile(oben, REPO):
            return
        eigene = [p.name for p in (REPO/ort.stdout.strip()/'hooks').glob('*') if p.suffix != '.sample']
        if da.returncode == 1 and not eigene:
            if not hier('config', '--local', 'core.hooksPath', HAKEN).returncode:
                self.r.sag('note', 'From now on this copy of the repository checks every commit and every push, so that nothing private is uploaded by accident.')
        elif da.stdout.strip() or eigene:
            self.r.sag('note', 'Git runs hooks of your own in this copy, so they stay. Run tools/sauber.py yourself before you commit or push something.')

    def original_orte(self):
        """Wo Dateien des Originals auf diesem Mac schon liegen koennen: der private Ordner und das Original, das jemand daneben eingerichtet hat"""
        return [self.heim/'nur-lokal/original', *(Path(o)/'original' for o in (self.wahl.get('title'), self.m.pfade.get('titel')) if o), *sorted((self.heim/'original').glob('*'))]

    def original_offen(self):
        """[(Eintrag, Quelle)] fuer jede Datei des Originals, die im Baum noch fehlt. Quelle: der private Ordner, ein schon geladenes Original oder None"""
        offen, bekannt = [], (lies_json(self.heim/'einrichten.json', {}) or {}).get('original') or {}
        orte = self.original_orte()
        for x in lies_json(ORIGINAL, []):
            da = summe(REPO/x['path'])
            if da == (x.get('sha256_danach') or x['sha256']):
                continue
            if da and da not in (x['sha256'], bekannt.get(x['path'])):
                raise Abbruch('%s in this folder was changed by hand. Setup does not overwrite it; please move it somewhere else first.' % x['path'])
            offen.append((x, next((o/x['path'] for o in orte if summe(o/x['path']) == x['sha256']), None)))
        return offen

    def original_laden(self, pfad, byte, sha256, marke=None, was='original'):
        """Eine Datei des Originals in den privaten Ordner laden: Hier findet sie auch das naechste Update. Rueckgabe: wo sie jetzt liegt"""
        da = self.heim/'nur-lokal/original'/pfad
        neu = da.with_name(da.name+'.neu')
        da.parent.mkdir(parents=True, exist_ok=True)
        self.rufe(['/usr/bin/curl', '--fail', '--silent', '--show-error', '--location', '--proto', '=https', '--max-filesize', byte, '--max-time', '120',
                   '--output', neu, original_ort(marke)+pfad], SYSENV, was)
        if summe(neu) != sha256:
            neu.unlink(missing_ok=True)
            raise Abbruch('The loaded %s is not the expected file (wrong checksum). It is not used.' % da.name)
        self.weglegen(da)                                            # eine andere Fassung dieser Datei, sonst haetten wir sie genommen
        os.replace(neu, da)
        return da

    def original(self):
        """Die fehlenden Dateien des Originals in den Baum stellen, mit unseren Aenderungen. Jede wird vorher und nachher geprueft."""
        offen = self.original_offen()

        def holen():
            for x, da in offen:
                self.original_einsetzen(x, da or self.original_laden(x['path'], x['bytes'], x['sha256']))
        if offen:
            self.schritt('original', 'Adding %s from the original WinMac' % ', '.join(Path(x['path']).name for x, _ in offen), holen)

    def original_einsetzen(self, x, quelle):
        soll, d = x.get('sha256_danach') or x['sha256'], lies_json(self.heim/'einrichten.json', {}) or {}
        with tempfile.TemporaryDirectory(dir=self.heim, suffix='.wird') as t:
            neu, r = Path(t)/x['path'], None
            neu.parent.mkdir(parents=True)
            shutil.copyfile(quelle, neu)
            if x.get('patch'):
                r = lauf('/usr/bin/git', 'apply', '--unidiff-zero', HIER/x['patch'], cwd=t, env=dict(SYSENV, GIT_CEILING_DIRECTORIES=str(self.heim)))
            if summe(neu) != soll:
                raise Abbruch('Our change to %s does not fit. %s' % (x['path'], r.stderr.strip()[-200:] if r else ''))
            d.setdefault('original', {})[x['path']] = soll
            schreib_json(self.heim/'einrichten.json', d)
            (REPO/x['path']).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(neu, REPO/x['path'])

    def weglegen(self, p, dafuer=None):
        """Macht den Platz im privaten Ordner frei, ohne etwas zu loeschen, stellt `dafuer` hin und sagt, wo das Alte jetzt liegt"""
        neu = beiseite(p)
        if dafuer:
            os.replace(dafuer, p)
        if neu:
            self.r.sag('note', 'nothing was deleted: the old %s is now %s' % (kurz(p), neu.name))

    # -- Raytracing: die Ersatzprogramme des Originals. Ihr Quelltext steht nicht in diesem Repo, sein Autor veroeffentlicht ihn --
    def strahlen_quelle(self):
        """Der Ordner mit dem Quelltext, wenn er schon auf diesem Mac liegt und unveraendert ist"""
        return next((o/ersatz.PFAD for o in self.original_orte() if ersatz.echt(o/ersatz.PFAD)), None)

    def strahlen_lage(self, nochmal):
        """Was zu tun ist: None (nichts), ein Ordner (daraus bauen) oder 'fragen' (der Quelltext muesste geladen werden)"""
        lage = self.m.strahlen()
        if not self.m.strahlen_geht or lage in ('eigene', 'gebaut', 'halb'):
            if self.m.strahlen_geht and lage == 'halb':
                self.r.sag('note', self.m.halber_satz())
            return None
        q = self.strahlen_quelle()
        if q:
            return q
        nein = (lies_json(self.heim/'einrichten.json', {}) or {}).get('raytracing') == 'no'
        return None if nein and not nochmal else 'fragen'             # beim Update nicht noch einmal fragen

    def strahlen_fragen(self, strahlen, klein):
        """Fehlt nur noch, was niemand braucht, ist das eine eigene Frage: der Quelltext der Raytracing-Programme, die kleinen Dateien (KLEIN) oder
        beides zusammen. Ein Nein haelt sonst nichts auf. Rueckgabe wie fragen(). Auch hier geht die Liste mit: Wer beim ersten Start schon Ja gesagt hat
        und dessen Mac dann mitten im Bauen aus war, den fragt die App nicht noch einmal (Installer.swift, ask)."""
        rt, b = strahlen == 'fragen', lies_json(URSPRUNG)
        klein = {n: 'fragen' if rt and x == 'laden' else x for n, x in klein.items()}
        dabei = [KLEIN[n] for n, x in klein.items() if x == 'fragen']
        dateien = [q for modul, *_ in dabei for q in modul.quellen()]
        namen, marke = ', '.join(Path(p).name for p, _, _ in dateien), und(dict.fromkeys(modul.MARKE for modul, *_ in dabei))
        zahl, was = 'one small file' if len(dateien) == 1 else '%d small files' % len(dateien), und('its '+name for _, name, *_ in dabei)
        ohne = und(['ray tracing stays off']*rt+[x[2] for x in dabei])
        if rt:
            text = 'Download the source of the %d ray tracing programs of the original WinMac (%s)%s? This repository does not contain them; without them %s. Source: its author on GitHub (github.com), about %d MB. They are built on this Mac.' % (
                ersatz.PROGRAMME, b['tag'], ', and %s (%s, %s) with %s' % (zahl, namen, marke, was) if dabei else '', ohne, ersatz.LADEN_MB)
        else:
            text = 'Download %s (%s) of the original WinMac %s with %s? This repository does not contain them; without them %s. Source: its author on GitHub (github.com), %s.' % (
                zahl, namen, marke, was, ohne, groesse(sum(x for _, x, _ in dateien)))
        ja = self.r.gefragt('raytracing' if rt else next(n for n, x in klein.items() if x == 'fragen'), text, quelle=b['upstream'], ordner=ersatz.PFAD if rt else dateien[0][0], optional=True,
                            posten=posten((), '', False, [], False, False, rt, [n for n, x in klein.items() if x == 'fragen']))
        self.merke(**{n: 'yes' if ja else 'no' for n, x in (('raytracing', strahlen), *klein.items()) if x == 'fragen'})
        if not ja:
            self.r.sag('note', 'Ray tracing stays off for now. Run Setup again to get it later.' if rt else 'The game runs without them. Run Setup again to get them later.')
        dann = lambda x: ('laden' if ja else None) if x == 'fragen' else x
        return dann(strahlen), {n: dann(x) for n, x in klein.items()}

    # -- Kleine Dateien des Originals (KLEIN): Korrekturen fuer Wasser und Nebel, Angaben zum Spiel fuer Series X. Dieselbe Frage wie die Raytracing-Programme --
    def klein_da(self, n):
        """Wo die Dateien dafuer schon auf diesem Mac liegen, None fuer jede, die fehlt"""
        return [next((o/p for o in self.original_orte() if summe(o/p) == s), None) for p, _, s in KLEIN[n][0].quellen()]

    def klein_offen(self, n):
        """Die Dateien, die dafuer noch zu laden sind: Von einer frueheren Fassung liegen oft schon welche hier"""
        return [x for da, x in zip(self.klein_da(n), KLEIN[n][0].quellen()) if not da]

    def klein_lage(self, nochmal):
        """{Schluessel: was zu tun ist}: None (nichts), 'machen' (alles liegt hier), 'laden' oder 'fragen'. Beim Update fragt niemand noch einmal: Wer
        damals Nein gesagt hat, bekommt es nicht; wer Ja gesagt hat, dem holt es die Dateien und sagt, was es holt."""
        d, aus = lies_json(self.heim/'einrichten.json', {}) or {}, {}
        if self.m.korrekturen() == 'kaputt':
            self.r.sag('note', self.m.kaputte_korrekturen())
        for n, lage in (('fixes', self.m.korrekturen()), ('notes', self.m.notizen())):
            ja = d.get(n) or d.get('fixes') or d.get('raytracing')
            if lage not in ('alt', 'fehlt'):
                aus[n] = None
            elif all(self.klein_da(n)):
                aus[n] = 'machen'
            elif ja == 'no' and not nochmal:
                self.r.sag('note', 'The %s are left out, because you did not allow such a download before. Setup asks again.' % KLEIN[n][1])
                aus[n] = None
            else:
                aus[n] = 'laden' if ja == 'yes' else 'fragen'             # wer noch nie gefragt wurde (M1 und M2, eigener Satz Raytracing), wird es jetzt
        return aus

    def klein_machen(self, n, laden):
        """Die Dateien holen, wenn noetig, und daraus die Datei fuer unser Programm schreiben (korrekturen.py, notizen.py)"""
        modul, name, _, trost, alt = KLEIN[n]
        ziel, dateien, offen = self.heim/'nur-lokal'/modul.ORDNER/modul.DATEI, modul.quellen(), self.klein_offen(n)

        def tun():
            q = [da or self.original_laden(*x, modul.MARKE, n) for da, x in zip(self.klein_da(n), dateien)]
            if ziel.is_file() and summe(ziel) != (lies_json(ziel.with_name(GEBAUT), {}) or {}).get('sha256'):
                self.weglegen(ziel)                                  # hier hat jemand etwas geaendert
            modul.machen(*q, ziel)
            schreib_json(ziel.with_name(GEBAUT), dict(v=1, sha256=modul.ERGEBNIS))
        try:
            self.schritt(n, 'Adding the %s%s' % (name, ': %s of the original WinMac %s (%s, %s), from its author on GitHub' % (
                'one file' if len(offen) == 1 else '%d files' % len(offen), modul.MARKE, ', '.join(Path(p).name for p, _, _ in offen), groesse(sum(b for _, b, _ in offen))) if laden else ' of the original WinMac'), tun)
            return True
        except BrokenPipeError:                                       # Fenster oder update.py ist weg, niemand hoert mehr zu
            raise
        except (Abbruch, korrekturen.Fehler, OSError) as e:
            netz = re.search(r'\(code (?:5|6|7|16|28|35|52|55|56)\)', str(e))      # so meldet das Ladeprogramm, dass niemand antwortet
            da = ziel.is_file()                                       # die von einer frueheren Fassung: Das Spiel nimmt sie weiter
            self.r.sag('you', 'The %s %s. %s %s The next update or Setup tries again.' % (
                name, 'could not be renewed' if da else 'are missing for now', 'GitHub could not be reached.' if netz else als_satz(e), 'The ones you have go on working%s.' % alt if da else trost), id=n)

    def strahlen_bauen(self, quelle):
        """Quelltext holen, wenn noetig, und mit dem Shader-Uebersetzer aus Apples Toolkit hier uebersetzen"""
        ziel, helfer = self.heim/'nur-lokal/ersatz', self.ziel/'dxc-d3dmetal'

        def git_hier(ordner, *worte):
            r = lauf('/usr/bin/git', '-c', 'protocol.allow=never', '-c', 'protocol.https.allow=always', '-c', 'http.lowSpeedLimit=1000', '-c', 'http.lowSpeedTime=60', '-C', ordner, *worte,
                     env=dict(SYSENV, GIT_TERMINAL_PROMPT='0', GIT_CEILING_DIRECTORIES=str(self.heim)))
            if r.returncode:
                raise Abbruch('The source of the ray tracing programs could not be loaded: %s' % (r.stderr.strip()[-200:] or 'no answer'))

        def tun():
            q = quelle
            if q == 'laden':
                b, q = lies_json(URSPRUNG), self.heim/'nur-lokal/original'/ersatz.PFAD      # hier findet sie auch das naechste Update
                self.r.sag('note', 'loading their source')
                with im_bau(q) as neu:
                    ersatz.holen(git_hier, b['upstream'], b['tag'], neu)
                    self.weglegen(q)
                    os.replace(neu, q)
            self.ziel.mkdir(parents=True, exist_ok=True)
            self.rufe(['/bin/sh', REPO/'tools/macos/dxc-d3dmetal.sh', helfer], self.umgebung(), 'dxc')
            lib = self.m.toolkit()[0]/'external/D3DMetal.framework/Versions/A/Resources/libdxcompiler.dylib'
            with im_bau(ziel) as neu:
                sicher = neu.with_name('quelle')                      # nicht der geladene Quelltext selbst, sondern eine Kopie mit dem Schutz um jeden Strahl
                strahlen.absichern(q, sicher)
                n = ersatz.bauen(sicher, neu, helfer, dict(SYSENV, DXC_LIB=str(lib)), sag=lambda fertig, gesamt: fertig % 24 == 0 and self.r.sag('note', '%d of %d built' % (fertig, gesamt)))
                if n != ersatz.PROGRAMME:
                    raise Abbruch('Only %d of %d ray tracing programs were built.' % (n, ersatz.PROGRAMME))
                stand, marke = self.m.strahlen_stand(), lies_json(ziel/GEBAUT)
                if isinstance(marke, dict) and satz(neu) == satz(ziel):
                    # Byte fuer Byte dasselbe: Der alte Ordner bleibt, wie er ist, auch seine Marke. Sie zaehlt in die Kennung der vorbereiteten Shader
                    # (shader-werkstatt/kern.py, schalter_kennung). Mit einer neuen muesste dieser Mac alle noch einmal vorbereiten, fuer nichts
                    schreib_json(self.heim/'einrichten.json', dict(lies_json(self.heim/'einrichten.json', {}) or {}, raytracing_gleich={stand: marke.get('stand')}))
                    self.r.sag('note', 'the result is the same as before, so the ones you have stay')
                    return
                # `basis`: Wer alle Shader mit dem Satz von vorher vorbereitet hat, behaelt sie. Neu vorzubereiten sind nur die Programme, die jetzt anders sind
                basis = satz_basis(ziel)
                schreib_json(neu/GEBAUT, dict(v=2, stand=stand, dateien=satz(neu), **(dict(basis=basis) if basis else {})))
                shutil.rmtree(ziel.with_name(WARTET), ignore_errors=True)
                os.replace(neu, ziel.with_name(WARTET))
        try:
            self.schritt('raytracing', 'Building the ray tracing programs for this Mac', tun)
        except ersatz.Fehler as e:
            raise Abbruch(str(e)) from e

    def strahlen_einsetzen(self):
        """Die neuen Programme kommen erst mit dem Wechsel auf ihre Fassung an ihren Platz. Nach dem Bauen prueft sich ein Update noch, und jemand kann es
        anhalten. Dann laeuft die Fassung von vorher weiter, und eine ohne `basis` haelt mit anderen Programmen keinen vorbereiteten Shader mehr fuer gueltig."""
        ziel = self.heim/'nur-lokal/ersatz'
        neu = ziel.with_name(WARTET)
        stand = (lies_json(neu/GEBAUT, {}) or {}).get('stand')
        if stand and stand == self.m.strahlen_stand() and self.m.strahlen() in ('alt', 'fehlt'):
            try:
                self.weglegen(ziel, neu)
            except BrokenPipeError:
                raise
            except OSError as e:
                self.strahlen_fehlen(e)

    def strahlen_fehlen(self, e):
        """Das Spiel laeuft auch ohne sie. Beim Update liegt der Satz von vorher noch da, und der Starter nimmt ihn weiter"""
        da = brauchbar(self.heim/'nur-lokal/ersatz') >= STRAHLEN
        self.r.sag('you', ('The ray tracing programs could not be built again, the ones you have stay in use. %s The next update or Setup tries again.' if da else
                           'Ray tracing stays off for now. %s Run Setup again to retry.') % als_satz(e), id='raytracing')

    def werkzeuge(self):
        """Installiert, was fehlt und erlaubt wurde."""
        if self.brew_fehlt:
            env = self.umgebung(HOMEBREW_NO_ANALYTICS=1, HOMEBREW_NO_ENV_HINTS=1, HOMEBREW_NO_INSTALL_CLEANUP=1, HOMEBREW_NO_INSTALL_UPGRADE=1, HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK=1)

            def holen():
                with contextlib.suppress(Abbruch):                    # Homebrew meldet auch Fehler, wenn nur ein Nachschritt klemmt; entscheidend ist, was danach da ist
                    self.rufe([self.m.brew(), 'install', *self.brew_fehlt], env, 'homebrew')
                if self.brew_noetig():
                    log = self.heim/'protokolle/homebrew.log'
                    raise Abbruch('Homebrew could not install %s. See %s' % (', '.join(self.brew_noetig()), log), log)
            self.schritt('packages', 'Installing build tools', holen)
        if self.rust_fehlt:
            v, up = rust_version(), self.m.brew().parents[1]/'opt/rustup/bin/rustup'

            def rust():
                if self.rust_fehlt == 'missing':
                    self.rufe([up, 'toolchain', 'install', v, '--profile', 'minimal', '--no-self-update'], self.umgebung(), 'rust')
                self.rufe([up, 'target', 'add', '--toolchain', v, ZIEL], self.umgebung(), 'rust-target')
                if self.m.rust():
                    raise Abbruch('Rust %s is still not complete. See %s' % (v, self.heim/'protokolle'))
            self.schritt('rust', 'Installing Rust', rust)

    # -- Apples Toolkit: D3DMetal und CrossArchitecture, eine Kopie auf diesem Mac, nie im Repo. Laden darf es nur der Mensch, Apple verlangt
    # dafuer eine Anmeldung. Alles andere geht von selbst: Setup findet das Abbild, und wenn es noch fehlt, wartet es darauf --
    def toolkit_suchen(self):
        """Ist es da, oder liegt es in Downloads oder auf dem Schreibtisch? Dann wird es uebernommen."""
        if self.wahl.get('gptk'):
            self.toolkit_nehmen(Path(self.wahl.pop('gptk')))
        if self.m.toolkit()[0]:
            return True
        alt = self.m.toolkit_reicht_nicht('This Mac has')            # uebernommen, als Setup noch nicht nach allen Teilen sah
        if alt and self.m.apple not in self.kein_toolkit:
            self.nicht_das_toolkit(self.m.apple, alt)
            shutil.rmtree(self.m.apple, ignore_errors=True)           # Setups eigene Kopie, zu nichts gut. Eine aeltere App hielte diesen Schritt mit ihr fuer erledigt
            self.r.sag('note', alt, id='gptk')
        self.hinsehen()
        for p in self.toolkit_dateien():
            try:
                self.toolkit_nehmen(p)
                return True
            except DuBistDran:
                raise
            except Abbruch as e:                                      # heisst nur so
                self.nicht_das_toolkit(p, e)
                self.r.sag('note', str(e), id='gptk', datei=p.name)
        return False

    def nicht_das_toolkit(self, p, grund):
        """Merkt sich, warum. Unter demselben Namen noch einmal geladen, etwa weil etwas fehlte, zaehlt die Datei wieder"""
        self.kein_toolkit.pop(p, None)
        self.kein_toolkit[p] = datei_stand(p), str(grund)

    def toolkit_bitten(self):
        offen = os.environ.get('WINMAC_HYBRID_PAGE') == 'open'        # install.sh hat Apples Seite gerade schon geoeffnet
        self.r.sag('you', "%sOnly you can download it, free with any Apple account: %s (tested with %s). %s" % (
            'It has to be the newest toolkit. ' if self.m.apple in self.kein_toolkit else "Apple's Game Porting Toolkit is missing. ", GPTK_SEITE, schoen(GPTK_GEPRUEFT), 'Leave the file in Downloads, then run Setup again.' if not self.r.jemand() else
            ('' if self.r.fenster else 'The page is open in your browser. ' if offen else 'The page opens in your browser now. ')+
            'Setup goes on by itself as soon as the file is in Downloads.'), id='gptk')
        if self.r.terminal() and not offen:
            lauf('/usr/bin/open', GPTK_SEITE)

    def toolkit_warten(self):
        """Bis es da ist. Der Mensch kann es auch hineinziehen, oder mit Return aufhoeren."""
        if self.toolkit_suchen():
            return
        while True:
            if self.r.fenster:                                        # dort steht auch, warum es eine Datei nicht nimmt
                self.r.sag('waiting', ' '.join([*[grund for _, grund in self.kein_toolkit.values()][-1:], 'macOS does not let HybridMac look into Downloads. Choose the file with the button.'
                                                if self.verschlossen else "Waiting for Apple's toolkit in Downloads."]), id='gptk')
            else:
                self.r.sag('note', "Waiting for Apple's toolkit in Downloads. You can also drag the .dmg into this window and press Return. Return alone stops Setup.")
            alt = dict(self.kein_toolkit)
            x = self.r.abwarten(lambda: self.toolkit_suchen() or self.kein_toolkit != alt and 'again')
            if x == 'again':                                          # eine Datei hiess nur so
                continue
            if not x:
                raise DuBistDran("Setup needs Apple's toolkit. Download it, leave it in Downloads and run Setup again. What is finished stays.")
            if x is True:
                return
            try:
                return self.toolkit_nehmen(x)
            except DuBistDran:
                raise
            except Abbruch as e:
                if not self.r.fenster:
                    raise
                self.nicht_das_toolkit(x, e)

    def hinsehen(self):
        """Der erste Blick in Downloads und auf den Schreibtisch: vorher ein Satz, denn macOS fragt dann vielleicht"""
        if not self.hingesehen:
            self.hingesehen = True
            self.r.sag('note', "Setup looks in Downloads%s for Apple's toolkit and for a private folder from another Mac. If macOS asks whether it may, allow it." % (
                ' and on the Desktop' if len(self.such_orte()) > 1 else ''))

    def such_orte(self):
        """Im Fenster nur Downloads: macOS fragt fuer jeden dieser Ordner einzeln, und dort laesst sich eine Datei auch waehlen"""
        return such_orte()[:1] if self.r.fenster else such_orte()

    def toolkit_dateien(self):
        """Ganz geladene Abbilder, die nach dem Toolkit heissen, die neuesten zuerst"""
        da = []
        for o in self.such_orte():
            try:
                da += [(p.stat().st_mtime, p) for p in o.iterdir() if GPTK_NAME.fullmatch(p.name) and p.is_file() and self.kein_toolkit.get(p, (0,))[0] != datei_stand(p)]
                self.verschlossen.discard(o)                          # inzwischen erlaubt
            except PermissionError:
                if o not in self.verschlossen:
                    self.verschlossen.add(o)
                    self.r.sag('note', 'macOS does not let Setup look into %s.' % kurz(o))
            except OSError:
                pass
        return [p for _, p in sorted(da, reverse=True) if ganz_geladen(p)]

    def toolkit_nehmen(self, p):
        for o in (p/'redist/lib', p):
            if self.m.toolkit(o)[0]:
                return self.schritt('gptk', "Taking over Apple's toolkit from your folder", lambda: self.toolkit_kopie(o))
            grund = self.m.toolkit_reicht_nicht('The folder %s has' % p.name, o)
            if grund:
                raise Abbruch(grund)
        if p.suffix.lower() != '.dmg' or not p.is_file():
            raise Abbruch("%s is not Apple's Game Porting Toolkit." % p.name)
        return self.schritt('gptk', "Taking over Apple's toolkit from %s" % p.name, lambda: self.toolkit_dmg(p))

    def toolkit_kopie(self, quelle):
        t = self.m.apple.with_name('lib.wird')
        shutil.rmtree(t, ignore_errors=True)
        t.parent.mkdir(parents=True, exist_ok=True)
        r = lauf('/usr/bin/ditto', quelle, t)
        if r.returncode or not self.m.toolkit(t)[0] or not (t/'external/D3DMetal.framework/Versions/A/Resources/libmetalirconverter.dylib').is_file():
            shutil.rmtree(t, ignore_errors=True)
            raise Abbruch('Copying the toolkit failed. %s' % r.stderr.strip()[-200:])
        shutil.rmtree(self.m.apple, ignore_errors=True)
        os.replace(t, self.m.apple)

    def abbild(self, datei, o):
        """Ein Abbild zum Lesen oeffnen und sagen, wo es liegt. Zeigt es einen Vertrag, nimmt ihn nur der Mensch an: Ohne Antwort oeffnet macOS es
        nicht. Dann oeffnen wir es wie mit einem Doppelklick und warten."""
        da = offenes_abbild(datei)
        if da:
            return da
        o.mkdir(parents=True, exist_ok=True)
        if not lauf('/usr/bin/hdiutil', 'attach', '-nobrowse', '-readonly', '-mountpoint', o, datei, stdin=sp.DEVNULL, timeout=600).returncode:
            return o
        if self.r.jemand():
            self.r.sag('you', 'macOS wants an answer from you before it opens %s, probably about its licence. Setup goes on by itself after that%s.' % (
                datei.name, '' if self.r.fenster else '; Return stops it'), id='dmg')
            lauf('/usr/bin/open', datei)
            da = self.r.abwarten(lambda: offenes_abbild(datei))
            if da:
                return da
        raise DuBistDran('macOS did not open %s by itself. Open it with a double click and answer what it asks. Then run Setup again.' % datei.name)

    def toolkit_dmg(self, dmg):
        """Das Abbild enthaelt ein zweites. Beide werden nur zum Lesen geoeffnet. Was wir geoeffnet haben, werfen wir wieder aus; was schon offen
        war, bleibt offen."""
        orte, datei = [self.heim/'apple/offen-aussen', self.heim/'apple/offen-innen'], dmg
        try:
            for o in orte:
                ort = self.abbild(datei, o)
                if self.m.toolkit(ort/'redist/lib')[0]:
                    return self.toolkit_kopie(ort/'redist/lib')
                grund = self.m.toolkit_reicht_nicht('%s is' % dmg.name, ort/'redist/lib')
                if grund:
                    raise Abbruch(grund)
                datei = next(iter(sorted(ort.glob('Evaluation*.dmg'))), None)
                if datei is None:
                    break
            raise Abbruch("%s is not Apple's Game Porting Toolkit (no redist/lib/external/D3DMetal.framework inside)." % dmg.name)
        finally:
            for o in reversed(orte):
                if os.path.ismount(o):
                    lauf('/usr/bin/hdiutil', 'detach', '-quiet', o)
                with contextlib.suppress(OSError):
                    o.rmdir()

    # -- Bauen --
    def wine(self):
        """Das ARM64-Wine. Bleibt liegen, solange sich an Bauskripten, Quelltext, Toolkit und CrossOver nichts aendert."""
        da, aus_crossover = self.m.wine_da('hybrid'), self.m.wine_aus() == 'crossover'
        merke = dict(crossover=list(self.m.crossover_stand())) if aus_crossover else {}      # damit es auch ohne die App noch erkannt wird
        if da:
            alt = lies_json(da/'fertig.json', {}) or {}
            if merke and 'crossover' not in alt:
                schreib_json(da/'fertig.json', dict(alt, **merke))
            return da
        ziel, aus = self.m.wine_ordner('hybrid'), self.heim/'bau.noindex'
        wird = ziel.with_name(ziel.name+'.wird')
        shutil.rmtree(wird, ignore_errors=True)

        def bauen():
            shutil.rmtree(aus, ignore_errors=True)
            self.rufe([BAUEN, 'helfer'], self.umgebung(AUS=aus), 'helpers')
            if aus_crossover:
                wine_bau.hybrid(self.m.crossover()[0], self.m.toolkit()[0], aus/'helfer', wird)
            else:
                bau = wine_bau.bauordner()/'wine-arm64'/ziel.name          # nur fuer genau diese Fassung von Quelltext und Patches geht es darin weiter
                for alt in bau.parent.glob('*'):
                    if alt != bau:
                        shutil.rmtree(alt, ignore_errors=True)
                wine_bau.eigen(self.rufe, self.umgebung, self.m.toolkit()[0], aus/'helfer', self.starter_da(), self.quelltext_da(), bau, wird)
            shutil.rmtree(aus, ignore_errors=True)
        if aus_crossover:
            self.schritt('wine-hybrid', 'Putting together ARM64 Wine for Hybrid from your CrossOver Preview', bauen)
        else:
            if not self.quelltext_da() or not self.starter_da():
                self.schritt('wine-load', "Loading Wine's source code and its start program", self.wine_holen)
            self.schritt('wine-own', 'Building ARM64 Wine for Hybrid from its source code (about 3 minutes on an M5 Pro)', bauen)
        schreib_json(wird/'fertig.json', dict(art='hybrid', am=time.strftime('%Y-%m-%d %H:%M'), **merke))
        shutil.rmtree(ziel, ignore_errors=True)
        os.replace(wird, ziel)
        return ziel

    def profil(self, wine):
        """Ein leeres Wine-Profil je Wine. Der Starter spielt immer auf einer frischen Kopie davon."""
        p, stand = self.heim/'prefix'/('hybrid-'+wine.name), pruefsumme(wine_bau.stand('profil'))
        if (lies_json(p/'fertig.json', {}) or {}).get('stand') != stand:
            def tun():
                wine_bau.profil(wine, 'hybrid', p, self.heim)
                schreib_json(p/'fertig.json', dict(stand=stand, am=time.strftime('%Y-%m-%d %H:%M')))
            self.schritt('profile-hybrid', 'Creating the Wine profile for Hybrid', tun)
        return p

    def fertig(self):
        """Kennung der Fassung, wenn der heutige Quelltext schon ganz gebaut ist, sonst None"""
        k = baum_kennung()
        ziel = self.heim/'fassungen'/k
        if not ziel.exists():
            with contextlib.suppress(OSError):                        # von dieser ist jemand zurueckgegangen (update.py, WEG): Sie ist fertig, nur beiseite
                ziel.with_name(k+'.left').rename(ziel)
        alt, wine = lies_json(ziel/'fassung.json', {}) or {}, self.m.wine_da('hybrid')
        if (not fassung_ganz(ziel) or not self.fsr4_passt(alt) or alt.get('eigene_shader') != self.eigene_summe() or
                not wine or not alt.get('hybrid') or (alt.get('wine') or {}).get('hybrid') != wine.name):
            return None
        self.profil(wine)
        return k

    def fsr4_passt(self, f):
        """Ist in der Fassung mit dieser fassung.json genau das FSR 4 eingebaut, das jetzt da ist? Fassungen von vor dem 25.12.2026 nennen nicht,
        welches. Das gilt als passend, ausser es kam gerade ein anderes."""
        o, damals = self.fsr4(), f.get('fsr4_laufzeit')
        return bool(f.get('fsr4')) == bool(o) and (not o or damals == laufzeit.fassung(o) or damals is None and not self.fsr4_neu)

    def eigene_summe(self):
        """Pruefsumme der eigenen Programme fuer die Bruecken, None ohne"""
        return pruefsumme(self.m.eigene_shader) if self.m.eigene_shader else None

    def arm64ec_gewollt(self):
        return self.wahl.get('arm64ec') or (lies_json(self.heim/'einrichten.json', {}) or {}).get('arm64ec', False)

    def arm64ec_bauen(self, ordner, wine, shader_key):
        """Add a tested executable beside Hybrid, sharing its Wine, bridge and shader key."""
        ziel = ordner/ARM64EC_EXE
        vorhanden = ziel.is_file()
        target = Path(os.environ.get('WINMAC_ARM64EC_TARGET_DIR') or self.ziel).resolve()
        sdk = Path(os.environ.get('WINMAC_ARM64EC_SDK') or Path.home()/'Library/Caches/winmac-macos-arm64/arm64ec-sdk')
        llvm_default = target/'llvm-mingw'
        brew = self.m.brew()
        orte = [llvm_default, REPO/'target/llvm-mingw']
        if override := os.environ.get('WINMAC_LLVM_MINGW'):
            orte.insert(0, Path(override))
        werkzeuge = ('llvm-readobj',) if vorhanden else ('clang', 'arm64ec-w64-mingw32-clang', 'lld-link', 'llvm-readobj')
        if vorhanden and brew:
            orte.append(brew.parents[1]/'opt/llvm')
        llvm = next((p for p in orte if all(os.access(p/'bin'/n, os.X_OK) for n in werkzeuge)), None)
        rustlib = rust_ordner()/'lib/rustlib'
        rust_fehlt = [(arch, id_) for arch, id_ in ARM64EC_TARGETS if not vorhanden and not (rustlib/arch).is_dir()]
        sdk_fehlt = not vorhanden and not all((sdk/p).is_file() for p in (
            'crt/lib/arm64ec/msvcrt.lib', 'sdk/lib/ucrt/arm64/ucrt.lib', 'sdk/lib/um/arm64/kernel32.lib'))
        msi = sdk_fehlt and (not brew or not all((brew.parent/n).is_file() for n in ('msiextract', 'msiinfo')))
        kisten = not vorhanden and not self.kisten_da(ARM64EC)
        downloads = [dict(id=id_, kurz='Rust target', was='Rust target '+arch, woher='static.rust-lang.org',
                          mb=RUST_ZIEL_MB, platte=True) for arch, id_ in rust_fehlt]
        for fehlt, id_, name, source, size in (
            (llvm is None, 'llvm-mingw', 'LLVM-MinGW for ARM64EC', 'its author on GitHub', 126),
            (msi, 'msitools', 'msitools', 'Homebrew', 20),
            (sdk_fehlt, 'arm64ec-sdk', 'Windows ARM64EC SDK and CRT libraries', 'Microsoft', 500),
            (kisten, 'crates', 'Rust packages named with checksums in Cargo.lock', 'crates.io', KISTEN_MB),
        ):
            if fehlt:
                downloads.append(dict(id=id_, kurz=name, was=name, woher=source, mb=size))
        if downloads and not self.r.gefragt('arm64ec-downloads', 'ARM64EC Setup needs to download:\n'+
                                           '\n'.join('- '+posten_satz(x) for x in downloads)+'\nDownload them?', posten=downloads):
            raise DuBistDran('ARM64EC Setup paused. Your current engine stays available.')
        if rust_fehlt:
            up = shutil.which('rustup', path=self.umgebung()['PATH']) or str(Path.home()/'.cargo/bin/rustup')
            self.rufe([up, 'target', 'add', '--toolchain', rust_version(), *(arch for arch, _ in rust_fehlt)],
                      self.umgebung(), 'rust-arm64ec')
        if msi:
            self.rufe([brew, 'install', 'msitools'], self.umgebung(HOMEBREW_NO_AUTO_UPDATE=1), 'msitools')
        if sdk_fehlt:
            self.rufe([REPO/'tools/macos/fetch-arm64ec-sdk.sh'], self.umgebung(WINMAC_ARM64EC_SDK=sdk), 'arm64ec-sdk')
        if llvm is None:
            target.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=target) as tmp:
                archive, unpacked = Path(tmp)/LLVM_MINGW, Path(tmp)/'llvm-mingw'
                url = 'https://github.com/mstorsjo/llvm-mingw/releases/download/20261202/'+LLVM_MINGW
                self.rufe(['/usr/bin/curl', '--fail', '--location', '--proto', '=https', '--output', archive, url],
                          self.umgebung(), 'llvm-mingw-download')
                if summe(archive) != LLVM_MINGW_SHA:
                    raise Abbruch('The LLVM-MinGW download has the wrong checksum.')
                unpacked.mkdir()
                self.rufe(['/usr/bin/tar', '-xf', archive, '--strip-components=1', '-C', unpacked], self.umgebung(), 'llvm-mingw')
                if llvm_default.exists():
                    raise Abbruch('The LLVM-MinGW folder is incomplete. Set WINMAC_LLVM_MINGW to a complete installation.')
                os.replace(unpacked, llvm_default)
            llvm = llvm_default
        bruecke = ordner/'bruecke-arm'
        if vorhanden:
            try:
                self.arm64ec_testen(ziel, llvm, wine, bruecke, shader_key)
            except Abbruch:
                # The starter offers only the tested file name. Keep the rejected executable for diagnosis.
                ziel.replace(ziel.with_suffix('.exe.invalid'))
                raise
            return
        with tempfile.TemporaryDirectory(dir=ordner) as tmp:
            exe = Path(tmp)/ARM64EC_EXE
            env = self.umgebung(AUS=tmp, CARGO_TARGET_DIR=target, WINMAC_LLVM_MINGW=llvm, WINMAC_ARM64EC_SDK=sdk,
                                WINMAC_ONLINE=int(kisten))
            self.schritt('exe-arm64ec', 'Building ARM64EC', lambda: self.rufe([BAUEN, 'exe-arm64ec'], env, 'exe-arm64ec'))
            self.arm64ec_testen(exe, llvm, wine, bruecke, shader_key, target)
            os.replace(exe, ziel)

    def arm64ec_testen(self, exe, llvm, wine, bruecke, shader_key, target=None):
        arm64ec_pruefen(exe, llvm)
        if target is None:
            # A finished version can outlive the Cargo build cache.
            passt = re.fullmatch(r'[0-9a-f]{16}', shader_key or '') and shader_key.encode() in exe.read_bytes()
        else:
            passt = shader_schluessel(exe, target, ARM64EC) == shader_key
        if not passt:
            raise Abbruch('ARM64EC and Hybrid were built with different shader keys.')
        prefix = self.heim/'prefix'/('hybrid-'+wine.name)
        grund = self.schritt('test-arm64ec', 'Testing ARM64EC without a game',
                             lambda: wine_bau.antwortet(wine, prefix, self.heim, exe, bruecke))
        if grund:
            raise Abbruch('ARM64EC did not pass its no-game test (%s).' % grund)

    def arm64ec_versuch(self, tun):
        """An optional engine failure is visible to both Setup and the updater."""
        try:
            tun()
        except BrokenPipeError:
            raise
        except (Abbruch, OSError) as e:
            if self.wahl.get('arm64ec'):
                raise
            self.r.sag('you', 'ARM64EC setup did not finish. %s Hybrid remains available.' % als_satz(e), id='arm64ec')

    def arm64ec_dazu(self, k):
        ordner = self.heim/'fassungen'/k
        f = lies_json(ordner/'fassung.json')
        self.arm64ec_bauen(ordner, self.m.wine_da('hybrid', f['wine']['hybrid']), f['shader_schluessel'])

    def fassung(self):
        """Programm und Bruecke des heutigen Quelltexts in einen eigenen Ordner bauen und ohne Spiel pruefen. Klappt etwas davon nicht, gibt es keine neue
        Fassung: Setup nennt den Grund, und die bisherige bleibt in Benutzung."""
        k, wine = baum_kennung(), self.wine()
        ziel = self.heim/'fassungen'/k
        wird = ziel.with_name(k+'.wird')
        shutil.rmtree(wird, ignore_errors=True)
        wird.mkdir(parents=True)
        env, exe, bruecke = self.umgebung(AUS=wird, **self.online), wird/'winmac.exe', wird/'bruecke-arm'
        self.schritt('exe', 'Building the program', lambda: self.rufe([BAUEN, 'exe'], env, 'exe'))
        self.schritt('bridge-hybrid', 'Building the graphics bridge for Hybrid', lambda: self.rufe([BAUEN, 'bruecke-arm'], env, 'bruecke-arm'))
        if not all(p.is_file() for p in (bruecke/'aarch64-unix/winmac_metal.so', bruecke/'x86_64-windows/winmac_metal.dll')):
            raise Abbruch('The graphics bridge for Hybrid is incomplete.')
        if eigene_teile(bruecke) == 'do not fit':                     # der Starter sagt es danach bei jedem Oeffnen (kern/umgebung.py)
            self.r.sag('you', 'This version runs without your hand-written programs: %s was made for another version. Choose the private folder of your first Mac again.' %
                       kurz(self.m.eigene_shader), id='own-parts')
        grund = self.schritt('test-hybrid', 'Testing Hybrid without a game', lambda: wine_bau.antwortet(wine, self.profil(wine), self.heim, exe, bruecke))
        if grund:
            raise Abbruch('Hybrid starts, but WinMac does not answer in it (%s).' % grund)
        shader_key = shader_schluessel(exe, self.ziel)
        if self.arm64ec_gewollt():
            self.arm64ec_versuch(lambda: self.arm64ec_bauen(wird, wine, shader_key))
        self.fsr4_messen(wird)
        schreib_json(wird/'fassung.json', dict(v=1, commit=k, update=baum_update(), gebaut=time.strftime('%Y-%m-%d %H:%M'), shader_schluessel=shader_key,
                                               wine=dict(hybrid=wine.name), wine_aus=self.m.wine_aus(), fsr4=bool(self.fsr4()),
                                               fsr4_laufzeit=laufzeit.fassung(self.fsr4()) if self.fsr4() else None, eigene_shader=self.eigene_summe(),
                                               klassisch=False, hybrid=True))      # klassisch lesen Werkzeuge von frueher
        shutil.rmtree(ziel, ignore_errors=True)
        os.replace(wird, ziel)
        return k

    def neue_shader(self, k):
        """Muessen nach dem Wechsel auf Fassung k die Shader neu vorbereitet werden?"""
        neu, alt = (((lies_json(self.heim/'fassungen'/str(x)/'fassung.json', {}) or {}).get('shader_schluessel')) for x in (k, self.m.pfade.get('fassung')))
        return bool(alt and neu and alt != neu)

    def rest_der_shader(self):
        """Sagt es, wenn die fertigen Shader passen und die Werkstatt trotzdem etwas dazutun kann: Es fehlen nur die wenigen Programme mit Korrekturen, die
        Raytracing-Programme, die Setup neu gebaut hat, oder die gepackte Datei, oder sie macht manche jetzt schneller. Den Stand kennt allein sie, auch, ob das Spiel erst
        danach startet (`noetig`)."""
        p = REPO/'tools/shader-werkstatt/werkstatt.py'
        if (self.m.pfade.get('hybrid') or {}).get('warmcache') and p.is_file():
            r = lauf(sys.executable, '-I', '-B', p, 'status', '--json', env=dict(os.environ, WINMAC_HYBRID_PFADE=str(self.heim/'pfade.json')), timeout=120)
            with contextlib.suppress(ValueError, IndexError, AttributeError):
                z = json.loads(r.stdout.strip().splitlines()[-1])
                if z.get('klein') or z.get('schneller'):
                    self.r.sag('you', '%s Please click "Make native".' % z['warum'] if z.get('noetig') else z['text'], id='shaders')

    # -- Eintragen --
    def umschalten(self, k):
        """Nur pfade.json aendert sich. Alles, was andere dort eingetragen haben, bleibt stehen. Classic haben nur Fassungen von frueher: Beim Wechsel auf
        eine neue faellt es dort heraus, beim Zurueckgehen kommt es wieder."""
        o = self.heim/'fassungen'/k
        if k != Path(k).name or not fassung_ganz(o):
            raise Abbruch('There is no complete version %s on this Mac.' % k)
        shader_neu, f, p = self.neue_shader(k), lies_json(o/'fassung.json'), self.heim/'pfade.json'
        d = lies_json(p, {}) or {}
        d.update(v=1, fassung=k)
        speicher = Path(d.get('speicher') or self.heim/'speicher').expanduser()
        warm = next((q for q in sorted(speicher.glob('*/Warmcache')) if (q/'WERKSTATT.json').is_file()), None)
        for art, ordner in (('klassisch', 'bruecke'), ('hybrid', 'bruecke-arm')):
            wine = self.m.wine_da(art, (f.get('wine') or {}).get(art)) if f.get(art) else None
            if not wine:
                d.pop(art, None)
                continue
            x = dict(d.get(art) or {}, wine=str(wine), exe=str(o/'winmac.exe'), bruecke=str(o/ordner), prefix=str(self.heim/'prefix'/('%s-%s' % (art, wine.name))))
            if art == 'hybrid':
                x['wine_aus'] = wine_herkunft(f)                      # der Starter sagt dann, womit es gefahren wurde
            if warm:
                x.setdefault('warmcache', str(warm))
            d[art] = x
        msc = self.m.apple/'external/D3DMetal.framework/Versions/A/Resources/libmetalirconverter.dylib'
        if msc.is_file():
            d['msc'] = str(msc)
        for feld, (wort, _) in PRIVAT.items():
            if self.wahl.get(wort):
                d[feld] = str(Path(self.wahl[wort]).resolve())
        if self.fsr4_hier:
            d.pop('fsr4', None)
        schreib_json(p, d)
        self.m.pfade = d
        with contextlib.suppress(OSError):                            # Hier geht es weiter, wenn ein Starter aus einem anderen Ordner fuer sie zu alt ist (kern/orte.py)
            if f.get('ordner') != str(REPO):
                schreib_json(o/'fassung.json', dict(f, ordner=str(REPO)))
        if k == baum_kennung():                                       # Auf dem Weg zurueck gehoeren wartende Programme zur anderen Fassung
            self.strahlen_einsetzen()
            self.redstone_erneuern()
            self.neural_erneuern()
        return shader_neu

    def privates(self):
        """Die beiden privaten Ordner nur ansehen: Sind sie, was der Mensch meint?"""
        for wort, muster in (('title', 'titel.toml'), ('replacements', '*.dxil')):
            p = self.wahl.get(wort)
            if p and not any(Path(p).glob(muster)):
                raise Abbruch('The folder given with --%s has no %s in it.' % (wort, muster))

    # -- Der eigene Ordner von einem anderen Mac --
    def privat_holen(self, gewaehlt):
        """Fuehrt den gewaehlten Ordner mit dem hiesigen zusammen. Ueberschrieben oder geloescht wird nichts: Bei Unterschieden entscheidet die
        Antwort, und was weichen muss, wird umbenannt. Rueckgabe: ein Satz, was dazukam und was blieb"""
        ordner, toolkit = eigenes.finden(gewaehlt)
        ziel, neu, blieb = self.heim/'nur-lokal', [], []
        if ordner and ordner != ziel.resolve():
            ohne, tausch = self.regeln(ordner, ziel)
            fehlt, anders = eigenes.vergleich(ordner, ziel, ohne)
            streit = [x for x in eigenes.TEILE if any(n.parts[0] == x for n in anders)]
            nehmen = streit and self.r.gefragt('private', 'Some parts are already here, but not the same: %s. Take the ones from the folder you chose? '
                                               'What you have now is kept beside them under another name; nothing is deleted.' % eigenes.namen(streit),
                                               title='Which ones should count?', yes='Take the chosen ones', no='Keep mine')
            if nehmen:
                for x in streit:
                    if x in eigenes.GANZ:
                        self.weglegen(ziel/x)
                        fehlt = [n for n in fehlt if n.parts[0] != x]+eigenes.vergleich(ordner, ziel, [y for y in eigenes.TEILE if y != x])[0]
                    else:
                        for n in (n for n in anders if n.parts[0] == x):
                            self.weglegen(ziel/n)
                            fehlt.append(n)
            else:
                fehlt, blieb = [n for n in fehlt if not (n.parts[0] in streit and n.parts[0] in eigenes.GANZ)], streit
            for x in tausch:                                          # was Setup hier gebaut hat, macht dem Eigenen Platz, ohne Frage: Es ist jederzeit wieder gebaut
                self.weglegen(ziel/x)
                fehlt += eigenes.vergleich(ordner, ziel, [y for y in eigenes.TEILE if y != x])[0]
            eigenes.kopieren(ordner, ziel, fehlt, klon)
            neu = [x for x in eigenes.TEILE if any(n.parts[0] == x for n in fehlt)]
        tk = self.toolkit_dazu(toolkit) if toolkit and toolkit.resolve() != self.m.apple.resolve() else ''
        alt, self.m = self.m, Mac(self.wahl)
        self.m.fsr4_geht, self.m.strahlen_geht = alt.fsr4_geht, alt.strahlen_geht      # das weiss nur liste()
        zu_alt = "The toolkit in it (%s) was left out: HybridMac needs parts that are not in it." % schoen(toolkit_version(toolkit)) if (
            toolkit and self.m.toolkit_reicht_nicht('', toolkit)) else ''
        saetze = ['Taken over: %s.' % ', '.join([eigenes.namen(neu)]*bool(neu)+["Apple's toolkit "+tk]*bool(tk)) if neu or tk else
                  'Everything in this folder is here already. Nothing was changed.' if not blieb and not zu_alt else 'Nothing was changed.']
        return ' '.join(saetze+['Kept as they are: %s.' % eigenes.namen(blieb)]*bool(blieb)+[zu_alt]*bool(zu_alt))

    def regeln(self, quelle, ziel):
        """(Teile, die nicht mitkommen, Teile, denen das hier Gebaute Platz macht) fuer das, was auch Setup selbst macht: die Raytracing-Programme und
        die Korrekturen, dazu Redstone. Was in beiden Ordnern Setup gemacht hat, bleibt, wie es hier ist; Eigenes geht ihm vor."""
        def gebaut(o):
            x = lies_json(o/GEBAUT)
            if o.name == korrekturen.ORDNER:
                s = summe(o/korrekturen.DATEI)
                return s == korrekturen.ERGEBNIS or isinstance(x, dict) and x.get('sha256') == s
            return isinstance(x, dict) and not fremdes(o, x)
        def taugt(o):
            if o.name != korrekturen.ORDNER:
                return brauchbar(o) >= STRAHLEN
            with contextlib.suppress(korrekturen.Fehler):
                return bool(korrekturen.datei_lesen(o/korrekturen.DATEI))
            return False
        ohne, tausch = [], []
        for teil in ('ersatz', korrekturen.ORDNER):
            q, z = quelle/teil, ziel/teil
            if teil in eigenes.teile(quelle) and teil in eigenes.teile(ziel) and (gebaut(q) or gebaut(z)):      # was Setup gebaut hat, baut es auch hier
                ohne.append(teil)
                tausch += [teil]*(not gebaut(q) and taugt(q))         # ein halber Satz ersetzt keinen ganzen
        if redstone.ORDNER in eigenes.teile(quelle) and redstone.ORDNER in eigenes.teile(ziel):      # beide sind aus derselben Datei von AMD gemacht
            ohne.append(redstone.ORDNER)
        return ohne, tausch

    def toolkit_dazu(self, quelle):
        """Apples Toolkit neben dem gewaehlten Ordner. Rueckgabe: seine Version, wenn es uebernommen wurde"""
        hier, dort = self.m.toolkit(), self.m.toolkit(quelle)
        if not dort[0] or (hier[0] and (hier[1] == dort[1] or not self.r.gefragt(
                'private-toolkit', "This Mac uses Apple's toolkit %s, the chosen folder has %s (tested with %s). Take the one from the folder? The one you have is kept under another name." % (
                    hier[1], dort[1], GPTK_GEPRUEFT), title="Which version of Apple's toolkit?", yes='Take '+dort[1], no='Keep '+hier[1]))):
            return ''
        self.weglegen(self.m.apple)
        self.toolkit_kopie(quelle)
        return dort[1]

    def nachher(self):
        """(ein Satz, muss Setup laufen?): Was fehlt noch, damit alles aus dem eigenen Ordner wirkt?"""
        teile = self.m.liste()                                        # sagt auch, was dieser Chip kann
        k, geht = self.m.pfade.get('fassung'), {x['id']: x for x in teile['optionen']}
        f = lies_json(self.heim/'fassungen'/str(k)/'fassung.json', {}) or {}
        satz = 'FSR 4 stays unused on this Mac. %s ' % geht['fsr4']['grund'] if self.m.privat.get('fsr4') and geht['fsr4']['geht'] == 'nein' else ''
        nein, da = geht_nicht(self.m.geraet()), bool(k) and fassung_ganz(self.heim/'fassungen'/str(k))
        if not da and not nein:
            return satz+'Next: run Setup. It uses all of it.', True
        offen = (['the hand-written shaders']*(self.m.eigene_shader is not None and f.get('eigene_shader') != self.eigene_summe())+
                 ['FSR 4']*(self.fsr4() is not None and not self.fsr4_passt(f))+
                 ["Apple's toolkit"]*(bool(f.get('hybrid')) and not self.m.wine_da('hybrid')))
        if nein and (offen or not da):                                # Setup baut hier nichts mehr ein, also schickt es auch niemanden dorthin
            return satz+nein, False
        if offen:
            return satz+'Please run Setup once more: %s %s to be built in.' % (' and '.join(offen), 'has' if offen in (['FSR 4'], ["Apple's toolkit"]) else 'have'), True
        return satz+'It counts from the next start on. Setup does not have to run again.', False

    def privat_anbieten(self):
        """Vor dem Bauen, damit kein zweiter Lauf noetig ist: der genannte Ordner, sonst einer, der in Downloads oder auf dem Schreibtisch liegt und
        etwas hat, das hier fehlt. Ein Nein gilt fuer diesen Ordner auch beim naechsten Mal."""
        if self.wahl.get('private'):
            return self.r.sag('note', self.privat_holen(self.wahl['private']))
        hier, nein = self.heim/'nur-lokal', (lies_json(self.heim/'einrichten.json', {}) or {}).get('privat_nein') or []

        def neues(p):
            """Was er hat und hier fehlt. Dateien des Originals zaehlen nicht, die holt Setup selbst; ein hier gebauter Raytracing-Satz macht einem eigenen Platz."""
            nur_gebaut = {korrekturen.ORDNER} if summe(p/korrekturen.ORDNER/korrekturen.DATEI) == korrekturen.ERGEBNIS else set()
            return set(eigenes.teile(p))-{'original'}-nur_gebaut-(set(eigenes.teile(hier))-set(self.regeln(p, hier)[1]))
        if self.r.jemand() and (set(eigenes.TEILE)-{'original'}-set(eigenes.teile(hier)) or self.m.strahlen() == 'gebaut'):
            self.hinsehen()
            p = next((p for p in eigenes.suchen(self.such_orte()) if str(p) not in nein and neues(p)), None)
            if p and self.r.gefragt('private-found', 'Your private folder from another Mac is in %s (%s). Use it here?' % (kurz(p), eigenes.namen(eigenes.teile(p))),
                                    title='Use your private folder?', yes='Use it', no="Don't use it"):
                self.r.sag('note', self.privat_holen(p))
            elif p:
                self.merke(privat_nein=[*nein, str(p)])
        return None

    def merke_wahl(self):
        """--wine und --crossover gelten von jetzt an, auch beim Update"""
        neu = {k: self.wahl[k] for k in ('wine', 'crossover') if self.wahl.get(k)}
        if 'crossover' in neu:
            neu.setdefault('wine', 'crossover')
        if neu:
            schreib_json(self.heim/'einrichten.json', dict(lies_json(self.heim/'einrichten.json', {}) or {}, **neu))

    def bauen(self, nochmal=False):
        """Alles, was einen Menschen braucht, kommt zuerst. Fehlt Apples Toolkit, laedt er es, waehrend Homebrew und Rust schon installiert werden."""
        self.haken()
        self.voraussetzungen()
        self.merke_wahl()
        if nochmal:
            self.privat_anbieten()
        self.privates()
        self.fsr4_suchen(nochmal)
        toolkit_da = self.toolkit_suchen()
        if not toolkit_da and not self.r.jemand():                   # hier sieht niemand zu, der es jetzt laden koennte
            self.toolkit_bitten()
            raise DuBistDran("Setup needs Apple's toolkit. Nothing was downloaded.")
        k, strahlen, klein = self.fertig(), self.strahlen_lage(nochmal), self.klein_lage(nochmal)
        if k and self.wahl.get('arm64ec'):
            self.arm64ec_dazu(k)
            self.merke(arm64ec=True)
            return k
        if not k:
            strahlen, klein = self.fragen(strahlen, klein)
        elif 'fragen' in (strahlen, *klein.values()):
            strahlen, klein = self.strahlen_fragen(strahlen, klein)
        plan = self.plan(k, strahlen, klein)
        if plan:
            self.r.sag('plan', 'What comes now: %s.' % ', '.join(ZEILEN[n] for n in plan), teile=[dict(id=n, text=ZEILEN[n]) for n in plan])
        if not toolkit_da:
            self.toolkit_bitten()
        if not k:
            self.werkzeuge()
            self.original()
            if not toolkit_da:
                self.toolkit_warten()
            k = self.fassung()
            if self.wahl.get('arm64ec'):
                self.merke(arm64ec=True)
        elif self.arm64ec_gewollt():
            self.arm64ec_versuch(lambda: self.arm64ec_dazu(k))
        neu = []
        for n, x in klein.items():
            offen = self.klein_offen(n) if x == 'laden' else []
            if x and self.klein_machen(n, x == 'laden'):              # ohne sie geht alles weiter wie vorher
                neu += offen
        if neu and not nochmal:                                       # update.py zeigt einen Schritt nur, solange er laeuft. Dieser Satz bleibt stehen
            self.r.sag('you', 'Loaded with this update, from the author of the original WinMac on GitHub: %s (%s).' % (', '.join(Path(p).name for p, _, _ in neu), groesse(sum(b for _, b, _ in neu))), id='loaded')
        if strahlen:
            try:
                self.strahlen_bauen(strahlen)
            except BrokenPipeError:
                raise
            except (Abbruch, OSError) as e:
                self.strahlen_fehlen(e)
            if self.m.pfade.get('fassung') in (None, k):              # sonst erst beim Wechsel
                self.strahlen_einsetzen()
        return k

    def plan(self, k, strahlen, klein={}):
        """Welche Zeilen im Fenster jetzt drankommen, in dieser Reihenfolge. `k`: Die Fassung ist schon gebaut; die kleinen Dateien zaehlen zu ihr"""
        offen = dict(version=any(klein.values())) if k else dict(tools=self.brew_fehlt or self.rust_fehlt or self.original_offen(), version=True, **{'wine-hybrid': not self.m.wine_da('hybrid')})
        return [n for n in ZEILEN if dict(offen, raytracing=strahlen).get(n)]

    def reste_weg(self):
        """Was ein abgebrochener Lauf halb fertig liegen liess (Strom weg, Programm beendet), bis zu 2 GB. Nur Namen, die Setup selbst
        vergibt, und nur unter der Sperre: Dann arbeitet gerade niemand daran."""
        h, original = self.heim, self.heim/'nur-lokal/original'/ersatz.PFAD
        reste = [*(p for o in ('fassungen', 'wine', 'wine-arm') for p in (h/o).glob('*.wird')), h/'nur-lokal/ersatz.wird', h/'nur-lokal'/WARTET, h/'nur-lokal/fsr4.wird', h/'nur-lokal/redstone.wird', original.with_name(original.name+'.wird'),
                 self.m.apple.with_name('lib.wird'), h/'bau.noindex', *h.glob('tmp????????.wird')]
        reste = [p for p in reste if p.is_dir() and not p.is_symlink()]
        reste += [p for p in [self.geladen] if p.is_dir() and time.time()-p.stat().st_mtime > 14*86400]      # ein Download, den zwei Wochen lang niemand fortsetzte
        for p in reste:
            shutil.rmtree(p, ignore_errors=True)
        redstone.aufraeumen(self.m.redstone)
        if reste:
            self.r.sag('note', 'removed what a stopped run had left half finished')

    def entfernen(self, k):
        o = self.heim/'fassungen'/k
        if k != Path(k).name or not o.is_dir():
            raise Abbruch('There is no version %s on this Mac.' % k)
        if k == self.m.pfade.get('fassung'):
            raise Abbruch('Version %s is in use. Switch to another one first.' % k)
        weg = o.with_name(k+'.wird')                                  # So gilt sie auch nach einem Abbruch nicht mehr als ganz, und reste_weg() raeumt den Rest weg
        o.rename(weg)
        shutil.rmtree(weg)
        rest = [lies_json(p, {}) or {} for p in (self.heim/'fassungen').glob('*/fassung.json')]
        for art, ordner in (('klassisch', 'wine'), ('hybrid', 'wine-arm')):                  # Wine, das keine Fassung mehr braucht
            noch = {(f.get('wine') or {}).get(art) for f in rest}
            for w in (self.heim/ordner).glob('*'):
                if w.is_dir() and w.name not in noch:
                    shutil.rmtree(w)
                    shutil.rmtree(self.heim/'prefix'/('%s-%s' % (art, w.name)), ignore_errors=True)


def tun(a, r, wahl):
    if a.tun == 'downloads':                                          # sagt nur, was in diesem Repo steht, und sieht sich den Mac nicht an
        x = posten()
        print(json.dumps(dict(v=1, posten=x), ensure_ascii=False) if a.json else '\n'.join(map(posten_satz, x)))
        return
    s = Setup(r, wahl)
    if a.tun == 'check':
        x = s.m.liste()
        if a.json:
            print(json.dumps(x, ensure_ascii=False))
        else:
            for t in x['teile']:
                print('%-9s %-37s %s' % ({'ok': 'ok', 'missing': 'missing', 'you': 'your turn', 'optional': 'optional', 'blocked': 'no'}[t['stand']], t['name'], t['text']))
        return
    if a.tun in ('versions', 'fassungen'):
        x = fassungen(s.m)
        if a.json:
            print(json.dumps(dict(v=1, fassungen=x), ensure_ascii=False))
        else:
            print('\n'.join('%s %-20s %-17s %s' % ('*' if f['an'] else ' ', f['id'], f['gebaut'], fassung_satz(f) if f['ganz'] else 'incomplete') for f in x) or 'No version is built yet.')
        return
    if a.tun in ('switch', 'umschalten', 'remove') and not a.id:
        raise Abbruch('Which version? "versions" lists them.')
    if a.tun == 'private':
        with allein(s.m) if a.id else contextlib.nullcontext():
            hatte = (s.m.redstone/redstone.MARKE).is_file()
            satz = s.privat_holen(a.id) if a.id else 'Your private folder %s.' % ('has: '+eigenes.namen(eigenes.teile(s.heim/'nur-lokal')) if eigenes.teile(s.heim/'nur-lokal') else 'is empty')
            dann, noetig = s.nachher()
            if a.id and not hatte:                                    # kam mit: Diese Grafikkarte hat es noch nicht gerechnet
                s.redstone_erneuern()
                s.neural_erneuern()
        if a.id:
            s.rest_der_shader()
        r.sag('done', '%s %s' % (satz, dann) if a.id else satz, found=[eigenes.TEILE[x] for x in eigenes.teile(s.heim/'nur-lokal')], setup=noetig)
        return
    if a.tun in ('run', 'build', 'bauen', 'fsr4', 'amd', 'neural'):
        s.geeignet()
    with allein(s.m, 20 if r.fenster else 0):
        if a.tun in ('run', 'build', 'bauen', 'fsr4', 'amd', 'neural'):
            s.reste_weg()
        if a.tun == 'neural':
            r.sag('done', s.neural_holen(a.id), setup=False)
            return
        if a.tun in ('fsr4', 'amd'):
            satz, noetig = s.fsr4_einbauen(a.id) if a.tun == 'fsr4' else s.amd_holen(a.again)
            r.sag('done', satz, setup=noetig)
            return
        if a.tun == 'run':
            k = s.bauen(nochmal=True)
            neu = s.umschalten(k)
            s.rest_der_shader()
            wine = (s.m.pfade.get('hybrid') or {}).get('wine')
            if wine and not wine_bau.andere_controller(Path(wine)):
                r.sag('note', 'This Wine knows no controllers itself. Keep the choice "Controller", it does not need Wine for them.')
            r.sag('done', 'Setup finished. HybridMac is ready, version %s.%s' % (k,
                  ' The shaders have to be prepared again.' if neu else '' if s.m.spiel()[0] else ' Next, in the starter: choose your game, then prepare the shaders for this Mac.'), id=k, shaders_again=neu)
        elif a.tun in ('build', 'bauen'):
            k = s.bauen()
            r.sag('done', 'Version %s is built and tested.%s' % (k, '' if k == s.m.pfade.get('fassung') else ' It is not in use yet.'), id=k, shaders_again=s.neue_shader(k))
        elif a.tun in ('switch', 'umschalten'):
            neu = s.umschalten(a.id)
            s.rest_der_shader()
            r.sag('done', 'Version %s is in use.%s' % (a.id, ' The shaders have to be prepared again.' if neu else ''), id=a.id, shaders_again=neu)
        else:
            s.entfernen(a.id)
            r.sag('done', 'Version %s was deleted.' % a.id, id=a.id)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('tun', choices=['check', 'run', 'build', 'bauen', 'versions', 'fassungen', 'switch', 'umschalten', 'remove', 'private', 'fsr4', 'amd', 'neural', 'downloads'],
                    metavar='check|run|build|versions|switch|remove|private|fsr4|amd|neural|downloads')
    ap.add_argument('id', nargs='?', metavar='ID|PATH|SIZE')
    ap.add_argument('--json', action='store_true', help='one JSON object per line')
    ap.add_argument('--again', action='store_true', help='with "amd": both anew, even if they are there')
    orte = ('gptk', 'crossover', 'private', 'fsr4', 'title', 'replacements')
    for n in orte:
        ap.add_argument('--'+n, metavar='PATH')
    ap.add_argument('--only', help=argparse.SUPPRESS)                 # aus der Zeit mit zwei Fassungen: "hybrid" ist, was Setup immer tut
    ap.add_argument('--wine', choices=['own', 'crossover'])
    ap.add_argument('--arm64ec', action='store_true', help='also build the experimental ARM64EC engine')
    a = ap.parse_args()
    if a.tun not in ('switch', 'umschalten') and (REPO/'aus/zurueck/plan.json').is_file():        # "Go back to previous version" brach mittendrin ab: Zuerst geht es zu Ende
        r = lauf(sys.executable, '-I', '-B', REPO/'tools/update/update.py', 'status', env=dict(os.environ))
        if r.returncode == 5:                                         # es geht noch nicht. Hier liegt der Quelltext von zwei Versionen, daraus baut niemand etwas
            Reden(a.json).sag('error', r.stdout.strip())
            return 1
        if not (REPO/'aus/zurueck/plan.json').is_file():
            os.execv(sys.executable, [sys.executable, '-I', '-B', '-u', str(HIER/'einrichten.py'), *sys.argv[1:]])
    r, wahl = Reden(a.json, os.environ.get('WINMAC_HYBRID_WINDOW') == '1'), {n: str(Path(getattr(a, n)).expanduser().absolute()) for n in orte if getattr(a, n)}
    if a.wine:
        wahl['wine'] = a.wine
    if a.arm64ec:
        wahl['arm64ec'] = True
    for nr in (signal.SIGTERM, signal.SIGINT):                        # Ctrl-C auch, wenn uns jemand mit ausgeschaltetem gestartet hat
        signal.signal(nr, signal.default_int_handler)
    if r.fenster:
        threading.Thread(target=fenster_wache, args=(os.getppid(),), daemon=True).start()
    try:
        if a.only not in (None, 'hybrid'):
            raise Abbruch('There is only one version of HybridMac now, the Hybrid. Please leave out --only.')
        for n in orte:
            if n in wahl and not Path(wahl[n]).exists():
                raise Abbruch('There is nothing at the place given with --%s.' % n)
        tun(a, r, wahl)
        return 0
    except DuBistDran as e:
        r.sag('you', str(e))
        return 4
    except (Abbruch, wine_bau.Kaputt, eigenes.Fehler) as e:
        log = getattr(e, 'protokoll', None)
        r.sag('error', str(e), **(dict(protokoll=str(log)) if log else {}))
        return 1
    except BrokenPipeError:
        raise
    except OSError as e:                                             # voller Datentraeger, fehlende Rechte
        r.sag('error', als_satz(e))
        return 1
    except KeyboardInterrupt:
        r.sag('paused', 'Stopped. Finished steps are kept; the next run continues.')
        return 3


if __name__ == '__main__':
    with contextlib.suppress(BrokenPipeError):
        sys.exit(main())
