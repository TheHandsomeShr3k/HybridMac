# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Die eigene Spielkopie. Der Mensch waehlt die exe selbst, hier wird sie nur gelesen und geprueft: nie gesucht, nie
kopiert, nie veraendert, nie hochgeladen. Einen eingebauten Ordner- oder Dateinamen gibt es nicht."""
import json
import mmap
import os
import re
import struct
from pathlib import Path

ANGABEN = 'MicrosoftGame.config'        # daraus liest unser Programm Titelnummer und Speicherplatz (run.rs)
ARCHIV = 'appdata0.rpf'                 # das erste, was das Spiel oeffnet (winmac-game, startup_archive)
KONSOLE = ('d3d12_xs.dll', 'd3d12_x.dll', 'xgameruntime.dll', 'xmem.dll')     # gibt es nur auf der Xbox Series
BENUTZER = '0009000000000001'           # der eine Benutzer, den unser Programm dem Spiel zeigt (xuser.rs, XUID)


class Ungeeignet(ValueError):
    """Diese Datei kann nicht das Spiel sein, mit dem Grund in einem Satz."""


def neben(ordner, name):
    """Datei im Ordner, Gross- und Kleinschreibung egal, wie unter Windows."""
    try:
        return next((p for p in ordner.iterdir() if p.name.lower() == name.lower()), None)
    except OSError:
        return None


def programm(datei):
    """Namen der DLLs, die ein 64-Bit-Windows-Programm laedt. Ungeeignet, wenn es keines ist."""
    with open(datei, 'rb') as h:
        if os.fstat(h.fileno()).st_size < 1024 or h.read(2) != b'MZ':
            raise Ungeeignet('This is not a Windows program.')
        with mmap.mmap(h.fileno(), 0, access=mmap.ACCESS_READ) as m:
            lies = lambda form, ab: struct.unpack_from('<'+form, m, ab)
            try:
                pe = lies('I', 0x3c)[0]
                if m[pe:pe+4] != b'PE\0\0':
                    raise Ungeeignet('This is not a Windows program.')
                maschine, abschnitte = lies('HH', pe+4)
                groesse, art = lies('HH', pe+20)
                magic = lies('H', pe+24)[0]
                if maschine != 0x8664 or magic != 0x20b:
                    raise Ungeeignet('This is not a 64-bit Windows program.')
                if art & 0x2000:
                    raise Ungeeignet('This is a library, not the game itself.')
                rva = lies('I', pe+24+112+8)[0]
                tafel = [lies('IIII', pe+24+groesse+40*i+8) for i in range(abschnitte)]      # Laenge, RVA, Laenge in der Datei, Ort

                def ort(r):
                    return next(p+r-v for lang, v, roh, p in tafel if v <= r < v+max(lang, roh))
                namen, ab = [], ort(rva) if rva else 0
                while rva and len(namen) < 512:
                    name = lies('I', ab+12)[0]
                    if not name:
                        break
                    p = ort(name)
                    namen.append(m[p:m.find(b'\0', p, p+256)].decode('ascii', 'replace').lower())
                    ab += 20
                return namen
            except (struct.error, IndexError, StopIteration):
                raise Ungeeignet('This Windows program is damaged or incomplete.') from None


def angaben(ordner):
    """(Titelnummer oder 0) aus den Angaben neben dem Spiel."""
    p = neben(ordner, ANGABEN)
    try:
        t = re.sub(r'<!--.*?-->', '', p.read_text(encoding='utf-8-sig', errors='replace'), flags=re.S) if p else ''
    except OSError:
        t = ''
    m = re.search(r'<TitleId>\s*([0-9A-Fa-f]{1,8})\s*</TitleId>', t)
    return int(m[1], 16) if m else 0


def spielstand_ort(ordner):
    """Wo das Spiel seine Spielstaende sucht, unter AppData/Local/winmac/data (runtime.rs, xgamesave.rs)."""
    nummer = angaben(ordner)
    return Path('%08X' % nummer)/'saves'/BENUTZER/('00000000-0000-0000-0000-0000%08x' % nummer)


def pruefen(exe):
    """'' = damit kann gestartet werden, sonst ein Satz, was fehlt."""
    if not exe:
        return 'Choose the game first.'
    exe = Path(exe)
    try:
        if not exe.exists():
            return 'The game is not there any more. The folder may have moved.'
        if not exe.is_file() or exe.suffix.lower() != '.exe':
            return "Choose the game's .exe file."
        laedt = programm(exe)
        os.scandir(exe.parent).close()          # darf ich den Ordner lesen? Sonst saehe es aus, als fehlte daneben etwas
        fehlt = [n for n in (ANGABEN,) if not neben(exe.parent, n)]
        if not neben(exe.parent, ARCHIV) and not (exe.parent/'appdata0'/ARCHIV).is_file():
            fehlt.append(ARCHIV)
    except Ungeeignet as err:
        return str(err)
    except PermissionError:
        return 'macOS does not let the starter read this folder. Allow it in System Settings, Privacy & Security, Files and Folders.'
    except OSError as err:
        return 'The file cannot be read (%s).' % (err.strerror or err)
    if not set(laedt) & set(KONSOLE):
        return 'This is not the Xbox Series version of a game. WinMac runs only that one.'
    if fehlt:
        return 'The game is incomplete, next to it %s missing: %s.' % ('is' if len(fehlt) == 1 else 'are', ', '.join(fehlt))
    return ''


def merken(pfade_datei, exe):
    """Schreibt nur die zwei Felder der Spielauswahl in pfade.json, alles andere bleibt, wie das Einrichten es geschrieben hat."""
    exe = Path(exe).expanduser().resolve()
    grund = pruefen(exe)
    if grund:
        raise Ungeeignet(grund)
    try:
        daten = json.loads(pfade_datei.read_text(encoding='utf-8'))
        if not isinstance(daten, dict):
            raise ValueError
    except FileNotFoundError:
        daten = {'v': 1}
    except ValueError:
        raise ValueError('pfade.json is not readable, so the choice was not saved.') from None
    daten.update(spiel=str(exe.parent), spiel_exe=exe.name)
    pfade_datei.parent.mkdir(parents=True, exist_ok=True)
    neu = pfade_datei.with_name('%s.%d' % (pfade_datei.name, os.getpid()))
    neu.write_text(json.dumps(daten, ensure_ascii=False, indent=1)+'\n', encoding='utf-8')
    os.replace(neu, pfade_datei)
    return exe
