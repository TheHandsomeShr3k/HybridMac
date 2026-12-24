# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Schreibt, wie das Fenster von HybridMac.dmg aussieht: Groesse, Platz der zwei Symbole, Bild dahinter. Das steht in .DS_Store, einer kleinen
Datenbank des Finders. Der Finder selbst und Foundation schrieben den Benutzernamen dieses Macs mit hinein, darum entsteht sie hier von Hand.
   window.py VOLUME      ein eingehaengtes HFS+ mit HybridMac.app, Applications und .background/steps.tiff"""
import ctypes
import os
import plistlib
import struct
import sys
from pathlib import Path

BILD, NAME = '.background/steps.tiff', 'HybridMac'
FENSTER, SYMBOL = (660, 440), 112
ORTE = {'HybridMac.app': (180, 165), 'Applications': (480, 165)}
MAC = 2082844800                                                      # Sekunden von 1904 bis 1970


def volume_datum(ort):
    """Wann das Volume angelegt wurde. Daran und am Namen erkennt macOS es wieder."""
    class Fragen(ctypes.Structure):
        _fields_ = [('anzahl', ctypes.c_ushort), ('frei', ctypes.c_ushort), ('common', ctypes.c_uint32), ('vol', ctypes.c_uint32), ('dir', ctypes.c_uint32), ('file', ctypes.c_uint32), ('fork', ctypes.c_uint32)]
    aus = ctypes.create_string_buffer(64)
    fragen = Fragen(5, 0, 0, 0x80000000 | 0x2, 0, 0, 0)                 # ATTR_VOL_INFO, ATTR_VOL_CRTIME
    if ctypes.CDLL(None, use_errno=True).getattrlist(os.fsencode(ort), ctypes.byref(fragen), aus, ctypes.c_size_t(len(aus)), ctypes.c_ulong(0)):
        raise OSError(ctypes.get_errno(), 'getattrlist')
    return struct.unpack('<Iqq', aus.raw[:20])[1]


def alias(ort):
    """Der Verweis auf das Bild als "alias record", Fassung 2: feste Felder, dahinter benannte. Ohne Benutzer, ohne Pfade dieses Macs"""
    bild = ort/BILD
    ordner, datei, da = bild.parent.stat(), bild.stat(), volume_datum(ort)

    def feld(nr, inhalt):
        return struct.pack('>HH', nr, len(inhalt))+inhalt+b'\0'*(len(inhalt) % 2)

    def kurz(text, platz):
        return bytes([len(text)])+text.encode('ascii').ljust(platz-1, b'\0')

    def lang(text):
        return struct.pack('>H', len(text))+text.encode('utf-16-be')
    fest = (struct.pack('>H', 0)+kurz(NAME, 28)+struct.pack('>I2sHI', da+MAC, b'H+', 5, ordner.st_ino)+kurz(bild.name, 64) +
            struct.pack('>II8shhIH10x', datei.st_ino, int(datei.st_birthtime)+MAC, b'\0'*8, -1, -1, 0, 0))
    mehr = b''.join([feld(0, bild.parent.name.encode()), feld(1, struct.pack('>I', ordner.st_ino)), feld(2, ('%s:%s' % (NAME, BILD.replace('/', ':'))).encode()),
                     feld(14, lang(bild.name)), feld(15, lang(NAME)), feld(18, ('/'+BILD).encode()), feld(19, ('/Volumes/'+NAME).encode())])+struct.pack('>HH', 0xffff, 0)
    return struct.pack('>4xHH', 8+len(fest)+len(mehr), 2)+fest+mehr


def ds_store(eintraege):
    """Die Datei mit einem einzigen Blatt. `eintraege`: [(Name, Kennung, Art, Inhalt)]"""
    def satz(name, kennung, art, inhalt):
        return struct.pack('>I', len(name))+name.encode('utf-16-be')+kennung+art+(struct.pack('>I', len(inhalt)) if art == b'blob' else b'')+inhalt
    blatt = struct.pack('>II', 0, len(eintraege))+b''.join(satz(*e) for e in sorted(eintraege, key=lambda e: (e[0].lower(), e[1])))
    # Drei Bloecke: das Verzeichnis (2048 Byte bei 0x800), der Kopf der Datenbank (32 bei 0x20), das Blatt (4096 bei 0x1000). Der Rest ist frei, in Stuecken von 2 hoch n.
    if len(blatt) > 4096:
        raise ValueError('too much for one page')
    kopf = struct.pack('>5I', 2, 0, len(eintraege), 1, 4096)
    frei = {n: [1 << n] for n in [*range(6, 11), *range(13, 31)]}
    verzeichnis = (struct.pack('>II', 3, 0)+struct.pack('>3I', 0x800 | 11, 0x20 | 5, 0x1000 | 12).ljust(1024, b'\0')+struct.pack('>IB4sI', 1, 4, b'DSDB', 1) +
                   b''.join(struct.pack('>%dI' % (1+len(frei.get(n, []))), len(frei.get(n, [])), *frei.get(n, [])) for n in range(32)))
    inhalt = (struct.pack('>4s4I12x', b'Bud1', 0x800, 2048, 0x800, 0x1000 | 12)+kopf.ljust(32, b'\0')).ljust(0x800, b'\0')+verzeichnis.ljust(2048, b'\0')+blatt.ljust(4096, b'\0')
    return struct.pack('>I', 1)+inhalt


def main(ort):
    fenster = dict(WindowBounds='{{200, 120}, {%d, %d}}' % (FENSTER[0], FENSTER[1]+28), ShowToolbar=False, ShowStatusBar=False, ShowSidebar=False, ShowTabView=False, ShowPathbar=False,
                   ContainerShowSidebar=False)
    ansicht = dict(viewOptionsVersion=1, backgroundType=2, backgroundImageAlias=alias(ort), backgroundColorRed=1.0, backgroundColorGreen=1.0, backgroundColorBlue=1.0,
                   iconSize=float(SYMBOL), textSize=13.0, gridSpacing=100.0, gridOffsetX=0.0, gridOffsetY=0.0, scrollPositionX=0.0, scrollPositionY=0.0, arrangeBy='none',
                   showItemInfo=False, showIconPreview=True, labelOnBottom=True)
    zeilen = [('.', b'bwsp', b'blob', plistlib.dumps(fenster, fmt=plistlib.FMT_BINARY)), ('.', b'icvp', b'blob', plistlib.dumps(ansicht, fmt=plistlib.FMT_BINARY)),
              ('.', b'vSrn', b'long', struct.pack('>I', 1))]
    zeilen += [(name, b'Iloc', b'blob', struct.pack('>II', x, y)+b'\xff'*6+b'\0\0') for name, (x, y) in ORTE.items()]
    (ort/'.DS_Store').write_bytes(ds_store(zeilen))


if __name__ == '__main__':
    main(Path(sys.argv[1]))
