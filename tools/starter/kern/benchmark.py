# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Der eingebaute Benchmark: auf jedem Mac derselbe Spielstand, dieselben Einstellungen und genau 4 Minuten, damit sich die Zahlen vergleichen lassen.
Der Spielstand liegt in benchmark/save.zip und steht in der Naehe einer Mission. Welche Bilder zaehlen, steht in bericht.py, waehrend des Spiels zaehlt Ablauf
mit und schliesst es danach. Der eigene Spielstand kommt dabei nicht vor, von den eigenen Einstellungen nur EIGEN, und veraendert wird beides nicht. Was jemand
im Spiel unter F10 gewaehlt hat, gilt dort auch nicht (lauf.py). Stellt er waehrend des Benchmarks etwas um, steht es im Ergebnis."""
import hashlib
import io
import os
import time
import zipfile
from pathlib import Path

from . import bericht, optionen as o, profile, protokoll, umgebung, wache, werkstatt
from .kopie import muss
from .orte import kennt

DATEI = Path(__file__).resolve().parents[1]/'benchmark/save.zip'
SUMME = 'f8a1a05024be51a924f2412870f381014ba732ee53ec2fea6799f35d83aa6553'
ART = {'x': 'Series X', 's': 'Series S'}
PROFIL = {'x': 'standard', 's': 'compact'}      # beide: 1280 x 720 auf 1080p, Sichtweite 70 %, Fussgaenger und Verkehr 50 %
# Die Bildrate bleibt bei den 30, die das Spiel selbst verlangt, egal was sonst eingestellt ist: Nur so passen neue Ergebnisse zu den alten. Ebenso der Filter der Texturen, der
# sonst auf jedem Chip ein anderer ist, und das Bildformat: In einem anderen hat das Bild mehr Pixel
# First person zeigt ein anderes Bild, und der Streifen mit den Tasten wird mitgezeichnet: Mit beidem waere es ein anderer Benchmark
FEST = dict(aspect=o.NORMAL, prewarmed='on', display='gamemode', hud='apple', log='on', log_level='medium', frame_generation='off', frame_rate_shown='max', anti_lag='off', hdr='off', texture_filter='game', heat_haze='on', distance_blur='on', depth_of_field='on', vignette=100,
            frame_rate='30', first_person='off', input_guide='off', metalfx_direct='off', redstone_neural='off', frame_multiplier='2')
FREI = 'version', 'controller'                  # das waehlt jeder selbst, und es steht im Ergebnis
# Das alles bleibt, wie es jemand eingestellt hat. Maus und Zeichen kosten nichts, und "M3/M4 Experimental Shader Speedup" steht im Ergebnis (anders)
EIGEN = (*FREI, 'mouse', *o.MAUS, 'button_symbols', 'm5_shaders')
RESERVE_S = 2
# Drei Wochen nach dem Speichern faengt das Spiel mit diesem Spielstand woanders an. Kennt winmac.exe den Schalter fuer die Uhr, beginnt der Tag im Spiel immer
# gleich, und der Spielstand laeuft nie ab. Sonst gilt er einen Tag weniger als drei Wochen
TAGE, UHR = 20, 'WINMAC_CLOCK_START'
# Im Fenster hat jeder Schritt hoechstens zwei Zeilen: Das Blatt rollt nicht, und seine Knoepfe stehen darunter
SCHRITTE = ("Go on with the story in the game's start menu. The benchmark has its own save, its texts may be German. Yours is not touched.",
            "Raul's mission is near you, but maybe out of sight: find it on the game's map and start it there. Cutscenes can be skipped.",
            'Play on, without a break in the menu. The %d minutes begin %d minute after the world is loaded. Then the game closes by itself.' % (
                bericht.MESSEN_S//60, bericht.WEG_S//60))
SENDEN = ('The result opens. “Submit to MetalWatch” opens its form in your browser, filled in, and “Send to HybridMac…” a message to me. You send each one yourself.',
          'You get a log file. ./Start.command logs report shows the result and two links, to a message to HybridMac and to the form of MetalWatch, both filled in. You send each one yourself.')
KONTO = ' You need a GitHub account for that, it is free.'
OHNE_SHADER = 'Not all shaders are prepared yet. Do %s first: otherwise the game builds them during the benchmark, and the result is too low.'
GLEICH = 'Always the same settings: %s, FSR 4, ray tracing, draw distance %s, pedestrians and traffic %s, at most 30 frames per second.'


def schritte(app=True):
    return [*SCHRITTE, SENDEN[0 if app else 1]+KONTO]


# ---- Der Spielstand -----------------------------------------------------------------------------------------------------
def gespeichert():
    """Wann der Spielstand entstand (Unix-Zeit). Jede Datei im Paket hat ihre Zeit als Bemerkung dabei."""
    with zipfile.ZipFile(DATEI) as z:
        return max(int(i.comment) for i in z.infolist())


def auspacken(ziel):
    """Den Spielstand in einen neuen Ordner. Die Dateien bekommen ihre Zeit von damals, denn danach geht das Spiel."""
    roh = DATEI.read_bytes()
    muss(hashlib.sha256(roh).hexdigest() == SUMME, 'The save of the benchmark is not the right one. Please load this version of HybridMac again.')
    with zipfile.ZipFile(io.BytesIO(roh)) as z:
        for i in z.infolist():
            p = ziel/i.filename
            p.parent.mkdir(parents=True, mode=0o700, exist_ok=True)
            p.write_bytes(z.read(i))
            os.utime(p, (int(i.comment),)*2)
    return ziel


def packen(ordner, ziel):
    """Macht aus dem Ordner eines Spielstands ein neues Paket, bei jedem Mal Byte fuer Byte gleich. Rueckgabe: seine Pruefsumme, sie gehoert oben hin, nach
    tools/sauber.json und nach xtask/src/policy.rs."""
    with zipfile.ZipFile(ziel, 'w') as z:
        for p in sorted(q for q in ordner.rglob('*') if q.is_file()):
            t = int(p.stat().st_mtime)
            i = zipfile.ZipInfo(p.relative_to(ordner).as_posix(), time.gmtime(t)[:6])
            i.comment, i.external_attr = str(t).encode(), 0o600 << 16
            z.writestr(i, p.read_bytes(), zipfile.ZIP_DEFLATED, 9)
    return hashlib.sha256(ziel.read_bytes()).hexdigest()


def gueltig_bis():
    return time.strftime('%d %b %Y', time.localtime(gespeichert()+TAGE*86400))


def feste_uhr(lage):
    exe = lage.orte.hybrid.exe
    return bool(exe) and bool(lage.einmal('uhr', lambda: kennt(exe, UHR)))


def abgelaufen(lage):
    zeit = gespeichert()
    if time.time() < zeit+TAGE*86400 or feste_uhr(lage):
        return ''
    return ('The save of this benchmark is from %s and too old by now: the game would begin in another place, and results could not be compared. '
            'A newer version of HybridMac has a newer one, please check for updates.' % time.strftime('%d %b %Y', time.localtime(zeit)))


# ---- Die Einstellungen --------------------------------------------------------------------------------------------------
def wunsch(art, eigener):
    """Was der Benchmark einstellt. Das Original kann ihn nicht fahren: Es schreibt keine Zeile je Bild und hat seine eigenen Einstellungen."""
    w = dict(profile.anwenden(PROFIL[art], eigener), **{n: x for n, x in FEST.items() if n in o.NACH_ID})
    return dict(w, version='hybrid') if w['version'] == 'original' else w


def fehlt(art, wahl, lage):
    """Warum es hier nicht geht, '' = es kann losgehen. `wahl`: der Wunsch ohne das, was dieser Mac nicht kann."""
    if wahl['version'] == 'original':
        return 'The benchmark needs the Hybrid, the Original cannot run it.'
    if wahl['console'] != art:
        return '%s: %s' % (ART[art], lage.sperre('console', art, wahl) or 'not possible on this Mac.')
    warum = lage.start_fehlt(wahl)
    if not warum and (lage.pruefung.get('metal4') or {}).get('geht') == 'nein':      # nur damit schreibt die Bruecke eine Zeile je Bild (metal-bridge.sh, tm_zeit)
        warum = 'The benchmark needs Metal 4: without it the graphics bridge does not say when a frame is finished.'
    return warum or abgelaufen(lage)


def anders(art, wahl):
    """Was auf diesem Mac anders ist als im Benchmark vorgesehen, weil er es nicht kann: [Satz]. Dazu "M3/M4 Experimental Shader Speedup": Vorgesehen ist es aus. Wer es an hat,
    faehrt den Benchmark trotzdem damit, denn dafuer hat er seine Shader vorbereitet, und nur so sieht er, was es bringt."""
    soll = dict(wunsch(art, wahl), m5_shaders='off')
    return ['%s %s' % (o.NACH_ID[n].titel, o.zeigen(n, wahl[n])) for n in soll if n not in FREI and wahl[n] != soll[n]]


def ohne_shader(s):
    """Sind noch nicht alle Shader vorbereitet, etwa nach einem neuen macOS, baut das Spiel sie waehrend des Benchmarks. Das gehoert zum Ergebnis. s: werkstatt.stand()"""
    if s['done'] or s['small'] or s['faster']:
        return []
    return ['Shaders %d of %d prepared' % (s['ready'], s['total']) if s['total'] else 'not known whether the shaders are prepared']


def dazu(lage, angaben):
    """Was keine Einstellung ist und trotzdem Tempo bringt oder kostet: [Satz]. Verglichen wird mit dem, was jeder haben kann: Angaben zum Spiel und
    Korrekturen von Setup, nichts Eigenes, alle Shader vorbereitet und gepackt, und zwar von dieser Fassung."""
    s = werkstatt.stand(lage.orte)
    return [satz for satz, da in (('no title notes', not angaben['titel']), ('own title notes', angaben['titel'] and not lage.orte.geholte_notizen),
                                  ('no fixes for water and fog', not angaben['korrekturen']), ('own hand-written shaders', angaben['eigene_shader']),
                                  ('no packed shader file', not angaben['paket']), ('shaders from an earlier version', s['faster']),
                                  ('the hang log, it costs '+umgebung.HANGLOG_KOSTET, angaben['hanglog']),
                                  ('the speed log, it costs '+umgebung.SPEEDLOG_KOSTET, angaben['speedlog']),
                                  ('"%s" on trial' % angaben['versuch'], angaben['versuch'])) if da]+ohne_shader(s)


def anzeige(lage, eigener):
    """Alles, was das Fenster dazu zeigt."""
    werte, gruende = [], {}
    for art, name in ART.items():
        wahl, saetze = o.angepasst(wunsch(art, eigener), lage)
        saetze += ['"M3/M4 Experimental Shader Speedup" is on, and the result will say so.']*(wahl['m5_shaders'] == 'on')
        gruende[art] = fehlt(art, wahl, lage)
        werte.append(dict(id=art, name=name, text=' '.join(saetze), blocked=gruende[art], rule=False))
    zuerst = next((k for k in (eigener['console'], *ART) if not gruende[k]), 's')
    return dict(values=werte, chosen=zuerst, reason=gruende[zuerst], steps=schritte(), settings=gleich(eigener), shaders=OHNE_SHADER % '“Make native”')


def gleich(eigener=o.STANDARD):
    """`eigener`: Wer sonst in einem anderen Bildformat spielt, liest, dass es hier nicht gilt"""
    s = profile.PROFILE[PROFIL['x']]['settings']
    aussen, innen = o.groesse(s)
    return GLEICH % ('%d × %d shown at %d × %d' % (*innen, *aussen), *(o.zeigen(n, s[n]) for n in ('draw_distance', 'traffic')))+(
        '' if o.normal(eigener) else ' The picture is always 16:9 here, not your %s.' % o.format_von(eigener).name)


# ---- Waehrend des Spiels ------------------------------------------------------------------------------------------------
class Ablauf:
    """Die Wache reicht jede neue Zeile des Protokolls herein (zeile) und fragt jede Sekunde nach (blick). Nichts im Spiel wartet darauf."""

    def __init__(self, fertig):
        self.fertig, self.zaehler = fertig, protokoll.Auftraege()
        self.ab, self.da, self.stufe, self.vorn = 0, None, 0, []

    def zeile(self, z):
        if z.startswith((b'GPUCLOCK ', protokoll.ZWISCHEN)):
            self.zaehler.zeile(z)

    def blick(self):
        b = self.zaehler.bilder
        if self.da is None:
            i = bericht.welt(b, self.ab)
            self.ab = max(0, len(b)-bericht.BILDER+1)       # frueher kann keine Reihe mehr beginnen, die noch nicht geprueft ist
            if i is None:
                return
            self.da = b[i][1]
        sek, weg, m = (b[-1][1]-self.da)/1e9, bericht.WEG_S, bericht.MESSEN_S
        for stufe, ab, satz in ((1, 0, "The world is loaded. Look for Raul's mission on the game's map, go there and start it. The benchmark begins in %d minute." % (weg//60)),
                                (2, weg, 'The benchmark is running, for %d minutes.' % (m//60)),
                                (3, weg+m+RESERVE_S, 'The benchmark is done. The game closes by itself …')):
            if self.stufe < stufe and sek >= ab:
                self.stufe = stufe
                wache.sagen(satz, 'step')
                if stufe == 3:
                    self.fertig()

    def vorn_zaehlen(self, job, takt=5.):
        """In einem eigenen Faden: Wie oft war das Spiel vorn, solange gezaehlt wird?"""
        while job.poll() is None and self.stufe < 3:
            if self.stufe == 2:
                self.vorn.append(wache.vorn()[0] == job.pid)
            time.sleep(takt)

    def ergebnis(self):
        """Nach dem Spiel, fuer Ende.json. Gerechnet wird wie spaeter aus dem Log."""
        alle = self.zaehler.schluss()
        b, da = bericht.strecke(alle), bericht.welt(alle)
        if b:
            z = bericht.zaehlen(b, gewartet=self.zaehler.fenster)
            return dict(fertig=True, sekunden=bericht.MESSEN_S, average_fps=z['average_fps'], median_fps=z['median_fps'], gpu_ms=z['gpu_ms'], limited_by=z['limited_by'],
                        vorn_pct=round(100*sum(self.vorn)/len(self.vorn)) if self.vorn else None)
        return dict(fertig=False, sekunden=0 if da is None else max(0, int((alle[-1][1]-alle[da][1])/1e9-bericht.WEG_S)))


def satz(z):
    if z['fertig']:
        t = 'Benchmark: %.1f real frames per second on average, %.1f in the median, over %d minutes.' % (z['average_fps'], z['median_fps'], bericht.MESSEN_S//60)
        if z['limited_by'] == protokoll.GRENZE_SPIEL:
            t += ' The game itself asks for 30 and no more. The graphics chip needed %.1f of the 33.3 ms it has for each.' % z['gpu_ms']
        if bericht.nicht_vorn(dict(front_pct=z['vorn_pct'])):
            t += ' But %s. Better do it once more, with nothing in front of the game.' % bericht.nicht_vorn(dict(front_pct=z['vorn_pct']))
        return t
    if z['sekunden'] >= bericht.MESSEN_S:
        return 'The benchmark has no result: for too long the game was in a menu or out of sight. Please play it once more.'
    return 'The benchmark was not finished: the game closed after %d of its %d seconds. There is no result.' % (z['sekunden'], bericht.MESSEN_S)
