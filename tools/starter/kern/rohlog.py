# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Haelt das rohe Protokoll eines Laufs unter 200 MB, auch wenn jemand stundenlang spielt (rund 2,5 MB je Minute, gemessen am
24.12.2026). Waehrend des Spiels gibt `kuerzen` die Mitte der Datei an die Platte zurueck. Ihre Laenge bleibt dabei gleich, darum
schreibt das Spiel einfach weiter. Nach dem Spiel macht `glaetten` wieder eine gewoehnliche Textdatei daraus."""
import contextlib
import fcntl
import os
import struct
import threading
import time

HOECHSTENS, KOPF, ENDE = 180*2**20, 16*2**20, 80*2**20      # Bytes; der Rest bis 200 MB ist fuer die uebrigen Aufzeichnungen
TAKT = 30               # s
BLOCK = 2**16
F_PUNCHHOLE = 99        # <sys/fcntl.h>; Python 3.9 kennt den Namen noch nicht
LUECKE = b'[cut by HybridMac]'
LUECKEN = (LUECKE, b'[cut by WinMac Hybrid]')      # die zweite schrieben die Fassungen bis zum 24.12.2026; ihre Protokolle lassen sich weiter packen
EINER = threading.Lock()        # am Spielende darf `kuerzen` nicht in die Datei greifen, die `glaetten` gerade liest


def kuerzen(p):
    """Anfang (dort stehen die Einstellungen) und Ende bleiben. Rueckgabe: ob etwas zu tun war."""
    with EINER, p.open('r+b') as h:
        s = os.fstat(h.fileno())
        ab, bis = KOPF, (s.st_size-ENDE)//BLOCK*BLOCK
        if s.st_blocks*512 <= HOECHSTENS or bis <= ab:
            return False
        fcntl.fcntl(h, F_PUNCHHOLE, struct.pack('=IIqq', 0, 0, ab, bis-ab))
        return True


def aufpassen(p, job):
    """Laeuft als eigener Faden neben dem Spiel. Ein Fehler hier darf weder das Spiel noch die Wache stoeren."""
    with contextlib.suppress(OSError):
        while job.poll() is None:
            kuerzen(p)
            time.sleep(TAKT)


def glaetten(p):
    """Schreibt die Datei ohne ihre Luecken neu, mit einem Hinweis an jeder Stelle. Rueckgabe: ausgelassene Bytes."""
    with EINER:
        return _glaetten(p)


def _glaetten(p):
    fd = os.open(p, os.O_RDONLY)
    neu = p.with_name(p.name+'.neu')
    try:
        os.fsync(fd)        # was noch nicht auf der Platte ist, koennte sonst als Luecke gelten
        groesse, stelle, stuecke = os.fstat(fd).st_size, 0, []
        while stelle < groesse:
            try:
                ab = os.lseek(fd, stelle, os.SEEK_DATA)
            except OSError:         # dahinter kommt nichts mehr
                break
            stelle = os.lseek(fd, ab, os.SEEK_HOLE)
            stuecke.append((ab, stelle))
        if len(stuecke) < 2:
            return 0
        weg = 0
        with neu.open('wb') as aus:
            for nr, (ab, bis) in enumerate(stuecke):
                if nr:
                    fehlt = ab-stuecke[nr-1][1]
                    weg += fehlt
                    aus.write(b'\n%s %.1f MB were left out here to save disk space.\n' % (LUECKE, fehlt/1e6))
                    ab += os.pread(fd, BLOCK, ab).find(b'\n')+1     # die angeschnittene Zeile
                while ab < bis:
                    teil = os.pread(fd, min(2**20, bis-ab), ab)
                    aus.write(teil)
                    ab += len(teil)
        os.replace(neu, p)
        return weg
    finally:
        os.close(fd)
        neu.unlink(missing_ok=True)
