# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""Bausteine der Pruefungen: ein kleiner nachgebauter Mac in einem Ordner, mit einem Scheinprogramm statt Wine. Das Spiel, das
echte Wine und die Grafikkarte sind nirgends beteiligt.
Als Programm aufgerufen startet diese Datei den echten Starter, aber ohne das Systemprotokoll zu lesen, ohne Fenster nach vorn
zu holen und mit einem festen Geraet:   bausteine.py STARTER [Argumente ...]"""
import functools
import hashlib
import json
import os
import runpy
import signal
import struct
import subprocess as sp
import sys
import time
from pathlib import Path

HIER = Path(__file__).resolve().parent
STARTER = HIER.parent/'starter.py'
sys.path.insert(0, str(HIER.parent))
from kern.orte import SCHUTZ              # noqa: E402

GERAET = dict(chip='Apple M5 Pro', klasse='pro', familie=1010, ram_gib=24, gpu_kerne=16, macos='27.2.1', modell_kurz='MacBook Pro')
KOEDER = 'koeder.mensch'+'@beispiel.org 192.168.7.23 gh'+'p_abcdefghijklmnopqrstuvwxyz012345'      # erfunden, muss im Log ersetzt sein

# Spielt Wine: schreibt ein Protokoll wie das echte und endet so, wie die Datei "drehbuch" im Spielordner es sagt.
WINE = r'''#!/bin/bash
set -u
spiel="${WINMAC_GAME_DIR#Z:}"; spiel="${spiel//\\//}"
art=$(cat "$spiel/drehbuch")
echo "resolution     on: the title's output is $WINMAC_OUTPUT (WINMAC_OUTPUT, built in)"
[ "$6" = series-s ] && echo "console        Xbox Series S" || echo "console        Xbox Series X"
echo "population     crowd density $WINMAC_CROWD_DENSITY, traffic density $WINMAC_TRAFFIC_DENSITY (WINMAC_CROWD_DENSITY, WINMAC_TRAFFIC_DENSITY)"
echo "winmac_metal: Waechter an: WINMAC_M4_RESID_WARTEN=5, Flugschreiber an, Notbremse nach 6 s, Auslastung der Karte lesbar"
[ "${WINMAC_METAL_BOUNDS:-}" != 0 ] || echo "WINMAC_M5_WIDE_WINDOW: coalescing same-handle RO rawBufferLoad ops into load4 gap=8"
echo "2026-12-24T10:00:00.000Z  WARN probe: Koeder @KOEDER@ in $WINMAC_GAME_DIR und $HOME"
printf '%s\n' "$@" > "$HOME/aufruf"
stand="$WINEPREFIX/drive_c/users/crossover/AppData/Local/winmac/data/@STAND@"
[ "$art" = still ] || [ "$art" = benchmark ] || { mkdir -p "$stand/Slot~1"; echo "gespielt von $$" >> "$stand/Slot~1/daten"; }
[ ! -f "$spiel/f10" ] || { ini="${stand%%/saves/*}/settings.ini"; echo "f10 $WINMAC_METALFX_FG: $(tr '\n' ' ' < "$ini" 2>/dev/null)"; cp "$spiel/f10" "$ini"; }
( echo x > "$spiel/eingebrochen" ) 2>/dev/null && echo "ZAUN OFFEN: Schreiben"
/bin/cat "@GEHEIM@" >/dev/null 2>&1 && echo "ZAUN OFFEN: Lesen"
/usr/bin/nc -w 1 -U /var/run/mDNSResponder </dev/null >/dev/null 2>&1 && echo "ZAUN OFFEN: Namensdienst"
( exec 3<>/dev/tcp/127.0.0.1/9 ) 2>&1 | grep -q "not permitted" || echo "ZAUN OFFEN: Netz"
for plan in "${WINMAC_FSR4_ROOT:-/nirgends}"/build/fsr412_*/bindings.json; do
  [ -f "$plan" ] || continue
  /bin/cat "$(sed -n 's/.*"initializer": "\([^"]*\)".*/\1/p' "$plan")" >/dev/null 2>&1 && echo "FSR 4: Gewichte gelesen" || echo "FSR 4: Gewichte fehlen"
done
k="${WINMAC_CODE_FIXES:-}"; k="${k#Z:}"; k="${k//\\//}"
[ -z "$k" ] || { /bin/cat "$k" >/dev/null 2>&1 && echo "fixes: read" || echo "fixes: not readable"; }
b="${WINMAC_KEY_BINDINGS:-}"; b="${b#Z:}"; b="${b//\\//}"
[ -z "$b" ] || { /bin/cat "$b" >/dev/null 2>&1 && echo "keys: $(tr '\n' ' ' < "$b")" || echo "keys: not readable"; ( echo x >> "$b" ) 2>/dev/null && echo "ZAUN OFFEN: Schreiben"; }
p="${WINMAC_DXIL_PACK:-}"; p="${p#Z:}"; p="${p//\\//}"
[ -z "$p" ] || { /bin/cat "$p" >/dev/null 2>&1 && echo "packed shaders: read" || echo "packed shaders: not readable"; }
s="$WINMAC_METAL_CACHE/shader-containers"
[ -z "${WINMAC_SPILL_SHADERS:-}" ] || { mkdir -p "$s"; echo "programs there: $(/usr/bin/wc -l < "$s/programs.idx" 2>/dev/null || echo 0)" | tr -d ' '; echo x >> "$s/programs.bin"; echo x >> "$s/programs.idx"; }
t="${WINMAC_TITLE_PROFILE:-}"; t="${t#Z:}"; t="${t//\\//}"
[ -z "$t" ] || /usr/bin/sed -n '/^title notes/p' "$t" 2>/dev/null || echo "title notes: not readable"
r="${WINMAC_REDSTONE_ROOT:-}"
[ -z "$r" ] || { /bin/cat "$r/plan.json" "$r/amd/model.bin" >/dev/null 2>&1 && echo "redstone: read" || echo "redstone: not readable"; /bin/cat "$r/../daneben" >/dev/null 2>&1 && echo "ZAUN OFFEN: Lesen"; }
[ "${WINMAC_REDSTONE_FG:-0}" = 0 ] || { echo "winmac_metal: first Redstone intermediate completed on GPU"; echo "GPUCLOCK g 1 1 2 3 4 1"; }
c="$WINMAC_METAL_CACHE/metal-cache-v1-f1010"; mkdir -p "$c/ir" "$WINMAC_METAL_CACHE/pipelines"
echo neu > "$c/pipelines-delta-late-1-2.metallib"; echo neu > "$c/ir/neues"; echo halb > "$c/ir/halb.ir.tmp.77.1"
l="$WINMAC_METAL_CACHE/pipelines/early-pipelines.txt"; { printf '%032d\n' 7; cat "$l" 2>/dev/null; } > "$l.neu"; mv "$l.neu" "$l"
[ -z "${WINMAC_M4_WEITER:-}" ] || echo "@URTEILT@$WINMAC_M4_WEITER: after an error of the GPU the game goes on if the GPU does"
h="${WINMAC_M4_DUMP_DIR:-}"
[ -z "$h" ] || { echo "hang folder: $(ls "$h" | wc -l | tr -d ' ') files before"; echo aus dem Spiel | tee "$h/hang-7.stream" "$h/hang-7.pages" >"$h/hang-7-after.pages"
  printf '%s\n' '==== submission 7, part 1, main queue: LOST, error 1 ==== 2026-12-24T10:00:00.000Z' 'call 1 | 5 | 1 | 1 | abababababababab | groups 1 1 1 | 8 8 1 | 0 (0) | - | feedfeedfeedfeed' >"$h/hang-7.txt"; }
for i in 1 2 3; do echo "GPUCLOCK p $i"; sleep 0.1; done
bilder() { welt $1 $2 8; }
# Bilder $1 bis $2 mit je $3 Auftraegen: 2 wie im Menue, 8 wie in der Welt
welt() { /usr/bin/awk -v a=$1 -v b=$2 -v n=$3 'BEGIN { for (i = a; i <= b; i++) for (k = n; k; k--)
  printf "GPUCLOCK %s %d %d000000 %d000000 %d000000 %d000000 1\n", (k == 1 ? "p" : "4"), i, i*35, i*35+1, i*35+30, i*35+31 }'; }
case "$art" in
  gut|still) exit 0 ;;
  verweis) bilder 1 1500; echo "2027-01-01T16:10:39.335000Z  WARN winmac::references: references: an entry was to be given back that was no longer there, so nothing was done (WINMAC_REFERENCE_FIX) times=1 taken=0 asked=90001"
    echo "2027-01-01T16:10:41.335000Z  WARN winmac::references: references: an entry was to be given back that was no longer there, so nothing was done (WINMAC_REFERENCE_FIX) times=2 taken=1 asked=90107";;
  falle) bilder 1 1500; echo "WinMac: first-chance exception 0xc000001d at title.dll+0x1000 (code 0f 0b cc)"
    echo '2026-12-24T10:00:01.000001Z  WARN winmac_loader::trap_returns: the title called a function that is nothing but a trap, as `delete` calls; the call returns 0 and the title goes on (WINMAC_TRAP_RETURNS) n=1 limit=32'; exit 0 ;;
  dateien*) bilder 1 1500; w='2026-12-24T10:00:01.000001Z  WARN winmac_hle::modules::dstorage: dstorage: a'; p='path="D:/pack.rpf" offset=64'
    echo "$w read failed at first and went well when it was tried again $p hr=0x80070006 tries=3 after_ms=5 saved=1"
    [ "$art" = dateien ] || exit 0; for i in 20 3000; do echo "$w file of the title's cannot be read any more $p error=The device is not ready. (os error 21) lost=$i"; done; exit 3 ;;
  voll) bilder 1 1500; echo 'winmac_metal: MTL4 command buffer 0 failed: code 1, The operation (MTL4CommandQueueErrorDomain error 1.), inner 8, out of memory'; exit 0 ;;
  benchmark|kurz) ( cd "$stand" && /usr/bin/find . -type f -exec /usr/bin/stat -f 'save: %N %z %m' {} + )
    welt 1 400 2; welt 401 3000 8
    [ "$art" = kurz ] && exit 0
    welt 3001 9500 8; while :; do sleep 0.2; done ;;
  lang) bilder 1600 2400; exit 0 ;;
  gebremst) bilder 1 1800; for i in $(seq 901 1800); do echo "GPUCLOCK p $i $((i*70))000000 $((i*70+1))000000 $((i*70+59))000000 $((i*70+60))000000 1"; done; exit 0 ;;
  viel) for k in 1 2 3 4 5 6 7 8; do bilder $((k*5000)) $((k*5000+4999)); sleep .3; done; exit 0 ;;
  absturz) echo "Fehler im Spiel"; exit 5 ;;
  bremse) echo "WINMAC-NOTBREMSE: Seit 6.0 s ist kein Auftrag fertig geworden"; sleep 0.5; exit 97 ;;
  karte) echo "winmac_metal: Metal 4 frame failed: code 3, Hang"; exec sleep 60 ;;
  zuletzt) echo "winmac_metal: MTL4 command buffer 7 failed: code 1, Lost"; exec sleep 60 ;;
  weiter|strahlen|weiter_absturz) echo "winmac_metal: MTL4 command buffer 7 failed: code 1, Lost"; echo "GPUCLOCK 4 1 1000000 2000000 3000000 4000000 0"; sleep 1
    echo "@WEITER@ (submission 7, code 1, 1 lost; number 1 of this session): 1.0 s later it is 369 orders further"
    [ "$art" != strahlen ] || { sleep 1; echo "winmac_metal: MTL4 command buffer 0 failed: code 1, Lost"; echo "@OHNE_STRAHLEN@, until the game is started again"
      echo "winmac_metal: WINMAC_M4_NEW_QUEUE: macOS begins nothing more of the second queue: a block of submission 90 might have begun 1.5 s ago and did not. A new one is there (number 1 of this session)"; sleep 1
      echo "@WEITER@ (submission 90, code 1, 2 lost; number 2 of this session): 1.0 s later it is 400 orders further"; }
    [ "$art" != weiter_absturz ] || { echo "Fehler im Spiel"; exit 5; }
    for i in $(seq 30); do echo "GPUCLOCK p $i"; sleep 0.2; done; exit 0 ;;
  fest_bremse) trap '' TERM INT; echo "WINMAC-NOTBREMSE: Seit 6.0 s ist kein Auftrag fertig geworden"; while :; do sleep 0.2; done ;;
  laeuft|fest) [ "$art" = laeuft ] || trap '' TERM INT; while :; do echo "GPUCLOCK p 9"; sleep 0.2; done ;;
esac
'''
SERVER = r'''#!/bin/bash
/usr/bin/nc -w 1 -U /var/run/mDNSResponder </dev/null >/dev/null 2>&1 && { echo "ZAUN OFFEN: Namensdienst"; exit 66; }
[ "$1" = -k ] && pkill -P $PPID -f "wine|repro-native" 2>/dev/null
exit 0
'''
ORIGINAL = r'''#!/bin/bash
art=$(cat "$(dirname "$1")/drehbuch")
echo "original: $1 $WINMAC_CONSOLE $WINMAC_DATA_DIR"
env | sort > "$(dirname "$0")/umgebung"
/usr/bin/nc -w 1 -U /var/run/mDNSResponder </dev/null >/dev/null 2>&1 && echo "ZAUN OFFEN: Namensdienst"
case "$art" in
  karte) echo "winmac_metal: command buffer failed: code 14"; exec sleep 60 ;;
  *) for f in 30 31 29 30 30 31 30; do echo "metal frame summary frame=$((n+=1700)) fps=$f.0"; done ;;
esac
'''
# Spielt die Shader-Werkstatt. Neben ihr steht in werkstatt.json, was sie sagt: `stand` auf "status", `alles` sind die Meldungen von "Make native" ("warten" = sie
# arbeitet, bis jemand sie anhaelt), und nach einem guten Ende gilt `danach`. Wonach jemand fragte, steht dann in werkstatt.gefragt
WERKSTATT = r'''
import json, os, sys, time
hier = os.path.splitext(os.path.abspath(__file__))[0]
with open(hier+'.json') as h:
    z = json.load(h)
with open(hier+'.gefragt', 'a') as h:
    h.write(sys.argv[1]+'\n')
if sys.argv[1] == 'stand':
    print(json.dumps(z['stand']))
    sys.exit()
try:
    for x in z['alles']:
        time.sleep(30) if x == 'warten' else print(json.dumps(dict(x, v=1)), flush=True)
except KeyboardInterrupt:
    print(json.dumps(dict(v=1, art='paused', text='Stopped.')), flush=True)
    sys.exit(3)
with open(hier+'.json', 'w') as h:
    json.dump(dict(z, stand=z['danach']), h)
sys.exit(x['art'] == 'error')
'''


def programm_bauen(ziel, laedt=('d3d12_xs.dll', 'kernel32.dll'), dll=False, maschine=0x8664):
    """Die kleinste Datei, die als 64-Bit-Windows-Programm mit diesen Bibliotheken gilt. Sie enthaelt kein Programm."""
    namen, ab = b'', 0x1000+20*(len(laedt)+1)
    tafel = b''
    for n in laedt:
        tafel += struct.pack('<IIIII', 0, 0, 0, ab+len(namen), 0)
        namen += n.encode()+b'\0'
    inhalt = (tafel+bytes(20)+namen).ljust(1024, b'\0')
    kopf = b'PE\0\0'+struct.pack('<HHIIIHH', maschine, 1, 0, 0, 0, 240, 0x2022 if dll else 0x22)
    wahl = struct.pack('<H', 0x20b).ljust(112, b'\0')+struct.pack('<IIII', 0, 0, 0x1000, 20*(len(laedt)+1))
    abschnitt = b'.rdata\0\0'+struct.pack('<IIII', len(inhalt), 0x1000, len(inhalt), 0x400)+bytes(16)
    ziel.write_bytes((b'MZ'.ljust(0x3c, b'\0')+struct.pack('<I', 0x40)+kopf+wahl.ljust(240, b'\0')+abschnitt).ljust(0x400, b'\0')+inhalt)


NAMEN = *SCHUTZ, 'WINMAC_FSR4_ROOT', 'frame generation makes no frame', 'WINMAC_HDR_SCREEN', 'WINMAC_HDR_FG', 'WINMAC_HDR_LOOK', 'WINMAC_REDSTONE_FG', 'WINMAC_ANTI_LAG'


def bruecke_bauen(ziel, prozessor='arm64', namen=NAMEN):
    """Eine winzige echte Bibliothek, die nur die Namen der Schutzschalter und von FSR 4 enthaelt, fuer einen oder mehrere Prozessoren."""
    quelle = ziel.with_suffix('.c')
    quelle.write_text('const char *namen[] = {%s, "GPUCLOCK %%c"};\n' % ', '.join('"%s"' % n for n in namen))
    sp.run(['/usr/bin/xcrun', 'clang', *(w for p in prozessor.split() for w in ('-arch', p)), '-dynamiclib', '-o', ziel, quelle], check=True)
    sp.run(['/usr/bin/codesign', '-f', '-s', '-', ziel], check=True, capture_output=True)


def spiel_bauen(ordner, titel='0000BEEF'):
    ordner.mkdir(parents=True, exist_ok=True)
    programm_bauen(ordner/'probe_titel.exe')
    (ordner/'MicrosoftGame.config').write_text('<Game><!-- <TitleId>11</TitleId> --><TitleId>%s</TitleId></Game>' % titel)
    (ordner/'appdata0.rpf').write_text('x')
    (ordner/'drehbuch').write_text('gut')
    return ordner/'probe_titel.exe'


def platz_bauen(ort, name, titel='', inhalt='erfunden', wann=1766600000, fassung=1):
    """Ein erfundener Speicherplatz, abgelegt wie von unserem Programm (xgamesave.rs), mit einem Kopf wie dem, den das Spiel dazu schreibt (siehe einfuhr.py).
    Rueckgabe: sein Ordner"""
    from kern import einfuhr
    v = ort/einfuhr.behaelter(name)/('v%d' % fassung)
    v.mkdir(parents=True)
    kopf = struct.pack('<4xI8xQ12x', len(inhalt.encode()), wann)+titel.encode('utf-16-le')
    for datei, b in (('0', inhalt.encode()), ('1', kopf.ljust(296, b'\0')), ('manifest', einfuhr.manifest(name, name, ('Content', 'Header')))):
        (v/datei).write_bytes(b)
        os.utime(v/datei, (wann, wann))
    return v.parent


def original_bauen(zustand, tag='v0.1.1'):
    o = zustand/'original'/tag
    for d in ('tools/macos', 'target/wine-cx/bin', 'target/metal/x86_64-windows'):
        (o/d).mkdir(parents=True)
    for p, text in ((o/'tools/macos/repro-native.sh', ORIGINAL), (o/'target/wine-cx/bin/wine', WINE), (o/'target/wine-cx/bin/wineserver', SERVER)):
        p.write_text(text)
        p.chmod(0o755)
    (o/'target/metal/x86_64-windows/winmac_metal.dll').write_text('dll')
    (zustand/'original/original.json').write_text(json.dumps(dict(v=1, tag=tag, commit='0'*40, ordner=tag, fertig=True)))
    return o


def mac_bauen(w, eintrag='hybrid'):
    """Ein kleiner nachgebauter Mac in einem Ordner. `eintrag`: unter welchem Namen pfade.json ihn nennt. Rueckgabe: pfade.json"""
    for d in ('stand/Slot~1', 'ersatz', 'fsr4/build/fsr411_1080', 'fsr4/build/fsr412_1080', 'fsr4/build/modell', 'fsr4/src', 'titel', 'zustand'):
        (w/d).mkdir(parents=True)
    spiel_bauen(w/'spiel')
    (w/'stand/Slot~1/daten').write_text('Spielstand\n')
    (w/'geheim').write_text('geheim')
    (w/'titel/titel.toml').write_text('# leer\n')
    for i in range(64):
        for endung in ('dxil', 'views'):
            (w/('ersatz/%016x.compute.%s' % (i, endung))).write_text('x')
    (w/'fsr4/build/modell/gewichte.bin').write_text('gewichte')
    (w/'fsr4/build/fsr412_1080/bindings.json').write_text(json.dumps(dict(initializer=str(w/'fsr4/build/modell/gewichte.bin'),
                                                                          initializer_sha256=hashlib.sha256(b'gewichte').hexdigest())))
    (w/'fsr4/build/fsr411_1080/bindings.json').write_text('{}')         # aelteres Modell, liegt in jeder ganzen Laufzeit und nennt keine Gewichte
    pfade = dict(v=1, spiel=str(w/'spiel'), spiel_exe='probe_titel.exe', spielstand=str(w/'stand'), laeufe=str(w/'Laeufe.noindex'),
                 fsr4=str(w/'fsr4'), msc=str(w/'msc.dylib'), ersatz=str(w/'ersatz'), titel=str(w/'titel'))
    from kern import spiel, wache
    wine = WINE.replace('@STAND@', str(spiel.spielstand_ort(w/'spiel'))).replace('@KOEDER@', KOEDER).replace('@GEHEIM@', str(w/'geheim'))
    for n in ('URTEILT', 'WEITER', 'OHNE_STRAHLEN'):
        wine = wine.replace('@%s@' % n, getattr(wache, n).decode())
    f = w/'hybrid'
    for d in ('wine/bin', 'bruecke/aarch64-unix', 'bruecke/x86_64-windows', 'prefix/dosdevices', 'prefix/drive_c/users/crossover', 'prefix/drive_c/users/Public',
              'warm/metal-cache-v1-f1010/ir', 'warm/pipelines', 'warm/images'):
        (f/d).mkdir(parents=True)
    os.symlink('../drive_c', f/'prefix/dosdevices/c:')
    os.symlink('/', f/'prefix/dosdevices/z:')
    (f/'prefix/user.reg').write_text('WINE REGISTRY\n')
    for name, text in (('wine', wine), ('wine-app', wine), ('wineserver', SERVER)):
        (f/'wine/bin'/name).write_text(text)
        (f/'wine/bin'/name).chmod(0o755)
    (f/'warm/pipelines/early-pipelines.txt').write_text('0'*32)
    (f/'warm/metal-cache-v1-f1010/alt.metallib').write_text('alt')
    (f/'warm/images/kopie.dll').write_text('kopie')
    bruecke_bauen(f/'bruecke/aarch64-unix/winmac_metal.so')
    (f/'bruecke/x86_64-windows/winmac_metal.dll').write_text('dll')
    (f/'probe.exe').write_text('exe WINMAC_CLOCK_START')       # kennt die feste Uhr, sonst liefe der Benchmark in diesen Pruefungen irgendwann ab
    pfade[eintrag] = {n: str(f/x) for n, x in (('wine', 'wine'), ('exe', 'probe.exe'), ('bruecke', 'bruecke'), ('prefix', 'prefix'), ('warmcache', 'warm'))}
    bruecke_bauen(w/'msc.dylib', 'arm64 x86_64')
    (w/'zustand/pfade.json').write_text(json.dumps(pfade))
    return w/'zustand/pfade.json'


def werkstatt_legen(w, alles=(), danach=None, **stand):
    """Legt einem nachgebauten Mac WERKSTATT hin und dazu einen Speicher, der schon einmal fertig war: Ohne den fragt sie vor einem Start niemand"""
    (w/'hybrid/warm/WERKSTATT.json').write_text('{}')
    (w/'werkstatt.py').write_text(WERKSTATT)
    (w/'werkstatt.json').write_text(json.dumps(dict(stand=dict(stand, v=1), alles=alles, danach=danach or stand)))


def redstone_legen(zustand):
    """Der Ordner, den Setup aus AMDs Datei fuer Zwischenbilder macht, mit Dateien ohne Inhalt, und daneben eine, die das Spiel nichts angeht. Rueckgabe: der Ordner"""
    from kern.orte import umwandler_fassung
    o = zustand/'nur-lokal/redstone'
    for n in ('plan.json', 'net-m5.metal', 'net-simd.metal', 'amd/model.bin', '../daneben'):
        (o/n).parent.mkdir(parents=True, exist_ok=True)
        (o/n).write_text('x')
    marke = dict(v=1, made_by=umwandler_fassung() or 'x', files={n: 'x' for n in ('plan.json', 'net-m5.metal', 'net-simd.metal', 'amd/model.bin')}, tested=dict(ok=True))
    (o/'redstone.json').write_text(json.dumps(marke))
    return o


def uebrig(w):
    """Programme, die nach einer Pruefung noch aus diesem Ordner laufen. Sie werden beendet. Beim echten Spiel waere jedes davon
    schlimm: Es haette die Grafikkarte weiter in der Hand, und niemand passte mehr auf. Nur das Loeschen eines alten Laufs, auf das
    niemand wartet (lauf.wegwerfen), darf noch fertig werden: Auf einem vollen Mac dauert es laenger als die Pruefung."""
    bis = time.monotonic()+20
    while True:
        r = sp.run(['/bin/ps', '-axo', 'pid=,command='], capture_output=True, text=True).stdout
        da = [z.split(None, 1) for z in r.splitlines() if str(w)+'/' in z]
        if not da or time.monotonic() > bis or any(not name.startswith('/bin/rm -rf ') for _, name in da):
            break
        time.sleep(.05)
    for pid, _ in da:
        try:
            os.kill(int(pid), signal.SIGKILL)
        except ProcessLookupError:
            pass
    return [name[:200] for _, name in da]


if __name__ == '__main__':
    from kern import lage, lauf, loslassen, nachher, nebenbei, protokoll, rohlog, wache, werkstatt
    if os.environ.get('WINMAC_PRUEFUNG_KARTE'):         # wie beschaeftigt die Karte nach dem Spiel ist
        nachher.nach_haenger = functools.partial(nachher.nach_haenger, last=lambda: int(os.environ['WINMAC_PRUEFUNG_KARTE']), pause=0)
        wache.NACHSICHT = 3
    if os.environ.get('WINMAC_PRUEFUNG_FEST'):          # ein Prozess, den auch SIGKILL nicht beendet: Das geht nur in macOS selbst, darum kommt es hier nie bei ihm an
        lauf.HALT, sp.Popen.kill = 1.5, lambda self: None
    if os.environ.get('WINMAC_PRUEFUNG_TAKT'):          # der Takt der Karte: eine Minute lang 1.400 MHz, danach so viele
        protokoll.takte = lambda run: [(s*10**9+10**8, 1400 if s < 60 else int(os.environ['WINMAC_PRUEFUNG_TAKT'])) for s in range(140)]
    if os.environ.get('WINMAC_PRUEFUNG_ROHLOG'):
        rohlog.HOECHSTENS, rohlog.KOPF, rohlog.ENDE, rohlog.TAKT = 2**22, 2**20, 2**20, .1       # vorn mehr als wache.GELADEN Bilder der Welt
    if os.environ.get('WINMAC_PRUEFUNG_M4'):
        GERAET.update(chip='Apple M4 Max', klasse='max', familie=1009)
    if os.environ.get('WINMAC_PRUEFUNG_M1'):
        GERAET.update(chip='Apple M1 Max', klasse='max', familie=1007)
    nebenbei.Fremdlast.pruefung_holen = lambda self: None
    hier = Path(sys.argv[sys.argv.index('--pfade')+1]).parents[1]
    werkstatt.DATEI = hier/'werkstatt.py' if (hier/'werkstatt.py').is_file() else werkstatt.DATEI
    if not (hier/'loslassen.py').is_file():         # an den Controller dieses Macs geht die Pruefung nie: ein Punkt je Mal
        (hier/'loslassen.py').write_text("from pathlib import Path\nPath(__file__).with_name('losgelassen').open('a').write('.')\n")
    loslassen.__file__ = str(hier/'loslassen.py')
    zettel = hier/'nach vorn'
    nebenbei.starter_nach_vorn = lambda: zettel.open('a').write('.') and 'test'       # ein Punkt je Mal
    nebenbei.spiel_nach_vorn = lambda run, job, stand, spielmodus: None
    lauf.laeuft_schon = lambda namen: False         # ein fremdes probe.exe auf diesem Mac geht die Pruefung nichts an
    offen = dict(x.split('=') for x in os.environ.get('WINMAC_PRUEFUNG_OFFEN', '').split(',') if x)       # und was sonst offen ist, auch nicht: Offen ist nur, was die Pruefung nennt (Name=GB,…)
    nebenbei.belegt = lambda: {('macOS', 'kernel_task'): [4., 0.], **{('apps', n): [float(gb), 0.] for n, gb in offen.items()}} if offen else {}
    nebenbei.speicher_knapp = lambda: bool(offen)
    lage.geraet_holen = lambda ordner=None, frisch=False: dict(geraet=GERAET, optionen={})
    sys.argv = sys.argv[1:]
    runpy.run_path(sys.argv[0], run_name='__main__')
