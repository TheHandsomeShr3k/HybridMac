// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
/* A small title that hands out work the way titles do: each worker sleeps on an auto-reset event of its own, the last one done
   wakes the thread that waits for all. x86-64 code whatever the program that loads it is built for; no C runtime. Compiled by
   gnullvm-cc.sh with -O2 -shared -nostdlib -fno-builtin -Wl,--entry=DllMain -lkernel32; see ../title_events.rs. */
#include <windows.h>
#define EXPORT __declspec(dllexport)
enum { MOST = 16 };
static struct {
  HANDLE go[MOST], done, twin, other, thread[MOST];
  volatile LONG left, stop, wrong;
  volatile LONG64 round, sum[MOST];
  int n, work, kind;
} A;

BOOL WINAPI DllMain(HINSTANCE i, DWORD r, LPVOID x) { (void)i; (void)r; (void)x; return TRUE; }
void *memset(void *z, int w, size_t n) { volatile unsigned char *p = z; while (n--) *p++ = (unsigned char)w; return z; }

static DWORD WINAPI worker(void *p) {
  int i = (int)(INT_PTR)p;
  LONG64 seen = 0;
  for (;;) {
    if (WaitForSingleObject(A.go[i], 10000) != WAIT_OBJECT_0) { InterlockedIncrement(&A.wrong); return 1; }
    if (A.stop) return 0;
    if (A.round != ++seen) { InterlockedIncrement(&A.wrong); seen = A.round; } /* one wake too many, or one lost */
    for (volatile int k = 0; k < A.work; k++) {}
    A.sum[i] += seen;
    if (!InterlockedDecrement(&A.left)) SetEvent(A.twin && seen % 1000 == 999 ? A.twin : A.done);
  }
}

/* kind 0: as titles do. 1: every thousandth time the end is waited for together with another event. 2: every thousandth time
   the end is told through a second handle of the same event. Answers with what went wrong. */
EXPORT int hand_out(int workers, int rounds, int work, int kind) {
  memset(&A, 0, sizeof A);
  A.n = workers; A.work = work; A.kind = kind;
  A.done = CreateEventA(0, FALSE, FALSE, 0);
  A.other = CreateEventA(0, FALSE, FALSE, 0);
  for (int i = 0; i < workers; i++) {
    A.go[i] = CreateEventA(0, FALSE, FALSE, 0);
    A.thread[i] = CreateThread(0, 0, worker, (void *)(INT_PTR)i, 0, 0);
  }
  for (int r = 1; r <= rounds; r++) {
    if (kind == 2 && r == rounds / 2) DuplicateHandle(GetCurrentProcess(), A.done, GetCurrentProcess(), &A.twin, 0, FALSE, DUPLICATE_SAME_ACCESS);
    A.round = r;
    A.left = workers;
    MemoryBarrier();
    for (int i = 0; i < workers; i++) SetEvent(A.go[i]);
    HANDLE two[2] = {A.other, A.done};
    DWORD got = kind == 1 && r % 1000 == 0 ? WaitForMultipleObjects(2, two, FALSE, 10000) - 1 : WaitForSingleObject(A.done, 10000);
    if (got != WAIT_OBJECT_0) { A.wrong++; break; }
    if (A.left) A.wrong++;
  }
  A.stop = 1;
  for (int i = 0; i < workers; i++) SetEvent(A.go[i]);
  if (WaitForMultipleObjects(workers, A.thread, TRUE, 10000) != WAIT_OBJECT_0) A.wrong++;
  for (int i = 0; i < workers; i++) {
    if (A.sum[i] != (LONG64)rounds * (rounds + 1) / 2) A.wrong++;
    CloseHandle(A.thread[i]);
    CloseHandle(A.go[i]);
  }
  CloseHandle(A.done);
  CloseHandle(A.other);
  if (A.twin) CloseHandle(A.twin);
  return A.wrong;
}
