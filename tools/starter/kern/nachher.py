# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Nach dem Spiel: Bildrate, was das Protokoll über die gewählten Optionen beweist, und der Blick auf die Karte nach einem
Hänger. Eine Einstellung zu verlangen beweist nicht, dass sie gewirkt hat; deshalb wird hier nachgesehen."""
import heapq
import mmap
import re
import statistics
import time

from . import haengt, optionen as o, rohlog, wache

FARBE = re.compile(rb'\x1b\[[0-9;]*m')
FERTIG = re.compile(rb'(?m)^(?:GPUCLOCK p \d+ \d+ \d+ (\d+) |'+b'|'.join(map(re.escape, rohlog.LUECKEN))+rb')')
ERZEUGT = re.compile(rb'(?m)^GPUCLOCK g ')      # Zwischenbilder (Frame generation), nie Teil der Bildrate
KEIN_HDR = re.compile(rb'(?m)^winmac_metal: HDR: off, (.+)$')
REDSTONE = b'winmac_metal: first Redstone '       # so beginnt die Zeile der Bruecke, wenn das erste Zwischenbild von AMDs Verfahren fertig ist
KEINES = re.compile(rb'(?m)^winmac_metal: frame generation makes no frame: (.+)$')
AUFTRAG = re.compile(rb'(?m)^GPUCLOCK (\w) \d+ \d+ (\d+) (\d+) \d+ 1$')
FENSTER, VORRAT = 10*10**9, 256


def bildrate(protokoll, ab=wache.GELADEN):
    """Bilder je Sekunde aus den Zeilen, die die Brücke zu jedem Bild schreibt, ab dem Bild, an dem die Welt geladen ist.
    Gemessen am 24.12.2026 an zwei Fahrten: gleicher Mittelwert wie die echten Anzeigezeiten (26,53 und 26,31).
    Erzeugte Bilder zaehlen nicht mit, `erzeugt` sagt, wie viele in derselben Zeit dazukamen."""
    with protokoll.open('rb') as h:
        if not h.seek(0, 2):
            return {}
        with mmap.mmap(h.fileno(), 0, access=mmap.ACCESS_READ) as m:
            stellen = [(int(x[1] or 0), x.start()) for x in FERTIG.finditer(m)][ab:]      # 0 = hier fehlt ein Stueck
            fertig = [zeit for zeit, _ in stellen]
            erzeugt = sum(1 for _ in ERZEUGT.finditer(m, stellen[0][1])) if stellen else 0
    abstand = sorted(b-a for a, b in zip(fertig, fertig[1:]) if b > a > 0)
    if len(abstand) < 300:
        return {}
    ms = lambda anteil: round(abstand[int((len(abstand)-1)*anteil)]/1e6, 1)
    return dict(bilder=len(abstand), sekunden=round(sum(abstand)/1e9), fps=round(len(abstand)/(sum(abstand)/1e9), 2),
                median_ms=ms(.5), p95_ms=ms(.95), p99_ms=ms(.99), erzeugt=erzeugt, erzeugt_fps=round(erzeugt/(sum(abstand)/1e9), 2))


def auftraege(protokoll):
    """Jede Arbeit der Grafikkarte: (Anfang, Ende, ist es die Ausgabe eines Bildes?), nach dem Anfang geordnet. Im Protokoll stehen sie nach dem Ende."""
    with protokoll.open('rb') as h:
        if not h.seek(0, 2):
            return
        with mmap.mmap(h.fileno(), 0, access=mmap.ACCESS_READ) as m:
            vorrat = []
            for x in AUFTRAG.finditer(m):
                a = int(x[2]), int(x[3]), x[1] == b'p'
                if a[1] > a[0] > 0:
                    if len(vorrat) < VORRAT:
                        heapq.heappush(vorrat, a)
                    else:
                        yield heapq.heappushpop(vorrat, a)
            yield from sorted(vorrat)


def gebremst(liste):
    """Brauchte die Grafikkarte irgendwann fuer dieselbe Arbeit viel laenger als sonst? {} = nein, sonst {ab_s, mal}. Massstab ist die Ausgabe des Bildes: 30 s
    am Stueck mindestens 1,6-mal so lang wie im besten Fenster, und das ganze Bild mindestens 1,4-mal, beides in etwa gleichem Mass. Sonst liegt es an etwas
    anderem: an Zwischenbildern (F10), einem groesseren Fenster oder einem zweiten Programm auf der Karte. Es zaehlen nur Fenster von 10 s, in denen sie zu
    80 % beschaeftigt war: Beim Laden und im Menue taktet sie immer herunter. Nachgesehen an 15 Fahrten: keine falsche Meldung."""
    fenster, bis, null = {}, 0, None
    for von, ende, ausgabe in liste:
        null = von if null is None else null
        f = fenster.setdefault((von-null)//FENSTER, [0, []])
        f[0] += max(0, ende-max(von, bis))
        bis = max(bis, ende)
        if ausgabe:
            f[1].append(ende-von)
    aus = ganz = None
    reihe = 0
    for nr in range(max(fenster, default=-1)+1):
        voll, dauer = fenster.get(nr, (0, ()))      # wo ein langes Protokoll gekuerzt ist, fehlen Fenster: Dort beginnt die Reihe neu
        if voll < .8*FENSTER or len(dauer) < 10:
            reihe = 0
            continue
        x, y = statistics.median(dauer), voll/len(dauer)
        aus, ganz = min(aus or x, x), min(ganz or y, y)
        reihe = reihe+1 if x >= 1.6*aus and y >= 1.4*ganz and x/aus < 1.5*y/ganz else 0
        if reihe == 3:
            return dict(ab_s=(nr-2)*FENSTER//10**9, mal=round(x/aus, 1))
    return {}


def belege(protokoll, wahl):
    """Was das Protokoll sagt: ({Option: True | False}, {Angaben}). Optionen ohne eigene Zeile fehlen."""
    ja, mehr = {}, {}
    with protokoll.open('rb') as h:
        if not h.seek(0, 2):
            return ja, mehr
        with mmap.mmap(h.fileno(), 0, access=mmap.ACCESS_READ) as m:
            da = lambda text: m.find(text) >= 0
            konsole = re.search(rb'(?m)^console        (.+)$', m)
            if konsole:
                ja['console'] = konsole[1].strip().endswith(b'Series S' if wahl['console'] == 's' else b'Series X')
            aus = re.search(rb"(?m)^resolution     on: the title's output is (\d+)x(\d+)", m)
            ja['output'] = bool(aus) and tuple(map(int, aus.groups())) == o.AUSGABE[wahl['output']]
            fsr = re.search(rb'first FSR 4 frame encoded[^\n]*? (\d+)x(\d+) -> (\d+)x(\d+)', m)
            mfx = re.search(rb'MetalFX temporal scaler created (\d+)x(\d+) -> (\d+)x(\d+)', m)
            mehr['skalierer'] = 'FSR 4' if fsr else 'MetalFX' if mfx else 'game'
            ja['fsr4'] = bool(fsr) == (wahl['fsr4'] == 'on')
            bild = fsr or mfx
            if bild:
                b, h_ = int(bild[1]), int(bild[2])
                mehr['innen'] = [b, h_]
                mehr['zu_klein'] = (b < o.KLEINSTES_BILD[0] or h_ < o.KLEINSTES_BILD[1]) and wahl['inner'] != '%dx%d' % (b, h_)
                ja['inner'] = not mehr['zu_klein'] if wahl['inner'] == 'game' else wahl['inner'] == '%dx%d' % (b, h_)
            if wahl['frame_rate'] != '30' and (o.echte_bilder(wahl) or 99) > 30:        # die Grenze steigt erst, wenn die Welt da ist (frame.rs)
                ja['frame_rate'] = da(b'frame interval raised')
            if wahl['frame_generation'] != 'off':       # aus gewaehlt und mit F10 angeschaltet ist kein Fehler
                ja['frame_generation'] = bool(ERZEUGT.search(m)) and (wahl['frame_generation'] == 'on' or da(REDSTONE))      # 'on' ist MetalFX
                keines = KEINES.search(m)
                mehr['keine_zwischenbilder'] = keines[1].decode('utf-8', 'replace').strip()[:200] if keines and not ja['frame_generation'] else ''
                if wahl.get('frame_rate_shown', 'max') != 'max':
                    ja['frame_rate_shown'] = da(b'real and made pictures together have a limit')
            if wahl.get('anti_lag') == 'on' and (da(b'winmac_metal: anti-lag on:') or da(b'\nGPUCLOCK p 300 ')):      # die erste Zeile kommt 5 s nach dem ersten Bild
                ja['anti_lag'] = da(b'winmac_metal: anti-lag on:')
            if wahl.get('hdr') == 'on':                 # ein Protokoll einer frueheren Fassung kennt die Option nicht
                nein, an = KEIN_HDR.findall(m), da(b'winmac_metal: HDR: the window takes linear light')
                if an or not nein or not nein[-1].startswith(b'the screen '):       # HDR ist von sich aus an. Zeigt es der Schirm nicht, ist das kein Fehler
                    ja['hdr'] = an
                    mehr['kein_hdr'] = '' if an else nein[-1].decode('utf-8', 'replace').strip()[:200] if nein else 'the game kept its usual picture'
                mehr['hdr_gesagt'] = da(b'notice: HDR is on')
            mehr['metalfx_ohne_signatur'] = da(b'MetalFX temporal upscaling is off and spatial is used')
            strahlen = da(b'WINMAC_METAL_RT=only: Metal acceleration structures are built') and da(b'metal rt: builds: bottom ')
            ja['raytracing'] = strahlen if wahl['raytracing'] == 'on' else not strahlen
            weit = re.search(rb'(?m)^draw distance  the world detail scale is held at ([\d.]+) ', m)
            ja['draw_distance'] = float(weit[1]) == wahl['draw_distance'] if weit else wahl['draw_distance'] == 1.0
            dichte = re.search(rb'(?m)^population     crowd density ([^,]+), traffic density (\S+) ', m)
            for name, nr in (('pedestrians', 1), ('traffic', 2)):
                try:
                    ja[name] = bool(dichte) and abs(float(dichte[nr])-wahl[name]) < 1e-4
                except ValueError:      # "1, its hooks not placed"
                    ja[name] = False
            # Die zweite Zeile steht in aelteren Protokollen, auch wenn es kein DualSense war, und im Programm noch ohne WINMAC_NATIVE_PADS=any
            ja['controller'] = any(map(da, (b'controller: the native way alone', b'controller: the native DualSense alone') if wahl['controller'] == 'dualsense' else
                                       (b'controller: XInput alone',)))
            frueh = re.search(rb'title pipelines to start early [^\n]{0,60}?(\d+)\s*\n', FARBE.sub(b'', m[:16*2**20]))
            mehr['frueh_gestartet'] = int(frueh[1]) if frueh else 0
            if wahl['prewarmed'] == 'on':
                ja['prewarmed'] = mehr['frueh_gestartet'] > 0
            if wahl.get('m5_shaders') == 'on':          # mit den Pruefungen in den Shadern stuende hier "suppressed" (mac_switches.rs)
                ja['m5_shaders'] = da(b'WINMAC_M5_WIDE_WINDOW: coalescing')
            mehr['schutz'] = da(b'winmac_metal: Waechter an: WINMAC_M4_RESID_WARTEN=5, Flugschreiber an, Notbremse nach 6 s')
            mehr['titel'] = not da(b'no [series_x_temporal] in a title profile')
            mehr['paket_offen'] = da(b'DXIL pack opened')
            mehr['fehler_karte'] = bool(wache.KARTE.search(m))
            mehr['absturz_programm'] = bool(re.search(rb'panicked at|OPT-FALLBACK', m))
            mehr['bytes'] = len(m)
    return ja, mehr


def letzte_zeilen(protokoll, menge=6):
    """Das Ende des Protokolls ohne die Zeilen der laufenden Messung, für einen Start, der gleich wieder zu war."""
    try:
        with protokoll.open('rb') as h:
            h.seek(max(0, h.seek(0, 2)-2**17))
            zeilen = FARBE.sub(b'', h.read()).decode('utf-8', 'replace').splitlines()
    except OSError:
        return []
    return [z[:240] for z in zeilen if z.strip() and not z.startswith(('GPUCLOCK', 'GPUTIME'))][-menge:]


def nach_haenger(run, seit, grund, weg=False, last=haengt.auslastung, pause=1, blicke=8):
    """Blick auf die Karte. `weg`: Vom Spiel läuft nichts mehr, und es gilt Nachsicht (WINMAC_M4_WEITER). Dann darf man wieder starten, sobald die Karte ruhig
    ist. Sonst ist der Blick nur für das Protokoll, und es bleibt bis zum Mac-Neustart gesperrt."""
    zusatz, ruhig, w = '', 0, -1
    try:
        if re.search(rb'command buffer \d* ?failed|failed: code|Metal 4 GPU error', (run/'Spiel.log').read_bytes()):
            zusatz = 'it reported an error before'
    except OSError:
        pass
    for _ in range(blicke):
        w = last()
        ruhig = ruhig+1 if 0 <= w < 50 else 0
        if ruhig >= 3:
            break
        time.sleep(pause)
    if ruhig < 3:
        zusatz = 'it is still busy' if w >= 50 else 'its state is not readable'
    if wache.kartenberichte(run, seit):
        zusatz = 'macOS recorded a crash of the graphics chip'
    gesperrt = not weg or ruhig < 3
    try:
        with (run/'Wache.txt').open('a', encoding='utf-8') as h:
            h.write('Look at the graphics chip afterwards: %s. The game %s.\n' % (
                zusatz or 'it is idle again', 'stays locked until the Mac is restarted' if gesperrt else 'can be started again, the chip is idle'))
    except OSError:
        pass
    return dict(zeile=grund, frei=not zusatz, grund=zusatz, gesperrt=gesperrt)
