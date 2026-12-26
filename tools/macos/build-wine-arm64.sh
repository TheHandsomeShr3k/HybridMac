#!/bin/zsh
# Builds the Hybrid's own ARM64 Wine from Wine's published source, for a Mac without CrossOver Preview.
#
#   tools/macos/build-wine-arm64.sh SOURCE.tar.xz WORK DEST
#
#   SOURCE   wine-11.23.tar.xz from dl.winehq.org (its checksum is checked by Setup)
#   WORK     a folder for the build, without spaces in its path. It may hold a half finished build of an earlier run;
#            what fits is used again. Setup deletes it after a good build.
#   DEST     the finished parts: bin/wineserver, lib/wine/aarch64-unix, lib/wine/aarch64-windows, share/wine, lib/aarch64.
#            Setup adds the rest: Wine's signed loader (wine.app), Apple's translator and our start helpers (tools/hybrid).
#
# Needs Xcode's command line tools and Homebrew's llvm, lld, bison and flex. With Homebrew's freetype Wine can draw text;
# a copy of it (and of its libpng) goes into DEST. Without it the build goes on, and dialogs of Wine itself stay empty.
#
# Only the ARM64 and ARM64EC halves are built, and only the parts WinMac uses (KEEP): a good two minutes on an M5 Pro.
# The idea of building a Wine of one's own around a published signed loader, and half of the patches in patches-arm64/,
# come from the original WinMac (tools/macos/build-wine-arm64.sh, GPL-3.0-or-later). See NOTICE.
set -eu
[[ $# == 3 ]] || { sed -n '2,/^set -eu/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 2; }
HERE="${0:A:h}"
TAR="${1:A}"
mkdir -p "$2"
WORK="${2:A}"
DEST="${3:a}"
BREW="${HOMEBREW_PREFIX:-/opt/homebrew}"
JOBS="${WINMAC_JOBS:-$(sysctl -n hw.ncpu)}"
PATCHES=("$HERE"/patches-arm64/*.patch(N))
die() { print -ru2 -- "error: $*"; exit 1; }
say() { print -r -- "==> $*"; }

[[ -f $TAR ]] || die "$TAR is missing"
[[ $WORK != *' '* ]] || die "Wine cannot be built in a folder with a space in its path ($WORK)"
(( ${#PATCHES} )) || die "the patches in $HERE/patches-arm64 are missing"
for tool in llvm/bin/clang lld/bin/lld-link bison/bin/bison flex/bin/flex; do
  [[ -x $BREW/opt/$tool ]] || die "Homebrew's ${tool%%/*} is missing"
done

# What WinMac, its bridge and an empty Wine profile use. Everything else of Wine (browsers, scripting, Direct3D up to 11,
# media, printing, small programs, ...) is left out; its import libraries are still made, so nothing else changes.
KEEP=(
  # the system itself
  ntdll kernelbase kernel32 user32 gdi32 win32u advapi32 sechost ucrtbase msvcrt combase ole32 coml2 oleaut32 rpcrt4
  shell32 shlwapi shcore setupapi newdev cfgmgr32 imm32 version normaliz profapi powrprof userenv psapi wtsapi32
  apisetschema wow64 sxs stdole2.tlb atl atl100 propsys uxtheme comctl32 comctl32_v6 comdlg32 dwmapi oleacc usp10 msimg32 mpr coremessaging
  # the C and C++ runtimes
  msvcp140 msvcp140_1 msvcp140_2 msvcp140_atomic_wait msvcp_win vcruntime140 vcruntime140_1 concrt140
  # security and network
  bcrypt bcryptprimitives crypt32 cryptbase cryptsp ncrypt rsaenh dssenh wintrust sspicli secur32 msv1_0 schannel
  ws2_32 mswsock iphlpapi dnsapi nsi winhttp wininet urlmon iertutil jsproxy wldap32 netapi32 netutils wkscli ntdsapi inetmib1 snmpapi
  # graphics, sound, controllers
  dxgi d3d12 d3d12core d3dcompiler_47 wined3d winevulkan vulkan-1 opengl32 glu32 winemac.drv
  winecoreaudio.drv mmdevapi avrt winmm msacm32 dsound xaudio2_9 mfplat mfreadwrite rtworkq avicap32 msdmo devenum
  hid xinput1_3 xinput1_4 xinput9_1_0 dinput8 gameinput windows.gaming.input
  # drivers and services
  ntoskrnl.exe hal fltmgr.sys tdi.sys netio.sys ndis.sys nsiproxy.sys mountmgr.sys hidclass.sys hidparse.sys winebus.sys winehid.sys winexinput.sys wevtsvc
  # tools
  dbghelp cabinet actxprxy advpack wdscore compstui winspool.drv
  wineboot winedevice services svchost plugplay rpcss explorer rundll32 regsvr32 regedit reg cmd conhost start wineconsole
  winepath dllhost taskkill
)

SRC="$WORK/src"
OBJ="$WORK/obj"
stamp() { cat "$@" | shasum -a 256 | cut -c1-64; }

# ---- the source with our patches; unpacked again when either changes ----
want="$(stamp "$TAR" "${PATCHES[@]}")"
if [[ ! -f $SRC/.winmac || $(<"$SRC/.winmac") != "$want" ]]; then
  rm -rf "$SRC" "$WORK/src.new"
  mkdir -p "$WORK/src.new"
  say "unpacking ${TAR:t}"
  tar -xJf "$TAR" -C "$WORK/src.new" --strip-components 1
  for p in "${PATCHES[@]}"; do
    patch -d "$WORK/src.new" -p1 -f -s --dry-run < "$p" || die "${p:t} does not fit ${TAR:t}"
    print -r -- "applying ${p:t}"
    patch -d "$WORK/src.new" -p1 -f -s < "$p"
  done
  find "$WORK/src.new" -name '*.orig' -delete
  mv "$WORK/src.new" "$SRC"
  print -r -- "$want" > "$SRC/.winmac"
fi

# ---- configure ----
OFF=()
for m in "$SRC"/{dlls,programs}/*/Makefile.in; do
  name="${m:h:t}"
  (( ${KEEP[(Ie)$name]} )) || OFF+=("--disable-$name")
done
for name in $KEEP; do [[ -d $SRC/dlls/$name || -d $SRC/programs/$name ]] || die "this Wine has no part called $name"; done

export PATH="$BREW/opt/bison/bin:$BREW/opt/flex/bin:$BREW/opt/llvm/bin:$BREW/opt/lld/bin:/usr/bin:/bin:/usr/sbin:/sbin"
export MACOSX_DEPLOYMENT_TARGET=26.0
CLANG="$BREW/opt/llvm/bin/clang"
FREETYPE="$BREW/opt/freetype"
TEXT=(--without-freetype)
[[ ! -f $FREETYPE/lib/libfreetype.6.dylib ]] ||
  TEXT=(FREETYPE_CFLAGS="-I$FREETYPE/include/freetype2" FREETYPE_LIBS="-L$FREETYPE/lib -lfreetype")
CONF=(
  --prefix="$WORK/wine" --enable-archs=arm64ec,aarch64 --disable-tests --disable-win16
  CC="/usr/bin/clang -arch arm64" CXX="/usr/bin/clang++ -arch arm64"
  # Homebrew's clang builds the Windows halves by itself, without a mingw
  aarch64_CC="$CLANG" arm64ec_CC="$CLANG" x86_64_CC="$CLANG"
  CFLAGS=-O2 CXXFLAGS=-O2 CROSSCFLAGS=-O2 LDFLAGS="-Wl,-rpath,@loader_path/../../aarch64"
  PKG_CONFIG=false "${TEXT[@]}"
  # new in macOS 27: with its SDK configure finds it, and on macOS 26 Wine would call something that is not there
  ac_cv_func_pipe2=no
  --without-{gstreamer,cups,sane,krb5,netapi,pcap,usb,v4l2,capi,gphoto,x,wayland,pulse,alsa,oss,udev,inotify,vulkan,opencl,ffmpeg,gnutls,sdl,gettext}
  "${OFF[@]}"
)
made="$(print -rl -- "$want" "$("$CLANG" --version | head -1)" "$(/usr/bin/clang --version | head -1)" "${CONF[@]}" | shasum -a 256 | cut -c1-64)"
if [[ ! -f $OBJ/.winmac || $(<"$OBJ/.winmac") != "$made" ]]; then
  rm -rf "$OBJ"
  mkdir -p "$OBJ"
  say "configuring ARM64 Wine"
  (cd "$OBJ" && CONFIG_SITE=/dev/null "$SRC/configure" "${CONF[@]}") > "$WORK/configure.log" 2>&1 || { tail -20 "$WORK/configure.log"; die "configure failed (configure.log)"; }
  print -r -- "$made" > "$OBJ/.winmac"
fi

# ---- build ----
say "building ARM64 Wine (${#KEEP} parts, $JOBS jobs)"
make -C "$OBJ" -j"$JOBS" > "$WORK/make.log" 2>&1 || { grep -E 'error:|\*\*\*' "$WORK/make.log" | head -10; die "the build failed (make.log)"; }
rm -rf "$WORK/wine"
make -C "$OBJ" install-lib > "$WORK/install.log" 2>&1 || { tail -10 "$WORK/install.log"; die "the installation failed (install.log)"; }

# ---- the finished folder ----
W="$WORK/wine"
rm -rf "$DEST"
mkdir -p "$DEST"/{bin,lib/wine,lib/aarch64,share/wine}
mv "$W/bin/wineserver" "$DEST/bin/"
mv "$W/lib/wine/aarch64-unix" "$W/lib/wine/aarch64-windows" "$DEST/lib/wine/"
rm -rf "$DEST/lib/wine/aarch64-unix/wine.app" "$DEST/lib/wine/aarch64-unix/wine"
find "$DEST/lib/wine" -name '*.a' -delete
mv "$W/share/wine/wine.inf" "$W/share/wine/nls" "$W/share/wine/fonts" "$DEST/share/wine/"
[[ ! -d $W/share/wine/winmd ]] || mv "$W/share/wine/winmd" "$DEST/share/wine/"
if [[ $TEXT != --without-freetype ]]; then
  # a copy that finds its own neighbours, so that a later update of Homebrew cannot break the finished Wine
  # (its neighbours have neighbours too, some named only by @rpath: without one of them FreeType does not load, and Wine draws no text)
  needs() { otool -L "$1" | awk 'NR > 2 {print $1}' | grep -E "^($BREW|@rpath|@loader_path)/" || true; }
  libs=("$FREETYPE/lib/libfreetype.6.dylib")
  for ((i = 1; i <= $#libs; i++)); do
    lib=$libs[i]
    install -m 755 "$lib" "$DEST/lib/aarch64/${lib:t}"
    change=()
    for ref in $(needs "$lib"); do
      change+=(-change "$ref" "@loader_path/${ref:t}")
      [[ $ref == $BREW/* ]] || ref=${lib:h}/${ref:t}
      [[ -f $ref ]] || die "FreeType needs ${ref:t}, which is not in ${ref:h}"
      (( ${${libs:t}[(Ie)${ref:t}]} )) || libs+=("$ref")
    done
    install_name_tool -id "@rpath/${lib:t}" "${change[@]}" "$DEST/lib/aarch64/${lib:t}" 2> /dev/null
    codesign -f -s - "$DEST/lib/aarch64/${lib:t}" 2> /dev/null
  done
fi
for f in bin/wineserver lib/wine/aarch64-unix/{ntdll,win32u,winemac,winecoreaudio}.so lib/wine/aarch64-windows/{ntdll.dll,kernelbase.dll,d3d12.dll,wineboot.exe} share/wine/wine.inf share/wine/nls/locale.nls; do
  [[ -s $DEST/$f ]] || die "the build brought no $f"
done
say "ARM64 Wine is in $DEST ($(du -sh "$DEST" | cut -f1 | tr -d ' '))"
