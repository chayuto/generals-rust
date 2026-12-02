// Oracle for the shroud texture of `zh_client_core::shroud` (docs/CLIENT_ARCHITECTURE_PLAN.md R7):
// feeds the reference `W3DShroud` scripted grids of cell states and writes a count and an FNV-1a 64
// digest per scenario and field. No retail data is read or written.
//
// What is real and what is transcribed:
//  - real: W3DShroud::setShroudLevel, getShroudLevel and fillShroudData (the 5-6-5 pixel formula,
//    the `shroudAlpha` floor, the white of level 255), and GlobalData's constructor defaults.
//  - transcribed: W3DDisplay::setShroudLevel's status to level choice (it needs a terrain render
//    object), the copy of W3DShroud::render into the video memory texture and fillBorderShroudData's
//    fill (both need a D3D surface), and the power of two rounding of
//    TextureLoader::Validate_Texture_Size (it returns early without a device). The border pixel is
//    made by the real fillShroudData on a one cell shroud.
//  - not covered: W3DShroud::init (needs a WorldHeightMap), the shader's texture transform.
//
//   argv[1]: the digest JSON, written as docs/golden_vectors/ShroudTexture.json.
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_shroud_texture.cpp -o <bin> \
//   --extra-flag=-Ivendor/GeneralsX/GeneralsMD/Code/GameEngineDevice/Include \
//   --extra-flag=-Ivendor/GeneralsX/Core/GameEngineDevice/Include --extra-flag=-Itests/cpp_harness \
//   --extra-flag=-Ivendor/ref/GeneralsMD/Code/GameEngineDevice/src
// (vendor/ref is vendor/GeneralsX with `Source` renamed `src`, which only this include path needs.)
// The scenario table and its pseudo random statuses are mirrored by
// crates/zh_client_core/tests/golden_shroud_texture.rs.
#include "oracle_common.h"
#include "W3DDevice/GameClient/W3DShroud.cpp"

ORACLE_DEFINE_LINK_GLOBALS("gen_shroud_texture")

#include <string>
#include <vector>

struct TestShroud : W3DShroud {
    void setup(Int w, Int h) {
        m_numCellsX = w;
        m_numCellsY = h;
        delete[] m_shroudData;
        m_shroudData = new UnsignedShort[w * h];
        memset(m_shroudData, 0, w * h * sizeof(UnsignedShort));
    }
    const UnsignedShort* data() const { return m_shroudData; }
};

static unsigned long long fnv(const void* p, size_t n) {
    unsigned long long h = 0xcbf29ce484222325ULL;
    const unsigned char* c = (const unsigned char*)p;
    for (size_t i = 0; i < n; i++) h = (h ^ c[i]) * 0x100000001b3ULL;
    return h;
}

static std::vector<std::string> g_vectors;
static void put(int seed, const char* field, const void* p, size_t count, size_t bytes) {
    char b[200];
    snprintf(b, sizeof(b), "    { \"seed\": %d, \"field\": \"%s\", \"count\": %zu, \"digest\": \"%016llx\" }", seed, field, count,
             fnv(p, bytes));
    g_vectors.push_back(b);
}

static unsigned p2(unsigned n) {
    unsigned p = 1;
    while (p < n) p <<= 1;
    return p;
}

// The pixel the real code writes for a level, taken from fillShroudData on a one cell shroud.
static UnsignedShort pixelFor(Int level) {
    TestShroud s;
    s.setup(1, 1);
    s.fillShroudData((W3DShroudLevel)level);
    return s.data()[0];
}

struct Scenario {
    Int w, h;
    int shroudAlpha, fogAlpha, clearAlpha;
    unsigned color;  // 0xRRGGBB
    int border;      // border level
};
static const Scenario kScenarios[] = {
    {7, 5, 0, 127, 255, 0xffffff, 0},       {30, 14, 0, 127, 255, 0xffffff, 255}, {33, 33, 50, 127, 255, 0x8040c0, 50},
    {64, 40, 0, 90, 200, 0x00ffff, 90},     {1, 1, 0, 127, 255, 0xffffff, 0},     {256, 1, 20, 127, 255, 0xff7f01, 0},
};

int main(int, char** argv) {
    TheWritableGlobalData = new GlobalData();
    int seed = 0;
    for (const Scenario& sc : kScenarios) {
        TheWritableGlobalData->m_shroudAlpha = sc.shroudAlpha;
        TheWritableGlobalData->m_fogAlpha = sc.fogAlpha;
        TheWritableGlobalData->m_clearAlpha = sc.clearAlpha;
        TheWritableGlobalData->m_shroudColor.setFromInt(sc.color);
        TestShroud s;
        s.setup(sc.w, sc.h);
        const size_t n = (size_t)sc.w * sc.h;
        // Statuses from a small linear congruential generator, 0 shrouded, 1 fogged, 2 clear;
        // the 256 wide scenario sets every level in turn instead.
        unsigned state = 12345u + (unsigned)seed;
        for (Int y = 0; y < sc.h; y++) {
            for (Int x = 0; x < sc.w; x++) {
                state = state * 1664525u + 1013904223u;
                const unsigned status = (state >> 16) % 3;
                Int level;
                if (sc.w == 256) {
                    level = x;
                } else if (status == 0) {
                    level = TheGlobalData->m_shroudAlpha;
                } else if (status == 1) {
                    level = TheGlobalData->m_fogAlpha;
                } else {
                    level = TheGlobalData->m_clearAlpha;
                }
                s.setShroudLevel(x, y, (W3DShroudLevel)level);
            }
        }
        put(seed, "cells", s.data(), n, n * 2);
        std::vector<unsigned char> levels(n);
        for (Int y = 0; y < sc.h; y++)
            for (Int x = 0; x < sc.w; x++) levels[x + y * sc.w] = s.getShroudLevel(x, y);
        put(seed, "levels", levels.data(), n, n);
        // The texture W3DShroud::render leaves: all of it the border, the cells copied to (1,1).
        const Int tw = (Int)p2(sc.w + 2), th = (Int)p2(sc.h + 2);
        std::vector<UnsignedShort> tex((size_t)tw * th, pixelFor(sc.border));
        const Int copyW = std::min(sc.w, tw - 1), copyH = std::min(sc.h, th - 1);
        for (Int row = 0; row < copyH; row++)
            memcpy(&tex[(row + 1) * tw + 1], s.data() + row * sc.w, copyW * sizeof(UnsignedShort));
        put(seed, "texture", tex.data(), tex.size(), tex.size() * 2);
        const unsigned dims[2] = {(unsigned)tw, (unsigned)th};
        put(seed, "texture_size", dims, 2, sizeof(dims));
        // fillShroudData for a spread of levels.
        std::vector<UnsignedShort> fills;
        for (Int level : {0, 1, 50, 77, 127, 128, 200, 254, 255}) {
            s.fillShroudData((W3DShroudLevel)level);
            fills.push_back(s.data()[0]);
        }
        put(seed, "fill", fills.data(), fills.size(), fills.size() * 2);
        seed++;
    }
    FILE* f = fopen(argv[1], "w");
    fprintf(f, "{\n  \"vectors\": [\n");
    for (size_t i = 0; i < g_vectors.size(); i++) fprintf(f, "%s%s\n", g_vectors[i].c_str(), i + 1 < g_vectors.size() ? "," : "");
    fprintf(f, "  ]\n}\n");
    fclose(f);
    return 0;
}
