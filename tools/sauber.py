#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""sauber.py ("clean"): the gate in front of every commit and every push.

It keeps out of this repository what is not ours to share, or nobody else's business: shaders in any form, binary files,
parts of the game, of Apple, CodeWeavers, Microsoft, AMD or a console kit, keys, names, e-mail addresses, private paths.

  tools/sauber.py                  every file that Git tracks or would add
  tools/sauber.py --staged         what is staged for the next commit                     (.githooks/pre-commit)
  tools/sauber.py --push REMOTE    every file version, commit and tag that a push would upload to REMOTE; reads the lines
                                   Git gives the hook on standard input                   (.githooks/pre-push)
  tools/sauber.py --commits RANGE  the same for a range of commits, for example main or v1..main
  tools/sauber.py --selftest       only the counter-tests: does every rule still find what it is there for?
  tools/sauber.py --explain FILE   what the positive list would have to say about a file, once somebody has read it

Exit code 0: clean. 1: something was found. 2: the check itself did not work, and then nothing may be uploaded either.

How it decides. It is a positive list, not a search for known bad files:
 1. WinMac v0.1.1 is published under the GPL. A file that is byte for byte the published one is fine, and so is a line, a
    number or a name that is in it. The commits that hold it are named in tools/sauber.json ("public"). Its folder of
    replacement shaders and the files in tools/einrichten/original.json are not in this repository, and never pass.
 2. Everything else must be small text of a known kind in a known place. A new data file must be named in
    tools/sauber.json. Every rule below looks at the lines that are new, and what a rule finds although it is ours has an
    entry there too, with the reason and, for shader text, the checksum of the lines somebody has read. Change such a
    line, and it has to be read again. One file is no text: the save of the benchmark (docs/asset-policy.md). It passes at
    its one place and only with the checksum that is entered under "saves".
 3. A push uploads the history, not only the newest files. So --push looks at every version of every file.
The counter-tests run before every check. If one of them no longer finds its made-up example, nothing passes."""
import argparse
import bisect
import collections
import functools
import getpass
import hashlib
import itertools
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LIST = 'tools/sauber.json'
PLACE = re.compile(r'0[xX][0-9a-fA-F_]{5,}|(?<![\w.])\d[\d_]{5,}(?!\w)')      # as large as a place in a program
ORIGINALS = 'tools/einrichten/original.json'    # files of the published WinMac that Setup gets and this repository never holds
MAX_SIZE = 512*1024
MAX_RUN = 512                       # characters of hex or base64 in one piece, hex digits in one row of numbers
MAX_NUMBERS = 300                   # numbers in one row
SHOWN = 6                           # findings shown for one file and rule


class Broken(Exception):
    """The check could not be made."""


def git(*args, **more):
    r = subprocess.run(('git', '-C', ROOT)+args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, **more)
    if r.returncode:
        raise Broken('git %s: %s' % (' '.join(args[:2]), r.stderr.decode('utf-8', 'replace').strip()[:300]))
    return r.stdout


# ---- 1. Files: which kind may lie where ---------------------------------------------------------------------------------
CODE = {'rs', 'py', 'sh'}                                                   # anywhere
DATA = {'toml', 'md', 'txt', 'json', 'yml', 'yaml', 'patch', 'lock'}       # anywhere, but a new one must be on the list
NAMES = {'.gitignore', '.gitattributes', '.editorconfig', '.winmac-root', 'LICENSE', 'NOTICE'}      # the same
PLACES = [(re.compile(p), why) for p, why in (
    (r'\.githooks/pre-(commit|push)$', 'hooks'),
    (r'[^/]+\.command$', 'start files in the top folder'),
    (r'tools/starter/[^/]+\.command$', 'start files of the starter'),
    (r'docs/images/[^/]+\.svg$', 'drawings of our own'),
    (r'crates/[^/]+/src/.+\.s$', 'assembly of our own'),
    (r'tools/macos/arm64ec/(helpers|hooks|subrender|frame_waits|copy|clock|after|replay|handlers)\.s$', 'our x86-64 routines for ARM64EC'),
    (r'crates/.+\.hlsl$', 'helper shaders of the layer (each by its checksum)'),
    (r'crates/[^/]+/tests/[^/]+/[^/]+\.(c|h)$', 'test programs of the layer'),
    (r'crates/winmac-metal-proto/tests/metal/[^/]+\.(m|c|h|metal)$', 'test programs of the layer'),
    (r'tools/metal/.+\.(m|c|h|metal|hlsl)$', 'measuring programs and the drawing of overhead wires'),
    (r'tools/hybrid/[^/]+\.c$', 'start helpers'),
    (r'tools/macos/dualsense\.m$', 'controller support'),
    (r'tools/macos/(launcher|tests)/[^/]+\.(swift|plist|c)$', "WinMac's own launcher"),
    (r'tools/starter/(app|pruefen)/.+\.(swift|plist)$', 'the starter'),
    (r'tools/shader-werkstatt/.+\.(m|c|h)$', 'the shader workshop'),
    (r'tests/.+\.(c|h|def|cmd|ps1)$', 'test programs'),
    (r'tools/.+\.(cmd|ps1)$', "upstream's Windows scripts"),
)]
SHADER_FILE = re.compile(r'\.(hlsli?|metal|glsl|vert|frag|comp|cg|cginc|usf|fxc?|ll|air|metallib|dxil|dxbc|cso|spv|bc|ir|msl)$', re.I)
SHADER_PATH = re.compile(r'(^|/)(shaders?|shader[-_]?replace|replace|optionc|warmcache|gelernt|code\.pack)(/|$)|\.(views|interface|pack|mtlp?|gputrace)$'
                         r'|(^|/)(0x)?[0-9a-f]{16}[._-]', re.I)
MAGIC = ((b'MZ', 'a Windows program'), (b'\x7fELF', 'a Linux program'), (b'\xcf\xfa\xed\xfe', 'a Mac program'), (b'\xce\xfa\xed\xfe', 'a Mac program'),
         (b'\xca\xfe\xba\xbe', 'a Mac program'), (b'\xca\xfe\xba\xbf', 'a Mac program'), (b'!<arch>', 'a library'), (b'MTLB', 'a Metal library'),
         (b'DXBC', 'a shader container'), (b'BC\xc0\xde', 'LLVM bitcode'), (b'\xde\xc0\x17\x0b', 'LLVM bitcode'), (b'\x03\x02\x23\x07', 'SPIR-V'),
         (b'DDS ', 'a texture'), (b'RIFF', 'sound or video'), (b'OggS', 'sound'), (b'ID3', 'sound'), (b'\x89PNG', 'a picture'), (b'\xff\xd8\xff', 'a picture'),
         (b'GIF8', 'a picture'), (b'PK\x03\x04', 'a ZIP archive'), (b'7z\xbc\xaf', 'an archive'), (b'\x1f\x8b', 'an archive'), (b'BZh', 'an archive'),
         (b'\xfd7zXZ', 'an archive'), (b'\x28\xb5\x2f\xfd', 'an archive'), (b'MSCF', 'an archive'), (b'xar!', 'an installer'), (b'\xd0\xcf\x11\xe0', 'an installer'),
         (b'RPF', 'a game archive'), (b'bplist', 'a binary property list'), (b'SQLite format', 'a database'), (b'\x30\x82', 'a certificate'),
         (b'version https://git-lfs', 'a stand-in for a large file that would be uploaded beside the repository'))

# ---- 2. Text: what a new line may not hold ------------------------------------------------------------------------------
# A pattern with one letter in brackets, such as Ghidr[a], finds the word but not itself.
# Shader source and compiler output: HLSL, Metal, GLSL, DXIL, AIR and SPIR-V as text, the assembly of older shaders
SHADER_TEXT = re.compile(
    r'metal_std[l]ib|using namespace meta[l]\b'
    r'|\[\[\s*(buffer|texture|sampler|stage_in|position|color|function_constant|visible|intersection|payload|kernel|vertex|fragment|object|mesh'
    r'|thread_\w+_in_\w+|threads_per_\w+|threadgroup_position_in_grid|vertex_id|instance_id|max_total_threads_per_threadgroup)\b'
    r'|\b(kernel|vertex|fragment)\s+(void|float[234]?|half[234]?|VSOut|[A-Z]\w*)\s+\w+\s*\('
    r'|\bnumthreads\s*\(|\bRW(StructuredBuffer|ByteAddressBuffer|Buffer|Texture\w+)\s*<|\bSV_(Dispatch|Group|Position|Target|Vertex|Instance|Primitive|Depth|Coverage)\w*'
    r'|:\s*register\s*\(\s*[btsu]\d|\bcbuffer\s+\w+|\bRaytracingAccelerationStructur[e]\b|\[shader\(\\?"|\bRayQuery\s*<|\bTraceRay\s*\('
    r'|@dx\.op\.|@air\.|!air\.|!dx\.\w+ = |\bdcl_(constantbuffer|resource|uav|input|output|temps|thread_group)|\bld_structure[d]|\bstore_structure[d]'
    r'|^[^\w\n#]*define\s[\w ]{0,80}\s@|\btarget (?:datalayout|triple)\s*=|\bOpEntryPoin[t]\b|^\s*#version \d+|\bgl_(?:Position|FragCoord)\b|\blayout\s*\(\s*(?:location|set|binding)\s*='
    r'|^\s*(ps|vs|cs|ms|gs|hs|ds|lib)_[56]_\d\s*$', re.M)
# Name, pattern, what it means and, for the slow ones, pieces in small letters of which every hit holds one
RULES = (
    ('program-id', re.compile(r'(?<![0-9A-Za-z])(?<![0-9a-fA-F]_)(?:0x)?((?:[0-9a-fA-F]_?){15}[0-9a-fA-F])(?:_?u(?:ll|64|128)?|ULL)?(?![0-9A-Za-z]|_[0-9])'),
     'a 16-digit number, the form of a game program\'s name', ()),
    ('short-id', re.compile(r'(?<![0-9A-Za-z#.-])(?<![0-9a-fA-F]_)((?=[0-9a-f]*[a-f])(?=[a-f]*[0-9])[0-9a-f]{8,15})(?![0-9A-Za-z-]|_[0-9a-f]{4})'),
     'a short hex number, the way such a name is often cut', ()),
    ('program-name', re.compile(r'\b((?:CS|PS|VS|MS|HS|DS|GS|AS)_[A-Z][a-z]\w{3,})'),
     'a name like those of a game\'s shader programs', ('cs_', 'ps_', 'vs_', 'ms_', 'hs_', 'ds_', 'gs_', 'as_')),
    ('gpu-code', re.compile(r'^[^\w\n]*(?:[0-9a-fA-F]{4,}:?[ \t]+)*((?:s|v|ds|buffer|tbuffer|image|flat|exp)_[a-z0-9_]+[ \t]+(?:[sv]\[?\d|vcc|exec|m0|scc|null|-?\d))', re.M),
     'a line of disassembled console shader', ()),
    ('address', re.compile(r'\b(0x14[0-9a-fA-F]{7})\b'), 'an address inside a Windows program, such as the game', ('0x14',)),
    ('decompiled', re.compile(r'\b((?:sub|FUN|DAT|loc|off|unk|qword|dword|PTR|LAB)_1?[0-9A-Fa-f]{6,}|undefined[48] |__int64 __fastcal[l]|Hex-Ray[s]|Ghidr[a]|IDA Pr[o]\b'
                              r'|Binary Ninj[a]|Hopper Disassemble[r])'), 'the output of a disassembler or decompiler', ()),
    ('restated', re.compile(r'(?i)(\btranscribed (?:branch|line|word|instruction)|\b(?:from|in|per|after) (?:its|their|the (?:title|game)\'s) (?:decompil|disassembl)\w+)'),
     'program text written down again from the game', ('transcribed', 'decompil', 'disassembl')),
    ('kit', re.compile(r'\b(D3D12XBOX\w+|D3D1[12]X_\w+|GDK[X]|XD[K]\b|d3d12_x[s]\w*|Xg[A-Z]\w+Tile\w*|sceGnm\w+|sceAgc\w+|libSce\w+|Prosper[o]|PlayStation SD[K]|NintendoSD[K]|nn::\w+)'),
     'a name from a console kit that the published WinMac does not use', ()),
    ('foreign', re.compile(r'(?i)(\b(?:strictly|company|microsoft|apple|amd|nda)\W+confidential\b|confidential and proprietar[y]|proprietary and confidentia[l]'
                           r'|all rights reserved\.? (?:do not|unauthori[sz]ed)|under (?:an? )?NDA\b|not for (?:re)?distribution|EMBEDDED PROVISIO[N])'),
     'a notice from somebody else\'s closed source', ('confidential', 'reserved', 'nda', 'distribution', 'provision')),
    ('copyright', re.compile(r'(?i)((?:copyright\s*(?:\(c\)|\u00a9)?|\(c\)|\u00a9)\s*(?:19|20)\d\d[^\n]{0,90}|copyright\s+(?:\(c\)|\u00a9)\s*[A-Z][^\n]{0,90})'),
     'a copyright holder nobody has entered yet', ('copyright', '(c)', '\u00a9')),
    ('key', re.compile(r'(-----BEGIN [A-Z ]*(?:PRIVATE KEY|CERTIFICATE|PGP)[A-Z ]*-----|\bgh[pousr]_[A-Za-z0-9]{20,}|\bgithub_pat_\w{20,}|\bAKIA[0-9A-Z]{16}\b|\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}'
                       r'|\bxox[abpr]-[A-Za-z0-9-]{10,}|\bAIza[0-9A-Za-z_-]{30,}|\beyJ[A-Za-z0-9_-]{15,}\.eyJ[A-Za-z0-9_-]{15,}'
                       r'|(?i:\b(?:password|passwd|kennwort|passwort|secret|api[_-]?key|access[_-]?token)\b["\']?\s*[:=]\s*["\'][^"\'\s$<{]{6,}["\']))'), 'a key, a certificate or a password', ()),
    ('path', re.compile(r'((?:/Users|/home)/(?!(?:you|me|name|user|username|someone|shared|public|test|example|\.\.\.|\$|<|\*|x|winmac|crossover|player|steamuser)\b)(?![$<*{\\"\'` )\]|:;,.])[^/\s"\'`)\]]+'
                        r'|[A-Za-z]:\\+Users\\+(?!(?:you|name|user|public|default|crossover|steamuser)\b)[A-Za-z][^\\\s"\']*|/private/tmp/claud[e]\S*|/Volumes/(?!(?:NAME|\.\.\.|\$|<|\*|x\b))[A-Z][\w .-]+)', re.I),
     'a path on somebody\'s Mac', ('/users/', '/home/', ':\\', '/private/tmp/', '/volumes/')),
    ('email', re.compile(r'(?<![A-Za-z0-9._%+-])([A-Za-z0-9][A-Za-z0-9._%+-]*@(?:[A-Za-z0-9-]+\.)+[A-Za-z]{2,})(?![\w(:])'), 'an e-mail address', ('@',)),
)
# Words as checksums of their lower-case letters, so that this file does not say what it looks for: the game and its maker.
# The names of people come from the Mac that runs the check (own_names); none is kept here, not even as a checksum.
UNSAID = {'name', 'title', 'key', 'short-id', 'program-name'}              # rules whose entries on the list are checksums, too
TITLE = {'77f17d47f276', '776581edab47', '7c7c1e458ba7', '0f47dd87cde8', 'b6d5ee9d665b', '7626518e064a'}
COMMON = {'macbook', 'studio', 'mini', 'imac', 'local', 'user', 'users', 'admin', 'root', 'home', 'test', 'winmac', 'hybrid', 'player', 'gast', 'guest', 'apple',
          'computer', 'desktop', 'laptop', 'macos', 'github', 'gmail', 'icloud', 'mail', 'noreply', 'localhost', 'example', 'name', 'runner', 'build', 'from', 'with'}
WORD = re.compile(r'[^\W\d_]{3,}')
PART = re.compile(r'[A-Z][a-z]{2,}|[A-Z]{3,}(?![a-z])')                  # the words in aWordLikeThis
digests = {}


def digest(word):
    d = digests.get(word)
    if d is None:
        d = digests[word] = hashlib.sha256(word.lower().encode('utf-8')).hexdigest()[:12]
    return d


def ask(*cmd):
    try:
        return subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=10).stdout.decode('utf-8', 'replace').strip()
    except (OSError, subprocess.SubprocessError):
        return ''


def own_names():
    """Who works on this Mac: login, full name, computer name and Git's global identity"""
    try:
        login = getpass.getuser()
    except (KeyError, OSError):
        login = ''
    text = ' '.join((login, ask('/usr/bin/id', '-F'), ask('/usr/sbin/scutil', '--get', 'ComputerName'), ask('/usr/bin/git', 'config', '--global', 'user.name'),
                     ask('/usr/bin/git', 'config', '--global', 'user.email').split('@')[0]))
    return {digest(w) for w in WORD.findall(text) if len(w) > 3 and w.lower() not in COMMON}


# ---- 3. What is public, and what we have read ---------------------------------------------------------------------------
class Public:
    """What the published WinMac holds: its files and lines and, when somebody asks, its numbers and names"""

    def __init__(self, commits=()):
        self.files, self.lines, self.texts, self.asked = {}, set(), [], {}
        blobs = set()
        for c in commits:
            for path, _, oid in tree(c):
                self.files.setdefault(path, set()).add(oid)
                blobs.add(oid)
        for _, data in read_blobs(sorted(blobs)):
            self.add(data)

    def add(self, data):
        text = as_text(data)
        if text is not None:
            self.lines.update(map(str.strip, text.split('\n')))
            self.texts.append(text)

    @functools.cached_property
    def small(self):
        return '\n'.join(self.texts).lower()

    @functools.cached_property
    def digits(self):
        return self.small.replace('_', '')

    def has(self, value):
        """Is this number or name in the published text, as a word of its own?"""
        value = plain(value)
        if value not in self.asked:
            self.asked[value] = self.find(value)
        return self.asked[value]

    def find(self, value):
        if len(value) > 40:                      # a whole notice, perhaps cut off in a word
            return value in self.small
        text = self.digits if HEX.fullmatch(value) else self.small
        at = text.find(value)
        while at >= 0:
            if (not text[max(0, at-1):at].isalnum() or text[max(0, at-2):at] == '0x') and WORD_END.match(text, at+len(value)):
                return True
            at = text.find(value, at+1)
        return False


HEX = re.compile(r'[0-9a-f]+')
WORD_END = re.compile(r'(?:u(?:ll?|32|64|128)?|ll?)?(?![0-9a-z])')


def plain(value):
    """One spelling for the same thing: 0x9E37_79B9 and 9e3779b9, "A  Name" and "a name" """
    value = re.sub(r'\s+', ' ', value).strip().lower()
    return re.sub(r'^0x|_', '', value) if re.fullmatch(r'(0x)?[0-9a-f_]+', value) else value


def as_text(data):
    if b'\0' in data:
        return None
    try:
        return data.decode('utf-8')
    except UnicodeDecodeError:
        return None


def tree(commit):
    """(path, mode, oid) of every file in a commit"""
    for row in git('ls-tree', '-r', '-z', '--full-tree', commit).split(b'\0'):
        if row:
            info, path = row.split(b'\t', 1)
            mode, _, oid = info.decode().split()
            yield path.decode('utf-8', 'surrogateescape'), mode, oid


def read_blobs(oids):
    """(oid, content) for each object, through one Git process"""
    if not oids:
        return
    p = subprocess.Popen(('git', '-C', ROOT, 'cat-file', '--batch'), stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    try:
        for oid in oids:
            p.stdin.write(oid.encode()+b'\n')
            p.stdin.flush()
            head = p.stdout.readline().split()
            if len(head) != 3:
                raise Broken('object %s is missing' % oid)
            data = p.stdout.read(int(head[2]))
            p.stdout.read(1)
            yield oid, data
    finally:
        p.stdin.close()
        p.stdout.close()
        p.wait()


class Allowed:
    """tools/sauber.json: what the rules find although it is ours, each with a reason"""

    def __init__(self, data, originals=()):
        self.public = list(data.get('public', {}))
        never = data.get('never', [])                        # files of later versions of the original: Setup reads them on every Mac, they never go in
        self.outside = {x['path'] for x in (*originals, *never) if not x.get('ours')}
        self.outside_sums = {x[k] for x in originals for k in ('sha256', 'sha256_danach')} | {x['sha256'] for x in never}
        self.no_places = {x['path'] for x in never if x.get('ours')}                # we have a file of the same name, without the places in the game
        self.files, self.big, self.tables = (data.get(k, {}) for k in ('files', 'big', 'tables'))
        self.shader_files, self.shader_lines, self.saves = (data.get(k, {}) for k in ('shader_files', 'shader_lines', 'saves'))
        if len(self.saves) > 1:
            raise Broken('%s: "saves" is for one file, the save of the benchmark. No other file that is not text goes in' % LIST)
        self.words = collections.defaultdict(list)           # a word, or "#" and its checksum, which --explain shows
        for e in data.get('words', []):
            for w in e['words']:
                if e['rule'] in UNSAID and w[:1] != '#':
                    raise Broken('%s: enter the checksum for the rule "%s", so that the list does not say the word itself' % (LIST, e['rule']))
                self.words[(e['rule'], plain(w))].append(e.get('in', ''))
        reasons = [(k, p, why) for k in ('public', 'files', 'big', 'tables') for p, why in data.get(k, {}).items()]
        reasons += [(k, p, e.get('why')) for k in ('shader_files', 'shader_lines', 'saves') for p, e in data.get(k, {}).items()]
        reasons += [('words', ' '.join(e['words'])[:60], e.get('why')) for e in data.get('words', [])]
        reasons += [(ORIGINALS, x['path'], x.get('why')) for x in originals] + [('never', x['path'], x.get('why')) for x in never]
        for kind, what, why in reasons:
            if not isinstance(why, str) or len(why) < 12:
                raise Broken('%s: "%s" gives no reason for %s' % (LIST, kind, what))

    def word(self, rule, value, path):
        value = plain(value)
        return any(path.startswith(place) for key in (value, '#'+digest(value)) for place in self.words.get((rule, key), ()))


def without_words(text):
    """The list without the words it allows, which have to stand there. Everything else in it is checked like any other text."""
    try:
        words = {w for e in json.loads(text)['words'] for w in e['words']}
    except (ValueError, KeyError, TypeError):
        return text
    return re.sub(r'"(?:[^"\\]|\\.)*"', lambda m: '""' if json.loads(m.group(0)) in words else m.group(0), text)


# ---- 4. The check of one file -------------------------------------------------------------------------------------------
NUMBER = re.compile(r'[-+]?(?:0[xX]([0-9a-fA-F_]+?)|\d[\d._]*(?:[eE][-+]?\d+)?)(?:_?[uUiIfFlL]\w{0,4})?')
PACKED = re.compile(r'[A-Za-z0-9+/=]{40,}')
LONG = re.compile(r'(?<![A-Za-z0-9+/=])[A-Za-z0-9+/=]{%d,}' % MAX_RUN)
BYTES = re.compile(r'(?:\\x[0-9a-fA-F]{2}[\s"\'\\b]*?){64,}')
COMMENT = re.compile(r'(?m)(//|#)[^\n]*$|/\*.*?\*/')
APART = str.maketrans(dict.fromkeys(',;:(){}[]"\'#', ' '))


def amounts(text):
    """How much data sits in one row: characters of hex or base64 (also over many lines), hex digits of numbers, numbers"""
    packed = max(map(len, LONG.findall(text)), default=0)
    row = 0
    for line in text.split('\n'):
        if len(line) < 40:
            row = 0
            continue
        line = line.strip(' \t\r"\'\\,;+()[]#*/')
        line = line[:-2] if line.endswith('\\n') else line
        row = row+len(line) if PACKED.fullmatch(line) and re.search(r'\d', line) and re.search(r'[A-Za-z]', line) else 0
        packed = max(packed, row)
    digits = max((m.group(0).count('\\x')*2 for m in BYTES.finditer(text)), default=0) if '\\x' in text else 0
    numbers = 0
    for version in (text, COMMENT.sub('', text)):          # a row of numbers may have remarks between, or stand in a remark
        n = d = 0
        for token in version.translate(APART).split():
            m = NUMBER.fullmatch(token) if token[0] in '0123456789+-' else None
            if not m:
                if token != '//':
                    n = d = 0
                continue
            n, d = n+1, d+len((m.group(1) or '').replace('_', ''))
            numbers, digits = max(numbers, n), max(digits, d)
    return packed, digits, numbers


class New:
    """The lines of a text, without those that are published. A rule looks through all of them at once, which is quick, and
    then again at each line where it found something."""

    def __init__(self, text, public=None):
        self.lines = [(i, line) for i, line in enumerate(map(str.strip, text.split('\n')), 1) if line and not (public and line in public.lines)]
        self.text = '\n'.join(line for _, line in self.lines)
        self.starts = [0]+list(itertools.accumulate(len(line)+1 for _, line in self.lines))

    def hits(self, pattern):
        rows = set()
        for m in pattern.finditer(self.text):
            first = bisect.bisect_right(self.starts, m.start())-1
            rows.update(range(first, max(first+1, bisect.bisect_right(self.starts, m.end()-1))))
        return [self.lines[k] for k in sorted(rows) if k < len(self.lines) and pattern.search(self.lines[k][1])]


def lines_sum(lines):
    return hashlib.sha256('\n'.join(line for _, line in lines).encode('utf-8')).hexdigest()[:12]


def words_found(path, new, public, allowed, names):
    """The rules for new lines. [(rule, line number, what, the word)]"""
    out, small = [], new.text.lower()
    for rule, pattern, what, pieces in RULES:
        if pieces and not any(p in small for p in pieces):
            continue
        if rule == 'short-id' and path == LIST:
            continue                             # its checksums look the same
        for i, line in new.hits(pattern):
            for m in pattern.finditer(line):
                value = m.group(1)
                if rule == 'program-id' and (len(set(plain(value))) < 4 or '-' in line[max(0, m.start()-1):m.end()+1]):
                    continue                     # 0, all bits set and the like, or part of a longer number with dashes
                if not allowed.word(rule, value, path) and not public.has(value):
                    out.append((rule, i, '%s: %s' % (what, value[:70]), value))
    for word in sorted(set(WORD.findall(new.text)) | set(PART.findall(new.text))):
        for rule, words, what in (('name', names, 'the name of a person'), ('title', TITLE, 'the name of the game or its maker')):
            if digest(word) in words and not allowed.word(rule, word, path):
                out += [(rule, i, what, word) for i, line in new.lines if word in line]
    return out


def check_text(path, new, public, allowed, names):
    return [f[:3] for f in words_found(path, new, public, allowed, names)]


def check(path, data, public, allowed, names, oid=None):
    """Everything that is wrong with one file"""
    if SHADER_PATH.search(path):
        return [('shader', 0, 'this path is one of replacement shaders or of compiled ones; they never go in')]
    if path in allowed.outside or hashlib.sha256(data).hexdigest() in allowed.outside_sums:
        return [('original', 0, 'a file of the original WinMac that never goes in (%s or %s says why); Setup gets it on every Mac' % (ORIGINALS, LIST))]
    if oid is not None and oid in public.files.get(path, ()):
        return []                                # byte for byte the published file
    if path in allowed.saves and allowed.saves[path].get('sha256') == hashlib.sha256(data).hexdigest():
        return []                                # the save of the benchmark, byte for byte the one that was entered
    out, name = [], path.rsplit('/', 1)[-1]
    ext = name.rsplit('.', 1)[-1].lower() if '.' in name[1:] else ''
    if name in NAMES or ext in DATA:
        if path not in public.files and path not in allowed.files:
            out.append(('file', 0, 'a new data file that is not on the list; read it and enter it under "files" (%s)' % LIST))
    elif ext not in CODE and not any(p.match(path) for p, _ in PLACES):
        out.append(('file', 0, 'this kind of file is not on the positive list for this place'))
    if len(data) > MAX_SIZE and path not in allowed.big:
        out.append(('file', 0, '%d KiB, more than the %d a source file may have' % (len(data)//1024, MAX_SIZE//1024)))
    for magic, what in MAGIC:
        if data.startswith(magic):
            out.append(('binary', 0, 'it starts like %s' % what))
    text = as_text(data)
    if text is None:
        return out+[('binary', 0, 'it is not text')]
    new = New(without_words(text) if path == LIST else text, public)
    if path in allowed.no_places:
        out += [('places', i, 'a number that could be a place in the game: the file of this name in the original has them, ours must not') for i, line in new.lines if PLACE.search(line)]
    if SHADER_FILE.search(name):
        e = allowed.shader_files.get(path)
        if not e or e.get('sha256') != hashlib.sha256(data).hexdigest():
            out.append(('shader', 0, 'a shader source that is neither the published one nor one that has been read (%s)' % LIST))
    else:
        lines, e = new.hits(SHADER_TEXT), allowed.shader_lines.get(path)
        if lines and (not e or lines_sum(lines) not in e.get('sum', '').split()):                # one for each version that was read: --commits sees them all
            out += [('shader', i, 'shader text nobody has entered as read: %s' % line[:80]) for i, line in lines]
    if path not in allowed.tables:
        packed, digits, numbers = amounts(text)
        if packed > MAX_RUN:
            out.append(('data', 0, '%d characters of hex or base64 in one piece' % packed))
        if digits > MAX_RUN:
            out.append(('data', 0, '%d hex digits in one row of numbers' % digits))
        if numbers > MAX_NUMBERS:
            out.append(('data', 0, '%d numbers in one row' % numbers))
    if ext == 'patch' and re.search(r'(?m)^GIT binary patch', text):
        out.append(('binary', 0, 'a patch that carries a binary file'))
    return out+check_text(path, new, public, allowed, names)


# ---- 5. What is checked -------------------------------------------------------------------------------------------------
def odd_mode(mode):
    return {'120000': 'a link; links can point anywhere on a Mac', '160000': 'another repository inside this one'}.get(mode)


def working_tree():
    """(path, mode, oid, content) of every file that Git tracks or would add"""
    known = {}
    for row in git('ls-files', '-s', '-z').split(b'\0'):
        if row:
            info, path = row.split(b'\t', 1)
            known[path.decode('utf-8', 'surrogateescape')] = info.split()[0].decode()
    for path in git('ls-files', '-z', '--others', '--exclude-standard').split(b'\0'):
        if path:
            known.setdefault(path.decode('utf-8', 'surrogateescape'), '100644')
    for path in sorted(known):
        full = os.path.join(ROOT, path)
        if os.path.islink(full):
            yield path, '120000', None, b''
        elif os.path.isfile(full):
            with open(full, 'rb') as f:
                data = f.read()
            yield path, known[path], hashlib.sha1(b'blob %d\0' % len(data)+data).hexdigest(), data
        elif os.path.isdir(full):
            yield path, '160000', None, b''


def staged():
    parts = git('diff', '--cached', '--raw', '-z', '--no-renames', '--abbrev=40', '--diff-filter=ACMRT').split(b'\0')
    rows = [(path.decode('utf-8', 'surrogateescape'), info.split()[1].decode(), info.split()[3].decode()) for info, path in zip(parts[::2], parts[1::2])]
    return contents(rows)


def contents(rows):
    kept = {}
    for oid, data in read_blobs(sorted({oid for _, mode, oid in rows if not odd_mode(mode)})):
        kept[oid] = data
    for path, mode, oid in rows:
        yield path, mode, oid, kept.get(oid, b'')


def to_push(remote, lines):
    """The revisions that go up, and what has a text of its own besides them: the names of branches, and tags"""
    args, texts = [], {}
    for line in lines:
        part = line.split()
        if len(part) != 4:
            raise Broken('not a line of the pre-push hook: %s' % line[:80])
        texts['the name %s' % part[2]] = part[2]
        oid = part[1]
        if set(oid) == {'0'}:
            continue                             # a branch that is deleted over there
        args.append(oid)
        while git('cat-file', '-t', oid).strip() == b'tag':
            tag = git('cat-file', 'tag', oid).decode('utf-8', 'replace')
            texts['tag %s' % part[2]] = tag.split('\n', 2)[2]
            oid = tag.split('\n', 1)[0].split()[1]
    # Only what this very remote has is left out: that was checked when it went up. Never what other remotes have, such as
    # the original WinMac, whose history holds its replacement shaders.
    return (args+['--not', '--remotes=%s' % remote] if args else []), texts


def versions(args):
    """Every version of a file, and every commit, that the given revisions reach"""
    commits = git('rev-list', '--reverse', *args).decode().split() if args else []
    return sorted({row for c in commits for row in tree(c)}), commits


def check_all(files, public, allowed, names):
    out, n = {}, 0
    for path, mode, oid, data in files:
        n += 1
        found = [('link', 0, odd_mode(mode))] if odd_mode(mode) else check(path, data, public, allowed, names, oid)
        found += [f for f in check_text(path, New(path), public, allowed, names) if f[0] != 'program-id']      # a file's name is text, too
        if found:
            out.setdefault(path, []).extend(f for f in found if f not in out.get(path, []))
    return out, n


def check_texts(texts, public, allowed, names):
    out = {what: check_text('commit', New(text), public, allowed, names) for what, text in texts.items()}
    return {what: found for what, found in out.items() if found}


def commit_texts(commits):
    return {'commit %s (author, committer or message)' % c[:12]: git('show', '-s', '--format=%an%n%ae%n%cn%n%ce%n%B', c).decode('utf-8', 'replace') for c in commits}


# ---- 6. Counter-tests: made-up examples that must be found, and harmless ones that must not ------------------------------
def selftest():
    """Everything here is invented. The examples are put together at run time, so that this file passes its own check."""
    public, given, save = Public(), '5a1b'+'2c3d'+'4e5f'+'6071', b'PK\x03\x04a\0b'
    read = [''.join(['ker', 'nel void %s(texture2d<float> t [' % x, '[texture(0)]', '])']) for x in ('first', 'second', 'never_read')]
    allowed = Allowed({'files': {'ok.md': 'an example of the test', LIST: 'the list of the test'}, 'words': [
        {'rule': 'program-id', 'words': ['0x9e3779b97f4a7c15'], 'why': 'a constant of hash functions'}, {'rule': 'program-id', 'words': ['#'+digest(given)], 'why': 'given by its checksum'}],
        'saves': {'tools/a/save.zip': {'sha256': hashlib.sha256(save).hexdigest(), 'why': 'an example of the test'}},
        'shader_lines': {'tools/b.sh': {'sum': ' '.join(lines_sum([(1, x)]) for x in read[:2]), 'why': 'an example of the test'}},
        'never': [{'path': 'crates/a/src/later.rs', 'sha256': hashlib.sha256(b'fn later() {}').hexdigest(), 'why': 'an example of the test'},
                  {'path': 'crates/a/src/ours.rs', 'sha256': hashlib.sha256(b'fn theirs() {}').hexdigest(), 'ours': True, 'why': 'an example of the test'}]},
        [{'path': 'crates/a/src/outside.rs', 'sha256': hashlib.sha256(b'fn as_published() {}').hexdigest(), 'sha256_danach': hashlib.sha256(b'fn changed() {}').hexdigest(), 'why': 'an example of the test'}])
    names, title = {digest('mustermann')}, digest('beispielspiel')
    public.add(b'int published = 1; // 0123456789abcdee\n')
    public.files['a.md'] = public.files['a.json'] = public.files['a.toml'] = public.files['a.patch'] = public.files['crates/a/src/outside.rs'] = {'x'}
    j = ''.join
    num = j(chr(97+i % 6)+str(i % 10) for i in range(3, 11))
    bytes_ = [i*37 % 256 for i in range(600)]
    kernel = j(['ker', 'nel void lighting(texture2d<float> t [', '[texture(0)]', '])'])
    find = {
        'shader': [('shaders/replace/x.txt', b'a'), ('tools/x/%s.compute.py' % num, b'a'), ('tools/shader-replace/a.json', b'{}'), ('tools/a.views', b'a'), ('Warmcache/a.py', b'a'),
                   ('crates/a/src/b.hlsl', b'float4 main() { return 1; }'), ('tools/metal/a/x.metal', b'int a;'), ('tools/a.sh', kernel.encode()), ('tools/b.sh', read[2].encode()),
                   ('apps/a/src/m.rs', j(['[num', 'threads(8, 8, 1)]']).encode()), ('apps/a/src/m.rs', j(['%3 = call float @dx', '.op.unary.f32(i32 7, float %2)']).encode()),
                   ('a.md', j(['#include <metal', '_stdlib>']).encode()), ('tools/a.py', j(['Texture2D<float4> t : reg', 'ister(t0);']).encode()),
                   ('a.rs', j(['float4 main() : S', 'V_Target0']).encode()), ('a.rs', j(['layout(', 'location = 0) out vec4 c;']).encode()), ('a.rs', j(['def', 'ine void @main() {']).encode())],
        'original': [('crates/a/src/outside.rs', b'x'), ('b.rs', b'fn as_published() {}'), ('b.rs', b'fn changed() {}'), ('crates/a/src/later.rs', b'x'), ('b.rs', b'fn later() {}'),
                     ('crates/a/src/ours.rs', b'fn theirs() {}')],
        'places': [('crates/a/src/ours.rs', b'const AT: usize = 0x12_34ab;'), ('crates/a/src/ours.rs', b'let at = 1_234_567;')],
        'restated': [('b.rs', j(['// the title\'s function transc', 'ribed branch for branch']).encode()), ('b.rs', j(['// (read in its dis', 'assembly)']).encode()),
                     ('b.rs', j(['// from the game\'s decomp', 'ilation']).encode())],
        'binary': [('a.md', b'MZ\x90'), ('a.json', b'MTLB....'), ('a.md', b'\xcf\xfa\xed\xfe'), ('a.md', b'DXBC'), ('a.md', b'a\0b'), ('a.md', b'\xff\xfe\x00'), ('a.md', b'\x89PNG'),
                   ('a.md', b'PK\x03\x04'), ('a.md', b'RPF8'), ('a.patch', b'GIT binary patch\nliteral 5\n'), ('a.md', b'version https://git-lfs.github.com/spec/v1\n'),
                   ('tools/a/save.zip', save+b'c'), ('tools/b/save.zip', save), ('save.zip', save)],
        'file': [('tools/a.dylib', b'a'), ('tools/a.exe', b'a'), ('tools/a.so', b'a'), ('a/b.app/Contents/MacOS/wine', b'a'), ('a.p12', b'a'), ('a.mobileprovision', b'a'), ('a.pem', b'a'),
                 ('docs/images/a.png', b'a'), ('tools/other/a.m', b'int a;'), ('a.bin', b'a'), ('a.ini', b'a'), ('a.md', b' '*600000), ('tools/a.metallib', b'a'), ('sub/Start.command', b'a'),
                 ('new.json', b'{}'), ('new.txt', b'a'), ('sub/LICENSE', b'a'), ('protocol.log', b'a')],
        'data': [('a.rs', b'"'+b'A1'*400+b'"'), ('a.rs', b'"'+b'"\n"'.join([b'aB3d'*19]*12)+b'"'), ('a.md', b'\n'.join([b'0a1B'*16]*12)),
                 ('a.rs', j('0x%02x, ' % b for b in bytes_).encode()), ('a.rs', j('0x%02x%02x%02x%02x, // word\n' % tuple(bytes_[i:i+4]) for i in range(0, 600, 4)).encode()),
                 ('a.rs', j('\\x%02x' % b for b in bytes_).encode()), ('a.rs', j('%d, ' % b for b in bytes_).encode()), ('a.json', j('[%d, %d.5],\n' % (b, b) for b in bytes_).encode()),
                 ('a.toml', j('%d\n' % b for b in bytes_).encode()), ('a.rs', j('// 0x%02x, 0x%02x\n' % (b, b) for b in bytes_).encode()),
                 ('a.rs', b'\n'.join([b'// '+b'0a1B'*16]*12)), ('a.json', j('"0x%02x", ' % b for b in bytes_).encode())],
        'program-id': [('a.rs', b'let x = 0x'+num.encode()+b';'), ('a.md', num.encode()), ('a.rs', (num[:8]+'_'+num[8:]+'_u64').encode()), ('a.json', ('{"%s": 1}' % num.upper()).encode()),
                       ('a.sh', ('static int cs_%s_fast;' % num).encode()), (LIST, ('{"words": [], "x": "%s"}' % num).encode())],
        'short-id': [('a.rs', ('// mirrors `%s`' % num[:8]).encode()), ('a.sh', ('# %s:cut' % num[:10]).encode()), ('a.sh', ('static int cs_%s_fast;' % num[:8]).encode())],
        'program-name': [('a.rs', j(['// as in C', 'S_MadeUpLight_2']).encode()), ('a.md', j(['`P', 'S_Madeup*`']).encode())],
        'gpu-code': [('a.md', j(['s_mov', '_b32 s4, 0']).encode()), ('a.md', j(['00001000: BF800000  image', '_sample v0, v[2:3]']).encode())],
        'address': [('a.rs', j(['at 0x14', '1234567']).encode())],
        'decompiled': [('a.md', j(['su', 'b_140012340()']).encode()), ('a.md', j(['FU', 'N_140012340']).encode()), ('a.md', j(['Ghi', 'dra']).encode())],
        'kit': [('a.rs', j(['D3D12X', 'BOX_MADE_UP_FLAG']).encode()), ('a.md', j(['GD', 'KX headers']).encode()), ('a.md', j(['the X', 'DK says']).encode())],
        'title': [('a.md', b'das Beispielspiel'), ('a.sh', b'WINMAC_BEISPIELSPIEL6_X=1')],
        'foreign': [('a.md', j(['Microsoft Conf', 'idential']).encode()), ('a.md', j(['Confidential and pro', 'prietary']).encode())],
        'copyright': [('a.rs', j(['// Copy', 'right (c) 20', '24 Somebody Else Inc.']).encode())],
        'key': [('a.md', j(['-----BEGIN PRI', 'VATE KEY-----']).encode()), ('a.md', ('gh'+'p_'+'a1B2'*9).encode()), ('a.toml', j(['pass', 'word = "hunter2hunter2"']).encode()),
                ('a.md', ('AK'+'IA'+'ABCDEFGH12345678').encode())],
        'path': [('a.md', j(['/Us', 'ers/mustermann/Desktop']).encode()), ('a.md', j(['C:\\Us', 'ers\\mustermann\\x']).encode()), ('a.md', j(['/private/tmp/cla', 'ude-501/x']).encode())],
        'email': [('a.md', j(['someone', '@', 'example', '.com']).encode())],
        'name': [('a.md', j(['Muster', 'mann war hier']).encode()), ('a.md', j(['x_MUSTER', 'MANN_1']).encode()), ('a.md', j(['desMuster', 'mannMac']).encode())],
    }
    fine = [('tools/a/save.zip', save), ('tools/b.sh', read[0].encode()), ('tools/b.sh', read[1].encode()), ('a.rs', b'let a = 0x9e37_79b9_7f4a_7c15_u64; // 0123456789abcdee is published\n'), ('Start.command', b'#!/bin/sh\necho hello\n'), ('ok.md', b'text'),
            ('a.rs', b'//! `$HOME/Library` and /Users/you/x and ~/Library\nlet z = 0xffff_ffff_ffff_ffff_u64;'), ('.githooks/pre-push', b'#!/bin/sh\n'),
            ('a.rs', b'const T: [u32; 4] = [0x1f, 0x2f, 0x3f, 0x4f]; // a kernel of truth\n'), ('a.toml', b'checksum = "'+b'a1'*32+b'"\n'), ('a.rs', j('%d, 7, a%d,\n' % (b, b) for b in bytes_).encode()),
            ('a.rs', ('let y = 0x%s_%s; let z = 7_123_456_789_012_345_678_u64;' % (given[:8], given[8:].upper())).encode()), (LIST, ('{"words": [{"rule": "program-id", "words": ["%s"]}]}' % num).encode()),
            ('crates/a/src/b.s', b'mov rax, rbx\n'), ('tools/hybrid/a.c', b'int main(void) { return 0; }\n'), ('a.md', b'grid [[1, 2], [3, 4]] and @returns'),
            ('a.rs', ('let y = 0x%s; let z = -6.85e37f32; // {%s-6480-440f-b618-4767%s}, #%s, CS_OPS_STATUS' % (num[:8], num[:8], num[:8], num[:12])).encode())]
    bad = []
    TITLE.add(title)
    for rule, examples in find.items():
        for path, data in examples:
            if rule not in {r for r, _, _ in check(path, data, public, allowed, names)}:
                bad.append('%s was not found in %s: %r' % (rule, path, data[:40]))
    for path, data in fine:
        r = check(path, data, public, allowed, names)
        if r:
            bad.append('a harmless %s was refused: %s' % (path, r[0]))
    TITLE.discard(title)
    missing = {r[0] for r in RULES}-set(find)
    if missing:
        bad.append('no counter-test for %s' % ', '.join(sorted(missing)))
    text = j(['Muster', 'mann\n', 'm', '@', 'muster', '.de\nmade up'])
    if {r for r, _, _ in check_text('commit', New(text), public, allowed, names)} != {'name', 'email'}:
        bad.append('a name in a commit was not found')
    if odd_mode('120000') is None or odd_mode('160000') is None or odd_mode('100644') is not None:
        bad.append('links are not found')
    if set(check_all([('a.md', '120000', None, b''), ('Mustermann.py', '100644', None, b'')], public, allowed, names)[0]) != {'a.md', 'Mustermann.py'}:
        bad.append('a link or a name in a file name was not found')
    for what, data in (('say a key', {'words': [{'rule': 'key', 'words': ['a word itself'], 'why': 'an example of the test'}]}),
                       ('allow a second save', {'saves': {p: dict(sha256=hashlib.sha256(save).hexdigest(), why='an example of the test') for p in ('a.zip', 'b.zip')}})):
        try:
            Allowed(data)
            bad.append('the list may '+what)
        except Broken:
            pass
    return bad, sum(map(len, find.values()))+len(fine)+5


# ---- 7. Front end -------------------------------------------------------------------------------------------------------
def explain(paths, public, allowed, names):
    for path in paths:
        path = os.path.relpath(os.path.abspath(path), ROOT)
        with open(os.path.join(ROOT, path), 'rb') as f:
            data = f.read()
        if SHADER_FILE.search(path):
            print('"%s": {"sha256": "%s", "why": "..."}' % (path, hashlib.sha256(data).hexdigest()))
            continue
        text = as_text(data) or ''
        new = New(text, public)
        lines = new.hits(SHADER_TEXT)
        for i, line in lines:
            print('%6d  %s' % (i, line[:200]))
        print('data in one row: %d characters, %d hex digits, %d numbers' % amounts(text))
        print('"%s": {"sum": "%s", "why": "..."}' % (path, lines_sum(lines)))
        for rule, i, _, word in words_found(path, new, public, allowed, names):
            print('%6d  {"rule": "%s", "words": ["%s"], "in": "%s", "why": "..."}   checksum: "#%s"' % (i, rule, '...' if rule in UNSAID else word, path, digest(plain(word))))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    g = ap.add_mutually_exclusive_group()
    g.add_argument('--staged', action='store_true')
    g.add_argument('--selftest', action='store_true')
    g.add_argument('--push', metavar='REMOTE')
    g.add_argument('--commits', metavar='RANGE')
    g.add_argument('--explain', metavar='FILE', nargs='+')
    a = ap.parse_args()
    bad, tests = selftest()
    if bad:
        raise Broken('the counter-tests fail: '+'; '.join(bad[:5]))
    if a.selftest:
        print('sauber: %d counter-tests passed' % tests)
        return 0
    try:
        with open(os.path.join(ROOT, LIST), encoding='utf-8') as f, open(os.path.join(ROOT, ORIGINALS), encoding='utf-8') as g:
            allowed = Allowed(json.load(f), json.load(g))
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as e:
        raise Broken('%s or %s cannot be read: %s' % (LIST, ORIGINALS, e))
    if not allowed.outside:
        raise Broken('%s names no file' % ORIGINALS)
    if not allowed.public:
        raise Broken('%s names no published commit' % LIST)
    public, names = Public(allowed.public), own_names()
    if a.explain:
        explain(a.explain, public, allowed, names)
        return 0
    if a.push is not None or a.commits:
        args, texts = to_push(a.push, sys.stdin.read().splitlines()) if a.push is not None else ([a.commits], {})
        rows, commits = versions(args)
        found, n = check_all(contents(rows), public, allowed, names)
        texts.update(commit_texts(commits))
        found.update(check_texts(texts, public, allowed, names))
        what = 'file versions in %d commits' % len(commits)
    else:
        found, n = check_all(staged() if a.staged else working_tree(), public, allowed, names)
        what = 'files'
    for path in sorted(found):
        for rule in sorted({r for r, _, _ in found[path]}):
            hits = [f for f in found[path] if f[0] == rule]
            for _, line, text in hits[:SHOWN]:
                print('%s%s: [%s] %s' % (path, ':%d' % line if line else '', rule, text), file=sys.stderr)
            if len(hits) > SHOWN:
                print('%s: [%s] and %d more' % (path, rule, len(hits)-SHOWN), file=sys.stderr)
    if found:
        print('\nsauber: NOT clean, %d places among %d %s have something that does not belong here. Nothing may be uploaded.\n'
              'Take it out. If it is ours, read it and enter it with a reason in %s (tools/sauber.py --explain FILE helps).' % (len(found), n, what, LIST), file=sys.stderr)
        return 1
    print('sauber: %d %s are clean (%d counter-tests passed)' % (n, what, tests))
    return 0


if __name__ == '__main__':
    try:
        sys.exit(main())
    except Broken as e:
        print('sauber: the check did not work, so nothing may be uploaded: %s' % e, file=sys.stderr)
        sys.exit(2)
