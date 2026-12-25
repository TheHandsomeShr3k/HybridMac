# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Was dieser Mac kann: Geraet (tools/einrichten/geraet.py) und vorhandene Teile (orte.py). Daraus ergibt sich, welche
Werte im Starter grau sind und warum."""
import json
import os
import platform
import re
import subprocess as sp
import sys
from pathlib import Path

from . import optionen as o, original
from .orte import HOLEN, NOTIZEN, OHNE_LAUFZEIT
from .profile import NEUESTE

REPO = Path(__file__).resolve().parents[3]
sys.path.append(str(REPO/'tools/einrichten'))
import laufzeit                                             # noqa: E402
GERAET = REPO/'tools/einrichten/geraet.py'
SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
M5 = 1010      # Apple10. FSR 4 rechnet hier mit den Tensor-Befehlen, davor auf einem laengeren Weg (tools/macos/fsr4/build.sh, winmac_apple10)
VOR_M5 = ('Never run on a chip before the M5. These chips compute it in another way, and that takes the graphics chip longer than on an M5. '
          'If the game gets slower, choose Off.')
M3 = 1009      # Apple9, Strahlen in Hardware
RAM_X = 24     # GB, kleiner ist die Series X nie gelaufen
FAMILIE = {1: 1007, 2: 1008, 3: 1009, 4: 1009, 5: 1010}     # nur Ersatz, wenn die Geraetepruefung fehlt
# Option und Wert -> Kennung in der Geraetepruefung
KENNUNG = {('version', 'hybrid'): 'hybrid', ('fsr4', 'on'): 'fsr4', ('fsr4', 'off'): 'metalfx',
           ('frame_generation', 'on'): 'frame_generation', ('raytracing', 'on'): 'hw_raytracing', ('console', 'x'): 'series_x',
           ('console', 's'): 'series_s', ('controller', 'dualsense'): 'dualsense',
           ('display', 'gamemode'): 'vollbild_spielmodus', ('prewarmed', 'on'): 'vorwaermen'}


def sysctl(name):
    try:
        return sp.run(['/usr/sbin/sysctl', '-n', name], env=SYSENV, capture_output=True, text=True, timeout=5).stdout.strip()
    except (OSError, sp.SubprocessError):
        return ''


def selbst_nachsehen():
    """Das Noetigste ohne die Geraetepruefung: Name, Kerne, Speicher, macOS. Die GPU-Familie folgt aus dem Namen."""
    chip = sysctl('machdep.cpu.brand_string')
    m = re.match(r'Apple M(\d+)(?: (Pro|Max|Ultra))?', chip)
    try:
        t = sp.run(['/usr/sbin/ioreg', '-r', '-d', '1', '-w', '0', '-c', 'IOAccelerator'], env=SYSENV, capture_output=True,
                   text=True, timeout=5).stdout
    except (OSError, sp.SubprocessError):
        t = ''
    kerne = re.search(r'"gpu-core-count" = (\d+)', t)
    ram = sysctl('hw.memsize')
    return dict(chip=chip, familie=FAMILIE.get(int(m[1])) if m else None, klasse=(m[2] or 'base').lower() if m else None,
                gpu_kerne=int(kerne[1]) if kerne else None, ram_gib=round(int(ram)/2**30) if ram.isdigit() else None,
                macos=platform.mac_ver()[0])


def geraet_holen(ordner=None, frisch=False):
    """{'geraet': {...}, 'optionen': {id: {...}}}. Das Ergebnis gilt bis zum naechsten macOS-Stand und wird gemerkt."""
    merk = Path(ordner)/'geraet.json' if ordner else None
    stand = [sysctl('kern.osversion'), sysctl('hw.model'), GERAET.stat().st_mtime if GERAET.is_file() else 0]
    if merk and not frisch:
        try:
            alt = json.loads(merk.read_text(encoding='utf-8'))
            if alt['stand'] == stand:
                return alt
        except (OSError, ValueError, KeyError, TypeError):
            pass
    neu = dict(stand=stand, geraet=selbst_nachsehen(), optionen={}, quelle='starter')
    if GERAET.is_file():
        try:
            r = sp.run([sys.executable, '-I', '-B', '-S', str(GERAET), '--json'], capture_output=True, text=True, timeout=60)
            z = json.loads(r.stdout.strip().splitlines()[-1])
            neu.update(geraet={**neu['geraet'], **{k: v for k, v in z['geraet'].items() if v is not None}},
                       optionen={x['id']: x for x in z['optionen']}, quelle='geraet.py')
        except (OSError, ValueError, KeyError, IndexError, TypeError, sp.SubprocessError):
            pass
    if merk and neu['quelle'] == 'geraet.py':
        try:
            merk.parent.mkdir(parents=True, exist_ok=True)
            tmp = merk.with_name('geraet.json.%d' % os.getpid())
            tmp.write_text(json.dumps(neu, ensure_ascii=False, indent=1), encoding='utf-8')
            os.replace(tmp, merk)
        except OSError:
            pass
    return neu


class Lage:
    def __init__(self, orte, geraet):
        self.orte, self.geraet, self.pruefung = orte, geraet['geraet'], geraet['optionen']
        self.chip = str(self.geraet.get('chip') or 'unknown chip')
        self.familie = self.geraet.get('familie')
        self.umgestellt = False         # war die gespeicherte Auswahl noch "Xbox" und gilt jetzt als "Controller"? (umstieg.py)
        self.merker = {}

    @classmethod
    def lesen(cls, pfade=None, frisch=False):
        from .orte import Orte
        orte = Orte.lesen(pfade)
        return cls(orte, geraet_holen(orte.ordner, frisch))

    def einmal(self, name, tun):
        if name not in self.merker:
            self.merker[name] = tun()
        return self.merker[name]

    def _vom_chip(self, name, wert):
        """Was der Chip nicht kann. Unabhaengig davon, ob schon eingerichtet ist."""
        if self.familie and name == 'raytracing' and wert == 'on' and self.familie < M3:
            return 'Needs an M3 chip or newer.'
        if wert == 'on' and not o.gibt_es(name, self.familie):
            return 'An M5 always runs like this.' if (self.familie or 0) >= M5 else 'Only for M3 and M4.'
        if name == 'console' and wert == 'x' and (self.geraet.get('ram_gib') or RAM_X) < RAM_X:
            return 'Needs %d GB of memory.' % RAM_X
        x = self.pruefung.get(KENNUNG.get((name, wert)), {})
        return (x.get('grund') or 'Does not work on this Mac.') if x.get('geht') == 'nein' else ''

    def fsr4_laenger(self):
        """Ein Satz, wenn FSR 4 auf diesem Chip den laengeren Weg geht, sonst ''. Verboten ist es dort nicht: Das entscheidet, wer spielt."""
        return VOR_M5 if self.familie and self.familie < M5 else ''

    @property
    def notizen(self):
        """Sind die Angaben zum Spiel da, eigene oder die von Setup? Ohne sie behaelt es als Series X seinen eigenen Skalierer und seine eigene
        Groesse, zwei Drittel der Ausgabe (apps/winmac/src/hooks.rs, match_series_x): also kein FSR 4, kein MetalFX und keine andere innere Groesse."""
        return bool(self.orte.notizen)

    def ohne_notizen(self, name, wert, wahl):
        """Was deshalb nicht geht. 1440p selbst ginge in der Groesse des Spiels, das hat aber noch niemand gefahren: Wer 1440p aus einer festen Groesse
        will, etwa ein Profil aus 1472x828, faellt darum auf 1080p. Wer 1440p selbst anklickt, bekommt es (optionen.mitziehen)."""
        if self.notizen or wahl['console'] != 'x':
            return ''
        if (name, wert) == ('fsr4', 'on'):
            return 'With Series X this needs the %s. Without them the game uses its own upscaler.%s' % (NOTIZEN, HOLEN)
        if (name, wert) == ('frame_generation', 'on'):
            return 'With Series X this needs the %s. %s%s' % (NOTIZEN, o.EIGENER_SKALIERER, HOLEN)
        if (name, wert) == ('output', '4k') or name == 'inner' and wert != 'game' and (wahl['output'], wert) != ('1080p', '1280x720'):
            return 'Needs the %s.%s' % (NOTIZEN, HOLEN)
        # Bei 1080p steht innen 1280x720, das heisst noch nicht, dass jemand 1440p daraus will
        if (name, wert) == ('output', '1440p') and wahl['inner'] != 'game' and (wahl['output'] == '1440p' or wahl['inner'] != '1280x720'):
            return '1440p rendered at %s needs the %s.%s' % (o.zeigen('inner', wahl['inner']), NOTIZEN, HOLEN)
        return ''

    def _ohne_ordner(self, name, wert, wahl):
        """Angaben zum Spiel und die Laufzeit fuer FSR 4. Ob es sie hier geben wird, weiss erst das Einrichten, darum gilt es auch schon vorher."""
        return self.ohne_notizen(name, wert, wahl) or (OHNE_LAUFZEIT if (name, wert) == ('fsr4', 'on') and self.orte.fsr4 is None else '')

    def _von_den_teilen(self, name, wert, wahl):
        """Was auf diesem Mac noch nicht da ist."""
        teile = self.orte
        if name == 'version':
            return self.einmal('version', teile.hybrid.fehlt)
        if (name, wert) == ('output', '4k') or name == 'inner' and o.neue_groesse(dict(wahl, inner=wert)):
            return self.einmal('groessen', teile.hybrid.ohne_groessen)
        if (name, wert) == ('fsr4', 'on'):
            return self._fsr4()[0] or (self.einmal('fsr4_nur_1080', teile.fsr4_nur_1080) if wahl['output'] != '1080p' else '')
        if name == 'frame_rate' and wert != '30':
            return self.einmal('bildrate', teile.hybrid.ohne_bildrate)
        if (name, wert) == ('frame_generation', 'on'):
            return self.einmal('zwischenbilder', teile.hybrid.ohne_zwischenbilder)
        if (name, wert) == ('raytracing', 'on'):
            return self.einmal('ersatz', teile.ersatz_fehlt)
        if (name, wert) == ('controller', 'xbox'):
            return self.einmal('xbox', teile.hybrid.ohne_xbox)
        if (name, wert) == ('prewarmed', 'on'):
            return self.einmal('warm', lambda: teile.hybrid.warm(self.familie))
        if (name, wert) == ('display', 'gamemode'):
            return '' if teile.hybrid.wine and teile.hybrid.app.is_file() else 'This Wine has no app in it, so macOS does not recognise a game.'
        if (name, wert) == ('display', 'fullscreen') and teile.hybrid.eigenes_wine:
            return 'With the Wine that Setup builds, macOS turns Game Mode on in full screen anyway. Choose Window to play without it.'
        return ''

    def _fsr4(self):
        """(Was zu FSR 4 noch fehlt, hilft dagegen nur eine andere Laufzeit?)"""
        def nachsehen():
            fehlt = self.orte.fsr4_fehlt() or ('' if all(laufzeit.gebaut(p, plan) for p, plan, _ in self.orte.fsr4_plaene()) else 'FSR 4 is not fully built.')
            if fehlt:
                return fehlt, True
            f, hier = self.orte.hybrid, laufzeit.fassung(self.orte.fsr4)
            fehlt = f.ohne_fsr4()
            if not fehlt and hier and f.fsr4_laufzeit not in (None, hier):      # kam eine andere, und der Bau brach ab, naehme das Spiel still MetalFX
                fehlt = 'This graphics bridge was built with another version of FSR 4. Please run Setup again.'
            if fehlt and not laufzeit.bekannt(self.orte.fsr4):
                return 'HybridMac does not know this version of the FSR 4 runtime. It knows 3.2, 4.7 and 4.8.', True
            return fehlt, False
        return self.einmal('fsr4', nachsehen)

    def fsr4_wege(self, wahl):
        """Die Knoepfe unter FSR 4, wenn nur die Laufzeit fehlt oder noch nicht eingebaut ist: [{title, folder: fragt nach einem Ordner}]. Leer = es
        geht schon, oder es fehlt etwas, woran sie nichts aendern."""
        if wahl['version'] == 'original' or self._vom_chip('fsr4', 'on') or self.ohne_notizen('fsr4', 'on', wahl):
            return []
        fehlt, andere = self._fsr4()
        if andere:
            return [dict(title='Use FSR 4 from WinMac', folder=False)]*bool(laufzeit.hier())+[dict(title='Choose FSR 4 folder…', folder=True)]
        return [dict(title='Build FSR 4 in', folder=False)]*bool(self.orte.da and fehlt)

    def sperre(self, name, wert, wahl):
        if (name, wert) == ('version', 'original'):
            return self.einmal('original', lambda: original.fehlt(self.orte))
        if wahl.get('version') == 'original' and name != 'version':
            return ''
        return self._vom_chip(name, wert) or self._ohne_ordner(name, wert, wahl) or (self._von_den_teilen(name, wert, wahl) if self.orte.da else '')

    def start_fehlt(self, wahl):
        """Warum der Knopf "Start game" grau ist, '' = es kann losgehen."""
        if wahl['version'] == 'original':
            return original.fehlt(self.orte)
        nie = self._vom_chip('version', 'hybrid')
        if nie:                           # dann hilft auch Setup nicht
            return 'HybridMac cannot start here. '+nie
        if self.orte.nur_frueher:
            return 'This Mac was set up with Classic, which is no longer part of HybridMac. Run Setup once: it builds the Hybrid and asks before it downloads anything.'
        if not self.orte.da:
            return 'This Mac is not set up yet.'
        return self.orte.fehlt() or ' '.join(o.fehler(wahl, self))

    def zeile(self):
        g = self.geraet
        teile = [str(g.get('modell_kurz') or ''), self.chip.replace('Apple ', ''),
                 '%s GPU cores' % g['gpu_kerne'] if g.get('gpu_kerne') else '',
                 '%s GB' % g['ram_gib'] if g.get('ram_gib') else '', 'macOS %s' % g['macos'] if g.get('macos') else '']
        return ' · '.join(t for t in teile if t)

    def fehlliste(self, wahl=None):
        """Was dieser Mac nicht kann oder was noch fehlt, unabhaengig von der Wahl: [(Name, Satz)]"""
        grund = dict(o.STANDARD, **(wahl or {}))
        paare = [(n, w) for n, w in KENNUNG if (n, w) != ('fsr4', 'off')]
        aus = []
        for n, w in paare:
            probe = dict(grund, version=w if n == 'version' else grund['version'] if grund['version'] != 'original' else 'hybrid')
            satz = self._vom_chip(n, w) or self._ohne_ordner(n, w, probe) or (self._von_den_teilen(n, w, probe) if self.orte.da else '')
            if satz:
                titel = o.NACH_ID[n].titel
                name = {'on': titel}.get(w, o.zeigen(n, w)) if n != 'version' else 'HybridMac'
                aus.append((name, satz))
        return aus

    def ungeprueft(self):
        """Alles Gepruefte lief auf einem M5 Pro. Auf jedem anderen Chip ist auch das nur ein Vorschlag."""
        if self.familie and self.familie > NEUESTE:
            return 'New chip, not tested.'
        return '' if re.match(r'Apple M5 Pro\b', self.chip) else 'Everything here was only tested on an M5 Pro so far.'
