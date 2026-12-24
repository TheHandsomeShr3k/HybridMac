/* Gives the ARM64 Wine a Metal cache folder of its own (WINE/lib/wine/aarch64-unix/cxcompatdb.so).
 *
 * The ARM64 loader carries the same bundle identifier as the x86_64 Wine of WinMac and as an installed CrossOver, so
 * Metal keeps the compiled pipelines of all three in one folder, and whenever a native process meets the files of a
 * translated one (or the other way round) it throws them away. With this suffix macOS puts the whole folder elsewhere.
 * wine.c sets it for the first process. Wine's ntdll.so loads a library of this name, when there is one, at the start of
 * every process, so that programs which were started with an environment of their own have it too. */
#include <stdlib.h>

__attribute__((constructor)) static void own_metal_cache(void)
{
    setenv("DIRHELPER_USER_DIR_SUFFIX", "winmac-arm64-wine", 0);
}
