# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Wo auf diesem Mac alles liegt. Die Orte stehen in EINER Datei ausserhalb des Repos, geschrieben von tools/einrichten:
   ~/Library/Application Support/WinMac-Hybrid/pfade.json
Hier wird nur gelesen und geprueft. Der Ordner der Datei ist auch der Ablageort fuer Auswahl, Spielstaende, Sperre und Merkdatei."""
import hashlib
import importlib.util
import json
import mmap
import os
import re
import struct
import sys
from pathlib import Path

from . import spiel

ORDNER = Path.home()/'Library/Application Support/WinMac-Hybrid'
WERKSTATT = Path(__file__).resolve().parents[2]/'shader-werkstatt'
SCHUTZ = ('WINMAC_M4_RESID_WARTEN', 'WINMAC_M4_FLUG', 'WINMAC_M4_NOTBREMSE')
ERSATZ_STRAHLEN = 64      # Programme mit eigener Sicht auf die Strahlenstrukturen (*.compute.views)
FELDER = ('spiel', 'spiel_exe', 'spielstand', 'laeufe', 'hybrid', 'fsr4', 'msc', 'ersatz', 'titel', 'paket',
          'sperren', 'neustart_merker', 'speicher', 'fassung')
FRUEHER = 'klassisch'     # so hiess in pfade.json die Fassung, die bis zum 25.12.2026 ganz unter Rosetta lief. Auf manchem Mac steht nur sie da
PRIVAT = {'titel': 'title notes', 'ersatz': 'ray tracing programs', 'fsr4': 'FSR 4 runtime'}
NOTIZEN, HOLEN = 'title notes', ' Run Setup and allow the download.'      # steht auf einer Seite mehrmals, also kurz. Was sie sind, sagt der Text zu FSR 4
AELTER = 'The version in use does not know this yet. Run Setup once.'      # nach "Go back to previous version", oder solange Setup noch nicht wieder lief
OHNE_REDSTONE = 'Needs a file from AMD, which may not be part of this project. Setup gets it: "%s".'      # so heisst der Knopf von Setup, siehe lage.py
DURCHGEFALLEN_REDSTONE = 'It did not pass its test on this graphics chip. "%s" tries it once more.'
ALT_REDSTONE = 'The Redstone files on this Mac belong to another version. Run Setup once, it makes them anew without a download.'
UMWANDLER = Path(__file__).resolve().parents[2]/'macos/redstone/convert.py'
OHNE_LAUFZEIT = 'Not on this Mac yet. MetalFX is used.'      # eine Zeile auch in der schmalsten Karte. Wer es holt, sagt der Knopf darunter


def kennt(datei, *namen):
    """Welche dieser Namen im Programm stehen. Ein Schalter, den das Programm nicht kennt, tut nichts."""
    try:
        with open(datei, 'rb') as h, mmap.mmap(h.fileno(), 0, access=mmap.ACCESS_READ) as m:
            return {n for n in namen if m.find(n.encode()) >= 0}
    except (OSError, ValueError):
        return set()


def umwandler_fassung():
    """Die Pruefsumme, mit der convert.py seinen Ordner zeichnet, ohne dafuer noch ein Python zu starten: Das Fenster fragt oft. None = diesen Umwandler gibt es nicht."""
    if not UMWANDLER.is_file():
        return None
    try:
        art = importlib.util.spec_from_file_location('redstone_convert', UMWANDLER)
        m = importlib.util.module_from_spec(art)
        art.loader.exec_module(m)
        return m.made_by()
    except Exception:       # was auch immer darin nicht geht: Dann passt kein Ordner zu ihm
        return ''


def redstone_stand(ordner):
    """'gut', 'alt' (eine andere Fassung hat ihn gemacht), 'durchgefallen' (bei der Probe auf der Karte) oder 'fehlt': der Ordner, den Setup aus AMDs Datei macht
    (tools/macos/redstone/convert.py). Er zaehlt erst mit der Probe und wenn jede Datei da ist. Ihre Pruefsummen vergleicht Setup."""
    try:
        d = json.loads((ordner/'redstone.json').read_text(encoding='utf-8'))
        probe, dateien = d['tested'], d['files']
        if d['v'] != 1 or not probe or not dateien or not all((ordner/n).stat().st_size for n in dateien):
            return 'fehlt'
        return 'alt' if umwandler_fassung() not in (None, d['made_by']) else 'durchgefallen' if probe.get('ok') is False else 'gut'
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return 'fehlt'


def bauart(datei):
    """Fuer welche Prozessoren eine Programmdatei von macOS gebaut ist: {'arm64', 'x86_64'}, leer = kein Mac-Programm."""
    namen = {0x01000007: 'x86_64', 0x0100000c: 'arm64'}
    try:
        with open(datei, 'rb') as h:
            k = h.read(1024)
    except OSError:
        return set()
    if k[:4] == b'\xcf\xfa\xed\xfe' and len(k) >= 8:
        arten = [struct.unpack('<I', k[4:8])[0]]
    elif k[:4] == b'\xca\xfe\xba\xbe':
        arten = [struct.unpack('>I', k[i:i+4])[0] for i in range(8, 8+20*min(k[7], 8), 20) if len(k) >= i+4]
    else:
        arten = []
    return {namen[a] for a in arten if a in namen}


def privates(p):
    """Was im Ordner nur-lokal ganz da ist: {Feld: Ort}. Ihn legt man selbst auf den zweiten Mac, nichts daraus steht im Repo.
    Was in pfade.json steht, geht vor. tools/einrichten haelt es genauso."""
    return {feld: ort for feld, ort, da in (('titel', p, (p/'titel.toml').is_file()), ('ersatz', p/'ersatz', any((p/'ersatz').glob('*.dxil'))),
                                            ('fsr4', p/'fsr4', (p/'fsr4/src').is_dir() and (p/'fsr4/build').is_dir())) if da}


class Fassung:
    """Die Teile unserer Fassung: Wine, unser Programm, Bruecke, Wine-Profil, vorgewaermter Speicher."""
    art, prozessor = 'aarch64-unix', 'arm64'

    def __init__(self, daten):
        ort = lambda feld: Path(daten[feld]).expanduser().resolve() if daten.get(feld) else None
        self.wine, self.exe, self.bruecke = ort('wine'), ort('exe'), ort('bruecke')
        self.prefix, self.warmcache = ort('prefix'), ort('warmcache')
        self.eigenes_wine = daten.get('wine_aus') == 'own'            # hier aus Wines Quelltext gebaut, nicht aus CrossOver Preview
        if self.wine and self.wine.name in ('wine', 'wine-app') and self.wine.parent.name == 'bin':
            self.wine = self.wine.parent.parent

    @property
    def lader(self):
        return self.wine/'bin/wine'

    @property
    def server(self):
        return self.wine/'bin/wineserver'

    @property
    def app(self):
        # Nur aus einer echten App heraus erkennt macOS ein Spiel und schaltet den Spielmodus ein.
        return self.wine/'bin/wine-app'

    @property
    def so(self):
        return self.bruecke/self.art/'winmac_metal.so'

    @property
    def dll(self):
        return self.bruecke/'x86_64-windows/winmac_metal.dll'

    def programm(self, spielmodus):
        return self.app if spielmodus else self.lader

    def fehlt(self):
        """Was zum Start fehlt, als Satz. '' = alles da."""
        for ort, was in ((self.wine, 'Wine'), (self.exe, "WinMac's own program"), (self.bruecke, 'the graphics bridge'),
                         (self.prefix, 'the Wine profile')):
            if ort is None:
                return 'Not set up yet, %s is missing.' % was
        for datei in (self.lader, self.server, self.exe, self.so, self.dll):
            if not datei.is_file():
                return 'A file is missing: %s.' % datei.name
        if not (self.prefix/'drive_c').is_dir():
            return 'The Wine profile is empty.'
        if self.prozessor not in bauart(self.so):
            return 'This graphics bridge was not built for this version.'
        ohne = sorted(set(SCHUTZ)-kennt(self.so, *SCHUTZ))
        if ohne:      # ohne den Schutz gegen Haenger wird nie gestartet
            return 'This graphics bridge has no hang protection (%s is missing).' % ', '.join(ohne)
        return ''

    def ohne_xbox(self):
        """Fuer den Weg ueber Wine braucht dessen winebus SDL (so in CrossOvers Wine) oder Apples GameController. Der direkte Weg braucht beides nicht.
        Dieselbe Regel wie in tools/einrichten/wine_bau.py, andere_controller."""
        so = self.wine/'lib/wine'/self.art/'winebus.so' if self.wine else None
        return '' if not so or not so.is_file() or kennt(so, 'libSDL2', 'GCController') else (
            'This Wine knows no controllers itself. The choice "Controller" does not need that. Run Setup again only if you want to go through Wine all the same.')

    def ohne_fsr4(self):
        """Eine Bruecke, die ohne FSR 4 gebaut wurde, naehme stillschweigend MetalFX. Ist diese Fassung gar nicht eingerichtet, sagt das schon fehlt()."""
        return '' if self.bruecke is None or kennt(self.so, 'WINMAC_FSR4_ROOT') else 'This graphics bridge was built without FSR 4. Please run Setup again.'

    def ohne_zwischenbilder(self):
        """In einer frueheren Version, zu der jemand zurueckgeht, laufen sie noch an der Notbremse vorbei."""
        return '' if self.bruecke is None or kennt(self.so, 'frame generation makes no frame') else 'The version in use does not have it yet.'

    def ohne_redstone(self):
        """Eine Bruecke von frueher, zu der jemand zurueckgeht, uebergeht den Schalter fuer AMDs Zwischenbilder ohne ein Wort."""
        return '' if self.bruecke is None or kennt(self.so, 'WINMAC_REDSTONE_FG') else AELTER

    def ohne_hdr(self):
        """Dazu gehoeren unser Programm und die Bruecke. Kennt es eines der beiden nicht, bliebe das Bild ohne ein Wort, wie es war."""
        alt = self.exe and not kennt(self.exe, 'WINMAC_HDR') or self.bruecke and not kennt(self.so, 'WINMAC_HDR_SCREEN')
        return AELTER if alt else ''

    def ohne_hdr_fg(self):
        """HDR mit Zwischenbildern kann erst eine neuere Bruecke. Die davor liesse HDR weg."""
        return '' if self.bruecke is None or kennt(self.so, 'WINMAC_HDR_FG') else AELTER

    def ohne_hdr_look(self):
        """Die Bruecke davor zeigt dunkle Stellen in HDR zu dunkel. Waehlen kann man es dort, von selbst geht es nicht an (umstieg.py)."""
        return '' if self.bruecke is None or kennt(self.so, 'WINMAC_HDR_LOOK') else AELTER

    def ohne_bildgrenze(self):
        return '' if self.exe is None or kennt(self.exe, 'WINMAC_FRAME_HZ_SHOWN') else AELTER

    def ohne_anti_lag(self):
        """Dazu gehoeren unser Programm (wann das Spiel liest) und die Bruecke (wie lange es wartet)."""
        alt = self.exe and not kennt(self.exe, 'WINMAC_INPUT_FRESH') or self.bruecke and not kennt(self.so, 'WINMAC_ANTI_LAG')
        return AELTER if alt else ''

    def ohne_maus(self):
        """Der Wert fuer WINMAC_MOUSE_PAD, mit dem die Maus im Spiel nichts tut, ein Klick aber den Zeiger aus dem Bild nimmt. Ein aelteres Programm kennt
        nur 0, und dort bleibt der Zeiger stehen."""
        return 'pointer' if self.exe is None or kennt(self.exe, 'WINMAC_MOUSE_PAD=pointer') else '0'

    def ohne_ichperspektive(self):
        return '' if self.exe is None or kennt(self.exe, 'WINMAC_FIRST_PERSON') else AELTER

    def ohne_knopfsymbole(self):
        return '' if self.exe is None or kennt(self.exe, 'WINMAC_PROMPTS') else AELTER

    def ohne_groessen(self, series_s=False):
        """Ein aelteres Programm uebergeht einen Schalter, den es nicht kennt, ohne ein Wort. Dann stuende im Fenster eine Groesse, die es nicht gibt.
        Mit Series S gibt es die Groessen etwas spaeter als mit Series X. Den Schalter kannte das Programm davor schon, den Satz dazu nicht."""
        return '' if self.exe is None or kennt(self.exe, 'path as a Series S' if series_s else 'WINMAC_RENDER_AT') else AELTER

    def ohne_kleine_groessen(self):
        """Die Groessen unter 1280 x 720 kamen spaeter als die anderen. Ein Programm davor liesse sie weg und spielte in seiner eigenen"""
        return '' if self.exe is None or kennt(self.exe, 'a size below 1280x720 goes with Series S') else AELTER

    def nur_dualsense(self):
        """Ein aelteres Programm nimmt mit der Wahl "Controller" allein einen DualSense, und ein anderer taete ohne ein Wort nichts."""
        return self.exe is not None and not kennt(self.exe, 'WINMAC_NATIVE_PADS')

    def ohne_bildrate(self):
        """WINMAC_FRAME_HZ kannte schon ein aelteres, dort galt er aber auch in Menues und beim Laden. Erst das neue kennt den zweiten Namen."""
        return '' if self.exe is None or kennt(self.exe, 'WINMAC_FRAME_HZ_NOW') else AELTER

    @property
    def fsr4_laufzeit(self):
        """Pruefsumme der Laufzeit, mit der Setup diese Bruecke gebaut hat (fassung.json), None = steht nicht da, so in Fassungen von vor dem 25.12.2026"""
        try:
            return json.loads((self.exe.parent/'fassung.json').read_text(encoding='utf-8')).get('fsr4_laufzeit')
        except (OSError, ValueError, AttributeError):
            return None

    def nimmt_korrekturen(self):
        """Liest unser Programm Korrekturen aus einer Datei? Eine fruehere Version, zu der jemand zurueckgeht, kennt den Schalter nicht."""
        return bool(self.exe) and bool(kennt(self.exe, 'WINMAC_CODE_FIXES'))

    def warm(self, familie):
        """Warum es keinen vorgewaermten Speicher fuer diese Grafikkarte gibt, '' = da."""
        w = self.warmcache
        if w is None or not w.is_dir():
            return 'No shaders are prepared yet.'
        da = sorted(p.name for p in w.glob('metal-cache-v1-f*') if p.is_dir())
        if familie and 'metal-cache-v1-f%d' % familie not in da:
            return 'The prepared shaders belong to another graphics chip (%s).' % (', '.join(da) or 'empty')
        if not (w/'pipelines/early-pipelines.txt').is_file():
            return 'The prepared shaders have no list of pipelines.'
        return ''


class Orte:
    def __init__(self, daten=None, ordner=ORDNER):
        daten = daten or {}
        self.unbekannt = sorted(set(daten)-set(FELDER)-{'v', 'monitor', FRUEHER})
        self.ordner = Path(ordner)
        self.da = bool(daten.get('hybrid'))                              # schon eingerichtet? Die Spielauswahl allein zaehlt nicht
        self.nur_frueher = bool(daten.get(FRUEHER)) and not self.da
        ort = lambda feld: Path(daten[feld]).expanduser().resolve() if daten.get(feld) else None
        self.spiel, self.spielstand, self.laeufe = ort('spiel'), ort('spielstand'), ort('laeufe') or self.ordner/'Sessions.noindex'
        if not any(t.endswith('.noindex') for t in self.laeufe.parts):
            self.laeufe /= 'Sessions.noindex'     # jeder Start legt ueber 70.000 Dateien an, die soll Spotlight nicht lesen
        self.msc, self.paket = ort('msc'), ort('paket')
        self.privat = {f: p for f, p in privates((self.ordner/'nur-lokal').resolve()).items() if not daten.get(f)}
        self.titel, self.ersatz, self.fsr4 = (ort(f) or self.privat.get(f) for f in PRIVAT)
        self.speicher = ort('speicher') or self.ordner/'speicher'
        self.exe_name = str(daten.get('spiel_exe') or '')
        self.sperren = [Path(p).expanduser() for p in daten.get('sperren') or ()]
        self.neustart_merker = [Path(p).expanduser() for p in daten.get('neustart_merker') or ()]
        self.hybrid = Fassung(daten.get('hybrid') or {})
        if self.exe_name != Path(self.exe_name).name:
            raise ValueError('pfade.json: spiel_exe must be a plain file name.')

    @classmethod
    def lesen(cls, datei=None):
        """Aus pfade.json. Gibt es die Datei noch nicht, ist `da` falsch."""
        datei = Path(datei or os.environ.get('WINMAC_HYBRID_PFADE') or ORDNER/'pfade.json').expanduser()
        try:
            daten = json.loads(datei.read_text(encoding='utf-8'))
        except FileNotFoundError:
            return cls(ordner=datei.parent)
        except ValueError as err:
            raise ValueError('pfade.json is not readable: %s' % err) from err
        if not isinstance(daten, dict):
            raise ValueError('pfade.json is not readable.')
        return cls(daten, datei.parent)

    def eigenes(self):
        """Namen der Teile, die der Mensch mitgebracht hat. Den Raytracing-Satz mit dieser Marke hat das Einrichten hier selbst gebaut."""
        return [PRIVAT[f] for f, p in self.privat.items() if f != 'ersatz' or not (p/'gebaut.json').is_file()]

    @property
    def spiel_exe(self):
        return self.spiel/self.exe_name if self.spiel and self.exe_name else None

    def fehlt(self):
        """Gemeinsame Teile, ohne die gar nichts startet, '' = alles da."""
        if self.msc is None or not self.msc.is_file():
            return "Apple's shader converter is missing."
        return spiel.pruefen(self.spiel_exe)

    def titel_datei(self, name):
        """Eine Datei aus dem privaten Ordner mit den Angaben zum Spiel, None = nicht da. Er kommt nie aus dem Repo."""
        p = self.titel/name if self.titel else None
        return p if p and p.is_file() else None

    def ueberlappung(self, familie):
        """Hinter welchen Programmen darf die naechste Arbeit frueher anfangen (WINMAC_M4_SHADOW_LISTEN)? Die eigene Liste, sonst die der Werkstatt fuer
        diese Grafikkarte, wenn jemand genau sie angesehen hat und sie auf diesem Chip gilt (ueberlappung_chips.py: noch nicht auf M3 und M4). None = keine, dann
        wartet alles wie immer."""
        eigene, warm = self.titel_datei('schattenliste.txt'), self.hybrid.warmcache
        liste = warm and warm.parent/'overlap.txt'
        if eigene or not liste or not liste.is_file():
            return eigene
        if str(WERKSTATT) not in sys.path:
            sys.path.append(str(WERKSTATT))
        import ueberlappung
        import ueberlappung_chips
        return liste if ueberlappung_chips.used(familie) and ueberlappung.proven(liste) else None

    @property
    def geholte_notizen(self):
        """Die Angaben zum Spiel, die Setup aus dem Original gemacht hat (tools/einrichten/notizen.py). None = keine, oder es gibt eine eigene titel.toml:
        Die geht immer vor."""
        p = self.ordner/'nur-lokal/notizen/titel.toml'
        return p.resolve() if p.is_file() and not self.titel_datei('titel.toml') else None

    @property
    def notizen(self):
        """Die Angaben zum Spiel, die unser Programm bekommt, None = keine"""
        return self.titel_datei('titel.toml') or self.geholte_notizen

    @property
    def korrekturen(self):
        """Die Korrekturen fuer Wasser und Nebel (tools/einrichten/korrekturen.py): hier von Setup gemacht oder selbst hingelegt, None = keine"""
        p = self.ordner/'nur-lokal/korrekturen/korrekturen.txt'
        return p.resolve() if p.is_file() else None

    def fsr4_fehlt(self):
        """FSR 4 braucht die auf diesem Mac gebauten Rechenschritte und die Gewichte, auf die sie zeigen."""
        if self.fsr4 is None:
            return OHNE_LAUFZEIT
        try:
            plaene = self.fsr4_plaene()
        except (OSError, ValueError, KeyError, TypeError):
            return 'FSR 4 is not fully built.'
        if not plaene:
            return 'FSR 4 is not built on this Mac yet.'
        if not all(gewichte for _, _, gewichte in plaene):
            return 'FSR 4 points to weights that are not on this Mac. Please build it again.'
        return ''

    def fsr4_nur_1080(self):
        """Ueber 1080p braucht FSR 4 eigene Rechenschritte. Nicht jede Laufzeit hat sie, und ohne sie naehme das Spiel still MetalFX."""
        b = self.fsr4/'build'
        return '' if any(b.glob('fsr412_2160_di1_*_ae1_*/bindings.json')) and (b/'fsr412_native_2160').is_dir() else (
            'The FSR 4 runtime on this Mac only has the parts for 1080p. MetalFX goes at every size.')

    def fsr4_plaene(self):
        """[(Datei, Plan, Gewichte)]. Der Plan nennt seine Gewichte mit festem Ort. Kam der Ordner nur-lokal von einem anderen Mac, stimmt
        der nicht mehr, dann gilt dieselbe Datei in diesem Ordner, wenn ihre Pruefsumme passt. None = keine da. Eine ganze Laufzeit hat
        daneben Plaene fuer aeltere Modelle (fsr411_…), die niemand benutzt."""
        aus = []
        for p in sorted((self.fsr4/'build').glob('fsr412_*/bindings.json')):
            plan = json.loads(p.read_text(encoding='utf-8'))
            fest = Path(plan['initializer'])
            hier = self.fsr4/'build'/fest.parent.name/fest.name
            if fest.is_file() and fest.resolve().is_relative_to(self.fsr4):
                hier = fest
            elif 'fsr4' not in self.privat or not hier.is_file() or hashlib.sha256(hier.read_bytes()).hexdigest() != plan.get('initializer_sha256'):
                hier = None
            aus.append((p, plan, hier))
        return aus

    def fsr4_anpassen(self):
        """Schreibt in nur-lokal den Ort der Gewichte auf diesem Mac in die Plaene. Woanders wird nie etwas geaendert."""
        for p, plan, hier in self.fsr4_plaene():
            if hier and plan['initializer'] != str(hier) and 'fsr4' in self.privat:
                neu = p.with_name(p.name+'.neu')
                neu.write_text(json.dumps(dict(plan, initializer=str(hier)), indent=2, sort_keys=True)+'\n', encoding='utf-8')
                os.replace(neu, p)

    def ersatzprogramme(self):
        """Kennungen der Programme, fuer die im eigenen Ordner ein Ersatz liegt (Dateien KENNUNG.STUFE.dxil)."""
        if self.ersatz is None or not self.ersatz.is_dir():
            return []
        namen = (re.fullmatch(r'([0-9a-f]{16})\.[a-z]+\.dxil', p.name) for p in self.ersatz.iterdir())
        return sorted({m[1] for m in namen if m})

    def ersatz_fehlt(self):
        """Raytracing geht nur mit den Ersatzprogrammen: Ohne sie laesst unser Programm alle Strahlen weg (mac_switches.rs)."""
        if self.ersatz is None or not self.ersatz.is_dir():
            return 'Needs the ray tracing programs. Run Setup: it asks once and builds them on this Mac.'
        sicht = {p.name[:16] for p in self.ersatz.glob('*.compute.views')}
        voll = sicht & set(self.ersatzprogramme())
        if len(voll) < ERSATZ_STRAHLEN:
            return 'The replacement programs for ray tracing are incomplete (%d of %d).' % (len(voll), ERSATZ_STRAHLEN)
        return ''

    def gepackt(self):
        """Die gepackten Shader: die Datei aus pfade.json, sonst die, welche die Shader-Werkstatt neben den vorgewaermten Speicher legt
        (packen.py). None = keine. Sie spart nur Arbeitsspeicher, und unser Programm nimmt daraus nur, was Byte fuer Byte stimmt."""
        w = self.hybrid.warmcache
        for p in (self.paket, w and (w.parent/'code.pack').resolve()):
            try:
                with open(p, 'rb') as h:
                    if h.read(8) == b'DXILPK01':
                        return p
            except (OSError, TypeError):
                pass
        return None
