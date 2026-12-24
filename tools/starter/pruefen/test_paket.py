# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""HybridMac.dmg: baut es aus dem letzten Commit (app/package.sh), oeffnet es unsichtbar und sieht nach, was darin ist. Vor allem darf nichts
verraten, auf welchem Mac es entstand. Braucht die Command Line Tools und rund eine Minute. Mit einer Datei prueft es diese, statt eine zu bauen.
   /usr/bin/python3 -I -B test_paket.py [HybridMac.dmg]"""
import getpass
import hashlib
import json
import os
import plistlib
import re
import shutil
import struct
import subprocess as sp
import sys
import tempfile
import unittest
from pathlib import Path

HIER = Path(__file__).resolve().parent
REPO = HIER.parents[2]
APP = HIER.parent/'app'
DATEI = Path(sys.argv.pop(1)).resolve() if __name__ == '__main__' and sys.argv[1:] and sys.argv[1].endswith('.dmg') else None
# Loest den Verweis auf das Bild so auf wie der Finder und sagt, wo es liegt
VERWEIS = '''import Foundation
let record = FileHandle.standardInput.readDataToEndOfFile() as CFData
let bookmark = CFURLCreateBookmarkDataFromAliasRecord(nil, record).takeRetainedValue() as Data
var old = false
print(try URL(resolvingBookmarkData: bookmark, options: [.withoutUI, .withoutMounting], relativeTo: nil, bookmarkDataIsStale: &old).path)
'''


def lauf(*worte, **mehr):
    r = sp.run([str(w) for w in worte], capture_output=True, stdin=sp.DEVNULL if 'input' not in mehr else None, **mehr)
    if r.returncode:
        raise AssertionError('%s: %s' % (worte[0], (r.stdout+r.stderr).decode('utf-8', 'replace')[-2000:]))
    return r.stdout


def finder(b):
    """{(Name, Kennung): Inhalt} einer .DS_Store: ein Baum in Bloecken von 2 hoch n Byte, alles Weitere steht in app/package/window.py"""
    ort = struct.unpack('>I', b[8:12])[0]+4
    anzahl = struct.unpack('>I', b[ort:ort+4])[0]
    adressen = struct.unpack('>%dI' % anzahl, b[ort+8:ort+8+4*anzahl])
    p = ort+8+1024
    laenge = b[p+4]
    assert b[p+5:p+5+laenge] == b'DSDB'

    def block(i):
        o = (adressen[i] & ~31)+4
        return b[o:o+(1 << (adressen[i] & 31))]
    kopf, aus = struct.unpack('>5I', block(struct.unpack('>I', b[p+5+laenge:p+9+laenge])[0])[:20]), {}
    assert kopf[1] == 0                                                  # nur ein Blatt
    x, p = block(kopf[0]), 8
    for _ in range(struct.unpack('>I', x[4:8])[0]):
        n = struct.unpack('>I', x[p:p+4])[0]
        name, p = x[p+4:p+4+2*n].decode('utf-16-be'), p+4+2*n
        kennung, art, p = x[p:p+4].decode(), x[p+4:p+8], p+8
        if art == b'blob':
            n, p = struct.unpack('>I', x[p:p+4])[0], p+4
        else:
            n = 4
        aus[name, kennung], p = x[p:p+n], p+n
    assert len(aus) == kopf[2]
    return aus


@unittest.skipUnless(sys.platform == 'darwin', 'only on a Mac')
class Paket(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        ort = tempfile.TemporaryDirectory(prefix='.winmac-pruefung-', dir=Path.home()/'Library/Caches')
        cls.addClassCleanup(ort.cleanup)
        cls.w = Path(ort.name).resolve()
        cls.sagt = [] if DATEI else lauf(APP/'package.sh', cls.w/'out').decode().splitlines()
        cls.dmg = DATEI or cls.w/'out/HybridMac.dmg'
        cls.volume = cls.w/'volume'
        cls.volume.mkdir()
        lauf('/usr/bin/hdiutil', 'attach', '-quiet', '-readonly', '-nobrowse', '-noautoopen', '-mountpoint', cls.volume, cls.dmg)
        cls.addClassCleanup(lauf, '/usr/bin/hdiutil', 'detach', '-quiet', '-force', cls.volume)
        cls.app = cls.volume/'HybridMac.app'

    def test_inhalt(self):
        self.assertEqual(sorted(p.name for p in self.volume.iterdir() if p.name != '.Trashes'), ['.DS_Store', '.background', 'Applications', 'HybridMac.app'])
        self.assertEqual(os.readlink(self.volume/'Applications'), '/Applications')
        self.assertEqual(sorted(p.relative_to(self.app).as_posix() for p in self.app.rglob('*') if p.is_file()), [
            'Contents/Info.plist', 'Contents/MacOS/HybridMac', 'Contents/Resources/WinMac.icns', 'Contents/Resources/downloads.json', 'Contents/_CodeSignature/CodeResources'])
        plist = plistlib.loads((self.app/'Contents/Info.plist').read_bytes())
        self.assertEqual((plist['CFBundleIdentifier'], 'WinMacRepo' in plist), ('local.winmac-hybrid.starter', False))      # daran erkennt sich die App: Sie installiert nur
        liste = json.loads((self.app/'Contents/Resources/downloads.json').read_text())['posten']
        self.assertGreater(len(liste), 5)
        self.assertTrue(all(x['mb'] > 0 and x['was'] and x['woher'] for x in liste))
        if not DATEI:
            self.assertEqual(self.sagt, [str(self.dmg), hashlib.sha256(self.dmg.read_bytes()).hexdigest()])

    def test_unterschrift(self):
        """Ohne heile Unterschrift hiesse es "damaged", und dann hilft auch "Open Anyway" nicht. So heisst es nur, dass Apple sie nicht kennt"""
        lauf('/usr/bin/codesign', '--verify', '--strict', '--deep', self.app)
        kopie = self.w/'copy/HybridMac.app'
        kopie.parent.mkdir()
        lauf('/usr/bin/ditto', self.app, kopie)                              # wie beim Ziehen in Programme, mit der Marke jedes Downloads
        lauf('/usr/bin/xattr', '-w', 'com.apple.quarantine', '0081;00000000;Browser;', kopie)
        lauf('/usr/bin/codesign', '--verify', '--strict', '--deep', kopie)
        r = sp.run(['/usr/sbin/spctl', '--assess', '--type', 'execute', '-vv', str(kopie)], capture_output=True, text=True)      # fragt nur, oeffnet nichts
        self.assertIn('rejected', r.stderr)
        self.assertNotRegex(r.stderr, 'resource|invalid|modified|damaged|altered')

    def test_nichts_privates(self):
        """Kein Benutzer, kein Computername, kein Ordner dieses Macs: nicht in den Dateien, nicht in ihren Merkmalen und nicht dazwischen"""
        woerter = {getpass.getuser(), Path.home().name, lauf('/usr/bin/id', '-F').decode().strip(), *lauf('/usr/bin/id', '-F').decode().split()}
        woerter |= {sp.run(['/usr/sbin/scutil', '--get', n], capture_output=True, text=True).stdout.strip() for n in ('ComputerName', 'LocalHostName', 'HostName')}
        suche = {b'/Users/', b'/home/', b'/private/', b'/var/folders/', *(w.encode() for w in woerter if len(w) > 3)}
        suche |= {w.decode().encode(c) for w in suche for c in ('utf-16-le', 'utf-16-be')}
        muster = re.compile(b'|'.join(re.escape(w) for w in sorted(suche)), re.I)

        def sauber(wo, inhalt):
            x = muster.search(inhalt)
            self.assertIsNone(x, '%s: %r' % (wo, inhalt[max(0, x.start()-60):x.end()+60]) if x else '')
        roh = self.w/'raw'
        lauf('/usr/bin/hdiutil', 'convert', '-quiet', self.dmg, '-format', 'UDTO', '-o', roh)      # das ganze Abbild unverpackt, auch was keine Datei ist
        inhalt = roh.with_suffix('.cdr').read_bytes()
        self.assertIn(b'local.winmac-hybrid.starter', inhalt)                             # wirklich unverpackt
        sauber('image', inhalt)
        sauber('file', self.dmg.read_bytes())
        for p in [self.volume, *self.volume.rglob('*')]:
            sauber(p.name, p.name.encode()+lauf('/usr/bin/xattr', '-l', '-s', p)+(p.read_bytes() if p.is_file() else b''))
        self.assertTrue(muster.search(str(Path.home()).encode('utf-16-be')))              # und die Suche findet ueberhaupt etwas

    def test_fenster(self):
        """Der Finder findet darin die zwei Symbole, ihren Platz und das Bild dahinter"""
        z = finder((self.volume/'.DS_Store').read_bytes())
        self.assertEqual({n: struct.unpack('>II', x[:8]) for (n, k), x in z.items() if k == 'Iloc'}, {'Applications': (480, 165), 'HybridMac.app': (180, 165)})
        fenster, ansicht = plistlib.loads(z['.', 'bwsp']), plistlib.loads(z['.', 'icvp'])
        self.assertEqual((fenster['ShowToolbar'], fenster['ShowSidebar'], ansicht['arrangeBy'], ansicht['backgroundType']), (False, False, 'none', 2))
        (self.w/'alias.swift').write_text(VERWEIS)
        lauf('/usr/bin/xcrun', 'swiftc', '-suppress-warnings', '-module-cache-path', self.w/'cache', '-o', self.w/'alias', self.w/'alias.swift')
        bild = Path(lauf(self.w/'alias', input=ansicht['backgroundImageAlias']).decode().strip())
        self.assertEqual(bild, self.volume/'.background/steps.tiff')
        groesse = lauf('/usr/bin/sips', '-g', 'pixelWidth', '-g', 'dpiWidth', bild).decode()
        self.assertIn('pixelWidth: 1100', groesse)

    def test_wird_ersetzt(self):
        """Die geladene App liegt in "Programme". Die hier gebaute nimmt ihren Platz ein, es bleibt bei einer"""
        programme, repo, d = self.w/'Applications', self.w/'repo', self.w
        programme.mkdir()
        lauf('/usr/bin/ditto', self.app, programme/'HybridMac.app')
        (repo/'tools/starter/app').mkdir(parents=True)
        shutil.copy(APP/'applications.sh', repo/'tools/starter/app')
        (repo/'tools/starter/app/build.sh').write_text('''#!/bin/sh
cd "${0%/*}/../../.." && mkdir -p aus/HybridMac.app/Contents && cd aus/HybridMac.app/Contents && plutil -create xml1 Info.plist &&
plutil -insert CFBundleIdentifier -string local.winmac-hybrid.starter Info.plist && plutil -insert WinMacRepo -string "${PWD%/aus/*}" Info.plist
''')
        (repo/'tools/starter/app/build.sh').chmod(0o755)
        sagt = lauf('/bin/zsh', repo/'tools/starter/app/applications.sh', env=dict(PATH='/usr/bin:/bin', HOME=str(d/'home'), WINMAC_HYBRID_APPS=str(programme))).decode().splitlines()
        self.assertEqual(sagt, ['HybridMac is in your Applications folder. Open it there from now on.', str(programme/'HybridMac.app')])
        self.assertEqual([p.name for p in programme.iterdir()], ['HybridMac.app'])
        self.assertEqual(plistlib.loads((programme/'HybridMac.app/Contents/Info.plist').read_bytes())['WinMacRepo'], str(repo))
        self.assertFalse((repo/'aus/HybridMac.app').exists())


if __name__ == '__main__':
    unittest.main()
