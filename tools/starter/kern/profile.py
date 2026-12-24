# SPDX-License-Identifier: GPL-3.0-or-later
"""Die Profile aus profiles.json und welches davon zu diesem Mac passt. Neue Profile brauchen nur einen Eintrag dort."""
import json
import re
from pathlib import Path

from . import optionen as o

DATEI = Path(__file__).resolve().parents[1]/'profiles.json'
DATEN = json.loads(DATEI.read_text(encoding='utf-8'))
PROFILE = {p['id']: p for p in DATEN['profiles']}
NEUESTE = 1010      # Apple10 (M5). Darueber hat noch nie etwas gelaufen, was hier steht.
EIGENE = 'custom'


def anwenden(kennung, wahl):
    """Die Wahl mit den Einstellungen dieses Profils. Was zu keinem Profil gehoert (Controller, Anzeige ...), bleibt."""
    return dict(wahl, **PROFILE[kennung]['settings'])


def profil_von(wahl):
    """Kennung des Profils, dem diese Wahl entspricht, sonst 'custom'."""
    return next((k for k, p in PROFILE.items() if all(wahl[n] == p['settings'][n] for n in o.IM_PROFIL)), EIGENE)


def name(kennung):
    return PROFILE[kennung]['name'] if kennung in PROFILE else 'Custom'


def _passt(r, familie, klasse, gb):
    return (r.get('family_from', 0) <= (familie or 0) <= r.get('family_to', 9999) and
            (not r.get('classes') or klasse in r['classes']) and r.get('gb_from', 0) <= (gb or 0) <= r.get('gb_to', 9999))


def empfehlung(geraet):
    """(Kennung, ein Satz warum) fuer dieses Geraet. `geraet` kommt aus der Geraetepruefung."""
    familie, gb = geraet.get('familie'), geraet.get('ram_gib')
    klasse = geraet.get('klasse') or _klasse(geraet.get('chip') or '')
    r = next(r for r in DATEN['recommend'] if _passt(r, familie, klasse, gb))
    if familie is None and r['profile'] == 'basic':
        r = DATEN['recommend'][-1]
    chip = str(geraet.get('chip') or 'this chip').replace('Apple ', '')
    wer = '%s (%s%s)' % (geraet.get('modell_kurz') or 'Mac', chip, ', %d GB' % gb if gb else '')
    neu = ' This is a new chip, nothing was tested on it.' if familie and familie > NEUESTE else ''
    return r['profile'], 'Recommended for your %s: %s. %s%s' % (wer, name(r['profile']), r['why'].format(gb=gb), neu)


def _klasse(chip):
    m = re.search(r'M\d+(?: (Pro|Max|Ultra))?', chip)
    return (m[1] or 'base').lower() if m else None
