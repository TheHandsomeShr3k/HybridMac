# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Steht zu jeder Option des Starters der genannte Schalter wirklich an der genannten Stelle im Quelltext? Und kommt jeder
Schalter, den der Starter setzt, im Quelltext vor?   /usr/bin/python3 -I -B test_belege.py"""
import json
import re
import subprocess as sp
import sys
import tempfile
import unittest
from pathlib import Path

STARTER = Path(__file__).resolve().parents[1]
REPO = STARTER.parents[1]
sys.path.insert(0, str(STARTER))
from kern import nachher, optionen as o, profile, umgebung as u, wache  # noqa: E402
from kern.lage import Lage                                      # noqa: E402
from kern.orte import SCHUTZ, Orte                              # noqa: E402

# Diese liest nicht unser Programm, sondern macOS, Wine, SDL, die C-Bibliothek oder unser umgebauter Tontreiber.
FREMD = re.compile(r'(?:HOME|USER|LOGNAME|PATH|TMPDIR|LANG|LC_\w+|TERM|SHELL|MTL_\w+|METAL_\w+|SDL_\w+|WINE\w*|CX_\w+|ROSETTA_\w+|'
                   r'RUST_\w+|RAYON_NUM_THREADS|WINMAC_TON_\w+|__CF\w+|MVK_\w+|D3DM_\w+|CA_\w+)$')


KOMMT_NOCH = 'fn render_at' not in (REPO/o.HOOKS).read_text(encoding='utf-8')      # die Seite des Programms zu WINMAC_RENDER_AT


def lesen(*ordner, endung=''):
    dateien = [p for d in ordner for p in (REPO/d).rglob('*'+endung) if p.is_file() and p.stat().st_size < 2**24]
    return '\n'.join(p.read_text(encoding='utf-8', errors='replace') for p in dateien)


class Belege(unittest.TestCase):
    def test_jede_stelle_gibt_es(self):
        fehlt = []
        for x in o.OPTIONEN:
            self.assertTrue(x.belege, x.id)
            for b in x.belege:
                if b.stelle == 'fn render_at' and KOMMT_NOCH:
                    print('hooks.rs has no render_at yet, not checked: '+b.schalter)
                    continue
                p = REPO/b.datei
                text = p.read_text(encoding='utf-8', errors='replace') if p.is_file() else ''
                fehlt += ['%s: "%s" is not in %s' % (x.titel, wort, b.datei) for wort in (b.stelle, b.schalter) if wort and wort not in text]
        self.assertEqual(fehlt, [])

    def test_jeder_gesetzte_schalter_steht_im_quelltext(self):
        """Ein Schalter, den niemand liest, waere eine leere Versprechung."""
        text = lesen('apps', 'crates', endung='.rs')+lesen('tools/macos', 'tools/hybrid', 'tools/wine')
        gesetzt = set()
        for familie, gb in ((1009, 16), (1010, 24)):
            lage = Lage(Orte({}, Path('/nirgends')), dict(geraet=dict(familie=familie, ram_gib=gb), optionen={}))
            for wahl in (dict(o.STANDARD, log='on', log_level='high'), profile.anwenden('max', o.STANDARD),
                         dict(o.STANDARD, console='s', fsr4='off', raytracing='off', sharpness=50, controller='xbox'),
                         dict(o.STANDARD, output='4k', inner='1920x1080', frame_rate='60')):
                gesetzt |= set(u.bauen(wahl, lage)[0])
        # Manche Namen setzt der Quelltext zusammen (WINMAC_ + Rest)
        offen = sorted(n for n in gesetzt if not FREMD.fullmatch(n) and n not in text and n.replace('WINMAC_', '', 1) not in text)
        # Dateien des Originals, die erst das Einrichten holt. Bis dahin nennt die Liste, welcher Schalter darin gelesen wird.
        geholt = ' '.join(x.get('why', '') for x in json.loads((REPO/'tools/einrichten/original.json').read_text(encoding='utf-8')) if not (REPO/x['path']).is_file())
        spaeter = [n for n in offen if n in geholt]
        offen = [n for n in offen if n not in spaeter and not (n == 'WINMAC_RENDER_AT' and KOMMT_NOCH)]
        print('%d switches checked, not found in the source: %s%s' % (
            len(gesetzt), ', '.join(offen) or 'none', '; in files that Setup gets first: '+', '.join(spaeter) if spaeter else ''))
        self.assertEqual(offen, [])

    def test_schutz_steht_in_der_bruecke(self):
        text = lesen('tools/macos', endung='metal-bridge.sh')
        self.assertEqual([n for n in (*SCHUTZ, *u.WEITER, 'WINMAC_SHADER_HINWEIS', *(z.decode() for z in (wache.URTEILT, wache.WEITER, wache.OHNE_STRAHLEN))) if n not in text], [])
        self.assertIn('WINMAC_M4_ERHOLUNG', lesen('crates/winmac-gpu/src/metal', endung='recovery.rs'))

    def test_jeder_kartenfehler_kommt_an(self):
        """Scheitert Arbeit an der Grafikkarte, steht es im Protokoll, sonst merken Notbremse und Wache nichts davon, und das Bild bleibt einfach stehen.
        Geprueft wird jede Stelle der Bruecke, an der sie Arbeit abgibt."""
        text = (REPO/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8')

        def block(ab):
            tief = 0
            for k in range(text.index('{', ab), len(text)):
                tief += (text[k] == '{')-(text[k] == '}')
                if not tief:
                    return text[ab:k+1]
        rumpf = lambda name: block(re.search(r'(?m)^static void %s\([^;{]*\)\s*\{' % name, text).start())
        stumm, stellen = [], [*re.finditer(r'\[(\w*(?:cb\w*|commands)) commit\]|\[\w*queue commit:', text)]
        for m in stellen:
            name = m[1] or 'co'
            neu = [h.start() for h in re.finditer(r'\b%s = \[(?:\w+ commandBuffer|MTL4CommitOptions new)|\b_pre_cb = commands' % name, text[:m.start()])]
            ab = neu[-1] if neu else 0          # ab hier gehoert alles zu genau diesem Auftrag
            sagt = ''.join(block(h.start()) for h in re.finditer(r'\[%s add(?:Completed|Feedback)Handler:' % name, text) if ab < h.start() < m.start())
            sagt += rumpf('tm_alt') if re.search(r'\btm_alt\(%s,' % name, text[ab:m.start()]) else ''
            if 'report_error(' not in sagt and 'failed: code' not in sagt and 'hf_fehler(' not in sagt:
                stumm.append('line %d: %s' % (text.count('\n', 0, m.start())+1, m[0]))
        self.assertEqual(stumm, [])
        self.assertGreater(len(stellen), 10)

    def test_metalfx_steht_im_protokoll(self):
        """Beide Wege der Bruecke sagen es, wenn sie den Hochrechner anlegen, und mit den Worten, die der Starter nach dem Spiel sucht."""
        text = (REPO/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8')
        self.assertEqual(len(re.findall(r'mfx_temporal = \[md newTemporalScalerWithDevice:device\]', text)), len(re.findall(r'say_mfx_temporal\(auto_exp, dyn_res\);', text)))
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)/'Spiel.log'
            p.write_text(re.search(r'"(winmac_metal: MetalFX temporal scaler created .*?) \(cfmt', text)[1].replace('%lu', '1280')+'\n')
            self.assertEqual(nachher.belege(p, o.STANDARD)[1]['skalierer'], 'MetalFX')

    def test_controller_steht_im_protokoll(self):
        """Das Programm sagt, welchen Weg der Controller nimmt, mit den Worten, die der Starter nach dem Spiel sucht. Nimmt der direkte Weg jeden, nennt es keinen DualSense"""
        zeilen = re.findall(r'Choice::(\w+)( if pads == MetalPads::Any)? => tracing::info!\("(controller: [^"]*)"\)', (REPO/o.PADWAHL).read_text(encoding='utf-8'))
        self.assertEqual([(wahl, bool(jeder)) for wahl, jeder, _ in zeilen], [('DualSense', True), ('DualSense', False), ('Xbox', False), ('Auto', False)])
        self.assertEqual(['DualSense' in text for _, _, text in zeilen[:2]], [False, True])
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)/'Spiel.log'
            for wahl, _, text in zeilen:
                p.write_text(text+'\n')
                self.assertEqual([nachher.belege(p, dict(o.STANDARD, controller=c))[0]['controller'] for c in ('dualsense', 'xbox')], [wahl == 'DualSense', wahl == 'Xbox'], text)

    def test_groesse_und_bildrate_im_protokoll(self):
        """Nach dem Spiel steht da, ob es wirklich in der gewaehlten Groesse lief und ob die Grenze der Bildrate gestiegen ist. Mit 30 fragt niemand danach"""
        gross = dict(o.STANDARD, output='4k', inner='1920x1080', frame_rate='60')
        aus, fsr = "resolution     on: the title's output is 3840x2160 (WINMAC_OUTPUT, built in)\n", 'winmac_fsr4: first FSR 4 frame encoded in the frame %s -> 3840x2160\n'
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)/'Spiel.log'
            for text, soll in ((aus+fsr % '1920x1080'+'INFO winmac_gpu::frame: frame interval raised interval=16ms\n', (True, True, True)),
                               (aus+fsr % '2560x1440', (True, False, False)), (aus, (True, None, False))):
                p.write_text(text)
                ja = nachher.belege(p, gross)[0]
                self.assertEqual(tuple(ja.get(n) for n in ('output', 'inner', 'frame_rate')), soll, text)
            self.assertNotIn('frame_rate', nachher.belege(p, o.STANDARD)[0])

    def test_hdr_steht_im_protokoll(self):
        """Nach dem Spiel steht da, ob es HDR gab, und wenn nicht, warum: mit den Worten der Bruecke. Ohne die Option fragt niemand danach"""
        text, an = (REPO/'tools/metal/bridge/hdr.h').read_text(encoding='utf-8'), dict(o.STANDARD, hdr='on')
        self.assertIn('"winmac_metal: HDR: off, %s\\n"', text)
        self.assertRegex(text, r'"winmac_metal: HDR: the window takes %s\\n", wide \? "linear light in 16 bits')
        ja = 'winmac_metal: HDR: the window takes linear light in 16 bits (BT.2020, 1.0 is white)\n'
        nein = 'winmac_metal: HDR: off, %s\n'
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)/'Spiel.log'
            for inhalt, soll in ((ja, (True, '')), (nein % 'the screen did not answer'+ja, (True, '')), ('x\n', (False, 'the game kept its usual picture')),
                                 (nein % 'the screen did not answer'+nein % 'the screen shows less than twice white', (False, 'the screen shows less than twice white'))):
                p.write_text(inhalt)
                belegt, mehr = nachher.belege(p, an)
                self.assertEqual((belegt['hdr'], mehr['kein_hdr']), soll, inhalt)
            belegt, mehr = nachher.belege(p, {n: w for n, w in o.STANDARD.items() if n != 'hdr'})
            self.assertFalse('hdr' in belegt or 'kein_hdr' in mehr)

    def test_zwischenbilder_nur_auf_wunsch(self):
        """Das Menue im Spiel (F10) bietet beide Schalter an, aber von sich aus sind Zwischenbilder ueberall aus: im Startskript, in der Bruecke und im Starter.
        Die Tests in options.rs und settings.rs laufen nur unter Wine (tools/macos/test-wine.sh), dieser jedes Mal."""
        text = (REPO/'crates/winmac-hle/src/settings/options.rs').read_text(encoding='utf-8')
        menue = text[text.index('pub const SETTINGS'):text.index('#[cfg(test)]')]
        for schluessel in ('frame_counter', 'frame_generation', 'frame_generation_cleanup'):
            self.assertIn('key: "%s"' % schluessel, menue)
        self.assertIn('not faster', menue)
        self.assertNotRegex(menue, r'(?i)double|twice the')
        start = (REPO/'tools/macos/play-main-mac.sh').read_text(encoding='utf-8')
        self.assertRegex(start, r'(?m)^ +d WINMAC_METALFX_FG 0$')
        r = sp.run(['/bin/sh', REPO/'tools/macos/tests/frame-generation-defaults.sh'], capture_output=True, text=True)
        self.assertEqual((r.returncode, r.stdout.strip()), (0, 'frame generation defaults: ok'), r.stderr)

    def test_startskript_vor_macos_27_2(self):
        """play-main-mac.sh startet immer das x86-Wine und haelt dort einzelne 4-KiB-Seiten mit WINMAC_WATCH_SUBPAGES aus, weil Rosetta vor macOS 27.2 daran abbricht. Wer den Schalter selbst setzt, behaelt ihn."""
        with tempfile.TemporaryDirectory() as d:
            for name, text in (('play-main-mac.sh', (REPO/'tools/macos/play-main-mac.sh').read_text(encoding='utf-8')),
                               ('winmac.sh', '#!/bin/sh\necho "$WINMAC_WATCH_SUBPAGES"\n'), ('sw_vers', '#!/bin/sh\necho "$MACOS"\n')):
                (Path(d)/name).write_text(text, encoding='utf-8')
                (Path(d)/name).chmod(0o755)
            for macos, eigene, soll in (('26.7.3', {}, '0'), ('15.7', {}, '0'), ('27.0', {}, '0'), ('27.1.2', {}, '0'), ('27.2', {}, '1'), ('28.0', {}, '1'),
                                        ('26.7.3', {'WINMAC_WATCH_SUBPAGES': '1'}, '1'), ('27.2.1', {'WINMAC_WATCH_SUBPAGES': '0'}, '0')):
                r = sp.run(['/bin/sh', d+'/play-main-mac.sh', 'test.exe'], capture_output=True, text=True,
                           env=dict(eigene, PATH=d+':/usr/bin:/bin:/usr/sbin', MACOS=macos, WINMAC_GPU='metal', RAYS='0'))
                self.assertEqual((r.returncode, r.stdout.strip()), (0, soll), (macos, eigene, r.stderr))

    def test_kleine_pruefungen_der_bruecke(self):
        """Mausrad, Fokus und Tasten nach dem Zurueckkommen, der Abstand der Zwischenbilder, was nach einem Fehler der Karte gilt und die Rechnung fuer HDR, ohne
        Fenster, Zeiger und Karte"""
        for name in ('mouse-events', 'fg-spacing', 'gpu-error', 'hdr-math'):
            r = sp.run(['/bin/sh', REPO/('tools/macos/tests/%s.sh' % name)], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, name+': '+r.stdout+r.stderr)

    def test_ersetzte_texturen_bleiben_bis_zum_letzten_auftrag(self):
        """Metal 4 erreicht nur Speicher, der in den Listen steht. Aeltere Auftraege koennen die alte Textur noch benutzen."""
        text = (REPO/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8')
        for name in ('mfx_ensure_private_tex', 'ensure_mfx_out'):
            teil = text[text.index('static id<MTLTexture> '+name+'('):]
            teil = teil[:teil.index('\n}\n')]
            self.assertIn('unresident_later(', teil)
            self.assertNotRegex(teil, r'\bunresident\(|removeAllocation:')


class Texte(unittest.TestCase):
    """Die Anleitungen und die Saetze der Programme passen zum Fenster"""

    def test_jeder_genannte_reiter_ist_im_fenster(self):
        """Nennt eine Anleitung einen Reiter, gibt es ihn im Fenster auch"""
        titel = re.search(r'enum PageName.*?var title: String \{(.*?)\n    \}\n', lesen('tools/starter/app', endung='Window.swift'), re.S)[1]
        genannt = {n for p in (*REPO.glob('*.md'), *(REPO/'tools').glob('*/README.md')) for n in re.findall(r'\btab\s+\*\*(.+?)\*\*', p.read_text(encoding='utf-8'))}
        self.assertGreater(len(genannt), 3)
        self.assertLessEqual(genannt, set(re.findall(r'"([^"]+)"', titel)))

    def test_jeder_genannte_knopf_heisst_so(self):
        """Was jemand anklicken soll, steht genau so im Fenster oder gehoert zu macOS. Und Start.command fragt nicht, was es tun soll"""
        fenster = [z for z in lesen('tools/starter/app', endung='.swift').splitlines() if re.search(r'\b(?:Button|GuideButton|Menu|Link)\(', z)]
        knoepfe = {n for z in fenster for n in re.findall(r'"([^"\\]+)"', z)} | set(re.findall(r"title='([^']+)'", lesen('tools/starter/kern', endung='lage.py')))
        self.assertLessEqual({'Run Setup', 'Make native', 'Start game', 'Choose game…', 'Private folder…', 'Choose FSR 4 folder…'}, knoepfe)
        macos = {'Done', 'Open Anyway', 'Install', 'Agree'}
        falsch, gut = [], 0
        for p in (p for p in (*REPO.glob('*'), *(REPO/'tools').rglob('*')) if p.suffix in ('.md', '.py', '.sh', '.swift', '.command') and not {'macos', 'pruefen'} & set(p.relative_to(REPO).parts)):
            for m in re.finditer(r'\b[Cc]lick (?:on )?[*"“\\]*([A-Z][^*"”\\\n]*)|Start\.command and choose .*', p.read_text(encoding='utf-8')):
                if any((m[1] or '').startswith(n) and not m[1][len(n):len(n)+1].isalnum() for n in knoepfe | macos):
                    gut += 1
                else:
                    falsch.append('%s: %s' % (p.relative_to(REPO), m[0]))
        self.assertEqual(falsch, [])
        self.assertGreater(gut, 30)

    def test_nach_einem_update_einmal(self):
        """Der Satz, den die Werkstatt nach einem Update sagt, steht auch in den Anleitungen, und bei den Shadern heisst es nicht mehr: einmal je Mac und nie wieder"""
        guide = ' '.join((REPO/'GUIDE.md').read_text(encoding='utf-8').split())
        self.assertIn('Click "Make native" once: it adds', (REPO/'tools/shader-werkstatt/werkstatt.py').read_text(encoding='utf-8'))
        self.assertIn('click **Make native** once', guide[guide.index('## Updates'):])
        self.assertIn('needed once per Mac, and after an update once more', guide)
        self.assertIn('After an update click it once more', ' '.join((REPO/'README.md').read_text(encoding='utf-8').split()))

    def test_zwischenbilder_nicht_versprochen(self):
        """Solange der Starter sie ungeprueft nennt, sagen es README und GUIDE auch, und kein Text verspricht ein ruhigeres Bild"""
        guide, readme = ((REPO/n).read_text(encoding='utf-8') for n in ('GUIDE.md', 'README.md'))
        zeile = next(z for z in guide.splitlines() if z.startswith('| **Frame generation** |'))
        absatz = next(x for x in readme.split('\n\n') if x.startswith('Frame generation '))
        ungeprueft = o.stand('frame_generation', 'on', dict(o.STANDARD, frame_generation='on'))[0] == o.UNTESTED
        for text in (zeile, absatz):
            self.assertIn('no faster', text)
            self.assertEqual('has not been tested in the game yet' in ' '.join(text.split()), ungeprueft, text)
        for text in (zeile, absatz, o.NACH_ID['frame_generation'].text):
            self.assertNotIn('it looks smoother', text.lower())


if __name__ == '__main__':
    unittest.main(verbosity=1)
