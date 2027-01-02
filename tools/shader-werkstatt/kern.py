# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Gemeinsame Teile der Shader-Werkstatt: Orte, Kennung der Grafikkarte, Schalter, Aufruf unseres Programms unter Wine.

Alles, was hier entsteht (uebersetzte Shader, Pipelines, Listen), bleibt auf diesem Mac, ausserhalb des Repos:
   ~/Library/Application Support/WinMac-Hybrid/speicher/<Grafikkarte>/
       Warmcache/    das fertige Ergebnis, von hier nimmt es der Starter
       code.pack     dieselben uebersetzten Programme in einer Datei, sie spart dem Spiel Arbeitsspeicher (packen.py)
       werkstatt/    Arbeitsordner: cache/, original/, listen, Protokolle, stand.json
"""
import contextlib
import ctypes
import fcntl
import hashlib
import importlib.util
import json
import math
import os
import re
import shutil
import signal
import subprocess as sp
import sys
import threading
import time
from pathlib import Path

HIER = Path(__file__).resolve().parent
REPO = HIER.parents[1]
GERAET = REPO/'tools/einrichten/geraet.py'
STARTER = REPO/'tools/starter/starter.py'
KORREKTUREN = REPO/'tools/einrichten/korrekturen.py'
GEBAUT = 'gebaut.json'                                                # die Marke von Setup neben den Raytracing-Programmen, die es gebaut hat (einrichten.py)
SATZ = ('.dxil', '.views', '.interface')                              # die Dateien, die zu einem dieser Programme gehoeren
LIB = ctypes.CDLL('/usr/lib/libSystem.B.dylib', use_errno=True)
SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')

# Schalter der Umgebung, die nur fuer eine Spielfahrt gelten. Sie aendern keinen uebersetzten Shader.
NUR_FAHRT = re.compile(r'WINMAC_(OFFSCREEN\w*|PROBE_FINISH|THREAD_FLOOR|KEYS|PAD_SCRIPT|PAD_SETTINGS|HOST_\w+|LOG|LOG_FILE|DATA_DIR|CACHE_DIR|METAL_CACHE|METAL_DLL|'
                       r'METAL_FRAME_\w+|METAL_FPS_OVERLAY|METALFX_FG\w*_EXPLICIT|METALFX_EXPOSURE|REDSTONE_\w+|RC_PTS|DXIL_PACK|FSR4\w*|FULLSCREEN|SAVE\w*|\w*SPLASH\w*|'
                       r'METALFX_FG_(DISPLAYS|SPACING|PACING|GUARD|MARKS|PRESERVE|MV_SCALE)|FG_\w+|WIRE_MOTION|'      # wie die Bruecke Zwischenbilder macht und zeigt
                       r'SHADER_HINWEIS|M4_FLUG\w*|M4_NOTBREMSE|M4_RESID_WARTEN|M4_WEITER|M4_NEW_QUEUE\w*|M4_ERHOLUNG\w*|TON_\w+|NATIVE_MSL\w*|'
                       r'PIPELINE_LOG|PREWARM|PREBUILD\w*|WARM_\w+|METAL_IR_ONLY|METAL_IR_MAPPED|METAL_COMPILE_MAX|M4_IR_CACHE_CAP|'
                       r'FENCE_SLEEP|OWN_EVENTS|METAL_LAZY_STEP_MB|VIEWED_ROLL|DRAW_LEAN|STREAM_ROOM|'      # weniger Arbeit fuer den Prozessor
                       r'SLOT_BULK|SLOT_LATE|'         # wann und wie die Tabellen der Shader geschrieben werden, nicht was darin steht
                       r'M4_MESH_PASSES|M4_ROW_WAIT|M4_COUNTS_CLEAR|M4_GROUP_CHECK|M4_ALTE_LUECKEN|M4_MARKS_AFTER_ERROR|M4_FEW_MARKS|M4_SLOW_PASSES|SLOW_NOTE|M4_DUMP_DIR|'      # wo ein Durchgang endet, wartet eine Reihe, ist der Zaehlerspeicher leer, wer sich die Gruppenzahlen ansieht, worauf die eigenen Befehle der Bruecke warten, und Zeitmarken und Dateien nach einem Fehler
                       r'M4_MESH_OWN_COUNT|METAL_WHOLE_PRIMITIVES|METAL_ATOMIC_LAYERS|METAL_VIEW_KINDS|'      # wie viel ein Aufruf zeichnet, und wie Texturen angelegt, gezaehlt und gelesen werden
                       r'ECL_BARRIER|IND_ZEROS|RT_TF_SKIP|RT_COPY_SAFE|RT_FENCE_SPLIT|RT_TOP_SOUND|ONE_PAD|NATIVE_PADS|INPUT_GUIDE|HYBRID_MENU|MENU_LOOK|ANTI_LAG\w*|INPUT_FRESH|FIRST_PERSON\w*|PROMPTS\w*|SEAT|MAP_MOUSE|MOUSE_CURVE|MOUSE_UPDOWN|MOUSE_AIM|PAD_ECHO|PAD_STICKS|METAL_ATOMIC_ROOM|HDR\w*|'
                       r'RENDER_AT|TRIAL_SHAPE|PICTURE_ASPECT|FRAME_HZ\w*|M4_PROF_LOG|M4_PROF_TABLE|CONSERVATIVE_RASTER|'      # innere Groesse, Form des Bildes (heute und unter ihrem spaeteren Namen), Bildrate, und was noch einmal gezeichnet wird
                       r'M4_LODBIAS|SECOND_LODBIAS|ANISOTROPY\w*|'         # wie scharf die Texturen sind: steht in den Samplern, bis zum M4 daneben, und in keinem Shader
                       r'M4_RT_ECKEN|M4_RT_NIE|M4_RT_SIDE|'       # was von kaputten Ecken in die Raytracing-Strukturen kommt und wie viele zugleich gebaut werden: eigene Programme der Bruecke, die hier nicht vorbereitet werden
                       r'M4_RAY_START|M4_RAY_START_AFTER_ERROR|M4_TRIAL|M4_TRIAL_OUT|'       # was vor einem Programm mit Strahlen laeuft: ein winziges der Bruecke, auch das wird hier nicht vorbereitet
                       r'M4_GRID_LAYERS|'              # auf welche Ebene eine Zeichnung ohne Ziel kommt: gehoert zur fertigen Pipeline, nicht zu ihrem Code (lamp-grid.h)
                       r'METAL_FWD_PROGRESS|'       # was Metal vom Warten der Faeden erfaehrt: gehoert zur fertigen Pipeline, nicht zu ihrem Code (compute-tuning.sh)
                       r'WATER_FLOW|M4_WAKE|M4_HANDOFF_GATE|M4_TURNS|M4_FSR4_BLAME|M4_OLD_QUEUE_TEST|'       # was der Prozessor vom Wasser liest, der Weckruf fuer die Karte, wann ein Bild und wann jeder Auftrag zu ihr geht; und wie es ist, wenn die alte Schlange nichts mehr tut
                       r'NO_DEPTH_WRITE|'             # der Tiefenzustand gehoert in Metal nicht zum Shader
                       r'METAL_ALIAS_OWN|'             # wo die kurzlebigen Puffer des Spiels liegen
                       r'METAL_TIGHT\w*|'               # was geht, wenn der Grafikspeicher fast voll ist
                       r'METAL_VIEW_AGE|'              # wie lange eine Ansicht eines Puffers bleibt, die niemand mehr braucht
                       r'REFERENCE_FIX|'               # ob das Spiel einen Verweis zweimal zurueckgibt
                       r'TRAP_RETURNS|'                # ob das Spiel hinter einem Aufruf weiterlaeuft, der es sonst beendet
                       r'SOUND_PICTURE|'               # nur Zeilen im Protokoll: ob Ton und Bild nach einer Pause zusammenbleiben
                       r'AMBIENT_OPEN|'                # wie viel Himmel das Ersatzlicht im Schatten draussen bekommt: eigene Programme der Bruecke, die hier nicht vorbereitet werden
                       r'METALFX_MOTION_SHARP\w*|'     # wie scharf MetalFX zeigt, was sich bewegt: ein eigenes Programm der Bruecke, das hier nicht vorbereitet wird
                       r'METALFX_DROPS\w*|'            # was MetalFX von Regentropfen erfaehrt: ein eigenes Programm der Bruecke, das hier nicht vorbereitet wird
                       r'METALFX_DIRECT\w*|'           # auf welcher Schlange MetalFX rechnet
                       r'WIRE_(GUARD|AA|OVERLAY_SEEN)|'               # was Leitungen die Karte kosten duerfen, die noch einmal gezeichnet werden: eigene Programme der Bruecke, die hier nicht vorbereitet werden
                       r'MOUSE_SENS|MOUSE_UPDOWN|MOUSE_AIM|CURSOR_IDLE_HIDE|KEY_BINDINGS|PAD_SETTINGS|'       # wie schnell die Maus ist, wann der Zeiger im Leerlauf verschwindet, und welche Taste was tut
                       r'HEAT_HAZE|DISTANCE_BLUR|DEPTH_OF_FIELD|AIR_FULL_PICTURE|VIGNETTE|'      # welche Weichzeichner des Spiels aufgezeichnet werden und aus welchem Bild, nicht wie ihre Programme aussehen
                       r'CLOUD_MOTION\w*|'             # was der Hochrechner von den Wolken weiss
                       r'DUALSENSE_TRIGGERS|TRIGGER_TRACE)')         # was die Trigger eines DualSense tun

# Die Maus, die Zwischenbilder, die 4-KiB-Seiten, die Art der Schranken und worauf ein Durchgang wartet aendern keinen Shader. In den ersten Fassungen standen ihre Schalter
# fest auf diesen Werten und zaehlten so mit. So zaehlen sie weiter, gleich was der Starter heute dazu sagt: Sonst muesste nach einem Update jeder Mac alle Shader noch einmal
# vorbereiten. Der Starter hat fuer jeden Chip eine Tabelle solcher Schalter (umgebung.py, KARTE). Jeder daraus steht hier oder eine Zeile weiter in WIE_SONST, oder er zaehlt gar nicht
WIE_FRUEHER = {'WINMAC_MOUSE_PAD': '0', 'WINMAC_METALFX_FG': '0', 'WINMAC_METALFX_FG_CLEAN': '0', 'WINMAC_WATCH_SUBPAGES': '1',
               'WINMAC_M4_VIS_ALIAS': '1', 'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': '1', 'WINMAC_METAL4_TBDR_OVERLAP': '1', 'WINMAC_M4_SHADOW_OVERLAP': '2'}
# Ebenso wenig, wo und in welcher Folge die Karte die Raytracing-Strukturen baut und wie gross die Haufen fuer Puffer sind. Auf M3 und M4 stellten Fassungen bis
# 2026-12-26-6 das nach zwei Aussetzern der Karte um, und "./Start.command trial" stellt den ersten oder einen der letzten zwei um: ob vor der Objektauswahl der Prozessor
# oder die Karte wartet. Einer misst nur (`hanglog on` und `speedlog on`), und einer sagt, wie viele Texturen im Speicher bleiben (ab 48 GB mehr), und
# einer, ob Bilder gehen, deren Speicher das Spiel zurueckgab ("trial as-before" schaltet das aus). Und einer ist die Uhr des Spiels: wie weit sie je Bild hoechstens geht. Bis
# 2026-12-29 stand er leer da und zaehlte so mit. Hier nur, wo es den Schalter gibt:
# Ohne Raytracing fehlen die ersten vier und der letzte, und so zaehlten sie auch. Der letzte zaehlt nur, wie viel sich an den Strukturen je Bild aendert, wenn ihn jemand mit --set
# einschaltet (tools/starter/kern/gesetzt.py)
WIE_SONST = {'WINMAC_M4_RT_QUEUE2': '1', 'WINMAC_M4_RT_NEBEN': '1', 'WINMAC_M4_RT_TOPS': '1', 'WINMAC_M4_RT_KETTE': '59', 'WINMAC_METAL_BUF_HEAP_MB': '32',
             'WINMAC_M4_PASS_PROFILE': '0', 'WINMAC_DRAIN_BEFORE': '4fb41636:cut', 'WINMAC_M4_K_DRAIN_EVENT': '0', 'WINMAC_KEPT_MIPS_AUTO_MB': '1024',
             'WINMAC_METAL_TARGET_EVICT': '1', 'WINMAC_TIME_STEP_MAX': '', 'WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG': '0'}

HAAR = 'WINMAC_HAIR_ATOMIC64'            # Haar, Blaetter und Zaeune mit dem Befehl der Grafikkarte
HAAR_REIHE = 'WINMAC_HAIR_ORDER'         # und ohne ihn, auf M1 und M2, der Reihe nach statt mit Schloessern


STILLE = 900         # Sekunden: Sagt unser Programm so lange nichts, haengt es und wird beendet
STILLE_WIEDER = 60   # danach, wenn werkstatt.py (bloecke) die Pipeline sucht, an der es liegt
# Eigene Ordner fuer Apples Metal-Zwischenspeicher. Programme unter Rosetta und native duerfen sich keinen teilen, sie werfen ihn sich weg.
METAL_ORDNER = {'klassisch': 'winmac-werkstatt', 'hybrid': 'winmac-werkstatt-arm'}


class Abbruch(Exception):
    """Ein Grund in einem Satz, der so angezeigt werden kann. `hilft`: was der Mensch vor dem Mac selbst dagegen tun kann: 'platz' (auf der Platte aufraeumen),
    'setup' (Setup noch einmal), 'spiel' (es waehlen) oder 'warten' (etwas anderes laeuft gerade). '' = nichts davon, dann liegt es an uns: Nur das zaehlt
    werkstatt.py (scheitert) mit. `kurz`: derselbe Grund fuer eine Stelle mit wenig Platz."""

    def __init__(self, text, hilft='', kurz=''):
        super().__init__(text)
        self.hilft, self.kurz = hilft, kurz or text


class Pause(Exception):
    """Vom Menschen angehalten (Ctrl+C oder Zeit um). Alles Fertige bleibt."""


def heim():
    """Der Ordner fuer alles Eigene. WINMAC_HYBRID_PFADE (nur fuer Pruefungen) zeigt auf eine andere pfade.json."""
    p = os.environ.get('WINMAC_HYBRID_PFADE')
    return Path(p).expanduser().resolve().parent if p else Path.home()/'Library/Application Support/WinMac-Hybrid'


def ausserhalb(ordner):
    """Nie in ein Git-Verzeichnis schreiben: Shader duerfen nie eingecheckt werden."""
    o = Path(ordner).resolve() if Path(ordner).exists() else Path(ordner).parent.resolve()/Path(ordner).name
    for p in (o, *o.parents):
        if (p/'.git').exists():
            raise Abbruch('The store lies inside a Git folder (%s). Shaders must never get into a repository. Please choose another folder.' % p)
    if o == REPO or REPO in o.parents:
        raise Abbruch('The store lies inside this repository. Shaders must never get into a repository.')
    return o


def lies_json(p, sonst=None):
    try:
        return json.loads(Path(p).read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return sonst


def schreib_json(p, d):
    p = Path(p)
    p.parent.mkdir(parents=True, exist_ok=True)
    t = p.with_name('%s.neu.%d' % (p.name, os.getpid()))
    t.write_text(json.dumps(d, ensure_ascii=False, indent=1), encoding='utf-8')
    os.replace(t, p)


def klon(a, b):
    """Kopie, die auf APFS keinen Platz kostet."""
    b.parent.mkdir(parents=True, exist_ok=True)
    sp.run(['/bin/cp', '-cRp', str(a), str(b)], check=True)


def datei_klonen(quelle, ziel):
    """Eine einzelne Datei als Klon, ohne ein Programm dafuer zu starten."""
    if LIB.clonefile(os.fsencode(quelle), os.fsencode(ziel), 0) != 0:
        shutil.copy2(quelle, ziel)


def frei_gb(ordner):
    p = Path(ordner)
    while not p.exists():
        p = p.parent
    return shutil.disk_usage(p).free/1e9


def inhalt(p, alle=False):
    """Kennung einer Datei oder eines Ordners nach dem Inhalt, nicht nach dem Ort. Versteckte Dateien in einem Ordner zaehlen nur mit `alle`"""
    h = hashlib.sha256()
    for q in sorted(x for x in p.iterdir() if alle or not x.name.startswith('.')) if p.is_dir() else [p]:
        if q.is_file():
            h.update(q.name.encode()+b'\0'+hashlib.sha256(q.read_bytes()).digest())
    return h.hexdigest()


OHNE_SHADER = re.compile(rb'(?m)^\[(?:first_person|prompts|prompts_live|seat|pad_effects|functions\.(?:choose_camera|view_state|assign_text))\]\n(?:(?![ \t]*\[).*(?:\n|\Z))*|^movie_address = .*\n')


def angaben(p):
    """Kennung eigener Angaben zum Spiel (nur-lokal/titel.toml), wie inhalt(). Was First Person, die Knopf-Symbole, der Sitz am Steuer und die Trigger brauchen, nennt keinen
    Shader und zaehlt nicht: Kommt es in die Datei dazu, gelten die vorbereiteten Shader weiter. Im Zweifel zaehlt alles: Text ueber mehrere Zeilen und fremde
    Zeilenenden liest das Muster nicht"""
    t = p.read_bytes()
    ohne = t if re.search(rb'"""|\'\'\'|\r', t) else OHNE_SHADER.sub(b'', t)
    if ohne != t:
        t = ohne.rstrip()+b'\n'
    return hashlib.sha256(p.name.encode()+b'\0'+hashlib.sha256(t).digest()).hexdigest()


def satz(o):
    """{Name: Pruefsumme} der Raytracing-Programme in diesem Ordner"""
    return {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sorted(o.glob('*')) if p.suffix in SATZ and p.is_file()}


def satz_basis(o):
    """Der Satz, den Setup hier frueher gebaut hat und zu dem die vorbereiteten Shader dieses Macs gehoeren: {kennung, alle, dateien}. Er steht in der
    Marke des neuen, wenn Setup einen anderen daraus gemacht hat. None = es gibt keinen, dann zaehlt der Ordner selbst."""
    marke = lies_json(o/GEBAUT)
    b = marke.get('basis') if isinstance(marke, dict) else None
    return b if isinstance(b, dict) and isinstance(b.get('kennung'), str) and isinstance(b.get('dateien'), dict) else None


def basis_fuer(o):
    """Was in die Marke des naechsten Satzes gehoert, wenn er den in diesem Ordner abloest: Womit alles anfing, bleibt stehen, auch nach vielen Updates"""
    return satz_basis(o) or (dict(kennung=inhalt(o), alle=inhalt(o, True), dateien=satz(o)) if o.is_dir() and satz(o) else None)


def geraet():
    """Chip, Grafikfamilie und Kennung der Grafikkarte (tools/einrichten/geraet.py)."""
    r = sp.run([sys.executable, '-I', '-B', str(GERAET), '--json'], capture_output=True, text=True, timeout=60)
    try:
        g = json.loads(r.stdout.strip().splitlines()[-1])['geraet']
        assert g['familie'] and g['architektur']
        return g
    except (ValueError, KeyError, IndexError, AssertionError) as e:
        raise Abbruch('The device check failed: %s' % (r.stderr.strip()[-200:] or e)) from e


class Werkstatt:
    """Orte und Stand fuer genau eine Grafikkarte."""
    fest = None                                                        # waehrend sie arbeitet: die Schalter, mit denen sie begonnen hat (werkstatt.py, los)

    def __init__(self, teile=None, karte=None):
        self.heim = heim()
        self.pfade = teile if teile is not None else lies_json(self.heim/'pfade.json', {})
        self.geraet = karte or geraet()
        self.familie = int(self.geraet['familie'])
        self.kennung = re.sub(r'[^A-Za-z0-9_.-]', '-', self.geraet['architektur'])
        self.ordner = ausserhalb(Path(self.pfade.get('speicher') or self.heim/'speicher')/self.kennung)
        self.fertig = self.ordner/'Warmcache'
        self.gepackt = self.ordner/'code.pack'
        self.werk = self.ordner/'werkstatt'
        self.cache = self.werk/'cache'
        self.original = self.werk/'original'
        self.logs = self.werk/'protokolle'
        self.stand_datei = self.werk/'stand.json'
        self.sperre = self.werk/'sperre'

    @property
    def ir(self):
        return self.cache/('metal-cache-v1-f%d' % self.familie)/'ir'

    @property
    def archive(self):
        return self.cache/('metal-cache-v1-f%d' % self.familie)

    def stand(self):
        s = lies_json(self.stand_datei, {}) or {}
        return s if s.get('v') == 1 else {'v': 1}

    def merke(self, **neu):
        s = self.stand()
        s.update(neu, v=1)
        schreib_json(self.stand_datei, s)
        return s

    # --- was zum Arbeiten da sein muss -------------------------------------------------------------------------
    def programm(self):
        """(Wine-Starter, exe, Brueckenordner, Art) der Fassung, die hier uebersetzt. Beide geben dieselben Shader."""
        for name in ('klassisch', 'hybrid'):
            f = self.pfade.get(name) or {}
            if not all(f.get(k) for k in ('wine', 'exe', 'bruecke')):
                continue
            wine = Path(f['wine']).expanduser()
            wine = wine if wine.is_file() else wine/'bin/wine'
            exe, br = Path(f['exe']).expanduser(), Path(f['bruecke']).expanduser()
            if wine.is_file() and exe.is_file() and (br/'x86_64-windows/winmac_metal.dll').is_file():
                return wine, exe, br, name
        raise Abbruch('HybridMac is not built on this Mac yet. Run Setup first (tools/einrichten/einrichten.py).', 'setup')

    def paket(self):
        """Das Shader-Paket der eigenen Spielkopie. Es wird nur gelesen."""
        s = self.pfade.get('spiel')
        p = Path(s).expanduser()/'shaders.rpf' if s else None
        if p is None or not p.is_file():
            raise Abbruch('Your copy of the game was not found (no shaders.rpf in the chosen game folder). Choose the game in the starter first.', 'spiel')
        return p

    def pruefe_programm(self):
        """Hat unser Programm den Vorbereitungsweg, und kennt die Bruecke die Schalter der Werkstatt?"""
        wine, exe, br, art = self.programm()
        so = br/('aarch64-unix' if art == 'hybrid' else 'x86_64-unix')/'winmac_metal.so'
        for datei, namen in ((exe, (b'WINMAC_WARM_METAL', b'WINMAC_WARM_SHADERS')), (so, (b'WINMAC_METAL_IR_ONLY',))):
            inhalt = datei.read_bytes() if datei.is_file() else b''
            for n in namen:
                if n not in inhalt:
                    raise Abbruch('%s is too old for the workshop (%s is missing). Please build again.' % (datei.name, n.decode()), 'setup')
        return wine, exe, br, art

    def schalter(self):
        """Dieselben Uebersetzungsschalter wie im Spiel. Sie stecken im Schluessel jeder Datei: Weicht einer ab, uebersetzt
        das Spiel beim Start alles neu. Darum gibt es dafuer genau eine Quelle, den Starter."""
        if self.fest is not None:
            return dict(self.fest)
        datei = os.environ.get('WINMAC_WERKSTATT_SCHALTER')     # nur fuer Pruefungen: fertige Umgebung als JSON-Datei
        if datei:
            alle = lies_json(datei)
        else:
            if not STARTER.is_file():
                raise Abbruch('The starter is missing (tools/starter/starter.py). It defines the settings the shaders are translated with.')
            # --fitted: ohne das, was auf diesem Mac nicht geht. Nur Raytracing aendert dabei Shader (es braucht die Ersatzprogramme und einen M3)
            a = [sys.executable, '-I', '-B', '-S', str(STARTER), '--pfade', str(self.heim/'pfade.json'), 'umgebung', '--json', '--fitted']
            r = sp.run(a, capture_output=True, text=True, timeout=120)
            try:
                alle = json.loads(r.stdout.strip().splitlines()[-1])
            except (ValueError, IndexError) as e:
                raise Abbruch('The starter did not return its settings: %s' % r.stderr.strip()[-200:]) from e
        if not isinstance(alle, dict) or alle.get('WINMAC_GPU') != 'metal':
            raise Abbruch('The settings returned by the starter are not usable.')
        if mac_pfad(str(alle.get('WINMAC_TITLE_PROFILE') or '0')) == (self.heim/'nur-lokal/notizen/titel.toml').resolve():
            del alle['WINMAC_TITLE_PROFILE']      # von Setup geholt (einrichten/notizen.py), nennt keinen Shader. Mit ihr in der Kennung muesste jeder Mac alle noch einmal vorbereiten
        if alle.get('WINMAC_M4_SHADOW_LISTEN') and mac_pfad(str(alle['WINMAC_M4_SHADOW_LISTEN'])) == self.ordner/'overlap.txt':
            del alle['WINMAC_M4_SHADOW_LISTEN']      # hier entstanden (ueberlappung.py), aendert auch keinen
        if 'WINMAC_RAM_LOW' not in alle:
            alle.pop('WINMAC_SPILL_SHADERS', None)      # mit 20 bis 31 GB kam er spaeter dazu, nur fuer das Spiel. Er aendert keinen Shader, und wo er immer schon zaehlte, zaehlt er weiter
        return {k: str(v) for k, v in alle.items()
                if (k.startswith('WINMAC_') and not NUR_FAHRT.fullmatch(k)) or k in ('RAYS', 'RAYS_PLUS')}

    def schalter_kennung(self, alle=False, **anders):
        """Dieselben Schalter als Kennung: Bei Dateien und Ordnern zaehlt der Inhalt, nicht der Ort. Programm, Spiel, Umwandler, Korrekturen und die
        Schritte, die ein Versuch weglaesst, haben ihre eigene, und Haar und Blaetter ohne Schloesser auch (haar). Versteckte Dateien in einem Ordner zaehlen nur mit `alle`: Legt der Finder eine .DS_Store dazu,
        aendert das keinen Shader. Hat Setup die Raytracing-Programme neu gebaut, steht hier weiter der Satz von vorher: Was seitdem anders ist, zaehlt einzeln
        (raytracing)."""
        aus = {}
        alles = {**self.schalter(), **WIE_FRUEHER}
        alles.update({n: v for n, v in WIE_SONST.items() if n in alles})
        if 'WINMAC_METAL_SERIAL_COMPUTE' in alles and 'WINMAC_TITLE_PROFILE' not in alles:
            alles['WINMAC_METAL_SERIAL_COMPUTE'] = '1'      # auch die Reihenfolge der Rechenschritte zaehlt wie frueher: Ohne eigene Angaben zum Spiel stand sie auf 1
        for n, v in {**alles, **anders}.items():
            if n in ('WINMAC_BIN', 'WINMAC_GAME_DIR', 'WINMAC_MSC_LIB', 'WINMAC_CODE_FIXES', 'WINMAC_SHADER_STEPS_OFF', HAAR, HAAR_REIHE):
                continue
            p = mac_pfad(v)
            if p.is_absolute() and p.exists():
                b = satz_basis(p) if n == 'WINMAC_SHADER_REPLACE_DIR' else None
                v = (angaben(p) if n == 'WINMAC_TITLE_PROFILE' and p.is_file() else inhalt(p, alle) if not b else
                     b.get('alle') or b['kennung'] if alle else b['kennung'])
            aus[n] = v
        return aus

    def haar(self, schalter=None):
        """Wie werden 64-Bit-Maxima je Bildpunkt (Haar, Blaetter, Zaeune) uebersetzt? True = mit dem Befehl der Grafikkarte (winmac-gpu, hair_atomic.rs),
        'order' = der Reihe nach (hair_order.rs), False = mit Schloessern. Nur Programme, die sonst Schloesser haetten, bekommen dann eine zweite Uebersetzung
        unter eigenem Schluessel. Alles andere bleibt gueltig, darum stehen die zwei Schalter nicht in schalter_kennung. Sind beide an, sieht unser Programm nach, was geht."""
        s = self.schalter() if schalter is None else schalter
        return s.get(HAAR) == '1' or s.get(HAAR_REIHE) == '1' and 'order'

    def raytracing(self, schalter=None):
        """{Programm: Kennung} der Raytracing-Programme, die anders sind als in dem Satz, zu dem die vorbereiteten Shader gehoeren (satz_basis), {} = keine. In
        unserem Programm steht der Inhalt jedes solchen Programms im Schluessel seiner Uebersetzung (winmac-gpu, shader_replace.rs, cache_key), und nur dort:
        Alles andere bleibt gueltig. Verglichen wird, was wirklich im Ordner liegt."""
        v = (self.schalter() if schalter is None else schalter).get('WINMAC_SHADER_REPLACE_DIR')
        b = satz_basis(mac_pfad(v)) if v else None
        if not b:
            return {}
        da, war = satz(mac_pfad(v)), b['dateien']
        neu = {n.split('.')[0] for n in da.keys() | war.keys() if da.get(n) != war.get(n)}
        return {p: hashlib.sha256(json.dumps(sorted(x for x in da.items() if x[0].split('.')[0] == p)).encode()).hexdigest()[:16] for p in neu}

    def korrekturen(self, schalter=None):
        """{Programm: seine Korrektur} aus der Datei, die der Starter dem Spiel mitgibt (WINMAC_CODE_FIXES), {} = keine. Wie in unserem Programm
        (winmac-gpu, corrections.rs) zaehlt jede nur fuer ihr Programm: Alles andere bleibt gueltig. Eine Datei, die es nicht nimmt, gilt auch hier nicht."""
        p = (self.schalter() if schalter is None else schalter).get('WINMAC_CODE_FIXES') or '0'
        if p == '0':
            return {}
        s = importlib.util.spec_from_file_location('korrekturen', KORREKTUREN)
        m = importlib.util.module_from_spec(s)
        s.loader.exec_module(m)
        try:
            return m.datei_lesen(mac_pfad(p))
        except m.Fehler:
            return {}

    def platz(self, gb):
        """{braucht, frei, fehlt} in GB, wenn weniger als `gb` frei sind, sonst None. Gerundet so, dass die Rechnung aufgeht und das Fehlende danach wirklich reicht"""
        f = frei_gb(self.ordner)
        braucht, frei = math.ceil(round(gb*10, 6))/10, math.floor(f*10)/10
        return dict(braucht=braucht, frei=frei, fehlt=round(braucht-frei, 1)) if f < gb else None

    # --- Aufruf unter Wine --------------------------------------------------------------------------------------
    def wine(self, name, worte, extra, zeile=None, stille=STILLE, jobs=4):
        """`winmac.exe WORTE` in eigener Wine-Umgebung: kein Fenster, kein Netz, Schreibrecht nur im Arbeitsordner.
        `zeile` bekommt jede Ausgabezeile. Rueckgabe (Code, Protokolldatei); Code 124 = es kam zu lange nichts mehr, darum beendet."""
        wine, exe, br, art = self.programm()
        w = self.werk
        for d in (w/'heim', w/'tmp', self.cache, self.logs):
            d.mkdir(parents=True, exist_ok=True)
        pre, vorlage = w/('prefix-'+art), Path((self.pfade.get(art) or {}).get('prefix') or '/gibtesnicht').expanduser()
        if not (pre/'user.reg').exists():                              # eigenes Profil: am besten eine Kopie des eingerichteten, sonst legt Wine eines an
            shutil.rmtree(pre, ignore_errors=True)
            if (vorlage/'user.reg').is_file() and (vorlage/'drive_c/windows').is_dir():
                klon(vorlage, pre)
            elif art == 'hybrid':
                raise Abbruch('The Wine profile for Hybrid is missing. Please run Setup again.', 'setup')
            else:
                pre.mkdir(parents=True)
                (pre/'user.reg').write_text('WINE REGISTRY Version 2\n', encoding='utf-8')
            with open(pre/'user.reg', 'a', encoding='utf-8') as h:      # die Werkstatt oeffnet nie ein Fenster
                h.write('\n[Software\\\\Wine\\\\Drivers]\n"Graphics"="null"\n')
        benutzer = Path(sp.run(['/usr/bin/getconf', 'DARWIN_USER_TEMP_DIR'], capture_output=True, text=True, env=SYSENV).stdout.strip()).resolve().parent
        zaun = w/'zaun.sb'
        zaun.write_text('(version 1)\n(allow default)\n(deny network-outbound (remote ip "*:*") (literal "/private/var/run/mDNSResponder"))\n(deny network-inbound (local ip "*:*"))\n'
                        '(deny file-write* (subpath "/"))\n(allow file-write* (subpath "%s") (subpath "/private/tmp/.wine-%d") (subpath "/dev") (subpath "%s"))\n'
                        % (w, os.getuid(), benutzer), encoding='utf-8')
        z = fensterpfad
        msc = self.pfade.get('msc')
        env = dict(SYSENV, PATH='/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin', LANG='C', HOME=str(w/'heim'), TMPDIR=str(w/'tmp')+'/',
                   WINEPREFIX=str(pre), WINEDEBUG='-all', ROSETTA_ADVERTISE_AVX='1', WINEMSYNC='1',
                   WINEDLLOVERRIDES='winemac.drv,winex11.drv,winewayland.drv,winemenubuilder.exe,mscoree,mshtml=;winedbg.exe=d;d3d12,d3d12core,dxgi=b',
                   WINEDLLPATH=str(br), DIRHELPER_USER_DIR_SUFFIX=METAL_ORDNER[art])
        env.update(self.schalter())
        env.update(WINMAC_METAL_DLL=z(br/'x86_64-windows/winmac_metal.dll'), WINMAC_METAL_CACHE=str(self.cache), WINMAC_CACHE_DIR=z(self.cache),
                   WINMAC_NATIVE_MSL='0', WINMAC_M4_IR_CACHE_CAP='512', WINMAC_PREBUILD='1', RAYON_NUM_THREADS=str(jobs))
        if msc:
            env['WINMAC_MSC_LIB'] = str(Path(msc).expanduser())
        env.update({k: str(v) for k, v in extra.items()})
        kopf = ['/usr/bin/sandbox-exec', '-f', str(zaun)] if Path('/usr/bin/sandbox-exec').exists() else []
        befehl = kopf+[str(wine), str(exe), *worte]
        log = self.logs/(name+'.log')
        zuletzt, still = [time.monotonic()], threading.Event()
        with open(log, 'wb') as h:
            p = sp.Popen(befehl, env=env, cwd=w, stdin=sp.DEVNULL, stdout=sp.PIPE, stderr=sp.STDOUT, start_new_session=True)

            def wache():
                while p.poll() is None:
                    if time.monotonic()-zuletzt[0] > stille:
                        still.set()
                        return self.beende(p, env, kopf, wine)
                    time.sleep(min(2, stille/4))
            threading.Thread(target=wache, daemon=True).start()
            try:
                for b in p.stdout:
                    zuletzt[0] = time.monotonic()
                    h.write(b)
                    if zeile:
                        zeile(b.decode('utf-8', 'replace').rstrip())
                r = p.wait()
            except (KeyboardInterrupt, Pause) as e:
                self.beende(p, env, kopf, wine)
                raise Pause('Stopped.') from e
            finally:
                p.stdout.close()
                self.server_aus(env, kopf, wine)
        return 124 if still.is_set() else r, log

    @staticmethod
    def server_aus(env, kopf, wine):
        """Beendet nur den Wine-Server der Werkstatt (eigener WINEPREFIX)."""
        with contextlib.suppress(OSError, sp.SubprocessError):
            sp.run(kopf+[str(wine.parent/'wineserver'), '-k'], env=env, stdout=sp.DEVNULL, stderr=sp.DEVNULL, timeout=20)

    def beende(self, p, env, kopf, wine):
        self.server_aus(env, kopf, wine)
        for s in (signal.SIGTERM, signal.SIGKILL):
            try:
                p.wait(5)
                return
            except sp.TimeoutExpired:
                with contextlib.suppress(OSError):
                    os.killpg(p.pid, s)


def gesperrt(p):
    """Haelt gerade jemand diese Sperrdatei? Nimmt sie nicht."""
    try:
        with open(p, 'rb') as h:
            fcntl.flock(h, fcntl.LOCK_SH | fcntl.LOCK_NB)
            return False
    except BlockingIOError:
        return True
    except OSError:
        return False


@contextlib.contextmanager
def allein(w):
    """Nur eine Werkstatt zugleich, und nie neben dem Spiel: Der Starter haelt beim Spielen dieselbe Datei starter.lock."""
    for d in (w.werk, w.sperre.parent, w.heim):
        d.mkdir(parents=True, exist_ok=True)
    with contextlib.ExitStack() as stapel:
        for p, grund in ((w.sperre, 'The workshop is already running.'),
                         (w.heim/'starter.lock', 'The game is running. Please quit it first, then try again.')):
            h = stapel.enter_context(open(p, 'a+'))
            try:
                fcntl.flock(h, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as e:
                raise Abbruch(grund, 'warten') from e
        yield


class Anzeige:
    """Fortschritt: im Terminal eine Zeile, mit --json je Meldung ein JSON-Objekt pro Zeile (Namen: README.md)."""

    def __init__(self, als_json=False):
        self.json, self.zuletzt, self.offen = als_json, 0.0, False

    def sag(self, art, text, **mehr):
        if self.json:
            print(json.dumps(dict(v=1, art=art, text=text, **mehr), ensure_ascii=False), flush=True)
            return
        if art == 'progress' and sys.stdout.isatty():
            print('\r\033[K'+text, end='', flush=True)
            self.offen = True
            return
        print(('\n' if self.offen else '')+text, flush=True)
        self.offen = False

    def fortschritt(self, schritt, name, fertig, gesamt, rest=None, immer=False):
        """Hoechstens zweimal je Sekunde (ohne Terminal alle 10 s). `rest` kommt nur aus eigenen Messungen dieses Macs."""
        jetzt = time.monotonic()
        if not immer and jetzt-self.zuletzt < (0.5 if self.json or sys.stdout.isatty() else 10):
            return
        self.zuletzt = jetzt
        text = '%s: %s of %s' % (name, zahl(fertig), zahl(gesamt))+('' if rest is None else ', about %s left' % dauer(rest))
        self.sag('progress', text, schritt=schritt, name=name, fertig=fertig, gesamt=gesamt, rest_s=None if rest is None else round(rest))


def zahl(n):
    return format(int(n), ',')


def dauer(s):
    s = int(round(s))
    return '%d s' % s if s < 90 else '%d min' % round(s/60) if s < 5400 else '%.1f h' % (s/3600)


def fensterpfad(p):
    """Pfad, wie ihn ein Windows-Programm unter Wine sieht"""
    return 'Z:'+str(p).replace('/', '\\')


def mac_pfad(v):
    """Und zurueck"""
    return Path(v[2:].replace('\\', '/') if v[:2] in ('Z:', 'z:') else v)


def kerne():
    try:
        return max(1, int(sp.run(['/usr/sbin/sysctl', '-n', 'hw.logicalcpu'], capture_output=True, text=True, env=SYSENV).stdout))
    except ValueError:
        return 4
