# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""install.sh: die eine Zeile aus dem README, in einem echten Terminal (pty), aber mit Attrappen fuer jeden Befehl, der etwas laedt oder aendert.
Nichts wird geladen, nichts installiert.   /usr/bin/python3 -I -B tools/einrichten/pruefen/test_install.py"""
import os
import pty
import re
import select
import shutil
import subprocess as sp
import sys
import tempfile
import time
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(REPO/'tools/einrichten'))
import eigenes                                                       # noqa: E402
import einrichten                                                    # noqa: E402

TEXT = (REPO/'install.sh').read_text(encoding='utf-8')
ROSETTA = '/Library/Apple/usr/libexec/oah/libRosettaRuntime'
ATTRAPPEN = {
    'uname': 'echo Darwin',
    'sysctl': '[ "$2" = hw.optional.arm64 ] && echo "$CHIP" || echo "Apple M9"',
    'sw_vers': 'echo "$MACOS"',
    'xcode-select': 'if [ "$1" = -p ]; then [ -e "$D/tools/usr/bin/git" ] && echo "$D/tools" || exit 2; else echo "xcode-select $*" >> "$D/log"; mkdir -p "$D/tools/usr/bin"; cp "$D/bin/git" "$D/tools/usr/bin/git"; fi',
    'softwareupdate': 'echo "softwareupdate $*" >> "$D/log"; read x; echo "licence: $x" >> "$D/log"; [ "$x" = A ] && touch "$D/rosetta"',
    'open': 'echo "open $*" >> "$D/log"',
    'sleep': ':',
    'curl': 'echo "curl $*" >> "$D/log"; [ -n "$OFFLINE" ] && exit 6; printf "%s\\n" "echo brew-installer >> $D/log; read x; mkdir -p $D/brew/bin $D/tools/usr/bin; touch $D/brew/bin/brew; chmod +x $D/brew/bin/brew; cp $D/bin/git $D/tools/usr/bin/git"',
    'git': 'echo "git $*" >> "$D/log"; [ -n "$OFFLINE" ] && exit 128; mkdir -p "$4/.git"; cp "$D/bin/start" "$4/Start.command"',
    'start': 'echo start-command >> "$D/log"; echo "page: $WINMAC_HYBRID_PAGE" >> "$D/log"; read x && echo "setup: $x" >> "$D/log"',      # was git laedt
}


class Install(unittest.TestCase):
    def setUp(self):
        self.d = Path(tempfile.mkdtemp(prefix='install-')).resolve()
        self.addCleanup(shutil.rmtree, self.d, True)
        (self.d/'bin').mkdir()
        for name, tun in ATTRAPPEN.items():
            p = self.d/'bin'/name
            p.write_text('#!/bin/sh\n'+tun+'\n', encoding='utf-8')
            p.chmod(0o755)

    def fertig(self, *was):
        """Das ist auf diesem Mac schon da."""
        if 'brew' in was:
            (self.d/'brew/bin').mkdir(parents=True)
            shutil.copy(self.d/'bin/git', self.d/'brew/bin/brew')
        if 'tools' in was:
            (self.d/'tools/usr/bin').mkdir(parents=True)
            shutil.copy(self.d/'bin/git', self.d/'tools/usr/bin/git')
        if 'rosetta' in was:
            (self.d/'rosetta').touch()
        if 'toolkit' in was:
            (self.d/'home/Library/Application Support/WinMac-Hybrid/apple/gptk/lib/external/CrossArchitecture.framework').mkdir(parents=True)
        if 'altes toolkit' in was:                                         # Setup nahm es frueher, obwohl etwas fehlt
            (self.d/'home/Library/Application Support/WinMac-Hybrid/apple/gptk/lib/external/D3DMetal.framework').mkdir(parents=True)

    def lauf(self, *antworten, macos='27.2.1', chip='1', text=None, frist=20, **mehr):
        """(Rueckgabe, Bildschirm, Aufrufe der Attrappen). Jede Frage bekommt die naechste Antwort."""
        text = (TEXT if text is None else text).rstrip('\n').replace(ROSETTA, str(self.d/'rosetta'))
        env = dict(PATH='%s/bin:/usr/bin:/bin' % self.d, HOME=str(self.d/'home'), D=str(self.d), MACOS=macos, CHIP=chip, HOMEBREW_PREFIX=str(self.d/'brew'), TERM='dumb',
                   WINMAC_HYBRID_APPS=str(self.d/'apps'))                       # nie nach /Applications
        env.update(mehr)
        for name in ('home', 'apps'):
            (self.d/name).mkdir(exist_ok=True)
        pid, fd = pty.fork()
        if not pid:
            os.execve('/bin/zsh', ['zsh', '-f', '-c', text], env)
        bild, gefragt, offen, ende = '', 0, list(antworten), time.monotonic()+frist
        while time.monotonic() < ende:
            if select.select([fd], [], [], 0.2)[0]:
                try:
                    b = os.read(fd, 4096)
                except OSError:
                    break
                if not b:
                    break
                bild += b.decode('utf-8', 'replace')
            log = self.aufrufe()
            fragen = bild.count('[y/N] ')+log.count('brew-installer')+sum(x.startswith('softwareupdate') for x in log)+log.count('start-command')
            if fragen > gefragt and offen:
                gefragt += 1
                os.write(fd, (offen.pop(0)+'\n').encode())
        else:
            os.kill(pid, 9)
        os.close(fd)
        return os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]) if hasattr(os, 'waitstatus_to_exitcode') else os.waitpid(pid, 0)[1] >> 8, bild.replace('\r\n', '\n'), self.aufrufe()

    def aufrufe(self):
        p = self.d/'log'
        return p.read_text(encoding='utf-8').splitlines() if p.is_file() else []

    def test_leerer_mac(self):
        """Eine Liste, ein Ja. Was danach noch kommt, fragen Homebrew und Apple selbst"""
        code, bild, log = self.lauf('y', 'password', 'A', 'y')
        self.assertEqual(code, 0, bild)
        self.assertEqual([x.split()[0] for x in log], ['open', 'curl', 'brew-installer', 'softwareupdate', 'licence:', 'git', 'start-command', 'page:', 'setup:'], bild)
        self.assertEqual(log[5], 'git clone --quiet https://github.com/TheHandsomeShr3k/HybridMac %s/home/WinMac-Hybrid' % self.d)
        self.assertEqual(log[-2:], ['page: open', 'setup: y'])             # Start.command fragt im selben Fenster weiter und oeffnet Apples Seite nicht noch einmal
        self.assertEqual(bild.count('[y/N]'), 1)
        for x in ('  - Homebrew', '  - Rosetta 2', 'your own copy', 'leave it in Downloads'):
            self.assertIn(x, bild)

    def test_nur_die_werkzeuge_fehlen(self):
        self.fertig('brew', 'rosetta', 'toolkit')
        code, bild, log = self.lauf('y', 'n')
        self.assertEqual((code, [x.split()[0] for x in log]), (0, ['xcode-select', 'git', 'start-command', 'page:', 'setup:']), bild)
        self.assertEqual(('  - Homebrew' in bild, "  - Apple's Command Line Tools" in bild), (False, True))

    def test_alles_da(self):
        """Fehlt nichts, fragt es nichts"""
        self.fertig('brew', 'tools', 'rosetta')
        code, bild, log = self.lauf('y')
        self.assertEqual((code, [x.split()[0] for x in log][:3], bild.count('[y/N]')), (0, ['open', 'git', 'start-command'], 0), bild)
        self.fertig('toolkit')
        (self.d/'log').unlink()
        code, bild, log = self.lauf('y')                                   # noch einmal: nichts wird neu geladen
        self.assertEqual([x.split()[0] for x in log], ['start-command', 'page:', 'setup:'], bild)
        self.assertIn('already in', bild)

    def test_toolkit_liegt_schon_da(self):
        """Als Apples Abbild oder im privaten Ordner eines anderen Macs: Dann geht Apples Seite nicht auf, und niemand soll es noch einmal laden. Geprueft wird
        auch, dass Setup es an denselben Stellen findet; sonst wartete der Mensch dort vor einer Seite, die nie aufging"""
        self.fertig('brew', 'tools', 'rosetta')
        orte = [self.d/'home'/n for n in ('Downloads', 'Desktop')]
        def neben(o, alt=False):                                            # ein privater Ordner, daneben das Toolkit. Einem alten fehlt etwas: Dann geht Apples Seite auf
            return [o+'nur-lokal/titel.toml', *('%sapple/gptk/lib/external/%s.framework/x' % (o, n) for n in ('D3DMetal', 'CrossArchitecture')[:1 if alt else 2])]
        for da, wo in (((), ''), (('Downloads/Game_Porting_Toolkit_4.0_beta_4.dmg',), '~/Downloads/Game_Porting_Toolkit_4.0_beta_4.dmg'),
                       (('Desktop/Evaluation environment for Windows games 4.0.dmg',), '~/Desktop/Evaluation environment for Windows games 4.0.dmg'),
                       (neben('Downloads/WinMac-Hybrid 2/WinMac-Hybrid/'), '~/Downloads/WinMac-Hybrid 2/WinMac-Hybrid/apple/gptk/lib'),
                       (neben('Desktop/'), '~/Desktop/apple/gptk/lib'), (neben('Desktop/', alt=True), ''), (neben('Downloads/')[:1], ''),
                       (neben('Downloads/WinMac-Hybrid/')[1:], ''), (neben('Desktop/Neu/HybridMac/'), ''),
                       (neben('Downloads/hybridmac-main/HybridMac/'), '~/Downloads/hybridmac-main/HybridMac/apple/gptk/lib'),
                       (('Downloads/anderes.dmg', 'Downloads/Urlaub/gptk.dmg', 'Downloads/gptk.dmg/x'), '')):
            for n in da:
                (self.d/'home'/n).parent.mkdir(parents=True, exist_ok=True)
                (self.d/'home'/n).write_text('x')
            for zu in (False, True) if da else (False,):                    # macOS verbietet den Blick hinein: kein Fehler, die Seite geht auf
                for o in orte:
                    o.exists() and o.chmod(0 if zu else 0o755)
                (self.d/'log').write_text('')
                code, bild, log = self.lauf('y')
                offen = not wo or zu
                self.assertEqual((code, any(x.startswith('open ') for x in log), 'leave it in Downloads' in bild, 'page: '+'open'*offen in log), (0, offen, offen, True), (da, zu, bild))
                self.assertEqual(('It is there already: %s\n' % wo in bild, 'It is there' in bild), (not offen, not offen), bild)
                self.assertNotRegex(bild, 'zsh:|no match|denied|not permitted')
            for o in orte:
                o.exists() and o.chmod(0o755)
            setup = (any(einrichten.GPTK_NAME.fullmatch(p.name) and p.is_file() for o in orte for p in o.glob('*')) or
                     any(all((p.parent/eigenes.TOOLKIT/'external'/n).is_dir() for n in ('D3DMetal.framework', 'CrossArchitecture.framework')) for p in eigenes.suchen(orte)))
            self.assertEqual(setup, bool(wo), da)
            for o in orte:
                shutil.rmtree(o, ignore_errors=True)

    def test_altes_toolkit(self):
        """Hat Setup frueher eines uebernommen, dem etwas fehlt, geht Apples Seite noch einmal auf"""
        self.fertig('brew', 'tools', 'rosetta', 'altes toolkit')
        code, bild, log = self.lauf('y')
        self.assertEqual((code, [x.split()[0] for x in log][:3], 'leave it in Downloads' in bild), (0, ['open', 'git', 'start-command'], True), bild)

    def test_nein_laesst_alles_wie_es_ist(self):
        for da in ((), ('brew', 'tools')):
            self.fertig(*da)
            code, bild, log = self.lauf('n')
            self.assertEqual((code, log, 'Nothing was installed' in bild), (1, [], True), bild)
            self.assertFalse((self.d/'home/WinMac-Hybrid').exists())

    def test_fremder_ordner_bleibt(self):
        """Das steht fest, bevor irgendetwas installiert wird"""
        (self.d/'home/WinMac-Hybrid').mkdir(parents=True)
        (self.d/'home/WinMac-Hybrid/mein.txt').write_text('x', encoding='utf-8')
        code, bild, log = self.lauf('n')
        self.assertEqual((code, log), (1, []), bild)
        self.assertIn('Nothing was changed there', bild)
        self.assertEqual([p.name for p in (self.d/'home/WinMac-Hybrid').iterdir()], ['mein.txt'])

    def test_falscher_mac(self):
        for mehr, wort in ((dict(macos='14.7'), 'runs macOS 14.7. HybridMac needs macOS 27. Nothing was downloaded'), (dict(macos='26.4'), 'runs macOS 26.4. HybridMac needs macOS 27.'),
                           (dict(chip='0'), 'Intel')):
            code, bild, log = self.lauf(**mehr)
            self.assertEqual((code, log), (1, []), bild)
            self.assertIn(wort, bild)

    def test_nirgends_crossover(self):
        """Niemand braucht es: Setup nennt es nur dem, der es schon hat"""
        self.fertig('brew', 'tools', 'rosetta', 'toolkit')
        for macos in ('27.0', '27.3', '28.0'):
            code, bild, _ = self.lauf('y', macos=macos)
            self.assertEqual((code, 'macOS '+macos in bild, 'CrossOver' in bild), (0, True, False), bild)

    def test_ohne_netz(self):
        self.fertig('toolkit')
        code, bild, log = self.lauf('y', OFFLINE='1')
        self.assertEqual((code, [x.split()[0] for x in log]), (1, ['curl']), bild)
        self.fertig('brew', 'tools', 'rosetta')
        code, bild, _ = self.lauf(OFFLINE='1')
        self.assertEqual(code, 1, bild)
        self.assertIn('Is this Mac online?', bild)

    def test_abgeschnittener_download_tut_nichts(self):
        letzte = TEXT.rstrip('\n').rindex('\n')
        for ende in [letzte*i//12 for i in range(1, 13)]:
            _, bild, log = self.lauf(text=TEXT[:ende], frist=5)
            self.assertEqual((log, '[y/N]' in bild), ([], False), ende)

    def test_start_command_genuegt(self):
        """Das echte Start.command mit ausgedachtem Starter und Setup: Doppelklick, Setup fragt selbst, danach geht das Fenster auf. Ohne fertiges Setup nicht"""
        self.nachbau()
        for antwort in ('no', ''):
            code, bild, log = self.lauf(antwort, text='exec "$D/repo/Start.command"')
            self.assertEqual((code, log, 'antwort: <%s>' % antwort in bild, 'goes on where it stopped' in bild), (1, [], True, True), bild)
        code, bild, log = self.lauf('yes', text='exec "$D/repo/Start.command"')
        self.assertEqual((code, 'antwort: <yes>' in bild, log), (0, True, ['build', 'open %s/apps/HybridMac.app' % self.d]), bild)
        self.assertEqual(self.lauf(text='exec "$D/repo/Start.command"')[1].count('[y/N]'), 0)      # eingerichtet: gleich das Fenster

    def nachbau(self, wo='repo', fertig=False):
        """Ein Repo mit dem echten Start.command und dem echten applications.sh, aber ausgedachtem Starter, Setup und Bau der App"""
        o = self.d/wo
        for name, tun in (('tools/starter/starter.py', 'import sys; from pathlib import Path; sys.exit(not (Path(__file__).parents[2]/"fertig").exists())'),
                          ('tools/starter/app/build.sh', 'echo build >> "$D/log"; [ -n "$BROKEN" ] && exit 1; cd "${0%/*}/../../.." && mkdir -p "aus/HybridMac.app/Contents" && cd "aus/HybridMac.app/Contents" && '
                           'plutil -create xml1 Info.plist && plutil -insert CFBundleIdentifier -string local.winmac-hybrid.starter Info.plist && plutil -insert WinMacRepo -string "${PWD%/aus/*}" Info.plist'),
                          ('tools/einrichten/einrichten.py', 'import sys; from pathlib import Path; a = input("Download it? [y/N] "); print("antwort: <%s>" % a); a == "yes" and (Path(__file__).parents[2]/"fertig").touch(); sys.exit(a != "yes")')):
            (o/name).parent.mkdir(parents=True, exist_ok=True)
            (o/name).write_text(('' if name.endswith('.py') else '#!/bin/sh\n')+tun+'\n', encoding='utf-8')
            (o/name).chmod(0o755)
        for name in ('Start.command', 'tools/starter/app/applications.sh'):
            shutil.copy(REPO/name, o/name)
        if not (self.d/'tools').exists():
            self.fertig('tools')
        if fertig:
            (o/'fertig').touch()
        return o

    def start(self, wo='repo', **mehr):
        """Ein Doppelklick: (was geoeffnet wurde, wie oft gebaut wurde, Bildschirm)"""
        (self.d/'log').write_text('')
        code, bild, log = self.lauf(text='exec "$D/%s/Start.command"' % wo, **mehr)
        self.assertEqual(code, 0, bild)
        return [x[5:].replace(str(self.d)+'/', '') for x in log if x.startswith('open ')], log.count('build'), bild

    def test_app_in_programme(self):
        """Nach dem Bau liegt die App in "Programme" (hier: apps), einmal und nur dort. Neu gebaut wird nur, wenn sich etwas geaendert hat"""
        o, app, satz = self.nachbau(fertig=True), 'apps/HybridMac.app', 'is in your Applications folder. Open it there from now on.'
        inhalt = lambda: (sorted(p.name for p in (self.d/'apps').iterdir()), (o/'aus/HybridMac.app').exists())
        for gebaut in (1, 0):
            was, bau, bild = self.start()
            self.assertEqual((was, bau, satz in bild, inhalt()), ([app], gebaut, True, (['HybridMac.app'], False)), bild)
        (self.d/app/'alt').touch()                                           # Quelltext neu, etwa nach einem Update: ersetzt, nicht vermischt
        os.utime(o/'tools/starter/app/build.sh', (time.time()+5, time.time()+5))
        self.assertEqual(self.start()[:2], ([app], 1))
        self.assertEqual(((self.d/app/'alt').exists(), inhalt()), (False, (['HybridMac.app'], False)))
        os.utime(o/'tools/starter/app/build.sh')
        (o).rename(self.d/'umgezogen')                                       # Ordner verschoben: Die App gehoert zu einem Ordner, den es nicht mehr gibt
        o = self.d/'umgezogen'
        self.assertEqual((self.start('umgezogen')[:2], inhalt()), (([app], 1), (['HybridMac.app'], False)))
        (self.d/app/'alt').touch()                                           # Das Ersetzen scheitert: Die alte bleibt ganz, die neue geht aus dem Ordner auf
        os.utime(o/'tools/starter/app/build.sh', (time.time()+5, time.time()+5))
        (self.d/'bin/mv').write_text('#!/bin/sh\nexit 1\n')
        (self.d/'bin/mv').chmod(0o755)
        was, bau, bild = self.start('umgezogen')
        self.assertEqual((was, bau, 'could not be put' in bild, (self.d/app/'alt').exists(), inhalt()), (['umgezogen/aus/HybridMac.app'], 1, True, True, (['HybridMac.app'], True)), bild)

    def test_fertig_gebaute_app(self):
        """--ready (update.py back): Die App liegt schon da. Gebaut wird nichts, und die von vorher bleibt daneben liegen, auch wenn es zweimal geschieht"""
        o = self.nachbau(fertig=True)
        ablage, env = o/'aus/zurueck', dict(PATH='%s/bin:/usr/bin:/bin' % self.d, HOME=str(self.d/'home'), D=str(self.d), WINMAC_HYBRID_APPS=str(self.d/'apps'))

        def bereit(app, name='HybridMac.app', **mehr):
            r = sp.run(['/bin/zsh', str(o/'tools/starter/app/applications.sh'), '--ready', str(ablage/name)], env=dict(env, **mehr), capture_output=True, text=True, timeout=60)
            return r.returncode, r.stdout.splitlines()[-1:] == [str(app)], [p.exists() and (p/'alt').exists() for p in (app, ablage/'Before.app')], sorted(p.name for p in app.parent.glob('.*'))
        for app, mehr in ((self.d/'apps/HybridMac.app', {}), (o/'aus/HybridMac.app', dict(WINMAC_HYBRID_PFADE='x'))):
            self.start(**mehr)
            shutil.copytree(app, ablage/'HybridMac.app')
            (ablage/'HybridMac.app/alt').touch()
            app.rename(app.with_name('weg'))
            self.assertEqual(bereit(app, **mehr), (0, True, [True, False], []))       # noch keine da
            shutil.rmtree(app)
            app.with_name('weg').rename(app)
            for _ in range(2):                                             # nach einem Abbruch kommt derselbe Schritt noch einmal
                self.assertEqual(bereit(app, **mehr), (0, True, [True, False], []))
                (self.d/'bin/cp').write_text('#!/bin/sh\nexit 1\n')         # dann schreibt er nichts mehr: So geht es auch auf einer vollen Platte
                (self.d/'bin/cp').chmod(0o755)
            (self.d/'bin/cp').unlink()
            self.assertEqual(self.start(**mehr)[:2], ([str(app.relative_to(self.d))], 0))
            self.assertTrue((app/'alt').exists())
            self.assertEqual(bereit(app, 'Before.app', **mehr), (0, True, [False, False], []))      # und wieder die von vorher
            shutil.rmtree(ablage/'Before.app')
            app.parent.chmod(0o555)
            self.assertEqual(bereit(app, **dict(mehr, HOME='/dev/null'))[::2], (1, [False, False]))
            app.parent.chmod(0o755)
            self.assertNotIn('build', self.aufrufe())
            shutil.rmtree(ablage)

    def test_zweimal_im_selben_augenblick(self):
        """Der zweite Aufruf wartet und findet alles fertig. Ohne das schob er seine Kopie in die App, die der erste gerade hingelegt hatte"""
        o, cp = self.nachbau(fertig=True), self.d/'bin/cp'
        cp.write_text('#!/bin/sh\n/bin/cp "$@"; sleep 1\n')
        cp.chmod(0o755)
        (self.d/'apps').mkdir()
        env = dict(PATH='%s/bin:/usr/bin:/bin' % self.d, HOME=str(self.d), D=str(self.d), WINMAC_HYBRID_APPS=str(self.d/'apps'))
        beide = [sp.Popen(['/bin/zsh', str(o/'tools/starter/app/applications.sh')], env=env, stdout=sp.PIPE, text=True) for _ in range(2)]
        self.assertEqual([j.communicate(timeout=60)[0].splitlines()[-1] for j in beide], [str(self.d/'apps/HybridMac.app')]*2)
        self.assertEqual((sorted(p.name for p in (self.d/'apps').rglob('*')), self.aufrufe()), (['Contents', 'HybridMac.app', 'Info.plist'], ['build']))

    def test_rest_mit_altem_namen(self):
        """Laesst sich die App mit dem alten Namen nicht loeschen, liegt die neue trotzdem richtig, und das wird auch gesagt"""
        o = self.nachbau(fertig=True)
        self.start()
        alt = self.d/'apps/WinMac Hybrid.app/Contents'
        shutil.copytree(self.d/'apps/HybridMac.app', alt.parent)
        shutil.rmtree(self.d/'apps/HybridMac.app')
        alt.chmod(0o555)
        self.addCleanup(alt.chmod, 0o755)
        was, _, bild = self.start()
        self.assertEqual((was, 'could not be put' in bild, (o/'aus/HybridMac.app').exists()), (['apps/HybridMac.app'], False, False), bild)

    def test_fremde_app_bleibt(self):
        """Nur die eigene App wird ersetzt. Alles andere mit diesem Namen bleibt, wie es ist"""
        self.nachbau(fertig=True)
        self.nachbau('zweites', fertig=True)
        app = self.d/'apps/HybridMac.app'
        self.start('zweites')                                                # dieselbe App, aber aus einem anderen Ordner, den es noch gibt
        vorher = (app/'Contents/Info.plist').read_bytes()
        was, _, bild = self.start()
        self.assertEqual((was, 'Another HybridMac' in bild, (app/'Contents/Info.plist').read_bytes()), (['repo/aus/HybridMac.app'], True, vorher), bild)
        shutil.rmtree(app)
        (app/'Contents').mkdir(parents=True)                                 # ein anderes Programm mit diesem Namen
        (app/'Contents/Info.plist').write_text('<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>org.anders</string></dict></plist>')
        self.assertEqual((self.start()[0], sorted(p.name for p in (app/'Contents').iterdir())), (['repo/aus/HybridMac.app'], ['Info.plist']))
        shutil.rmtree(app)
        app.symlink_to(self.d/'home')
        self.assertEqual((self.start()[0], app.is_symlink()), (['repo/aus/HybridMac.app'], True))

    def test_ohne_recht_auf_programme(self):
        """Ohne Schreibrecht in den eigenen Ordner Programme, ohne Passwort. Vorschau und Pruefungen legen dort nie etwas ab"""
        self.nachbau(fertig=True)
        was, _, bild = self.start(WINMAC_HYBRID_PFADE=str(self.d/'pfade.json'))
        self.assertEqual((was, list((self.d/'apps').iterdir()), 'HybridMac is open.' in bild), (['repo/aus/HybridMac.app'], [], True), bild)
        (self.d/'apps').chmod(0o555)
        self.addCleanup((self.d/'apps').chmod, 0o755)
        was, bau, bild = self.start()
        self.assertEqual((was, bau, 'Applications in your home folder. Open it there' in bild), (['home/Applications/HybridMac.app'], 0, True), bild)
        self.assertEqual(self.start()[:2], (['home/Applications/HybridMac.app'], 0))

    def test_fenster_laesst_sich_nicht_bauen(self):
        self.nachbau(fertig=True)
        code, bild, log = self.lauf(text='exec "$D/repo/Start.command"', BROKEN='1')
        self.assertEqual((code, log, 'could not be built' in bild, list((self.d/'apps').iterdir())), (1, ['build'], True, []), bild)

    def test_readme_nennt_dieselbe_zeile(self):
        zeile = re.search(r'^#   (/bin/zsh -c .*)$', TEXT, re.M)[1]
        self.assertTrue(zeile.endswith('/TheHandsomeShr3k/HybridMac/main/install.sh)"'))
        for name in ('README.md', 'GUIDE.md'):
            self.assertEqual((REPO/name).read_text(encoding='utf-8').count(zeile), 1, name)


if __name__ == '__main__':
    unittest.main()
