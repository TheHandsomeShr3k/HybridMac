#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
"""What this Mac can do: chip, GPU, memory, macOS, and for every option whether it works here, why, and what proves it.

  python3 tools/einrichten/geraet.py                 readable table
  python3 tools/einrichten/geraet.py --json          one line of JSON for the starter and the shader workshop
  python3 tools/einrichten/geraet.py --assume "Apple M2 Max,32,27.2.1"     the same for another Mac (chip, GB, macOS)

It only asks the system: nothing is started, built, written or sent.

"geht" has three values:
  ja           works, and was run on this kind of chip
  ungeprueft   should work according to the source or Apple's documents, but was never run on this kind of chip
  nein         does not work here
Everything was measured on ONE Mac, an M5 Pro with 16 GPU cores and 24 GB (macOS 27.2.1). Every other chip is a conclusion
from the source and from Apple's documents, and says so."""
import argparse
import ctypes
import json
import re
import subprocess as sp
import sys
from pathlib import Path

SYSENV = dict(PATH='/usr/bin:/bin:/usr/sbin:/sbin', LC_ALL='C')
FAMILY = {1: 1007, 2: 1008, 3: 1009, 4: 1009, 5: 1010, 6: 1011}      # Metal Feature Set Tables, page 2
TESTED = 'M5 Pro'                                                    # the only chip anything was run on
ROSETTA = Path('/Library/Apple/usr/libexec/oah/libRosettaRuntime')
TABLES = ('Metal Feature Set Tables, 23 October 2026', 'https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf')
BRIDGE = 'tools/macos/metal-bridge.sh'


def code(datei, stelle):
    return dict(art='code', datei=datei, stelle=stelle)


def apple(titel, url, aussage):
    return dict(art='apple', titel=titel, url=url, aussage=aussage)


def table(aussage):
    return apple(*TABLES, aussage)


def measured(aussage):
    return dict(art='gemessen', aussage=aussage)


# ---------------------------------------------------------------------------------------------------------- the system
def sysctl(*namen):
    aus = {}
    for n in namen:
        try:
            r = sp.run(['/usr/sbin/sysctl', '-n', n], env=SYSENV, capture_output=True, text=True, timeout=5)
            aus[n] = r.stdout.strip()
        except (OSError, sp.SubprocessError):
            aus[n] = ''
    return aus


def ioreg(*worte):
    try:
        return sp.run(['/usr/sbin/ioreg', '-w', '0', *worte], env=SYSENV, capture_output=True, text=True, timeout=10).stdout
    except (OSError, sp.SubprocessError):
        return ''


def metal():
    """GPU name, architecture and families, and whether MetalFX makes frames for it, asked from Metal itself. No compiler needed."""
    try:
        ctypes.CDLL('/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics')     # default device needs it
        objc = ctypes.CDLL('/usr/lib/libobjc.dylib')
        mtl = ctypes.CDLL('/System/Library/Frameworks/Metal.framework/Metal')
        mtl.MTLCreateSystemDefaultDevice.restype = ctypes.c_void_p
        objc.sel_registerName.restype = ctypes.c_void_p
        objc.sel_registerName.argtypes = [ctypes.c_char_p]
        send = ctypes.cast(objc.objc_msgSend, ctypes.c_void_p).value

        def call(obj, name, res, *args):
            f = ctypes.CFUNCTYPE(res, ctypes.c_void_p, ctypes.c_void_p, *[t for t, _ in args])(send)
            return f(obj, objc.sel_registerName(name.encode()), *[v for _, v in args])

        dev = mtl.MTLCreateSystemDefaultDevice()
        if not dev:
            return {}
        text = lambda o: (call(o, 'UTF8String', ctypes.c_char_p) or b'').decode('utf-8', 'replace')
        family = lambda f: bool(call(dev, 'supportsFamily:', ctypes.c_bool, (ctypes.c_long, f)))
        ctypes.CDLL('/System/Library/Frameworks/MetalFX.framework/MetalFX')
        objc.objc_getClass.restype, objc.objc_getClass.argtypes = ctypes.c_void_p, [ctypes.c_char_p]
        frames = objc.objc_getClass(b'MTLFXFrameInterpolatorDescriptor')                  # not there before macOS 26
        return dict(gpu=text(call(dev, 'name', ctypes.c_void_p)),
                    architektur=text(call(call(dev, 'architecture', ctypes.c_void_p), 'name', ctypes.c_void_p)),
                    familie=next((f for f in range(1015, 1000, -1) if family(f)), None), metal4=family(5002),
                    raytracing_api=bool(call(dev, 'supportsRaytracing', ctypes.c_bool)),
                    zwischenbilder=bool(frames and call(frames, 'supportsDevice:', ctypes.c_bool, (ctypes.c_void_p, dev))))
    except (OSError, AttributeError, ValueError):
        return {}


def cross_arch():
    """Apple's own answer whether this Mac can run x86-64 code through CrossArchitecture (os/arch/arm64.h, macOS 26.6)."""
    try:
        f = ctypes.CDLL(None).os_cross_arch_is_supported
        f.restype, f.argtypes = ctypes.c_bool, [ctypes.c_uint32]
        return bool(f(1))                                             # 1 = OS_CROSS_ARCH_X86_64
    except (OSError, AttributeError):
        return False


def chip_teile(chip):
    m = re.match(r'Apple M(\d+)(?: (Pro|Max|Ultra))?', chip)
    return (int(m[1]), (m[2] or 'base').lower()) if m else (None, None)


def lesen():
    s = sysctl('machdep.cpu.brand_string', 'hw.memsize', 'kern.osproductversion', 'kern.osversion', 'hw.model', 'hw.nperflevels')
    chip = s['machdep.cpu.brand_string']
    generation, klasse = chip_teile(chip)
    kerne = {}
    for i in range(int(s['hw.nperflevels'] or 0)):
        p = sysctl('hw.perflevel%d.physicalcpu' % i, 'hw.perflevel%d.name' % i)
        name = {'super': 'super', 'performance': 'leistung', 'efficiency': 'effizienz'}.get(
            p['hw.perflevel%d.name' % i].lower(), 'stufe%d' % i)
        kerne[name] = int(p['hw.perflevel%d.physicalcpu' % i] or 0)
    gpu = re.search(r'"gpu-core-count" = (\d+)', ioreg('-r', '-d', '1', '-c', 'IOAccelerator'))
    modell = re.search(r'"product-name" = <"([^"]+)"', ioreg('-r', '-p', 'IODeviceTree', '-n', 'product', '-d', '1'))
    m = metal()
    try:
        seite = hasattr(ctypes.CDLL(None), 'posix_spawnattr_set_4k_page_size_np')
    except OSError:
        seite = False
    return ergaenzt(dict(chip=chip, generation=generation, klasse=klasse, familie=m.get('familie') or FAMILY.get(generation),
                         architektur=m.get('architektur'), gpu_kerne=int(gpu[1]) if gpu else None, cpu_kerne=kerne,
                         ram_gib=round(int(s['hw.memsize'])/2**30) if s['hw.memsize'].isdigit() else None,
                         macos=s['kern.osproductversion'], build=s['kern.osversion'], modell=modell[1] if modell else '',
                         modell_id=s['hw.model'], metal4=bool(m.get('metal4')), raytracing_api=m.get('raytracing_api'),
                         zwischenbilder=m.get('zwischenbilder'),
                         seite_4k=seite, cross_arch=cross_arch(), rosetta=ROSETTA.exists()))


def angenommen(text):
    """Another Mac, for tests and for questions such as "would it run on an M2 Max": CHIP,GB[,macOS]."""
    t = [x.strip() for x in text.split(',')]
    chip = t[0] if t[0].startswith('Apple ') else 'Apple '+t[0]
    generation, klasse = chip_teile(chip)
    if not generation or len(t) < 2 or not t[1].isdigit():
        raise SystemExit('--assume expects for example "Apple M2 Max,32,27.2.1"')
    macos = t[2] if len(t) > 2 else '27.2.1'
    v = version(macos)
    return ergaenzt(dict(chip=chip, generation=generation, klasse=klasse, familie=FAMILY.get(generation, 1005+generation),
                         architektur=None, gpu_kerne=None, cpu_kerne={}, ram_gib=int(t[1]), macos=macos, build='', modell='Mac',
                         modell_id='', metal4=v >= (26,), raytracing_api=True, zwischenbilder=None, seite_4k=v >= (26,), cross_arch=v >= (27,),
                         rosetta=True))


def ergaenzt(g):
    g['modell_kurz'] = re.sub(r'\s*\(.*', '', g['modell'])
    g['familie_name'] = 'Apple%d' % (g['familie']-1000) if g['familie'] else None
    g['hw_raytracing'] = bool(g['familie'] and g['familie'] >= 1009)
    g['neuer_als_geprueft'] = bool(g['familie'] and g['familie'] > 1010)
    g['geprueft'] = bool(re.match(r'Apple %s\b' % TESTED, g['chip'] or ''))
    return g


def version(t):
    return tuple(int(x) for x in re.findall(r'\d+', t or '0')[:3]) or (0,)


# ---------------------------------------------------------------------------------------------------------- the options
def optionen(g):
    fam, ram, mac = g['familie'] or 0, g['ram_gib'] or 0, version(g['macos'])
    kurz = (g['chip'] or 'this chip').replace('Apple ', '')
    aus = []

    def dazu(kennung, name, grund, braucht, beleg, ohne_probe='', geprueft=True):
        """`grund` = why it does not work ('' = it does). `ohne_probe` = why it stays unproven even on the tested chip."""
        if grund:
            geht, satz = 'nein', grund
        elif not g['geprueft'] or not geprueft:
            neu = 'New chip, not tested. ' if g['neuer_als_geprueft'] else ''
            geht, satz = 'ungeprueft', neu+(ohne_probe or 'Should work, but was only run on an %s.' % TESTED)
        else:
            geht, satz = 'ja', ''
        aus.append(dict(id=kennung, name=name, geht=geht, grund=satz, braucht=braucht, beleg=beleg,
                        geprueft_auf=[TESTED] if geprueft else []))

    apple_silicon = '' if g['generation'] else 'Needs a Mac with an Apple chip.'
    dazu('hybrid', 'Hybrid (Wine and the Metal bridge run natively)',
         apple_silicon or ('Needs macOS 27.' if mac < (27,) else '') or
         ('' if g['cross_arch'] else 'macOS says that this Mac cannot run x86-64 code this way.') or
         ('' if g['seite_4k'] else 'This macOS cannot start a program with 4 KiB pages.'),
         'macOS 27, 4 KiB pages and Apple\'s Game Porting Toolkit 4',
         [apple('macOS SDK, os/arch/arm64.h', 'https://developer.apple.com/documentation/apple-silicon',
                'os_cross_arch_is_supported(), macOS 26.6: this check calls it'),
          apple('macOS SDK, spawn.h', 'https://developer.apple.com/documentation/apple-silicon',
                'posix_spawnattr_set_4k_page_size_np(), macOS 26.0: Wine must start with 4 KiB pages'),
          measured('CrossArchitecture.framework of Game Porting Toolkit 4.0 beta 4 is built for macOS 27.0 or newer (otool -l, minos 27.0)')])
    dazu('klassisch', 'Classic (everything runs through Rosetta)',
         apple_silicon or ('Needs macOS 15.' if mac < (15,) else '') or
         ('' if g['rosetta'] else 'Rosetta is not installed.') or
         ('Rosetta is only promised up to macOS 27.' if mac >= (28,) else ''),
         'macOS 15 to 27 with Rosetta',
         [apple('About the Rosetta translation environment',
                'https://developer.apple.com/documentation/apple-silicon/about-the-rosetta-translation-environment',
                'Rosetta is available through macOS 27 and translates AVX and AVX2'),
          code(BRIDGE, '-mmacosx-version-min=')])
    dazu('fsr4', 'FSR 4 upscaling',
         apple_silicon or ('Needs an M5 chip.' if fam < 1010 else '') or ('Needs macOS 26.' if mac < (26,) else ''),
         'Apple GPU family 10 (M5) and macOS 26',
         [code(BRIDGE, 'FSR 4.1.2 INT8 requires Apple10 (M5)'),
          table('M5 is Apple10, M3 and M4 are Apple9'),
          apple('Accelerate your machine learning workloads with the M5 and A19 GPUs',
                'https://developer.apple.com/videos/play/tech-talks/111432/', 'neural accelerators in every shader core of the M5')])
    dazu('metalfx', 'MetalFX upscaling', apple_silicon or ('Needs macOS 15.' if mac < (15,) else ''), 'any Apple chip',
         [table('MetalFX temporal upscaling from Apple7 (M1)'), code(BRIDGE, 'MTLFXTemporalScaler')],
         'Works according to the source, but every run so far used FSR 4.', geprueft=False)
    dazu('frame_generation', 'Frame generation',
         apple_silicon or ('Needs macOS 26.' if mac < (26,) else '') or
         ('MetalFX does not offer it for this graphics chip.' if g['zwischenbilder'] is False else ''),
         'macOS 26 and a graphics chip MetalFX offers it for',
         [apple('macOS SDK, MetalFX/MTLFXFrameInterpolator.h', 'https://developer.apple.com/documentation/metalfx/mtlfxframeinterpolatordescriptor',
                'MTLFXFrameInterpolatorDescriptor supportsDevice:, macOS 26.0: this check asks it'),
          code(BRIDGE, 'MTLFXFrameInterpolator')],
         'Works according to the source, but every run so far showed real frames only.', geprueft=False)
    dazu('hw_raytracing', 'Ray tracing',
         apple_silicon or ('Needs an M3 chip or newer.' if fam < 1009 else '') or
         ('Metal says this GPU has no ray tracing.' if g['raytracing_api'] is False else ''),
         'Apple GPU family 9 (M3), and the 72 ray tracing programs Setup builds on each Mac',
         [apple('Explore GPU advancements in M3 and A17 Pro', 'https://developer.apple.com/videos/play/tech-talks/111375/',
                'ray tracing in hardware is new in Apple family 9'),
          table('Ray tracing in compute pipelines from Apple6, acceleration structure build options from Apple9'),
          code(BRIDGE, 'supportsRaytracing'), code('crates/winmac-gpu/src/mac_switches.rs', 'pub fn metal_rt_only')])
    dazu('metal4', 'Metal 4 submission',
         apple_silicon or ('Needs macOS 26.' if mac < (26,) else '') or ('' if g['metal4'] else 'Metal says this Mac has no Metal 4.'),
         'macOS 26 and any Apple chip',
         [table('the Metal 4 programming model is available as of Apple7'), code(BRIDGE, 'API_AVAILABLE(macos(26.0))'),
          apple('macOS SDK, Metal/MTLDevice.h', 'https://developer.apple.com/documentation/metal/mtlgpufamily',
                'MTLGPUFamilyMetal4, macOS 26.0: this check asks for it')])
    dazu('native_msl', 'Hand-written shaders', 'Not part of this repo. They replace programs of one game and stay on the Mac they were made on.',
         'nothing, the workshop does without them', [code('tools/shader-werkstatt/README.md', '27 programs we rewrote by hand')])
    dazu('series_x', 'Series X profile', apple_silicon or ('Needs 24 GB of memory.' if ram < 24 else ''), '24 GB of memory',
         [measured('On 24 GB the Series X profile runs with a Metal budget of 12 GB (WINMAC_METAL_BUDGET_GB)'),
          code('apps/winmac/src/main.rs', 'console: Console')])
    dazu('series_s', 'Series S profile', apple_silicon or ('Needs 16 GB of memory.' if ram < 16 else ''), '16 GB of memory',
         [code('apps/winmac/src/main.rs', 'console: Console')],
         'Two older runs only, with a smaller picture than this repo allows.', geprueft=False)
    dazu('dichte_voll', 'Pedestrians and traffic at 100 %', apple_silicon, 'costs CPU time on every Mac',
         [code('crates/winmac-hle/src/population.rs', 'WINMAC_CROWD_DENSITY'),
          measured('Two runs at 100 % on 24 December 2026, classic version only')],
         'At 100 % only the classic version was run.', geprueft=g['geprueft'])
    dazu('lod_voll', 'Draw distance at 100 %', apple_silicon, 'costs GPU and CPU time on every Mac',
         [code('crates/winmac-hle/src/population.rs', 'pub fn draw_scale')], 'Every run so far used 70 %.', geprueft=False)
    dazu('werkstatt', 'Shader workshop', apple_silicon or ('Needs macOS 15.' if mac < (15,) else ''),
         'your own copy of the game, about 15 GB of free space',
         [code('tools/shader-werkstatt/werkstatt.py', 'def main'),
          apple('Creating binary archives from device-built pipeline state objects',
                'https://developer.apple.com/documentation/metal/creating-binary-archives-from-device-built-pipeline-state-objects',
                'an archive holds the binary for the GPU architecture of the device it was made on')])
    dazu('vorwaermen', 'Start with prepared pipelines', apple_silicon, 'the shader workshop, once per GPU and again after a macOS update',
         [apple('macOS SDK, Metal/MTLBinaryArchive.h', 'https://developer.apple.com/documentation/metal/mtlbinaryarchive',
                'software updates of the OS or drivers may make an archive outdated'),
          code('crates/winmac-gpu/src/pipeline/library.rs', 'early-pipelines.txt')])
    dazu('vollbild_spielmodus', 'Full screen with Game Mode', apple_silicon or ('Needs macOS 14.' if mac < (14,) else ''),
         'macOS 14, and the game in front in full screen',
         [apple('Use Game Mode on Mac', 'https://support.apple.com/en-us/105118', 'Apple silicon, macOS Sonoma 14, full screen')])
    dazu('dualsense', 'DualSense controller', apple_silicon, 'any Mac this runs on',
         [code('crates/winmac-hle/src/modules/gameinput_controller.rs', 'fn choice_from')])
    return aus


# ----------------------------------------------------------------------------------------------------------------- output
def zeigen(g, opt):
    k = g['cpu_kerne']
    cpu = ', '.join('%d %s' % (n, dict(super='super', leistung='performance', effizienz='efficiency').get(a, a)) for a, n in k.items())
    print('%s · %s%s' % (g['modell_kurz'] or 'Mac', (g['chip'] or '?').replace('Apple ', ''), ' (%s)' % cpu if cpu else ''))
    print('GPU: %s cores, family %s, %s' % (g['gpu_kerne'] or '?', g['familie_name'], g['architektur'] or 'architecture unknown'))
    print('Memory: %s GB   macOS: %s%s' % (g['ram_gib'], g['macos'], ' (%s)' % g['build'] if g['build'] else ''))
    print('Hardware ray tracing: %s   Metal 4: %s   Rosetta: %s   CrossArchitecture: %s' % tuple(
        'yes' if g[n] else 'no' for n in ('hw_raytracing', 'metal4', 'rosetta', 'cross_arch')))
    wort = dict(ja='yes', nein='no', ungeprueft='not tested')
    print()
    for o in opt:
        print('%-11s %-50s %s' % (wort[o['geht']], o['name'], o['grund'] or 'Run on an %s.' % TESTED))
    print('\nEverything was measured on one %s with 24 GB. Use --proof for the evidence behind each line.' % TESTED)


def belege(opt):
    for o in opt:
        print('%s: needs %s' % (o['name'], o['braucht']))
        for b in o['beleg']:
            if b['art'] == 'code':
                print('  source    %s: "%s"' % (b['datei'], b['stelle']))
            elif b['art'] == 'apple':
                print('  Apple     %s: %s\n            %s' % (b['titel'], b['aussage'], b['url']))
            else:
                print('  measured  %s' % b['aussage'])


def main(argv=None):
    p = argparse.ArgumentParser(description='What this Mac can do for WinMac.')
    p.add_argument('--json', action='store_true', help='one line of JSON')
    p.add_argument('--proof', action='store_true', help='the evidence behind every line')
    p.add_argument('--assume', metavar='CHIP,GB,MACOS', help='answer for another Mac, for example "Apple M2 Max,32,27.2.1"')
    a = p.parse_args(argv)
    g = angenommen(a.assume) if a.assume else lesen()
    opt = optionen(g)
    if a.json:
        print(json.dumps(dict(v=1, geraet=g, optionen=opt), ensure_ascii=False))
    elif a.proof:
        belege(opt)
    else:
        zeigen(g, opt)
    return 0


if __name__ == '__main__':
    sys.exit(main())
