// Local-only oracle for the terrain mesh (docs/CLIENT_ARCHITECTURE_PLAN.md R2): loads every retail
// map with the reference `WorldHeightMap`, lays the tile classes out in the base texture
// (`updateTileTexturePositions`, as `getTerrainTexture` does) and builds the vertices and indices
// the way `HeightMapRenderObjClass::updateVB` does, then writes one count and FNV-1a 64 digest per
// field over the sorted "field|map=value" lines. No retail data is written.
//
// What is real and what is transcribed:
//  - real: WorldHeightMap (getUVData, getAlphaUVData, getUVForTileIndex, updateTileTexturePositions,
//    getDisplayHeight), BaseHeightMapRenderObjClass::doTheLight (on a constructed
//    HeightMapRenderObjClass, no lights iterator), Vector3::Normalized_Cross_Product.
//  - transcribed: the per-cell loop of HeightMapRenderObjClass::updateVB, because it writes into a
//    DX8VertexBufferClass that has no device here. The loop runs over the whole map with the draw
//    window as large as the map (m_x = width, m_y = height, origin 0), which is what a viewer of the
//    whole map needs; the windowed version reads the same cells.
//  - assumed: every tile of every texture class exists (the retail TGAs load), so source tiles are
//    allocated for width*width tiles of each class; m_terrainTexHeight is the power of two the
//    reference rounds the used height up to.
//
//   argv[1]: digest JSON. argv[2]: a directory of the maps extracted as 0.map, 1.map, ... with
//   index.txt holding one map key per line (the keys only enter the digests). The extraction is
//   `ZH_DUMP_MAPS_DIR=<dir> cargo test -p zh_client_core --test golden_terrain_mesh -- --ignored dump_maps`.
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_terrain_mesh.cpp -o <bin>
// The line format is mirrored by crates/zh_client_core/tests/golden_terrain_mesh.rs.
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
#include "W3DDevice/GameClient/HeightMap.h"
#include "Common/MapReaderWriterInfo.h"
#include "Common/TerrainTypes.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/StdDevice/Common/StdLocalFileSystem.h"

static std::vector<std::string> g_lines;
static std::string I(long long v) { return std::to_string(v); }
static unsigned long long fnv(const void* p, size_t n, unsigned long long h = 0xcbf29ce484222325ULL) {
    const unsigned char* c = (const unsigned char*)p;
    for (size_t i = 0; i < n; i++) h = (h ^ c[i]) * 0x100000001b3ULL;
    return h;
}
static std::string hex(unsigned long long h) {
    char b[24];
    snprintf(b, sizeof(b), "%016llx", h);
    return b;
}
static void put(const char* field, const std::string& key, const std::string& value) {
    g_lines.push_back(std::string(field) + "|" + key + "=" + value);
}

static Int wrapIndex(Int v, Int extent) {  // getXWithOrigin / getYWithOrigin with the origin at 0
    const Int max = extent - 1;
    if (v < 0) v += max;
    if (v >= max) v -= max;
    if (v < 0) v = 0;
    if (v >= max) v = max;
    return v;
}

int main(int argc, char** argv) {
    if (argc < 3) return 2;
    oracle_wp51::World world;
    TheLocalFileSystem = new StdLocalFileSystem;
    TheFileSystem = new FileSystem;
    TheTerrainTypes = new TerrainTypeCollection;
    HeightMapRenderObjClass* lighter = new HeightMapRenderObjClass();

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
        TheWritableGlobalData->m_adjustCliffTextures = TRUE;
        TheWritableGlobalData->m_numGlobalLights = 3;
        TheWritableGlobalData->setTimeOfDay(TheWritableGlobalData->m_timeOfDay);

        // Every tile of every class exists.
        for (int c = 0; c < m->m_numTextureClasses; c++) {
            const int w = m->m_textureClasses[c].width;
            for (int k = 0; k < w * w; k++) {
                int ndx = m->m_textureClasses[c].firstTile + k;
                if (ndx >= 0 && ndx < m->m_numBitmapTiles && !m->m_sourceTiles[ndx]) m->m_sourceTiles[ndx] = new TileData;
            }
        }
        Int edgeHeight = 0;
        Int height = m->updateTileTexturePositions(&edgeHeight);
        Int pow2 = 1;
        while (pow2 < height) pow2 *= 2;
        m->m_terrainTexHeight = pow2;

        std::string a;
        for (int c = 0; c < m->m_numTextureClasses; c++)
            a += I(m->m_textureClasses[c].positionInTexture.x) + "x" + I(m->m_textureClasses[c].positionInTexture.y) + ";";
        a += "|";
        for (int c = 0; c < m->m_numEdgeTextureClasses; c++)
            a += I(m->m_edgeTextureClasses[c].positionInTexture.x) + "x" + I(m->m_edgeTextureClasses[c].positionInTexture.y) + ";";
        a += "|" + I(height) + "," + I(pow2) + "," + I(edgeHeight);
        put("atlas", key, a);

        const Int mx = m->getXExtent(), my = m->getYExtent();
        const Real S = MAP_HEIGHT_SCALE;
        Vector3 lightRay[MAX_GLOBAL_LIGHTS];
        for (Int li = 0; li < TheGlobalData->m_numGlobalLights; li++) {
            const Coord3D& p = TheGlobalData->m_terrainLightPos[li];
            lightRay[li].Set(-p.x, -p.y, -p.z);
        }
        lighter->m_map = m;  // ADJUST_FROM_INDEX_TO_REAL reads the border size through m_map
        lighter->m_useDepthFade = false;

        std::vector<float> pos, uv1, uv2;
        std::vector<unsigned> diffuse;
        for (Int j = 0; j < my - 1; j++) {
            const Int mapY = wrapIndex(j, my);
            Int vn0 = mapY - 1;
            if (vn0 < -m->getDrawOrgY()) vn0 = -m->getDrawOrgY();
            Int vp1 = wrapIndex(j + 1, my) + 1;
            if (vp1 >= my - m->getDrawOrgY()) vp1 = my - m->getDrawOrgY() - 1;
            for (Int i = 0; i < mx - 1; i++) {
                const Int mapX = wrapIndex(i, mx);
                Int un0 = mapX - 1;
                if (un0 < -m->getDrawOrgX()) un0 = -m->getDrawOrgX();
                Int up1 = wrapIndex(i + 1, mx) + 1;
                if (up1 >= mx - m->getDrawOrgX()) up1 = mx - m->getDrawOrgX() - 1;
                const Int xCoord = mapX + m->getDrawOrgX(), yCoord = mapY + m->getDrawOrgY();
                float U[4], V[4], UA[4], VA[4];
                UnsignedByte alpha[4];
                Bool flip = false;
                m->getUVData(mapX, mapY, U, V);
                m->getAlphaUVData(mapX, mapY, UA, VA, alpha, &flip);
                VertexFormatXYZDUV2 quad[4];
                Vector3 l2r, n2f, normal;
                for (int k = 0; k < 4; k++) {
                    VertexFormatXYZDUV2* vb = &quad[k];
                    if (k == 0) {
                        l2r.Set(2 * MAP_XY_FACTOR, 0, MAP_HEIGHT_SCALE * (m->getDisplayHeight(mapX + 1, mapY) - m->getDisplayHeight(un0, mapY)));
                        n2f.Set(0, 2 * MAP_XY_FACTOR, MAP_HEIGHT_SCALE * (m->getDisplayHeight(mapX, (mapY + 1)) - m->getDisplayHeight(mapX, vn0)));
                        vb->x = xCoord;
                        vb->y = yCoord;
                        vb->z = ((float)m->getDisplayHeight(mapX, mapY)) * MAP_HEIGHT_SCALE;
                    } else if (k == 1) {
                        l2r.Set(2 * MAP_XY_FACTOR, 0, MAP_HEIGHT_SCALE * (m->getDisplayHeight(up1, mapY) - m->getDisplayHeight(mapX, mapY)));
                        n2f.Set(0, 2 * MAP_XY_FACTOR, MAP_HEIGHT_SCALE * (m->getDisplayHeight(mapX + 1, (mapY + 1)) - m->getDisplayHeight(mapX + 1, vn0)));
                        vb->x = xCoord + 1;
                        vb->y = yCoord;
                        vb->z = ((float)m->getDisplayHeight(mapX + 1, mapY)) * MAP_HEIGHT_SCALE;
                    } else if (k == 2) {
                        l2r.Set(2 * MAP_XY_FACTOR, 0, MAP_HEIGHT_SCALE * (m->getDisplayHeight(up1, (mapY + 1)) - m->getDisplayHeight(mapX, (mapY + 1))));
                        n2f.Set(0, 2 * MAP_XY_FACTOR, MAP_HEIGHT_SCALE * (m->getDisplayHeight(mapX + 1, vp1) - m->getDisplayHeight(mapX + 1, mapY)));
                        vb->x = xCoord + 1;
                        vb->y = (yCoord + 1 == m->getDrawOrgY() + my - 1) ? yCoord + 1 : yCoord + 1;
                        vb->z = ((float)m->getDisplayHeight(mapX + 1, mapY + 1)) * MAP_HEIGHT_SCALE;
                    } else {
                        l2r.Set(2 * MAP_XY_FACTOR, 0, MAP_HEIGHT_SCALE * (m->getDisplayHeight(mapX + 1, (mapY + 1)) - m->getDisplayHeight(un0, (mapY + 1))));
                        n2f.Set(0, 2 * MAP_XY_FACTOR, MAP_HEIGHT_SCALE * (m->getDisplayHeight(mapX, vp1) - m->getDisplayHeight(mapX, mapY)));
                        vb->x = xCoord;
                        vb->y = yCoord + 1;
                        vb->z = ((float)m->getDisplayHeight(mapX, mapY + 1)) * MAP_HEIGHT_SCALE;
                    }
                    Vector3::Normalized_Cross_Product(l2r, n2f, &normal);
                    vb->x = (vb->x - m->getBorderSizeInline()) * MAP_XY_FACTOR;
                    vb->y = (vb->y - m->getBorderSizeInline()) * MAP_XY_FACTOR;
                    vb->u1 = U[k];
                    vb->v1 = V[k];
                    vb->u2 = UA[k];
                    vb->v2 = VA[k];
                    lighter->doTheLight(vb, lightRay, &normal, nullptr, alpha[k]);
                }
                if (flip) {
                    VertexFormatXYZDUV2 tmp = quad[0];
                    quad[0] = quad[1];
                    quad[1] = quad[2];
                    quad[2] = quad[3];
                    quad[3] = tmp;
                }
                for (int k = 0; k < 4; k++) {
                    pos.push_back(quad[k].x);
                    pos.push_back(quad[k].y);
                    pos.push_back(quad[k].z);
                    diffuse.push_back(quad[k].diffuse);
                    uv1.push_back(quad[k].u1);
                    uv1.push_back(quad[k].v1);
                    uv2.push_back(quad[k].u2);
                    uv2.push_back(quad[k].v2);
                }
            }
        }
        put("counts", key, I(mx - 1) + "," + I(my - 1) + "," + I((long long)diffuse.size()));
        put("positions", key, hex(fnv(pos.data(), pos.size() * 4)));
        put("diffuse", key, hex(fnv(diffuse.data(), diffuse.size() * 4)));
        put("uv_base", key, hex(fnv(uv1.data(), uv1.size() * 4)));
        put("uv_blend", key, hex(fnv(uv2.data(), uv2.size() * 4)));
        lighter->m_map = nullptr;
        delete m;
    }
    if (failed) fprintf(stderr, "%d maps failed\n", failed);

    // The index buffer of one vertex buffer tile, as initHeightData fills it.
    {
        std::vector<unsigned short> ib;
        for (int j = 0; j < VERTEX_BUFFER_TILE_LENGTH * VERTEX_BUFFER_TILE_LENGTH * 4; j += VERTEX_BUFFER_TILE_LENGTH * 4)
            for (int i = j; i < j + VERTEX_BUFFER_TILE_LENGTH * 4; i += 4) {
                const unsigned short c[6] = {(unsigned short)i, (unsigned short)(i + 2), (unsigned short)(i + 3),
                                             (unsigned short)i, (unsigned short)(i + 1), (unsigned short)(i + 2)};
                ib.insert(ib.end(), c, c + 6);
            }
        put("indices", "tile", I((long long)ib.size()) + "," + hex(fnv(ib.data(), ib.size() * 2)));
    }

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
    if (getenv("ZH_ORACLE_LINES")) {
        FILE* g = fopen(getenv("ZH_ORACLE_LINES"), "w");
        for (auto& l : g_lines) fprintf(g, "%s\n", l.c_str());
        fclose(g);
    }
    return failed ? 1 : 0;
}
