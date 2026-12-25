# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Spielstaende von woanders erkennen: Ordner, ZIP-Dateien, die Orte anderer Ports und alles, was kaputt oder boese ist. Jeder hier ist erfunden.
Was danach mit ihnen geschieht, prueft test_spiel.py.   /usr/bin/python3 -I -B test_einfuhr.py"""
import io
import os
import re
import shutil
import stat
import struct
import subprocess as sp
import sys
import tempfile
import time
import unicodedata
import unittest
import zipfile
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import platz_bauen                    # noqa: E402
from kern import einfuhr                             # noqa: E402

TITEL, WANN = '0000BEEF', 1766600000
KENNUNG = '00000000-0000-0000-0000-0000%s'
IM_PORT = TITEL+'/saves/0009000000000001/'+KENNUNG % TITEL.lower()
SLOT = einfuhr.behaelter('Slot0001')
BESUCHT, HOERT = [], []


def lauschen(was, worte):
    if HOERT and was in ('open', 'os.scandir', 'os.listdir') and isinstance(worte[0], (str, bytes)):
        BESUCHT.append(os.fsdecode(worte[0]))


sys.addaudithook(lauschen)


class Basis(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.w, self.heim = Path(d.name).resolve()/'w', Path(d.name).resolve()/'heim'
        self.w.mkdir()
        self.heim.mkdir()
        x = mock.patch.dict(os.environ, HOME=str(self.heim))
        x.start()
        self.addCleanup(x.stop)

    def eines(self, ort, *was, **wie):
        """Ein Spielstand mit einem Platz, dem Profil und den Einstellungen. Rueckgabe: sein Ordner"""
        platz_bauen(ort, 'Slot0001', *(was or ('Ein Platz',)), **wie)
        for name in ('Player', 'Settings'):
            platz_bauen(ort, name, wann=WANN-5)
        return ort

    def zip(self, *namen, **mehr):
        """Eine ZIP-Datei aus diesen Ordnern von w. `mehr`: Name in der Datei -> Inhalt oder (ZipInfo, Inhalt)"""
        ziel = self.w/('%d.zip' % len(list(self.w.glob('*.zip'))))
        with zipfile.ZipFile(ziel, 'w', zipfile.ZIP_DEFLATED) as z:
            for n in namen:
                for p in sorted((self.w/n).rglob('*')):
                    z.write(p, p.relative_to(self.w))
            for n, x in mehr.get('dazu', {}).items():
                z.writestr(*(x if isinstance(x, tuple) else (n, x)))
        return ziel

    def ansehen(self, ort):
        return einfuhr.ansehen(ort, TITEL)

    def namen(self, stand):
        return sorted(p.name for p in stand.alle)

    def schlecht(self, ort, satz):
        with self.assertRaisesRegex(ValueError, satz) as x:
            self.ansehen(ort)
        self.assertRegex(str(x.exception), r'^[A-Z].*\.$')


class Form(Basis):
    def test_wie_unser_programm(self):
        """Die Pruefsumme, die Grenzen und der Benutzer stehen genau so in xgamesave.rs. Aendert sich dort etwas, faellt es hier auf"""
        quelle = (HIER.parents[2]/'crates/winmac-hle/src/modules/xgamesave.rs').read_text(encoding='utf-8')
        zahl = lambda muster: eval(re.search(muster, quelle)[1], {})
        self.assertEqual((zahl(r'const QUOTA: u64 = (\d+ << \d+)'), zahl(r'const MAX_UPDATE: usize = (\d+ << \d+)')), (einfuhr.ZUSAMMEN, einfuhr.JE_DATEI))
        anfang, mal = zahl(r'fold\((0x[0-9a-f_]+)_u64'), zahl(r'wrapping_mul\((0x[0-9a-f_]+)\)')
        for name in ('Slot0001', 'Player', 'a/b.c-d_', 'x'*200):
            summe = anfang
            for b in name.encode():
                summe = (summe ^ b)*mal % 2**64
            lesbar = ''.join(c if c.isascii() and (c.isalnum() or c in '-_') else '%%%02X' % ord(c) for c in name)[:zahl(r'const READABLE: usize = (\d+)')]
            self.assertEqual(einfuhr.behaelter(name), '%s~%016x' % (lesbar, summe))
        self.assertEqual(einfuhr.manifest('ab', '', ['c']), b'\2\0\0\0ab\0\0\0\0\1\0\0\0c')

    def test_die_neueste_vollstaendige_fassung(self):
        """Von mehreren gilt die hoechste, in der nichts fehlt. So haelt es auch unser Programm"""
        o = self.eines(self.w/IM_PORT)
        platz_bauen(o, 'Slot0001', 'Neun', fassung=9)
        platz_bauen(o, 'Slot0001', 'Zehn', fassung=10)
        shutil.copytree(o/SLOT/'v10', o/SLOT/'v11')
        (o/SLOT/'v11/1').unlink()
        shutil.copytree(o/SLOT/'v9', o/SLOT/'v012')
        shutil.copytree(o/SLOT/'v9', o/SLOT/'v13.new')                      # mitten im Speichern abgestuerzt
        platz_bauen(o, 'Slot0002').rename(o/(einfuhr.behaelter('Slot0002')+'.gone'))      # im Spiel geloescht
        s, = self.ansehen(self.w)
        self.assertEqual([(p.titel, p.nummer) for p in s.plaetze], [('Zehn', 10)])
        (self.w/'neu').mkdir()
        einfuhr.schreiben(s.alle, self.w/'neu')
        self.assertEqual([p.name for p in (self.w/'neu'/SLOT).iterdir()], ['v10'])
        for datei in ('manifest', '0', '1'):
            self.assertEqual(((self.w/'neu'/SLOT/'v10'/datei).read_bytes(), (self.w/'neu'/SLOT/'v10'/datei).stat().st_mtime_ns), ((o/SLOT/'v10'/datei).read_bytes(), WANN*10**9))

    def test_ganz_alte_ablage(self):
        """Ein Ordner ohne Pruefsumme, die Dateien unter ihren Namen: daraus wird beim Uebernehmen Fassung 1, wie in unserem Programm (migrate)"""
        neu = self.eines(self.w/'neu'/IM_PORT)
        alt = self.w/'alt'/IM_PORT/'Slot0001'
        alt.mkdir(parents=True)
        for datei, name in (('0', 'Con%2Ftent'), ('1', 'Header')):
            shutil.copy2(neu/SLOT/'v1'/datei, alt/name)
        (alt/'.display').write_text('Anzeige')
        for ort in (self.w/'alt', self.zip('alt')):
            s, = self.ansehen(ort)
            self.assertEqual([(p.name, p.anzeige, p.titel, p.nummer, [n for n, _ in p.dateien]) for p in s.alle], [('Slot0001', 'Anzeige', 'Ein Platz', 1, ['Con/tent', 'Header'])])
        (self.w/'x').mkdir()
        einfuhr.schreiben(s.alle, self.w/'x')
        self.assertEqual((self.w/'x'/SLOT/'v1/manifest').read_bytes(), einfuhr.manifest('Slot0001', 'Anzeige', ['Con/tent', 'Header']))
        self.assertTrue(einfuhr.belegt(s.plaetze[0], alt.parent) and einfuhr.belegt(s.plaetze[0], neu) and not einfuhr.belegt(s.plaetze[0], self.w))

    def test_der_kopf(self):
        """Was im Kopf steht, sieht der Nutzer: keine Steuerzeichen, und eine Zeit aus der Zukunft gilt nicht"""
        platz_bauen(self.w, 'Slot0001', 'A\x1b[31m\u202eB\n ', wann=WANN)
        platz_bauen(self.w, 'Slot0002', 'Морской '+'é'*200, inhalt='x', wann=int(time.time())+9*86400)
        shutil.rmtree(self.w/einfuhr.behaelter('Slot0002'))
        s, = self.ansehen(self.w)
        self.assertEqual([(p.titel, p.wann) for p in s.plaetze], [('A[31mB', WANN)])
        platz_bauen(self.w, 'Slot0002', 'Später', wann=int(time.time())+9*86400)
        os.utime(self.w/einfuhr.behaelter('Slot0002')/'v1/manifest', (WANN+60, WANN+60))
        platz_bauen(self.w, 'Slot0003', 'Kapitel\xa01\u2003 Ende', wann=WANN-1)      # auch ein festes oder breites Leerzeichen trennt Woerter
        s, = self.ansehen(self.w)
        self.assertEqual([(p.titel, p.wann) for p in s.plaetze], [('Später', WANN+60), ('A[31mB', WANN), ('Kapitel 1 Ende', WANN-1)])


class Zip(Basis):
    def test_wie_leute_sie_teilen(self):
        """Der ganze Weg eines Ports, nur die Plaetze, nur ein Platz, nur seine drei Dateien, mit \\ statt /: alles ein Spielstand"""
        self.eines(self.w/'spiel/data'/IM_PORT)
        self.eines(self.w/'Mein Stand')
        alle = ['Player', 'Settings', 'Slot0001']
        for ort, soll in ((self.zip('spiel'), alle), (self.zip('Mein Stand'), alle), (self.zip('Mein Stand/'+SLOT), ['Slot0001']), (self.zip('Mein Stand/'+SLOT+'/v1'), ['Slot0001'])):
            s, = self.ansehen(ort)
            self.assertEqual((self.namen(s), s.port, s.plaetze[0].titel, s.wann), (soll, ort.name, 'Ein Platz', WANN))
        v = self.w/'Mein Stand'/SLOT/'v1'
        self.assertEqual(self.namen(self.ansehen(self.zip(dazu={n: (v/n).read_bytes() for n in ('manifest', '0', '1')}))[0]), ['Slot0001'])
        rueck = self.zip(dazu={'a\\%s\\v1\\%s' % (SLOT, n): (v/n).read_bytes() for n in ('manifest', '0', '1')})
        self.assertEqual(self.namen(self.ansehen(rueck)[0]), ['Slot0001'])
        eigen = self.zip(dazu={n: (v/n).read_bytes() for n in ('manifest', '0', '1')} | {} if sys.version_info >= (3, 9) else {})
        umbenannt = eigen.rename(self.w/'ohne Endung')
        self.assertEqual(self.namen(self.ansehen(umbenannt)[0]), ['Slot0001'])

    def test_umlaute(self):
        """Der Finder packt wie ditto und sagt nicht dazu, dass die Namen UTF-8 sind. Windows schreibt sie in seiner eigenen Tabelle, andere sagen es dazu. Und die App
        reicht einen Weg mit zerlegten Umlauten weiter: Jeder fuehrt trotzdem zu seinem Stand"""
        for i, name in enumerate(('Spielstände', 'Мой сейв', 'Été')):
            self.eines(self.w/'Größe'/name, name, wann=WANN-i)
        sp.run(['/usr/bin/ditto', '-c', '-k', '--sequesterRsrc', '--keepParent', self.w/'Größe', self.w/'Finder ü.zip'], check=True)
        for ort in (self.w/'Finder ü.zip', self.zip('Größe')):             # Python sagt es dazu
            alle = self.ansehen(ort)
            self.assertEqual([(s.stelle, s.plaetze[0].titel) for s in alle], [('Größe/'+n, n) for n in ('Spielstände', 'Мой сейв', 'Été')])
            for s in alle:
                for form in ('NFC', 'NFD'):
                    self.assertEqual([x.plaetze[0].titel for x in self.ansehen(unicodedata.normalize(form, s.pfad))], [s.plaetze[0].titel], form)
        v = self.w/'Größe/Été'/SLOT/'v1'
        for name, tabelle in (('Spielstände', 'cp850'), ('Мой сейв', 'cp866'), ('保存', 'shift_jis')):
            roh = name.encode(tabelle)
            ort = self.zip(dazu={'%s/v1/%s' % ('A'*len(roh), n): (v/n).read_bytes() for n in ('manifest', '0', '1')})
            ort.write_bytes(ort.read_bytes().replace(b'A'*len(roh), roh))
            s, = self.ansehen(ort)
            self.assertIn(s.stelle, ('Spielstände', roh.decode('cp437')))
            self.assertEqual(self.namen(self.ansehen(unicodedata.normalize('NFD', s.pfad))[0]), ['Slot0001'])

    def test_zeiten(self):
        """Die Zeit eines Platzes kommt mit, denn unser Programm nennt sie dem Spiel. Ging sie beim Herunterladen oder Umkopieren verloren, oder stammt die ZIP-Datei
        aus einer anderen Zeitzone, gilt die aus dem Kopf. Ohne Kopf bleibt nur die Datei"""
        v = platz_bauen(self.w/'a', 'Slot0001', wann=WANN)/'v1'
        ohne = self.zip(dazu={n: (zipfile.ZipInfo('v1/'+n), (v/n).read_bytes()) for n in ('manifest', '0', '1')})
        fern = self.zip(dazu={n: (zipfile.ZipInfo('v1/'+n, time.localtime(WANN+7*3600)[:6]), (v/n).read_bytes()) for n in ('manifest', '0', '1')})
        neu = platz_bauen(self.w/'b', 'Slot0001', wann=WANN)/'v1'
        for n in ('manifest', '0', '1'):
            os.utime(neu/n)
        etwas = platz_bauen(self.w/'c', 'Slot0001', wann=WANN)/'v1'
        for i, n in enumerate(('0', '1', 'manifest')):
            os.utime(etwas/n, ns=(1, WANN*10**9+i*300))
        kopflos = platz_bauen(self.w/'d'/IM_PORT, 'Slot0001', wann=WANN)/'v1'
        (kopflos/'1').write_bytes(b'x')
        os.utime(kopflos/'1', (WANN, WANN))
        for i, (ort, soll) in enumerate(((self.zip('a'), {WANN*10**9}), (ohne, {WANN*10**9}), (fern, {WANN*10**9}), (neu, {WANN*10**9}), (etwas, {WANN*10**9+j*300 for j in range(3)}), (kopflos, {WANN*10**9}))):
            s, = self.ansehen(ort)
            (self.w/str(i)).mkdir()
            einfuhr.schreiben(s.alle, self.w/str(i))
            self.assertEqual({p.stat().st_mtime_ns for p in (self.w/str(i)).rglob('*') if p.is_file()}, soll, ort)

    def test_mehrere_nebeneinander(self):
        """Eine ZIP-Datei mit vielen Staenden zeigt alle, und jeder Weg fuehrt wieder zu genau einem"""
        for i, name in enumerate(('Chapter 1', 'Chapter 2', 'Chapter 3/tief')):
            self.eines(self.w/'pack'/name, name, wann=WANN+i)
        (self.w/'pack/Lies mich.txt').write_text('Text')
        ort = self.zip('pack', dazu={'__MACOSX/pack/._x': b'x', 'pack/.DS_Store': b'x'})
        alle = self.ansehen(ort)
        self.assertEqual([(s.stelle, s.port, s.plaetze[0].titel) for s in alle], [('pack/'+n, ort.name, n) for n in ('Chapter 3/tief', 'Chapter 2', 'Chapter 1')])
        for s in alle:
            self.assertEqual([x.plaetze[0].titel for x in self.ansehen(s.pfad)], [s.plaetze[0].titel])
        self.schlecht(str(ort)+'/pack/gibt es nicht', 'There is no save of this game in it')

    def test_schraegstrich_im_namen(self):
        """Was im Finder "5/12 done" heisst, heisst auf der Platte und in der ZIP-Datei "5:12 done". Das ist kein Laufwerk"""
        self.eines(self.w/'5:12 done')
        self.assertEqual(self.namen(self.ansehen(self.zip('5:12 done'))[0]), self.namen(self.ansehen(self.w/'5:12 done')[0]))

    def test_boese(self):
        """Pfade nach draussen, Verweise, Passwoerter, Riesen: Ein Satz, und nichts davon wird je geschrieben"""
        v = platz_bauen(self.w/'a', 'Slot0001')/'v1'
        gut = {'v1/'+n: (v/n).read_bytes() for n in ('manifest', '0', '1')}
        verweis = zipfile.ZipInfo('v1/2')
        verweis.external_attr = (stat.S_IFLNK | 0o777) << 16
        for name in ('../boese', 'a/../../boese', '/boese', 'C:/boese', 'a\\..\\boese', '\\boese'):
            self.schlecht(self.zip(dazu=dict(gut, **{name: b'x'})), 'points outside of itself')
        self.assertEqual([s.stelle for s in self.ansehen(self.zip(dazu={'5:12 done/'+n: b for n, b in gut.items()}))], ['5:12 done'])      # im Finder "5/12 done"
        self.schlecht(self.zip(dazu=dict(gut, x=(verweis, b'/etc/passwd'))), 'There is a link in this ZIP file')
        ort = self.zip(dazu=dict(gut, **{'v1/0': b'\0'*(einfuhr.JE_DATEI+1)}))
        self.assertLess(ort.stat().st_size, 1 << 20)
        self.schlecht(ort, 'far too big')
        b = bytearray(self.zip(dazu=gut).read_bytes())
        for sig, bei in ((b'PK\1\2', 8), (b'PK\3\4', 6)):                  # das Bit fuer ein Passwort
            for m in re.finditer(re.escape(sig), bytes(b)):
                b[m.start()+bei] |= 1
        (self.w/'passwort.zip').write_bytes(b)
        self.schlecht(self.w/'passwort.zip', 'has a password')
        with open(self.w/'gross.zip', 'wb') as h:
            h.write(b'PK\3\4')
            h.truncate(einfuhr.ZUSAMMEN+1)
        self.schlecht(self.w/'gross.zip', 'far too big')
        for art in (zipfile.ZIP_BZIP2, zipfile.ZIP_LZMA):                  # die packt Python in einem Stueck aus: Ein paar KB koennten den Speicher fuellen
            with zipfile.ZipFile(self.w/'bombe.zip', 'w', art) as z:
                for name, b in gut.items():
                    z.writestr(name, b)
            self.schlecht(self.w/'bombe.zip', 'packed in a way HybridMac does not know')
        with mock.patch.object(einfuhr, 'VIELE', 50):
            self.schlecht(self.zip(dazu=dict(gut, **{str(i): b'' for i in range(50)})), 'too many files in this ZIP file')
        self.assertEqual(sorted(p.name for p in self.w.parent.iterdir()), ['heim', 'w'])

    def test_kaputt(self):
        """Abgeschnitten, vertauschte Bytes, falsche Groesse im Verzeichnis, unbekannte Packart: nie ein Absturz"""
        v = platz_bauen(self.w/'a', 'Slot0001', inhalt='erfunden '*4000)/'v1'
        gut = self.zip(dazu={'v1/'+n: (v/n).read_bytes() for n in ('manifest', '0', '1')}).read_bytes()
        for n in range(0, len(gut), 7):
            (self.w/'x.zip').write_bytes(gut[:n])
            self.schlecht(self.w/'x.zip', 'damaged, or it was not downloaded completely')
        (self.w/'x.zip').write_text('<html>Log in to download</html>')
        self.schlecht(self.w/'x.zip', 'damaged, or it was not downloaded completely')
        for i in range(len(gut)):                                          # jedes Byte einmal falsch: ein Satz oder ein Stand, der sich vielleicht nicht lesen laesst
            b = bytearray(gut)
            b[i] ^= 0xff
            (self.w/'x.zip').write_bytes(b)
            try:
                for s in self.ansehen(self.w/'x.zip'):
                    for p in s.alle:
                        for _, e in p.dateien:
                            einfuhr.inhalt(e)
            except ValueError as fehler:
                self.assertRegex(str(fehler), r'^[A-Z].*\.$')
        (self.w/'x.zip').write_bytes(gut.replace(struct.pack('<H', 8)+b'', struct.pack('<H', 99)))
        self.schlecht(self.w/'x.zip', 'damaged')

    def test_noch_einmal_gepackt(self):
        self.schlecht(self.zip(dazu={'Saves.rar': b'Rar!', 'Lies mich.txt': b'Text'}), 'another packed file in it')
        for name in ('x.rar', 'x.7z', 'X.TAR'):
            (self.w/name).write_bytes(b'Rar!')
            self.schlecht(self.w/name, 'opens only ZIP files')


class Schlecht(Basis):
    def test_saetze(self):
        """Fremde Spiele, abgeschnittene Dateien, fehlende Teile, andere Formate: Jeder Fall hat seinen Satz"""
        def bauen(name, *aendern, wo=IM_PORT):
            o = self.eines(self.w/name/wo)/SLOT/'v1'
            for datei, tun in aendern:
                tun(o/datei)
            for n in ('Player', 'Settings'):
                shutil.rmtree(o.parents[1]/einfuhr.behaelter(n))
            return self.w/name
        riesig = lambda p: os.truncate(p, einfuhr.JE_DATEI+1)
        verweis = lambda p: (p.unlink(), p.symlink_to('/etc/hosts'))
        rohr = lambda p: (p.unlink(), os.mkfifo(p))
        anders = lambda name: lambda p: p.write_bytes(einfuhr.manifest(name, '', ['a', 'b']))
        for ort, satz in ((bauen('fremd', wo=IM_PORT.replace('BEEF', 'CAFE').replace('beef', 'cafe')), 'belongs to another game'),
                          (bauen('kurz', ('0', lambda p: os.truncate(p, 3))), 'is cut off'),
                          (bauen('leer', ('0', lambda p: os.truncate(p, 0))), 'is cut off'),
                          (bauen('riesig', ('0', riesig)), 'far too big'),
                          (bauen('verweis', ('0', verweis)), 'There is a link'),
                          (bauen('rohr', ('0', rohr)), 'not complete'),
                          (bauen('kopf fehlt', ('1', Path.unlink)), 'not complete'),
                          (bauen('manifest fehlt', ('manifest', Path.unlink)), 'not complete'),
                          (bauen('manifest falsch', ('manifest', lambda p: p.write_bytes(b'\xff'*99))), 'not complete'),
                          (bauen('manifest riesig', ('manifest', riesig)), 'not complete'),
                          (bauen('nach draussen', ('manifest', anders('../../x0'))), 'a name the game cannot use'),
                          (bauen('zu lang', ('manifest', anders('x'*300+'1'))), 'a name the game cannot use'),
                          (bauen('ohne Spiel', ('1', lambda p: p.write_bytes(b'x')), wo='saves'), 'cannot tell which game'),
                          (bauen('nur Dateien', ('manifest', Path.unlink), wo='.')/SLOT/'v1/0', 'not complete'),
                          ((bauen('einzeln', ('manifest', Path.unlink), wo='.')/SLOT/'v1').rename(self.w/'lose')/'1', 'The file "manifest" is missing')):
            with self.subTest(str(ort.relative_to(self.w))):
                self.schlecht(ort, satz)
        (self.w/'nur Einstellungen').mkdir()
        platz_bauen(self.w/'nur Einstellungen'/IM_PORT, 'Settings')
        self.schlecht(self.w/'nur Einstellungen', 'There is no slot in this save, only settings')
        for name, satz in (('wgs/x/containers.index', 'save folder of the Xbox app for Windows'), ('ps/PPSA01234/sdimg_x', 'PlayStation'), ('nichts/bild.png', 'There is no save of this game in it')):
            (self.w/name).parent.mkdir(parents=True)
            (self.w/name).write_text('x')
            self.schlecht(self.w/name.split('/')[0], satz)
        self.schlecht(self.w/'nichts/bild.png', 'This is not a save')
        self.schlecht(self.w/'gibt es nicht', 'nothing at this place any more')

    def test_die_drei_dateien_in_downloads(self):
        """Wer eine der drei Dateien waehlt, meint diesen Platz und nicht alles, was sonst noch im selben Ordner liegt"""
        for n in ('manifest', '0', '1'):
            shutil.copy2(platz_bauen(self.w/('x'+n), 'Slot0007', 'Geladen')/'v1'/n, self.w/n)
        self.eines(self.w/'WinMac/data'/IM_PORT)
        for n in ('manifest', '0', '1'):
            self.assertEqual([[p.titel for p in s.plaetze] for s in self.ansehen(self.w/n)], [['Geladen']])
        self.assertEqual([s.plaetze[0].titel for s in self.ansehen(self.w)][0], 'Geladen')
        self.assertEqual(len(self.ansehen(self.w)), 5)

    def test_nebeneinander_ohne_ihren_ordner(self):
        """Zweimal derselbe Platz, jeder nur mit seinen drei Dateien: Keiner verdeckt den anderen"""
        for name in ('Before the bridge', 'After the bridge'):
            platz_bauen(self.w/'x', 'Slot0001', name).joinpath('v1').rename(self.w/name)
            shutil.rmtree(self.w/'x')
        self.assertEqual(sorted((s.stelle, s.plaetze[0].titel) for s in self.ansehen(self.w)), [(n, n) for n in ('After the bridge', 'Before the bridge')])
        for i in range(12, 15):                                            # und jeder in seinem v<N>, aber ohne NAME~PRUEFSUMME darueber
            shutil.copytree(self.w/'After the bridge', self.w/('lose/Chapter %d/v%d' % (i, i)))
        for ort in (self.w/'lose', self.zip('lose')):
            alle = self.ansehen(ort)
            self.assertEqual(sorted(s.stelle.split('/')[-1] for s in alle), ['Chapter 12', 'Chapter 13', 'Chapter 14'])
            self.assertEqual([[x.pfad for x in self.ansehen(s.pfad)] for s in alle], [[s.pfad] for s in alle])

    def test_waehrend_der_andere_port_speichert(self):
        """Der hebt nur die neueste Fassung auf: Was eben noch da war, ist weg, und die neue ist da. Kein Platz fehlt deswegen, ohne dass es jemand sagt"""
        o = self.eines(self.heim/'WinMac/data'/IM_PORT)
        platz_bauen(o, 'Slot0002', 'Zwei')
        fassung = lambda: next((o/SLOT).iterdir())

        def speichert(wo, datei, leer=False, immer=False):
            """`wo` ruft einfuhr mitten im Ansehen auf. Bei diesem Ordner oder dieser Datei wird die neue Fassung fertig, und die alte ist weg oder schon `leer`"""
            echt, fertig = getattr(wo, datei[0]), []

            def f(ort, *n):
                alt = fassung()
                if str(ort) == str(alt/datei[1]) and (immer or not fertig):
                    fertig.append(alt.rename(alt.with_name('v%d' % (int(alt.name[1:])+1))))
                    if leer:
                        with tempfile.TemporaryDirectory(dir=self.w) as d:
                            return echt(d, *n)
                return echt(ort, *n)
            return mock.patch.object(wo, datei[0], f)
        for wo, datei, wie in ((os, ('scandir', ''), {}), (os, ('scandir', ''), dict(leer=True)), (einfuhr, ('_anfang', 'manifest'), {}), (einfuhr, ('_anfang', '1'), {})):
            for sehen in (lambda: self.ansehen(o), lambda: einfuhr.suchen(TITEL)):
                vorher = fassung()
                with self.subTest((datei, wie)), speichert(wo, datei, **wie):
                    s, = sehen()
                    self.assertEqual((self.namen(s), s.kaputt), (['Player', 'Settings', 'Slot0001', 'Slot0002'], []))
                self.assertFalse(vorher.exists())
        with speichert(os, ('scandir', ''), immer=True), mock.patch.object(einfuhr.time, 'sleep'):      # es hoert nicht auf
            self.schlecht(o, 'cannot be read, or it has just changed')
            self.assertEqual(einfuhr.suchen(TITEL), [])
        s, = self.ansehen(o)
        fassung().rename(o/SLOT/'v99')
        (self.w/'neu').mkdir()
        with self.assertRaisesRegex(ValueError, 'cannot be read, or it has just changed'):      # erst beim Kopieren
            einfuhr.schreiben(s.alle, self.w/'neu')

    def test_was_niemand_lesen_darf(self):
        """Dann fehlt der Platz nicht still, er zaehlt als kaputt"""
        o = self.eines(self.heim/'WinMac/data'/IM_PORT)
        platz_bauen(o, 'Slot0002', 'Zwei')
        for ort, recht in ((o/SLOT, 0), (o/SLOT/'v1', 0), (o/SLOT/'v1', 0o400), (o/SLOT/'v1/manifest', 0), (o/SLOT/'v1/1', 0)):
            vorher = ort.stat().st_mode & 0o777
            ort.chmod(recht)
            try:
                for (s,) in (self.ansehen(o), self.ansehen(self.heim/'WinMac'), einfuhr.suchen(TITEL)):
                    self.assertEqual((self.namen(s), s.schaden), (['Player', 'Settings', 'Slot0002'], ' One part of it is damaged and was left out.'), (ort, recht))
            finally:
                ort.chmod(vorher)
        self.assertEqual(self.ansehen(o)[0].schaden, '')

    def test_ein_kaputter_platz_verdirbt_nicht_alles(self):
        o = self.eines(self.w/IM_PORT)
        for name in ('Slot0002', 'Slot0003'):
            os.truncate(platz_bauen(o, name, inhalt='abc')/'v1/0', 1)
        s, = self.ansehen(self.w)
        self.assertEqual((self.namen(s), s.schaden), (['Player', 'Settings', 'Slot0001'], ' 2 parts of it are damaged and were left out.'))

    def test_zu_viel(self):
        """Ein Ordner mit Tausenden Dateien haelt niemanden auf. Und wo das Ansehen mitten in einem Stand aufhoert, gilt keiner, dem dann vielleicht Plaetze fehlen"""
        with mock.patch.object(einfuhr, 'VIELE', 50):
            for i in range(60):
                (self.w/('%02d' % i)).write_text('x')
            self.schlecht(self.w, 'too big to look through')
            v = platz_bauen(self.w/'x', 'Slot0007')/'v1'
            for n in ('manifest', '0', '1'):
                shutil.copy2(v/n, self.w/n)
            self.assertEqual(self.namen(self.ansehen(self.w/'manifest')[0]), ['Slot0007'])      # auf diese drei hat jemand gezeigt
        lose, ganz = self.eines(self.w/'lose/Stand'), self.eines(self.w/'ganz/data'/IM_PORT)
        for o in (lose, ganz):
            for i in range(2, 9):
                platz_bauen(o, 'Slot%04d' % i)
        for grenze in range(10, 50, 5):
            with mock.patch.object(einfuhr, 'VIELE', grenze):
                self.schlecht(self.w/'lose', 'too big to look through')
        self.assertEqual([len(s.alle) for s in self.ansehen(self.w/'lose')], [10])
        for i in range(60):
            (self.w/('ganz/%02d' % i)).write_text('x')
        with mock.patch.object(einfuhr, 'VIELE', 55):
            self.assertEqual([len(s.alle) for s in self.ansehen(self.w/'ganz')], [10])          # ueber den Weg, den jeder Port hat
        o = self.eines(self.w/'viele'/IM_PORT)
        with mock.patch.object(einfuhr, 'ZUSAMMEN', 10):
            self.schlecht(o, 'far too big')


class Finden(Basis):
    ORTE = {'WinMac/target/wineprefix-play/drive_c/users/player/AppData/Local/winmac/data': ('WinMac', '~/WinMac'),
            'winmac-main/target/wineprefix/drive_c/users/crossover/AppData/Local/winmac/data': ('WinMac', '~/winmac-main'),
            'Applications/Anderes/user/data': ('Anderes', '~/Applications/Anderes'),
            'AmericasLauncher/runners/Laeufer/user': ('Laeufer', '~/AmericasLauncher/runners/Laeufer'),
            'Library/Application Support/WinMac/Saves': ('WinMac', '~/Library/Application Support/WinMac/Saves'),
            '.cache/vodka-macos/data': ('vodka-macos', '~/.cache/vodka-macos/data'),
            'Library/Application Support/MacBox/data': ('MacBox', '~/Library/Application Support/MacBox/data'),
            'Library/Application Support/ScarlettMac/Saves/eins': ('ScarlettMac', '~/Library/Application Support/ScarlettMac/Saves/eins'),
            'Library/Caches/palmera/wineprefix/drive_c/users/x/AppData/Local/palmera/data': ('Palmera', '~/Library/Caches/palmera/wineprefix/drive_c/users/x/AppData/Local/palmera/data'),
            'Library/Application Support/CrossOver/Bottles/Spiele/drive_c/users/crossover/AppData/Roaming/x/data': (
                'CrossOver', '~/Library/Application Support/CrossOver/Bottles/Spiele/drive_c/users/crossover/AppData/Roaming/x/data')}
    NIE = ('Downloads/WinMac/data', 'Desktop/WinMac/data', 'Documents/WinMac/data', 'Library/Containers/WinMac/data', 'Library/Mobile Documents/WinMac/data', '.WinMac/data', 'Tief/noch tiefer/data')

    def test_jeder_ort(self):
        """Jeder Port, dessen Ablage beschrieben ist, wird gefunden, der neueste zuerst. Wo macOS fragen wuerde, sieht niemand nach"""
        for i, ort in enumerate(self.ORTE):
            self.eines(self.heim/ort/IM_PORT, 'Nummer %d' % i, wann=WANN+i)
        for ort in self.NIE:
            self.eines(self.heim/ort/IM_PORT)
        (self.heim/'Verweis').symlink_to(self.heim/'Downloads/WinMac')
        (self.heim/'WinMac/data').symlink_to(self.heim/'Documents/WinMac/data')
        HOERT.append(1)
        da = einfuhr.suchen(TITEL)
        HOERT.clear()
        self.assertEqual([(s.plaetze[0].titel, s.port, s.stelle) for s in da], [('Nummer %d' % i, *x) for i, x in reversed(list(enumerate(self.ORTE.values())))])
        self.assertGreater(len(BESUCHT), len(self.ORTE))
        self.assertEqual([p for p in BESUCHT if any(p.startswith(str(self.heim/n)) for n in ('Downloads', 'Desktop', 'Documents', 'Library/Containers', 'Library/Mobile', 'Verweis', 'WinMac/data'))], [])
        self.assertEqual([s.pfad for s in self.ansehen(self.heim)], [s.pfad for s in da])      # der ganze Benutzerordner: dieselben, nicht mehr
        for s in da:
            self.assertEqual([x.plaetze[0].titel for x in self.ansehen(s.pfad)], [s.plaetze[0].titel])

    def test_wer_nichts_lesen_darf(self):
        o = self.eines(self.heim/'WinMac/data'/IM_PORT)
        zu = self.eines(self.heim/'Gesperrt/data'/IM_PORT)
        for ort in (zu/SLOT/'v1', zu, zu.parents[2], self.heim/'Gesperrt'):
            ort.chmod(0)
            try:
                self.assertEqual([s.pfad for s in einfuhr.suchen(TITEL)], [str(o)], ort)
            finally:
                ort.chmod(0o700)


if __name__ == '__main__':
    unittest.main()
