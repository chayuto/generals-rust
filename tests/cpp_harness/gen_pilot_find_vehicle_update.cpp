// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-349 PilotFindVehicleUpdate: the unmodified module on pilots
// with the unmodified VeterancyCrateCollide among vehicles of three players.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_pilot_find_vehicle_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-349.json
//
// The AI is the real AIUpdateInterface with aiDoCommand recorded and isIdle set by the
// harness. After every operation a row records the logic seed, the orders and sleep time
// of the operation, and each module's save bytes and CRC. The ground is flat.
//
// Not covered: off-map objects, objects without a body, loading a save.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameLogic/AIPlayer.h"
#include "GameLogic/ExperienceTracker.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/PilotFindVehicleUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <map>
#include <set>
#include <sstream>
#include <string>
#include <vector>

#define ACCESS(tag, cls, field, member)              \
    struct tag { using type = field cls::*; };       \
    template struct MemberAccess<tag, &cls::member>; \
    inline tag::type access_member(tag);
#define M(obj, tag) ((obj)->*access_member(tag()))
ACCESS(PtAiTag, Player, AIPlayer*, m_ai)
ACCESS(AiBaseCenterTag, AIPlayer, Coord3D, m_baseCenter)
ACCESS(AiBaseSetTag, AIPlayer, Bool, m_baseCenterSet)

struct FlatTerrain : oracle_wp51::OracleTerrainLogic {};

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

static std::set<ObjectID> g_busy;
static std::ostringstream g_orders;

class RecAI : public AIUpdateInterface {
    MEMORY_POOL_GLUE_WITH_EXPLICIT_CREATE(RecAI, "OraclePilotRecAI", 64, 64)
public:
    RecAI(Thing* thing, const ModuleData* data) : AIUpdateInterface(thing, data) {}
    void aiDoCommand(const AICommandParms* parms) override {
        const unsigned me = static_cast<unsigned>(getObject()->getID());
        if (parms->m_cmd == AICMD_ENTER) {
            g_orders << " E " << me << ' ' << static_cast<unsigned>(parms->m_obj->getID()) << ' '
                     << static_cast<int>(parms->m_cmdSource);
        } else if (parms->m_cmd == AICMD_MOVE_TO_POSITION) {
            g_orders << " M " << me << ' ' << bits(parms->m_pos.x) << ' ' << bits(parms->m_pos.y) << ' '
                     << bits(parms->m_pos.z) << ' ' << static_cast<int>(parms->m_cmdSource);
        } else {
            g_orders << " ? " << me << ' ' << static_cast<int>(parms->m_cmd);
        }
    }
    Bool isIdle() const override { return g_busy.count(getObject()->getID()) == 0; }
};
RecAI::~RecAI() {}

static Module* make_rec_ai(Thing* t, const ModuleData* d) { return newInstance(RecAI)(t, d); }

// Pilots first (kinds 0..2), then vehicles and a bystander.
static const char* const kTemplates[] = {"PF_Pilot", "PF_Eager", "PF_NoAI", "PF_Tank",
                                         "PF_Truck", "PF_Dozer", "PF_Inf",   "PF_Hulk"};
static const int kPilotKinds = 3;

static std::string object_ini(const char* name, const char* kind_of, bool trainable, const std::string& rest) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = 4\n  GeometryHeight = 6\n  GeometryIsSmall = No\n"
      << "  VisionRange = 0\n  ShroudClearingRange = 0\n"
      << "  IsTrainable = " << (trainable ? "Yes" : "No") << "\n"
      << "  ExperienceRequired = 0 100 200 300\n  ExperienceValue = 1 1 1 1\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n"
      << rest << "End\n";
    return s.str();
}

static std::string pilot_ini(const char* name, const std::string& find, bool with_ai) {
    std::string rest = "  Behavior = PilotFindVehicleUpdate ModuleTag_Find\n" + find + "  End\n" +
        "  Behavior = VeterancyCrateCollide ModuleTag_Vet\n    RequiredKindOf = VEHICLE\n"
        "    ForbiddenKindOf = DOZER\n    EffectRange = 0\n    AddsOwnerVeterancy = Yes\n"
        "    IsPilot = Yes\n  End\n";
    if (with_ai) rest += "  Behavior = OraclePilotAI ModuleTag_AI\n  End\n";
    return object_ini(name, "SELECTABLE INFANTRY", true, rest);
}

static std::string objects_ini() {
    const std::string ai = "  Behavior = OraclePilotAI ModuleTag_AI\n  End\n";
    return pilot_ini("PF_Pilot", "    ScanRate = 1000\n    ScanRange = 100\n    MinHealth = 0.5\n", true) +
           pilot_ini("PF_Eager", "    ScanRate = 200\n    ScanRange = 60\n    MinHealth = 0.9\n", true) +
           pilot_ini("PF_NoAI", "    ScanRange = 100\n", false) +
           object_ini("PF_Tank", "SELECTABLE VEHICLE", true, ai) +
           object_ini("PF_Truck", "SELECTABLE VEHICLE", false, ai) +
           object_ini("PF_Dozer", "SELECTABLE VEHICLE DOZER", true, ai) +
           object_ini("PF_Inf", "SELECTABLE INFANTRY", true, ai) +
           object_ini("PF_Hulk", "SELECTABLE VEHICLE", true, "");
}

static PilotFindVehicleUpdate* module_of(Object* o) {
    if (!o) return nullptr;
    static NameKeyType key = NAMEKEY("PilotFindVehicleUpdate");
    return static_cast<PilotFindVehicleUpdate*>(o->findUpdateModule(key));
}

static std::string row(const std::string& did) {
    std::ostringstream s;
    s << hex32(GetGameLogicRandomSeedCRC()) << ';' << did;
    std::map<ObjectID, Object*> live;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
    for (auto& [id, o] : live) {
        s << ";" << static_cast<unsigned>(id);
        if (PilotFindVehicleUpdate* m = module_of(o)) {
            uint32_t unused = 0;
            const std::string save = oracle_wp51::World::snapshot_save_hex(m, &unused);
            s << ":m" << hex32(oracle_wp51::World::snapshot_crc(m)) << "," << save;
        }
    }
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_pilot_find_vehicle_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheTerrainLogic = NEW FlatTerrain;
    TheTerrainLogic->init();
    (TheModuleFactory->*(&ExposedFactory::addModuleInternal))(
        make_rec_ai, AIUpdateInterface::friend_newModuleData, MODULETYPE_BEHAVIOR,
        "OraclePilotAI", AIUpdateInterface::getInterfaceMask());
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Team* neutral = ThePlayerList->getNeutralPlayer()->getDefaultTeam();
    Team* teams[3] = {w.team_a, w.team_b, neutral};
    Player* owner = w.team_a->getControllingPlayer();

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

    const int kScenarios = 500;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini()).c_str());

    int entered = 0, moved = 0, forever = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 1 + pick(100000);
        const UnsignedInt seed = 1 + pick(1000000000);
        const bool human = pick(8) == 0;
        owner->setPlayerType(human ? PLAYER_HUMAN : PLAYER_COMPUTER, FALSE);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));
        g_busy.clear();

        std::ostringstream spawns;
        std::vector<ObjectID> pilots, others;
        const int pilot_count = 1 + static_cast<int>(pick(2));
        const int crowd = 1 + static_cast<int>(pick(5));
        for (int i = 0; i < pilot_count + crowd; ++i) {
            const bool is_pilot = i < pilot_count;
            int kind = kPilotKinds + static_cast<int>(pick(8) < 4 ? 0 : pick(5));
            if (is_pilot) kind = pick(10) < 5 ? 0 : (pick(5) < 4 ? 1 : 2);
            const int team = is_pilot || pick(10) < 8 ? 0 : 1 + static_cast<int>(pick(2));
            const Real x = 400.0f + pick(200) * 0.5f, y = 400.0f + pick(200) * 0.5f;
            const int level = is_pilot ? (pick(6) == 0 ? 0 : 1 + static_cast<int>(pick(3)))
                                       : (pick(5) == 0 ? 1 + static_cast<int>(pick(3)) : 0);
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(kTemplates[kind]), teams[team]);
            Coord3D pos = {x, y, 0.0f};
            o->setPosition(&pos);
            if (level) o->getExperienceTracker()->setVeterancyLevel(static_cast<VeterancyLevel>(level), FALSE);
            spawns << (i ? " " : "") << kind << "," << team << "," << bits(x) << "," << bits(y) << "," << level;
            (is_pilot ? pilots : others).push_back(o->getID());
        }

        std::ostringstream ops, rows;
        rows << row("");
        const int steps = 30;
        for (int step = 0; step < steps; ++step) {
            const uint32_t roll = pick(100);
            const char op = roll < 45 ? 'U' : roll < 57 ? 'H' : roll < 70 ? 'M' : roll < 73 ? 'K'
                          : roll < 80 ? 'V' : roll < 87 ? 'B' : roll < 92 ? 'Z' : 'P';
            unsigned a = 0, b = 0, c = 0;
            ThePartitionManager->update();
            g_orders.str("");
            std::string did;
            if (op == 'U') {
                a = static_cast<unsigned>(pilots[pick(static_cast<uint32_t>(pilots.size()))]);
                if (PilotFindVehicleUpdate* m = module_of(TheGameLogic->findObjectByID(static_cast<ObjectID>(a)))) {
                    const UpdateSleepTime sleep = m->update();
                    did = std::to_string(static_cast<unsigned>(sleep)) + g_orders.str();
                    if (g_orders.str().find(" E ") != std::string::npos) ++entered;
                    if (g_orders.str().find(" M ") != std::string::npos) ++moved;
                    if (sleep == UPDATE_SLEEP_FOREVER) ++forever;
                }
            } else if (op == 'B') {
                a = static_cast<unsigned>(pilots[pick(static_cast<uint32_t>(pilots.size()))]);
                b = g_busy.count(static_cast<ObjectID>(a)) ? 0 : (pick(2) ? 1 : 0);
                if (b) g_busy.insert(static_cast<ObjectID>(a));
                else g_busy.erase(static_cast<ObjectID>(a));
            } else if (op == 'P') {
                // The base center of the owning player's AI, set or not.
                b = pick(4) ? 1 : 0;
                c = 300 + pick(300);
                if (AIPlayer* ai = M(owner, PtAiTag)) {
                    M(ai, AiBaseSetTag) = static_cast<Bool>(b);
                    Coord3D center = {static_cast<Real>(c), static_cast<Real>(c) + 0.5f, 3.0f};
                    M(ai, AiBaseCenterTag) = center;
                }
            } else {
                const bool pilot_too = (op == 'M' || op == 'V' || op == 'Z') && pick(3) == 0;
                const std::vector<ObjectID>& from = pilot_too ? pilots : others;
                a = static_cast<unsigned>(from[pick(static_cast<uint32_t>(from.size()))]);
                Object* o = TheGameLogic->findObjectByID(static_cast<ObjectID>(a));
                if (op == 'M') {
                    const unsigned reach = pick(3) ? 100 : 300;
                    b = 400 + pick(reach);
                    c = 400 + pick(reach);
                    if (o) {
                        Coord3D pos = {static_cast<Real>(b), static_cast<Real>(c), 0.0f};
                        o->setPosition(&pos);
                    }
                } else if (op == 'H') {
                    const unsigned amounts[] = {5, 10, 40, 50, 51};
                    b = amounts[pick(5)];
                    if (o) {
                        DamageInfo info;
                        info.in.m_damageType = DAMAGE_UNRESISTABLE;
                        info.in.m_deathType = DEATH_NORMAL;
                        info.in.m_sourceID = INVALID_ID;
                        info.in.m_amount = static_cast<Real>(b);
                        o->attemptDamage(&info);
                    }
                } else if (op == 'Z') {
                    // Up in the air or back down.
                    b = pick(2) ? 0 : 40;
                    if (o) {
                        Coord3D pos = *o->getPosition();
                        pos.z = static_cast<Real>(b);
                        o->setPosition(&pos);
                    }
                } else if (op == 'V') {
                    b = pick(4);
                    if (o) o->getExperienceTracker()->setVeterancyLevel(static_cast<VeterancyLevel>(b), FALSE);
                } else if (o) {
                    o->kill();
                }
            }
            TheGameLogic->processDestroyList();
            ops << (step ? " " : "") << op << a << "." << b << "." << c;
            rows << "|" << row(did);
        }
        std::fprintf(out,
                     "%s{\"i\":%d,\"frame\":%u,\"seed\":%u,\"human\":%d,\"spawns\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     human ? 1 : 0, spawns.str().c_str(), ops.str().c_str(), rows.str().c_str());

        std::vector<Object*> rest;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) rest.push_back(o);
        for (Object* o : rest) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    if (std::fclose(out) != 0) return 1;
    std::fprintf(stderr, "entered %d moved %d forever %d\n", entered, moved, forever);
    if (!entered || !moved || !forever) return 5;
    return std::rename(tmp.c_str(), argv[1]) ? 1 : 0;
}
