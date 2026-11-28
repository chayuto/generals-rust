// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-293 RebuildHoleBehavior: the unmodified module on a hole in a
// small world, with the reference WorkerAIUpdate constructing and resuming.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_rebuild_hole_behavior.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-293.json
//
// Each vector is a script of operations; the module's update is called directly. After
// every operation a row records the logic seed, the player's money, every live object
// (id, template, team, status, producer, builder, health, position), the attacker's
// victim and goal, and the hole module's save bytes and CRC.
//
// Stand-ins: the pathfinder's locomotor choice answers the first locomotor of the set,
// its unit position updates do nothing, and the ground is not flattened (the fixture
// has no height map).
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a TerrainLogic.cpp.o __ZN12TerrainLogic14flattenTerrainEP6Object
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder30chooseBestLocomotorForPositionE17PathfindLayerEnumP12LocomotorSetPK7Coord3D
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder10updateGoalEP6ObjectPK7Coord3D17PathfindLayerEnum
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder9updatePosEP6ObjectPK7Coord3D
//
// Not covered: transferBombs, the script name transfer, loading a save, turret targets,
// and the worker's own frames.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/ActionManager.h"
#include "Common/Money.h"
#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameLogic/AI.h"
#include "GameLogic/AIPathfind.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LocomotorSet.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/RebuildHoleBehavior.h"
#include "GameLogic/Object.h"

#include <cstdio>
#include <cstring>
#include <map>
#include <sstream>
#include <string>
#include <vector>

using LocoVector = std::vector<Locomotor*>;
struct LocoVectorTag { using type = LocoVector LocomotorSet::*; };
template struct MemberAccess<LocoVectorTag, &LocomotorSet::m_locomotors>;
inline LocoVector LocomotorSet::* access_member(LocoVectorTag);

Locomotor* Pathfinder::chooseBestLocomotorForPosition(PathfindLayerEnum, LocomotorSet* set, const Coord3D*) {
    LocoVector& all = set->*access_member(LocoVectorTag());
    return all.empty() ? nullptr : all[0];
}
void Pathfinder::updateGoal(Object*, const Coord3D*, PathfindLayerEnum) {}
void Pathfinder::updatePos(Object*, const Coord3D*) {}
void TerrainLogic::flattenTerrain(Object*) {}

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

static const char* const kTemplates[] = {"RH_HoleA", "RH_HoleB", "RH_HoleMule", "RH_Worker",
                                         "RH_Mule",  "RH_House", "RH_Tower",    "RH_Shooter"};
static const int kTemplateCount = 8;

static std::string locomotors_ini() {
    return "Locomotor RH_Wheels\n  Surfaces = GROUND\n  Appearance = FOUR_WHEELS\n  Speed = 60\n"
           "  TurnRate = 180\n  Acceleration = 60\n  Braking = 60\n  MinSpeed = 0\nEnd\n";
}

static std::string object_ini(const char* name, const char* kind_of, int health, const std::string& rest) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = 12\n  GeometryHeight = 8\n  GeometryIsSmall = No\n  VisionRange = 100\n"
      << "  BuildCost = 300\n  BuildTime = 10\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = " << health << "\n    InitialHealth = " << health
      << "\n  End\n"
      << rest << "End\n";
    return s.str();
}

static std::string hole(const char* name, const char* worker, int delay, const char* regen) {
    std::ostringstream s;
    s << "  Behavior = RebuildHoleBehavior ModuleTag_Hole\n    WorkerObjectName = " << worker
      << "\n    WorkerRespawnDelay = " << delay << "\n    HoleHealthRegen%PerSecond = " << regen << "\n  End\n";
    return object_ini(name, "STRUCTURE IMMOBILE REBUILD_HOLE", 500, s.str());
}

static std::string ai(const char* module) {
    return std::string("  Behavior = ") + module + " ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL RH_Wheels\n";
}

static std::string objects_ini() {
    return hole("RH_HoleA", "RH_Worker", 100, "10%") + hole("RH_HoleB", "RH_Worker", 50, "7.5%") +
           hole("RH_HoleMule", "RH_Mule", 70, "33%") +
           object_ini("RH_Worker", "SELECTABLE INFANTRY DOZER", 90, ai("WorkerAIUpdate")) +
           object_ini("RH_Mule", "SELECTABLE INFANTRY", 40, "") +
           object_ini("RH_House", "STRUCTURE IMMOBILE SELECTABLE", 700, "") +
           object_ini("RH_Tower", "STRUCTURE IMMOBILE", 333, "") +
           object_ini("RH_Shooter", "SELECTABLE VEHICLE", 100, ai("AIUpdateInterface"));
}

static int template_index(const Object* o) {
    for (int i = 0; i < kTemplateCount; ++i)
        if (o->getTemplate()->getName() == kTemplates[i]) return i;
    return -1;
}

struct Scene {
    oracle_wp51::World& w;
    ObjectID hole_id = INVALID_ID;
    ObjectID shooter_id = INVALID_ID;

    Object* find(ObjectID id) const { return TheGameLogic->findObjectByID(id); }
    RebuildHoleBehavior* module() const {
        Object* o = find(hole_id);
        if (!o) return nullptr;
        static NameKeyType key = NAMEKEY("RebuildHoleBehavior");
        return static_cast<RebuildHoleBehavior*>(o->findUpdateModule(key));
    }

    std::string row() {
        std::ostringstream s;
        s << hex32(GetGameLogicRandomSeedCRC()) << "," << w.team_a->getControllingPlayer()->getMoney()->countMoney();
        std::map<ObjectID, Object*> live;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
        for (auto& [id, o] : live) {
            std::string status;
            for (int bit = 0; bit < OBJECT_STATUS_COUNT; ++bit)
                if (o->getStatusBits().test(bit)) status += std::to_string(bit) + ".";
            const Coord3D* p = o->getPosition();
            s << ";" << static_cast<unsigned>(id) << ":" << template_index(o) << ":"
              << (o->getTeam() == w.team_a ? 0 : 1) << ":" << status << ":"
              << static_cast<unsigned>(o->getProducerID()) << ":" << static_cast<unsigned>(o->getBuilderID()) << ":"
              << hex32(bits(o->getBodyModule()->getHealth())) << ":" << hex32(bits(p->x)) << hex32(bits(p->y))
              << hex32(bits(p->z));
        }
        Object* shooter = find(shooter_id);
        if (shooter) {
            AIUpdateInterface* brain = shooter->getAI();
            const Object* victim = brain->getCurrentVictim();
            const Object* goal = brain->getGoalObject();
            s << ";v" << (victim ? static_cast<unsigned>(victim->getID()) : 0u) << "g"
              << (goal ? static_cast<unsigned>(goal->getID()) : 0u);
        }
        if (RebuildHoleBehavior* m = module()) {
            uint32_t unused = 0;
            const std::string save = oracle_wp51::World::snapshot_save_hex(m, &unused);
            s << ";m" << hex32(oracle_wp51::World::snapshot_crc(m)) << ":" << save;
        }
        return s.str();
    }
};

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_rebuild_hole_behavior <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheTerrainLogic = NEW oracle_wp51::OracleTerrainLogic;
    TheTerrainLogic->init();
    TheWritableGlobalData->m_gravity = -1.0f;
    TheActionManager = NEW ActionManager;
    w.load_ini(locomotors_ini());
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Player* owner = w.team_a->getControllingPlayer();
    owner->*access_member(Wp51PlayerDefaultTeamTag()) = w.team_a;
    // Money to lose, so that a rebuild which charged for the building would show.
    owner->getMoney()->deposit(5000, FALSE);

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

    const int kScenarios = 240;
    std::fprintf(out, "{\"vector_count\":%d,\"locomotors\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(locomotors_ini()).c_str(), escape(objects_ini()).c_str());

    int constructed = 0, finished = 0, resumed = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 1 + pick(100000);
        const UnsignedInt seed = 1 + pick(1000000000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));

        Scene scene{w};
        const int hole_kind = scenario % 3;
        const int house_kind = 5 + static_cast<int>(pick(2));
        auto spawn = [&](int kind, Real x, Real y) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(kTemplates[kind]), w.team_a);
            Coord3D pos = {x, y, 0.0f};
            o->setPosition(&pos);
            return o;
        };
        Object* hole_obj = spawn(hole_kind, 100.0f + pick(200) * 0.5f, 100.0f + pick(200) * 0.5f);
        hole_obj->setOrientation(static_cast<Real>(pick(628)) * 0.01f);
        scene.hole_id = hole_obj->getID();
        const uint32_t hole_x = bits(hole_obj->getPosition()->x), hole_y = bits(hole_obj->getPosition()->y);
        const uint32_t hole_angle = bits(hole_obj->getOrientation());
        scene.shooter_id = spawn(7, 400.0f, 400.0f)->getID();

        std::ostringstream ops, rows;
        rows << scene.row();
        const int steps = 26;
        for (int step = 0; step < steps; ++step) {
            Object* h = scene.find(scene.hole_id);
            RebuildHoleBehavior* m = scene.module();
            if (!m) break;
            const ObjectID worker_id = [&] {
                for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
                    if (o->getTemplate()->getName() == "RH_Worker" || o->getTemplate()->getName() == "RH_Mule")
                        return o->getID();
                return INVALID_ID;
            }();
            const ObjectID building_id = m->getReconstructedBuildingID();
            char op = 'U';
            const uint32_t roll = pick(100);
            if (step == 0) op = 'S';
            else if (roll < 55) op = 'U';
            else if (roll < 61) op = 'S';
            else if (roll < 69) op = 'W';
            else if (roll < 74) op = 'B';
            else if (roll < 81) op = 'C';
            else if (roll < 89) op = 'D';
            else if (roll < 96) op = 'A';
            else if (roll < 98) op = 'X';
            else op = 'H';
            int arg = 0;
            if (op == 'S') {
                arg = step == 0 ? house_kind : 5 + static_cast<int>(pick(2));
                m->startRebuildProcess(TheThingFactory->findTemplate(kTemplates[arg]),
                                       static_cast<ObjectID>(900 + arg));
            } else if (op == 'U') {
                const ObjectID before = m->getReconstructedBuildingID();
                m->update();
                if (scene.module() && scene.module()->getReconstructedBuildingID() != before) ++constructed;
            } else if (op == 'W') {
                if (Object* o = scene.find(worker_id)) TheGameLogic->destroyObject(o);
            } else if (op == 'B') {
                if (Object* o = scene.find(building_id)) TheGameLogic->destroyObject(o);
            } else if (op == 'C') {
                if (Object* o = scene.find(building_id)) {
                    o->clearStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNDER_CONSTRUCTION));
                    ++finished;
                }
            } else if (op == 'D') {
                arg = 1 + static_cast<int>(pick(300));
                h->getBodyModule()->internalChangeHealth(-static_cast<Real>(arg));
            } else if (op == 'A') {
                if (Object* o = scene.find(scene.shooter_id)) {
                    o->getAI()->setCurrentVictim(h);
                    o->getAI()->friend_setGoalObject(h);
                }
            } else if (op == 'X') {
                DamageInfo info;
                m->onDie(&info);
            } else {
                TheGameLogic->destroyObject(h);
            }
            TheGameLogic->processDestroyList();
            if (op == 'W' && building_id != INVALID_ID) ++resumed;
            ops << (step ? " " : "") << op << arg;
            rows << "|" << scene.row();
        }
        std::fprintf(out,
                     "%s{\"i\":%d,\"frame\":%u,\"seed\":%u,\"hole\":%d,\"x\":%u,\"y\":%u,\"angle\":%u,"
                     "\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     hole_kind, hole_x, hole_y, hole_angle, ops.str().c_str(), rows.str().c_str());

        std::vector<Object*> rest;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) rest.push_back(o);
        for (Object* o : rest) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\n]}\n");
    if (std::fclose(out) != 0) return 1;
    std::fprintf(stderr, "constructed %d finished %d worker_lost_while_building %d\n", constructed, finished, resumed);
    if (constructed == 0 || finished == 0 || resumed == 0) return 5;
    return std::rename(tmp.c_str(), argv[1]) ? 1 : 0;
}
