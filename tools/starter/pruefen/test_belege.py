# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Steht zu jeder Option des Starters der genannte Schalter wirklich an der genannten Stelle im Quelltext? Und kommt jeder
Schalter, den der Starter setzt, im Quelltext vor?   /usr/bin/python3 -I -B test_belege.py"""
import json
import re
import sys
import unittest
from pathlib import Path

STARTER = Path(__file__).resolve().parents[1]
REPO = STARTER.parents[1]
sys.path.insert(0, str(STARTER))
from kern import optionen as o, profile, umgebung as u         # noqa: E402
from kern.lage import Lage                                      # noqa: E402
from kern.orte import SCHUTZ, Orte                              # noqa: E402

# Diese liest nicht unser Programm, sondern macOS, Wine, SDL, die C-Bibliothek oder unser umgebauter Tontreiber.
FREMD = re.compile(r'(?:HOME|USER|LOGNAME|PATH|TMPDIR|LANG|LC_\w+|TERM|SHELL|MTL_\w+|METAL_\w+|SDL_\w+|WINE\w*|CX_\w+|ROSETTA_\w+|'
                   r'RUST_\w+|RAYON_NUM_THREADS|WINMAC_TON_\w+|__CF\w+|MVK_\w+|D3DM_\w+|CA_\w+)$')


def lesen(*ordner, endung=''):
    dateien = [p for d in ordner for p in (REPO/d).rglob('*'+endung) if p.is_file() and p.stat().st_size < 2**24]
    return '\n'.join(p.read_text(encoding='utf-8', errors='replace') for p in dateien)


class Belege(unittest.TestCase):
    def test_jede_stelle_gibt_es(self):
        fehlt = []
        for x in o.OPTIONEN:
            self.assertTrue(x.belege, x.id)
            for b in x.belege:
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
                         dict(o.STANDARD, console='s', version='classic', fsr4='off', raytracing='off', sharpness=50, controller='xbox')):
                gesetzt |= set(u.bauen(wahl, lage)[0])
        # Manche Namen setzt der Quelltext zusammen (WINMAC_ + Rest)
        offen = sorted(n for n in gesetzt if not FREMD.fullmatch(n) and n not in text and n.replace('WINMAC_', '', 1) not in text)
        # Dateien des Originals, die erst das Einrichten holt. Bis dahin nennt die Liste, welcher Schalter darin gelesen wird.
        geholt = ' '.join(x.get('why', '') for x in json.loads((REPO/'tools/einrichten/original.json').read_text(encoding='utf-8')) if not (REPO/x['path']).is_file())
        spaeter = [n for n in offen if n in geholt]
        offen = [n for n in offen if n not in spaeter]
        print('%d switches checked, not found in the source: %s%s' % (
            len(gesetzt), ', '.join(offen) or 'none', '; in files that Setup gets first: '+', '.join(spaeter) if spaeter else ''))
        self.assertEqual(offen, [])

    def test_schutz_steht_in_der_bruecke(self):
        text = lesen('tools/macos', endung='metal-bridge.sh')
        self.assertEqual([n for n in (*SCHUTZ, 'WINMAC_SHADER_HINWEIS') if n not in text], [])

    def test_das_menue_im_spiel_bietet_keine_zwischenbilder_an(self):
        """Dasselbe prueft options.rs selbst, aber sein Test laeuft nur unter Wine (tools/macos/test-wine.sh). Hier faellt es jedes Mal auf, auch wenn
        jemand das Menue des Originals wieder hereinholt."""
        text = (REPO/'crates/winmac-hle/src/settings/options.rs').read_text(encoding='utf-8')
        menue = text[text.index('pub const SETTINGS'):text.index('#[cfg(test)]')]
        self.assertIn('key: "frame_counter"', menue)
        self.assertNotRegex(menue, r'(?i)frame[ _]gen|interpolation|\bfg\b')


if __name__ == '__main__':
    unittest.main(verbosity=1)
