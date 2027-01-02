# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Aus der Wahl wird die Umgebung und der Befehl, mit dem das Spiel startet. Nichts wird vom Terminal oder von der App
uebernommen: Wine-, Metal- und Mitschnitt-Schalter von aussen koennten sonst unbemerkt mitlaufen. Nur WINMAC_M4_WEITER=0 gilt
auch von aussen, denn damit wird der Schutz strenger, und was jemand mit --set beim Namen nennt (gesetzt.py).
Die Grundwerte in grundschalter.json sind die der Fahrten vom 24.12.2026 (Profil "Standard")."""
import hashlib
import json
import os
import pwd
import re
from pathlib import Path

from . import controller, messlauf, optionen as o, tasten, umstieg
from .orte import kennt

AENDERUNGEN = Path(__file__).resolve().parents[2]/'update/changes.json'
GRUND = json.loads((Path(__file__).resolve().parent/'grundschalter.json').read_text(encoding='utf-8'))
# Gegen Haenger der Grafikkarte. Immer an, in keiner Oberflaeche abwaehlbar, vor jedem Start noch einmal geprueft.
SCHUTZ = {'WINMAC_M4_RESID_WARTEN': '5', 'WINMAC_M4_FLUG': '1', 'WINMAC_M4_NOTBREMSE': '6'}
# Arbeitet die Karte nach einem Fehler weiter, geht auch das Spiel weiter: Die Bruecke urteilt (WEITER, bis zu so viele in einer Minute), und winmac.exe
# raeumt hinter dem verlorenen Auftrag auf (ERHOLUNG, metal/recovery.rs). Das eine ohne das andere gibt es hier nicht.
# Folgen zwei Fehler dicht aufeinander, fuehrt macOS manchmal gar nichts mehr aus der Hauptschlange aus. So endeten Sitzungen auf M1 Max, M4 Pro, M4 Max und M6. Dann nimmt die Bruecke eine neue
# (NEW_QUEUE, hoechstens so oft je Sitzung). Ebenso fuer die zweite Schlange, die die Strahlenstrukturen baut: Auf einem M4 begann sie nach einem Fehler nichts mehr (ray-queue.h).
# Hinter einem echten Fehler hat das noch niemand gesehen, nur mit gespielten. 10 Fehler in einer Minute statt 5: Ein M4 Pro hatte 11 in 3,3 Minuten,
# spielte dazwischen weiter und wurde nur wegen der 5 beendet
WEITER = {'WINMAC_M4_WEITER': '10', 'WINMAC_M4_NEW_QUEUE': '20', 'WINMAC_M4_ERHOLUNG': '1'}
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
          'WINMAC_AUDIO_WATCH': '1', 'WINMAC_PIPELINE_WAITS': '40',       # das letzte: welches Bild wie lange auf einen Shader wartete
          'WINMAC_SOUND_PICTURE': '1', 'WINMAC_TON_ZAEHLER': '5'}         # laufen Ton und Bild nach einer Pause auseinander? Und so oft (s) sagt der Tontreiber, was er bekam und abgab
# WINMAC_METAL_GPU_TIMES und WINMAC_M4_PASS_PROFILE gehoeren in keine Stufe: das eine umgeht Metal 4, das andere stoert die Messung (nur mit `hanglog on` und `speedlog on`).
# FRAME_LEVELS schaltet ein vom Bildwechsel entkoppeltes Zeigen still ab (metal-bridge.sh), darum nur in High.
STUFEN = {'off': dict(STILL, WINMAC_M4_SLOW_PASSES='0'), 'low': dict(STILL, WINMAC_METAL_MEMLOG='1'), 'medium': MITTEL, 'high': dict(MITTEL, WINMAC_METAL_FRAME_LEVELS='1')}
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
    Groesse selbst (WINMAC_RENDER_AT). "quality" steht dabei, damit es nicht unter zwei Drittel faellt, falls das Programm sie doch nicht nimmt.
    Fuer das Spiel ist die Ausgabe die, auf die der Skalierer rechnet. Das Bildformat steht nur da, wenn es ein anderes als 16:9 ist: Sonst bleibt die Umgebung, wie sie war."""
    e, neu = dict(WINMAC_OUTPUT='%dx%d' % o.ausgabe(wahl, o.skaliert_auf(wahl))), o.neue_groesse(wahl)
    if not o.normal(wahl):
        e['WINMAC_PICTURE_ASPECT'] = wahl['aspect']
    if wahl['console'] == 's':
        # Series S skaliert selbst: "quality" laesst die Groesse des Spiels (zwei Drittel), "balanced" waere kleiner als 1280x720
        e.update(WINMAC_SERIES_X_TEMPORAL='0', WINMAC_TEST_SERIES_X_1440='0', WINMAC_UPSCALER_MODE='quality',
                 WINMAC_HUD_1080P='0', WINMAC_PRESENT_PLANE='0', WINMAC_PRESENT_COMPOSITE='1')
    else:
        e.update(WINMAC_SERIES_X_TEMPORAL='1', WINMAC_TEST_SERIES_X_1440=str(int(wahl['inner'] == '1472x828' and not neu)),
                 WINMAC_UPSCALER_MODE='quality' if wahl['inner'] == 'game' or neu else 'balanced', WINMAC_HUD_1080P='1')
    if neu:
        e['WINMAC_RENDER_AT'] = '%dx%d' % o.groesse(wahl)[1]
    return e


def zwischenbilder(wahl, lage):
    """Die Schalter von MetalFX stehen immer da, dazu, dass sie so gewollt sind (_EXPLICIT): Dann gilt die Wahl im Fenster vor einer alten Zeile in settings.ini (settings.rs,
    launch_pick; nach dem zweiten fragt nur noch ein winmac.exe von frueher). F10 im Spiel geht trotzdem, und danach steht die Wahl von dort im Fenster (f10.py). Dafuer nennt der Starter auch den Ordner von
    Redstone immer, wenn es ihn gibt. Zu waehlen ist nur das Verfahren. Was es sauberer macht, ist in der Bruecke immer an."""
    art = wahl['frame_generation']
    e = dict(WINMAC_METALFX_FG=str(int(art == 'on')), WINMAC_METALFX_FG_CLEAN='1')
    e.update({k+'_EXPLICIT': '1' for k in e})
    if lage.redstone:
        e.update(WINMAC_REDSTONE_FG=str(int(art == 'redstone')), WINMAC_REDSTONE_ROOT=str(lage.redstone))
        if (art, wahl['redstone_neural']) == ('redstone', 'on') and lage.bietet('redstone_neural', wahl):        # sonst steht der Schalter nirgends: Dann geht in der Bruecke alles seinen gewohnten Weg
            e['WINMAC_REDSTONE_NEURAL'] = '1'
        # Das Fenster wird erst gefragt, wenn es etwas zu zeigen gibt: So kommen die Bilder in gleichmaessigeren Abstaenden, auch bei 2×. Es kostet eine Kopie je Bild, und ein echtes ist ein paar ms spaeter
        # zu sehen. "trial old-pacing" nimmt es zurueck und damit auch 3× und 4×: Mehr als zwei auf einmal passen sonst nicht ins Fenster
        if art == 'redstone' and not lage.einmal('ohne_spaet', lage.orte.hybrid.ohne_spaet):
            e['WINMAC_FG_LATE'] = '1'
            if o.vielfaches(wahl) > 2 and lage.bietet('frame_multiplier', wahl) and 'WINMAC_FG_LATE' not in versuch_schalter(versuch_gewaehlt(lage.orte), lage):
                e['WINMAC_FG_PICTURES'] = wahl['frame_multiplier']
    return e


def mehrfach(schalter):
    """Welches Vielfache AMD Redstone in einer Sitzung hatte, aus ihren Schaltern: Ein Versuch oder --set kann es anders gestellt haben als die Wahl. '2' = wie immer. Mehr macht die Bruecke
    nur, wenn auch der erste an ist (metal-bridge.sh, fg_most)"""
    mal = schalter.get('WINMAC_FG_PICTURES')
    return mal if mal in ('3', '4') and schalter.get('WINMAC_FG_LATE') in ('1', '2') else '2'


def gerechnet(e, konsole):
    """Innere Groesse, nachgerechnet wie render_mode() in apps/winmac/src/hooks.rs, aus der fertigen Umgebung."""
    b, h = map(int, e['WINMAC_OUTPUT'].split('x'))
    f = o.format_von(dict(aspect=e.get('WINMAC_PICTURE_ASPECT')))
    art = e.get('WINMAC_UPSCALER_MODE', '').strip()
    unser = e.get('WINMAC_FIDELITYFX_METALFX') == 'temporal'
    x = unser and konsole == 'series-x' and e.get('WINMAC_SERIES_X_TEMPORAL') == '1'
    if x or unser and konsole == 'series-s':
        innen = next((p for p in f.innen.values() if '%dx%d' % p == e.get('WINMAC_RENDER_AT')), None)
        if innen and (b, h) in [p for _, p in f.ausgabe.values()] and o.paar((b, h), innen):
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
    Fahrten. Sonst die Regel des Originals: 45 % bis 32 GB, darueber keine Grenze (play-main-mac.sh).
    Und ab 48 GB, wie viele Texturen es behaelt, die gerade niemand zeigt (mips.rs): 1,5 statt 1 GB. Auf einem M3 Max mit 64 GB kamen in 25 Minuten 138.000 weggeworfene wieder,
    und 56.000 davon haette dieser Platz noch gehabt (gezaehlt in seinem Protokoll). Wird es auf der Karte eng, gibt winmac.exe ihn her, wie bisher."""
    if not gb or gb == 24:
        return
    if gb > 32:
        e.pop('WINMAC_METAL_BUDGET_GB', None)
        if gb >= 48:
            e['WINMAC_KEPT_MIPS_AUTO_MB'] = '1536'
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
    Grenze gibt. '1' kostete auf einem M1 Max mit Series S 364 MB (gelesen in seinem Protokoll). Mit 16 oder 18 GB ist das viel. Dort bekommen den Platz nur
    Texturen mit ganzen Zahlen, denn nur die koennen gemeint sein: 81 statt 428 MB (gezaehlt auf einem M5 Pro, zwei Minuten Stadt). Beschreibt das Spiel doch
    einmal eine andere so, bekommen ihn von da an alle. Weniger als 16 GB reichen fuer das Spiel ohnehin nicht: Dort bleibt es, wie es war. Ein aelteres
    winmac.exe kennt 'whole' nicht und nimmt es wie '1'."""
    return '2' if gb and gb > 32 else '1' if gb and gb >= 24 else 'whole' if gb and gb >= 16 else '0'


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
        wege = messlauf.namen(lage.fsr4_gemessen(), o.ueber_1080p(wahl))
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
        if not tasten.gesperrt(lage, wahl):         # auch wenn niemand etwas umgestellt hat: Dann gilt, was jemand waehrend des Spiels umstellt, gleich
            e[tasten.SCHALTER] = win(lauf/tasten.FUERS_SPIEL)
        if wahl['controller'] != 'keyboard' and not controller.gesperrt(lage, wahl):        # auch wenn niemand etwas umgestellt hat: Dann gilt, was jemand waehrend des Spiels umstellt, gleich
            e[controller.SCHALTER] = win(lauf/controller.FUERS_SPIEL)
        if orte.fotos:          # das Spiel hat hier einen eigenen Benutzerordner und faende den richtigen nicht
            e['WINMAC_PHOTOS'] = str(orte.fotos)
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
        return 'Without my hand-written shaders, they are not in this repo. That costs a little speed.'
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
HANGLOG_KOSTET = 'about 1 ms a frame while you drive (measured)'     # 1,1 bis 1,3 ms (Fehler 0,5): M5 Pro mit den Einstellungen eines M4, zwei Minuten Fahrt, Marken alle zwei Sekunden an und aus. Im Stand ist nichts davon zu sehen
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
SPEEDLOG_KOSTET = 'roughly 3 ms a frame (calculated)'     # gerechnet: die 1,3 ms von oben, dazu ein 31. Teil der 44 ms, um die ein Bild auf einem M5 Pro laenger wird, wenn es Programm fuer Programm gemessen wird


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
# Was die Grafikkarte je nach Chip bekommt, hier und an keiner zweiten Stelle (nur ein M1 oder M2 mit wenig Speicher weicht ab, KNAPP). Einen Wert zu aendern genuegt: Die fertigen Shader bleiben mit jedem gueltig (shader-werkstatt/kern.py), und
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
#                und dahinter wartet eine gewoehnliche Schranke. So war es mit 5, und auf einem anderen M4 Pro stand die Karte damit in 116 Minuten noch 99-mal still. Bei 16 davon laesst sich
#                sagen, wo. Sie kosteten 18 Auftraege, und alle 18 haben eines gemeinsam: Der Abschnitt fing mit etwas anderem an und verfolgte erst spaeter Strahlen. In keinem, der mit Strahlen
#                anfaengt, blieb sie stehen, obwohl rund jedes vierte Programm mit Strahlen in so einem laeuft. Das ist ein Hinweis, kein Beweis: 15 der 18 lagen im selben Abschnitt, dem fuer den
#                Schatten auf Haaren. 6 trennt solche Abschnitte vor den ersten Strahlen. Es kommt nur Warten dazu, und ob es reicht, kann erst ein M3 oder M4 zeigen. M1 und M2 verfolgen bei uns keine Strahlen.
#                7 trennt nur die Abschnitte fuer Haar und Spiegelungen. Das gibt es nur im Versuch 'compare', keinem Chip von selbst
# RAY_START_AFTER_ERROR  8: Sobald die Karte einmal einen Auftrag verloren hat, laeuft bis zum Ende des Spiels vor Strahlen nie mehr etwas ganz Kurzes, denn dahinter blieb sie stehen, wo immer man es sehen
#                konnte. Das kostet rund 0,4 ms je Bild (gemessen, M5 Pro mit diesen Einstellungen). 191 von 207 Verlusten in den Protokollen von M3 und M4 kamen nach einem anderen: Wer keinen hat, zahlt
#                nichts. Ob es hilft, zeigt sich daran, was hinter der Zeile im Protokoll noch kommt
# FWD_PROGRESS   2: Metal erfaehrt, dass die Faeden der Rechenprogramme oft aufeinander warten, sodass jede Gruppe an die Reihe kommen muss (compute-tuning.h, ab macOS 27). Von selbst waehlte es auf einem
#                M5 Pro fuer alle, die wir fragten, "selten". Programme der Konsole fuer Gruppen von 64 Faeden laufen hier als zwei Haelften zu 32, die sich ueber Schranken treffen, und eines mit
#                vielen solchen Stellen steht in dem Abschnitt, in dem jener M4 Pro 15 Auftraege verlor. Das urspruengliche Projekt setzt es fuer jeden Chip. Bewiesen ist auch das nicht, und was es kostet,
#                hat noch niemand gemessen. Die fertigen Shader passen mit jedem Wert
# DRAIN_BEFORE   Dort wartet der Prozessor. Auch das ist ein Verdacht: Im urspruenglichen Projekt war es in den laengsten Sitzungen ohne Aussetzer an, von denen jemand mit einem M3 oder M4
#                berichtete. Es laesst nichts weg und kostet auf einem M5 Pro rund 1 ms je Bild
# TBDR_OVERLAP   1: Die Ecken eines Durchgangs warten nur auf das Rechnen davor, erst seine Pixel auf den Durchgang davor. 0: Alles wartet auf alles, so auf M1 bis M4. In einer anderen
#                Schicht (einem Ableger von dxmt, Issues 353 und 384) stand die Karte mit halben Waits auf einem M3 in jedem von 11 Starts still und auf einem M2 Max nach rund einer
#                Minute, auf einem M5 nie. In einem Messlauf mit ganzen blieb der M2 Max frei davon. Fuer uns ist es ein Verdacht. Was es kostet, hat noch niemand gemessen
# SHADOW_OVERLAP Hinter manchen Durchgaengen wartet auch das Rechnen nur auf die Ecken. Ohne die 1 darueber tut es nichts
# HAIR_ATOMIC64  Haar, Blaetter und Zaeune behalten je Bildpunkt den naechsten Wert. Unsere Programme stellten sich dafuer je Bildpunkt vor einem Schloss an, und Apple sagt auf keinem Chip
#                vor dem M6 zu, dass so eine Schlange weiterkommt. Auf M4 Max gaben dort in 8 von 10 Protokollen Programme auf. Im urspruenglichen Projekt stand ein M3 Max damit 5 bis 20 s
#                still, ohne die Schloesser hoechstens 0,55 s. Ab M3 nimmt unser Programm den Befehl der Karte dafuer (hair_atomic.rs), das Ergebnis ist dasselbe
# HAIR_ORDER     Dasselbe fuer M1 und M2, die den Befehl nicht haben oder bei denen ihn noch niemand geprueft hat: Die Karte zeichnet an diesen Stellen die Flaechen eines Bildpunkts der Reihe
#                nach, und niemand steht mehr an einem Schloss (hair_order.rs). In zwei kleinen Test-Apps von uns, ausserhalb des Spiels, war auf einem M1 (iPad) und einem A15 jeder Punkt
#                richtig, und der laengste Auftrag dauerte so 11 und 16 ms statt 39 und 71 ms mit Schloessern. macOS beendet Zeichnungen, deren Punkte rund 50 ms brauchen. Hat ein M2
#                mit "trial atomic64" den Befehl, tut das hier nichts
# HANDOFF_GATE   Keine Schlange der Karte wartet dort mehr auf eine andere: Die Bruecke haelt zurueck, was noch nicht darf. Vorher warteten ab und zu zwei aufeinander, und das Bild
#                stand rund vier Sekunden
# TURNS          2: Der Auftrag mit den Strahlen-Programmen und die zwei dahinter gehen erst zur Karte, wenn der davor fertig ist. Sonst liegt der naechste schon bereit, waehrend sie noch
#                rechnet. 57 von 59 Aussetzern auf M3 und M4 lagen in dem Auftrag mit den Strahlen oder direkt dahinter. Ein kleines Programm eines anderen Projekts bringt einen M4 Max auf dieselbe
#                Weise zum Stehen, und von allem, was sie dort versuchten, half nur das Abwarten beinahe. Ob es hier hilft, ist nicht bewiesen. Es kostet rund 0,5 ms je Bild (gemessen mit eigenen
#                Auftraegen auf einem M5 Pro), mit 1, also vor jedem Auftrag, 1,3 bis 1,5. Es braucht HANDOFF_GATE=2
# FSR4_BLAME     Gibt die Karte einen Auftrag verloren, zaehlt das nur gegen FSR 4, wo es daran liegen kann. Vorher ging FSR 4 nach dem dritten Auftrag aus, in dem es mit drin war, auch wenn die Karte in
#                einem Programm mit Strahlen stand, und von da an rechnete MetalFX auf der alten Schlange. So war es bei drei von vier Spielern mit M4 Pro und M4 Max, und die Aussetzer gingen weiter.
#                Solange kein Auftrag verloren geht, tut es nichts (fsr4-blame.h). M1, M2, M5 und M6 bleiben, wie sie waren
# ANISOTROPY     Mit wie vielen Proben mindestens gelesen wird, was man schraeg sieht, vor allem die Strasse voraus: Das bleibt weiter hinten scharf (gemessen an einem Testmuster, nicht im
#                Spiel). Kein Shader aendert sich. Was es an Zeit kostet, hat noch niemand gemessen, darum bekommen aeltere Chips weniger. Im Fenster ist es "Texture filter"
# TARGET_EVICT   1: Bilder, in die das Spiel zeichnete, verlassen den Grafikspeicher, wenn es den Speicher darunter zurueckgab. count: Es zaehlt sie nur, einmal je Minute im Protokoll, und jedes
#                bleibt. Ginge eines zu frueh, laese die Karte Speicher, den es nicht mehr gibt. Bis 2026-12-29 ging nie eines. Auf M1 bis M4 liegen manche davon allein in einem eigenen Stueck
#                Speicher, das dann mitgeht (METAL_ATOMIC_ROOM, metal/room.rs), und das gibt es auf M5 und M6 nicht: Eine Fahrt dort sagt dazu nichts. Darum zuerst nur zaehlen,
#                auch wenn der Grafikspeicher fast voll ist (WINMAC_METAL_TIGHT)
# METALFX_DIRECT 1: MetalFX rechnet im Auftrag des Bildes hoch, wie FSR 4, und nicht in einem eigenen daneben. Um den eigenen herum stand die Karte eines M5 Pro rund 2,5 ms je Bild still
#                (gemessen). Auf dem A17 Pro eines iPhone, dessen Grafikkarte gebaut ist wie die von M3 und M4 (Apple9), war jedes von 240 Bildern in jeder Groesse Byte fuer Byte dasselbe, und jedes
#                brauchte 2,0 bis 2,5 ms weniger (gemessen, ausserhalb des Spiels). Auf dem M2 eines iPad ebenso, dort 1,2 ms weniger, und im
#                Spiel lief es auf einem M2 Max ohne Fehler, mit 16,8 statt 16,3 FPS (Meldung 129). Nur auf einem M1 lief es noch nie: Dort bleibt es beim eigenen (NUR_M1), bis jemand "Experimental faster
#                MetalFX" einschaltet. Verliert ein M1 bis M4 einen Auftrag, in dem MetalFX steckt, geht die Bruecke bis zum Ende des Spiels auf den eigenen zurueck. Auf einem M5 ab 20 GPU-Kernen nimmt macOS
#                eine andere Art Hochrechner, und mit der laesst es die Bruecke auch (mfx-kind.h). Fehlt der Schalter, entscheidet sie nach dem Chip, genau wie hier (mfx-direct.h)
# WIRE_AA        Leitungen zeichnet unser Programm in voller Groesse noch einmal (metal/wire_overlay.rs): bisher neunmal mit je einer Stelle im Bildpunkt, mit 3x8 dreimal mit je acht. Eine Leitung von einem
#                Zehntel Bildpunkt fehlt so an 3 statt 29 von 100 Punkten, und auf dem M5 Pro kostet es bei 1080p gleich viel (0,46 statt 0,52 ms bei 88 Leitungen, bei 4K 0,97 statt 0,73, gemessen mit eigenen
#                Leitungen). Acht Stellen je Bildpunkt haben M2 und A17 Pro nicht (gemessen auf iPad und iPhone; der A17 Pro ist gebaut wie M3 und M4), aber vier hat jeder: 5x4 zeichnet fuenfmal, und
#                die Leitung fehlt an 6 statt 29 von 100 Punkten. Auf dem M2 geht das schneller (88 Leitungen 2,46 statt 3,42 ms bei 1080p, 2,71 statt 3,60 bei 1440p), auf dem A17 Pro kostet es 7 % mehr
#                bei 1080p, 19 % bei 1440p und 30 % bei 4K (279 Leitungen). Mit M4_GRID_LAYERS zusammen wird es auch dort weniger (alles gemessen, ausserhalb des Spiels).
#                Im Spiel verloren aber ein M1 Max und ein M2 Max mit 5x4 jeden Auftrag, in dem Leitungen vorkamen, und nach Sekunden ging nichts mehr (2026-12-30-2 und -3). Das Bild dafuer liegt nur im
#                Speicher der Kacheln, und die Karte haette den Durchgang unterbrechen muessen (wire-overlay.h, wire_tile_for). Ein M4 tat das nie, mit bis zu 1480 Zeichnungen. Darum zeichnen M1 und M2 wieder
#                neunmal mit je einer Stelle, wie bis 2026-12-30, nur in neun Hoehen statt in dreien: gleich viel Arbeit, und was fast waagerecht liegt, fehlt an 18 statt 58 von 100 Punkten (gerechnet)
# M4_GRID_LAYERS Welche Lampe welches Feld des Bildes erreicht, rechnen alle Kerne der Karte aus und nicht nur zwei: Jede Zeichnung kommt auf eine von 16 Ebenen (lamp-grid.h). Was herauskommt, ist Bit fuer
#                Bit dasselbe, auf M5 Pro, M2 (iPad) und A17 Pro (iPhone, gebaut wie M3 und M4), und ein Durchgang braucht ein Viertel der Zeit: 0,10 statt 0,47 ms, 0,23 statt 0,92 und 0,15 statt 0,64
#                (gemessen, ausserhalb des Spiels)
KARTE = {
    #                                        M1, M2   M3, M4   M5, M6
    'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': ('1',     '1',     '1'),
    'WINMAC_M4_VIS_ALIAS':                  ('3',     '3',     '1'),
    'WINMAC_METAL_ALIAS_OWN':               ('1',     '1',     None),
    'WINMAC_M4_RT_ECKEN':                   ('1',     '1',     None),
    'WINMAC_M4_RT_NIE':                     ('1',     '1',     None),
    'WINMAC_M4_RAY_START':                  (None,    '6',     None),
    'WINMAC_M4_RAY_START_AFTER_ERROR':      (None,    '8',     None),
    'WINMAC_METAL_FWD_PROGRESS':            (None,    '2',     None),
    'WINMAC_DRAIN_BEFORE':                  (ABGEBEN, WARTEN,  ABGEBEN),
    'WINMAC_METAL4_TBDR_OVERLAP':           ('0',     '0',     '1'),
    'WINMAC_M4_SHADOW_OVERLAP':             ('2',     '2',     '2'),
    'WINMAC_HAIR_ATOMIC64':                 (None,    '1',     '1'),
    'WINMAC_HAIR_ORDER':                    ('1',     None,    None),
    'WINMAC_M4_HANDOFF_GATE':               ('2',     '2',     '2'),
    'WINMAC_M4_TURNS':                      (None,    '2',     None),
    'WINMAC_M4_FSR4_BLAME':                 (None,    '1',     None),
    'WINMAC_ANISOTROPY':                    ('4',     '8',     '16'),
    'WINMAC_METAL_TARGET_EVICT':            ('count', 'count', '1'),
    'WINMAC_METALFX_DIRECT':                ('1',     '1',     '1'),
    'WINMAC_WIRE_AA':                       ('9x1',   '5x4',   '3x8'),
    'WINMAC_M4_GRID_LAYERS':                ('16',    '16',    '16')}


# Eine Adresse fuer jedes Byte kostet Grafikspeicher: Mit allem, was ein M4 bekommt (auch dem Platz hinter kleinen Texturen), mussten auf einem M5 Pro 0,5 GB mehr bereitliegen, das
# Spiel brauchte insgesamt rund 0,2 GB mehr, und beim Laden waren kurz 14,4 statt 11,9 GB belegt (gemessen, je eine Fahrt). Ein M1 oder M2 verfolgt bei uns keine Strahlen, dort war es nur
# Vorsorge. Hat er weniger als 24 GB, bekommt er darum wieder, was er bis 2026-12-28-2 hatte: Die eine Adresse kam mit 2026-12-28-3
KNAPP = {'WINMAC_M4_VIS_ALIAS': '1', 'WINMAC_METAL_ALIAS_OWN': None}
# Was ein M1 noch nie gefahren hat, ein M2 aber schon. Ist es dort gemessen, fallen das hier und der Schalter dazu weg (optionen.py, NUR_AUF)
NUR_M1 = {'WINMAC_METALFX_DIRECT': '0'}


def karte(familie, gb=None):
    """Die Spalte aus KARTE fuer diesen Chip mit so viel Speicher, {} = der Starter kennt ihn nicht"""
    spalte = {n: w[(familie >= 1009)+(familie >= 1010)] for n, w in KARTE.items()} if familie else {}
    return {**spalte, **(NUR_M1 if familie == 1007 else {}), **(KNAPP if familie and familie < 1009 and gb and gb < 24 else {})}


# Fuer jemanden, dessen Grafikkarte ab und zu aussetzt: `starter.py trial NAME` stellt ab dem naechsten Start genau das hier anders, bis `trial off`. Ob etwas davon hilft, weiss
# niemand: Auf unserem M5 Pro setzt die Karte dafuer zu selten aus. Warum gerade diese, steht in docs/tuning.md. Name: ({Schalter: Wert}, was dann anders ist, was es auf einem
# M5 Pro kostet; faengt es mit "On" an, war es ein anderer Mac; None = das hat noch niemand gemessen).
# 'compare' vergleicht in einem Lauf: Alle 30 Sekunden wechselt, wie Strahlen verfolgt werden, und die Bruecke zaehlt fuer jede Art (tools/metal/bridge/ray-start.h). 'layers' und
# 'soft' gehen nicht gegen Aussetzer (GEGEN), 'let-go' auch nicht: Es gibt M1 bis M4, was dort noch niemand gesehen hat (KARTE, TARGET_EVICT), und 'keep-all' nimmt es M5 und M6.
# 'checks' und 'single-reads' auch nicht: Auf einem M5 werden dunkle Raeume manchmal auf einmal grellrot. Dort fehlt den Shadern gegenueber
# M1 bis M4 zweierlei: die Pruefung, ob sie hinter dem Ende lesen, und mehrere Zahlen auf einmal lesen sie nur ohne die Pruefung. Mit der Pruefung faellt beides weg, darum gibt es das
# zweite auch allein: Hilft nur 'checks', fehlt die Pruefung. Hilft auch 'single-reads', ist es das Lesen auf einmal.
# Bis 'mesh-passes' bleibt die Arbeit der Karte in ihrer Reihenfolge, und kein Shader aendert sich. Die Karte wartet nur dann selbst, wenn der Prozessor es nicht tut, darum hat das
# zwei.
# 'counts' und 'clean': Im urspruenglichen Projekt setzte die Karte eines M4 Max in kurzen Laeufen nicht mehr aus, als der eine oder der andere ihrer ersten zwei Schalter so stand
# (Spieler haben es gemeldet). 'counts' hat inzwischen jeder Mac ohnehin (KARTE). Alle fuenf zusammen hat noch niemand gefahren.
# 'as-before' bis 'no-wake' nehmen zurueck, was mit 2026-12-27 fuer die Karte dazukam, alles zusammen oder ein Stueck: Seitdem setzt sie auf M4 Max viel oefter aus. Damit laesst sich
# auf so einem Mac finden, woran es liegt. SCHRITTE nennt der Shader-Werkstatt, was sie weglassen soll (shader-werkstatt/schritte_aus.py), das braucht einmal "Make native"
SCHRITTE = 'WINMAC_SHADER_STEPS_OFF'
# Und das macht ein M5 anders als M1 bis M4, und die Shader sind dann alle andere: ohne Versuch steht es so
LESEN = {'WINMAC_METAL_BOUNDS': '0', **{n: GRUND['grund'][n] for n in ('WINMAC_M5_WIDE_WINDOW', 'WINMAC_M5_ADDR_WIDE_V2', 'WINMAC_M5_RAW_COALESCE_V2', 'WINMAC_M5_GATHER_OPT')}}
# Womit die Karte in 2026-12-26-6 lief: alles, was seitdem fuer sie dazukam und einen Schalter hat, so wie es damals war ('as-before'). Kommt wieder etwas dazu, das von selbst an ist, gehoert
# es auch hierher, sonst sagt der Versuch nichts mehr. test_wie_am_26_dezember vergleicht die ganze Umgebung mit der von damals. WINMAC_METAL_TARGET_EVICT stand damals schon auf 1, es
# loeste nur nichts aus. Seit Bilder gehen, deren Speicher das Spiel zurueckgab, ist 0 das, was damals geschah. WINMAC_TIME_STEP_MAX ist nichts fuer die Karte, aber unter 15 Bildern
# je Sekunde rechnet das Spiel damit groessere Schritte. Damals war er leer
DAVOR = {'WINMAC_M4_VIS_ALIAS': '2', 'WINMAC_DRAIN_BEFORE': ABGEBEN, 'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': '1', 'WINMAC_METAL4_TBDR_OVERLAP': '1', 'WINMAC_M4_SHADOW_OVERLAP': '2',
         SCHRITTE: 'fest,grenze,halb,licht,maske,netz,raute,spur', 'WINMAC_FSR4_WAYS': '', 'WINMAC_KEPT_MIPS_AUTO_MB': '1024', 'WINMAC_METALFX_EXPOSURE': '1', 'WINMAC_TIME_STEP_MAX': '',
         **dict.fromkeys(('WINMAC_METAL_ATOMIC_ROOM', 'WINMAC_HAIR_ATOMIC64', 'WINMAC_M4_HANDOFF_GATE', 'WINMAC_M4_WAKE', 'WINMAC_M4_ROW_WAIT', 'WINMAC_M4_COUNTS_CLEAR', 'WINMAC_M4_GROUP_CHECK', 'WINMAC_M4_ALTE_LUECKEN', 'WINMAC_RT_FENCE_SPLIT',
                          'WINMAC_M4_MARKS_AFTER_ERROR', 'WINMAC_M4_SLOW_PASSES', 'WINMAC_SLOT_BULK', 'WINMAC_SLOT_LATE', 'WINMAC_CONSERVATIVE_RASTER', 'WINMAC_CLOUD_MOTION', 'WINMAC_METALFX_MOTION_SHARP', 'WINMAC_METALFX_DROPS', 'WINMAC_METALFX_DIRECT', 'WINMAC_WATER_FLOW',
                          'WINMAC_METALFX_FG_DISPLAYS', 'WINMAC_METALFX_FG_MARKS', 'WINMAC_METALFX_FG_PACING',
                          'WINMAC_M4_MESH_OWN_COUNT', 'WINMAC_METAL_WHOLE_PRIMITIVES', 'WINMAC_METAL_ATOMIC_LAYERS', 'WINMAC_M4_LODBIAS', 'WINMAC_SECOND_LODBIAS', 'WINMAC_ANISOTROPY',
                          'WINMAC_METAL_ALIAS_OWN', 'WINMAC_M4_RT_ECKEN', 'WINMAC_M4_RT_NIE', 'WINMAC_M4_RT_SIDE', 'WINMAC_M4_RAY_START', 'WINMAC_M4_RAY_START_AFTER_ERROR', 'WINMAC_METAL_FWD_PROGRESS', 'WINMAC_M4_TURNS', 'WINMAC_M4_FSR4_BLAME', 'WINMAC_HAIR_ORDER',
                          'WINMAC_METAL_TARGET_EVICT', 'WINMAC_METAL_TIGHT', 'WINMAC_METAL_VIEW_AGE', 'WINMAC_WIRE_GUARD', 'WINMAC_WIRE_AA', 'WINMAC_M4_GRID_LAYERS', 'WINMAC_AMBIENT_OPEN'), '0')}
VERSUCHE = {
    'compare': ({'WINMAC_M4_TRIAL': '30:asis,start8', 'WINMAC_M4_TRIAL_OUT': '0'},
                'every 30 seconds the game changes between two ways to trace rays: the usual one, and a new one in which rays never begin right behind something very short, which most hangs in a small test of mine '
                'had in common. The session log says how many dropouts each has in 1,000 pictures. The speed may change every 30 seconds, and a dropout can still end the game: save more often. If ray tracing goes '
                'off after a dropout, start the game again, the comparison has ended then. 30 minutes or more in the city help me most, then send me the log',
                'about 0.4 ms a frame while it is the turn of the new way (measured with the settings of an M4)'),
    'whole-passes': ({'WINMAC_M4_RAY_START': '5', 'WINMAC_M4_RAY_START_AFTER_ERROR': '0'}, 'a pass that began with other work goes on when it comes to ray tracing, as in version 2026-12-28-6', None),
    'overlap': ({'WINMAC_M4_TURNS': '0'}, 'the graphics chip gets the work with ray tracing before it is done with what comes before it, as up to version 2026-12-28-4',
                'nothing, it saves about 1 ms a frame'),
    'wait': ({'WINMAC_DRAIN_BEFORE': WARTEN}, 'several times a frame the processor waits until the graphics chip has done everything it was given so far', 'about 1 ms a frame'),
    'no-wait': ({'WINMAC_DRAIN_BEFORE': ABGEBEN}, 'the processor does not wait for the graphics chip several times a frame', 'nothing, it saves about 1 ms a frame'),
    # Mit WINMAC_M4_HANDOFF_GATE=2 haelt die Bruecke zurueck, was danach kommt, statt dass die Karte oder der Prozessor wartet. Zwei Fahrten im Stehen, M5 Pro mit den Einstellungen eines M4
    'wait-gpu': ({'WINMAC_DRAIN_BEFORE': ABGEBEN, 'WINMAC_M4_K_DRAIN_EVENT': '1'},
                 'several times a frame the graphics chip gets nothing new in its main queue until it has done what it had there, and the processor goes on',
                 '0.2 to 0.8 ms a frame less than the wait an M3 or M4 has now (measured with the settings of an M4)'),
    'one-queue': ({'WINMAC_M4_RT_QUEUE2': '0'}, 'the ray tracing structures are built in the same queue as the rest of the frame, not in a second one', 'about 0.9 ms a frame'),
    'full-waits': ({'WINMAC_METAL4_TBDR_OVERLAP': '0'}, 'all of a pass waits for the ones ahead of it, not only its pixels', None),
    'part-waits': ({'WINMAC_METAL4_TBDR_OVERLAP': '1'}, 'many passes wait for the one ahead of them only with their pixels, as up to version 2026-12-28',
                   'nothing, an M5 does that anyway'),
    'mesh-passes': ({'WINMAC_M4_MESH_PASSES': '1'}, 'draws with mesh shaders and other draws get passes of their own', None),
    'counts': ({'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': '1'}, 'the pass is not parted before the graphics chip reads how many groups a program has',
               'nothing that can be measured'),
    'clean': ({'WINMAC_M4_VIS_ALIAS': '0', 'WINMAC_METAL_DIRECT_INDIRECT_COMPUTE': '1', 'WINMAC_DRAIN_BEFORE': WARTEN, 'WINMAC_METAL_BUF_HEAP_MB': '256', 'WINMAC_M4_RT_ECKEN': '1'},
              'no barrier empties the caches of the graphics chip any more, and up to three other things are changed with that (docs/tuning.md)',
              'about 1 ms a frame, and parts of the picture may be out of date for a moment'),
    'as-before': (DAVOR, 'the graphics chip gets its work as in version 2026-12-26-6. HDR, Anti-lag and AMD Redstone are off with it',
                  'up to about 1 ms a frame, and 2 ms of processor time'),
    'alias': ({'WINMAC_M4_VIS_ALIAS': '2'}, 'more barriers empty the caches of the graphics chip, as before version 2026-12-27', 'nothing, an M5 does that anyway'),
    'one-address': ({'WINMAC_M4_VIS_ALIAS': '3', 'WINMAC_METAL_ALIAS_OWN': '1'}, 'every byte of the game has one address on the graphics chip, so hardly any barrier has to empty its caches',
                    'nothing that can be measured'),
    'tables': ({'WINMAC_SLOT_BULK': '0', 'WINMAC_SLOT_LATE': '0'}, 'every draw writes the tables of the shaders itself, as before version 2026-12-27',
               'about 2 ms of processor time a frame'),
    'rules': ({SCHRITTE: 'grenze,licht,maske,raute'}, 'the shaders are made without four steps that came with version 2026-12-27', 'up to about 1 ms a frame'),
    'no-wake': ({'WINMAC_M4_WAKE': '0'}, 'nobody makes macOS look at the graphics chip again when nothing has come back from it for a while', 'nothing, but a stop may last longer'),
    'no-check': ({'WINMAC_M4_GROUP_CHECK': '0'}, 'nobody looks at how many groups a program is told to run before the graphics chip gets it, so it can get an endless amount of work',
                 'nothing, it saves less than 0.1 ms of processor time a frame'),
    'locks': ({'WINMAC_HAIR_ATOMIC64': '0', 'WINMAC_HAIR_ORDER': '0'}, 'hair, leaves and fences are drawn with locks, as in earlier versions',
              'stops of up to half a second where many people are close, and it can stop the graphics chip'),
    'atomic64': ({'WINMAC_HAIR_ATOMIC64': '1'}, 'hair, leaves and fences are drawn with an instruction of the graphics chip instead of one layer after the other', None),
    'layers': ({'WINMAC_METAL_ATOMIC_LAYERS': '0'}, 'textures of many layers, for fog and light in the air, are made as before version 2026-12-28-3. Parts of the fog and of that light may be missing then',
               'nothing, an M5 does not need them'),
    'soft': ({'WINMAC_SECOND_LODBIAS': '0', 'WINMAC_ANISOTROPY': '0'}, 'textures are softer than the game wants them, and the road blurs sooner in the distance, as up to version 2026-12-28-5', None),
    'let-go': ({'WINMAC_METAL_TARGET_EVICT': '1'}, 'pictures the game drew into leave the graphics memory once it has given back the memory under them, as on an M5. Nobody has tried that on an M1 to M4 yet, and if one goes '
               'too early, the graphics chip drops out: save more often. Half an hour in the city helps most, then send the log', 'nothing, an M5 does that anyway'),
    'keep-all': ({'WINMAC_METAL_TARGET_EVICT': 'count'}, 'every picture the game drew into stays in the graphics memory, as up to version 2026-12-29, and the session log only counts how many could go',
                 'no time, but the game needs more memory the longer you play'),
    'checks': ({'WINMAC_METAL_BOUNDS': '1'}, 'every shader looks whether it reads past the end of its data, and gets 0 there as on the console. It reads numbers one by one for that',
               'On an M5 with 16 GB it costs about 3 ms a frame'),
    'single-reads': ({'WINMAC_M5_WIDE_WINDOW': '0', 'WINMAC_M5_ADDR_WIDE_V2': '0', 'WINMAC_M5_RAW_COALESCE_V2': '0', 'WINMAC_M5_GATHER_OPT': '6'},
                     'shaders read numbers one by one that they otherwise read in one go, as with "checks", but nothing looks for the end of the data', None),
    'neural': ({'WINMAC_REDSTONE_NEURAL': '1'}, 'with AMD Redstone as frame generation, its two networks run on the Neural Engine, as with "Redstone on the Neural Engine (experimental)" in the window. A made picture that comes '
               'too late is left out, and the first start with it takes up to a minute longer', 'nothing, it saves 1.2 ms for each made picture at 1080p (measured in the game on an M5 Pro)'),
    'old-pacing': ({'WINMAC_FG_LATE': '0'}, 'with AMD Redstone as frame generation, the window is asked for its pictures long before they are drawn, as up to version 2026-12-30. What you do shows 4 to 6 ms sooner '
                   'then (measured at 120 Hz with 2×), but the pictures come less evenly, the Neural Engine has less time for them, and 3× and 4× are 2×', 'nothing, it saves 0.2 to 0.5 ms for each picture that shows (measured in the game on an M5 Pro)'),
    'lamps': ({'WINMAC_M4_GRID_LAYERS': '16'}, 'all cores of the graphics chip work out which lamp lights which part of the picture, not only two of them', 'nothing, it saves time (docs/tuning.md)'),
    # Wie genau die Bruecke Leitungen in voller Groesse nachzeichnet (WINMAC_WIRE_AA, metal/wire_overlay.rs): Zeichnungen je Leitung x Stellen je Bildpunkt
    'wires-9x1': ({'WINMAC_WIRE_AA': '9x1'}, 'power lines are drawn as often as always, but at nine heights in a pixel instead of three, so level ones have fewer gaps', 'nothing'),
    'wires-5x4': ({'WINMAC_WIRE_AA': '5x4'}, 'power lines are drawn five times instead of nine, and the graphics chip looks at four places of each pixel at once', 'next to nothing at 1080p and 0.3 ms a frame at 4K'),
    'wires-3x8': ({'WINMAC_WIRE_AA': '3x8'}, 'power lines are drawn three times instead of nine, and the graphics chip looks at eight places of each pixel at once', 'nothing at 1080p and 0.2 ms a frame at 4K'),
    'wires-5x8': ({'WINMAC_WIRE_AA': '5x8'}, 'power lines are drawn five times instead of nine, and the graphics chip looks at eight places of each pixel at once', '0.3 ms a frame at 1080p and 1 ms at 4K')}
# Wogegen ein Versuch ist, wenn nicht gegen Aussetzer
GEGEN = {'layers': 'long black rectangles in the sky', 'soft': 'fine patterns that flicker', 'let-go': 'memory that grows the longer you play', 'neural': 'what frame generation costs the graphics chip', 'old-pacing': 'controls that feel slower with AMD Redstone', 'lamps': 'what lamps cost the graphics chip',
         **dict.fromkeys(('checks', 'single-reads'), 'dark rooms that suddenly turn bright red'), **dict.fromkeys((n for n in VERSUCHE if n.startswith('wires-')), 'power lines that break into pieces')}
# Manche sind nur fuer manche Chips, und die Fassung muss es koennen: Familien, fuer wen, und woran man es winmac.exe oder der Bruecke ansieht (hair_atomic.rs sagt, wem es das nicht gibt)
# Zaehlen kann ein winmac.exe erst, seit es dieses Wort kennt (ended.rs): Davor hiesse 'count' dasselbe wie 1, und bis 2026-12-29 tat auch die 1 nichts
ZAEHLT = (1007, 1008, 1009, 1010, None), '', lambda f: kennt(f.exe, 'WINMAC_METAL_TARGET_EVICT=count')
NUR_FUER = {'compare': ((1009,), 'M3 and M4', lambda f: kennt(f.so, 'start8')),
            'whole-passes': ((1009,), 'M3 and M4', None),
            'mesh-passes': ((1007, 1008), 'M1 and M2', lambda f: kennt(f.exe, 'WINMAC_M4_MESH_PASSES')),
            'atomic64': ((1008,), 'M2', lambda f: not kennt(f.exe, 'the GPU family is below Apple9')),
            'layers': ((1007, 1008, 1009), 'M1 to M4', None),
            'neural': ((*range(1007, 1100), None), '', lambda f: not f.ohne_neural()),
            'old-pacing': ((*range(1007, 1100), None), '', lambda f: not f.ohne_spaet()),
            'lamps': ((*range(1007, 1100), None), '', lambda f: kennt(f.so, 'WINMAC_M4_GRID_LAYERS')),
            **dict.fromkeys((n for n in VERSUCHE if n.startswith('wires-')), ((*range(1007, 1100), None), '', lambda f: kennt(f.exe, 'WINMAC_WIRE_AA'))),
            'let-go': ZAEHLT, 'keep-all': ZAEHLT, **dict.fromkeys(('checks', 'single-reads'), (range(1010, 1100), 'M5 and later', None))}
VON_DER_BRUECKE = 'compare', 'neural', 'old-pacing', 'lamps'          # die kann die Bruecke oder kann sie nicht, die anderen winmac.exe
# Was Bruecke, Programm und Werkstatt von selbst tun, wenn einer der Schalter aus VERSUCHE nicht in der Umgebung steht. None: Das haengt am Chip, und den kennt der Starter dann nicht. So stellt ihn
# ein Versuch auf jeden Fall um
VON_SELBST = {SCHRITTE: '', 'WINMAC_METAL_BOUNDS': '0', 'WINMAC_M4_MESH_PASSES': '0', 'WINMAC_HAIR_ATOMIC64': '0', 'WINMAC_M4_ROW_WAIT': '1', 'WINMAC_M4_COUNTS_CLEAR': '1', 'WINMAC_M4_GROUP_CHECK': '2', 'WINMAC_M4_ALTE_LUECKEN': '1', 'WINMAC_RT_FENCE_SPLIT': '1', 'WINMAC_M4_MARKS_AFTER_ERROR': '10', 'WINMAC_M4_SLOW_PASSES': '3',
              'WINMAC_METALFX_FG_DISPLAYS': '1', 'WINMAC_METALFX_FG_MARKS': '2', 'WINMAC_METALFX_FG_PACING': '1', 'WINMAC_METALFX_MOTION_SHARP': '1', 'WINMAC_METALFX_DROPS': '1', 'WINMAC_METALFX_DIRECT': None, 'WINMAC_METALFX_EXPOSURE': '0.05',
              'WINMAC_M4_MESH_OWN_COUNT': '1', 'WINMAC_METAL_WHOLE_PRIMITIVES': '1', 'WINMAC_METAL_ATOMIC_LAYERS': '1', 'WINMAC_M4_LODBIAS': '0', 'WINMAC_SECOND_LODBIAS': '0', 'WINMAC_ANISOTROPY': '0',
              'WINMAC_METAL_ALIAS_OWN': '0', 'WINMAC_M4_RT_NIE': '0', 'WINMAC_M4_RT_SIDE': '8', 'WINMAC_M4_RAY_START': '0', 'WINMAC_M4_RAY_START_AFTER_ERROR': '0', 'WINMAC_METAL_FWD_PROGRESS': '0', 'WINMAC_M4_TURNS': '0', 'WINMAC_M4_FSR4_BLAME': '0', 'WINMAC_HAIR_ORDER': '0', 'WINMAC_WIRE_GUARD': '1', 'WINMAC_WIRE_AA': '', 'WINMAC_M4_GRID_LAYERS': '0'}
# Und was es nur mit Raytracing gibt: Ohne stellt ein Versuch das nicht um
NUR_MIT_STRAHLEN = {'WINMAC_M4_RT_ECKEN': '0', 'WINMAC_M4_TRIAL': '', 'WINMAC_M4_TRIAL_OUT': '3'}
# Und nur ohne: das Ersatzlicht und wie viel Himmel es im Schatten draussen bekommt (ambient_estimate_set.rs)
NUR_OHNE_STRAHLEN = {'WINMAC_AMBIENT_OPEN': '0.55'}
NUR_MIT_REDSTONE = {'WINMAC_REDSTONE_NEURAL': '0', 'WINMAC_FG_LATE': '0'}      # und nur, wenn AMD Redstone die Zwischenbilder macht


def versuch_datei(orte):
    """Gibt es sie, steht darin, was jemand mit `starter.py trial` gewaehlt hat."""
    return orte.ordner/'trial'


def neuestes_update():
    """Das neueste Update, von dem dieser Starter weiss: die oberste Kennung in changes.json (tools/update). '' = die Datei fehlt oder ist nicht zu lesen"""
    try:
        return max((x['id'] for x in json.loads(AENDERUNGEN.read_text(encoding='utf-8'))['updates']), key=lambda k: [int(x) for x in k.split('-')])
    except (OSError, ValueError, LookupError, TypeError, AttributeError):
        return ''


def versuch_merken(name, orte):
    """Hinter dem Namen steht, fuer welches Update er gewaehlt wurde: Mit dem naechsten endet er. Was er pruefen sollte, ist dann vielleicht schon anders, und niemand soll monatelang mit
    einem Versuch spielen, den er vergessen hat"""
    versuch_datei(orte).write_text(('%s %s' % (name, neuestes_update())).strip()+'\n', encoding='utf-8')


def versuch_steht(orte):
    """(Name, fuer welches Update) aus der Datei. Ein frueherer Starter schrieb nur den Namen. ('', '') = es gibt sie nicht, oder darin steht etwas anderes"""
    try:
        name, *update = versuch_datei(orte).read_text(encoding='utf-8').split()
    except (OSError, ValueError):               # auch eine leere Datei
        return '', ''
    return (name, ' '.join(update)) if name in VERSUCHE else ('', '')


def versuch_gewaehlt(orte):
    """Ein Name aus VERSUCHE. '' = keiner, wie so gut wie ueberall, oder er war fuer ein frueheres Update gewaehlt."""
    name, update = versuch_steht(orte)
    return name if update == neuestes_update() else ''


def versuch_beendet(orte):
    """Der Satz dazu, dass ein Versuch fuer eine andere Fassung war und darum aus ist, sonst ''. So ist es nach jedem Update, und auch nach dem Weg zurueck. Das Fenster zeigt ihn bis zum naechsten Start, und der sagt ihn noch einmal und raeumt die Datei weg
    (lauf.py, nachholen)"""
    name = versuch_steht(orte)[0]
    if not name or versuch_gewaehlt(orte):
        return ''
    return '"%s" is no longer on trial: it was chosen for another version. "./Start.command trial %s" chooses it again.%s' % (
        name, name, '' if versuch_shader('', orte) else ' The shaders are still the ones for a trial. Click "Make native" once more.')


def versuch_geht_nicht(name, lage):
    """Warum dieser Name hier nichts aendern kann, '' = er kann"""
    familien, wer, kann = NUR_FUER.get(name, ((familie(lage),), '', None))
    if familie(lage) not in familien:
        return ', it is only for '+wer
    f = lage.orte.hybrid
    da = f.exe and f.exe.is_file() and (name not in VON_DER_BRUECKE or f.bruecke and f.so.is_file())
    return ', the version in use cannot do it on this Mac' if kann and da and not lage.einmal(name, lambda: bool(kann(f))) else ''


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
    """Sind die vorbereiteten Shader die, die dieser Versuch will? '' = keiner. Die Werkstatt schreibt dazu, welche Schritte sie wegliess und auf einem M5, wie die Shader lesen. Es kann
    ein zweiter Satz danebenliegen (werkstatt.py, auch): Der von vorher gilt nach dem Versuch gleich wieder"""
    try:
        da = json.loads((orte.hybrid.warmcache/'WERKSTATT.json').read_text(encoding='utf-8'))
        saetze = [(','.join(x.get('ohne_schritte') or ()), {**LESEN, **(x.get('lesen') or {})}) for x in (da, *(da.get('auch') or ()))]
    except (OSError, ValueError, TypeError, AttributeError):
        saetze = [('', LESEN)]
    will = VERSUCHE.get(name, ({},))[0]
    return (will.get(SCHRITTE, ''), {n: will.get(n, w) for n, w in LESEN.items()}) in saetze


def versuch_namen(schalter, dazwischen=', '):
    """Die Schalter eines Versuchs mit ihren Werten. Ab neun nur, wie viele es sind: In einer Meldung bei GitHub draengten sie sonst hinaus, was dahinter steht (bericht.py, LINK_MAX), und in
    summary.json steht jeder"""
    return dazwischen.join('%s=%s' % x for x in schalter.items()) if len(schalter) < 9 else '%d switches, see docs/tuning.md' % len(schalter)


def versuch_text(name, schalter):
    """Womit eine Sitzung lief, fuer Protokoll und Bericht: `versuch` aus ihren Angaben und ihre Schalter. Was dort fehlt, hat der Versuch auf diesem Mac nicht umgestellt."""
    return '%s: %s' % (name, versuch_namen({n: schalter[n] for n in VERSUCHE.get(name.replace(NOCH_NICHT, ''), ((),))[0] if n in schalter}) or 'unknown') if name else ''


def versuch_gegen(name):
    return GEGEN.get((name or '').replace(NOCH_NICHT, ''), 'dropouts')


def versuch_satz(lage, angaben):
    """Der eine Satz dazu im Fenster, bei `check` und bei `trial`. '' = nichts gewaehlt, dann steht nirgends etwas davon."""
    name = versuch_gewaehlt(lage.orte)
    if not name:
        return ''
    schalter, was, _ = VERSUCHE[name]
    if not angaben['versuch']:
        was = 'it changes nothing'+(versuch_geht_nicht(name, lage) or (' while ray tracing is off' if schalter.keys() <= {*GRUND['strahlen'], *NUR_MIT_STRAHLEN} else
                                       ' unless "Frame generation" is "AMD Redstone"'+' and that option is off'*('WINMAC_REDSTONE_NEURAL' in schalter) if schalter.keys() <= NUR_MIT_REDSTONE.keys() else ', this Mac does that anyway'))
    elif angaben['versuch'].endswith(NOCH_NICHT):
        was += ('. Click "Make native" once before you play: it makes all shaders again for that, which takes as long as the first time and a few gigabytes. The ones you have stay' if
                schalter.keys() <= LESEN.keys() else '. Click "Make native" once for that: until then the game uses the shaders you have')
    return 'You are trying "%s" against %s: %s. "./Start.command trial off" goes back to what this Mac gets, and so does the next update.' % (name, GEGEN.get(name, 'dropouts of the graphics chip'), was)


def knopfsymbole(wahl, lage):
    """Welche Knoepfe die Hinweise des Spiels zeigen. Automatic: bis zum ersten Druck die, mit denen jemand jetzt spielt, dann immer die, die zuletzt benutzt wurden"""
    if wahl['button_symbols'] != 'auto':
        return wahl['button_symbols']
    return 'keyboard' if wahl['controller'] == 'keyboard' else 'playstation' if lage.playstation_pad else 'xbox'


def bauen(wahl, lage, lauf=None, gesetzt=None):
    """(Umgebung, Angaben) fuer eine vollstaendige Wahl. Mit `lauf` (Ordner dieses Starts) ist sie startfertig. `gesetzt`: Schalter von Hand (gesetzt.py), sie gelten zuletzt."""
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
    e.update({'WINMAC_'+n.upper(): '0' for n in o.WEICH if wahl[n] == 'off'})       # sonst steht kein Schalter da: Es bleibt, wie es war
    if wahl['vignette'] != 100:
        e['WINMAC_VIGNETTE'] = '%.2f' % (wahl['vignette']/100)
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
    if wahl['version'] == 'hybrid' and lage.knopfsymbole:
        if knopfsymbole(wahl, lage) != 'xbox':      # ohne den Schalter bleibt, was das Spiel zeigt
            e['WINMAC_PROMPTS'] = knopfsymbole(wahl, lage)
        if wahl['button_symbols'] != 'auto':        # legt jemand im laufenden Spiel zum ersten Mal etwas um, stimmen auch die Zeichen, die schon zu sehen sind
            e.setdefault('WINMAC_PROMPTS_LIVE', '1')
        elif lage.knopfsymbole_live:                # ohne das bliebe im Bild fuer immer, was beim Laden zufaellig zuletzt benutzt war
            e.setdefault('WINMAC_PROMPTS_FOLLOW', '1')
    if wahl['version'] == 'hybrid' and lage.ichperspektive:        # auch "aus" steht da: Sonst gaelte, was jemand einmal mit F10 gewaehlt hat
        e.update(WINMAC_FIRST_PERSON=str(int(wahl['first_person'] == 'on')), WINMAC_FIRST_PERSON_EXPLICIT='1')
    e.update(CONTROLLER[wahl['controller']], WINMAC_HOST_KEYS='1', WINMAC_MOUSE_PAD='1')     # neben dem Controller (WINMAC_ONE_PAD)
    if wahl['mouse'] == 'off' and wahl['controller'] != 'keyboard':
        e['WINMAC_MOUSE_PAD'] = lage.einmal('ohne_maus', lage.orte.hybrid.ohne_maus)
    e.update({s: '%g' % wahl[n] for n, s in o.MAUS.items() if wahl[n] != 1 and o.gilt(n, wahl)})        # bei 1× steht nichts da: Dann ist die Maus genau so wie ohne die Regler
    if wahl['display'] != 'window':
        e['WINMAC_FULLSCREEN'] = '1'
    e['MTL_HUD_ENABLED'], e['WINMAC_METAL_FPS_OVERLAY'] = ANZEIGE[wahl['hud']]
    if os.environ.get('WINMAC_HYBRID_LOOK') in ('light', 'dark'):       # Das Menue im Spiel (F10) sieht aus wie das Fenster (app/Look.swift, Daylight). Ohne das ist es so hell oder dunkel wie macOS
        e['WINMAC_MENU_LOOK'] = os.environ['WINMAC_HYBRID_LOOK']
    stufe = wahl['log_level'] if wahl['log'] == 'on' else 'off'
    e.update(STUFEN[stufe])
    e['WINMAC_LOG'] = LOG+(LOG_DAZU if stufe in ('medium', 'high') else '')
    if wahl['frame_rate'] != '30':          # 30 verlangt das Spiel selbst, dafuer gibt es keinen Schalter
        e['WINMAC_FRAME_HZ'] = wahl['frame_rate']
        e['WINMAC_LOG'] += LOG_TAKT
    if wahl['frame_rate_shown'] != 'max':   # auch ohne Zwischenbilder: F10 kann sie im Spiel einschalten
        e['WINMAC_FRAME_HZ_SHOWN'] = wahl['frame_rate_shown']
        e['WINMAC_LOG'] += LOG_TAKT*(wahl['frame_rate'] == '30')
    if wahl['cursor_idle_hide'] == 'on':    # den Mauszeiger nach ein paar Sekunden ohne Bewegung ausblenden; ohne das steht kein Schalter da (Grundwert aus)
        e['WINMAC_CURSOR_IDLE_HIDE'] = '3'
    if wahl['hdr'] == 'on':                 # ohne das steht kein Schalter da: Die Umgebung bleibt, wie sie war. Auf einem Schirm ohne HDR laesst es die Bruecke weg
        e.update(WINMAC_HDR='1', WINMAC_HDR_FG='1', WINMAC_HDR_LOOK='1')        # auch mit Zwischenbildern, und dunkle Toene wie im gewohnten Bild
        if not umstieg.hdr_gesehen(lage.orte).exists():
            e['WINMAC_HDR_HINT'] = '1'      # ein Mal sagt das Spiel selbst, wo man es einstellt
    e['WINMAC_SHADER_HINWEIS'] = '1'        # kleine Mitteilung, solange Shader gebaut werden, statt eines ganzen Bildschirms
    # Zeichnet das Spiel kleiner, als es zeigt, will es dafuer schaerfere Texturen und sagt das an einer zweiten Stelle, die D3D12 nicht kennt (title_samplers.rs). Bis 2026-12-28-5
    # blieb sie weg, und die Texturen waren weich. Gilt fuer jeden Chip und jede Groesse. In keinem Shader steht etwas davon
    e['WINMAC_SECOND_LODBIAS'] = 'full'
    if familie(lage):
        e['WINMAC_METAL_GPU_FAMILY'] = str(familie(lage))
        if familie(lage) >= 1010 or lage.geraet.get('sampler_bias'):
            # Um wie viel schaerfer das Spiel seine Texturen haben will: Bis zum M4 rechnen das die Shader dazu. Fuer neuere Chips werden sie ohne das umgewandelt, dort bekommt es
            # der Sampler selbst gesagt. Bis zum M4 fehlt es aber, wo ein Programm seine Gradienten selbst nennt (viele Boeden) und in Rechenprogrammen. Darum bekommt es der Sampler
            # auch auf einem aelteren Chip, wenn dessen Treiber sagt, dass er es kann (geraet.py): in macOS 27.2.1 M4 Pro und M4 Max. Die Shader rechnen dann nichts mehr dazu.
            # Welche Bildstufen damit gelesen werden, prueft tools/macos/tests/sampler-bias.sh
            e['WINMAC_M4_LODBIAS'] = '1'
        if familie(lage) < 1010:            # Apple 7 bis 9 behalten die Grenzpruefung in den Shadern. Auf M3 und M4 darf man sie herausnehmen
            e['WINMAC_METAL_BOUNDS'] = '0' if wahl['m5_shaders'] == 'on' else '1'
            e.setdefault('WINMAC_METAL_ATOMIC_ROOM', platz_dahinter(lage.geraet.get('ram_gib')))
    e = {n: w for n, w in {**e, **karte(familie(lage), lage.geraet.get('ram_gib'))}.items() if w is not None}
    if wahl['metalfx_direct'] == 'on' and o.gibt_es('metalfx_direct', familie(lage)):        # auch mit FSR 4: F10 kann mitten im Spiel auf MetalFX wechseln
        e['WINMAC_METALFX_DIRECT'] = '1'
    if e.get('WINMAC_M4_RAY_START') == '6':
        e['WINMAC_M4_RAY_START'] = lage.einmal('strahlen_weg', lage.orte.hybrid.strahlen_weg)
    if wahl['texture_filter'] != 'auto':    # sonst, was der Chip bekommt: mindestens so viele Proben. Eine Zahl gilt auch dort, wo das Spiel mehr will
        e.pop('WINMAC_ANISOTROPY', None)
        e.update({} if wahl['texture_filter'] == 'game' else dict(WINMAC_ANISOTROPY=wahl['texture_filter'], WINMAC_ANISOTROPY_EXACT='1'))
    orte_eintragen(e, wahl, lage, lauf, bruecke)
    e.update(zwischenbilder(wahl, lage))
    versuch = versuch_gewaehlt(lage.orte)       # nach allem, was ein Schalter sonst noch bekommt. Ohne Raytracing gibt es die zweite Schlange und seine Ecken nicht, und manches hat ein Mac ohnehin
    ist = {**VON_SELBST, **(NUR_MIT_STRAHLEN if 'WINMAC_METAL_RT' in e else NUR_OHNE_STRAHLEN), **(NUR_MIT_REDSTONE if e.get('WINMAC_REDSTONE_FG') == '1' else {}), **e}
    anders = {n: w for n, w in versuch_schalter(versuch, lage).items() if ist.get(n, w) != w}
    e.update(anders)
    e.update(SCHUTZ)
    e.update(lage.einmal('weiter', lambda: weiter(lage.orte.hybrid)))
    e.update(hanglog(lage, lauf))
    e.update(speedlog(lage))
    e.update(gesetzt or {})
    pruefen(e, konsole, wahl['frame_generation'])
    return e, dict(konsole=konsole, gesetzt=dict(gesetzt or {}), fassung=wahl['version'], innen=gerechnet(e, konsole), ausgabe=o.ausgabe(wahl), skaliert=o.ausgabe(wahl, o.skaliert_auf(wahl)), ersatz=len(ersatz),
                   eigene_shader='WINMAC_NATIVE_MSL' in bruecke, paket='WINMAC_DXIL_PACK' in e, titel='WINMAC_TITLE_PROFILE' in e,
                   korrekturen='WINMAC_CODE_FIXES' in e, tasten=len(tasten.eigene(tasten.lesen(lage.orte)[0])) if tasten.SCHALTER in e else 0, jeder_controller='WINMAC_NATIVE_PADS' in e, pad=controller.zusammen(controller.lesen(lage.orte)[0]) if controller.SCHALTER in e else '', versuch=versuch+('' if versuch_shader(versuch, lage.orte) else NOCH_NICHT) if anders else '', hanglog=mit_hanglog(e), speedlog=mit_speedlog(e),
                   fsr4_gemessen=messlauf.satz(lage.fsr4_gemessen()) if wahl['fsr4'] == 'on' else '')


# was pruefen ansieht: Das folgt aus der Wahl, und niemand stellt es von Hand (gesetzt.py)
VERLANGT = {'WINMAC_'+n for n in ('METALFX_FG', 'METALFX_FG_EXPLICIT', 'REDSTONE_FG', 'REDSTONE_ROOT', 'RENDER_AT', 'FRAME_HZ', 'FRAME_HZ_SHOWN', 'PICTURE_ASPECT', 'HDR', 'HDR_FG', 'OUTPUT', 'FSR4')}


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
    innen, takt, form = e.get('WINMAC_RENDER_AT'), e.get('WINMAC_FRAME_HZ'), dict(aspect=e.get('WINMAC_PICTURE_ASPECT', o.NORMAL))
    muss(form['aspect'] in o.FORMATE, 'There is no such picture format: %s.' % form['aspect'])
    muss(innen is not None or b >= o.kleinstes(form)[0] and h >= o.kleinstes(form)[1], o.im_format('The game would render below 1280 × 720', form)+' (%d × %d).' % (b, h))
    muss(innen is None or innen == '%dx%d' % (b, h) and (b, h) in o.format_von(form).innen.values(), 'The game cannot render at %s for this output.' % innen)
    muss(takt in (None, '40', '60', 'max'), 'There is no such frame rate: %s.' % takt)
    muss(e.get('WINMAC_FRAME_HZ_SHOWN', 'max') in [w.id for w in o.NACH_ID['frame_rate_shown'].werte], 'There is no such limit with frame generation.')
    muss('WINMAC_HDR' not in e or gewollt == 'off' or e.get('WINMAC_HDR_FG') == '1', 'Generated frames do not go with HDR.')
    aus = tuple(map(int, e['WINMAC_OUTPUT'].split('x')))
    muss(gewollt != 'redstone' or e.get('WINMAC_FSR4') == '412' and aus in [p for _, p in o.format_von(form).ausgabe.values()] and o.paar(aus, (b, h)) and
         e.get('WINMAC_REDSTONE_ROOT', '').startswith('/'), 'AMD Redstone only goes with FSR 4, and only at the output sizes HybridMac knows.')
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
    saetze += [satz for satz in [versuch_satz(lage, angaben) or versuch_beendet(lage.orte)] if satz]
    x = angaben['konsole'] == 'series-x'
    if lage.orte.da and not angaben['titel']:
        saetze.append('Without title notes (numbers from the game, not part of this project) '+(
            'the game uses its own upscaler with Series X, two faults of the game stay, and some speedups are off.' if x else
            'two faults of the game stay, and some speedups are off.')+' Setup can get the most important ones.')
    elif lage.orte.da and lage.orte.geholte_notizen:
        saetze.append('The title notes from Setup are only a part of the ones in my test drives: some speedups are off.')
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
