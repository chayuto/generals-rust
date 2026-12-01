// Local-only oracle for the client-side model draw logic of every retail template (slice R1 of
// docs/CLIENT_ARCHITECTURE_PLAN.md): loads the installed game's rule data, reads each W3DModelDraw module's
// condition states, and writes one count and FNV-1a 64 digest per field over the sorted
// "field|key=value" lines. The retail data itself is never written.
//   argv[1]: ModelState digest JSON, argv[2]: ModelPose digest JSON. ZH_DIR: game directory
//   (default $HOME/Games/generalszh). ORACLE_DUMP: optional file for the lines (do not commit).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_model_draw_retail.cpp -o <bin>
// The line formats are mirrored by crates/zh_client_core/tests/golden_model_state.rs and golden_model_pose.rs.
//
// Fields, per template (key = template name, `<i>` the model draw module):
//   states: `<i>{<state>,<model>,[<yes sets>],<transition key>,<wait key>,<animations>;... default=<n>;
//           ignore=<bits>;<from>><to>:<model>:<animations>;...}` (condition states in order, transition
//           states sorted by name)
//   pick:   `<i>:` the index `findBestInfo` chooses, -1 for none, for 20 flag sets (see flagSets)
//   trans:  `<i>:` `<a>><b>=<model>;` for the pairs of the first 40 states with transition keys for which
//           `findTransitionForSig` finds a transition state
// Per animation named by any state (key = animation name):
//   pose:   frame count, rate, pivots, then a digest of `HTreeClass::Anim_Update` at several frames, with the
//           identity root and scale 1 (cfg 0) and a rotated root and scale 1.25 (cfg 1)
// Per skeletal model of the first three animations (key = model|animation):
//   clock:  `Compute_Current_Frame` after set-animation in each mode, from three start frames, with three
//           frame rate multipliers, after eight elapsed times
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

    std::set<std::string> animSet;
    std::map<std::string, std::string> animModel;
    int templates = 0, modules = 0, failed = 0;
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
        std::string states, picks, trans;
        for (size_t i = 0; i < mods.size(); ++i) {
            modules++;
            const W3DModelDrawModuleData* d = static_cast<const W3DModelDrawModuleData*>(Peek::data(mods[i]));
            const auto& cs = d->m_conditionStates;
            states += I(i) + "{";
            for (size_t j = 0; j < cs.size(); ++j) {
                const ModelConditionInfo& st = cs[j];
                states += I(j) + "," + st.m_modelName.str() + ",[";
                for (const auto& y : st.m_conditionsYesVec) states += bitsText(y) + "/";
                states += "]," + keyName(st.m_transitionKey) + "," + keyName(st.m_allowToFinishKey) + "," + animNames(st) + ";";
                for (const auto& a : st.m_animations) {
                    animSet.insert(a.getName().str());
                    if (!st.m_modelName.isEmpty()) animModel.emplace(a.getName().str(), st.m_modelName.str());
                }
            }
            states += "default=" + I(d->m_defaultState) + ";ignore=" + bitsText(d->m_ignoreConditionStates) + ";";
            std::vector<std::string> tr;
            for (const auto& kv : d->m_transitionMap) {
                tr.push_back(keyName(recoverSrcState(kv.first)) + ">" + keyName(recoverDstState(kv.first)) + ":" +
                             kv.second.m_modelName.str() + ":" + animNames(kv.second) + ";");
                // (The model of an animation for `clock` comes from condition states only: the transition map
                // is ordered by name key ids.)
                for (const auto& a : kv.second.m_animations) animSet.insert(a.getName().str());
            }
            std::sort(tr.begin(), tr.end());
            for (const auto& s : tr) states += s;
            states += "}";

            picks += I(i) + ":";
            for (const ModelConditionFlags& f : flagSets(d, n + "#" + I(i))) {
                const ModelConditionInfo* best = d->findBestInfo(f);
                picks += (best ? I(best - cs.data()) : std::string("-1")) + ",";
            }
            picks += ";";

            trans += I(i) + ":";
            for (size_t a = 0; a < cs.size() && a < 40; ++a)
                for (size_t b = 0; b < cs.size() && b < 40; ++b) {
                    if (a == b || cs[a].m_transitionKey == NAMEKEY_INVALID || cs[b].m_transitionKey == NAMEKEY_INVALID) continue;
                    const ModelConditionInfo* found =
                        mods[i]->findTransitionForSig(buildTransitionSig(cs[a].m_transitionKey, cs[b].m_transitionKey));
                    if (found) trans += I(a) + ">" + I(b) + "=" + found->m_modelName.str() + ";";
                }
            trans += ";";
        }
        put("states", n, states);
        put("pick", n, picks);
        put("trans", n, trans);
    }
    fprintf(stderr, "templates=%d modules=%d failed=%d missing_files=%d animations=%zu\n", templates, modules, failed,
            g_missing, animSet.size());

    // Every animation the draw modules name, posed at several frames.
    int posed = 0, noAnim = 0, noTree = 0;
    HAnimClass* clockAnims[3] = {nullptr, nullptr, nullptr};
    std::string clockModels[3];
    int clockCount = 0;
    for (const std::string& name : animSet) {
        HAnimClass* anim = W3DDisplay::m_assetManager->Get_HAnim(name.c_str());
        if (!anim) {
            put("pose", name, "noanim");
            noAnim++;
            continue;
        }
        HTreeClass* tree = W3DDisplay::m_assetManager->Get_HTree(anim->Get_HName());
        if (!tree) {
            put("pose", name, "notree");
            noTree++;
            anim->Release_Ref();
            continue;
        }
        const int n = anim->Get_Num_Frames();
        std::string v = "frames=" + I(n) + ",rate=" + R(anim->Get_Frame_Rate()) + ",pivots=" + I(anim->Get_Num_Pivots()) +
                        ",bones=" + I(tree->Num_Pivots()) + ";";
        std::vector<float> frames = {0.0f, 0.25f, 1.0f, 2.5f, (float)n / 2.0f, (float)n - 1.5f, (float)(n - 1), (float)n - 0.25f};
        Matrix3D root(true);
        for (int r = 0; r < 3; ++r)
            for (int c = 0; c < 4; ++c) root[r][c] = kPoseRoot[r][c];
        for (int cfg = 0; cfg < 2; ++cfg) {
            HTreeClass tr(*tree);
            if (cfg) tr.Scale(1.25f);
            for (float f : frames) {
                if (f < 0.0f || f > (float)(n - 1)) continue;
                tr.Anim_Update(cfg ? root : Matrix3D(true), anim, f);
                v += I(cfg) + "@" + R(f) + ":" + H16(poseDigest(tr)) + ";";
            }
        }
        put("pose", name, v);
        posed++;
        auto mit = animModel.find(name);
        if (clockCount < 3 && mit != animModel.end() && n > 1) {
            clockAnims[clockCount] = anim;
            clockModels[clockCount++] = mit->second;
        } else {
            anim->Release_Ref();
        }
    }
    fprintf(stderr, "posed=%d noanim=%d notree=%d\n", posed, noAnim, noTree);

    // The animation clock of three skeletal models.
    int clocked = 0;
    for (int k = 0; k < clockCount; ++k) {
        RenderObjClass* ro = W3DDisplay::m_assetManager->Create_Render_Obj(clockModels[k].c_str(), 1.0f, 0);
        if (!ro || ro->Class_ID() != RenderObjClass::CLASSID_HLOD) continue;
        Animatable3DObjClass* a = (Animatable3DObjClass*)ro;
        HAnimClass* anim = clockAnims[k];
        const int n = anim->Get_Num_Frames();
        static const int kMs[] = {0, 1, 16, 33, 100, 1000, 5000, 123457};
        static const float kMult[] = {1.0f, 0.5f, 1.7f};
        std::string v = "frames=" + I(n) + ";";
        for (int mode = 0; mode < 6; ++mode)
            for (int start : {0, n - 1, n / 2})
                for (float mult : kMult) {
                    a->Set_Animation(anim, (float)start, mode);
                    a->Set_Animation_Frame_Rate_Multiplier(mult);
                    v += I(mode) + "/" + I(start) + "/" + R(mult) + (a->Is_Animation_Complete() ? "!" : ":");
                    for (int ms : kMs) {
                        WW3D::Update_Logic_Frame_Time((float)ms);
                        float dir = 0;
                        float frame = (a->*access_member(ComputeFrameTag()))(&dir);
                        WW3D::Update_Logic_Frame_Time(-(float)ms);
                        v += R(frame) + "," + R(dir) + ";";
                    }
                }
        put("clock", clockModels[k] + "|" + std::string(anim->Get_Name()), v);
        clocked++;
    }
    fprintf(stderr, "clocked=%d\n", clocked);

    std::sort(g_lines.begin(), g_lines.end());
    if (const char* dump = getenv("ORACLE_DUMP")) {
        FILE* f = fopen(dump, "wb");
        for (const std::string& l : g_lines) fprintf(f, "%s\n", l.c_str());
        fclose(f);
    }
    std::map<std::string, std::pair<size_t, unsigned long long>> digest;
    for (auto& l : g_lines) {
        auto& d =
            digest.emplace(l.substr(0, l.find('|')), std::make_pair((size_t)0, 0xcbf29ce484222325ULL)).first->second;
        d.first++;
        for (unsigned char c : l + "\n") d.second = (d.second ^ c) * 0x100000001b3ULL;
    }
    auto write = [&](const char* path, const std::set<std::string>& fields, const std::string& header) {
        FILE* f = fopen(path, "wb");
        fprintf(f, "{\n%s  \"vectors\": [\n", header.c_str());
        size_t i = 0, total = 0;
        for (auto& kv : digest) total += fields.count(kv.first) ? 1 : 0;
        for (auto& kv : digest) {
            if (!fields.count(kv.first)) continue;
            fprintf(f, "    { \"seed\": 0, \"field\": \"%s\", \"count\": %zu, \"digest\": \"%016llx\" }%s\n",
                    kv.first.c_str(), kv.second.first, kv.second.second, ++i == total ? "" : ",");
        }
        fprintf(f, "  ]\n}\n");
        fclose(f);
    };
    write(argv[1], {"states", "pick", "trans"},
          "  \"templates\": " + I(templates) + ",\n  \"modules\": " + I(modules) + ",\n  \"failed\": " + I(failed) + ",\n");
    write(argv[2], {"pose", "clock"},
          "  \"animations\": " + I(animSet.size()) + ",\n  \"posed\": " + I(posed) + ",\n  \"no_animation\": " + I(noAnim) +
              ",\n  \"no_hierarchy\": " + I(noTree) + ",\n  \"clocked_models\": " + I(clocked) + ",\n");
    fflush(stdout);
    _Exit(0);
}
