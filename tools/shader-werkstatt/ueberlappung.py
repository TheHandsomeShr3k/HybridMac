# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Behind which programs may the next work begin early? Makes the list of WINMAC_M4_SHADOW_LISTEN (tools/macos/metal-bridge.sh) out of the
programs this Mac has translated from its own copy of the game. Nothing of it is in this repository, only the rule.

The rule asks what a program is able to do, not which one it is. A DXIL program declares every operation it uses, so nearly all of it is read
without its instructions:
  depth, color   a pixel program that writes no memory and reads no texel buffer (color: it has a colour output)
  pick           a compute program that chooses draws: it counts them with an atomic, writes two texel buffers, samples nothing and reads
                 no texel buffer; and the one that sets such a counter back: it reads nothing and writes the four words 0 1 1 0

What the rule cannot see is what two programs do to the same buffer. Picking and the geometry of the next pass may begin while pixels of the
pass before are still being drawn, even behind a barrier of the game. So no pick, vertex or mesh program may write a buffer that a listed pixel
program reads. Somebody has to look at that, once for each version of the game, and the starter takes a list only if its checksum is one of
PROVEN: the same programs give the same list on every Mac. Another version of the game gives another list, and then the switch does nothing.

  ueberlappung.py FILE    the checksum of a list, and what it holds"""
import hashlib
import re
import struct
import sys
from pathlib import Path

sys.path.append(str(Path(__file__).resolve().parent/'optimierer'))
from bitstrom import BLOB, C6, FEST, FOLGE, VBR, Z6, Schnell      # noqa: E402

PROVEN = ('64227a77dc2654160222842e8a09847a6290b0d043b718d0f2d787d90007095d',)       # checksums of lists that were looked at and played with
NAME = 'overlap.txt'                                               # beside the finished store of a graphics chip
KINDS = 'pick', 'depth', 'color'
MODULE, CONSTANTS, FUNCTION, NAMES, TYPES = 8, 11, 12, 14, 17       # blocks of LLVM bitcode
PIXEL, COMPUTE = 5, 7                                              # stages of a file of the shader cache
WRITES = re.compile('[sS]tore|[aA]tomic|UpdateCounter|^write')
MAP = re.compile(r'guest->cache mapping.*? kind="VSH2" guest_hash="([0-9a-f]{16})".*? cache_path=.*?[\\/]shaders[\\/](\S+)')
COLOURS = re.compile(r'\x1b\[[0-9;]*m')


def block(r, width, info, nr, want):
    """[block number, records, inner blocks]. Of the inner ones only those `want` names are read; the others are jumped over by their length"""
    short, records, inner, target = list(info.get(nr, ())), [], [], None

    def one(kind, bits):
        return r.fix(bits) if kind == FEST else r.vbr(bits) if kind == VBR and bits else ord(Z6[r.fix(6)]) if kind == C6 else 0

    def even():
        r.p = (r.p+31) & ~31

    def enough(bits):                                              # a damaged file can name any number
        if r.p+bits > r.n:
            raise ValueError('past the end')

    def narrow(bits):                                              # and any width
        if bits > 64:
            raise ValueError('too wide')
        return bits
    narrow(width)
    while True:
        enough(0)
        a = r.fix(width)
        if a == 0:
            even()
            return nr, records, inner
        if a == 1:
            n, w = r.vbr(8), r.vbr(4)
            even()
            size = r.fix(32)
            if n in want:
                inner.append(block(r, w, info, n, want))
            else:
                r.p += size*32
            continue
        if a == 2:
            n, k = r.vbr(5), []
            enough(4*n)
            while len(k) < n:
                if r.fix(1):
                    k.append(('L', r.vbr(8)))
                else:
                    kind = r.fix(3)
                    k.append((kind, narrow(r.vbr(5)) if kind in (FEST, VBR) else 0))
            (info.setdefault(target, []) if nr == 0 else short).append(k)
            continue
        if a == 3:
            code, n = r.vbr(6), r.vbr(6)
            enough(6*n)
            v = [code]+[r.vbr(6) for _ in range(n)]
        else:
            v, i, k = [], 0, short[a-4]
            while i < len(k):
                kind, bits = k[i]
                if kind == 'L':
                    v.append(bits)
                elif kind == FOLGE:
                    n, i = r.vbr(6), i+1
                    enough(n)
                    v += [one(*k[i]) for _ in range(n)]
                elif kind == BLOB:
                    n = r.vbr(6)
                    even()
                    r.p += n*8
                    even()
                else:
                    v.append(one(kind, bits))
                i += 1
        if nr == 0 and v[0] == 1:
            target = v[1]
        r.room -= len(v)                                           # or numbers that take no bits at all
        if r.room < 0:
            raise ValueError('too many numbers')
        records.append(v)


def module(bitcode, *want):
    r = Schnell(bitcode)
    r.room = 4*r.n
    if r.fix(32) != 0xdec04342 or r.fix(2) != 1:
        raise ValueError('no bitcode')
    n, w = r.vbr(8), r.vbr(4)
    r.p = (r.p+31) & ~31
    r.fix(32)
    if n != MODULE:
        raise ValueError('no module')
    return block(r, w, {}, n, (0, *want))


def parts(file):
    """(stage, bitcode, number of colour outputs) of a file of the shader cache that holds one program, else None"""
    if file[:4] != b'VSH2':
        return None
    stage, start = struct.unpack_from('<I', file, 4)[0], file.index(b'DXBC')
    n, found = struct.unpack_from('<I', file, start+28)[0], {}
    for q in struct.unpack_from('<%dI' % n, file, start+32):
        found[file[start+q:start+q+4]] = file[start+q+8:start+q+8+struct.unpack_from('<I', file, start+q+4)[0]]
    code, out = found[b'DXIL'], found.get(b'OSG1')
    off, size = struct.unpack_from('<II', code, 16)
    names = [] if out is None else [struct.unpack_from('<I', out, struct.unpack_from('<I', out, 4)[0]+32*i+4)[0] for i in range(struct.unpack_from('<I', out)[0])]
    return stage, code[8+off:8+off+size], sum(out[x:out.index(b'\0', x)].upper().startswith(b'SV_TARGET') for x in names)


def operations(bitcode):
    """Names of the operations a program declares, like 'textureLoad.f32'"""
    names = (''.join(map(chr, v[2:])) for nr, records, _ in module(bitcode, NAMES)[2] if nr == NAMES for v in records if v[0] == 1)
    return {x[6:] for x in names if x.startswith('dx.op.')}


def sets_back(bitcode):
    """Is the only store of this small program one of the words 0 1 1 0? The values of an instruction are named by their distance to it, so everything
    that makes a value is counted: what the module declares, its constants, the constants of the function, then its instructions."""
    m = module(bitcode, NAMES, CONSTANTS, FUNCTION, TYPES)
    types, functions, constant, calls = [], {}, {}, []
    for v in next(x[1] for x in m[2] if x[0] == TYPES):
        if v[0] not in (1, 19):                                    # the number of types, the name of the next one
            types.append(v)
    names = {v[1]: ''.join(map(chr, v[2:])) for x in m[2] if x[0] == NAMES for v in x[1] if v[0] == 1}
    n = 0
    for v in m[1]:
        if v[0] in (7, 8, 9, 14):                                  # a variable, a function, an alias (old, new)
            if v[0] == 8:
                functions[n] = v
            n += 1

    def constants(records, n):
        of = None
        for v in records:
            if v[0] == 1:
                of = types[v[1]]
                continue
            if of[0] == 7 and v[0] in (2, 4):                      # an integer: null, or a number with its sign in the lowest bit
                constant[n] = 0 if v[0] == 2 else (v[1] >> 1)*(-1 if v[1] & 1 else 1)
            n += 1
        return n
    for x in m[2]:
        if x[0] == CONSTANTS:
            n = constants(x[1], n)
    bodies = [x for x in m[2] if x[0] == FUNCTION]
    if len(bodies) != 1:
        return False
    for x in bodies[0][2]:
        if x[0] == CONSTANTS:
            n = constants(x[1], n)
    for v in bodies[0][1]:
        if v[0] == 34:                                             # a call: attributes, convention, its type if bit 15 of that says so, whom, with what
            i = 3 if v[2] >> 15 & 1 else 0
            if not i or n-v[i+1] not in functions:
                return False
            calls.append((names.get(n-v[i+1], ''), [n-a & 0xffffffff for a in v[i+2:]]))
            if types[types[v[i]][2]][0] != 2:                      # it gives something back
                n += 1
        elif v[0] in (2, 3, 26, 28, 29):                           # two values, another type, a part of one, a comparison, a choice
            n += 1
        elif v != [1, 1] and v[0] not in (10, 33, 35):             # one block without branches; the end, where it was in its source
            return False
    stores = [a for name, a in calls if WRITES.search(name)]
    return len(stores) == 1 and len(stores[0]) == 10 and [constant.get(a) for a in stores[0][4:8]] == [0, 1, 1, 0]


def kind(file):
    """'depth', 'color', 'pick' or None for a file of the shader cache"""
    p = parts(file)
    if not p or p[0] not in (PIXEL, COMPUTE):
        return None
    full = operations(p[1])
    ops, writes = {x.split('.')[0] for x in full}, {x for x in full if WRITES.search(x) and x.split('.')[0] != 'storeOutput'}
    if p[0] == PIXEL:
        return None if writes or 'bufferLoad' in ops else 'color' if p[2] else 'depth'
    if any(x.startswith(('sample', 'textureGather')) for x in ops) or 'bufferLoad' in ops:
        return None
    if writes == {'atomicBinOp.i32', 'bufferStore.f32', 'bufferStore.i32'} and {'getDimensions', 'textureLoad'} <= ops:
        return 'pick'
    if writes == {'rawBufferStore.i32'} and not ops & {'rawBufferLoad', 'textureLoad'} and sets_back(p[1]):
        return 'pick'
    return None


def one(job):
    """For a pool: (program, its kind, or 'error ...')"""
    program, path = job
    try:
        return program, kind(Path(path).read_bytes())
    except Exception as e:                                         # whatever is wrong with a file, its program stays off the list
        return program, 'error %s: %s' % (type(e).__name__, e)


def mapping(line):
    """(program, its file inside the folder `shaders`) if this line of our program says so (WINMAC_SHADER_CACHE_MAP_LOG)"""
    m = MAP.search(COLOURS.sub('', line)) if 'guest->cache mapping' in line else None
    return (m[1], m[2].replace('\\', '/')) if m else None


def checksum(text):
    return hashlib.sha256(''.join(sorted(x+'\n' for x in text.splitlines() if x and x[0] != '#')).encode()).hexdigest()


def write(path, kinds):
    """The file, all at once: one line for each program that has a kind"""
    text = ''.join('%s %s\n' % (k, p) for p, k in sorted(kinds.items(), key=lambda x: (x[1], x[0])))
    new = Path(path).with_suffix('.new')
    new.write_text('# Made by the shader workshop on this Mac from the programs of its own copy of the game. Not for passing on.\n'+text, encoding='utf-8')
    new.replace(path)
    return checksum(text)


def proven(path):
    """May the game be started with this list?"""
    try:
        return bool(PROVEN) and checksum(Path(path).read_text(encoding='utf-8')) in PROVEN
    except (OSError, ValueError):
        return False


if __name__ == '__main__':
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    lines = [x.split()[0] for x in Path(sys.argv[1]).read_text(encoding='utf-8').splitlines() if x and x[0] != '#']
    print(checksum(Path(sys.argv[1]).read_text(encoding='utf-8')), ' '.join('%s %d' % (k, lines.count(k)) for k in sorted(set(lines))))
