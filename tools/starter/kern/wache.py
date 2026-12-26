# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Schutz vor einer hängenden Grafikkarte. Ein Hänger ist eines von diesen Zeichen:
  - das Spiel endet mit Code 97 (Notbremse in der Brücke, nach 6 s),
  - eine Fehlerzeile der Karte im Protokoll,
  - 10 s lang kein fertiger Auftrag bei voller Karte (haengt.py),
  - ein Bericht von macOS über einen Fehler der Karte (gpuEvent-*).
Dann wird das Spiel beendet, und bis zum nächsten Mac-Start startet hier nichts mehr. War "M3/M4 Experimental Shader Speedup" an, ist es
danach aus. Kommt nur kein Bild (Laden, Fenster verdeckt) oder ist die Lage unklar, sagt die Wache höchstens Bescheid und
beendet nichts.
Kann die Brücke selbst urteilen (WINMAC_M4_WEITER, sie sagt es am Anfang im Protokoll), ist ein Fehler allein noch kein Hänger:
Sie sieht nach, ob die Karte danach weiterarbeitet, und sagt es oder beendet das Spiel. Neu starten muss man den Mac dann nur, wenn
die Karte danach nicht frei wird oder vom Spiel etwas übrig bleibt (nachher.py)."""
import contextlib
import fcntl
import json
import os
import queue
import re
import shutil
import signal
import subprocess as sp
import sys
import threading
import time
from pathlib import Path

from . import haengt, umgebung

BERICHTE = Path('/Library/Logs/DiagnosticReports')      # hier legt macOS seine Berichte über Fehler der Grafikkarte ab
SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
NOTBREMSE = 97
GESPERRT = 78
KARTE = re.compile(rb'failed: code|a Metal 4 GPU error|host GPU failure|that was a block of ray tracing structures on the second queue')
# metal-bridge.sh, hf_urteil: dass sie urteilt; dass es weitergeht; dass es ohne Strahlen weitergeht
URTEILT, WEITER, OHNE_STRAHLEN = (b'winmac_metal: WINMAC_M4_WEITER=', b'winmac_metal: WEITER: the GPU goes on after an error',
                                  b'winmac_metal: WEITER: rays hit nothing from now on')
NACHSICHT = 35      # s: Steht die Karte, beendet die Brücke das Spiel nach 6 s, bei verdecktem Fenster nach 30. Danach sieht die Wache selbst nach
FLUG = re.compile(rb'winmac_metal: FLUG seit [\d.]+ s kein Auftrag fertig, \d+ offen, Karte zu (\d+) %')    # Flugschreiber der Brücke
# Ab diesem Bild ist die Welt geladen. Das sind Bilder, keine Sekunden, und es stimmt auch mit einer anderen Grenze als 30
# (frame_rate): Menüs und Laden laufen immer mit 30 je Sekunde, schneller wird es erst in der geladenen Welt und frühestens ab
# Bild 1800 (frame.rs, pace). Was danach kommt, rechnet mit Zeit: Ruckler je Minute, die Fenster zu 5 s, die 4 Minuten des
# Benchmarks. Nur bericht.welt zählt noch Bilder, und der Benchmark läuft immer mit 30.
GELADEN = 1500
OHNE_BILD = 20      # gesunde Pausen dauern bis 15,4 s
FUER_APP = False    # die App bekommt jede Meldung als JSON-Zeile


def sagen(text, art='text', **mehr):
    """Eine Meldung für den Menschen. art: text, step, note, running, hang, end, log, error."""
    try:
        if FUER_APP:
            print(json.dumps(dict(mehr, art=art, text=text.strip()), ensure_ascii=False), flush=True)
        else:
            print(text, flush=True)
    except (OSError, ValueError):
        pass        # das Terminal oder die App ist zu


def mac_start():
    """(Sekunde, Kennung) des letzten Mac-Starts; unlesbar zählt wie "eben erst gesperrt"."""
    try:
        t = sp.run(['/usr/sbin/sysctl', '-n', 'kern.boottime', 'kern.bootsessionuuid'], env=SYSENV, capture_output=True,
                   text=True, timeout=5).stdout
    except (OSError, sp.SubprocessError):
        t = ''
    m, k = re.search(r'sec = (\d+)', t), re.search(r'[0-9A-F]{8}-[0-9A-F-]{27}', t)
    return (int(m[1]) if m else 0), (k[0] if k else '')


def merkdatei(orte):
    return orte.ordner/'Mac-Neustart-noetig.json'


def gesperrt(orte):
    """Text, wenn die Grafikkarte seit dem letzten Mac-Start hing, sonst ''."""
    sek, kennung = mac_start()
    eigene = merkdatei(orte)
    for p in (eigene, *orte.neustart_merker):
        try:
            zeit = p.stat().st_mtime
        except OSError:
            continue
        alt = zeit <= sek
        if p == eigene and kennung:
            try:
                alt = json.loads(p.read_text(encoding='utf-8'))['mac_start'] != kennung
            except (OSError, ValueError, KeyError, TypeError):
                pass
        if not alt:
            return ('The game does not start right now. The graphics chip hung on %s, and the Mac has not been restarted '
                    'since.\n\nPlease restart your Mac (Apple menu, Restart…). After that everything works as usual.' %
                    time.strftime('%d %b at %H:%M', time.localtime(zeit)))
    return ''


def ablegen(ziel, wert):
    """In einem Zug und gleich auf die Platte: Der Mac kann im nächsten Augenblick stehen."""
    neu = ziel.with_name(ziel.name+'.neu')
    with neu.open('w', encoding='utf-8') as h:
        json.dump(wert, h, ensure_ascii=False, indent=1)
        h.flush()
        os.fsync(h.fileno())
    os.replace(neu, ziel)


def merken(orte, lauf, grund, allen=True):
    """Merkdatei für diesen Mac-Start. Der Eintrag in den gemeinsamen Dateien (`allen`) hält auch andere Pakete auf diesem Mac auf."""
    ablegen(merkdatei(orte), dict(mac_start=mac_start()[1], zeit=time.strftime('%d.%m.%Y %H:%M:%S'), lauf=lauf, grund=grund))
    for p in orte.neustart_merker if allen else ():
        try:
            with p.open('a', encoding='utf-8') as h:
                h.write(time.strftime('%F %T ')+'Starter '+lauf+': '+grund+'\n')
        except OSError:
            pass


def zurueck(orte, run):
    """Lief das Spiel hier mit "M3/M4 Experimental Shader Speedup"? Dann wird es ausgeschaltet, und zurück kommt der Satz dazu, zum Anhängen. '' = nein.
    Einmal je Lauf: Wer es danach wieder einschaltet, will es so."""
    erledigt = run/'m5_aus'
    try:
        if erledigt.exists() or json.loads((run/'env.json').read_text(encoding='utf-8')).get('WINMAC_METAL_BOUNDS') != '0':     # nur damit nennt umgebung.py die 0
            return ''
    except (OSError, ValueError, AttributeError):
        return ''
    datei, satz = orte.ordner/'auswahl.json', ' "M3/M4 Experimental Shader Speedup" was on. '
    try:
        ablegen(datei, dict(json.loads(datei.read_text(encoding='utf-8')), m5_shaders='off'))
        erledigt.touch()
    except (OSError, ValueError, TypeError):
        return satz+'Please turn it off.'
    return satz+'It is off again now.'


def ohne_alias(orte, run):
    """Lief das Spiel hier mit dem Wert für M3 und M4 (umgebung.py, MIT_BIT)? Damit tragen die Schranken, die es brauchen können, das verdächtige Bit noch
    (docs/tuning.md). Von jetzt an beginnt es ganz ohne. Lief es schon ohne, kommen die vorsichtigsten Einstellungen dazu (VORSICHTIG). Zurück kommt der Satz
    dazu, zum Anhängen, '' = nichts davon. Eine eigene Wahl mit `alias` bleibt. Einmal je Lauf, wie oben: Wer danach `alias auto` sagt, will es so."""
    erledigt = run/'alias_aus'
    try:
        e, stufe = json.loads((run/'env.json').read_text(encoding='utf-8')), umgebung.aussetzer_stufe(orte)+1
        if (e.get('WINMAC_M4_VIS_ALIAS') not in {1: umgebung.MIT_BIT, 2: ('0',)}.get(stufe, ()) or e.get('WINMAC_METAL_GPU_FAMILY') != '1009' or erledigt.exists()
                or umgebung.alias_gewaehlt(orte)):
            return ''
        if stufe == 1:
            umgebung.alias_aussetzer(orte, 2).unlink(missing_ok=True)       # von frueher (umgebung.aussetzer_stufe): Sonst waere das gleich die zweite Stufe
        with umgebung.alias_aussetzer(orte, stufe).open('w') as h, contextlib.suppress(OSError):       # leer: Das geht oft noch, wenn die Platte voll ist. Sonst: urteil
            fcntl.fcntl(h.fileno(), fcntl.F_FULLFSYNC)      # der Mac kann im nächsten Augenblick stehen. Bei einer leeren Datei tut fsync nichts
    except (OSError, ValueError, AttributeError):
        return ''
    with contextlib.suppress(OSError):
        erledigt.touch()
    if stufe == 2:
        return (' The game had already started without the setting we suspect, and it still happened. So from now on it also starts with our most careful settings for an M3 or M4. '
                'With ray tracing they cost some speed (one of them took 0.7 to 1.2 ms a frame on an M5 Pro), and nobody knows yet if they help. Please share the session log, '
                'it helps to find the reason. "./Start.command alias auto" goes back.')
    return (' From now on the game starts without a setting that may be the reason on an M3 or M4. Parts of the picture may flicker then. '
            '"./Start.command alias auto" brings the setting back.')


def sichern(run):
    """Protokoll wirklich auf die Platte schreiben, falls der Mac hart ausgeschaltet werden muss."""
    for name in ('Spiel.log', 'Wache.txt', 'Monitor.log', 'ram.tsv', 'Ende.json'):
        try:
            with (run/name).open('rb') as h:
                fcntl.fcntl(h.fileno(), fcntl.F_FULLFSYNC)
        except OSError:
            pass


def kartenberichte(run, seit):
    """Was macOS seit dem Spielstart über Fehler der Grafikkarte geschrieben hat. Eine Kopie kommt in den Laufordner."""
    namen = []
    try:
        for p in sorted(BERICHTE.glob('gpuEvent*')):
            if p.stat().st_mtime >= seit:
                namen.append(p.name)
                if not (run/p.name).exists():
                    shutil.copyfile(p, run/p.name)
    except OSError:
        pass
    return namen


def vorn():
    """(Prozessnummer, Name) des Programms, das gerade vorn ist, (0, '') = unbekannt."""
    try:
        a = sp.run(['/usr/bin/lsappinfo', 'front'], env=SYSENV, capture_output=True, text=True, timeout=3).stdout.strip()
        t = sp.run(['/usr/bin/lsappinfo', 'info', '-only', 'pid,name', a], env=SYSENV, capture_output=True, text=True,
                   timeout=3).stdout
    except (OSError, sp.SubprocessError):
        return 0, ''
    m, n = re.search(r'pid"?\s*=\s*(\d+)', t), re.search(r'"([^"]+)"', t)
    return (int(m[1]) if m else 0), (n[1] if n else '')


def wach_halten(pid):
    """Bildschirm und Mac bleiben an, solange das Spiel läuft, auch wenn nur der Controller benutzt wird. Ändert keine
    Einstellung und endet von selbst mit dem Spiel."""
    try:
        return sp.Popen(['/usr/bin/caffeinate', '-d', '-i', '-w', str(pid)], env=SYSENV, stdin=sp.DEVNULL, stdout=sp.DEVNULL,
                        stderr=sp.DEVNULL, start_new_session=True)
    except OSError:
        return None


def zeichen_an():
    """Geschlossenes Terminal und Beenden durch macOS laufen denselben Weg wie Ctrl-C."""
    def weg(nr, _):
        if nr == signal.SIGHUP:
            sys.stdout = sys.stderr = open(os.devnull, 'w')
        raise KeyboardInterrupt
    signal.signal(signal.SIGPIPE, signal.SIG_IGN)       # ist die App oder das Terminal zu, wacht der Starter trotzdem weiter
    signal.signal(signal.SIGHUP, weg)
    signal.signal(signal.SIGTERM, weg)
    signal.signal(signal.SIGINT, signal.default_int_handler)    # auch, wenn uns jemand mit ausgeschaltetem Ctrl-C gestartet hat


def zeichen_im_spiel(tun):
    """Solange das Spiel läuft, reißt ein Zeichen den Starter nicht mehr mitten aus einer Zeile: Ein eigener Faden nimmt es an
    und ruft `tun`, der Starter wartet weiter auf das Ende des Spiels. Sonst könnte ein früher Abbruch genau zwischen dem Start
    des Spiels und dem der Wache treffen, und niemand schlösse den Lauf ab."""
    reihe = queue.SimpleQueue()         # die einzige, deren put() auch in einem Zeichen erlaubt ist

    def annehmen():
        while True:
            if reihe.get() == signal.SIGHUP:
                sys.stdout = sys.stderr = open(os.devnull, 'w')
            tun()
    threading.Thread(target=annehmen, daemon=True).start()
    for nr in (signal.SIGINT, signal.SIGHUP, signal.SIGTERM):
        signal.signal(nr, lambda n, _: reihe.put(n))


def zeichen_aus():
    """Der Abschluss (höchstens rund 40 s) soll fertig werden."""
    for nr in (signal.SIGINT, signal.SIGHUP, signal.SIGTERM):
        signal.signal(nr, signal.SIG_IGN)


def abbruch(laeuft, beenden, end):
    """Ctrl-C bekommt das Spiel im Terminal selbst auch. Geht es davon nicht in 5 s zu, oder kommt ein zweites Ctrl-C,
    hilft der Starter nach. Kommt es aus der App, dann sofort."""
    warten = 0 if 'abbruch' in end or FUER_APP else 5
    end['abbruch'] = time.strftime('%H:%M:%S')
    sagen('\nStopping. The game is being closed …', 'step')

    def nachhelfen():
        bis = time.monotonic()+warten
        while laeuft() and time.monotonic() < bis:
            time.sleep(.1)
        if laeuft():
            beenden()
    threading.Thread(target=nachhelfen, daemon=True).start()


class Wache(threading.Thread):
    """Liest jede Sekunde nur den neuen Teil des Protokolls. Nichts im Spiel wartet auf sie."""

    def __init__(self, orte, run, job, beenden, streng=False, takt=1., regel=None, wer=vorn, geduld=15, mit=None):
        super().__init__(name='wache', daemon=True)
        self.mit = mit          # wer sonst noch mitliest: der Benchmark
        self.nachsicht = 0      # s, die nach einer Fehlerzeile auf die Brücke gewartet wird. 0: Sie urteilt nicht, jeder Fehler beendet das Spiel
        self.offen, self.weiter, self.ohne_strahlen = None, 0, False       # (seit wann, Fehlerzeile) ohne Antwort; so oft ging es weiter
        self.orte, self.ordner, self.job, self.beenden = orte, run, job, beenden
        self.streng, self.takt, self.wer, self.geduld = streng, takt, wer, geduld
        self.regel = regel or haengt.Haengt()
        self.schluss = threading.Event()
        self.ab, self.rest = 0, b''
        self.haenger = self.verdacht = self.gemeldet = None
        self.voll = 0       # Auslastung in der letzten Zeile des Flugschreibers
        self.gemerkt, self.zurueck = False, ''
        self.seit = time.time()
        self.bilder, self.bild, self.pause, self.hinweis = 0, None, 0., False
        self.buch = (run/'Wache.txt').open('x', encoding='utf-8')

    def merk(self, text):
        try:
            self.buch.write(time.strftime('%H:%M:%S ')+text+'\n')
            self.buch.flush()
        except (OSError, ValueError):
            pass

    def lies(self):
        try:
            with (self.ordner/'Spiel.log').open('rb') as h:
                h.seek(self.ab)
                neu = h.read(1 << 26)
        except OSError:
            return
        self.ab += len(neu)
        text = self.rest+neu
        ende = text.rfind(b'\n')+1
        self.rest = text[ende:][-65536:]
        for zeile in text[:ende].split(b'\n'):
            self.regel.zeile(zeile)
            self.mitlesen('zeile', zeile)
            flug = FLUG.search(zeile)
            if flug:
                self.voll = int(flug[1])
            if zeile.startswith(b'GPUCLOCK p'):
                jetzt = time.monotonic()
                self.pause = max(self.pause, jetzt-(self.bild or jetzt))
                self.bilder, self.bild = self.bilder+1, jetzt
            if URTEILT in zeile:
                self.nachsicht = NACHSICHT
            elif WEITER in zeile:
                nummer = re.search(rb'number (\d+) of this session', zeile)      # mehrere Fehler auf einmal sind einer
                self.geht_weiter(zeile, int(nummer[1]) if nummer else self.weiter+1)
            elif OHNE_STRAHLEN in zeile:
                self.ohne_strahlen = True
                self.merk(zeile.decode('utf-8', 'replace').strip()[:300])
            elif not self.offen and KARTE.search(zeile):
                self.offen = time.monotonic(), 'graphics error: '+zeile.decode('utf-8', 'replace')[:220]
        if self.offen and not self.haenger and time.monotonic()-self.offen[0] >= self.nachsicht:
            fertig = self.regel.fertig or 0
            if self.nachsicht and fertig > self.offen[0]+1 and time.monotonic()-fertig < 5:
                self.geht_weiter(b'no word from the bridge about it, but the graphics chip is getting work done', self.weiter+1)
            else:
                self.haenger = self.offen[1]
        if self.regel.bremse and not self.haenger:
            self.haenger = 'emergency stop: '+self.regel.bremse[:260]

    def mitlesen(self, was, *mehr):
        """Geht beim Benchmark etwas schief, merkt der Schutz davon nichts: Er liest dann allein weiter."""
        if self.mit:
            try:
                getattr(self.mit, was)(*mehr)
            except Exception as err:
                self.mit = None
                self.merk('the benchmark failed: %r' % err)

    def geht_weiter(self, zeile, zahl):
        """Mitten im Spiel steht das nur im Protokoll und im Terminal, gesagt wird es danach (schlusswort)"""
        self.offen, self.weiter = None, zahl
        self.merk(zeile.decode('utf-8', 'replace').strip()[:300])
        self.zurueck = self.zurueck or zurueck(self.orte, self.ordner)+ohne_alias(self.orte, self.ordner)       # dieses Spiel läuft damit weiter, das nächste ohne
        sagen('The graphics chip dropped out for a moment. It went on working, so the game goes on.', 'note')

    def spiel_vorn(self):
        return self.wer()[0] == self.job.pid

    def ohne_bild(self):
        """Nur ein Hinweis, höchstens einmal je Stillstand: Ob das Spiel lädt oder steht, kann die Wache nicht sicher wissen."""
        still = time.monotonic()-self.bild if self.bild and self.bilder >= GELADEN else 0
        if self.hinweis and still < 2:
            self.hinweis = False
            self.merk('pictures are coming again')
        elif not self.hinweis and still > OHNE_BILD:
            self.hinweis = True
            vorne = self.spiel_vorn()
            self.merk('no picture for %.0f s, graphics chip not fully busy, game %s' % (still, 'in front' if vorne else 'not in front'))
            if vorne:
                sagen('No new picture for %.0f seconds. Please wait a moment. If it stays like this, quit the game here (%s).' %
                      (still, 'button "Quit game"' if FUER_APP else 'Ctrl+C'), 'note')

    def run(self):
        try:
            while not self.schluss.wait(self.takt):
                self.lies()
                if self.haenger:
                    break
                self.mitlesen('blick')
                grund = self.regel.blick()
                if not grund:
                    if self.verdacht and self.regel.fertig is not None and self.regel.uhr()-self.regel.fertig < 3:
                        self.verdacht = None        # es ging weiter
                        self.merk('it goes on')
                    self.ohne_bild()
                    continue
                self.verdacht = grund
                if self.streng or self.spiel_vorn():
                    self.haenger = grund
                    break
                if self.gemeldet != self.regel.fertig:      # je Stillstand einmal
                    self.gemeldet = self.regel.fertig
                    self.merk('suspected, not stopped (the game is not in front): '+grund)
                    sagen('The graphics chip is not getting done right now. Bring the game to the front. If it stays stuck, quit it '
                          'here (%s).' % ('button "Quit game"' if FUER_APP else 'Ctrl+C'), 'note')
            if self.haenger:
                self.eingreifen()
            self.lies()         # was im letzten Augenblick noch kam
        except Exception as err:        # die Wache darf ausfallen, das Spiel nicht
            self.merk('the guard failed: %r' % err)

    def festhalten(self):
        """Merkdatei und "M3/M4 Experimental Shader Speedup" aus, einmal je Lauf. Ein Fehler dabei darf das Beenden nicht aufhalten."""
        if self.gemerkt:
            return
        self.gemerkt = True
        self.merk('HANG: '+self.haenger)
        try:
            merken(self.orte, self.ordner.name, self.haenger, not self.nachsicht)      # mit Nachsicht entscheidet nachher.py, ob es dabei bleibt
        except OSError as err:
            self.merk('the restart note could not be written: %r' % err)
        self.zurueck = self.zurueck or zurueck(self.orte, self.ordner)+ohne_alias(self.orte, self.ordner)

    def eingreifen(self):
        selbst = bool(self.regel.bremse)
        sagen('\nThe graphics chip %s. The game is being closed right away …' % ('had an error' if self.fehler() else 'hangs'), 'step')
        self.festhalten()
        self.weg(4 if selbst else 1)    # die Notbremse beendet es selbst; nach einer Fehlerzeile kommen noch Einzelheiten ins Protokoll
        for _ in range(3):
            if self.job.returncode is not None:
                return
            self.merk('closing the game')
            self.beenden()
            self.weg(self.geduld/3)
        if self.job.returncode is None:
            self.merk('the game cannot be closed')
            sichern(self.ordner)
            sagen('\nThe game cannot be closed. Please restart your Mac now (Apple menu, Restart…).\nIf that does not work, hold '
                  'the power button for 10 seconds. Your original save is safe.'+self.zurueck, 'hang')

    def fehler(self):
        """War es ein Fehler der Karte und kein Stillstand ohne Fehler?"""
        return self.haenger.startswith(('graphics error', 'macOS')) or 'liegt ein Fehler' in self.haenger

    def weg(self, sek):
        bis = time.monotonic()+sek
        while self.job.returncode is None and time.monotonic() < bis:
            time.sleep(.1)

    def urteil(self, code, abbruch=False):
        """Nach dem Spielende: was die Wache gesehen hat; bei einem Hänger liegt danach auch die Merkdatei da. Nach einem
        Abbruch sagt der Code nichts, dann zählt nur, ob die Karte bis zuletzt stand."""
        mitten = code != 0 or abbruch
        wie = 'was stopped' if abbruch else 'ended with code %s' % code
        self.schluss.set()
        self.join(20)
        if not self.haenger and code == NOTBREMSE:
            self.haenger = 'emergency stop (code 97)'
        zuletzt = False
        if not self.haenger and self.offen:     # zu Ende, bevor die Brücke etwas dazu sagen konnte
            self.haenger = self.offen[1]
            zuletzt = bool(self.nachsicht) and (code == 0 or abbruch) and not self.verdacht      # der Mensch war schneller. Ob es ein Hänger war, sagt der Blick auf die Karte
        if not self.haenger and self.verdacht and mitten:
            self.haenger = '%s while the graphics chip hung: %s' % (wie, self.verdacht)
        if not self.haenger and mitten and self.regel.flug and self.voll >= 90:     # auch wenn es ausging, bevor Notbremse und Wache dran waren
            self.haenger = '%s while no work was getting done (graphics chip %d %% busy)' % (wie, self.voll)
        berichte = kartenberichte(self.ordner, self.seit)
        nur_bericht = bool(berichte) and not self.haenger
        if nur_bericht and self.nachsicht and (self.weiter or code == 0 or abbruch):     # das Spiel ist nicht daran geendet
            nur_bericht = False
            self.merk('macOS reports a graphics error, the game did not end because of it: '+', '.join(berichte))
        if nur_bericht:
            self.haenger = 'macOS reports a graphics error: '+', '.join(berichte)
        if self.haenger:
            self.festhalten()
        if self.haenger or self.weiter:         # war die Platte im Spiel ganz voll, ist jetzt vielleicht wieder Platz. '' = es ist schon geschehen
            self.zurueck += ohne_alias(self.orte, self.ordner)
        self.merk('ended with code %s: %d frames, %d finished command buffers, longest gap between two frames %.1f s' % (
            code, self.bilder, self.regel.n, self.pause))
        self.buch.close()
        return dict(haenger=self.haenger, fehler=bool(self.haenger) and self.fehler(), nur_bericht=nur_bericht, berichte=berichte, weiter=self.weiter, zurueck=self.zurueck,
                    ohne_strahlen=self.ohne_strahlen, zuletzt=zuletzt, bilder=self.bilder,
                    auftraege=self.regel.n, laengste_pause_s=round(self.pause, 1), schutz_gemeldet=self.regel.schreiber)


def ausgesetzt(end):
    """Was man nach einem Spiel wissen soll, in dem die Karte ausgesetzt hat und es weiterging. Der Benchmark hat einen eigenen Spielstand"""
    n, zurueck = end['wache']['weiter'], end['wache'].get('zurueck', '')
    danach = (', %sright before the game ended. The chip is free again, so you can start the game again right away.' % ('the last time ' if n > 1 else '')
              if end['wache'].get('zuletzt') else ', and the game went on by itself.')
    return 'It dropped out %s in this session%s%s%s%s%s' % (
        'once' if n == 1 else '%d times' % n, danach, '' if 'benchmark' in end else ' Your progress is saved.',
        ' Since then it ran without ray tracing. The next start brings it back.' if end['wache'].get('ohne_strahlen') else '', zurueck,
        '' if 'share the session log' in zurueck else '\n\nIf this happens often, please send us the session log. It helps to find the reason.')


def schlusswort(run, end):
    """Das Letzte, was über das Spiel zu sagen ist. Nach einem guten Ende nur das."""
    code, wache = end.get('game_exit'), end.get('wache') or {}
    if wache.get('haenger'):
        with contextlib.suppress(OSError):
            kartenberichte(run, (run/'Start.json').stat().st_mtime)     # mancher Bericht kommt ein paar Sekunden später
        sichern(run)
        was = ('The graphics chip had an error. macOS reported it.' if wache.get('nur_bericht') else
               'The graphics chip dropped out right before the game ended, and it does not look free yet.' if wache.get('zuletzt') else
               'The graphics chip %s. The game was closed right away so that the Mac does not freeze with it.' % ('had an error' if wache.get('fehler') else 'hung'))
        if wache.get('gesperrt', True):
            sagen('\n'+was+wache.get('zurueck', '')+'\n\nPlease restart your Mac before you play again (Apple menu, Restart…). Until then the game does not start '
                  'here. Your original save is safe.', 'hang')
        else:
            sagen('\n'+was+wache.get('zurueck', '')+'\n\nThe chip is free again, so you can start the game again right away. If this happens again, restart your Mac '
                  'first. Your original save is safe.', 'end', code=code or 1)
    elif code not in (0, None) and not end.get('abbruch'):
        aus = ', but it had dropped out before that.'+wache.get('zurueck', '') if wache.get('weiter') else '.'
        sagen('\nThe game did not end normally (code %s). According to its log the graphics chip did not hang%s You can start the game '
              'again right away.' % (code, aus), 'end', code=code)
    else:
        sagen('\nThe game has ended.', 'end', code=0)
        if wache.get('weiter'):
            sagen(ausgesetzt(end), 'dropout')


def klartext(err):
    """Fehler von Python und Hilfsprogrammen in einem Satz, wie ihn ein Mensch versteht."""
    if isinstance(err, sp.TimeoutExpired):
        return 'A helper program does not answer: '+Path(str(err.cmd[0])).name
    if isinstance(err, sp.CalledProcessError):
        return 'A helper program failed: %s (code %s)' % (Path(str(err.cmd[0])).name, err.returncode)
    if isinstance(err, FileNotFoundError):
        return 'A file is missing: '+str(err.filename)
    if isinstance(err, PermissionError):
        return ('No access to %s. Allow it in System Settings, Privacy & Security, Files and Folders.' % err.filename)
    if isinstance(err, OSError) and err.errno == 28:
        return 'The disk is full.'
    return str(err)
