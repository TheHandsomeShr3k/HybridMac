# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Spielstände. Gespielt wird immer auf einer Kopie, das Original wird nie verändert. Was das Spiel dabei speichert, hebt der
Starter danach auf und nimmt es beim nächsten Start:   <Ordner von pfade.json>/Saves/<Titelnummer>/current
Der vorige Stand geht nie verloren, sondern wandert nach earlier/ (die letzten 10). Das Programm schreibt jeden Spielstand erst
vollständig in einen neuen Ordner und benennt ihn dann um (xgamesave.rs), darum ist auch nach einem Absturz nichts halb.
Einen Spielstand von woanders kopiert der Starter nach original/. Damit beginnt ein neues Spiel, und dort wird nur gelesen."""
import itertools
import os
import re
import shutil
import time
from pathlib import Path

from . import kopie, spiel

MENGE = 10
NAME = re.compile(r'\d{8}-\d{6}')
KENNUNG = re.compile(r'[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}')      # so heisst der Ordner eines Spielstands, mit der Titelnummer am Ende
WEG = ('target', '*', 'drive_c', 'users', '*', 'AppData', 'Local', 'winmac', 'data')      # vom Ordner eines WinMac zu seinen Daten (tools/macos/winmac.sh)
NICHTS = ('There is no save of this game in this folder. Choose the folder of the save itself, the folder of a WinMac you have played with, or the folder Saves of '
          'another HybridMac.')


def leer(ordner):
    return not ordner or not ordner.is_dir() or not any(p.is_file() for p in ordner.rglob('*'))


def zeit(ordner):
    """Wann in diesem Ordner zuletzt etwas gespeichert wurde"""
    return max((p.stat().st_mtime for p in ordner.rglob('*') if p.is_file()), default=0)


def datum(ordner):
    return time.strftime('%d %b %Y, %H:%M', time.localtime(zeit(ordner)))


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

    def _weglegen(self):
        if leer(self.jetzt):
            shutil.rmtree(self.jetzt, ignore_errors=True)
            return
        self.frueher.mkdir(parents=True, exist_ok=True)
        t, letzter = time.time(), (self.liste() or [''])[0]
        while time.strftime('%Y%m%d-%H%M%S', time.localtime(t)) <= letzter:      # immer neuer als der letzte, auch wenn die Uhr zurueckging
            t = max(t+1, time.mktime(time.strptime(letzter, '%Y%m%d-%H%M%S'))+1)
        self.jetzt.rename(self.frueher/time.strftime('%Y%m%d-%H%M%S', time.localtime(t)))
        for name in self.liste()[MENGE:]:
            shutil.rmtree(self.frueher/name)

    def _kopieren(self, quelle):
        self.ort.mkdir(parents=True, mode=0o700, exist_ok=True)
        neu = self.ort/('new.%d' % os.getpid())
        shutil.rmtree(neu, ignore_errors=True)
        vorher = kopie.abdruck(quelle)
        kopie.ordner_kopieren(quelle.resolve(), neu.resolve(), self.ort.resolve())
        kopie.muss(kopie.abdruck(neu) == vorher, 'The copy of the save does not match.')
        return neu

    def _einsetzen(self, quelle):
        neu = self._kopieren(quelle)
        self._weglegen()
        neu.rename(self.jetzt)

    def _ist_stand(self, o):
        """Ein Ordner mit Behaeltern NAME~PRUEFSUMME und ihren Fassungen (xgamesave.rs), oder einer, der nach diesem Spiel heisst: So lagen sie ganz frueher auch"""
        meiner = o.name == self.ziel.name
        return (meiner or not KENNUNG.fullmatch(o.name)) and any(o.glob('*~*/v*/manifest')) or meiner and any(p.is_file() for p in o.glob('*/*'))

    def finden(self, p):
        """Der Spielstand dieses Spiels in einem Ordner, None = keiner: der Ordner selbst oder einer mitten darin, sonst der neueste darunter. Gesucht wird nur da, wo
        WinMac und HybridMac sie ablegen, nie in die Tiefe"""
        for o in (p, p.parent, p.parent.parent):
            if self._ist_stand(o):
                return o
        weg, nummer = (*WEG, *self.ziel.parts), self.ziel.parts[0]
        orte = [*(q for i in range(len(weg)) for q in p.glob('/'.join(weg[i:]))), *(o/n for o in (p, p/nummer, p/'Saves'/nummer) for n in ('current', 'original'))]
        return max(filter(self._ist_stand, orte), key=zeit, default=None)

    def angebot(self):
        """Der neueste Spielstand, den ein WinMac auf diesem Mac hat, None = keiner. Nachgesehen wird in Ordnern WinMac… im Benutzerordner und in seinem Ordner
        Applications und beim Original neben uns: Dafuer fragt macOS nach keiner Erlaubnis. Wer schon einen uebernommen hat, bekommt keinen mehr angeboten"""
        if not self.ziel or not leer(self.original):
            return None
        orte = [*(p for o in (Path.home(), Path.home()/'Applications') for p in sorted(o.glob('[Ww]in[Mm]ac*')) if not p.is_symlink()), self.ordner/'original']
        return max(filter(None, map(self.finden, orte)), key=zeit, default=None)

    def uebernehmen(self, ordner=None):
        """Kopiert den Spielstand aus diesem Ordner (ohne Angabe: den angebotenen) nach original/. Wer hier schon gespielt hat, macht trotzdem dort weiter, bis er
        selbst umschaltet (zuruecksetzen). Rueckgabe: was geschehen ist und womit das naechste Spiel beginnt"""
        quelle = self.finden(Path(ordner).expanduser()) if ordner else self.angebot()
        kopie.muss(quelle, NICHTS if ordner else 'There is no WinMac with a save of this game in your home folder. Name the folder where the save is.')
        if leer(self.eigen) or kopie.abdruck(self.eigen) != kopie.abdruck(quelle):
            neu = self._kopieren(quelle)
            for p in (neu, *neu.rglob('*')):
                os.chflags(p, 0)                                      # im Finder geschuetzt: Das gilt dem Original, nicht unserer Kopie
                p.chmod(0o700 if p.is_dir() else 0o600)
            if self.eigen.exists():                                   # ein frueher uebernommener bleibt daneben liegen
                self.eigen.rename(next(p for i in itertools.count(1) for p in [self.ort/('original.before-%d' % i)] if not p.exists()))
            neu.rename(self.eigen)
        self.original = self.eigen.resolve()
        return 'The save from %s is copied. %s' % (datum(self.eigen), 'You have already played here, so the next start still continues from your last session.'
                                                   if self.quelle()[1] == 'session' else 'The next start begins with it.')

    def aufheben(self, profil, vorher):
        """Nach dem Spiel: neue Spielstände übernehmen. `vorher` ist der Abdruck dessen, womit der Lauf begann. Rückgabe: Satz oder ''."""
        hier = kopie.im_profil(profil, self.ziel)
        if leer(hier):
            return 'The game left no save behind. Your last one stays.' if vorher else ''
        if kopie.abdruck(hier) == vorher:
            return ''
        self._einsetzen(hier)
        return 'Your progress is saved. The next start continues from here.'

    def zuruecksetzen(self):
        """Beim nächsten Mal wieder vom Original. Der bisherige Stand liegt danach in earlier/."""
        self._weglegen()
        return self.satz()

    def holen(self, name):
        kopie.muss(name in self.liste(), 'There is no such earlier save.')
        quelle = self.frueher/name
        self._einsetzen(quelle)
        return self.satz()
