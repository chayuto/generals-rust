// Local-only oracle for the visual map chunks (docs/CLIENT_ARCHITECTURE_PLAN.md slice A1):
// loads every retail map with the reference `WorldHeightMap` (the non-logical path that reads
// HeightMapData, BlendTileData and GlobalLighting) and writes one count and FNV-1a 64 digest
// per field over the sorted "field|map=value" lines. The retail data itself is never written.
//   argv[1]: digest JSON. argv[2]: a directory of the maps extracted as 0.map, 1.map, ...
//   with index.txt holding one map key per line (the keys only enter the digests).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_map_blend.cpp -o <bin>
// The line format is mirrored by crates/zh_assets/tests/golden_map_blend.rs.
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <map>
#include <string>
#include <vector>

#define private public
#define protected public
#include "oracle_wp51_world.h"
#include "W3DDevice/GameClient/WorldHeightMap.h"
#include "Common/MapReaderWriterInfo.h"
#include "Common/TerrainTypes.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/StdDevice/Common/StdLocalFileSystem.h"

static std::vector<std::string> g_lines;
static std::string I(long long v) { return std::to_string(v); }
static std::string R(Real v) {
    UnsignedInt u;
    memcpy(&u, &v, 4);
    char b[16];
    snprintf(b, sizeof(b), "%08x", u);
    return b;
}
static std::string H(const void* p, size_t n) {
    unsigned long long h = 0xcbf29ce484222325ULL;
    const unsigned char* c = (const unsigned char*)p;
    for (size_t i = 0; i < n; i++) h = (h ^ c[i]) * 0x100000001b3ULL;
    char b[24];
    snprintf(b, sizeof(b), "%016llx", h);
    return b;
}
static void put(const char* field, const std::string& key, const std::string& value) {
    g_lines.push_back(std::string(field) + "|" + key + "=" + value);
}

int main(int argc, char** argv) {
    if (argc < 3) return 2;
    oracle_wp51::World world;
    TheLocalFileSystem = new StdLocalFileSystem;
    TheFileSystem = new FileSystem;
    TheTerrainTypes = new TerrainTypeCollection;

    std::vector<std::string> keys;
    {
        std::ifstream in(std::string(argv[2]) + "/index.txt");
        std::string l;
        while (std::getline(in, l)) keys.push_back(l);
    }
    int failed = 0;
    for (size_t n = 0; n < keys.size(); n++) {
        const std::string& key = keys[n];
        CachedFileInputStream stream;
        if (!stream.open(AsciiString((std::string(argv[2]) + "/" + I(n) + ".map").c_str()))) {
            failed++;
            continue;
        }
        WorldHeightMap* m = nullptr;
        try {
            m = new WorldHeightMap(&stream, false);
        } catch (...) {
            failed++;
            continue;
        }
        const int cells = m->m_dataSize;
        put("size", key, I(m->m_width) + "," + I(m->m_height) + "," + I(m->m_borderSize) + "," + I(m->m_dataSize));
        std::string b;
        for (auto& p : m->m_boundaries) b += I(p.x) + "x" + I(p.y) + ";";
        put("boundaries", key, b);
        put("heights", key, H(m->m_data, cells));
        put("tile_ndxes", key, H(m->m_tileNdxes, cells * 2));
        put("blend_tile_ndxes", key, H(m->m_blendTileNdxes, cells * 2));
        put("extra_blend_tile_ndxes", key, H(m->m_extraBlendTileNdxes, cells * 2));
        put("cliff_info_ndxes", key, H(m->m_cliffInfoNdxes, cells * 2));
        put("cell_cliff_state", key, H(m->m_cellCliffState, m->m_flipStateWidth * m->m_height));
        put("counts", key, I(m->m_numBitmapTiles) + "," + I(m->m_numBlendedTiles) + "," + I(m->m_numCliffInfo) + "," +
                               I(m->m_numTextureClasses) + "," + I(m->m_numEdgeTiles) + "," + I(m->m_numEdgeTextureClasses));
        std::string t;
        for (int i = 0; i < m->m_numTextureClasses; i++)
            t += I(m->m_textureClasses[i].firstTile) + "," + I(m->m_textureClasses[i].numTiles) + "," +
                 I(m->m_textureClasses[i].width) + "," + m->m_textureClasses[i].name.str() + ";";
        put("texture_classes", key, t);
        t.clear();
        for (int i = 0; i < m->m_numEdgeTextureClasses; i++)
            t += I(m->m_edgeTextureClasses[i].firstTile) + "," + I(m->m_edgeTextureClasses[i].numTiles) + "," +
                 I(m->m_edgeTextureClasses[i].width) + "," + m->m_edgeTextureClasses[i].name.str() + ";";
        put("edge_texture_classes", key, t);
        t.clear();
        for (int i = 1; i < m->m_numBlendedTiles; i++) {
            const TBlendTileInfo& b2 = m->m_blendedTiles[i];
            t += I(b2.blendNdx) + "," + I(b2.horiz) + "," + I(b2.vert) + "," + I(b2.rightDiagonal) + "," +
                 I(b2.leftDiagonal) + "," + I(b2.inverted) + "," + I(b2.longDiagonal) + "," +
                 I(b2.customBlendEdgeClass) + ";";
        }
        put("blended_tiles", key, t);
        t.clear();
        for (int i = 1; i < m->m_numCliffInfo; i++) {
            const TCliffInfo& c = m->m_cliffInfo[i];
            t += I(c.tileIndex) + "," + R(c.u0) + "," + R(c.v0) + "," + R(c.u1) + "," + R(c.v1) + "," + R(c.u2) + "," +
                 R(c.v2) + "," + R(c.u3) + "," + R(c.v3) + "," + I(c.flip) + "," + I(c.mutant) + ";";
        }
        put("cliff_info", key, t);
        t.clear();
        t += I((int)TheWritableGlobalData->m_timeOfDay) + ";";
        for (int i = 0; i < 4; i++)
            for (int j = 0; j < 3; j++) {
                const GlobalData::TerrainLighting& a = TheWritableGlobalData->m_terrainLighting[i + TIME_OF_DAY_FIRST][j];
                const GlobalData::TerrainLighting& o = TheWritableGlobalData->m_terrainObjectsLighting[i + TIME_OF_DAY_FIRST][j];
                for (const GlobalData::TerrainLighting* l : {&a, &o})
                    t += R(l->ambient.red) + "," + R(l->ambient.green) + "," + R(l->ambient.blue) + "," + R(l->diffuse.red) + "," +
                         R(l->diffuse.green) + "," + R(l->diffuse.blue) + "," + R(l->lightPos.x) + "," + R(l->lightPos.y) + "," +
                         R(l->lightPos.z) + ";";
            }
        put("lighting", key, t);
        delete m;
    }
    if (failed) fprintf(stderr, "%d maps failed\n", failed);

    std::sort(g_lines.begin(), g_lines.end());
    std::map<std::string, std::pair<size_t, unsigned long long>> digest;
    for (auto& l : g_lines) {
        std::string field = l.substr(0, l.find('|'));
        auto& d = digest.emplace(field, std::make_pair((size_t)0, 0xcbf29ce484222325ULL)).first->second;
        d.first++;
        for (unsigned char c : l + "\n") d.second = (d.second ^ c) * 0x100000001b3ULL;
    }
    FILE* f = fopen(argv[1], "w");
    fprintf(f, "{\n  \"maps\": %zu,\n  \"failed\": %d,\n  \"vectors\": [\n", keys.size(), failed);
    size_t i = 0;
    for (auto& kv : digest)
        fprintf(f, "    { \"seed\": 0, \"field\": \"%s\", \"count\": %zu, \"digest\": \"%016llx\" }%s\n", kv.first.c_str(), kv.second.first,
                kv.second.second, ++i < digest.size() ? "," : "");
    fprintf(f, "  ]\n}\n");
    fclose(f);
    return failed ? 1 : 0;
}
