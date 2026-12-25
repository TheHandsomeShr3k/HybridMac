# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Spielstaende von woanders: finden, ansehen, pruefen und in unsere Form bringen. Die Quelle wird nur gelesen, auch eine ZIP-Datei packt hier niemand aus.
So legt ihn unser Programm ab (xgamesave.rs), WinMac und vodka-macos tun es genauso. Von den uebrigen Ports ist das angenommen, nicht gesehen:
   <Daten>/<Titelnummer>/saves/<Benutzer>/<Kennung mit der Titelnummer am Ende>/NAME~PRUEFSUMME/v<N>/{manifest, 0, 1}
Ein Ordner NAME~PRUEFSUMME ist ein Behaelter, meist ein Speicherplatz des Spiels. Das manifest nennt seinen Namen und die Namen seiner Dateien, die Pruefsumme
gehoert zum Namen. Ganz frueher hiess der Ordner nur NAME, und seine Dateien hiessen so, wie es heute im manifest steht.
Datei 0 hat das Spiel verschluesselt, und sie bleibt zu. In Datei 1 stehen lesbar deren Laenge, die Zeit und der Name, den das Spiel beim Laden zeigt. An welcher
Stelle, ist an eigenen Spielstaenden abgelesen. Entschluesselt wurde dafuer nichts."""
import contextlib
import fnmatch
import os
import re
import stat
import struct
import time
import unicodedata
import zipfile
from collections import deque, namedtuple
from pathlib import Path

from .kopie import muss

KENNUNG = re.compile(r'0{8}-(?:0{4}-){3}0{4}([0-9A-Fa-f]{8})')
JEDE_KENNUNG = '00000000-0000-0000-0000-*'
FASSUNG, BEHAELTER = re.compile(r'v([1-9]\d{0,17})'), re.compile(r'.+~[0-9a-f]{16}')
NAME = re.compile(r'(?:[A-Za-z0-9_/]*/)?(?!.*\.\.)[A-Za-z0-9_.-]*[A-Za-z0-9_-]')      # was als Name eines Behaelters gilt (xgamesave.rs, valid_container)
JE_DATEI, ZUSAMMEN = 16 << 20, 256 << 20      # mehr nimmt unser Programm dem Spiel nicht ab (MAX_UPDATE, QUOTA)
VIELE = 5000                                  # so viele Eintraege sieht das Suchen in dem Ordner oder der ZIP-Datei an, die jemand waehlt
VON_MACOS = {'Applications', 'Desktop', 'Documents', 'Downloads', 'Library', 'Movies', 'Music', 'Pictures', 'Public'}
# Vom Ordner eines Ports zu seinen Daten: im Wine-Profil unter seinem Namen, oder gleich im Ordner
PROFIL = tuple('drive_c/users/*/AppData/%s/data' % n for n in ('Local/*', 'Local/*/*', 'Roaming/*'))
IM_PORT = (*('target/*/'+p for p in PROFIL), 'user/data', 'user', 'data', 'Saves')
IMMER = re.compile('|'.join((r'data|saves|v\d+|\d{16}|[0-9A-Fa-f]{8}', BEHAELTER.pattern, KENNUNG.pattern)))      # so heissen die Ordner bei allen, das sagt niemandem etwas
# Feste Orte im Benutzerordner, so wie die Ports sie beschreiben
FEST = (('WinMac', 'Library/Application Support/WinMac/Saves'), ('vodka-macos', '.cache/vodka-macos/data'), ('vodka-macos', '.cache/vodka-macos-sixm/data'),
        ('MacBox', 'Library/Application Support/MacBox/data'), ('ScarlettMac', 'Library/Application Support/ScarlettMac/Saves/*'),
        *((port, 'Library/Caches/%s/wineprefix/%s' % (ordner, p)) for p in PROFIL for port, ordner in (
            ('MacBox GDK', 'macbox-gdk'), ('Palmera', 'palmera'), ('Florida Driving Sim', 'florida-driving-sim'))),
        *(('CrossOver', 'Library/Application Support/CrossOver/Bottles/*/'+p) for p in PROFIL))
UNLESBAR = 'A file in this save cannot be read, or it has just changed. Quit the program it belongs to, then try it again.'
NICHTS = 'There is no save of this game in it. Choose the ZIP file or the folder with the save, or the folder of the program you have played with.'
ZIP_HALB = 'This ZIP file is damaged, or it was not downloaded completely.'
ZIP_KAPUTT = 'This ZIP file is damaged, or packed in a way HybridMac does not know. Unpack it yourself, then choose the folder.'

Eintrag = namedtuple('Eintrag', 'groesse zeit lesen')      # lesen(n) gibt hoechstens n Byte. groesse -1 = ein Verweis, ihm folgt hier niemand


def datum(sekunden):
    return time.strftime('%d %b %Y, %H:%M', time.localtime(sekunden))


def erlaubt(e):
    muss(e.groesse >= 0, 'There is a link in the folder with the save. HybridMac only copies real files.')
    muss(e.groesse <= JE_DATEI, 'A file in this save is far too big.')


def inhalt(e):
    """Eine ganze Datei. Wie lang sie sein darf, steht vorher fest, darum fuellt auch eine boese den Speicher nicht"""
    erlaubt(e)
    try:
        b = e.lesen(e.groesse+1)
    except OSError:                                            # darf nicht gelesen werden, oder der andere Port hat den Platz eben neu gespeichert
        b = None
    muss(b is not None and len(b) == e.groesse, UNLESBAR)
    return b


# ---- Woher die Dateien kommen: ein Ordner oder eine ZIP-Datei, danach ist beides gleich --------------------------------------------------
def aus_ordner(wurzel, tiefe):
    """({Weg in Teilen: Eintrag}, ob alles angesehen wurde), die oberen Ordner zuerst"""
    dateien, offen, gesehen = {}, deque([((), str(wurzel))]), 0
    while offen:
        teile, ort = offen.popleft()
        try:
            with os.scandir(ort) as alle:
                for e in alle:
                    gesehen += 1
                    if gesehen > VIELE and tiefe > 1:          # ein einzelner Ordner haelt niemanden auf
                        return dateien, False
                    if e.name[0] == '.' and e.name != '.display':
                        continue
                    st, weg = e.stat(follow_symlinks=False), (*teile, e.name)
                    if stat.S_ISDIR(st.st_mode):
                        if len(weg) < tiefe:
                            offen.append((weg, e.path))
                    elif stat.S_ISREG(st.st_mode):
                        dateien[weg] = Eintrag(st.st_size, st.st_mtime_ns, lambda n, p=e.path: _anfang(p, n))
                    elif stat.S_ISLNK(st.st_mode):
                        dateien[weg] = Eintrag(-1, 0, None)
        except OSError:
            if not teile:
                raise
            fassung = FASSUNG.fullmatch(teile[-1])
            if fassung or BEHAELTER.fullmatch(teile[-1]):      # laesst sich nicht lesen. Der Platz soll nicht still fehlen, sondern als kaputt zaehlen
                dateien[(*teile, *(() if fassung else ('v1',)), 'manifest')] = Eintrag(1, 0, lambda n, p=ort: _anfang(p, n))
    return dateien, True


def _anfang(p, n):
    with open(os.open(p, os.O_RDONLY | os.O_NOFOLLOW), 'rb') as h:
        return h.read(n)


def zip_name(i):
    """Wie ein Eintrag heisst. macOS schreibt UTF-8 und sagt es nicht dazu, dann hat Python es als cp437 gelesen. Und die App gibt einen Weg mit zerlegten Umlauten
    weiter (a und Punkte), darum gilt ueberall die zusammengesetzte Form"""
    name = i.filename
    if not i.flag_bits & 0x800:
        with contextlib.suppress(UnicodeError):
            name = name.encode('cp437').decode()
    return unicodedata.normalize('NFC', name.replace('\\', '/'))


def aus_zip(datei):
    """{Weg in Teilen: Eintrag}. Geschrieben wird nie an einen Ort, den die ZIP-Datei nennt. Wer trotzdem einen nach draussen nennt, meint es nicht gut"""
    muss(datei.stat().st_size <= ZUSAMMEN, 'This file is far too big for a save.')
    # So beginnt jeder Eintrag im Verzeichnis, und zipfile laedt es immer ganz: Millionen davon fuellten den Speicher
    muss(datei.read_bytes().count(b'PK\1\2') <= VIELE, 'There are too many files in this ZIP file. Unpack it yourself, then choose the folder with the save.')
    try:
        z = zipfile.ZipFile(datei)
    except Exception as fehler:                                # an einer kaputten scheitert zipfile auf viele Arten, auch mit einem OSError
        raise ValueError(ZIP_HALB) from fehler

    def lesen(n, i):
        try:
            with z.open(i) as h:
                return h.read(n)
        except Exception as fehler:
            raise ValueError(ZIP_KAPUTT) from fehler
    dateien = {}
    for i in z.infolist():
        name = zip_name(i)
        teile = tuple(t for t in name.split('/') if t not in ('', '.'))
        # Ein Doppelpunkt allein ist kein Laufwerk: Was im Finder "5/12" heisst, heisst auf der Platte "5:12"
        muss(not re.match('/|[A-Za-z]:/', name) and '..' not in teile, 'This ZIP file points outside of itself. HybridMac does not open it.')
        muss(not stat.S_ISLNK(i.external_attr >> 16), 'There is a link in this ZIP file. HybridMac does not open it.')
        if name[-1:] == '/' or not teile or teile[0] == '__MACOSX' or teile[-1][0] == '.' and teile[-1] != '.display':
            continue
        muss(not i.flag_bits & 1, 'This ZIP file has a password. Unpack it yourself, then choose the folder.')
        muss(i.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED), ZIP_KAPUTT)      # die uebrigen packt Python nur in einem Stueck aus, egal wie gross es wird
        try:
            zeit = int(time.mktime((*i.date_time, 0, 0, -1)))*10**9 if i.date_time[0] > 1980 else 0      # 1980: Es steht keine darin
        except (ValueError, OverflowError):
            zeit = 0
        dateien[teile] = Eintrag(i.file_size, zeit, lambda n, i=i: lesen(n, i))
    return dateien


# ---- Die Form eines Behaelters -------------------------------------------------------------------------------------------------------------
def behaelter(name):
    """So heisst sein Ordner (xgamesave.rs, container_dir): der Name, das Ungewoehnliche darin als %XX, und seine Pruefsumme"""
    summe = 0xcbf2_9ce4_8422_2325                              # FNV-1a mit 64 Bit
    for b in name.encode():
        summe = (summe ^ b)*0x100_0000_01b3 % 2**64
    return '%s~%016x' % (re.sub(rb'[^A-Za-z0-9_-]', lambda m: b'%%%02X' % m[0][0], name.encode()).decode()[:100], summe)


def ist_platz(name):
    """Die Speicherplaetze zaehlt das Spiel durch. Was am Ende keine Nummer hat, gehoert dem Spieler: seine Einstellungen und sein Profil. Auch fuer Ordnernamen"""
    return name.split('~')[0][-1:].isdigit()


def belegt(p, ordner):
    """Hat dieser Spielstand den Platz schon, auch in der ganz alten Ablage?"""
    name = behaelter(p.name)
    return (ordner/name).exists() or (ordner/name.split('~')[0]).exists()


def klarname(datei):
    """Der Name hinter einem Ordner oder einer Datei der alten Ablage, None = gehoert nicht dazu"""
    if not re.fullmatch(r'(?:[A-Za-z0-9_-]|%[0-9A-F]{2})+', datei):
        return None
    try:
        return re.sub(rb'%(..)', lambda m: bytes([int(m[1], 16)]), datei.encode()).decode()
    except UnicodeDecodeError:
        return None


def manifest(name, anzeige, dateien):
    return b''.join(struct.pack('<I', len(s))+s for s in (t.encode() for t in (name, anzeige, *dateien)))


def manifest_lesen(e):
    """[Name, Anzeigename, Namen der Dateien ...], None = es ist keines"""
    if e is None or e.groesse > 1 << 16:
        return None
    b, namen = inhalt(e), []
    try:
        while b:
            n = struct.unpack_from('<I', b)[0]+4
            muss(len(b) >= n, '')
            namen.append(b[4:n].decode())
            b = b[n:]
    except (struct.error, ValueError):
        return None
    return namen if len(namen) > 2 else None


class Platz:
    """Ein Behaelter in seiner neuesten vollstaendigen Fassung, wie ihn auch unser Programm nimmt (xgamesave.rs, current).
    `fassungen`: {Nummer: {Dateiname: Eintrag}}, 0 = die ganz alte Ablage"""

    def __init__(self, ordner, fassungen):
        for nummer, f in sorted(fassungen.items(), key=lambda x: -x[0]):
            namen = manifest_lesen(f.get('manifest')) if nummer else [klarname(ordner), inhalt(f['.display']).decode('utf-8', 'ignore') if '.display' in f else '']
            if namen and all(str(i) in f for i in range(len(namen)-2)):
                break
        else:
            raise ValueError('One slot is not complete. Each slot needs its three files manifest, 0 and 1.')
        self.name, self.anzeige, *dateien = namen
        self.nummer = nummer or 1
        if nummer:
            self.dateien, self.zeit = [(n, f[str(i)]) for i, n in enumerate(dateien)], f['manifest'].zeit
        else:
            self.dateien = sorted(((klarname(n), e) for n, e in f.items() if klarname(n)), key=lambda x: x[0])
            self.zeit = max(e.zeit for _, e in self.dateien)
        muss(NAME.fullmatch(self.name) and len(self.name) <= 256, 'One slot has a name the game cannot use.')
        for _, e in self.dateien:
            erlaubt(e)
        self.titel, self.wann, self.passt = '', self.zeit/1e9, False
        if len(self.dateien) == 2 and self.dateien[1][1].groesse == 296:      # der Kopf
            k = inhalt(self.dateien[1][1])
            laenge, wann = struct.unpack_from('<4xI8xQ', k)
            muss(laenge == self.dateien[0][1].groesse, 'One slot is cut off, or its files do not belong together. Copy or download it once more.')
            self.passt = True
            zeichen = k[36:].decode('utf-16-le', 'replace').split('\0')[0]
            self.titel = ' '.join(''.join(c for c in zeichen if c.isprintable() or c.isspace()).split())      # manche Leerzeichen gelten als nicht druckbar
            self.wann = wann if 0 < wann < time.time()+60 else self.wann
        # Sonst liegt nur eine Sekunde dazwischen. Mehr heisst: Beim Herunterladen oder Umkopieren ging die Dateizeit verloren, oder eine ZIP-Datei meint die
        # Uhrzeit eines anderen Landes. Im Kopf steht die richtige
        if abs(self.wann-self.zeit/1e9) > 60:
            self.zeit, self.dateien = self.wann*10**9, [(n, e._replace(zeit=0)) for n, e in self.dateien]
        self.zeit = self.zeit or time.time_ns()


def schreiben(plaetze, ziel):
    """Legt Behaelter genau so in einen Ordner, wie unser Programm sie liest. Auch die Zeiten kommen mit, denn unser Programm nennt sie dem Spiel"""
    for p in plaetze:
        o = ziel/behaelter(p.name)/('v%d' % p.nummer)
        o.parent.mkdir(mode=0o700)
        o.mkdir(mode=0o700)
        for i, (_, e) in enumerate(p.dateien):
            _legen(o/str(i), inhalt(e), e.zeit or p.zeit)
        _legen(o/'manifest', manifest(p.name, p.anzeige, [n for n, _ in p.dateien]), p.zeit)


def _legen(ort, b, zeit):
    with open(os.open(ort, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'wb') as h:
        h.write(b)
    os.utime(ort, ns=(zeit, zeit))


# ---- Spielstaende in diesen Dateien erkennen ------------------------------------------------------------------------------------------------
class Stand:
    """Einer, den man uebernehmen kann. `pfad` fuehrt wieder zu ihm, auch mitten in eine ZIP-Datei, `port` und `stelle` sagen, wo er herkommt"""

    def __init__(self, wurzel, alle, kaputt):
        self.wurzel, self.alle, self.kaputt = wurzel, alle, kaputt
        self.plaetze = sorted((p for p in alle if ist_platz(p.name)), key=lambda p: -p.wann)
        self.wann = self.plaetze[0].wann if self.plaetze else 0
        self.schaden = ' One part of it is damaged and was left out.' if len(kaputt) == 1 else ' %d parts of it are damaged and were left out.' % len(kaputt) if kaputt else ''
        self.pfad = self.port = self.stelle = ''


def titel_in(teile):
    """Zu welchem Spiel ein Weg gehoert, None = er sagt es nicht. Lauter Nullen schreiben Ports, die die Nummer nicht kannten"""
    return next((m[1].upper() for m in map(KENNUNG.fullmatch, reversed(teile)) if m and int(m[1], 16)), None)


def erkennen(dateien, ueber, titel, eigen=False):
    """([Stand], [Satz, was mit einem nicht stimmt]). `ueber` ist der Weg bis zu diesen Dateien. Bei einem von hier (`eigen`) steht das Spiel fest, und er darf auch
    noch keinen Platz haben, sondern nur Einstellungen"""
    ordner, staende = {}, {}
    for (*o, name), e in dateien.items():
        ordner.setdefault(tuple(o), {})[name] = e
    for o, f in ordner.items():
        dieser, darueber = ((*ueber, *o)[-1:] or ('',))[0], ((*ueber, *o)[-2:-1] or ('',))[0]
        m, im_behaelter = FASSUNG.fullmatch(dieser), BEHAELTER.fullmatch(darueber)
        if im_behaelter and not m or darueber.endswith('.gone'):                                 # nie fertig geschrieben (v<N>.new) oder schon geloescht
            continue
        if m and im_behaelter:
            wurzel, b, nummer = o[:-2], o[:-1], int(m[1])
        elif 'manifest' in f and (m or '0' in f):                                                # die drei Dateien ohne ihren Behaelter, jedes Mal ein eigener Stand
            wurzel, b, nummer = o, o, 1
        elif KENNUNG.fullmatch(darueber) and klarname(dieser) and any(map(klarname, f)):         # die ganz alte Ablage
            wurzel, b, nummer = o[:-1], o, 0
        else:
            continue
        staende.setdefault(wurzel, {}).setdefault(b, {})[nummer] = f
    gut, saetze = [], []
    for wurzel, teile in staende.items():
        meiner = titel_in((*ueber, *wurzel))
        if meiner not in (None, titel):
            saetze.append('This save belongs to another game.')
            continue
        alle, kaputt = {}, []
        for b, fassungen in sorted(teile.items()):
            try:
                p = Platz(((*ueber, *b)[-1:] or ('',))[0], fassungen)
            except ValueError as fehler:
                kaputt.append(str(fehler))
                continue
            if p.name not in alle or alle[p.name].zeit < p.zeit:
                alle[p.name] = p
        s = Stand(wurzel, list(alle.values()), kaputt)
        if sum(e.groesse for p in s.alle for _, e in p.dateien) > ZUSAMMEN:
            saetze.append('This save is far too big.')
        elif not s.plaetze and not eigen:
            saetze += kaputt or ['There is no slot in this save, only settings.']
        elif eigen or meiner or any(p.passt for p in s.plaetze):      # sagt der Weg nicht, zu welchem Spiel er gehoert, muss es der Kopf eines Platzes tun
            gut.append(s)
        else:
            saetze.append('HybridMac cannot tell which game this save belongs to.')
    return sorted(gut, key=lambda s: -s.wann), saetze


def im_ordner(o, tiefe, titel, eigen=False):
    """erkennen() fuer einen Ordner, danach seine Dateien und ob alles angesehen wurde. Wurde es das nicht, gilt keiner: Einem fehlte vielleicht der neueste Platz.
    Speichert der andere Port gerade, verschwindet mitten im Lesen die alte Fassung eines Platzes. Darum gilt nur, was danach noch genauso daliegt"""
    bild = lambda dateien: {weg: e[:2] for weg, e in dateien.items() if any(map(BEHAELTER.fullmatch, (*o.parts, *weg)))}
    for _ in range(9):
        dateien, alles = aus_ordner(o, tiefe)
        ergebnis = erkennen(dateien, o.parts, titel, eigen) if alles else ([], [])
        if bild(aus_ordner(o, tiefe)[0]) == bild(dateien):
            return (*ergebnis, dateien, alles)
        time.sleep(.05)
    raise ValueError(UNLESBAR)


# ---- Finden ---------------------------------------------------------------------------------------------------------------------------------
def _ordner(o):
    try:
        with os.scandir(o) as alle:
            return sorted(e.name for e in alle if e.is_dir(follow_symlinks=False))
    except OSError:                                            # was sich nicht lesen laesst, wird nicht angeboten
        return []


def wege(ab, muster):
    """Die Ordner unter `ab`, auf die das Muster passt. Einem Verweis folgt es nie, anders als glob: Er fuehrt vielleicht dorthin, wo macOS um Erlaubnis fragt"""
    da = [ab]
    for teil in muster.split('/'):
        if '*' in teil:
            da = [o/n for o in da for n in _ordner(o) if fnmatch.fnmatchcase(n, teil)]
        else:
            da = [o/teil for o in da if os.path.isdir(o/teil) and not os.path.islink(o/teil)]
    return da


def suchen(titel, nebenan=None):
    """[Stand] aller Ports auf diesem Mac, der neueste zuerst. Nachgesehen wird nur an festen Orten und in Ordnern, die jemand selbst in seinen Benutzerordner oder
    dessen Applications gelegt hat. Dafuer fragt macOS nach keiner Erlaubnis, anders als fuer Schreibtisch, Dokumente und Downloads. `nebenan`: das Original neben uns"""
    heim, orte = Path.home(), [('WinMac', nebenan, d) for d in wege(nebenan, 'data')] if nebenan else []
    for basis in (heim, *wege(heim, 'Applications'), *wege(heim, 'AmericasLauncher/runners')):
        for n in _ordner(basis):
            if n[0] != '.' and (basis != heim or n not in VON_MACOS):
                orte += [('WinMac' if n.lower().startswith('winmac') else n, basis/n, d) for m in IM_PORT for d in wege(basis/n, m)]
    orte += [(port, d, d) for port, m in FEST for d in wege(heim, m)]
    gut = {}
    for port, ort, daten in orte:
        for o in wege(daten, '%s/saves/*/%s' % (titel, JEDE_KENNUNG)):
            try:
                da = im_ordner(o, 3, titel)[0]
            except (OSError, ValueError):                      # darf nicht gelesen werden, oder der Port speichert ohne Pause
                continue
            for s in da:
                s.pfad, s.port, s.stelle = str(o.joinpath(*s.wurzel)), port, '~/%s' % ort.relative_to(heim) if ort.is_relative_to(heim) else str(ort)
                gut.setdefault(s.pfad, s)
    return sorted(gut.values(), key=lambda s: -s.wann)


def ansehen(ort, titel):
    """[Stand] in dem, was jemand selbst gewaehlt hat: ein Ordner auf jeder Hoehe, eine ZIP-Datei, eine der drei Dateien eines Platzes oder ein `pfad` von hier. Zuerst
    der, auf den die Wahl genau zeigt, dann der neueste. Ist keiner darin, sagt ein Satz, was es stattdessen ist"""
    p = Path(ort).expanduser().resolve()
    datei, gut, tiefe = next((o for o in (p, *p.parents) if o.is_file()), None), {}, 20
    if datei:
        art = _anfang(datei, 2)
        if art != b'PK' and (datei.name == 'manifest' or datei.name.isdigit()):
            p, datei, tiefe = datei.parent, None, 1            # nur dieser Platz, was sonst noch in dem Ordner liegt, ist nicht gemeint
    if datei:
        muss(datei.suffix.lower() not in ('.rar', '.7z', '.tar', '.gz', '.tgz', '.xz'), 'HybridMac opens only ZIP files. Unpack this one yourself, then choose its folder.')
        muss(art == b'PK', ZIP_HALB if datei.suffix.lower() == '.zip' else 'This is not a save. Choose a ZIP file, a folder, or one of the three files of a slot: manifest, 0 or 1.')
        innen = tuple(unicodedata.normalize('NFC', t) for t in p.relative_to(datei).parts)
        dateien = {t[len(innen):]: e for t, e in aus_zip(datei).items() if t[:len(innen)] == innen and len(t) > len(innen)}
        staende, saetze = erkennen(dateien, innen, titel)
    else:
        muss(p.is_dir(), 'There is nothing at this place any more.')
        if tiefe > 1 and (Path.home()/'Library').is_relative_to(p):      # der ganze Benutzerordner: Darin sieht niemand alles durch
            return suchen(titel) or muss(False, NICHTS)
        muster = [(*m.split('/'), titel, 'saves', '*', JEDE_KENNUNG) for m in IM_PORT]
        for m in {('Saves', titel, '*'), *(x[i:] for x in muster for i in range(len(x)))}:      # der erste: der Ordner eines anderen HybridMac
            for o in wege(p, '/'.join(m)) if tiefe > 1 else ():
                for s in im_ordner(o, 3, titel)[0]:
                    s.wurzel = (*o.relative_to(p).parts, *s.wurzel)
                    gut[s.wurzel] = s
        staende, saetze, dateien, alles = im_ordner(p, tiefe, titel)
        muss(alles or gut, 'This folder is too big to look through all of it. Choose the folder with the save itself.')
    for s in staende:
        gut.setdefault(s.wurzel, s)
    for s in gut.values():
        weg = list(s.wurzel)
        while weg and IMMER.fullmatch(weg[-1]):
            weg.pop()
        s.pfad, s.stelle = str(p.joinpath(*s.wurzel)), '/'.join(weg)
        s.port = datei.name if datei else next((o.name for o in (p, *p.parents) if not IMMER.fullmatch(o.name)), p.name)
    if not gut:
        namen = {t for weg in dateien for t in weg}
        raise ValueError(saetze[0] if saetze else 'This is a save folder of the Xbox app for Windows. HybridMac does not know how it is built.' if 'containers.index' in namen else
                         'This is a PlayStation save. HybridMac can only use saves of the Xbox version.' if any(re.match(r'sdimg_|(PPSA|CUSA)\d{5}', t) for t in namen) else
                         'The file "manifest" is missing. A slot is only complete with its three files manifest, 0 and 1.' if {'0', '1'} <= namen else
                         'There is another packed file in it. Unpack that one first, then choose its folder.' if datei and any(re.search(r'(?i)\.(zip|rar|7z)$', t) for t in namen) else
                         NICHTS)
    return sorted(gut.values(), key=lambda s: (s.wurzel != (), -s.wann))
