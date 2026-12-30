# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Wann das Spiel seine Tonausgabe oeffnete und schloss, warum, und ob nach einer Pause Ton fehlte. Aus den Zeilen des Tontreibers (winmac_ton, WINMAC_TON_ZAEHLER) und denen ueber Ton und
Bild ("sound and picture: ", WINMAC_SOUND_PICTURE). Spieler hoerten nach dem Pausenmenue den Ton neben dem Bild, und die paar Zeilen, auf die es ankommt, lagen zwischen tausenden.
Im Spiel kostet es nichts: Beides steht ohnehin im Log, gelesen wird es nach dem Ende."""
import datetime as dt
import re

TREIBER, BILD = b'winmac_ton', b'sound and picture: '
# Genau wie geschrieben: Mehrere Faeden schreiben ins Log, und eine zerrissene Zeile darf das Packen nicht aufhalten
STROM = re.compile(rb'winmac_ton strom=(\d+) (angelegt: ([1-9]\d*) Hz.*? Takt (\d+) Bilder|holt keinen Ton mehr, neu gestartet: (-?\d+)|geparkt|wieder gebraucht)')
STAND = re.compile(rb'winmac_ton zeit=(\d\d):(\d\d):(\d\d\.\d+) strom=(\d+) sek=(\d+\.\d+) .*?luecken=(\d+) leer_ms=(\d+\.\d+) .*?holen=(\d+) .*?zu_voll=(\d+) .*?wechsel=(\d+) .*?geraet=(\d+) \| gesamt sek=(\d+)(.*)')
PAUSE = re.compile(rb'sound and picture: (the pause ends after|no voice for) (\d+\.\d+) s\b.*?(in a loading screen|the voices came back \d+\.\d+ s (?:before|after) the picture|the (?:voices are|picture is) back, [a-z ]+|$)', re.M)
DANACH = re.compile(rb' (\d+\.\d+) s after it: picture ([+-]\d+\.\d+) s, sound ([+-]\d+\.\d+) s')
# Je volle Minute in der Welt, ohne Pause und ohne Ladebild (sound_picture.rs): so viele Sekunden vergingen, und so weit ging die Uhr des Spiels
MINUTE = re.compile(rb"sound and picture: (\d+\.\d+) s: .*?, the picture's clock (\d+\.\d+) s; .*, a minute of the world\s*$")
UHR_AB_S = 120         # mit weniger sagt ein einziges Nachladen zu viel
SCHLIEF_S = 90         # so lang ist keine Minute (453 davon: hoechstens 60,05 s): Der Mac schlief dabei, und die Uhr von Wine ging weiter (mach_continuous_time), die des Spiels nicht
TAG, GLEICH, SO_LANGE = 86400e3, 3000, 10      # ms, ms, s: So kurz nach einem Halt des Geraets schliesst das Spiel deswegen, und so lange nach einer Pause wird verglichen
ZEILEN, MERKEN = 40, 200
KOPF = 'Sound output and pauses (UTC, as in game.log)'
WARUM = dict(game='on its own', device='the Mac had just changed its sound device', stuck='the sound device had stopped taking sound')
AUSEINANDER = .1     # s: Darunter hoert es niemand

LUECKE_MS, BLOCK_MS = 16, 256/48       # ein Block des Mischers sind 256 Bilder bei 48 kHz, eine Luecke nennt audio_watch.rs ab drei davon
GERUNDET = 2


class Mischer:
    """Wie der Mischer des Spiels vorankam, aus den Zeilen "audio watch" (audio_watch.rs), alle 5 s eine. Bis 2026-12-29 stand im Log, wie viele Bloecke fehlten, zusammengezaehlt
    aus allen Zeilen. In 5 s passen 937,5 Bloecke, und er macht zwei auf einmal: Darum fehlen in jeder zweiten Zeile ein oder zwei, die in der naechsten da sind. Nach 80 Minuten
    waren das 401 Bloecke, also 2,1 s, wo nichts fehlte. Jetzt zaehlen die Luecken, und Bloecke nur aus Zeilen, in denen mehr fehlen als das."""

    def __init__(self):
        self.zeilen, self.oft, self.laengste, self.bloecke = 0, 0, 0., 0

    def zeile(self, fehlen, laengste, oft):
        self.zeilen, self.oft, self.laengste = self.zeilen+1, self.oft+oft, max(self.laengste, laengste)
        self.bloecke += fehlen*(fehlen > GERUNDET)

    def ergebnis(self):
        """{} ohne eine solche Zeile, denn dann weiss es niemand. `missing` braucht hier niemand, aber jede Fassung bis 2026-12-29: Ohne das Feld liesse sich dieses Log nach
        dem Zurueckgehen dort weder mit einer Notiz versehen noch melden"""
        return dict(gaps=self.oft, gaps_over_ms=LUECKE_MS, longest_gap_ms=self.laengste, missing_ms=round(self.bloecke*BLOCK_MS), missing=self.bloecke) if self.zeilen else {}


def mischer_text(x):
    """'' ohne eine solche Zeile. Ein Log von frueher sagt nur, wie lang die laengste Luecke war: Seine Summe stimmt nicht"""
    if not x or not x['longest_gap_ms']:
        return ''
    if 'gaps' not in x:
        return 'the longest gap %.1f ms' % x['longest_gap_ms']
    return '%s over %d ms, the longest %.1f ms%s' % (
        '%d gap%s' % (x['gaps'], 's'*(x['gaps'] != 1)) if x['gaps'] else 'no gap', x['gaps_over_ms'], x['longest_gap_ms'],
        '. The game fell behind with its sound, %.1f s of it is missing' % (x['missing_ms']/1e3) if x['missing_ms'] >= 100 else '')


# Nur die Zeit seit der letzten Zeile. Hinter "| gesamt" stehen zwei der Zahlen noch einmal, seit dem Start des Stroms.
PCM = re.compile(rb' spiel_loecher=(\d{1,10}) spiel_hart=(\d{1,10}) spiel_loch_ms=(\d{1,10}\.\d\d) '
                 rb'spiel_loch_max_ms=(\d{1,10}\.\d\d) spiel_wieder=(\d{1,10}) ')


PCM_SUMME = re.compile(rb' spiel_hart=(\d{1,20}) spiel_wieder=(\d{1,20})(?: ENDE)?\s*$')


class Tonausgabe:
    """`was`: der Reihe nach {at: wann in ms, what: opened, closed, device, stuck, parked, used oder pause, ...}"""

    def __init__(self, pcm=False):
        self.was, self.strom, self.wechsel, self.leer = [], {}, 0, []
        self.echt = self.spiel = 0.
        self.pcm = pcm
        self.zuletzt = {}  # letzte Uhrzeit je Nummer, auch nach ENDE
        self.loecher = self.hart = self.dauer = self.lang = self.wieder = 0

    def inhalt(self, z, nr, um, sek, gesamt):
        """Wie ton_inhalt in 80-sound.patch: Stille im Signal, auch wenn der Ausgabe nichts fehlte.
        Bei alten, zerrissenen oder doppelten Zeilen keine scheinbar richtige Summe ausgeben."""
        vorn, _, hinten = z.partition(b' | gesamt ')
        g = PCM_SUMME.search(hinten)
        m = PCM.search(vorn)
        strom = self.strom.get(nr)
        # Gesamtzeit auf ganze Sekunden gerundet, der Abschnitt auf Hundertstel.
        if (not m or vorn.count(b' spiel_') != 5 or not strom or not strom['auf']
                or not g or hinten.count(b' spiel_') != 2 or b' | gesamt ' in hinten
                or um <= self.zuletzt.get(nr, -TAG) or abs(gesamt-strom.get('pcm_s', 0)-sek) > 1.01):
            self.pcm = False
            return
        n, hart, dauer, lang, wieder = (int(x.replace(b'.', b'')) for x in m.groups())  # Hundertstel ms
        # Der Treiber rundet Summe und Maximum getrennt auf zwei Nachkommastellen.
        if hart > n or lang > dauer or bool(n) != bool(lang) or dauer > n*lang+n//2:
            self.pcm = False
            return
        # Gesamtzaehler je Strom nur zum Abgleich, nie zur Summe addieren.
        h, w = strom.get('pcm_hart', 0)+hart, strom.get('pcm_wieder', 0)+wieder
        if (h, w) != (int(g[1]), int(g[2])):
            self.pcm = False
            return
        self.zuletzt[nr] = um
        strom.update(pcm_s=gesamt, pcm_hart=h, pcm_wieder=w)
        self.loecher += n
        self.hart += hart
        self.dauer += dauer
        self.lang = max(self.lang, lang)
        self.wieder += wieder

    def dazu(self, at, what, **mehr):
        self.was.append(dict(at=max(at, self.was[-1]['at']) if self.was else at, what=what, **mehr))      # die Uhrzeit der Zeile davor kann aelter sein als das Ereignis davor
        return self.was[-1]

    def zeile(self, z, jetzt):
        """`jetzt`: wann unser Programm zuletzt schrieb, in ms. Die Zeilen des Treibers haben keine Uhrzeit oder eine ohne Tag."""
        jetzt = jetzt or 0
        m = STAND.search(z)
        if m:
            t = (int(m[1])*3600+int(m[2])*60+float(m[3]))*1e3
            um = t+round((jetzt-t)/TAG)*TAG
            nr, sek, gesamt = int(m[4]), float(m[5]), int(m[12])
            if self.pcm and (int(m[1]) >= 24 or int(m[2]) >= 60 or float(m[3]) >= 60):
                self.pcm = False
            if self.pcm:
                self.inhalt(m[0], nr, um, sek, gesamt)
            return self.stand(um, nr, sek, int(m[6]), float(m[7]), *map(int, m.groups()[7:11]), gesamt, b'ENDE' in m[13])
        if b'winmac_ton zeit=' in z:
            self.pcm = False
        m = STROM.search(z)
        if m:
            nr = int(m[1])
            if m[3]:
                # Ohne ENDE ist ein Neustart nicht von einer doppelten Zeile zu unterscheiden.
                if nr in self.strom or b', 32 Bit,' not in m[2]:
                    self.pcm = False
                if nr == 1:         # ein neues Programm zaehlt von vorn
                    self.wechsel = 0
                self.strom[nr] = dict(auf=self.dazu(jetzt, 'opened', first_s=None), takt=int(m[4])/int(m[3]), s=0., geraet=None, halt=None)
            elif m[5]:
                halt = self.dazu(jetzt, 'stuck', error=int(m[5]))
                if nr in self.strom:
                    self.strom[nr]['halt'] = halt
            else:
                self.dazu(jetzt, 'parked' if m[2] == b'geparkt' else 'used')
            return
        if b'winmac_ton strom=' in z and b' angelegt:' in z:
            self.pcm = False
        m = MINUTE.search(z)
        if m:
            if float(m[1]) < SCHLIEF_S:
                self.echt, self.spiel = self.echt+float(m[1]), self.spiel+float(m[2])
            return
        m = PAUSE.search(z)
        if m:
            self.dazu(jetzt, 'pause', sure=m[1] != b'no voice for', s=float(m[2]), how=m[3].decode(), after_s=None, picture_s=None, sound_s=None, empty_ms=0.)
            return
        m = DANACH.search(z)
        if m:
            letzte = next((x for x in reversed(self.was) if x['what'] == 'pause'), None)
            if letzte and (letzte['after_s'] or 0) < SO_LANGE:
                letzte.update(after_s=float(m[1]), picture_s=float(m[2]), sound_s=float(m[3]))

    def stand(self, um, nr, s, oft, leer, geholt, zu_voll, wechsel, geraet, gesamt, ende):
        """Was der Treiber alle paar Sekunden und am Ende eines Stroms ueber die Zeit seit seiner letzten Zeile sagt."""
        x = self.strom.setdefault(nr, dict(auf=None, takt=.01, s=0., geraet=None, halt=None))      # sein Anfang fehlt im Log
        if x['auf'] and abs(gesamt-x['s']-s) < 1:       # sonst fehlt dazwischen ein Stueck des Logs
            if not x['s']:          # genauer als die Zeile unseres Programms davor
                x['auf']['at'] = um-s*1e3
            if x['auf']['first_s'] is None and geholt:
                x['auf']['first_s'] = round(max(x['s']+s-geholt*x['takt'], 0), 2)
        x['s'] += s
        neu = wechsel > self.wechsel or x['geraet'] not in (None, geraet)
        self.wechsel, x['geraet'] = wechsel, geraet
        self.leer.append((um-s*1e3, um, oft, leer, zu_voll))
        if ende:
            halt = x['halt'] if x['halt'] and um-x['halt']['at'] < GLEICH else None
            if halt:
                self.was.remove(halt)
            self.dazu(um, 'closed', s=gesamt, why='device' if neu else 'stuck' if halt else 'game')
            del self.strom[nr]
        elif neu:
            self.dazu(um, 'device', s=round(s))

    def tempo(self):
        """Wie schnell die Uhr des Spiels ging, verglichen mit der echten: {} = nicht lange genug gezaehlt. Mit jedem echten Bild geht sie hoechstens so weit, wie
        WINMAC_TIME_STEP_MAX sagt (0,1 s, im Spiel selbst 1/15): Unter 10 Bildern je Sekunde laeuft also alles wie in Zeitlupe, vorher schon unter 15"""
        return dict(real_s=round(self.echt), game_s=round(self.spiel), pct=round(100*self.spiel/self.echt, 1)) if self.echt >= UHR_AB_S else {}

    def ergebnis(self):
        """{} ohne solche Zeilen, sonst {events: was geschah, empty: wie oft der Ausgabe der Ton ausging, wie lange in ms und wie oft fuer einen Block kein Platz war, None = nicht gezaehlt}"""
        for x in self.was:
            if x['what'] == 'pause' and x['after_s']:
                x['empty_ms'] = round(sum(leer for ab, bis, _, leer, _ in self.leer if bis > x['at'] and ab < x['at']+SO_LANGE*1e3), 1)
        was = [dict(x, at=dt.datetime.fromtimestamp(x['at']/1e3, dt.timezone.utc).strftime('%H:%M:%S')) for x in sorted(self.was, key=lambda x: x['at'])]
        aus = dict(events=was[-MERKEN:], more=max(len(was)-MERKEN, 0),
                   empty=dict(times=sum(x[2] for x in self.leer), ms=round(sum(x[3] for x in self.leer), 1), no_room=sum(x[4] for x in self.leer)) if self.leer else None)
        # Ohne ersten Bericht fehlt der ganze Strom. Ohne ENDE bleibt nur sein Schluss unbekannt.
        if self.pcm and self.leer and all('pcm_s' in x for x in self.strom.values()):
            aus['client_pcm'] = dict(windows=len(self.leer), open_streams=len(self.strom), holes=self.loecher, abrupt=self.hart,
                                     total_ms=self.dauer/100, longest_ms=self.lang/100, repeats=self.wieder)
        return aus if was or 'client_pcm' in aus else {}


def satz(x):
    was = x['what']
    if was == 'opened':
        return 'the game opened its sound output'+(', first sound after %.2f s' % x['first_s'] if x['first_s'] is not None else '')
    if was == 'closed':
        return 'the game closed its sound output after %d s (%s)' % (x['s'], WARUM[x['why']])
    if was == 'stuck':
        return 'the sound device took no more sound'+(', starting it again failed (error %d)' % x['error'] if x['error'] else ' and was started again')
    if was != 'pause':
        return dict(device='the Mac had changed its sound device within the last %d s' % x.get('s', 0), parked='the game gave its sound output nothing any more, it was stopped', used='the game used its sound output again')[was]
    z = ('a pause of %.1f s ended' if x['sure'] else 'no voice for %.1f s, a short pause or a cut of the game\'s own') % x['s']+('; ' if x['how'].startswith('the ') else ' '*bool(x['how']))+x['how']
    if x['after_s']:
        t, vor = x['sound_s'], x['picture_s']-x['sound_s']
        z += '; in the %.0f s after it the mixer made %s, %s%s' % (
            x['after_s'], '%.2f s of sound too %s' % (abs(t), 'much' if t > 0 else 'little') if t else 'just what was needed',
            'picture and sound stayed together' if abs(vor) < AUSEINANDER else 'the picture fell %.2f s behind the sound' % -vor if vor < 0 else 'the sound fell %.2f s behind the picture' % vor,
            ', the output ran empty for %.0f ms' % x['empty_ms'] if x['empty_ms'] else '')
    return z


def zeilen(x):
    """Der Abschnitt fuer Menschen mit seiner Ueberschrift, leer ohne solche Zeilen und bei einem Log von frueher"""
    if not x:
        return []
    was, leer = x['events'], x['empty']
    mehr = x['more']+max(len(was)-ZEILEN, 0)
    aus = ['', KOPF]+['  %d earlier ones are left out here' % mehr]*bool(mehr)+['  %s  %s' % (e['at'], satz(e)) for e in was[-ZEILEN:]]+[
        '  the output %s%s' % ('ran empty %d time%s, %.0f ms in all' % (leer['times'], 's'*(leer['times'] != 1), leer['ms']) if leer['times'] else 'never ran empty',
                               ', and had no room for %d blocks' % leer['no_room'] if leer['no_room'] else '') for leer in [leer] if leer]
    if p := x.get('client_pcm'):
        aus.append('  Client PCM: %d driver-detected silent runs (%d flagged abrupt), %.2f ms summed across %d recorded stream intervals '
                   '(overlaps count separately), longest %.2f ms, %d repeated periods%s' %
                   (p['holes'], p['abrupt'], p['total_ms'], p['windows'], p['longest_ms'], p['repeats'],
                    ', streams without an observed end: %d' % p['open_streams'] if p.get('open_streams') else ''))
    return aus
