# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Nach dem Spiel: Bildrate, was das Protokoll über die gewählten Optionen beweist, und der Blick auf die Karte nach einem
Hänger. Eine Einstellung zu verlangen beweist nicht, dass sie gewirkt hat; deshalb wird hier nachgesehen."""
import collections
import contextlib
import heapq
import mmap
import re
import statistics
import time

from . import haengt, karte_voll, lesefehler, optionen as o, rohlog, wache, zweimal
from .orte import HOLEN, NOTIZEN

FARBE = re.compile(rb'\x1b\[[0-9;]*m')
# Nur was gut endete (die 1): Was die Karte verlor, war nie zu sehen (protokoll.py). g: Zwischenbilder (Frame generation), nie Teil der Bildrate
# GPUFRAME: ein Bild aus der Mitte einer langen Sitzung, das schon waehrend des Spiels gerechnet wurde (mitte.py)
FERTIG = re.compile(rb'(?m)^(?:GPUCLOCK p (\d+) \d+ \d+ (\d+) \d+ 1$|GPUCLOCK (g) \d+ \d+ \d+ \d+ \d+ 1$|GPUFRAME (\d+) (\d+) \d+ \d+ \d+ (\d+) (\d+) \d+$|'+b'|'.join(map(re.escape, rohlog.LUECKEN))+rb')')
ERZEUGT = re.compile(rb'(?m)^GPUCLOCK g ')
JEDER = re.compile(rb'(?m)^GPUCLOCK \w (\d+) \d+ [1-9]')          # jeder Auftrag, der auf der Karte lief, mit seinem Bild
KEIN_HDR = re.compile(rb'(?m)^winmac_metal: HDR: off, (.+)$')
REDSTONE = b'winmac_metal: first Redstone '       # so beginnt die Zeile der Bruecke, wenn das erste Zwischenbild von AMDs Verfahren fertig ist
# Ob AMDs Netze auf der Neural Engine rechneten, und warum nicht (mehr): Sie sagt es beim Oeffnen, und wenn die Grafikkarte es wieder uebernimmt (redstone-glue.h, redstone-turn.h)
NEURAL = b', both networks on the Neural Engine)'
GEFRAGT = b"winmac_metal: AMD Redstone's networks for "       # diese Zeile schreibt sie immer, wenn der Schalter an ist. Fehlt sie, hat schon der Start gesagt, warum (lauf.py, neural_bereiten)
KEIN_NEURAL = re.compile(rb'(?m)^winmac_metal: (?:AMD Redstone\'s networks for \d+x\d+ stay on the graphics chip|AMD Redstone computes on the graphics chip again, for good): (.+)$')
# 3× und 4×: Diese Zeile kommt mit dem ersten Bild, neben dem mehr gehen (fg-row.h). Die andere sagt, warum es fuer die ganze Sitzung bei einem bleibt (metal-bridge.sh, fg_most). Einen
# ihrer Gruende sagt sie auch, sobald MetalFX die Bilder macht: weil es jemand mit F10 waehlte oder weil es einspringt (STATT). Das ist kein Fehler von Redstone und zaehlt hier nicht
MEHRERE = b" pictures for each of the title's, where the screen has room for them (WINMAC_FG_PICTURES)"
NUR_EINES = re.compile(rb'(?m)^winmac_metal: WINMAC_FG_PICTURES=\d: one made picture ahead of each real one all the same: (?!only AMD Redstone makes more$)(.+)$')
KEINES = re.compile(rb'(?m)^winmac_metal: frame generation makes no frame: (.+)$')
STATT = re.compile(rb'(?m)^winmac_metal: frame generation by MetalFX in place of AMD Redstone: (.+)$')      # fg-instead.h
# Warum ein anderes Bildformat als 16:9 nicht ging (resolution.rs, left_out). Dann laeuft alles in 16:9 weiter, in den Groessen derselben Stufe
FORMAT_WEG = re.compile(rb'(?m)^picture shape  left out, the picture is 16:9[^:\n]*: (.+) \(WINMAC_\w+\)\s*$')
# Wie MetalFX hochrechnete: im Auftrag des Bildes oder in einem eigenen daneben (WINMAC_METALFX_DIRECT). Die Worte dazu sind die der Option "Experimental faster MetalFX"
WEG = re.compile(rb'(?m)^winmac_metal: MetalFX temporal scaler created [^\n]* way=(inside|beside)\)$')
WEGE = {b'inside': 'inside each frame', b'beside': 'beside each frame'}
# Welchen Hochrechner jemand unter F10 waehlte: Beim Start steht es in der Zeile der gemerkten Einstellungen, danach in jeder des Menues (settings.rs, menu.rs). Die beiden hier
# rechnen ohne FSR 4 und ohne MetalFX "temporal". Die letzte Zeile schreibt die Bruecke nur, waehrend eines von diesen hochrechnet (cloud_picture)
GEWAEHLT = re.compile(rb'(?m)^settings       (?:menu: upscaler .+? -> (.+?), at once; |[^\n]+?\.ini: \d+ of \d+ options set: (?:[^\n]*, )?upscaler=(\w+))')
ANDERE = {b'spatial': 'MetalFX spatial', b'bilinear': 'bilinear'}
ZEITLICH = b"winmac_metal: WINMAC_CLOUD_MOTION: the clouds' own motion went to the upscaler in "
# Wie die Bruecke das fertige Bild zeigt (picture_follow). Bis zur Welt und beim Laden sind Balken richtig, denn die Bilder dafuer hat das Spiel nur in 16:9: Diese Zeilen enden mit
# "until the world comes" oder "while the title loads" und zaehlen nicht
GEZEIGT = re.compile(rb'(?m)^winmac_metal: picture shape: picture \d+x\d+, interface \d+x\d+, shown in (\d+:\d+)$')
AUFTRAG = re.compile(rb'(?m)^GPU(?:CLOCK (?:(\w) \d+ \d+ (\d+) (\d+) \d+ 1|mfx \d+ \d+ (\d+) (\d+) \d+)|FRAME \d+ (\d+) \d+ (\d+) \d+ \d+ \d+ (\d+))$')       # mfx: MetalFX' Hochrechnen, Arbeit der Karte, aber fuer JEDER kein Auftrag
FENSTER, VORRAT = 10*10**9, 256
HEISS = 2       # so sagt macOS, dass es den Mac bremst (thermal in ram.tsv: 0 alles gut, 1 warm)


def bildrate(protokoll, ab=wache.GELADEN):
    """Bilder je Sekunde aus den Zeilen, die die Brücke zu jedem Bild schreibt, ab dem Bild, an dem die Welt geladen ist, und nur in ihr: Menues zaehlen nicht
    (bericht.in_der_welt). {} = keine 300 davon. Gemessen am 24.12.2026 an zwei Fahrten: gleicher Mittelwert wie die echten Anzeigezeiten (26,53 und 26,31).
    Erzeugte Bilder zaehlen nicht mit, `erzeugt` sagt, wie viele in derselben Zeit dazukamen."""
    with protokoll.open('rb') as h:
        if not h.seek(0, 2):
            return {}
        with mmap.mmap(h.fileno(), 0, access=mmap.ACCESS_READ) as m:
            menge, stellen, dazu = collections.Counter(int(x[1]) for x in JEDER.finditer(m)), [], 0
            for x in FERTIG.finditer(m):
                if x[3]:
                    dazu += 1
                elif x[4]:      # die letzten drei vor der Mitte stehen schon einzeln da
                    if not stellen or int(x[5]) > stellen[-1][0]:
                        stellen.append((int(x[5]), int(x[6]) >= wache.WELT, int(x[7])))
                        dazu = 0
                else:           # (fertig, in der Welt?, Zwischenbilder davor), fertig 0 = hier fehlt ein Stueck
                    stellen.append((int(x[2] or 0), menge[int(x[1] or 0)] >= wache.WELT, dazu))
                    dazu = 0
    paare = [(b[0]-a[0], b[2]) for a, b in zip(stellen[ab:], stellen[ab+1:]) if b[0] > a[0] > 0 and a[1] and b[1]]
    abstand, erzeugt = sorted(x for x, _ in paare), sum(x for _, x in paare)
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
            vorrat, bis = [], 0
            for x in AUFTRAG.finditer(m):
                if x[6]:        # Ein Bild aus der Mitte: wie lange die Karte daran rechnete, am Stueck bis zu seinem Ende, und seine Ausgabe
                    ende = int(x[6])
                    liste = [(ende-int(x[7]), ende, False), (int(x[8]), ende, True)]*(ende > bis)
                else:
                    liste = [(int(x[2] or x[4]), int(x[3] or x[5]), x[1] == b'p')]
                    bis = max(bis, liste[0][1]*liste[0][2])
                for a in liste:
                    if a[1] > a[0] > 0:
                        if len(vorrat) < VORRAT:
                            heapq.heappush(vorrat, a)
                        else:
                            yield heapq.heappushpop(vorrat, a)
            yield from sorted(vorrat)


def gebremst(liste, takte=(), hitze=()):
    """Brauchte die Grafikkarte irgendwann fuer dieselbe Arbeit viel laenger als sonst? {} = nein, sonst {ab_s, mal}. Massstab ist die Ausgabe des Bildes: 30 s
    am Stueck mindestens 1,6-mal so lang wie im besten Fenster, und das ganze Bild mindestens 1,4-mal, beides in etwa gleichem Mass. Sonst liegt es an etwas
    anderem: an Zwischenbildern (F10), einem groesseren Fenster oder einem zweiten Programm auf der Karte. Es zaehlen nur Fenster von 10 s, in denen sie zu
    80 % beschaeftigt war: Beim Laden und im Menue taktet sie immer herunter.
    Das allein genuegt nicht: Ein Spieler las es nach zwei Stunden, in denen seine Karte keinen Augenblick langsamer taktete. Nur ihre Arbeit war eine andere
    geworden. Darum muss ihr Takt den groessten Teil davon erklaeren (`takte`: Zeit in ns, MHz; ab der Stufe Medium). Kennt ihn niemand, muss macOS in der Zeit
    selbst sagen, dass der Mac zu heiss ist (`hitze`: Zeit in ns, Stufe), sonst bleibt es ungesagt."""
    fenster, bis, null = {}, 0, None
    for von, ende, ausgabe in liste:
        null = von if null is None else null
        f = fenster.setdefault((von-null)//FENSTER, [0, []])
        f[0] += max(0, ende-max(von, bis))
        bis = max(bis, ende)
        if ausgabe:
            f[1].append(ende-von)
    je = {}         # Fenster: (Takte, Hitze)
    for art, werte in enumerate((takte, hitze) if null else ()):
        for zeit, wert in werte:
            je.setdefault((zeit-null)//FENSTER, ([], []))[art].append(wert)

    def mitte(art, *nummern):
        w = [w for nr in nummern for w in je.get(nr, ((), ()))[art]]
        return statistics.median(w) if w else 0

    def am_takt(nr, mal):
        """Taktete die Karte in den drei Fenstern bis nr um so viel langsamer als im besten, dass es davon `mal` so lange dauern kann?"""
        damals, jetzt = mitte(0, bestes), mitte(0, nr-2, nr-1, nr)
        return damals >= .75*mal*jetzt if damals and jetzt else mitte(1, nr-2, nr-1, nr) >= HEISS

    aus = ganz = bestes = None
    reihe = 0
    for nr in range(max(fenster, default=-1)+1):
        voll, dauer = fenster.get(nr, (0, ()))      # wo ein langes Protokoll gekuerzt ist, fehlen Fenster: Dort beginnt die Reihe neu
        if voll < .8*FENSTER or len(dauer) < 10:
            reihe = 0
            continue
        x, y = statistics.median(dauer), voll/len(dauer)
        if aus is None or x < aus:
            aus, bestes = x, nr
        ganz = min(ganz or y, y)
        reihe = reihe+1 if x >= 1.6*aus and y >= 1.4*ganz and x/aus < 1.5*y/ganz else 0
        if reihe >= 3 and am_takt(nr, x/aus):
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
            if not o.normal(wahl):
                weg = FORMAT_WEG.search(m)
                ja['aspect'] = not weg and da(b'\npicture shape %s on: ' % wahl['aspect'].encode()) and GEZEIGT.findall(m)[-1:] != [b'16:9']        # wer die Welt nie sah, hat keine solche Zeile
                if weg:         # ab hier zaehlt, was stattdessen laeuft
                    wahl = dict(wahl, inner=o.innen_stufe(wahl), aspect=o.NORMAL)
                    mehr.update(format_weg=weg[1].decode('utf-8', 'replace')[:200], ausgabe=o.ausgabe(wahl), skaliert=o.ausgabe(wahl, o.skaliert_auf(wahl)))
            aus = re.search(rb"(?m)^resolution     on: the title's output is (\d+)x(\d+)", m)
            ja['output'] = bool(aus) and tuple(map(int, aus.groups())) == o.ausgabe(wahl, o.skaliert_auf(wahl))
            fsr = re.search(rb'first FSR 4 frame encoded[^\n]*? (\d+)x(\d+) -> (\d+)x(\d+)', m)
            mfx = re.search(rb'MetalFX temporal scaler created (\d+)x(\d+) -> (\d+)x(\d+)', m)
            # Es zaehlt der letzte. Rechnete nach der letzten Wahl doch wieder ein anderer, fehlt dem Protokoll die Zeile, mit der jemand zurueckging
            letzte = collections.deque(GEWAEHLT.finditer(m), 1)
            anderer = ANDERE.get(letzte[0][1] or letzte[0][2]) if letzte and m.find(ZEITLICH, letzte[0].end()) < 0 else None
            mehr['skalierer'] = anderer or ('FSR 4' if fsr else 'MetalFX' if mfx else 'game')
            # Wechselt der Weg mitten im Spiel, legt die Bruecke einen neuen an und sagt es wieder. Mit FSR 4 traegt er nur dessen Angaben und rechnet nicht
            mehr['skalierer_weg'] = '' if fsr or anderer else ', then '.join(WEGE[w] for w in dict.fromkeys(WEG.findall(m)))
            ja['fsr4'] = bool(fsr) == (wahl['fsr4'] == 'on')
            if wahl.get('metalfx_direct') == 'on' and mfx and not fsr:       # der letzte Weg zaehlt: Nach Aussetzern geht die Bruecke auf den anderen zurueck, und macOS kann ihn verweigern
                ja['metalfx_direct'] = WEG.findall(m)[-1:] == [b'inside']
            bild = fsr or mfx
            if bild:
                b, h_ = int(bild[1]), int(bild[2])
                mehr['innen'] = [b, h_]
                gewollt = min(o.kleinstes(wahl), o.format_von(wahl).innen.get(wahl['inner'], o.kleinstes(wahl)))      # darunter nur, wenn jemand es so gewaehlt hat
                mehr['zu_klein'] = b < gewollt[0] or h_ < gewollt[1]
                ja['inner'] = not mehr['zu_klein'] if wahl['inner'] == 'game' else o.groesse(wahl)[1] == (b, h_)
            if wahl['frame_rate'] != '30' and (o.echte_bilder(wahl) or 99) > 30:        # die Grenze steigt erst, wenn die Welt da ist (frame.rs)
                ja['frame_rate'] = da(b'frame interval raised')
            if wahl['frame_generation'] != 'off':       # aus gewaehlt und mit F10 angeschaltet ist kein Fehler
                ja['frame_generation'] = bool(ERZEUGT.search(m)) and (wahl['frame_generation'] == 'on' or da(REDSTONE))      # 'on' ist MetalFX
                grund = lambda zeile: zeile[1].decode('utf-8', 'replace').strip()[:200] if zeile else ''
                mehr['keine_zwischenbilder'] = '' if ja['frame_generation'] else grund(KEINES.search(m))
                mehr['statt_redstone'] = grund(STATT.search(m)) if wahl['frame_generation'] == 'redstone' and ERZEUGT.search(m) else ''
                if (wahl['frame_generation'], wahl.get('redstone_neural')) == ('redstone', 'on') and da(REDSTONE) and da(GEFRAGT):
                    mehr['kein_neural'] = (KEIN_NEURAL.findall(m) or [b''])[-1].decode('utf-8', 'replace').strip()[:200]
                    ja['redstone_neural'] = da(NEURAL) and not mehr['kein_neural']
                if o.vielfaches(wahl) > 2 and da(REDSTONE):
                    mehr['nur_eines'] = grund(NUR_EINES.search(m))
                    ja['frame_multiplier'] = da(MEHRERE) and not mehr['nur_eines']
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
            nein = not bild and re.search(rb'MetalFX temporal scaler refused (\d+)x(\d+) -> (\d+)x(\d+)', m)      # ohne den rechnet auch FSR 4 nicht
            mehr['verweigert'] = [int(x) for x in nein.groups()] if nein else []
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
            mehr['karte_voll'] = da(karte_voll.ZEILE)
            mehr['dateien'] = lesefehler.gezaehlt(m, FARBE)
            mehr['zweimal'] = zweimal.gezaehlt(m, FARBE)
            mehr['fallen'] = len(re.findall(rb'the title goes on \(WINMAC_TRAP_RETURNS\)', m))
            mehr['absturz_programm'] = bool(re.search(rb'panicked at|OPT-FALLBACK', m))
            mehr['bytes'] = len(m)
    return ja, mehr


def format_satz(wahl, grund):
    """Warum das Bild in dieser Sitzung 16:9 blieb, in einfachen Worten, und dahinter, was das Programm dazu sagte. `grund`: die Worte aus shape.rs, resolution.rs und hooks.rs"""
    if 'in a title profile' in grund:
        warum = 'It needs the %s, and they are not there.%s' % (NOTIZEN, HOLEN)
    elif re.search(r"the title('s)? |of the title|not the build", grund):
        warum = 'HybridMac does not know this version of the game well enough to change the shape of its picture.'
    elif re.search(r'is one of|at one of|there is no shape|does not go behind', grund):         # das Programm kennt andere Groessen als dieser Starter
        warum = 'The parts of HybridMac are not from the same version. Run Setup once.'
    else:
        warum = 'HybridMac could not change it.'
    return 'The picture stayed 16:9 instead of %s. %s The log says: %s' % (o.format_von(wahl).name, warum, grund)


def fotos(ordner, seit):
    """Die Bilder aus dem Fotomodus, die seit `seit` dazukamen, das neueste zuletzt. Gezaehlt wird, was im Ordner liegt, denn nur das findet jemand dort. War das Spiel zu, bevor eines
    ganz geschrieben war (tools/metal/bridge/photo-file.h), kommt der Rest davon hier weg."""
    da = []
    for p in ordner.glob('*HybridMac *') if ordner else ():
        with contextlib.suppress(OSError):
            if p.name.startswith('.HybridMac ') and p.name.endswith('.png.part'):
                p.unlink()
            elif p.name.startswith('HybridMac ') and p.suffix == '.png' and p.stat().st_mtime >= seit:
                da.append((p.stat().st_mtime, p))
    return [p for _, p in sorted(da)]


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
