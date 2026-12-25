#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Pruefungen fuer korrekturen.py an einem erfundenen Quelltext: Programme, Zahlen und Namen darin gibt es nirgends.

  /usr/bin/python3 -I -B tools/einrichten/pruefen/test_korrekturen.py"""
import re
import subprocess as sp
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

HIER = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HIER.parent))
import korrekturen as k                                              # noqa: E402

EINS, ZWEI, DREI = ('%016x' % n for n in (0xa1, 0xb2, 0xc3))         # Kennungen, die es nicht gibt
RUST = '''//! Made up for a test.
struct Code { len: usize, fnv: u64, from: usize, to: usize, words: &'static [u32] }

/// Does nothing.
const LEER: u32 = 0x5555_0001;
const STUECKE: &[Code] = &[
    // %(eins)s: the first, with two stretches
    Code { len: 0x100, fnv: 0xaa, from: 0x10, to: 0x20, words: &[LEER, 0x5555_0002] },
    Code { len: 0x100, fnv: 0xaa, from: 0x40, to: 0x44, words: &[] },
    // and %(zwei)s
    Code { len: 64, fnv: 0xbb, from: 4 * 2, to: 1 << 4, words: &[7,] },
];

/// The third, %(drei)s, only has a check.
pub(super) const PROGRAMM: (usize, u64) = (0x200, 0xcc);
const LESUNGEN: &[usize] = &[0x30, 0x20];
const BILD: (u8, u32) = (1, 0x20);
const VERMERK: (u8, u32) = (2, 0x40);
const BIT: u32 = 1 << 3;
pub const ALLE: [&str; 3] = ["%(eins)s", "%(zwei)s", "%(drei)s"];

#[cfg(test)]
mod tests { const ANDERES: u32 = 1 << 9; }
''' % dict(eins=EINS, zwei=ZWEI, drei=DREI)
PROGRAMME = [(EINS, 0x100, 0xaa, [(0x10, 0x20, [0x55550001, 0x55550002]), (0x40, 0x44, [])], None), (ZWEI, 0x40, 0xbb, [(8, 16, [7])], None),
             (DREI, 0x200, 0xcc, [], (1, 0x20, 2, 0x40, 3, 0x20, 0x30))]


def mit_summe(*zeilen):
    """Eine Datendatei aus diesen Zeilen, mit der richtigen Summe"""
    t = '\n'.join([k.KOPF, *zeilen])+'\n'
    return t+'sum %016x\n' % k.fnv(t.encode())


class Umwandeln(unittest.TestCase):
    def test_aus_dem_quelltext(self):
        t = k.umwandeln(RUST)
        self.assertEqual([z for z in t.splitlines() if not z.startswith(('#', 'sum'))], [k.KOPF,
                         'program %s 100 %016x' % (EINS, 0xaa), 'replace 10 20 55550001 55550002', 'replace 40 44',
                         'program %s 40 %016x' % (ZWEI, 0xbb), 'replace 8 10 7',
                         'program %s 200 %016x' % (DREI, 0xcc), 'check 1 20 2 40 3 20 30'])
        self.assertEqual(k.lesen(t), k.lesen(k.schreiben(PROGRAMME)))
        self.assertEqual(k.lesen(t)[ZWEI], '%s\n40 %016x\nreplace 8 10 7\n' % (k.KOPF, 0xbb))
        self.assertIn('stays on this Mac', t)

    def test_was_nicht_passt_wird_nicht_geraten(self):
        """Eine Datei in einer anderen Form gibt einen Satz und keine halbe Datendatei"""
        for alt, neu, satz in (
                ('// and %s' % ZWEI, '// and the second', 'does not say which program'), ('// and %s' % ZWEI, '// %s %s' % (ZWEI, DREI), 'two programs are named'),
                ('fnv: 0xbb, from', 'fnv: 0xbb, start: 0, from', 'another form'), ('fnv: 0xbb', 'fnv: SUMME', 'not a number'), ('4 * 2', '4 + 2', 'not a number'),
                ('["%s", ' % EINS, '["', 'not for the programs'), ('third, %s,' % DREI, 'third', 'not named once'), ('third, %s,' % DREI, 'third, %s,' % ZWEI, 'not for the programs'),
                ('1 << 3', '8', 'the bit'), ('= 1 << 3;', '= 1 << 3;\nconst NOCH: u32 = 1 << 4;', 'the bit'), ('const BILD: (u8, u32) = (1, 0x20);\n', '', 'constants of the type'),
                ('from: 0x40, to: 0x44', 'from: 0x18, to: 0x44', 'overlap'), ('from: 0x40, to: 0x44', 'from: 0x40, to: 0x42', 'multiple of 4'), ('(0x200, 0xcc)', '(0x24, 0xcc)', 'multiple of 4 up to 1c')):
            with self.subTest(neu=neu):
                self.assertEqual(RUST.count(alt), 1)
                with self.assertRaisesRegex(k.Fehler, satz):
                    k.umwandeln(RUST.replace(alt, neu))

    def test_nur_die_eine_datei_mit_dem_einen_ergebnis(self):
        with tempfile.TemporaryDirectory() as o:
            q, z = Path(o)/'q.rs', Path(o)/'korrekturen/korrekturen.txt'
            q.write_text(RUST)
            with self.assertRaisesRegex(k.Fehler, 'wrong checksum'):
                k.machen(q, z)
            with unittest.mock.patch.object(k, 'SUMME', k.summe(q)):
                with self.assertRaisesRegex(k.Fehler, 'did not come out as expected'):
                    k.machen(q, z)
                self.assertFalse(z.exists())
                with unittest.mock.patch.object(k, 'ERGEBNIS', k.hashlib.sha256(k.umwandeln(RUST).encode()).hexdigest()):
                    self.assertEqual((k.machen(q, z), [p.name for p in z.parent.iterdir()], z.read_text()), (3, [z.name], k.umwandeln(RUST)))
                    with unittest.mock.patch.object(k.os, 'replace', side_effect=OSError(28, 'voll')), self.assertRaises(OSError):
                        k.machen(q, z)
                    self.assertEqual(([p.name for p in z.parent.iterdir()], z.read_text()), ([z.name], k.umwandeln(RUST)))      # nichts Halbes, und die Datei davor ist noch heil
            with self.assertRaisesRegex(k.Fehler, 'wrong checksum'):
                k.machen(Path(o)/'fehlt', z)

    def test_befehl(self):
        with tempfile.TemporaryDirectory() as o:
            p = Path(o)/'x'
            ruf = lambda *w: sp.run([sys.executable, '-I', '-B', str(HIER.parent/'korrekturen.py'), *map(str, w)], capture_output=True, text=True)
            p.write_text(k.schreiben(PROGRAMME))
            self.assertEqual((ruf('check', p).stdout, ruf('check', p).returncode), ('3 programs\n', 0))
            p.write_text(RUST)
            for r, satz in ((ruf('check', p), 'line 1: it does not begin with'), (ruf('make', p, Path(o)/'y'), 'wrong checksum'), (ruf('check', Path(o)/'fehlt'), 'cannot be read')):
                self.assertEqual((r.returncode, r.stdout, satz in r.stderr, 'Traceback' in r.stderr), (1, '', True, False), r.stderr)
            self.assertFalse((Path(o)/'y').exists())
            self.assertIn('make SOURCE TARGET', ruf().stderr)


class Lesen(unittest.TestCase):
    P, R, C = 'program %s 40 %016x' % (EINS, 1), 'replace 8 10 7', 'check 1 20 2 40 3 20 30'

    def test_dieselbe_form(self):
        """Reihenfolge, Leerzeichen und Bemerkungen aendern keine Fassung, jede Zahl schon"""
        p = 'program %s 100 %016x' % (EINS, 1)
        eins = k.lesen(mit_summe(p, 'replace 8 10 7', 'replace 20 24', 'check 1 20 2 40 3 30 40'))
        self.assertEqual(eins, k.lesen(mit_summe('# x', '', p, ' check  01 20 2 0040 3 40 30 ', 'replace 20 24', '# y', '\treplace 8 10\t00000007')))
        for anders in (('replace 8 10 8', 'replace 20 24', 'check 1 20 2 40 3 30 40'), ('replace 8 10 7', 'check 1 20 2 40 3 30 40'), ('replace 8 10 7', 'replace 20 24', 'check 1 20 2 40 4 30 40'),
                       ('replace 8 10 7 0', 'replace 20 24', 'check 1 20 2 40 3 30 40')):
            self.assertNotEqual(eins, k.lesen(mit_summe(p, *anders)))

    def test_kaputte_dateien(self):
        """Jede Angabe wird geprueft. Stimmt eine nicht, gilt die ganze Datei nicht, und der Grund nennt die Zeile"""
        P, R, C, gut = self.P, self.R, self.C, mit_summe(self.P, self.R)
        self.assertEqual(list(k.lesen(gut)), [EINS])
        for t, satz in (
                ('', 'its last line, the sum, is missing'), (gut[:-22], 'the sum, is missing'), (gut.replace('10 7', '10 8'), 'line 4: the sum is not that of the lines above'),
                (gut.replace(k.KOPF, k.KOPF[:-1]+'2'), 'line 1: it does not begin'), (gut+'x\n', "line 5: something follows"), (gut+'\n', 'line 5: something follows'),
                (mit_summe(), 'it names no program'), (mit_summe(P), 'it has no entry'), (mit_summe(R), 'line 2: an entry before the first program'), (mit_summe(P, R, P, R), 'line 4: a program a second time'),
                (mit_summe(P, 'patch 8 10 7'), "'patch' is no entry"), (mit_summe(P+' 1', R), 'one word too many'), (mit_summe(P.replace(EINS, EINS[1:]), R), 'hexadecimal number of 16 digits'),
                (mit_summe(P.replace(EINS, EINS.upper()), R), 'hexadecimal'), (mit_summe(P.replace(' 40 ', ' 0 '), R), 'without code'), (mit_summe(P.replace(' 40 ', ' 42 '), R), 'multiple of 4'),
                (mit_summe(P.replace(' 40 ', ' 1000004 '), R), 'multiple of 4 up to 1000000'), (mit_summe(P, 'replace 8'), 'a number is missing'), (mit_summe(P, 'replace 10 10 7'), 'has no length'),
                (mit_summe(P, 'replace 10 8 7'), 'has no length'), (mit_summe(P, 'replace 9 10 7'), 'multiple of 4'), (mit_summe(P, 'replace 8 44 7'), 'up to 40'), (mit_summe(P, 'replace 8 c 7 7'), '2 words do not fit'),
                (mit_summe(P, 'replace 8 10 123456789'), 'up to 8 digits'), (mit_summe(P, 'replace 8 10 -7'), 'hexadecimal'), (mit_summe(P, 'replace 8 10 0x7'), 'hexadecimal'),
                (mit_summe(P, R, 'replace c 14'), 'two stretches overlap'), (mit_summe(P, 'replace 20 24', C), 'a load lies in a stretch'), (mit_summe(P, 'replace 24 28', C), 'a load lies in a stretch'),
                (mit_summe(P, 'check 1 20 1 20 3 20'), 'cannot be right'), (mit_summe(P, 'check 1 24 2 40 3 20'), 'cannot be right'), (mit_summe(P, 'check 1 20 2 40 20 20'), 'cannot be right'),
                (mit_summe(P, 'check 1 20 2 40 3'), 'a check needs loads'), (mit_summe(P, 'check 1 20 2 40 3 20 20'), 'a check needs loads'), (mit_summe(P, C, C), 'a program has one check'),
                (mit_summe(P, 'check 1 20 2 40 3 3c'), 'up to 38'),
                # Steuerzeichen am Ende einer Zeile: Das Programm lehnt die ganze Datei ab
                *((x, satz) for c in '\x1c\x1d\x1e\x1f' for x, satz in ((gut.replace(k.KOPF, k.KOPF+c), 'line 1: it does not begin'), (mit_summe(P, R+c), 'line 3: .* hexadecimal'),
                                                                        (mit_summe(P, R, c), 'line 4: .* is no entry'), (gut[:-1]+c+'\n', 'line 4: .* hexadecimal')))):
            with self.subTest(satz=satz, t=t[-90:]):
                with self.assertRaisesRegex(k.Fehler, satz):
                    k.lesen(t)
        self.assertEqual(k.lesen(mit_summe(P+' \r', R+'\xa0\u3000\x0b')), k.lesen(gut))      # das uebergeht auch das Programm

    def test_was_keine_datei_mit_text_ist(self):
        with tempfile.TemporaryDirectory() as o:
            p = Path(o)/'x'
            for b, satz in ((b'\xff\xfe', 'it is no text'), (b' '*(k.GROSS+1), 'too large')):
                p.write_bytes(b)
                with self.assertRaisesRegex(k.Fehler, satz):
                    k.datei_lesen(p)
            p.unlink()
            with self.assertRaisesRegex(k.Fehler, 'cannot be read'):
                k.datei_lesen(p)

    def test_dieselben_regeln_wie_im_programm(self):
        """Setup und Werkstatt duerfen keine Datei fuer gut halten, die unser Programm ablehnt: dieselben Grenzen und derselbe Kopf"""
        rust = (HIER.parents[2]/'crates/winmac-shader/src/emit/corrections.rs').read_text(encoding='utf-8')
        self.assertIn('"%s"' % k.KOPF, rust)
        for wert in (k.GROSS, k.LANG):
            self.assertRegex(rust, r'%d << 20|%d \* 1024 \* 1024' % (wert >> 20, wert >> 20))


class ImProgramm(unittest.TestCase):
    def test_winmac_sh_nimmt_einen_ort_auf_dem_mac(self):
        """tools/macos/winmac.sh gibt dem Programm die Datei so weiter, wie Wine sie findet. Hier mit einem Schein-Wine und einem Schein-Cargo"""
        with tempfile.TemporaryDirectory() as o:
            o = Path(o).resolve()
            for n, text in (('repo/tools/macos/winmac.sh', (HIER.parents[2]/'tools/macos/winmac.sh').read_text(encoding='utf-8').replace('/opt/homebrew/opt/rustup/bin', str(o/'bin'))),
                            ('bin/cargo', '#!/bin/sh\n[ "$1" = metadata ] && echo \'{"target_directory": "/bau"}\'\nexit 0\n'),
                            ('wine/bin/wine', '#!/bin/sh\nprintf \'%s\\n\' "$WINMAC_CODE_FIXES" "$WINMAC_TITLE_PROFILE" "$@"\n')):
                (o/n).parent.mkdir(parents=True, exist_ok=True)
                (o/n).write_text(text, encoding='utf-8')
                (o/n).chmod(0o755)
            (o/'wine/lib/external/D3DMetal.framework').mkdir(parents=True)

            def ruf(**mehr):
                r = sp.run(['/bin/sh', str(o/'repo/tools/macos/winmac.sh'), 'config'], env=dict(HOME=str(o), PATH='/usr/bin:/bin', WINE=str(o/'wine/bin/wine'), **mehr), capture_output=True, text=True)
                self.assertEqual(r.returncode, 0, r.stderr)
                return r.stdout.splitlines()
            self.assertEqual(ruf(WINMAC_CODE_FIXES='/ein Ort/fixes.txt', WINMAC_TITLE_PROFILE='/titel.toml')[:2], ['Z:\\ein Ort\\fixes.txt', 'Z:\\titel.toml'])
            self.assertEqual(ruf(WINMAC_CODE_FIXES='Z:\\schon.txt')[0], 'Z:\\schon.txt')
            self.assertEqual(ruf()[0], '')


class Sauber(unittest.TestCase):
    def test_nichts_vom_spiel(self):
        """In diesem Programm steht keine einzige Zahl der Korrekturen: Es kennt nur die Form"""
        t = (HIER.parent/'korrekturen.py').read_text(encoding='utf-8')
        self.assertEqual([x for x in re.findall(r'(?<!\w)(?:0x)?[0-9a-f]{16}(?!\w)', t) if x != '0x'+'%x' % 0xcbf29ce484222325], [])


if __name__ == '__main__':
    unittest.main()
