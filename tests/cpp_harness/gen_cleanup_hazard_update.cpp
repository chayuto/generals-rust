// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-313 CleanupHazardUpdate: the unmodified module on a unit whose AI
// is a recording stand-in (idle and busy are set by the vectors, orders are only recorded),
// among hazards and other objects, with and without a cleanup area.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_cleanup_hazard_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-313.json
//
// A step runs one operation. After every step a row records the logic seed, the update's
// sleep and the AI orders, the module's CRC and save bytes, the veteran weapon set flag and
// whether the current weapon is locked. Synthetic data only.
//
// Not covered: loading a save, a weapon slot without a weapon (the reference dereferences
// null once it has a target), the AI actually carrying an order out.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/CleanupHazardUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <set>
#include <sstream>
#include <string>
#include <vector>

struct ExposedFactory : public ModuleFactory { using ModuleFactory::addModuleInternal; };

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

static std::set<ObjectID> g_notIdle;
static std::set<ObjectID> g_inBusy;
static std::ostringstream g_orders;

class RecAI : public AIUpdateInterface {
    MEMORY_POOL_GLUE_WITH_EXPLICIT_CREATE(RecAI, "OracleCleanupAI", 64, 64)
public:
    RecAI(Thing* thing, const ModuleData* data) : AIUpdateInterface(thing, data) {}
    void aiDoCommand(const AICommandParms* parms) override {
        const int me = static_cast<int>(getObject()->getID());
        const int source = static_cast<int>(parms->m_cmdSource);
        if (parms->m_cmd == AICMD_ATTACK_OBJECT) {
            g_orders << " A " << me << ' ' << static_cast<int>(parms->m_obj->getID()) << ' '
                     << parms->m_intValue << ' ' << source;
        } else if (parms->m_cmd == AICMD_MOVE_TO_POSITION) {
            g_orders << " M " << me << ' ' << bits(parms->m_pos.x) << ' ' << bits(parms->m_pos.y) << ' '
                     << bits(parms->m_pos.z) << ' ' << source;
        } else if (parms->m_cmd == AICMD_BUSY) {
            g_orders << " B " << me << ' ' << source;
        } else {
            g_orders << " ? " << static_cast<int>(parms->m_cmd);
        }
    }
    Bool isIdle() const override { return g_notIdle.count(getObject()->getID()) == 0; }
    Bool isBusy() const override { return g_inBusy.count(getObject()->getID()) != 0; }
};
RecAI::~RecAI() {}
static Module* make_rec_ai(Thing* t, const ModuleData* d) { return newInstance(RecAI)(t, d); }

struct UnitData {
    const char* slot;
    int rate;
    const char* range;
    bool veteran_set;
    bool ai;
};
static const int kUnits = 5;
static const UnitData kData[kUnits] = {
    {"PRIMARY", 100, "100", false, true},
    {"PRIMARY", 0, "60", false, true},
    {"SECONDARY", 500, "150.5", false, true},
    {"PRIMARY", 33, "120", true, true},
    {"PRIMARY", 66, "100", false, false},
};

static const char* kWeapons =
    "Weapon CH_Short\n  PrimaryDamage = 1\n  AttackRange = 40\nEnd\n"
    "Weapon CH_Mid\n  PrimaryDamage = 1\n  AttackRange = 60\nEnd\n"
    "Weapon CH_Long\n  PrimaryDamage = 1\n  AttackRange = 90\nEnd\n";

static std::string objects_ini() {
    std::ostringstream s;
    const char* geom = "  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  GeometryHeight = 8\n  GeometryIsSmall = No\n";
    const char* body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 500\n    InitialHealth = 500\n  End\n";
    s << "Object CH_Hazard\n  KindOf = CLEANUP_HAZARD\n" << geom << "End\n";
    s << "Object CH_Junk\n  KindOf = INERT\n" << geom << "End\n";
    for (int i = 0; i < kUnits; ++i) {
        const UnitData& d = kData[i];
        s << "Object CH_Unit" << i << "\n  KindOf = SELECTABLE VEHICLE\n" << geom << body;
        s << "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY CH_Mid\n    Weapon = SECONDARY CH_Short\n  End\n";
        if (d.veteran_set)
            s << "  WeaponSet\n    Conditions = VETERAN\n    Weapon = PRIMARY CH_Long\n  End\n";
        if (d.ai) s << "  Behavior = OracleCleanupAI ModuleTag_AI\n  End\n";
        s << "  Behavior = CleanupHazardUpdate ModuleTag_CH\n    WeaponSlot = " << d.slot
          << "\n    ScanRate = " << d.rate << "\n    ScanRange = " << d.range << "\n  End\nEnd\n";
    }
    return s.str();
}

static CleanupHazardUpdate* module_of(Object* o) {
    static NameKeyType key = NAMEKEY("CleanupHazardUpdate");
    return static_cast<CleanupHazardUpdate*>(o->findUpdateModule(key));
}

static std::string row(Object* unit, const std::string& did) {
    std::ostringstream s;
    CleanupHazardUpdate* m = module_of(unit);
    uint32_t unused = 0;
    s << hex32(GetGameLogicRandomSeedCRC()) << ';' << did << g_orders.str() << ';'
      << hex32(oracle_wp51::World::snapshot_crc(m)) << ',' << oracle_wp51::World::snapshot_save_hex(m, &unused)
      << ';' << (unit->testWeaponSetFlag(WEAPONSET_VETERAN) ? 1 : 0) << (unit->isCurWeaponLocked() ? 1 : 0);
    g_orders.str("");
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_cleanup_hazard_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    (TheModuleFactory->*(&ExposedFactory::addModuleInternal))(
        make_rec_ai, AIUpdateInterface::friend_newModuleData, MODULETYPE_BEHAVIOR,
        "OracleCleanupAI", AIUpdateInterface::getInterfaceMask());
    w.load_ini(kWeapons);
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Team* teams[3] = {w.team_a, w.team_b, ThePlayerList->getNeutralPlayer()->getDefaultTeam()};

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

    const int kScenarios = 150;
    const int kSteps = 80;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"weapons\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini()).c_str(), escape(kWeapons).c_str());

    int attacks = 0, moves = 0, busies = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt seed = 1 + pick(1000000000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = 1;
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));
        g_notIdle.clear();
        g_inBusy.clear();
        g_orders.str("");

        const int kind = scenario % kUnits;
        // Some scenarios sit at the map corner, so that objects can leave the map.
        const Real base = pick(5) == 0 ? 20.0f : 500.0f;
        auto offset = [&](int span) { return base + (static_cast<int>(pick(4 * span + 1)) - 2 * span) * 0.5f; };
        InitRandom(seed);

        auto place = [&](const char* name, int team, Real x, Real y) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(name), teams[team]);
            Coord3D pos = {x, y, 0.0f};
            o->setPosition(&pos);
            return o;
        };
        const std::string unit_name = "CH_Unit" + std::to_string(kind);
        const Real ux = offset(30), uy = offset(30);
        Object* unit = place(unit_name.c_str(), 0, ux, uy);
        std::vector<ObjectID> others;
        std::ostringstream setup;
        setup << bits(ux) << ',' << bits(uy);
        const int count = 1 + static_cast<int>(pick(4));
        for (int i = 0; i < count; ++i) {
            const int junk = pick(5) == 0;
            const Real x = offset(150), y = offset(150);
            others.push_back(place(junk ? "CH_Junk" : "CH_Hazard", 2, x, y)->getID());
            setup << ';' << junk << ',' << bits(x) << ',' << bits(y);
        }
        ThePartitionManager->update();

        std::ostringstream ops, rows;
        rows << row(unit, "");
        for (int step = 0; step < kSteps; ++step) {
            const uint32_t roll = pick(100);
            const char op = roll < 55 ? 'U' : roll < 63 ? 'S' : roll < 73 ? 'B' : roll < 77 ? 'C' : roll < 84 ? 'M'
                          : roll < 90 ? 'H' : roll < 94 ? 'N' : 'K';
            unsigned a = 0, b = 0, c = 0;
            std::string did;
            if (op == 'U') {
                did = std::to_string(static_cast<unsigned>(module_of(unit)->update()));
            } else if (op == 'S') {
                const Real x = offset(100), y = offset(100);
                const Real range = pick(8) == 0 ? 0.0f : static_cast<Real>(1 + pick(150));
                a = bits(x);
                b = bits(y);
                c = bits(range);
                Coord3D pos = {x, y, 0.0f};
                module_of(unit)->setCleanupAreaParameters(&pos, range);
            } else if (op == 'B') {
                a = pick(2);
                b = pick(2);
                if (a) g_notIdle.insert(unit->getID()); else g_notIdle.erase(unit->getID());
                if (b) g_inBusy.insert(unit->getID()); else g_inBusy.erase(unit->getID());
            } else if (op == 'C') {
                a = pick(3) ? 2 : pick(4);
                if (unit->getAI()) unit->getAI()->friend_setLastCommandSource(static_cast<CommandSourceType>(a));
            } else if (op == 'M') {
                // Next to a hazard, or anywhere near the unit's start.
                Real x = offset(80), y = offset(80);
                if (pick(2) && !others.empty()) {
                    Object* o = TheGameLogic->findObjectByID(others[pick(others.size())]);
                    if (o) {
                        x = o->getPosition()->x + (static_cast<int>(pick(241)) - 120) * 0.5f;
                        y = o->getPosition()->y + (static_cast<int>(pick(41)) - 20) * 0.5f;
                    }
                }
                a = bits(x);
                b = bits(y);
                Coord3D pos = {x, y, 0.0f};
                unit->setPosition(&pos);
            } else if (op == 'H') {
                if (!others.empty()) {
                    a = pick(others.size());
                    const Real x = offset(150), y = offset(150);
                    b = bits(x);
                    c = bits(y);
                    Coord3D pos = {x, y, 0.0f};
                    if (Object* o = TheGameLogic->findObjectByID(others[a])) o->setPosition(&pos);
                }
            } else if (op == 'N') {
                const Real x = offset(150), y = offset(150);
                b = bits(x);
                c = bits(y);
                others.push_back(place("CH_Hazard", 2, x, y)->getID());
            } else if (op == 'K') {
                if (!others.empty()) {
                    a = pick(others.size());
                    if (Object* o = TheGameLogic->findObjectByID(others[a])) TheGameLogic->destroyObject(o);
                }
            }
            TheGameLogic->processDestroyList();
            ThePartitionManager->update();
            const std::string r = row(unit, did);
            attacks += r.find(" A ") != std::string::npos;
            moves += r.find(" M ") != std::string::npos;
            busies += r.find(" B ") != std::string::npos;
            ops << (step ? "|" : "") << op << a << '.' << b << '.' << c;
            rows << "|" << r;
        }

        std::fprintf(out, "%s{\"i\":%d,\"seed\":%u,\"kind\":%d,\"setup\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, seed, kind, setup.str().c_str(), ops.str().c_str(),
                     rows.str().c_str());

        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), argv[1]);
    std::fprintf(stderr, "attacks %d moves %d busies %d\n", attacks, moves, busies);
    return 0;
}
