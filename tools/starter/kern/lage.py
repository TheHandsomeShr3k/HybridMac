# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Was dieser Mac kann: Geraet (tools/einrichten/geraet.py) und vorhandene Teile (orte.py). Daraus ergibt sich, welche
Werte im Starter grau sind und warum."""
import json
import os
import platform
import plistlib
import re
import subprocess as sp
import sys
from pathlib import Path

from . import messlauf, optionen as o, original
from .orte import ALT_REDSTONE, DURCHGEFALLEN_REDSTONE, HOLEN, NOTIZEN, OHNE_LAUFZEIT, OHNE_REDSTONE, redstone_stand
from .profile import NEUESTE

REPO = Path(__file__).resolve().parents[3]
sys.path.append(str(REPO/'tools/einrichten'))
import laufzeit                                             # noqa: E402
import redstone                                             # noqa: E402
GERAET = REPO/'tools/einrichten/geraet.py'
SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
M5 = 1010      # Apple10. FSR 4 rechnet hier mit den Tensor-Befehlen, davor auf einem laengeren Weg (tools/macos/fsr4/build.sh, winmac_apple10)
VOR_M5 = ('Never run on a chip before the M5. These chips compute it in another way, and that takes the graphics chip longer than on an M5. '
          'If the game gets slower, choose Off.')
REDSTONE_VOR_M5 = 'Made for the M5. For each made picture this chip takes about %d ms longer than with MetalFX (estimated).'
REDSTONE_MEHR = {1: (4, 6, 12), 2: (3, 5, 9), 3: (3, 5, 8), 4: (2, 3, 6)}      # M1 bis M4 mit Max, Pro und ohne beides: geschaetzt aus der Zahl der Kerne, nicht gemessen
REDSTONE_GROESSER = ('Made for the M5. At 1080p this chip takes about %d ms longer for each made picture than with MetalFX (estimated). At %s one takes about %s times as long '
                     'as at 1080p.')
REDSTONE_MAL = {'1440p': '1.6', '4k': '3.6'}      # gemessen am 28.12.2026, beide Wege fuer M1 bis M4 auf einem M5 Pro: 7.2 und 16.0 ms gegen 4.45, 7.3 und 16.2 gegen 4.5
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


def playstation_darin(geraete):
    """Ist unter diesen Eingabegeraeten ein Controller von Sony? Kopfhoerer von Sony melden sich genauso, aber nicht als Gamepad oder Joystick"""
    return any(g.get('VendorID') == 0x54c and g.get('PrimaryUsagePage') == 1 and g.get('PrimaryUsage') in (4, 5) for g in geraete)


def playstation_pad():
    try:
        return playstation_darin(plistlib.loads(sp.run(['/usr/sbin/ioreg', '-a', '-r', '-d', '1', '-c', 'IOHIDDevice'], env=SYSENV, capture_output=True, timeout=5).stdout or b'<plist><array/></plist>'))
    except (OSError, ValueError, AttributeError, sp.SubprocessError, plistlib.InvalidFileException):
        return False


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
        self.log_umgestellt = self.log_gewaehlt = False         # ebenso: war das Session log noch aus wie frueher? Oder sagt gerade jemand selbst, wie er es will?
        self.hdr_umgestellt = self.hdr_gewaehlt = False         # und fuer HDR
        self.redstone_umgestellt = self.bilder_gewaehlt = False         # und fuer die Zwischenbilder, sobald AMD Redstone da ist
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
        if (name, wert) == ('raytracing', 'on') and self.familie and self.familie < M3:
            return 'Needs an M3 chip or newer.'
        if wert == 'on' and not o.gibt_es(name, self.familie):
            return 'An M5 always runs like this.' if (self.familie or 0) >= M5 else 'Only for M3 and M4.'
        if (name, wert) in (('console', 'x'), ('output', '4k')) and (self.geraet.get('ram_gib') or RAM_X) < RAM_X:         # 4K auch nicht als Series S
            return 'Needs %d GB of memory.' % RAM_X
        x = self.pruefung.get(KENNUNG.get((name, wert)), {})
        return (x.get('grund') or 'Does not work on this Mac.') if x.get('geht') == 'nein' else ''

    def fsr4_laenger(self):
        """Ein Satz, wenn FSR 4 auf diesem Chip den laengeren Weg geht, sonst ''. Verboten ist es dort nicht: Das entscheidet, wer spielt."""
        return VOR_M5 if self.familie and self.familie < M5 else ''

    def fsr4_gemessen(self):
        """Was Setup auf diesem Chip ueber die Wege durch FSR 4 gemessen hat (messlauf.py), {} = nichts, das hier gilt. Ab dem M5 gibt es nichts zu waehlen."""
        exe, fsr4 = self.orte.hybrid.exe, self.orte.fsr4
        if not self.familie or self.familie >= M5 or not exe or not fsr4:
            return {}
        return self.einmal('fsr4_gemessen', lambda: messlauf.lesen(exe.parent, self.chip, laufzeit.fassung(fsr4)))

    def redstone_laenger(self, ausgabe='1080p'):
        """Dasselbe fuer AMDs Zwischenbilder: Sie gehen ab dem M1, aber nur der M5 rechnet sie mit den Tensor-Befehlen"""
        if not self.familie or self.familie >= M5:
            return ''
        m = re.search(r'M([1-4])(?: (Max|Ultra|Pro))?', self.chip)
        mehr = REDSTONE_MEHR[int(m[1]) if m else {1007: 1, 1008: 2}.get(self.familie, 3)]
        ms = mehr[2 if not m or not m[2] else 1 if m[2] == 'Pro' else 0]
        return REDSTONE_GROESSER % (ms, o.zeigen('output', ausgabe), REDSTONE_MAL[ausgabe]) if ausgabe in REDSTONE_MAL else REDSTONE_VOR_M5 % ms

    @property
    def fuer_redstone(self):
        return (self.familie or 0) >= M5

    def redstone_empfohlen(self, wahl):
        """Ab dem M5 empfehlen wir AMDs Zwischenbilder, wo sie mit dieser Einstellung gehen und so schon gespielt wurden: im Text der Option und als erste Wahl (starter.py)"""
        return (self.fuer_redstone and o.gilt('frame_generation', wahl) and (wahl['output'], wahl['inner']) == o.REDSTONE_GEFAHREN and
                not o.sperre('frame_generation', 'redstone', wahl, self))

    @property
    def notizen(self):
        """Sind die Angaben zum Spiel da, eigene oder die von Setup? Ohne sie behaelt es als Series X seinen eigenen Skalierer und seine eigene
        Groesse, zwei Drittel der Ausgabe (apps/winmac/src/hooks.rs, match_series_x): also kein FSR 4, kein MetalFX und keine andere innere Groesse."""
        return bool(self.orte.notizen)

    @property
    def ichperspektive(self):
        """Steht in den Angaben zum Spiel, wo es seine Kamera waehlt? In denen von vor dem 27.12.2026 noch nicht (tools/einrichten/notizen.py)"""
        return self.einmal('ichperspektive', lambda: self._in_den_notizen('[first_person]'))

    @property
    def knopfsymbole(self):
        """Steht darin, wie das Spiel den Film mit seinen Knopfsymbolen findet? Auch das erst seit dem 27.12.2026"""
        return self.einmal('knopfsymbole', lambda: self._in_den_notizen('[prompts]'))

    def _in_den_notizen(self, abschnitt):
        try:
            return abschnitt in self.orte.notizen.read_text(encoding='utf-8').splitlines()
        except (AttributeError, OSError, ValueError):
            return False

    @property
    def playstation_pad(self):
        """Ist gerade ein DualSense oder ein DualShock da, am Kabel oder ueber Bluetooth?"""
        return self.einmal('playstation_pad', playstation_pad)

    def ohne_notizen(self, name, wert, wahl):
        """Was deshalb nicht geht. 1440p selbst ginge in der Groesse des Spiels, das hat aber noch niemand gefahren: Wer 1440p aus einer festen Groesse
        will, etwa ein Profil aus 1472x828, faellt darum auf 1080p. Wer 1440p selbst anklickt, bekommt es (optionen.mitziehen)."""
        if self.notizen or wahl['console'] != 'x':
            return ''
        if (name, wert) in (('fsr4', 'on'), ('frame_generation', 'on'), ('frame_generation', 'redstone')):
            return 'With Series X this needs the %s.%s' % (NOTIZEN, HOLEN)
        if (name, wert) == ('output', '4k') or name == 'inner' and wert != 'game' and (wahl['output'], wert) != ('1080p', '1280x720'):
            return 'Needs the %s.%s' % (NOTIZEN, HOLEN)
        # Bei 1080p steht innen 1280x720, das heisst noch nicht, dass jemand 1440p daraus will
        if (name, wert) == ('output', '1440p') and wahl['inner'] != 'game' and (wahl['output'] == '1440p' or wahl['inner'] != '1280x720'):
            return '1440p rendered at %s needs the %s.%s' % (o.zeigen('inner', wahl['inner']), NOTIZEN, HOLEN)
        return ''

    @property
    def redstone(self):
        """Der Ordner, aus dem die Bruecke AMDs Zwischenbilder rechnet. None = er fehlt oder passt nicht, oder die benutzte Bruecke kennt ihn nicht"""
        return self._redstone_ordner().resolve() if not self._ohne_redstone() and not self.einmal('ohne_redstone', self.orte.hybrid.ohne_redstone) else None

    def _redstone_ordner(self):
        return self.orte.ordner/'nur-lokal/redstone'

    def _ohne_redstone(self):
        """Warum der Ordner nicht zaehlt, '' = er zaehlt. Fehlt auch FSR 4, holt Setup mit einem Knopf gleich beides."""
        stand = self.einmal('redstone_stand', lambda: redstone_stand(self._redstone_ordner()))
        if stand in ('gut', 'alt'):
            return ALT_REDSTONE if stand == 'alt' else ''
        return (DURCHGEFALLEN_REDSTONE if stand == 'durchgefallen' else OHNE_REDSTONE) % ('Get FSR 4 and Redstone' if self._fsr4()[1] else 'Get AMD Redstone')

    def _ohne_ordner(self, name, wert, wahl):
        """Angaben zum Spiel, die Laufzeit fuer FSR 4 und die Dateien fuer Redstone. Ob es sie hier geben wird, weiss erst das Einrichten, darum gilt es auch schon vorher."""
        if (name, wert) == ('frame_generation', 'redstone') and self._ohne_redstone():
            return self._ohne_redstone()
        bilder = name == 'button_symbols' and wert in ('playstation', 'keyboard')
        if (name, wert) == ('first_person', 'on') and not self.ichperspektive or bilder and not self.knopfsymbole:
            fehlt = ['chooses its camera']*(not self.ichperspektive)+['finds its button symbols']*(not self.knopfsymbole)      # fehlt beides, ist es ein Satz fuer beide
            return ('Your own title notes do not say where the game %s.' % ' and '.join(fehlt) if self.notizen and not self.orte.geholte_notizen else
                    'Needs the %s of this version.%s' % (NOTIZEN, HOLEN) if self.notizen else 'Needs the %s.%s' % (NOTIZEN, HOLEN))
        return self.ohne_notizen(name, wert, wahl) or (OHNE_LAUFZEIT if (name, wert) == ('fsr4', 'on') and self.orte.fsr4 is None else '')

    def _von_den_teilen(self, name, wert, wahl):
        """Was auf diesem Mac noch nicht da ist."""
        teile = self.orte
        if name == 'version':
            return self.einmal('version', teile.hybrid.fehlt)
        s = wahl['console'] == 's'
        if name == 'inner' and wert in o.KLEINE:
            return self.einmal('kleine_groessen', teile.hybrid.ohne_kleine_groessen)
        if name == 'output' and (wert == '4k' or s and wert != '1080p') or name == 'inner' and o.neue_groesse(dict(wahl, inner=wert)):
            return self.einmal('groessen_s' if s else 'groessen', lambda: teile.hybrid.ohne_groessen(s))
        if (name, wert) == ('fsr4', 'on'):
            return self._fsr4()[0] or (self.einmal('fsr4_nur_1080', teile.fsr4_nur_1080) if wahl['output'] != '1080p' else '')
        if name == 'frame_rate' and wert != '30':
            return self.einmal('bildrate', teile.hybrid.ohne_bildrate)
        if (name, wert) == ('frame_generation', 'on'):
            return self.einmal('zwischenbilder', teile.hybrid.ohne_zwischenbilder)
        if (name, wert) == ('frame_generation', 'redstone'):
            return self.einmal('ohne_redstone', teile.hybrid.ohne_redstone)
        if name == 'frame_rate_shown' and wert != 'max':
            return self.einmal('bildgrenze', teile.hybrid.ohne_bildgrenze)
        if (name, wert) == ('hdr', 'on'):
            return self.einmal('hdr', teile.hybrid.ohne_hdr) or (self.einmal('hdr_fg', teile.hybrid.ohne_hdr_fg) if wahl['frame_generation'] != 'off' else '')
        if (name, wert) == ('anti_lag', 'on'):
            return self.einmal('ohne_anti_lag', teile.hybrid.ohne_anti_lag)
        if (name, wert) == ('first_person', 'on'):
            return self.einmal('ohne_ichperspektive', teile.hybrid.ohne_ichperspektive)
        if name == 'button_symbols' and wert in ('playstation', 'keyboard'):
            return self.einmal('ohne_knopfsymbole', teile.hybrid.ohne_knopfsymbole)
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

    def amd_knopf(self, name, wahl):
        """Der Knopf, der FSR 4 und AMD Redstone von ihren Urhebern holt, None = hier keiner. Fehlt FSR 4, steht er dort und holt gleich beides. Fehlt nur
        Redstone, steht er unter den Zwischenbildern. Wer beides hat, sieht ihn nirgends."""
        if wahl['version'] == 'original' or name not in ('fsr4', 'frame_generation') or self._vom_chip('version', 'hybrid') or self._vom_chip('fsr4', 'on') or (
                self.ohne_notizen('fsr4', 'on', wahl)):
            return None
        fsr4 = self._fsr4()[1]
        ohne = redstone.moeglich() and bool(self._ohne_redstone())
        if name == 'fsr4':
            return ('Get FSR 4 and Redstone' if ohne else 'Get FSR 4') if fsr4 else None
        return 'Get AMD Redstone' if ohne and not fsr4 else None

    def amd_setup(self, wahl):
        """Der Knopf neben Setup: {title, again}. Fehlt etwas davon, ist es derselbe wie bei den Optionen. Ist beides da, holt er es noch einmal ganz neu. None = dieser
        Chip kann es nicht, oder Setup muss erst laufen"""
        if self._vom_chip('version', 'hybrid') or self._vom_chip('fsr4', 'on') or not self.orte.da:
            return None
        holen = self.amd_knopf('fsr4', wahl) or self.amd_knopf('frame_generation', wahl)
        if holen or self._fsr4()[1]:
            return dict(title=holen, again=False) if holen else None
        return dict(title='Reinstall FSR 4'+' and Redstone'*redstone.moeglich(), again=True)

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
