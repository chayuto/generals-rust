// Local-only oracle for the model bones of every retail template (docs/CLIENT_ARCHITECTURE_PLAN.md
// slice A3): loads the installed game's rule data and creates the drawable of every template with the
// stock W3D asset manager reading models out of the archives, then writes one count and FNV-1a 64
// digest per field over the sorted "field|template=value" lines. The retail data itself is never
// written.
//   argv[1]: digest JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
//   ORACLE_DUMP: optional file for the lines (do not commit).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_model_bones_retail.cpp -o <bin>
// The line format is mirrored by crates/zh_logic/tests/data/golden_model_bones_retail.rs.
//
// What the fields hold, per template with a model draw module (`<t>` is the template name, `<m>` the
// index among its model draw modules):
//   modules:     the number of model draw modules
//   models:      `<m>=<model name of the default state>;` of each
//   barrels:     `Drawable::getBarrelCount` of the three weapon slots
//   bones:       `<m>:<name>:<bone index>:<12 matrix words>;` of the default state's pristine bones,
//                by name
//   launch:      `getProjectileLaunchOffset` of each slot, barrels 0..2, without a turret
//   fire_points / stations: `getPristineBonePositions` of FIREPOINT / STATION, as garrisoning asks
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
        put("modules", n, I(mods.size()));
        std::string models, bones;
        for (size_t i = 0; i < mods.size(); ++i) {
            const ModelConditionInfo* st = mods[i]->findBestInfo(ModelConditionFlags());
            modules++;
            if (!st) {
                models += I(i) + "=<none>;";
                continue;
            }
            std::string model = st->m_modelName.str();
            for (char& c : model) c = (char)tolower((unsigned char)c);
            models += I(i) + "=" + model + ";";
            // The bones of the default state; a query for any prefix validates them.
            Matrix3D tmp[1];
            mods[i]->getPristineBonePositionsForConditionState(ModelConditionFlags(), "x", 0, nullptr, tmp, 1);
            std::vector<std::string> rows;
            for (const auto& kv : st->m_pristineBones)
                rows.push_back(I(i) + ":" + TheNameKeyGenerator->keyToName(kv.first).str() + ":" +
                               I(kv.second.boneIndex) + ":" + M(kv.second.mtx) + ";");
            std::sort(rows.begin(), rows.end());
            for (const std::string& r : rows) bones += r;
        }
        put("models", n, models);
        put("bones", n, bones);
        std::string barrels;
        for (int slot = 0; slot < WEAPONSLOT_COUNT; ++slot)
            barrels += I(draw->getBarrelCount((WeaponSlotType)slot)) + ",";
        put("barrels", n, barrels);
        std::string launch;
        for (int slot = 0; slot < WEAPONSLOT_COUNT; ++slot)
            for (int barrel = 0; barrel < 3; ++barrel) {
                Matrix3D m(true);
                Coord3D rot = {7, 7, 7}, pitch = {7, 7, 7};
                const Bool ok =
                    draw->getProjectileLaunchOffset((WeaponSlotType)slot, barrel, &m, TURRET_INVALID, &rot, &pitch);
                launch += I(ok ? 1 : 0) + ":" + (ok ? M(m) : std::string()) + ";";
            }
        put("launch", n, launch);
        for (const char* prefix : {"FIREPOINT", "STATION"}) {
            static Matrix3D out[80];
            const Int count = draw->getPristineBonePositions(prefix, 1, nullptr, out, 64);
            std::string s = I(count) + ":";
            for (int i = 0; i < count; ++i) s += M(out[i]) + ";";
            put(prefix[0] == 'F' ? "fire_points" : "stations", n, s);
        }
    }
    fprintf(stderr, "templates=%d modules=%d failed=%d missing_files=%d\n", templates, modules, failed, g_missing);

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
    FILE* f = fopen(argv[1], "wb");
    fprintf(f, "{\n  \"templates\": %d,\n  \"modules\": %d,\n  \"failed\": %d,\n  \"vectors\": [\n", templates,
            modules, failed);
    size_t i = 0;
    for (auto& kv : digest)
        fprintf(f, "    { \"seed\": 0, \"field\": \"%s\", \"count\": %zu, \"digest\": \"%016llx\" }%s\n",
                kv.first.c_str(), kv.second.first, kv.second.second, ++i == digest.size() ? "" : ",");
    fprintf(f, "  ]\n}\n");
    fclose(f);
    fflush(stdout);
    _Exit(0);
}
