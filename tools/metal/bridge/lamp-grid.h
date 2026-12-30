// lamp-grid.h: the grid that lamps are sorted into is worked out by all cores of the GPU, not by two. Included by metal-bridge.sh.
//
// To light a picture the title first notes which lamps reach which cell of a coarse grid, 40x23 cells at 720p. It draws what each lamp reaches into a pass without a target, and the pixel program writes the lamp
// into memory. An Apple GPU gives one tile to one core, and such a grid has two of them (32x32): however many cores there are, two do all of it. With what is drawn again at the four corners of a cell
// (crates/winmac-gpu/src/touched.rs) that was 0.55 ms of a frame on an M5 Pro, with next to nothing beside it.
//
// Here every drawing of such a pass goes to a layer of its own. There is no target, so a layer holds nothing and costs nothing, but each has tiles of its own, and so all cores take part. The title's programs stay
// as they are: the layer comes from the view mapping of vertex amplification with a count of 1. Metal follows it only in a pipeline that may amplify (maxVertexAmplificationCount 2). In another one everything
// stays on the first layer, as before.
//
// Where something is drawn, which cells it covers and what the program writes stay the same. Only which of two drawings writes first is no longer the same, and that was never given. The program file says which
// pipelines are meant (APART, crates/winmac-gpu/src/touched.rs): those that sort into cells, hold no locks, go in no order and do not choose a layer themselves.
//
// WINMAC_M4_GRID_LAYERS=N: so many layers, at most 64, and the drawings take them in turn. 0 or not set: as before. For comparing within one run there is "grid" and "nogrid" (ray-start.h).
#define APART (1ull << 37)                          // crates/winmac-gpu/src/metal/bridge.rs has the same
enum { LG_MOST = 64, LG_TILES = 32 };               // with more tiles than that all cores have work as it is

static int lg_set(void)
{
    static int n = -1;
    if (n < 0) { const char *e = getenv("WINMAC_M4_GRID_LAYERS"); n = e ? atoi(e) : 0; if (n < 2) n = 0; if (n > LG_MOST) n = LG_MOST; }
    return n;
}
static int lg_tried(void)                           // a trial has one of the two words
{
    static int on = -1;
    if (on < 0) { const char *e = getenv("WINMAC_M4_TRIAL"); on = e && strstr(e, "grid"); }
    return on;
}
// Whether the drawings of a pipeline may be sent to other layers. It is made only once, and a trial switches while the title runs.
static int lg_may(int apart, u64 kind) { return apart && kind == 1 && (lg_set() || lg_tried()); }
// How many layers a pass gets, 0: it stays as it is. attachments: of any kind. bits: of the way that this submission goes.
static int lg_layers(u64 width, u64 height, u64 samples, u64 layers, uint32_t attachments, unsigned bits)
{
    const int n = bits & TR_NO_GRID ? 0 : bits & TR_GRID ? (lg_set() ? lg_set() : 16) : lg_set();
    return n && !attachments && samples <= 1 && layers <= 1 && width && height && (width + 31) / 32 * ((height + 31) / 32) <= LG_TILES ? n : 0;
}
