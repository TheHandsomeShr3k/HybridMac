/* zeichentitel.c: ein kleines eigenes Zeichenprogramm in x86-64, das unsere Schicht genauso benutzt wie ein Spiel: Geraet, Schlange, Listen aus mehreren Faeden, zwei Grafikprogramme, ein Rechenprogramm, Kopien, Schranken, Zaun.
   Kein Spielinhalt, keine fremden Kopfdateien. Die drei Programme fuer die Karte sind die von Hand geschriebenen aus unserer eigenen Messbank (crates/winmac-gpu/src/list_bench/gfx10.rs).
   Jeder Faden zeichnet in jedem Bild eine 64x64 grosse Flaeche: Textur (Muster, vorher von der CPU hochgeladen) mal Farbe aus einem Festwertpuffer, mit Tiefenpruefung. Danach verwischt das Rechenprogramm sie waagrecht ([1 2 1]/4)
   in eine zweite Textur und in einen Puffer. Alles kommt in Speicher zurueck, den die CPU liest, und wird Punkt fuer Punkt nachgerechnet.
   Als DLL (Test title_draw.rs): zeichne(programme, bilder, faeden, text, platz) = Zahl der Fehler. Als Programm (-DALS_PROGRAMM, fuer den Start mit unserem ganzen Programm): Rueckgabe = Zahl der Fehler. */
#include <windows.h>
typedef unsigned long long u64; typedef unsigned u32; typedef unsigned char u8; typedef const void *Ding;
int _fltused;
#define EXPORT __declspec(dllexport)
__declspec(dllimport) HRESULT D3D12XboxCreateDevice(void *, const UINT *, const GUID *, void **);
void *memset(void *z, int w, size_t n) { volatile u8 *p = z; while (n--) *p++ = (u8)w; return z; }
void *memcpy(void *z, const void *q, size_t n) { volatile u8 *a = z; const u8 *b = q; while (n--) *a++ = *b++; return z; }

struct Programm { const u8 *daten; u64 laenge; };
enum { G = 64, GRUPPE = 8, MEHR = 8 };   /* Kantenlaenge, Gruppe des Rechenprogramms, hoechstens so viele Faeden */
enum { RGBA8 = 28, D32 = 40, RG32F = 16, RGB32F = 6, R16U = 57, R32_TYPELESS = 39 };
enum { ALLGEMEIN = 0, FARBZIEL = 4, UNGEORDNET = 8, TIEFE = 0x10, NICHT_PIXEL = 0x40, PIXEL = 0x80, KOPIE_ZIEL = 0x400, KOPIE_QUELLE = 0x800, LESEN = 0xAC3 };

static const GUID geraet = {0x189819f1, 0x1db6, 0x4b57, {0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7}}, schlange = {0x0ec870a6, 0x5d7e, 0x4c22, {0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed}},
  geber = {0x6102dee4, 0xaf59, 0x4b09, {0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24}}, liste = {0x5b160d0f, 0xac1b, 0x4185, {0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55}},
  sammlung = {0x8efb471d, 0x616c, 0x4f49, {0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51}}, sache = {0x696442be, 0xa72e, 0x4059, {0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad}},
  zaun = {0x0a753dcf, 0xc4d8, 0x4b91, {0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76}}, ablauf = {0x765a30f3, 0xf624, 0x4c6f, {0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45}};

/* Aufruf ueber die Tabelle des Gegenstands, wie ein Spiel es tut: Platz in Bytes */
#define RUF(ding, platz, art, ...) ((art)(*(void ***)(ding))[(platz) / 8])((ding), ##__VA_ARGS__)

struct Beschreibung { u32 mass; u64 ausrichtung, breite; u32 hoehe; WORD tiefe, stufen; u32 form, proben, guete, lage, fahnen; };
struct Loeschwert { u32 form; float wert[4]; };
struct Schranke { u32 art, fahnen; Ding sache; u32 teil, vorher, nachher; };
struct Puffersicht { u64 adresse; u32 laenge, schritt; };
struct Eingabe { const char *name; u32 nr, form, platz, ab, klasse, schritt; };
struct Ort { Ding sache; u32 art, leer; union { struct { u64 ab; u32 form, breite, hoehe, tiefe, zeile; } abdruck; u32 teil; }; };

struct Text { char *z; int n, platz; int fehler; };
static void sag(struct Text *t, const char *s) { while (*s && t->n < t->platz - 1) t->z[t->n++] = *s++; t->z[t->n] = 0; }
static void zahl(struct Text *t, u64 w, int basis) { char b[24]; int i = 23; b[i] = 0; do { int d = (int)(w % basis); b[--i] = (char)(d < 10 ? '0' + d : 'a' + d - 10); w /= basis; } while (w); if (basis == 16) sag(t, "0x"); sag(t, b + i); }
static void fehl(struct Text *t, const char *was, u64 wert) { t->fehler++; if (t->fehler <= 8) { sag(t, " FEHL "); sag(t, was); sag(t, " "); zahl(t, wert, 16); sag(t, ";"); } }

static struct { void *g; void *sichten, *abtaster; u64 s_cpu, s_gpu, a_gpu; Ding bild, rechnen; void *hoch; u8 *hoch_cpu; u64 hoch_gpu; Ding textur; int runde, neu; HANDLE los[MEHR], fertig[MEHR]; volatile LONG schluss; int faeden; struct Text *t; } A;
struct Faden { int n; void *geber, *liste; u64 rtv, dsv; void *ziel, *tiefe, *gezeigt, *puffer, *zurueck; u8 *zurueck_cpu; int fehler; };
static struct Faden F[MEHR];
/* Ablage im Hochladepuffer: Ecken 0, Reihenfolge 256, Festwerte der Szene 512, Bild ab 4096 (64 Zeilen zu 256), Festwerte je Faden und Bild ab 65536 */
enum { ECKEN = 0, REIHE = 256, SZENE = 512, MUSTER = 4096, WERTE = 65536, RING = 16 };
/* Ablage im Rueckweg: Ziel ab 0 (256 je Zeile), gezeigte Textur ab 16384, Puffer ab 32768 */
enum { Z_ZIEL = 0, Z_GEZEIGT = 16384, Z_PUFFER = 32768, Z_ALLES = 32768 + G * G * 16 };

static void *anlegen(struct Text *t, u32 lager, struct Beschreibung d, u32 stand, const struct Loeschwert *l) {
  u32 lagerart[5] = {lager, 0, 0, 0, 0}; void *r = 0;
  HRESULT h = RUF(A.g, 0xd8, HRESULT(*)(void *, const u32 *, u32, const struct Beschreibung *, u32, const struct Loeschwert *, const GUID *, void **), lagerart, 0, &d, stand, l, &sache, &r);
  if (h || !r) fehl(t, "CreateCommittedResource", (u32)h); return r; }
static struct Beschreibung puffer(u64 n, u32 f) { struct Beschreibung d = {1, 0, n, 1, 1, 1, 0, 1, 0, 1, f}; return d; }
static struct Beschreibung flaeche(u32 form, u32 f) { struct Beschreibung d = {3, 0, G, G, 1, 1, form, 1, 0, 0, f}; return d; }
static u64 adresse(void *r) { return RUF(r, 0x58, u64(*)(void *)); }
static u8 *cpu(void *r) { void *p = 0; RUF(r, 0x40, HRESULT(*)(void *, u32, const void *, void **), 0, 0, &p); return p; }
static void *sicht_sammlung(struct Text *t, u32 art, u32 n, int sichtbar, u64 *c, u64 *g) { u32 d[8] = {art, n, sichtbar ? 1u : 0u}; void *r = 0; HRESULT h = RUF(A.g, 0x70, HRESULT(*)(void *, const u32 *, const GUID *, void **), d, &sammlung, &r);
  if (h || !r) { fehl(t, "CreateDescriptorHeap", (u32)h); return 0; } *c = RUF(r, 0x48, u64(*)(void *)); if (g) *g = RUF(r, 0x50, u64(*)(void *)); return r; }

struct Strom { u8 b[1024]; u64 n; };
static void dazu(struct Strom *s, u32 art, const void *d, u64 n, int zeiger) { *(u32 *)(s->b + s->n) = art; s->n += zeiger ? 8 : 4; memcpy(s->b + s->n, d, n); s->n = (s->n + n + 7) & ~7ull; }

static void texel(int x, int y, u8 *p) { p[0] = (u8)(x * 4 + (y & 3)); p[1] = (u8)(y * 4 + (x & 3)); p[2] = (u8)((x ^ y) * 4 + 1); p[3] = 255; }
/* Farbe eines Fadens in einem Bild: jede Kombination anders, damit ein vertauschter Festwert auffaellt */
static void farbe(int faden, int runde, float *f) { f[0] = 1.0f - 0.1f * (float)faden; f[1] = 0.25f + 0.05f * (float)(runde % 13); f[2] = 0.5f + 0.0625f * (float)((faden + runde) % 8); }

static void schranke(void *l, Ding r, u32 vorher, u32 nachher) { struct Schranke s = {0, 0, r, 0xffffffffu, vorher, nachher}; RUF(l, 0xd0, void (*)(void *, u32, const struct Schranke *), 1, &s); }
static void kopie_puffer_bild(void *l, Ding bild, Ding puff, u64 ab, int zurueck) {
  struct Ort a = {0}, b = {0}; a.sache = bild; a.art = 0; a.teil = 0; b.sache = puff; b.art = 1; b.abdruck.ab = ab; b.abdruck.form = RGBA8; b.abdruck.breite = G; b.abdruck.hoehe = G; b.abdruck.tiefe = 1; b.abdruck.zeile = 256;
  RUF(l, 0x80, void (*)(void *, const struct Ort *, u32, u32, u32, const struct Ort *, const u32 *), zurueck ? &b : &a, 0, 0, 0, zurueck ? &a : &b, 0); }

/* Ein Bild eines Fadens aufzeichnen, wie es der Zeichenfaden eines Spiels tut */
static void aufzeichnen(struct Faden *f, int runde) {
  void *l = f->liste; int grund = 8 + f->n * 8; u64 sc = A.s_cpu + (u64)grund * 32, sg = A.s_gpu + (u64)grund * 32;
  u64 wert_ab = WERTE + ((u64)f->n * RING + (u64)(runde % RING)) * 256; float *w = (float *)(A.hoch_cpu + wert_ab), c[3]; farbe(f->n, runde, c);
  for (int i = 0; i < 64; i++) w[i] = 0; w[0] = w[5] = w[10] = w[15] = 1.0f; w[16] = c[0]; w[17] = c[1]; w[18] = c[2]; w[19] = 1.0f;   /* Lage = Einheit; Farbe; Glanzzahl 1, Glanz 0, Eigenlicht 0 */
  if (RUF(f->geber, 0x40, HRESULT(*)(void *))) f->fehler++;
  if (RUF(l, 0x50, HRESULT(*)(void *, void *, void *), f->geber, 0)) f->fehler++;
  if (A.neu && f->n == 0) { kopie_puffer_bild(l, A.textur, A.hoch, MUSTER, 0); schranke(l, A.textur, KOPIE_ZIEL, PIXEL); }
  void *s[2] = {A.sichten, A.abtaster}; RUF(l, 0x100, void (*)(void *, u32, void *const *), 2, s);
  float schwarz[4] = {0, 0, 0, 0}; RUF(l, 0x1a0, void (*)(void *, u64, const float *, u32, const void *), f->rtv, schwarz, 0, 0); RUF(l, 0x198, void (*)(void *, u64, u32, float, u8, u32, const void *), f->dsv, 1, 1.0f, 0, 0, 0);
  RUF(l, 0x110, void (*)(void *, Ding), 0); RUF(l, 0x190, void (*)(void *, u32, const u64 *, BOOL, const u64 *), 1, &f->rtv, 0, &f->dsv);
  float fenster[6] = {0, 0, G, G, 0, 1}; LONG schere[4] = {0, 0, G, G}; RUF(l, 0xa8, void (*)(void *, u32, const float *), 1, fenster); RUF(l, 0xb0, void (*)(void *, u32, const LONG *), 1, schere);
  RUF(l, 0xa0, void (*)(void *, u32), 4); RUF(l, 0xc8, void (*)(void *, Ding), A.bild);
  struct Puffersicht ecken = {A.hoch_gpu + ECKEN, 96, 32}, reihe = {A.hoch_gpu + REIHE, 6, R16U}; RUF(l, 0x180, void (*)(void *, u32, u32, const struct Puffersicht *), 0, 1, &ecken); RUF(l, 0x178, void (*)(void *, const struct Puffersicht *), &reihe);
  u64 cbv[2] = {A.hoch_gpu + wert_ab, 256}; RUF(A.g, 0x88, void (*)(void *, const u64 *, u64), cbv, sc + (4 + (u64)(runde % 4)) * 32);   /* Sicht je Bild an einem anderen Platz */
  RUF(l, 0x120, void (*)(void *, u32, u64), 0, A.s_gpu); RUF(l, 0x120, void (*)(void *, u32, u64), 1, sg + (4 + (u64)(runde % 4)) * 32); RUF(l, 0x120, void (*)(void *, u32, u64), 2, A.s_gpu + 5 * 32); RUF(l, 0x120, void (*)(void *, u32, u64), 3, A.a_gpu);
  u32 fest[4] = {(u32)f->n, (u32)runde, 0x3f800000u, 0}; RUF(l, 0x140, void (*)(void *, u32, u32, const u32 *, u32), 4, 4, fest, 0); RUF(l, 0x150, void (*)(void *, u32, u64), 5, cbv[0]);
  RUF(l, 0x68, void (*)(void *, u32, u32, u32, int, u32), 3, 1, 0, 0, 0);
  schranke(l, f->ziel, FARBZIEL, NICHT_PIXEL); RUF(l, 0x108, void (*)(void *, Ding), 0); RUF(l, 0xc8, void (*)(void *, Ding), A.rechnen); RUF(l, 0x118, void (*)(void *, u32, u64), 0, sg);
  RUF(l, 0x70, void (*)(void *, u32, u32, u32), G / GRUPPE, G / GRUPPE, 1);
  schranke(l, f->ziel, NICHT_PIXEL, KOPIE_QUELLE); schranke(l, f->gezeigt, UNGEORDNET, KOPIE_QUELLE); schranke(l, f->puffer, UNGEORDNET, KOPIE_QUELLE);
  kopie_puffer_bild(l, f->ziel, f->zurueck, Z_ZIEL, 1); kopie_puffer_bild(l, f->gezeigt, f->zurueck, Z_GEZEIGT, 1); RUF(l, 0x78, void (*)(void *, Ding, u64, Ding, u64, u64), f->zurueck, Z_PUFFER, f->puffer, 0, G * G * 16);
  schranke(l, f->ziel, KOPIE_QUELLE, FARBZIEL); schranke(l, f->gezeigt, KOPIE_QUELLE, UNGEORDNET); schranke(l, f->puffer, KOPIE_QUELLE, UNGEORDNET);
  if (RUF(l, 0x48, HRESULT(*)(void *))) f->fehler++; }

static DWORD WINAPI zeichenfaden(void *p) { struct Faden *f = p; for (;;) { WaitForSingleObject(A.los[f->n], INFINITE); if (A.schluss) return 0; aufzeichnen(f, A.runde); SetEvent(A.fertig[f->n]); } }

/* Vergleich Punkt fuer Punkt mit der Rechnung der CPU; gibt die Zahl der falschen Werte zurueck */
static int nachrechnen(struct Faden *f, int runde, int *groesste) {
  const u8 *z = f->zurueck_cpu; int falsch = 0; float c[3]; farbe(f->n, runde, c);
  for (int y = 0; y < G; y++) for (int x = 0; x < G; x++) {
    const u8 *p = z + Z_ZIEL + y * 256 + x * 4, *l = x ? p - 4 : 0, *r = x < G - 1 ? p + 4 : 0, *q = z + Z_GEZEIGT + y * 256 + x * 4; const float *w = (const float *)(z + Z_PUFFER + (y * G + x) * 16); u8 t[4]; texel(x, y, t);
    for (int k = 0; k < 4; k++) {
      float soll = k < 3 ? (float)t[k] / 255.0f * c[k] : 1.0f; if (soll > 1.0f) soll = 1.0f; int s = (int)(soll * 255.0f + 0.5f), d = (int)p[k] - s; if (d < 0) d = -d; if (d > *groesste) *groesste = d; if (d > 1) falsch++;
      float weich = 0.25f * ((l ? (float)l[k] : 0.0f) + (r ? (float)r[k] : 0.0f)) / 255.0f + 0.5f * (float)p[k] / 255.0f, e = w[k] - weich; if (!(e < 1e-5f && e > -1e-5f)) falsch++;
      int m = (int)(weich * 255.0f + 0.5f) - (int)q[k]; if (m < -1 || m > 1) falsch++; } }
  return falsch; }

EXPORT int zeichne(const struct Programm *pr, int bilder, int faeden, char *text, int platz) {
  struct Text T = {text, 0, platz, 0}, *t = &T; text[0] = 0; if (faeden > MEHR) faeden = MEHR; if (faeden < 1) faeden = 1; A.faeden = faeden; A.schluss = 0; memset(F, 0, sizeof F);
  UINT p[32] = {0x20004}; HRESULT h = D3D12XboxCreateDevice(0, p, &geraet, &A.g); if (h || !A.g) { fehl(t, "D3D12XboxCreateDevice", (u32)h); return T.fehler; }
  u64 cpu_r, cpu_d, a_cpu; void *rtvs, *dsvs; A.sichten = sicht_sammlung(t, 0, 8 + MEHR * 8 + 8, 1, &A.s_cpu, &A.s_gpu); A.abtaster = sicht_sammlung(t, 1, 16, 1, &a_cpu, &A.a_gpu); rtvs = sicht_sammlung(t, 2, MEHR, 0, &cpu_r, 0); dsvs = sicht_sammlung(t, 3, MEHR, 0, &cpu_d, 0);
  if (T.fehler) return T.fehler;
  /* die zwei Ablaeufe */
  struct Eingabe e[3] = {{"POSITION", 0, RGB32F, 0, 0, 0, 0}, {"NORMAL", 0, RGB32F, 0, 12, 0, 0}, {"TEXCOORD", 0, RG32F, 0, 24, 0, 0}}; static struct Strom s; s.n = 0; memset(s.b, 0, sizeof s.b); u64 null = 0, v[2] = {(u64)pr[0].daten, pr[0].laenge}, x[2] = {(u64)pr[1].daten, pr[1].laenge}, ein[2] = {(u64)e, 3};
  u32 raster[11] = {3, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0}, tief[13] = {1, 1, 2, 0, 0xffff, 1, 1, 1, 8, 1, 1, 1, 8}, dreieck = 3, formen[9] = {RGBA8, 0, 0, 0, 0, 0, 0, 0, 1}, d32 = D32, proben[2] = {1, 0};
  dazu(&s, 0, &null, 8, 1); dazu(&s, 1, v, 16, 1); dazu(&s, 2, x, 16, 1); dazu(&s, 10, raster, sizeof raster, 0); dazu(&s, 11, tief, sizeof tief, 0); dazu(&s, 12, ein, 16, 1); dazu(&s, 14, &dreieck, 4, 0); dazu(&s, 15, formen, sizeof formen, 0); dazu(&s, 16, &d32, 4, 0); dazu(&s, 17, proben, 8, 0);
  u64 strom[2] = {s.n, (u64)s.b}; h = RUF(A.g, 0x2b0, HRESULT(*)(void *, const u64 *, const GUID *, Ding *), strom, &ablauf, &A.bild); if (h || !A.bild) fehl(t, "CreatePipelineState", (u32)h);
  struct { Ding wurzel; const u8 *d; u64 n; } rd = {0, pr[2].daten, pr[2].laenge}; h = RUF(A.g, 0x58, HRESULT(*)(void *, const void *, const GUID *, Ding *), &rd, &ablauf, &A.rechnen); if (h || !A.rechnen) fehl(t, "CreateComputePipelineState", (u32)h);
  /* Puffer und Texturen */
  A.hoch = anlegen(t, 2, puffer(WERTE + MEHR * RING * 256, 0), LESEN, 0); A.textur = anlegen(t, 1, flaeche(RGBA8, 0), KOPIE_ZIEL, 0); if (T.fehler) return T.fehler;
  A.hoch_cpu = cpu(A.hoch); A.hoch_gpu = adresse(A.hoch); if (!A.hoch_cpu || !A.hoch_gpu) { fehl(t, "Map", 0); return T.fehler; }
  static const float ecken[24] = {-1, 1, 0.5f, 0, 0, 1, 0, 0, /**/ 3, 1, 0.5f, 0, 0, 1, 2, 0, /**/ -1, -3, 0.5f, 0, 0, 1, 0, 2}; memcpy(A.hoch_cpu + ECKEN, ecken, sizeof ecken); WORD reihe[3] = {0, 1, 2}; memcpy(A.hoch_cpu + REIHE, reihe, 6);
  float szene[64]; for (int i = 0; i < 64; i++) szene[i] = 0; szene[0] = szene[5] = szene[10] = szene[15] = 1; szene[18] = 1; szene[22] = 2; szene[28] = szene[29] = szene[30] = 1; memcpy(A.hoch_cpu + SZENE, szene, sizeof szene);   /* Licht von vorn ohne Farbe, Auge davor, Umgebungslicht 1 */
  for (int y = 0; y < G; y++) for (int i = 0; i < G; i++) texel(i, y, A.hoch_cpu + MUSTER + y * 256 + i * 4);
  u64 cbv[2] = {A.hoch_gpu + SZENE, 256}; RUF(A.g, 0x88, void (*)(void *, const u64 *, u64), cbv, A.s_cpu);
  u32 srv[10] = {RGBA8, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0}, uav[10] = {RGBA8, 4}, roh[10] = {R32_TYPELESS, 1, 0, 0, G * G * 4, 0, 0, 0, 1, 0}, ab[13] = {0, 1, 1, 1, 0, 1, 1, 0, 0, 0, 0, 0, 0x7f7fffffu};   /* Abtaster ohne Mischen: genau ein Punkt der Textur */
  RUF(A.g, 0x90, void (*)(void *, Ding, const u32 *, u64), A.textur, srv, A.s_cpu + 5 * 32); RUF(A.g, 0xb0, void (*)(void *, const u32 *, u64), ab, a_cpu);
  for (int n = 0; n < faeden && !T.fehler; n++) { struct Faden *f = &F[n]; struct Loeschwert lf = {RGBA8, {0, 0, 0, 0}}, lt = {D32, {1, 0, 0, 0}}; f->n = n; f->rtv = cpu_r + (u64)n * 128; f->dsv = cpu_d + (u64)n * 128;
    if (RUF(A.g, 0x48, HRESULT(*)(void *, u32, const GUID *, void **), 0, &geber, &f->geber) || RUF(A.g, 0x60, HRESULT(*)(void *, u32, u32, void *, void *, const GUID *, void **), 0, 0, f->geber, 0, &liste, &f->liste)) { fehl(t, "Liste", n); break; }
    RUF(f->liste, 0x48, HRESULT(*)(void *));
    f->ziel = anlegen(t, 1, flaeche(RGBA8, 1), FARBZIEL, &lf); f->tiefe = anlegen(t, 1, flaeche(D32, 2), TIEFE, &lt); f->gezeigt = anlegen(t, 1, flaeche(RGBA8, 4), UNGEORDNET, 0); f->puffer = anlegen(t, 1, puffer(G * G * 16, 4), UNGEORDNET, 0); f->zurueck = anlegen(t, 3, puffer(Z_ALLES, 0), KOPIE_ZIEL, 0); if (T.fehler) break;
    f->zurueck_cpu = cpu(f->zurueck); RUF(A.g, 0xa0, void (*)(void *, Ding, const void *, u64), f->ziel, 0, f->rtv); RUF(A.g, 0xa8, void (*)(void *, Ding, const void *, u64), f->tiefe, 0, f->dsv);
    u64 sc = A.s_cpu + (u64)(8 + n * 8) * 32; RUF(A.g, 0x90, void (*)(void *, Ding, const u32 *, u64), f->ziel, srv, sc); RUF(A.g, 0x98, void (*)(void *, Ding, Ding, const u32 *, u64), f->gezeigt, 0, uav, sc + 32); RUF(A.g, 0x98, void (*)(void *, Ding, Ding, const u32 *, u64), f->puffer, 0, roh, sc + 64); }
  u32 qd[4] = {0, 0, 0, 0}; void *q = 0, *z = 0; if (RUF(A.g, 0x40, HRESULT(*)(void *, const u32 *, const GUID *, void **), qd, &schlange, &q) || RUF(A.g, 0x120, HRESULT(*)(void *, u64, u32, const GUID *, void **), 0, 0, &zaun, &z) || !q || !z) fehl(t, "Schlange oder Zaun", 0);
  if (T.fehler) return T.fehler;
  /* Bilder: Die Faeden zeichnen gleichzeitig auf, der Hauptfaden gibt alles in einem Auftrag ab und wartet. Zwischen zwei Auftraegen 20 ms Pause. */
  HANDLE hf[MEHR], da = CreateEventA(0, 0, 0, 0); for (int n = 0; n < faeden; n++) { A.los[n] = CreateEventA(0, 0, 0, 0); A.fertig[n] = CreateEventA(0, 0, 0, 0); hf[n] = CreateThread(0, 1 << 20, zeichenfaden, &F[n], 0, 0); }
  LARGE_INTEGER takt, a, b; QueryPerformanceFrequency(&takt); u64 auf = 0, warten = 0, laengste = 0; int richtig = 0, groesste = 0; void *l[MEHR]; for (int n = 0; n < faeden; n++) l[n] = F[n].liste;
  A.neu = 1; u64 zz = 0;
  for (int r = 0, vor = 0; r < bilder && T.fehler < 8; r++) {
    A.runde = r; zz++; for (int n = 0; n < faeden; n++) for (int i = 0; i < Z_ALLES / 8; i++) ((volatile u64 *)F[n].zurueck_cpu)[i] = 0xdeadbeefdeadbeefull;
    QueryPerformanceCounter(&a); for (int n = 0; n < faeden; n++) SetEvent(A.los[n]); if (WaitForMultipleObjects((DWORD)faeden, A.fertig, 1, 30000) == WAIT_TIMEOUT) { fehl(t, "ein Zeichenfaden kommt nicht zurueck, Bild", r); break; }
    QueryPerformanceCounter(&b); auf += (u64)(b.QuadPart - a.QuadPart);
    RUF(q, 0x50, void (*)(void *, u32, void *const *), (u32)faeden, l); RUF(q, 0x70, HRESULT(*)(void *, void *, u64), z, zz); RUF(z, 0x48, HRESULT(*)(void *, u64, HANDLE), zz, da); A.neu = 0;
    if (WaitForSingleObject(da, 60000) != WAIT_OBJECT_0) { fehl(t, "der Zaun kommt nicht, Bild", r); break; } QueryPerformanceCounter(&a); u64 d = (u64)(a.QuadPart - b.QuadPart); warten += d; if (d > laengste) laengste = d;
    if (RUF(z, 0x40, u64(*)(void *)) < zz) fehl(t, "Zaunwert zu klein, Bild", r);
    int falsch = 0; for (int n = 0; n < faeden; n++) { falsch += nachrechnen(&F[n], r, &groesste); if (F[n].fehler) { fehl(t, "Rueckgabe beim Aufzeichnen, Faden", n); F[n].fehler = 0; } }
    /* Die Ablaeufe entstehen nebenher: Solange sie fehlen, wird das Zeichnen ausgelassen (wie im Spiel). Diese Bilder zaehlen nicht, hoechstens 30 s lang. */
    if (falsch && !richtig && vor < 300) { vor++; r--; Sleep(100); continue; }
    if (falsch) { fehl(t, "falsche Werte", falsch); sag(t, " in Bild "); zahl(t, r, 10); } else richtig++;
    Sleep(20); if (r == 0) { sag(t, "erstes richtiges Bild nach "); zahl(t, vor, 10); sag(t, " leeren;"); } }
  A.schluss = 1; for (int n = 0; n < faeden; n++) { SetEvent(A.los[n]); WaitForSingleObject(hf[n], 5000); CloseHandle(hf[n]); }
  sag(t, " richtig "); zahl(t, richtig, 10); sag(t, " von "); zahl(t, bilder, 10); sag(t, " Bildern aus "); zahl(t, faeden, 10); sag(t, " Faeden, groesste Abweichung "); zahl(t, groesste, 10); sag(t, "/255, aufzeichnen us "); zahl(t, auf * 1000000 / takt.QuadPart / (bilder > 0 ? bilder : 1), 10);
  sag(t, ", abgeben bis fertig us "); zahl(t, warten * 1000000 / takt.QuadPart / (bilder > 0 ? bilder : 1), 10); sag(t, " (laengstes "); zahl(t, laengste * 1000000 / takt.QuadPart, 10); sag(t, ")");
  if (richtig != bilder) T.fehler++; (void)rtvs; (void)dsvs; return T.fehler; }

#ifdef ALS_PROGRAMM
/* Als ganzes Programm: genauso gross wie ein Spielbild (unser Programm vergleicht beim Start feste Stellen), eigener Fadenspeicher, eigener Startpunkt */
__attribute__((section(".tls"))) char _tls_start = 0; __attribute__((section(".tls$ZZZ"))) char _tls_end = 0; ULONG _tls_index = 0;
__attribute__((used, section(".rdata$T"))) const IMAGE_TLS_DIRECTORY64 _tls_used = {(ULONGLONG)&_tls_start, (ULONGLONG)&_tls_end, (ULONGLONG)&_tls_index, 0, 0};
__attribute__((used)) static u8 platzhalter[256u << 20];
__asm__(".section .rdata\n.balign 16\nvs_a: .incbin \"" VS_DATEI "\"\nvs_e: .balign 16\nps_a: .incbin \"" PS_DATEI "\"\nps_e: .balign 16\ncs_a: .incbin \"" CS_DATEI "\"\ncs_e:\n.text\n");
extern const u8 vs_a[], vs_e[], ps_a[], ps_e[], cs_a[], cs_e[];
unsigned start(void *nichts) { (void)nichts; HANDLE aus = GetStdHandle(STD_OUTPUT_HANDLE); static char text[4096]; DWORD w; struct Programm p[3] = {{vs_a, vs_e - vs_a}, {ps_a, ps_e - ps_a}, {cs_a, cs_e - cs_a}};
  static const char los[] = "ZEICHNEN los\r\n"; WriteFile(aus, los, sizeof los - 1, &w, 0); int f = 0;
  for (int n = 1; n <= 4; n *= 4) { int k = zeichne(p, 30, n, text, sizeof text - 2); int i = 0; while (text[i]) i++; WriteFile(aus, k ? "ZEICHNEN FALSCH " : "ZEICHNEN gut ", k ? 16 : 13, &w, 0); WriteFile(aus, text, (DWORD)i, &w, 0); WriteFile(aus, "\r\n", 2, &w, 0); f += k; }
  static const char ende[] = "ZEICHNEN ende\r\n"; WriteFile(aus, ende, sizeof ende - 1, &w, 0); return (unsigned)f; }
#else
BOOL WINAPI DllMain(HINSTANCE h, DWORD grund, void *r) { (void)h; (void)grund; (void)r; return 1; }
#endif
