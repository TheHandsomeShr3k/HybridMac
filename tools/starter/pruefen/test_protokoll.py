# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Session log: Nichts Persoenliches verlaesst den Mac (mit Koederwerten), die Datei bleibt klein, die Zahlen stimmen, und der
Auswerter liest sie.   /usr/bin/python3 -I -B test_protokoll.py"""
import contextlib
import csv
import datetime as dt
import fcntl
import io
import json
import os
import random
import re
import shutil
import subprocess as sp
import sys
import tempfile
import threading
import time
import unittest
import urllib.parse
import zipfile
from pathlib import Path
from unittest import mock

HIER = Path(__file__).resolve().parent
sys.path[:0] = [str(HIER), str(HIER.parent)]
from bausteine import GERAET, STARTER, mac_bauen, spiel_bauen          # noqa: E402
from kern import bericht, gesetzt, haengt, langsam, lauf, menue, mitrechner, mitte, monitor, nachher, nebenbei, optionen as o, privat, protokoll, rohlog, ruckler, schirme, speicher, tonausgabe, umgebung, verloren, zeittafel      # noqa: E402
from kern.orte import Orte                                     # noqa: E402

AUSWERTER = HIER.parents[1]/'logs/analyze.py'
# Die Optionen der ersten Fassung
ERSTE = 'version console controller display output inner fsr4 sharpness raytracing draw_distance pedestrians traffic prewarmed hud log log_level'.split()
MAC = {'<USER>': ['Karla Koeder', 'Karla', 'Koeder', 'kkoeder'], '<MAC NAME>': ['Karlas MacBook Pro', 'Karlas-MacBook-Pro.local', 'Karlas-MacBook-Pro'],
       '<ID>': ['C02KOEDER123', '9A1B2C3D-0000-1111-2222-333344445555'], '<GITHUB>': ['karla-koeder'], '<DISK>': ['Karlas Platte']}
# Erfundene Angaben. Zerschnitten sind sie, damit tools/sauber.py sie nicht fuer echte haelt.
HAUS = '/Users/'+'kkoeder'
KOEDER = [HAUS+'/Library', 'Z:'+HAUS.replace('/', '\\')+'\\Desktop\\x', 'Z:'+HAUS.replace('/', '\\\\')+'\\\\y', '/Users/'+'anderer/Bilder', 'Karlas MacBook Pro',
          'KARLAS-MACBOOK-PRO', 'karla.koeder'+'@beispiel.org', '192.168.178.44', 'fe80::1c2d:3e4f:aabb:ccdd%en0', '2001:db8:0:1:2:3:4:5', 'a4:83:e7:00:11:22',
          'C02KOEDER123', '9A1B2C3D-0000-1111-2222-333344445555', 'https://github.com/karla-koeder/WinMac-Hybrid', 'gh'+'p_abcdefghijklmnopqrstuvwxyz0123456789',
          'github'+'_pat_11ABCDEFG0abcdefghijkl', 'Authorization: Bearer abcdefghijklmnop123456', '"crashReporterKey" : "11112222-3333-4444-5555-666677778888"',
          '"bootSessionUUID" : "12121212-3434-5656-7878-909090909090"', '"deviceIdentifierForVendor" : "AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE"',
          '/Volumes/'+'Karlas Platte/Spiel',
          # mit einem Zeichen daran, zwischen Unterstrichen, vor dem Punkt am Satzende, mit :: gekuerzt, klein geschrieben
          'Karlas iPhone', 'kkoeder1', 'Akkoeder', 'com.kkoeders.app', 'at 192.168.178.44.', '_192.168.178.44_', 'log_192.168.178.44_x.txt', '192.168.178.44:8080',
          '2001:db8:85a3::8a2e:370:7334', '2001:db8::1', '_2001:db8:0:1:2:3:4:5_', '_2001:db8::17_', '_fe80::1c2d:3e4f:aabb:ccdd_', '::ffff:192.168.178.44',
          '_a4:83:e7:00:11:22_', '/users/'+'anderer/Bilder', 'C:\\users\\'+'anderer\\x']
DUERFEN = ['WINMAC_OUTPUT=1920x1080', 'frame=1234 ms=52', '27.2.1', 'd3d12.dll', '0.1.1', 'https://github.com/sahib453/WinMac', '12:34:56', 'C:\\users\\crossover\\AppData',
           '/Users/Shared/x', '16.9 GB', '16:9', 'winmac_gpu::pipeline::make', 'abc::def', 'std::fmt::Debug for a::b', 'Version 27.2.1.', '12:34:56.789',
           '1.2.3.4.5', '0x12:0x34', 'frames 10..20',
           '  #0  ucrtbase.dll+0xf5d04 [_strtod_l+0x644]', '    272 280 "worker": <GAME EXE>+0x1b3b0 < ntdll.dll+0xcab88 [NtWaitForAlertByThreadId+0x14] < kernel32.dll+0x543a4 [BaseThreadInitThunk+0x24]']


class Privat(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.TemporaryDirectory()
        self.addCleanup(self.d.cleanup)
        w = Path(self.d.name).resolve()
        self.exe = spiel_bauen(w/'Karlas Spiel (1)')
        self.orte = Orte(dict(spiel=str(self.exe.parent), spiel_exe=self.exe.name), w/'zustand')
        self.sauber = privat.Sauber(self.orte, mac=MAC, haus=HAUS)

    def test_koeder(self):
        verraeter = ('koeder', 'karla', 'anderer', '192.168', 'fe80', '2001:db8', 'a4:83', 'C02', '9A1B', 'ghp_', 'github_pat', 'abcdefghijklmnop', '11112222', 'Platte')
        for k in KOEDER:
            t = self.sauber('vorher '+k+' nachher')
            self.assertFalse([v for v in verraeter if v.lower() in t.lower()], (k, t))
            self.assertTrue(t.startswith('vorher ') and t.endswith('nachher'), t)
            self.assertTrue(self.sauber.reste(k), k)
            self.assertEqual(self.sauber.reste(t), [], t)

    def test_kurze_namen_und_umlaute(self):
        """Ein kurzer Name verschwindet nur fuer sich. Wer wie einer unserer Platzhalter heisst, kann trotzdem packen."""
        s = privat.Sauber(mac={'<USER>': ['Jan Öd', 'Jan', 'user'], '<MAC NAME>': ['Jans Möhre']}, haus=HAUS)
        for text, soll in (('Jan', '<USER>'), ('Jans Mac', '<USER>s Mac'), ('x_jan_1', 'x_<USER>_1'), ('jan42', '<USER>42'), ('January', 'January'), ('Trojan', 'Trojan'),
                           ('jans-mo\u0308hre', '<USER>s-mo\u0308hre'), ('Jan O\u0308d', '<USER>'), ('user=5', 'user=5')):
            self.assertEqual(s(text), soll)
            self.assertEqual(s.reste(s(text)), [])

    def test_wer_wie_sein_mac_heisst(self):
        """Heisst das Konto oder der Mac nur "MacBook", bleibt das Wort stehen. Der Benutzerordner verschwindet trotzdem, und ein Mac mit einem Namen darin auch."""
        class Konto:
            pw_gecos, pw_name = 'MacBook Pro,,,', 'macbook'
        with mock.patch.object(privat.pwd, 'getpwuid', lambda _: Konto), mock.patch.object(privat, '_aus', lambda *b: 'MacBook-Pro-2.local\n' if '--get' in b else ''):
            mac = privat.dieser_mac()
        self.assertEqual((mac['<USER>'], mac['<MAC NAME>']), (['MacBook Pro', 'macbook'], ['MacBook-Pro-2.local']*3))
        haus = '/Users/'+'macbook'
        s = privat.Sauber(mac=mac, haus=haus)
        for text, soll in (('Mac  Apple M4 Max (MacBook Pro 16)', None), ('"model": "MacBook Pro"', None), (haus+'/x', '~/x'), ('C:\\users\\'+'macbook\\x', 'C:~\\x'),
                           ('Z:'+haus.replace('/', '\\')+'\\y', 'Z:~\\y'), (haus+'2/x', '/Users/<USER>/x')):
            self.assertEqual(s(text), soll or text)
            self.assertEqual(s.reste(s(text)), [])
        s = privat.Sauber(mac={'<USER>': ['Max', 'mini', 'macey', 'Pro'], '<MAC NAME>': ['Karlas MacBook Pro', 'macbook-karla']}, haus=HAUS)
        for text in ('Max', 'mini', 'macey', 'Pro', 'Karlas MacBook Pro', 'macbook-karla'):
            self.assertRegex(s('x '+text+' y'), '^x <(USER|MAC NAME)> y$')

    def test_ein_name_trifft_kein_feld(self):
        """Wer Max heisst, hat trotzdem ein Feld "thermal_max" und einen M4 Max. Ersetzt wird sein Name in dem, was jemand gesagt haben kann, und bei anderen Programmen auch im Feld selbst, denn das
        nennt dort ein Programm. Zwei Buchstaben sind auch eine Einheit, zwei chinesische Zeichen ein Name"""
        for name, ersetzt in (('Max', True), ('Ray', True), ('Hang', True), ('Apple', True), ('Ender', True), ('\u5c0f\u660e', True), ('ms', False), ('x', False)):
            s, satz = privat.Sauber(mac={'<USER>': [name]}, haus=HAUS), 'for %s, and '+HAUS+'/x'
            z = dict(thermal_max=0, hang=satz % name, rendered=[1280, 720], mac=dict(chip='Apple M4 Max'), settings=dict(o.STANDARD), guard=dict(without_rays=True), performance=dict(worst_ms=40.5),
                     messages=[dict(count=2, text=satz % name)], other_programs=dict(memory={name: 1.5}), switches={'WINMAC_X': satz % name}, gpu_error_reasons={'%s, or not' % name: 1})
            soll = satz.replace(HAUS, '~') % ('<USER>' if ersetzt else name)
            neu = s.angaben(z)
            self.assertEqual(neu, dict(z, hang=soll, messages=[dict(count=2, text=soll)], other_programs=dict(memory={'<USER>' if ersetzt else name: 1.5}), switches={'WINMAC_X': soll},
                                       gpu_error_reasons={'%s, or not' % ('<USER>' if ersetzt else name): 1}), name)
            self.assertEqual(s.angaben(neu), neu)
            fertig = s.datei('summary.json', json.dumps(neu))
            self.assertEqual((json.loads(fertig), s.reste_der_datei('summary.json', fertig)), (neu, []), name)
            self.assertEqual(s.reste_der_datei('summary.json', json.dumps(dict(note='by %s' % name, thermal_max=1))), ['<USER>']*ersetzt, name)
            tafel = 'frame,max_ms,ray,hang\n1,2,3,%s\n' % name
            self.assertEqual((s.datei('frames.csv', tafel), s.reste_der_datei('frames.csv', tafel)), (tafel.replace(name+'\n', '<USER>\n') if ersetzt else tafel, ['<USER>']*ersetzt), name)
        # Ein Log von frueher, in dem es die Felder schon getroffen hat
        alt = json.loads('{"thermal_<USER>": 2, "<USER>": "", "r<MAC NAME>ed": [1], "mac": {"chip": "M4"}}', object_hook=privat.Felder)
        self.assertEqual((alt['thermal_max'], alt['hang'], alt['rendered'], alt['mac']['chip'], alt.get('note')), (2, '', [1], 'M4', None))
        with self.assertRaises(KeyError):
            alt['mac']['model']

    def test_spielpfad_in_jeder_schreibweise(self):
        p = str(self.exe)
        for form in (p, 'Z:'+p.replace('/', '\\'), ('Z:'+p.replace('/', '\\')).replace('\\', '\\\\'), p.replace(' ', '%20'), p.upper()):
            t = self.sauber(form)
            self.assertIn('<GAME', t)
            self.assertNotIn('spiel', t.lower())
        # Ein Umlaut im Ordner: Der Finder zerlegt ihn, Wine schreibt ihn in einem Stueck
        for hier, dort in (('u\u0308', '\xfc'), ('\xfc', 'u\u0308')):
            s = privat.Sauber(Orte(dict(spiel=HAUS+'/D%snen' % hier, spiel_exe='eimer.exe'), self.orte.ordner), mac=MAC, haus=HAUS)
            self.assertEqual(s('path=Z:'+HAUS.replace('/', '\\')+'\\D%snen\\eimer.exe n=1' % dort), 'path=Z:<GAME>\\<GAME EXE> n=1')

    def test_harmloses_bleibt(self):
        for t in DUERFEN:
            self.assertEqual(self.sauber(t), t)

    def test_nichts_aus_dem_spiel(self):
        """Das Log kommt in eine oeffentliche Meldung: keine Namen seiner Dateien und Ordner, keine Titelnummer. Alles hier ist erfunden. Gezeigt werden sie ihm als
        eigene Laufwerke, in doppelten Strichen und im Paket noch einmal verdoppelt. Der Rest der Zeile bleibt"""
        (self.exe.parent/'daten').mkdir()
        (self.exe.parent/'daten/Strandkorb_2.Xyz').write_text('x')
        s, daten = privat.Sauber(self.orte, mac=MAC, haus=HAUS), 'C:\\users\\crossover\\AppData\\Local\\winmac\\data\\'
        for text, soll in (
                (r'opened path="G:\\.\\strand\\korb a\\eimer b.xyz" n=1', 'opened path="G:#.xyz" n=1'), (r'\"opened path=\"G:\\\\.\\\\strand\\\\eimer.xyz\" n=1\"', r'\"opened path=\"G:#.xyz\" n=1\"'),
                ('open D:/strand/eimer.xyz: not found', 'open D:#.xyz: not found'), ('G:\\strand', 'G:#'), ('drive=G root=Z:<GAME> ok', 'drive=G root=Z:<GAME> ok'),
                ('Z:'+str(self.exe.parent).replace('/', '\\')+'\\strand\\eimer.xyz x', 'Z:<GAME>#.xyz x'), ('"'+str(self.exe.parent)+'/ein eimer/am strand.xyz" x', '"<GAME>#.xyz" x'),
                (str(self.exe), '<GAME>/<GAME EXE>'), ('root='+daten+'0000BEEF/temp x', 'root='+daten+'<TITLE># x'), ('root='+daten+'1234ABCD\\x.ini', 'root='+daten+'<TITLE>#.ini'),
                ('title          0000BEEF, storage', 'title          <TITLE>, storage'), ('title          1234ABCD, storage', 'title          <TITLE>, storage'),
                ('/00000000-0000-0000-0000-00001234abcd/update"', '/00000000-0000-0000-0000-<TITLE>#"'), ('id=0x%s 0000BEEF' % '0000BEEF'.lower(), 'id=<TITLE> <TITLE>'),
                ('path="strand/eimer.xyz"', 'path="#.xyz"'), ('container="Eimer 1" dir=\\"eimer\\"', 'container="#" dir=\\"#\\"'), ('read strandkorb_2.xyz twice', 'read #.xyz twice'),
                ('eimer_01.zpf', '#.zpf'), ('title dll      eimer.neu.dll at 0x2c', 'title dll      #.dll at 0x2c'), ('bound          eimer.dll: 1 hle', 'bound          #.dll: 1 hle'),
                ('gpuEvent-Mein Tagebuch-2026-01-01-1.ips', 'gpuEvent-other-2026-01-01-1.ips'), (r'path="g:\\strand\\eimer.xyz" n=1', 'path="g:#.xyz" n=1'), ('open d:/strand/eimer.xyz', 'open d:#.xyz'),
                ('capacity=1 name="eimerGeraet" iid="43"', 'capacity=1 name="#" iid="43"'), ('exe="eimer.exe" args="-strand 1"', 'exe="#.exe" args="#"'), ('relaunched pid=1 args=["run", "-strand"]', 'relaunched pid=1 args=[#]'),
                ('a title DLL failed dll="eimer.dll" error=x', 'a title DLL failed dll="#.dll" error=x'), ('offline url="https://strand.example/eimer?id=1"', 'offline url="https://#"'),
                ('lookup blocked destination=karlas-alter-mac.firma.example', 'lookup blocked destination=<HOST>'), ('connect blocked destination=strand.example:443', 'connect blocked destination=<HOST>'),
                ('10:00Z  INFO title: no common:/strand/eimer (3), see x:\\korb\\b.xyz or eimer.xyz', '10:00Z  INFO title: no # (3), see x:#.xyz or #.xyz'), ('  title said: eimer.xyz is missing', '  title said: #.xyz is missing'),
                (r'dir="C:\x\winmac\data\1234ABCD\eimer am strand (1)\korb.xyz" n=1', r'dir="C:\x\winmac\data\<TITLE>#.xyz" n=1'),
                (r'a="b" dir=C:\winmac\data\1234ABCD\eimer c="d"', r'a="b" dir=C:\winmac\data\<TITLE># c="d"'),
                # Eine Bibliothek neben dem Spiel nennt das Protokoll zuerst selbst. Ihr Name verschwindet auch dann, wenn die Platte mit dem Spiel gerade nicht da ist
                ('title dll      muschel.dll at 0x2c\n  #0  muschel.dll+0x12', 'title dll      #.dll at 0x2c\n  #0  #.dll+0x12')):
            self.assertEqual((s(text), s(s(text)), s.reste(s(text))), (soll, soll, []), text)
            self.assertEqual(bool(s.reste(text)), text != soll, text)
        for text in ('slices="28/2.1" path=""', 'bound          <GAME EXE>: 1 hle', 'C:\\windows\\system32\\kernel32.dll', 'MicrosoftGame.config', 'xgameruntime.dll', 'gpuEvent-wine-2026-01-01-1.ips',
                     'file="Z:~\\\\Library\\\\a b.toml"', 'Speed 30: /x, D::a', 'blocked destination=any', 'url="https://a.xboxlive.com/x"', '10:00Z  INFO title: error 3 (1.5 of 2.0 s)', 'iid="cd66"', 'hash=0123456789abcdef', 'title dll', '00000000-0000-0000-0000-000000000000'):
            self.assertEqual((s(text), s.reste(text)), (text, []), text)

    def test_absturzbericht(self):
        """macOS schreibt \\/ fuer /, und es nennt das Geraet, das Programm, aus dem der Starter kam, und ein paar Befehle des Programms. Pruefsummen und Zahlen bleiben"""
        text = json.dumps(dict(crashReporterKey='AB12', incident='CD34-56', bootSessionUUID='EF56', sleepWakeUUID='', coalitionName='org.beispiel.Tagebuch', responsibleProc='Tagebuch',
                               parentProc='Tagebuch', procPath='/Users/'+'kkoeder/x/wine', instructionByteStream=dict(beforePC='QUJD', atPC='REVG'), uptime=120, logWritingSignature='ab'*20,
                               trialInfo=dict(rollouts=[dict(rolloutId='5f00', deploymentId=1, factorPackIds={'A': 'b'})], experiments=[]), usedImages=[dict(uuid='99887766-aaaa-bbbb-cccc-ddddeeeeffff')]),
                          indent=1).replace('/', '\\/')
        t = self.sauber.absturz(text)
        self.assertEqual(self.sauber.reste(t), [])
        z = json.loads(t)
        self.assertEqual({z[n] for n in ('crashReporterKey', 'incident', 'bootSessionUUID', 'sleepWakeUUID', 'coalitionName', 'responsibleProc', 'parentProc', 'logWritingSignature')}, {'-'})
        self.assertEqual((z['instructionByteStream'], z['trialInfo']['rollouts'][0]), (dict(beforePC='-', atPC='-'), dict(rolloutId='-', deploymentId=1, factorPackIds='-')))
        self.assertEqual((z['procPath'], z['uptime'], z['usedImages']), ('~/x/wine', 120, [dict(uuid='99887766-aaaa-bbbb-cccc-ddddeeeeffff')]))
        for wer, soll in (('Tagebuch', 'other'), ('wine64', 'wine64'), ('<unknown>', '<unknown>')):
            self.assertEqual(json.loads(self.sauber.absturz(json.dumps(dict(process_name=wer))))['process_name'], soll)


class MitLauf(unittest.TestCase):
    """Ein nachgebauter Mac, dazu Laufordner nach Wunsch."""

    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.w = Path(d.name).resolve()
        self.pfade = mac_bauen(self.w)
        self.orte = Orte.lesen(self.pfade)

    def ton(self, zeit, strom, sek, geholt, gesamt=None, ende=False, hart=0, wieder=0, **mehr):
        """Eine Zeile des Tontreibers. Ihr Muster kommt aus seinem Quelltext, damit es auffaellt, wenn er sie einmal anders schreibt"""
        q = (HIER.parents[2]/'tools/macos/patches-arm64/80-sound.patch').read_text(encoding='utf-8')
        q = q[q.index('"winmac_ton zeit='):]
        vorn, hinten = ''.join(re.findall(r'"(.*?)"', q[:q.index(',\n')])).split(' | gesamt ')
        fuell = lambda t, w: re.sub(r'(\w+)=(%[.\d]*l?[sudf])(/%lu)?', lambda m: m[1]+'='+m[2] % w.get(m[1], 0)+'/0'*bool(m[3]), t)
        z = fuell(vorn, dict(zeit=zeit, strom=strom, sek=sek, holen=geholt, takte=geholt, geraet=81, **mehr))+' | gesamt '+fuell(hinten, dict(sek=sek if gesamt is None else gesamt, spiel_hart=hart, spiel_wieder=wieder)).replace('%s\\n', ' ENDE'*ende)
        self.assertNotIn('%', z)
        return z

    AUF = 'winmac_ton strom=%d angelegt: 48000 Hz, 2 Kanaele, 32 Bit, Ereignis 1, Takt 480 Bilder, Ring 6496 Bilder (dem Kunden gemeldet 1440)'
    HALT = 'winmac_ton strom=%d holt keinen Ton mehr, neu gestartet: %d (Geraet 81)'

    def lauf(self, bilder=6000, mhz=(1600, 1600), code=0, stufe='high', name='20261224-100000-000001_Hybrid_1', muell=0, menge=6, zwischen=10**9, jedes=50, leer=.1, gehoben=0, menue=range(0), lang=80, laden=0, **mehr):
        """Ein Laufordner, wie ihn eine Fahrt hinterlaesst: 20 Bilder je Sekunde, jedes 100. dauert `lang` ms, die Karte rechnet 90 %, in `menge` Auftraegen je
        Bild. Ab dem Bild `zwischen` steht vor jedem echten Bild ein erzeugtes (Frame generation). `jedes`: ms je Bild, ausser 50 ohne Ausreisser, `leer`: so lange davon wartet die Karte,
        `gehoben`: nach diesem Bild sagt das Programm, dass die gewaehlte Grenze jetzt gilt, `menue`: Bilder eines Menues, mit 30 je Sekunde, zwei Auftraegen und fast ohne
        Arbeit, `laden`: so lange dauert jedes Bild, bis die Welt geladen ist, `mehr`: andere Einstellungen."""
        run = self.w/'Laeufe.noindex'/name
        run.mkdir(parents=True)
        t, start = 10**12, 10**12
        z = random.Random(1)
        with (run/'Spiel.log').open('w') as log:
            for i in range(1, bilder+1):
                ms = 33.34 if i in menue else laden if laden and i <= protokoll.wache.GELADEN else lang if i % 100 == 0 and jedes == 50 else jedes
                log.write((1 if i in menue else menge)*('GPUCLOCK 4 %d %d %d %d %d 1\n' % (i, t+10**6, t+int(ms*(.95 if i in menue else leer)*1e6), t+int(ms*1e6)-1000, t+int(ms*1e6))))
                t += int(ms*1e6)
                if i >= zwischen:
                    log.write('GPUCLOCK g %d %d %d %d %d 1\n' % (i, t-9000, t-5000, t-3000, t))
                log.write('GPUCLOCK p %d %d %d %d %d 1\n' % (i, t-2000, t-900, t, t+10))
                if i == gehoben:
                    log.write('2026-12-24T10:00:00Z  INFO \x1b[2mwinmac_gpu::frame\x1b[0m\x1b[2m:\x1b[0m frame interval raised \x1b[3minterval\x1b[0m\x1b[2m=\x1b[0m8.333ms\n')
                if ms == lang:
                    log.write('2026-12-24T10:00:00Z  WARN \x1b[2mm\x1b[0m: metal hitch: lange frame=%d ms=%d guard_wait_ms=1 submit_ms=2 gpu_ms=%d upload_ms=1 '
                              'new_pipelines=[0, 0]\n' % (i, lang, lang*7//8))
            log.write('2026-12-24T10:00:01Z  WARN x: nicht da %s/geheim und %s\n' % (HAUS, self.orte.spiel))
            for _ in range(muell):
                log.write('%030x\n' % z.getrandbits(120)*32)
        kopf = 'monotonic_ns fp_B peak_B swap_B compressor_B pressure thermal game_cores background_cores busy_pct'.split()
        sekunden = int((t-start)/1e9)
        with (run/'ram.tsv').open('w') as h:
            h.write('\t'.join(kopf)+'\n'+''.join('%d\t%d\t%d\t0\t0\t1\t0\t4.0\t0.5\t40\n' % (start+i*10**9, 15*2**30, 16*2**30) for i in range(sekunden+1)))
        with (run/'takt.tsv').open('w') as h:
            h.write('monotonic_ns\tgame_cpu_mhz\tgame_fast_core_pct\tgame_cpu_W\tgpu_mhz\tgpu_active_pct\tgpu_W\n')
            h.write(''.join('%d\t4000\t90\t8\t%d\t95\t20\n' % (start+i*10**9, mhz[0]+(mhz[1]-mhz[0])*i//max(sekunden, 1)) for i in range(sekunden+1)))
        with (run/'faeden.tsv').open('w') as h:
            h.write('monotonic_ns\ttid\tname\tcpu_ns\n'+''.join('%d\t7\tRender\t900000000\n' % (start+i*10**9) for i in range(sekunden+1)))
        wahl = dict(o.STANDARD, log='on', log_level=stufe, **mehr)
        (run/'env.json').write_text(json.dumps({'WINMAC_OUTPUT': '1920x1080', 'HOME': HAUS, 'GH_TOKEN': 'ghp_'+'a'*30}))
        (run/'Start.json').write_text(json.dumps(dict(starter='WinMac Hybrid', wahl=wahl, angaben=dict(innen=[1280, 720], ausgabe=[1920, 1080]), geraet=GERAET,
                                                      start_utc='2026-12-24T10:00:00+00:00', monotonic_ns=start, fremdlast={})))
        (run/'Ende.json').write_text(json.dumps(dict(game_exit=code, exit_utc='2026-12-24T10:05:00+00:00', belege=dict(console=True),
                                                     protokoll=dict(schutz=True, innen=[1280, 720], skalierer='FSR 4'), wache=dict(laengste_pause_s=.2, auftraege=1))))
        return run

    def zip_aendern(self, pfad, tun):
        with zipfile.ZipFile(pfad) as z:
            teile = {n: z.read(n) for n in z.namelist()}
        s = json.loads(teile['summary.json'])
        tun(s, teile)
        with zipfile.ZipFile(pfad, 'w') as z:
            for n, inhalt in dict(teile, **{'summary.json': json.dumps(s).encode()}).items():
                z.writestr(n, inhalt)

    def auswerten(self, *worte):
        r = sp.run([sys.executable, '-I', '-B', str(AUSWERTER), *map(str, worte)], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout


class Paket(MitLauf):
    def test_der_weg_des_bildes(self):
        """Was fuer 4K zu klein ist, macht FSR 4 erst 2560x1440 gross. Nur dann nennt das Log eine dritte Groesse, und eines von frueher kennt sie nicht"""
        for n, (innen, mehr, soll, kurz) in enumerate((
                ([960, 544], dict(skaliert=[2560, 1440]), '960 x 544, made 2560 x 1440 first, shown at 3840 x 2160, upscaler FSR 4', '960x544 -> 2560x1440 -> 3840x2160'),
                ([1472, 828], dict(skaliert=[3840, 2160]), '1472 x 828, shown at 3840 x 2160, upscaler FSR 4', '1472x828 -> 3840x2160'),
                ([1472, 828], {}, '1472 x 828, shown at 3840 x 2160, upscaler FSR 4', '1472x828 -> 3840x2160'))):
            run = self.lauf(name='20261224-12000%d-000001_Hybrid_1' % n)
            for datei, name, neu in (('Start.json', 'angaben', dict(innen=innen, ausgabe=[3840, 2160], **mehr)), ('Ende.json', 'protokoll', dict(schutz=True, innen=innen, skalierer='FSR 4'))):
                inhalt = json.loads((run/datei).read_text())
                (run/datei).write_text(json.dumps(dict(inhalt, **{name: neu})))
            with zipfile.ZipFile(protokoll.packen(run, self.orte)['path']) as z:
                s, text = json.loads(z.read('summary.json')), z.read('summary.txt').decode()
            self.assertIn(' '+soll+'\n', text)
            self.assertEqual(protokoll.bericht.bild_text(s), soll)
            self.assertTrue(protokoll.bericht.bildschirm(s).startswith(kurz+', FSR 4, '), protokoll.bericht.bildschirm(s))

    def test_welchen_weg_metalfx_ging(self):
        """Ob MetalFX im Bild rechnete oder daneben, sagt das Log mit den Worten der Option "Experimental faster MetalFX", so wie es wirklich lief und nicht, wie der Schalter stand. Gibt die
        Bruecke den Weg mitten im Spiel auf, stehen beide da, und das Log bestaetigt den Schalter nicht. Mit FSR 4 rechnet MetalFX nicht, und ein Log von frueher nennt keinen Weg"""
        bruecke = (HIER.parents[2]/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8')
        zeile = re.search(r'fprintf\(stderr, "(winmac_metal: MetalFX temporal scaler created [^"]*)\\n"', bruecke)[1].replace('%lu', '1280').replace('%d', '0')
        innen, daneben = (zeile % ('_M4FXTemporalScalingEffectV4', w)+'\n' for w in re.search(r'MFX_DIRECT_KEY \? "(\w+)" : "(\w+)"', bruecke).groups())
        self.assertIn('works %s and not beside it' % nachher.WEGE[b'inside'], o.NACH_ID['metalfx_direct'].text)
        fsr4 = 'winmac_metal: first FSR 4 frame encoded 1280x720 -> 1920x1080\n'
        zahlen = bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        for n, (log, skalierer, weg) in enumerate(((innen, 'MetalFX', 'inside each frame'), (innen*3, 'MetalFX', 'inside each frame'), (daneben, 'MetalFX', 'beside each frame'),
                                                   (innen+'x\n'+daneben, 'MetalFX', 'inside each frame, then beside each frame'), (daneben+fsr4, 'FSR 4', ''), (innen.replace(' way=inside', ''), 'MetalFX', ''), ('x\n', 'game', ''))):
            run = self.lauf(name='20261224-13000%d-000001_Hybrid_1' % n, bilder=9000)
            (run/'weg.log').write_text('davor\n'+log)
            ja, mehr = nachher.belege(run/'weg.log', o.STANDARD)
            self.assertEqual((mehr['skalierer'], mehr['skalierer_weg'], 'metalfx_direct' in ja), (skalierer, weg, False), log)
            an = nachher.belege(run/'weg.log', dict(o.STANDARD, fsr4='off', metalfx_direct='on'))[0]
            self.assertEqual(an.get('metalfx_direct'), weg == 'inside each frame' if skalierer == 'MetalFX' else None, log)
            ende = json.loads((run/'Ende.json').read_text())
            (run/'Ende.json').write_text(json.dumps(dict(ende, protokoll=dict(mehr, schutz=True, innen=[1280, 720]))))
            s = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]
            self.assertEqual((s['upscaler'], s['upscaler_way']), (skalierer, weg))
            soll = ' upscaler %s%s' % (skalierer, ', '*bool(weg)+weg)
            self.assertTrue(protokoll.bericht.bild_text(s).endswith(soll))
            self.assertIn(soll+'\n', protokoll.als_text(s))
            self.assertEqual(re.findall('(?m)^MetalFX worked (.*)$', bericht.text(s, zahlen, 'world')), [weg]*bool(weg))
            self.assertEqual(protokoll.bericht.bild_text({n: x for n, x in s.items() if n != 'upscaler_way'}), protokoll.bericht.bild_text(dict(s, upscaler_way='')))      # ein Log von frueher

    def test_welcher_hochrechner_zuletzt_lief(self):
        """Wer unter F10 "bilinear" oder "spatial" waehlt, hat weder FSR 4 noch MetalFX "temporal" mehr. Das Log nannte trotzdem den vom Anfang. Es zaehlt die letzte Wahl, auch eine, die das
        Spiel von frueher gemerkt hat, ausser die Bruecke sagt danach, dass wieder einer der beiden rechnet: Dann fehlt nur die Zeile dazu"""
        quelle = lambda pfad: (HIER.parents[2]/pfad).read_text(encoding='utf-8')
        menu, gemerkt = quelle('crates/winmac-hle/src/settings/menu.rs'), quelle('crates/winmac-hle/src/settings.rs')
        self.assertIn('"settings       menu: {} {} -> {}, at once; {saved}"', menu)
        self.assertRegex(gemerkt, r'"settings       \{\}: \{\}",\s+path\.display\(\),\s+if set\.is_empty\(\)')
        self.assertIn('format!("{} of {} options set: {}", set.len(), opts.len(), set.join(", "))', gemerkt)
        self.assertEqual(re.findall(r'c\("(\w+)", ', re.search(r'key: "upscaler",.*?choices: &\[(.*?)\]', quelle('crates/winmac-hle/src/settings/options.rs'), re.S)[1]),
                         ['temporal', *(x.decode() for x in nachher.ANDERE)])
        self.assertIn(nachher.ZEITLICH.decode().removeprefix('winmac_metal: '), quelle('tools/metal/bridge/cloud-motion.h'))
        wahl = lambda alt, neu: "settings       menu: upscaler %s -> %s, at once; written to C:\\x\\y.ini\n" % (alt, neu)
        immer, von_vorn = "default (launcher's)", 'settings       C:\\x\\y.ini: %s\n'
        mfx, fsr4 = 'winmac_metal: MetalFX temporal scaler created 1280x720 -> 1920x1080 (cfmt=115 way=beside)\n', 'winmac_metal: first FSR 4 frame encoded 1280x720 -> 1920x1080\n'
        wolken = nachher.ZEITLICH.decode()+'3133 of the last 3133 pictures\n'
        weg = 'beside each frame'
        for n, (log, soll) in enumerate((
                (von_vorn % 'every option at default (the launcher\'s)'+mfx+wolken, ('MetalFX', weg)),
                (mfx+wolken+wahl(immer, 'bilinear'), ('bilinear', '')),
                (mfx+wahl(immer, 'spatial'), ('MetalFX spatial', '')),
                (mfx+wahl(immer, 'bilinear')+wahl('bilinear', immer), ('MetalFX', weg)),
                (mfx+wahl(immer, 'temporal')+wahl('temporal', immer)+wahl(immer, 'bilinear')+wahl('bilinear', 'temporal'), ('MetalFX', weg)),
                (mfx+fsr4+wahl(immer, 'bilinear'), ('bilinear', '')),
                (mfx+fsr4+wahl(immer, 'bilinear')+wahl('bilinear', 'temporal'), ('FSR 4', '')),
                (von_vorn % '1 of 45 options set: upscaler=bilinear', ('bilinear', '')),
                (von_vorn % '3 of 45 options set: frame_generation=redstone, upscaler=bilinear, present_filter=linear', ('bilinear', '')),
                (von_vorn % '1 of 45 options set: upscaler=spatial'+wahl('spatial', immer)+mfx, ('MetalFX', weg)),
                (mfx+wahl(immer, 'bilinear')+'[cut by HybridMac] 252.5 MB were left out here to save disk space.\n'+wolken, ('MetalFX', weg)))):
            p = self.w/('hochrechner%d.log' % n)
            p.write_text('davor\n'+log)
            mehr = nachher.belege(p, o.STANDARD)[1]
            self.assertEqual((mehr['skalierer'], mehr['skalierer_weg']), soll, log)

    def test_zahlen_stufen_und_auswerter(self):
        a = protokoll.packen(self.lauf(), self.orte, 'Es ruckelt am Strand')
        with zipfile.ZipFile(a['path']) as z:
            namen = set(z.namelist())
            s = json.loads(z.read('summary.json'))
            bilder = list(csv.DictReader(io.StringIO(z.read('frames.csv').decode())))
            alles = b''.join(z.read(n) for n in namen)
        self.assertEqual(namen, {'summary.txt', 'summary.json', 'seconds.csv', 'frames.csv', 'threads.csv', 'buffers.csv', 'game.log'})
        self.assertAlmostEqual(s['performance']['average_fps'], 1000/50.3, 1)
        self.assertAlmostEqual(s['performance']['slowest_1pct_fps'], 12.5, 1)
        self.assertEqual((s['performance']['limited_by'], s['stutters']['long']), ('graphics chip', dict(over_ms=50, count=45, by_cause={'graphics chip': 45})))
        self.assertEqual({b['cause'] for b in bilder if float(b['interval_ms']) > 70}, {'graphics chip'})
        for verraeter in (b'kkoeder', b'ghp_', str(self.w/'spiel').encode()):
            self.assertNotIn(verraeter, alles)
        self.assertIn(b'<GAME>', alles)
        text = self.auswerten(a['path'])
        self.assertIn('Es ruckelt am Strand', text)
        self.assertIn('Limited by the graphics chip', text)
        self.assertIn('Render', text)
        self.assertIn('Nothing unusual', text)
        leise = protokoll.packen(self.lauf(stufe='low', name='20261224-110000-000001_Hybrid_1'), self.orte)
        with zipfile.ZipFile(leise['path']) as z:
            self.assertEqual(set(z.namelist()), {'summary.txt', 'summary.json', 'seconds.csv', 'game.log'})
        v = self.auswerten(a['path'], leise['path'])
        self.assertIn('log_level                        high -> low', v)
        daten = json.loads(self.auswerten('--json', a['path']))[0]
        self.assertEqual(daten['notable'], [])

    def test_ohne_session_log_ist_unbekannt_nicht_null(self):
        """War das Session log aus, wird nach dem Spiel trotzdem eins gespeichert, wenn jemand es will. Speicher und Waerme hat dann niemand gemessen, und genau das steht da"""
        run = self.lauf()
        with (run/'Spiel.log').open('a') as log:
            log.write('2026-12-24T10:00:02Z  INFO memory at periodic: device 11.5 GiB\n')
        mit = json.loads(self.auswerten('--json', protokoll.packen(run, self.orte)['path']))[0]
        (run/'ram.tsv').unlink()
        start = json.loads((run/'Start.json').read_text())
        for an, satz in (('on', 'The game, swap and heat were not measured'), ('off', 'The game, swap and heat were not measured (session log off)')):
            (run/'Start.json').write_text(json.dumps(dict(start, wahl=dict(start['wahl'], log=an))))
            a = protokoll.packen(run, self.orte)
            with zipfile.ZipFile(a['path']) as z:
                kurz = '\n'.join(bericht.eckdaten(json.loads(z.read('summary.json'))))
            self.assertIn('\nMemory: graphics chip up to 11.5 GB. %s\n' % satz, a['summary'])
            self.assertIn('\nMemory     graphics chip up to 11.5 GB. %s\n' % satz, kurz+'\n')
            for text in (a['summary'], kurz):
                self.assertNotRegex(text, r'swap up to|under pressure|(?i:heat) .*level')
            ohne = json.loads(self.auswerten('--json', a['path']))[0]
            self.assertEqual([(x['memory_GB'], x['swap_GB'], x['graphics_GB']) for x in (mit, ohne)], [(16.0, 0.0, 11.5), (None, None, 11.5)])
            self.auswerten(a['path'])
        # Das Original nennt weder seine Bilder noch die langen darunter und nichts ueber den Ton. Im Vergleich sah es aus, als ruckelte es dort nie
        run = self.lauf(version='original', name='20261224-110000-000001_Hybrid_1')
        log = run/'Spiel.log'
        log.write_text(''.join(z for z in log.read_text().splitlines(True) if 'GPUCLOCK' not in z and 'metal hitch' not in z)
                       + ''.join('2026-12-24T10:%02d:00Z  INFO x: metal frame summary frame=%d fps=22.5\n' % (i, 2000+i*100) for i in range(12)))
        b = protokoll.packen(run, self.orte)
        self.assertIn('\nSpeed after loading: 22.5 FPS on average (from its own 5-second lines)\n', b['summary'])
        self.assertNotRegex(b['summary'], 'Stutters|Frames of 50 ms|Audio')
        for _ in range(2):
            x = json.loads(self.auswerten('--json', b['path']))[0]
            self.assertEqual([x[n] for n in ('fps', 'stutters_per_minute', 'frames_over_50_per_minute', 'sound_gaps_per_minute', 'missing_sound_s')], [22.5]+[None]*4)
            self.zip_aendern(b['path'], lambda s, teile: s.update(stutters=dict(over_ms=50, count=0, by_cause={}, worst=[]), audio=dict(missing=0, longest_gap_ms=0.)))     # so schrieb es 2026-12-28-6
        self.auswerten(a['path'], b['path'])

    def test_warten_auf_eine_pipeline(self):
        """Stand ein Faden des Spiels fuer eine Pipeline still, heisst der Ruckler auch so, aber nur der des Bildes, das danach als naechstes kam: Die Nummern in beiden
        Zeilen liegen manchmal um eins auseinander. Ein Warten ohne Ruckler zaehlt mit, und fehlte die Pipeline danach noch, steht es da. Alle Zeilen hier sind erfunden"""
        def zeile(bild, um, text):          # geschrieben `um` ms nach dem Ende dieses Bildes, und alle 40 ms eines
            return '\x1b[2m2026-12-24T10:%02d:%09.6fZ\x1b[0m  INFO ' % divmod((bild*40+um)/1e3, 60)+re.sub(r'(\w+)=', '\x1b[3m\\1\x1b[0m\x1b[2m=\x1b[0m', text)+'\n'
        ruckler = lambda bild, ms, gpu=10, hoch=1, neu=0: zeile(bild, 0, 'metal hitch: a frame longer than WINMAC_METAL_HITCH_MS frame=%d ms=%d guard_wait_ms=1 submit_ms=2 gpu_ms=%d upload_ms=%d '
                                                                'new_pipelines=[0, 0, %d, 0] new_wraps=0' % (bild, ms, gpu, hoch, neu))
        warten = lambda bild, ms, um=-5, da='true': zeile(bild or 0, um, 'a title thread waited for a pipeline (WINMAC_PIPELINE_WAITS) frame=%s waited_ms=%.1f made=%s make_ms=0.0 being_made=1' % (bild, ms, da))
        run = self.lauf(bilder=3000, jedes=40)
        with (run/'Spiel.log').open('a') as log:
            log.write(''.join((
                warten(3, 67.7),                                                    # noch beim Laden, zaehlt wie dessen Ruckler nicht
                warten(1600, 41.4), warten(1600, 40.9), ruckler(1600, 90),          # zwei Faeden, ein Bild
                warten(1700, 51.1),                                                 # kein Ruckler
                ruckler(1800, 612),                                                 # niemand wartete
                ruckler(1900, 72), warten(1900, 81, da='false'),                    # erst die Zeile vom Ruckler, dann die vom Warten, und danach war sie noch nicht da
                warten(2000, 48.3), ruckler(2000, 251),                             # erklaert keine drei Zehntel
                warten(2100, 80.8, da='false'), ruckler(2100, 75, neu=1),           # was schon eine Ursache hatte, behaelt sie
                warten(2200, 45), ruckler(2200, 60, gpu=50), warten(2300, 45), ruckler(2300, 60, hoch=20),
                warten(2401, 44, -50), ruckler(2400, 70),                           # die naechste Nummer, aber zu Ende vor diesem Bild
                warten(2500, 81, 23), ruckler(2501, 69),                            # die Nummer davor: Das Bild 2500 kam, waehrend der Faden noch stand
                ruckler(2600, 60), warten(2600, 44, 10),                            # so auch hier, aber das Bild danach war kein Ruckler
                ruckler(2700, 70), warten(2701, 44),                                # das Bild daneben
                warten(2800, 44, -30), ruckler(2801, 60),                           # schon zu Ende, als das Bild davor kam
                warten('', 99.9, da='false'))))                                     # nennt kein Bild
        ohne = protokoll.packen(run, self.orte)
        (run/'env.json').write_text(json.dumps(dict(WINMAC_PIPELINE_WAITS='40')))
        a = protokoll.packen(run, self.orte)
        with zipfile.ZipFile(a['path']) as z:
            s, bilder = json.loads(z.read('summary.json')), list(csv.DictReader(io.StringIO(z.read('frames.csv').decode())))
        p, w = 'processor or loading', 'waiting for a pipeline'
        self.assertEqual({b['frame']: (b['cause'], b['pipeline_wait_ms'], b['pipeline_waits_open']) for b in bilder if b['cause'] or b['pipeline_wait_ms']}, {
            '3': ('', '67.7', '0'), '1600': (w, '41.4', '0'), '1700': ('', '51.1', '0'), '1800': (p, '', ''), '1900': (w, '81.0', '1'), '2000': (p, '48.3', '0'),
            '2100': ('new pipeline', '80.8', '1'), '2200': ('graphics chip', '45.0', '0'), '2300': ('loading', '45.0', '0'), '2400': (w, '', ''), '2401': ('', '44.0', '0'),
            '2500': ('', '81.0', '0'), '2501': (w, '', ''), '2600': (p, '44.0', '0'), '2700': (p, '', ''), '2701': ('', '44.0', '0'),
            '2800': ('', '44.0', '0'), '2801': (p, '', '')})
        self.assertEqual(s['stutters']['long'], dict(over_ms=50, count=12, by_cause={p: 5, w: 4, 'new pipeline': 1, 'graphics chip': 1, 'loading': 1}))
        self.assertEqual({x['frame']: x['cause'] for x in s['stutters']['worst']}, {1600: w, 1800: p, 2000: p})        # doppelt so lang wie die anderen, die 40 ms dauern
        self.assertEqual(s['stutters']['pipeline_waits'], dict(from_ms=40, count=13, frames=12, longest_ms=81.0, open=2))
        self.assertIn('\n  Waits for a pipeline of 40 ms or more: 13 in 12 frames, the longest 81.0 ms. After 2 of them it was still not there\n', a['summary'])
        self.assertIn('waiting for a pipeline 4', a['summary'])
        self.assertIn('waiting for a pipeline 1', '\n'.join(bericht.eckdaten(s)))
        self.assertNotIn('Waits for a pipeline', ohne['summary'])                   # ohne den Schalter schreibt das Programm nichts davon, dann sagt auch das Log nichts

    def test_was_ein_ruckler_ist(self):
        """Doppelt so lang wie das gewoehnliche Bild der letzten Minute, und nie unter 50 ms. Bis 2026-12-29 war es jedes ab 50 ms, bei 20 Bildern je Sekunde also jedes zweite"""
        def reihe(*teile):          # (ms, so viele Bilder), jedes 100. ein Viertel laenger
            alle = [ms*(1.25 if i % 100 == 99 else 1) for ms, n in teile for i in range(n)]
            return list(enumerate(alle, 1))
        langsam = ruckler.Grenze(reihe((55, 5000)))
        self.assertEqual({langsam(n) for n in (0, 1, 700, 5000, 9999)}, {110})
        self.assertEqual(ruckler.zaehlen(reihe((55, 5000)), [(n, ms, 'x') for n, ms in reihe((55, 5000))])[0]['count'], 0)
        self.assertEqual(ruckler.Grenze(reihe((9, 20000)))(15000), 50)                       # ein schneller Mac: nie unter 50 ms
        self.assertEqual([ruckler.Grenze(reihe((900, n)))(n) for n in (299, 300)], [50, 1800])
        self.assertEqual(ruckler.Grenze([])(5), 50)
        # Wird ein Mac langsam, bleiben die Ruckler von davor Ruckler, und danach ist nicht jedes Bild einer: nur, bis es in der letzten Minute mehr langsame gibt als andere (44 s)
        welt = reihe((33, 20000), (90, 5000))
        g = ruckler.Grenze(welt)
        self.assertEqual([g(n) for n in (1, 19999, 20001, 25000)], [66, 66, 66, 180])
        self.assertEqual(sum(ms >= g(n) for n, ms in welt), 488)
        self.assertEqual(g.angaben(), dict(over_ms=66, over_ms_from=66, over_ms_to=180))
        # War das Fenster zwei Minuten lang verdeckt, ist das kein gewoehnliches Bild
        welt[10000] = 10001, 120000.
        self.assertEqual(ruckler.Grenze(welt)(10002), 66)
        for st, soll in ((dict(over_ms=50), '50 ms'), (dict(over_ms=66.7, over_ms_from=66.6, over_ms_to=67.9), '67 ms'), (dict(over_ms=130.2, over_ms_from=93., over_ms_to=182.4), '93 to 182 ms')):
            self.assertEqual(ruckler.grenze_text(st), soll)

    def test_ruckler_im_log(self):
        """Die Grenze, die galt, steht dabei. Wer nur langsam ist, hat keine Ruckler, und beim Vergleich mit einem Log von frueher zaehlt fuer beide dasselbe. Wie lange die Bilder
        dauern, bis die Welt geladen ist, hebt die Grenze danach nicht"""
        a, b = (protokoll.packen(self.lauf(lang=lang, laden=300*n, name='20261224-1%d0000-000001_Hybrid_1' % n), self.orte) for n, lang in enumerate((80, 150)))
        self.assertIn('\nStutters over 100 ms: 0\n  A stutter takes at least twice as long as the usual frame of the minute before it, and never less than 50 ms.\n'
                      '  Frames of 50 ms or more: 45 (graphics chip 45)\n', a['summary'])
        self.assertIn('\nStutters over 100 ms: 45 (graphics chip 45)\n', b['summary'])
        s = protokoll.lesen(Path(b['path']))[0]
        self.assertIn('Stutters   45 over 100 ms, at least twice the usual frame (graphics chip 45)', bericht.eckdaten(s))
        schnell = ruckler.zaehlen([(i, 16.7) for i in range(9000)], [(8000, 60, 'loading')])[0]
        self.assertIn('Stutters   1 over 50 ms (loading 1)', bericht.eckdaten(dict(s, stutters=schnell)))        # mit 60 Bildern je Sekunde sind 50 ms das Dreifache
        self.assertEqual(s['stutters']['worst'][0], dict(ms=150, frame=6000, gpu_ms=131, cause='graphics chip', new_pipelines=0, over_ms=100.))
        neu = [json.loads(self.auswerten('--json', x['path']))[0] for x in (a, b)]
        self.assertEqual([(x['stutter_over_ms'], x['stutters']) for x in neu], [(100., {}), (100., {'graphics chip': 45})])

        def frueher(s, teile):
            lang = s['stutters'].pop('long')
            s['stutters'].update(lang, worst=[{k: v for k, v in x.items() if k != 'over_ms'} for x in s['stutters']['worst']])
            del s['stutters']['over_ms_from'], s['stutters']['over_ms_to']
        for x in (a, b):
            self.zip_aendern(x['path'], frueher)
            alt = protokoll.lesen(Path(x['path']))[0]
            self.assertIn('\nStutters over 50 ms: 45 (graphics chip 45)\n', protokoll.als_text(alt))       # so zaehlte es damals, und so steht es weiter da
            self.assertIn('Stutters   45 over 50 ms (graphics chip 45)', bericht.eckdaten(alt))
        self.assertEqual([json.loads(self.auswerten('--json', x['path']))[0] for x in (a, b)], neu)
        self.zip_aendern(a['path'], lambda s, teile: teile.pop('frames.csv'))        # ohne seine Bilder laesst es sich nicht nachzaehlen: Dann ist es unbekannt
        x = json.loads(self.auswerten('--json', a['path']))[0]
        self.assertEqual((x['stutters_per_minute'], x['stutters'], x['frames_over_50_per_minute']), (None, {}, neu[0]['frames_over_50_per_minute']))
        schnell = protokoll.packen(self.lauf(jedes=33.34, name='20261224-130000-000001_Hybrid_1'), self.orte)
        self.assertIn('counted from 100 ms on in A and from 67 ms on in B', self.auswerten(b['path'], schnell['path']))
        self.assertNotIn('Stutters are counted', self.auswerten(b['path'], b['path']))

    def test_ein_ruckler_hat_eine_ursache(self):
        """Waren Karte und Prozessor beide langsam, oder kam noch ein neuer Shader dazu, zaehlt das Bild trotzdem nur einmal: Die Ursachen ergeben zusammen die Zahl der Ruckler"""
        run = self.lauf(bilder=3000, jedes=40)
        faelle = ((130, 10, 0, 'graphics chip'), (106, 30, 0, 'graphics chip'), (104, 30, 0, 'processor or loading'), (75, 44, 0, 'processor or loading'), (120, 60, 0, 'loading'), (120, 60, 2, 'new pipeline'))
        with (run/'Spiel.log').open('a') as log:        # 150 ms, davon so viele die Karte und so viele das Laden
            for i, (gpu, hoch, neu, _) in enumerate(faelle):
                log.write('2026-12-24T10:00:%02d.000000Z  INFO metal hitch: x frame=%d ms=150 guard_wait_ms=0 submit_ms=0 gpu_ms=%d upload_ms=%d new_pipelines=[0, 0, %d, 0] new_wraps=0\n' % (i, 1600+i, gpu, hoch, neu))
        with zipfile.ZipFile(protokoll.packen(run, self.orte)['path']) as z:
            st = json.loads(z.read('summary.json'))['stutters']
        self.assertEqual({x['frame']-1600: x['cause'] for x in st['worst']}, {i: x[3] for i, x in enumerate(faelle)})
        for x in (st, st['long']):
            self.assertEqual((x['count'], sum(x['by_cause'].values())), (len(faelle),)*2)

    @mock.patch.dict(os.environ, WINMAC_LOG_CLIENT_PCM='1')
    def test_pcm_im_paket(self):
        """Zwei Stroeme, drei Abschnitte. Hinter gesamt steht beim zweiten Abschnitt die Summe beider."""
        run = self.lauf(bilder=100, stufe='medium')
        a = self.ton('10:00:05.000', 1, 5, 500, hart=1, spiel_loecher=2, spiel_hart=1, spiel_loch_ms=10.25, spiel_loch_max_ms=10)
        b = self.ton('10:00:10.000', 1, 5, 500, 10, True, hart=2, spiel_loecher=1, spiel_hart=1, spiel_loch_ms=3, spiel_loch_max_ms=3)
        c = self.ton('10:00:10.000', 2, 5, 500, wieder=3, spiel_wieder=3)
        with (run/'Spiel.log').open('a') as log:
            for z in (self.AUF % 1, a, self.AUF % 2, b, c):
                print(z, file=log)
        with zipfile.ZipFile(protokoll.packen(run, self.orte)['path']) as z:
            ton = json.loads(z.read('summary.json'))['sound']
            self.assertEqual(ton['empty']['times'], 0)
            self.assertEqual(ton['client_pcm'], dict(windows=3, open_streams=1, holes=3, abrupt=2, total_ms=13.25, longest_ms=10, repeats=3))
            self.assertIn('Client PCM: 3 driver-detected silent runs (2 flagged abrupt), 13.25 ms summed across 3 recorded stream intervals (overlaps count separately), longest 10.00 ms, 3 repeated periods, streams without an observed end: 1', z.read('summary.txt').decode())

    def test_pcm_stroeme(self):
        def lesen(*zeilen):
            ton = tonausgabe.Tonausgabe(pcm=True)
            for z in zeilen:
                ton.zeile(z.encode(), 86400000)
            return ton.ergebnis().get('client_pcm')

        a, b = self.AUF % 1, self.AUF % 2
        def bericht(nr, zeit=5, gesamt=5, ende=False, hart=1, wieder=2):
            return self.ton('10:00:%02d.000' % zeit, nr, 5, 500, gesamt, ende, hart, wieder,
                            spiel_loecher=1, spiel_hart=1, spiel_loch_ms=10, spiel_loch_max_ms=10, spiel_wieder=2)

        x, y = bericht(1), bericht(2)
        ende = bericht(1, ende=True)
        zwei = dict(windows=2, open_streams=2, holes=2, abrupt=2, total_ms=20, longest_ms=10, repeats=4)
        self.assertEqual(lesen(a, b, x, y), zwei)
        self.assertEqual(lesen(a, ende, a, bericht(1, 10, ende=True)), dict(zwei, open_streams=0))
        self.assertEqual(lesen(a, b, x, y, bericht(1, 10, 10, True, 2, 4)),
                         dict(windows=3, open_streams=1, holes=3, abrupt=3, total_ms=30, longest_ms=10, repeats=6))
        # Neue Uhrzeit, aber ohne ENDE erneut geoeffnet. Umgekehrt richtige Summen, aber aeltere Uhrzeit.
        self.assertIsNone(lesen(a, x, a, bericht(1, 10)))
        self.assertIsNone(lesen(a, x, a, bericht(1, 10, 10, hart=2, wieder=4)))
        self.assertIsNone(lesen(a, x, bericht(1, 4, 10, hart=2, wieder=4)))
        for fall in ((a, x, a, x), (a, ende, a, ende), (a, x, x), (a, x, b), (a, x, b[:35]), (a, x.replace("10:00:", "24:00:")), (x,), (a, b, x, y[:80]),
                     (a, b, x, y, bericht(2, 15, 15, False, 2, 4)), (a, x, bericht(1, 10, 10, False, 1, 4)),
                     (a, x, bericht(1, 10, 10, False, 2, 5)), (a, bericht(1, hart=0)), (a, bericht(1, wieder=0)),
                     (a, x.rsplit(' spiel_hart=', 1)[0]), (a, x+' spiel_wieder=2'), (a, x[:-1]+'?')):
            with self.subTest(fall=fall):
                self.assertIsNone(lesen(*fall))

    def test_pcm_ohne_felder(self):
        """Altes Format nachgebildet: weder im Abschnitt noch hinter gesamt stehen PCM-Zahlen."""
        z = self.ton('10:00:05.000', 1, 5, 500, ende=True, luecken=2, leer_ms=12.5, zu_voll=3)
        alt = re.sub(r' (?:pegel|spiel_\w+|wieder_abstand)=[^ ]+', '', z)
        self.assertNotIn('spiel_', alt)
        self.pcm_unveraendert(alt)

    def test_pcm_beschaedigt(self):
        """Auch nach einem gueltigen Abschnitt bleiben alle Angaben zur Ausgabe erhalten."""
        a = self.ton('10:00:05.000', 1, 5, 500, spiel_wieder=1, wieder=1)
        b = self.ton('10:00:10.000', 1, 5, 500, 10, True, wieder=1, luecken=2, leer_ms=12.5, zu_voll=3)
        self.pcm_unveraendert(a, b.replace('spiel_loch_ms=0.00', 'spiel_loch_ms=nan'))

    def pcm_unveraendert(self, *berichte):
        def lesen(pcm):
            ton = tonausgabe.Tonausgabe(pcm=pcm)
            for z in (self.AUF % 1, *berichte):
                ton.zeile(z.encode(), 86400000)
            return ton.ergebnis()

        alt, neu = lesen(False), lesen(True)
        self.assertEqual(alt['empty'], dict(times=2, ms=12.5, no_room=3))
        self.assertEqual([x['what'] for x in alt['events']], ['opened', 'closed'])
        self.assertNotIn('client_pcm', neu)
        self.assertEqual(neu, alt)
        self.assertEqual(tonausgabe.zeilen(neu), tonausgabe.zeilen(alt))

    def test_pcm_fehlt_oder_null(self):
        """Fehlende oder zerrissene Zahlen sind keine gemessene Null. Die Ausgabe bleibt getrennt."""
        def lesen(*zeilen, pcm=True, auf=self.AUF % 1):
            x = tonausgabe.Tonausgabe(pcm=pcm)
            for z in (auf, *zeilen):
                x.zeile(z.encode(), 86400000)
            return x.ergebnis()
        a = self.ton('23:59:55.000', 1, 5, 500, luecken=1, leer_ms=2)
        b = self.ton('00:00:00.000', 1, 5, 500, 10)
        alt = lesen(a, b, pcm=False)
        self.assertNotIn('client_pcm', alt)
        self.assertEqual(lesen(a, b, auf=(self.AUF % 1).replace('32 Bit', '16 Bit')), alt)
        neu = lesen(a, b)
        self.assertEqual(neu.pop('client_pcm'), dict(windows=2, open_streams=1, holes=0, abrupt=0, total_ms=0, longest_ms=0, repeats=0))
        self.assertEqual(neu, alt)
        self.assertEqual(neu['empty']['times'], 1)
        for kaputt in (a, b[:80], b.replace('gesamt sek=10', 'gesamt sek=25'),
                       b.replace('spiel_loecher=0 ', ''), b.replace('spiel_hart=0', 'spiel_hart=1'),
                       b.replace('spiel_wieder=0', 'spiel_wieder=0 spiel_wieder=0'), b.replace('spiel_loch_ms=0.00', 'spiel_loch_ms=nan'),
                       b.replace('spiel_loecher=0', 'spiel_loecher='+'9'*5000), b.replace('spiel_wieder=0', 'spiel_wieder=-1')):
            self.assertNotIn('client_pcm', lesen(a, kaputt))

    def test_luecken_im_ton(self):
        """Wie viele es waren und wie lang die laengste war. In 5 s passen 937,5 Bloecke: Ein oder zwei, die in einer Zeile fehlen, sind nur gerundet. Zusammengezaehlt waren das nach
        80 Minuten 2 s, wo nichts fehlte"""
        quelle = (HIER.parents[2]/'crates/winmac-hle/src/modules/audio_watch.rs').read_text(encoding='utf-8')
        muster = re.search(r'"(\{seconds:\.2\} s; mixer .*?)"', quelle)[1]
        self.assertIn('static MIXER_GAPS: Span = Span::new([12 * MS, 16 * MS, 24 * MS]);', quelle)
        self.assertEqual((tonausgabe.LUECKE_MS, round(tonausgabe.BLOCK_MS*1e6)), (16, int(re.search(r'BLOCK_NS: u64 = ([\d_]+)', quelle)[1].replace('_', ''))))

        def zeile(fehlen, laengste, spaet):
            werte = iter(('%.1f' % (187.5-fehlen/5), str(fehlen), '%.1f' % laengste, spaet))
            return '2026-12-24T10:00:00Z  INFO winmac_hle::modules::audio_watch: audio watch: '+re.sub(r'\{[^}]*\}', lambda _: next(werte), muster.replace('{seconds:.2}', '5.00'))+'; pace 1\n'
        for n, (was, soll, gemerkt) in enumerate((
                ([(1, 10.4, '0/0/0'), (0, 11.2, '0/0/0')]*200+[(2, 12.6, '1/0/0')], 'no gap over 16 ms, the longest 12.6 ms', (0, 12.6, 0)),
                ([(1, 10.4, '0/0/0'), (2, 25., '1/1/1')], '1 gap over 16 ms, the longest 25.0 ms', (1, 25., 0)),
                ([(1, 10.4, '0/0/0'), (5, 96.4, '1/1/1'), (27, 17.5, '4/2/0'), (22, 11.4, '0/0/0')], '3 gaps over 16 ms, the longest 96.4 ms. The game fell behind with its sound, 0.3 s of it is missing', (3, 96.4, 288)),
                ([], '', None))):
            run = self.lauf(bilder=2000, name='20261224-1%d0000-000001_Hybrid_1' % n)
            with (run/'Spiel.log').open('a') as log:
                log.write(''.join(zeile(*x) for x in was))
            a = protokoll.packen(run, self.orte)
            s = protokoll.lesen(Path(a['path']))[0]
            self.assertEqual(([z for z in a['summary'].split('\n') if z.startswith('Audio')], s['audio']),
                             (['Audio: '+soll]*bool(soll), dict(gaps=gemerkt[0], gaps_over_ms=16, longest_gap_ms=gemerkt[1], missing_ms=gemerkt[2], missing=round(gemerkt[2]/tonausgabe.BLOCK_MS)) if gemerkt else {}))
            if not gemerkt:
                break
            # Wer nach dem Update zurueckgeht, will vielleicht gerade dieses Log melden. Dabei schreibt der Starter die Zusammenfassung neu, und so las sie jede Fassung bis 2026-12-29
            x, st = s['audio'], s['stutters']
            self.assertEqual(('Audio: %d missing blocks, longest gap %.1f ms' % (x['missing'], x['longest_gap_ms']), 'Stutters over %d ms: %d%s' % (
                st['over_ms'], st['count'], ' ('+', '.join('%s %d' % y for y in st['by_cause'].items())+')' if st['count'] else '')),
                             ('Audio: %d missing blocks, longest gap %.1f ms' % (54*(n == 2), gemerkt[1]), 'Stutters over 100 ms: 0'))
        self.auswerten(a['path'])
        x = json.loads(self.auswerten('--json', a['path']))[0]
        self.assertEqual((x['sound_gaps_per_minute'], x['longest_sound_gap_ms'], x['missing_sound_s']), (None,)*3)
        self.zip_aendern(a['path'], lambda s, teile: s.update(audio=dict(missing=401, longest_gap_ms=25.)))          # ein Log von frueher: Seine Summe war nur gerundet
        self.assertIn('\nAudio: the longest gap 25.0 ms\n', protokoll.als_text(protokoll.lesen(Path(a['path']))[0]))
        x = json.loads(self.auswerten('--json', a['path']))[0]
        self.assertEqual((x['sound_gaps_per_minute'], x['longest_sound_gap_ms'], x['missing_sound_s'], x['notable']), (None, 25., None, []))

    def test_der_auswerter_laesst_nichts_liegen(self):
        """Homebrews Python legt neben jede importierte Datei eine uebersetzte, Apples nicht: So ist es hier auch mit Apples. Setup hielte den Quelltext danach fuer geaendert und baute alles neu
        (einrichten.py, baum_kennung). Und mehr als diese zwei Dateien braucht er nicht"""
        z = self.w/'kopie/tools'
        for n in ('logs/analyze.py', 'starter/kern/ruckler.py', 'starter/kern/tonausgabe.py'):
            (z/n).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(HIER.parents[1]/n, z/n)
        r = sp.run([sys.executable, '-I', '-c', 'import runpy, sys; sys.pycache_prefix, sys.dont_write_bytecode = None, False; del sys.argv[0]; runpy.run_path(sys.argv[0], run_name="__main__")', str(z/'logs/analyze.py'), '--help'],
                   capture_output=True, text=True)
        self.assertEqual((r.returncode, [p.name for p in z.rglob('*.pyc')]), (0, []), r.stderr)

    def test_neuer_shader_nur_in_seinem_bild(self):
        """Ein Shader, der Sekunden vor einem Ruckler fertig war, hat ihn nicht gemacht. Bis zum 28.12.2026 zaehlte alles seit dem Ruckler davor"""
        zeile = lambda ms, text: '2026-12-24T10:00:%09.6fZ  INFO %s\n' % (ms/1e3, text)
        shader = lambda ms, cached='false': zeile(ms, 'shader translated stage="compute" hash=1 user_data=0 samplers=0 cached=%s ms=9 user_ms=9 kernel_ms=0' % cached)
        ruckler = lambda ms, bild, neu=0: zeile(ms, 'metal hitch: a frame frame=%d ms=100 guard_wait_ms=0 submit_ms=0 gpu_ms=9 upload_ms=0 new_pipelines=[0, 0, %d, 0] new_wraps=0' % (bild, neu))
        run = self.lauf(bilder=3000, jedes=40)
        with (run/'Spiel.log').open('a') as log:
            log.write(''.join((shader(19000), shader(1000), ruckler(9000, 1600), shader(50001), ruckler(10000, 1700), shader(9950), ruckler(20000, 1800, neu=1), shader(29950, 'true'),
                               ruckler(30000, 1900), ruckler(40000, 2000), shader(39901), ruckler(50000, 2100))))        # viele Faeden schreiben, darum stehen die Zeilen nicht immer der Reihe nach da
        with zipfile.ZipFile(protokoll.packen(run, self.orte)['path']) as z:
            worst = json.loads(z.read('summary.json'))['stutters']['worst']
        p = 'processor or loading'
        self.assertEqual({x['frame']: x['cause'] for x in worst}, {1600: p, 1700: 'new shader', 1800: 'new pipeline', 1900: p, 2000: 'new shader', 2100: p})

    def test_die_zeilen_heissen_wie_im_programm(self):
        """Aendert sich eine dieser Zeilen, faende das Log sie nicht mehr und schwiege"""
        ort = HIER.parents[2]/'crates/winmac-gpu/src'
        for datei, text, muster in (('metal/mod.rs', 'metal hitch: ', protokoll.HITCH), ('pipeline/make.rs', 'a title thread waited for a pipeline (WINMAC_PIPELINE_WAITS)', protokoll.GEWARTET)):
            felder = re.search(r'tracing::info!\(((?:(?!tracing::).)*?)"%s' % re.escape(text), (ort/datei).read_text(encoding='utf-8'), re.S)[1]
            namen = re.findall(r'(?m)^ +(\w+)(?: = |,$)', felder)
            self.assertEqual(namen[:muster.groups], re.findall(r'(\w+)=', muster.pattern.decode()))

    def test_echte_und_erzeugte_bilder_getrennt(self):
        """Mit Frame generation bleibt jede Bildrate die der echten Bilder. Die erzeugten stehen daneben, nie darin."""
        ohne = protokoll.packen(self.lauf(name='20261224-120000-000001_Hybrid_1'), self.orte)
        run = self.lauf(zwischen=3001)
        mit = protokoll.packen(run, self.orte)
        zahlen = []
        for a in (ohne, mit):
            with zipfile.ZipFile(a['path']) as z:
                zahlen.append((json.loads(z.read('summary.json'))['performance'], list(csv.DictReader(io.StringIO(z.read('frames.csv').decode()))),
                               list(csv.DictReader(io.StringIO(z.read('seconds.csv').decode())))))
        (p, _, sek), (q, bilder, sek_mit) = zahlen
        gleich = ('frames', 'average_fps', 'slowest_1pct_fps', 'median_ms', 'p99_ms', 'limited_by')
        self.assertEqual([q[n] for n in gleich], [p[n] for n in gleich])
        self.assertNotIn('generated_fps', p)
        self.assertEqual(q['generated_frames'], 3000)                                   # von 4500 gezaehlten echten
        self.assertAlmostEqual(q['generated_fps'], 3000/4500*1000/50.3, 1)
        self.assertEqual([x['generated'] for x in bilder[2990:3010]], ['0']*9+['1']*11)      # das erste Bild hat keinen Abstand
        self.assertEqual([z['fps'] for z in sek], [z['fps'] for z in sek_mit])
        self.assertEqual({z['generated_fps'] for z in sek}, {'0.0'})
        self.assertGreater(float(sek_mit[-3]['generated_fps']), 15)
        self.assertNotIn('Frame generation showed', ohne['summary'])
        self.assertIn('These are real frames. Frame generation showed 13.3 more per second in between.', mit['summary'])
        speed = [next(z for z in bericht.eckdaten(protokoll.lesen(Path(x['path']))[0]) if z.startswith('Speed')) for x in (ohne, mit)]
        self.assertEqual([z.partition('. Frame generation ')[2] for z in speed], ['', 'showed 13.3 more per second in between'])
        r = nachher.bildrate(run/'Spiel.log')
        self.assertEqual((r['fps'], r['erzeugt']), (nachher.bildrate(self.w/'Laeufe.noindex/20261224-120000-000001_Hybrid_1/Spiel.log')['fps'], 3000))
        self.assertIn('Generated on top, not real (FPS)', self.auswerten(mit['path']))
        self.assertNotIn('Generated on top', self.auswerten(ohne['path']))

    def test_belege_fuer_zwischenbilder(self):
        """Dass sie gewaehlt waren, beweist nichts. Ist kein erzeugtes Bild fertig geworden, sagt der Starter das, mit dem Grund aus dem Protokoll."""
        p, an = self.w/'x.log', dict(o.STANDARD, frame_generation='on')
        p.write_text('GPUCLOCK p 1 1 1 1 1 1\nwinmac_metal: frame generation makes no frame: no depth and motion\n')
        ja, mehr = nachher.belege(p, an)
        self.assertEqual((ja['frame_generation'], mehr['keine_zwischenbilder']), (False, 'no depth and motion'))
        self.assertNotIn('frame_generation', nachher.belege(p, o.STANDARD)[0])          # aus gewaehlt, mit F10 angeschaltet: kein Fehler
        with p.open('a') as h:
            h.write('GPUCLOCK g 2 1 1 1 1 1\n')
        ja, mehr = nachher.belege(p, an)
        self.assertEqual((ja['frame_generation'], mehr['keine_zwischenbilder']), (True, ''))
        # Mit Redstone genuegt irgendein Zwischenbild nicht: Die Bruecke sagt es, wenn das erste von dort kam
        self.assertEqual(nachher.belege(p, dict(o.STANDARD, frame_generation='redstone'))[0]['frame_generation'], False)
        with p.open('ab') as h:
            h.write(nachher.REDSTONE+b'intermediate completed on GPU\n')
        ja, mehr = nachher.belege(p, dict(o.STANDARD, frame_generation='redstone'))
        self.assertEqual((ja['frame_generation'], mehr['keine_zwischenbilder']), (True, ''))

    def test_redstone_auf_der_neural_engine(self):
        """Ob AMDs Netze wirklich dort rechneten, sagt das Log der Bruecke, und wenn nicht oder nicht bis zum Ende, sagt der Starter danach, warum. Eine Pause von einer Minute zaehlt nicht"""
        p, amd = self.w/'x.log', dict(o.STANDARD, frame_generation='redstone', redstone_neural='on')
        ordner = Path(protokoll.__file__).parents[3]/'tools/metal/bridge'
        quelle = {n: (ordner/n).read_text(encoding='utf-8') for n in ('fg-neural.h', 'redstone-glue.h', 'redstone-turn.h')}
        self.assertIn('"winmac_metal: first Redstone picture made: %ux%u format %u from %ux%u, near=%.3f far=%.1f fov=%.1f (%s, both networks on the Neural Engine), the camera', quelle['fg-neural.h'])
        self.assertIn('"winmac_metal: AMD Redstone\'s networks for %s stay on the graphics chip: %s\\n"', quelle['redstone-glue.h'])
        for text in ('"AMD Redstone computes on the graphics chip again, for good: the Neural Engine does not come back"', '"AMD Redstone computes on the graphics chip again, for good: the Neural Engine says: %s"',
                     '"AMD Redstone computes on the graphics chip again, for %.0f s: with the Neural Engine it was late'):
            self.assertIn(text, quelle['redstone-turn.h'])
        erstes = 'GPUCLOCK g 2 1 1 1 1 1\nwinmac_metal: first Redstone picture made: 1920x1080 format 70 from 1280x720, near=0.100 far=9.0 fov=60.0 (the way for M3 and M4%s), the camera fits 90 %%\n'
        dort, zurueck = erstes % ', both networks on the Neural Engine', 'winmac_metal: AMD Redstone computes on the graphics chip again, %s: %s\n'
        dort = "winmac_metal: AMD Redstone's networks for 1920x1080 are on the Neural Engine, opened in 1000 ms\n"+dort
        self.assertIn('"winmac_metal: AMD Redstone\'s networks for %s are on the Neural Engine', quelle['redstone-glue.h'])
        for log, soll, warum in ((dort, True, ''), (dort.replace(', both networks on the Neural Engine)', ')'), False, ''), (dort+zurueck % ('for 60 s', 'with the Neural Engine it was late 3 times in a row'), True, ''),
                                 ("winmac_metal: AMD Redstone's networks for 1920x1080 stay on the graphics chip: Setup has not tested the models yet\n"+erstes % '', False, 'Setup has not tested the models yet'),
                                 (dort+zurueck % ('for good', 'the Neural Engine does not come back'), False, 'the Neural Engine does not come back')):
            p.write_text('davor\n'+log)
            ja, mehr = nachher.belege(p, amd)
            self.assertEqual((ja['frame_generation'], ja['redstone_neural'], mehr['kein_neural']), (True, soll, warum), log)
            gesagt = []
            with mock.patch.object(lauf.wache, 'sagen', lambda text, art=None: gesagt.append(text)):
                lauf.abschluss(self.w, amd, dict(wache=dict(bilder=1), belege=ja, protokoll=mehr))
            self.assertEqual([x for x in gesagt if 'Neural Engine. The log says' in x], ['The graphics chip computed AMD Redstone, not the Neural Engine. The log says: '+warum]*bool(warum))
        for anders in (dict(amd, redstone_neural='off'), dict(amd, frame_generation='on'), {n: w for n, w in amd.items() if n != 'redstone_neural'}):       # das letzte ist ein Log von frueher
            ja, mehr = nachher.belege(p, anders)
            self.assertFalse('redstone_neural' in ja or 'kein_neural' in mehr)
        # Von sich aus an, und Setups Probe sagte vor dem Start nein: Dann bekam die Bruecke den Schalter nicht, und nach jeder Sitzung noch einmal davon zu reden, nuetzt niemandem
        p.write_text('davor\n'+erstes % '')
        ja, mehr = nachher.belege(p, amd)
        self.assertEqual((ja['frame_generation'], 'redstone_neural' in ja, 'kein_neural' in mehr), (True, False, False))

    def test_drei_und_vier_bilder_je_echtem(self):
        """Ob AMD Redstone mehr als eines je echtem machte, sagt die Bruecke beim ersten Mal, und wenn es fuer die ganze Sitzung bei einem bleibt, sagt sie, warum. Die Worte stehen so in ihrem Quelltext"""
        p, wurzel, amd = self.w/'x.log', Path(protokoll.__file__).parents[3], dict(o.STANDARD, frame_generation='redstone', redstone_neural='off', frame_multiplier='4')
        self.assertIn('"winmac_metal: up to %d'+nachher.MEHRERE.decode()+'\\n", fg_pictures()', (wurzel/'tools/metal/bridge/fg-row.h').read_text(encoding='utf-8'))
        nein = 'winmac_metal: WINMAC_FG_PICTURES=%s: one made picture ahead of each real one all the same: %s\n'
        self.assertIn('"'+(nein % ('%d', '%s')).replace('\n', '\\n')+'", fg_pictures(), why', (wurzel/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8'))
        erstes, mehrere = 'GPUCLOCK g 2 1 1 1 1 1\n'+nachher.REDSTONE.decode()+'picture made\n', 'winmac_metal: up to 4'+nachher.MEHRERE.decode()+'\n'
        grund, apple = 'the ones at other times than the middle cannot be made here', 'only AMD Redstone makes more'
        self.assertIn('if (mfx_fg_enabled == 1) why = "%s";' % apple, (wurzel/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8'))
        # Das letzte: Jemand waehlt mit F10 MetalFX, oder es springt fuer Redstone ein. Was davor lief, war trotzdem mehr als eines
        for log, soll, warum in ((erstes+mehrere, True, ''), (erstes, False, ''), (erstes+nein % (4, grund), False, grund), (erstes+mehrere+nein % (4, apple), True, '')):
            p.write_text('davor\n'+log)
            ja, mehr = nachher.belege(p, amd)
            self.assertEqual((ja['frame_generation'], ja['frame_multiplier'], mehr['nur_eines']), (True, soll, warum), log)
            gesagt = []
            with mock.patch.object(lauf.wache, 'sagen', lambda text, art=None: gesagt.append(text)):
                lauf.abschluss(self.w, amd, dict(wache=dict(bilder=1), belege=ja, protokoll=mehr))
            self.assertEqual([x for x in gesagt if 'not more. The log says' in x], ['AMD Redstone made one picture for each real one, not more. The log says: '+warum]*bool(warum))
            self.assertEqual(any('does not show' in x and 'Frame multiplier' in x for x in gesagt), not soll)
            for anders in (dict(amd, frame_multiplier='2'), dict(amd, frame_generation='on'), {n: w for n, w in amd.items() if n != 'frame_multiplier'}):       # das letzte ist ein Log von frueher
                ja, mehr = nachher.belege(p, anders)
                self.assertFalse('frame_multiplier' in ja or 'nur_eines' in mehr)

    def test_metalfx_statt_redstone(self):
        """Kann AMDs Verfahren die Groesse nicht, macht MetalFX die Zwischenbilder. Dann sagt der Starter nicht, es gebe keine, sondern wer sie macht und warum"""
        p, amd = self.w/'x.log', dict(o.STANDARD, frame_generation='redstone')
        kopf = re.search(r'fg_turn\(1, "( in place of AMD Redstone: )", why\)', (Path(protokoll.__file__).parents[3]/'tools/metal/bridge/fg-instead.h').read_text(encoding='utf-8'))
        grund = "AMD Redstone's files on this Mac make no pictures of 2880x1800 out of 1440x900, only of 1920x1080"
        p.write_text('winmac_metal: frame generation by MetalFX%s%s\nGPUCLOCK p 1 1 1 1 1 1\n' % (kopf[1], grund))
        self.assertEqual(nachher.belege(p, amd)[1]['statt_redstone'], '')                # es kam auch von dort keines
        with p.open('a') as h:
            h.write('GPUCLOCK g 2 1 1 1 1 1\n')
        ja, mehr = nachher.belege(p, amd)
        self.assertEqual((ja['frame_generation'], mehr['keine_zwischenbilder'], mehr['statt_redstone']), (False, '', grund))
        self.assertEqual(nachher.belege(p, dict(amd, frame_generation='on'))[1]['statt_redstone'], '')
        gesagt = []
        with mock.patch.object(lauf.wache, 'sagen', lambda text, art=None: gesagt.append(text)):
            lauf.abschluss(self.w, amd, dict(wache=dict(bilder=1), belege=ja, protokoll=mehr))
        self.assertIn('AMD Redstone could not make the pictures in between, so MetalFX made them. The log says: '+grund, gesagt)

    def test_das_bildformat_ging_nicht(self):
        """Nahm das Spiel das gewaehlte Format nicht, laeuft es in 16:9 weiter, in den Groessen derselben Stufe. Nach der Sitzung sagt der Starter das in einem Satz, mit dem Grund. Die Groessen
        gelten dann als bestaetigt, und im Log stehen die, die es wirklich waren"""
        quelle = ''.join((Path(protokoll.__file__).parents[3]/n).read_text(encoding='utf-8') for n in ('crates/winmac-loader/src/shape.rs', 'crates/winmac-loader/src/resolution.rs', 'apps/winmac/src/hooks.rs', 'apps/winmac/src/run.rs'))
        self.assertIn('println!("{}: {why} ({})", left_out(output, render), shape::SWITCH);', quelle)
        self.assertIn('format!("picture shape  left out, the picture is 16:9{}{}", size(", ", output), size(" from ", render))', quelle)
        self.assertRegex(quelle, r'"\{\} on: \{w\}x\{h\} from [^;]*picture\.shape\.said,')
        fassung, notizen, setup, sonst = ('HybridMac does not know this version of the game well enough to change the shape of its picture.', 'It needs the title notes, and they are not there. Run Setup and allow the download.',
                                          'The parts of HybridMac are not from the same version. Run Setup once.', 'HybridMac could not change it.')
        p = self.w/'x.log'
        for wahl, statt, innen, grund, quelltext, warum in (
                (dict(aspect='16x10'), '1920x1080', '1280x720', 'this version of the title is not known', None, fassung),
                (dict(aspect='16x10', output='4k', inner='960x544'), '2560x1440', '960x544', "the title's code is not the one that is known", None, fassung),
                (dict(aspect='21x9', output='4k', inner='1920x1080'), '3840x2160', '1920x1080', "the title's data has 2 lists of its display modes, not one", "the title's data has {} lists of its display modes, not one", fassung),
                (dict(aspect='21x9', output='1440p', inner='2560x1440'), '2560x1440', '1920x1080', "the title's settings do not hold the plane of its interface where they should", None, fassung),
                (dict(aspect='21x9'), '1920x1080', '1280x720', 'no [series_x_temporal] in a title profile', None, notizen),
                (dict(aspect='16x10'), '1920x1080', '1280x720', 'its output is one of 1920x1200, not 1920x1201', 'its output is one of {sizes}, not {}', setup),
                (dict(aspect='16x10'), '1920x1080', '1280x720', 'the pool check is too near', None, sonst)):
            self.assertIn(quelltext or grund, quelle)
            wahl = dict(o.STANDARD, hdr='off', **wahl)
            for schalter in ('WINMAC_PICTURE_ASPECT', 'WINMAC_TRIAL_SHAPE'):
                p.write_text("picture shape  left out, the picture is 16:9, %s from %s: %s (%s)\nresolution     on: the title's output is %s (WINMAC_OUTPUT, built in)\nfirst FSR 4 frame encoded at %s -> %s\n" % (
                    statt, innen, grund, schalter, statt, innen, statt))
                ja, mehr = nachher.belege(p, wahl)
                self.assertEqual((ja['aspect'], ja['output'], ja['inner'], mehr['zu_klein'], mehr['format_weg'], '%dx%d' % mehr['skaliert']), (False, True, True, False, grund, statt), wahl)
                self.assertEqual(mehr['ausgabe'], o.AUSGABE[wahl['output']])
            gesagt = []
            with mock.patch.object(lauf.wache, 'sagen', lambda text, art=None: gesagt.append(text)):
                lauf.abschluss(self.w, wahl, dict(wache=dict(bilder=1), belege=dict(aspect=False, output=True), protokoll=mehr))
            self.assertEqual([x for x in gesagt if 'hang protection' not in x], ["The game's log confirms the settings (Output).",
                             'The picture stayed 16:9 instead of %s. %s The log says: %s' % (o.FORMATE[wahl['aspect']].name, warum, grund)])
        # Ging es, ist es bestaetigt. Und bei 16:9 fragt niemand danach
        p.write_text("resolution     on: the title's output is 1920x1200 (WINMAC_OUTPUT, built in)\npicture shape 16x10 on: 1920x1200 from 1280x800, 2 of the title's 9 display modes are that size now\nfirst FSR 4 frame encoded at 1280x800 -> 1920x1200\n")
        ja, mehr = nachher.belege(p, dict(o.STANDARD, aspect='16x10'))
        self.assertEqual((ja['aspect'], ja['output'], ja['inner'], 'format_weg' in mehr), (True, True, True, False))
        # Die Bruecke sagt, wie sie es zeigt. Bis zur Welt und bei jedem Laden sind es Balken: Das zaehlt nicht, auch wenn es die letzte Zeile ist
        bruecke, davor = (HIER.parents[2]/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8'), p.read_text()
        zeile = re.search(r'"(winmac_metal: picture shape: picture [^"]*)%s\\n"', bruecke)[1].replace('%lu', '1920')
        welt, falsch, *laden = (zeile % x for x in ((8, 5), (16, 9), (16, 9), (16, 9)))
        laden = [x+w for x, w in zip(laden, re.search(r'world \? "" : come \? "([^"]*)" : "([^"]*)"\)', bruecke).groups())]
        for zeilen, soll in ((laden[1:], True), ((laden[1], welt), True), ((laden[1], welt, laden[0]), True), ((laden[1], falsch), False), ((laden[1], welt, falsch, laden[0]), False), ((falsch, welt), True)):
            p.write_text(davor+'\n'.join(zeilen)+'\n')
            self.assertEqual(nachher.belege(p, wahl)[0]['aspect'], soll, zeilen)
        self.assertEqual([nachher.belege(p, dict(o.STANDARD, aspect=k))[0].get('aspect') for k in ('21x9', '16x9')], [False, None])

    def test_das_bildformat_im_log(self):
        """Im Log und im Bericht steht das Format, in dem jemand spielte. Nahm das Spiel es nicht, stehen dort die Groessen von 16:9 und der Grund"""
        for n, (weg, soll, kurz) in enumerate((({}, '16:10, 1280 x 800, shown at 1920 x 1200, upscaler FSR 4', '16:10, 1280x800 -> 1920x1200, FSR 4, '),
                                               (dict(format_weg='this version of the title is not known', ausgabe=[1920, 1080], skaliert=[1920, 1080]), '1280 x 720, shown at 1920 x 1080, upscaler FSR 4', '1280x720 -> 1920x1080, FSR 4, '))):
            run = self.lauf(name='20261224-12000%d-000001_Hybrid_1' % n)
            for datei, name, neu in (('Start.json', 'angaben', dict(innen=[1280, 800], ausgabe=[1920, 1200], skaliert=[1920, 1200])), ('Start.json', 'wahl', dict(o.STANDARD, aspect='16x10')),
                                     ('Ende.json', 'protokoll', dict(schutz=True, innen=[1280, 720] if weg else [1280, 800], skalierer='FSR 4', **weg))):
                inhalt = json.loads((run/datei).read_text())
                (run/datei).write_text(json.dumps(dict(inhalt, **{name: neu})))
            with zipfile.ZipFile(protokoll.packen(run, self.orte)['path']) as z:
                s, text = json.loads(z.read('summary.json')), z.read('summary.txt').decode()
            self.assertEqual((s['shape_left_out'], s['settings']['aspect'], s['output']), (weg.get('format_weg', ''), '16x10', [1920, 1080] if weg else [1920, 1200]))
            self.assertIn(' '+soll+'\n', text)
            self.assertEqual('  Stayed 16:9          this version of the title is not known\n' in text, bool(weg))
            self.assertRegex(text, r'  Aspect ratio +16:10\n')
            self.assertTrue(protokoll.bericht.bildschirm(s).startswith(kurz), protokoll.bericht.bildschirm(s))

    def test_was_es_nicht_mehr_gibt(self):
        """Ein Log von vor dem 27.12.2026 nennt einen Schalter der Zwischenbilder, den es nicht mehr gibt. Es geht weiter auf und nennt ihn, auch nach einer neuen Notiz"""
        a = protokoll.packen(self.lauf(frame_generation='on', frame_generation_cleanup='off'), self.orte)
        for z in (a, protokoll.notiz_dazu(Path(a['path']), self.orte, 'neu'), protokoll.angaben(Path(a['path']))):
            zeilen = dict(re.findall(r'(?m)^  (F\S.*?) {2,}(\S.*)$', z['summary']))
            self.assertEqual([zeilen.get(n) for n in ('Frame generation', 'FG motion clean-up')], ['Apple MetalFX', 'Off'])
            self.assertIn('Profile    Standard\n', z['summary'])

    def test_belege_fuer_den_controller(self):
        """Der direkte Weg nimmt inzwischen jeden Controller und heisst darum im Protokoll nicht mehr "the native DualSense". Aeltere Protokolle gelten weiter"""
        p, direkt = self.w/'x.log', ', XInput is never called (WINMAC_CONTROLLER=dualsense)'
        for zeile, soll in (('the native way alone'+direkt, (True, False, False)), ('the native DualSense alone'+direkt, (True, False, False)),
                            ('XInput alone, the native DualSense way does not start (WINMAC_CONTROLLER=xbox)', (False, True, True)),
                            ('the native way takes every controller macOS has, a DualSense first (WINMAC_NATIVE_PADS=any)', (False, False, False))):
            p.write_text('2026-12-26T10:00:00.000Z  INFO winmac_hle::modules::gameinput_controller: controller: %s\n' % zeile)
            self.assertEqual(tuple(nachher.belege(p, dict(o.STANDARD, controller=c))[0]['controller'] for c in ('dualsense', 'xbox', 'keyboard')), soll, zeile)

    def test_notiz_bleibt_sauber(self):
        a = protokoll.packen(self.lauf(bilder=400), self.orte)
        self.assertIn('did not run long enough', a['summary'])
        b = protokoll.notiz_dazu(Path(a['path']), self.orte, 'Schreib an karla'+'@beispiel.org\nzweite Zeile')
        self.assertIn('What happened: Schreib an <EMAIL>', b['summary'])
        self.assertEqual({f['name'] for f in a['files']}, {f['name'] for f in b['files']})

    def test_ton_und_bild_bleiben_auch_aus_der_mitte(self):
        """Von einer langen Sitzung bleiben nur Anfang und Ende. Die Zeilen, ob Ton und Bild nach einer Pause zusammenblieben, sind wenige und bleiben alle"""
        zeile = '2026-12-28T10:00:00.000000Z  INFO winmac_hle::modules::sound_picture: sound and picture: the pause ends after %d.0 s, the voices came back 0.05 s after the picture\n'
        lang, kurz, fuell = self.w/'lang.log', self.w/'kurz.log', ['2026-12-28T10:00:00.000000Z  INFO winmac_gpu::metal: number %d\n' % i for i in range(600)]
        lang.write_text(''.join([*fuell[:200], zeile % 17, *fuell[200:300], zeile % 18, *fuell[300:], zeile % 19]))
        protokoll.protokoll_lesen(lang, kurz, str, (3000, 3000))
        text = kurz.read_text()
        self.assertIn(' MB left out here ...]\n'+zeile % 17+zeile % 18+'2026-', text)
        self.assertEqual((text.count('sound and picture'), text.endswith(zeile % 19), 'number 0\n' in text, 'number 250\n' in text, 'number 599\n' in text), (3, True, True, False, True))
        self.assertLess(len(text), 7000)

    def test_ein_haenger_bleibt_auch_aus_der_mitte(self):
        """Dasselbe gilt fuer alles ueber verlorene Auftraege, fuer Unsinn als Gruppenzahl, fuer Bildschirm und Fenster, fuer Wechsel im Menue und mit F7, fuer die Tonausgabe und dafuer, wem der Speicher gehoert, wann
        jemand am Steuer sass und was aus einem Foto wurde, bis zu einer Grenze: Haengt es hundertmal, soll das Log nicht nur davon handeln"""
        zeilen = ['[winmac-hang] order of submission 7 (main queue, kind 4) ended with error 1, inner 3, hang: it began\n', '[winmac-garbage] picture 9: GARBAGE: 9 x 9 x 9 groups\n', '[winmac-m4-slow-cb] serial=7 status=ERR(1)\n', '  [slow-cb-pass 1] compute, 12 calls\n',
                  '[winmac-screen] 2026-12-28T10:00:00Z window on no screen, 0x0 points\n', 'settings       menu: upscaler default -> temporal, at once; written to C:\\x.ini\n', 'first person   on\n',
                  '[winmac-slow] over after 65 s and 271 pictures: picture 1861 took the GPU 30 ms\n', self.AUF % 2+'\n', self.ton('10:00:00.000', 1, 5, 500, ende=True)+'\n',
                  'winmac_metal: memory posts, minute 7: footprint 9000 MiB: graphics 5000, title 2500\n',
                  '2026-12-28T10:00:00.000000Z  INFO winmac_gpu::metal::targets: metal targets: 7 (19 MiB) outside the alias pool frame=9000\n',
                  *('2026-12-28T10:00:00.000000Z  INFO winmac_hle::modules::gameinput: seat: %s\n' % x for x in ('Wheel(Some(3))', 'Foot')),
                  'winmac_metal: photo: saved, 3840x2160, 12.3 MB, in 612 ms\n',
                  '2026-12-28T10:00:00.000000Z  INFO winmac_gpu::metal: photo: what the title hears photo=Ok("HybridMac 2026-12-28 at 11.00.00.png") hr=0x00000000\n',
                  '2026-12-28T10:00:00.000000Z  WARN winmac_hle::modules::xgameruntime: runtime method not implemented area="capture" slot=0x30\n']
        fuell = ['2026-12-28T10:00:00.000000Z  INFO winmac_gpu::metal: number %d\n' % i for i in range(600)]
        lang, kurz = self.w/'lang.log', self.w/'kurz.log'
        lang.write_text(''.join(fuell[:200]+zeilen+[self.ton('10:00:00.000', 2, 5, 500)+'\n']+fuell[200:]))
        protokoll.protokoll_lesen(lang, kurz, str, (3000, 3000))
        self.assertIn(' MB left out here ...]\n'+''.join(zeilen)+'2026-', kurz.read_text())
        for grenze, z in (('AUSSETZER_HOECHSTENS', zeilen[0]), ('AUSSETZER_HOECHSTENS', zeilen[1]), ('BLEIBT_HOECHSTENS', zeilen[4])):
            with mock.patch.object(protokoll, grenze, 1000):
                lang.write_text(''.join(fuell[:200]+[z]*500+fuell[200:]))
                protokoll.protokoll_lesen(lang, kurz, str, (3000, 3000))
            self.assertEqual(kurz.read_text().count(z), 1000//len(z)+1)

    def test_was_mit_der_ferne_ist(self):
        """Ob das Spiel fuer den Dunst der Ferne das ganze Bild findet, sagt unser Programm einmal je Bildgroesse (air_whole.rs), und welche Weichzeichner fehlen, am Anfang (screen_effects.rs).
        Was es mit den dunklen Ecken macht, sagt es, solange es sie aendert (vignette.rs).
        Der Starter laesst Hinweise nur von den Teilen durch, die in LOG stehen. Wechselt die Groesse mitten in einer langen Sitzung, bleibt die Zeile trotzdem im Paket"""
        durch = tuple(x[:-len('=info')]+'::' for x in umgebung.LOG.split(',') if x.endswith('=info'))
        for name in ('air_whole.rs', 'screen_effects.rs', 'vignette.rs'):
            quelle = (HIER.parents[2]/'crates/winmac-gpu/src'/name).read_text(encoding='utf-8')
            self.assertEqual(re.findall(r'tracing::info!\(\s*(.{12})', quelle), ['target: LOG,']*quelle.count('tracing::info!('), name)
            self.assertTrue(re.search(r'const LOG: &str = "(.*?)";', quelle)[1].startswith(durch), name)
        satz = re.search(r'"(haze takes [^{]*)', (HIER.parents[2]/'crates/winmac-gpu/src/air_whole.rs').read_text(encoding='utf-8'))[1]
        zeile = '2026-12-29T10:00:00.000000Z  INFO winmac_gpu::metal::air_whole: %s960x544, not from 480x272\n' % satz
        fuell = ['2026-12-29T10:00:00.000000Z  INFO winmac_gpu::metal: number %d\n' % i for i in range(600)]
        lang, kurz = self.w/'lang.log', self.w/'kurz.log'
        lang.write_text(''.join([*fuell[:300], zeile, *fuell[300:]]))
        protokoll.protokoll_lesen(lang, kurz, str, (3000, 3000))
        self.assertIn(' MB left out here ...]\n'+zeile+'2026-', kurz.read_text())

    def test_bildschirme_und_fenster(self):
        """Issue 29: Das Vollbild fuellte den zweiten Bildschirm nicht, und niemand konnte sagen, welcher das war und wie gross das Fenster. Es zaehlt, was am laengsten galt"""
        eins = '1 built-in with the menu bar, 1512x982 points at 2x, 24 to 120 Hz, HDR up to 16.0 times white, 32 points of it beside the camera'
        zwei = eins+'; 2 external, 3840x2160 points at 1x, 60 Hz, no HDR'
        wo = 'on screen 2, 3840x2080 points at 0,25, 100 % of its width and 96 % of its height, with a title bar; its picture has 3840x2052 pixels; in front'
        run = self.lauf(bilder=1000)
        with (run/'Spiel.log').open('a') as h:
            h.write('2026-12-24T10:00:01Z  INFO x: start\n[winmac-screen] 2026-12-24T10:00:02Z 1 screen: %s\n[winmac-screen] 2026-12-24T10:00:02Z window on screen 1, covers it\n'
                    '[winmac-screen] 2026-12-24T10:00:30Z 2 screens: %s\n[winmac-screen] 2026-12-24T10:00:31Z window %s\n'
                    '[winmac-screen] 2026-12-24T10:20:00Z window on screen 1, covers it\n2026-12-24T10:20:09Z  INFO x: end\n' % (eins, zwei, wo))
        p = Path(protokoll.packen(run, self.orte)['path'])
        s, summe, _ = protokoll.lesen(p)
        self.assertEqual(s['screens'], dict(screens=zwei, window=wo, changes=3))
        self.assertIn('  Screens              %s\n  Window               %s (3 changes)\n' % (zwei, wo), summe)
        self.assertIn('\nScreens    %s\nWindow     %s (3 changes)\n' % (zwei, wo), bericht.teilen(p, self.orte)['text'])
        # nichts davon bei einem Log von frueher, und das Fenster allein sagt nichts
        self.assertEqual((schirme.saetze({}), schirme.saetze(None), schirme.Schirme().ergebnis()), ([], [], {}))
        x = schirme.Schirme()
        x.zeile(b'[winmac-screen] 2026-12-24T10:00:02Z 1 screen: 1 built-in (no more of these lines)\n')
        self.assertEqual((x.ergebnis(), schirme.saetze(x.ergebnis())), (dict(screens='1 built-in', window='', changes=0), [('Screens', '1 built-in')]))
        # Die Bruecke schreibt genau diese Zeilen (tools/macos/tests/screens.sh prueft ihre Worte)
        kopf = (HIER.parents[1]/'metal/bridge/screens.h').read_text(encoding='utf-8')
        for stueck in ('"[winmac-screen] %s %s%s\\n"', '"%d screen%s"', '"window on screen %d, ', '" (no more of these lines)"', '"%Y-%m-%dT%H:%M:%SZ"'):
            self.assertIn(stueck, kopf)

    def test_bleibt_klein_und_nur_zehn(self):
        self.assertEqual(protokoll.ZIP_MAX, 25*2**20)
        self.addCleanup(setattr, protokoll, 'ZIP_MAX', protokoll.ZIP_MAX)
        protokoll.ZIP_MAX = 100_000                                             # hier kleiner, damit die Pruefung kurz bleibt
        a = protokoll.packen(self.lauf(bilder=100, muell=6000), self.orte)      # 6 MB Text, gepackt rund 130 KB
        self.assertLess(a['bytes'], protokoll.ZIP_MAX)
        with zipfile.ZipFile(a['path']) as z:
            self.assertIn(b'MB left out here', z.read('game.log'))
        ergebnis = Path(a['path']).with_name('hybridmac-log-20261224-090000-hybrid-high.zip')       # von einem fertigen Benchmark. Es zaehlt nicht mit
        shutil.copyfile(a['path'], ergebnis)
        self.zip_aendern(ergebnis, lambda s, teile: s.update(benchmark_run=dict(finished=True)))
        for i in range(11):
            protokoll.packen(self.lauf(bilder=5, name='20261225-1000%02d-000001_Hybrid_1' % i), self.orte)
        self.assertEqual((len(protokoll.alle(self.orte)), protokoll.alle(self.orte)[-1]), (11, ergebnis))
        self.assertNotIn(a['name'], [p.name for p in protokoll.alle(self.orte)])
        spaet = protokoll.packen(self.lauf(bilder=5, name='20261201-100000-000001_Hybrid_1'), self.orte)        # wer das Log einer alten Sitzung haben will, bekommt es
        self.assertTrue(Path(spaet['path']).exists())
        # Bis zum 26.12.2026 hiessen sie winmac-log-... Solche bleiben sichtbar, nach der Zeit geordnet und nicht nach dem Namen
        neu = protokoll.alle(self.orte)[0]
        self.assertRegex(neu.name, r'^hybridmac-log-\d{8}-\d{6}-hybrid-\w+\.zip$')
        alt = neu.with_name('winmac-log-20261225-100009-hybrid-saved.zip')
        alt.write_bytes(neu.read_bytes())
        self.assertEqual([p.name.split('-log-')[1][:15] for p in protokoll.alle(self.orte)], sorted((p.name.split('-log-')[1][:15] for p in neu.parent.glob('*.zip')), reverse=True))
        self.assertIn(alt, protokoll.alle(self.orte))
        alt.unlink()
        self.assertGreater(protokoll.loeschen(self.orte), 0)
        self.assertEqual((protokoll.alle(self.orte), protokoll.unsere_laeufe(self.orte)), ([], []))

    VERRAETER = b'Tagebuch', b'eimer', b'strand', b'0000BEEF', b'0000BEEF'.lower(), b'AB12-CD34'

    def mit_spiel(self, **mehr):
        """Ein Laufordner, in dem alles steht, was aus dem Spiel und von anderen Programmen kommen kann"""
        run = self.lauf(**mehr)
        with (run/'Spiel.log').open('a') as h:
            h.write('title          0000BEEF, storage C:\\users\\crossover\\AppData\\Local\\winmac\\data\\0000BEEF/storage (2 MB)\n'
                    '2026-12-24T10:00:02Z  WARN \x1b[2mfiles\x1b[0m: file not found path="G:\\\\'+'strand\\\\'*30+'eimer 7.xyz" left=1\n')
        start = json.loads((run/'Start.json').read_text())
        (run/'Start.json').write_text(json.dumps(dict(start, fremdlast=dict(summe_kerne=1.5, programme={'Mein Tagebuch': 1.4}))))
        (run/'gpuEvent-Tagebuch-2026-12-24-1.ips').write_text(json.dumps(dict(process_name='Tagebuch', incident_id='AB12-CD34')))
        return run

    def test_nichts_aus_dem_spiel_im_paket(self):
        """Gilt fuer jedes neue Log, denn ein Klick bringt es in eine oeffentliche Meldung. Der Auswerter liest es wie vorher"""
        p = protokoll.packen(self.mit_spiel(), self.orte)['path']
        with zipfile.ZipFile(p) as z:
            alles, s, namen = b''.join(z.read(n)+n.encode() for n in z.namelist()), json.loads(z.read('summary.json')), z.namelist()
        self.assertFalse([v for v in self.VERRAETER if v in alles])
        self.assertIn('crash/gpuEvent-other-2026-12-24-1.ips', namen)
        self.assertEqual(s['other_programs'], dict(summe_kerne=1.5))
        # Erst gesaeubert, dann gekuerzt: Von einem langen Pfad bliebe sonst ein Stueck uebrig, das keiner mehr erkennt
        self.assertIn(dict(count=1, text='WARN files: file not found path="G:#.xyz" left=#'), s['messages'])
        self.assertIn('Other programs were busy at the start: 1.5 cores.', self.auswerten(p))

    def test_log_einer_frueheren_fassung(self):
        """Darin stehen noch Dateien des Spiels und Namen anderer Programme. Wer es teilt oder etwas dazuschreibt, bekommt sie heraus. Geloescht wird es darum trotzdem
        nicht nach 72 Stunden"""
        p, run = Path(protokoll.packen(self.lauf(), self.orte)['path']), self.mit_spiel(name='20261224-110000-000001_Hybrid_1')

        def frueher(s, teile):
            s.pop('deleted_after_h')
            s['other_programs'] = dict(summe_kerne=1.5, programme={'Mein Tagebuch': 1.4})
            s['messages'].append(dict(count=1, text='WARN files: file not found path="G:\\\\strand\\\\eimer'))
            teile['game.log'] += (run/'Spiel.log').read_bytes().split(b'\n', 10**4)[-1][-3000:]
            teile['crash/gpuEvent-Tagebuch-2026-12-24-1.ips'] = (run/'gpuEvent-Tagebuch-2026-12-24-1.ips').read_bytes()
        for tun in (lambda: protokoll.notiz_dazu(p, self.orte, 'Neu.'), lambda: bericht.teilen(p, self.orte)):
            self.zip_aendern(p, frueher)
            tun()
            with zipfile.ZipFile(p) as z:
                alles, s = b''.join(z.read(n)+n.encode() for n in z.namelist()), json.loads(z.read('summary.json'))
            self.assertEqual(([v for v in self.VERRAETER if v in alles], s['note'], 'deleted_after_h' in s, s['other_programs']), ([], 'Neu.', False, dict(summe_kerne=1.5)))
            self.assertIn(b'crash/gpuEvent-other-', alles)
            self.zip_aendern(p, lambda s, teile: (teile.pop('crash/gpuEvent-other-2026-12-24-1.ips'), s.update(deleted_after_h=72)))

    def test_nach_72_stunden_weg(self):
        """Ein Log geht 72 Stunden nach seiner letzten Aenderung, wenn es selbst sagt, dass es so entstand. Alle anderen bleiben, und das Ergebnis eines fertigen
        Benchmarks auch. Ebenso Laufordner, mit denen der Starter fertig ist. Nichts sonst, und nichts, waehrend ein Spiel laeuft"""
        stunde, um = 3600, time.time()
        fremdes = mock.patch.object(lauf, 'laeuft_schon', lambda namen: False)      # ein probe.exe einer anderen Pruefung geht diese nichts an
        fremdes.start()
        self.addCleanup(fremdes.stop)
        self.assertEqual(protokoll.STUNDEN, 72)

        def alt(p, stunden):
            os.utime(p, (um-stunden*stunde,)*2, follow_symlinks=False)
            return Path(p)

        def log(nr, stunden, **mehr):
            """Ein Log mit diesen Feldern, wie es eine andere Fassung geschrieben haette. None = das Feld fehlt"""
            ziel = self.orte.ordner/'Session Logs'/('hybridmac-log-20261225-1000%02d-hybrid-medium.zip' % nr)
            with zipfile.ZipFile(ziel, 'w') as z:
                z.writestr('summary.json', json.dumps({n: w for n, w in dict(dict(format=1, deleted_after_h=72), **mehr).items() if w is not None}))
                z.writestr('summary.txt', 'x')
            return alt(ziel, stunden)
        echt = Path(protokoll.packen(self.lauf(bilder=400), self.orte)['path'])
        with zipfile.ZipFile(echt) as z:
            self.assertEqual(json.loads(z.read('summary.json'))['deleted_after_h'], 72)
        self.assertEqual(protokoll.verfallen(self.orte), ([], []))
        jung, frueher, ergebnis, ab = log(1, 71.9), log(2, 999, deleted_after_h=None), log(3, 999, deleted_after_h=None, benchmark_run=dict(finished=True)), log(4, 72.1)
        kaputt = echt.with_name('hybridmac-log-20261225-100005-hybrid-medium.zip')
        kaputt.write_bytes(b'PK kein ZIP')
        fremd, link, ziel = echt.with_name('mein-log-von-damals.zip'), echt.with_name('hybridmac-log-20261225-100006-hybrid-medium.zip'), self.w/'woanders.zip'
        fremd.write_bytes(ab.read_bytes())
        ziel.write_bytes(ab.read_bytes())
        link.symlink_to(ziel)
        fertig, offen, bench, neu = (self.lauf(bilder=5, name='2026122%d-100000-000001_Hybrid_1' % i) for i in range(5, 9))
        for r in (fertig, bench, neu):
            (r/'fertig').touch()
        ende = json.loads((bench/'Ende.json').read_text())
        (bench/'Ende.json').write_text(json.dumps(dict(ende, benchmark=dict(fertig=True))))
        for p in (kaputt, fremd, link, ziel, fertig/'fertig', bench/'fertig', offen/'Ende.json', echt):
            alt(p, 100)
        bleibt = {jung, frueher, ergebnis, kaputt, fremd, link, ziel, offen, bench, neu}
        self.assertEqual((set(protokoll.verfallen(self.orte)[0]), protokoll.verfallen(self.orte)[1]), ({ab, echt}, [fertig]))
        with lauf.allein(self.orte):            # ein Spiel laeuft: nichts geschieht, und niemand hoert davon
            lauf.aufraeumen(self.orte)
        self.assertTrue(all(p.exists() for p in {*bleibt, ab, echt, fertig}))
        with mock.patch.object(Path, 'unlink', side_effect=PermissionError(1, 'Operation not permitted')):
            lauf.aufraeumen(self.orte)          # ein Fehler dabei stoert niemanden
        self.assertTrue(ab.exists())
        # Wer noch etwas dazuschreibt, hat das Log weitere 72 Stunden
        protokoll.notiz_dazu(echt, self.orte, 'It got slow.')
        lauf.aufraeumen(self.orte)
        self.assertEqual(({p for p in {*bleibt, echt} if not p.exists()}, ab.exists(), fertig.exists()), (set(), False, False))
        # Zeigt der Ordner selbst woandershin, gehoert nichts darin uns
        logs = echt.parent
        logs.rename(self.w/'verschoben')
        logs.symlink_to(self.w/'verschoben')
        alt(self.w/'verschoben'/echt.name, 100)
        self.assertEqual(protokoll.verfallen(self.orte)[0], [])

    def test_dateien_zu_haengern(self):
        """Mit `hanglog on` schreibt die Bruecke zu jedem Auftrag, in dem die Karte stand, eine Datei. Ins Paket kommen zuerst die der verlorenen, der fruehste vorn, jede bis zu einer Laenge und alle
        bis zu einer anderen. Was das Spiel seinen Programmen mitgab, kommt nie mit, auch nicht dort, wo eine Datei gekuerzt wurde oder abbrach. Ein Link wird nie gelesen. In einem fertigen Benchmark
        sind sie auch dabei: Es stehen keine Namen darin"""
        ruf = lambda i, dazu='feed'*12: 'call %d | 335 | 2 | 1 | abababababababab (ours) | dispatch told 5001 1 1 cut 77 78 79 at 0x100102ce4010 | 4 4 1 | 0 (0) | good 2: 1 1 1 | %s\n' % (i, dazu)
        kopf = lambda n, wie: '==== submission %d, part 3, main queue: %s ==== 2026-12-28T05:53:20.294Z\n== settings\nWINMAC_GAME_DIR=<path>\nWINMAC_X=%s\n' % (n, wie, KOEDER[0])
        verloren = 'LOST, error 1, inner 3, hang'
        dateien = {'hang-5.txt': kopf(5, 'not over for 175 ms, the driver says 87 % busy')+ruf(1), 'hang-12.txt': kopf(12, 'not over for 175 ms')+''.join(map(ruf, range(1, 40)))+kopf(12, verloren),
                   'hang-9.txt': kopf(9, verloren)+ruf(1)+ruf(2, '')+ruf(3)[:-10], 'hang-3-other.txt': kopf(3, verloren), 'hang-20.txt': kopf(20, verloren)+ruf(1, 'feed')*30, 'hang-9.pages': 'feed'}
        for bench in ({}, dict(benchmark=dict(profile='x', differs=[]))):
            run = self.lauf(bilder=6100 if bench else 400, menge=6 if bench else 1)
            (run/'Start.json').write_text(json.dumps(dict(json.loads((run/'Start.json').read_text()), **bench)))
            (run/umgebung.HANG).mkdir()
            for name, text in dateien.items():
                (run/umgebung.HANG/name).write_text(text)
            (self.w/'geheim').write_text(kopf(1, verloren))
            (run/umgebung.HANG/'hang-1.txt').symlink_to(self.w/'geheim')
            with mock.patch.multiple(protokoll, HANG_JE=4000, HANG_ALLE=8000):
                p = protokoll.packen(run, self.orte)['path']
            with zipfile.ZipFile(p) as z:
                da = [(n, z.read(n).decode()) for n in z.namelist() if n.startswith('hangs/')]
                s, text = json.loads(z.read('summary.json')), z.read('summary.txt').decode()
                self.assertEqual((bool(s['benchmark_run'].get('finished')), 'game.log' in z.namelist()), (bool(bench), not bench))
            self.assertEqual([n for n, _ in da], ['hangs/hang-3-other.txt', 'hangs/hang-9.txt', 'hangs/hang-12.txt', 'hangs/hang-5.txt'])
            self.assertEqual((s['hang_files'], [z for z in text.split('\n') if z.startswith('Hang files')]),
                             (dict(files=4, left_out=1), ['Hang files 4 in hangs/, one for each order the graphics chip stood in or lost, 1 more did not fit']))
            for name, text in da:
                self.assertNotIn('feed', text, name)
                self.assertNotIn('kkoeder', text, name)
            neun, zwoelf = da[1][1], da[2][1]
            self.assertEqual(re.findall(r'(?m)^call (\d) .* 1 1 1 \| (.*)$', neun), [('1', '24 bytes'), ('2', ''), ('3', '19 bytes')])
            self.assertTrue(4000 < len(zwoelf) < 4100 and zwoelf.startswith('==== submission 12, part 3') and '\n==== submission 12, part 3, main queue: LOST' in zwoelf, len(zwoelf))
            self.assertRegex(zwoelf, r'\n\(\d+ characters left out\)\n')
            shutil.rmtree(run)
        ohne = protokoll.packen(self.lauf(bilder=400, name='20261224-110000-000001_Hybrid_1'), self.orte)['path']
        with zipfile.ZipFile(ohne) as z:
            self.assertFalse([n for n in z.namelist() if 'hang' in n] or 'hang_files' in json.loads(z.read('summary.json')) or b'Hang files' in z.read('summary.txt'))

    def test_ordner_der_ersten_fassung(self):
        """Nach einem Absturz und einem Update liegt noch ein Laufordner der Fassung davor da. Der Knopf und der naechste Start packen auch ihn.
        Was es damals nicht gab, gilt als Vorgabe."""
        soll = {n: x for n, x in dict(o.STANDARD, log='on', log_level='high', hdr='off').items() if o.gibt_es(n, 1010)}      # zwei hat ein M5 nicht, und HDR war aus
        for packen in (lambda run: protokoll.packen(run, self.orte), lambda run: lauf.nachholen(self.orte)):
            run = self.lauf(bilder=400, code=5)
            start = json.loads((run/'Start.json').read_text())
            (run/'Start.json').write_text(json.dumps(dict(start, wahl={n: start['wahl'][n] for n in ERSTE}, command=['wine'])))
            packen(run)
            (log,) = protokoll.alle(self.orte)
            with zipfile.ZipFile(log) as z:
                s = json.loads(z.read('summary.json'))
            self.assertEqual((s['profile'], s['settings']), ('Standard', soll))
            log.unlink()
            shutil.rmtree(run, ignore_errors=True)

    def test_fremde_ordner_bleiben(self):
        fremd = self.w/'Laeufe.noindex/20261224-100000-000001_Testmission_1'
        fremd.mkdir(parents=True)
        (fremd/'Start.json').write_text('{}')
        self.assertEqual(protokoll.unsere_laeufe(self.orte), [])
        protokoll.loeschen(self.orte)
        self.assertTrue(fremd.is_dir())

    def test_der_mac_ging_mitten_im_spiel_aus(self):
        """Von einer Aufzeichnung kam dann vielleicht nur der Anfang der letzten Zeile auf die Platte. Das haelt das Protokoll nicht auf"""
        run, tafeln = self.lauf(bilder=400), ('ram.tsv', 'takt.tsv', 'faeden.tsv', 'karte.tsv')
        (run/'karte.tsv').write_text('monotonic_ns\twho\tpct\n'+''.join('%d\ta web browser\t9.0\n' % (10**12+i*5*10**9) for i in range(4)))
        ganz = {n: ((run/n).read_text(), protokoll.tafel(run/n)) for n in tafeln}
        for riss in ('1000', '\0'*99, '1000\0\0\n', '1000000000000\tx', '1000000000000\t'):
            for n, (text, zeilen) in ganz.items():
                (run/n).write_text(text+riss)
                self.assertGreater(len(zeilen), 3)
                self.assertEqual(protokoll.tafel(run/n), zeilen)
        s = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]
        self.assertEqual((s['chip_shared']['samples'], s['chip_shared']['others'][0]['who']), (4, 'a web browser'))


class Teilen(MitLauf):
    """Ein Klick nach dem Spiel: eine Meldung bei uns, fertig ausgefuellt. Verschickt wird dabei nichts"""

    def test_titel(self):
        """Er sagt, was war, und auf welchem Mac"""
        s = dict(mac=dict(chip='Apple M4 Max', memory_GB=36), guard=dict(dropouts_survived=0), hang='', ended='normal', exit_code=0, performance=dict(average_fps=29.84), benchmark_run={})
        for mehr, soll in ((dict(), 'Log: 29.8 FPS'), (dict(performance={}), 'Log of a short session'), (dict(hang='kein Bild', ended='hang', exit_code=97), 'Graphics chip hung'),
                           (dict(ended='error', exit_code=97), 'Game closed by itself (code 97)'), (dict(guard=dict(dropouts_survived=3)), '3 dropouts'),
                           (dict(guard=dict(dropouts_survived=1), ended='stopped by you', exit_code=58), '1 dropout'), (dict(ended='stopped by you', exit_code=58), 'Log: 29.8 FPS'),
                           (dict(ended='error', exit_code=5, guard=dict(dropouts_survived=2)), 'Game closed by itself (code 5), 2 dropouts'),
                           (dict(ended='quit from outside', exit_code=-15), 'Log: 29.8 FPS'), (dict(ended='quit from outside', exit_code=-15, guard=dict(dropouts_survived=2)), '2 dropouts'),
                           (dict(ended='still running or lost', exit_code=None), 'Session was cut off'), (dict(benchmark_run=dict(finished=False)), 'Benchmark not finished')):
            self.assertEqual(bericht.kurz_gesagt(dict(s, **mehr)), soll+' on M4 Max, 36 GB')

    def test_von_aussen_beendet(self):
        """Signal 15 schickt die Aktivitaetsanzeige bei "Quit". Das Spiel ist dann nicht von selbst zugegangen, und niemand hoert von einem Fehler (Issue 92). Mit 9 raeumt macOS auch
        auf, wenn der Speicher ausgeht: Das bleibt einer"""
        for i, (code, soll) in enumerate(((-15, 'quit from outside'), (-2, 'quit from outside'), (-9, 'error'), (5, 'error'), (0, 'normal'))):
            with self.subTest(code=code):
                lauf = self.lauf(bilder=300, stufe='medium', code=code, name='20261224-10000%d-000001_Hybrid_1' % i)
                a = protokoll.packen(lauf, self.orte)
                self.assertRegex(a['summary'], r'(?m)^Ended +'+re.escape(soll))
                gesagt = []
                with mock.patch.object(protokoll.wache, 'sagen', lambda text, art='', **mehr: gesagt.append((text.strip(), art, mehr.get('code')))):
                    protokoll.wache.schlusswort(lauf, dict(game_exit=code, wache={}))
                self.assertEqual((len(gesagt), gesagt[0][1], gesagt[0][2]), (1, 'end', 0 if soll != 'error' else code))
                self.assertEqual('quit from outside' in gesagt[0][0], soll == 'quit from outside')
                self.assertEqual('did not end normally' in gesagt[0][0], soll == 'error')

    def test_groessen_des_bildformats(self):
        """Bei 16:10 heissen sie anders als bei 16:9, in der Meldung und in der Datei"""
        a = protokoll.packen(self.lauf(bilder=300, stufe='medium', aspect='16x10', output='1440p'), self.orte)
        self.assertIn('Settings   Aspect ratio 16:10, Output 1600p\n', bericht.teilen(Path(a['path']), self.orte)['text'])
        self.assertRegex(a['summary'], r'\n  Aspect ratio +16:10\n  Output +1600p\n  Rendered at +1280 × 800\n')

    def test_eine_meldung_zu_jedem_log(self):
        p = Path(protokoll.packen(self.lauf(bilder=9000, stufe='medium', traffic=1.5), self.orte)['path'])
        vorher = p.read_bytes()
        r = bericht.teilen(p, self.orte)
        self.assertEqual((p.read_bytes(), r['log']['name']), (vorher, p.name))      # nichts Neues, also bleibt die Datei, wie sie ist
        url = urllib.parse.urlsplit(r['issue'])
        felder = dict(urllib.parse.parse_qsl(url.query))
        self.assertEqual((url._replace(query='').geturl(), felder), (bericht.MELDUNG, dict(title=r['title'], body=r['text'])))
        self.assertEqual(r['title'], 'Log: 19.9 FPS on M5 Pro, 24 GB')
        self.assertTrue(felder['body'].startswith('**What happened?**\n<!-- '), felder['body'])
        self.assertIn('**Please drag this file into this box before you send it:** `%s`\n' % p.name, felder['body'])
        self.assertIn('Without the file I can hardly help', felder['body'])
        for satz in ('Mac        Apple M5 Pro', 'Ended      normal', 'Settings   Traffic 150 %\n', 'Speed      19.9 FPS on average, the slowest 1 % at 12.5', 'Stutters   ', 'Memory     ', 'Heat       ',
                     'Most frequent warnings and errors'):
            self.assertIn(satz, felder['body'])
        self.assertNotIn('Session log', felder['body'])     # dass es an war, sieht man
        r = bericht.teilen(p, self.orte, ' Es ging aus, karla'+'@beispiel.org \n')
        self.assertTrue(r['text'].startswith('**What happened?**\nEs ging aus, \\<EMAIL>\n\n**Please'), r['text'])
        self.assertNotIn('<!--', r['text'])
        self.assertIn('What happened: Es ging aus, <EMAIL>', r['log']['summary'])       # und es steht auch in der Datei
        self.assertEqual(bericht.teilen(p, self.orte)['issue'], r['issue'])
        # Was er schreibt, versteckt und oeffnet nichts: Die Bitte um die Datei und der eine Block mit den Zahlen bleiben, wie sie sind
        text = bericht.teilen(p, self.orte, 'Bild weg <!-- so\n```\n  ~~~~ und `x`')['text']
        self.assertTrue(text.startswith('**What happened?**\nBild weg \\<!-- so\n\\```\n  \\~~~~ und `x`\n\n**Please'), text)
        self.assertEqual([x for x in text.splitlines() if re.match(r'\s*(```|~~~)|<', x)], ['```text', '```'])

    def test_wer_heisst_wie_ein_feld(self):
        """Bei jemandem, der Max heisst, brach "Share log..." bis 2026-12-30-5 ab (KeyError: 'thermal_max'). Ein Log, das damals entstand, geht jetzt auch"""
        def damals(s, teile):
            alt = json.loads(privat.Sauber(self.orte)(json.dumps(s)))
            s.clear()
            s.update(alt)
        run = self.lauf(bilder=9000)
        for name in ('Max', 'Ender', 'Apple'):
            with mock.patch.object(privat, 'dieser_mac', lambda: {'<USER>': [name], '<MAC NAME>': [name+'s MacBook Pro']}):
                a = protokoll.packen(run, self.orte, 'Hello from %s.' % name)
                p = Path(a['path'])
                for frueher in (False, True):
                    if frueher:
                        self.zip_aendern(p, damals)
                        self.assertNotEqual([n for n in ('thermal_max', 'hang', 'rendered', 'mac') if n in json.loads(zipfile.ZipFile(p).read('summary.json'))], ['thermal_max', 'hang', 'rendered', 'mac']
                                            if name != 'Apple' else [])
                    r, b = bericht.teilen(p, self.orte), bericht.machen(p, self.orte, 'world')
                    self.assertIn('What happened?**\nHello from \\<USER>.\n', r['text'], name)
                    for text, satz in ((r['text'], '\nHeat       level 0 at most'), (b['text'], ' thermal level 0 of macOS'), (a['summary'], '\nMac        Apple M5 Pro, ')):
                        self.assertIn(satz, text, (name, frueher))
                    self.assertNotIn(name.lower(), a['note'].lower())
                    self.assertIn('FPS', self.auswerten(p))
                    bericht.teilen(p, self.orte, 'Again, %s' % name)
                    self.assertEqual(protokoll.lesen(p)[0]['note'], 'Again, <USER>')
                    protokoll.notiz_dazu(p, self.orte, 'Hello from %s.' % name)

    BRUECKE = (
        '[winmac-hang] order of submission 161340 (main queue, kind 4) ended with error 1, inner 3, hang: it began on the GPU 4.28 ms after it was handed over and ended 122.59 ms later; reported 2.47 ms after that',
        '[winmac-hang]   the order before it on this queue (submission 161340) ended 0.00 ms before it began',
        '[winmac-m4-slow-cb] serial=161340 status=ERR(1) prof=none final=1 split=1 gpu_ms=122.59 words=19619 done_serial=161339 inflight=4 pres(val=0,done=0,waited=0) encs(render=4,comp=5) ops(disp=103)'
        ' pipes(cs=81,cs_ovf=0,rs=4,rs_ovf=0) last_cs=0x1(dxil=00000000000000aa) last_rs=0x2(dxil=00000000000000bb) submission=161340 queue=main ind_splits=0',
        '[winmac-hang] order of submission 161340 (main queue) in words: 4 drawing passes with 16 calls, 5 computing passes with 223 calls (120 told by memory how much to do); of 2 drawing programs 0 use locks; '
        'of 81 computing programs 0 use locks, 3 trace rays (12 calls)',
        '[winmac-hang] order of submission 161340 (main queue): memory told 120 of its programs how many groups to run. As it stands there now, that is 5130 groups together',
        '[winmac-hang] order of submission 161341 (main queue, kind 4) ended with error 1, inner 5, innocent victim: it began on the GPU 126.87 ms after it was handed over and ended 0.44 ms later; reported 0.44 ms after that',
        '[winmac-hang] order of submission 161342 (main queue, kind i) ended with error 1, inner 4, submissions ignored: it began on the GPU 1.32 ms after it was handed over and ended 0.00 ms later; reported 0.57 ms after that',
        '[winmac-hang] order of submission 161343 (second queue, kind b) ended with error 1: the GPU gave no times for it; it was handed over 3.00 ms ago',
        '2026-12-24T10:19:59Z  INFO x: weiter',
        '[winmac-hang] order of submission 161460 (main queue, kind 4) ended with error 1, inner 3, hang: it began on the GPU 5.41 ms after it was handed over and ended 133.02 ms later; reported 0.33 ms after that',
        '[winmac-hang] order of submission 161460 (main queue): every pass had ended: all 9 have the mark at their end; the longest was pass 5 (compute, 30 programs, the first 00000000000000cc, the last of the first 64 00000000000000dd) with 130.26 ms',
        '[winmac-hang] order of submission 161460 (main queue): the longest step from one mark to the next is 130.26 ms, with 0 marks missing in it')

    def test_ein_teil_der_nie_lief_sagt_nichts_ueber_den_der_hing(self):
        """Eine Abgabe kann aus mehreren Teilen mit derselben Nummer bestehen. Haengt der vordere, laesst macOS den hinteren nicht mehr rechnen, und die Bruecke schreibt fuer ihn nur die Kopfzeile"""
        v = verloren.Verloren()
        for z in (*self.BRUECKE[:5], self.BRUECKE[6].replace('161342', '161340'),
                  '[winmac-m4-slow-cb] serial=161340 status=ERR(1) err_dump=#0(header-only,cap=16) prof=none final=1 split=1 gpu_ms=0.00 words=40 done_serial=161339 inflight=3 encs(render=1,comp=0)'
                  ' pipes(cs=0,cs_ovf=0,rs=1,rs_ovf=0) last_cs=0x0(dxil=0000000000000000) last_rs=0x2(dxil=00000000000000bb) submission=161340 queue=main ind_splits=0'):
            v.zeile(z.encode())
        self.assertEqual([(a['submission'], a['reason'], a['words'][:59]) for a in v.auftraege], [(161340, 'hang', '4 drawing passes with 16 calls, 5 computing passes with 223')])

    def test_wie_weit_die_karte_kam(self):
        """Schon beim ersten Aussetzer, noch ohne Zeitmarken: zwischen welchen zwei Stellen mit Strahlen die Karte stand (ray-last.h). Ohne die Kennungen der Programme"""
        satz = 'of the 9 checkpoints ahead of its rays the GPU had reached 4, the last in pass 17 of 34, ahead of program 00000000000000cc. The next is in pass 19 of 34, ahead of program pipe:0x1a2b'
        bruecke = (HIER.parents[1]/'metal/bridge/ray-last.h').read_text(encoding='utf-8')
        for teil in ('of the %u checkpoint%s ahead of its rays the GPU had reached"', '"pass %u of %u"', '", ahead of program"', '"%s %u, the last in %s. The next is in %s%s\\n"'):
            self.assertIn(teil, bruecke)
        v = verloren.Verloren()
        for z in (self.BRUECKE[0], '[winmac-hang] order of submission 161340 (main queue): '+satz, *self.BRUECKE[2:4]):
            v.zeile(z.encode())
        self.assertEqual(verloren.zeilen(v.ergebnis())[2:], [' '*11+'of the 9 checkpoints ahead of its rays the GPU had reached 4, the last in pass 17 of 34. The next is in pass 19 of 34',
                                                             ' '*11+'time marks: none yet, they come on with the first loss'])

    def test_was_an_der_adresse_eines_seitenfehlers_lag(self):
        """Das sagt macOS erst ein, zwei Sekunden spaeter (fault-address.h). Dann steht es bei dem Auftrag, auch wenn er nicht unter den ersten ist, und bei keinem anderen mit seiner Nummer"""
        self.assertIn('"[winmac-hang] order of submission %llu: its page fault was at the address 0x%llx, says macOS. That is %s\\n"', (HIER.parents[1]/'metal/bridge/fault-address.h').read_text(encoding='utf-8'))
        satz = 'page fault was at the address 0x1000, says macOS. That is in a buffer of 4096 bytes, 0 behind its begin, that was let go when submission 161300 came next'
        zweiter = satz.replace('0x1000', '0x1010').replace(' 0 behind', ' 16 behind')
        fehler = lambda nr, inner, warum, schlange='main': self.BRUECKE[0].replace('161340', str(nr)).replace('inner 3, hang', 'inner %d, %s' % (inner, warum)).replace('(main', '('+schlange)
        v = verloren.Verloren()
        for z in (*(fehler(n, 3, 'hang') for n in range(1, 9)), fehler(9, 11, 'page fault'), fehler(9, 5, 'innocent victim', 'second'), '[winmac-hang] order of submission 9: its '+satz,
                  '[winmac-hang] order of submission 8: its '+satz, '[winmac-hang] order of submission 7777: its '+satz, '[winmac-hang] order of submission 9: its '+zweiter):
            v.zeile(z.encode())
        self.assertEqual([(a['submission'], a.get('addresses')) for a in v.ergebnis()], [(1, None), (2, None), (9, [satz, zweiter])])
        self.assertEqual(verloren.zeilen(v.ergebnis())[-2:], [' '*11+satz, ' '*11+zweiter])

    def test_in_wie_vielen_verlorenen_strahlen_waren(self):
        """Gezaehlt wird jeder verlorene Auftrag, auch nach den ersten, die einzeln dastehen. Einer, der nur langsam war, und einer, der nie lief, zaehlen nicht. Und so steht es in der Zusammenfassung"""
        kopf, satz = self.BRUECKE[2], self.BRUECKE[3]
        ohne = satz.replace('3 trace rays (12 calls)', '0 trace rays')
        nie = kopf.replace('status=ERR(1) ', 'status=ERR(1) err_dump=#0(header-only,cap=16) ')
        self.assertNotIn(ohne, (satz, ''))
        z = [kopf, satz, kopf.replace('status=ERR(1)', 'status=SLOW'), satz, nie, kopf, ohne, kopf, satz.replace('3 trace', '1 trace').replace('trace rays (12', 'traces rays (12')]
        v = verloren.Verloren()
        for x in z:
            v.zeile(x.encode())
        self.assertEqual(v.strahlen, dict(lost_with_rays=2, lost_without_rays=1))
        run = self.lauf(bilder=300)
        with (run/'Spiel.log').open('a') as h:
            h.write('\n'.join(z)+'\n')
        s = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]
        self.assertEqual((s['guard']['lost_with_rays'], s['guard']['lost_without_rays']), (2, 1))

    def test_die_meldung_sagt_selbst_was_hing(self):
        """Eine kam ohne ihre Datei an (Issue 52). Dann soll wenigstens dastehen, welcher Auftrag es war, warum er endete, was er tat und wo die Karte stand"""
        run = self.lauf(bilder=1000)
        with (run/'Spiel.log').open('a') as h:
            h.write('\n'.join(self.BRUECKE)+'\n')
        ende = json.loads((run/'Ende.json').read_text())
        ende['wache']['haenger'] = ('emergency stop: WINMAC-NOTBREMSE: Seit 25.8 s liegt ein Fehler der Grafikkarte vor (Code 1, inner 3, hang, Abgabe 161340). Das Spiel wird beendet (Code 97).')
        (run/'Ende.json').write_text(json.dumps(dict(ende, game_exit=97)))
        p = Path(protokoll.packen(run, self.orte)['path'])
        r, (_, summe, _) = bericht.teilen(p, self.orte), protokoll.lesen(p)
        soll = ['Hang       emergency stop: the graphics chip did not go on after an error (code 1, inner 3, hang, submission 161340), 25.8 s after it. The game was ended (code 97).',
                'Lost 1     in minute 1: submission 161340 (main queue), hang, 123 ms on the graphics chip',
                '           4 drawing passes with 16 calls, 5 computing passes with 223 calls (120 told by memory how much to do); of 2 drawing programs 0 use locks; of 81 computing programs 0 use locks, '
                '3 trace rays (12 calls)',
                '           time marks: none yet, they come on with the first loss',
                'Lost 2     in minute 1: submission 161343 (second queue), error 1',         # der davor ging nur mit unter
                'Lost 3     in minute 20: submission 161460 (main queue), hang, 133 ms on the graphics chip',
                '           time marks: every pass had ended: all 9 have the mark at their end; the longest was pass 5 (compute, 30 programs) with 130.26 ms']
        for text in (r['text'], summe):
            for n, zeile in enumerate(soll):
                self.assertIn('\n%s\n' % zeile, text, n)
            self.assertNotRegex(text, r'\b[0-9a-f]{16}\b|WINMAC-NOTBREMSE|submission 16134[12]')
        self.assertEqual([z for z in r['text'].split('\n') if z.startswith(('Lost', ' '*11))], soll[1:])
        v = verloren.Verloren()
        for z in self.BRUECKE:
            v.zeile(z.encode())
        self.assertEqual([(a['submission'], a['reason'], a['ms']) for a in v.auftraege], [(161340, 'hang', 122.59), (161341, 'innocent victim', .44), (161343, 'error 1', None), (161460, 'hang', 133.02)])
        self.assertLessEqual(len(urllib.parse.quote(r['issue'], safe='')), bericht.LINK_MAX)

    def test_schon_der_erste_haenger_sagt_wo(self):
        """Mit WINMAC_M4_FEW_MARKS (few-marks.h): Er steht als erster da und nennt den Durchgang, und danach kommt der naechste, der es auch tut"""
        satz = 'of its few time marks 2 of 5 were written: the GPU had not ended pass 5 of 9 (compute, with rays)'
        v, wenige = verloren.Verloren(), '[winmac-hang] order of submission %d (main queue): %s'
        for z in (*self.BRUECKE[:4], wenige % (161340, satz), '[winmac-hang]   behind how many passes each mark is, and its ms from the begin of the order (R: behind a pass with rays): 4 1.500, 5R -', *self.BRUECKE[5:]):
            v.zeile(z.encode())
        self.assertEqual([a['submission'] for a in v.ergebnis()], [161340, 161343, 161460])
        self.assertEqual(verloren.zeilen(v.ergebnis())[2], ' '*11+'time marks: '+satz)
        bruecke = ''.join((HIER.parents[1]/p).read_text(encoding='utf-8') for p in ('macos/metal-bridge.sh', 'metal/bridge/few-marks.h'))
        self.assertEqual([m for m in verloren.MARKEN if m.decode() not in bruecke], [])

    def test_wie_es_davor_ging(self):
        """Seit welchem Update es haengt und wie oft, stand nirgends. Es zaehlt, was noch daliegt, aber kein fertiger Benchmark, nichts Kaputtes und nichts von danach"""
        def eines(tag, minuten, **anders):
            run = self.lauf(bilder=3000, stufe='low', name='%s-000001_Hybrid_1' % tag)
            p = Path(protokoll.packen(run, self.orte)['path'])
            s, text, _ = protokoll.lesen(p)
            von = dt.datetime(2026, 12, 20, tzinfo=dt.timezone.utc)
            s.update(started_utc=von.isoformat(), ended_utc=(von+dt.timedelta(minutes=minuten)).isoformat(), **anders)
            with zipfile.ZipFile(p, 'w') as z:
                z.writestr('summary.json', json.dumps(s))
                z.writestr('summary.txt', text)
            return p
        neu, alt = ({'name': 'Hybrid', 'commit': 'abc', 'built': '', 'update': x} for x in ('2026-12-28-4', '2026-12-28-2'))
        eines('20261220-100000', 3, version=alt, ended='hang')
        eines('20261220-110000', 5, version=alt, ended='hang')
        eines('20261221-100000', 90, version=neu, ended='stopped by you', guard=dict(dropouts_survived=3))
        eines('20261221-110000', 30, version=neu, ended='error')
        eines('20261221-120000', 10, version=neu, ended='still running or lost', guard=None)
        eines('20261221-130000', 7, version=neu, ended='benchmark finished', benchmark_run=dict(finished=True))
        eines('20261226-100000', 60, version=neu, ended='hang')         # spaeter als die, um die es geht
        eines('20261221-140000', 9, version=neu, ended='hang').write_bytes(b'halb')
        s = self.packen_und_lesen('20261224-100000')
        self.assertEqual(s['earlier'], [dict(version='Hybrid 2026-12-28-4', sessions=3, seconds=7800, hangs=0, errors=1, unknown=1, dropouts=3),
                                        dict(version='Hybrid 2026-12-28-2', sessions=2, seconds=480, hangs=2, errors=0, unknown=0, dropouts=0)])
        satz = ('Earlier    Hybrid 2026-12-28-4: 3 sessions, 130 min, 1 ended by an error, 1 without an end in the log, 3 dropouts of the graphics chip survived; '
                'Hybrid 2026-12-28-2: 2 sessions, 8 min, 2 ended by a hang')
        for text in (bericht.eckdaten(s), protokoll.als_text(s).split('\n')):
            self.assertEqual([z for z in text if z.startswith('Earlier')], [satz])
        eins = dict(version='Hybrid', sessions=1, seconds=20, hangs=0, errors=0, unknown=0, dropouts=0)
        self.assertEqual(bericht.bisher_text([eins]), 'Hybrid: 1 session, 0 min, no trouble')
        self.assertEqual(bericht.bisher_text([eins]*4).count('Hybrid'), 3)
        for leer in ([], None):
            self.assertEqual(bericht.bisher_text(leer), '')
            self.assertFalse([z for z in bericht.eckdaten(dict(s, earlier=leer)) if z.startswith('Earlier')])

    def test_wie_viele_shader_fehlten(self):
        """Ein Spieler hatte 2.737, und seine Meldung sprach nur von Rucklern"""
        zeile = '2026-12-24T10:%02d:%02d.000000Z  INFO winmac_gpu::pipeline: shader translated stage="pixel" hash='+'ab'*8+' user_data=5 samplers=0 cached=%s ms=166 user_ms=680 kernel_ms=170\n'
        def texte(menge, name, stufe='medium'):
            run = self.lauf(bilder=3000, stufe=stufe, name=name)
            with (run/'Spiel.log').open('a') as h:
                h.write(zeile % (0, 30, 'false')+''.join(zeile % (7, i % 60, 'false') for i in range(menge-1))+zeile % (9, 0, 'true')*300)
            s, text, _ = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))
            return s['shaders'], [z for z in text.split('\n') if z.startswith('Shaders')], [z for z in bericht.eckdaten(s) if z.startswith('Shaders')]
        satz = '2,737 were not ready and translated while the game ran, most of them in minute 8 (2,736)'
        self.assertEqual(texte(2737, '20261224-100000-000001_Hybrid_1'), (dict(translated=2737, minute=8, most=2736), ['Shaders: '+satz], ['Shaders    '+satz]))
        self.assertEqual(texte(55, '20261224-110000-000001_Hybrid_1', 'low')[1:], (['Shaders: 55 were not ready and translated while the game ran, most of them in minute 8 (54)'], []))
        for keine in ({}, None, dict(translated=0)):
            self.assertEqual(bericht.shader_text(keine), '')

    def packen_und_lesen(self, tag):
        return protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=3000, stufe='low', name='%s-000001_Hybrid_1' % tag), self.orte)['path']))[0]

    LANGSAM = '\n'.join([
        '[winmac-slow] the last 7 pictures took the GPU 240 ms each, 30 ms was the middle of those before. The longest order of picture 300 took 204 ms, the title\'s own work. Picture 302 gets a mark at '
        'every pass, to say where the time goes (1 of 3 times at most, WINMAC_M4_SLOW_PASSES)',
        '[winmac-slow] order of submission 8905 (second queue): 25.0 ms, 24.0 of them in its 2 passes. The longest:', '[winmac-slow]   23.00 ms: pass 1 of 2 (ray tracing structures; 12 ray tracing structures)',
        '[winmac-slow] order of submission 8907 (main queue): 216.8 ms, 214.5 of them in its 24 passes. The longest:',
        '[winmac-slow]   190.50 ms: pass 21 of 24 (compute, 214 programs, the first %s, the last of the first 64 pipe:0x40; 271 dispatches (40 told 41000 groups together by memory); with locks (1))' % ('ab'*8),
        '[winmac-slow]   9.00 ms: pass 22 of 24 (render 1512x982, program %s; 940 draws)' % ('cd'*8),
        '[winmac-slow]   the programs of the longest, the first 64: '+' '.join(['ab'*8]*64),
        '[winmac-slow] order of submission 8908 (main queue): 14.0 ms, 13.5 of them in its 3 passes. The longest:', '[winmac-slow]   12.00 ms: pass 1 of 3 (copies; 3 copies)',
        '[winmac-slow] picture 302, the one with a mark at every pass, took the GPU 240 ms',
        '[winmac-slow] order of submission 8911 (main queue): 300.5 ms, 260.0 of them in its 106 parts, with every computing program by itself. The longest:',
        '[winmac-slow]   200.00 ms: 50 places, the first 1 (compute, program %s; 100 dispatches; with rays)' % ('ef'*8)])

    def test_auf_einmal_langsam(self):
        """Issue 56: Von einer Sekunde auf die andere vier Bilder in der Sekunde, ohne einen Fehler. Zusammenfassung und Meldung nennen, seit wann und woran es lag, auch bei Low"""
        for n, stufe in enumerate(('low', 'medium')):
            run = self.lauf(bilder=3000, stufe=stufe, name='20261224-100000-00000%d_Hybrid_1' % (n+1))
            p = run/'Spiel.log'
            p.write_text(p.read_text()+'\n'.join(['2026-12-24T10:27:00.000000Z  INFO x: weiter', "settings       menu: ray_reconstruction off -> on, at once; written to C:\\x.ini", '2026-12-24T10:27:04.000000Z  INFO x: weiter',
                                                 self.LANGSAM, '[winmac-slow] over after 65 s and 271 pictures: picture 573 took the GPU 30 ms', '2026-12-24T10:31:00.000000Z  INFO x: weiter',
                                                 self.LANGSAM.split('\n')[0].replace('240', '501').replace("the title's own work", 'the upscaling by MetalFX')])+'\n')
            r = bericht.teilen(Path(protokoll.packen(run, self.orte)['path']), self.orte)
            minute = int(re.search(r'Slow       in minute (\d+) ', r['text'])[1])
            soll = ['in minute %d the pictures suddenly took the graphics chip 240 ms instead of 30 ms, 4 s after ray reconstruction off -> on in the menu, for 65 s' % minute,
                    'longest pass: 190 of 217 ms in pass 21 of 24 (compute, 214 programs; 271 dispatches (40 told 41000 groups together by memory); with locks (1))',
                    'longest program: 200 of 300 ms in 50 places (compute; 100 dispatches; with rays)',
                    'in minute %d the pictures suddenly took the graphics chip 501 ms instead of 30 ms, and it was not over when the log ended' % (minute+4),
                    'the longest order took 204 ms: the upscaling by MetalFX']
            self.assertIn('\n'.join(('Slow       ' if n in (0, 3) else ' '*11)+z for n, z in enumerate(soll))+'\n', r['text'])
            self.assertIn('\n'.join(('  Suddenly slow: ' if n in (0, 3) else ' '*4)+z for n, z in enumerate(soll))+'\n', r['log']['summary'])
            self.assertNotRegex(r['text'], r'\b[0-9a-f]{16}\b')
            s_mal = protokoll.lesen(Path(r['log']['path']))[0]['suddenly_slow']
        self.assertEqual((langsam.zeilen(None), langsam.zeilen([]), *(len(langsam.zeilen([dict(x, s=s) for x in s_mal], 3)) for s in (2, 3, None))), ([], [], 0, 5, 5))      # in der Meldung nicht, was gleich vorbei war
        x = langsam.Langsam()       # Reste einer Zeile, deren Anfang fehlt, und eine Fahrt ohne Uhrzeit
        for z in self.LANGSAM.encode().split(b'\n')[1:]+[b'[winmac-slow] over after 3 s and 9 pictures: picture 9 took the GPU 30 ms']:
            x.zeile(z)
        self.assertEqual(x.mal, [])
        x.zeile(self.LANGSAM.encode().split(b'\n')[0])
        self.assertEqual(langsam.zeilen(x.mal)[0], 'the pictures suddenly took the graphics chip 240 ms instead of 30 ms, and it was not over when the log ended')
        x.zeile(b'[winmac-slow] that began right after an error of the GPU. The player reads over the picture that the game has to be started again (WINMAC_SLOW_NOTE)')
        self.assertEqual(langsam.zeilen(x.mal)[0], 'the pictures suddenly took the graphics chip 240 ms instead of 30 ms right after an error, and macOS keeps the chip slow then: start the game again, '
                         'and it was not over when the log ended')

    def test_wessen_speicher_immer_mehr_wird(self):
        """Manche Sitzung brauchte mit jeder Minute mehr, und kein Protokoll sagte, wer. Zusammenfassung und Meldung nennen, was seit der vierten Minute am meisten zunahm"""
        def zeilen(minuten, je, posten=True):
            for m in minuten:
                eigen, ziele = 1000+je*m, 600+5*m
                yield from ('2026-12-24T10:%02d:30.000000Z  INFO x: weiter' % m, 'winmac_metal: memory at periodic: device 7.5 GiB allocated of 11.8 GiB working set; residency set 7.4 GiB in 900 allocations',
                            'winmac_metal: by kind: wraps 5.24 GiB, buffers 0.50 GiB, textures 0.10 GiB, tex heaps 9 (1.00 GiB, 0.90 used), rt heaps 3 (%.4f GiB, 0.18 used), buf heaps 4 (1.50 GiB, 1.12 used), '
                            'as heaps 2 (0.50 GiB, 0.40 used)' % (ziele/1024),
                            'winmac_metal: task: footprint %d MiB (most 16000), of it graphics %d (pressed 0); resident 2635, internal 1331, external 1304, pressed 0; device 7680 MiB' % (8000+eigen+ziele, 4000+ziele))
                if posten:
                    yield ('winmac_metal: memory posts, minute %d: footprint %d MiB: graphics %d, title 2500, low 100, our heap %d, native heap 700, translator 300, stacks 40, high 60, other 90 (name 33: 60), rest %d; '
                           'of these pressed 9999; 41000 regions in 310 ms' % (m, 8000+eigen+ziele, 4000+ziele, eigen, 210-m))

        def fahrt(n, *worte):
            run = self.lauf(bilder=3000, stufe='low', name='20261224-100000-00001%d_Hybrid_1' % n)
            p = run/'Spiel.log'
            p.write_text('\n'.join(['2026-12-24T10:00:00.000000Z  INFO x: los', *zeilen(*worte)])+'\n'+p.read_text())
            r = bericht.teilen(Path(protokoll.packen(run, self.orte)['path']), self.orte)
            return protokoll.lesen(Path(r['log']['path']))[0]['memory'], r
        k, r = fahrt(0, range(50), 20)
        satz = 'grew from 9.5 to 10.5 GB in 45 minutes (24 MB a minute), the most by HybridMac\'s own data: +860 MB, pictures the game draws into: +215 MB\n'
        self.assertRegex(r['text'], r'\nMemory  .*\n           it '+re.escape(satz))
        self.assertIn('Memory of the game '+satz, r['log']['summary'])
        self.assertEqual((k['device_GB'], [(t['what'], t['to_MB']-t['from_MB']) for t in k['growth']['parts']][:2], k['growth']['parts'][-1]['what']), (7.5, [('our heap', 860), ('targets', 215)], 'rest'))
        k, r = fahrt(1, range(50), 20, False)       # ohne die Zeile je Minute: nur, dass es nicht die Karte ist
        self.assertIn('the most by all but the graphics: +860 MB, pictures', r['text'])
        self.assertEqual(fahrt(2, range(12), 100)[0]['growth'], {})     # zu kurz
        kopf = (HIER.parents[2]/'tools/metal/bridge/memory-posts.h').read_text(encoding='utf-8')     # aendert die Bruecke ihre Zeile, faende das Log sie nicht mehr
        self.assertIn(speicher.POSTEN.decode()+'%u: footprint', kopf)
        self.assertEqual(set(re.findall(r'"([^"]+)"', re.search(r'mp_names\[MP_KINDS\] = \{(.*?)\}', kopf)[1]))-set(speicher.NAMEN), set())
        self.assertIn('"'+speicher.ZIELE.decode(), (HIER.parents[2]/'crates/winmac-gpu/src/metal/targets.rs').read_text(encoding='utf-8'))
        k, r = fahrt(3, range(50), 0)               # nur 215 MB mehr
        self.assertEqual((k['growth']['minutes'], 'it grew' in r['text'], speicher.text(None), speicher.text({})), (45, False, '', ''))

    def test_tonausgabe_und_pausen(self):
        """Spieler hoerten nach dem Pausenmenue den Ton neben dem Bild. Wann das Spiel seine Tonausgabe schloss und warum, und was nach jeder Pause fehlte, steht unter einer Ueberschrift"""
        uhr = lambda zeit, text='x: weiter': '2026-12-24T%s.000000Z  INFO %s' % (zeit, text)
        bild = lambda zeit, text: uhr(zeit, 'winmac_hle::modules::sound_picture: sound and picture: '+text)
        nach = lambda zeit, s, p, t: bild(zeit, "1.05 s: 63 frames in 63 steps, longest 17 ms, the picture's clock 1.05 s; 197 of 197 blocks, the sound's clock 1.05 s, 30 packets a block; %.1f s after it: picture %+.2f s, sound %+.2f s" % (s, p, t))
        gut = [uhr('10:20:00'), self.AUF % 1, uhr('10:20:01'), self.ton('10:20:05.110', 1, 5.01, 490, spielt=1), uhr('10:20:30'), self.ton('10:20:32.000', 1, 26.89, 2689, 32, True), self.AUF % 2,
               uhr('10:20:33'), self.ton('10:20:37.050', 2, 5.01, 500), self.ton('10:22:40.000', 2, 5, 490, 128, luecken=3, leer_ms=24.50), self.ton('10:22:45.000', 2, 5, 480, 133, luecken=1, leer_ms=11.25, zu_voll=7),
               bild('10:22:41', 'the pause ends after 17.5 s; the voices came back 2.90 s before the picture'), nach('10:22:42', 1.1, 0, 0), nach('10:22:51', 9.9, -.5, -.02), nach('10:22:52', 10.9, -2.16, -.53), nach('10:22:53', 12, -9, -9),
               self.ton('10:22:51.500', 2, 5, 500, 140, luecken=1, leer_ms=11.25), self.ton('10:23:30.000', 2, 5, 500, 178, luecken=1, leer_ms=11.25)]
        soll = ['', 'Sound output and pauses (UTC, as in game.log)', '  10:20:00  the game opened its sound output, first sound after 0.11 s', '  10:20:32  the game closed its sound output after 32 s (on its own)',
                '  10:20:32  the game opened its sound output, first sound after 0.01 s',
                '  10:22:41  a pause of 17.5 s ended; the voices came back 2.90 s before the picture; in the 11 s after it the mixer made 0.53 s of sound too little, the picture fell 1.63 s behind the sound, '
                'the output ran empty for 22 ms', '  the output ran empty 6 times, 58 ms in all, and had no room for 7 blocks']
        for n, stufe in enumerate(('low', 'medium')):
            run = self.lauf(bilder=3000, stufe=stufe, name='20261224-100000-00000%d_Hybrid_1' % (n+1))
            p = run/'Spiel.log'
            p.write_text(p.read_text()+'\n'.join(gut)+'\n')
            a = protokoll.packen(run, self.orte)
            self.assertTrue(a['summary'].endswith('\n'.join(soll)+'\n'), a['summary'][-900:])
            s = protokoll.lesen(Path(a['path']))[0]['sound']
            self.assertEqual(([x['what'] for x in s['events']], s['events'][0], s['empty']), (['opened', 'closed', 'opened', 'pause'], dict(at='10:20:00', what='opened', first_s=.11), dict(times=6, ms=58.2, no_room=7)))

        def saetze(*zeilen, kopf=True):
            x, zuletzt = tonausgabe.Tonausgabe(), b''
            for z in zeilen:
                z = z.encode()+b'\n'
                zuletzt = z if z[:2] == b'20' else zuletzt
                x.zeile(z, protokoll.uhr(zuletzt))
            return [z[2:] for z in tonausgabe.zeilen(x.ergebnis())[2:]]
        auf, zu, nie = 'the game opened its sound output', 'the game closed its sound output after ', 'the output never ran empty'
        for zeilen, soll in (
                # Das Geraet gewechselt: mitten im Strom, und das Spiel schliesst ihn deswegen. Um Mitternacht, denn der Treiber nennt keinen Tag
                ([uhr('23:59:50'), self.AUF % 1, self.ton('23:59:55.000', 1, 5, 500), self.ton('00:00:00.000', 1, 5, 500, 10, wechsel=1), self.ton('00:00:03.000', 1, 3, 300, 13, True, wechsel=2)],
                 ['23:59:50  '+auf+', first sound after 0.00 s', '00:00:00  the Mac had changed its sound device within the last 5 s', '00:00:03  '+zu+'13 s (the Mac had just changed its sound device)', nie]),
                ([uhr('10:00:00'), self.AUF % 1, self.ton('10:00:05.000', 1, 5, 500), self.ton('10:00:10.000', 1, 5, 500, 10).replace('geraet=81', 'geraet=99')],
                 ['10:00:00  '+auf+', first sound after 0.00 s', '10:00:10  the Mac had changed its sound device within the last 5 s', nie]),
                # Es nahm keinen Ton mehr: Dann schliesst das Spiel den Strom, oder es ging nach dem Neustart weiter
                ([uhr('10:00:00'), self.AUF % 1, uhr('10:00:01'), self.HALT % (1, 0), uhr('10:00:02'), self.ton('10:00:02.000', 1, 2, 0, 2, True)],
                 ['10:00:00  '+auf, '10:00:02  '+zu+'2 s (the sound device had stopped taking sound)', nie]),
                ([uhr('10:00:00'), self.AUF % 1, uhr('10:00:01'), self.HALT % (1, 0), self.HALT % (1, -66681), self.ton('10:00:05.000', 1, 5, 300), self.ton('10:00:09.000', 1, 4, 400, 9, True)],
                 ['10:00:00  '+auf+', first sound after 2.00 s', '10:00:01  the sound device took no more sound and was started again',
                  '10:00:01  the sound device took no more sound, starting it again failed (error -66681)', '10:00:09  '+zu+'9 s (on its own)', nie]),
                # Der neue Strom steht vor dem Ende des alten im Log, und die Zeile unseres Programms davor ist alt. Ohne Zahlen vom neuen gilt die Uhrzeit vom Ende des alten
                ([uhr('10:00:00'), self.AUF % 1, self.AUF % 2, self.ton('10:00:08.000', 1, 5, 500, 5, True), self.ton('10:00:13.500', 2, 5, 500)],
                 ['10:00:03  '+auf+', first sound after 0.00 s', '10:00:08  '+zu+'5 s (on its own)', '10:00:08  '+auf+', first sound after 0.00 s', nie]),
                ([uhr('10:00:00'), self.AUF % 1, self.ton('10:00:08.000', 1, 5, 500, 5, True), self.AUF % 2],
                 ['10:00:03  '+auf+', first sound after 0.00 s', '10:00:08  '+zu+'5 s (on its own)', '10:00:08  '+auf, nie]),
                # Der erste Ton kam erst in der zweiten Zeile; ein Stueck des Logs fehlt; der Anfang des Stroms fehlt
                ([uhr('10:00:00'), self.AUF % 1, self.ton('10:00:05.500', 1, 5.5, 0), self.ton('10:00:10.500', 1, 5, 300, 10)], ['10:00:00  '+auf+', first sound after 7.50 s', nie]),
                ([uhr('10:00:00'), self.AUF % 1, uhr('10:20:00'), self.ton('10:20:00.000', 1, 5, 500, 1200)], ['10:00:00  '+auf, nie]),
                ([uhr('10:00:00'), self.ton('10:00:05.000', 4, 5, 500, 900, True)], ['10:00:05  '+zu+'900 s (on its own)', nie]),
                # Ein neues Programm zaehlt die Wechsel des Geraets von vorn
                ([uhr('10:00:00'), self.AUF % 1, self.ton('10:00:05.000', 1, 5, 500, wechsel=3), uhr('10:01:00'), self.AUF % 1, self.ton('10:01:05.000', 1, 5, 500, wechsel=1)],
                 ['10:00:00  '+auf+', first sound after 0.00 s', '10:00:05  the Mac had changed its sound device within the last 5 s', '10:01:00  '+auf+', first sound after 0.00 s',
                  '10:01:05  the Mac had changed its sound device within the last 5 s', nie]),
                ([uhr('10:00:00'), 'winmac_ton strom=3 geparkt (niemand schreibt), offen 1, davon geparkt 1', uhr('10:00:09'), 'winmac_ton strom=3 wieder gebraucht: 0'],
                 ['10:00:00  the game gave its sound output nothing any more, it was stopped', '10:00:09  the game used its sound output again']),
                # Pausen: beim Laden, nur eine Stille, und was die beiden Uhren danach taten
                ([bild('10:00:00', 'a pause began 6.7 s ago, the voices (20 packets a block) stopped while the world was drawn, and still is: 1756 draws'), bild('10:00:06', 'the pause ends after 12.5 s in a loading screen'),
                  bild('10:00:30', "no voice for 2.5 s, a short pause or a cut of the title's own; the voices are back, the world was drawn all the time"), nach('10:00:33', 3, .02, .31),
                  bild('10:00:40', "no voice for 4.2 s and a page with 889 draws, a short pause or a cut of the title's own; the voices came back 0.80 s before the picture"), nach('10:00:51', 10, .05, 0)],
                 ['10:00:06  a pause of 12.5 s ended in a loading screen',
                  "10:00:30  no voice for 2.5 s, a short pause or a cut of the game's own; the voices are back, the world was drawn all the time; in the 3 s after it the mixer made 0.31 s of sound too much, "
                  'the picture fell 0.29 s behind the sound',
                  "10:00:40  no voice for 4.2 s, a short pause or a cut of the game's own; the voices came back 0.80 s before the picture; in the 10 s after it the mixer made just what was needed, picture and sound stayed together"]),
                ([bild('10:00:00', 'the pause ends after 9.0 s; the voices came back 0.00 s after the picture'), nach('10:00:10', 10.2, 0, -.3)],
                 ['10:00:00  a pause of 9.0 s ended; the voices came back 0.00 s after the picture; in the 10 s after it the mixer made 0.30 s of sound too little, the sound fell 0.30 s behind the picture'])):
            self.assertEqual(saetze(*zeilen), soll)
        viele = saetze(*[bild('10:%02d:%02d' % (i//60, i % 60), 'the pause ends after %d.0 s in a loading screen' % i) for i in range(260)])
        self.assertEqual((len(viele), viele[0], viele[1], viele[-1]), (41, '220 earlier ones are left out here', '10:03:40  a pause of 220.0 s ended in a loading screen', '10:04:19  a pause of 259.0 s ended in a loading screen'))
        self.assertEqual((tonausgabe.zeilen(None), tonausgabe.zeilen({}), tonausgabe.Tonausgabe().ergebnis(), saetze(nach('10:00:10', 10.2, 0, 0))), ([], [], {}, []))
        # Mehrere Faeden schreiben zugleich ins Log: Eine zerrissene Zeile haelt das Packen nicht auf, und was hineingeriet, steht nicht in der Zusammenfassung
        ganz = [self.AUF % 1, self.ton('10:00:05.000', 1, 5, 500), bild('10:00:06', 'the pause ends after 9.0 s; the voices came back 0.10 s after the picture'), nach('10:00:16', 10.2, 0, -.3)]
        for z in ganz:
            for i in range(len(z)):
                saetze(uhr('10:00:00'), *ganz[:3], z[:i]+'.0'+z[i:], z[:i]+' fremd '+z[i:], z[:i], z[i:], z.replace('48000', '0'))
        self.assertEqual(saetze(bild('10:00:06', 'the pause ends after 9.0 s; the voi'+uhr('10:00:06', 'x: fremd'))), ['10:00:06  a pause of 9.0 s ended'])
        # So schreiben es das Programm und der Treiber
        q = (HIER.parents[2]/'crates/winmac-hle/src/modules/sound_picture.rs').read_text(encoding='utf-8')
        for teil in ('"sound and picture: {line}"', '"the pause ends after {long:.1} s"', '"the pause ends after {:.1} s in a loading screen"', '"no voice for {long:.1} s', '{since:.1} s after it: picture {picture:+.2} s, sound {sound:+.2} s"'):
            self.assertIn(teil, q)
        q = (HIER.parents[2]/'tools/macos/patches-arm64/80-sound.patch').read_text(encoding='utf-8')
        for teil in ('"winmac_ton strom=%u angelegt: %u Hz, %u Kanaele, %u Bit, Ereignis %d, Takt %u Bilder,', '"winmac_ton strom=%u holt keinen Ton mehr, neu gestartet: %d (Geraet %u)', '"winmac_ton strom=%u geparkt (', '"winmac_ton strom=%u wieder gebraucht: '):
            self.assertIn(teil, q)

    def test_die_uhr_des_spiels(self):
        """Unter 15 echten Bildern je Sekunde laeuft das Spiel in Zeitlupe, und der Ton normal. Gezaehlt wird jede volle Minute in der Welt, gesagt erst unter 97 %. Die Zeile kommt aus dem
        Quelltext des Programms, damit es auffaellt, wenn es sie einmal anders schreibt"""
        q = (HIER.parents[2]/'crates/winmac-hle/src/modules/sound_picture.rs').read_text(encoding='utf-8')
        muster = re.search(r'"(\{wall:\.2\} s: [^"]*the picture\'s clock [^"]*)"', q)[1]
        self.assertIn('"{line}, a minute of the world"', q)
        def minute(echt, spiel, ende=', a minute of the world'):
            zahlen = iter((655, 655, 375., spiel, 11251, 11250., echt, 29.))
            return '2026-12-24T10:20:00.000000Z  INFO winmac_hle::modules::sound_picture: sound and picture: '+re.sub(
                r'\{(?:wall)?(?::\.(\d))?\}', lambda m: '%.*f' % (int(m[1] or 0), echt if 'wall' in m[0] else next(zahlen)), muster)+ende+'\n'
        self.assertIn(": 60.00 s: 655 frames in 655 steps, longest 375 ms, the picture's clock 43.56 s; 11251 of 11250 blocks, ", minute(60, 43.56))
        warum = ', because below 15 real frames per second its clock falls behind'
        for nr, (zeilen, zahlen, soll) in enumerate((
                ([minute(60, 60)]*9+[minute(60, 24)]*2, dict(real_s=660, game_s=588, pct=89.1), 'the game ran at 89 % of real time'),
                ([minute(60.01, 42.87)]*14+[minute(30, 1, '; 30.0 s after it: picture -29.00 s, sound +0.00 s'), minute(60, 1)[:-9]+'\n'], dict(real_s=840, game_s=600, pct=71.4), 'the game ran at 71 % of real time'),
                ([minute(60, 60)]*5+[minute(8*3600+60, 60.07)], dict(real_s=300, game_s=300, pct=100.0), ''),       # Der Mac schlief acht Stunden
                ([minute(60, 58)]*5, dict(real_s=300, game_s=290, pct=96.7), ''), ([minute(60, 20)], {}, ''), ([], {}, ''))):
            run = self.lauf(bilder=9000, stufe='medium', name='20261224-10000%d-000001_Hybrid_1' % nr)
            log = (run/'Spiel.log').read_text()
            (run/'Spiel.log').write_text(log+''.join(zeilen))
            p = Path(protokoll.packen(run, self.orte)['path'])
            s, text, _ = protokoll.lesen(p)
            r = bericht.machen(p, self.orte, 'world')
            self.assertEqual((s['game_clock'], bericht.spieltempo(s)), (zahlen, soll and soll+warum))
            stellen = (text, r['text'], bericht.ausdauer(s, s['benchmark']), '\n'.join(bericht.eckdaten(s)))
            self.assertEqual([re.findall('(?i)the game ran at .*? of real time', x) for x in stellen], [[soll[0].upper()+soll[1:]], [soll], [soll], [soll]] if soll else [[]]*4)
            self.assertEqual([re.findall('(?i)slow motion|real time', x) for x in stellen] if not soll else [], [[]]*4 if not soll else [])
        for wert, grenze in ((None, 15), ('', 15), ('0.1', 10), ('0.25', 4), ('x', 0), ('0', 0)):       # wo sie liegt, sagt der Schalter. Ein Log von frueher hatte ihn leer
            self.assertEqual(bericht.spieltempo(dict(s, game_clock=dict(pct=71.4), switches=dict(WINMAC_TIME_STEP_MAX=wert) if wert is not None else {})),
                             'the game ran at 71 % of real time'+warum.replace('15', str(grenze))*bool(grenze))
        self.assertEqual(bericht.spieltempo({n: x for n, x in s.items() if n != 'game_clock'}), '')          # ein Log von frueher

    def test_was_im_menue_umgestellt_wurde(self):
        """Womit das Spiel anfing, steht bei den Einstellungen. Was danach kam, stand nur mitten im Protokoll, auch wenn die Karte gleich darauf stehen blieb"""
        zeile = 'settings       menu: %s %s -> %s, at once; written to C:\\users\\crossover\\AppData\\Local\\winmac\\data\\settings.ini'
        run = self.lauf(bilder=3000, stufe='medium')
        p = run/'Spiel.log'
        uhr = '2026-12-24T10:%02d:%02d.000000Z  INFO x: weiter'
        p.write_text(p.read_text()+'\n'.join([
            uhr % (20, 0), zeile % ('upscaler', "default (launcher's)", 'temporal'), uhr % (21, 0), zeile % ('frame_generation', "default (launcher's)", 'metalfx'), uhr % (21, 2),
            zeile % ('frame_generation', 'metalfx', 'redstone'), uhr % (21, 6), self.BRUECKE[0], *self.BRUECKE[2:4], uhr % (21, 50), self.BRUECKE[5],
            uhr % (22, 0), zeile % ('frame_generation', 'redstone', 'off'), self.BRUECKE[-3], uhr % (23, 0), 'first person   on'])+'\n')       # das letzte mit F7
        r = bericht.teilen(Path(protokoll.packen(run, self.orte)['path']), self.orte)
        for text in (r['text'], r['log']['summary']):
            self.assertRegex(text, r'submission 161340 \(main queue\), hang, 123 ms on the graphics chip, 4 s after frame generation metalfx -> redstone in the menu\n')
            self.assertRegex(text, r'submission 161341 \(main queue\), innocent victim, under 1 ms on the graphics chip\n')         # da war es lange her
            self.assertRegex(text, r'submission 161460 \(main queue\), hang, 133 ms on the graphics chip, less than 1 s after frame generation redstone -> off in the menu\n')
            self.assertRegex(text, r'(Changed   |  Changed in the game ) upscaler default -> temporal in minute \d+, frame generation default -> metalfx -> redstone in minute \d+, '
                                   r'frame generation redstone -> off in minute \d+, first person off -> on in minute \d+\n')
        self.assertEqual(menue.text([dict(s=60*i, option='x', old=str(i), new=str(i+1)) for i in range(6)]), '2 more, then '+', '.join('x %d -> %d in minute %d' % (i, i+1, i+1) for i in range(2, 6)))
        self.assertEqual((menue.text([]), menue.text(None), menue.text([dict(s=None, option='x', old='1', new='2')]), menue.Menue().eben(3.)), ('', '', 'x 1 -> 2', ''))
        v = verloren.Verloren()     # Von vielen wird der erste genannt und der gleich nach dem Wechsel
        for n in range(1, 5):
            v.zeile(b'[winmac-hang] order of submission %d (main queue, kind 4) ended with error 1, inner 3, hang: it began' % n, 1, '3 s after x 1 -> 2 in the menu'*(n == 4))
        self.assertEqual([a['submission'] for a in v.ergebnis()], [1, 2, 4])
        # F7 schaltet First person am Menue vorbei. Beim Start nennt eine aehnliche Zeile nur, womit das Spiel beginnt
        m = menue.Menue()
        for z, s in ((b'first person   off (F7, the menu, or both shoulders and the d-pad down)\n', 1.), (b'first person   on\n', 70.), (b'first person   off\r\n', 130.)):
            m.zeile(z, s)
        self.assertEqual((menue.text(m.wechsel), m.eben(135.)), ('first person off -> on in minute 2, first person on -> off in minute 3', '5 s after first person on -> off'))
        self.assertIn('println!("%s{}", if on { "on" } else { "off" });' % menue.ICH.decode(), (HIER.parents[2]/'crates/winmac-hle/src/first_person.rs').read_text(encoding='utf-8'))
        # Im Ergebnis des Benchmarks steht es, denn die anderen fuhren ihn ohne das
        s = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000, name='20261224-130000-000001_Hybrid_1'), self.orte)['path']))[0]
        for wechsel, soll in (([], []), (m.wechsel[:1], ['please note: changed while it ran, so it may not compare with others: first person off -> on in minute 2'])):
            t = bericht.text(dict(s, menu_changes=wechsel, benchmark_run=dict(profile='x', differs=[], finished=True, front_pct=100)), s['benchmark'], 'world')
            self.assertEqual([z for z in t.split('\n') if z.startswith('please note')], soll)
        self.assertNotIn('changed while it ran', bericht.text(dict(s, menu_changes=m.wechsel), s['benchmark'], 'world'))        # sonst waehlt jeder, was er will
        # Die Zeile, wie das Programm sie schreibt
        self.assertIn('"%s{} {} -> {}, at once; {saved}"' % menue.ANFANG.decode(), (HIER.parents[2]/'crates/winmac-hle/src/settings/menu.rs').read_text(encoding='utf-8'))

    def test_die_notbremse_auf_englisch(self):
        """Jeder Satz, mit dem die Bruecke das Spiel beendet"""
        for satz, soll in (('Seit 6.2 s wird auf der Grafikkarte kein Auftrag mehr fertig, sie ist dabei durchgehend beschaeftigt (98 %). Aeltester Auftrag: Hauptschlange, Abgabe 77, Art 4, Bild 30. Das Spiel wird beendet '
                            '(Code 97).', 'the graphics chip finished nothing for 6.2 s and was busy all the time (98 %). The oldest open order: main queue, submission 77, kind 4, frame 30. The game was ended (code 97).'),
                           ('Seit 30.0 s wird auf der Grafikkarte kein Auftrag mehr fertig, und am Fenster liegt es nicht, was immer der Treiber als Auslastung meldet (-1 %). Aeltester Auftrag: zweite Schlange '
                            '(Strahlenbau), Abgabe 5, Art b, Bild 6. Das Spiel wird beendet (Code 97).', 'the graphics chip finished nothing for 30.0 s (the driver says -1 % busy). The oldest open order: second queue, '
                            'submission 5, kind b, frame 6. The game was ended (code 97).'),
                           ('Seit 9.0 s macht die Anzeige-Schlange nichts mehr, die Karte sonst schon: Es kommt kein Bild mehr. Das Spiel wird beendet (Code 97).',
                            'no picture came for 9.0 s, though the graphics chip did all else. The game was ended (code 97).')):
            self.assertEqual(bericht.auf_englisch('emergency stop: WINMAC-NOTBREMSE: '+satz), 'emergency stop: '+soll)
        # Der laengste davon kommt auch durch die Wache ganz an. Bei 260 Zeichen abgeschnitten, blieb hinten ein deutscher Rest stehen.
        lang = ('WINMAC-NOTBREMSE: Seit 9999.9 s wird auf der Grafikkarte kein Auftrag mehr fertig, und am Fenster liegt es nicht, was immer der Treiber als Auslastung meldet (100 %). Aeltester Auftrag: '
                'zweite Schlange (Strahlenbau), Abgabe 99999999, Art b, Bild 9999999. Das Spiel wird beendet (Code 97).')
        regel = haengt.Haengt()
        regel.zeile(lang.encode()+b'\n')
        self.assertEqual(regel.blick(), 'the bridge stopped by itself: '+lang)
        self.assertTrue(bericht.auf_englisch('emergency stop: '+regel.bremse[:haengt.SATZ]).endswith('kind b, frame 9999999. The game was ended (code 97).'))
        bruecke = (HIER.parents[1]/'macos/metal-bridge.sh').read_text(encoding='utf-8')
        for stueck in ('Seit %.1f s liegt ein Fehler der Grafikkarte vor (Code %ld%s, Abgabe %llu). Das Spiel wird beendet (Code 97).',
                       'Seit %.1f s macht die Anzeige-Schlange nichts mehr, die Karte sonst schon: Es kommt kein Bild mehr. Das Spiel wird beendet (Code 97).', 'Seit %.1f s wird auf der Grafikkarte kein Auftrag mehr fertig, %s (%d %%). ',
                       'sie ist dabei durchgehend beschaeftigt', 'und am Fenster liegt es nicht, was immer der Treiber als Auslastung meldet', 'Aeltester Auftrag: %s, Abgabe %llu, Art %c, Bild %llu. Das Spiel wird beendet (Code 97).'):
            self.assertIn(stueck, bruecke)

    def test_nie_zu_lang(self):
        """GitHub nimmt nur Links bis zu einer Laenge. Was nicht passt, faellt von hinten weg: erst die Meldungen, das Wichtigste nie"""
        p = Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path'])
        self.zip_aendern(p, lambda s, teile: s.update(messages=[dict(count=9, text='%d "%s"' % (i, '/\\'*70)) for i in range(40)]))
        kurz, lang = bericht.teilen(p, self.orte, 'Kurz.'), bericht.teilen(p, self.orte, 'Ä€ '*600)
        for r in (kurz, lang, *(bericht.teilen(p, self.orte, x*(2000//len(x))) for x in ('\U0001f3ae', '\n```\n', '<!--', '\\/\n'))):
            self.assertLessEqual(len(urllib.parse.quote(r['issue'], safe='')), bericht.LINK_MAX)
            for satz in ('**What happened?**', '`%s`' % p.name, 'Mac        ', 'Version    ', 'Ended      '):
                self.assertIn(satz, r['text'])
            self.assertTrue(r['text'].endswith('\n```\n'))
        self.assertIn('Kurz.', kurz['text'])
        self.assertIn('Heat ', kurz['text'])
        self.assertGreater(lang['text'].count('Ä€'), 100)
        self.assertEqual(lang['log']['note'].count('Ä€'), 600)      # in der Datei stehen alle

    def test_im_terminal(self):
        p = Path(protokoll.packen(self.lauf(bilder=400), self.orte)['path'])
        rufen = lambda *w: sp.run([sys.executable, '-I', '-B', str(STARTER), '--pfade', str(self.pfade), 'logs', 'share', *w], capture_output=True, text=True)
        r = rufen(str(p), '--text=-- kurz', '--json')
        z = json.loads(r.stdout)
        self.assertEqual((z['log']['note'], z['title']), ('-- kurz', 'Log of a short session on M5 Pro, 24 GB'))
        t = rufen().stdout
        for satz in (z['issue'], str(p), 'Only you can send it', 'Drag this file into it'):
            self.assertIn(satz, t)
        self.assertEqual(rufen('gibt-es-nicht.zip').returncode, 1)


class Benchmark(MitLauf):
    """Der Text fuer andere: die Zahlen aller echten Bilder nach dem Aufwaermen, so geschrieben, wie der Auswerter von MetalWatch VI sie liest."""

    def test_zahlen_und_schreibweise(self):
        run = self.lauf(bilder=9000, stufe='medium', mhz=(1600, 800))
        with (run/'Spiel.log').open('a') as h:
            h.write('GPUCLOCK 4 9001 5 0 0 5 0\n')      # ein Auftrag mit Fehler
        a = protokoll.packen(run, self.orte)
        self.assertEqual((a['benchmark']['reason'], [x['id'] for x in a['benchmark']['scenes']]), ('', list(bericht.SZENEN)))
        r = bericht.machen(Path(a['path']), self.orte, 'world', 'abends am Strand,\n karla'+'@beispiel.org')
        t = r['text']
        gemessen = 9000*50.3/1000-1500*50.3/1000-120         # ohne das Laden, ohne die zwei Minuten
        for stueck in ('fg=OFF', 'commit=unknown', 'Chip: Apple M5 Pro | GPU: 16c | RAM: 24 GB | macOS: 27.2.1', 'what: abends am Strand, <EMAIL>', bericht.SZENEN['world'],
                       'profile: Xbox Series X | res: 1280x720 -> 1920x1080, FSR 4, draw distance 70 %, pedestrians 50 %, traffic 50 % |', 'gpu_errors=1',
                       'duration=%dm n=%d min=19.9 ' % (gemessen//60, gemessen//5.03), ' med=19.9 mean=19.9 >=20:0%', 'native_fps=19.88 median_fps=20.0 frame_ms=50.0 gpu_ms=45.0'):
            self.assertIn(stueck, t)
        zeilen = [z.split() for z in t.split('\n\n')[1].split('\n')[1:]]
        self.assertEqual([z[0] for z in zeilen], ['0', '1', '2', '3', '4'])       # die letzte ist angebrochen
        self.assertEqual({(z[1], z[2], z[3]) for z in zeilen}, {('19.9', '50.0', '90')})
        self.assertEqual(sorted((int(z[4]) for z in zeilen), reverse=True), [int(z[4]) for z in zeilen])       # der Takt faellt, und man sieht es
        # Daran erkennt der Auswerter andere Fassungen, Zwischenbilder und Fehler. Nichts davon darf zufaellig dastehen.
        for falsch in ('winmac', 'macbox', 'frame generation on', 'interpolation', 'cpu_union', 'lock_held', 'working_set', 'bvh', 'code 3', 'code 4', 'built-in', 'scripted', 'headless', 'no rt', 'outofmemory', 'custom build'):
            self.assertNotIn(falsch, t.lower())

    def test_mehr_als_30_verlangt_das_spiel_nicht(self):
        """Wer alle 30 Bilder macht, den bremst nur das Spiel selbst, auch wenn die Karte dabei fast voll ist. Der Text sagt es, sonst saehen alle schnellen Macs
        gleich aus. Und er sagt, wenn das Spiel im Benchmark nicht vorn war."""
        zahlen = lambda ms, karte: bericht.zaehlen([(i, int(i*ms*1e6), ms, karte, ms-karte, 0, 5, 0) for i in range(7200)])
        for ms, karte, grenze in ((33.34, 30, '30 FPS limit'), (33.34, 15, '30 FPS limit'), (33.7, 31, '30 FPS limit'), (33.9, 20, '30 FPS limit'), (33.95, 33, 'graphics chip'), (40, 39, 'graphics chip'),
                                  (40, 20, 'processor'), (20, 19, 'graphics chip')):
            self.assertEqual(zahlen(ms, karte)['limited_by'], grenze, (ms, karte))
        s, voll = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']))[0], zahlen(33.34, 29.7)
        t = bericht.text(s, voll, 'world')
        for stueck in ('p5=30.0', '>=30:100%', 'gpu_ms=29.7', 'asks for 30 frames per second and no more'):
            self.assertIn(stueck, t)
        self.assertNotIn('no more', bericht.text(s, s['benchmark'], 'world'))
        for ms, karte, satz in ((33.34, 29.7, 'no more. The graphics chip needed **29.7 of the 33.3 ms** it has for each.'),       # auf der Seite mit dem Ergebnis im Fenster
                                (40, 39, '**39.0 of the 40.0 ms** from one frame to the next. It is what'), (40, 20, '**20.0 of the 40.0 ms** from one frame to the next. The processor is what')):
            self.assertIn(satz, bericht.zahlen(dict(benchmark_run=dict(finished=True), benchmark=zahlen(ms, karte)))['text'])
        for anteil, gesagt in ((None, False), (100, False), (95, False), (94, True), (1, True)):
            t = bericht.text(dict(s, benchmark_run=dict(profile='x', differs=[], finished=True, front_pct=anteil)), voll, 'world')
            self.assertEqual('please note: the game was in front for only %s %% of the time' % anteil in t, gesagt)
            self.assertNotIn('winmac', t.lower())
        self.assertEqual(bericht.nicht_vorn(dict(front_pct=0)), 'the game was never in front, and Game Mode needs that')

    def test_womit_auf_m3_und_m4_gefahren_wurde(self):
        """Ein selbst gewaehlter Wert steht in der Zusammenfassung und im Bericht. Fassungen bis 2026-12-26-6 nannten eine Stufe von zweien, die bleibt lesbar. Sonst steht nichts davon da"""
        s, zahlen = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']))[0], bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        schalter = dict(WINMAC_M4_VIS_ALIAS='0', WINMAC_M4_RT_QUEUE2='0', WINMAC_METAL_BUF_HEAP_MB='64')
        for stufe, soll in ((None, ''), (0, 'step 0 of 2: VIS_ALIAS=0'), (1, 'step 1 of 2: VIS_ALIAS=0'), ('own', 'chosen by hand: VIS_ALIAS=0'),
                            (2, 'step 2 of 2: VIS_ALIAS=0')):
            neu = dict(s, guard=dict(s['guard'], step=stufe), switches=dict(s['switches'], **schalter))
            t, kurz = bericht.text(neu, zahlen, 'world'), protokoll.als_text(neu)
            self.assertEqual((re.findall('precautions against hangs, (.*)', t), re.findall('Precaution (.*)', kurz.replace('WINMAC_M4_', '').replace('WINMAC_', ''))), ([soll]*bool(soll),)*2)
            self.assertNotIn('winmac', t.lower())
        alt = dict(s, guard={n: x for n, x in s['guard'].items() if n != 'step'})
        self.assertEqual((s['guard']['step'], 'against hangs' in bericht.text(alt, zahlen, 'world'), 'Precaution' in protokoll.als_text(alt)), (None, False, False))

    def test_mit_hanglog(self):
        """Lief die Sitzung mit den Zeitmarken je Durchgang, steht es in der Zusammenfassung und im Bericht, denn das kostet Zeit. Sonst steht nichts davon"""
        s, zahlen = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']))[0], bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        for schalter, an in (({}, False), (dict(WINMAC_M4_PASS_PROFILE='0'), False), (umgebung.HANGLOG, True)):
            neu = dict(s, switches=dict(s['switches'], **schalter))
            self.assertEqual((re.findall('(?m)^Hang log   (.*)$', protokoll.als_text(neu)), re.findall('(?m)^hang log: (.*)$', bericht.text(neu, zahlen, 'world'))),
                             (['on, it costs about 1 ms a frame while you drive (measured)']*an,)*2)

    def test_fsr4_gemessen(self):
        """Was Setup auf diesem Chip ueber die Wege durch FSR 4 gemessen hat, steht in jedem Log: So lernen wir die Zeiten der Chips, die wir nicht haben"""
        s, zahlen = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']))[0], bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        self.assertEqual(s['fsr4_measured'], '')
        for satz in ('', 'port 9.80 ms a picture; in_once -1.6 % (spread 0.4); in use: in_once, together 9.64 ms'):
            neu = dict(s, fsr4_measured=satz)
            self.assertEqual((re.findall('(?m)^  FSR 4 on this chip +(.*)$', protokoll.als_text(neu)), re.findall('(?m)^fsr 4 on this chip, measured by Setup: (.*)$', bericht.text(neu, zahlen, 'world'))),
                             ([satz]*bool(satz),)*2)
        self.assertNotIn('FSR 4 on this chip', protokoll.als_text({n: x for n, x in s.items() if n != 'fsr4_measured'}))      # ein Log von frueher

    def test_schalter_von_hand(self):
        """Was jemand mit --set gesetzt hat, steht in der Zusammenfassung und in beiden Berichten, sonst nichts davon. Sehr Langes nur zum Teil, denn in summary.json steht alles"""
        s, zahlen = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']))[0], bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        self.assertEqual(s['set_by_hand'], {})
        ohne = {n: x for n, x in s.items() if n != 'set_by_hand'}          # so sieht ein Protokoll von frueher aus
        for alt, soll in ((s, []), (ohne, []), (dict(s, set_by_hand=dict(WINMAC_M4_WAKE='0', WINMAC_LOG='a b')), ['M4_WAKE=0, LOG=a b'])):
            t, kurz = bericht.text(alt, zahlen, 'world'), protokoll.als_text(alt)
            self.assertEqual((re.findall('(?m)^set by hand, for this session only: (.*)$', t), re.findall('(?m)^By hand    (.*)$', kurz.replace('WINMAC_', ''))), (soll,)*2)
            self.assertNotIn('winmac', t.lower())
        self.assertEqual(len(gesetzt.text({'WINMAC_X%d' % i: 'x'*200 for i in range(9)})), 302)

    def test_mit_versuch(self):
        """Lief die Sitzung mit "trial", steht es in der Zusammenfassung und im Bericht, sonst nicht. Auch nicht, wenn der Schalter aus einem anderen Grund so stand"""
        s, zahlen = protokoll.lesen(Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']))[0], bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        self.assertEqual(s['guard']['trial'], '')
        ohne = dict(s, guard={n: x for n, x in s['guard'].items() if n != 'trial'})          # so sieht ein Protokoll von frueher aus
        viele = 'as-before: %d switches, see docs/tuning.md' % len(umgebung.DAVOR)
        for alt, versuch, soll in ((s, '', []), (s, 'wait', ['wait: DRAIN_BEFORE=x']), (s, 'as-before', [viele]), (ohne, None, [])):
            neu = dict(alt, guard=dict(alt['guard'], **{'trial': versuch} if versuch is not None else {}), switches=dict(s['switches'], **umgebung.DAVOR if versuch == 'as-before' else {'WINMAC_DRAIN_BEFORE': 'x'}))
            t, kurz = bericht.text(neu, zahlen, 'world'), protokoll.als_text(neu)
            self.assertEqual((re.findall('(?m)^on trial against dropouts, (.*)$', t), re.findall('(?m)^On trial   (.*)$', kurz.replace('WINMAC_', ''))), (soll,)*2)
            self.assertNotIn('winmac', t.lower())
        neu = dict(s, guard=dict(s['guard'], trial='layers'), switches={'WINMAC_METAL_ATOMIC_LAYERS': '0'})
        self.assertIn('\non trial against long black rectangles in the sky, layers: METAL_ATOMIC_LAYERS=0\n', bericht.text(neu, zahlen, 'world'))

    def test_ergebnis_des_vergleichs(self):
        """"trial compare": Die letzte ganze Tabelle der Bruecke steht in summary.json, in summary.txt und in der vorbereiteten Meldung, auch wenn das Spiel mitten in der naechsten endet"""
        zeile = ('[winmac-trial]   %s: dropouts %d (%d without an error) in %.1f s and %d pictures; in the first second of its turns %d (%d) in %.1f s and %d pictures | '
                 '45372 programs traced rays, 45372 right behind the option, 15124 first of their encoder%s\n')
        kopf = '[winmac-trial] table %d (%s): 2 ways in turns of 30 s; rebuild: 7 built anew, 0 refitted as ever for want of room\n'
        tabelle = lambda nr, warum, *zeilen, ganz=True: kopf % (nr, warum)+''.join(zeile % z for z in zeilen)+('[winmac-trial] table %d ends\n' % nr)*ganz
        run = self.lauf(bilder=9000)
        def ergebnis(text):
            (run/'Spiel.log').write_text(self.vorher+text)
            return protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]
        self.vorher = (run/'Spiel.log').read_text()
        self.assertEqual(ergebnis('')['trial_result'], {})
        s = ergebnis(tabelle(1, 'every minute', ('asis', 0, 0, 140., 4000, 0, 0, 5., 150, ''), ('calm', 0, 0, 140., 4000, 0, 0, 5., 150, ''))+
                     tabelle(2, 'a dropout', ('asis', 2, 1, 231.9, 14496, 1, 0, 8.1, 504, ''), ('calm', 0, 0, 291.9, 12746, 0, 0, 8.1, 504, ' | out'))+
                     tabelle(3, 'the end', ('asis', 9, 9, 1., 1, 9, 9, 1., 1, ''), ganz=False))
        self.assertEqual(s['trial_result'], dict(when='a dropout', ways=[
            dict(way='asis', dropouts=2, without_error=1, seconds=231.9, pictures=14496, first_seconds=dict(dropouts=1, without_error=0, seconds=8.1, pictures=504), out=False),
            dict(way='calm', dropouts=0, without_error=0, seconds=291.9, pictures=12746, first_seconds=dict(dropouts=0, without_error=0, seconds=8.1, pictures=504), out=True)]))
        soll = ['asis (the usual way): 3 dropouts (1 without an error, 1 in the first second of a turn) in 4.0 min and 15000 pictures, 0.20 in 1,000 pictures', 'calm: 0 dropouts in 5.0 min and 13250 pictures, 0.00 in 1,000 pictures, then it was left out']
        zahlen = bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        self.assertEqual((re.findall('(?m)^Result     (.*)$', protokoll.als_text(s)), re.findall('(?m)^result of the trial, (.*)$', bericht.text(s, zahlen, 'world')),
                          [z[11:] for z in bericht.eckdaten(s) if z.startswith('Result')]), (soll,)*3)
        self.assertEqual(bericht.vergleich_text({n: x for n, x in s.items() if n != 'trial_result'}), [])       # ein Log von frueher
        # Ohne Strahlen ist der Vergleich zu Ende, auch wenn das Spiel weiterlaeuft. Und eine zerrissene Zahl verdirbt nicht das ganze Protokoll
        s = ergebnis(tabelle(1, 'rays are switched off since the last loss, so the trial ends here', ('asis', 1, 0, 60., 1500, 0, 0, 1., 25, ''), ('noturns', 0, 0, 30., 800, 0, 0, 1., 25, ''),
                             ('calm+turns', 0, 0, 30., 700, 0, 0, 1., 20, '')).replace('in 60.0 s and', 'in 6.0.0 s and'))
        self.assertEqual(bericht.vergleich_text(s), ['noturns (less waiting): 0 dropouts in 0.5 min and 825 pictures', 'calm+turns (every extra wait): 0 dropouts in 0.5 min and 720 pictures',
                                                     'It ended early: a dropout switched ray tracing off until the next start'])

    def test_strom_und_waerme(self):
        """Strom oder Akku, Energiemodus und Waermestufe am Anfang und am Ende. Ein Lauf von frueher hat nichts davon, und dann steht auch nichts da."""
        batt = "Now drawing from '%s Power'\n -InternalBattery-0 (id=1)\t%s%%; %s; 3:02 remaining present: true\n"
        def mac(batterie, zeilen, warm):
            sagt = {'batt': batterie, '-g': 'Currently in use:\n hibernatemode        3\n'+zeilen, 'com.apple.system.thermalpressurelevel': warm}
            with mock.patch.object(nebenbei, 'ausgabe', lambda *b, zeit=8: sagt[b[-1]]):
                return nebenbei.strom()
        netz = mac(batt % ('AC', 100, 'charged'), ' powermode            2\n womp 1\n', 'com.apple.system.thermalpressurelevel 0\n')
        akku = mac(batt % ('Battery', 63, 'discharging'), ' lowpowermode         1\n', 'com.apple.system.thermalpressurelevel 2\n')
        self.assertEqual((netz, akku), (dict(source='power adapter', battery_pct=100, mode='high power', heat=0), dict(source='battery', battery_pct=63, mode='low power', heat=2)))
        self.assertEqual(mac("Now drawing from 'AC Power'\n", ' powermode 0\n lowpowermode 1\n', ''), dict(source='power adapter', mode='automatic'))       # ohne Akku
        self.assertEqual(mac('', '', ''), {})
        run = self.lauf(bilder=9000)
        s, zahlen = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0], bericht.zaehlen([(i, int(i*4e7), 40., 39., 1., 0, 5, 0) for i in range(7200)])
        self.assertEqual((s['power'], 'Power: ' in protokoll.als_text(s), 'power: ' in bericht.text(s, zahlen, 'world')), (dict(start={}, end={}), False, False))
        for name, x in (('Start.json', netz), ('Ende.json', akku)):
            (run/name).write_text(json.dumps(dict(json.loads((run/name).read_text()), strom=x)))
        s = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]
        a, z = 'power adapter, energy mode high power, heat level 0', 'battery (63 %), energy mode low power, heat level 2'
        for power, soll in ((s['power'], a+' at the start; '+z+' at the end'), (dict(start=netz, end=netz), a+' at the start and at the end'), (dict(start=akku, end={}), z+' at the start')):
            neu = dict(s, power=power)
            self.assertEqual((re.findall('(?m)^Power: (.*)$', protokoll.als_text(neu)), re.findall('(?m)^power: (.*)$', bericht.text(neu, zahlen, 'world'))), ([soll],)*2)
        self.assertNotIn('Power: ', protokoll.als_text({n: x for n, x in s.items() if n != 'power'}))
        # Der Hinweis auf den Energiemodus mit schnelleren Lueftern: nur nach einem Spiel, das den Mac am Netzteil warm machte, und nur wo es ihn gibt und er aus ist
        warm, gibt = dict(source='power adapter', mode='automatic', heat=1), 'Capabilities for AC Power:\n lowpowermode\n highpowermode\n'
        def hinweis(s, cap=gibt):
            with mock.patch.object(nebenbei, 'ausgabe', lambda *b, zeit=8: cap):
                return nebenbei.mehr_kuehlung(s)
        self.assertIs(hinweis(warm), True)
        for s, cap in ((dict(warm, heat=0), gibt), (dict(warm, mode='high power'), gibt), (dict(warm, mode='low power'), gibt), (dict(warm, source='battery'), gibt), (warm, ' lowpowermode\n'), (warm, ''), ({}, gibt)):
            self.assertIs(hinweis(s, cap), False, (s, cap))
        for an in (True, False, None):
            gesagt = []
            with mock.patch.object(lauf.wache, 'sagen', lambda t, *_, **__: gesagt.append(t)):
                lauf.abschluss(run, dict(version='hybrid', display='window'), dict(wache=dict(bilder=9), mehr_kuehlung=an))
            self.assertEqual(sum('High Power Mode' in t for t in gesagt), 1 if an else 0, gesagt)

    def test_eine_andere_grenze(self):
        """Erkannt wird nur die eingestellte. Ohne Grenze gibt es keine des Spiels mehr, dafuer die des Bildschirms, bei 60 oder 120 und nur, wenn die Karte Zeit hat."""
        bilder = lambda ms, karte, n=9000, menge=6: [(i, int(i*ms*1e6), ms, karte, ms-karte, 0, menge, 0) for i in range(n)]
        for ziel, faelle in ((40, ((25., 24.5, '40 FPS limit'), (25.3, 10, '40 FPS limit'), (25.45, 25, 'graphics chip'), (25.6, 10, 'processor'), (33.34, 20, 'processor'), (33.34, 33, 'graphics chip'))),
                             (60, ((16.67, 16, '60 FPS limit'), (16.67, 5, '60 FPS limit'), (16.96, 16.9, 'graphics chip'), (17.2, 8, 'processor'), (25, 10, 'processor'), (33.34, 20, 'processor'))),
                             (None, ((16.67, 10, 'the screen'), (16.9, 10, 'the screen'), (8.33, 5, 'the screen'), (16.67, 16, 'graphics chip'), (8.33, 8, 'graphics chip'), (17.1, 10, 'processor'),
                                     (16.3, 10, 'processor'), (20, 10, 'processor'), (33.34, 15, 'processor'), (33.34, 30, 'graphics chip'), (25, 20, 'processor'))),
                             (30, ((33.34, 30, '30 FPS limit'), (25, 10, 'processor'), (16.67, 10, 'processor')))):
            for ms, karte, grenze in faelle:
                self.assertEqual(protokoll.werte(bilder(ms, karte), ziel)['limited_by'], grenze, (ziel, ms, karte))
        self.assertEqual(protokoll.werte(bilder(33.34, 30)), protokoll.werte(bilder(33.34, 30), 30))
        # Menues bleiben bei 30. In den Zahlen stehen sie, aber sie sagen nichts darueber, was in der Welt bremst
        pause = bilder(33.34, 4, 3000, 4)
        z = bericht.zaehlen(bilder(16.67, 10)+pause, (), 60)
        self.assertEqual((z['limited_by'], round(z['average_fps'])), ('60 FPS limit', 48))
        self.assertEqual(bericht.ergebnis(z), '48.0 FPS on average, 60.0 in the median')
        self.assertEqual([protokoll.werte(bilder(ms, karte)+pause, None)['limited_by'] for ms, karte in ((20, 19), (20, 10), (8.33, 5))], ['graphics chip', 'processor', 'the screen'])
        # Die erste gute Minute in der Welt laeuft noch mit 30
        anlauf = [x for x in bilder(33.34, 29) if 1500 <= x[0] < 3600]
        self.assertEqual([protokoll.werte(anlauf+bilder(16.67, 10)[3600:], ziel)['limited_by'] for ziel in (60, None)], ['60 FPS limit', 'the screen'])
        self.assertEqual(protokoll.werte(bilder(16.67, 10, menge=2), 60)['limited_by'], '60 FPS limit')       # keine Welt zu sehen: dann zaehlen alle
        # Wer vorher aufhoert, den haben noch die 30 des Spiels gebremst und nicht der Prozessor
        self.assertEqual([protokoll.werte(bilder(ms, 20, 3700), ziel)['limited_by'] for ms in (33.34, 40) for ziel in (40, 60, None)], ['30 FPS limit']*3+['processor']*3)

    def test_die_karte_wartet_auf_den_bildschirm(self):
        """Mit Zwischenbildern kann das Fenster bremsen, weit unter 60 Bildern: Die Karte hat Zeit, und der Prozessor kann nichts dafuer. Gesagt wird es nur, wenn die Bruecke es bei
        der Haelfte der Bilder zaehlte. Ihre Zeile kommt aus dem Quelltext, damit es auffaellt, wenn sie sie einmal anders schreibt."""
        q = (HIER.parents[2]/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8')
        teile = [re.search(r'"(%s[^\n]*?)(?:\\n)?",' % re.escape(anfang), q)[1] for anfang in ('winmac_metal: frame generation (5 s): ', "; planned: %d of", "; %d by the chip's pace", '; %d real ones alone')]
        def zeile(paare, wartete, allein=0):
            zahlen = iter((paare, 33.3, 16.7, 16.7, 0, '', paare, paare, .1, 8.3, 50., 41., 28.4, paare, 47., wartete, allein, ''))
            t = teile[0][:-2]+teile[1]+teile[2]+teile[3]*bool(allein)
            return re.sub(r'%[.\d]*[dfs]', lambda m: m[0] % next(zahlen), t.replace('not shown', 'not shown%s', 1))+'\n'
        self.assertTrue(protokoll.WARTETE.search(zeile(99, 97).encode()), zeile(99, 97))
        bilder = lambda karte: [(i, i*50*10**6, 50., karte, 50-karte, 0, 9, 1) for i in range(1, 2001)]
        for wartete, allein, karte, soll in ((97, 0, 35., protokoll.GRENZE_ZWISCHEN), (45, 0, 35., 'processor'), (55, 50, 35., protokoll.GRENZE_ZWISCHEN), (97, 0, 47., 'graphics chip')):
            a = protokoll.Auftraege()
            for a.vorher in range(5*10**9, 101*10**9, 5*10**9):         # 100 Bilder je Zeile, das letzte ist gerade fertig
                a.zeile(zeile(100-allein, wartete, allein).encode())
            self.assertEqual(protokoll.bremse(bilder(karte), 30, None, a.fenster), soll, (wartete, allein, karte))
            self.assertEqual(protokoll.bremse([(*x[:1], x[1]+10**12, *x[2:]) for x in bilder(karte)], 30, None, a.fenster), 'graphics chip' if karte > 44 else 'processor')      # dann war es im Menue davor
        for nr, da in enumerate((True, False)):
            run = self.lauf(bilder=6500, jedes=51, leer=.3, zwischen=1, name='20261224-10000%d-000001_Hybrid_1' % nr, frame_generation='on')
            neu = [z+(zeile(100, 97) if da and z.startswith('GPUCLOCK p') and int(z.split()[2]) % 100 == 0 else '') for z in (run/'Spiel.log').read_text().splitlines(True)]
            (run/'Spiel.log').write_text(''.join(neu))
            p = protokoll.packen(run, self.orte)['path']
            (s, text, _), soll = protokoll.lesen(Path(p)), protokoll.GRENZE_ZWISCHEN if da else 'processor'
            self.assertEqual((s['performance']['limited_by'], s['benchmark']['limited_by']), (soll,)*2)
            self.assertEqual('waited for the screen' in text, da)
            self.assertIn('limited by: '+soll, '\n'.join(bericht.eckdaten(s)))
            self.assertIn('Limited by the screen, with frame generation.' if da else 'Limited by the processor.', self.auswerten(p))

    def test_die_karte_war_fast_immer_voll(self):
        """Zwei Logs sagten "processor", obwohl die Karte an fast jedem Bild 81 von 90 ms rechnete: Einmal zogen Menues das Mittel herunter, einmal lange Bilder, in denen sie nichts zu
        tun hatte. Es zaehlt nur die Welt, und dort die Zeit"""
        def reihe(mal, *teile):
            aus, t = [(i, i*33340000, 33.34, 5, 28.34, 0, 2, 0) for i in range(1, 1501)], 1500*33340000
            for anzahl, ms, karte, menge in teile*mal:
                for _ in range(anzahl):
                    t += int(ms*1e6)
                    aus.append((len(aus)+1, t, ms, karte, ms-karte, 0, menge, 0))
            return aus
        for name, b, last, soll in (
                ('immer', reihe(100, (40, 90.3, 82, 9)), 90.8, 'graphics chip'), ('mit Menues', reihe(4, (1000, 90.3, 82, 9), (1000, 33.34, 2, 2)), 90.8, 'graphics chip'),
                ('mit langen leeren Bildern', reihe(60, (65, 90.3, 82, 9), (1, 660, 60, 9)), 82.5, 'graphics chip'), ('gut die halbe Zeit', reihe(200, (21, 40, 39, 9), (20, 40, 25, 9)), 80.4, 'graphics chip'),
                ('nicht einmal die halbe', reihe(200, (20, 40, 39, 9), (21, 40, 25, 9)), 79.6, 'processor'), ('nie', reihe(100, (80, 50, 42, 9)), 84., 'processor')):
            z = protokoll.kennzahlen(b, (), 30)
            self.assertEqual((z['gpu_busy_pct'], z['limited_by'], bericht.messen(b)['limited_by']), (last, soll, soll), name)

    def test_metalfx_ist_arbeit(self):
        """Hochrechnen mit MetalFX hat eine eigene Zeile. Seine Zeit zaehlt als Arbeit der Karte, aber nicht als Auftrag des Bildes: Sonst waere ein Menue mit sechs die Welt. Das Muster
        kommt aus dem Quelltext der Bruecke."""
        muster = re.search(r'"(GPUCLOCK mfx [^"]*)\\n"', (HIER.parents[2]/'tools/macos/metal-bridge.sh').read_text(encoding='utf-8'))[1]
        def mit(run):
            """Vor jedem echten Bild 2 ms Hochrechnen, in der Zeit, in der sonst nichts lief"""
            neu = []
            for z in (run/'Spiel.log').read_text().splitlines(True):
                w = z.split()
                if w[:2] == ['GPUCLOCK', 'p']:
                    ab = int(erster[3])+10**5            # gleich nachdem der erste Auftrag des Bildes abgegeben war
                    neu.append(re.sub('%llu', '%d', muster) % (int(w[2]), ab, ab+10**5, ab+21*10**5, ab+3*10**6)+'\n')
                erster = w if w[0] == 'GPUCLOCK' and w[1] == '4' else ['']*9
                neu.append(z)
            (run/'Spiel.log').write_text(''.join(neu))
            return run
        zahlen = []
        for nr, (menge, dazu) in enumerate(((6, False), (6, True), (5, False), (5, True))):
            run = self.lauf(bilder=2500, jedes=50.1, leer=.3, menge=menge, name='20261224-10000%d-000001_Hybrid_1' % nr)
            run = mit(run) if dazu else run
            s = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]
            zahlen.append((s['performance'], nachher.bildrate(run/'Spiel.log'), len(list(nachher.auftraege(run/'Spiel.log')))))
        ohne, dazu, *menue = zahlen
        self.assertEqual((ohne[1], ohne[0]['average_fps'], menue[0][0], menue[0][1]), (dazu[1], dazu[0]['average_fps'], menue[1][0], menue[1][1]))
        self.assertEqual(menue[1][:2], ({}, {}))                 # sechs Auftraege und MetalFX: ein Menue
        self.assertAlmostEqual(dazu[0]['gpu_busy_pct']-ohne[0]['gpu_busy_pct'], 100*2/50.1, 1)
        self.assertEqual(dazu[2]-ohne[2], 2500)

    def test_alte_logs_sind_30(self):
        for wahl, soll in (({}, 30), (dict(frame_rate='30'), 30), (dict(frame_rate='40'), 40), (dict(frame_rate='60'), 60), (dict(frame_rate='max'), None),
                           (dict(frame_rate='60', version='original'), 30)):       # das Original hat die Einstellung nicht
            self.assertEqual(bericht.ziel(wahl), soll, wahl)
        self.assertEqual((bericht.andere_grenze({}), bericht.andere_grenze(dict(frame_rate='30'))), ([], []))

    def test_die_grenze_steht_dabei(self):
        """Wer vergleicht, muss wissen, dass die Bildrate nicht bei 30 enden musste. Und umgekehrt: Bei 30 steht davon nichts da."""
        gewaehlt = 'frame limit: %d FPS, set in the starter; the game itself asks for 30'
        for nr, (rate, jedes, leer, grenze, satz, kurz, schneller, liest) in enumerate((
                ('30', 33.34, .1, '30 FPS limit', '', 'the limit of the game', 'the game itself asks for 30 frames per second and no more, so this Mac may be faster', 'Runs at the 30 FPS limit.'),
                ('40', 25., .1, '40 FPS limit', gewaehlt % 40, 'the limit you chose', '40 frames per second is the limit you chose, so this Mac may be faster', 'Runs at the 40 FPS limit.'),
                ('60', 16.667, .1, '60 FPS limit', gewaehlt % 60, 'the limit you chose', '60 frames per second is the limit you chose, so this Mac may be faster', 'Runs at the 60 FPS limit.'),
                ('max', 16.667, .5, 'the screen', 'no frame limit', 'the limit of the screen', 'the screen shows no more frames per second, so this Mac may be faster', 'Limited by the screen.'),
                ('max', 20., .1, 'graphics chip', 'no frame limit', '', '', 'Limited by the graphics chip.'))):
            run = self.lauf(bilder=int(400000/jedes), name='20261224-10000%d-000001_Hybrid_1' % nr, stufe='medium', menge=6, jedes=jedes, leer=leer, frame_rate=rate)
            p = Path(protokoll.packen(run, self.orte)['path'])
            s, text, _ = protokoll.lesen(p)
            r = bericht.machen(p, self.orte, 'world')
            metrik = urllib.parse.parse_qs(urllib.parse.urlsplit(r['link']).query)['metrics'][0]
            self.assertEqual((s['performance']['limited_by'], s['benchmark']['limited_by']), (grenze, grenze), rate)
            self.assertIn('limited by: '+grenze+'\n', r['text'])
            self.assertEqual('limited by: %s\n  %s\n' % (grenze, satz) in text, bool(satz), text)
            self.assertEqual((r['text'].count('\n'+satz+'\n'), metrik.endswith(' min after 2 min warm-up, '+satz)) if satz else ('frame limit' in r['text'], 'limit' in metrik),
                             (1, True) if satz else (False, False), r['text'])
            self.assertEqual(bericht.ANFANG in text, bool(satz))
            self.assertIn('\nMeasured: every real frame of the game world the graphics chip finished, from 2 minutes after the world was loaded to the end, without menus.\n', r['text'])
            self.assertEqual('may be faster' in r['text'], bool(schneller))
            self.assertIn(schneller, r['text'])
            self.assertEqual(r['line'].partition('median')[2], ', '+kurz if kurz else '')
            if satz:        # wer den Text mit einem Programm liest, findet zuerst die Bildrate
                self.assertLess(r['text'].index('native_fps='), r['text'].index(satz))
            aus = self.auswerten(p)
            self.assertIn('\n'+liest+'\n', aus)
            self.assertEqual([z for z in aus.split('\n') if 'rame limit' in z], [satz[0].upper()+satz[1:]+'.'] if satz else [])
            self.assertEqual(json.loads(self.auswerten('--json', p))[0]['frame_limit'], None if rate == 'max' else int(rate))
        alt = protokoll.alle(self.orte)[-1]     # das mit 30. So sieht eines aus, das die Einstellung noch nicht kannte
        self.zip_aendern(alt, lambda s, teile: s['settings'].pop('frame_rate'))
        self.assertRegex(self.auswerten(alt, p), r'frame_rate +30 -> max')
        self.assertIn('Runs at the 30 FPS limit.', self.auswerten(alt))
        self.assertEqual(bericht.machen(alt, self.orte, 'world')['line'], '30.0 FPS on average, 30.0 in the median, the limit of the game')

    def test_die_grenze_mit_zwischenbildern(self):
        """Echte und gemachte zusammen hoechstens 50, also 25 echte, auch in der ersten Minute. Ein Log von davor kennt die Einstellung nicht"""
        run = self.lauf(bilder=9000, stufe='medium', menge=6, jedes=40., leer=.1, frame_rate='60', frame_generation='on', frame_rate_shown='50')
        p = Path(protokoll.packen(run, self.orte)['path'])
        text = protokoll.lesen(p)[1]
        self.assertIn('  frame limit: 25 FPS, set in the starter; the game itself asks for 30\n', text)
        self.assertNotIn(bericht.ANFANG, text)
        self.assertEqual(json.loads(self.auswerten('--json', p))[0]['frame_limit'], 25)
        for wahl, soll in ((dict(frame_generation='off'), 60), (dict(frame_rate='max'), 25), (dict(frame_rate='max', frame_rate_shown='max'), None), (dict(version='original'), 30)):
            self.zip_aendern(p, lambda s, teile: s['settings'].update(dict(dict(frame_rate='60', frame_generation='on', frame_rate_shown='50', version='hybrid'), **wahl)))
            self.assertEqual(json.loads(self.auswerten('--json', p))[0]['frame_limit'], soll, wahl)
        neu = Path(protokoll.packen(self.lauf(bilder=9000, name='20261224-130001-000001_Hybrid_1'), self.orte)['path'])
        self.zip_aendern(p, lambda s, teile: (s['settings'].update(version='hybrid', frame_rate='60'), s['settings'].pop('frame_rate_shown')))
        self.assertNotIn('frame_rate_shown', self.auswerten(p, neu))

    def test_hdr_steht_da_wie_es_war(self):
        """HDR ist von sich aus an. Im Text fuer andere steht, ob der Schirm es auch zeigte"""
        for nr, (wahl, belegt, soll) in enumerate((('on', dict(hdr=True), ', HDR on\n'), ('on', {}, ', HDR on but not shown\n'), ('off', {}, 'prepared shaders\n'))):
            run = self.lauf(bilder=9000, name='20261224-14000%d-000001_Hybrid_1' % nr, hdr=wahl)
            ende = json.loads((run/'Ende.json').read_text())
            (run/'Ende.json').write_text(json.dumps(dict(ende, belege=dict(console=True, **belegt))))
            self.assertIn(soll, bericht.machen(Path(protokoll.packen(run, self.orte)['path']), self.orte, 'world')['text'])

    def test_ab_wann_die_andere_grenze_galt(self):
        """Das steht im Log des Spiels, meist lange vor dem spaetesten Bild. Eine kurze Sitzung ohne Grenze, in der die Karte voll war, hing nicht an den 30"""
        for nr, (gehoben, grenze) in enumerate(((0, '30 FPS limit'), (2071, 'graphics chip'), (3200, '30 FPS limit'))):      # 3200: danach kamen zu wenige Bilder
            run = self.lauf(bilder=3300, name='20261224-12000%d-000001_Hybrid_1' % nr, stufe='medium', menge=6, jedes=32.5, leer=.03, gehoben=gehoben, frame_rate='max')
            self.assertEqual(protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]['performance']['limited_by'], grenze)

    def test_eine_grenze_die_nie_stieg(self):
        """Sagt das Log des Spiels, dass die gewaehlte Grenze nie galt, haben die 30 des Spiels gebremst. Dass sie nicht galt, steht dabei"""
        for nr, (belege, grenze) in enumerate(((dict(frame_rate=False), '30 FPS limit'), (dict(frame_rate=True), 'processor'), ({}, 'processor'))):
            run = self.lauf(bilder=12000, name='20261224-11000%d-000001_Hybrid_1' % nr, stufe='medium', menge=6, jedes=33.34, leer=.4, frame_rate='60')
            ende = json.loads((run/'Ende.json').read_text())
            (run/'Ende.json').write_text(json.dumps(dict(ende, belege=dict(console=True, **belege))))
            p = Path(protokoll.packen(run, self.orte)['path'])
            s, text, _ = protokoll.lesen(p)
            self.assertEqual(s['performance']['limited_by'], grenze)
            self.assertIn('limited by: %s\n  frame limit: 60 FPS, set in the starter; the game itself asks for 30\n  %s\n' % (grenze, bericht.ANFANG), text)
            self.assertEqual("Not confirmed by the game's log: Frame rate" in text, belege.get('frame_rate') is False)

    def test_pause_am_ende_ist_nicht_langsamer(self):
        """Menues bleiben bei 30. Wer mit 60 spielt und zum Schluss darin steht, dessen Spiel wurde nicht langsamer. Ob es ein Menue war, sagt die Zahl der Auftraege je Bild."""
        p = Path(protokoll.packen(self.lauf(bilder=24000, stufe='medium', jedes=16.667, frame_rate='60'), self.orte)['path'])

        def ende(fps, menue, rate):
            def tun(s, teile):
                s['settings']['frame_rate'] = rate
                kopf, *z = csv.reader(io.StringIO(teile['seconds.csv'].decode()))
                for x in z[-90:]:
                    x[kopf.index('fps')] = fps
                teile['seconds.csv'] = protokoll.tabelle(kopf, z).encode()
                ab = int(float(z[-90][kopf.index('t_s')]))
                kopf, *z = csv.reader(io.StringIO(teile['frames.csv'].decode()))
                for x in z:
                    if float(x[kopf.index('t_s')]) >= ab:
                        x[kopf.index('buffers')] = 3 if menue else 9
                teile['frames.csv'] = protokoll.tabelle(kopf, z).encode()
            self.zip_aendern(p, tun)
            return 'It gets slower over time' in self.auswerten(p)
        self.assertEqual([ende(*x) for x in ((30., True, '60'), (30., True, 'max'), (30., False, '60'), (45., False, 'max'), (30., True, '30'), (30., False, '30'))],
                         [False, False, True, True, False, True])

    def test_menues_zaehlen_nicht(self):
        """In einem Menue schafft fast jeder Mac die 30. Wer dort lange steht, soll trotzdem die Bildrate des Spiels lesen: im Protokoll, in der Meldung nach dem Spiel, im geteilten
        Ergebnis und in der Tabelle des Auswerters. Die Laenge in der Liste ist die ganze Sitzung"""
        ohne = self.lauf(bilder=9000, stufe='medium', name='20261224-100000-000001_Hybrid_1', jedes=60)
        mit = self.lauf(bilder=18000, stufe='medium', name='20261224-110000-000001_Hybrid_1', jedes=60, menue=range(4000, 13000), zwischen=1)
        with (mit/'Spiel.log').open('a') as log:        # gleich nach dem Menue. Gemessen an den Bildern dort, die 33 ms dauern, waere es ein Ruckler
            log.write('2026-12-24T10:00:00Z  INFO metal hitch: x frame=13005 ms=90 guard_wait_ms=0 submit_ms=0 gpu_ms=80 upload_ms=0 new_pipelines=[0, 0, 0, 0] new_wraps=0\n')
        (a, sa, ta), (b, sb, tb) = ((p, *protokoll.lesen(p)[:2]) for p in (Path(protokoll.packen(run, self.orte)['path']) for run in (ohne, mit)))
        gleich = 'average_fps', 'median_ms', 'gpu_busy_pct', 'limited_by'
        self.assertEqual([sb['performance'][n] for n in gleich], [sa['performance'][n] for n in gleich])
        self.assertEqual((sa['performance']['average_fps'], sa['performance']['menu_seconds'], sb['performance']['menu_seconds']), (16.67, 0, 300))
        self.assertIn('Speed in the game world (', tb)
        self.assertIn('\n  Menus and loading screens took 5 min 00 s more. They do not count.\n', tb)
        self.assertNotIn('They do not count', ta)
        self.assertEqual((nachher.bildrate(mit/'Spiel.log')['fps'], nachher.bildrate(mit/'Spiel.log')['erzeugt']), (16.67, sb['performance']['generated_frames']))
        self.assertEqual(protokoll.angaben(b)['seconds'], sb['performance']['seconds']+300)
        self.assertEqual((sb['benchmark']['average_fps'], sb['benchmark']['windows']['median']), (16.67, 16.7))
        self.assertEqual({x[3] for x in sb['benchmark']['rows']}, {1600})
        k = json.loads(self.auswerten('--json', b))[0]
        self.assertEqual((k['fps'], k['minutes']), (16.67, round(sb['performance']['seconds']/60, 1)))
        self.assertEqual({n: sb['stutters'][n] for n in ('over_ms', 'over_ms_from', 'over_ms_to', 'count', 'long')},
                         dict(over_ms=120, over_ms_from=120, over_ms_to=120, count=0, long=dict(over_ms=50, count=1, by_cause={'graphics chip': 1})))
        self.zip_aendern(b, lambda s, teile: s.update(stutters=dict(s['stutters']['long'], worst=[])))        # so zaehlte es bis 2026-12-29
        self.assertEqual([json.loads(self.auswerten('--json', b))[0][n] for n in ('stutter_over_ms', 'stutters_per_minute')], [120, 0])
        # Ein Log von davor: Seine Zusammenfassung zaehlte sie mit, die Bilder darin wissen es besser
        self.zip_aendern(a, lambda s, teile: (s['performance'].pop('menu_seconds'), s['benchmark'].update(average_fps=26.4)))
        self.assertIn('native_fps=16.67 ', bericht.machen(a, self.orte, 'world')['text'])
        # Nur im Menue gewesen: dann gibt es keine Zahl, und da steht, warum
        nur = self.lauf(bilder=6000, stufe='medium', name='20261224-120000-000001_Hybrid_1', menue=range(1, 5900))
        s, text, _ = protokoll.lesen(Path(protokoll.packen(nur, self.orte)['path']))
        self.assertEqual((s['performance'], s['benchmark'], nachher.bildrate(nur/'Spiel.log')), ({}, {}, {}))
        self.assertIn('Speed: the game did not run long enough in its world. Menus do not count.', text)

    def bitte(self, r, p):
        """Steht in unserer Meldung die Bitte um diese Datei, (sichtbar fuer alle, nur fuer den, der sie schreibt)?"""
        t = dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(r['issue']).query))['body'].split('```')[0]
        return '**Please drag this file in here:** `%s`' % p.name in t, t.startswith('<!-- ') and 'drag this file in here too: %s.' % p.name in t and t.strip().endswith('-->')

    def test_oeffentlich_ohne_das_spiel(self):
        """Nach dem eingebauten Benchmark kommt das Paket in eine Meldung, die jeder lesen kann: ohne game.log, ohne die Namen anderer Programme. Wurde er
        nicht fertig, ist es ein gewoehnliches Log, mit game.log. Zu beiden reicht der Text, und wer mag, zieht die Datei dazu hinein."""
        def fahrt(name, bilder, fest):
            run = self.lauf(bilder=bilder, name=name)
            start = json.loads((run/'Start.json').read_text())
            start.update(fremdlast=dict(summe_kerne=1.5, programme={'Mein Tagebuch': 1.4}), **dict(benchmark=dict(profile='x', differs=[])) if fest else {})
            (run/'Start.json').write_text(json.dumps(start))
            p = Path(protokoll.packen(run, self.orte)['path'])
            with zipfile.ZipFile(p) as z:
                return p, set(z.namelist()), json.loads(z.read('summary.json')), b''.join(z.read(n) for n in z.namelist())
        p, namen, s, alles = fahrt('20261224-100000-000001_Hybrid_1', 6100, True)
        self.assertEqual((namen, s['benchmark_run']['finished'], s['other_programs']),
                         ({'summary.txt', 'summary.json', 'seconds.csv', 'frames.csv', 'threads.csv', 'buffers.csv'}, True, dict(summe_kerne=1.5)))
        self.assertNotIn(b'Tagebuch', alles)
        z = protokoll.angaben(p)['benchmark']['numbers']            # die Strasse und die Tabelle im Fenster
        self.assertEqual((z['chip'], z['next'], len(z['rows']), z['rows'][0]), (45.0, 50.0, 4, [19.9, 50.0, 90]))
        r = bericht.machen(p, self.orte, '')
        self.assertEqual((r['attach'], *self.bitte(r, p)), (False, False, True))
        self.assertNotIn(p.name, r['link'])                         # MetalWatch will nur Text
        self.zip_aendern(p, lambda s, teile: s.update(speed_log={'x': 1}))      # nach "speedlog on" ist die Datei das Wichtigste
        with mock.patch.object(bericht.zeittafel, 'verweis', lambda x: ''):
            r = bericht.machen(p, self.orte, '')
        self.assertEqual((r['attach'], *self.bitte(r, p)), (True, True, False))
        self.zip_aendern(p, lambda s, teile: s.pop('speed_log'))
        self.assertIn('To repeat it: this commit (its save works until 14 Jan 2027), shaders prepared', r['text'])
        self.zip_aendern(p, lambda s, teile: s['switches'].update(WINMAC_CLOCK_START='1'))      # die Uhr im Spiel steht fest: Er laeuft nie ab
        self.assertIn('To repeat it: this commit, shaders prepared', bericht.machen(p, self.orte, '')['text'])
        self.assertIn('Limited by the graphics chip', self.auswerten(p))
        for name, bilder, fest in (('20261224-110000-000001_Hybrid_1', 400, True), ('20261224-120000-000001_Hybrid_1', 9000, False)):
            p, namen, s, alles = fahrt(name, bilder, fest)
            self.assertIn('game.log', namen)
            self.assertNotIn(b'Tagebuch', alles)
            self.assertIsNone(protokoll.angaben(p)['benchmark']['numbers'])
        r = bericht.machen(p, self.orte, 'world')
        self.assertEqual((r['attach'], *self.bitte(r, p)), (False, False, True))
        self.zip_aendern(p, lambda s, teile: s.pop('deleted_after_h'))          # in dem einer frueheren Fassung stehen noch Dateien des Spiels: Es bleibt hier
        self.assertEqual(self.bitte(bericht.machen(p, self.orte, 'world'), p), (False, False))

    def test_eigene_aenderungen_am_quelltext(self):
        """Sie haengen am Commit, und der Text verschweigt sie nicht: Mit dem Commit allein bekaeme niemand dieselben Zahlen."""
        p = Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path'])
        for stand, satz in (('abc'*4, 'To repeat it: this commit, these settings'), ('abc'*4+'-1a2b3c', 'To repeat it: this commit, with the changes of its own it ran with, these')):
            self.zip_aendern(p, lambda s, teile: s['version'].update(commit=stand))
            t = bericht.machen(p, self.orte, 'world')['text']
            self.assertIn('commit=%s source' % stand, t)
            self.assertIn(satz, t)

    def test_was_im_ergebnis_steht(self):
        """Wer am Anschlag des Spiels ankommt, liest es gleich in der ersten Zeile. Und der Skalierer des Spiels heisst so, dass ihn auch andere verstehen."""
        for ms, karte, satz in ((33.34, 29.7, '30.0 FPS on average, 30.0 in the median, the limit of the game'), (34.5, 20, '29.0 FPS on average, 29.0 in the median'),
                                (33.34*.9, 29.9, '33.3 FPS on average, 33.3 in the median')):
            self.assertEqual(bericht.ergebnis(bericht.zaehlen([(i, int(i*ms*1e6), ms, karte, ms-karte, 0, 5, 0) for i in range(7200)])), satz)
        self.assertEqual(bericht.ergebnis({}), '')
        p = Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path'])
        self.zip_aendern(p, lambda s, teile: s.update(upscaler='game'))
        self.assertIn("1920x1080, the game's own upscaler, draw", bericht.machen(p, self.orte, 'world')['text'])

    def test_m5_beschleunigungen_stehen_dabei(self):
        """Im Log nur auf M3 und M4, denn sonst gibt es die Einstellung nicht. Im Text fuer andere nur, wenn sie an ist. In aelteren Logs fehlt sie, dort war sie aus"""
        pfade = []
        for nr, (familie, wert, soll) in enumerate(((1010, 'off', None), (1009, 'off', 'off'), (1009, 'on', 'on'))):
            run = self.lauf(bilder=9000, stufe='low', name='20261224-10000%d-000001_Hybrid_1' % nr, m5_shaders=wert)
            p = run/'Start.json'
            p.write_text(json.dumps(dict(json.loads(p.read_text()), geraet=dict(GERAET, familie=familie))))
            a = protokoll.packen(run, self.orte)
            pfade.append(Path(a['path']))
            self.assertEqual(protokoll.lesen(pfade[-1])[0]['settings'].get('m5_shaders'), soll)
            self.assertEqual('M3/M4 Experimental Shader Speedup' in a['summary'], soll is not None)
            self.assertEqual('prepared shaders, HDR on but not shown, M3/M4 Experimental Shader Speedup on\n' in bericht.machen(pfade[-1], self.orte, 'world')['text'], wert == 'on')
        self.zip_aendern(pfade[1], lambda s, teile: s['settings'].pop('m5_shaders'))
        self.assertRegex(self.auswerten(*pfade[1:]), r'm5_shaders +off -> on')

    def test_fehler_der_karte_mit_grund(self):
        """Der Code einer Metal-4-Schlange heisst fuer fast alles \"timeout\". Warum, steht als Nummer hinter der 0; aeltere Bruecken schreiben sie nicht."""
        run = self.lauf(bilder=900)
        with (run/'Spiel.log').open('a') as h:
            for ende in ('0', '0 0', '0 3', '0 4', '0 4', '0 77', '0 3 1', '0 x'):          # die letzten beiden sind keine solche Zeile
                h.write('GPUCLOCK 4 901 5 0 0 5 %s\n' % ende)
        a = protokoll.packen(run, self.orte)
        s = protokoll.lesen(Path(a['path']))[0]
        self.assertEqual((s['gpu_errors'], s['gpu_error_reasons']), (6, {'submissions ignored': 2, 'hang': 1, 'reason 77': 1}))
        text = 'GPU errors 6 (submissions ignored 2, hang 1, reason 77 1)'
        self.assertIn('\n'+text+'\n', a['summary'])
        self.assertIn(text, bericht.eckdaten(s))
        # Logs von frueher: ohne Gruende, und die aeltesten ohne die Zahl
        self.assertIn('GPU errors 6', bericht.eckdaten(dict(s, gpu_error_reasons=None)))
        self.assertFalse([z for z in bericht.eckdaten({k: v for k, v in s.items() if k != 'gpu_errors'}) if z.startswith('GPU errors')])

    def test_neustarts_der_karte_zaehlt_macos(self):
        """Ein Aussetzer, von dem das Protokoll nichts weiss, faellt so auch auf. Die Zahl gilt seit dem Start des Macs und fuer alle Programme"""
        for t, soll in (('  "PerformanceStatistics" = {"recoveryCount"=7,"lastRecoveryTime"=1,"Device Utilization %"=12}', (7, 12)), ('nichts', (-1, -1))):
            with mock.patch.object(haengt.sp, 'run', lambda *_, **__: mock.Mock(stdout=t)):
                self.assertEqual((haengt.neustarts(), haengt.auslastung()), soll)
        run = self.lauf(bilder=9000)
        for vorher, nachher, soll in ((3, 5, 2), (3, 3, 0), (5, 3, None), (-1, 3, None), (3, -1, None), (None, None, None)):
            for name, n in (('Start.json', vorher), ('Ende.json', nachher)):
                d = {k: v for k, v in json.loads((run/name).read_text()).items() if k != 'karte_neustarts'}
                (run/name).write_text(json.dumps(d if n is None else dict(d, karte_neustarts=n)))
            a = protokoll.packen(run, self.orte)
            s = protokoll.lesen(Path(a['path']))[0]
            self.assertEqual(s['guard']['restarts'], soll, (vorher, nachher))
            zeilen = ['Restarts   %d of the graphics chip meanwhile, counted by macOS, other programs included' % soll] if soll else []
            self.assertEqual([[z for z in x if z.startswith('Restarts')] for x in (a['summary'].split('\n'), bericht.eckdaten(s))], [zeilen]*2)
        self.assertFalse([z for z in bericht.eckdaten(dict(s, guard={k: v for k, v in s['guard'].items() if k != 'restarts'})) if z.startswith('Restarts')])      # Logs von frueher

    def test_die_gruende_heissen_wie_in_der_bruecke(self):
        kopf = (Path(__file__).resolve().parents[2]/'metal/bridge/error-reason.h').read_text()
        self.assertEqual({int(n): name for n, name in re.findall(r'case (\d+): return "([^"]+)";', kopf)}, protokoll.GRUND)

    def test_logs_der_fassung_davor(self):
        """Sie haben die Zahlen nicht in der Zusammenfassung und keine Spalte fuer erzeugte Bilder, aber eine Zeile je Bild."""
        a = protokoll.packen(self.lauf(bilder=9000, stufe='medium', mhz=(1600, 800)), self.orte)
        p = Path(a['path'])
        neu = bericht.machen(p, self.orte, 'cell')

        def frueher(s, teile):
            del s['benchmark'], s['gpu_errors'], s['gpu_error_reasons'], s['mac']['model_id'], s['stutters']['pipeline_waits']
            teile['frames.csv'] = b'\n'.join(z.rsplit(b',', 3)[0] for z in teile['frames.csv'].split(b'\n'))
        self.zip_aendern(p, frueher)
        self.assertEqual(protokoll.angaben(p)['benchmark']['reason'], '')
        self.assertEqual(bericht.machen(p, self.orte, 'cell')['text'].split('\n')[7:9], neu['text'].split('\n')[7:9])
        self.zip_aendern(p, lambda s, teile: teile.pop('frames.csv'))
        self.assertIn('no line per frame', protokoll.angaben(p)['benchmark']['reason'])

    def test_was_keinen_gibt(self):
        kurz = protokoll.packen(self.lauf(bilder=6000), self.orte)
        self.assertIn('Too short', kurz['benchmark']['reason'])
        mit = protokoll.packen(self.lauf(bilder=9000, name='20261224-110000-000001_Hybrid_1'), self.orte)
        self.zip_aendern(mit['path'], lambda s, teile: (s.update(benchmark_run=dict(profile='x', differs=[], finished=True)), s['performance'].update(generated_frames=9)))
        self.assertIn('Frame generation was switched on', protokoll.angaben(Path(mit['path']))['benchmark']['reason'])      # der eingebaute soll ueberall gleich sein
        for a, szene in ((kurz, 'world'), (mit, 'world')):
            with self.assertRaises(ValueError):
                bericht.machen(Path(a['path']), self.orte, szene)
        # ohne Aufzeichnung je Bild reicht es auch, aber ohne Szene nicht
        leise = Path(protokoll.packen(self.lauf(bilder=9000, stufe='low', name='20261224-120000-000001_Hybrid_1'), self.orte)['path'])
        self.assertIn('native_fps=19.88', bericht.machen(leise, self.orte, 'water')['text'])
        with self.assertRaisesRegex(ValueError, 'which scene'):
            bericht.machen(leise, self.orte, '')
        self.zip_aendern(leise, lambda s, teile: s['performance'].pop('menu_seconds'))         # von einer Fassung, die Menues noch mitzaehlte: das Fenster bietet es an, also muss es gehen
        self.assertEqual(protokoll.angaben(leise)['benchmark']['reason'], '')
        self.assertIn('native_fps=19.88', bericht.machen(leise, self.orte, 'water')['text'])

    def test_formular(self):
        """Der Link fuellt jedes Feld aus und bleibt kurz genug fuer GitHub, auch nach Stunden und mit einer Notiz voller Bildchen."""
        p, stand = Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path']), 'abc'*4
        self.zip_aendern(p, lambda s, teile: s['version'].update(commit=stand))
        for notiz, ganz in (('', True), ('\u6d77'*200, False), ('\U0001f3ae'*200, False)):
            r = bericht.machen(p, self.orte, 'street', notiz)
            for wo in ('link', 'issue'):
                self.assertLessEqual(len(urllib.parse.quote(r[wo], safe='')), 6845)      # so lang war die laengste Adresse, die GitHubs Anmeldeseite noch nahm
            teile = urllib.parse.urlsplit(r['link'])
            f = {k: v[0] for k, v in urllib.parse.parse_qs(teile.query, strict_parsing=True).items()}
            self.assertEqual((teile.netloc, teile.path), ('github.com', '/metalwatch-vi/metalwatch-vi.github.io/issues/new'))
            self.assertEqual((f['template'], f['profile'], f['scene'], f['ray_tracing'], f['track'], f['fg_mode'], f['build_type']),
                             ('benchmark_report.yml', 'Xbox Series X', bericht.SZENEN['street'], bericht.STRAHLEN['on'], bericht.ART, bericht.ZWISCHEN[False], bericht.BAU[False]))
            self.assertEqual(f['title'], '[Mac Test] HybridMac on M5 Pro / 24 GB: Prologue, 19.9 native FPS')
            self.assertTrue(f['source_url'].endswith('/HybridMac (commit %s)' % stand[:7]))
            self.assertEqual(f['metrics'], '19.9 avg / 20.0 median native FPS (50.0 ms frame, 45.0 ms GPU, 1% low 12.5, p10 19.9, slowest 5s 19.9, 0 frames >100 ms), 4 min after 2 min warm-up')
            self.assertEqual(f['stability'], '4m measured / 5m total crash-free, 0 frames >100 ms, 16.0 GB peak RAM, +0.0 GB swap delta, thermal level 0, 0 GPU errors')
            self.assertIn('commit='+stand, f['notes'])
            self.assertEqual('minute    FPS' in f['notes'], ganz)
        lang = bericht.messen([(i, i*33*10**6, 33.3, 30., 3.3, 0, 8, 0) for i in range(3*108000)])
        self.assertEqual((len(lang['rows']), lang['minutes_per_row'], lang['windows']['n']), (12, 15, (3*108000-1500-3604)//151))        # 151 Bilder sind fuenf Sekunden

    # Was MetalWatchs Formular zur Auswahl stellt (.github/ISSUE_TEMPLATE/benchmark_report.yml, 28.12.2026), ohne das, was wir nie nehmen. Aendert es sich, bleibt bei jedem
    # das Feld leer: dann hier und in bericht.py nachziehen
    FORMULAR = dict(
        build_type={'Stock release / unmodified main', 'Custom build (open PRs, local patches, or custom branch)', 'Not sure'},
        track={'Hybrid - Wine (Native ARM64 CrossArch or Rosetta 2) + Direct Metal (WinMac, Florida Driving Sim, HybridMac, MacBox GDK, ZverDVD, Silica)'},
        profile={'Xbox Series S', 'Xbox Series X'},
        scene={'Built-in Port Benchmark (e.g., HybridMac 4m, WinMac 5m)', 'Menus / Intro / Cutscene (non-gameplay)', 'Prologue - Cell / Corridor (light interior)',
               'Prologue - Interior / Rooftop / Street Chase (mixed)', 'Chapter 1 - Boat & Water Sequence (GPU-heavy exterior)', 'Open World - Free Roam / Driving / City / Highway (heaviest)',
               'Automated Replay / Headless (e.g., fixed-camera / frame replay)'},
        ray_tracing={'Stock defaults / Not sure', 'Hardware Metal RT (M3+ ray queries - Full or Indoors)', 'RT / BVH Disabled (RT Off / BVH_BUILDER=0)'},
        fg_mode={'Frame Generation OFF (preferred - pure native FPS)', 'FG ON during run, reporting rendered-only native FPS (includes FG GPU cost)'})
    PFLICHT = {'project', 'source_url', 'hardware', 'track', 'profile', 'scene', 'ray_tracing', 'fg_mode', 'metrics'}

    def felder(self, link):
        return {k: v[0] for k, v in urllib.parse.parse_qs(urllib.parse.urlsplit(link).query, strict_parsing=True).items()}

    def test_die_auswahl_des_formulars(self):
        """Woertlich, sonst bleibt das Feld leer. Und jedes Pflichtfeld ist da, auch wenn der Link zu lang wird"""
        self.assertEqual(self.FORMULAR, dict(build_type=set(bericht.BAU.values()), track={bericht.ART}, profile=set(bericht.KONSOLE.values()), scene={bericht.EINGEBAUT, *bericht.SZENEN.values()},
                                             ray_tracing=set(bericht.STRAHLEN.values()), fg_mode=set(bericht.ZWISCHEN.values())))
        p = Path(protokoll.packen(self.lauf(bilder=9000), self.orte)['path'])
        s = protokoll.lesen(p)[0]
        def mit(szene='world', **mehr):
            neu = {**s, **{n: dict(s[n], **x) if isinstance(x, dict) else x for n, x in mehr.items()}}
            return self.felder(bericht.link(neu, s['benchmark'], szene, bericht.text(neu, s['benchmark'], szene, '\U0001f3ae'*200)))
        fest = dict(profile='x', save='1', differs=[], finished=True)
        for mehr, feld, soll in ((dict(version=dict(commit='')), 'build_type', 'Not sure'), (dict(version=dict(commit='abc'*4+'-0a1b2c')), 'build_type', 'Custom build (open PRs, local patches, or custom branch)'),
                                 (dict(version=dict(commit='abc'*4)), 'build_type', 'Stock release / unmodified main'), (dict(benchmark_run=fest), 'scene', 'Built-in Port Benchmark (e.g., HybridMac 4m, WinMac 5m)'),
                                 (dict(settings=dict(raytracing='off')), 'ray_tracing', 'RT / BVH Disabled (RT Off / BVH_BUILDER=0)'), (dict(guard=dict(without_rays=True)), 'ray_tracing', 'Stock defaults / Not sure'),
                                 (dict(confirmed_by_log=dict(raytracing=False)), 'ray_tracing', 'Stock defaults / Not sure'),
                                 (dict(settings=dict(frame_generation='redstone')), 'fg_mode', 'FG ON during run, reporting rendered-only native FPS (includes FG GPU cost)'),
                                 (dict(settings=dict(console='s')), 'profile', 'Xbox Series S')):
            f = mit(**mehr)
            self.assertEqual((f[feld], self.PFLICHT-{k for k, v in f.items() if v.strip()}), (soll, set()), mehr)
            self.assertEqual({k: v for k, v in f.items() if k in self.FORMULAR and v not in self.FORMULAR[k]}, {})
        # So viel, dass nicht einmal der Kopf des Textes ganz hineinpasst: Die Felder bleiben, und der Text wird von hinten kuerzer
        eng = lambda n: mock.patch.object(bericht, 'LINK_MAX', n)
        ganz = bericht.text(s, s['benchmark'], 'world')
        voll = self.felder(bericht.link(s, s['benchmark'], 'world', ganz))
        for grenze in (6800, 5500, 4700, 4000):
            with eng(grenze):
                url = bericht.link(s, s['benchmark'], 'world', ganz)
            f = self.felder(url)
            self.assertLessEqual(len(urllib.parse.quote(url, safe='')), grenze)
            self.assertEqual({k: v for k, v in f.items() if k != 'notes'}, {k: v for k, v in voll.items() if k != 'notes'})
            self.assertIn(f['notes'][:-4], voll['notes'])
            self.assertTrue(f['notes'].startswith('```text\nHybridMac') and f['notes'].endswith('\n```'))

    def test_mit_zwischenbildern(self):
        """So spielen viele, und das Formular will es so: gezaehlt nur die echten Bilder, und dass die anderen an waren, steht dabei. Auch wenn sie erst im Spiel dazukamen"""
        ohne = bericht.machen(Path(protokoll.packen(self.lauf(bilder=9000, name='20261224-100001-000001_Hybrid_1'), self.orte)['path']), self.orte, 'world')
        for nr, (art, name) in enumerate((('redstone', 'AMD Redstone'), ('on', 'Apple MetalFX'), ('off', 'switched on in the game'))):
            a = protokoll.packen(self.lauf(bilder=9000, zwischen=1, name='20261224-11000%d-000001_Hybrid_1' % nr, frame_generation=art), self.orte)
            self.assertEqual(a['benchmark']['reason'], '')
            r = bericht.machen(Path(a['path']), self.orte, 'world')
            f, zeilen = self.felder(r['link']), r['text'].split('\n')
            self.assertEqual((zeilen[0], ' | fg=ON' in r['text'], 'fg=OFF' in r['text']), (
                'HybridMac session log: rendered-only native FPS. Frame generation was ON (%s), its frames are not counted here' % name, True, False))
            self.assertIn('\nframe generation made 19.9 more frames per second in between, and that takes time on the graphics chip\n', r['text'])
            self.assertEqual((f['fg_mode'], [z for z in zeilen if 'native_fps=' in z]), (bericht.ZWISCHEN[True], [z for z in ohne['text'].split('\n') if 'native_fps=' in z]))
            self.assertEqual(f['metrics'].replace(' [FG excluded]', ''), self.felder(ohne['link'])['metrics'])
            self.assertIn(' [FG excluded]', f['metrics'])
        a = protokoll.packen(self.lauf(bilder=9000, zwischen=1, name='20261224-120000-000001_Hybrid_1', frame_generation='redstone', frame_multiplier='3'), self.orte)
        self.assertIn('Frame generation was ON (AMD Redstone 3×), its', bericht.machen(Path(a['path']), self.orte, 'world')['text'])

    def test_ausdauer(self):
        """Nur was gemessen wurde, und "crash-free" nur nach einem richtigen Ende"""
        run = self.lauf(bilder=9000, zwischen=1)
        ram = (run/'ram.tsv').read_text().split('\n')
        w = [z.split('\t') for z in ram[1:-1]]
        for i, z in enumerate(w):
            z[3], z[6] = str(2**30+min(i, 100)*2**30//200), str(2*(i == 50))          # ein GB war schon ausgelagert, ein halbes kam dazu
        (run/'ram.tsv').write_text('\n'.join([ram[0], *map('\t'.join, w)])+'\n')
        for datei, quelle in (('Start.json', 'power adapter'), ('Ende.json', 'power adapter')):
            (run/datei).write_text(json.dumps(dict(json.loads((run/datei).read_text()), strom=dict(source=quelle))))
        s = protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]
        self.assertEqual((s['memory']['swap_GB'], s['memory']['swap_delta_GB']), (1.5, .5))
        self.assertIn('\nmemory: peak_ram_gib=16.0 | 1.5 GB swap at most, +0.5 GB of it while it ran | thermal level 2 of macOS (0 = normal)\n', bericht.text(s, s['benchmark'], 'world'))
        gut = '4m measured / 5m total crash-free, 0 frames >100 ms, 16.0 GB peak RAM, +0.5 GB swap delta, thermal level 2, 0 GPU errors, AC power'
        weg = lambda d, *n: {k: v for k, v in d.items() if k not in n}
        for neu, soll in (({}, gut), (dict(ended='stopped by you'), gut), (dict(ended='quit from outside'), gut), (dict(ended='error'), gut.replace('crash-free', 'ended by an error')),
                          (dict(ended='hang', hang='x'), gut.replace('crash-free', 'ended by a hang of the graphics chip')), (dict(ended='still running or lost'), gut.replace('crash-free', 'no end in the log')),
                          (dict(guard=dict(s['guard'], dropouts_survived=3), gpu_errors=5), gut.replace('0 GPU errors', '5 GPU errors, the graphics chip stopped for a moment 3 times and the game went on')),
                          (dict(guard=dict(s['guard'], dropouts_survived=1, at_the_end=True), gpu_errors=1), gut.replace('0 GPU errors', '1 GPU errors, the graphics chip stopped for a moment 1 time, the last one right before the game was quit')),
                          (dict(left_out_MB=9), gut.replace('GPU errors', 'GPU errors in the part of the log that is left')), (dict(ended_utc=''), gut.replace(' / 5m total', ',')),
                          (dict(memory=dict(s['memory'], peak_GB=0)), '4m measured / 5m total crash-free, 0 frames >100 ms, 0 GPU errors, AC power'),
                          (dict(power=dict(start=dict(source='power adapter'), end=dict(source='battery'))), gut.replace('AC power', 'partly on battery')), (dict(power={}), gut.replace(', AC power', ''))):
            self.assertEqual(bericht.ausdauer(dict(s, **neu), s['benchmark']), soll, neu)
        # Ein Log von frueher kennt manches davon nicht: Dann fehlt es, und es steht keine 0 da
        alt = dict(weg(s, 'gpu_errors'), memory=weg(s['memory'], 'swap_delta_GB'), benchmark=weg(s['benchmark'], 'over_100_ms'))
        self.assertEqual(bericht.ausdauer(alt, alt['benchmark']), '4m measured / 5m total crash-free, 16.0 GB peak RAM, thermal level 2, AC power')
        t = bericht.text(alt, alt['benchmark'], 'world')
        self.assertNotRegex(t+bericht.link(alt, alt['benchmark'], 'world', t), 'frames >100|frames%20%3E100|gpu_errors|of it while')
        self.assertIn('\nmemory, swap and heat: not measured\n', bericht.text(dict(s, memory=dict(s['memory'], peak_GB=0)), s['benchmark'], 'world'))
        langsam = [(i, i*50*10**6, 150. if i % 50 == 0 else 100. if i % 50 == 1 else 48., 40., 1., 0, 6, 0) for i in range(8000)]
        self.assertEqual((bericht.zaehlen(langsam)['over_100_ms'], protokoll.werte(langsam)['over_100_ms']), (160, 160))        # 100 ms genau zaehlen nicht

    def test_der_mac_schlief(self):
        """Acht Stunden mit geschlossenem Deckel sind keine gespielte Zeit, und eine Uhr, die jemand zurueckstellt, macht aus einer Sitzung keine kuerzere"""
        for nr, ende in enumerate(('2026-12-24T18:05:00+00:00', '2026-12-24T09:05:00+00:00', None)):
            run = self.lauf(bilder=9000, name='20261224-10000%d-000001_Hybrid_1' % nr)
            alt = json.loads((run/'Ende.json').read_text())
            (run/'Ende.json').write_text(json.dumps(dict(alt, exit_utc=ende, exit_monotonic_ns=10**12+301*10**9) if ende else alt))        # ohne die zweite Uhr gilt die erste
            a = protokoll.packen(run, self.orte)
            s = protokoll.lesen(Path(a['path']))[0]
            self.assertEqual(bericht.ausdauer(s, s['benchmark']).split(',')[0], '4m measured / 5m total crash-free')
            self.assertIn('\nwhole session: 5 minutes, with loading and menus\n', bericht.text(s, s['benchmark'], 'world'))
            self.assertEqual(protokoll.dauer_s(s), 301 if ende else 300)
        self.assertEqual([(x['sessions'], x['seconds']) for x in s['earlier']], [(2, 602)])

    def test_im_terminal(self):
        a = protokoll.packen(self.lauf(bilder=9000), self.orte)
        r = sp.run([sys.executable, '-I', '-B', str(HIER/'bausteine.py'), str(STARTER), '--pfade', str(self.pfade), 'logs', 'report', a['name'], '--scene', 'menu',
                    '--text=- nur das Menue', '--json'], capture_output=True, text=True)
        z = json.loads(r.stdout.strip().split('\n')[-1])
        self.assertEqual((r.returncode, z['name']), (0, 'hybridmac-benchmark-20261224-100000.txt'), r.stderr)
        self.assertIn('what: - nur das Menue', z['text'])


def gputime(ab, reihe, einzeln=(), bilder=200, sekunden=10, mal=24000, spanne=.97, fehlen=0, ohne=0, gezeichnet=()):
    """Ein Fenster, wie die Bruecke es schreibt (metal-bridge.sh, "begin tafel"). ab: Sekunden; reihe, einzeln: (Art, Pruefsumme, Programme, mal je Bild, ms je Bild), gezeichnet: (Pruefsumme,
    Zeichnungen je Bild, davon mit Mesh-Programm)."""
    z = ['GPUTIME w 1 %d %d 31 %d %d' % (ab*1e9, (ab+sekunden)*1e9, fehlen, ohne)]
    for was, n, zeilen in (('p', bilder, reihe), ('e', bilder//31, einzeln)):
        if zeilen:
            ms = sum(x[4] for x in zeilen)*n
            z.append('GPUTIME %s %d %d %d %d %d 0 %d' % (was, n, 5*n, ms/spanne*1000, ms*mal, ms*mal, len(zeilen)))
            z += ['GPUTIME +'+''.join(' %s:%016x:%d:%d:%d' % (a, wer, k, oft*n, x*n*mal) for a, wer, k, oft, x in zeilen[i:i+50]) for i in range(0, len(zeilen), 50)]
            z += ['GPUTIME m'+''.join(' %016x:%d:%d' % (wer, m*n, mesh*n) for wer, m, mesh in gezeichnet)]*bool(gezeichnet and was == 'p')
    return '\n'.join(z+['GPUTIME z\n'])


class Zeittafel(MitLauf):
    """`speedlog on`: Aus den Zeilen der Bruecke wird eine Tafel im Paket (zeittafel.py). Wie die Bruecke rechnet, prueft tools/macos/tests/speed-log.sh."""
    RECHNET, ZEICHNET, EFFEKT = 0xb077 << 48 | 1, 0x1234 << 48, 0xeffe << 48 | 1        # erfundene Pruefsummen
    REIHE = [('c', RECHNET, 230, 1, 12.), ('d', ZEICHNET, 40, 3, 9.), ('d', EFFEKT, 1, 1, 1.), ('s', 0, 0, 1, 2.), ('k', 0, 0, 16, .5), ('u', 0, 1, 1, 1.5)]
    EINZELN = [('c', (0xb077 << 48 | 1)+(i << 36), 1, 1, 20/(i+1)) for i in range(100)]+[('d', ZEICHNET, 40, 3, 9.)]

    def paket(self, zeilen, bilder=6100, fest=True, schalter=umgebung.SPEEDLOG, name='20261224-100000-000001_Hybrid_1', **mehr):
        run = self.lauf(bilder=bilder, menge=6, name=name, **mehr)
        for datei, neu in (('Start.json', dict(benchmark=dict(profile='s', differs=[])) if fest else {}), ('env.json', schalter)):
            (run/datei).write_text(json.dumps(dict(json.loads((run/datei).read_text()), **neu)))
        with (run/'Spiel.log').open('a') as h:
            h.write(zeilen)
        a = protokoll.packen(run, self.orte)
        with zipfile.ZipFile(a['path']) as z:
            teile = {n: z.read(n).decode() for n in z.namelist()}
        return a, json.loads(teile['summary.json']), teile

    def test_eine_fahrt(self):
        """Der Benchmark beginnt 60 s nach dem Laden (hier bei 1000 s) und dauert 240 s. Was davor und danach war, zaehlt nicht, und ein Ausreisser in einem Fenster auch nicht"""
        anders = [(a, wer, k, oft, 9*ms) for a, wer, k, oft, ms in self.REIHE]
        zeilen = ''.join(gputime(1000+s, anders if s < 60 or s > 290 or s == 110 else self.REIHE, self.EINZELN, fehlen=s == 120, ohne=2*(s == 130)) for s in range(0, 300, 10))
        a, s, teile = self.paket(zeilen)
        self.assertTrue(s['benchmark_run']['finished'])
        self.assertNotIn('game.log', teile)
        t = teile[zeittafel.DATEI]
        self.assertEqual(s['speed_log'], dict(windows=24, passes_ms=26., covered_pct=57))
        for satz in ('Measured  the 4 minutes of the benchmark: 24 windows of ten seconds, 4800 frames pass by pass, 144 program by program', 'macOS %s' % GERAET['macos'], str(GERAET['chip']),
                     '%s GPU cores' % GERAET['gpu_kerne'], '1280x720 -> 1920x1080, FSR 4', 'The graphics chip is busy for 45.3 ms a frame. The passes below are 26.0 ms, 57 % of that',
                     'By kind: draw 10.0, compute 12.0, ray tracing structures 2.0, copy 0.5, upscaling 1.5 ms.', 'Without a time: 1 passes and 2 orders.', 'from every 31st frame',
                     'To compare compute with another Mac, take its sum above and part 2.'):
            self.assertIn(satz, t)
        zeile = re.compile(r'(?m)^ *(\d+)  (.{22})  (\S+) +([\d.]+) +([\d.]+) % +([\d.]+) +(\S+)$')
        eins, zwei = t.split('\n2. ')
        acht = lambda wer: ('%016x' % wer)[:8]
        self.assertEqual([(x[1].strip(), *x[2:]) for x in zeile.findall(eins)],
                         [('compute', acht(self.RECHNET), '12.000', '46.2', '1.00', '230'), ('draw', acht(self.ZEICHNET), '9.000', '34.6', '3.00', '40'), ('ray tracing structures', '-', '2.000', '7.7', '1.00', '-'),
                          ('upscaling', '-', '1.500', '5.8', '1.00', '1'), ('draw, one effect', acht(self.EFFEKT), '1.000', '3.8', '1.00', '1'), ('copy', '-', '0.500', '1.9', '16.00', '-')])
        self.assertRegex(eins, r'the other 0 +0\.000 +0\.0 %\n +all passes +26\.000 +100\.0 %')
        einzeln = zeile.findall(zwei)
        self.assertEqual((len(einzeln), einzeln[0][1:4], einzeln[-1][0]), (40, ('compute               ', acht(self.RECHNET), '20.000'), '40'))     # hier zaehlt nur, was rechnet
        rest, alle = (float(re.search(was+r' +([\d.]+)', zwei)[1]) for was in ('the other 60', 'all programs'))
        self.assertAlmostEqual(alle, sum(20/i for i in range(1, 101)), 2)
        self.assertAlmostEqual(rest, sum(20/i for i in range(41, 101)), 1)
        # Der Verweis in Zusammenfassung und Bericht, mit dem Hinweis, dass die Bilder je Sekunde darunter leiden
        self.assertIn('Speed log  on, it costs roughly 3 ms a frame (calculated); gpu-times.txt in the log file has the table\n', teile['summary.txt'])
        text = bericht.machen(Path(a['path']), self.orte, '')['text']
        self.assertIn('\nspeed log: on, it costs roughly 3 ms a frame (calculated), so this Mac is faster without it; gpu-times.txt in the log file has the table\n', text)
        self.assertNotIn('ang log', text+teile['summary.txt'])
        self.assertNotIn('winmac', text.lower())
        self.auswerten(a['path'])
        self.assertIn('Speed log  on', protokoll.notiz_dazu(Path(a['path']), self.orte, 'Es ruckelt')['summary'])       # auch nachdem jemand etwas dazuschrieb
        with zipfile.ZipFile(a['path']) as z:
            self.assertEqual(z.read(zeittafel.DATEI).decode(), t)

    def test_wie_viel_gezeichnet_wird(self):
        """Je Durchgang und zusammen, mit dem Anteil der Mesh-Programme. Eine Bruecke von davor sagt es nicht, dann sieht die Tafel aus wie bisher. Und ein Starter von davor laesst
        die Zeile aus: Er liest nur Arten, die er kennt."""
        def tafel(gezeichnet, name):
            zeilen = ''.join(gputime(1000+s, self.REIHE, self.EINZELN, gezeichnet=() if s == 130 else gezeichnet) for s in range(0, 300, 10))      # ein Fenster ohne: zaehlt dafuer nicht
            return self.paket(zeilen, name=name)[2][zeittafel.DATEI]
        neu = tafel(((self.ZEICHNET, 4000, 3600), (self.EFFEKT, 1, 0)), '20261224-100001-000001_Hybrid_1')
        self.assertIn('\nDraws: 4001 a frame, 3600 of them with a mesh program (90 %).\n', neu)
        kopf = next(z for z in neu.splitlines() if z.startswith(' no '))
        self.assertTrue(kopf.endswith('programs  draws a frame  mesh'), kopf)
        reihen = [z.split() for z in neu.split('\n2. ')[0].splitlines() if re.match(r' *\d+  \w', z)]
        self.assertEqual({(z[1], *z[-3:]) if z[-1] == '-' else (z[1], *z[-4:]) for z in reihen},
                         {('compute', '230', '-', '-'), ('draw', '40', '4000', '90', '%'), ('ray', '-', '-', '-'), ('upscaling', '1', '-', '-'), ('draw,', '1', '1.0', '0', '%'), ('copy', '-', '-', '-')})
        self.assertNotIn('draws a frame', neu.split('\n2. ')[1])
        alt = tafel((), '20261224-100002-000001_Hybrid_1')
        self.assertFalse('Draws' in alt or 'draws a frame' in alt)
        eigene = lambda t: [z for z in t.split('\n2. ')[0].splitlines() if re.match(r' *\d+  \w', z)]
        self.assertEqual([len(eigene(x)) for x in (alt, neu)], [6, 6])
        self.assertTrue(all(b.startswith(a) for a, b in zip(eigene(alt), eigene(neu))))

    def test_nur_eigene_namen(self):
        """In der Tafel steht unter den Zahlen kein Wort, das nicht von uns ist, und keine ganze Pruefsumme. Die Zeilen der Bruecke kommen in keine Datei des Pakets"""
        zeilen = ''.join(gputime(1000+s, self.REIHE, self.EINZELN) for s in range(0, 300, 10))
        _, s, teile = self.paket(zeilen, fest=False)
        self.assertIn('game.log', teile)
        self.assertFalse([n for n, x in teile.items() if 'GPUTIME' in x or '%016x' % self.RECHNET in x])
        tafel = re.findall(r'(?m)^ *\d+  .*$', teile[zeittafel.DATEI])
        self.assertEqual({w for z in tafel for w in re.findall(r'[A-Za-z]{2,}', re.sub(r'\b[0-9a-f]{8}\b', '', z))}, set(' '.join(zeittafel.ART.values()).split())|{'one', 'effect'})
        self.assertIn('Measured  the session from 2 minutes after the world was loaded: ', teile[zeittafel.DATEI])
        self.assertLess(len(teile[zeittafel.DATEI]), 10000)

    def test_wenn_etwas_fehlt(self):
        """Abgeschnitten, ohne Zeiten, zu kurz, von einer anderen Bruecke: Das Paket gibt es immer, und statt einer Tafel steht da, warum es keine gibt"""
        eins, zwei = gputime(1100, self.REIHE), gputime(1110, self.EINZELN)
        halb = zwei[:len(zwei)//2]
        nr = iter(range(100))
        def lauf(zeilen, schalter=umgebung.SPEEDLOG):
            _, s, teile = self.paket(zeilen, schalter=schalter, stufe='low', name='20261224-1000%02d-000001_Hybrid_1' % next(nr))
            self.assertEqual(zeittafel.DATEI in teile, 'windows' in s.get('speed_log', {}))
            return s.get('speed_log')
        self.assertEqual(lauf(eins+halb)['windows'], 1)                                          # das Spiel ging aus, waehrend sie schrieb
        self.assertEqual(lauf(eins+halb+'\n%s 3.0 MB were left out here\n' % rohlog.LUECKE.decode()+zwei[len(zwei)//2:])['windows'], 1)
        self.assertEqual(lauf(eins+halb+'\n'+gputime(1120, self.REIHE))['windows'], 2)                 # danach geht es weiter
        self.assertEqual(lauf(eins+re.sub(r'(?m)^GPUTIME \+.*\n', '', zwei, count=1))['windows'], 1)      # eine Zeile fehlt darin
        self.assertIn('wrote no times', lauf('')['why'])
        self.assertIn('no ten seconds', lauf(halb+'\nGPUTIME z\n')['why'])
        self.assertIn('no ten seconds', lauf(gputime(1010, self.REIHE))['why'])                    # vor dem Benchmark
        self.assertIn('no ten seconds', lauf(eins.replace('GPUTIME w 1', 'GPUTIME w 2'))['why'])   # eine spaetere Fassung der Zeilen
        self.assertIsNone(lauf(eins, umgebung.HANGLOG))
        self.assertIsNone(lauf('', {}))

    def test_wie_gerechnet_wird(self):
        """Das Bild nach einem fein gemessenen traegt dessen Zeit und zaehlt nicht dafuer, wie lange die Karte beschaeftigt ist. Zaehlen die Marken eines Chips in einem anderen Takt,
        rechnet die Tafel ihn aus und sagt es. Und von einer sehr langen Sitzung bleibt die letzte Stunde"""
        bilder = [(i, int((1000+i*.05)*1e9), 50., 99. if (i-1) % 31 == 0 else 40., 0., 0, 8, 0) for i in range(1, 400)]
        def rechnen(zeilen, bilder=bilder):
            s = zeittafel.Sammler()
            for z in zeilen.encode().splitlines(keepends=True):
                s.zeile(z)
            return zeittafel.rechnen(s, bilder)
        t = rechnen(gputime(1000, self.REIHE))
        self.assertEqual((t['voll_ms'], t['uhr'], round(t['summe_ms'], 6)), (40, 0, 26))
        # Dieselbe Arbeit, anders in Auftraege geschnitten: Die Zeilen sind andere, die Summe der Art und der zweite Teil sind dieselben
        geschnitten = [('c', self.RECHNET, 100, 1, 5.), ('c', self.RECHNET+(1 << 40), 130, 1, 7.), *self.REIHE[1:]]
        a, b = (rechnen(gputime(1000, reihe, self.EINZELN)) for reihe in (self.REIHE, geschnitten))
        self.assertEqual([len(x['durchgaenge']) for x in (a, b)], [6, 7])
        self.assertEqual(*((round(x['arten']['c'], 6), round(x['summe_ms'], 6), x['programme'], x['summe_einzeln_ms']) for x in (a, b)))
        t = rechnen(gputime(1000, self.REIHE, mal=10**6, spanne=1.))
        self.assertEqual((round(t['uhr']), round(t['summe_ms'], 1)), (1000, 26))
        s, viele = zeittafel.Sammler(), [z.encode() for z in gputime(0, self.EINZELN).splitlines(keepends=True)]
        for i in range(1200):
            for z in viele:
                s.zeile(z.replace(b'w 1 0 10000000000', b'w 1 %d %d' % (i*10**10, (i+1)*10**10)))
        self.assertEqual((len(s.fenster), zeittafel.lesen(s.fenster[0])['ab'], zeittafel.lesen(s.fenster[-1])['bis']), (zeittafel.FENSTER, 840*10**10, 1200*10**10))
        self.assertLess(sum(map(len, s.fenster)), 5*2**20)
        self.assertEqual(zeittafel.rechnen(s, [(i, i*10**10, 0., 0., 0., 0, 8, 0) for i in range(1201)])['wo'], 'the last 60 minutes of the session')      # und das sagt sie auch
        self.assertEqual(rechnen(gputime(0, [('d', 5 << 32, 1, 1, 0.)]), [])['summe_ms'], 0)       # alles null: keine Teilung durch null


class LangeSitzung(MitLauf):
    """Das rohe Protokoll darf waehrend des Spiels nicht ueber seine Grenze wachsen. Hier mit einer kleinen Grenze."""

    def setUp(self):
        super().setUp()
        for name, wert in (('HOECHSTENS', 2*2**20), ('KOPF', 2**19), ('ENDE', 2**19)):
            self.addCleanup(setattr, rohlog, name, getattr(rohlog, name))
            setattr(rohlog, name, wert)

    def test_grenze(self):
        self.doCleanups()       # die echten Werte
        self.assertLessEqual(rohlog.HOECHSTENS, 200*2**20)
        self.assertLess(rohlog.KOPF+rohlog.ENDE, rohlog.HOECHSTENS)

    def test_neben_einem_schreibenden_programm(self):
        p = self.w/'Spiel.log'
        schreiber = 'import sys, time\nfor i in range(200000):\n    sys.stdout.write("Zeile %07d %s\\n" % (i, "x"*40))\n    i % 2000 or time.sleep(.01)\n'
        with p.open('xb') as h:
            job = sp.Popen([sys.executable, '-I', '-S', '-c', schreiber], stdout=h)
        gekuerzt, groesste = 0, 0
        while job.poll() is None:
            gekuerzt += rohlog.kuerzen(p)
            groesste = max(groesste, p.stat().st_blocks*512)
            time.sleep(.02)
        self.assertEqual((job.returncode, p.stat().st_size), (0, 200000*55))
        self.assertGreater(gekuerzt, 1)
        self.assertLess(groesste, 6*2**20)
        weg = rohlog.glaetten(p)
        zeilen = p.read_bytes().split(b'\n')
        self.assertLess(p.stat().st_size, 6*2**20)
        self.assertGreater(weg, 4*2**20)
        schnitt = [i for i, z in enumerate(zeilen) if z.startswith(rohlog.LUECKE)]
        self.assertEqual(len(schnitt), 1)
        davor, danach = zeilen[:schnitt[0]-1], zeilen[schnitt[0]+1:-1]      # davor ist die letzte Zeile angeschnitten
        nummern = lambda z: [int(x.split()[1]) for x in z]
        self.assertEqual(nummern(davor), list(range(len(davor))))
        self.assertEqual(nummern(danach), list(range(200000-len(danach), 200000)))
        self.assertEqual(rohlog.glaetten(p), 0)         # jetzt ist es eine gewoehnliche Datei

    def test_was_in_den_speicher_zurueckkam(self):
        """monitor.py zaehlt es seit jeher, aber im Protokoll fehlte es. Je Sekunde, was dazukam, und zwar hinten: Wer die Spalten nach ihrer Stelle liest, liest weiter dasselbe. Ein
        Lauf ohne diese Zaehler hat dort leere Felder"""
        run = self.lauf(bilder=600)
        lesen = lambda: [dict(zip(protokoll.SEKUNDEN, z)) for z in protokoll.sekunden(run, [], 10**12)]
        self.assertEqual({(z['game_page_ins'], z['decompressed_MB'], z['swapped_in_MB']) for z in lesen()}, {('', '', '')})
        vorher = [list(z.values())[:-3] for z in lesen()]
        kopf, *zeilen = (run/'ram.tsv').read_text().splitlines()
        zaehler = [(7, 5*2**20, 2**30), (7, 8*2**20, 2**30), (107, 8*2**20, 2**30+3*2**19), (3, 9*2**20, 2**30+3*2**19)]        # zuletzt laeuft einer rueckwaerts: Das waere ein anderer Prozess
        self.assertGreater(len(zeilen), len(zaehler))
        (run/'ram.tsv').write_text('\n'.join([kopf+'\tpageins\tdecompressed_B\tswapin_B', *('%s\t%d\t%d\t%d' % (z, *zaehler[min(i, 3)]) for i, z in enumerate(zeilen))])+'\n')
        self.assertEqual([(z['game_page_ins'], z['decompressed_MB'], z['swapped_in_MB']) for z in lesen()][:4], [('', '', ''), (0, 3, 0), (100, 0, 1.5), (0, 1, 0)])
        self.assertEqual([list(z.values())[:-3] for z in lesen()], vorher)
        self.assertEqual(protokoll.SEKUNDEN[-4:], ['generated_fps', 'game_page_ins', 'decompressed_MB', 'swapped_in_MB'])
        self.assertTrue({'pageins', 'decompressed_B', 'swapin_B'} <= {*monitor.SPALTEN})

    @staticmethod
    def packt_aus(run, wann, druck=1, voll=0):
        """ram.tsv dazu: In den Sekunden `wann` packte macOS 2.500 MB aus, sonst 900. Beim Start meldete es `druck`, und so viele GB waren schon zusammengepresst und ausgelagert"""
        kopf, *zeilen = (run/'ram.tsv').read_text().splitlines()
        n, aus = 7*2**30, []
        for i, z in enumerate(zeilen):
            n += (2500 if i in wann else 900)*2**20
            w = z.split('\t')
            if not i:
                w[3:6] = str(int(voll*2**29)), str(voll*2**30), str(druck)
            aus.append('\t'.join([*w, str(n)]))
        (run/'ram.tsv').write_text('\n'.join([kopf+'\tdecompressed_B', *aus])+'\n')

    def test_ob_der_speicher_des_macs_reichte(self):
        """Mit dem Update vom 29.12.2026 lief es auf einem M4 mit 16 GB viel langsamer, schrieb ein Spieler. Es lag nicht daran: Schon vor dem Start hatten andere Programme den Speicher gefuellt"""
        run = self.lauf(bilder=6000)          # 5 Minuten mit 20 Bildern je Sekunde, davon knapp 4 in der Welt
        packen = lambda: protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[:2]
        s, text = packen()
        self.assertEqual((s['memory']['short'], 'Memory of the Mac' in text), ({}, False))                      # ein Log von frueher misst es nicht
        ram = (run/'ram.tsv').read_text()
        lange = range(100, 200)
        for wann, langsam in ((range(0), True), (range(100, 150), True), (lange, False)):       # genug Speicher; zu kurz; und auspacken, ohne dass das Spiel davon langsamer wurde
            (run/'ram.tsv').write_text(ram)
            self.packt_aus(run, wann, 2, 6)
            self.assertEqual(packen()[0]['memory']['short'], {}, wann)
        # Dieselben 100 Sekunden, in denen es halb so schnell lief: jedes zweite Bild fehlt
        zeilen, t0 = (run/'Spiel.log').read_text().splitlines(True), 10**12
        def da(z):
            w = z.split()
            return not (z.startswith('GPUCLOCK') and 100 <= (int(w[-2])-t0)/1e9 < 200 and int(w[2]) % 2)
        (run/'Spiel.log').write_text(''.join(filter(da, zeilen)))
        for druck, voll, dazu in ((2, 6, '. Other programs had filled it before the game started: 6.0 GB compressed, 3.0 GB moved to the disk'), (2, 1, '. Other programs had filled it before the game started: 1.0 GB compressed, 0.5 GB moved to the disk'),
                                  (1, 6, '. Other programs had filled it before the game started: 6.0 GB compressed, 3.0 GB moved to the disk'), (1, 1, '')):
            (run/'ram.tsv').write_text(ram)
            self.packt_aus(run, lange, druck, voll)
            s, text = packen()
            w = s['memory']['short']
            self.assertEqual((w['full_at_start'], w['compressed_at_start_GB'], w['swap_at_start_GB']), (bool(dazu), voll, voll/2))
            self.assertTrue(95 <= w['seconds'] <= 105 and 220 <= w['world_seconds'] <= 230 and 9 <= w['fps'] <= 11 and 19 <= w['other_fps'] <= 21, w)
            satz = 'ran short: for 2 of 4 minutes macOS had to make room all the time, and the game ran at %.1f FPS then, at %.1f in the rest%s' % (w['fps'], w['other_fps'], dazu)
            self.assertIn('\nMemory of the Mac '+satz+'\n', text)
            self.assertIn('           of the Mac '+satz, protokoll.bericht.eckdaten(s))
        # War er die ganze Zeit voll, gibt es nichts zum Vergleichen, und gesagt wird es erst recht. So ging es einem Spieler am 30.12.2026: 5 Bilder je Sekunde, und der Mac meldete beim Start keinen Mangel,
        # obwohl andere Programme schon 7 von 16 GB hatten weglegen muessen
        for voll, dazu in ((4, '. Other programs had filled it before the game started: 4.0 GB compressed, 2.0 GB moved to the disk'), (1, '')):
            (run/'ram.tsv').write_text(ram)
            self.packt_aus(run, range(1000), 1, voll)
            s, text = packen()
            w = s['memory']['short']
            self.assertEqual((w['other_fps'], w['full_at_start']), (None, voll == 4), s['mac'])
            satz = 'ran short: for 4 of 4 minutes macOS had to make room all the time, and the game ran at %.1f FPS then%s' % (w['fps'], dazu)
            self.assertIn('\nMemory of the Mac '+satz+'\n', text)
            self.assertIn('           of the Mac '+satz, protokoll.bericht.eckdaten(s))

    def test_wer_den_speicher_beim_start_belegte(self):
        """Das Protokoll sagt, wie viel davon Browser, andere Apps, macOS und Windows-Programme hatten, auch gepresst. Mit Namen steht dort nur, was zu macOS gehoert"""
        ps = '''    1 /sbin/launchd
  424 /System/Library/PrivateFrameworks/SkyLight.framework/Resources/WindowServer
  700 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome
  701 /Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/1/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)
  702 /System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent
  703 /Users/someone/Applications/Secret Diary.app/Contents/MacOS/Secret Diary
  704 /Users/someone/bin/private-tool
  705 /Users/someone/WinMac-Hybrid/target/wine-cx/bin/wine
'''
        top = '''Processes: 700 total, 3 running, 697 sleeping, 4000 threads
PhysMem: 15G used (3G wired, 5G compressor), 100M unused.

PID    MEM    CMPRS
0      1024M  0B
1      16M    8192K
424    1536M  512M+
700    1024M  512M
701    3G     2048M-
702    512M   512M
703    2048M  1024M
704    256M   0B
705*   8G     6G
999    64M    0B
'''
        sagt = lambda *b, zeit=8: ps if b[0] == '/bin/ps' else top if b[0] == '/usr/bin/top' else ''
        with mock.patch.object(nebenbei, 'ausgabe', sagt), mock.patch.object(nebenbei.Fremdlast, 'pruefung_holen'), mock.patch.object(nebenbei.wache, 'sagen'):
            hat = nebenbei.belegt()
            self.assertEqual((hat['browsers', 'Google Chrome'], hat['apps', 'Secret Diary'], hat['Windows programs', 'wine']), ([4, 2.5], [2, 1], [8, 6]))        # mit dem, was gepresst ist, und alle Teile einer App zusammen
            fremd = nebenbei.Fremdlast().ergebnis()
        kurz = fremd['memory']
        self.assertEqual(kurz, dict(kinds={
            'Windows programs': dict(GB=8., compressed_GB=6., largest_GB=8.), 'browsers': dict(GB=4.5, compressed_GB=3., largest_GB=4.), 'macOS': dict(GB=2.5, compressed_GB=.5, largest_GB=1.5),
            'apps': dict(GB=2., compressed_GB=1., largest_GB=2.), 'others': dict(GB=.3, compressed_GB=0., largest_GB=.2)}, macos=dict(WindowServer=1.5, kernel_task=1.)))
        with mock.patch.object(nebenbei, 'ausgabe', lambda *b, zeit=8: ''):
            self.assertEqual((nebenbei.belegt(), nebenbei.belegt_kurz({}), speicher.halter_text({}), speicher.halter_text(None)), ({}, {}, '', ''))
        run = self.lauf(bilder=900)
        start = json.loads((run/'Start.json').read_text(encoding='utf-8'))
        (run/'Start.json').write_text(json.dumps(dict(start, fremdlast=dict(fremd, programme={'Secret Diary': 2.}))), encoding='utf-8')
        ziel = Path(protokoll.packen(run, self.orte)['path'])
        s, text = protokoll.lesen(ziel)[:2]
        self.assertEqual(s['other_programs']['memory'], kurz)
        self.assertIn('\nMemory of the Mac: at the start other programs held 17.3 GB, 10.5 GB of it compressed or on the disk: Windows programs 8.0 GB, browsers 4.5 GB (the largest 4.0), '
                      'macOS 2.5 GB (WindowServer 1.5, kernel_task 1.0), apps 2.0 GB, others 0.3 GB (the largest 0.2)\n', text)
        with zipfile.ZipFile(ziel) as z:
            alles = b''.join(map(z.read, z.namelist()))
        for name in (b'Diary', b'private-tool', b'Chrome'):
            self.assertNotIn(name, alles)

    def test_die_zahlen_bleiben_richtig(self):
        run = self.lauf(bilder=20000)
        self.assertTrue(rohlog.kuerzen(run/'Spiel.log'))
        a = protokoll.packen(run, self.orte)
        with zipfile.ZipFile(a['path']) as z:
            s, text = json.loads(z.read('summary.json')), z.read('game.log')
            bilder = list(csv.DictReader(io.StringIO(z.read('frames.csv').decode())))
            sek = list(csv.DictReader(io.StringIO(z.read('seconds.csv').decode())))
        self.assertGreater(s['left_out_MB'], .5)
        self.assertIn('were left out', a['summary'])
        self.assertIn(rohlog.LUECKE, text)
        self.assertLess(max(float(b['interval_ms']) for b in bilder), 90)       # die Luecke ist kein Ruckler
        self.assertAlmostEqual(s['performance']['average_fps'], 1000/50.3, 1)
        self.assertAlmostEqual(nachher.bildrate(run/'Spiel.log')['fps'], 1000/50.3, 1)
        leer = [i for i, z in enumerate(sek) if z['fps'] == '']
        self.assertEqual(leer, list(range(leer[0], leer[-1]+1)))                # ein Stueck am Stueck
        self.assertFalse([z for z in sek[2:-2] if z['fps'] not in ('',) and float(z['fps']) < 10])
        self.assertTrue(all(z['memory_GB'] for z in sek))
        p, vorher = run/'Spiel.log', nachher.bildrate(run/'Spiel.log')
        p.write_bytes(p.read_bytes().replace(rohlog.LUECKE, rohlog.LUECKEN[1]))     # dieselbe Fahrt, aufgezeichnet von einer Fassung vor dem neuen Namen
        self.assertEqual(nachher.bildrate(p), vorher)
        with zipfile.ZipFile(protokoll.packen(run, self.orte)['path']) as z:
            alt = json.loads(z.read('summary.json'))
        self.assertEqual((alt['left_out_MB'], alt['performance']), (s['left_out_MB'], s['performance']))


    def wild(self, bilder, saat):
        """Ein rohes Protokoll, in dem alles vorkommt, was eine Grenze zwischen zwei Stuecken schwierig macht: Auftraege, die ueber das Ende ihres Bildes hinaus rechnen, verlorene mit und
        ohne Zeit, verlorene Bilder, Menues, Zwischenbilder, MetalFX, eine zerrissene Zeile und dazwischen alles, was sonst jemand liest"""
        z, r, t, uhr = [], random.Random(saat), 10**12, dt.datetime(2026, 12, 24, 10)
        for i in range(1, bilder+1):
            von, t = t, t+r.randrange(25, 60)*10**6+r.randrange(10**6)
            menge, teile = (3 if i % 1000 < 80 else r.randrange(8, 20)), []
            for k in range(menge):
                an = von+(t-von)*k//menge+r.randrange(9)
                bis = an+r.randrange((t-von)//menge*(3 if r.random() < .1 else 1))+1
                wie = '1' if r.random() > .004 else '0 %d' % r.choice((0, 3, 4))
                teile.append((bis, 'GPUCLOCK %s %d %d %d %d %d %s\n' % (r.choice('4ib'), i+(k == menge-1 and r.random() < .2), an-r.randrange(10**6), an if wie[-1] != '4' else 0, bis if wie[-1] != '4' else 0, bis+9, wie)))
            teile += [(t-10**6, 'GPUCLOCK mfx %d %d %d %d %d\n' % (i, von, t-3*10**6, t-10**6, t))]*(r.random() < .5)
            teile += [(t-9000, 'GPUCLOCK g %d %d %d %d %d %d\n' % (i, von, t-10**6, t-9000, t, r.random() > .01))]*(i % 5000 > 900)
            teile += [(t, 'GPUCLOCK p %d %d %d %d %d %s\n' % (i, t-3*10**6, t-10**6, t, t+9, '1' if r.random() > .004 else '0 3'))]
            z += [x for _, x in sorted(teile, key=lambda x: x[0]+r.randrange(2*10**5))]
            zeit = (uhr+dt.timedelta(microseconds=(t-10**12)/1e3)).strftime('%Y-%m-%dT%H:%M:%S.%fZ')
            if t-von > 50*10**6:
                z.append(zeit+'  WARN winmac_gpu::metal: metal hitch: lange frame=%d ms=%d guard_wait_ms=1 submit_ms=2 gpu_ms=%d upload_ms=%d new_pipelines=[0, %d]\n' % (
                    i, (t-von)//10**6, r.randrange(60), r.randrange(30), r.random() < .1))
            if i % 100 == 0:
                z.append('winmac_metal: frame generation (5 s): 9 made; planned: 9 of 99, off by 1 ms, which waited for the window %d times; 3 real ones alone\n' % r.randrange(150))
                z.append(zeit+'  INFO winmac_hle::modules::audio_watch: audio watch: 5.00 s; mixer 187.5 blocks/s, %d missing, longest gap %d.5, late(12/16/24) 0/%d/0\n' % (
                    r.randrange(9), r.randrange(40), r.randrange(3)))
                z.append(zeit+'  INFO winmac_gpu::pipeline: shader translated hash=1 cached=false\n')
                z.append(zeit+'  WARN winmac_gpu::x: etwas %s n=%d\n' % (r.choice('abc')*3, i))
                z.append('fertig: 9 %%\rGPUCLOCK p %d %d %d %d %d 1\n' % (i, t-9, t-8, t+7, t+9))         # ein \r macht keine neue Zeile
            if i % 700 == 0:
                z.append('settings       menu: anti_lag on -> off, at once; default on\n')
                z += ['[winmac-hang] order of submission %d (main queue, kind 4) ended with error 1, inner 3, hang: it began on the GPU 0.10 ms after it was handed over and ended 137.72 ms later; reported\n' % i,
                      '[winmac-hang] order of submission %d (main queue) in words: 14 drawing passes with 26 calls\n' % i,
                      '[winmac-hang] order of submission %d (main queue): every pass had ended: all 25 have the mark at their end\n' % i]
            if i == bilder//2:
                z += [zeit+'  INFO winmac_gpu::frame: frame interval raised interval=8.333ms\n', 'GPUCLOCK 4 77 12\n']
        return ''.join(z).encode()

    def spielen(self, roh, saat, stop=1.):
        """Das Spiel schreibt, der Starter raeumt daneben auf, bis zum Anteil `stop`. Danach ist er tot, und das Spiel schreibt allein weiter"""
        run = self.w/('lauf%d' % saat)
        run.mkdir()
        p, r, i = run/'Spiel.log', random.Random(saat), 0
        p.touch()
        raffer = mitte.Raffer(p)
        with p.open('ab', buffering=0) as h:
            while i < len(roh):
                k = r.randrange(1000, 2**19)
                h.write(roh[i:i+k])
                i += k
                if i < stop*len(roh):
                    rohlog.kuerzen(p, raffer)
        raffer.close()
        self.assertTrue(raffer.heil)
        return p

    def lesen(self, p):
        d = protokoll.protokoll_lesen(p, self.w/'text', lambda x: x, (10**9, 10**9))
        d['zeiten'] = None
        return dict(d, text=(self.w/'text').read_bytes(), bildrate=nachher.bildrate(p))

    def test_keine_zahl_ist_eine_andere(self):
        """Dieselbe Sitzung, einmal ganz auf der Platte und einmal so, wie sie wirklich dort liegt: jedes Bild, jeder Fehler, jede Zeile. Auch wenn der Starter unterwegs starb"""
        for name, wert in (('HOECHSTENS', 3*2**20), ('KOPF', 2**20)):
            setattr(rohlog, name, wert)
        roh = self.wild(9000, 1)
        ganz = self.w/'ganz.log'
        ganz.write_bytes(roh)
        soll = self.lesen(ganz)
        self.assertGreater(soll['fehler'], 200)
        self.assertGreater(len(roh), 3*rohlog.HOECHSTENS)
        for saat, stop in ((1, 1.), (2, 1.), (3, .6)):
            with self.subTest(saat):
                p = self.spielen(roh, saat, stop)
                self.assertLess(p.stat().st_blocks*512, .7*len(roh))
                self.assertEqual(rohlog.glaetten(p), 0)
                self.assertFalse(mitte.neben(p).exists())
                self.assertLess(p.stat().st_size, .7*len(roh))
                ist = self.lesen(p)
                von, bis = ist.pop('aus_der_mitte')
                self.assertGreater(bis-von, 2000)
                # Ein Zwischenbild an der Grenze zaehlt bildrate() nach seiner Zeile und die Mitte nach seiner Zeit, und die andere Grenze gilt ein paar Bilder frueher oder spaeter
                self.assertAlmostEqual(ist['bildrate'].pop('erzeugt'), soll['bildrate']['erzeugt'], delta=3)
                self.assertAlmostEqual(ist['bildrate'].pop('erzeugt_fps'), soll['bildrate']['erzeugt_fps'], 1)
                self.assertAlmostEqual(ist.pop('schneller_ab'), soll['schneller_ab'], delta=5)
                self.assertEqual({n: soll['bildrate'][n] for n in ist['bildrate']}, ist.pop('bildrate'))
                self.assertEqual([n for n in ist if ist[n] != soll[n]], [])
                a, b = (list(nachher.auftraege(x)) for x in (ganz, p))      # die Ausgabe jedes Bildes, und wie lange die Karte arbeitete
                self.assertEqual([x for x in a if x[2]], [x for x in b if x[2]])
                voll = lambda liste: nachher.gebremst(liste, [(10**12+s*10**9, 1400) for s in range(500)])
                self.assertEqual(voll(a), voll(b))
                self.assertEqual(rohlog.glaetten(p), 0)

    def test_was_nicht_ganz_da_ist(self):
        """Der Mac ging aus, und die Nebendatei hoert mitten in einem Stueck auf, oder ein Byte darin ist falsch: Bis dorthin zaehlt alles, einmal, und was fehlt, steht da"""
        roh = self.wild(9000, 2)
        ganz = self.w/'ganz.log'
        ganz.write_bytes(roh)
        soll = {b[0]: b for b in self.lesen(ganz)['bilder']}
        for saat, kaputt in enumerate((lambda x: x[:len(x)//2], lambda x: x[:len(x)//2]+b'?'+x[len(x)//2+1:], lambda x: x[:10], lambda x: b'')):
            with self.subTest(saat):
                p = self.spielen(roh, saat)
                m = mitte.neben(p)
                m.write_bytes(kaputt(m.read_bytes()))
                weg = rohlog.glaetten(p)
                ist = self.lesen(p)
                nummern = [b[0] for b in ist['bilder']]
                self.assertGreater(weg, 10**6)
                self.assertAlmostEqual(ist['fehlt_MB'], weg/1e6, 1)
                self.assertEqual(len(ist['luecken']), 1)
                self.assertEqual(len(nummern), len(set(nummern)))
                self.assertEqual([b for b in ist['bilder'] if soll.get(b[0]) != b][3:], [])     # die letzten drei vor der Luecke warten noch auf Auftraege, die fehlen
                self.assertEqual(bool(ist['aus_der_mitte']), saat < 2)

    def test_ein_sturm_von_meldungen(self):
        """Schreibt etwas mehr, als sich nebenbei lesen laesst, oder immer wieder dasselbe: Dann fehlt von da an die Mitte, aber die Platte laeuft nicht voll, auch nach dem Spiel nicht"""
        roh = self.wild(3000, 8)
        meldung = b'0024:err:some_library:some_function the same message again and again\n'
        for fall, je, text in (('zu schnell', 4, 2**30), ('zu viel', 1, 6*2**20)):
            with self.subTest(fall), mock.patch.object(mitte, 'JE_MAL', 2**18), mock.patch.object(mitte, 'TEXT', text):
                p = self.w/fall/'Spiel.log'
                p.parent.mkdir()
                p.write_bytes(roh)
                hoechstens, am_anfang = 0, []
                with contextlib.closing(mitte.Raffer(p)) as raffer, p.open('ab', buffering=0) as h:
                    for mal in range(100):
                        if mal == 20:
                            am_anfang.append(raffer.heil)
                        if mal >= 20:       # bis dahin liest er, was das Spiel schrieb
                            h.write(meldung*(je*2**18//len(meldung)-9))
                            hoechstens = max(hoechstens, p.stat().st_blocks*512)
                        rohlog.kuerzen(p, raffer)
                    self.assertEqual([*am_anfang, raffer.heil], [True, False])
                self.assertLessEqual(hoechstens, 2*rohlog.HOECHSTENS+je*2**18*2)
                weg = rohlog.glaetten(p)
                self.assertGreater(weg, 2**22)
                self.assertLess(p.stat().st_size, rohlog.HOECHSTENS*2+min(text, 2**23))
                d = self.lesen(p)
                self.assertAlmostEqual(d['fehlt_MB'], weg/1e6, 1)
                self.assertTrue(d['aus_der_mitte'])
                self.assertGreater(len(d['bilder']), 2900)      # was vor dem Sturm war, ist noch da

    def test_eine_volle_platte(self):
        """Laesst sich nichts aufheben, wird das Protokoll trotzdem kurz gehalten, wie vorher, und das Spiel merkt nichts davon"""
        p = self.w/'Spiel.log'
        p.write_bytes(self.wild(4000, 3))
        for fall in ('fremd', 'voll'):
            with self.subTest(fall):
                raffer = mitte.Raffer(p)
                if fall == 'fremd':
                    raffer.nummer += 1      # `glaetten` hat schon eine neue Datei daraus gemacht
                with mock.patch.object(mitte, 'HOECHSTENS', 1000):
                    self.assertEqual(rohlog.kuerzen(p, raffer), fall == 'voll')
                self.assertEqual(raffer.heil, fall == 'fremd')
                raffer.close()
        self.assertGreater(rohlog.glaetten(p), 10**6)
        self.assertGreater(self.lesen(p)['fehlt_MB'], 1)

    def test_erst_auf_die_platte_dann_weg(self):
        """Geht der Strom aus, darf nicht beides fehlen: Vor jedem Stanzen ist alles Aufgehobene wirklich auf der Platte. Geht das nicht, gilt es nicht als aufgehoben"""
        roh, was, echt, neben = self.wild(6000, 5), [], fcntl.fcntl, self.w/'lauf5'/mitte.NAME
        def merken(h, befehl, *mehr):
            if befehl in (mitte.F_BARRIERFSYNC, rohlog.F_PUNCHHOLE):
                was.append((befehl, neben.stat().st_size))
            return echt(h, befehl, *mehr)
        with mock.patch.object(fcntl, 'fcntl', merken):
            self.spielen(roh, 5)
        self.assertGreater(len(was), 2)
        self.assertEqual([x for paar in zip(was[::2], was[1::2]) for x in paar], [x for _, n in was[1::2] for x in ((mitte.F_BARRIERFSYNC, n), (rohlog.F_PUNCHHOLE, n))])
        p, was, ersetzen = self.w/'lauf5/Spiel.log', [], os.replace     # und am Ende die neue Datei, bevor es die beiden alten nicht mehr gibt
        with mock.patch.object(fcntl, 'fcntl', lambda h, befehl, *mehr: (was.append((befehl, os.fstat(h.fileno()).st_size)), echt(h, befehl, *mehr))[1]), \
                mock.patch.object(os, 'replace', lambda a, b: (was.append(('ersetzt', a.stat().st_size)), self.assertTrue(neben.exists()), ersetzen(a, b))):
            self.assertEqual(rohlog.glaetten(p), 0)
        self.assertEqual(was, [(mitte.F_BARRIERFSYNC, p.stat().st_size), ('ersetzt', p.stat().st_size)])
        p = self.w/'Spiel.log'
        p.write_bytes(roh)
        with contextlib.closing(mitte.Raffer(p)) as raffer, mock.patch.object(mitte, 'F_BARRIERFSYNC', -1):
            self.assertTrue(rohlog.kuerzen(p, raffer))      # kurz bleibt es trotzdem
            self.assertFalse(raffer.heil)

    def test_jede_grenze(self):
        """Ein kurzes Protokoll mit vielen Fehlern, an 600 Stellen geteilt, auch mitten in einer Zeile: das Stueck dazwischen wie aus der Mitte, der Rest wie er war. Immer dieselben Bilder,
        dieselben Fehler, und dahinter geht es genauso weiter"""
        r, p = random.Random(6), self.w/'Spiel.log'
        roh = re.sub(rb'(?m)^(GPUCLOCK [4ib] .*) 1$', lambda m: m[1]+(b' 0 3' if r.random() < .1 else b' 1'), self.wild(150, 6))
        p.write_bytes(roh)
        def lesen(text):
            a = protokoll.Auftraege()
            for z in io.BytesIO(text):
                (a.gerafft if z.startswith((mitte.BILD, mitte.STAND)) else a.zeile)(z)
            a.schluss()
            return [b[:-1] for b in a.bilder], sum(b[-1] for b in a.bilder), a.fehler, a.gruende
        soll = lesen(roh)
        self.assertGreater(soll[2], 100)
        for ab, bis in (sorted(r.randrange(2000, len(roh)-2000) for _ in range(2)) for _ in range(600)):
            with p.open('rb') as h, contextlib.closing(mitte.Raffer(p)) as raffer:
                raffer.weiter(h.fileno(), ab, bis)
            with contextlib.closing(mitte.Kette(p)) as kette:
                aus = io.BytesIO()
                stelle = kette.schreiben(aus, bis) if kette else ab
                self.assertEqual(lesen(roh[:kette.ab]+aus.getvalue()+roh[stelle:]) if kette else soll, soll, (ab, bis))
            mitte.neben(p).unlink(missing_ok=True)

    def test_ein_verdecktes_fenster(self):
        """Dann kommt minutenlang kein Bild, und die Karte rechnet weiter. Im Speicher sammelt sich davon nichts an, und danach zaehlen die Bilder wie vorher"""
        p = self.w/'Spiel.log'
        p.touch()
        with contextlib.closing(mitte.Raffer(p)) as raffer, mock.patch.object(mitte, 'OHNE_BILD', 5000):
            raffer.a = protokoll.Auftraege()
            nr, aus = 0, b''
            for bild in [*range(1, 20), *[20]*3000, *range(21, 40)]:
                for k in range(10):
                    nr += 1
                    aus += b'GPUCLOCK 4 %d %d %d %d %d 1\n' % (bild, nr*10**6, nr*10**6, nr*10**6+9*10**5, nr*10**6+9*10**5)
                if bild != 20:
                    aus += b'GPUCLOCK p %d %d %d %d %d 1\n' % (bild, nr*10**6, nr*10**6+9*10**5, nr*10**6+95*10**4, nr*10**6+95*10**4)
                if len(aus) > 10**5 or bild == 39:
                    aus = b''.join(raffer.zeilen(aus))
                    self.assertLess(len(raffer.a.offen), 7000)
                    aus = b''

    def test_ein_langes_log(self):
        """Im Paket: alle Minuten zaehlen, jede Sekunde hat ihre Bilder, die Zeilen zu Aussetzern sind da, auch die aus der Mitte, und das Log ist nicht groesser als vorher"""
        rohlog.KOPF = 2**20
        run = self.lauf(bilder=1)
        roh = self.wild(9000, 4)
        p = self.spielen(roh, 4)
        for q in p.parent.iterdir():
            q.replace(run/q.name)
        ende = 10**12+9000*45*10**6
        (run/'ram.tsv').write_text((run/'ram.tsv').read_text().splitlines(True)[0]+''.join('%d\t%d\t%d\t0\t0\t1\t0\t4.0\t0.5\t40\n' % (t, 2**30, 2**30) for t in range(10**12, ende, 10**9)))
        with mock.patch.object(protokoll, 'ENDE_LANG', 10**5):
            a = protokoll.packen(run, self.orte)
            protokoll.protokoll_lesen(run/'Spiel.log', self.w/'text', lambda x: x, (10**5, 10**9))
        kurz = (self.w/'text').read_bytes()
        with zipfile.ZipFile(a['path']) as z:
            s, text = json.loads(z.read('summary.json')), z.read('game.log')
            bilder, sek = ([*csv.DictReader(io.StringIO(z.read(n).decode()))] for n in ('frames.csv', 'seconds.csv'))
        n = s['frames_only_counted']
        self.assertEqual((s['left_out_MB'], n['frames'] > 2000, 0 < n['from_min'] < n['to_min'] < 7), (0, True, True))
        self.assertAlmostEqual(s['performance']['seconds']+s['performance']['menu_seconds'], float(bilder[-1]['t_s'])*7500/9000, delta=5)
        self.assertGreater(s['performance']['frames'], len(bilder)-1500)
        self.assertNotIn('', {x['fps'] for x in sek})
        self.assertIn('A long session, and all of it counts here. Only frames.csv and game.log are shorter: they leave out most of what was between minute %d and %d.' % (n['from_min'], n['to_min']), a['summary'])
        self.assertNotIn('GPUFRAME', text.decode())
        self.assertNotIn('GPUSTATE', text.decode())
        self.assertEqual([len(re.findall(rb'ended with error 1, inner 3, hang', x)) for x in (text, kurz)], [9000//700]*2)
        self.assertLess(kurz.count(b'audio watch'), 45)         # was nicht zu Aussetzern gehoert, bleibt aus der Mitte weg
        self.assertIn(b'MB left out here ...]', kurz)
        self.assertEqual(len(s['menu_changes']), 9000//700)
        self.assertIn('Minutes in the game world', self.auswerten(a['path']))

    def test_aussetzer_haben_ihren_platz(self):
        """Tausende Zeilen anderer Art nehmen den Zeilen zu Aussetzern keinen Platz weg"""
        q = self.w/'viel.log'
        with q.open('wb') as h:
            for i in range(4000):
                h.write(b'sound and picture: %d %s\n' % (i, b'x'*2000)+b'[winmac-hang] nr %d\n' % i)
        protokoll.protokoll_lesen(q, self.w/'text', lambda x: x, (10**4, 10**4))
        text = (self.w/'text').read_bytes()
        self.assertEqual(text.count(b'[winmac-hang] nr '), 4000)
        self.assertLess(len(text), protokoll.BLEIBT_HOECHSTENS+2*10**5)


class VerloreneBilder(MitLauf):
    def test_was_die_karte_verliert_war_nicht_zu_sehen(self):
        """Endet die Anzeige eines Bildes mit einem Fehler, stand das vorige so lange: ein langer Abstand statt zwei gewoehnlicher. Ein verlorenes Zwischenbild ist keines"""
        def lesen(ohne):
            a = protokoll.Auftraege()
            for i in range(1, 31):
                t = i*40*10**6
                for art, ab, bis in (('4', 30, 5), ('g', 4, 2), ('p', 1, 0)):
                    a.zeile(b'GPUCLOCK %s %d %d %d %d %d %d' % (art.encode(), i, t-ab*10**6-10**5, t-ab*10**6, t-bis*10**6, t-bis*10**6+10**5, (art, i) not in ohne))
            return a.fehler, {b[0]: (round(b[2]), b[-1]) for b in a.bilder}
        fehler, alles = lesen(())
        self.assertEqual((fehler, set(alles.values())), (0, {(40, 1)}))
        fehler, da = lesen({('p', 10), ('g', 15)})
        self.assertEqual((fehler, set(alles)-set(da), da[11], da[15], da[16]), (2, {10}, (80, 2), (40, 0), (40, 1)))
        self.assertEqual({n: w for n, w in da.items() if n not in (11, 15)}, {n: w for n, w in alles.items() if n not in (10, 11, 15)})

    def test_die_meldung_nach_dem_spiel_sagt_dasselbe(self):
        """Sie rechnet aus denselben Zeilen: Geht jedes 20. Bild verloren, fehlt es hier wie dort, und jedes 30. Zwischenbild auch"""
        run = self.lauf(bilder=6000, stufe='medium', jedes=60, zwischen=1)
        verloren = lambda m: m[0][:-1]+'0 3' if int(m[2]) % dict(p=20, g=30)[m[1]] == 0 else m[0]
        (run/'Spiel.log').write_text(re.sub(r'(?m)^GPUCLOCK ([pg]) (\d+) .* 1$', verloren, (run/'Spiel.log').read_text()))
        n, p = nachher.bildrate(run/'Spiel.log'), protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[0]['performance']
        self.assertEqual(((n['fps'], n['p99_ms']), (p['average_fps'], p['p99_ms'])), ((15.83, 120.),)*2)        # 19 von 20, und davor steht das vorige doppelt so lange
        self.assertAlmostEqual(n['erzeugt_fps'], p['generated_fps'], 1)
        self.assertAlmostEqual(n['erzeugt_fps'], 16.67*29/30, 1)


class Gebremst(unittest.TestCase):
    """Hat macOS die Grafikkarte im Spiel gebremst, steht es nach dem Spiel da"""

    def liste(self, langsam, weg=()):
        """100 Fenster zu 10 s, 30 Bilder je Sekunde. In den Fenstern `langsam` dauert alles doppelt so lang, die Fenster `weg` fehlen."""
        aus = []
        for nr in (nr for nr in range(100) if nr not in weg):
            mal = 2 if nr in langsam else 1
            for i in range(300//mal):
                a = 1+(nr*300+i*mal)*10**9//30
                aus += [(a, a+30*10**6*mal, False), (a+30*10**6*mal, a+30_700_000*mal, True)]
        return aus

    def takt(self, langsam, mhz=700):
        """Jede Sekunde 1.400 MHz, in den Fenstern `langsam` nur `mhz`."""
        return [(1+s*10**9, mhz if s//10 in langsam else 1400) for s in range(1000)]

    def test_die_regel(self):
        r = lambda liste, langsam=range(60, 100): nachher.gebremst(liste, self.takt(langsam))
        self.assertEqual(r(self.liste({60, 61, 62})), dict(ab_s=600, mal=2.0))
        self.assertEqual(r(self.liste(range(60, 100))), dict(ab_s=600, mal=2.0))
        for langsam, weg in (((), ()), ({60, 61}, ()), ({49, 60, 61}, range(50, 60)), (range(100), ())):      # kurz; um eine Luecke herum; von Anfang an gleich
            self.assertEqual(r(self.liste(langsam, weg)), {}, (langsam, weg))
        self.assertEqual(r([]), {})
        # Nur eine wirkliche Bremse verlaengert alles im selben Mass. Zwischenbilder (F10), ein groesseres Fenster oder ein zweites Programm tun es nicht.
        laenger = lambda langsam: [(a, b+20*10**6*(p and 600 <= a//10**9 < 630), p) for a, b, p in self.liste(langsam)]
        self.assertEqual((r(laenger(())), r(laenger({60, 61, 62}))), ({}, {}))
        self.assertEqual(r([(a, a+(b-a)*(1 if p else 2)//(1 if p else 4), p) for a, b, p in self.liste({60, 61, 62})]), {})      # die Karte hatte nichts zu tun

    def test_ohne_langsameren_takt_ist_es_nur_mehr_arbeit(self):
        """Ein Spieler las es, und seine Karte lief die ganze Zeit gleich schnell. Kennt niemand den Takt, zaehlt, ob macOS den Mac zu heiss fand"""
        langsam, r = self.liste(range(60, 100)), nachher.gebremst
        gut, heiss, warm = dict(ab_s=600, mal=2.0), *([(1+s*10**9, stufe*(s >= 590)) for s in range(1000)] for stufe in (2, 1))
        for takte, hitze, soll in ((self.takt(()), (), {}), (self.takt(()), heiss, {}), (self.takt(range(60, 100), 1000), (), {}), (self.takt(range(60, 100), 900), (), gut),
                                   ((), (), {}), ((), warm, {}), ((), heiss, gut), (self.takt(range(60, 100)), warm, gut)):
            self.assertEqual(r(langsam, takte, hitze), soll, (takte[-1:], hitze[-1:]))
        # Faellt der Takt erst spaeter, gilt es ab da
        self.assertEqual(r(langsam, self.takt(range(80, 100))), dict(ab_s=790, mal=2.0))

    def test_aus_dem_protokoll(self):
        """Dort stehen die Auftraege nach ihrem Ende, manche ueberschneiden sich, und einer kann misslungen sein."""
        with tempfile.TemporaryDirectory() as d:
            p, liste = Path(d)/'Spiel.log', self.liste({60, 61, 62})
            zeile = lambda a, b, art, gut=1: 'GPUCLOCK %s 7 %d %d %d %d %d\n' % (art, a, a, b, b, gut)
            p.write_text('etwas anderes\n'+zeile(1, 9, 'x', 0)+''.join(zeile(a, b, 'p' if q else '4') for a, b, q in sorted(liste, key=lambda x: x[1])))
            self.assertEqual(list(nachher.auftraege(p)), liste)
            self.assertEqual(nachher.gebremst(nachher.auftraege(p), self.takt({60, 61, 62})), dict(ab_s=600, mal=2.0))
            p.write_text(zeile(20, 25, '4')+zeile(10, 30, '4'))
            self.assertEqual(list(nachher.auftraege(p)), [(10, 30, False), (20, 25, False)])
            p.write_text('')
            self.assertEqual(list(nachher.auftraege(p)), [])

    def test_der_satz(self):
        def saetze(**mehr):
            with mock.patch.object(lauf.wache, 'sagen') as s:
                lauf.abschluss(None, dict(o.STANDARD, **mehr), dict(wache=dict(bilder=9), gebremst=dict(ab_s=130, mal=1.8)))
            return ' '.join(x[0][0] for x in s.call_args_list)
        self.assertIn('From minute 3 on the graphics chip needed 1.8 times as long', saetze())
        self.assertIn('choose Screen: Window', saetze())
        self.assertNotIn('choose Screen', saetze(display='window')+saetze(display='fullscreen'))


class Mitrechner(MitLauf):
    """Wer die Grafikkarte neben dem Spiel benutzt. Alles hier ist erfunden, `ioreg` wird nur einmal gefragt, ob es noch so antwortet."""

    LEUTE, PLATTE = '/Users/'+'jemand', '/System/Volu'+'mes'         # zerteilt: tools/sauber.py haelt sie sonst fuer echte Pfade

    @staticmethod
    def karte(*verbindungen):
        """Was ioreg sagt: (Kennung, Prozess, Name, Rechenzeiten in ns)"""
        return '\n'.join('+-o AGXDeviceUserClient  <class AGXDeviceUserClient, id 0x%x, !registered, !matched, active, busy 0, retain 5>\n    {\n      "AppUsage" = (%s)\n'
                         '      "IOUserClientCreator" = "pid %d, %s"\n      "CommandQueueCount" = 1\n    }\n    \n' % (
                             nr, ','.join('{"API"="Metal","lastSubmittedTime"=5,"accumulatedGPUTime"=%d}' % x for x in zeiten), pid, name) for nr, pid, name, *zeiten in verbindungen)

    def test_anteile(self):
        lesen = lambda *v: mitrechner.lesen(self.karte(*v))
        vorher = lesen((1, 10, 'spiel', 5*10**9, 10**9), (2, 20, 'WindowServer'), (3, 30, 'Browser "He', 7*10**9), (4, 30, 'Browser "He', 9*10**9), (5, 40, 'ruhig', 10**9))
        self.assertEqual(vorher, {'0x1': (10, 6*10**9), '0x2': (20, 0), '0x3': (30, 7*10**9), '0x4': (30, 9*10**9), '0x5': (40, 10**9)})
        # Eine Verbindung des Browsers ist zu, eine neue auf: Seine bisherige Zeit darf davon weder kleiner werden noch doppelt zaehlen
        jetzt = lesen((1, 10, 'spiel', 8*10**9, 2*10**9), (2, 20, 'WindowServer', 2*10**8), (3, 30, 'Browser "He', 8*10**9), (6, 31, 'Browser "He', 5*10**8), (5, 40, 'ruhig', 10**9+5*10**7),
                      (7, 50, 'neu', 3*10**8), (8, 51, 'neu', 2*10**8), (9, 60, 'fast nichts', 5*10**7))
        pfade = {20: '/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/Resources/WindowServer', 30: '/Applications/Google Chrome.app/Contents/x/Google Chrome Helper (GPU)',
                 31: self.PLATTE+'/Preboot/Cryptexes/App/System/Library/Frameworks/WebKit.framework/x/com.apple.WebKit.GPU', 40: '/Applications/Leise.app/Contents/MacOS/Leise',
                 50: self.LEUTE+'/Applications/Geheimer Name.app/Contents/MacOS/Geheimer Name', 51: '', 60: '/usr/libexec/still'}
        self.assertEqual(mitrechner.anteile(vorher, jetzt, 5*10**9, 10, pfade.get), [('the game', 80.), ('a web browser', 30.), ('another program', 11.), ('macOS: WindowServer', 4.)])
        self.assertEqual(mitrechner.anteile({}, {}, 1, 10, pfade.get), [('the game', 0.)])

    def test_kein_name_von_jemandes_programmen(self):
        """Das Log ist oeffentlich. Was jeder Mac hat, darf beim Namen stehen, sonst nur die Art"""
        for pfad, soll in (('/Applications/HybridMac.app/Contents/MacOS/HybridMac', "HybridMac's window"), ('/Applications/Safari.app/Contents/MacOS/Safari', 'a web browser'),
                           (self.PLATTE+'/Preboot/Cryptexes/App/System/Applications/Safari.app/Contents/MacOS/Safari', 'a web browser'),
                           ('/Applications/Firefox.app/Contents/MacOS/firefox', 'a web browser'), ('/Applications/OBS.app/Contents/MacOS/OBS', 'a screen recorder'),
                           ('/Applications/Discord.app/Contents/Frameworks/Discord Helper (GPU).app/x', 'a chat or a call'), ('/Applications/VLC.app/Contents/MacOS/VLC', 'a video player'),
                           ('/System/Library/ExtensionKit/Extensions/WallpaperAerialsExtension.appex/Contents/MacOS/WallpaperAerialsExtension', 'a moving wallpaper'),
                           ('/System/Applications/Mail.app/Contents/MacOS/Mail', 'an app of macOS'), ('/usr/libexec/runningboardd', 'macOS: runningboardd'),
                           ('/usr/local/bin/geheim', 'another program'), ('/opt/homebrew/bin/geheim', 'another program'), (self.PLATTE+'/Data'+self.LEUTE+'/geheim', 'another program'),
                           (self.LEUTE+'/System/geheim', 'another program'), ('/Applications/TVGeheim.app/Contents/MacOS/x', 'a video player'), ('', 'another program')):
            self.assertEqual(mitrechner.art(pfad), soll, pfad)

    def test_aufschreiben(self):
        self.addCleanup(setattr, mitrechner, 'TAKT', mitrechner.TAKT)
        mitrechner.TAKT, schluss, folge = .01, threading.Event(), []

        def holen():
            folge.append(1)
            if len(folge) == 4:
                schluss.set()
            anteil = time.clock_gettime_ns(time.CLOCK_UPTIME_RAW)//3         # immer ein Drittel der Zeit, auch wenn der Mac gerade viel zu tun hat
            return self.karte((1, os.getpid(), 'spiel', anteil), (2, 1, 'launchd', anteil))
        mitrechner.aufschreiben(os.getpid(), self.w, schluss, holen)
        zeilen = protokoll.tafel(self.w/'karte.tsv')
        self.assertEqual([z['who'] for z in zeilen], ['the game', 'macOS: launchd']*3)
        self.assertTrue(all(0 < float(z['pct']) <= 100 for z in zeilen))
        # Gibt es die Zaehler nicht oder antwortet macOS nicht, fehlt nur diese Tafel
        for fehler in (OSError('weg'), sp.TimeoutExpired('ioreg', 20), ValueError('x')):
            ordner = self.w/type(fehler).__name__
            ordner.mkdir()

            def kaputt():
                raise fehler
            mitrechner.aufschreiben(1, ordner, threading.Event(), kaputt)
            self.assertEqual(protokoll.tafel(ordner/'karte.tsv'), [])
        self.assertIsInstance(mitrechner.lesen(mitrechner.ioreg()), dict)

    def test_nur_ab_medium_und_haelt_niemanden_auf(self):
        """Haengt die Karte, kann auch diese Antwort haengen. Speicher und Takt schreiben trotzdem weiter, und das Ende wartet nicht"""
        gerufen, frei = [], threading.Event()
        self.addCleanup(frei.set)
        self.addCleanup(setattr, mitrechner, 'aufschreiben', mitrechner.aufschreiben)

        def steht(pid, ordner, schluss):
            gerufen.append((pid, ordner.name))
            frei.wait(30)
        mitrechner.aufschreiben = steht
        for stufe, soll in (('low', []), ('medium', [(os.getpid(), 'medium')])):
            ordner = self.w/stufe
            ordner.mkdir()
            m = monitor.Monitor(os.getpid(), ordner, takt=.05, stufe=stufe)
            m.start()
            bis = time.monotonic()+30
            while len(protokoll.tafel(ordner/'ram.tsv')) < 3 and time.monotonic() < bis:
                time.sleep(.05)
            t0 = time.monotonic()
            self.assertTrue(m.halt())
            self.assertLess(time.monotonic()-t0, 3)
            self.assertEqual(gerufen, soll)
            self.assertGreater(len(protokoll.tafel(ordner/'ram.tsv')), 2)

    def test_im_paket(self):
        run = self.lauf(bilder=1000, stufe='medium')
        self.assertNotIn('Others', bericht.teilen(Path(protokoll.packen(run, self.orte)['path']), self.orte)['text'])       # nicht aufgezeichnet ist nicht dasselbe wie niemand
        zeilen = ['%d\t%s\t%s\n' % (10**12+i*5*10**9, wer, p) for i, was in enumerate((
            (('the game', 90),), (('the game', 60), ('a web browser', 35), ('macOS: WindowServer', 4)), (('the game', 85), ('macOS: WindowServer', 8)), (('the game', 90),)), 1) for wer, p in was]
        (run/'karte.tsv').write_text('monotonic_ns\twho\tpct\n'+''.join(zeilen))
        p = Path(protokoll.packen(run, self.orte)['path'])
        s, summe, _ = protokoll.lesen(p)
        self.assertEqual(s['chip_shared'], dict(samples=4, others=[dict(who='a web browser', average_pct=8.8, most_pct=35., minute=1), dict(who='macOS: WindowServer', average_pct=3., most_pct=8., minute=1)]))
        self.assertIn('\nOthers on the graphics chip: a web browser 9 % on average, at most 35 % in minute 1, macOS: WindowServer 3 % on average, at most 8 % in minute 1\n', summe)
        self.assertIn('\nOthers     on the graphics chip: a web browser 9 % on average, at most 35 % in minute 1\n', bericht.teilen(p, self.orte)['text'])
        with zipfile.ZipFile(p) as z:
            self.assertEqual(z.read('chip-shares.csv').decode().split('\n')[:4], ['t_s,who,pct', '5.0,the game,90', '10.0,the game,60', '10.0,a web browser,35'])
        (run/'karte.tsv').write_text('monotonic_ns\twho\tpct\n'+zeilen[0])
        self.assertIn('\nOthers on the graphics chip: nobody with more than 2 % of its time\n', protokoll.lesen(Path(protokoll.packen(run, self.orte)['path']))[1])


class Hochladen(unittest.TestCase):
    """Mit einem nachgestellten gh. Es darf nur in ein eigenes, privates Repo mit Schreibrecht."""

    def antwort(self, **z):
        class R:
            returncode, stdout, stderr = 0, json.dumps(z), ''
        alt = protokoll.gh
        protokoll.gh = lambda *a, **k: R
        self.addCleanup(setattr, protokoll, 'gh', alt)
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        (Path(d.name)/'.git').mkdir()
        (Path(d.name)/'.git/config').write_text('[remote "origin"]\n\turl = https://github.com/a/b.git\n')
        repo = privat.REPO
        privat.REPO = Path(d.name)
        self.addCleanup(setattr, privat, 'REPO', repo)
        return protokoll.eigenes_repo()

    def test_nur_privat_und_mit_schreibrecht(self):
        self.assertEqual(self.antwort(isPrivate=True, viewerPermission='ADMIN', nameWithOwner='a/b'), ('a/b', ''))
        self.assertIn('public', self.antwort(isPrivate=False, viewerPermission='ADMIN', nameWithOwner='a/b')[1])
        self.assertIn('may not write', self.antwort(isPrivate=True, viewerPermission='READ', nameWithOwner='a/b')[1])


if __name__ == '__main__':
    unittest.main(verbosity=1)
