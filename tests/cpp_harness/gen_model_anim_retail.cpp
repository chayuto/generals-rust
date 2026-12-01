// Local-only oracle for the per-frame animation logic of every retail W3DModelDraw (slice R1 of
// docs/CLIENT_ARCHITECTURE_PLAN.md): for each template's model draw modules it seeds the client random
// stream, applies twenty condition flag sets through the real replaceModelConditionState (render objects
// made from the installed game's models), and after each runs three drawn frames (doDrawModule, then the
// render object's transform update; the base class's step, not the derived overrides) 33, 400 and 4000 ms apart. Every few sets it also calls
// setAnimationLoopDuration. Per step it records the current and pending state, the animation choice, and the
// render object's animation (name, frame count, mode, stored frame, frame rate multiplier, computed frame,
// direction, completeness). One count and FNV-1a 64 digest over the sorted "anim|<template>=..." lines; the
// retail data itself is never written.
//   argv[1]: digest JSON. ZH_DIR: game directory (default $HOME/Games/generalszh). ORACLE_DUMP: optional file
//   for the lines (do not commit).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_model_anim_retail.cpp -o <bin>
// Mirrored by crates/zh_client_core/tests/golden_model_anim.rs. The setup is that of gen_model_draw_retail.cpp.
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <string>
#include <vector>

#include "oracle_common.h"
#include "oracle_wp51_world.h"
#include "WWMath/wwmath.h"
#include "WWLib/hashtemplate.h"
#include "WWLib/wwstring.h"
#include "WWLib/ffactory.h"
#include "WWLib/ramfile.h"
#include "Common/BIGFileSystem.h"
#include "Common/FileSystem.h"
#include "Common/FramePacer.h"
#include "Common/ThingFactory.h"
#include "Common/ThingTemplate.h"
#include "GameClient/Drawable.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/StdDevice/Common/StdLocalFileSystem.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/W3DDevice/Common/W3DModuleFactory.h"

struct SDL_Window;

#define private public
#define protected public
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/W3DDevice/GameClient/Module/W3DModelDraw.h"
#include "../../vendor/GeneralsX/GeneralsMD/Code/GameEngineDevice/Include/W3DDevice/GameClient/W3DAssetManager.h"
#undef private
#undef protected

// The one member of `W3DDisplay` used here; its header does not stand alone.
class W3DDisplay {
public:
    static W3DAssetManager* m_assetManager;
};

class LabelText : public oracle_wp51::NullGameText {
public:
    UnicodeString fetch(const Char* label, Bool* exists = nullptr) override {
        if (exists) *exists = TRUE;
        UnicodeString u;
        u.translate(label);
        return u;
    }
    UnicodeString fetch(AsciiString label, Bool* exists = nullptr) override {
        return fetch(label.str(), exists);
    }
};

static std::vector<std::string> g_lines;
static void put(const char* field, const std::string& key, const std::string& value) {
    g_lines.push_back(std::string(field) + "|" + key + "=" + value);
}
static std::string R(Real v) {
    UnsignedInt u;
    memcpy(&u, &v, 4);
    char b[16];
    snprintf(b, sizeof(b), "%08x", u);
    return b;
}
static std::string I(long long v) { return std::to_string(v); }
static std::string M(const Matrix3D& m) {
    std::string s;
    for (int r = 0; r < 3; ++r)
        for (int c = 0; c < 4; ++c) s += R(m[r][c]) + (r == 2 && c == 3 ? "" : ",");
    return s;
}

// The models come out of the archives as the game's file factory finds them.
static int g_missing = 0;
struct ArchiveFactory : FileFactoryClass {
    FileClass* Get_File(const char* name) override {
        static const char* const kDirs[] = {"Data\\English\\Art\\W3D\\", "Art\\W3D\\"};
        for (const char* dir : kDirs) {
            File* f = TheFileSystem->openFile((std::string(dir) + name).c_str(), File::READ | File::BINARY);
            if (!f) continue;
            const int size = f->size();
            char* bytes = new char[size > 0 ? size : 1];
            f->seek(0, File::START);
            f->read(bytes, size);
            f->close();
            return new RAMFileClass(bytes, size);
        }
        ++g_missing;
        return new RAMFileClass((void*)nullptr, 0);
    }
    void Return_File(FileClass* f) override { delete f; }
};

struct InUpdateTag { using type = Bool GameLogic::*; };
template struct MemberAccess<InUpdateTag, &GameLogic::m_isInUpdate>;
inline Bool GameLogic::*access_member(InUpdateTag);


#include <set>
#include "WW3D2/animobj.h"
#include "WW3D2/hlod.h"
#include "WW3D2/htree.h"
#include "WW3D2/hanim.h"
#include "WW3D2/ww3d.h"

struct ComputeFrameTag { using type = float (Animatable3DObjClass::*)(float*) const; };
template struct MemberAccess<ComputeFrameTag, &Animatable3DObjClass::Compute_Current_Frame>;
inline float (Animatable3DObjClass::*access_member(ComputeFrameTag))(float*) const;

static unsigned long long fnv_bytes(unsigned long long h, const void* p, size_t n) {
    const unsigned char* b = (const unsigned char*)p;
    for (size_t i = 0; i < n; ++i) h = (h ^ b[i]) * 0x100000001b3ULL;
    return h;
}
static unsigned long long fnv_str(const std::string& s) { return fnv_bytes(0xcbf29ce484222325ULL, s.data(), s.size()); }
static std::string H16(unsigned long long v) {
    char b[24];
    snprintf(b, sizeof(b), "%016llx", v);
    return b;
}

// xorshift64*, seeded from the template name and module index.
struct Rng {
    unsigned long long x;
    unsigned long long next() {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        return x * 2685821657736338717ULL;
    }
};

static std::string keyName(NameKeyType k) {
    return k == NAMEKEY_INVALID ? std::string() : std::string(TheNameKeyGenerator->keyToName(k).str());
}
static std::string bitsText(const ModelConditionFlags& f) {
    std::string s;
    for (int i = 0; i < MODELCONDITION_COUNT; ++i)
        if (f.test(i)) s += (s.empty() ? "" : ".") + std::to_string(i);
    return s;
}
static std::string animNames(const ModelConditionInfo& st) {
    std::string s;
    for (const auto& a : st.m_animations) s += (s.empty() ? "" : "+") + std::string(a.getName().str());
    return s;
}

// The condition flag sets asked of one module: none, the first yes set of each of the first eight states,
// then pseudo-random ones over the flags the module's states use.
static std::vector<ModelConditionFlags> flagSets(const W3DModelDrawModuleData* d, const std::string& seedName) {
    std::vector<ModelConditionFlags> sets;
    sets.push_back(ModelConditionFlags());
    for (size_t j = 0; j < d->m_conditionStates.size() && j < 8; ++j)
        sets.push_back(d->m_conditionStates[j].m_conditionsYesVec[0]);
    std::vector<int> universe;
    for (int b = 0; b < MODELCONDITION_COUNT; ++b) {
        bool used = d->m_ignoreConditionStates.test(b);
        for (const auto& st : d->m_conditionStates)
            for (const auto& y : st.m_conditionsYesVec) used = used || y.test(b);
        if (used) universe.push_back(b);
    }
    Rng rng{fnv_str(seedName)};
    while (sets.size() < 20) {
        ModelConditionFlags f;
        for (int b : universe)
            if (rng.next() % 3 == 0) f.set(b, TRUE);
        if (rng.next() % 4 == 0) f.set((int)(rng.next() % MODELCONDITION_COUNT), TRUE);
        sets.push_back(f);
    }
    return sets;
}

static const float kPoseRoot[3][4] = {{0.8f, -0.6f, 0.0f, 10.0f}, {0.6f, 0.8f, 0.0f, -5.0f}, {0.0f, 0.0f, 1.0f, 3.0f}};

// FNV over every bone's twelve matrix words (little endian) and its visibility byte.
static unsigned long long poseDigest(const HTreeClass& t) {
    unsigned long long h = 0xcbf29ce484222325ULL;
    for (int i = 0; i < t.Num_Pivots(); ++i) {
        const Matrix3D& m = t.Get_Transform(i);
        for (int r = 0; r < 3; ++r)
            for (int c = 0; c < 4; ++c) {
                float v = m[r][c];
                unsigned int u;
                memcpy(&u, &v, 4);
                unsigned char b[4] = {(unsigned char)u, (unsigned char)(u >> 8), (unsigned char)(u >> 16), (unsigned char)(u >> 24)};
                h = fnv_bytes(h, b, 4);
            }
        unsigned char vis = t.Get_Visibility(i) ? 1 : 0;
        h = fnv_bytes(h, &vis, 1);
    }
    return h;
}

// `Module::getModuleData` is protected.
struct Peek : W3DModelDraw {
    static const ModuleData* data(W3DModelDraw* m) { return static_cast<Peek*>(m)->getModuleData(); }
};
int main(int argc, char** argv) {
    if (argc < 2) return 2;
    oracle_wp51::World world;
    TheGameText = new LabelText;

    std::string dir = getenv("ZH_DIR") ? getenv("ZH_DIR") : std::string(getenv("HOME")) + "/Games/generalszh";
    TheLocalFileSystem = new StdLocalFileSystem;
    BIGFileSystem* big = new BIGFileSystem;
    TheArchiveFileSystem = big;
    TheFileSystem = new FileSystem;
    big->loadArchiveFilesFromDirectory(dir.c_str(), "*.big", FALSE, TRUE);
    big->loadArchiveFilesFromDirectory((dir + "/ZH_Generals").c_str(), "*.big", FALSE, FALSE);

    TheModuleFactory = new W3DModuleFactory;
    TheModuleFactory->init();
    TheFramePacer = new FramePacer;

    static const char* PATHS[] = {
        "Data\\INI\\Default\\GameData", "Data\\INI\\GameData",
        "Data\\INI\\Default\\Science", "Data\\INI\\Science",
        "Data\\INI\\Default\\Roads", "Data\\INI\\Roads",
        "Data\\INI\\ParticleSystem",
        "Data\\INI\\Default\\FXList", "Data\\INI\\FXList",
        "Data\\INI\\Weapon",
        "Data\\INI\\Default\\ObjectCreationList", "Data\\INI\\ObjectCreationList",
        "Data\\INI\\Locomotor",
        "Data\\INI\\Default\\SpecialPower", "Data\\INI\\SpecialPower",
        "Data\\INI\\DamageFX", "Data\\INI\\Armor",
        "Data\\INI\\Default\\Object", "Data\\INI\\Object",
        "Data\\INI\\Default\\Upgrade", "Data\\INI\\Upgrade",
        "Data\\INI\\Default\\CommandButton", "Data\\INI\\CommandButton", "Data\\INI\\CommandSet",
        "Data\\INI\\Default\\AIData", "Data\\INI\\AIData",
        "Data\\INI\\Default\\Crate", "Data\\INI\\Crate",
    };
    for (const char* p : PATHS) {
        try {
            INI ini;
            ini.loadFileDirectory(p, INI_LOAD_OVERWRITE, nullptr, INI::LoadFlags_SearchSubDirs);
        } catch (...) {
            fprintf(stderr, "FAILED %s\n", p);
            return 1;
        }
    }

    static ArchiveFactory factory;
    _TheFileFactory = &factory;
    WWMath::Init();
    W3DDisplay::m_assetManager = new W3DAssetManager;
    W3DDisplay::m_assetManager->Set_WW3D_Load_On_Demand(true);
    // Bones are only validated inside a logic update.
    TheGameLogic->*access_member(InUpdateTag()) = TRUE;

    int templates = 0, modules = 0, failed = 0, stepped = 0;
    for (const ThingTemplate* t = TheThingFactory->firstTemplate(); t; t = t->friend_getNextTemplate()) {
        const std::string n = t->getName().str();
        Drawable* draw = nullptr;
        try {
            draw = TheThingFactory->newDrawable(t);
        } catch (...) {
            failed++;
            continue;
        }
        if (!draw) continue;
        std::vector<W3DModelDraw*> mods;
        for (DrawModule** dm = draw->getDrawModules(); *dm; ++dm)
            if (auto* m = dynamic_cast<W3DModelDraw*>(*dm)) mods.push_back(m);
        if (mods.empty()) continue;
        templates++;
        std::string all;
        for (size_t i = 0; i < mods.size(); ++i) {
            modules++;
            W3DModelDraw* m = mods[i];
            const W3DModelDrawModuleData* d = static_cast<const W3DModelDrawModuleData*>(Peek::data(m));
            const ModelConditionInfo* base = d->m_conditionStates.data();
            int step = 0;
            // The stream is seeded again before every call: the draw module draws more values (particle
            // systems on bones) after the ones this checks.
            auto reseed = [&]() { InitRandom((UnsignedInt)fnv_str(n + "#" + I(i) + "@" + I(step++))); };
            // The drawable already put the module in its first state, with the unseeded stream: start over.
            m->m_curState = nullptr;
            m->m_nextState = nullptr;
            m->m_whichAnimInCurState = -1;
            auto idx = [&](const ModelConditionInfo* s) -> long long {
                if (!s) return -1;
                if (s >= base && s < base + d->m_conditionStates.size()) return s - base;
                return -2;  // a transition state
            };
            std::string v = I(i) + "{";
            Matrix3D xform(true);
            auto record = [&]() {
                v += I(idx(m->m_curState)) + "," + I(idx(m->m_nextState)) + "," + I(m->m_whichAnimInCurState);
                RenderObjClass* ro = m->m_renderObject;
                v += std::string(",") + (ro ? (ro->Class_ID() == RenderObjClass::CLASSID_HLOD ? "h" : "s") : "n");
                if (ro && ro->Class_ID() == RenderObjClass::CLASSID_HLOD) {
                    HLodClass* hl = (HLodClass*)ro;
                    float fr, mult;
                    int nf, mode;
                    HAnimClass* a = hl->Peek_Animation_And_Info(fr, nf, mode, mult);
                    if (a) {
                        float dir = 0;
                        float cf = (hl->*access_member(ComputeFrameTag()))(&dir);
                        std::string an = a->Get_Name();
                        for (char& ch : an) ch = (char)tolower((unsigned char)ch);
                        v += ":" + an + "/" + I(nf) + "/" + I(mode) + "/" + R(fr) + "/" + R(mult) +
                             "/" + R(cf) + "/" + R(dir) + (hl->Is_Animation_Complete() ? "!" : ".");
                    } else {
                        v += ":none";
                    }
                }
                v += ";";
            };
            int k = 0;
            for (const ModelConditionFlags& f : flagSets(d, n + "#" + I(i))) {
                reseed();
                m->replaceModelConditionState(f);
                v += "S" + I(m->m_curState ? (long long)m->m_curState->m_animations.size() : -1) + "|";
                record();
                if (k % 5 == 2 && m->m_curState && !m->m_curState->m_animations.empty()) {
                    m->setAnimationLoopDuration(15 + k);
                    v += "D";
                    record();
                }
                // Three drawn frames: soon after, a bit later, and long after (one-shot animations complete).
                static const unsigned int kStep[] = {33, 400, 4000};
                for (unsigned int ms : kStep) {
                    WW3D::Update_Logic_Frame_Time((float)ms);
                    WW3D::Sync(true);  // the integral milliseconds go to SyncTime; the float stays exact
                    reseed();
                    m->W3DModelDraw::doDrawModule(&xform);  // the base step: the derived classes add their own
                    if (m->m_renderObject) m->m_renderObject->Update_Sub_Object_Transforms();
                    v += "F";
                    record();
                    stepped++;
                }
                ++k;
            }
            v += "}";
            all += v;
        }
        put("anim", n, all);
    }
    fprintf(stderr, "templates=%d modules=%d failed=%d steps=%d missing_files=%d\n", templates, modules, failed, stepped,
            g_missing);

    std::sort(g_lines.begin(), g_lines.end());
    if (const char* dump = getenv("ORACLE_DUMP")) {
        FILE* f = fopen(dump, "wb");
        for (const std::string& l : g_lines) fprintf(f, "%s\n", l.c_str());
        fclose(f);
    }
    std::map<std::string, std::pair<size_t, unsigned long long>> digest;
    for (auto& l : g_lines) {
        auto& d = digest.emplace(l.substr(0, l.find('|')), std::make_pair((size_t)0, 0xcbf29ce484222325ULL)).first->second;
        d.first++;
        for (unsigned char c : l + "\n") d.second = (d.second ^ c) * 0x100000001b3ULL;
    }
    FILE* f = fopen(argv[1], "wb");
    fprintf(f, "{\n  \"templates\": %d,\n  \"modules\": %d,\n  \"failed\": %d,\n  \"steps\": %d,\n  \"vectors\": [\n", templates,
            modules, failed, stepped);
    size_t i = 0;
    for (auto& kv : digest)
        fprintf(f, "    { \"seed\": 0, \"field\": \"%s\", \"count\": %zu, \"digest\": \"%016llx\" }%s\n", kv.first.c_str(),
                kv.second.first, kv.second.second, ++i == digest.size() ? "" : ",");
    fprintf(f, "  ]\n}\n");
    fclose(f);
    fflush(stdout);
    _Exit(0);
}
