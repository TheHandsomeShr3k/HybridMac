# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Spielstände. Gespielt wird immer auf einer Kopie, das Original wird nie verändert. Was das Spiel dabei speichert, hebt der
Starter danach auf und nimmt es beim nächsten Start:   <Ordner von pfade.json>/Saves/<Titelnummer>/current
Der vorige Stand geht nie verloren, sondern wandert nach earlier/ (die letzten 10). Das Programm schreibt jeden Spielstand erst
vollständig in einen neuen Ordner und benennt ihn dann um (xgamesave.rs), darum ist auch nach einem Absturz nichts halb."""
import os
import re
import shutil
import time

from . import kopie, spiel

MENGE = 10
NAME = re.compile(r'\d{8}-\d{6}')


def leer(ordner):
    return not ordner or not ordner.is_dir() or not any(p.is_file() for p in ordner.rglob('*'))


class Staende:
    def __init__(self, orte):
        self.original = orte.spielstand
        self.ziel = spiel.spielstand_ort(orte.spiel) if orte.spiel else None
        self.ort = orte.ordner/'Saves'/(self.ziel.parts[0] if self.ziel else 'none')
        self.jetzt, self.frueher = self.ort/'current', self.ort/'earlier'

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

    def _einsetzen(self, quelle):
        self.ort.mkdir(parents=True, mode=0o700, exist_ok=True)
        neu = self.ort/('new.%d' % os.getpid())
        shutil.rmtree(neu, ignore_errors=True)
        kopie.ordner_kopieren(quelle.resolve(), neu.resolve(), self.ort.resolve())
        kopie.muss(kopie.abdruck(neu) == kopie.abdruck(quelle), 'The copy of the save does not match.')
        self._weglegen()
        neu.rename(self.jetzt)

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
