# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Tasten, die das Fenster zeigt: Sie stimmen mit GUIDE.md und dem Programm ueberein, und von selbst kommen sie nur einmal.
   /usr/bin/python3 -I -B test_tasten.py"""
import contextlib
import io
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path.insert(0, str(HIER.parent))
import starter                                              # noqa: E402
from kern import optionen as o, tasten                      # noqa: E402
from kern.lage import Lage                                  # noqa: E402
from kern.orte import Orte                                  # noqa: E402

REPO = HIER.parents[2]
NAMEN = {'Left click': 'Left mouse button', 'Right click': 'Right mouse button', '↑': 'Arrow keys', 'hold Tab': 'Tab'}       # so heissen sie im Leitfaden
IM_AUTO = {('G', 'Driving keys on, press it first'): 'When you sit in a car, press **G**. Now **W** is gas', ('W', 'Gas'): '**W** is gas',
           ('S', 'Brake, reverse'): '**S** brakes and reverses', ('Space', 'Handbrake'): '**Space** is the handbrake', ('E', 'Horn'): '**E** the horn',
           ('Left click', 'Shoot'): 'the left mouse button shoots', ('F', 'Get out'): 'Getting out with F brings the walking keys back'}


class Leitfaden(unittest.TestCase):
    def setUp(self):
        name = next(w.name for w in o.NACH_ID['controller'].werte if w.id == 'keyboard')        # so heisst auch der Abschnitt, den das Fenster aufschlaegt
        self.text = re.search(r'\n## %s\n(.*?)\n## ' % name, (REPO/'GUIDE.md').read_text(encoding='utf-8'), re.S)[1]
        self.saetze = ' '.join(self.text.split())

    def test_zu_fuss(self):
        """Neben jeder Taste steht in der Tabelle, was sie hier tun soll. Keine Zeile der Tabelle fehlt hier, ausser der Kamera: Die steht im ersten Hinweis."""
        hier, fehlt = {NAMEN.get(t, t): (t, text) for titel, zeilen in tasten.TAFEL.items() for t, text in zeilen if titel != 'In a car'}, []
        for zeile in self.text.splitlines():
            if zeile.startswith('| **'):
                namen, tut = re.findall(r'\*\*(.+?)\*\*', zeile.split('|')[1]), re.sub(r'In a car [^.]*|[^,]* in a car,', '', zeile.split('|')[3]).lower()
                taste, text = hier.pop(next((n for n in namen if n in hier), ''), ('', ''))
                fehlt += [namen]*(not taste)
                self.assertEqual([w for w in re.findall(r'\w+', text.lower()) if w not in tut], [], zeile)
                self.assertEqual('hold ' in taste, 'hold it for' in tut, zeile)
        self.assertEqual((hier, fehlt), ({}, [['Mouse', 'I J K L']]))

    def test_im_auto(self):
        self.assertEqual(set(tasten.TAFEL['In a car']), set(IM_AUTO))
        for satz in IM_AUTO.values():
            self.assertIn(satz, self.saetze)
        self.assertIn('"Driving keys: W gas, S brake, Space handbrake, left mouse button shoots", "G or getting out (F) brings',
                      (REPO/'crates/winmac-hle/src/modules/gameinput.rs').read_text(encoding='utf-8'))

    def test_hinweise(self):
        hier, dort = ' '.join(tasten.HINWEISE).replace('**', ''), re.sub(r'\*\*| \(fn\+F\d+ on a MacBook\)', '', self.saetze)
        for stueck, *satz in (('Click into the game once',), ('the mouse moves the camera',), ('F8 gives the pointer back',), ('Controls shows which key is which button',),
                              ('Back in the game, keys and mouse work at once, or after a click', 'when you come back to the game the mouse moves the camera again '
                               'if the pointer is over the picture. If it is not, click into the picture once.')):
            self.assertTrue(stueck in hier and (satz or [stueck])[0] in dort, stueck)

    def test_vorgelesen(self):
        """So steht es im Fenster: einzeln gezeichnete Tasten, und fuer VoiceOver ein ganzer Name."""
        for z, soll in ((('W A S D', 'Walk'), (list('WASD'), False, 'Walk, W A S D')), (('hold Tab', 'Weapon wheel'), (['Tab'], True, 'Weapon wheel, hold Tab')),
                        (('Left click', 'Shoot'), (['Left click'], False, 'Shoot, left mouse button')), (('↑', 'Phone'), (['↑'], False, 'Phone, Up arrow'))):
            ist = tasten.zeile(*z)
            self.assertEqual((ist['keys'], ist['hold'], ist['spoken']), soll)


class NurEinmal(unittest.TestCase):
    def test_beim_ersten_waehlen(self):
        """Erst wenn jemand im Fenster die Tastatur waehlt und das gemerkt wird. Eine aeltere auswahl.json hat davon nichts, und kein anderer Klick zaehlt."""
        with tempfile.TemporaryDirectory() as d:
            merker, lage = Path(d)/'auswahl.json', Lage(Orte({}, Path(d)), dict(geraet=dict(chip='Apple M5', familie=1010, klasse='base', ram_gib=24, macos='27.2.1'), optionen={}))
            merker.write_text(json.dumps(dict(controller='keyboard', hud='off')))
            tastatur, xbox = '{"controller": "keyboard"}', '{"controller": "xbox"}'
            for worte, controller, soll in (
                    ((), 'keyboard', False), (('--profile', 'basic', '--save'), 'keyboard', False), (('--choice', '{"hud": "apple"}', '--save'), 'keyboard', False),
                    (('--choice', xbox, '--save'), 'xbox', False), (('--choice', tastatur), 'keyboard', False),
                    (('--choice', tastatur, '--save'), 'keyboard', True), (('--choice', xbox, '--save'), 'xbox', True)):
                with mock.patch.object(starter.Lage, 'lesen', return_value=lage), contextlib.redirect_stdout(io.StringIO()) as aus:
                    self.assertEqual(starter.main(['state', '--json', *worte]), 0)
                z = json.loads(aus.getvalue())
                self.assertEqual((next(x['value'] for x in z['options'] if x['id'] == 'controller'), z['keys']['shown']), (controller, soll), worte)
            # Eine fruehere Fassung lehnt auswahl.json mit einem fremden Feld ganz ab, dann waeren alle Einstellungen weg
            self.assertEqual(set(json.loads(merker.read_text())), set(o.STANDARD))


if __name__ == '__main__':
    unittest.main()
