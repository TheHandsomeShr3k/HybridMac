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
from .orte import AELTER, ALT_REDSTONE, DURCHGEFALLEN_REDSTONE, HOLEN, NOTIZEN, OHNE_GROESSE_REDSTONE, OHNE_LAUFZEIT, OHNE_REDSTONE, redstone_groessen, redstone_stand
from .profile import neu_und_ungeprueft

REPO = Path(__file__).resolve().parents[3]
sys.path.append(str(REPO/'tools/einrichten'))
import laufzeit                                             # noqa: E402
import redstone                                             # noqa: E402
GERAET = REPO/'tools/einrichten/geraet.py'
SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
M5 = 1010      # Apple10. FSR 4 rechnet hier mit den Tensor-Befehlen, davor auf einem laengeren Weg (tools/macos/fsr4/build.sh, winmac_apple10)
VOR_M5 = 'A chip before the M5 computes it in another way, and that takes the graphics chip longer: '
# ms je Bild bei 1080p aus 1280x720, vom Hochrechner allein: Das misst Setup auf jedem Mac (messlauf.py), und in den Logs von Spielern bis 28.12.2026 steht es
FSR4_GEMESSEN = {1: '', 2: '1.9 ms a frame on an M2 Max', 3: '1.4 ms a frame on an M3 Max, up to 3.7 on an M3 Pro', 4: '1.2 to 1.5 ms a frame on an M4 Max, up to 2.7 on an M4 Pro and 5.6 on an M4'}
# Frame generation auf M1 bis M4: ein Rat, die Wahl bleibt. Ohne sie rechnet die Karte nur echte Bilder
# Kurz, weil es auf der Seite "Picture" steht: Mit einer Zeile mehr muesste man sie auf vielen Fenstergroessen rollen
FG_SCHNELLER = 'Fastest here is frame generation off%s.'
FG_JE_BILD = 'Per picture, %s.'
# ms je gemachtem Bild bei 1080p, AMD Redstone und Apple MetalFX, '' = dort nicht gemessen: aus den Logs von Spielern, bis 28.12.2026. Chip und Zahl der GPU-Kerne muessen stimmen
FG_GEMESSEN = {('M2 Max', 38): ('6.3 to 6.7', '3.6 to 3.7'), ('M3 Pro', 14): ('8.9', ''), ('M3 Pro', 18): ('', '4.9'), ('M4', 10): ('9.4', ''), ('M4 Pro', 16): ('6.6', '4.5'),
               ('M4 Pro', 20): ('', '3.5'), ('M4 Max', 32): ('3.7', '2.3')}
REDSTONE_MEHR = {1: (4, 6, 12), 2: (3, 5, 9), 3: (3, 5, 8), 4: (2, 3, 4)}      # M1 bis M4 mit Max, Pro und ohne beides, ms mehr als MetalFX: geschaetzt aus der Zahl der Kerne und dem, was gemessen ist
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
        self.format_gewaehlt = False            # waehlt gerade jemand selbst das Bildformat? Dann fragt niemand mehr danach (popups.py, bildwahl)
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

    def bietet(self, id, wahl):
        """Steht diese Option hier im Fenster und im Terminal? Das Bildformat erst, wenn das benutzte Programm es kann, die Neural Engine
        fuer AMD Redstone erst, wenn die Bruecke es kann. Wer schon ein anderes gewaehlt hat und dann zu einem aelteren
        Programm zurueckgeht, sieht es weiter, grau und mit dem Grund. Der Regler der dunklen Ecken und die der Maus haben keine Werte, die grau sein koennten: Kennt sie ein aelteres
        Programm nicht, stehen sie nicht da. Die Neural Engine ist von sich aus an: Wo es sie nicht gibt, tut das nichts (umgebung.py, zwischenbilder), und es haelt niemanden auf.
        3× und 4× hat dagegen jemand gewaehlt. Kann die Bruecke es nicht, sagt sperre das einmal, und es bleibt bei 2×."""
        return (o.gibt_es(id, self.familie) and (id != 'aspect' or not o.normal(wahl) or bool(self.bildformate())) and
                (id not in o.MAUS or not self.einmal('ohne_'+id, lambda: self.orte.hybrid.ohne_mausregler(o.MAUS[id]))) and
                (id != 'vignette' or not self.einmal('ohne_vignette', self.orte.hybrid.ohne_vignette)) and
                (id != 'redstone_neural' or not self.einmal('ohne_neural', self.orte.hybrid.ohne_neural)) and
                (id != 'frame_multiplier' or not self.einmal('ohne_vielfaches', self.orte.hybrid.ohne_vielfaches)))

    def bildformate(self):
        """Die Bildformate ausser 16:9, die das benutzte Programm kann"""
        return self.einmal('bildformate', lambda: self.orte.hybrid.bildformate([k for k in o.FORMATE if k != o.NORMAL]))

    def _vom_chip(self, name, wert):
        """Was der Chip nicht kann. Unabhaengig davon, ob schon eingerichtet ist."""
        if (name, wert) == ('raytracing', 'on') and self.familie and self.familie < M3:
            return 'Needs an M3 chip or newer.'
        if wert == 'on' and name in o.NUR_AUF and not o.gibt_es(name, self.familie):       # die Neural Engine fuer AMD Redstone ist von sich aus an. Vor dem M3 tut das nichts, und niemand hat es gewaehlt
            if name == 'metalfx_direct':
                return 'An M3 or newer does that by itself where macOS lets it.' if (self.familie or 0) >= M3 else 'Only for M1 and M2.'
            return 'An M5 always runs like this.' if (self.familie or 0) >= M5 else 'Only for M3 and M4.'
        if (name, wert) in (('console', 'x'), ('output', '4k')) and (self.geraet.get('ram_gib') or RAM_X) < RAM_X:         # 4K auch nicht als Series S
            return 'Needs %d GB of memory.' % RAM_X
        x = self.pruefung.get(KENNUNG.get((name, wert)), {})
        return (x.get('grund') or 'Does not work on this Mac.') if x.get('geht') == 'nein' else ''

    def geht(self, einstellungen, namen):
        """Gehen hier von den Einstellungen eines Profils alle diese? Danach richtet sich, was der Starter empfiehlt (profile.py)"""
        wahl = dict(o.STANDARD, **einstellungen)
        return not any(o.sperre(n, einstellungen[n], wahl, self) for n in namen)

    def knapp(self, wahl):
        """So viele GB hat dieser Mac, wenn sie fuer das, was diese Einstellung mehr nimmt (optionen.holt_mehr), eng werden, sonst 0. Er hat dann weniger, als die Series X braucht: Mit
        16 GB gingen so Auftraege der Grafikkarte verloren."""
        gb = self.geraet.get('ram_gib') or RAM_X
        return gb if o.holt_mehr(wahl) and gb < RAM_X else 0

    def fsr4_laenger(self):
        """Ein Satz, wenn FSR 4 auf diesem Chip den laengeren Weg geht, sonst ''. Ab dem M3 wird es trotzdem empfohlen, davor entscheidet, wer spielt."""
        if not self.familie or self.familie >= M5:
            return ''
        m = re.search(r'M([1-4])\b', self.chip)
        ms = FSR4_GEMESSEN[int(m[1]) if m else {1007: 1, 1008: 2}.get(self.familie, 3)]
        return VOR_M5+(ms+' (measured).' if ms else 'nobody has measured how much on an M1.')+' If the game gets slower, choose Off.'*(self.familie < M3)

    def fsr4_gemessen(self):
        """Was Setup auf diesem Chip ueber die Wege durch FSR 4 gemessen hat (messlauf.py), {} = nichts, das hier gilt. Ab dem M5 gibt es nichts zu waehlen."""
        exe, fsr4 = self.orte.hybrid.exe, self.orte.fsr4
        if not self.familie or self.familie >= M5 or not exe or not fsr4:
            return {}
        return self.einmal('fsr4_gemessen', lambda: messlauf.lesen(exe.parent, self.chip, laufzeit.fassung(fsr4)))

    def _gemessen(self):
        """(AMD Redstone, Apple MetalFX): ms je gemachtem Bild auf genau diesem Chip, '' = nicht gemessen"""
        return FG_GEMESSEN.get((self.chip.replace('Apple ', ''), self.geraet.get('gpu_kerne')), ('', ''))

    @staticmethod
    def _gemessen_bei(ausgabe, normal):
        """Alle diese Zeiten sind bei 1920 x 1080 gemessen. Das steht dabei, wo jemand etwas anderes sieht. 1080p heisst auch in 21:9 eine Ausgabe, dort stehen die Pixel"""
        return ' at 1920 × 1080' if not normal else ' at 1080p' if ausgabe != '1080p' else ''

    def metalfx_kostet(self, ausgabe='1080p', normal=True):
        """Auf M1 bis M4 der Rat zu Apples Zwischenbildern, sonst ''"""
        if not self.familie or self.familie >= M5:
            return ''
        ms = self._gemessen()[1]
        return FG_SCHNELLER % ''+' '+(FG_JE_BILD % 'MetalFX takes %s ms (measured%s)' % (ms, self._gemessen_bei(ausgabe, normal)) if ms else 'Each made picture takes time from the real ones.')

    def redstone_laenger(self, ausgabe='1080p', normal=True):
        """Dasselbe fuer AMDs: Sie gehen ab dem M1, aber nur der M5 rechnet sie mit den Tensor-Befehlen. Bei 4K gibt es keine von Apple"""
        if not self.familie or self.familie >= M5:
            return ''
        m = re.search(r'M([1-4])(?: (Max|Ultra|Pro))?', self.chip)
        mehr = REDSTONE_MEHR[int(m[1]) if m else {1007: 1, 1008: 2}.get(self.familie, 3)][2 if not m or not m[2] else 1 if m[2] == 'Pro' else 0]
        (amd, apple), dort = self._gemessen(), self._gemessen_bei(ausgabe, normal)
        zeit = FG_JE_BILD % ('AMD Redstone takes %s ms%s (measured%s)' % (amd, ' and MetalFX %s ms' % apple*(bool(apple) and ausgabe != '4k'), dort) if amd else
                             'AMD Redstone takes about %d ms longer than MetalFX (estimated%s)' % (mehr, dort*normal))         # nur geschaetzt: Ein anderes Format aendert daran nichts, was man merkt
        satz = 'Made for the M5. %s %s' % (FG_SCHNELLER % (', then MetalFX'*(ausgabe != '4k')), zeit)
        return satz+' At %s Redstone takes about %s times as long.' % (o.zeigen('output', ausgabe), REDSTONE_MAL[ausgabe]) if normal and ausgabe in REDSTONE_MAL else satz

    @property
    def fuer_redstone(self):
        return (self.familie or 0) >= M5

    def redstone_empfohlen(self, wahl):
        """Ab dem M5 empfehlen wir AMDs Zwischenbilder, wo sie mit dieser Einstellung gehen und so schon gespielt wurden: im Text der Option und als erste Wahl (starter.py)"""
        return (self.fuer_redstone and o.gilt('frame_generation', wahl) and o.redstone_gefahren(wahl) and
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

    @property
    def knopfsymbole_live(self):
        """Steht darin auch, wo das Spiel jedes Symbol einzeln holt? Nur dann wechseln die, die schon zu sehen sind. Das erst seit dem 29.12.2026"""
        return self.einmal('knopfsymbole_live', lambda: self._in_den_notizen('[prompts_live]'))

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
        if (name, wert) in (('fsr4', 'on'), ('frame_generation', 'on'), ('frame_generation', 'redstone')) or name == 'aspect':      # eine Groesse, die das Spiel nicht selbst nimmt
            return 'With Series X this needs the %s.%s' % (NOTIZEN, HOLEN)
        if (name, wert) == ('output', '4k') or name == 'inner' and wert != 'game' and (wahl['output'], wert) != ('1080p', '1280x720'):
            return 'Needs the %s.%s' % (NOTIZEN, HOLEN)
        # Bei 1080p steht innen 1280x720, das heisst noch nicht, dass jemand 1440p daraus will
        if (name, wert) == ('output', '1440p') and wahl['inner'] != 'game' and (wahl['output'] == '1440p' or wahl['inner'] != '1280x720'):
            return '%s rendered at %s needs the %s.%s' % (o.zeigen('output', wert, wahl), o.zeigen('inner', wahl['inner'], wahl), NOTIZEN, HOLEN)
        return ''

    @property
    def redstone(self):
        """Der Ordner, aus dem die Bruecke AMDs Zwischenbilder rechnet. None = er fehlt oder passt nicht, oder die benutzte Bruecke kennt ihn nicht"""
        return self._redstone_ordner().resolve() if not self._ohne_redstone() and not self.einmal('ohne_redstone', self.orte.hybrid.ohne_redstone) else None

    def _redstone_ordner(self):
        return self.orte.ordner/'nur-lokal/redstone'

    def redstone_stand(self):
        """'gut', 'alt', 'durchgefallen' oder 'fehlt' (orte.redstone_stand)"""
        return self.einmal('redstone_stand', lambda: redstone_stand(self._redstone_ordner()))

    def _ohne_redstone(self):
        """Warum der Ordner nicht zaehlt, '' = er zaehlt. Fehlt auch FSR 4, holt Setup mit einem Knopf gleich beides."""
        stand = self.redstone_stand()
        if stand in ('gut', 'alt'):
            return ALT_REDSTONE if stand == 'alt' else ''
        return (DURCHGEFALLEN_REDSTONE if stand == 'durchgefallen' else OHNE_REDSTONE) % ('Get FSR 4 and Redstone' if self._fsr4()[1] else 'Get AMD Redstone')

    def ohne_redstone_groesse(self, pixel):
        """Warum AMDs Zwischenbilder in dieser Groesse nicht gehen, '' = sie gehen: Das weiss der Plan, den Setup hier gemacht hat. Ist er nicht zu lesen, sagt es die Bruecke."""
        kann = self.einmal('redstone_groessen', lambda: redstone_groessen(self._redstone_ordner()))
        return '' if kann is None or tuple(pixel) in kann else OHNE_GROESSE_REDSTONE % tuple(pixel)

    def _ohne_ordner(self, name, wert, wahl):
        """Angaben zum Spiel, die Laufzeit fuer FSR 4 und die Dateien fuer Redstone. Ob es sie hier geben wird, weiss erst das Einrichten, darum gilt es auch schon vorher."""
        if (name, wert) == ('frame_generation', 'redstone') and (self._ohne_redstone() or self.ohne_redstone_groesse(o.ausgabe(wahl, o.skaliert_auf(wahl)))):
            return self._ohne_redstone() or self.ohne_redstone_groesse(o.ausgabe(wahl, o.skaliert_auf(wahl)))
        bilder = name == 'button_symbols' and wert in o.GEZEICHNET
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
        if name == 'inner' and o.kleiner(o.INNEN.get(wert, o.KLEINSTES_BILD)):
            return self.einmal('groessen_klein', lambda: teile.hybrid.ohne_groessen(klein=True))
        if name == 'output' and (wert == '4k' or s and wert != '1080p') or name == 'inner' and o.neue_groesse(dict(wahl, inner=wert)):
            return self.einmal('groessen_s' if s else 'groessen', lambda: teile.hybrid.ohne_groessen(s))
        if (name, wert) == ('fsr4', 'on'):
            return self._fsr4()[0] or (self.einmal('fsr4_nur_1080', teile.fsr4_nur_1080) if o.ueber_1080p(wahl) else '')
        if name == 'frame_rate' and wert != '30':
            return self.einmal('bildrate', teile.hybrid.ohne_bildrate)
        if (name, wert) == ('frame_generation', 'on'):
            return self.einmal('zwischenbilder', teile.hybrid.ohne_zwischenbilder)
        if (name, wert) == ('frame_generation', 'redstone'):
            return self.einmal('ohne_redstone', teile.hybrid.ohne_redstone)
        if name == 'frame_multiplier' and wert != '2' and wahl['frame_generation'] == 'redstone':        # ohne AMD Redstone tut es nichts
            return self.einmal('ohne_vielfaches', teile.hybrid.ohne_vielfaches)
        if name == 'frame_rate_shown' and wert != 'max':
            return self.einmal('bildgrenze', teile.hybrid.ohne_bildgrenze)
        if (name, wert) == ('hdr', 'on'):
            return self.einmal('hdr', teile.hybrid.ohne_hdr) or (self.einmal('hdr_fg', teile.hybrid.ohne_hdr_fg) if wahl['frame_generation'] != 'off' else '')
        if name in o.WEICH and wert == 'off':
            return self.einmal('ohne_schaerfe', teile.hybrid.ohne_schaerfe)
        if (name, wert) == ('anti_lag', 'on'):
            return self.einmal('ohne_anti_lag', teile.hybrid.ohne_anti_lag)
        if (name, wert) == ('first_person', 'on'):
            return self.einmal('ohne_ichperspektive', teile.hybrid.ohne_ichperspektive)
        if name == 'button_symbols' and wert in o.GEZEICHNET:
            nintendo = wert == 'nintendo'
            return self.einmal('ohne_nintendo' if nintendo else 'ohne_knopfsymbole', lambda: teile.hybrid.ohne_knopfsymbole(nintendo))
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
        """Der Knopf neben Setup: {title, again}. Fehlt etwas davon, ist es derselbe wie bei den Optionen. Ist beides da, holt er es noch einmal ganz neu.
        None = dieser Chip kann es nicht, oder Setup muss erst laufen"""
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
        if name == 'aspect':
            return '' if wert == o.NORMAL else AELTER if wert not in self.bildformate() else self.ohne_notizen(name, wert, wahl)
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
        return self.orte.hybrid.starter_zu_alt()[0] or self.orte.fehlt() or ' '.join(o.fehler(wahl, self))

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
        """Alles, was ich selbst geprueft habe, lief auf einem M5 Pro. Auf jedem anderen Chip ist auch das nur ein Vorschlag."""
        if neu_und_ungeprueft(self.geraet):
            return 'New chip, not tested.'
        return '' if re.match(r'Apple M5 Pro\b', self.chip) else 'I have only tested this on an M5 Pro so far.'
