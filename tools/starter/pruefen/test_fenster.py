# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Bedient das Fenster ohne Fenster (Click.swift, ClickPopups.swift): jeder Klick mit dem echten Starter, aber an einem kleinen nachgebauten Mac mit
einem Scheinprogramm statt Wine. Liest auch, was die Seiten und die Menues zeigen, hier und auf anderen Macs. Baut dafuer die Quellen
der App, braucht also die Command Line Tools und ein paar Minuten: Jede Seite wird in vielen Groessen ausgelegt.
   /usr/bin/python3 -I -B test_fenster.py [Klasse]"""
import itertools
import json
import os
import re
import subprocess as sp
import sys
import tempfile
import unittest
from pathlib import Path

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import STARTER, mac_bauen, platz_bauen, programm_bauen, uebrig      # noqa: E402
from kern import fenster                                                         # noqa: E402
from kern.lauf import WIR                                                        # noqa: E402
from kern.optionen import AUSGABE, STANDARD                                      # noqa: E402
from kern.orte import Orte                                                       # noqa: E402
from kern.spiel import spielstand_ort                                            # noqa: E402
from test_optionen import MACS, mac                                              # noqa: E402

# Das Drehbuch von ClickPopups.swift: welche Fenster der Kern zeigen will, und was er gehoert hat
BUCH = '''import json, os, subprocess, sys, time
buch = os.path.join(os.path.dirname(os.path.abspath(__file__)), '../../../popups.json')
def lesen():
    with open(buch) as f:
        return json.load(f)
def merken(b):
    with open(buch+'~', 'w') as f:
        json.dump(b, f)
    os.replace(buch+'~', buch)
'''
RUFEN = BUCH+'''
if 'setup' in sys.argv:          # das echte Einrichten wuerde wirklich laden und bauen
    print(json.dumps(dict(v=1, art='question', text='Setup needs to download this, once: ...', id='downloads')), flush=True)
    ja = sys.stdin.readline().strip() == 'yes'
    print(json.dumps(dict(v=1, art='done' if ja else 'you', text='Setup finished.' if ja else 'Nothing was downloaded.')), flush=True)
    sys.exit(0 if ja else 4)
if 'fsr4' in sys.argv:           # dasselbe fuer FSR 4: der Bau der Bruecken
    print(json.dumps(dict(v=1, art='step', text='Testing FSR 4 on this graphics chip')), flush=True)
    print(json.dumps(dict(v=1, art='done', text='FSR 4: '+' '.join(sys.argv[sys.argv.index('fsr4')+1:]), setup=False)), flush=True)
    sys.exit(0)
rufen = [sys.executable, '-I', '-B', '-S', '-u', %r, %r, *sys.argv[1:]]
if 'state' in sys.argv and os.path.exists(buch):         # nur die Fenster kommen aus dem Drehbuch, der Rest ist echt
    b = lesen()
    if '--popup' in rufen:
        i = rufen.index('--popup')
        kennung, knopf = rufen[i+1], rufen[i+3]
        del rufen[i:i+4]
        b['answers'].append([kennung, knopf])
        if not b['deaf']:
            b['popups'] = [p for p in b['popups'] if p['id'] != kennung]
        merken(b)
    z = json.loads(subprocess.run(rufen, stdout=subprocess.PIPE).stdout)
    for ort, name in ((z, 'popups'), (z['updates'], 'auto'), (z['updates'], 'note')):
        ort.pop(name, None)
        if name in b:
            ort[name] = b[name]
    print(json.dumps(dict(z, running=b['running'])), flush=True)
    sys.exit(0)
os.execv(rufen[0], rufen)
'''
# Antwortet wie tools/update/update.py, aber ohne Repo und ohne Bau
UPDATE = BUCH+'''
def sagen(art, text, **mehr): print(json.dumps(dict(mehr, v=1, art=art, text=text)), flush=True)
was = [w for w in sys.argv[1:] if not w.startswith('--')]
was = was[1:] if was[0].endswith('pfade.json') else was
if was[0] == 'auto':
    merken(dict(lesen(), auto=was[1] == 'on'))
    sagen('done', 'Saved.')
elif '--auto' in sys.argv:
    b = lesen()
    neu = [b['found']] if 'found' in b else []
    merken(dict(b, checks=b['checks']+1, popups=b['popups']+neu))
    if b['slow']:
        time.sleep(30)
    sagen('done', '', **(dict(state='new', subjects=['One']) if neu else dict(state='quiet')))
elif was == ['check']:
    if os.path.exists(buch) and 'found' in lesen():
        merken(dict(lesen(), popups=[lesen()['found']]))
    sagen('done', '2 new changes.', state='new', subjects=['One', 'Two'])
elif was == ['install']:
    sagen('question', 'May this load 22 MB from crates.io?')
    if sys.stdin.readline().strip() != 'yes':
        sagen('error', 'Nothing was downloaded.')
        sys.exit(1)
    sagen('confirm', 'Shaders have to be prepared again.', id='abc123')
elif was[0] == 'switch':
    sagen('done', 'switched', id=was[1])
elif was == ['back']:
    sagen('progress', 'Building', fertig=1, gesamt=2)
    try:
        time.sleep(30)
    except KeyboardInterrupt:
        sagen('note', 'Stopped.')
        sys.exit(130)
'''


def andere_macs():
    """Was das Fenster auf den Macs aus test_optionen.py bekommt, mit beiden Konsolen und jeder Ausgabe, mit und ohne privaten Ordner. Was dieselben Optionen
    zeigt, nur einmal"""
    alle = (fenster.aufbauen(mac(name, privat=privat), dict(STANDARD, console=konsole, output=ausgabe))
            for name, privat, konsole, ausgabe in itertools.product(MACS, (True, False), 'xs', AUSGABE))
    return {json.dumps(z['options']): json.dumps(z) for z in alle}.values()


class Quellen(unittest.TestCase):
    def test_kontrast(self):
        """Schrift braucht 4,5 : 1 gegen ihren Grund, ein Zeichen 3 : 1, gerechnet nach WCAG. Mit "Kontrast erhoehen" gelten die 3 : 1 auch fuer das,
        was sonst nur begleitet: Linien, leere Ringe und den Schalter mit seinem Knopf."""
        farben = {n: (hell, dunkel, hell2 or hell, dunkel2 or dunkel) for n, hell, dunkel, hell2, dunkel2 in re.findall(
            r'static var (\w+): Paint \{ Paint\(0x(\w{6}), 0x(\w{6})(?:, strong: \(0x(\w{6}), 0x(\w{6})\))?\) \}', (HIER.parent/'app/Look.swift').read_text(encoding='utf-8'))}

        def helligkeit(farbe):
            teile = [int(farbe[i:i+2], 16)/255 for i in (0, 2, 4)]
            return sum(f*(t/12.92 if t <= 0.04045 else ((t+0.055)/1.055)**2.4) for f, t in zip((0.2126, 0.7152, 0.0722), teile))

        def pruefen(mindestens, aussehen, **paare):
            for vorn, gruende in paare.items():
                for grund in gruende.split():
                    for i in aussehen:
                        tief, hoch = sorted((helligkeit(farben[vorn][i]), helligkeit(farben[grund][i])))
                        self.assertGreaterEqual((hoch+0.05)/(tief+0.05), mindestens, f'{vorn} auf {grund}, {("hell", "dunkel", "hell kraeftig", "dunkel kraeftig")[i]}')
        pruefen(4.5, range(4), text='ground card popover hover button buttonHover headButton headButtonHover chosen sky1', textSoft='ground card popover hover',
                onMain='main mainHover', ink='turn turnHover', onDanger='danger', onSticker='sticker')
        pruefen(3, range(4), on='ground card', onMark='on', good='card', danger='card', field='ground card track')
        pruefen(3, (2, 3), line='ground card', ring='ground card', off='card', knob='on off')

    def test_nichts_laeuft_von_selbst(self):
        """Neben dem Fenster laeuft das Spiel und braucht den ganzen Mac: nichts dreht sich und nichts zeichnet immer wieder neu, nur die Uhr (Text mit
        style: .timer) zaehlt."""
        for p in (HIER.parent/'app').glob('*.swift'):
            self.assertNotRegex(p.read_text(encoding='utf-8'), r'TimelineView|repeatForever|phaseAnimator|keyframeAnimator|symbolEffect|\bTimer\b|CADisplayLink|timerInterval', p.name)

    def test_farben_stehen_an_einem_ort(self):
        """Ein neues Aussehen ist eine Aenderung an Look.swift. Also waehlen die Bauteile und die Zeichnung selbst keine Farbe und keine Schrift."""
        for name in ('Controls.swift', 'Panels.swift', 'Seaside.swift'):
            self.assertNotRegex((HIER.parent/'app'/name).read_text(encoding='utf-8'), r'\.font\(\.|\.secondary\b|\.accentColor|Color\.(?!clear)|NSColor|0x[0-9A-Fa-f]{6}', name)

    def test_ohne_xcode(self):
        """Was nur mit Xcode zu uebersetzen ist, darf nicht hinein: Auf dem Zielmac liegen vielleicht nur die Command Line Tools."""
        for p in (HIER.parent/'app').glob('*.swift'):
            self.assertNotRegex(p.read_text(encoding='utf-8'), r'@State |@Entry|@Animatable|@Previewable|#Preview', p.name)

    def test_ring_der_tastatur(self):
        """`isFocused` ist in einem ButtonStyle immer falsch. Den Ring sieht nur, wer seinen Stil mit .push, .textLink oder Single(style:) setzt:
        Den Ring von macOS schaltet look() ab, und wer das Fenster ohne Maus bedient, wuesste sonst nicht, wo er ist."""
        for p in (HIER.parent/'app').glob('*.swift'):
            text = p.read_text(encoding='utf-8')
            self.assertNotIn(r'\.isFocused', text, p.name)
            self.assertEqual([z.strip() for z in text.splitlines() if re.search(r'\.buttonStyle\((?!Single\()[A-Z]', z) and '.menuStyle(.button)' not in z], [], p.name)

    def test_ein_log_geht_einmal_auf(self):
        """Das Ergebnis eines Benchmarks ist eine Seite, jedes andere Log ein Blatt. Das entscheidet nur OpenLog in Result.swift: Mit einem .sheet
        fuer dasselbe Log daneben ginge ein Ergebnis zweimal auf."""
        alles = ''.join(p.read_text(encoding='utf-8') for p in (HIER.parent/'app').glob('*.swift'))
        self.assertEqual((alles.count('.modifier(OpenLog())'), alles.count('$starter.openLog')), (1, 0))

    def test_fenster_gehen_von_selbst_auf(self):
        """Ohne diese eine Zeile am Hauptfenster ginge nie eines auf, und ohne die zwei Aufrufe (beim Oeffnen, und wenn das Fenster wieder nach vorn kommt) suchte
        niemand nach Neuem. Alles andere bliebe gruen, denn was dann geschieht, prueft ClickPopups.swift an einem eigenen Fenster."""
        alles = ''.join(p.read_text(encoding='utf-8') for p in (HIER.parent/'app').glob('*.swift'))
        self.assertEqual((alles.count('.modifier(OpenPopup())'), len(re.findall(r'(?<!func )\blookForUpdates\(\)', alles))), (1, 2))


class Fenster(unittest.TestCase):
    def test_jeder_klick(self):
        with tempfile.TemporaryDirectory(prefix='.winmac-pruefung-', dir=Path.home()/'Library/Caches') as d:
            w = Path(d).resolve()
            quellen = [str(p) for p in (HIER.parent/'app').glob('*.swift') if p.name != 'App.swift']
            r = sp.run(['/usr/bin/xcrun', 'swiftc', '-swift-version', '6', '-parse-as-library', '-target', 'arm64-apple-macos15.0',
                        '-module-cache-path', str(w/'cache'), '-o', str(w/'Click'), *quellen, *map(str, HIER.glob('Click*.swift'))], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stderr[-4000:])
            pfade = mac_bauen(w/'mac')
            (w/'mac/hybrid/probe.exe').write_text('exe WINMAC_CLOCK_START WINMAC_RENDER_AT WINMAC_FRAME_HZ_NOW WINMAC_HDR')      # kennt auch die neuen Groessen, Bildraten und HDR
            alles = json.loads(pfade.read_text())
            spiel = Path(alles.pop('spiel'))/alles.pop('spiel_exe')         # das Spiel waehlt erst der Klick
            pfade.write_text(json.dumps(alles))
            programm_bauen(w/'falsch.exe', laedt=('kernel32.dll',))
            for name, text in (('starter/starter.py', RUFEN % (str(HIER/'bausteine.py'), str(STARTER))), ('update/update.py', UPDATE)):
                (w/'repo/tools'/name).parent.mkdir(parents=True)
                (w/'repo/tools'/name).write_text(text)
            for ort, text in ((pfade.parent/'nur-lokal/titel.toml', 'hier'), (w/'Andere Macs/WinMac-Hybrid/nur-lokal/titel.toml', 'dort'), (w/'Andere Macs/WinMac-Hybrid/nur-lokal/schattenliste.txt', 'dort')):
                ort.parent.mkdir(parents=True, exist_ok=True)
                ort.write_text(text)
            fremd = w/'heim/WinMac/target/wineprefix-play/drive_c/users/player/AppData/Local/winmac/data'/spielstand_ort(spiel.parent)
            for name, titel in (('Slot0001', 'Chapter 1'), ('Settings', '')):
                platz_bauen(fremd, name, titel)
            platz_bauen(w/'Größe é', 'Slot0002', 'Chapter 2')
            run = Orte.lesen(pfade).laeufe/'20261224-100000-000001_Hybrid_1'       # in der allerersten Sitzung ging der Mac aus
            platz_bauen(run/'Spielkopie/prefix/drive_c/users/player/AppData/Local/winmac/data'/spielstand_ort(spiel.parent), 'Slot0001', 'Cut off')
            (run/'Start.json').write_text(json.dumps(dict(starter=WIR, wahl=dict(STANDARD, log='off'), command=['x'])))
            (run/'Spiel.log').write_text('cut off\n')
            sp.run(['/usr/bin/ditto', '-c', '-k', '--sequesterRsrc', '--keepParent', w/'Größe é', w/'Chapter 2.zip'], check=True)      # so packt der Finder
            (w/'macs.jsonl').write_text('\n'.join(andere_macs()))
            r = sp.run([str(w/'Click'), str(w/'repo'), str(pfade), str(spiel), str(w/'falsch.exe'), str(w/'Andere Macs'), str(w/'heim/WinMac'), str(w/'Chapter 2.zip'), str(w/'macs.jsonl')],
                       capture_output=True, text=True, timeout=600, env=dict(os.environ, HOME=str(w/'heim')))
            self.assertEqual(r.returncode, 0, r.stdout[-3000:]+r.stderr[-2000:])
            self.assertIn('everything works', r.stdout)
            self.assertEqual({p.name: p.read_text() for p in (pfade.parent/'nur-lokal').iterdir()}, {'titel.toml': 'hier', 'schattenliste.txt': 'dort'})
            self.assertEqual(uebrig(w), [], 'still running after the test')
            print(r.stdout.count('ok     '), 'steps of the window work')


if __name__ == '__main__':
    unittest.main()
