# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die Regel, wann eine Grafikkarte hängt: 10 s lang kein fertiger Auftrag, und die Karte war dabei bei JEDEM Blick zu
mindestens 90 % beschäftigt. Sie greift, falls die Notbremse in der Brücke (nach 6 s) selbst nicht mehr drankommt.

Jeder fertige Auftrag schreibt sofort eine Zeile GPUCLOCK ins Protokoll. Die Regel löst nicht aus
  - vor dem ersten fertigen Auftrag,
  - bei leerer Karte (Laden, Bau von Shadern, verstecktes Fenster) oder wenn die Auslastung nicht lesbar ist,
  - wenn die Wache selbst angehalten war oder der Mac schlief (dann zählt es neu),
  - wenn seit 6 s gar keine Zeile mehr kam (Spiel zu Ende; im echten Hänger schreibt der Ton alle 2,5 s weiter).
Schreibt die Brücke einen Flugschreiber, muss auch dessen Zeile da sein: Dann ist bewiesen, dass ein Auftrag offen ist.
Im gesunden Lauf kostet das nichts, die Auslastung wird erst nach 3 s ohne fertigen Auftrag gelesen."""
import re
import subprocess as sp
import time


def auslastung():
    """Auslastung der Grafikkarte in Prozent, -1 = nicht lesbar."""
    try:
        t = sp.run(['/usr/sbin/ioreg', '-r', '-d', '1', '-w', '0', '-c', 'IOAccelerator'], capture_output=True, text=True,
                   timeout=3).stdout
    except (OSError, sp.SubprocessError):
        return -1
    w = [int(x) for x in re.findall(r'"Device Utilization %"=(\d+)', t)]
    return max(w) if w else -1


class Haengt:
    def __init__(self, grenze=10., voll=90, uhr=time.monotonic, last=auslastung):    # monotonic steht still, während der Mac schläft
        self.grenze, self.voll, self.uhr, self.last = grenze, voll, uhr, last
        self.vorher = self.zuletzt = uhr()
        self.fertig = self.bremse = None
        self.schreiber = self.flug = False
        self.n = 0
        self.neu()

    def neu(self):
        self.blicke, self.klein = 0, 100
        self.seit = self.letzter = None
        self.wenig = False

    def zeile(self, z):
        if z:
            self.zuletzt = self.uhr()
        if z.startswith(b'GPUCLOCK'):
            self.fertig = self.uhr()
            self.flug = False
            self.n += 1
            self.neu()
        elif b'winmac_metal: Waechter an:' in z:
            self.schreiber = b'Flugschreiber an' in z
        elif b'winmac_metal: FLUG seit' in z:
            self.flug = True
        elif b'WINMAC-NOTBREMSE: Seit' in z:
            self.bremse = z.decode('utf-8', 'replace').strip()

    def blick(self):
        """Grund zum Beenden oder None. Mindestens einmal je Sekunde aufrufen."""
        if self.bremse:
            return 'the bridge stopped by itself: '+self.bremse[:260]
        j = self.uhr()
        luecke = j-self.vorher
        self.vorher = j
        if self.fertig is None:
            return None
        if luecke > 3:                      # die Wache selbst stand: neu zählen
            self.fertig = self.zuletzt = j
            self.neu()
            return None
        if j-self.zuletzt > 6:              # gar keine Zeile mehr: das Spiel ist zu Ende
            self.neu()
            self.wenig = True
            return None
        if j-self.fertig < 3 or self.letzter is not None and j-self.letzter < 1:
            return None
        w = self.last()
        self.vorher = self.uhr()
        self.letzter = j
        if w < self.voll:                   # nicht voll oder nicht lesbar: ab dem nächsten vollen Blick volle 10 s
            self.blicke, self.klein = 0, 100
            self.seit = None
            self.wenig = True
            return None
        if self.seit is None:
            self.seit = j if self.wenig else self.fertig
        self.blicke += 1
        self.klein = min(self.klein, w)
        if j-self.seit < self.grenze or self.blicke < 5 or self.schreiber and not self.flug:
            return None
        return ('no finished command buffer for %.0f s, graphics chip at least %d %% busy in %d looks (after %d finished ones)' %
                (j-self.fertig, self.klein, self.blicke, self.n))
