#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Pruefungen fuer notizen.py an fuenf erfundenen Dateien: Orte, Befehle und Programme darin gibt es in keinem Spiel.

  /usr/bin/python3 -I -B tools/einrichten/pruefen/test_notizen.py"""
import hashlib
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
import notizen as n                                                  # noqa: E402


def liste(b):
    return '[%s]' % ', '.join('0x%02X' % x for x in b)


# Eine erfundene Funktion: rechnet mit einem Register (3 Byte), vergleicht eine Stelle im Spiel mit einer Zahl (7 Byte), laedt ein Byte und prueft ein Bit
RVA, ANFANG = 0x2000, bytes([0x83, 0xc1, 0x05, 0x80, 0x3d, 0x10, 0x20, 0, 0, 0x01])
LADEN = bytes([0x8a, 0x15, 0xf0, 0xff, 0xff, 0xff, 0x80, 0xe2, 0x10])      # 16 Byte vor dem naechsten Befehl
CODE = ANFANG+bytes([0x90, 0x90])+LADEN+bytes([0xc3])
KORREKTUREN = '''//! Made up for a test.
/// Does nothing. const LOCK: usize = 0x9999;
const SLOT_ENSURE: usize = 0x1_1000;
const SLOT_ENSURE_ENTRY: [u8; 15] =
    %s;
const ALLOCATOR_LOCK_OBJECT: usize = 0x90000;
const LOCK: usize = 0x12000;
const UNLOCK: usize = 0x13000;
const FREE_NODE_HEAD: u32 = 0x14000;
const FREE_NODE_OLD: [u8; 9] = %s;
const FREE_NODE_NEW: [u8; 9] = %s;
const RAIN_PREPARE: usize = 0x15000;
const RAIN_PREPARE_ENTRY: [u8; 6] = [1, 2, 3, 4, 5, 6];
const RAIN_READS: [(usize, [u8; 5]); 2] =
    [(0x16000, [9, 8, 7, 6, 5]), (0x17000, [5, 6, 7, 8, 9])];
const RANGE_AT: usize = 0x40;
static ANDERES: [u32; 2] = [const { 0 }; 2];

#[cfg(test)]
mod tests { const LOCK: usize = 0x99999; }
''' % tuple(map(liste, (range(15), range(20, 29), range(30, 39))))
SKALIERER = '''//! Made up for a test.
pub struct Table { pub picker: (u32, Vec<u8>), pub other: (u32, Vec<u8>) }
pub fn built_in() -> Table {
    Table {
        picker: (
            0x%x, // where it is
            vec![
                %s,
            ],
        ),
        other: (0x3000, vec![0x90]),
    }
}
fn wanted(value: &str) -> Result<u32, String> {
    match value {
        "3" | "own" | "title" => Ok(3),
        "4" | "fsr" => Ok(4),
        _ => Err("own (3) or fsr (4)".to_string()),
    }
}
''' % (RVA, liste(CODE)[1:-1])
START = '''#!/bin/sh
# Made up for a test: with WINMAC_METAL_SERIAL_COMPUTE=1 it was slow.
#  d WINMAC_METAL_BARRIER_AFTER_PIPES 1111111111111111
d() { eval "v=\\${$1:-}"; [ -n "$v" ] || export "$1=$2"; }
if true; then
  d WINMAC_METAL_SERIAL_COMPUTE 0
  d WINMAC_METAL_BARRIER_AFTER_PIPES 0123456789abcdef
  d WINMAC_METAL_BARRIER_AFTER_MORE 2222222222222222
fi
'''
AUFRUF = '''//! Made up for a test.
#[test]
fn first() {}
#[cfg(test)]
const EARLY: usize = 1;
fn run() {
    // prompts::HookOffsets { string_assign: prompts::CodeOffset(0x99999) }
    let offsets = prompts::HookOffsets {
        movie_address_builder: prompts::PointerOffset(0x9_1000),
        string_assign: prompts::CodeOffset(0x18000),
        class_lookup: prompts::CodeOffset(0x19000),
        class_lookup_entry: &[0x51, 0x52, 0x53, 0x54, 0x55],
    };
}
'''
BILDER = '''//! Made up for a test.
const ICONS: &[(u32, &[PadControl])] = {
    use PadControl as C;
    const STICK: &[PadControl] = &[
        C::LeftStickUp,
        C::LeftStickLeft,
    ];
    &[
        (1, &[C::A]), // a button
        (2, STICK),
        (30, &[C::Up, C::Down]),
    ]
};
#[cfg(test)]
fn early() {}
pub(crate) const ICON_CLASS: &[u8] = b"made_up.symbols.Any_Picture_";
#[cfg(test)]
mod tests { const ICON_CLASS: &[u8] = b"another.Any_"; }
'''
ALLE = KORREKTUREN, SKALIERER, START, AUFRUF, BILDER
BLAKE3 = '5a'*32
NOTIZ = '''format = 1
title = "places from the original WinMac %s"

[image]
blake3 = "%s"

[functions]
slot_ensure = { rva = 0x11000, entry = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e] }
allocator_lock = { rva = 0x12000 }
allocator_unlock = { rva = 0x13000 }
rain_prepare = { rva = 0x15000, entry = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06] }
choose_upscaler = { rva = 0x2000, entry = [0x83, 0xc1, 0x05, 0x80, 0x3d, 0x10, 0x20, 0x00, 0x00, 0x01], rip_relative = [5] }
ui_string_assign = { rva = 0x18000 }
ui_class_lookup = { rva = 0x19000, entry = [0x51, 0x52, 0x53, 0x54, 0x55] }

[globals]
allocator_lock_object = 0x90000
upscaler_features = 0x2002
ui_movie_address_builder = 0x91000

[patches.free_node]
sites = [{ rva = 0x14000, old = [0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c], new = [0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26] }]

[range_fix]
slot_ensure = "slot_ensure"
lock_object = "allocator_lock_object"
lock = "allocator_lock"
unlock = "allocator_unlock"
free_node = "free_node"

[rain_fix]
prepare = "rain_prepare"
reads = [{ rva = 0x16000, bytes = [0x09, 0x08, 0x07, 0x06, 0x05] }, { rva = 0x17000, bytes = [0x05, 0x06, 0x07, 0x08, 0x09] }]
range_at = 0x40

[series_x_temporal]
choose = "choose_upscaler"
features = "upscaler_features"
feature = 0x10
from = 3
to = 4

[compute]
barrier_after = ["0123456789abcdef"]

[prompts]
movie_address_builder = "ui_movie_address_builder"
string_assign = "ui_string_assign"
class_lookup = "ui_class_lookup"
icon_class = "made_up.symbols.Any_Picture_"
icons = [
    { number = 1, controls = ["A"] },
    { number = 2, controls = ["LeftStickUp", "LeftStickLeft"] },
    { number = 30, controls = ["Up", "Down"] },
]
''' % (n.MARKE, BLAKE3)


class Umwandeln(unittest.TestCase):
    def test_aus_den_quelltexten(self):
        t = n.umwandeln(*ALLE, BLAKE3)
        kopf, rest = t[:t.index('format')], t[t.index('format'):]
        self.assertEqual(rest, NOTIZ)
        self.assertTrue(all(z.startswith('# ') for z in kopf.splitlines()) and 'stays on this Mac' in kopf and all(p in kopf for p, _, _ in n.QUELLEN), kopf)

    def test_nur_abschnitte_ohne_shader(self):
        """Die Werkstatt laesst diese Notiz weg (shader-werkstatt/kern.py). Das gilt nur, solange nichts darin einen Shader betrifft: also nie [shaders] oder
        [console_sync], und aus [compute] nur barrier_after. Damit setzt unser Programm beim Spielen eine Schranke mehr (pipeline/metal.rs, ordered_after)."""
        t = n.umwandeln(*ALLE, BLAKE3)
        self.assertEqual(re.findall(r'(?m)^\[(\w+)', t), ['image', 'functions', 'globals', 'patches', 'range_fix', 'rain_fix', 'series_x_temporal', 'compute', 'prompts'])
        self.assertEqual(re.findall(r'(?m)^(\w+) = ', t.split('[compute]')[1].split('[prompts]')[0]), ['barrier_after'])

    def test_schranken_aus_dem_startskript(self):
        """Gelesen wird nur die Vorgabe selbst, keine Bemerkung und kein anderer Schalter. Sagt das Skript etwas anderes, wird nicht geraten"""
        zeile = '  d WINMAC_METAL_BARRIER_AFTER_PIPES 0123456789abcdef\n'
        self.assertEqual(n.schranken(START), ['0123456789abcdef'])
        self.assertEqual(n.schranken(START.replace('0123456789abcdef', '0123456789abcdef,fedcba9876543210')), ['0123456789abcdef', 'fedcba9876543210'])
        for falsch in ('', START.replace(zeile, ''), START.replace(zeile, zeile*2), START.replace('0123456789abcdef', '0123456789abcde'), START.replace('0123456789abcdef', '0123456789ABCDEF'),
                       START.replace('0123456789abcdef', '$(id)'), START.replace('0123456789abcdef', '0123456789abcdef,'), START.replace('SERIAL_COMPUTE 0', 'SERIAL_COMPUTE direct'),
                       START.replace('  d WINMAC_METAL_SERIAL_COMPUTE 0\n', ''), START.replace('  d WINMAC_METAL_SERIAL_COMPUTE 0\n', '# d WINMAC_METAL_SERIAL_COMPUTE 0\n')):
            self.assertNotEqual(falsch, START)
            with self.assertRaisesRegex(n.Fehler, 'does not say once which programs need a barrier'):
                n.umwandeln(KORREKTUREN, SKALIERER, falsch, AUFRUF, BILDER, BLAKE3)

    def test_was_nicht_passt_wird_nicht_geraten(self):
        """Dateien in einer anderen Form geben einen Satz und keine halbe Notiz"""
        k, s = KORREKTUREN, SKALIERER
        code = lambda b: s.replace(liste(CODE)[1:-1], liste(b)[1:-1])
        for korrekturen, skalierer, satz in (
                (k.replace('const LOCK:', 'const ANDERS:'), s, 'LOCK: not there once'), (k.replace('const LOCK: usize = 0x12000;', 'const LOCK: usize = 0x12000;\nconst LOCK: usize = 0x12000;'), s, 'LOCK: not there once'),
                (k.replace('LOCK: usize = 0x12000', 'LOCK: u32 = 0x12000'), s, 'LOCK: not there once as usize'), (k.replace('= 0x12000', '= 0x120'), s, 'LOCK: not 1 number from 4096'),
                (k.replace('= 0x12000', '= 0x12000 + 1'), s, 'LOCK: not 1 number'), (k.replace('= 0x12000', '= 0x80000000'), s, 'LOCK: not 1 number'), (k.replace('= 0x12000', '= ORT'), s, 'LOCK: not 1 number'),
                (k.replace('[1, 2, 3, 4, 5, 6]', '[1, 2, 3, 4, 5]'), s, 'RAIN_PREPARE_ENTRY: not 6 numbers from 0 to 255'), (k.replace('[1, 2, 3, 4, 5, 6]', '[1, 2, 3, 4, 5, 256]'), s, 'RAIN_PREPARE_ENTRY: not 6'),
                (k.replace('[9, 8, 7, 6, 5]', '[9, 8, 7, 6, 256]'), s, 'RAIN_READS: not 5'), (k.replace('[9, 8, 7, 6, 5]', '[9, 8, 7, 6]'), s, 'RAIN_READS: not 12'), (k.replace('0x16000', '0x16'), s, 'RAIN_READS: not 1 number from 4096'),
                (k.replace('= 0x40', '= 0x10000'), s, 'RANGE_AT'), (k, s.replace('picker: (\n', 'picked: (\n'), 'picker: found 0 times'), (k, s+s, 'picker: found 2 times'), (k, s.replace('0x2000,', '0x20,'), 'picker: not 1 number'),
                (k, code(b'\x55'+CODE), 'begins with an instruction'), (k, code(b'\x83\x01'+CODE), 'begins with an instruction'), (k, code(CODE[:4]), 'begins with|too short|does not test'),
                (k, code(ANFANG+LADEN[:-1]+b'\x11'), 'does not test one bit'), (k, code(ANFANG+LADEN[:-1]+b'\x00'), 'does not test one bit'), (k, code(ANFANG+LADEN[:-2]+b'\xe3\x10'), 'does not test one bit'),
                (k, code(ANFANG+LADEN+LADEN), 'does not test one bit'), (k, code(ANFANG+b'\x90'*9), 'does not test one bit'),
                (k, s.replace('"fsr"', '"other"'), 'the two upscalers'), (k, s.replace('Ok(4)', 'Ok(3)'), 'the two upscalers'), (k, s.replace('Ok(4)', 'Ok(vier)'), 'the two upscalers')):
            with self.subTest(satz=satz):
                self.assertNotEqual((korrekturen, skalierer), (k, s))
                with self.assertRaisesRegex(n.Fehler, satz):
                    n.umwandeln(korrekturen, skalierer, START, AUFRUF, BILDER, BLAKE3)

    def test_bilder_der_knoepfe(self):
        """Orte aus der einen Datei, Namen und Nummern aus der anderen. Eine andere Form wird nicht geraten"""
        orte, erste, name, nummern = n.knoepfe(AUFRUF, BILDER)
        self.assertEqual((orte, erste, name), ([0x91000, 0x18000, 0x19000], [0x51, 0x52, 0x53, 0x54, 0x55], 'made_up.symbols.Any_Picture_'))
        self.assertEqual(nummern, [(1, ['A']), (2, ['LeftStickUp', 'LeftStickLeft']), (30, ['Up', 'Down'])])
        a, b = AUFRUF, BILDER
        for aufruf, bilder, satz in (
                ('', b, 'places of the button pictures'), (a+a, b, 'places of the button pictures'), (a.replace('string_assign: prompts::CodeOffset(0x18000),\n', '\n'), b, 'places of the button pictures'),
                (a.replace('PointerOffset(0x9', 'CodeOffset(0x9'), b, 'places of the button pictures'), (a.replace('0x18000', '0x18'), b, 'string_assign: not 1 number'), (a.replace('0x18000', 'PLACE'), b, 'string_assign: not 1 number'),
                (a.replace(', 0x55]', ']'), b, 'class_lookup_entry: 4 bytes'), (a.replace('0x55]', '0x155]'), b, 'class_lookup_entry: not 5 numbers'),
                (a, b.replace('_Picture_"', '_Picture"'), 'not named once'), (a, b.replace('const ICONS', 'const OTHERS'), 'not named once'), (a, b.replace('(2, STICK)', '(2, OTHER)'), 'cannot be read'),
                (a, b.replace('(2, STICK)', '(1, STICK)'), 'cannot be read'), (a, b.replace('(2, STICK)', '(2, some(STICK))'), 'cannot be read'), (a, b.replace('&[C::A]', '&[]'), 'cannot be read')):
            with self.subTest(satz=satz):
                self.assertNotEqual((aufruf, bilder), (a, b))
                with self.assertRaisesRegex(n.Fehler, satz):
                    n.knoepfe(aufruf, bilder)

    def test_ganze_befehle(self):
        """Unser Programm legt ganze Befehle beiseite, wenigstens fuenf Byte: Eine Stelle im Spiel darin muss es dabei neu ausrechnen"""
        for b, soll in ((b'\x83\xc1\x05\x83\xc1\x05', (6, [])), (b'\x48\x83\xc1\x05\x83\xc1\x05', (7, [])), (b'\x80\x3d\x01\x02\x03\x04\x05', (7, [2])),
                        (b'\x48\x83\x3d\x01\x02\x03\x04\x05', (8, [3])), (ANFANG, (10, [5]))):
            self.assertEqual(n.anfang(b+bytes(16)), soll, b.hex())

    def test_abstand_vor_und_zurueck(self):
        for abstand, soll in ((0, 6), (0x100, 0x106), (-6, 0)):
            self.assertEqual(n.merkmal(0x5000, b'\x8a\x05'+abstand.to_bytes(4, 'little', signed=True)+b'\x80\xe0\x80'), (0x5000+soll, 0x80))

    def test_nur_die_fuenf_dateien_mit_dem_einen_ergebnis(self):
        with tempfile.TemporaryDirectory() as o:
            q, z = [Path(o)/x for x in ('a.rs', 'b.rs', 'c.sh', 'd.rs', 'e.rs')], Path(o)/'notizen/titel.toml'
            for p, x in zip(q, ALLE):
                p.write_text(x)
            summen, gut = [hashlib.sha256(p.read_bytes()).hexdigest() for p in q], n.umwandeln(*ALLE, n.bau())
            quellen = lambda *summen: unittest.mock.patch.object(n, 'QUELLEN', tuple((p, b, s) for (p, b, _), s in zip(n.QUELLEN, summen)))
            for s in (['0']*5, *(summen[:i]+['0']+summen[i+1:] for i in range(5)), [summen[1], summen[0], *summen[2:]]):
                with quellen(*s), self.assertRaisesRegex(n.Fehler, 'wrong checksum'):
                    n.machen(*q, z)
            with quellen(*summen):
                with self.assertRaisesRegex(n.Fehler, 'did not come out as expected'):
                    n.machen(*q, z)
                self.assertFalse(z.exists())
                with unittest.mock.patch.object(n, 'ERGEBNIS', hashlib.sha256(gut.encode()).hexdigest()):
                    n.machen(*q, z)
                    self.assertEqual(([p.name for p in z.parent.iterdir()], z.read_text()), ([z.name], gut))
                with self.assertRaisesRegex(n.Fehler, 'wrong checksum'):
                    n.machen(*q[:4], Path(o)/'fehlt', z)

    def test_die_fassung_des_spiels(self):
        """Sie steht in unserem eigenen Programm, und zwar einmal"""
        self.assertRegex(n.bau(), '^[0-9a-f]{64}$')
        with tempfile.TemporaryDirectory() as o:
            for t in ('', 'const RENDER_BUILD: &str = "%s";\n' % BLAKE3*2, 'const RENDER_BUILD: &str = "%s";\n' % BLAKE3[:-1]):
                p = Path(o)/'hooks.rs'
                p.write_text(t)
                with unittest.mock.patch.object(n, 'BAU', p), self.assertRaisesRegex(n.Fehler, 'does not say which version of the game'):
                    n.bau()

    def test_befehl(self):
        with tempfile.TemporaryDirectory() as o:
            p = Path(o)/'x'
            p.write_text(KORREKTUREN)
            ruf = lambda *w: sp.run([sys.executable, '-I', '-B', str(HIER.parent/'notizen.py'), *map(str, w)], capture_output=True, text=True)
            for r, satz in ((ruf('make', p, p, p, p, p, Path(o)/'y'), 'wrong checksum'), (ruf(), 'make FIXES UPSCALER START RUN PROMPTS TARGET'), (ruf('make', p, p, Path(o)/'y'), 'make FIXES UPSCALER START RUN PROMPTS TARGET')):
                self.assertEqual((r.returncode, r.stdout, satz in r.stderr, 'Traceback' in r.stderr), (1, '', True, False), r.stderr)
            self.assertFalse((Path(o)/'y').exists())


class Form(unittest.TestCase):
    """Unser Programm lehnt die ganze Notiz ab, sobald ein Name darin nicht stimmt. Darum hier dieselben Namen wie in seinem Quelltext"""
    def test_dieselben_namen_wie_im_programm(self):
        rust = (HIER.parents[2]/'crates/winmac-game/src/profile.rs').read_text(encoding='utf-8')
        for abschnitt, art in (('range_fix', 'RangeFix'), ('rain_fix', 'RainFix'), ('series_x_temporal', 'SeriesXTemporal'), ('prompts', 'Prompts')):
            felder = re.findall(r'(?m)^    pub (\w+):', re.search(r'pub struct %s \{\n(.*?)\n\}' % art, rust, re.S)[1])
            hier = re.findall(r'(?m)^(\w+) = ', re.search(r'(?s)\n\[%s\]\n(.*?)(?:\n\n|$)' % abschnitt, NOTIZ)[1])
            self.assertEqual(hier, felder, abschnitt)
        self.assertRegex(re.search(r'pub struct Compute \{\n(.*?)\n\}', rust, re.S)[1], r'(?m)^    pub barrier_after: Vec<String>,$')      # der eine Name aus diesem Abschnitt. Die anderen duerfen fehlen
        kern = (HIER.parents[2]/'crates/winmac-core/src/profile.rs').read_text(encoding='utf-8')
        self.assertIn('pub const FORMAT: u32 = 1;', kern)
        self.assertIn('const ENTRY_MIN: usize = %d;' % n.SPRUNG, kern)

    def test_nichts_vom_spiel(self):
        """In diesem Programm steht kein Ort und kein Befehl aus dem Spiel: Es kennt nur die Form"""
        t = (HIER.parent/'notizen.py').read_text(encoding='utf-8')
        self.assertEqual(set(re.findall(r'\b0x[0-9a-fA-F]+\b', t))-{'0x1000', '0x40', '0x4f', '0x80', '0x83', '0xc0', '0xc7', '0xe0', '0xff', '0xffff'}, set())


if __name__ == '__main__':
    unittest.main()
