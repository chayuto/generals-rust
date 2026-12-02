// Local-only oracle for the client side of `FXList` nuggets: for every retail FXList, run the
// `doFXPos` of its ParticleSystem and TerrainScorch nuggets (the ones that draw from the
// client random stream or make particle systems; sound, tracer, light pulse, ray effect and
// bone nuggets need audio, drawables, a display or objects) against the real
// `ParticleSystemManager`, then step 30 logic frames and digest the systems and particles.
// The call is `doFXPos(&pos, &mtx, 0, nullptr, 25)` with a rotated, translated matrix, so
// OrientToObject, the offset rotation and UseCallersRadius all act.
// The output holds counts and FNV-1a 64 hashes only. ORACLE_DUMP: scratch file, one line
// per FXList and frame (do not commit it).
//   argv[1]: output JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_fx_nuggets.cpp -o <bin>
// Mirrored by crates/zh_client_core/tests/golden_fx_nuggets.rs.
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#define private public
#define protected public
#include "oracle_wp51_world.h"
#include "GameClient/Smudge.h"
// The nugget classes are local to their source file.
#include "../../vendor/GeneralsX/Core/GameEngine/Source/GameClient/FXList.cpp"
#include "Common/BIGFileSystem.h"
#include "Common/FileSystem.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/StdDevice/Common/StdLocalFileSystem.h"

class OracleParticleManager : public ParticleSystemManager {
public:
    Int getOnScreenParticleCount() override { return 0; }
    void doParticles(RenderInfoClass&) override {}
    void queueParticleRender() override {}
};

struct Fnv {
    unsigned long long h = 0xcbf29ce484222325ULL;
    void u32(unsigned v) {
        for (int i = 0; i < 4; ++i) h = (h ^ ((v >> (8 * i)) & 0xff)) * 0x100000001b3ULL;
    }
    void r(Real v) {
        unsigned u;
        memcpy(&u, &v, 4);
        u32(u);
    }
};

static unsigned digestFrame(Fnv& f, bool systemState) {
    ParticleSystemManager* m = TheParticleSystemManager;
    f.u32(m->getParticleCount());
    f.u32(m->getParticleSystemCount());
    for (ParticleSystem* s : m->getAllParticleSystems()) {
        f.u32((unsigned)s->getSystemID());
        f.u32(s->getParticleCount());
        if (systemState) {
            Coord3D p;
            s->getPosition(&p);
            f.r(p.x); f.r(p.y); f.r(p.z);
            f.u32(s->m_delayLeft);
            f.u32(s->m_isLocalIdentity);
            f.u32(s->m_attachedToObjectID);
            for (int r = 0; r < 3; ++r)
                for (int c = 0; c < 4; ++c) f.r(s->m_localTransform[r][c]);
            const Real* vol = reinterpret_cast<const Real*>(&s->m_emissionVolume);
            f.r(vol[0]);
        }
        for (Particle* p = s->getFirstParticle(); p; p = p->m_systemNext) {
            f.r(p->m_pos.x); f.r(p->m_pos.y); f.r(p->m_pos.z);
            f.r(p->m_vel.x); f.r(p->m_vel.y); f.r(p->m_vel.z);
            f.r(p->m_size);
            f.r(p->m_angleZ);
            f.r(p->m_alpha);
            f.r(p->m_color.red); f.r(p->m_color.green); f.r(p->m_color.blue);
        }
    }
    return m->getParticleCount();
}

static std::string fxListName(const FXList* fx) {
    for (auto& kv : TheFXListStore->m_fxmap)
        if (&kv.second == fx) return TheNameKeyGenerator->keyToName(kv.first).str();
    return "";
}

int main(int argc, char** argv) {
    if (argc < 2) return 2;
    oracle_wp51::World world;
    TheGameText = new oracle_wp51::NullGameText;
    std::string dir = getenv("ZH_DIR") ? getenv("ZH_DIR") : std::string(getenv("HOME")) + "/Games/generalszh";
    TheLocalFileSystem = new StdLocalFileSystem;
    BIGFileSystem* big = new BIGFileSystem;
    TheArchiveFileSystem = big;
    TheFileSystem = new FileSystem;
    big->loadArchiveFilesFromDirectory(dir.c_str(), "*.big", FALSE, TRUE);
    big->loadArchiveFilesFromDirectory((dir + "/ZH_Generals").c_str(), "*.big", FALSE, FALSE);

    TheParticleSystemManager = new OracleParticleManager;
    TheSmudgeManager = new SmudgeManager;
    static const char* PATHS[] = { "Data\\INI\\ParticleSystem", "Data\\INI\\Default\\FXList", "Data\\INI\\FXList" };
    for (const char* p : PATHS) {
        try {
            INI ini;
            ini.loadFileDirectory(p, INI_LOAD_OVERWRITE, nullptr, INI::LoadFlags_SearchSubDirs);
        } catch (...) {
            fprintf(stdout, "FAILED %s\n", p);
            return 1;
        }
    }
    TheWritableGlobalData->m_headless = TRUE;
    TheWritableGlobalData->m_useFX = TRUE;
    TheWritableGlobalData->m_particleScale = 1.0f;
    TheWritableGlobalData->m_maxParticleCount = 2500;
    TheWritableGlobalData->m_maxFieldParticleCount = 30;

    std::vector<std::pair<std::string, FXList*>> lists;
    for (auto& kv : TheFXListStore->m_fxmap)
        lists.push_back({TheNameKeyGenerator->keyToName(kv.first).str(), &kv.second});
    std::sort(lists.begin(), lists.end());

    FILE* dump = nullptr;
    if (const char* d = getenv("ORACLE_DUMP")) dump = fopen(d, "wb");
    FILE* out = fopen(argv[1], "wb");
    fprintf(out, "{\"fx_lists\":%zu,\"frames\":30,\"entries\":[\n", lists.size());
    std::vector<std::string> entries;
    unsigned long long grandTotal = 0;
    size_t ran = 0;
    for (size_t i = 0; i < lists.size(); ++i) {
        FXList* fx = lists[i].second;
        std::vector<FXNugget*> use;
        for (FXNugget* n : fx->m_nuggets)
            if (dynamic_cast<ParticleSystemFXNugget*>(n) || dynamic_cast<TerrainScorchFXNugget*>(n))
                use.push_back(n);
        if (use.empty()) continue;
        TheParticleSystemManager->reset();
        InitRandom(9000 + (unsigned)i);
        const UnsignedInt frame0 = 2000;
        TheGameClient->setFrame(frame0);
        Matrix3D mtx(1);
        mtx.Rotate_Z(0.6f);
        mtx.Rotate_X(0.2f);
        mtx.Set_X_Translation(300.0f + (Real)i);
        mtx.Set_Y_Translation(400.0f);
        mtx.Set_Z_Translation(20.0f);
        Coord3D pos = { 300.0f + (Real)i, 400.0f, 20.0f };
        for (FXNugget* n : use) n->doFXPos(&pos, &mtx, 0.0f, nullptr, 25.0f);
        Fnv f;
        digestFrame(f, true);
        unsigned peak = 0;
        unsigned long long total = 0;
        unsigned last = 0;
        for (int fr = 0; fr < 30; ++fr) {
            TheGameClient->setFrame(frame0 + 1 + fr);
            TheParticleSystemManager->update();
            const unsigned n = digestFrame(f, false);
            peak = std::max(peak, n);
            total += n;
            last = n;
            if (dump) fprintf(dump, "%s %d %u %016llx\n", lists[i].first.c_str(), fr, n, f.h);
        }
        grandTotal += total;
        ++ran;
        char line[256];
        snprintf(line, sizeof(line), "{\"i\":%zu,\"seed\":%u,\"nuggets\":%zu,\"peak\":%u,\"total\":%llu,\"final\":%u,\"fnv\":\"%016llx\"}",
                 i, 9000 + (unsigned)i, use.size(), peak, total, last, f.h);
        entries.push_back(line);
    }
    for (size_t k = 0; k < entries.size(); ++k) fprintf(out, "%s%s\n", entries[k].c_str(), k + 1 == entries.size() ? "" : ",");
    fprintf(out, "],\"ran\":%zu,\"grand_total\":%llu}\n", ran, grandTotal);
    fclose(out);
    if (dump) fclose(dump);
    _Exit(0);
}
