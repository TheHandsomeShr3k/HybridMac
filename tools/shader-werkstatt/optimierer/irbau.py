# SPDX-License-Identifier: GPL-3.0-or-later
"""irbau.py: eine uebersetzte Shaderdatei (.ir im Metal-Cache) zerlegen, im Klartext aendern und wieder zusammensetzen.

Aufbau einer .ir-Datei: 'RIMV', Version, JSON-Laenge, Bibliothekslaenge, Name, JSON, Metal-Bibliothek (MTLB). In der Bibliothek stehen
Bitcode-Laenge (MDSZ), Pruefsumme (HASH = SHA-256 des Bitcodes), Lage der Reflexionsdaten (RLST) und eine Kennung (UUID).
Es werden immer nur Dateien in eigenen Kopien geschrieben. Den Bitcode lesen und schreiben bitstrom.py und irlocker.py selbst. LLVM (llvm-dis, llvm-as) wird nur fuer Klartext und Pruefung gebraucht.
"""
import glob,hashlib,os,re,struct,subprocess as sp
ORT=None
def llvm():
    """Ordner mit llvm-dis und llvm-as (Homebrew). WINMAC_LLVM_BIN geht vor. Geprueft mit LLVM 21 und 23."""
    global ORT
    if ORT is None:
        L=[os.environ.get('WINMAC_LLVM_BIN') or '']+['/opt/homebrew/opt/llvm/bin']+sorted(glob.glob('/opt/homebrew/opt/llvm@*/bin'),reverse=True)
        ORT=next((o.rstrip('/')+'/' for o in L if o and os.path.exists(o+'/llvm-dis') and os.path.exists(o+'/llvm-as')),None)
        if ORT is None: raise RuntimeError('LLVM is missing (brew install llvm)')
    return ORT
def lies(p):
    b=open(p,'rb').read();assert b[:4]==b'RIMV';v,j,m=struct.unpack('<III',b[4:16]);i=b.find(b'MTLB');assert len(b)-i==m
    return b[:i],b[i:]
def teile(L):
    q=struct.unpack('<9Q',L[16:88]);return dict(zip('groesse flo fls puo pus pro prs bco bcs'.split(),q))
def bitcode(L): k=teile(L);return L[k['bco']:k['bco']+k['bcs']]
def text(bc):
    r=sp.run([llvm()+'llvm-dis','-o','-','-'],input=bc,capture_output=True)
    if r.returncode: raise RuntimeError(r.stderr.decode()[:400])
    return r.stdout.decode('latin1')
def huelle(roh,cpu=0xffffffff):
    if roh[:4]==b'BC\xc0\xde': roh=struct.pack('<5I',0x0b17c0de,0,20,len(roh),cpu)+roh
    return roh+b'\0'*(-len(roh)%16)
def setze(kopf,L,bc):
    """Neue .ir-Datei mit ausgetauschtem Bitcode; alles andere bleibt."""
    k=teile(L);a,e=k['bco'],k['bco']+k['bcs'];V=bytearray(L[:a]);rest=L[e:]
    def tag(n,l):
        i=V.find(n+struct.pack('<H',l));assert i>0 and V.count(n+struct.pack('<H',l))==1,n;return i+6
    V[tag(b'HASH',32):tag(b'HASH',32)+32]=hashlib.sha256(bc).digest();o=tag(b'MDSZ',8);V[o:o+8]=struct.pack('<Q',len(bc))
    o=tag(b'RLST',16);assert struct.unpack('<QQ',V[o:o+16])==(e,len(rest));V[o:o+8]=struct.pack('<Q',a+len(bc))
    o=tag(b'UUID',16);V[o:o+16]=hashlib.sha256(b'winmac-opus'+bc).digest()[:16]
    V[16:24]=struct.pack('<Q',a+len(bc)+len(rest));V[80:88]=struct.pack('<Q',len(bc));N=bytes(V)+bc+rest
    K=bytearray(kopf);K[12:16]=struct.pack('<I',len(N));return bytes(K)+N
