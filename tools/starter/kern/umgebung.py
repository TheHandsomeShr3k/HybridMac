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

from . import optionen as o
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
       'winmac_gpu::descriptor::metal=info,winmac_gpu::pipeline::dxil_pack=info,winmac_gpu::mips=info')
LOG_DAZU = (',winmac_gpu::thread_class=info,winmac_gpu::helpers=info,winmac_hle::modules=info,winmac_loader=info,'
            'winmac::run=info,winmac_gpu::descriptor=info')
LOG_TAKT = ',winmac_gpu::frame=info'       # nur mit einer anderen Bildrate als 30: Die Umgebung der Vorgabe bleibt, wie sie war
STILL = {'WINMAC_METAL_HITCH_MS': '500', 'WINMAC_M4_SLOW_CB_MS': '500', 'WINMAC_METAL_MEMLOG': '0', 'WINMAC_AUDIO_DIAG': '0'}
MITTEL = {'WINMAC_METAL_HITCH_MS': '50', 'WINMAC_M4_SLOW_CB_MS': '100', 'WINMAC_METAL_MEMLOG': '1', 'WINMAC_AUDIO_DIAG': '1',
          'WINMAC_AUDIO_WATCH': '1'}
# WINMAC_METAL_GPU_TIMES und WINMAC_M4_PASS_PROFILE gehoeren in keine Stufe: das eine umgeht Metal 4, das andere stoert die Messung.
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
    e = dict(WINMAC_OUTPUT='%dx%d' % o.AUSGABE[wahl['output']])
    if wahl['console'] == 's':
        # Series S skaliert selbst: "quality" laesst die Groesse des Spiels (zwei Drittel), "balanced" waere kleiner als 1280x720
        e.update(WINMAC_SERIES_X_TEMPORAL='0', WINMAC_TEST_SERIES_X_1440='0', WINMAC_UPSCALER_MODE='quality',
                 WINMAC_HUD_1080P='0', WINMAC_PRESENT_PLANE='0', WINMAC_PRESENT_COMPOSITE='1')
    else:
        neu = o.neue_groesse(wahl)
        e.update(WINMAC_SERIES_X_TEMPORAL='1', WINMAC_TEST_SERIES_X_1440=str(int(wahl['inner'] == '1472x828' and not neu)),
                 WINMAC_UPSCALER_MODE='quality' if wahl['inner'] == 'game' or neu else 'balanced', WINMAC_HUD_1080P='1')
        if neu:
            e['WINMAC_RENDER_AT'] = wahl['inner']
    return e


def zwischenbilder(wahl):
    """Beide Schalter stehen immer da, dazu, dass sie so gewollt sind (_EXPLICIT): Dann gilt die Wahl im Fenster vor einer alten Zeile in
    settings.ini (settings.rs, launch_pick). F10 im Spiel geht trotzdem, bis zum naechsten Start."""
    e = dict(WINMAC_METALFX_FG=str(int(wahl['frame_generation'] == 'on')), WINMAC_METALFX_FG_CLEAN=str(int(wahl['frame_generation_cleanup'] == 'on')))
    return dict(e, **{k+'_EXPLICIT': '1' for k in e})


def gerechnet(e, konsole):
    """Innere Groesse, nachgerechnet wie render_mode() in apps/winmac/src/hooks.rs, aus der fertigen Umgebung."""
    b, h = map(int, e['WINMAC_OUTPUT'].split('x'))
    art = e.get('WINMAC_UPSCALER_MODE', '').strip()
    if e.get('WINMAC_SERIES_X_TEMPORAL') == '1' and konsole == 'series-x' and e.get('WINMAC_FIDELITYFX_METALFX') == 'temporal':
        innen = o.INNEN.get(e.get('WINMAC_RENDER_AT'))
        if innen and (b, h) in o.AUSGABE.values() and o.paar((b, h), innen):
            return innen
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


def platz_dahinter(gb):
    """Leerer Speicher hinter Texturen mit 8 und 16 Bit je Punkt, in die Shader schreiben (metal/room.rs): Bis M4 kann die Karte dort hinter das Ende
    schreiben. '2' nimmt die Zwillinge der Schatten- und Tiefenbilder dazu und kostet mit ihnen rund 0,7 GB (gemessen), darum nur, wo es auch sonst keine
    Grenze gibt. '1' kostet etwa die Haelfte (gerechnet). Unter 24 GB ist selbst das zu viel: Dort bleibt es, wie es war."""
    return '2' if gb and gb > 32 else '1' if gb and gb >= 24 else '0'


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


def orte_eintragen(e, wahl, lage, lauf, bruecke):
    """Alles, was einen Ort auf diesem Mac nennt. Fehlt ein Ort, fehlt der Schalter."""
    orte, f = lage.orte, lage.orte.hybrid
    if f.wine:
        e['WINE'] = str(f.lader)
    if f.bruecke:
        e.update(WINEDLLPATH=str(f.bruecke), WINMAC_METAL_DLL=win(f.dll))
    if f.exe:
        e['WINMAC_BIN'] = str(f.exe)
    if orte.spiel:
        e['WINMAC_GAME_DIR'] = win(orte.spiel)
    if orte.msc:
        e['WINMAC_MSC_LIB'] = str(orte.msc)
    if orte.fsr4 and wahl['fsr4'] == 'on':
        e['WINMAC_FSR4_ROOT'] = str(orte.fsr4)
    if orte.paket_da():
        e['WINMAC_DXIL_PACK'] = win(orte.paket)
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


ALIAS = ('0', '1', '2')      # was WINMAC_M4_VIS_ALIAS kann (metal-bridge.sh, m4_vis_alias_now; docs/tuning.md)
MIT_BIT = ('2',)              # Werte fuer M3 und M4, mit denen ein Teil der Schranken das verdaechtige Bit noch traegt
# Setzt die Karte auf M3 und M4 auch ohne das Bit aus, kommt das dazu. Ob es hilft, weiss niemand. Die fuenf Werte sind auf einem M5 Pro so zusammen gefahren, auf M3 und M4 noch nie
VORSICHTIG = {
    'WINMAC_M4_RT_QUEUE2': '0',         # eine Warteschlange: Auf einem M3 Max brach macOS einen Auftrag ab, der als erster auf die zweite wartet. So einen gibt es dann nicht
    'WINMAC_M4_RT_NEBEN': '0',          # die Karte baut die Raytracing-Strukturen allein und zeichnet nicht daneben, wie im Original
    'WINMAC_M4_RT_TOPS': '0',           # zwischen zwei Bauten steht wieder jede Schranke, wie im Original
    'WINMAC_M4_RT_KETTE': '0',          # wirkt ohne die ersten beiden nicht und fuehrte nur Listen
    'WINMAC_METAL_BUF_HEAP_MB': '64'}   # so gross waren die Haufen fuer Puffer in allen Fahrten mit den vier darueber. Leer blieben im Mittel 0,22 GB, mit 32 sind es 0,16 (gemessen)


def alias_datei(orte):
    """Gibt es sie, steht darin, was jemand mit `starter.py alias` selbst gewaehlt hat. Sonst entscheidet der Chip."""
    return orte.ordner/'vis-alias'


def alias_gewaehlt(orte):
    try:
        wert = alias_datei(orte).read_text(encoding='utf-8').strip()
    except (OSError, ValueError):
        return None
    return wert if wert in ALIAS else None


def alias_aussetzer(orte, stufe=1):
    """Gibt es sie, hat die Karte mit dem Wert fuer M3 und M4 schon ausgesetzt, oder der Mac ging im Spiel aus (wache.py, ohne_alias). Dann gilt dort 0, bis
    `starter.py alias auto`. Die zweite Datei: Es geschah auch mit 0, und VORSICHTIG kommt dazu."""
    return orte.ordner/('vis-alias-dropout'+'-2'*(stufe == 2))


def aussetzer_stufe(orte):
    """Die zweite Datei zaehlt nur neben der ersten: Eine Fassung, die sie noch nicht kennt, laesst sie bei `alias auto` liegen."""
    return 0 if not alias_aussetzer(orte).exists() else 2 if alias_aussetzer(orte, 2).exists() else 1


def alias_stufe(lage):
    """Womit ein M3 oder M4 startet: 0 = der Wert fuer den Chip, 1 = ohne das Bit, 2 = dazu VORSICHTIG. 'own' = selbst gewaehlt, das geht immer vor. None = ein anderer Chip."""
    return 'own' if alias_gewaehlt(lage.orte) else aussetzer_stufe(lage.orte) if familie(lage) == 1009 else None


def stufe_text(stufe, schalter):
    """Fuer Protokoll und Bericht, damit man sofort sieht, womit gefahren wurde. '' = ein anderer Chip oder ein Log von frueher"""
    namen = 'WINMAC_M4_VIS_ALIAS', *(VORSICHTIG if stufe == 2 else ())
    return '' if stufe is None else '%s: %s' % ('chosen by hand' if stufe == 'own' else 'step %d of 2' % stufe, ', '.join('%s=%s' % (n, schalter[n]) for n in namen if n in schalter))


def bauen(wahl, lage, lauf=None):
    """(Umgebung, Angaben) fuer eine vollstaendige Wahl. Mit `lauf` (Ordner dieses Starts) ist sie startfertig."""
    wahl = o.fertig(wahl)
    konsole = 'series-s' if wahl['console'] == 's' else 'series-x'
    ich = pwd.getpwuid(os.getuid()).pw_name
    # LANG=C ohne LC_ALL: Wine nimmt dann die Sprache dieses Macs, und die Bruecke liest und schreibt Zahlen weiter mit Punkt. Mit LC_ALL=C waere
    # immer Englisch eingestellt. Das Wine-Profil zaehlt dafuer nicht, Wine traegt die Sprache bei jedem Start neu dort ein
    e = dict(GRUND['system'], USER=ich, LOGNAME=ich)
    e.update(GRUND['grund'])
    e.update(GRUND['umbauten'])
    if wahl['version'] == 'hybrid' and wahl['memory'] == 'on':
        for name, _, _, switch, _ in o.MEMORY:
            if wahl[name] == 'on':
                e[switch] = '1'
                if switch == 'WINMAC_METAL_TARGET_EVICT_ANY':
                    e['WINMAC_METAL_TARGET_EVICT'] = '1'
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
    bruecke = lage.einmal('zusatz', lambda: zusaetze(lage.orte))
    e.update(CONTROLLER[wahl['controller']], WINMAC_HOST_KEYS='1', WINMAC_MOUSE_PAD='1')     # neben dem Controller (WINMAC_ONE_PAD)
    if wahl['version'] == 'hybrid':
        if wahl['button_layout'] != 'xbox':
            e['WINMAC_BUTTON_LAYOUT'] = wahl['button_layout']
        if wahl['button_layout'] == 'playstation':
            e['WINMAC_PS_PROMPTS'] = '1'
    if wahl['display'] != 'window':
        e['WINMAC_FULLSCREEN'] = '1'
    e['MTL_HUD_ENABLED'], e['WINMAC_METAL_FPS_OVERLAY'] = ANZEIGE[wahl['hud']]
    stufe = wahl['log_level'] if wahl['log'] == 'on' else 'off'
    e.update(STUFEN[stufe])
    e['WINMAC_LOG'] = LOG+(LOG_DAZU if stufe in ('medium', 'high') else '')
    if wahl['frame_rate'] != '30':          # 30 verlangt das Spiel selbst, dafuer gibt es keinen Schalter
        e['WINMAC_FRAME_HZ'] = wahl['frame_rate']
        e['WINMAC_LOG'] += LOG_TAKT
    if wahl['hdr'] == 'on':                 # ohne das steht der Schalter gar nicht da: Die Umgebung bleibt, wie sie war
        e['WINMAC_HDR'] = '1'
    e['WINMAC_SHADER_HINWEIS'] = '1'        # kleine Mitteilung, solange Shader gebaut werden, statt eines ganzen Bildschirms
    vorsicht = alias_stufe(lage)
    if familie(lage):
        e['WINMAC_METAL_GPU_FAMILY'] = str(familie(lage))
        if familie(lage) < 1010:            # Apple 7 bis 9 behalten die Grenzpruefung in den Shadern. Auf M3 und M4 darf man sie herausnehmen
            e['WINMAC_METAL_BOUNDS'] = '0' if wahl['m5_shaders'] == 'on' else '1'
            e.setdefault('WINMAC_METAL_ATOMIC_ROOM', platz_dahinter(lage.geraet.get('ram_gib')))
        if familie(lage) == 1009:
            # M3 und M4 leeren die Zwischenspeicher der Karte nur noch, wo Speicher zwei Adressen haben kann. Auf M3 Max und M4 Max stand die Karte nach ein paar
            # Minuten still, auf dem M5 haben wir das nie gesehen. Dass es daran liegt, ist ein Verdacht und nicht bewiesen, darum bleiben alle anderen Chips bei 1
            e['WINMAC_M4_VIS_ALIAS'] = '0' if vorsicht in (1, 2) else '2'
            if vorsicht == 2:
                e.update({n: w for n, w in VORSICHTIG.items() if n in e})       # ohne Strahlen fehlen die ersten vier
    e['WINMAC_M4_VIS_ALIAS'] = alias_gewaehlt(lage.orte) or e['WINMAC_M4_VIS_ALIAS']
    orte_eintragen(e, wahl, lage, lauf, bruecke)
    e.update(zwischenbilder(wahl))
    e.update(SCHUTZ)
    e.update(lage.einmal('weiter', lambda: weiter(lage.orte.hybrid)))
    pruefen(e, konsole, wahl['frame_generation'] == 'on')
    return e, dict(konsole=konsole, fassung=wahl['version'], innen=gerechnet(e, konsole), ausgabe=o.AUSGABE[wahl['output']], ersatz=len(ersatz),
                   eigene_shader='WINMAC_NATIVE_MSL' in bruecke, paket='WINMAC_DXIL_PACK' in e, titel='WINMAC_TITLE_PROFILE' in e,
                   korrekturen='WINMAC_CODE_FIXES' in e, jeder_controller='WINMAC_NATIVE_PADS' in e, vorsicht=vorsicht)


def pruefen(e, konsole, zwischenbilder_gewollt=False):
    """Letzte Pruefung vor dem Start, unabhaengig davon, wie die Umgebung entstanden ist."""
    def muss(ok, was):
        if not ok:
            raise ValueError(was)
    muss(all(isinstance(k, str) and isinstance(v, str) and '\0' not in v for k, v in e.items()), 'The environment is not valid.')
    muss(all(e.get(k) == v for k, v in SCHUTZ.items()), 'The hang protection is not on.')
    muss(e.get('WINMAC_METALFX_FG') == str(int(zwischenbilder_gewollt)) and e.get('WINMAC_METALFX_FG_EXPLICIT') == '1',
         'Generated frames are not switched the way you chose.')
    b, h = gerechnet(e, konsole)
    muss(b >= o.KLEINSTES_BILD[0] and h >= o.KLEINSTES_BILD[1], 'The game would render below 1280 × 720 (%d × %d).' % (b, h))
    innen, takt = e.get('WINMAC_RENDER_AT'), e.get('WINMAC_FRAME_HZ')
    muss(innen is None or o.INNEN.get(innen) == (b, h), 'The game cannot render at %s for this output.' % innen)
    muss(takt in (None, '40', '60', 'max'), 'There is no such frame rate: %s.' % takt)
    muss(takt is None or not zwischenbilder_gewollt, 'Generated frames only go with a frame rate of 30.')
    muss('WINMAC_HDR' not in e or not zwischenbilder_gewollt, 'Generated frames do not go with HDR.')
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
    if angaben['vorsicht'] == 'own':
        saetze.append('You have set WINMAC_M4_VIS_ALIAS to %s yourself. "./Start.command alias auto" goes back to what this Mac gets.' % alias_gewaehlt(lage.orte))
    elif angaben['vorsicht']:
        saetze.append('The graphics chip dropped out on this Mac before, or a session was cut off, so the game now starts with WINMAC_M4_VIS_ALIAS=0%s. Parts of '
                      'the picture may flicker. "./Start.command alias auto" goes back.' % (
                          ' and, because it happened again, with our most careful settings. With ray tracing they cost some speed' if angaben['vorsicht'] == 2 else ''))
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
        saetze.append('Without the packed shader file of our test drives. That costs a little memory.')
    if lage.orte.da and angaben['jeder_controller'] and lage.einmal('nur_dualsense', lage.orte.hybrid.nur_dualsense):
        saetze.append('With the choice "Controller" the version in use takes a DualSense only. For another one choose "Controller through Wine", or run Setup once.')
    return saetze
