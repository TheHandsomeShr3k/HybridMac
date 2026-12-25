# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Spielstände. Gespielt wird immer auf einer Kopie, das Original wird nie verändert. Was das Spiel dabei speichert, hebt der
Starter danach auf und nimmt es beim nächsten Start:   <Ordner von pfade.json>/Saves/<Titelnummer>/current
Der vorige Stand wandert nach earlier/: vor Sitzungen die letzten 10, und was jemand selbst für einen anderen verlässt, für immer. Das
Programm schreibt jeden Spielstand erst vollständig in einen neuen Ordner und benennt ihn dann um (xgamesave.rs), darum ist auch nach
einem Absturz nichts halb.
Einen Spielstand von woanders (einfuhr.py) kopiert der Starter nach original/. Damit beginnt ein neues Spiel, und dort wird nur gelesen."""
import contextlib
import os
import re
import shutil
import time

from . import einfuhr, kopie, spiel
from .einfuhr import datum

MENGE = 10
# So heisst ein Stand in earlier/: wann er weichen musste, und wem. Einer Sitzung, dazugelegten Plaetzen (-add), als uebernommener dem naechsten von woanders (-import), oder
# jemand hat selbst einen anderen gewaehlt (-own). Die letzten beiden loescht niemand: Das Fenster verspricht, dass man jederzeit zurueckkann
FEST = ('-import', '-own')
ARTEN = ('', '-add', *FEST)
NAME = re.compile(r'\d{8}-\d{6}(%s)' % '|'.join(ARTEN))


def leer(ordner):
    try:
        return not ordner or not ordner.is_dir() or not any(p.is_file() for p in ordner.rglob('*'))
    except FileNotFoundError:               # er wandert gerade nach earlier/, waehrend das Fenster nachsieht. Liegt hier schon der naechste, gilt der
        return leer(ordner)


def derselbe(a, b):
    """Liegt in beiden Ordnern dasselbe, auch mit denselben Zeiten? Unser Programm nennt sie dem Spiel, und das erste HybridMac nahm falsche mit. Was sich nicht lesen
    laesst, gilt als etwas anderes, so haelt ein kaputter Ordner nichts auf"""
    bild = lambda o: (kopie.abdruck(o), {p.relative_to(o): p.stat().st_mtime_ns for p in o.rglob('manifest')})
    with contextlib.suppress(OSError, ValueError):
        return bild(a) == bild(b)
    return False


class Staende:
    def __init__(self, orte):
        self.ziel = spiel.spielstand_ort(orte.spiel) if orte.spiel else None
        self.ordner, self.ort = orte.ordner, orte.ordner/'Saves'/(self.ziel.parts[0] if self.ziel else 'none')
        self.jetzt, self.frueher, self.eigen = self.ort/'current', self.ort/'earlier', self.ort/'original'
        self.original = orte.spielstand if leer(self.eigen) else self.eigen.resolve()      # was jemand uebernommen hat, geht vor

    def quelle(self):
        """(Ordner oder None, 'session' | 'original' | 'new'), womit der nächste Start beginnt."""
        if not leer(self.jetzt):
            return self.jetzt.resolve(), 'session'
        if not leer(self.original):
            return self.original, 'original'
        return None, 'new'

    def satz(self):
        art = self.quelle()[1]
        if art == 'session':
            return 'Continues from your last session.'
        return 'Starts from your original save.' if art == 'original' else 'Starts a new game.'

    def liste(self):
        """Frühere Stände, neuester zuerst."""
        return sorted((p.name for p in self.frueher.glob('*') if NAME.fullmatch(p.name)), reverse=True) if self.frueher.is_dir() else []

    def _loeschen(self, ordner):
        """Erst umbenennen: Geht der Mac dabei aus, ist der Stand noch ganz da oder ganz weg, nie halb"""
        weg = self.ort/'old'
        shutil.rmtree(weg, ignore_errors=True)
        with contextlib.suppress(FileNotFoundError):
            shutil.rmtree(ordner.rename(weg), ignore_errors=True)

    def _weglegen(self, was=None, art='', schon=FEST):
        """Nach earlier/. Vor Sitzungen und vor dazugelegten Plaetzen bleiben je die letzten 10, was FEST ist, bleibt immer. Dafuer kommt es kein zweites Mal hinein, wenn
        genau dieser Stand dort `schon` unter einer dieser Arten liegt"""
        was = was or self.jetzt
        if leer(was) or art in FEST and any(derselbe(self.frueher/n, was) for n in self.liste() if n[15:] in schon):
            return self._loeschen(was)
        self.frueher.mkdir(parents=True, exist_ok=True)
        t, letzter = time.time(), (self.liste() or [''])[0][:15]
        while time.strftime('%Y%m%d-%H%M%S', time.localtime(t)) <= letzter:      # immer neuer als der letzte, auch wenn die Uhr zurueckging
            t = max(t+1, time.mktime(time.strptime(letzter, '%Y%m%d-%H%M%S'))+1)
        was.rename(self.frueher/(time.strftime('%Y%m%d-%H%M%S', time.localtime(t))+art))
        for name in [n for n in self.liste() if n[15:] == art and art not in FEST][MENGE:]:
            self._loeschen(self.frueher/name)

    @contextlib.contextmanager
    def _neuer(self, quelle=None):
        """Hier entsteht ein neuer Stand, leer oder als Kopie. Erst wenn alles darin liegt, bekommt er seinen Namen. Geht etwas schief, bleibt nichts davon liegen"""
        self.ort.mkdir(parents=True, mode=0o700, exist_ok=True)
        neu = self.ort.resolve()/('new.%d-%d' % (os.getpid(), time.monotonic_ns()))      # waehrend `holen` entsteht vielleicht noch einer
        try:
            if quelle:
                vorher = kopie.abdruck(quelle)
                kopie.ordner_kopieren(quelle.resolve(), neu, self.ort.resolve())
                kopie.muss(kopie.abdruck(neu) == vorher, 'The copy of the save does not match.')
                for p in (neu, *neu.rglob('*')):
                    os.chflags(p, 0)                                  # im Finder geschuetzt: Das gilt dem Original, nicht unserer Kopie
                    p.chmod(0o700 if p.is_dir() else 0o600)
            else:
                neu.mkdir(mode=0o700)
            yield neu
        finally:
            shutil.rmtree(neu, ignore_errors=True)

    def andere(self, ort=None):
        """[Stand], die sich uebernehmen lassen: aus diesem Ordner oder dieser Datei, ohne Angabe von allen Ports auf diesem Mac"""
        return einfuhr.ansehen(ort, self.ziel.parts[0]) if ort else einfuhr.suchen(self.ziel.parts[0], self.ordner/'original')

    def angebot(self):
        """Der neueste Spielstand, den ein anderer Port auf diesem Mac hat, None = keiner. Wer schon einen uebernommen hat, bekommt keinen mehr angeboten"""
        return next(iter(self.andere()), None) if self.ziel and leer(self.original) else None

    def _waehlen(self, ort):
        da = self.andere(ort)
        kopie.muss(da, 'No save was found in the usual places. Desktop, Documents and Downloads are not among them. Name the file or the folder where the save is.')
        return da[0]

    def uebernehmen(self, ort=None, gleich=False):
        """Kopiert einen Spielstand von woanders in unserer Form nach original/. Wer hier schon gespielt hat, macht trotzdem dort weiter, bis er umschaltet
        (zuruecksetzen), `gleich` tut das sofort. Bringt der neue kein Profil und keine Einstellungen mit, bleiben die von hier. Rueckgabe: was geschehen ist"""
        stand, hier, vorher = self._waehlen(ort), self.quelle()[0], ''
        namen, meine = {p.name for p in stand.alle}, einfuhr.im_ordner(hier, 3, self.ziel.parts[0], eigen=True)[0] if hier else []
        with self._neuer() as neu:
            einfuhr.schreiben([*stand.alle, *(p for s in meine for p in s.alle if p.name not in namen and not einfuhr.ist_platz(p.name))], neu)
            if not derselbe(self.eigen, neu):
                vorher = '' if leer(self.eigen) else ' The one you copied before is kept too, you can go back to it at any time.'
                self._weglegen(self.eigen, '-import')
                neu.rename(self.eigen)
        self.original = self.eigen.resolve()
        satz = 'The save from %s is copied.%s ' % (datum(stand.wann), stand.schaden)
        if self.quelle()[1] != 'session':
            return satz+'The next start begins with it.'+vorher
        if not gleich:
            return satz+'You have already played here, so the next start still continues from your last session.'+vorher
        self._weglegen(art='-own')
        return satz+'The next start begins with it. Your own session is not lost, you can go back to it at any time.'+vorher

    def freie(self, stand):
        """Seine Plaetze, die in dem Stand noch frei sind, mit dem der naechste Start beginnt"""
        hier = self.quelle()[0]
        return [p for p in stand.plaetze if not einfuhr.belegt(p, hier)] if hier else []

    def dazu(self, ort):
        """Legt Plaetze von woanders zu den eigenen, aber nur auf freie: Ueberschrieben wird keiner. Wie es vorher war, liegt danach in earlier/"""
        stand, hier = self._waehlen(ort), self.quelle()[0]
        frei = self.freie(stand)
        kopie.muss(hier, 'There is no save here yet that something could be added to.')
        kopie.muss(frei, 'Your save already has every one of these slots, so nothing was added.')
        with self._neuer(hier) as neu:
            einfuhr.schreiben(frei, neu)
            self._weglegen(art='-add')
            neu.rename(self.jetzt)
        n = len(stand.plaetze)-len(frei)
        return 'Added to your save: %s.%s%s' % (', '.join('“%s”' % p.titel if p.titel else p.name for p in frei), stand.schaden, '' if not n else
                                                ' One slot was left out, because you already use it.' if n == 1 else ' %d slots were left out, because you already use them.' % n)

    def aufheben(self, profil, vorher):
        """Nach dem Spiel: neue Spielstände übernehmen. `vorher` ist der Abdruck dessen, womit der Lauf begann. Rückgabe: Satz oder ''."""
        hier = kopie.im_profil(profil, self.ziel)
        if leer(hier):
            return 'The game left no save behind. Your last one stays.' if vorher else ''
        if kopie.abdruck(hier) == vorher:
            return ''
        with self._neuer(hier) as neu:
            self._weglegen()
            neu.rename(self.jetzt)
        return 'Your progress is saved. The next start continues from here.'

    def zuruecksetzen(self):
        """Beim nächsten Mal wieder vom Original. Der bisherige Stand liegt danach in earlier/. Wer ihn nur von dort geholt und nicht damit gespielt hat, findet ihn
        an seinem alten Platz, so auch in `holen`"""
        self._weglegen(art='-own', schon=ARTEN)
        return self.satz()

    def holen(self, name, zuerst=lambda: None):
        """`zuerst` legt vielleicht noch einen Stand nach earlier/ (lauf.nachholen). Dann waere der aelteste von zehn weg, darum gibt es die Kopie schon vorher"""
        kopie.muss(name in self.liste(), 'There is no such earlier save.')
        with self._neuer(self.frueher/name) as neu:
            zuerst()
            self._weglegen(art='-own', schon=ARTEN)
            neu.rename(self.jetzt)
        return self.satz()
