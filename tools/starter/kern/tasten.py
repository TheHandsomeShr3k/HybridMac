# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die wichtigsten Tasten, so wie das Fenster sie zeigt: von selbst, wenn jemand dort zum ersten Mal "Keyboard and mouse" waehlt, danach ueber das
Fragezeichen daneben. Was eine Taste tut, entscheidet das Programm (gameinput.rs), und alle stehen in GUIDE.md. Sagt es hier einmal etwas anderes, wird
pruefen/test_tasten.py rot."""

HINWEISE = ('Click into the game once, then the mouse moves the camera. **F8** gives the pointer back.',
            'Back in the game, keys and mouse work at once, or after a click.',
            '**F10** opens a menu: Controls shows which key is which button.')
TAFEL = {
    'On foot': (('W A S D', 'Walk'), ('Shift', 'Run'), ('Space', 'Jump'), ('C', 'Crouch'), ('F', 'Get in, interact'), ('Left click', 'Shoot'),
                ('Right click', 'Aim'), ('R', 'Hit'), ('Q', 'Cover'), ('hold Tab', 'Weapon wheel'), ('Z', 'Look behind')),
    'In a car': (('G', 'Driving keys on, press it first'), ('W', 'Gas'), ('S', 'Brake, reverse'), ('Space', 'Handbrake'), ('E', 'Horn'),
                 ('Left click', 'Shoot'), ('F', 'Get out')),
    'On foot and in a car': (('↑', 'Phone'), ('V', 'Map'), ('Esc', 'Pause'))}
FUSSNOTE = 'On a MacBook hold fn for F8 and F10.'
GESPROCHEN = {'Left click': 'left mouse button', 'Right click': 'right mouse button', '↑': 'Up arrow'}


def gezeigt(orte):
    """Eine leere Datei neben auswahl.json: Gibt es sie, hat das Fenster die Tasten schon einmal von selbst gezeigt. In auswahl.json darf das nicht stehen:
    Eine fruehere Fassung des Starters lehnt mit einem Feld, das sie nicht kennt, die ganze Datei ab, und alle Einstellungen waeren weg."""
    return orte.ordner/'tasten-gezeigt'


def anzeige(orte):
    return dict(shown=gezeigt(orte).exists(), hints=HINWEISE, note=FUSSNOTE,
                groups=[dict(title=titel, rows=[zeile(*z) for z in zeilen]) for titel, zeilen in TAFEL.items()])


def zeile(tasten, text):
    """`keys` wird gezeichnet, jede fuer sich. `spoken` liest VoiceOver vor, dem eine gezeichnete Taste nichts sagt."""
    _, halten, name = tasten.rpartition('hold ')
    buchstaben = name.split()
    return dict(keys=buchstaben if max(map(len, buchstaben)) == 1 else [name], hold=bool(halten), text=text, spoken='%s, %s' % (text, GESPROCHEN.get(tasten, tasten)))
