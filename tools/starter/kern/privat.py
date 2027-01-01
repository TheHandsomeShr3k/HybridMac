# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Was ein Protokoll nie verlassen darf: Name, Benutzerordner, Name und Nummern des Macs, Netz- und Mailadressen, GitHub-Name,
Zugangsschluessel, der Ort des Spiels. Und weil ein Klick das Log in eine oeffentliche Meldung bringt (bericht.teilen), auch nichts aus dem Spiel: keine Namen
seiner Dateien und Ordner, keine Titelnummer. Vor dem Packen wird es ersetzt und danach noch einmal gesucht (pruefen/test_protokoll.py)."""
import json
import os
import pwd
import re
import subprocess as sp
import unicodedata
from pathlib import Path

from . import spiel

SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
REPO = Path(__file__).resolve().parents[3]
OEFFENTLICH = {'sahib453'}      # der Autor des Originals, steht in NOTICE
MUSTER = (
    (re.compile(r'\b(?:gh[pousr]_|github_pat_|glpat-|sk-|xox[abprs]-)[\w-]{16,}'), '<TOKEN>'),
    (re.compile(r'(?i)\b(bearer|token|password|passwort|secret)(["\']?\s*[:=]\s*["\']?|\s+)[\w.~+/=-]{12,}'), r'\1\2<TOKEN>'),
    (re.compile(r'(?<![\w.+-])[\w.+-]+@[\w-]+(?:\.[\w-]+)+'), '<EMAIL>'),      # vorn verankert, sonst dauern lange Zahlenketten ewig
    # Nummern im Netz stehen auch zwischen Unterstrichen und am Ende eines Satzes, darum hier nie \b oder \w als Grenze
    (re.compile(r'(?i)(?<![0-9a-z])(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}(?![0-9a-z])'), '<MAC>'),
    (re.compile(r'(?i)(?<![0-9a-z:])(?:[0-9a-f]{1,4}:){4,7}[0-9a-f]{1,4}(?![0-9a-z:])'), '<IP>'),
    # Mit :: gekuerzt. Ohne eine Ziffer darin waere es ein Name aus dem Quelltext, wie abc::def
    (re.compile(r'(?i)(?<![0-9a-z:])(?=[a-f:]*\d)(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4}){0,6})?::(?:[0-9a-f]{1,4}(?::[0-9a-f]{1,4}){0,6})?(?:%\w+)?(?![0-9a-z:])'), '<IP>'),
    (re.compile(r'(?<![0-9A-Za-z.])(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)(?![0-9A-Za-z]|\.\d)'), '<IP>'),
    (re.compile(r'(?i)("?(?:crashreporterkey|sleepwakeuuid|bootsessionuuid|deviceidentifierforvendor|incident(?:_id)?|bug_report_uuid|serial(?:number)?)"?'
                r'\s*[:=]\s*"?)[\w-]{8,}'), r'\1<ID>'),
    (re.compile(r'(?i)((?:/|\\+)Users(?:/|\\+))(?!Shared\b|Public\b|crossover\b|<)[^/\\\s"\':;,)\]]+'), r'\1<USER>'),
    (re.compile(r'(/Volumes/)(?!<)[^/\s"\':;,)\]]+'), r'\1<DISK>'),
    # macOS nennt im Namen seines Berichts, welches Programm die Grafikkarte gerade benutzt hat
    (re.compile(r'(gpuEvent-)(?!wine|winmac|_unknown_|other-)[^\n"/]*?-(?=\d{4}-\d\d-\d\d)', re.I), r'\1other-'),
    # Wen das Spiel im Netz sucht: Server, und in jedem Log diesen Mac, so wie er dort heisst. Das kann ein alter Name sein oder der einer Firma
    (re.compile(r'(\b(?:blocked|loopback) destination=)(?!<|any\b|WPAD/PAC)[^\s"]+'), r'\1<HOST>'))


def _pfad(vorn, gleich, sonst=''):
    """Zwei Muster: was hinter `vorn` von einem Pfad noch kommt. Steht `gleich` davor, bis zum naechsten Anfuehrungszeichen, sonst bis zum naechsten Leerzeichen (oder
    weiter, wenn der Pfad erst danach mit einer Endung und einem Anfuehrungszeichen aufhoert). Davon bleiben nur # und die Endung: "G:#.txt"."""
    weiter = r' (?=[^"=\n]*\.\w{1,8}\\*")'
    return ((re.compile(vorn+gleich+r'[\\/]+(?![\\/<])[^"\n]*?(\.\w{1,8})?(\\*")'), r'\1#\2\3'),
            (re.compile(vorn+sonst+r'[\\/]+(?![\\/<"])(?:[^\s"\'<>|,;:()\[\]]|'+weiter+r')+?(\.\w{1,8})?(?=[^\S ]|["\'<>|,;:()\[\]]|(?!'+weiter+r') |\\*"|\Z)'), r'\1#\2'))


# Was aus dem Spiel kommt. Unser Programm zeigt ihm seine Ordner als eigene Laufwerke, darum gehoert dort alles ihm; C: ist Wine, Z: der Mac
SPIEL = (
    (re.compile(r'(?i)(winmac[\\/]+data[\\/]+)[0-9a-f]{8}(?![0-9a-z])'), r'\1<TITLE>'),
    (re.compile(r'(?i)(0{8}-0000-0000-0000-)0000(?!0{8})[0-9a-f]{8}(?![0-9a-z])'), r'\1<TITLE>'),
    (re.compile(r'(?im)^(title +)[0-9a-f]{8}(?![0-9a-z])'), r'\1<TITLE>'),
    *_pfad('(:)', '(?<="[ABD-Yabd-y]:)', '(?:(?<=[^A-Za-z0-9][ABD-Yabd-y]:)|(?<=\\A[ABD-Yabd-y]:))'),
    *(x for w in ('<GAME>', '/Volumes/<DISK>') for x in _pfad('(%s)' % w, '(?:(?<="%s)|(?<="Z:%s))' % (w, w))),
    (re.compile(r'("(?:\w:|[\\/~<])[^"\n]*?<TITLE>)[\\/]+(?![\\/<])[^"\n]*?(\.\w{1,8})?(\\*")'), r'\1#\2\3'), *_pfad('(<TITLE>)', '(?!)'),
    # Ein Name ohne Laufwerk davor, und was das Spiel sonst selbst benennt
    (re.compile(r'(\b(?:path|dir|container|blob|file|name|id|uri|exe|args|a title DLL failed dll)=\\*")(?![<~#"\\]|[A-Za-z]:|/(?:Volumes|Users)/<)[^"\n]+?(\.\w{1,8})?(\\*")'), r'\1#\2\3'),
    (re.compile(r'(\burl=\\*"\w+://)(?!#|[\w.-]+\.xboxlive\.com/)[^"\n]+'), r'\1#'), (re.compile(r'(\brelaunched .*?\bargs=\[)(?!#)[^\n]+(?=\])'), r'\1#'),
    (re.compile(r'(?m)^((?:title dll|bound) +)(?![<#])[^\s:]+?(\.\w{1,8})?(?=[\s:])'), r'\1#\2'))
DATEI = re.compile(r'(?<![\w.~-])([\w~-][\w.~-]*)(\.\w{1,8})(?![\w~-])')
EIGENE = re.compile(r'(?m)^(?:title dll|bound) +([^\s:<#]+\.\w{1,8})(?=[\s:])')     # die Bibliotheken neben dem Spiel, auch wenn seine Platte nicht mehr da ist
# Was das Spiel selbst sagt. Die Worte bleiben, sie nennen vielleicht den Fehler. Alles darin, was nach Datei oder Ordner aussieht, nicht
GESAGT = re.compile(r'(?m)^(\S+Z +[A-Z]+ title: |  title said: )(.+)')
ORT = re.compile(r'[^\s"\'(),;<>#]*[\\/][^\s"\'(),;]*|(?<![\w.~#-])[\w~-][\w.~-]*(?=\.[A-Za-z]\w{0,7}(?![\w~-]))')
# Diese Namen hat jedes Spiel fuer die Konsole, oder sie sind unsere: Sie stehen im Quelltext dieses Repos, und ohne sie versteht niemand ein Protokoll
BEKANNT = {*spiel.KONSOLE, spiel.ANGABEN.lower(), 'game.log', 'summary.txt', 'summary.json', 'seconds.csv', 'frames.csv', 'chip-shares.csv', 'threads.csv', 'buffers.csv', 'guard.txt', 'wine.txt'}
# Ein Absturzbericht von macOS nennt ausserdem dieses Geraet, das Programm, aus dem der Starter kam, und ein paar Befehle des Programms
ABSTURZ = ((re.compile(r'("(?:crashReporterKey|incident|incident_id|bootSessionUUID|sleepWakeUUID|logWritingSignature|rolloutId|experimentId|treatmentId|coalitionName|'
                       r'responsibleProc|parentProc|beforePC|atPC)"\s*:\s*)"[^"]*"'), r'\1"-"'),
           (re.compile(r'("factorPackIds"\s*:\s*)(?:\[[^\]]*\]|\{[^}]*\}|"[^"]*")'), r'\1"-"'),
           (re.compile(r'("process_name"\s*:\s*)"(?!wine|winmac|<)[^"]*"', re.I), r'\1"other"'))
PLATZHALTER = {w.lower() for _, ersatz in MUSTER for w in re.findall(r'<([A-Z]+)>', ersatz)}|{'mac', 'name', 'game', 'exe', 'github'}
# So heissen das Konto und der Mac bei vielen. Das ist kein Name, und das Wort steht in jedem Protokoll bei den Angaben zum Geraet. Der Benutzerordner wird trotzdem ersetzt
GERAET = re.compile(r'(?i)(?:apple[\W_]*)?i?mac[\W_]*(?:book)?[\W_]*(?:pro|air|mini|studio)?[\W_]*\d*[\W_]*(?:local)?')
LANG = 5        # ab so vielen Zeichen steht ein Name kaum zufaellig in einem anderen Wort
GITHUB = re.compile(r'(?i)(github\.com[/:])([\w.-]+)(?=/)')
# Die Felder der Zusammenfassung heissen, wie dieser Quelltext sie nennt, und in diesen hier stehen auch nur Zahlen, Worte von uns und Angaben zum Geraet. Ein Name, der zufaellig genauso lautet, bleibt
# darin stehen: Bei jemandem, der Max heisst, hiess "thermal_max" sonst "thermal_<USER>" und sein M4 Max "M4 <USER>", und "Share log..." brach ab. Nur bei den anderen Programmen kommt auch das Feld von aussen
FELD, ANDERE = re.compile(r'[A-Za-z_]\w*'), 'other_programs'
EIGENE_FELDER = {'format', 'app', 'level', 'version', 'launcher', 'ended', 'mac', 'profile', 'settings', 'performance', 'benchmark', 'benchmark_run', 'confirmed_by_log', 'stutters', 'guard'}
PLATZ = re.compile('<[A-Z ]+>')
ZUSAMMENFASSUNG = 'summary.txt', 'summary.json'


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
    teile = [] if GERAET.fullmatch(voll) else [w for w in voll.split() if len(w) > 2]      # "MacBook Pro": auch "Pro" ist dann kein Name
    t = _aus('/usr/sbin/ioreg', '-rd1', '-c', 'IOPlatformExpertDevice')
    try:
        platten = [n for n in os.listdir('/Volumes') if not n.startswith('.') and n != 'Macintosh HD']
    except OSError:
        platten = []
    return {'<USER>': [voll, *teile, ich.pw_name], '<DISK>': platten,
            '<MAC NAME>': [_aus('/usr/sbin/scutil', '--get', n).strip() for n in ('ComputerName', 'LocalHostName', 'HostName')],
            '<ID>': re.findall(r'"IOPlatform(?:SerialNumber|UUID)" = "([^"]+)"', t), '<GITHUB>': [github_name()]}


def wortmuster(w):
    """Ein persoenliches Wort. Ein langes wird ueberall gefunden, auch mit einem Buchstaben oder einer Ziffer daran ("Karlas", "karla1"). Ein kurzes
    nur fuer sich, mit s oder mit Ziffern: Sonst verschwaende "Jan" auch aus "January"."""
    if len(w) >= LANG:
        return re.compile(re.escape(w), re.I)
    return re.compile(r'(?<![A-Za-z0-9])'+re.escape(w)+r'(?=s?\d*(?![A-Za-z0-9]))', re.I)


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
        # Ein Pfad steht im Protokoll wie auf dem Mac, wie unter Windows und mit doppelten Strichen, und seine Umlaute in einem Stueck oder zerlegt
        self.wege = []
        for p, ersatz in dict.fromkeys((unicodedata.normalize(f, p), e) for p, e in wege for f in ('NFC', 'NFD')):
            for form in dict.fromkeys((p, p.replace('/', '\\'), p.replace('/', '\\\\'), p.replace(' ', '%20'))):
                self.wege.append((re.compile(re.escape(form)+r'(?![\w-])', re.I), ersatz))
        worte = {unicodedata.normalize(f, w): k for k, liste in self.mac.items() for w in liste for f in ('NFC', 'NFD')
                 if w.lower() not in PLATZHALTER and not GERAET.fullmatch(w) and (len(w) > 2 or not w.isascii())}      # "ms" und "gb" sind auch Einheiten
        self.worte = [(wortmuster(w), worte[w]) for w in sorted(worte, key=len, reverse=True)]       # das laengste zuerst, sonst bliebe ein Stueck uebrig
        self.dateien = set(namen(orte.spiel))-BEKANNT if orte is not None and orte.spiel else set()
        nummer = spiel.angaben(orte.spiel) if orte is not None and orte.spiel else 0
        self.spiel = ((re.compile(r'(?i)(?<![0-9a-z])(?:0x)?0*%08x(?![0-9a-z])' % nummer), '<TITLE>'),)*bool(nummer)+SPIEL

    def fremd(self, m):
        """Ist das eine Datei des Spiels? Sie liegt in seinem Ordner, oder es ist eines seiner Archive."""
        return m[0].lower() in self.dateien or m[2].lower().endswith('pf')

    def __call__(self, text, namen=True):
        for muster, ersatz in self.wege:
            text = muster.sub(lambda m: ersatz, text)
        for muster, ersatz in MUSTER:
            text = muster.sub(ersatz, text)
        text = GITHUB.sub(lambda m: m[0] if m[2].lower() in OEFFENTLICH else m[1]+'<GITHUB>', text)
        self.dateien.update({m[1].lower() for m in EIGENE.finditer(text)}-BEKANNT)
        for muster, ersatz in (*self.worte*namen, *self.spiel):
            text = muster.sub(ersatz, text)
        text = GESAGT.sub(gesagt, text)
        return DATEI.sub(lambda m: '#'+m[2] if self.fremd(m) else m[0], text)

    def absturz(self, text):
        """Dasselbe fuer einen Absturzbericht von macOS (.ips). Darin steht \\/ fuer /."""
        text = text.replace('\\/', '/')
        for muster, ersatz in ABSTURZ:
            text = muster.sub(ersatz, text)
        return self(text)

    def angaben(self, z, tun=None):
        """Dasselbe fuer die Zusammenfassung, solange sie noch keine Datei ist: `tun` mit jedem Text darin, der nicht von uns ist (EIGENE_FELDER)"""
        def gehen(z, auch_felder):
            if isinstance(z, dict):
                return Felder((n if FELD.fullmatch(n) and not auch_felder else tun(n), gehen(w, auch_felder)) for n, w in z.items())
            return tun(z) if isinstance(z, str) else [gehen(w, auch_felder) for w in z] if isinstance(z, (list, tuple)) else z
        tun = tun or self
        return Felder((n, w if n in EIGENE_FELDER else gehen(w, n == ANDERE)) for n, w in z.items())

    def datei(self, name, text):
        """Eine Datei des Pakets. Was in der Zusammenfassung ein Name sein kann, ist schon heraus (angaben), und die erste Zeile einer Tafel nennt ihre Spalten"""
        kopf = text[:text.find('\n')+1] if name.endswith('.csv') else ''
        return kopf+self(text[len(kopf):], namen=name not in ZUSAMMENFASSUNG)

    def reste_der_datei(self, name, text):
        """Der zweite Blick in eine Datei des Pakets, und in ihren Namen"""
        if name not in ZUSAMMENFASSUNG:
            return self.reste(text[text.find('\n')+1:] if name.endswith('.csv') else text+name)
        texte = []
        if name.endswith('.json'):
            self.angaben(json.loads(text), lambda t: texte.append(t) or t)
        return sorted({*self.reste(text, namen=False), *self.reste('\n'.join(texte))})

    def reste(self, text, namen=True):
        """Was doch noch drin waere. Leer = darf raus."""
        funde = {k for m, k in self.worte*namen+self.wege if m.search(text)} | {'<FILE>' for m in DATEI.finditer(text) if self.fremd(m)}
        funde |= {'<FILE>' for m in GESAGT.finditer(text) if gesagt(m) != m[0]}
        return sorted(funde | {re.sub(r'\\\d', '', e) for m, e in (*MUSTER, *self.spiel) if m.search(text)})


class Felder(dict):
    """Die Zusammenfassung eines gespeicherten Logs. Bis 2026-12-30-5 traf der Filter auch ihre Felder (EIGENE_FELDER): Wo "thermal_max" fehlt und "thermal_<USER>" steht, ist das gemeint."""
    def __missing__(self, feld):
        passen = [n for n in self if PLATZ.search(n) and re.fullmatch('.+'.join(map(re.escape, PLATZ.split(n))), feld)]
        if not passen:
            raise KeyError(feld)
        return self[max(passen, key=lambda n: len(PLATZ.sub('', n)))]      # "r<USER>ed" vor "<USER>", das auf alles passt


def gesagt(m):
    return m[1]+ORT.sub('#', m[2])


def namen(ordner):
    """Die Namen der Dateien im Ordner des Spiels, klein geschrieben. Ein Laufwerk, das nicht antwortet, hat eben keine."""
    aus = []
    for _, _, dateien in os.walk(ordner):
        aus += [n.lower() for n in dateien if '.' in n]
        if len(aus) > 20000:
            break
    return aus
