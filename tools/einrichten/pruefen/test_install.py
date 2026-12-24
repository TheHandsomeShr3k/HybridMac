# SPDX-License-Identifier: GPL-3.0-or-later
"""install.sh: die eine Zeile aus dem README, in einem echten Terminal (pty), aber mit Attrappen fuer jeden Befehl, der etwas laedt oder aendert.
Nichts wird geladen, nichts installiert.   /usr/bin/python3 -I -B tools/einrichten/pruefen/test_install.py"""
import os
import pty
import re
import select
import shutil
import tempfile
import time
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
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
    'git': 'echo "git $*" >> "$D/log"; [ -n "$OFFLINE" ] && exit 128; mkdir -p "$4/.git"; printf "#!/bin/sh\\necho start-command >> $D/log\\nread x && echo \\"setup: \\$x\\" >> $D/log\\n" > "$4/Start.command"; chmod +x "$4/Start.command"',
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

    def lauf(self, *antworten, macos='27.2.1', chip='1', text=None, frist=20, **mehr):
        """(Rueckgabe, Bildschirm, Aufrufe der Attrappen). Jede Frage bekommt die naechste Antwort."""
        text = (TEXT if text is None else text).rstrip('\n').replace(ROSETTA, str(self.d/'rosetta'))
        env = dict(PATH='%s/bin:/usr/bin:/bin' % self.d, HOME=str(self.d/'home'), D=str(self.d), MACOS=macos, CHIP=chip, HOMEBREW_PREFIX=str(self.d/'brew'), TERM='dumb', **mehr)
        (self.d/'home').mkdir(exist_ok=True)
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
        code, bild, log = self.lauf('n', 'y', 'password', 'y', 'A', 'y')
        self.assertEqual(code, 0, bild)
        self.assertEqual([x.split()[0] for x in log], ['curl', 'brew-installer', 'softwareupdate', 'licence:', 'git', 'start-command', 'setup:'], bild)
        self.assertEqual(log[4], 'git clone --quiet https://github.com/TheHandsomeShr3k/WinMac-Hybrid %s/home/WinMac-Hybrid' % self.d)
        self.assertEqual(log[-1], 'setup: y')                              # Start.command fragt im selben Fenster weiter
        self.assertIn('CrossOver Preview', bild)

    def test_nur_die_werkzeuge_fehlen(self):
        self.fertig('brew', 'rosetta')
        code, bild, log = self.lauf('n', 'y', 'n')
        self.assertEqual((code, [x.split()[0] for x in log]), (0, ['xcode-select', 'git', 'start-command', 'setup:']), bild)

    def test_alles_da(self):
        self.fertig('brew', 'tools', 'rosetta')
        code, bild, log = self.lauf('y', 'y')
        self.assertEqual((code, log[0].split()[0], log[1].split()[0]), (0, 'open', 'git'), bild)
        code, bild, log = self.lauf('n', 'y')                              # noch einmal: nichts wird neu geladen
        self.assertEqual(sum(x.startswith('git') for x in log), 1, bild)
        self.assertIn('already in', bild)

    def test_nein_laesst_alles_wie_es_ist(self):
        code, bild, log = self.lauf('n', 'n')
        self.assertEqual((code, log), (1, []), bild)
        self.assertFalse((self.d/'home/WinMac-Hybrid').exists())
        self.fertig('brew', 'tools')
        code, bild, log = self.lauf('n', 'n')
        self.assertEqual((code, log), (1, []), bild)

    def test_fremder_ordner_bleibt(self):
        self.fertig('brew', 'tools', 'rosetta')
        (self.d/'home/WinMac-Hybrid').mkdir(parents=True)
        (self.d/'home/WinMac-Hybrid/mein.txt').write_text('x', encoding='utf-8')
        code, bild, log = self.lauf('n')
        self.assertEqual((code, log), (1, []), bild)
        self.assertIn('Nothing was changed there', bild)
        self.assertEqual([p.name for p in (self.d/'home/WinMac-Hybrid').iterdir()], ['mein.txt'])

    def test_falscher_mac(self):
        for mehr, wort in ((dict(macos='14.7'), 'macOS 15'), (dict(chip='0'), 'Intel')):
            code, bild, log = self.lauf(**mehr)
            self.assertEqual((code, log), (1, []), bild)
            self.assertIn(wort, bild)

    def test_altes_macos_ohne_hybrid(self):
        self.fertig('brew', 'tools', 'rosetta')
        _, bild, _ = self.lauf('n', 'n', macos='26.4')
        self.assertIn('Hybrid mode needs macOS 27', bild)
        self.assertNotIn('CrossOver', bild)

    def test_ohne_netz(self):
        code, bild, log = self.lauf('n', 'y', OFFLINE='1')
        self.assertEqual((code, [x.split()[0] for x in log]), (1, ['curl']), bild)
        self.fertig('brew', 'tools', 'rosetta')
        code, bild, _ = self.lauf('n', OFFLINE='1')
        self.assertEqual(code, 1, bild)
        self.assertIn('Is this Mac online?', bild)

    def test_abgeschnittener_download_tut_nichts(self):
        letzte = TEXT.rstrip('\n').rindex('\n')
        for ende in [letzte*i//12 for i in range(1, 13)]:
            _, bild, log = self.lauf(text=TEXT[:ende], frist=5)
            self.assertEqual((log, '[y/N]' in bild), ([], False), ende)

    def test_start_command_nimmt_eine_ganze_zeile(self):
        """Das echte Start.command mit ausgedachtem Starter und Setup: y und Enter beantwortet genau eine Frage, nicht gleich noch die naechste mit Nein"""
        o = self.d/'repo'
        for name, tun in (('tools/starter/starter.py', 'import sys; sys.exit(1)'), ('tools/starter/app/build.sh', '#!/bin/sh\nexit 1'),
                          ('tools/einrichten/einrichten.py', 'import time; time.sleep(.4); print("antwort: <%s>" % input("Download it? [y/N] "))')):
            (o/name).parent.mkdir(parents=True, exist_ok=True)
            (o/name).write_text(tun+'\n', encoding='utf-8')
            (o/name).chmod(0o755)
        shutil.copy(REPO/'Start.command', o/'Start.command')
        self.fertig('tools')
        for antworten, soll in ((['y', 'yes'], 'antwort: <yes>'), (['n'], ''), ([''], '')):
            _, bild, _ = self.lauf(*antworten, text='exec "$D/repo/Start.command"')
            self.assertEqual(('antwort' in bild, soll in bild), (bool(soll), True), bild)
            self.assertIn('press Enter', bild)

    def test_readme_nennt_dieselbe_zeile(self):
        zeile = re.search(r'^#   (/bin/zsh -c .*)$', TEXT, re.M)[1]
        self.assertTrue(zeile.endswith('/TheHandsomeShr3k/WinMac-Hybrid/main/install.sh)"'))
        for name in ('README.md', 'GUIDE.md'):
            self.assertEqual((REPO/name).read_text(encoding='utf-8').count(zeile), 1, name)


if __name__ == '__main__':
    unittest.main()
