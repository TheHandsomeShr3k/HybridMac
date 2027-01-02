# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Bedient das Fenster ohne Fenster (Click.swift und die anderen Click*.swift): jeder Klick mit dem echten Starter, aber an einem kleinen nachgebauten Mac mit
einem Scheinprogramm statt Wine. Liest auch, was die Seiten und die Menues zeigen, hier und auf anderen Macs. Baut dafuer die Quellen
der App, braucht also die Command Line Tools und ein paar Minuten: Jede Seite wird in vielen Groessen ausgelegt.
   /usr/bin/python3 -I -B test_fenster.py [Klasse]"""
import functools
import itertools
import json
import os
import re
import subprocess as sp
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import NAMEN, STARTER, WERKSTATT, bruecke_bauen, mac_bauen, platz_bauen, programm_bauen, redstone_legen, uebrig      # noqa: E402
from kern import fenster                                                         # noqa: E402
from kern.bildformat import SCHIRME                                              # noqa: E402
from kern.lauf import WIR                                                        # noqa: E402
from kern.optionen import AUSGABE, FORMATE, STANDARD                             # noqa: E402
from kern.orte import KLEINER, Orte                                              # noqa: E402
from kern.spiel import spielstand_ort                                            # noqa: E402
from kern.tasten import SCHALTER                                                 # noqa: E402
from test_optionen import MACS, mac, redstone_ordner                             # noqa: E402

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
if 'amd' in sys.argv:            # FSR 4 und Redstone von ihren Urhebern
    print(json.dumps(dict(v=1, art='question', id='amd', title=('Reinstall' if '--again' in sys.argv else 'Get')+' FSR 4 and AMD Redstone?', text='...', yes='Download', no='Not now', posten=[dict(id='amd-fsr4', was='x', woher='y', mb=0.8)])), flush=True)
    ja = sys.stdin.readline().strip() == 'yes'
    print(json.dumps(dict(v=1, art='done', text='FSR 4 and AMD Redstone are ready.' if ja else 'Nothing was downloaded.', setup=False)), flush=True)
    sys.exit(0)
if 'fsr4' in sys.argv:           # dasselbe fuer FSR 4: der Bau der Bruecken
    print(json.dumps(dict(v=1, art='step', text='Testing FSR 4 on this graphics chip')), flush=True)
    print(json.dumps(dict(v=1, art='done', text='FSR 4: '+' '.join(sys.argv[sys.argv.index('fsr4')+1:]), setup=False)), flush=True)
    sys.exit(0)
if 'report' in sys.argv and os.path.exists(buch) and 'report' in lesen():         # das Log hier ist zu kurz fuer einen echten Text
    b = lesen()
    merken(dict(b, answers=b['answers']+[['report', os.path.basename(sys.argv[sys.argv.index('report')+1]), sys.argv[sys.argv.index('--scene')+1]]]))
    print(json.dumps(b['report']), flush=True)
    sys.exit(0)
if {'room', 'start'} & {*sys.argv} and os.path.exists(buch) and 'open' in lesen():         # was neben dem Spiel offen ist, und was der Kern dazu hoerte (ClickMemory.swift)
    b = lesen()
    merken(dict(b, answers=b['answers']+[[w for w in sys.argv[1:] if w in ('room', '--never', 'start', '--warned', 'quit', 'anyway')]]))
    if b['open'] == 'old':
        if 'room' in sys.argv:
            sys.exit("starter.py: error: argument what: invalid choice: 'room'")
    else:
        os.environ['WINMAC_PRUEFUNG_OFFEN'] = b['open']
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
    for p in b.get('popups') or []:
        if p.get('log') == 'newest':            # das Log der Sitzung, die gerade zu Ende ging: Seinen Namen kennt vorher niemand
            p['log'] = z['logs']['list'][0]['name']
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
elif was == ['versions']:
    sagen('done', '', now='28 Dec 2026 · version 4', chosen='2026-12-28-2', missing='', versions=[
        dict(id='2026-12-28-3', title='28 Dec 2026 · version 3', text='The third.', cost='On this Mac', note='All stays.', shaders_again=False),
        dict(id='2026-12-28-2', title='28 Dec 2026 · version 2', text='The second.', cost='Built first, about 2 min', note='This Mac builds it first.', shaders_again=False)])
elif was == ['back', '2026-12-28-1']:
    sagen('done', 'You are back on version 1.', id='abc123')
elif was[0] == 'back':
    sagen('progress', 'Back to '+was[1], fertig=1, gesamt=2)
    try:
        time.sleep(30)
    except KeyboardInterrupt:
        sagen('note', 'Stopped.')
        sys.exit(130)
'''


def andere_macs():
    """Was das Fenster auf den Macs aus test_optionen.py bekommt, mit beiden Konsolen und jeder Ausgabe, mit und ohne privaten Ordner. Was dieselben Optionen
    zeigt, nur einmal. Dazu ein M1 und ein M4 Max mit AMDs Zwischenbildern: Dort steht der Hinweis dabei, dass es laenger dauert, und beim zweiten, dass es drei je echtem sind"""
    alle = (fenster.aufbauen(mac(name, privat=privat), dict(STANDARD, console=konsole, output=ausgabe))
            for name, privat, konsole, ausgabe in itertools.product(MACS, (True, False), 'xs', AUSGABE))
    alle = itertools.chain(alle, [fenster.aufbauen(mac('M5 Max 64'), dict(STANDARD, draw_distance=1.0))])        # dann steht auf der Karte World ein anderer Satz
    with tempfile.TemporaryDirectory() as d:
        ort = redstone_ordner(Path(d).resolve())
        mit = [fenster.aufbauen(mac(name, ordner=ort), dict(STANDARD, console=konsole, frame_generation='redstone', raytracing='off' if konsole == 's' else 'on', frame_multiplier='2' if konsole == 's' else '3'))
               for name, konsole in (('M1 16', 's'), ('M4 Max 48', 'x'))]
        return list({json.dumps(z['options']): json.dumps(z) for z in (*alle, *mit)}.values())


def mit_formaten():
    """Was den Reiter Picture lang macht, in jedem Bildformat: mit einem Programm, das sie kann, und einem breiten Schirm neben dem MacBook"""
    def zeigen(name, ort, **mehr):
        lage = mac(name, ordner=ort)
        lage.merker['bildformate'] = {'16x10', '21x9', '20x13'}
        return [json.dumps(fenster.aufbauen(lage, dict(STANDARD, aspect=k, **mehr))) for k in FORMATE]
    with tempfile.TemporaryDirectory() as d, mock.patch.dict(os.environ, {SCHIRME: 'built-in 1512x982;external 3440x1440'}):
        ort = redstone_ordner(Path(d).resolve())
        return [z for name, mehr in (('M5 Pro 24', {}), ('M5 Pro 24', dict(console='s', frame_generation='on')), ('M5 Pro 24', dict(output='1440p', inner='1472x828', frame_generation='on')),
                                     ('M1 16', dict(console='s', raytracing='off', frame_generation='redstone')), ('M4 Max 48', dict(frame_generation='redstone'))) for z in zeigen(name, ort, **mehr)]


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

    def test_das_schnellere_metalfx_hat_seine_zeile_nur_ohne_fsr4(self):
        """Mit FSR 4 tut die Option nichts. Der Kern nennt sie trotzdem, denn mit F10 zaehlt sie, und ohne diese Bedingung stuende sie grau in einem kleinen Fenster"""
        self.assertEqual((HIER.parent/'app/Cards.swift').read_text(encoding='utf-8').count('$0.id != "metalfx_direct" || $0.applies'), 1)

    def test_was_zu_redstone_gehoert_steht_bei_den_zwischenbildern(self):
        """3× und 4× und die Neural Engine: im Menue der Karte "Frame generation", nur mit AMD Redstone, und nicht noch einmal bei den Groessen: Dort steht jede Option, die `own` nicht nennt. Was es ist, sagt das Fragezeichen der Karte"""
        seiten, karten = ((HIER.parent/'app'/n).read_text(encoding='utf-8') for n in ('Pages.swift', 'Cards.swift'))
        for name in ('"redstone_neural"', '"frame_multiplier"'):
            self.assertIn(name, seiten[seiten.index('own = ['):seiten.index('var body', seiten.index('own = ['))])
        self.assertEqual((seiten.count('below: ["frame_multiplier", "redstone_neural"].compactMap(status.option)'), karten.count('below: below.filter(\\.applies))'), karten.count('inMenu: below.filter(\\.applies))'),
                          karten.count('Explained(options: [small] + inMenu)')), (1, 1, 1, 1))


@functools.lru_cache(None)
def uebersetzt():
    """(Das Fenster mit seinen Klicks als Programm, '' oder was daran nicht geht), einmal fuer alle Tests"""
    ordner = tempfile.TemporaryDirectory(prefix='.winmac-pruefung-', dir=Path.home()/'Library/Caches')
    unittest.addModuleCleanup(ordner.cleanup)
    w, quellen = Path(ordner.name).resolve(), [str(p) for p in (HIER.parent/'app').glob('*.swift') if p.name != 'App.swift']
    r = sp.run(['/usr/bin/xcrun', 'swiftc', '-swift-version', '6', '-parse-as-library', '-target', 'arm64-apple-macos15.0',
                '-module-cache-path', str(w/'cache'), '-o', str(w/'Click'), *quellen, *map(str, HIER.glob('Click*.swift'))], capture_output=True, text=True)
    return w/'Click', r.stderr[-4000:] if r.returncode else ''


class Klicks(unittest.TestCase):
    def klicken(self, *welche):
        """Alle Klicks, oder nur die mit diesem Namen (Click.swift, main)"""
        with tempfile.TemporaryDirectory(prefix='.winmac-pruefung-', dir=Path.home()/'Library/Caches') as d:
            w, (klick, fehler) = Path(d).resolve(), uebersetzt()
            self.assertEqual(fehler, '')
            pfade = mac_bauen(w/'mac')
            (w/'mac/hybrid/probe.exe').write_text('exe WINMAC_CLOCK_START WINMAC_DISTANCE_BLUR WINMAC_VIGNETTE WINMAC_RENDER_AT path as a Series S '+KLEINER+' WINMAC_FRAME_HZ_NOW WINMAC_FRAME_HZ_SHOWN WINMAC_HDR WINMAC_INPUT_FRESH')      # kennt auch die neuen Groessen, Bildraten und HDR
            so = w/'mac/hybrid/bruecke/aarch64-unix/winmac_metal.so'
            so.with_name('redstone-engine.dylib').touch()
            if 'shapes' in welche:          # heute kennt noch kein Programm ein anderes Bildformat
                with (w/'mac/hybrid/probe.exe').open('a') as f:
                    f.write(' WINMAC_PICTURE_ASPECT picture shape 16x10 picture shape 21x9')
            bruecke_bauen(so, namen=(*NAMEN, 'WINMAC_REDSTONE_NEURAL', 'WINMAC_FG_PICTURES', *(('WINMAC_PICTURE_ASPECT', 'picture shape: picture') if 'shapes' in welche else ())))
            if {'keys', 'controls'} & {*welche}:            # und noch keines eigene Tasten
                with (w/'mac/hybrid/probe.exe').open('a') as f:
                    f.write(' %s WINMAC_PAD_SETTINGS WINMAC_NATIVE_PADS WINMAC_MOUSE_SENS WINMAC_MOUSE_UPDOWN WINMAC_MOUSE_AIM' % SCHALTER)
            alles = json.loads(pfade.read_text())
            spiel = Path(alles.pop('spiel'))/alles.pop('spiel_exe')         # das Spiel waehlt erst der Klick
            pfade.write_text(json.dumps(alles))
            programm_bauen(w/'falsch.exe', laedt=('kernel32.dll',))
            for name, text in (('starter/starter.py', RUFEN % (str(HIER/'bausteine.py'), str(STARTER))), ('update/update.py', UPDATE)):
                (w/'repo/tools'/name).parent.mkdir(parents=True)
                (w/'repo/tools'/name).write_text(text)
            (w/'werkstatt.py').write_text(WERKSTATT)          # ClickNative.swift legt sie auf den nachgebauten Mac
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
            (w/'macs.jsonl').write_text('\n'.join(mit_formaten() if 'shapes' in welche else andere_macs()))
            r = sp.run([str(klick), str(w/'repo'), str(pfade), str(spiel), str(w/'falsch.exe'), str(w/'Andere Macs'), str(w/'heim/WinMac'), str(w/'Chapter 2.zip'), str(w/'macs.jsonl'), str(redstone_legen(w/'mit redstone')), *welche],
                       capture_output=True, text=True, timeout=600, env=dict(os.environ, HOME=str(w/'heim')))
            self.assertEqual(r.returncode, 0, r.stdout[-3000:]+r.stderr[-2000:])
            self.assertIn('everything works', r.stdout)
            if not welche:
                self.assertEqual({p.name: p.read_text() for p in (pfade.parent/'nur-lokal').iterdir()}, {'titel.toml': 'hier', 'schattenliste.txt': 'dort'})
            self.assertEqual(uebrig(w), [], 'still running after the test')
            print(r.stdout.count('ok     '), 'steps of the window work')


class Fenster(Klicks):
    def test_jeder_klick(self):
        self.klicken()


class ErstNative(Klicks):
    """Fuer sich, damit der lange Durchgang nicht noch laenger wird: Beide koennen gleichzeitig laufen"""
    def test_das_spiel_wartet_auf_make_native(self):
        self.klicken('native')


class Neustart(Klicks):
    """Auch fuer sich"""
    def test_nach_einem_update_macht_es_dem_neuen_platz(self):
        self.klicken('renewal')


class Gepaeck(Klicks):
    """Das Fenster vor dem Start, wenn der Speicher voll ist"""
    def test_es_passt_nicht_neben_das_was_offen_ist(self):
        self.klicken('memory')


class Bildwahl(Klicks):
    """Auch fuer sich: das Fenster mit den gezeichneten Schirmen"""
    def test_wie_das_bild_den_schirm_fuellt(self):
        self.klicken('shapes')


class Tastenwahl(Klicks):
    """Auch fuer sich: Welche Taste gedrueckt ist, wo sie liegt, was darauf steht, und was der Kern aus ihr macht"""
    def test_eine_handlung_auf_einer_anderen_taste(self):
        self.klicken('keys')


class Steuerung(Klicks):
    """Auch fuer sich: die Seite "Controls", mit dem echten Kern dahinter"""
    def test_jeder_knopf_tut_was_da_steht(self):
        self.klicken('controls')


class Groessen(Klicks):
    def test_jede_seite_passt_in_jedes_fenster(self):
        """Ein eigener Lauf, weil er lange dauert und von den anderen Klicks nichts braucht"""
        self.klicken('sizes')


class Zeichnungen(Klicks):
    """Auch fuer sich: die gezeichneten Controller und die Tastatur"""
    def test_jeder_knopf_ist_da_und_leuchtet(self):
        self.klicken('pads')


if __name__ == '__main__':
    unittest.main()
