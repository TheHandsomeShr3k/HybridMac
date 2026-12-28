# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Aus der Wahl wird die Umgebung und der Befehl, mit dem das Spiel startet. Nichts wird vom Terminal oder von der App
uebernommen: Wine-, Metal- und Mitschnitt-Schalter von aussen koennten sonst unbemerkt mitlaufen. Nur WINMAC_M4_WEITER=0 gilt
auch von aussen, denn damit wird der Schutz strenger.
Die Grundwerte in grundschalter.json sind die der Fahrten vom 24.12.2026 (Profil "Standard")."""
import hashlib
import json
import os
import pwd
import re
from pathlib import Path

from . import messlauf, optionen as o, umstieg
from .orte import kennt

GRUND = json.loads((Path(__file__).resolve().parent/'grundschalter.json').read_text(encoding='utf-8'))
# Gegen Haenger der Grafikkarte. Immer an, in keiner Oberflaeche abwaehlbar, vor jedem Start noch einmal geprueft.
SCHUTZ = {'WINMAC_M4_RESID_WARTEN': '5', 'WINMAC_M4_FLUG': '1', 'WINMAC_M4_NOTBREMSE': '6'}
# Arbeitet die Karte nach einem Fehler weiter, geht auch das Spiel weiter: Die Bruecke urteilt (WEITER, bis zu so viele in einer Minute), und winmac.exe
# raeumt hinter dem verlorenen Auftrag auf (ERHOLUNG, metal/recovery.rs). Das eine ohne das andere gibt es hier nicht
WEITER = {'WINMAC_M4_WEITER': '5', 'WINMAC_M4_ERHOLUNG': '1'}
# Von sich aus nur echte Bilder. Das Original haette Zwischenbilder an, bei ihm bleiben sie immer aus (original.py)
NUR_ECHTE = {'WINMAC_METALFX_FG': '0', 'WINMAC_METALFX_FG_CLEAN': '0'}
LOG = ('warn,winmac::hooks=info,winmac_gpu::pipeline=info,winmac_gpu::metal=info,winmac_gpu::pipeline::make=info,'
       'winmac_hle::modules::fidelityfx=info,winmac_hle::modules::gameinput=info,winmac_gpu::mac_switches=info,'
       'winmac_gpu::shader_replace=info,winmac_gpu::corrections=info,winmac_gpu::metal::rt=info,winmac_hle::modules::dstorage=info,'
       'winmac_gpu::descriptor::metal=info,winmac_gpu::pipeline::dxil_pack=info,winmac_gpu::mips=info,winmac_gpu::texback=info')
LOG_DAZU = (',winmac_gpu::thread_class=info,winmac_gpu::helpers=info,winmac_hle::modules=info,winmac_loader=info,'
            'winmac::run=info,winmac_gpu::descriptor=info')
LOG_TAKT = ',winmac_gpu::frame=info'       # nur mit einer anderen Bildrate als 30: Die Umgebung der Vorgabe bleibt, wie sie war
STILL = {'WINMAC_METAL_HITCH_MS': '500', 'WINMAC_M4_SLOW_CB_MS': '500', 'WINMAC_METAL_MEMLOG': '0', 'WINMAC_AUDIO_DIAG': '0'}
MITTEL = {'WINMAC_METAL_HITCH_MS': '50', 'WINMAC_M4_SLOW_CB_MS': '100', 'WINMAC_METAL_MEMLOG': '1', 'WINMAC_AUDIO_DIAG': '1',
          'WINMAC_AUDIO_WATCH': '1', 'WINMAC_PIPELINE_WAITS': '40'}       # das letzte: welches Bild wie lange auf einen Shader wartete
# WINMAC_METAL_GPU_TIMES und WINMAC_M4_PASS_PROFILE gehoeren in keine Stufe: das eine umgeht Metal 4, das andere stoert die Messung (nur mit `hanglog on` und `speedlog on`).
# FRAME_LEVELS schaltet ein vom Bildwechsel entkoppeltes Zeigen still ab (metal-bridge.sh), darum nur in High.
STUFEN = {'off': STILL, 'low': dict(STILL, WINMAC_METAL_MEMLOG='1'), 'medium': MITTEL, 'high': dict(MITTEL, WINMAC_METAL_FRAME_LEVELS='1')}
ANZEIGE = {'apple': ('1', '0'), 'bridge': ('0', '1'), 'off': ('0', '0')}      # MTL_HUD_ENABLED liest macOS selbst
SDL_AUS = {'SDL_JOYSTICK_HIDAPI': '0', 'SDL_JOYSTICK_IOKIT': '0', 'SDL_JOYSTICK_MFI': '0'}
# "dualsense" heisst im Fenster "Controller": der direkte Weg, seit WINMAC_NATIVE_PADS fuer jeden Controller, den macOS kennt. "xbox" geht ueber Wine
CONTROLLER = {
    'dualsense': dict(SDL_AUS, WINMAC_CONTROLLER='dualsense', WINMAC_NATIVE_PADS='any', WINMAC_DUALSENSE='1', WINMAC_DUALSENSE_LIGHT='0,0,0.25',
                      WINMAC_HOST_PADS='1'),
    'xbox': dict(WINMAC_CONTROLLER='xbox', WINMAC_DUALSENSE='0', WINMAC_HOST_PADS='1', WINMAC_PAD_RESCUE='1'),
    'keyboard': dict(SDL_AUS, WINMAC_CONTROLLER='xbox', WINMAC_DUALSENSE='0', WINMAC_HOST_PADS='0')}
# Ohne Strahlen: das geschaetzte Umgebungslicht, so wie play-main-mac.sh es ohne RAYS einstellt
OHNE_STRAHLEN = {'WINMAC_AMBIENT': 'estimate', 'WINMAC_METAL_AMBIENT_RECIP': '1', 'WINMAC_METAL_AMBIENT_SHADE': '1',
                 'WINMAC_METAL_AMBIENT_LARGE_GROUPS': '1', 'WINMAC_METAL_AMBIENT_UNROLL': '1', 'WINMAC_ALPHA_LIGHT': '0',
                 'WINMAC_RAY_SKIP': 'activate,shadow'}
MIT_STRAHLEN = {'WINMAC_METAL_RT': 'only', 'WINMAC_RAY_SKIP': '0', 'WINMAC_AMBIENT': '', 'WINMAC_ALPHA_LIGHT': ''}
# Aus tools/macos/sets/16gb.txt. Alle acht liest unser Programm selbst (winmac-gpu, winmac-game), geprueft in test_belege.py.
WENIG_SPEICHER = {'WINMAC_PATCH_MASKED': 'all', 'WINMAC_FAULT_TRACKING': '1', 'WINMAC_NO_HANG_WATCHDOG': '1', 'WINMAC_RAM_LOW': '0.15',
                  'WINMAC_RAM_FREE': '0.20', 'WINMAC_EVICT_HEAP_UAV': '1', 'WINMAC_SPILL_SHADERS': '1', 'WINMAC_KEPT_MIPS_MB': '320'}
FAMILIE_MAX = 1010      # weiter fragt die Bruecke nicht, auch nicht auf neueren Chips (metal-bridge.sh, gpu_family)


def win(p):
    """Pfad, wie ihn Wine sieht."""
    return 'Z:'+str(p).replace('/', '\\')


def familie(lage):
    """GPU-Familie, so wie Bruecke und Shader-Speicher sie nennen."""
    return min(lage.familie, FAMILIE_MAX) if lage.familie else None


def schattenliste(lage):
    """Die Liste fuer WINMAC_M4_SHADOW_LISTEN (orte.ueberlappung)"""
    return lage.orte.ueberlappung(familie(lage))


def bild(wahl):
    """Schalter fuer Konsole, Ausgabe und innere Groesse. Die Regeln stehen in hooks.rs, render_mode(). Nur ein Paar, das es frueher nicht gab, nennt seine
    Groesse selbst (WINMAC_RENDER_AT). "quality" steht dabei, damit es nicht unter zwei Drittel faellt, falls das Programm sie doch nicht nimmt."""
    e, neu = dict(WINMAC_OUTPUT='%dx%d' % o.AUSGABE[wahl['output']]), o.neue_groesse(wahl)
    if wahl['console'] == 's':
        # Series S skaliert selbst: "quality" laesst die Groesse des Spiels (zwei Drittel), "balanced" waere kleiner als 1280x720
        e.update(WINMAC_SERIES_X_TEMPORAL='0', WINMAC_TEST_SERIES_X_1440='0', WINMAC_UPSCALER_MODE='quality',
                 WINMAC_HUD_1080P='0', WINMAC_PRESENT_PLANE='0', WINMAC_PRESENT_COMPOSITE='1')
    else:
        e.update(WINMAC_SERIES_X_TEMPORAL='1', WINMAC_TEST_SERIES_X_1440=str(int(wahl['inner'] == '1472x828' and not neu)),
                 WINMAC_UPSCALER_MODE='quality' if wahl['inner'] == 'game' or neu else 'balanced', WINMAC_HUD_1080P='1')
    if neu:
        e['WINMAC_RENDER_AT'] = wahl['inner']
    return e


def zwischenbilder(wahl, lage):
    """Die Schalter von MetalFX stehen immer da, dazu, dass sie so gewollt sind (_EXPLICIT): Dann gilt die Wahl im Fenster vor einer alten Zeile in settings.ini (settings.rs,
    launch_pick; nach dem zweiten fragt nur noch ein winmac.exe von frueher). F10 im Spiel geht trotzdem, bis zum naechsten Start. Dafuer nennt der Starter auch den Ordner von
    Redstone immer, wenn es ihn gibt. Zu waehlen ist nur das Verfahren. Was es sauberer macht, ist in der Bruecke immer an."""
    art = wahl['frame_generation']
    e = dict(WINMAC_METALFX_FG=str(int(art == 'on')), WINMAC_METALFX_FG_CLEAN='1')
    e.update({k+'_EXPLICIT': '1' for k in e})
    if lage.redstone:
        e.update(WINMAC_REDSTONE_FG=str(int(art == 'redstone')), WINMAC_REDSTONE_ROOT=str(lage.redstone))
    return e


def gerechnet(e, konsole):
    """Innere Groesse, nachgerechnet wie render_mode() in apps/winmac/src/hooks.rs, aus der fertigen Umgebung."""
    b, h = map(int, e['WINMAC_OUTPUT'].split('x'))
    art = e.get('WINMAC_UPSCALER_MODE', '').strip()
    unser = e.get('WINMAC_FIDELITYFX_METALFX') == 'temporal'
    x = unser and konsole == 'series-x' and e.get('WINMAC_SERIES_X_TEMPORAL') == '1'
    if x or unser and konsole == 'series-s':
        innen = o.INNEN.get(e.get('WINMAC_RENDER_AT'))
        klein = e.get('WINMAC_RENDER_AT') in o.KLEINE         # nur mit Series S bei 1080p
        if innen and (b, h) in o.AUSGABE.values() and o.paar((b, h), innen) and (not klein or not x and (b, h) == o.AUSGABE['1080p']):
            return innen
    if x:
        if (b, h) == (1920, 1080):
            return 1280, 720        # ohne Notizen waehlt das Spiel seinen eigenen Skalierer, auch mit zwei Dritteln
        if (b, h) == (2560, 1440) and e.get('WINMAC_TEST_SERIES_X_1440') == '1' and art == 'balanced':
            return 1472, 828
    m = re.fullmatch(r'(\d+)%', art)
    prozent = 58 if art == 'balanced' else int(m[1]) if m and 58 <= int(m[1]) <= 66 else None
    if prozent is None:
        return round(b*2/3), round(h*2/3)
    return tuple((x*prozent+800)//1600*16 for x in (b, h))


def speicher(e, gb):
    """Wie viel Speicher die Grafikkarte halten darf, bevor sie leere Bloecke zurueckgibt. 24 GB: 12, so liefen unsere
    Fahrten. Sonst die Regel des Originals: 45 % bis 32 GB, darueber keine Grenze (play-main-mac.sh)."""
    if not gb or gb == 24:
        return
    if gb > 32:
        e.pop('WINMAC_METAL_BUDGET_GB', None)
        return
    e['WINMAC_METAL_BUDGET_GB'] = '%.1f' % (gb*.45)
    if gb < 20:
        e.update(WENIG_SPEICHER)
        e.pop('WINMAC_KEPT_MIPS_AUTO_MB', None)
        if 'WINMAC_METAL_RT_POSITIONS_MB' in e:
            e['WINMAC_METAL_RT_POSITIONS_MB'] = '256'       # so gross wie im Original (rays.sh)


PROGRAMME_DATEI = 'programs.idx'      # so heisst das Verzeichnis der einen Datei, in die ein neues winmac.exe sie schreibt (pipeline/containers.rs)


def programme_auf_platte(gb, exe):
    """Das Spiel uebergibt gleich zu Beginn Zehntausende Programme und zeichnet nur mit einem Teil davon. Unter 32 GB haelt unser Programm sie bis zum ersten
    Gebrauch in einer Datei statt im Arbeitsspeicher (rund 0,5 GB weniger, vermutet). Eines zurueckzuholen dauert 0,02 bis 0,2 ms (gemessen auf einem M5 Pro).
    Der Starter hebt die Datei auf (kopie.py, programme_aufheben), so wird sie nur einmal geschrieben. Ein aelteres Programm legte dafuer bei jedem Start
    Tausende kleiner Dateien an: Mit ihm bleibt es dabei, dass nur Macs unter 20 GB es tun."""
    return bool(gb and gb < 32 and exe and exe.is_file() and kennt(exe, PROGRAMME_DATEI))


def platz_dahinter(gb):
    """Leerer Speicher hinter Texturen mit 8 und 16 Bit je Punkt, in die Shader schreiben (metal/room.rs): Bis M4 kann die Karte dort hinter das Ende
    schreiben. '2' nimmt die Zwillinge der Schatten- und Tiefenbilder dazu und kostet mit ihnen rund 0,7 GB (gemessen), darum nur, wo es auch sonst keine
    Grenze gibt. '1' kostete auf einem M1 Max mit Series S 364 MB (gelesen in seinem Protokoll). Mit 16 oder 18 GB ist das viel, aber ohne den Platz traefe es
    dort Speicher, der zu etwas anderem gehoert. Weniger als 16 GB reichen fuer das Spiel ohnehin nicht: Dort bleibt es, wie es war."""
    return '2' if gb and gb > 32 else '1' if gb and gb >= 16 else '0'


OHNE_ANGABEN = 'a direct call of another program waits'        # damit sagt winmac.exe im Protokoll, dass es sich ohne solche Angaben selbst hilft (pipeline/metal.rs)


def rechenschritte(geholte, exe):
    """Wann ein Rechenschritt auf den davor wartet, wenn es keine eigenen Angaben zum Spiel gibt (mit eigenen: 0):
    '0'       nur wo das Spiel es verlangt, wie im Original v0.1.15. Dafuer muss unser Programm wissen, nach welchen Programmen das Spiel eine Schranke vergisst.
              Das steht in den Angaben, die Setup holt (notizen.py). Passen sie nicht zur Version des Spiels, lehnt winmac.exe sie ab. Dann muss es sich selbst
              helfen (OHNE_ANGABEN), sonst wuerde das Bild weiss
    'direct'  auch vor jedem direkten Schritt mit einem anderen Programm, wie im Original bis v0.1.13: ohne diese Angaben. 1 bis 2 ms je Bild langsamer
    '1'       immer. Das kostete am Meer ein Drittel der Bilder und bleibt nur fuer ein aelteres winmac.exe ("Go back to previous version"): Die neuen setzen selbst
              eine Schranke nach jedem Programm mit Sperren. Ohne sie hielten Haare das Bild bis zu 0,4 s lang an."""
    kann = kennt(exe, 'WINMAC_METAL_BARRIER_AFTER_LOCKS', OHNE_ANGABEN) if exe and exe.is_file() else {'WINMAC_METAL_BARRIER_AFTER_LOCKS'}
    if 'WINMAC_METAL_BARRIER_AFTER_LOCKS' not in kann:
        return '1'
    return '0' if OHNE_ANGABEN in kann and geholte and kennt(geholte, 'barrier_after') else 'direct'


def weiter(f):
    """WEITER, wenn Bruecke und Programm beide es kennen. Mit WINMAC_M4_WEITER=0 beim Aufruf des Starters beendet jeder Fehler das Spiel, wie bisher."""
    streng = os.environ.get('WINMAC_M4_WEITER') == '0'
    return WEITER if not streng and f.bruecke and f.exe and kennt(f.so, 'WINMAC_M4_WEITER') and kennt(f.exe, 'WINMAC_M4_ERHOLUNG') else {}


TABELLEN = ('WINMAC_SLOT_BULK', 'WINMAC_SLOT_LATE')
EINE_LISTE = 'one closing list at a time'      # das sagt winmac.exe im Protokoll, seit dabei kein Platz mehr verloren geht (descriptor/bulk.rs)


def tabellen_am_stueck(exe):
    """Darf dieses Programm die Tabellen der Shader am Stueck schreiben (TABELLEN)? Das vorige nimmt die Schalter auch, laesst dabei aber zwei Listen zugleich
    schliessen: Selten bleibt dann ein Platz der Tabelle, wie er war, und im Bild steht kurz etwas Falsches. Es schreibt sie weiter wie bisher."""
    return not exe or not exe.is_file() or bool(kennt(exe, EINE_LISTE))


def orte_eintragen(e, wahl, lage, lauf, bruecke):
    """Alles, was einen Ort auf diesem Mac nennt. Fehlt ein Ort, fehlt der Schalter."""
    orte, f = lage.orte, lage.orte.hybrid
    if f.wine:
        e['WINE'] = str(f.lader)
    if f.bruecke:
        e.update(WINEDLLPATH=str(f.bruecke), WINMAC_METAL_DLL=win(f.dll))
    if f.exe:
        e['WINMAC_BIN'] = str(f.exe)
    if not lage.einmal('tabellen', lambda: tabellen_am_stueck(f.exe)):
        for n in TABELLEN:
            e.pop(n, None)
    if orte.spiel:
        e['WINMAC_GAME_DIR'] = win(orte.spiel)
    if orte.msc:
        e['WINMAC_MSC_LIB'] = str(orte.msc)
    if orte.fsr4 and wahl['fsr4'] == 'on':
        e['WINMAC_FSR4_ROOT'] = str(orte.fsr4)
        wege = messlauf.namen(lage.fsr4_gemessen(), wahl['output'] != '1080p')
        if wege:
            e['WINMAC_FSR4_WAYS'] = wege
    gepackt = orte.gepackt()
    if gepackt:
        e['WINMAC_DXIL_PACK'] = win(gepackt)
    # Angaben zum Spiel, die nicht im Repo stehen (Adressen und Kennungen aus der eigenen Spielkopie): die eigenen, sonst die von Setup
    if orte.notizen:
        e['WINMAC_TITLE_PROFILE'] = win(orte.notizen)
    if not orte.titel_datei('titel.toml'):
        e['WINMAC_METAL_SERIAL_COMPUTE'] = rechenschritte(orte.geholte_notizen, f.exe)
    if schattenliste(lage):
        e['WINMAC_M4_SHADOW_LISTEN'] = str(schattenliste(lage))
    if orte.korrekturen and lage.einmal('korrekturen', f.nimmt_korrekturen):      # Spiel und Werkstatt bekommen beide genau diese Umgebung
        e['WINMAC_CODE_FIXES'] = win(orte.korrekturen)
    if lauf:
        w = lauf/'Spielkopie'
        e.update(HOME=str(w/'home'), TMPDIR=str(w/'tmp')+'/', WINEPREFIX=str(w/'prefix'), WINMAC_CACHE_DIR=win(w/'cache'),
                 WINMAC_METAL_CACHE=str(w/'cache'))
        if wahl['log'] == 'on' and wahl['log_level'] != 'low' and 'WINMAC_RC_PTS' in bruecke:
            e['WINMAC_RC_PTS'] = str(lauf/'frames.pts')


def zusaetze(orte):
    """Was diese Bruecke ueber die aus dem Repo hinaus kann: eigene Metal-Fassungen einzelner Programme (stehen nicht im
    Repo, es sind Shader) und eine eigene Datei mit Bildzeiten."""
    f = orte.hybrid
    return kennt(f.so, 'WINMAC_NATIVE_MSL', 'WINMAC_RC_PTS') if f.bruecke else set()


def ohne_eigene(lage):
    """Ein Satz dazu, warum die eigenen Metal-Fassungen in dieser Bruecke fehlen. Was tools/bauen.sh mit ihnen tun konnte, steht neben der
    Bruecke in own-parts.txt, dazu die Pruefsumme: Nach einem neuen Ordner vom ersten Mac hilft wieder das Einrichten."""
    hier, f = lage.orte.ordner/'nur-lokal/nativ/bridge.patch.gz', lage.orte.hybrid
    if not hier.is_file():
        return 'Without our hand-written shaders, they are not in this repo. That costs a little speed.'
    try:
        was, summe = (f.bruecke/'own-parts.txt').read_text().split('\n')[:2]
        passt_nicht = was == 'do not fit' and summe == hashlib.sha256(hier.read_bytes()).hexdigest()
    except (OSError, ValueError, TypeError):
        passt_nicht = False
    return ('This version runs without your hand-written programs, they were made for another version: choose the private folder of your first Mac '
            'again, then run Setup.' if passt_nicht else 'Your hand-written programs (nur-lokal/nativ) are not built in yet. Run Setup, it adds them.')


ALIAS = ('0', '1', '2', '3') # was WINMAC_M4_VIS_ALIAS kann (metal-bridge.sh, m4_vis_alias_now; docs/tuning.md)


def alias_datei(orte):
    """Bis 2026-12-28-3 stand darin, was jemand mit `starter.py alias` selbst gewaehlt hatte. Das blieb bei jedem Update und ging dem vor, was eine neue Fassung fuer
    diesen Mac vorsieht: Mit der 1 leerte wieder jede Schranke die Zwischenspeicher, und was 2026-12-28-3 gegen die Haenger auf M1 bis M4 tut, war aus. Heute liest sie niemand mehr."""
    return orte.ordner/'vis-alias'


def alias_von_frueher(orte):
    """Was beim naechsten Start wegkommt (lauf.py): der selbst gewaehlte Wert (alias_datei) und zwei Dateien. Fassungen bis 2026-12-26-6 legten sie auf einem M3 oder M4 an, sobald die Karte ausgesetzt hatte, und starteten dort mit WINMAC_M4_VIS_ALIAS=0, beim zweiten Mal
    mit noch vorsichtigeren Werten. Auf einem M4 Max fiel das Spiel mit der 0 in einer Minute von 25 auf 8 Bilder je Sekunde. Heute stellt nach einem Aussetzer niemand
    mehr etwas um. Blieben sie liegen, faenge eine fruehere Fassung, zu der jemand zurueckgeht, wieder damit an."""
    return [alias_datei(orte), *(orte.ordner/('vis-alias-dropout'+n) for n in ('', '-2'))]


def stufe_text(stufe, schalter):
    """Fuer Protokoll und Bericht: 'own' = der Wert war selbst gewaehlt, das ging bis 2026-12-28-3. Eine Zahl steht nur in Sitzungen von Fassungen bis 2026-12-26-6 (alias_von_frueher). '' = nichts davon"""
    return '' if stufe is None else '%s: WINMAC_M4_VIS_ALIAS=%s' % ('chosen by hand' if stufe == 'own' else 'step %d of 2' % stufe, schalter.get('WINMAC_M4_VIS_ALIAS', 'unknown'))


# Fuer jemanden, dessen Grafikkarte ab und zu stehen bleibt: Jeder Durchgang bekommt am Anfang und am Ende eine Zeitmarke, und nach einem Fehler steht im Protokoll, in
# welchem die Karte stand. Das kostet Zeit, darum geht es nie von selbst an. Die Statistik dieses Zeitnehmers alle 5 s bleibt aus
HANGLOG = {'WINMAC_M4_PASS_PROFILE': '1', 'WINMAC_M4_PROF_LOG': '0'}
HANGLOG_KOSTET = 'roughly 3 ms a frame (estimated)'     # geschaetzt: So viel kosteten feinere Marken auf einem M5 Pro, in frueheren Fassungen. Diese hier hat noch niemand gemessen
# Dazu schreibt die Bruecke zu jedem Auftrag, in dem die Karte steht, eine Datei in den Ordner aus diesem Schalter (tools/metal/bridge/hang-dump.h). Jeder Start hat seinen eigenen
HANGORDNER, HANG = 'WINMAC_M4_DUMP_DIR', 'hang'


def hanglog_datei(orte):
    """Gibt es sie, hat jemand `starter.py hanglog on` gesagt."""
    return orte.ordner/'hanglog'


def hang_ordner(lauf):
    """In der Spielkopie: Dort darf das Spiel schreiben (zaun.py), und mit ihr verschwindet er."""
    return lauf/'Spielkopie'/HANG


def hanglog(lage, lauf=None):
    """Was dafuer in die Umgebung kommt, {} = aus. Eine Bruecke, die WINMAC_M4_PROF_LOG nicht kennt, schriebe die Statistik mit: Dort bleibt es aus."""
    f = lage.orte.hybrid
    da = lage.einmal('hanglog', lambda: kennt(f.so, 'WINMAC_M4_PROF_LOG', HANGORDNER)) if f.bruecke and hanglog_datei(lage.orte).exists() else ()
    if 'WINMAC_M4_PROF_LOG' not in da:
        return {}
    return {**HANGLOG, **({HANGORDNER: str(hang_ordner(lauf))} if lauf and HANGORDNER in da else {})}


def hanglog_text(lage):
    """Die eine Zeile im Fenster unter "This Mac" und bei `check`. '' = aus, dann steht nirgends etwas davon."""
    if not hanglog_datei(lage.orte).exists():
        return ''
    if not hanglog(lage):
        return 'The hang log is on, but the version in use cannot write it yet. Run Setup once.'
    kosten = 'It costs nothing on top of the speed log' if speedlog(lage) else 'It costs '+HANGLOG_KOSTET
    return 'The hang log is on: if the graphics chip stops, the session log says where. %s. "./Start.command hanglog off" turns it off.' % kosten


def mit_hanglog(schalter):
    """Ob eine Sitzung damit lief, aus ihren Schaltern. Fuer Protokoll und Bericht. Mit `speedlog on` nicht: Das setzt dieselben Zeitmarken und sagt es selbst."""
    return all(schalter.get(n) == w for n, w in HANGLOG.items()) and not mit_speedlog(schalter)


# Fuer jemanden, dessen Mac langsamer ist, als er sein sollte: Aus denselben Zeitmarken wird eine Tafel, was auf der Karte wie lange dauert (zeittafel.py). Jedes 31. Bild misst die
# Bruecke Programm fuer Programm, dabei laeuft nichts nebeneinander. HANGLOG steckt ganz darin: Bleibt die Karte stehen, sagt das Protokoll auch hier, wo
SPEEDLOG = dict(HANGLOG, WINMAC_M4_PROF_TABLE='31')
SPEEDLOG_KOSTET = 'roughly 5 ms a frame (estimated)'     # geschaetzt: die 3 ms von oben, dazu ein 31. Teil der 44 ms, um die ein Bild auf einem M5 Pro laenger wird, wenn es Programm fuer Programm gemessen wird


def speedlog_datei(orte):
    """Gibt es sie, hat jemand `starter.py speedlog on` gesagt."""
    return orte.ordner/'speedlog'


def speedlog(lage):
    """Was dafuer in die Umgebung kommt, {} = aus. Eine Bruecke, die WINMAC_M4_PROF_TABLE nicht kennt, schreibt keine Zeiten: Dort bleibt es aus."""
    f = lage.orte.hybrid
    an = speedlog_datei(lage.orte).exists() and f.bruecke and lage.einmal('speedlog', lambda: kennt(f.so, 'WINMAC_M4_PROF_TABLE'))
    return dict(SPEEDLOG) if an else {}


def speedlog_text(lage):
    """Wie hanglog_text()."""
    if not speedlog_datei(lage.orte).exists():
        return ''
    if not speedlog(lage):
        return 'The speed log is on, but the version in use cannot write it yet. Run Setup once.'
    return ('The speed log is on: the log file of the benchmark, or of a session with "Session log" on, gets a table of what takes how long on the graphics chip. '
            'It costs %s, so the game is slower. "./Start.command speedlog off" turns it off.' % SPEEDLOG_KOSTET)


def mit_speedlog(schalter):
    return schalter.get('WINMAC_M4_PROF_TABLE', '0') != '0'


# Zweimal je Bild, bevor ein Programm auf der Karte ausrechnet, was nicht zu sehen ist: Der Prozessor gibt ab, was er bis dahin hat, und rechnet gleich weiter. Oder er wartet,
# bis die Karte damit fertig ist
ABGEBEN = GRUND['grund']['WINMAC_DRAIN_BEFORE']
WARTEN = ABGEBEN.partition(':')[0]
# Was die Grafikkarte je nach Chip bekommt, hier und an keiner zweiten Stelle. Einen Wert zu aendern genuegt: Die fertigen Shader bleiben mit jedem gueltig (shader-werkstatt/kern.py), und
# test_karte sagt, welche Zeile der Tabelle in docs/tuning.md (Abschnitt 5) dann noch fehlt. Ein Chip, den der Starter nicht kennt, bekommt grundschalter.json, und dort steht dasselbe wie
# rechts. None: Der Schalter fehlt. Warum die Werte so sind:
# VIS_ALIAS      Wo Speicher des Spiels zwei Adressen auf der Karte hat, muss eine Schranke verlangen, dass sie ihre Zwischenspeicher leert. Auf M1 bis M4 verlangt es nur noch die, an der es
#                noetig ist. Auf einem M4 Pro stand die Karte in allen 13 Faellen, die jemand eingrenzen konnte, an einem Programm, das Strahlen verfolgt, oder an einem der wenigen gleich
#                dahinter, und vor so einem steht oft genau so eine Schranke. Es bleibt auch nach einem Aussetzer dabei (alias_von_frueher)
# ALIAS_OWN      Damit ist es an kaum einer mehr noetig: Jedes Byte des Spiels hat nur noch eine Adresse. Auf dem M5 Pro ist das Bild so schnell wie vorher. Dass M1 bis M4 damit nicht mehr aussetzen,
#                ist noch nicht bewiesen, darum bleiben M5 und M6 vorerst, wie sie waren
# RT_ECKEN       Dreiecke mit unmoeglichen Ecken kommen nicht in die Raytracing-Strukturen. An so etwas koennte das Suchen eines Strahls haengen. Auf dem M5 Pro kam in zwei Minuten keins vor
# RT_NIE         Und eine Struktur, die nie gebaut wurde, wird ganz gebaut statt aufgefrischt: In ihrem Speicher liegt sonst, was vorher dort war. Beide kosten nichts, was man messen kann
# RAY_START      Strahlen sind nie die erste Arbeit eines Abschnitts und folgen nie gleich auf eine Schranke, die die Zwischenspeicher leert: Dort laeuft vorher ein winziges Programm von uns,
#                und dahinter wartet eine gewoehnliche Schranke. Diese zwei Stellen sind der Verdacht aus den Laeufen jenes M4 Pro, und welche davon es war, weiss noch niemand. Es kommt nur Warten dazu.
#                M1 und M2 verfolgen bei uns keine Strahlen
# DRAIN_BEFORE   Dort wartet der Prozessor. Auch das ist ein Verdacht: Im urspruenglichen Projekt war es in den laengsten Sitzungen ohne Aussetzer an, von denen jemand mit einem M3 oder M4
#                berichtete. Es laesst nichts weg und kostet auf einem M5 Pro rund 1 ms je Bild
# TBDR_OVERLAP   1: Die Ecken eines Durchgangs warten nur auf das Rechnen davor, erst seine Pixel auf den Durchgang davor. 0: Alles wartet auf alles, so auf M1 bis M4. In einer anderen
#                Schicht (einem Ableger von dxmt, Issues 353 und 384) stand die Karte mit halben Waits auf einem M3 in jedem von 11 Starts still und auf einem M2 Max nach rund einer
#                Minute, auf einem M5 nie. In einem Messlauf mit ganzen blieb der M2 Max frei davon. Fuer uns ist es ein Verdacht. Was es kostet, hat noch niemand gemessen
# SHADOW_OVERLAP Hinter manchen Durchgaengen wartet auch das Rechnen nur auf die Ecken. Ohne die 1 darueber tut es nichts
# HAIR_ATOMIC64  Haar, Blaetter und Zaeune behalten je Bildpunkt den naechsten Wert. Unsere Programme stellten sich dafuer je Bildpunkt vor einem Schloss an, und Apple sagt auf keinem Chip
#                vor dem M6 zu, dass so eine Schlange weiterkommt. Auf M4 Max gaben dort in 8 von 10 Protokollen Programme auf. Im urspruenglichen Projekt stand ein M3 Max damit 5 bis 20 s
#                still, ohne die Schloesser hoechstens 0,55 s. Ab M3 nimmt unser Programm den Befehl der Karte dafuer (hair_atomic.rs), das Ergebnis ist dasselbe
# HANDOFF_GATE   Keine Schlange der Karte wartet dort mehr auf eine andere: Die Bruecke haelt zurueck, was noch nicht darf. Vorher warteten ab und zu zwei aufeinander, und das Bild
#                stand rund vier Sekunden
KARTE = {
    #                                        M1, M2   M3, M4   M5, M6
    'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': ('1',     '1',     '1'),
    'WINMAC_M4_VIS_ALIAS':                  ('3',     '3',     '1'),
    'WINMAC_METAL_ALIAS_OWN':               ('1',     '1',     None),
    'WINMAC_M4_RT_ECKEN':                   ('1',     '1',     None),
    'WINMAC_M4_RT_NIE':                     ('1',     '1',     None),
    'WINMAC_M4_RAY_START':                  (None,    '5',     None),
    'WINMAC_DRAIN_BEFORE':                  (ABGEBEN, WARTEN,  ABGEBEN),
    'WINMAC_METAL4_TBDR_OVERLAP':           ('0',     '0',     '1'),
    'WINMAC_M4_SHADOW_OVERLAP':             ('2',     '2',     '2'),
    'WINMAC_HAIR_ATOMIC64':                 (None,    '1',     '1'),
    'WINMAC_M4_HANDOFF_GATE':               ('2',     '2',     '2')}


def karte(familie):
    """Die Spalte aus KARTE fuer diesen Chip, {} = der Starter kennt ihn nicht"""
    return {n: w[(familie >= 1009)+(familie >= 1010)] for n, w in KARTE.items()} if familie else {}


# Fuer jemanden, dessen Grafikkarte ab und zu aussetzt: `starter.py trial NAME` stellt ab dem naechsten Start genau das hier anders, bis `trial off`. Ob etwas davon hilft, weiss
# niemand: Auf unserem M5 Pro setzt die Karte dafuer zu selten aus. Warum gerade diese, steht in docs/tuning.md. Name: ({Schalter: Wert}, was dann anders ist, was es auf einem
# M5 Pro kostet; None = das hat noch niemand gemessen).
# Bis 'mesh-passes' bleibt die Arbeit der Karte in ihrer Reihenfolge, und kein Shader aendert sich. Die Karte wartet nur dann selbst, wenn der Prozessor es nicht tut, darum hat das
# zwei.
# 'counts' und 'clean': Im urspruenglichen Projekt setzte die Karte eines M4 Max in kurzen Laeufen nicht mehr aus, als der eine oder der andere ihrer ersten zwei Schalter so stand
# (Spieler haben es gemeldet). 'counts' hat inzwischen jeder Mac ohnehin (KARTE). Alle fuenf zusammen hat noch niemand gefahren.
# 'as-before' bis 'no-wake' nehmen zurueck, was mit 2026-12-27 fuer die Karte dazukam, alles zusammen oder ein Stueck: Seitdem setzt sie auf M4 Max viel oefter aus. Damit laesst sich
# auf so einem Mac finden, woran es liegt. SCHRITTE nennt der Shader-Werkstatt, was sie weglassen soll (shader-werkstatt/schritte_aus.py), das braucht einmal "Make native"
SCHRITTE = 'WINMAC_SHADER_STEPS_OFF'
# Womit die Karte in 2026-12-26-6 lief: alles, was seitdem fuer sie dazukam und einen Schalter hat, so wie es damals war ('as-before'). Kommt wieder etwas dazu, das von selbst an ist, gehoert
# es auch hierher, sonst sagt der Versuch nichts mehr. test_wie_am_26_dezember vergleicht die ganze Umgebung mit der von damals
DAVOR = {'WINMAC_M4_VIS_ALIAS': '2', 'WINMAC_DRAIN_BEFORE': ABGEBEN, 'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': '1', 'WINMAC_METAL4_TBDR_OVERLAP': '1', 'WINMAC_M4_SHADOW_OVERLAP': '2',
         SCHRITTE: 'fest,grenze,halb,licht,maske,netz,raute,spur', 'WINMAC_FSR4_WAYS': '',
         **dict.fromkeys(('WINMAC_METAL_ATOMIC_ROOM', 'WINMAC_HAIR_ATOMIC64', 'WINMAC_M4_HANDOFF_GATE', 'WINMAC_M4_WAKE', 'WINMAC_M4_ROW_WAIT', 'WINMAC_M4_COUNTS_CLEAR',
                          'WINMAC_M4_MARKS_AFTER_ERROR', 'WINMAC_SLOT_BULK', 'WINMAC_SLOT_LATE', 'WINMAC_CONSERVATIVE_RASTER', 'WINMAC_CLOUD_MOTION', 'WINMAC_WATER_FLOW',
                          'WINMAC_METALFX_FG_DISPLAYS', 'WINMAC_METALFX_FG_MARKS', 'WINMAC_METALFX_FG_PACING',
                          'WINMAC_M4_MESH_OWN_COUNT', 'WINMAC_METAL_WHOLE_PRIMITIVES', 'WINMAC_METAL_ATOMIC_LAYERS', 'WINMAC_M4_LODBIAS',
                          'WINMAC_METAL_ALIAS_OWN', 'WINMAC_M4_RT_ECKEN', 'WINMAC_M4_RT_NIE', 'WINMAC_M4_RAY_START'), '0')}
VERSUCHE = {
    'wait': ({'WINMAC_DRAIN_BEFORE': WARTEN}, 'twice a frame the processor waits until the graphics chip has done everything it was given so far', 'about 1 ms a frame'),
    'no-wait': ({'WINMAC_DRAIN_BEFORE': ABGEBEN}, 'the processor does not wait for the graphics chip twice a frame', 'nothing, it saves about 1 ms a frame'),
    # Mit WINMAC_M4_HANDOFF_GATE=2 haelt die Bruecke zurueck, was danach kommt, statt dass die Karte wartet. Die Kosten sind gerechnet: zwei Uebergaben mehr je Bild
    'wait-gpu': ({'WINMAC_DRAIN_BEFORE': ABGEBEN, 'WINMAC_M4_K_DRAIN_EVENT': '1'},
                 'twice a frame the graphics chip gets nothing new in its main queue until it has done what it had there, and the processor goes on', 'up to about 0.4 ms a frame'),
    'one-queue': ({'WINMAC_M4_RT_QUEUE2': '0'}, 'the ray tracing structures are built in the same queue as the rest of the frame, not in a second one', 'about 0.9 ms a frame'),
    'full-waits': ({'WINMAC_METAL4_TBDR_OVERLAP': '0'}, 'all of a pass waits for the ones ahead of it, not only its pixels', None),
    'part-waits': ({'WINMAC_METAL4_TBDR_OVERLAP': '1'}, 'many passes wait for the one ahead of them only with their pixels, as up to version 2026-12-28',
                   'nothing, an M5 does that anyway'),
    'mesh-passes': ({'WINMAC_M4_MESH_PASSES': '1'}, 'draws with mesh shaders and other draws get passes of their own', None),
    'counts': ({'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': '1'}, 'the pass is not parted before the graphics chip reads how many groups a program has',
               'nothing we could measure'),
    'clean': ({'WINMAC_M4_VIS_ALIAS': '0', 'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': '1', 'WINMAC_DRAIN_BEFORE': WARTEN, 'WINMAC_METAL_BUF_HEAP_MB': '256', 'WINMAC_M4_RT_ECKEN': '1'},
              'no barrier empties the caches of the graphics chip any more, and four other things are changed with that (docs/tuning.md)',
              'about 1 ms a frame, and parts of the picture may be out of date for a moment'),
    'as-before': (DAVOR, 'the graphics chip gets its work as in version 2026-12-26-6. HDR, Anti-lag and AMD Redstone are off with it',
                  'up to about 1 ms a frame, and 2 ms of processor time'),
    'alias': ({'WINMAC_M4_VIS_ALIAS': '2'}, 'more barriers empty the caches of the graphics chip, as before version 2026-12-27', 'nothing, an M5 does that anyway'),
    'one-address': ({'WINMAC_M4_VIS_ALIAS': '3', 'WINMAC_METAL_ALIAS_OWN': '1'}, 'every byte of the game has one address on the graphics chip, so hardly any barrier has to empty its caches',
                    'nothing we could measure'),
    'tables': ({'WINMAC_SLOT_BULK': '0', 'WINMAC_SLOT_LATE': '0'}, 'every draw writes the tables of the shaders itself, as before version 2026-12-27',
               'about 2 ms of processor time a frame'),
    'rules': ({SCHRITTE: 'grenze,licht,maske,raute'}, 'the shaders are made without four steps that came with version 2026-12-27', 'up to about 1 ms a frame'),
    'no-wake': ({'WINMAC_M4_WAKE': '0'}, 'nobody makes macOS look at the graphics chip again when nothing has come back from it for a while', 'nothing, but a stop may last longer'),
    'locks': ({'WINMAC_HAIR_ATOMIC64': '0'}, 'hair, leaves and fences are drawn with locks, as up to version 2026-12-28',
              'stops of up to half a second where many people are close, and it can stop the graphics chip'),
    'atomic64': ({'WINMAC_HAIR_ATOMIC64': '1'}, 'hair, leaves and fences are drawn with an instruction of the graphics chip instead of locks', None)}
# Zwei davon sind nur fuer manche Chips, und winmac.exe muss es dort koennen: Familien, fuer wen, und woran man es dem Programm ansieht (hair_atomic.rs sagt, wem es das nicht gibt)
NUR_FUER = {'mesh-passes': ((1007, 1008), 'M1 and M2', lambda exe: kennt(exe, 'WINMAC_M4_MESH_PASSES')),
            'atomic64': ((1008,), 'M2', lambda exe: not kennt(exe, 'the GPU family is below Apple9'))}
# Was Bruecke, Programm und Werkstatt von selbst tun, wenn einer der Schalter aus VERSUCHE nicht in der Umgebung steht
VON_SELBST = {SCHRITTE: '', 'WINMAC_M4_MESH_PASSES': '0', 'WINMAC_HAIR_ATOMIC64': '0', 'WINMAC_M4_ROW_WAIT': '1', 'WINMAC_M4_COUNTS_CLEAR': '1', 'WINMAC_M4_MARKS_AFTER_ERROR': '10',
              'WINMAC_METALFX_FG_DISPLAYS': '1', 'WINMAC_METALFX_FG_MARKS': '1', 'WINMAC_METALFX_FG_PACING': '1',
              'WINMAC_M4_MESH_OWN_COUNT': '1', 'WINMAC_METAL_WHOLE_PRIMITIVES': '1', 'WINMAC_METAL_ATOMIC_LAYERS': '1', 'WINMAC_M4_LODBIAS': '0',
              'WINMAC_METAL_ALIAS_OWN': '0', 'WINMAC_M4_RT_NIE': '0', 'WINMAC_M4_RAY_START': '0'}


def versuch_datei(orte):
    """Gibt es sie, steht darin, was jemand mit `starter.py trial` gewaehlt hat."""
    return orte.ordner/'trial'


def versuch_gewaehlt(orte):
    """Ein Name aus VERSUCHE. '' = keiner, wie so gut wie ueberall."""
    try:
        name = versuch_datei(orte).read_text(encoding='utf-8').strip()
    except (OSError, ValueError):
        return ''
    return name if name in VERSUCHE else ''


def versuch_geht_nicht(name, lage):
    """Warum dieser Name hier nichts aendern kann, '' = er kann"""
    familien, wer, kann = NUR_FUER.get(name, ((familie(lage),), '', None))
    if familie(lage) not in familien:
        return ', it is only for '+wer
    exe = lage.orte.hybrid.exe
    return ', the version in use cannot do it on this Mac' if kann and exe and exe.is_file() and not lage.einmal(name, lambda: bool(kann(exe))) else ''


def versuch_schalter(name, lage):
    """Was dieser Name auf diesem Mac umstellt. Bei den Schranken war frueher nur auf M3 und M4 je etwas anderes als 1, und ab 24 GB war der Platz hinter kleinen Texturen auch am
    26. Dezember da"""
    if versuch_geht_nicht(name, lage):
        return {}
    war = {('WINMAC_M4_VIS_ALIAS', '2'): '1'} if familie(lage) != 1009 else {}
    war_so = [('WINMAC_METAL_ATOMIC_ROOM', '0')]*((lage.geraet.get('ram_gib') or 0) >= 24)
    return {n: war.get((n, w), w) for n, w in VERSUCHE.get(name, ({},))[0].items() if (n, w) not in war_so}


def versuch_wahl(wahl, orte):
    """Die Wahl, mit der wirklich gespielt wird. HDR war am 26. Dezember ab Werk aus, Anti-lag und Redstone gab es nicht, und alle drei geben der Karte andere Arbeit"""
    if versuch_gewaehlt(orte) != 'as-before':
        return wahl
    return dict(wahl, hdr='off', anti_lag='off', frame_generation='off' if wahl['frame_generation'] == 'redstone' else wahl['frame_generation'])


NOCH_NICHT = ', but the shaders are not made for it yet'


def versuch_shader(name, orte):
    """Sind die vorbereiteten Shader die, die dieser Versuch will? '' = keiner. Die Werkstatt schreibt dazu, welche Schritte sie wegliess"""
    try:
        da = json.loads((orte.hybrid.warmcache/'WERKSTATT.json').read_text(encoding='utf-8')).get('ohne_schritte') or ()
    except (OSError, ValueError, TypeError, AttributeError):
        da = ()
    return ','.join(da) == VERSUCHE.get(name, ({},))[0].get(SCHRITTE, '')


def versuch_namen(schalter, dazwischen=', '):
    """Die Schalter eines Versuchs mit ihren Werten. Ab neun nur, wie viele es sind: In einer Meldung bei GitHub draengten sie sonst hinaus, was dahinter steht (bericht.py, LINK_MAX), und in
    summary.json steht jeder"""
    return dazwischen.join('%s=%s' % x for x in schalter.items()) if len(schalter) < 9 else '%d switches, see docs/tuning.md' % len(schalter)


def versuch_text(name, schalter):
    """Womit eine Sitzung lief, fuer Protokoll und Bericht: `versuch` aus ihren Angaben und ihre Schalter. Was dort fehlt, hat der Versuch auf diesem Mac nicht umgestellt."""
    return '%s: %s' % (name, versuch_namen({n: schalter[n] for n in VERSUCHE.get(name.replace(NOCH_NICHT, ''), ((),))[0] if n in schalter}) or 'unknown') if name else ''


def versuch_satz(lage, angaben):
    """Der eine Satz dazu im Fenster, bei `check` und bei `trial`. '' = nichts gewaehlt, dann steht nirgends etwas davon."""
    name = versuch_gewaehlt(lage.orte)
    if not name:
        return ''
    schalter, was, _ = VERSUCHE[name]
    if not angaben['versuch']:
        was = 'it changes nothing'+(versuch_geht_nicht(name, lage) or (' while ray tracing is off' if schalter.keys() <= GRUND['strahlen'].keys() else ', this Mac does that anyway'))
    elif angaben['versuch'].endswith(NOCH_NICHT):
        was += '. Click "Make native" once for that: until then the game uses the shaders you have'
    return 'You are trying "%s" against dropouts of the graphics chip: %s. "./Start.command trial off" goes back to what this Mac gets.' % (name, was)


def knopfsymbole(wahl, lage):
    """Welche Knoepfe die Hinweise des Spiels zeigen. Automatic: die, mit denen jemand jetzt spielt. Das Programm fragt danach nicht, es zeichnet einmal, wenn das Spiel sie laedt"""
    if wahl['button_symbols'] != 'auto':
        return wahl['button_symbols']
    return 'keyboard' if wahl['controller'] == 'keyboard' else 'playstation' if lage.playstation_pad else 'xbox'


def bauen(wahl, lage, lauf=None):
    """(Umgebung, Angaben) fuer eine vollstaendige Wahl. Mit `lauf` (Ordner dieses Starts) ist sie startfertig."""
    wahl = versuch_wahl(o.fertig(wahl), lage.orte)
    konsole = 'series-s' if wahl['console'] == 's' else 'series-x'
    ich = pwd.getpwuid(os.getuid()).pw_name
    # LC_ALL=C: Wine meldet dem Spiel Englisch, egal in welcher Sprache der Mac ist, und die Bruecke liest und schreibt Zahlen mit Punkt. Das gilt, solange der
    # Spielstand keine Einstellungen hat. Hat er welche, nimmt das Spiel die Sprache von dort, auch aus einem uebernommenen (beides am 28.12.2026 im Spiel gesehen)
    e = dict(GRUND['system'], USER=ich, LOGNAME=ich)
    e.update(GRUND['grund'])
    e.update(GRUND['umbauten'])
    e.update(GRUND['ton'])                # der Tontreiber in dem Wine, das Setup baut (patches-arm64/80-sound.patch). Das aus CrossOver uebergeht sie
    e.update(bild(wahl))
    e.update(WINMAC_FSR4='412' if wahl['fsr4'] == 'on' else '0', WINMAC_FIDELITYFX_METALFX='temporal')
    if wahl['sharpness'] != 'game':
        e['WINMAC_METALFX_SHARPNESS'] = '%.2f' % (wahl['sharpness']/100)
    e.update(WINMAC_DRAW_SCALE='%g' % wahl['draw_distance'], WINMAC_CROWD_DENSITY='%g' % wahl['pedestrians'],
             WINMAC_TRAFFIC_DENSITY='%g' % wahl['traffic'])
    ersatz = []
    if wahl['raytracing'] == 'on':
        e.update(GRUND['strahlen'])
        e.update(MIT_STRAHLEN)
        ersatz = lage.einmal('ersatzliste', lage.orte.ersatzprogramme)
        if ersatz:
            e.update(WINMAC_SHADER_REPLACE=','.join(ersatz), WINMAC_SHADER_REPLACE_DIR=win(lage.orte.ersatz))
    else:
        e.update(OHNE_STRAHLEN)
    speicher(e, lage.geraet.get('ram_gib'))
    if lage.einmal('programme', lambda: programme_auf_platte(lage.geraet.get('ram_gib'), lage.orte.hybrid.exe)):
        e['WINMAC_SPILL_SHADERS'] = '1'
    bruecke = lage.einmal('zusatz', lambda: zusaetze(lage.orte))
    if wahl['version'] == 'hybrid' and not lage.orte.hybrid.ohne_anti_lag():      # auch "aus" steht da, wie bei der Ichperspektive
        e.update(WINMAC_ANTI_LAG=str(int(wahl['anti_lag'] == 'on')), WINMAC_ANTI_LAG_EXPLICIT='1')
    if wahl['input_guide'] == 'on' and wahl['version'] == 'hybrid':
        e['WINMAC_INPUT_GUIDE'] = '1'
    if wahl['version'] == 'hybrid' and lage.knopfsymbole and knopfsymbole(wahl, lage) != 'xbox':      # ohne den Schalter bleibt, was das Spiel zeigt
        e['WINMAC_PROMPTS'] = knopfsymbole(wahl, lage)
    if wahl['version'] == 'hybrid' and lage.ichperspektive:        # auch "aus" steht da: Sonst gaelte, was jemand einmal mit F10 gewaehlt hat
        e.update(WINMAC_FIRST_PERSON=str(int(wahl['first_person'] == 'on')), WINMAC_FIRST_PERSON_EXPLICIT='1')
    e.update(CONTROLLER[wahl['controller']], WINMAC_HOST_KEYS='1', WINMAC_MOUSE_PAD='1')     # neben dem Controller (WINMAC_ONE_PAD)
    if wahl['mouse'] == 'off' and wahl['controller'] != 'keyboard':
        e['WINMAC_MOUSE_PAD'] = lage.einmal('ohne_maus', lage.orte.hybrid.ohne_maus)
    if wahl['display'] != 'window':
        e['WINMAC_FULLSCREEN'] = '1'
    e['MTL_HUD_ENABLED'], e['WINMAC_METAL_FPS_OVERLAY'] = ANZEIGE[wahl['hud']]
    stufe = wahl['log_level'] if wahl['log'] == 'on' else 'off'
    e.update(STUFEN[stufe])
    e['WINMAC_LOG'] = LOG+(LOG_DAZU if stufe in ('medium', 'high') else '')
    if wahl['frame_rate'] != '30':          # 30 verlangt das Spiel selbst, dafuer gibt es keinen Schalter
        e['WINMAC_FRAME_HZ'] = wahl['frame_rate']
        e['WINMAC_LOG'] += LOG_TAKT
    if wahl['frame_rate_shown'] != 'max':   # auch ohne Zwischenbilder: F10 kann sie im Spiel einschalten
        e['WINMAC_FRAME_HZ_SHOWN'] = wahl['frame_rate_shown']
        e['WINMAC_LOG'] += LOG_TAKT*(wahl['frame_rate'] == '30')
    if wahl['hdr'] == 'on':                 # ohne das steht kein Schalter da: Die Umgebung bleibt, wie sie war. Auf einem Schirm ohne HDR laesst es die Bruecke weg
        e.update(WINMAC_HDR='1', WINMAC_HDR_FG='1', WINMAC_HDR_LOOK='1')        # auch mit Zwischenbildern, und dunkle Toene wie im gewohnten Bild
        if not umstieg.hdr_gesehen(lage.orte).exists():
            e['WINMAC_HDR_HINT'] = '1'      # ein Mal sagt das Spiel selbst, wo man es einstellt
    e['WINMAC_SHADER_HINWEIS'] = '1'        # kleine Mitteilung, solange Shader gebaut werden, statt eines ganzen Bildschirms
    if familie(lage):
        e['WINMAC_METAL_GPU_FAMILY'] = str(familie(lage))
        if familie(lage) >= 1010:
            # Um wie viel schaerfer das Spiel seine Texturen haben will: Bis zum M4 rechnen das die Shader dazu. Fuer neuere Chips werden sie ohne das umgewandelt, dort bekommt es
            # der Sampler selbst gesagt. Welche Bildstufen damit gelesen werden, prueft tools/macos/tests/sampler-bias.sh
            e['WINMAC_M4_LODBIAS'] = '1'
        if familie(lage) < 1010:            # Apple 7 bis 9 behalten die Grenzpruefung in den Shadern. Auf M3 und M4 darf man sie herausnehmen
            e['WINMAC_METAL_BOUNDS'] = '0' if wahl['m5_shaders'] == 'on' else '1'
            e.setdefault('WINMAC_METAL_ATOMIC_ROOM', platz_dahinter(lage.geraet.get('ram_gib')))
    e = {n: w for n, w in {**e, **karte(familie(lage))}.items() if w is not None}
    orte_eintragen(e, wahl, lage, lauf, bruecke)
    e.update(zwischenbilder(wahl, lage))
    versuch = versuch_gewaehlt(lage.orte)       # nach allem, was ein Schalter sonst noch bekommt. Ohne Raytracing gibt es die zweite Schlange und seine Ecken nicht, und manches hat ein Mac ohnehin
    ist = {**VON_SELBST, **({'WINMAC_M4_RT_ECKEN': '0'} if 'WINMAC_METAL_RT' in e else {}), **e}
    anders = {n: w for n, w in versuch_schalter(versuch, lage).items() if ist.get(n, w) != w}
    e.update(anders)
    e.update(SCHUTZ)
    e.update(lage.einmal('weiter', lambda: weiter(lage.orte.hybrid)))
    e.update(hanglog(lage, lauf))
    e.update(speedlog(lage))
    pruefen(e, konsole, wahl['frame_generation'])
    return e, dict(konsole=konsole, fassung=wahl['version'], innen=gerechnet(e, konsole), ausgabe=o.AUSGABE[wahl['output']], ersatz=len(ersatz),
                   eigene_shader='WINMAC_NATIVE_MSL' in bruecke, paket='WINMAC_DXIL_PACK' in e, titel='WINMAC_TITLE_PROFILE' in e,
                   korrekturen='WINMAC_CODE_FIXES' in e, jeder_controller='WINMAC_NATIVE_PADS' in e, versuch=versuch+('' if versuch_shader(versuch, lage.orte) else NOCH_NICHT) if anders else '', hanglog=mit_hanglog(e), speedlog=mit_speedlog(e),
                   fsr4_gemessen=messlauf.satz(lage.fsr4_gemessen()) if wahl['fsr4'] == 'on' else '')


def pruefen(e, konsole, gewollt='off'):
    """Letzte Pruefung vor dem Start, unabhaengig davon, wie die Umgebung entstanden ist. `gewollt`: welche Zwischenbilder gewaehlt sind"""
    def muss(ok, was):
        if not ok:
            raise ValueError(was)
    muss(all(isinstance(k, str) and isinstance(v, str) and '\0' not in v for k, v in e.items()), 'The environment is not valid.')
    muss(all(e.get(k) == v for k, v in SCHUTZ.items()), 'The hang protection is not on.')
    muss(e.get('WINMAC_METALFX_FG') == str(int(gewollt == 'on')) and e.get('WINMAC_METALFX_FG_EXPLICIT') == '1' and
         e.get('WINMAC_REDSTONE_FG', '0') == str(int(gewollt == 'redstone')), 'Generated frames are not switched the way you chose.')
    b, h = gerechnet(e, konsole)
    gewaehlt = e.get('WINMAC_RENDER_AT') in o.KLEINE and (b, h) == o.INNEN[e['WINMAC_RENDER_AT']]
    muss(gewaehlt or b >= o.KLEINSTES_BILD[0] and h >= o.KLEINSTES_BILD[1], 'The game would render below 1280 × 720 (%d × %d).' % (b, h))
    innen, takt = e.get('WINMAC_RENDER_AT'), e.get('WINMAC_FRAME_HZ')
    muss(innen is None or o.INNEN.get(innen) == (b, h), 'The game cannot render at %s for this output.' % innen)
    muss(takt in (None, '40', '60', 'max'), 'There is no such frame rate: %s.' % takt)
    muss(e.get('WINMAC_FRAME_HZ_SHOWN', 'max') in [w.id for w in o.NACH_ID['frame_rate_shown'].werte], 'There is no such limit with frame generation.')
    muss('WINMAC_HDR' not in e or gewollt == 'off' or e.get('WINMAC_HDR_FG') == '1', 'Generated frames do not go with HDR.')
    aus = tuple(map(int, e['WINMAC_OUTPUT'].split('x')))
    muss(gewollt != 'redstone' or e.get('WINMAC_FSR4') == '412' and aus in o.AUSGABE.values() and o.paar(aus, (b, h)) and
         e.get('WINMAC_REDSTONE_ROOT', '').startswith('/'), 'AMD Redstone only goes with FSR 4, and at 1080p, 1440p or 4K.')
    fremd = sorted(k for k in e if k.startswith(('WINMAC_OFFSCREEN', 'WINMAC_CODEX_', 'WINMAC_LOCAL_REPLAY', 'DYLD_', 'MTL_CAPTURE',
                                                 'METAL_CAPTURE')) or k in ('WINMAC_KEYS', 'WINMAC_PAD_SCRIPT', 'WINMAC_M4_PROF_TARGETS'))
    muss(not fremd, 'A capture or replay mode is switched on: '+', '.join(fremd))


def befehl(wahl, orte, konsole):
    """Der Aufruf selbst. Davor setzt lauf.py nur noch den Zaun von macOS (sandbox-exec)."""
    f = orte.hybrid
    return [str(f.programm(wahl['display'] == 'gamemode')), str(f.exe), 'run', '--execute', win(orte.spiel_exe), '--console', konsole]


def unterschiede(lage, angaben):
    """Was hier trotz gleicher Einstellung anders ist als in unseren Testfahrten."""
    saetze = [lage.ungeprueft()] if lage.ungeprueft() else []
    saetze += [satz for satz in [versuch_satz(lage, angaben)] if satz]
    x = angaben['konsole'] == 'series-x'
    if lage.orte.da and not angaben['titel']:
        saetze.append('Without title notes (numbers from the game, not part of this project) '+(
            'the game uses its own upscaler with Series X, two faults of the game stay, and some speedups are off.' if x else
            'two faults of the game stay, and some speedups are off.')+' Setup can get the most important ones.')
    elif lage.orte.da and lage.orte.geholte_notizen:
        saetze.append('The title notes from Setup are only a part of the ones in our test drives: some speedups are off.')
    if lage.orte.da and not angaben['korrekturen']:
        saetze.append(('This version does not know the fixes for water and fog' if lage.orte.korrekturen else 'Without the fixes for water and fog, which are not part of this project')
                      +': coloured specks can show at the edges of water.'+('' if lage.orte.korrekturen else ' Setup can get them.'))
    if lage.orte.da and not angaben['eigene_shader']:
        saetze.append(ohne_eigene(lage))
    if lage.orte.da and not angaben['paket']:
        saetze.append('The packed shader file is missing, so the game keeps a few hundred megabytes more in memory. "Make native" makes it.')
    if lage.orte.da and angaben['jeder_controller'] and lage.einmal('nur_dualsense', lage.orte.hybrid.nur_dualsense):
        saetze.append('With the choice "Controller" the version in use takes a DualSense only. For another one choose "Controller (backup)", or run Setup once.')
    return saetze
