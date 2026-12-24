/* sehtitel.c: eine kleine eigene x86-64-DLL (kein Spielinhalt), die im Lader-Test tests/title_seh.rs fuer ein Spiel steht, das seine Fehler selbst faengt (__try/__except/__finally).
   Der Aufbau der Faelle 1 bis 20 kommt aus hybrid/laufzeit/pruef/seh3.c. Der Fehler liegt dort IM geschuetzten Bereich derselben Funktion, so wie Microsofts Uebersetzer __try uebersetzt; clang kann das nicht, darum von Hand.
   Marken: t = Aufraeumteil der Funktion mit dem Fehler, m und n = die der Funktionen darueber, f = Filterfunktion, e = eigener __except in derselben Funktion, E = __except ganz aussen, w = Funktion lief danach normal weiter.
   Ausfuhren: faelle() = Zahl der Faelle; pruefe(nr, oft, text, platz) = 0 richtig, 1 falsch; ours(f) = Funktion unseres Programms, die auf eine kaputte Adresse schreibt; absturz() = ein Fehler, den niemand faengt. */
#include <windows.h>
typedef unsigned long long u64;
int _fltused; BOOL WINAPI DllMain(HINSTANCE i, DWORD r, LPVOID x) { (void)i; (void)r; (void)x; return TRUE; }
void *memset(void *, int, size_t);   /* aus VCRUNTIME140.dll: im ARM64-Wine ist das nativer Code */
/* Ausgabe je Faden: jeder Fall laeuft in einem eigenen Faden, Fall 32 startet selbst welche */
typedef struct { char *aus; int platz, voll; char spur[64]; int sn; } Hier; static DWORD merkfach = TLS_OUT_OF_INDEXES; static Hier *hier(void) { return TlsGetValue(merkfach); }
static void text(const char *t) { Hier *h = hier(); while (*t && h->voll < h->platz - 1) h->aus[h->voll++] = *t++; h->aus[h->voll] = 0; }
static void zahl(long long z) { char b[24]; int i = 23, m = z < 0; if (m) z = -z; b[i] = 0; do { b[--i] = (char)('0' + z % 10); z /= 10; } while (z); if (m) b[--i] = '-'; text(b + i); }
__attribute__((used)) void merke(int c) { Hier *h = hier(); if (h->sn < 60) h->spur[h->sn++] = (char)c; }
__attribute__((used)) void fin_t(int a, void *f) { (void)a; (void)f; merke('t'); }
__attribute__((used)) int fil_f(EXCEPTION_POINTERS *e, void *f) { (void)e; (void)f; merke('f'); return EXCEPTION_EXECUTE_HANDLER; }
/* Gemeinsamer Rahmen: 40 Byte Stapel, der Fehlerbefehl steht zwischen A und B (rcx = kaputte Adresse) */
#define KOPF(n) ".globl " #n "\n .def " #n "; .scl 2; .type 32; .endef\n .p2align 4\n .seh_proc " #n "\n " #n ":\n pushq %rbx\n .seh_pushreg %rbx\n subq $32,%rsp\n .seh_stackalloc 32\n .seh_endprologue\n movq %rcx,%rbx\n nop\n A_" #n ":\n nop\n "
#define FUSS(n) "\n nop\n nop\n B_" #n ":\n nop\n C_" #n ":\n movl $'w',%ecx\n callq merke\n nop\n addq $32,%rsp\n popq %rbx\n ret\n D_" #n ":\n movl $'e',%ecx\n callq merke\n jmp C_" #n "\n .seh_handler __C_specific_handler, @except, @unwind\n .seh_handlerdata\n "
#define ENDE_(n) ".text\n .seh_endproc\n"
#define FINALLY(n, bef) __asm__(".text\n " KOPF(n) bef FUSS(n) ".long 1\n .long A_" #n "@IMGREL, B_" #n "@IMGREL, fin_t@IMGREL, 0\n " ENDE_(n)); void n(volatile int *)
#define EXCEPT(n, bef) __asm__(".text\n " KOPF(n) bef FUSS(n) ".long 1\n .long A_" #n "@IMGREL, B_" #n "@IMGREL, 1, D_" #n "@IMGREL\n " ENDE_(n)); void n(volatile int *)
#define EXCEPTF(n, bef) __asm__(".text\n " KOPF(n) bef FUSS(n) ".long 1\n .long A_" #n "@IMGREL, B_" #n "@IMGREL, fil_f@IMGREL, D_" #n "@IMGREL\n " ENDE_(n)); void n(volatile int *)
#define BEIDE(n, bef) __asm__(".text\n " KOPF(n) bef FUSS(n) ".long 2\n .long A_" #n "@IMGREL, B_" #n "@IMGREL, fin_t@IMGREL, 0\n .long A_" #n "@IMGREL, B_" #n "@IMGREL, 1, D_" #n "@IMGREL\n " ENDE_(n)); void n(volatile int *)
#define AV "movl $1,(%rcx)"
#define UD "ud2"
#define DIV "xorl %r8d,%r8d\n xorl %edx,%edx\n movl $5,%eax\n divl %r8d"
#define INT3 "int3"
FINALLY(fin_av, AV); FINALLY(fin_ud, UD); FINALLY(fin_div, DIV); FINALLY(fin_int3, INT3); FINALLY(fin_lesen, "movl (%rcx),%eax");
EXCEPT(exc_av, AV); EXCEPT(exc_ud, UD); EXCEPT(exc_div, DIV); EXCEPT(exc_int3, INT3); EXCEPT(exc_lesen, "movl (%rcx),%eax");
EXCEPT(exc_hlt, "hlt"); EXCEPT(exc_sprung, "movq $8,%rax\n callq *%rax");   /* privilegierter Befehl; Aufruf ueber einen kaputten Zeiger: der Fehler liegt an der Zieladresse 8, der Faenger in der Funktion darueber */
EXCEPTF(exf_av, AV); BEIDE(bei_av, AV); BEIDE(bei_ud, UD);
static volatile int *leer; typedef void (*fn)(volatile int *); static fn unsere;
static __declspec(noinline) void mit_m(fn g) { __try { g(leer); } __finally { merke('m'); } }
static __declspec(noinline) void mit_mm(fn g) { __try { mit_m(g); } __finally { merke('n'); } }
static __declspec(noinline) void aussen(fn g, int tiefe) { __try { if (tiefe == 0) g(leer); else if (tiefe == 1) mit_m(g); else mit_mm(g); } __except (EXCEPTION_EXECUTE_HANDLER) { merke('E'); } }
/* Register nach dem Fangen: reg_av rettet acht Register und xmm6, ueberschreibt sie und macht dann den Fehler. Nach dem __except der Funktion darueber muessen die alten Werte wieder da sein. */
#define REGKOPF(n) ".text\n .globl " #n "\n .def " #n "; .scl 2; .type 32; .endef\n .p2align 4\n .seh_proc " #n "\n " #n ":\n pushq %rbx\n .seh_pushreg %rbx\n pushq %rsi\n .seh_pushreg %rsi\n pushq %rdi\n .seh_pushreg %rdi\n pushq %rbp\n .seh_pushreg %rbp\n pushq %r12\n .seh_pushreg %r12\n pushq %r13\n .seh_pushreg %r13\n pushq %r14\n .seh_pushreg %r14\n pushq %r15\n .seh_pushreg %r15\n subq $72,%rsp\n .seh_stackalloc 72\n movaps %xmm6,48(%rsp)\n .seh_savexmm %xmm6,48\n .seh_endprologue\n "
#define REGFUSS " movaps 48(%rsp),%xmm6\n addq $72,%rsp\n popq %r15\n popq %r14\n popq %r13\n popq %r12\n popq %rbp\n popq %rdi\n popq %rsi\n popq %rbx\n ret\n .seh_endproc\n"
#define MUELL "movq $0xbad,%rbx\n movq %rbx,%rsi\n movq %rbx,%rdi\n movq %rbx,%rbp\n movq %rbx,%r12\n movq %rbx,%r13\n movq %rbx,%r14\n movq %rbx,%r15\n movq %rbx,%xmm6\n "
__asm__(REGKOPF(reg_av) MUELL "movl $1,(%rcx)\n nop\n" REGFUSS); void reg_av(volatile int *);
__asm__(REGKOPF(reg_raise) MUELL "movl $0xE0421234,%ecx\n xorl %edx,%edx\n xorl %r8d,%r8d\n xorl %r9d,%r9d\n callq *__imp_RaiseException(%rip)\n nop\n" REGFUSS); void reg_raise(volatile int *);
__asm__(REGKOPF(reg_ruf) "movq %rcx,%rax\n movq %rdx,%rcx\n movq %r8,%r15\n movq %r8,56(%rsp)\n movabsq $0x1111111111111111,%rbx\n movabsq $0x2222222222222222,%rsi\n movabsq $0x3333333333333333,%rdi\n movabsq $0x4444444444444444,%rbp\n movabsq $0x5555555555555555,%r12\n movabsq $0x6666666666666666,%r13\n movabsq $0x7777777777777777,%r14\n movq %rbx,%xmm6\n callq *%rax\n movq %rbx,(%r15)\n movq %rsi,8(%r15)\n movq %rdi,16(%r15)\n movq %rbp,24(%r15)\n movq %r12,32(%r15)\n movq %r13,40(%r15)\n movq %r14,48(%r15)\n movq %xmm6,56(%r15)\n" REGFUSS); void reg_ruf(void (*)(fn), fn, u64 *);
static __declspec(noinline) void reg_fang(fn g) { __try { g(leer); } __except (EXCEPTION_EXECUTE_HANDLER) { merke('E'); } }
static __declspec(noinline) void reg_fang2(fn g) { __try { mit_m(g); } __except (EXCEPTION_EXECUTE_HANDLER) { merke('E'); } }
/* Der Fehler wird behoben, und der Befehl laeuft weiter: 16 Register zu 256 Bit und acht andere muessen ihn ueberleben. flick(kaputt, werte, danach) */
__asm__(".text\n .globl flick\n .def flick; .scl 2; .type 32; .endef\n .p2align 4\n .seh_proc flick\n flick:\n pushq %rbx\n .seh_pushreg %rbx\n pushq %rsi\n .seh_pushreg %rsi\n subq $168,%rsp\n .seh_stackalloc 168\n movaps %xmm6,(%rsp)\n .seh_savexmm %xmm6,0\n movaps %xmm7,16(%rsp)\n .seh_savexmm %xmm7,16\n movaps %xmm8,32(%rsp)\n .seh_savexmm %xmm8,32\n movaps %xmm9,48(%rsp)\n .seh_savexmm %xmm9,48\n movaps %xmm10,64(%rsp)\n .seh_savexmm %xmm10,64\n"
  " movaps %xmm11,80(%rsp)\n .seh_savexmm %xmm11,80\n movaps %xmm12,96(%rsp)\n .seh_savexmm %xmm12,96\n movaps %xmm13,112(%rsp)\n .seh_savexmm %xmm13,112\n movaps %xmm14,128(%rsp)\n .seh_savexmm %xmm14,128\n movaps %xmm15,144(%rsp)\n .seh_savexmm %xmm15,144\n .seh_endprologue\n"
  " vmovdqu (%rdx),%ymm0\n vmovdqu 32(%rdx),%ymm1\n vmovdqu 64(%rdx),%ymm2\n vmovdqu 96(%rdx),%ymm3\n vmovdqu 128(%rdx),%ymm4\n vmovdqu 160(%rdx),%ymm5\n vmovdqu 192(%rdx),%ymm6\n vmovdqu 224(%rdx),%ymm7\n vmovdqu 256(%rdx),%ymm8\n vmovdqu 288(%rdx),%ymm9\n vmovdqu 320(%rdx),%ymm10\n vmovdqu 352(%rdx),%ymm11\n vmovdqu 384(%rdx),%ymm12\n vmovdqu 416(%rdx),%ymm13\n vmovdqu 448(%rdx),%ymm14\n vmovdqu 480(%rdx),%ymm15\n"
  " movq 512(%rdx),%rax\n movq 520(%rdx),%rbx\n movq 528(%rdx),%rsi\n movq 536(%rdx),%r9\n movq 544(%rdx),%r10\n movq 552(%rdx),%r11\n cmpq %rax,%rax\n stc\n movl $1,(%rcx)\n"
  " vmovdqu %ymm0,(%r8)\n vmovdqu %ymm1,32(%r8)\n vmovdqu %ymm2,64(%r8)\n vmovdqu %ymm3,96(%r8)\n vmovdqu %ymm4,128(%r8)\n vmovdqu %ymm5,160(%r8)\n vmovdqu %ymm6,192(%r8)\n vmovdqu %ymm7,224(%r8)\n vmovdqu %ymm8,256(%r8)\n vmovdqu %ymm9,288(%r8)\n vmovdqu %ymm10,320(%r8)\n vmovdqu %ymm11,352(%r8)\n vmovdqu %ymm12,384(%r8)\n vmovdqu %ymm13,416(%r8)\n vmovdqu %ymm14,448(%r8)\n vmovdqu %ymm15,480(%r8)\n"
  " movq %rax,512(%r8)\n movq %rbx,520(%r8)\n movq %rsi,528(%r8)\n movq %r9,536(%r8)\n movq %r10,544(%r8)\n movq %r11,552(%r8)\n pushfq\n popq %rax\n andl $0x41,%eax\n movq %rax,560(%r8)\n vzeroupper\n"
  " movaps (%rsp),%xmm6\n movaps 16(%rsp),%xmm7\n movaps 32(%rsp),%xmm8\n movaps 48(%rsp),%xmm9\n movaps 64(%rsp),%xmm10\n movaps 80(%rsp),%xmm11\n movaps 96(%rsp),%xmm12\n movaps 112(%rsp),%xmm13\n movaps 128(%rsp),%xmm14\n movaps 144(%rsp),%xmm15\n addq $168,%rsp\n popq %rsi\n popq %rbx\n ret\n .seh_endproc\n"); void flick(volatile int *, const u64 *, u64 *);
static volatile unsigned char *raum; static volatile LONG geflickt;
static int belege(EXCEPTION_POINTERS *e) { u64 a = e->ExceptionRecord->ExceptionInformation[1]; if (e->ExceptionRecord->ExceptionCode != 0xC0000005 || a - (u64)raum >= (64u << 20)) return 0; InterlockedIncrement(&geflickt); return VirtualAlloc((void *)(a & ~65535ull), 65536, MEM_COMMIT, PAGE_READWRITE) != 0; }
static LONG CALLBACK flick_veh(EXCEPTION_POINTERS *e) { return belege(e) ? EXCEPTION_CONTINUE_EXECUTION : EXCEPTION_CONTINUE_SEARCH; }
static int flick_filter(EXCEPTION_POINTERS *e) { return belege(e) ? EXCEPTION_CONTINUE_EXECUTION : EXCEPTION_CONTINUE_SEARCH; }
static __declspec(noinline) void flick_try(volatile int *p, const u64 *w, u64 *d) { __try { flick(p, w, d); } __except (flick_filter(GetExceptionInformation())) { merke('E'); } }

static int zeige(fn g, int tiefe, const char *soll, int oft) { Hier *h = hier(); int schlecht = 0;
  for (int i = 0; i < oft; i++) { h->sn = 0; aussen(g, tiefe); h->spur[h->sn] = 0; int k = 0; while (soll[k] && h->spur[k] == soll[k]) k++; int s = soll[k] || h->spur[k]; if (s && !schlecht) { text(" statt "); text(soll); text(" kam "); text(h->spur); } schlecht += s; }
  if (schlecht) { text(", "); zahl(schlecht); text(" von "); zahl(oft); } return schlecht != 0; }
static int register_(void (*fang)(fn), fn g, int oft) { static const u64 soll[8] = {0x1111111111111111, 0x2222222222222222, 0x3333333333333333, 0x4444444444444444, 0x5555555555555555, 0x6666666666666666, 0x7777777777777777, 0x1111111111111111}; static const char *name[8] = {" rbx", " rsi", " rdi", " rbp", " r12", " r13", " r14", " xmm6"}; int z[8] = {0}, s = 0;
  for (int i = 0; i < oft; i++) { u64 nach[8]; hier()->sn = 0; reg_ruf(fang, g, nach); for (int k = 0; k < 8; k++) z[k] += nach[k] != soll[k]; } for (int k = 0; k < 8; k++) if (z[k]) { text(name[k]); text(" falsch "); zahl(z[k]); s = 1; } return s; }
static int flicken(int wie, int oft) {   /* 0 = Filter der Funktion darueber, 1 = eigener VEH des Spiels, der nach unserem gefragt wird */
  u64 w[72], d[72]; int oben = 0, unten = 0, ganz = 0, fahne = 0; PVOID veh = wie ? AddVectoredExceptionHandler(0, flick_veh) : 0; LONG vorher = geflickt;
  for (int i = 0; i < oft; i++) { volatile int *p = (volatile int *)(raum + ((u64)(i % 512) << 16) + (wie ? 32u << 20 : 0)); VirtualFree((void *)p, 65536, MEM_DECOMMIT); for (int k = 0; k < 70; k++) { w[k] = 0x9E3779B97F4A7C15ull * (u64)(k + 1 + i * 71); d[k] = 0; } d[70] = 0; hier()->sn = 0;
    if (wie) flick(p, w, d); else flick_try(p, w, d);
    for (int k = 0; k < 64; k++) if (d[k] != w[k]) { if (k % 4 >= 2) oben++; else unten++; } for (int k = 64; k < 70; k++) ganz += d[k] != w[k]; fahne += d[70] != 0x41; if (*p != 1) ganz++; }
  if (veh) RemoveVectoredExceptionHandler(veh); if (geflickt - vorher < oft) { text(" zu selten geflickt: "); zahl(geflickt - vorher); ganz++; }
  if (oben) { text(" obere Haelften der 256-Bit-Register falsch: "); zahl(oben); } if (unten) { text(" untere: "); zahl(unten); } if (ganz) { text(" andere Register: "); zahl(ganz); } if (fahne) { text(" Merkbits: "); zahl(fahne); } return oben + unten + ganz + fahne != 0; }
static __declspec(noinline) void mit_memset(volatile int *p) { memset((void *)p, 1, 4096); }
static __declspec(noinline) void mit_unserer(volatile int *p) { if (unsere) unsere(p); else *p = 1; }
static __declspec(noinline) void nackt(volatile int *p) { *p = 1; }
/* Ein Aufraeumteil und ein Filter, die waehrenddessen selbst Fehler fangen; ein Fehler im __except-Teil, den die Funktion darueber faengt; 100 Funktionen mit je einem Aufraeumteil */
static __declspec(noinline) void raeumt(volatile int *p) { __try { nackt(p); } __finally { aussen(exc_av, 0); aussen(fin_av, 0); merke('z'); } }
static __declspec(noinline) int filter_faengt(void) { aussen(exc_av, 0); return EXCEPTION_EXECUTE_HANDLER; }
static __declspec(noinline) void filtert(volatile int *p) { __try { nackt(p); } __except (filter_faengt()) { merke('F'); } }
static __declspec(noinline) void doppelt(volatile int *p) { __try { nackt(p); } __except (EXCEPTION_EXECUTE_HANDLER) { merke('d'); nackt(p); } }
static __declspec(noinline) void tief(int n, int *z) { __try { if (n) tief(n - 1, z); else nackt(leer); } __finally { ++*z; } }
static int tiefe(int oft) { int schlecht = 0; for (int i = 0; i < oft; i++) { volatile int gefangen = 0; int z = 0; __try { tief(99, &z); } __except (EXCEPTION_EXECUTE_HANDLER) { gefangen = 1; } if (!gefangen || z != 100) { if (!schlecht) { text(" Aufraeumteile: "); zahl(z); } schlecht++; } } return schlecht != 0; }
static void *haupt; static volatile int faser_rueck; static int faser_oft;
static void WINAPI faser(void *x) { (void)x; for (;;) { faser_rueck = zeige(fin_av, 1, "tmE", faser_oft); SwitchToFiber(haupt); } }
static int fasern(int oft) { faser_oft = oft; faser_rueck = 2; haupt = ConvertThreadToFiber(0); void *f = CreateFiberEx(0, 0x40000, 0, faser, 0); if (!f) { text(" keine Faser"); return 1; } SwitchToFiber(f); DeleteFiber(f); ConvertFiberToThread(); return faser_rueck; }
static int faden_oft; static DWORD WINAPI faden(void *x) { char puffer[400]; Hier h = {puffer, sizeof puffer, 0, {0}, 0}; TlsSetValue(merkfach, &h); int s = 0;
  for (int i = 0; i < faden_oft; i++) switch ((i + (int)(SIZE_T)x) % 4) { case 0: s += zeige(exc_av, 0, "ew", 1); break; case 1: s += zeige(fin_div, 1, "tmE", 1); break; case 2: s += zeige(exc_ud, 0, "ew", 1); break; default: s += zeige(reg_raise, 1, "mE", 1); } return (DWORD)s; }
static int faeden(int oft) { HANDLE h[8]; faden_oft = 4 * oft; int s = 0; for (int i = 0; i < 8; i++) h[i] = CreateThread(0, 0x40000, faden, (void *)(SIZE_T)i, 0, 0); for (int i = 0; i < 8; i++) { DWORD w = 1; WaitForSingleObject(h[i], INFINITE); GetExitCodeThread(h[i], &w); CloseHandle(h[i]); s += (int)w; } if (s) { text(" falsch: "); zahl(s); } return s != 0; }

typedef struct { const char *was; fn g; int tiefe; const char *soll; } Fall;
static const Fall fall[] = {
  {"__except in derselben Funktion, Schreiben", exc_av, 0, "ew"}, {"dasselbe, Lesen", exc_lesen, 0, "ew"}, {"dasselbe mit Filterfunktion", exf_av, 0, "few"}, {"dasselbe, ud2", exc_ud, 0, "ew"}, {"dasselbe, Teilen durch null", exc_div, 0, "ew"},
  {"dasselbe, int3", exc_int3, 0, "ew"}, {"dasselbe, __finally darueber bleibt ruhig bis zum Schluss", exc_av, 1, "ewm"}, {"__finally und __except in derselben Funktion", bei_av, 0, "tew"}, {"dasselbe, ud2", bei_ud, 0, "tew"}, {"__finally derselben Funktion, __except direkt darueber", fin_av, 0, "tE"},
  {"__finally, __finally, __except, Schreiben", fin_av, 1, "tmE"}, {"dasselbe, Lesen", fin_lesen, 1, "tmE"}, {"dasselbe, ud2", fin_ud, 1, "tmE"}, {"dasselbe, Teilen durch null", fin_div, 1, "tmE"}, {"dasselbe, int3", fin_int3, 1, "tmE"},
  {"eine Ebene mehr", fin_av, 2, "tmnE"}, {"Register nach RaiseException", 0, -1, 0}, {"dasselbe mit __finally dazwischen", 0, -2, 0}, {"Register nach einem Schreibfehler", 0, -3, 0}, {"dasselbe mit __finally dazwischen", 0, -4, 0},
  {"privilegierter Befehl (hlt)", exc_hlt, 0, "ew"}, {"Aufruf ueber einen kaputten Zeiger", exc_sprung, 0, "ew"}, {"Funktion des Wine schreibt auf eine kaputte Adresse (memset)", mit_memset, 0, "E"}, {"Funktion unseres Programms schreibt auf eine kaputte Adresse", mit_unserer, 0, "E"}, {"dasselbe mit __finally dazwischen", mit_unserer, 1, "mE"},
  {"Aufraeumteil faengt selbst Fehler", raeumt, 0, "ewtEzE"}, {"Filter faengt selbst einen Fehler", filtert, 0, "ewF"}, {"Fehler im __except-Teil", doppelt, 0, "dE"}, {"100 Funktionen mit Aufraeumteil", 0, -5, 0}, {"auf einer Faser", 0, -6, 0},
  {"300-mal dieselbe Stelle", exc_av, -7, "ew"}, {"8 Faeden zugleich", 0, -8, 0}, {"Filter behebt den Fehler, der Befehl laeuft weiter", 0, -9, 0}, {"eigener VEH des Spiels behebt den Fehler", 0, -10, 0}};
__declspec(dllexport) int WINAPI faelle(void) { return (int)(sizeof fall / sizeof *fall); }
__declspec(dllexport) void WINAPI ours(fn f) { unsere = f; }
__declspec(dllexport) void WINAPI absturz(void) { nackt(leer); }
__declspec(dllexport) int WINAPI bereit(void) { merkfach = TlsAlloc(); leer = VirtualAlloc(0, 65536, MEM_RESERVE, PAGE_NOACCESS); raum = VirtualAlloc(0, 64u << 20, MEM_RESERVE, PAGE_NOACCESS); return leer && raum && merkfach != TLS_OUT_OF_INDEXES; }
__declspec(dllexport) int WINAPI pruefe(int nr, int oft, char *aus, int platz) { Hier h = {aus, platz, 0, {0}, 0}; aus[0] = 0; TlsSetValue(merkfach, &h); if (nr < 1 || nr > faelle()) return 2; const Fall *f = &fall[nr - 1]; text(f->was); text(":"); int r;
  switch (f->tiefe) { case -1: r = register_(reg_fang, reg_raise, oft); break; case -2: r = register_(reg_fang2, reg_raise, oft); break; case -3: r = register_(reg_fang, reg_av, oft); break; case -4: r = register_(reg_fang2, reg_av, oft); break; case -5: r = tiefe(oft); break; case -6: r = fasern(oft); break;
    case -7: r = zeige(f->g, 0, f->soll, 30 * oft); break; case -8: r = faeden(oft); break; case -9: r = flicken(0, oft); break; case -10: r = flicken(1, oft); break; default: r = zeige(f->g, f->tiefe, f->soll, oft); }
  if (!r) text(" richtig"); return r; }
