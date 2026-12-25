# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Wine fuer beide Fassungen, auf diesem Mac gemacht. Nichts davon kommt je ins Repo.

klassisch()  CodeWeavers' veroeffentlichter Wine-Quelltext (LGPL) mit den Aenderungen aus tools/macos/patches, x86-64 unter Rosetta
eigen()      Wines eigener Quelltext (LGPL), hier fuer ARM64 gebaut mit den Aenderungen aus tools/macos/patches-arm64, dazu Apples
             Uebersetzer aus dem eigenen Game Porting Toolkit und ein fertig unterschriebenes Startprogramm (lader.py)
hybrid()     dasselbe aus einer eigenen CrossOver Preview, fuer alle, die sie haben und behalten wollen. Kopien der eigenen Installation;
             in /Applications aendert sich nichts, und keine Datei wird neu unterschrieben
profil()     ein leeres Wine-Profil mit den wenigen Einstellungen, die WinMac braucht"""
import ctypes
import filecmp
import inspect
import os
import plistlib
import re
import shutil
import subprocess as sp
from pathlib import Path

import lader

REPO = Path(__file__).resolve().parents[2]
SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
LIB = ctypes.CDLL('/usr/lib/libSystem.B.dylib', use_errno=True)
KENNUNG = 'com.codeweavers.CrossOver.wineloader'                     # so heisst Wines Starter schon immer; an ihr haengt Metals Zwischenspeicher
# Was Wine selbst nachlaedt. Der Rest von CrossOver (Oberflaeche, Datenbank, ein zweiter Uebersetzer) wird nicht gebraucht.
BIBLIOTHEKEN = ('libinotify.0', 'libfreetype.6', 'libSDL2-2.0.0', 'libgnutls.30', 'libgmp.10', 'libintl.8', 'libffi.8')
OHNE = ('lib/wine/aarch64-unix/cxcompatdb.so', 'lib/wine/aarch64-unix/libarm64ecfex.so', 'lib/wine/aarch64-unix/libwow64fex.so',
        'lib/wine/aarch64-unix/winegstreamer.so', 'lib/wine/aarch64-windows/xtajit64.dll', 'lib/wine/aarch64-windows/xtajit.dll')
# Der Quelltext fuer das eigene ARM64-Wine, so wie WineHQ ihn veroeffentlicht. Das Bauskript laedt nichts, es bekommt das gepruefte Paket.
QUELLTEXT = dict(version='11.23', datei='wine-11.23.tar.xz', adresse='https://dl.winehq.org/wine/source/11.x/wine-11.23.tar.xz', byte=47026792,
                 sha256='b3eeee8837383b3eefb65e5b95851a2568d1dc54702cb100207dd0082b1a227f')
BAU_ARM, PATCHES_ARM = REPO/'tools/macos/build-wine-arm64.sh', REPO/'tools/macos/patches-arm64'
EINSTELLUNGEN = '''REGEDIT4

; the game may not change the colours of the whole screen
[HKEY_CURRENT_USER\\Software\\Wine\\Mac Driver]
"AllowSetGamma"=dword:00000000

; controllers go through SDL, not through raw HID (docs/macos.md)
[HKEY_LOCAL_MACHINE\\System\\CurrentControlSet\\Services\\winebus]
"DisableHidraw"=dword:00000001
'''
UEBERSETZER = '''
; Apple's CrossArchitecture runs the x86-64 programs under ARM64 Wine
[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\Wow64\\amd64]
@="libcrossarchitecture.dll"
'''


class Kaputt(Exception):
    """Ein Grund in einem Satz, der so angezeigt werden kann."""


def stand(teil):
    """Der Teil dieses Quelltexts, von dem das Ergebnis abhaengt. Nur wenn er sich aendert, wird Wine oder ein Profil neu gemacht."""
    dinge = {'klassisch': (klassisch, spiel_plist, KENNUNG), 'hybrid': (hybrid, spiel_plist, KENNUNG, BIBLIOTHEKEN, OHNE),
             'eigen': (eigen, QUELLTEXT['sha256'], sorted(lader.DATEIEN.items())), 'profil': (profil, sparen, EINSTELLUNGEN, UEBERSETZER)}[teil]
    return '\0'.join(inspect.getsource(x) if callable(x) else repr(x) for x in dinge)


def lauf(*cmd):
    return sp.run([str(c) for c in cmd], capture_output=True, text=True, env=SYSENV, errors='replace')


def klonen(quelle, ziel):
    """Kopie, die auf derselben Platte keinen Platz kostet"""
    ziel.parent.mkdir(parents=True, exist_ok=True)
    r = lauf('/bin/cp', '-cRp', quelle, ziel)
    if r.returncode:
        raise Kaputt('Copying %s failed: %s' % (quelle.name, r.stderr.strip()[-200:]))


def bauordner():
    """Wines Bau vertraegt keine Leerzeichen im Pfad, und er ist gross: also nicht im Repo und nicht neben den Fassungen."""
    b = Path.home()/'Library/Caches/winmac-hybrid'
    if ' ' in str(b):
        raise Kaputt('Wine cannot be built in a folder with a space in its path (%s).' % b)
    return b


def ziel_im_bau():
    """Die Bauskripte nennen ihren Ordner winmac-macos/target. Mit eigenem HOME liegt er hier, getrennt vom Original WinMac."""
    return bauordner()/'Library/Caches/winmac-macos/target'


def quellen_da():
    """Schon geladene Quellpakete. Die Bauskripte pruefen ihre Pruefsummen und laden nur, was fehlt."""
    z = ziel_im_bau()
    return {p.name for o in (z/'deps-src', z/'crossover') if o.is_dir() for p in o.glob('*.tar.*')}


def vorrat():
    """Was fuer das eigene ARM64-Wine geladen wurde: Quelltext und Startprogramm. Bleibt liegen, damit ein Update nichts noch einmal laedt."""
    return bauordner()/'quellen'


def bibliotheken_da():
    return all((ziel_im_bau()/'deps-x86/lib'/n).is_file() for n in ('libgnutls.30.dylib', 'libfreetype.6.dylib', 'libSDL2-2.0.0.dylib'))


def spiel_plist(starter):
    """Die Beschreibung, die Wines Starter in sich traegt, dazu: Das ist ein Spiel. Nur so schaltet macOS den Spielmodus ein."""
    r = lauf('/usr/bin/otool', '-X', '-P', starter)
    try:
        d = plistlib.loads(r.stdout.strip().encode())
    except Exception as e:
        raise Kaputt('The Wine loader has no description inside.') from e
    if d.get('CFBundleIdentifier') != KENNUNG:
        raise Kaputt('The Wine loader has an unexpected name (%s).' % d.get('CFBundleIdentifier'))
    return plistlib.dumps(dict(d, CFBundleExecutable='wine', LSApplicationCategoryType='public.app-category.games', LSSupportsGameMode=True))


# ---- Classic ------------------------------------------------------------------------------------------------------------
def klassisch(rufe, umgebung, toolkit, ziel):
    """Baut Wine ganz neu. `rufe(befehl, umgebung, name)` laesst ein Bauskript laufen. Auf einem M5 Pro rund zehn Minuten."""
    z = ziel_im_bau()
    z.mkdir(parents=True, exist_ok=True)                              # ein echter Ordner, sonst zeigt er ins Repo
    for alt in ('crossover/build', 'crossover/sources', 'wine-cx', 'deps', 'deps-build'):
        shutil.rmtree(z/alt, ignore_errors=True)
    env = umgebung(HOME=bauordner(), DEPS=z/'deps-x86')
    leer = REPO/'target'
    vorher = leer.exists()
    rufe(['/bin/zsh', REPO/'tools/macos/build-deps.sh', z/'deps-x86'], env, 'wine-libraries')
    rufe(['/bin/zsh', REPO/'tools/macos/build-crossover-wine.sh'], env, 'wine')
    wine = z/'wine-cx'
    if not (wine/'bin/wine').is_file():
        raise Kaputt('The build brought no Wine.')
    # Die Bibliotheken nennen sich mit vollem Pfad im Bauordner. Sie sollen sich neben sich selbst finden.
    for lib in sorted(p for p in (wine/'lib').glob('*.dylib') if not p.is_symlink()):
        namen = [t.split()[0] for t in lauf('/usr/bin/otool', '-L', lib).stdout.splitlines()[1:]]
        neu = [x for n in namen if '/target/deps' in n for x in ('-change', n, '@loader_path/'+Path(n).name)]
        lauf('/usr/bin/install_name_tool', '-id', '@rpath/'+lib.name, *neu, lib)
        r = lauf('/usr/bin/codesign', '-f', '-s', '-', lib)
        if r.returncode or '/target/deps' in lauf('/usr/bin/otool', '-L', lib).stdout:
            raise Kaputt('%s could not be made movable.' % lib.name)
    r = lauf('/usr/bin/ditto', toolkit, wine/'lib')
    if r.returncode:
        raise Kaputt("Copying Apple's toolkit into Wine failed: %s" % r.stderr.strip()[-200:])
    app, starter = wine/'WinMac.app/Contents', wine/'lib/wine/x86_64-unix/wine'
    (app/'MacOS').mkdir(parents=True)
    (app/'Info.plist').write_bytes(spiel_plist(starter))
    shutil.copy2(starter, app/'MacOS/wine')
    (app/'MacOS/ntdll.so').symlink_to('../../../lib/wine/x86_64-unix/ntdll.so')      # der Starter sucht sie neben sich
    r = lauf('/usr/bin/codesign', '-f', '-s', '-', '-i', KENNUNG, wine/'WinMac.app')
    if r.returncode:
        raise Kaputt('The Wine app could not be signed: %s' % r.stderr.strip()[-200:])
    shutil.rmtree(ziel, ignore_errors=True)
    ziel.parent.mkdir(parents=True, exist_ok=True)
    shutil.move(str(wine), str(ziel))
    for alt in ('crossover/build', 'crossover/sources', 'deps', 'deps-build', 'target'):      # rund 4 GB; die Quellpakete bleiben
        p = z/alt
        p.unlink() if p.is_symlink() else shutil.rmtree(p, ignore_errors=True)
    if not vorher and leer.is_dir() and not any(leer.iterdir()):
        leer.rmdir()


# ---- Hybrid -------------------------------------------------------------------------------------------------------------
def hybrid(app, toolkit, helfer, ziel):
    """`helfer`: Ordner mit unseren drei kleinen Programmen (tools/bauen.sh helfer): wine und wine-app starten Wine mit 4-KiB-Seiten,
    cxcompatdb.so laedt Wine in jedem Prozess von selbst; unsere gibt ihm nur einen eigenen Ordner fuer Metals Zwischenspeicher."""
    c, unix = app/'Contents/SharedSupport/CrossOver', 'lib/wine/aarch64-unix'
    teile = {c/'bin/wineserver-arm64': 'bin/wineserver', c/unix: unix, c/'lib/wine/aarch64-windows': 'lib/wine/aarch64-windows',
             c/'share/wine/wine.inf': 'share/wine/wine.inf', toolkit/'external/CrossArchitecture.framework': 'lib/external/CrossArchitecture.framework',
             toolkit/'wine/aarch64-unix/libcrossarchitecture.so': unix+'/libcrossarchitecture.so',
             toolkit/'wine/aarch64-windows/libcrossarchitecture.dll': 'lib/wine/aarch64-windows/libcrossarchitecture.dll',
             helfer/'wine': 'bin/wine', helfer/'wine-app': 'bin/wine-app'}
    eigen = helfer/'cxcompatdb.so'
    teile.update({c/'share/wine'/n: 'share/wine/'+n for n in ('nls', 'fonts', 'winmd')})
    teile.update({c/('lib/aarch64/%s.dylib' % n): 'lib/aarch64/%s.dylib' % n for n in BIBLIOTHEKEN})
    fehlt = [p.name for p in (*teile, eigen) if not p.exists()]
    if fehlt:
        raise Kaputt('This CrossOver or toolkit is laid out differently than expected (missing: %s).' % ', '.join(sorted(fehlt)[:4]))
    shutil.rmtree(ziel, ignore_errors=True)
    for quelle, name in teile.items():
        klonen(quelle, ziel/name)
    for name in OHNE:
        (ziel/name).unlink(missing_ok=True)
    klonen(eigen, ziel/unix/'cxcompatdb.so')
    # Derselbe unterschriebene Starter noch einmal in einer App mit eigener Beschreibung daneben: Daran erkennt macOS ein Spiel
    starter, spiel = ziel/unix/'wine.app/Contents', ziel/'spiel/wine.app/Contents'
    (spiel/'MacOS').mkdir(parents=True)
    (spiel/'Info.plist').write_bytes(spiel_plist(starter/'MacOS/wine'))
    for name in ('MacOS/wine', 'embedded.provisionprofile', 'PkgInfo', '_CodeSignature'):
        if (starter/name).exists():
            klonen(starter/name, spiel/name)
    (ziel/'spiel/ntdll.so').symlink_to('../%s/ntdll.so' % unix)      # der Starter sucht sie neben wine.app
    for p in (ziel/unix/'wine.app', ziel/'lib/external/CrossArchitecture.framework'):
        r = lauf('/usr/bin/codesign', '--verify', p)
        if r.returncode:
            raise Kaputt('%s has no valid signature: %s' % (p.name, r.stderr.strip()[-200:]))


def eigen(rufe, umgebung, toolkit, helfer, starter, quelle, bau, ziel):
    """Baut Wine aus seinem Quelltext fuer ARM64 und legt dazu, was die Hybrid-Fassung braucht. `starter`: das gepruefte Startprogramm (lader.py),
    `bau`: Arbeitsordner; nach einem Abbruch geht es dort weiter. Das Ergebnis liegt genauso da wie das von hybrid()."""
    aus, unix, windows = bau/'fertig', 'lib/wine/aarch64-unix', 'lib/wine/aarch64-windows'
    shutil.rmtree(aus, ignore_errors=True)
    (bau/'bau').mkdir(parents=True, exist_ok=True)
    rufe(['/bin/zsh', BAU_ARM, quelle, bau/'bau', aus], umgebung(), 'wine-arm64')
    teile = {aus/n: n for n in ('bin/wineserver', unix, windows, 'share/wine/wine.inf', 'share/wine/nls', 'share/wine/fonts')}
    muss = [*teile, aus/unix/'ntdll.so', aus/windows/'ntdll.dll']
    teile.update({aus/n: n for n in ('share/wine/winmd', 'lib/aarch64') if (aus/n).is_dir()})
    teile.update({toolkit/'external/CrossArchitecture.framework': 'lib/external/CrossArchitecture.framework',
                  toolkit/'wine/aarch64-unix/libcrossarchitecture.so': unix+'/libcrossarchitecture.so',
                  toolkit/'wine/aarch64-windows/libcrossarchitecture.dll': windows+'/libcrossarchitecture.dll',
                  helfer/'wine': 'bin/wine', helfer/'wine-app': 'bin/wine-app',
                  # Zweimal dasselbe Programm, wie bei hybrid(). Es nennt sich selbst schon ein Spiel, also bleibt auch seine Beschreibung, wie sie ist.
                  starter: unix+'/wine.app'})
    fehlt = [p.name for p in (*muss, *teile) if not p.exists()]
    if fehlt:
        raise Kaputt('The build of Wine or the toolkit is not complete (missing: %s).' % ', '.join(sorted(set(fehlt))[:4]))
    shutil.rmtree(ziel, ignore_errors=True)
    for q, name in teile.items():
        klonen(q, ziel/name)
    klonen(starter, ziel/'spiel/wine.app')
    (ziel/'spiel/ntdll.so').symlink_to('../%s/ntdll.so' % unix)      # der Starter sucht sie neben wine.app
    for app in (ziel/unix/'wine.app', ziel/'spiel/wine.app'):
        grund = lader.pruefen(app)
        if grund:
            raise Kaputt('The start program of Wine was changed while it was copied: %s.' % grund)
    r = lauf('/usr/bin/codesign', '--verify', ziel/'lib/external/CrossArchitecture.framework')
    if r.returncode:
        raise Kaputt('CrossArchitecture.framework has no valid signature: %s' % r.stderr.strip()[-200:])
    shutil.rmtree(bau, ignore_errors=True)                           # die Quellen und Zwischenstuecke; das gepruefte Paket bleibt im Vorrat


def andere_controller(wine):
    """Kennt dieses ARM64-Wine mehr als den DualSense, der an Wine vorbeigeht? Dann steckt in seinem winebus SDL (CrossOver) oder Apples GameController.
    Dieselbe Regel wie im Starter (kern/orte.py, ohne_xbox); ohne die Datei laesst sich nichts sagen."""
    p = wine/'lib/wine/aarch64-unix/winebus.so'
    return not p.is_file() or any(n in p.read_bytes() for n in (b'libSDL2', b'GCController'))


# ---- Profil -------------------------------------------------------------------------------------------------------------
def zaun(heim):
    """Kein Netz und kein Namensdienst fuer Wine, schreiben nur in den eigenen Ordner. Ohne die Zeile zum Namensdienst fragt macOS beim
    ersten Start nach dem lokalen Netz (Wine sucht den Namen des eigenen Macs), und jeder Start wartet 35 s auf die Antwort."""
    kurz = Path(lauf('/usr/bin/getconf', 'DARWIN_USER_TEMP_DIR').stdout.strip() or '/private/tmp').resolve().parent
    if any(z in str(heim) for z in '\\"\n\r'):
        raise Kaputt('The folder %s has characters in its name that do not work here.' % heim)
    p = heim/'wine-heim/zaun.sb'
    p.write_text('(version 1)\n(allow default)\n(deny network-outbound (remote ip "*:*") (literal "/private/var/run/mDNSResponder"))\n'
                 '(deny network-inbound (local ip "*:*"))\n(deny file-write* (subpath "/"))\n'
                 '(allow file-write* (subpath "%s") (subpath "/private/tmp/.wine-%d") (subpath "/dev") (subpath "%s"))\n'
                 % (heim.resolve(), os.getuid(), kurz), encoding='utf-8')
    return ['/usr/bin/sandbox-exec', '-f', str(p)]


def start(wine, prefix, heim, *worte, frist=240, **mehr):
    """Ein Windows-Programm ohne Fenster in genau diesem Profil, `mehr` kommt in seine Umgebung. Danach endet nur der Wine-Server dieses Profils."""
    ort = heim/'wine-heim'
    ort.mkdir(parents=True, exist_ok=True)
    env = dict(SYSENV, HOME=str(ort), TMPDIR=os.environ.get('TMPDIR') or '/tmp', LANG='C', USER='winmac', LOGNAME='winmac', WINEPREFIX=str(prefix),
               WINEDEBUG='-all', WINEMSYNC='1', ROSETTA_ADVERTISE_AVX='1', DIRHELPER_USER_DIR_SUFFIX='winmac-setup',      # eigener Ordner fuer Apples Zwischenspeicher
               WINEDLLOVERRIDES='winemac.drv,winex11.drv,winewayland.drv,winemenubuilder.exe,mscoree,mshtml=;winedbg.exe=d;d3d12,d3d12core,dxgi=b', **mehr)
    kopf = zaun(heim)
    try:
        return sp.run([*kopf, str(wine/'bin/wine'), *map(str, worte)], capture_output=True, text=True, errors='replace', env=env, cwd=ort, timeout=frist, stdin=sp.DEVNULL)
    except sp.TimeoutExpired:
        return sp.CompletedProcess(worte, 124, '', 'no answer within %d s' % frist)
    finally:
        for wort in ('-k', '-w'):
            try:
                sp.run([*kopf, str(wine/'bin/wineserver'), wort], env=env, capture_output=True, timeout=30)
            except (OSError, sp.SubprocessError):
                pass


def profil(wine, art, prefix, heim):
    shutil.rmtree(prefix, ignore_errors=True)
    prefix.mkdir(parents=True)
    r = start(wine, prefix, heim, 'wineboot.exe', '--init')
    if r.returncode or not (prefix/'drive_c/windows').is_dir():
        raise Kaputt('Wine could not create its profile (code %d): %s' % (r.returncode, (r.stderr or r.stdout).strip()[-200:]))
    reg = heim/'wine-heim/einstellungen.reg'
    reg.write_text((EINSTELLUNGEN+(UEBERSETZER if art == 'hybrid' else '')).replace('\n', '\r\n'), encoding='ascii')
    r = start(wine, prefix, heim, 'regedit.exe', '/S', 'Z:'+str(reg).replace('/', '\\'))
    system, nutzer = ((prefix/n).read_text(encoding='utf-8', errors='replace') for n in ('system.reg', 'user.reg'))
    if r.returncode or '"DisableHidraw"' not in system or '"AllowSetGamma"' not in nutzer or (art == 'hybrid' and 'libcrossarchitecture.dll' not in system):
        raise Kaputt('The settings of the Wine profile could not be written (code %d).' % r.returncode)
    for x in (prefix/'dosdevices').iterdir():                        # nur C und Z, keine eingelegten Laufwerke
        if x.name not in ('c:', 'z:'):
            x.unlink()
    for p in list((prefix/'drive_c/users').rglob('*')):              # keine Verweise in den Benutzerordner des Macs
        if p.is_symlink():
            p.unlink()
            p.mkdir()
    sparen(prefix, wine)


def sparen(prefix, wine):
    """Wine legt Kopien seiner eigenen Programme ins Profil (rund 600 MB). Gleiche Dateien werden Klone und kosten dann nichts."""
    for quelle in (wine/'lib/wine').glob('*-windows'):
        namen = {p.name: p for p in quelle.iterdir() if p.is_file()}
        for p in (prefix/'drive_c/windows').rglob('*'):
            q = namen.get(p.name)
            if q is None or p.is_symlink() or not p.is_file() or p.stat().st_size != q.stat().st_size or not filecmp.cmp(p, q, shallow=False):
                continue
            t = p.with_name(p.name+'.klon')
            t.unlink(missing_ok=True)
            if LIB.clonefile(os.fsencode(q), os.fsencode(t), 0) != 0:
                return                                               # andere Platte: dann bleiben es Kopien
            os.replace(t, p)


def antwortet(wine, prefix, heim, exe, bruecke):
    """Startet unser Programm ohne Spiel und ohne Fenster in einer Wegwerfkopie des Profils: Es nennt seine Version, dann laedt es die Bruecke in diesem
    Ordner und laesst sich von ihr die Grafikkarte geben, wie am Anfang eines Spiels. '' = beides geht, sonst der Grund."""
    k = prefix.with_name(prefix.name+'.probe')
    shutil.rmtree(k, ignore_errors=True)
    klonen(prefix, k)
    dll = 'Z:'+str(bruecke/'x86_64-windows/winmac_metal.dll').replace('/', '\\')
    try:
        for wort, soll, was, mehr in (('--version', r'(?i)winmac\D*\d', '', {}),
                                      ('gpu-check', 'Metal bridge: loaded', 'the graphics bridge does not load, ', dict(WINMAC_GPU='metal', WINEDLLPATH=str(bruecke), WINMAC_METAL_DLL=dll, NO_COLOR='1'))):
            r = start(wine, k, heim, exe, wort, **mehr)
            text = (r.stdout+r.stderr).strip()
            if r.returncode or not re.search(soll, text):
                return '%scode %d: %s' % (was, r.returncode, text[-300:] or 'no output')
        return ''
    finally:
        shutil.rmtree(k, ignore_errors=True)
