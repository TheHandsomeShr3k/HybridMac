/* The start helpers of the Hybrid's private ARM64 Wine (made by tools/bauen.sh helfer, put in place by Setup).
 *
 *   WINE/bin/wine       cc wine.c           Wine's loader in lib/wine/aarch64-unix/wine.app
 *   WINE/bin/wine-app   cc -DGAME wine.c    the same signed loader in spiel/wine.app, beside an Info.plist that says "game":
 *                                           macOS turns Game Mode on by itself only for an app that says so. The programs
 *                                           Wine starts from there on take the plain loader (WINELOADER).
 *
 * Both name the loader and the server of their own folder, give Apple's translator its usual settings and start the loader
 * with 4 KiB pages: Wine asks for those itself only for the programs it starts, so the first one would run with 16 KiB
 * pages, where the write watch and the page protection of a Windows program do not work. The process is replaced, so its
 * number, its exit code and its signals are Wine's own. */
#include <errno.h>
#include <limits.h>
#include <mach-o/dyld.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define LOADER "lib/wine/aarch64-unix/wine.app/Contents/MacOS/wine"
#ifdef GAME
#define START "spiel/wine.app/Contents/MacOS/wine"
#else
#define START LOADER
#endif

extern char **environ;

int main(int argc, char **argv)
{
    char own[PATH_MAX], root[PATH_MAX], loader[PATH_MAX + 80], start[PATH_MAX + 80], server[PATH_MAX + 80];
    uint32_t size = sizeof own;
    posix_spawnattr_t attr;
    int r = ENOTSUP;

    (void)argc;
    if (_NSGetExecutablePath(own, &size)) return 6;
    if (!realpath(own, root)) snprintf(root, sizeof root, "%s", own);
    for (int i = 0; i < 2; i++) { char *slash = strrchr(root, '/'); if (slash) *slash = 0; } /* .../bin/wine -> ... */
    snprintf(loader, sizeof loader, "%s/%s", root, LOADER);
    snprintf(start, sizeof start, "%s/%s", root, START);
    snprintf(server, sizeof server, "%s/bin/wineserver", root);
    setenv("WINELOADER", loader, 1);
    setenv("WINESERVER", server, 1);
    setenv("XTAJIT_FP_FASTPATH", "1", 0);
    setenv("XTAJIT_IMPORT_THUNK_FIX", "1", 0);
    setenv("DIRHELPER_USER_DIR_SUFFIX", "winmac-arm64-wine", 0); /* its own Metal cache folder: suffix.c */
    unsetenv("DYLD_INSERT_LIBRARIES"); /* the hardened loader ignores it anyway */

    posix_spawnattr_init(&attr);
    posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETEXEC);
    if (__builtin_available(macOS 26.0, *)) r = posix_spawnattr_set_4k_page_size_np(&attr);
    if (r) {
        fprintf(stderr, "%s: macOS refused 4 KiB pages (needs macOS 26): %s\n", argv[0], strerror(r));
        return 4;
    }
    argv[0] = start;
    r = posix_spawn(NULL, start, NULL, &attr, argv, environ);
    fprintf(stderr, "wine: %s: %s\n", start, strerror(r));
    return 5;
}
