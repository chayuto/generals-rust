// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-325 EnemyNearUpdate: the unmodified module on watchers among
// enemies, friends and neutrals.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_enemy_near_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-325.json
//
// Each vector spawns two watchers (whose constructors draw from the logic stream) and a
// crowd, then runs a script of operations. After every operation a row records the logic
// seed, which objects live and each watcher's save bytes and CRC. The ground is flat.
//
// Not covered: the drawable's model condition (client state) and fog of war.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/EnemyNearUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <map>
#include <sstream>
#include <string>
#include <vector>

struct FlatTerrain : oracle_wp51::OracleTerrainLogic {
    Bool isClearLineOfSight(const Coord3D&, const Coord3D&) const override { return TRUE; }
};

static uint32_t g_state = 0x9e3779b9u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}

static std::string hex32(uint32_t v) {
    char b[9];
    std::snprintf(b, sizeof(b), "%08x", v);
    return b;
}

static uint32_t bits(Real value) {
    uint32_t out = 0;
    std::memcpy(&out, &value, sizeof(out));
    return out;
}

static const char* const kTemplates[] = {"EN_Watch", "EN_Sleepy", "EN_Inf", "EN_Bldg", "EN_Gun"};

static std::string object_ini(const char* name, const char* kind_of, int vision, const std::string& rest) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = 4\n  GeometryHeight = 6\n  GeometryIsSmall = No\n"
      << "  VisionRange = " << vision << "\n  ShroudClearingRange = 0\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 50\n    InitialHealth = 50\n  End\n"
      << rest << "End\n";
    return s.str();
}

static std::string objects_ini() {
    return object_ini("EN_Watch", "SELECTABLE STRUCTURE", 60,
                      "  Behavior = EnemyNearUpdate ModuleTag_Near\n    ScanDelayTime = 100\n  End\n") +
           object_ini("EN_Sleepy", "SELECTABLE INFANTRY", 90, "  Behavior = EnemyNearUpdate ModuleTag_Near\n  End\n") +
           object_ini("EN_Inf", "SELECTABLE INFANTRY", 50, "") + object_ini("EN_Bldg", "STRUCTURE", 50, "") +
           object_ini("EN_Gun", "SELECTABLE INFANTRY CAN_ATTACK", 50, "");
}

static EnemyNearUpdate* module_of(Object* o) {
    if (!o) return nullptr;
    static NameKeyType key = NAMEKEY("EnemyNearUpdate");
    return static_cast<EnemyNearUpdate*>(o->findUpdateModule(key));
}

static std::string row() {
    std::ostringstream s;
    s << hex32(GetGameLogicRandomSeedCRC());
    std::map<ObjectID, Object*> live;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
    for (auto& [id, o] : live) {
        s << ";" << static_cast<unsigned>(id);
        if (EnemyNearUpdate* m = module_of(o)) {
            uint32_t unused = 0;
            const std::string save = oracle_wp51::World::snapshot_save_hex(m, &unused);
            s << ":m" << hex32(oracle_wp51::World::snapshot_crc(m)) << "," << save;
        }
    }
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_enemy_near_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheTerrainLogic = NEW FlatTerrain;
    TheTerrainLogic->init();
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Team* neutral = ThePlayerList->getNeutralPlayer()->getDefaultTeam();
    Team* teams[3] = {w.team_a, w.team_b, neutral};

    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) {
            if (c == '\n') escaped += "\\n";
            else escaped += c;
        }
        return escaped;
    };

    const int kScenarios = 250;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini()).c_str());

    int near = 0, far = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 1 + pick(100000);
        const UnsignedInt seed = 1 + pick(1000000000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));

        std::ostringstream spawns;
        std::vector<ObjectID> ids;
        const int crowd = 1 + static_cast<int>(pick(4));
        for (int i = 0; i < 2 + crowd; ++i) {
            const int kind = i < 2 ? i : 2 + static_cast<int>(pick(3));
            const int team = i < 2 ? 0 : (pick(10) < 7 ? 1 : static_cast<int>(pick(3)));
            const Real x = 400.0f + pick(120) * 0.5f, y = 400.0f + pick(120) * 0.5f;
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(kTemplates[kind]), teams[team]);
            Coord3D pos = {x, y, 0.0f};
            o->setPosition(&pos);
            spawns << (i ? " " : "") << kind << "," << team << "," << bits(x) << "," << bits(y);
            ids.push_back(o->getID());
        }

        std::ostringstream ops, rows;
        rows << row();
        const int steps = 40;
        for (int step = 0; step < steps; ++step) {
            char op = 'U';
            const uint32_t roll = pick(100);
            if (roll < 70) op = 'U';
            else if (roll < 94) op = 'M';
            else if (roll < 97) op = 'K';
            else op = 'S';
            unsigned a = 0, b = 0, c = 0;
            ThePartitionManager->update();
            if (op == 'U') {
                a = static_cast<unsigned>(ids[pick(2)]);
                if (EnemyNearUpdate* m = module_of(TheGameLogic->findObjectByID(static_cast<ObjectID>(a)))) {
                    uint32_t unused = 0;
                    m->update();
                    const std::string save = oracle_wp51::World::snapshot_save_hex(m, &unused);
                    if (save.substr(save.size() - 2) == "01") ++near;
                    else ++far;
                }
            } else {
                a = static_cast<unsigned>(ids[2 + pick(static_cast<uint32_t>(crowd))]);
                Object* o = TheGameLogic->findObjectByID(static_cast<ObjectID>(a));
                if (op == 'M') {
                    // Near the watchers or far from them.
                    const unsigned reach = pick(2) ? 130 : 400;
                    b = 330 + pick(reach);
                    c = 330 + pick(reach);
                    if (o) {
                        Coord3D pos = {static_cast<Real>(b), static_cast<Real>(c), 0.0f};
                        o->setPosition(&pos);
                    }
                } else if (op == 'K') {
                    if (o) o->kill();
                } else if (o) {
                    b = o->testStatus(OBJECT_STATUS_STEALTHED) ? 0 : 1;
                    if (b) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_STEALTHED));
                    else o->clearStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_STEALTHED));
                }
            }
            TheGameLogic->processDestroyList();
            ops << (step ? " " : "") << op << a << "." << b << "." << c;
            rows << "|" << row();
        }
        std::fprintf(out, "%s{\"i\":%d,\"frame\":%u,\"seed\":%u,\"spawns\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     spawns.str().c_str(), ops.str().c_str(), rows.str().c_str());

        std::vector<Object*> rest;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) rest.push_back(o);
        for (Object* o : rest) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    if (std::fclose(out) != 0) return 1;
    std::fprintf(stderr, "near %d far %d\n", near, far);
    if (!near || !far) return 5;
    return std::rename(tmp.c_str(), argv[1]) ? 1 : 0;
}
