# SPDX-License-Identifier: GPL-3.0-or-later
"""Was ein Protokoll nie verlassen darf: Name, Benutzerordner, Name und Nummern des Macs, Netz- und Mailadressen, GitHub-Name,
Zugangsschluessel, der Ort des Spiels. Vor dem Packen wird es ersetzt und danach noch einmal gesucht (pruefen/test_protokoll.py)."""
import os
import pwd
import re
import subprocess as sp
from pathlib import Path

SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
REPO = Path(__file__).resolve().parents[3]
OEFFENTLICH = {'sahib453'}      # der Autor des Originals, steht in NOTICE
MUSTER = (
    (re.compile(r'\b(?:gh[pousr]_|github_pat_|glpat-|sk-|xox[abprs]-)[\w-]{16,}'), '<TOKEN>'),
    (re.compile(r'(?i)\b(bearer|token|password|passwort|secret)(["\']?\s*[:=]\s*["\']?|\s+)[\w.~+/=-]{12,}'), r'\1\2<TOKEN>'),
    (re.compile(r'(?<![\w.+-])[\w.+-]+@[\w-]+(?:\.[\w-]+)+'), '<EMAIL>'),      # vorn verankert, sonst dauern lange Zahlenketten ewig
    (re.compile(r'(?i)\b(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}\b'), '<MAC>'),
    (re.compile(r'(?i)(?<![\w:])(?:[0-9a-f]{1,4}:){4,7}[0-9a-f]{1,4}(?![\w:])|\bfe80::[0-9a-f:]+(?:%\w+)?'), '<IP>'),
    (re.compile(r'(?<![\w.])(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)(?![\w.])'), '<IP>'),
    (re.compile(r'(?i)("?(?:crashreporterkey|sleepwakeuuid|incident(?:_id)?|bug_report_uuid|serial(?:number)?)"?\s*[:=]\s*"?)[\w-]{8,}'), r'\1<ID>'),
    (re.compile(r'((?:/|\\+)Users(?:/|\\+))(?!Shared\b|Public\b|crossover\b|<)[^/\\\s"\':;,)\]]+'), r'\1<USER>'),
    (re.compile(r'(/Volumes/)(?!<)[^/\s"\':;,)\]]+'), r'\1<DISK>'))
GITHUB = re.compile(r'(?i)(github\.com[/:])([\w.-]+)(?=/)')


def _aus(*befehl):
    try:
        return sp.run(befehl, env=SYSENV, capture_output=True, text=True, errors='replace', timeout=6).stdout
    except (OSError, sp.SubprocessError):
        return ''


def github_name():
    """Wem die eigene Kopie dieses Repos gehoert, aus dessen Einstellungen. Fragt nicht im Netz."""
    try:
        m = GITHUB.search((REPO/'.git/config').read_text(encoding='utf-8', errors='replace'))
    except OSError:
        return ''
    return m[2] if m and m[2].lower() not in OEFFENTLICH else ''


def dieser_mac():
    """{Ersatz: [Woerter]}, was auf diesem Mac persoenlich ist."""
    ich = pwd.getpwuid(os.getuid())
    voll = ich.pw_gecos.split(',')[0].strip()
    t = _aus('/usr/sbin/ioreg', '-rd1', '-c', 'IOPlatformExpertDevice')
    try:
        platten = [n for n in os.listdir('/Volumes') if not n.startswith('.') and n != 'Macintosh HD']
    except OSError:
        platten = []
    return {'<USER>': [voll, *(w for w in voll.split() if len(w) > 2), ich.pw_name], '<DISK>': platten,
            '<MAC NAME>': [_aus('/usr/sbin/scutil', '--get', n).strip() for n in ('ComputerName', 'LocalHostName', 'HostName')],
            '<ID>': re.findall(r'"IOPlatform(?:SerialNumber|UUID)" = "([^"]+)"', t), '<GITHUB>': [github_name()]}


class Sauber:
    """Aufrufbar: Text hinein, Text ohne Persoenliches heraus."""

    def __init__(self, orte=None, mac=None, haus=None):
        self.mac = {k: [w for w in v if w] for k, v in (dieser_mac() if mac is None else mac).items()}
        platten = sorted(self.mac.pop('<DISK>', ()), key=len, reverse=True)      # nur hinter /Volumes, ihr Name kann ein Alltagswort sein
        haus = str(haus or Path.home())
        wege = []
        if orte is not None and orte.spiel:
            wege += [(str(orte.spiel), '<GAME>')]+([(orte.exe_name, '<GAME EXE>')] if orte.exe_name else [])
        wege += [(haus, '~')]+[('/Volumes/'+n, '/Volumes/<DISK>') for n in platten]
        # Ein Pfad steht im Protokoll wie auf dem Mac, wie unter Windows und mit doppelten Strichen
        self.wege = []
        for p, ersatz in wege:
            for form in dict.fromkeys((p, p.replace('/', '\\'), p.replace('/', '\\\\'), p.replace(' ', '%20'))):
                self.wege.append((re.compile(re.escape(form)+r'(?![\w-])', re.I), ersatz))
        self.worte = [(re.compile(r'(?<![A-Za-z0-9])'+re.escape(w)+r'(?![A-Za-z0-9])', re.I), k)
                      for k, liste in self.mac.items() for w in sorted(set(liste), key=len, reverse=True)]

    def __call__(self, text):
        for muster, ersatz in self.wege:
            text = muster.sub(lambda m: ersatz, text)
        for muster, ersatz in MUSTER:
            text = muster.sub(ersatz, text)
        text = GITHUB.sub(lambda m: m[0] if m[2].lower() in OEFFENTLICH else m[1]+'<GITHUB>', text)
        for muster, ersatz in self.worte:
            text = muster.sub(ersatz, text)
        return text

    def reste(self, text):
        """Was doch noch drin waere. Leer = darf raus."""
        funde = {k for m, k in self.worte+self.wege if m.search(text)}
        return sorted(funde | {re.sub(r'\\\d', '', e) for m, e in MUSTER if m.search(text)})
