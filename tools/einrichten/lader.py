# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Das kleine Startprogramm fuer das eigene ARM64-Wine der Hybrid-Fassung.

Ein natives Programm darf Apples Uebersetzer fuer x86-64 (CrossArchitecture) nur benutzen, wenn Apple es ihm erlaubt hat: Die Berechtigung
com.apple.developer.cross-architecture-support gilt nur mit einer Unterschrift und einem Profil, die Apple einem Entwickler ausstellt. Dieses
eine Programm laesst sich darum nicht auf jedem Mac selbst bauen. MetalSharp Wine veroeffentlicht eines, unterschrieben und von Apple
beglaubigt. Es ist Wines eigener Starter (LGPL 2.1 oder neuer, siehe NOTICE). Setup nimmt es genau so, wie es ist: Hier wird nichts neu
unterschrieben und nichts ausgefuehrt.

Die Ausgabe ist 1,6 GB gross, gebraucht werden sechs Dateien mit zusammen 4 MB. Geladen werden darum nur das Inhaltsverzeichnis des
Archivs und diese sechs Stuecke, zusammen rund 7 MB (gemessen am 24.12.2026: 6,6 MB)."""
import hashlib
import http.client
import io
import lzma
import os
import shutil
import subprocess as sp
import time
import urllib.error
import urllib.request
import zipfile
import zlib
from pathlib import Path

NAME, QUELLE = 'MetalSharp Wine 16.0', 'github.com/metalsharp/MetalSharp-Wine'
ADRESSE = 'https://'+QUELLE+'/releases/download/v16.0/MetalSharp-Wine-16.0-arm64.zip'
INNEN = 'MetalSharp-Wine.app/Contents/lib/wine/aarch64-unix/wine.app/'
LADEN_MB = 7
TEAM = 'TQK8H7V7RP'                                                  # Apples Kennung des Entwicklers, der es unterschrieben hat
BERECHTIGUNG = 'com.apple.developer.cross-architecture-support'
# Genau diese sechs Dateien, sonst nichts: {Name: (Byte, SHA-256)}. Fest eingetragen, damit eine ausgetauschte Ausgabe auffaellt.
DATEIEN = {
    'Contents/Info.plist': (1095, '53bbeb823e08344351143e2a35d034ec75b131739fc97c9b0c162f4e4ffe8191'),
    'Contents/MacOS/wine': (70240, '54c2fb2d1f40400f73ce79fe9da3dd37c59df0ecb1992c07078b377adc7a7a66'),
    'Contents/Resources/Assets.car': (3883480, '73de7669edbb7a26c54e6cec477d9d662976f3d9536437fc694b71095197e385'),
    'Contents/Resources/MetalSharp-Wine.icns': (95228, '4dd2c490c2208c80fafe1143f62042e96794cbae3296ca44adb378999ad1861f'),
    'Contents/_CodeSignature/CodeResources': (2835, 'c704ccf29a81dce8a3e4cc061868a4e35d3610969d69c1a283abf62b50eaef0c'),
    'Contents/embedded.provisionprofile': (12503, '033cb4f242f1326191ab10522f0e1de3c545b42122b196cc77908d96a5f52dd5'),
}
PROGRAMM = 'Contents/MacOS/wine'
VERSUCHE = 4


class Fehler(Exception):
    """Ein Grund in einem Satz, der so angezeigt werden kann."""


def pruefen(app):
    """'' = genau das veroeffentlichte Startprogramm, unveraendert und gueltig unterschrieben. Sonst der Grund."""
    app = Path(app)
    if app.is_symlink() or not app.is_dir():
        return 'it is not there'
    da = {p.relative_to(app).as_posix(): p for p in app.rglob('*') if p.is_symlink() or not p.is_dir()}
    if set(da) != set(DATEIEN) or any(p.is_symlink() for p in da.values()):
        return 'it has other files in it than the published one'
    for name, (_, soll) in DATEIEN.items():
        if hashlib.sha256(da[name].read_bytes()).hexdigest() != soll:
            return '%s is not the published file (wrong checksum)' % name
    if not os.access(app/PROGRAMM, os.X_OK):
        return 'it may not be started'
    r = codesign('--verify', '--deep', '--strict', app)
    if r.returncode:
        return 'its signature is not valid (%s)' % (r.stderr.strip()[-160:] or 'code %d' % r.returncode)
    if 'TeamIdentifier='+TEAM not in codesign('-d', '-vv', app).stderr.split():
        return 'it is signed by somebody else'
    if BERECHTIGUNG not in codesign('-d', '--entitlements', '-', '--xml', app).stdout:
        return "it lacks Apple's permission to run x86-64 code"
    return ''


def codesign(*worte):
    try:
        return sp.run(['/usr/bin/codesign', *map(str, worte)], capture_output=True, text=True, errors='replace', env=dict(PATH='/usr/bin:/bin', LC_ALL='C'), timeout=60)
    except (OSError, sp.SubprocessError) as e:
        return sp.CompletedProcess(worte, 127, '', str(e))


def finden(*orte):
    """Das Startprogramm, wenn es schon auf diesem Mac liegt und in Ordnung ist. So fragt ein Update nicht noch einmal danach."""
    return next((o for o in map(Path, orte) if not pruefen(o)), None)


class Fern(io.RawIOBase):
    """Eine Datei im Netz, lesbar wie eine auf der Platte. Geladen wird nur, was jemand liest."""

    def __init__(self, adresse):
        self.anfang, self.adresse = adresse, adresse
        self.ort = self.geladen = 0
        self.groesse = int(self.frage(method='HEAD')[1])

    def frage(self, von=None, bis=None, method='GET'):
        """(Inhalt, Laenge laut Server). Reisst die Verbindung, wird dasselbe Stueck noch einmal geholt."""
        kopf = {} if von is None else {'Range': 'bytes=%d-%d' % (von, bis)}
        for versuch in range(VERSUCHE):
            try:
                with urllib.request.urlopen(urllib.request.Request(self.adresse, headers=kopf, method=method), timeout=30) as a:
                    self.adresse = a.geturl()                        # GitHub leitet auf seinen Speicher weiter
                    if von is None:
                        return b'', a.headers['Content-Length'] or 0
                    if a.status != 206:                              # sonst kaeme das ganze Archiv
                        raise Fehler('The server does not send single parts of the archive.')
                    d = a.read(bis-von+1)
                    if len(d) == bis-von+1:
                        return d, len(d)
            except (OSError, http.client.HTTPException) as e:        # auch HTTP-Fehler, Zeitueberschreitungen und Antworten, die keine sind
                if versuch+1 == VERSUCHE:
                    raise Fehler('%s could not be loaded: %s' % (NAME, getattr(e, 'reason', None) or e)) from e
            self.adresse = self.anfang                               # die Adresse des Speichers gilt nur kurze Zeit
            time.sleep(versuch)
        raise Fehler('%s could not be loaded: the connection was cut off again and again.' % NAME)

    def readable(self):
        return True

    def seekable(self):
        return True

    def tell(self):
        return self.ort

    def seek(self, ort, von=io.SEEK_SET):
        self.ort = max(0, ort+(0 if von == io.SEEK_SET else self.ort if von == io.SEEK_CUR else self.groesse))
        return self.ort

    def readinto(self, puffer):
        n = min(len(puffer), self.groesse-self.ort)
        if n <= 0:
            return 0
        puffer[:n] = self.frage(self.ort, self.ort+n-1)[0]
        self.ort += n
        self.geladen += n
        return n


def holen(ziel, fern=None):
    """Laedt die sechs Dateien nach `ziel` (…/wine.app). Erst geprueft bekommt der Ordner seinen Namen. Rueckgabe: geladene Byte."""
    ziel = Path(ziel)
    wird = ziel.with_name(ziel.name+'.wird')
    shutil.rmtree(wird, ignore_errors=True)
    try:
        f = fern or Fern(ADRESSE)
        with zipfile.ZipFile(io.BufferedReader(f, 1 << 18)) as z:
            da = {i.filename[len(INNEN):]: i for i in z.infolist()
                  if i.filename.startswith(INNEN) and not i.is_dir() and not i.filename.rsplit('/', 1)[-1].startswith('._')}      # ohne Begleitdateien des Finders
            if {n: i.file_size for n, i in da.items()} != {n: b for n, (b, _) in DATEIEN.items()}:
                raise Fehler('%s was published again with other files in it. Setup does not use it.' % NAME)
            for name in DATEIEN:                                     # nur unsere eigenen Namen, nie einer aus dem Archiv
                p = wird/name
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_bytes(z.read(da[name]))
                p.chmod(0o755 if name == PROGRAMM else 0o644)
        grund = pruefen(wird)
        if grund:
            raise Fehler('The start program of %s is not used: %s.' % (NAME, grund))
        shutil.rmtree(ziel, ignore_errors=True)
        wird.rename(ziel)
        return f.geladen
    except (zipfile.BadZipFile, zlib.error, lzma.LZMAError, OSError, EOFError, RuntimeError, ValueError) as e:       # beschaedigt oder etwas ganz anderes; RuntimeError: verschluesselt, unbekannt gepackt
        raise Fehler('%s could not be read: %s' % (NAME, e)) from e
    finally:
        shutil.rmtree(wird, ignore_errors=True)
