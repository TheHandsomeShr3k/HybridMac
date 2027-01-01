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
from unittest import mock

STARTER = Path(__file__).resolve().parents[1]
REPO = STARTER.parents[1]
sys.path.insert(0, str(STARTER))
from kern import lauf, nachher, optionen as o, profile, protokoll, umgebung as u, wache  # noqa: E402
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
        text = lesen('apps', 'crates', endung='.rs')+lesen('tools/macos', 'tools/metal/bridge', 'tools/hybrid', 'tools/wine')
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

    def test_jeder_versuch_ist_echt_und_erklaert(self):
        """Was "trial", `hanglog on` und `speedlog on` umstellen und was jeder Chip anders bekommt, liest jemand im Quelltext, und docs/tuning.md sagt, was es ist. Jeder Name hat dort
        seine Zeile und steht im Beispiel darueber"""
        text = lesen('crates', 'apps', endung='.rs')+lesen('tools/macos', 'tools/metal/bridge')+lesen('tools/shader-werkstatt', endung='schritte_aus.py')
        tuning = (REPO/'docs/tuning.md').read_text(encoding='utf-8')
        schalter = sorted({*u.KARTE, *u.SPEEDLOG, u.HANGORDNER, *(n for x in u.VERSUCHE.values() for n in x[0])})
        self.assertEqual([n for n in schalter if n not in text], [])
        self.assertIn('| `as-before` | %d of them,' % len(u.DAVOR), tuning)
        self.assertEqual([n for n in schalter if '`'+n not in tuning], [])
        beispiel = re.search(r'(?m)^\./Start\.command trial (\S+) +# or (.*)$', tuning)
        self.assertEqual(sorted([beispiel[1], *beispiel[2].split(', ')]), sorted(u.VERSUCHE))
        zeilen = dict(re.findall(r'(?m)^\| `([a-z0-9-]+)` \| ([^|]*) \| ', tuning[beispiel.end():tuning.index('\n#', beispiel.end())]))
        self.assertEqual(sorted(zeilen), sorted(u.VERSUCHE))
        # In der Zeile stehen genau die Schalter, die der Versuch umstellt, mit ihrem Wert. Bei zwei Schaltern sagt sie ihn in Worten. Alles, was "as-before" umstellt, steht im Absatz unter der Tabelle
        for name, (stellt, *_) in u.VERSUCHE.items():
            if name != 'as-before':
                self.assertEqual(sorted(set(re.findall(r'WINMAC_\w+', zeilen[name]))), sorted(stellt), name)
                self.assertEqual([n for n, w in stellt.items() if '`%s=%s`' % (n, w) not in zeilen[name] and n not in ('WINMAC_DRAIN_BEFORE', u.SCHRITTE)], [], name)
        absatz = re.search(r'(?s)\*\*What `as-before` takes back:\*\*(.*?)\n\n', tuning)[1]
        self.assertEqual(sorted(set(re.findall(r'WINMAC_\w+', absatz))-{'WINMAC_METAL_BOUNDS_FOR'}), sorted(u.DAVOR))        # der eine bleibt, und das steht da
        null = re.search(r'(?s)These are `0`:(.*?)\. ', absatz)[1]
        self.assertEqual([n for n, w in u.DAVOR.items() if n not in ('WINMAC_DRAIN_BEFORE', u.SCHRITTE, 'WINMAC_FSR4_WAYS') and '`%s=%s`' % (n, w) not in absatz and not (w == '0' and '`%s`' % n in null)], [])

    def test_welcher_chip_was_bekommt(self):
        """Neben manchem Wert steht in docs/tuning.md auch noch einmal, welche Chips ihn bekommen. Wer KARTE aendert, vergisst solche Stellen leicht"""
        tuning = (REPO/'docs/tuning.md').read_text(encoding='utf-8')
        wer = {'M1 and M2': (1, 0, 0), 'M3 and M4': (0, 1, 0), 'M5 and newer chips': (0, 0, 1), 'M1 to M4': (1, 1, 0), 'M3 and newer': (0, 1, 1), 'M1, M2, M5 and newer chips': (1, 0, 1)}
        bekommt = lambda name, wert: tuple(int((u.VON_SELBST.get(name) if w is None else w) == wert) for w in u.KARTE[name])
        abschnitt = lambda name: re.search(r'(?ms)^### [^\n]*`%s`[^\n]*\n(.*?)(?=^##)' % name, tuning)[1]
        stellen = [(name, *x) for name in ('WINMAC_METAL4_TBDR_OVERLAP', 'WINMAC_HAIR_ATOMIC64') for x in re.findall(r'(?m)^\| `(\d)` \|.*\| (M\d[^|]*) \|$', abschnitt(name))]
        stellen += [('WINMAC_M4_VIS_ALIAS', *x) for x in re.findall(r'(?m)^\| `(\d)` \|.*?(M\d[^|.]*?) (?:still )?get\b', abschnitt('WINMAC_M4_VIS_ALIAS'))]
        stellen += re.findall(r'`(WINMAC_\w+)=([^`]+)` \(what (.*?) gets?\)', tuning)
        stellen += [('WINMAC_DRAIN_BEFORE', u.ABGEBEN if x == 'with' else u.WARTEN, y) for x, y in re.findall(r'(?m)^\| (with|without) `:cut`[^|]*\|.*\| (M\d[^|]*) \|$', abschnitt('WINMAC_DRAIN_BEFORE'))]
        self.assertEqual(len(stellen), 10)
        for name, wert, chips in stellen:
            self.assertEqual(wer[chips], bekommt(name, wert), (name, wert, chips))

    def test_dateien_zu_einem_haenger(self):
        """Was die Bruecke zu einem Haenger schreibt, heisst so, wie der Starter es sucht (lauf.hang_dateien, protokoll.haenger), und was das Spiel seinen Programmen mitgab, steht nur an der einen Stelle,
        an der er es herausnimmt: am Ende einer Zeile, die mit "call" beginnt. Wer hier etwas aendert, muss dort nachsehen"""
        text = lesen('tools/metal/bridge', endung='hang-dump.h')
        self.assertIn('"%s/hang-%llu%s", hd_dir, ', text)
        self.assertEqual(re.findall(r'hd_save\([^;]*?, "([^"]*)"', text), ['.txt', '.txt', '.stream', '-other.txt'])
        self.assertEqual(re.findall(r'%02x|%\*s|%p|\bc?->stream\[', text), ['%02x'])
        self.assertRegex(text, r'hd_put\(t, " \| "\);\n +for \(uint32_t b = 0; b < k->bytes && k->data \+ b < l->used; b\+\+\) hd_put\(t, "%02x", l->data\[k->data \+ b\]\);\n +hd_put\(t, "\\n"\);\n')
        self.assertIn('hd_put(t, "call %u | %u | %u | %u | %s | "', text)
        self.assertIn('strpbrk(is, "/\\\\") ? "<path>" : is + 1', text)      # kein Pfad: Darin steht der Name des Benutzerordners

    def test_tabelle_des_vergleichs(self):
        """Die Bruecke schreibt die Tabelle zu "trial compare" so, wie der Starter sie liest. Die Woerter fuer die Arten, die der Starter nennt, kennt sie auch"""
        text = lesen('tools/metal/bridge', endung='ray-start.h')
        fuellen = lambda form, *werte: form.replace('llu', 'd').replace('%g', '%d') % werte
        kopf, reihe, ende = ''.join(re.search(r'"(\[winmac-trial\] table %d \(%s\):[^"]*)"', text)[1]), re.search(r'"(\[winmac-trial\]   %s: dropouts[^"]*)"\s*"([^"]*)"', text), re.search(r'"(\[winmac-trial\] table %d ends)', text)[1]
        v = protokoll.Vergleich()
        for z in (fuellen(kopf, 4, 'the end', 2, 30), fuellen(reihe[1]+reihe[2], 'start1+nochain', 3, 1, 12.5, 700, 2, 1, 1.5, 40, 5, 6, 7, ' | out').replace('\\n', '\n'), fuellen(ende, 4)):
            v.zeile(z.encode())
        self.assertEqual(v.letzte, dict(when='the end', ways=[dict(way='start1+nochain', dropouts=3, without_error=1, seconds=12.5, pictures=700, out=True,
                                                                   first_seconds=dict(dropouts=2, without_error=1, seconds=1.5, pictures=40))]))
        for wort in re.split('[,+]', u.VERSUCHE['compare'][0]['WINMAC_M4_TRIAL'].partition(':')[2]):
            self.assertIn('{ "%s", ' % wort, text)

    def test_schutz_steht_in_der_bruecke(self):
        text = lesen('tools/macos', endung='metal-bridge.sh')+lesen('tools/metal/bridge', endung='new-queue.h')
        self.assertEqual([n for n in (*SCHUTZ, *u.WEITER, 'WINMAC_SHADER_HINWEIS', *(z.decode() for z in (wache.URTEILT, wache.WEITER, wache.OHNE_STRAHLEN))) if n not in text], [])
        self.assertIn('WINMAC_M4_ERHOLUNG', lesen('crates/winmac-gpu/src/metal', endung='recovery.rs'))

    def test_neue_schlange_steht_im_protokoll(self):
        """Die Zeilen der Bruecke, wie sie dasteht, auch wenn es keine neue gab: Dann zaehlt sie nicht"""
        for datei, schlange in (('new-queue.h', b'main'), ('ray-queue.h', b'second')):
            text = re.sub(r'"\s*\n\s*"', '', lesen('tools/metal/bridge', endung=datei))
            zeilen = [z.replace('%d', '3').encode() for z in re.findall(r'"(winmac_metal: WINMAC_M4_NEW_QUEUE: macOS [^"]*)"', text)]
            self.assertEqual([m and (m[1], m[2]) for m in map(wache.NEUE_SCHLANGE.search, zeilen) if m], [(schlange, b'3')], datei)
            self.assertGreater(len(zeilen), 1, datei)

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
        stumm, stellen = [], [*re.finditer(r'\[(\w*(?:cb\w*|commands)) commit\]|\[\w*queue commit:|\bhg_commit\((?!id<)(\w+),|\bhg_hand\(\w*queue, \w+, (\w+)\)', text)]
        for m in stellen:
            name = m[1] or m[2] or m[3] or 'co'
            neu = [h.start() for h in re.finditer(r'\b%s = \[(?:\w+ commandBuffer|MTL4CommitOptions new)|\b%s = nh_options\(|\b_pre_cb = commands' % (name, name), text[:m.start()])]
            ab = neu[-1] if neu else 0          # ab hier gehoert alles zu genau diesem Auftrag
            sagt = ''.join(block(h.start()) for h in re.finditer(r'\[%s add(?:Completed|Feedback)Handler:' % name, text) if ab < h.start() < m.start())
            for helfer in ('tm_alt', 'fg_count'):       # die beiden haengen den Melder selbst an
                sagt += rumpf(helfer) if re.search(r'\b%s\(%s,' % (helfer, name), text[ab:m.start()]) else ''
            if 'report_error(' not in sagt and 'failed: code' not in sagt and 'hf_fehler(' not in sagt:
                stumm.append('line %d: %s' % (text.count('\n', 0, m.start())+1, m[0]))
        self.assertEqual(stumm, [])
        self.assertGreater(len(stellen), 10)

    def test_metalfx_steht_im_protokoll(self):
        """Beide Wege der Bruecke sagen es, wenn sie den Hochrechner anlegen, und mit den Worten, die der Starter nach dem Spiel sucht."""
        text = (REPO/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8')
        anlegen = len(re.findall(r'\[md newTemporalScalerWithDevice:device\]', text))
        self.assertEqual([len(re.findall(x, text)) for x in (r'mfx_temporal = mfx_refused\(&want\) \? nil : \[md new|if \(!mfx_refused\(&want\)\) \{\n', r'say_mfx_temporal\(auto_exp, dyn_res\);', r'else mfx_refuse\(&want\);')], [anlegen]*3)
        with tempfile.TemporaryDirectory() as d:
            p = Path(d)/'Spiel.log'
            p.write_text(re.search(r'"(winmac_metal: MetalFX temporal scaler created .*?) \(cfmt', text)[1].replace('%lu', '1280')+'\n')
            self.assertEqual([nachher.belege(p, o.STANDARD)[1][x] for x in ('skalierer', 'verweigert')], ['MetalFX', []])
            # Und auch, wenn der Chip ihn nicht so weit rechnen laesst. Dann sagt der Starter, was hilft; ging es danach doch, sagt er nichts
            klein = dict(o.STANDARD, output='1440p', inner='960x544')
            nein, geht = (re.search(r'"(winmac_metal: MetalFX temporal scaler %s .*?) \(cfmt' % x, text)[1] % (960, 544, 2560, 1440)+'\n' for x in ('refused', 'created'))
            for log, soll in ((nein, [960, 544, 2560, 1440]), (nein+geht, [])):
                p.write_text(log)
                belege, mehr = nachher.belege(p, klein)
                self.assertEqual((mehr['verweigert'], belege['fsr4']), (soll, False), log)
                with mock.patch.object(wache, 'sagen') as sagen:
                    lauf.abschluss(Path(d), klein, dict(wache=dict(bilder=1), belege=belege, protokoll=mehr))
                self.assertEqual(sum('from 960 × 544 to 2560 × 1440' in x.args[0] for x in sagen.call_args_list), int(bool(soll)), sagen.call_args_list)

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
            # Unter 1280x720 ist nur dann nichts zu sagen, wenn es so gewaehlt war
            for wahl, lief, soll in (('1280x720', '1280x720', (True, False)), ('1280x720', '1120x624', (False, True)), ('game', '1120x624', (False, True)), ('960x544', '960x544', (True, False)),
                                     ('1120x624', '1120x624', (True, False)), ('1120x624', '960x544', (False, True)), ('960x544', '1280x720', (False, False))):
                p.write_text((aus+fsr % lief).replace('3840x2160', '1920x1080'))
                ja, mehr = nachher.belege(p, dict(o.STANDARD, inner=wahl))
                self.assertEqual((ja['inner'], mehr['zu_klein']), soll, (wahl, lief))
            # Was fuer 4K zu klein ist, rechnet FSR 4 auf 2560x1440. So steht es dann auch im Log des Spiels, und das ist richtig so
            klein = dict(o.STANDARD, output='4k', inner='960x544')
            for breit, soll in (('2560x1440', (True, True, False)), ('3840x2160', (False, True, False))):
                p.write_text((aus+fsr % '960x544').replace('3840x2160', breit))
                ja, mehr = nachher.belege(p, klein)
                self.assertEqual((ja['output'], ja['inner'], mehr['zu_klein']), soll, breit)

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
                                 (nein % 'its programs could not be made', (False, 'its programs could not be made')),
                                 # Es ist von sich aus an: Ohne einen Schirm dafuer ist das gewohnte Bild kein Fehler, und niemand liest etwas davon
                                 (nein % 'the screen did not answer', (None, None)), (nein % 'the screen shows less than two and a half times white', (None, None))):
                p.write_text(inhalt)
                belegt, mehr = nachher.belege(p, an)
                self.assertEqual((belegt.get('hdr'), mehr.get('kein_hdr')), soll, inhalt)
                self.assertFalse(mehr['hdr_gesagt'])
            for grund in ('the screen did not answer', 'the screen shows less than two and a half times white'):
                self.assertIn('"%s"' % grund, text)
            quelle = (REPO/'crates/winmac-hle/src/modules/gameinput.rs').read_text(encoding='utf-8')
            self.assertTrue('["HDR is on", ' in quelle and 'tracing::info!("notice: {}", lines.join(" / "))' in quelle)
            p.write_text(ja+'2026-12-27T16:00:00Z  INFO winmac_hle::modules::gameinput: notice: HDR is on / How bright\n')
            self.assertTrue(nachher.belege(p, an)[1]['hdr_gesagt'])
            belegt, mehr = nachher.belege(p, {n: w for n, w in o.STANDARD.items() if n != 'hdr'})
            self.assertFalse('hdr' in belegt or 'kein_hdr' in mehr)

    def test_redstone_in_der_bruecke(self):
        """Die Bruecke kennt AMDs Zwischenbilder immer, unter den Namen, die der Starter benutzt, und fragt erst im Spiel, ob der Ordner da ist. Sie sagt mit den Worten, die
        der Starter nach dem Spiel sucht, dass das erste fertig ist"""
        text = lesen('tools/macos', endung='metal-bridge.sh')+lesen('tools/metal/bridge')
        self.assertEqual([n for n in ('"WINMAC_REDSTONE_FG"', '"WINMAC_REDSTONE_ROOT"', '"'+nachher.REDSTONE.decode()) if n not in text], [])
        self.assertNotRegex(text, r'#if(def)? \(?WINMAC_HAVE_REDSTONE|libRedstone')

    def test_zwischenbilder_nur_auf_wunsch(self):
        """Das Menue im Spiel (F10) bietet die Schalter an, aber von sich aus sind Zwischenbilder ueberall aus: im Startskript, in der Bruecke und im Starter.
        Die Tests in options.rs und settings.rs laufen nur unter Wine (tools/macos/test-wine.sh), dieser jedes Mal."""
        text = (REPO/'crates/winmac-hle/src/settings/options.rs').read_text(encoding='utf-8')
        menue = text[text.index('pub const SETTINGS'):text.index('#[cfg(test)]')]
        self.assertEqual(re.findall(r'key: "(frame_\w+)"', menue), ['frame_generation', 'frame_counter'])
        arten = re.search(r'const MADE_BY: .*?= &\[(.*?)\];', text)[1]
        self.assertEqual(re.findall(r'c\("(.*?)", (\d)\.0\)', arten), [('off', '0'), ('metalfx', '1'), ('redstone', '2')])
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
        """Mausrad, Fokus und Tasten nach dem Zurueckkommen, die Abstaende der Zwischenbilder und wann Anti-lag das Spiel weiterrechnen laesst, was nach einem Fehler der Karte gilt und im
        Protokoll steht, die Rechnung fuer HDR, wohin unsere Kerne fuer das Netz von FSR 4 und seine schnelleren Schritte kommen, die Bewegung der Wolken, was MetalFX in Bewegung nachgeschaerft bekommt, welche Belichtung ihm gesagt wird, was es von Regentropfen erfaehrt und auf welcher Schlange es rechnet, wann die Karte geweckt wird, wann ein
        Auftrag zu ihr geht, was das Warten auf M3 und M4 kostet, dass Unsinn als Gruppenzahl nicht zu ihr kommt und dafuer nichts kuerzer wartet, was gilt, wenn der Chip eine Groesse nicht hochrechnet, und was nach einem verlorenen Auftrag, die Arten, Strahlen zu
        verfolgen, der Zaehler der Bildrate, wie AMDs Zwischenbilder aus ihrem Ordner gelesen werden, dass fertige Shader in ihren Dateien bleiben, worauf die
        eigenen Befehle der Bruecke warten und wem der Speicher gehoert, ohne Fenster, Zeiger und Karte"""
        for name in ('mouse-events', 'photo', 'fg-spacing', 'gpu-error', 'hang-log', 'hdr-math', 'net-ways', 'wide-post', 'wake', 'handoff-gate', 'drain-cost', 'group-check', 'group-check-order', 'scaler-refused', 'ray-start', 'lost-block', 'new-queue', 'old-queue', 'fps-counter', 'redstone-net', 'fg-pacing', 'anti-lag', 'cloud-motion', 'mfx-motion', 'mfx-exposure', 'mfx-drops', 'mfx-direct', 'shader-file', 'old-gaps', 'build-order', 'memory-posts'):
            r = sp.run(['/bin/sh', REPO/('tools/macos/tests/%s.sh' % name)], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, name+': '+r.stdout+r.stderr)

    def test_kamera_der_zwischenbilder(self):
        """AMDs Zwischenbilder brauchen die Bewegung der Kamera, und das Spiel sagt sie nicht: Die Bruecke findet sie in erfundenen Strassen mit Verkehr, ohne Karte"""
        r = sp.run(['/bin/sh', REPO/'tools/metal/redstone/camera-test.sh'], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stdout+r.stderr)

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
        knoepfe = {n for z in fenster for n in re.findall(r'"([^"\\]+)"', z)} | set(re.findall(r"title='([^']+)'", lesen('tools/starter/kern', endung='lage.py'))) | \
            set(re.findall(r"\bknopf\('\w+', '([^']+)'", lesen('tools/starter/kern', endung='popups.py')))           # auch die Knoepfe der kleinen Fenster davor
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

    def test_wann_das_spiel_wartet(self):
        """Braucht ein Update neue Shader, startet das Spiel erst danach. Was die Anleitungen dazu sagen, stimmt mit dem Quelltext ueberein: Knopf, Schalter, Code und Zahlen"""
        guide, readme, starter, werkstatt = (' '.join((REPO/n).read_text(encoding='utf-8').split()) for n in ('GUIDE.md', 'README.md', 'tools/starter/README.md', 'tools/shader-werkstatt/README.md'))
        quelle = (REPO/'tools/shader-werkstatt/werkstatt.py').read_text(encoding='utf-8')
        self.assertIn('the big button is **Make native** instead of **Start game** until they are ready', guide)
        self.assertIn('the big button is **Make native** until they are ready', readme)
        self.assertIn('The game itself needs %d GB of free space to start.' % round(lauf.FREI/1e9), guide)
        self.assertIn('`start` says it and ends with code %d.' % wache.ERST_NATIVE, starter)
        self.assertIn('(%d means: locked until the Mac was restarted.)' % wache.GESPERRT, starter)
        self.assertIn('--skip-native', starter)
        zahl = re.search(r'^FREI_NACH = (\d+) ', quelle, re.M)[1]          # wer sie aendert, aendert auch die drei Anleitungen
        self.assertEqual((zahl, '`FREI_NACH = %s` in `werkstatt.py`' % zahl in werkstatt), ('2', True))
        for text in (guide, starter, werkstatt):
            self.assertIn('twice in a row', text)
        self.assertIn('The first time %s GB have to be free.' % re.search(r'^PLATZ_NEU, PLATZ_WEITER = (\d+), ', quelle, re.M)[1], werkstatt)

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
