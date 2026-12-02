// Local-only oracle for the particle simulation (`ParticleSystem`, `Particle`,
// `ParticleSystemManager` of GameClient/System/ParticleSys.cpp) with the real manager, not
// the headless dummy. Loads every retail `ParticleSystem` template, then:
//   A. each template alone: a system at a fixed position, a seeded client random stream,
//      120 logic frames (`ParticleSystemManager::update`, which also integrates the render
//      step of the previous frame), digesting the particle and system counts and each
//      particle's position, velocity, size, angle, alpha and colour after every frame;
//   B. every template at once with a 300 particle limit (priority and limit rules, slaves,
//      the shared statics), 60 frames;
//   C. like B with the LOD rules on, and with a 40 particle limit.
// The output holds counts and FNV-1a 64 hashes only, no template names. ORACLE_DUMP names a
// scratch file with one line per template and frame (do not commit it).
//   argv[1]: output JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_particle_sim.cpp -o <bin>
// Mirrored by crates/zh_logic/tests/golden_particle_sim.rs.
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

// One frame's state into `f`; returns the particle count.
static unsigned digestFrame(Fnv& f) {
    ParticleSystemManager* m = TheParticleSystemManager;
    f.u32(m->getParticleCount());
    f.u32(m->getParticleSystemCount());
    for (ParticleSystem* s : m->getAllParticleSystems()) {
        f.u32((unsigned)s->getSystemID());
        f.u32(s->getParticleCount());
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

struct Result { unsigned peak = 0; unsigned long long total = 0; unsigned long long fnv = 0; unsigned finalCount = 0; };

static void setLod(Int minPrio, Int skipPrio, Int mask) {
    TheGameLODManager->m_minDynamicParticlePriority = (ParticlePriorityType)minPrio;
    TheGameLODManager->m_minDynamicParticleSkipPriority = (ParticlePriorityType)skipPrio;
    TheGameLODManager->m_dynamicParticleSkipMask = mask;
    TheGameLODManager->m_numParticleGenerations = 0;
}

static Result run(const std::vector<const ParticleSystemTemplate*>& ts, unsigned seed, int frames, FILE* dump, const char* label) {
    TheParticleSystemManager->reset();
    InitRandom(seed);
    const UnsignedInt frame0 = 1000;
    TheGameClient->setFrame(frame0);
    for (size_t i = 0; i < ts.size(); ++i) {
        ParticleSystem* s = TheParticleSystemManager->createParticleSystem(ts[i], TRUE);
        if (!s) continue;
        Coord3D pos = { 1000.0f + 37.0f * (Real)i, 2000.0f + 11.0f * (Real)i, 50.0f };
        s->setPosition(&pos);
    }
    Fnv f;
    Result r;
    for (int fr = 0; fr < frames; ++fr) {
        TheGameClient->setFrame(frame0 + 1 + fr);
        TheParticleSystemManager->update();
        const unsigned n = digestFrame(f);
        r.peak = std::max(r.peak, n);
        r.total += n;
        r.finalCount = n;
        if (dump) fprintf(dump, "%s %d %u %016llx\n", label, fr, n, f.h);
    }
    r.fnv = f.h;
    return r;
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
    try {
        INI ini;
        ini.loadFileDirectory("Data\\INI\\ParticleSystem", INI_LOAD_OVERWRITE, nullptr, INI::LoadFlags_SearchSubDirs);
    } catch (...) {
        fprintf(stdout, "FAILED ParticleSystem\n");
        return 1;
    }
    TheWritableGlobalData->m_headless = TRUE;
    TheWritableGlobalData->m_useFX = TRUE;
    TheWritableGlobalData->m_particleScale = 1.0f;
    TheWritableGlobalData->m_maxFieldParticleCount = 30;

    std::vector<std::pair<std::string, const ParticleSystemTemplate*>> named;
    for (auto it = TheParticleSystemManager->beginParticleSystemTemplate();
         it != TheParticleSystemManager->endParticleSystemTemplate(); ++it)
        named.push_back({it->first.str(), it->second});
    std::sort(named.begin(), named.end());

    FILE* dump = nullptr;
    if (const char* d = getenv("ORACLE_DUMP")) dump = fopen(d, "wb");

    FILE* out = fopen(argv[1], "wb");
    fprintf(out, "{\"templates\":%zu,\"settings\":{\"alone_max_particles\":2500,\"alone_frames\":120,\"all_max_particles\":300,\"all_frames\":60},\n\"alone\":[\n", named.size());
    unsigned long long grandTotal = 0;
    Fnv grand;
    for (size_t i = 0; i < named.size(); ++i) {
        TheWritableGlobalData->m_maxParticleCount = 2500;
        setLod(1, 1, 0);
        std::vector<const ParticleSystemTemplate*> one = { named[i].second };
        Result r = run(one, 5000 + (unsigned)i, 120, dump, named[i].first.c_str());
        grandTotal += r.total;
        grand.u32((unsigned)(r.fnv & 0xffffffffu));
        grand.u32((unsigned)(r.fnv >> 32));
        fprintf(out, "{\"i\":%zu,\"seed\":%u,\"peak\":%u,\"total\":%llu,\"final\":%u,\"fnv\":\"%016llx\"}%s\n",
                i, 5000 + (unsigned)i, r.peak, r.total, r.finalCount, r.fnv, i + 1 == named.size() ? "" : ",");
    }
    fprintf(out, "],\n\"alone_total\":%llu,\"alone_fnv\":\"%016llx\",\n\"all\":[\n", grandTotal, grand.h);

    std::vector<const ParticleSystemTemplate*> every;
    for (auto& kv : named) every.push_back(kv.second);
    struct Scenario { Int maxCount, minPrio, skipPrio, mask; unsigned seed; };
    const Scenario scenarios[] = {
        {300, 1, 1, 0, 777},
        {300, 5, 8, 3, 778},
        {40, 1, 1, 0, 779},
    };
    for (size_t k = 0; k < 3; ++k) {
        const Scenario& sc = scenarios[k];
        TheWritableGlobalData->m_maxParticleCount = sc.maxCount;
        setLod(sc.minPrio, sc.skipPrio, sc.mask);
        Result r = run(every, sc.seed, 60, dump, k == 0 ? "ALL0" : k == 1 ? "ALL1" : "ALL2");
        fprintf(out, "{\"max\":%d,\"min_priority\":%d,\"skip_priority\":%d,\"skip_mask\":%d,\"seed\":%u,\"peak\":%u,\"total\":%llu,\"final\":%u,\"fnv\":\"%016llx\"}%s\n",
                (int)sc.maxCount, (int)sc.minPrio, (int)sc.skipPrio, (int)sc.mask, sc.seed, r.peak, r.total, r.finalCount, r.fnv, k == 2 ? "" : ",");
    }
    fprintf(out, "]}\n");
    fclose(out);
    if (dump) fclose(dump);
    _Exit(0);
}
