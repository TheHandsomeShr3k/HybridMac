# SPDX-License-Identifier: GPL-3.0-or-later
"""Bedient das Fenster ohne Fenster (Click.swift): jeder Klick mit dem echten Starter, aber an einem kleinen nachgebauten Mac mit
einem Scheinprogramm statt Wine. Baut dafuer die Quellen der App, braucht also die Command Line Tools und etwa 20 Sekunden.
   /usr/bin/python3 -I -B test_fenster.py [Klasse]"""
import json
import subprocess as sp
import sys
import tempfile
import unittest
from pathlib import Path

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import STARTER, mac_bauen, programm_bauen, uebrig      # noqa: E402

RUFEN = '''import os, sys
os.execv(sys.executable, [sys.executable, '-I', '-B', '-S', '-u', %r, %r, *sys.argv[1:]])
'''
# Antwortet wie tools/update/update.py, aber ohne Repo und ohne Bau
UPDATE = '''import json, sys, time
def sagen(art, text, **mehr): print(json.dumps(dict(mehr, v=1, art=art, text=text)), flush=True)
was = [w for w in sys.argv[1:] if not w.startswith('--')]
was = was[1:] if was[0].endswith('pfade.json') else was
if was == ['check']:
    sagen('done', '2 new changes.', state='new', subjects=['One', 'Two'])
elif was == ['install']:
    sagen('question', 'May this load 22 MB from crates.io?')
    if sys.stdin.readline().strip() != 'yes':
        sagen('error', 'Nothing was downloaded.')
        sys.exit(1)
    sagen('confirm', 'Shaders have to be prepared again.', id='abc123')
elif was[0] == 'switch':
    sagen('done', 'switched', id=was[1])
elif was == ['original', 'install']:
    sagen('progress', 'Building', fertig=1, gesamt=2)
    try:
        time.sleep(30)
    except KeyboardInterrupt:
        sagen('note', 'Stopped.')
        sys.exit(130)
'''


class Quellen(unittest.TestCase):
    def test_ohne_xcode(self):
        """Was nur mit Xcode zu uebersetzen ist, darf nicht hinein: Auf dem Zielmac liegen vielleicht nur die Command Line Tools."""
        for p in (HIER.parent/'app').glob('*.swift'):
            self.assertNotRegex(p.read_text(encoding='utf-8'), r'@State |@Entry|@Animatable|@Previewable|#Preview', p.name)


class Fenster(unittest.TestCase):
    def test_jeder_klick(self):
        with tempfile.TemporaryDirectory(prefix='.winmac-pruefung-', dir=Path.home()/'Library/Caches') as d:
            w = Path(d).resolve()
            quellen = [str(p) for p in (HIER.parent/'app').glob('*.swift') if p.name != 'App.swift']
            r = sp.run(['/usr/bin/xcrun', 'swiftc', '-swift-version', '6', '-parse-as-library', '-target', 'arm64-apple-macos15.0',
                        '-module-cache-path', str(w/'cache'), '-o', str(w/'Click'), *quellen, str(HIER/'Click.swift')], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stderr[-4000:])
            pfade = mac_bauen(w/'mac', 'hybrid', 'klassisch')
            alles = json.loads(pfade.read_text())
            spiel = Path(alles.pop('spiel'))/alles.pop('spiel_exe')         # das Spiel waehlt erst der Klick
            pfade.write_text(json.dumps(alles))
            programm_bauen(w/'falsch.exe', laedt=('kernel32.dll',))
            for name, text in (('starter/starter.py', RUFEN % (str(HIER/'bausteine.py'), str(STARTER))), ('update/update.py', UPDATE)):
                (w/'repo/tools'/name).parent.mkdir(parents=True)
                (w/'repo/tools'/name).write_text(text)
            r = sp.run([str(w/'Click'), str(w/'repo'), str(pfade), str(spiel), str(w/'falsch.exe')], capture_output=True, text=True, timeout=300)
            self.assertEqual(r.returncode, 0, r.stdout[-3000:]+r.stderr[-2000:])
            self.assertIn('everything works', r.stdout)
            self.assertEqual(uebrig(w), [], 'still running after the test')
            print(r.stdout.count('ok     '), 'steps of the window work')


if __name__ == '__main__':
    unittest.main()
