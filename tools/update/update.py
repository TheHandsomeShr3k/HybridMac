#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Updates for HybridMac. Nothing is built or switched without your call.

  update.py status              what is installed here (no network)
  update.py check [--auto]      look for changes of this repo on GitHub, with your own git or gh sign-in. With --auto the way
                                the window does it when it opens: quietly, without any sign-in, and at most every 3 hours
  update.py auto [on|off]       may the window look by itself? It may until you say off
  update.py install [--yes]     get them, build next to the old version, test, then switch
  update.py switch ID           use a version that is already built
  update.py back                go back to the version before
  update.py original check      newest version of the original WinMac, and what is new in it
  update.py original install [TAG]   set it up next to this one, in a folder of its own
  update.py upstream-check [TAG]     for developers: would the original's changes merge into ours?

A check loads what is new into the hidden folder .git and changes no file of yours. It sends nothing about you.
Texts from GitHub are only shown. They are never run, and no link in them is opened."""
import argparse
import contextlib
import fcntl
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess as sp
import sys
import tempfile
import threading
import time
from pathlib import Path

HIER = Path(__file__).resolve().parent
REPO = HIER.parents[1]
sys.path.insert(0, str(REPO/'tools/starter'))
from kern import lauf, original, wache, werkstatt             # noqa: E402
from kern.kopie import muss                                    # noqa: E402
from kern.orte import ORDNER, SCHUTZ, Orte, bauart, kennt      # noqa: E402

BASIS = json.loads((HIER/'base.json').read_text(encoding='utf-8'))
ZWEIG = 'main'
GEHOLT = 'refs/remotes/origin/'+ZWEIG                   # so weit hat die letzte Suche geholt
NEUES = 'tools/update/changes.json'                     # was jedes Update geaendert hat und fuer welche Chips, fuer das Fenster. Die Regeln dazu: DEVELOPING.md
ALLE_S = 3*3600                                         # oefter sucht das Fenster nicht von selbst
SPAETER_S = 24*3600                                     # so lange schweigt es nach "Later" von demselben Stand
NUR = ('-c', 'protocol.allow=never', '-c', 'protocol.https.allow=always', '-c', 'protocol.ssh.allow=always')
EIGENE_ADRESSE = re.compile(r'(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)[\w.-]+/[\w.-]+?(?:\.git)?/?')
STABIL = re.compile(r'v(\d+)\.(\d+)\.(\d+)')
KENNUNG = re.compile(r'[0-9a-f]{7,40}(?:-[0-9a-f]{6})?')      # mit Anhang: aus einem Stand mit eigenen Aenderungen gebaut
# Daraus rechnet der Uebersetzer den Schluessel des Shader-Speichers (crates/winmac-shader/build.rs, shader_cache.rs)
SCHLUESSEL = re.compile(r'crates/winmac-shader/(?:src/.*|Cargo\.toml|build\.rs)|Cargo\.lock|rust-toolchain\.toml|crates/winmac-gpu/src/shader_cache\.rs')
NIE_HINEIN = ('shaders/replace', 'shader-replace')      # Shader kommen nie in dieses Repo, auch nicht aus dem Original
ARCHIV, GIT_MB = 'tools/update/archiv.txt', 7           # der Commit eines ZIP von GitHub (.gitattributes) und die Groesse der Git-Daten dazu
VOM_ORIGINAL = REPO/'tools/einrichten/original.json'    # diese Dateien auch nicht, das Einrichten holt sie von dort (mit fester Pruefsumme)
GH = next((p for p in ('/opt/homebrew/bin/gh', '/usr/local/bin/gh') if os.access(p, os.X_OK)), '')
ALS_JSON = False


class Kein(ValueError):
    """Ein Grund, warum es gerade nicht geht. `art`: offline, no-access, local, none"""
    def __init__(self, art, text):
        super().__init__(text)
        self.art = art


def melden(art, text, **mehr):
    try:
        print(json.dumps(dict(mehr, v=1, art=art, text=text), ensure_ascii=False) if ALS_JSON else text, flush=True)
    except OSError:
        pass


def fremd(text, laenge=200):
    """Text von anderen: nur, was man sieht. So loest er im Terminal nichts aus, und kein unsichtbares Zeichen versteckt Woerter oder dreht sie um."""
    return ''.join(z if z.isprintable() else ' ' for z in text.strip()).strip()[:laenge]


def fragen(kennung, text):
    """Eine Frage der Einrichtung weitergeben: Vor jedem Herunterladen nennt sie Datei, Quelle und Groesse. Ohne Antwort heisst es nein."""
    if ALS_JSON:
        melden('question', text, id=kennung)
        return sys.stdin.readline().strip().lower() in ('y', 'yes')
    return sys.stdin.isatty() and input(text+' [y/N] ').strip().lower() in ('y', 'yes')


def umgebung(**mehr):
    """Fuer git: die vorhandene Anmeldung, aber nie eine Frage nach Kennwort oder Token."""
    e = {k: os.environ[k] for k in ('HOME', 'USER', 'LOGNAME', 'TMPDIR', 'SSH_AUTH_SOCK') if k in os.environ}
    e.update(PATH='/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C', LANG='C', GIT_TERMINAL_PROMPT='0',
             GIT_ASKPASS='/usr/bin/false', SSH_ASKPASS='/usr/bin/false', GCM_INTERACTIVE='never',
             GIT_SSH_COMMAND='ssh -oBatchMode=yes -oConnectTimeout=10', GIT_CONFIG_NOSYSTEM='0')
    return dict(e, **mehr)


def git_zeile(ort, *args):
    """git ohne Haken: Was gerade geladen wurde, darf nichts ausfuehren. Und ohne sein Aufraeumen nach dem Holen: Das liefe im Hintergrund weiter, auch neben
    dem Spiel."""
    return ['/usr/bin/git', '-c', 'core.hooksPath=/dev/null', '-c', 'maintenance.auto=false', *NUR, *(('-C', str(ort)) if ort else ()), *args]


def git(*args, ort=None, zeit=60, ok=(0,), **mehr):
    r = sp.run(git_zeile(ort, *args), env=umgebung(**mehr), stdin=sp.DEVNULL, capture_output=True, text=True, errors='replace', timeout=zeit)
    if r.returncode not in ok:
        raise Kein(*grund(r.stderr))
    return r.stdout.strip()


def grund(t):
    if re.search(r'(?i)could not resolve|unable to access.*(?:connect|resolve|timed out|network)|failed to connect|timed out|network is '
                 r'unreachable|operation too slow|connection (?:reset|refused)|no route to host', t):
        return 'offline', 'GitHub is not reachable. Please check the connection and try again.'
    if re.search(r'(?i)authentication failed|could not read (?:username|password)|permission denied|repository not found|access denied|'
                 r'terminal prompts disabled|requested url returned error: 40[134]|does not appear to be a git repository', t):
        return 'no-access', 'GitHub does not let this Mac in. Sign in once in Terminal with "gh auth login", then try again.'
    return 'error', 'git reports: '+fremd(t.strip().splitlines()[-1] if t.strip() else 'unknown error')


def zustand(orte):
    try:
        z = json.loads((orte.ordner/'update.json').read_text(encoding='utf-8'))
        return z if isinstance(z, dict) else {}
    except (OSError, ValueError):
        return {}


def merken(orte, **neu):
    orte.ordner.mkdir(parents=True, exist_ok=True)
    with nacheinander(orte.ordner):
        z = {k: v for k, v in dict(zustand(orte), **neu).items() if v is not None}
        tmp = orte.ordner/('update.json.%d' % os.getpid())
        tmp.write_text(json.dumps(z, ensure_ascii=False, indent=1), encoding='utf-8')
        os.replace(tmp, orte.ordner/'update.json')


@contextlib.contextmanager
def nacheinander(ort, warten=True):
    """An diesem Ordner arbeitet nur einer zur gleichen Zeit. Sonst kaemen sich die Suche beim Oeffnen und ein Klick in die Quere: git zum Beispiel scheitert,
    wenn zwei denselben Stand holen."""
    d = os.open(ort, os.O_RDONLY)
    try:
        fcntl.flock(d, fcntl.LOCK_EX | (0 if warten else fcntl.LOCK_NB))
        yield
    finally:
        os.close(d)


# --- 1. HybridMac selbst -------------------------------------------------------------------------------------------

def unser_repo(repo):
    """Adresse des eigenen Repos aus dieser Kopie. Fest eingebaut steht sie nirgends, sie enthaelt einen Namen."""
    if not (repo/'.git').exists():
        raise Kein('none', 'This folder is not a git copy, so it cannot be updated from here. Clone the repo with git or gh instead.')
    try:
        adresse = git('remote', 'get-url', 'origin', ort=repo)
    except Kein:
        raise Kein('none', 'This copy does not know its GitHub repo (no "origin").') from None
    if not EIGENE_ADRESSE.fullmatch(adresse):
        raise Kein('none', 'This copy does not come from github.com, so it is not updated from here.')
    return adresse


def archiv_stand(repo):
    """(Commit, Datum) eines Ordners, der als ZIP von GitHub kam. Sonst ('', '')"""
    try:
        m = re.match(r'([0-9a-f]{40}) (\d{4}-\d\d-\d\d)', (repo/ARCHIV).read_text(encoding='utf-8'))
    except OSError:
        m = None
    return (m[1], m[2]) if m else ('', '')


def anschliessen(repo):
    """Ein Ordner ohne Git-Daten (als ZIP geladen oder kopiert) bekommt sie nach einer Frage. Alles entsteht daneben und kommt erst fertig an
    seinen Platz; keine Datei des Ordners wird ueberschrieben oder geloescht."""
    m = re.search(r'WINMAC_HYBRID_SOURCE:-([^}\s]+)\}', (repo/'install.sh').read_text(encoding='utf-8') if (repo/'install.sh').is_file() else '')
    if not m or not EIGENE_ADRESSE.fullmatch(m[1]):
        raise Kein('none', 'This copy came without its Git data and does not say where it is from, so it cannot update itself. Load it again as the README says.')
    if not fragen('git-data', 'This copy came without its Git data (as a ZIP or as a copied folder), so it cannot update itself yet. Download them now? Source: %s, about %d MB. '
                  'Your files in this folder stay as they are.' % (re.sub(r'^https://|\.git$', '', m[1]), GIT_MB)):
        raise Kein('none', 'Nothing was downloaded, and nothing was changed.')
    with tempfile.TemporaryDirectory(prefix='.git-', dir=repo) as d:
        daten, neu = Path(d)/'neu', 'refs/remotes/origin/'+ZWEIG
        git('init', '--quiet', str(daten))
        git('remote', 'add', 'origin', m[1], ort=daten)
        holen(daten)
        commit = archiv_stand(repo)[0]
        if not commit or git('rev-list', '--count', '%s..%s' % (neu, commit), ort=daten, ok=(0, 128)) != '0':      # unbekannt oder nicht veroeffentlicht: am Inhalt erkennen
            env = dict(GIT_INDEX_FILE=str(Path(d)/'index'))
            wo = ('--git-dir='+str(daten/'.git'), '--work-tree='+str(repo))
            git(*wo, 'add', '--all', '--', '.', ':!'+Path(d).name, zeit=300, **env)
            blob = git('rev-parse', '%s:%s' % (neu, ARCHIV), ort=daten, ok=(0, 128))
            if re.fullmatch('[0-9a-f]{40,64}', blob):
                git(*wo, 'update-index', '--add', '--cacheinfo', '100644,%s,%s' % (blob, ARCHIV), **env)
            baum = git(*wo, 'write-tree', **env)
            commit = next((c for c, b in (z.split() for z in git('log', '--format=%H %T', neu, ort=daten).splitlines()) if b == baum), '')
        if not commit:
            raise Kein('local', 'Some files in this folder differ from every published version, so it cannot tell which one it is. Load HybridMac again as the README says. '
                       'Your settings, saves and shaders are not in this folder, they stay.')
        for worte in (('update-ref', 'refs/heads/'+ZWEIG, commit), ('symbolic-ref', 'HEAD', 'refs/heads/'+ZWEIG),
                      ('config', 'branch.%s.remote' % ZWEIG, 'origin'), ('config', 'branch.%s.merge' % ZWEIG, 'refs/heads/'+ZWEIG)):
            git(*worte, ort=daten)
        os.rename(daten/'.git', repo/'.git')
    git('reset', '--quiet', '--mixed', ort=repo, ok=(0, 1))          # nur das Verzeichnis von Git, keine Datei
    if git('ls-files', '--', ARCHIV, ort=repo):
        git('checkout', '--quiet', 'HEAD', '--', ARCHIV, ort=repo)   # die eine Zeile, die Git selbst beim Verpacken geaendert hat
    melden('note', 'This copy can update itself from now on.')


def eigene_aenderungen(repo):
    return bool(git('status', '--porcelain', '--untracked-files=no', ort=repo))


def holen(repo):
    """Neues aus dem eigenen Repo. Kennt git keine Anmeldung, zaehlt die von GitHubs Programm gh: nur fuer diesen Aufruf, gespeichert wird nichts."""
    was = ('fetch', '--quiet', '--no-tags', 'origin', '+refs/heads/%s:%s' % (ZWEIG, GEHOLT))
    try:
        return git(*was, ort=repo, zeit=300)
    except Kein as x:
        if x.art != 'no-access' or not GH:
            raise
    helfer = 'credential.https://github.com.helper='
    return git('-c', helfer, '-c', helfer+'!%s auth git-credential' % GH, *was, ort=repo, zeit=300)


def still_holen(repo):
    """Dasselbe von selbst, und darum ganz ohne Anmeldung, auch nicht ueber SSH: Sonst koennte ein Schluesselbund danach fragen. Die App bricht es ab, sobald
    jemand klickt. Im Netz trifft das darum die ganze Gruppe (rufen): Allein wartete ein Helfer von git weiter. Der Zeiger kommt erst, wenn alles da ist. Endete
    git, waehrend es ihn schreibt, bliebe seine Sperrdatei liegen, und kein Update ginge mehr. Das dauert Millisekunden, und darauf wartet Python auch dann."""
    adresse = re.sub(r'^(?:ssh://)?git@github\.com[:/]', 'https://github.com/', unser_repo(repo))
    code, _ = rufen(git_zeile(repo, '-c', 'credential.helper=', '-c', 'protocol.ssh.allow=never', '-c', 'http.lowSpeedLimit=1000', '-c', 'http.lowSpeedTime=15',
                              'fetch', '--quiet', '--no-tags', adresse, 'refs/heads/'+ZWEIG), zeit=60)
    if code:
        raise Kein('offline', 'No answer.')
    git('update-ref', GEHOLT, 'FETCH_HEAD', ort=repo)


def nichts_eigenes(repo, neu):
    """War der heutige Stand schon einmal der veroeffentlichte? Dann hat hier niemand selbst etwas eingecheckt, und wenn er in der neuen
    Geschichte nicht mehr vorkommt, wurde sie auf GitHub neu geschrieben. Die frueheren Staende stehen in gits Merkbuch dieses Zweigs."""
    try:
        buch = (repo/git('rev-parse', '--git-path', 'logs/'+neu, ort=repo)).read_text(encoding='utf-8', errors='replace')
    except OSError:
        return False
    for stand in {w for z in buch.splitlines() for w in z.split(' ', 2)[:2] if re.fullmatch('[0-9a-f]{40,64}', w) and set(w) != {'0'}}:
        with contextlib.suppress(Kein):         # ein Stand, den git schon weggeraeumt hat
            if git('rev-list', '--count', stand+'..HEAD', ort=repo) == '0':
                return True
    return False


def nachsehen(repo=REPO, still=False):
    """Gibt es Neues im eigenen Repo? Laedt nur die Aenderungen in den versteckten Ordner .git, veraendert nichts am Stand."""
    if not (repo/'.git').exists():
        return dict(state='new', count=0, subjects=[], commit='', rewritten=False,
                    text='This copy came without its Git data, for example as a ZIP. "Update" gets them from GitHub (it asks first) and then looks for changes.')
    unser_repo(repo)
    with nacheinander(repo/'.git', warten=not still):
        still_holen(repo) if still else holen(repo)
    return fehlt_hier(repo)


def fehlt_hier(repo):
    """Was von dem Geholten in diesem Stand noch fehlt. Ohne Netz"""
    voraus, zurueck = (int(git('rev-list', '--count', r, ort=repo)) for r in (GEHOLT+'..HEAD', 'HEAD..'+GEHOLT))
    hier, dort, commit = git('rev-parse', 'HEAD^{tree}', GEHOLT+'^{tree}', GEHOLT, ort=repo).split()
    if hier == dort:            # nur der Verlauf ist ein anderer, und keine Datei: Dafuer baut niemand alles noch einmal
        zurueck = 0
    texte = [fremd(z) for z in git('log', '--no-merges', '--format=%s', '-50', 'HEAD..'+GEHOLT, ort=repo).splitlines()]
    umgeschrieben = bool(voraus) and nichts_eigenes(repo, GEHOLT)
    aus = dict(state='new' if zurueck else 'current', count=zurueck, subjects=texte, commit=commit, rewritten=umgeschrieben)
    satz = '%d new changes.' % zurueck if zurueck > 1 else 'One new change.' if zurueck else 'You have the newest version.'
    if zurueck and eigene_aenderungen(repo):
        return dict(aus, state='local', text=satz+' But files in this copy were changed. They are not overwritten. Save them first (git stash), then try again.')
    if zurueck and voraus and not umgeschrieben:
        return dict(aus, state='local', text=satz+' But this copy has commits of its own. Bring both together yourself (git pull --rebase), then click "Run Setup".')
    return dict(aus, text=satz+(' The history on GitHub was written anew, your copy will follow it.' if umgeschrieben else ''))


def automatik(orte):
    """Darf das Fenster von selbst suchen und auf ein Update hinweisen? Ja, solange es niemand abgeschaltet hat."""
    return zustand(orte).get('auto') is not False


def vor_kurzem(wann, dauer):
    """Ist das noch keine `dauer` Sekunden her? Liegt es in der Zukunft, ging die Uhr falsch, und es zaehlt nicht."""
    return isinstance(wann, (int, float)) and 0 <= time.time()-wann < dauer


def von_selbst(orte, repo=REPO):
    """Die Suche, wenn das Fenster aufgeht. Sie stoert nie: Ist sie abgeschaltet oder noch nicht wieder faellig, ist Setup noch nicht fertig, laeuft gerade etwas
    (das Spiel braucht den Mac) oder geht etwas schief, heisst es "quiet", und niemand erfaehrt davon. Gezaehlt wird nur eine Suche, die eine Antwort bekam."""
    if automatik(orte) and orte.da and not vor_kurzem(zustand(orte).get('looked'), ALLE_S) and (repo/'.git').exists() and not lauf.belegt(orte):
        with contextlib.suppress(OSError, ValueError, sp.SubprocessError):
            z = nachsehen(repo, still=True)
            merken(orte, looked=int(time.time()))
            if z['state'] != 'local':
                return z
    return dict(state='quiet', count=0, subjects=[], commit='', rewritten=False, text='')


def geholt(repo):
    """Der Stand, den die letzte Suche geholt hat, '' = keiner"""
    return git('rev-parse', '--verify', '--quiet', GEHOLT, ort=repo, ok=(0, 1, 128))


def wartet(orte, repo=REPO):
    """Das Update, auf das das Fenster hinweist: {subjects, updates}, None = keines. Aus dem, was schon geholt ist, ohne Netz. Geht dabei etwas schief, gibt es
    keines: Der Rest des Fensters haengt nicht daran."""
    with contextlib.suppress(OSError, ValueError, sp.SubprocessError):
        if not automatik(orte) or not (repo/'.git').exists() or git('rev-list', '--count', 'HEAD..'+GEHOLT, ort=repo, ok=(0, 128)) in ('', '0'):
            return None
        s = zustand(orte)
        if vor_kurzem(s.get('later_at'), SPAETER_S) and s.get('later') == geholt(repo):
            return None
        unser_repo(repo)
        z = fehlt_hier(repo)
        if z['state'] == 'new':
            return dict(subjects=z['subjects'], updates=dazugekommen(repo, z['commit']))
    return None


def spaeter(orte, repo=REPO):
    """Auf genau diesen Stand weist das Fenster heute nicht mehr hin, auf einen neueren gleich."""
    merken(orte, later=geholt(repo), later_at=int(time.time()))


def dazugekommen(repo, commit):
    """Die Updates aus changes.json jenes Stands, die in unserem noch nicht stehen, neueste zuerst. Leer: Die Datei fehlt, passt nicht oder nennt nichts
    Neues. Dann bleiben dem Fenster die Titel der Commits."""
    try:
        hier = {x['id'] for x in aenderungen((repo/NEUES).read_text(encoding='utf-8'))}
        return [x for x in aenderungen(git('cat-file', 'blob', '%s:%s' % (commit, NEUES), ort=repo, GIT_NO_LAZY_FETCH='1')) if x['id'] not in hier]
    except (OSError, ValueError, LookupError, TypeError, AttributeError, RecursionError, sp.SubprocessError):
        return []


def aenderungen(text):
    """Die Updates aus changes.json, neueste zuerst. Sie kommt aus dem Netz: Jeder Text wird gesaeubert und gekuerzt, und steht darin etwas Unerwartetes, gilt sie
    ganz nicht (ValueError, LookupError, TypeError, AttributeError oder RecursionError)."""
    def chips(w):
        if w != 'all' and not isinstance(w, list):
            raise ValueError('changes.json: chips')
        return w if w == 'all' else [fremd(x, 12) for x in w[:20]]

    def eintrag(x):
        tag, rat = re.fullmatch(r'(\d{4}-\d\d-\d\d)(?:-(\d{1,3}))?', x['id']), x.get('recommended') or dict(chips=[], why='')
        return dict(id='%s-%03d' % (tag[1], int(tag[2] or 1)), changes=[dict(text=fremd(c['text']), chips=chips(c['chips'])) for c in x['changes'][:50]],
                    recommended=dict(chips=chips(rat['chips']), why=fremd(rat['why'])))
    z = json.loads(text) if len(text) < 2**20 else {}
    if z['v'] != 1:
        raise ValueError('changes.json: v')
    return sorted(map(eintrag, z['updates']), key=lambda x: x['id'], reverse=True)


def fassungen(orte):
    """Alle fertig gebauten Fassungen, neueste zuerst."""
    aus = []
    for p in (orte.ordner/'fassungen').glob('*/fassung.json'):
        with contextlib.suppress(OSError, ValueError):
            if not KENNUNG.fullmatch(p.parent.name):        # ein Bau, der noch laeuft oder abgebrochen ist
                continue
            z = json.loads(p.read_text(encoding='utf-8'))
            aus.append(dict(id=p.parent.name, commit=str(z.get('commit') or p.parent.name)[:12], built=str(z.get('gebaut') or ''),
                            key=str(z.get('shader_schluessel') or ''), hybrid=z.get('hybrid') is not False))
    return sorted(aus, key=lambda x: x['built'], reverse=True)


def aktuelle(orte):
    try:
        return str(json.loads((orte.ordner/'pfade.json').read_text(encoding='utf-8')).get('fassung') or '')
    except (OSError, ValueError, AttributeError):
        return ''


def rufen(befehl, zeile=None, ort=None, log=None, zeit=None, **env):
    """Ein eigenes Programm mit laufender Ausgabe. Was `zeile` zurueckgibt, bekommt es als Antwort. Strg+C oder SIGTERM beendet es
    samt seinen Kindern. Rueckgabe: (Code, letzte Zeilen)"""
    letzte = []
    with (open(log, 'ab') if log else contextlib.nullcontext()) as h:
        p = sp.Popen(befehl, cwd=ort, env=umgebung(**env), stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.STDOUT, start_new_session=True)
        uhr = None
        try:        # gleich nach dem Start: Ein Abbruch darf das fremde Programm nicht allein weiterlaufen lassen
            if zeit:
                uhr = threading.Timer(zeit, os.killpg, (p.pid, signal.SIGTERM))
                uhr.daemon = True
                uhr.start()
            for b in p.stdout:
                if h:
                    h.write(b)
                t = b.decode('utf-8', 'replace').rstrip()
                letzte = (letzte+[t])[-30:]
                antwort = zeile(t) if zeile else None
                if antwort:
                    with contextlib.suppress(BrokenPipeError):
                        p.stdin.write(antwort.encode()+b'\n')
                        p.stdin.flush()
            return p.wait(), letzte
        except KeyboardInterrupt:
            os.killpg(p.pid, signal.SIGTERM)
            with contextlib.suppress(sp.TimeoutExpired):
                p.wait(15)
            raise
        finally:
            if uhr:
                uhr.cancel()
            if p.poll() is None:
                os.killpg(p.pid, signal.SIGKILL)
                p.wait()
            for ende in (p.stdin, p.stdout):
                with contextlib.suppress(OSError):
                    ende.close()


def einrichten(baum, orte, *worte):
    """tools/einrichten aus genau diesem Stand. Rueckgabe: das letzte JSON-Objekt seiner Ausgabe."""
    prog = baum/'tools/einrichten/einrichten.py'
    muss(prog.is_file(), 'The setup tool is missing in this version (tools/einrichten/einrichten.py).')
    letztes = {}

    def zeile(t):
        with contextlib.suppress(ValueError):
            z = json.loads(t)
            if isinstance(z, dict):
                letztes.clear()
                letztes.update(z)
                art, text = z.get('art'), fremd(str(z.get('text') or ''), 600)
                if art == 'question':                                 # eine Liste, eine Zeile je Download
                    return 'yes' if fragen(str(z.get('id') or ''), '\n'.join(fremd(x, 600) for x in str(z.get('text') or '').split('\n')[:30])) else 'no'
                if text and art in ('step', 'progress', 'note'):
                    melden('progress', text, fertig=z.get('fertig'), gesamt=z.get('gesamt'))
                elif text and art == 'you':
                    melden('note', text)
    code, letzte = rufen([sys.executable, '-I', '-B', str(prog), *worte, '--json'], zeile, baum,
                         WINMAC_HYBRID_PFADE=str(orte.ordner/'pfade.json'))
    muss(code == 0, str(letztes.get('text') or (letzte[-1] if letzte else 'no output')) if code else '')
    return letztes


def selbsttest(baum, orte, kennung):
    """Ohne Spiel: Ist die neue Fassung vollstaendig, hat sie den Schutz, und rechnet der neue Starter jede Kombination richtig?"""
    ordner = orte.ordner/'fassungen'/kennung
    muss((ordner/'winmac.exe').is_file() and (ordner/'fassung.json').is_file(), 'The new version is incomplete.')
    teile = [(ordner/'bruecke/x86_64-unix/winmac_metal.so', 'x86_64'), (ordner/'bruecke-arm/aarch64-unix/winmac_metal.so', 'arm64')]
    da = [(p, art) for p, art in teile if p.is_file()]
    muss(da, 'The new version has no graphics bridge.')
    for p, art in da:
        muss(art in bauart(p), 'The new graphics bridge was built for the wrong processor.')
        muss(kennt(p, *SCHUTZ) == set(SCHUTZ), 'The new graphics bridge has no hang protection. It will not be used.')
        muss(sp.run(['/usr/bin/codesign', '--verify', '--strict', str(p)], capture_output=True).returncode == 0,
             'The new graphics bridge has no valid signature.')
    probe = baum/'tools/starter/pruefen/test_optionen.py'
    if probe.is_file():
        code, letzte = rufen([sys.executable, '-I', '-B', str(probe)], ort=baum, zeit=600)
        muss(code == 0, 'The self-test of the new starter failed: '+(letzte[-1] if letzte else ''))


def minuten(orte):
    """Wie lange das Vorbereiten der Shader auf diesem Mac dauert, nur aus eigener Messung."""
    s = werkstatt.stand(orte).get('seconds')
    return max(1, round(s/60)) if s else 0


def vorige(orte):
    """Die Fassung vor der benutzten oder ''. Setup schaltet auch selbst um (der Knopf "Build FSR 4 in", setup nach einem git pull),
    ohne update.json zu schreiben: Dann ist die vorige die, die dort zuletzt als benutzt steht. Eine nur mit Classic startet hier nichts mehr."""
    z, hier = zustand(orte), aktuelle(orte)
    alt = z.get('previous') if z.get('current') in (None, hier) else z['current']
    return alt if alt != hier and any(x['id'] == alt and x['hybrid'] for x in fassungen(orte)) else ''


def umschalten(orte, kennung, ja=False, repo=REPO):
    """Diese gebaute Fassung nehmen. Sagt vorher, wenn danach die Shader neu vorbereitet werden muessen, und wartet auf ein Ja."""
    alle = {x['id']: x for x in fassungen(orte)}
    muss(KENNUNG.fullmatch(kennung) and kennung in alle, 'There is no such version on this Mac.')
    alt = aktuelle(orte)
    if kennung == alt:
        melden('done', 'This version is already in use.', id=kennung)
        return 0
    neu_bereiten = bool(alle.get(alt, {}).get('key')) and alle[kennung]['key'] != alle[alt]['key']
    if neu_bereiten and not ja:
        n = minuten(orte)
        melden('confirm', 'After the switch the shaders have to be prepared again%s. The version in use stays until you say yes.' %
               (', about %d minutes on this Mac' % n if n else ''), id=kennung, minutes=n)
        return 4
    einrichten(repo, orte, 'umschalten', kennung)
    merken(orte, previous=alt or None, current=kennung, switched=time.strftime('%Y-%m-%d %H:%M'))
    melden('done', 'Version %s is in use now.%s' % (alle[kennung]['commit'], ' Please prepare the shaders again.' if neu_bereiten else ''),
           id=kennung, shaders_again=neu_bereiten)
    return 0


def einbauen(orte, ja=False, repo=REPO):
    """Laden, in einen neuen Ordner bauen, pruefen, erst dann umschalten. Bricht etwas ab, bleibt alles beim Alten."""
    with lauf.allein(orte):
        if not (repo/'.git').exists():
            anschliessen(repo)
        melden('progress', 'Looking for changes …')
        z = nachsehen(repo)
        if z['state'] != 'new':
            melden('done' if z['state'] == 'current' else 'error', z['text'], state=z['state'])
            return 0 if z['state'] == 'current' else 1
        ort = orte.ordner/'updates'/z['commit'][:12]
        for rest in ort.parent.glob('[0-9a-f]'*12):                       # von einem abgebrochenen Update, auch zu einer frueheren Fassung
            with contextlib.suppress(Kein, sp.SubprocessError, OSError):  # nur ihn abmelden: "prune" naehme auch Arbeitsbaeume des Menschen, deren Platte gerade fehlt
                git('worktree', 'remove', '--force', '--force', str(rest), ort=repo, zeit=120)
            shutil.rmtree(rest, ignore_errors=True)
        ort.parent.mkdir(parents=True, exist_ok=True)
        try:        # zweimal --force: auch wenn git diesen Ort noch von einem abgebrochenen Update kennt
            git('worktree', 'add', '--force', '--force', '--detach', str(ort), z['commit'], ort=repo, zeit=300)
            melden('progress', 'Building the new version. The one you have stays in use …')
            fertig = einrichten(ort, orte, 'bauen')
            kennung = str(fertig.get('id') or fertig.get('kennung') or z['commit'][:12])
            melden('progress', 'Testing it without the game …')
            selbsttest(ort, orte, kennung)
        finally:
            with contextlib.suppress(Kein, sp.SubprocessError, OSError):
                git('worktree', 'remove', '--force', str(ort), ort=repo, zeit=120)
            shutil.rmtree(ort, ignore_errors=True)
        # Erst jetzt der eigene Quelltext. Beides ueberschreibt nichts, was jemand hier geaendert oder dazugelegt hat, sondern hoert dann auf
        git(*(('reset', '--keep') if z['rewritten'] else ('merge', '--ff-only')), '--quiet', z['commit'], ort=repo, zeit=120)
        app = repo/'tools/starter/app/applications.sh'
        if app.is_file():
            woanders = os.environ.get('WINMAC_HYBRID_PFADE') or (str(orte.ordner/'pfade.json') if orte.ordner != ORDNER else '')
            code, letzte = rufen(['/bin/zsh', str(app)], ort=repo, zeit=600, **({'WINMAC_HYBRID_PFADE': woanders} if woanders else {}))      # dann nie nach Programme
            melden('note', ' '.join(['Please quit and reopen HybridMac to see the new window.', *letzte[:-1]]) if code == 0 else
                   'The window could not be rebuilt, the old one keeps working: '+(letzte[-1] if letzte else ''))
        return umschalten(orte, kennung, ja, repo)


def zurueck(orte, repo=REPO):
    alt = vorige(orte)
    muss(alt, 'There is no version before this one on this Mac.')
    with lauf.allein(orte):
        return umschalten(orte, alt, ja=True, repo=repo)


# --- 2. Das Original daneben -------------------------------------------------------------------------------------------

def hoeher(tag):
    m = STABIL.fullmatch(tag)
    return tuple(map(int, m.groups())) if m else (-1, -1, -1)


def original_stand(orte):
    """Neueste stabile Fassung des Originals und was sich seit unserer Grundlage getan hat, nur als Text."""
    tags = {}
    for z in git('ls-remote', '--tags', BASIS['upstream'], zeit=60).splitlines():
        commit, _, ref = z.partition('\trefs/tags/')
        tag = ref[:-3] if ref.endswith('^{}') else ref
        if STABIL.fullmatch(tag) and (ref.endswith('^{}') or tag not in tags):
            tags[tag] = commit
    muss(tags, 'The original has no stable version yet.')
    neu = max(tags, key=hoeher)
    texte = []
    if hoeher(neu) > hoeher(BASIS['tag']):
        spiegel = original.ordner(orte)/'mirror.git'
        if not spiegel.is_dir():
            spiegel.parent.mkdir(parents=True, exist_ok=True)
            git('init', '--quiet', '--bare', str(spiegel))
        git('fetch', '--quiet', '--filter=blob:none', '--no-tags', BASIS['upstream'], *('+refs/tags/%s:refs/tags/%s' % (t, t) for t in (BASIS['tag'], neu)),
            ort=spiegel, zeit=300)
        texte = [fremd(z) for z in git('log', '--no-merges', '--format=%s', '-80', '%s..%s' % (BASIS['tag'], neu), ort=spiegel).splitlines()]
    hier = original.stand(orte)
    text = 'Based on %s with our own changes. ' % BASIS['tag']+(
        'The newest original is %s.' % neu if hoeher(neu) > hoeher(BASIS['tag']) else 'That is still the newest original.')
    return dict(newest=neu, commit=tags[neu], base=BASIS['tag'], subjects=texte, installed=hier.get('tag', '') if hier.get('fertig') else '', text=text)


def gemeinsamer_verweis():
    """Der Verweis, den jedes setup.sh des Originals auf sich selbst stellt. Unsere eigenen Bauten koennten ihn brauchen."""
    return Path.home()/'Library/Caches/winmac-macos/target'


def original_einrichten(orte, tag=None):
    """Genau die veroeffentlichte Fassung in einen eigenen Ordner und ihr eigenes setup.sh. Unsere Fassung bleibt unberuehrt."""
    z = original_stand(orte)
    tag = tag or z['newest']
    muss(STABIL.fullmatch(tag), 'Please name a stable version like v0.1.1.')
    with lauf.allein(orte):
        heim = original.ordner(orte)
        heim.mkdir(parents=True, exist_ok=True)
        muss(shutil.disk_usage(heim).free >= 20*2**30, 'The original needs about 15 GB. Please make room first.')
        ziel, alt = heim/tag, original.stand(orte)
        if not (ziel/'.git').is_dir():
            melden('progress', 'Loading the original %s from github.com …' % tag)
            tmp = Path(tempfile.mkdtemp(prefix='.neu-', dir=heim))
            try:
                git('clone', '--quiet', '--depth', '1', '--single-branch', '--branch', tag, BASIS['upstream'], str(tmp/'baum'), zeit=900)
                (tmp/'baum').rename(ziel)
            finally:
                shutil.rmtree(tmp, ignore_errors=True)
        commit = git('rev-parse', 'HEAD', ort=ziel)
        muss(tag != z['newest'] or commit == z['commit'], 'The loaded version does not match the published one. It will not be used.')

        def schreiben(fertig):
            tmp = heim/('original.json.%d' % os.getpid())
            tmp.write_text(json.dumps(dict(v=1, tag=tag, commit=commit, ordner=tag, fertig=fertig), indent=1), encoding='utf-8')
            os.replace(tmp, heim/'original.json')
        if not alt.get('fertig'):
            schreiben(False)
        link = gemeinsamer_verweis()
        vorher = os.readlink(link) if link.is_symlink() else None
        # Am Ende startet sein setup.sh das neue Wine einmal, und das fragt nach dem Namen dieses Macs.
        melden('note', 'If macOS asks whether something may look for devices on your local network: "Don\'t Allow" is fine, the original does not need it.')
        melden('progress', 'Its own setup is running, its author says about an hour. Version %s, commit %s.' % (tag, commit[:12]))
        try:
            code, letzte = rufen(['/bin/zsh', str(ziel/'setup.sh')], lambda t: melden('progress', fremd(farblos(t)[4:], 300)) if
                                 farblos(t).startswith('==> ') else None, ziel, heim/'setup.log')
        finally:
            if vorher and link.is_symlink() and os.readlink(link) != vorher:
                link.unlink()
                link.symlink_to(vorher)
        fehler = next((farblos(t) for t in reversed(letzte) if 'error' in t.lower()), letzte[-1] if letzte else '')
        muss(code == 0, 'The setup of the original stopped: %s The whole output is in %s.' % (fremd(fehler, 300), heim/'setup.log'))
        schreiben(True)
        if alt.get('ordner') and alt['ordner'] != tag:
            shutil.rmtree(heim/alt['ordner'], ignore_errors=True)
        melden('done', 'Original WinMac %s is ready. You find it under Version.' % tag, tag=tag, commit=commit)
        return 0


def farblos(t):
    return re.sub(r'\x1b\[[0-9;]*m', '', t)


# --- 3. Fuer Entwickler --------------------------------------------------------------------------------------------------

def upstream_pruefen(orte, tag=None, repo=REPO):
    """Versucht das Zusammenfuehren in einer Wegwerf-Kopie ausserhalb des Repos. main und dieser Ordner bleiben unberuehrt."""
    tag = tag or original_stand(orte)['newest']
    muss(STABIL.fullmatch(tag), 'Please name a stable version like v0.1.2.')
    kopie_ = orte.ordner/'updates/upstream-check.git'
    shutil.rmtree(kopie_, ignore_errors=True)
    kopie_.parent.mkdir(parents=True, exist_ok=True)
    git('init', '--quiet', '--bare', str(kopie_))
    wurzel = git('rev-list', '--max-parents=0', 'HEAD', ort=repo).splitlines()[-1]        # unser erster Stand ist das Original ohne seine Shader
    hier = git('rev-parse', 'HEAD', ort=repo)
    git('-c', 'protocol.file.allow=always', 'fetch', '--quiet', '--no-tags', str(repo/'.git'), '%s:refs/heads/ours' % hier, ort=kopie_, zeit=300)
    git('fetch', '--quiet', '--no-tags', BASIS['upstream'], 'refs/tags/%s:refs/tags/%s' % (tag, tag), ort=kopie_, zeit=600)
    vom_original = json.loads(VOM_ORIGINAL.read_text(encoding='utf-8')) if VOM_ORIGINAL.is_file() else []
    ihrer = ohne_verbotenes(kopie_, tag, [x['path'] for x in vom_original])
    aus = git('merge-tree', '--write-tree', '--name-only', '--no-messages', '--merge-base=%s' % wurzel, hier, ihrer, ort=kopie_, ok=(0, 1), zeit=300).splitlines()
    baum, streit = aus[0], sorted(set(filter(None, aus[1:])))
    neu = git('commit-tree', baum, '-p', hier, '-m', 'Trial merge of %s' % tag, ort=kopie_, GIT_AUTHOR_NAME='update', GIT_AUTHOR_EMAIL='update@localhost',
              GIT_COMMITTER_NAME='update', GIT_COMMITTER_EMAIL='update@localhost')
    git('update-ref', 'refs/heads/upstream-'+tag, neu, ort=kopie_)
    geaendert = git('diff', '--name-only', hier, neu, ort=kopie_).splitlines()
    schluessel = [p for p in geaendert if SCHLUESSEL.fullmatch(p)]
    anders = [x['path'] for x in vom_original if summe(kopie_, tag, x['path']) != x['sha256']]
    melden('done', '\n'.join(filter(None, (
        'The original %s against our %s: %d files change, %d conflicts.' % (tag, hier[:12], len(geaendert), len(streit)),
        *('  conflict: '+p for p in streit),
        ('The shader store would get a new key, all shaders would have to be prepared again:\n  '+'\n  '.join(schluessel)) if schluessel else
        'The shader store keeps its key.',
        *('  changed there, Setup keeps getting the old one: %s (tools/einrichten/original.json)' % p for p in anders),
        'The trial is in the branch upstream-%s of %s. Nothing in this repo was changed.' % (tag, kopie_)))),
        files=len(geaendert), conflicts=streit, key_files=schluessel, fetched_changed=anders)
    return 1 if streit else 0


def summe(ort, tag, pfad):
    """SHA-256 einer Datei aus diesem Stand, '' = gibt es dort nicht."""
    r = sp.run(['/usr/bin/git', '-C', str(ort), 'cat-file', 'blob', '%s:%s' % (tag, pfad)], env=umgebung(), stdin=sp.DEVNULL, capture_output=True, timeout=60)
    return hashlib.sha256(r.stdout).hexdigest() if r.returncode == 0 else ''


def ohne_verbotenes(ort, tag, mehr=()):
    """Der Stand des Originals ohne das, was nie in dieses Repo kommt. So ist auch unsere Grundlage, darum vergleicht es Gleiches mit Gleichem."""
    with tempfile.TemporaryDirectory() as d:
        index = str(Path(d)/'index')
        git('read-tree', tag+'^{commit}', ort=ort, GIT_INDEX_FILE=index)
        git('rm', '-r', '-q', '--cached', '--ignore-unmatch', '--', *NIE_HINEIN, *mehr, ort=ort, GIT_INDEX_FILE=index, GIT_WORK_TREE=d)
        baum = git('write-tree', ort=ort, GIT_INDEX_FILE=index)
    return git('commit-tree', baum, '-m', tag, ort=ort, GIT_AUTHOR_NAME='update', GIT_AUTHOR_EMAIL='update@localhost', GIT_COMMITTER_NAME='update',
               GIT_COMMITTER_EMAIL='update@localhost')


# --- Aufruf ------------------------------------------------------------------------------------------------------------

def stand(orte, repo=REPO):
    """Alles, was ohne Netz bekannt ist."""
    try:
        commit, datum = git('log', '-1', '--format=%h|%cs', ort=repo).split('|') if (repo/'.git').exists() else [x[:n] for x, n in zip(archiv_stand(repo), (7, 10))]
    except (Kein, ValueError, OSError, sp.SubprocessError):
        commit = datum = ''
    alle, hier = fassungen(orte), aktuelle(orte)
    o_ = original.stand(orte)
    return dict(commit=commit, date=datum, base=BASIS['tag'], version=hier, versions=alle, previous=vorige(orte), auto=automatik(orte),
                original=dict(tag=o_.get('tag', ''), commit=o_.get('commit', '')[:12], ready=bool(o_.get('fertig'))))


def main(argv=None):
    global ALS_JSON
    p = argparse.ArgumentParser(prog='update.py', description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('--json', action='store_true')
    p.add_argument('--pfade', help=argparse.SUPPRESS)
    u = p.add_subparsers(dest='tun', required=True, metavar='COMMAND')
    for name in ('status', 'back'):
        u.add_parser(name)
    u.add_parser('check').add_argument('--auto', action='store_true', help='the way the window does it when it opens: quietly, and at most every 3 hours')
    u.add_parser('auto').add_argument('wert', nargs='?', choices=('on', 'off'), metavar='on|off')
    u.add_parser('install').add_argument('--yes', action='store_true', help='switch even if the shaders have to be prepared again')
    q = u.add_parser('switch')
    q.add_argument('id')
    q.add_argument('--yes', action='store_true')
    q = u.add_parser('original')
    q.add_argument('was', choices=('check', 'install'))
    q.add_argument('tag', nargs='?')
    q = u.add_parser('upstream-check', aliases=['pruefen'])
    q.add_argument('tag', nargs='?')
    a = p.parse_args(argv)
    ALS_JSON = a.json
    orte = Orte.lesen(a.pfade)
    signal.signal(signal.SIGTERM, signal.default_int_handler)
    if signal.getsignal(signal.SIGHUP) != signal.SIG_IGN:        # das Terminalfenster geht zu; mit nohup soll es dagegen weitergehen
        signal.signal(signal.SIGHUP, signal.default_int_handler)
    try:
        if a.tun == 'status':
            z = stand(orte)
            melden('status', 'This copy: %s (%s), based on the original %s.' % (z['commit'] or 'unknown', z['date'] or 'no date', z['base']), **z)
        elif a.tun == 'check':
            if a.auto:
                z = von_selbst(orte)
            else:
                z = nachsehen()
                with contextlib.suppress(OSError):
                    merken(orte, looked=int(time.time()))
            if a.json or z['text']:
                melden('done', '\n'.join([z.pop('text')]+['  '+t for t in z['subjects']]) if not a.json else z.pop('text'), **z)
        elif a.tun == 'auto':
            if a.wert:
                merken(orte, auto=False if a.wert == 'off' else None)
            an = automatik(orte)
            melden('done', 'HybridMac looks for updates when you open it, and never installs one by itself.' if an else
                   'HybridMac does not look for updates by itself. "check" does it when you want to know.', auto=an)
        elif a.tun == 'install':
            code = einbauen(orte, a.yes)
            if code == 4 and not a.json and sys.stdin.isatty() and input('Switch now? [y/N] ').strip().lower() in ('y', 'yes'):
                with lauf.allein(orte):
                    code = umschalten(orte, max(fassungen(orte), key=lambda x: x['built'])['id'], ja=True)
            return code
        elif a.tun == 'switch':
            with lauf.allein(orte):
                return umschalten(orte, a.id, a.yes)
        elif a.tun == 'back':
            return zurueck(orte)
        elif a.tun == 'original' and a.was == 'check':
            z = original_stand(orte)
            melden('done', '\n'.join([z.pop('text')]+['  '+t for t in z['subjects']]) if not a.json else z.pop('text'), **z)
        elif a.tun == 'original':
            return original_einrichten(orte, a.tag)
        else:
            return upstream_pruefen(orte, a.tag)
        return 0
    except KeyboardInterrupt:
        with contextlib.suppress(OSError):        # das Terminalfenster kann schon weg sein
            melden('paused', 'Stopped. The version you had stays in use.')
        return 3
    except Kein as err:
        melden('error', str(err), state=err.art)
        return 1
    except (OSError, ValueError, RuntimeError, sp.SubprocessError) as err:
        melden('error', wache.klartext(err), state='error')
        return 1


if __name__ == '__main__':
    sys.exit(main())
