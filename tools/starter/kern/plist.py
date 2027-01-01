# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Eine Liste, die macOS als XML ausgibt, etwa die der angeschlossenen Geraete. Seinen Namen und seine Nummer sagt ein Geraet selbst, und macOS schreibt sie so hinein, wie sie kommen: Bei einem Spieler
begann eine mit einem Zeichen, das es in XML nicht gibt. Python liest die Liste dann gar nicht, und sein Fehler dafuer (ExpatError) ist kein ValueError. Darum ging das Fenster dort nicht auf."""
import plistlib
import re

VERBOTEN = re.compile('[^\t\n\r\x20-\ud7ff\ue000-\ufffd\U00010000-\U0010ffff]')


def lesen(roh, sonst):
    """`roh`: Bytes. `sonst`: was gilt, wenn es keine Liste ist"""
    for text in (lambda: roh, lambda: VERBOTEN.sub('', roh.decode('utf-8', 'replace')).encode()):       # zuerst, wie sie ist: So gut wie immer geht das
        try:
            return plistlib.loads(text())
        except Exception:                                      # je nachdem, was darin steht, kommen hier ein halbes Dutzend verschiedene
            pass
    return sonst
