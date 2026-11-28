// SPDX-License-Identifier: GPL-3.0-or-later
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
// Trace of the supply gathering loop (SupplyTruckAIUpdate PKT-380, AIDock
// PKT-422, ResourceGatheringManager PKT-407) on the unmodified reference: real
// trucks, warehouses and centers stepped by TheGameLogic->update().
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s15_supply_gather.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S15_SupplyGather.json
//   /tmp/gen docs/golden_vectors/S15_WorkerSupply.json worker
//   /tmp/gen docs/golden_vectors/S15_Transport.json transport
//   /tmp/gen docs/golden_vectors/S15_HackInternet.json hack
//   /tmp/gen docs/golden_vectors/S17_Chinook.json chinook
//
// The `chinook` argument traces ChinookAIUpdate (PKT-312): gathering, loading
// and unloading, the move and evacuate orders, combat drops (headless, so
// without ropes) and attack orders.
//
// The `transport` argument traces TransportAIUpdate (PKT-384): attack orders to
// a loaded transport reaching its passengers.
//
// The `worker` argument traces WorkerAIUpdate (PKT-389) instead: workers that
// gather, with and without the GLA shoes upgrade, and switch to repairing and
// building a house and back.
//
// The fixture helpers (terrain, locomotors, observation) are those of
// gen_s10_movement_states.cpp, included here with its main renamed. No AI state
// is replaced.
//
// Not covered: dock bones; drones; rally points; a closed or crippled dock; two
// players sharing a warehouse list order after capture; loading a save.

#define main s10_main
#include "gen_s10_movement_states.cpp"
#undef main

#include "Common/ActionManager.h"
#include "Common/Money.h"
#include "GameLogic/Module/CreateModule.h"
#include "GameLogic/Module/SupplyTruckAIUpdate.h"
#include "GameLogic/Module/SupplyWarehouseDockUpdate.h"
#include "Common/Upgrade.h"
#include "Common/Player.h"
#include "GameLogic/ExperienceTracker.h"
#include "GameLogic/Module/DozerAIUpdate.h"
#include "GameLogic/Module/WorkerAIUpdate.h"
#include "GameLogic/Module/ChinookAIUpdate.h"
#include "GameLogic/Module/ContainModule.h"

#define S15_TAG(Tag, Type, Class, Member)                       \
    struct Tag { using type = Type Class::*; };                \
    template struct MemberAccess<Tag, &Class::Member>;         \
    Tag::type access_member(Tag);
S15_TAG(S15WorkerMachineTag, WorkerStateMachine*, WorkerAIUpdate, m_workerMachine)
S15_TAG(S15WorkerSupplyTag, SupplyTruckStateMachine*, WorkerAIUpdate, m_supplyTruckStateMachine)

S15_TAG(S17FlightTag, ChinookFlightStatus, ChinookAIUpdate, m_flightStatus)
S15_TAG(S17PendingTag, Bool, ChinookAIUpdate, m_hasPendingCommand)
S15_TAG(S17OriginTag, Coord3D, ChinookAIUpdate, m_originalPos)

static std::string s15_structure(const char* name, const char* kind_of, const char* modules) {
    return std::string("Object ") + name + "\n  KindOf = PRELOAD " + kind_of +
           "\n  Geometry = BOX\n  GeometryMajorRadius = 16\n  GeometryMinorRadius = 12\n"
           "  GeometryHeight = 20\n  GeometryIsSmall = No\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 1000.0\n    InitialHealth = 1000.0\n  End\n" +
           modules + "End\n";
}

static std::string s15_warehouse(const char* name, int boxes, const char* approach, const char* empty) {
    return s15_structure(name, "STRUCTURE SUPPLY_SOURCE",
                         (std::string("  Behavior = SupplyWarehouseCreate ModuleTag_Make\n  End\n"
                                      "  Behavior = SupplyWarehouseDockUpdate ModuleTag_Dock\n"
                                      "    NumberApproachPositions = ") +
                          approach + "\n    StartingBoxes = " + std::to_string(boxes) +
                          "\n    DeleteWhenEmpty = " + empty + "\n  End\n")
                             .c_str());
}

static std::string s15_truck(const char* name, const char* loco, int boxes, int pickup, int drop, int scan) {
    return std::string("Object ") + name +
           "\n  KindOf = PRELOAD VEHICLE HARVESTER\n  Geometry = CYLINDER\n"
           "  GeometryMajorRadius = 5\n  GeometryMinorRadius = 5\n  GeometryHeight = 8\n"
           "  GeometryIsSmall = Yes\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 300.0\n    InitialHealth = 300.0\n  End\n"
           "  Behavior = SupplyTruckAIUpdate ModuleTag_AI\n    MaxBoxes = " +
           std::to_string(boxes) + "\n    SupplyWarehouseActionDelay = " + std::to_string(pickup) +
           "\n    SupplyCenterActionDelay = " + std::to_string(drop) +
           "\n    SupplyWarehouseScanDistance = " + std::to_string(scan) +
           "\n  End\n  Behavior = PhysicsBehavior ModuleTag_Physics\n    Mass = 5\n  End\n"
           "  Locomotor = SET_NORMAL " + loco + "\nEnd\n";
}

enum { O_BIG, O_SMALL, O_ONE, O_CENTER, O_HOME, O_TRUCK, O_LORRY, O_WORKER, O_HOUSE };
static const char* const kS15[] = {"S15_Big",   "S15_Small", "S15_One",    "S15_Center", "S15_Home",
                                   "S15_Truck", "S15_Lorry", "S15_Worker", "S15_House"};

static std::string s15_objects_ini() {
    return s15_warehouse("S15_Big", 40, "-1", "No") + s15_warehouse("S15_Small", 4, "2", "Yes") +
           s15_warehouse("S15_One", 12, "1", "No") +
           s15_structure("S15_Center", "STRUCTURE CASH_GENERATOR",
                         "  Behavior = SupplyCenterCreate ModuleTag_Make\n  End\n"
                         "  Behavior = SupplyCenterDockUpdate ModuleTag_Dock\n"
                         "    NumberApproachPositions = 3\n  End\n") +
           s15_structure("S15_Home", "STRUCTURE COMMANDCENTER", "") +
           s15_truck("S15_Truck", "S9_Treads", 3, 200, 100, 200) +
           s15_truck("S15_Lorry", "S9_Legs", 2, 500, 300, 90);
}

// Only in the worker trace.
static std::string s15_worker_ini() {
    return "Object S15_Worker\n  KindOf = PRELOAD SELECTABLE INFANTRY DOZER HARVESTER\n  Geometry = CYLINDER\n"
           "  GeometryMajorRadius = 4\n  GeometryMinorRadius = 4\n  GeometryHeight = 8\n"
           "  GeometryIsSmall = Yes\n  VisionRange = 60\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n"
           "  Behavior = WorkerAIUpdate ModuleTag_AI\n    MaxBoxes = 4\n"
           "    RepairHealthPercentPerSecond = 7%\n    BoredTime = 3000\n    BoredRange = 90\n"
           "    SupplyWarehouseActionDelay = 400\n    SupplyCenterActionDelay = 300\n"
           "    SupplyWarehouseScanDistance = 200\n    UpgradedSupplyBoost = 30\n  End\n"
           "  Behavior = PhysicsBehavior ModuleTag_Physics\n    Mass = 5\n  End\n"
           "  Locomotor = SET_NORMAL S9_Legs\nEnd\n"
           "Object S15_House\n  KindOf = PRELOAD STRUCTURE IMMOBILE SELECTABLE\n  Geometry = BOX\n"
           "  GeometryMajorRadius = 18\n  GeometryMinorRadius = 14\n  GeometryHeight = 10\n"
           "  GeometryIsSmall = No\n  VisionRange = 60\n  BuildTime = 4.0\n  BuildCost = 100\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 200.0\n    InitialHealth = 200.0\n  End\n"
           "End\n";
}

/// The switching machines, the dozer task and the mine clearing weapon set.
static std::string worker_text(Object* o) {
    AIUpdateInterface* ai = o->getAI();
    if (!ai->getWorkerAIInterface()) return "";
    WorkerAIUpdate* w = static_cast<WorkerAIUpdate*>(ai);
    StateMachine* outer = reinterpret_cast<StateMachine*>(w->*access_member(S15WorkerMachineTag()));
    StateMachine* inner = reinterpret_cast<StateMachine*>(w->*access_member(S15WorkerSupplyTag()));
    return "," + num(outer->getCurrentStateID()) + "," + num(inner->getCurrentStateID()) + "," +
           num(ai->getDozerAIInterface()->getCurrentTask()) + "," +
           num(o->testWeaponSetFlag(WEAPONSET_MINE_CLEARING_DETAIL) ? 1 : 0);
}

static std::string house_text(Object* o) {
    if (!o) return "gone";
    std::string s = fx(o->getBodyModule()->getHealth()) + "," + fx(o->getConstructionPercent()) + ",";
    const ObjectStatusMaskType status = o->getStatusBits();
    for (int b = 0; b < OBJECT_STATUS_COUNT; ++b)
        if (status.test(b)) s += num(b) + ".";
    return s + "," + num(static_cast<int>(o->getBuilderID()));
}

static std::string dock_text(Object* o) {
    if (!o) return "gone";
    uint32_t unused = 0;
    std::string s;
    for (BehaviorModule** m = o->getBehaviorModules(); m && *m; ++m) {
        if (SupplyWarehouseDockUpdate* w = dynamic_cast<SupplyWarehouseDockUpdate*>(*m))
            s += num(w->getBoxesStored()) + ",";
        if ((*m)->getDockUpdateInterface()) {
            UpdateModule* update = static_cast<UpdateModule*>(*m);
            s += hex64(fnv(oracle_wp51::World::snapshot_save_hex(update, &unused)));
        }
    }
    return s;
}

static std::string supply_text(Object* o) {
    if (!o) return "gone";
    SupplyTruckAIInterface* truck = o->getAI()->getSupplyTruckAIInterface();
    return num(truck->getNumberBoxes()) + "," + num(truck->isCurrentlyFerryingSupplies() ? 1 : 0) + "," +
           num(static_cast<int>(truck->getPreferredDockID())) + worker_text(o);
}

// --- the transport trace ------------------------------------------------------

static const char* const kS15Weapons =
    "Weapon S15_Gun\n  PrimaryDamage = 2.0\n  PrimaryDamageRadius = 0.0\n  AttackRange = 110.0\n"
    "  DamageType = SMALL_ARMS\n  DeathType = NORMAL\n  WeaponSpeed = 999999.0\n"
    "  DelayBetweenShots = 400\n  ClipSize = 0\nEnd\n";

enum { T_OPEN, T_SHUT, T_RIFLE, T_TURRET, T_TARGET };
static const char* const kS15T[] = {"S15_Open", "S15_Shut", "S15_Rifle", "S15_Turret", "S15_Target"};

static std::string s15_transport_ini() {
    auto unit = [](const char* name, const char* kind_of, const char* loco, int health, const std::string& more) {
        return std::string("Object ") + name + "\n  KindOf = PRELOAD SELECTABLE " + kind_of +
               "\n  Geometry = CYLINDER\n  GeometryMajorRadius = 5\n  GeometryMinorRadius = 5\n"
               "  GeometryHeight = 8\n  GeometryIsSmall = Yes\n  VisionRange = 90\n"
               "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = " +
               std::to_string(health) + ".0\n    InitialHealth = " + std::to_string(health) +
               ".0\n  End\n  Behavior = PhysicsBehavior ModuleTag_Physics\n    Mass = 5\n  End\n" +
               more + (*loco ? std::string("  Locomotor = SET_NORMAL ") + loco + "\n" : std::string()) + "End\n";
    };
    auto transport = [&](const char* name, const char* fire) {
        return unit(name, "VEHICLE TRANSPORT", "S9_Treads", 500,
                    std::string("  Behavior = TransportAIUpdate ModuleTag_AI\n  End\n"
                                "  Behavior = TransportContain ModuleTag_Contain\n    Slots = 6\n"
                                "    PassengersAllowedToFire = ") +
                        fire + "\n    AllowInsideKindOf = INFANTRY PORTABLE_STRUCTURE\n  End\n");
    };
    const std::string armed =
        "  TransportSlotCount = 1\n  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n"
        "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY S15_Gun\n  End\n";
    return transport("S15_Open", "Yes") + transport("S15_Shut", "No") +
           unit("S15_Rifle", "INFANTRY", "S9_Legs", 100, armed) +
           unit("S15_Turret", "PORTABLE_STRUCTURE", "S9_Legs", 100, armed) +
           unit("S15_Target", "VEHICLE", "", 4000, "");
}

static int transport_trace(oracle_wp51::World& w, const char* path,
                           const std::function<std::string(const std::string&)>& escape) {
    w.load_ini(kS15Weapons);
    w.load_ini(s15_transport_ini());
    const std::string tmp = std::string(path) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    const int kScenarios = 12;
    const int kFrames = 90;
    std::fprintf(out, "{\"vector_count\":%d,\"cells\":%d,\"locomotors\":\"%s\",\"weapons\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kCells, escape(locomotors_ini()).c_str(), escape(kS15Weapons).c_str(),
                 escape(s15_transport_ini()).c_str());
    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 100 + pick(3000);
        const UnsignedInt seed = 1 + pick(1000000000);
        g_terrain->cliff.assign(kCells * kCells, '0');
        const int riders = 2 + static_cast<int>(pick(3));
        std::vector<Spawn> spawns;
        spawns.push_back({scenario % 4 == 3 ? T_SHUT : T_OPEN, 1, 100.0f + between(-10.0f, 10.0f),
                          150.0f + between(-20.0f, 20.0f), between(-3.14f, 3.14f)});
        for (int i = 0; i < riders; ++i)
            spawns.push_back({i == 1 && scenario % 2 ? T_TURRET : T_RIFLE, 1, 30.0f + 20.0f * i, 40.0f,
                              between(-3.14f, 3.14f)});
        // In range of the passengers in most scenes.
        spawns.push_back({T_TARGET, 2, (scenario % 5 == 4 ? 290.0f : 170.0f) + between(-10.0f, 10.0f),
                          150.0f + between(-30.0f, 30.0f), between(-3.14f, 3.14f)});

        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000 + 100 * scenario));
        Pathfinder* pf = TheAI->pathfinder();
        pf->reset();
        PathfindCellInfo::allocateCellInfos();
        pf->newMap();
        ThePartitionManager->revealMapForPlayerPermanently(1);
        ThePartitionManager->revealMapForPlayerPermanently(2);

        g_ids.clear();
        std::ostringstream spawn_text;
        for (size_t i = 0; i < spawns.size(); ++i) {
            const Spawn& s = spawns[i];
            const ThingTemplate* tt = TheThingFactory->findTemplate(kS15T[s.kind]);
            if (!tt) return 3;
            Object* o = TheThingFactory->newObject(tt, s.team == 1 ? w.team_a : w.team_b);
            Coord3D p = at(s.x, s.y);
            o->setOrientation(s.angle);
            o->setPosition(&p);
            g_ids.push_back(o->getID());
            spawn_text << (i ? ";" : "") << s.kind << "," << s.team << "," << c3(p) << "," << fx(s.angle);
        }
        Object* transport = TheGameLogic->findObjectByID(g_ids[0]);
        for (int i = 1; i <= riders; ++i)
            transport->getContain()->addToContain(TheGameLogic->findObjectByID(g_ids[i]));
        const int units = static_cast<int>(g_ids.size());
        const int target = units - 1;
        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"riders\":%d,\"spawns\":\"%s\"}",
                     first_row ? "" : ",\n", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     riders, spawn_text.str().c_str());
        first_row = false;

        std::vector<std::string> last(units);
        for (int f = 0; f < kFrames; ++f) {
            std::vector<std::string> ops;
            transport = TheGameLogic->findObjectByID(g_ids[0]);
            Object* victim = TheGameLogic->findObjectByID(g_ids[target]);
            // A disabled passenger: it only matters for a portable structure.
            if (f > 2 && pick(14) == 0) {
                const int who = 1 + static_cast<int>(pick(riders));
                const int type = static_cast<int>(pick(4));
                static const DisabledType kTypes[] = {DISABLED_HACKED, DISABLED_EMP, DISABLED_SUBDUED,
                                                      DISABLED_PARALYZED};
                Object* rider = TheGameLogic->findObjectByID(g_ids[who]);
                const UnsignedInt until = TheGameLogic->getFrame() + 5 + pick(20);
                if (rider) {
                    rider->setDisabledUntil(kTypes[type], until);
                    ops.push_back(num(who) + ",9," + num(type) + "," + num(until - frame));
                }
            }
            int what = -1;
            if (f == 3) what = scenario % 3;
            else if (f > 3 && pick(7) == 0) what = static_cast<int>(pick(5));
            if (what >= 0 && transport && victim) {
                const CommandSourceType source =
                    f == 3 ? CMD_FROM_PLAYER
                           : (pick(4) == 0 ? CMD_FROM_AI : (pick(3) == 0 ? CMD_FROM_SCRIPT : CMD_FROM_PLAYER));
                const int shots = pick(4) == 0 ? 1 + static_cast<int>(pick(3)) : NO_MAX_SHOTS_LIMIT;
                Coord3D goal = at(120.0f + between(0.0f, 80.0f), 150.0f + between(-60.0f, 60.0f));
                AIUpdateInterface* ai = transport->getAI();
                if (what == 0) ai->aiAttackObject(victim, shots, source);
                else if (what == 1) ai->aiForceAttackObject(victim, shots, source);
                else if (what == 2) ai->aiAttackPosition(&goal, shots, source);
                else if (what == 3) ai->aiMoveToPosition(&goal, source);
                else ai->aiIdle(source);
                ops.push_back("0," + num(what) + "," + num(static_cast<int>(source)) + "," + num(shots) + "," +
                              c3(goal));
            }
            TheGameLogic->update();
            std::string ops_text;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            Object* left = TheGameLogic->findObjectByID(g_ids[target]);
            std::ostringstream row;
            row << "{\"s\":" << scenario << ",\"f\":" << f << ",\"ops\":\"" << ops_text << "\",\"health\":\""
                << (left ? fx(left->getBodyModule()->getHealth()) : std::string("gone")) << "\",\"seed\":\""
                << hex32(GetGameLogicRandomSeedCRC()) << "\",\"u\":\"";
            for (int i = 0; i < units; ++i) {
                const std::string now = observe(i);
                row << (i ? "~" : "") << (now == last[i] ? std::string("=") : now);
                last[i] = now;
            }
            row << "\"}";
            std::fprintf(out, ",\n%s", row.str().c_str());
        }
        std::fflush(out);

        for (ObjectID id : g_ids)
            if (Object* o = TheGameLogic->findObjectByID(id)) TheGameLogic->destroyObject(o);
        w.flush_destroy_list();
        pf->processPathfindQueue();
        pf->processPathfindQueue();
        ThePartitionManager->update();
        if (TheGameLogic->getFirstObject()) return 4;
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return std::rename(tmp.c_str(), path) == 0 ? 0 : 1;
}

static std::string s15_hack_ini() {
    auto hacker = [](const char* name, const char* variation, const char* cash) {
        return std::string("Object ") + name +
               "\n  KindOf = PRELOAD SELECTABLE INFANTRY\n  TransportSlotCount = 1\n  Geometry = CYLINDER\n"
               "  GeometryMajorRadius = 5\n  GeometryMinorRadius = 5\n  GeometryHeight = 8\n"
               "  GeometryIsSmall = Yes\n  VisionRange = 90\n  IsTrainable = Yes\n"
               "  ExperienceRequired = 0 6 14 24\n  ExperienceValue = 1 1 1 1\n"
               "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n"
               "  Behavior = PhysicsBehavior ModuleTag_Physics\n    Mass = 5\n  End\n"
               "  Behavior = HackInternetAIUpdate ModuleTag_AI\n    UnpackTime = 700\n    PackTime = 500\n"
               "    PackUnpackVariationFactor = " + variation +
               "\n    CashUpdateDelay = 400\n    CashUpdateDelayFast = 200\n" + cash +
               "  End\n  Locomotor = SET_NORMAL S9_Legs\nEnd\n";
    };
    return hacker("S15_HackA", "0.0",
                  "    RegularCashAmount = 5\n    VeteranCashAmount = 6\n    EliteCashAmount = 8\n"
                  "    HeroicCashAmount = 10\n    XpPerCashUpdate = 1\n") +
           // Missing entries fall through to the next lower level.
           hacker("S15_HackB", "0.5",
                  "    RegularCashAmount = 4\n    EliteCashAmount = 9\n    XpPerCashUpdate = 2\n") +
           hacker("S15_HackC", "1.5", "    XpPerCashUpdate = 3\n") +
           "Object S15_Plain\n  KindOf = PRELOAD SELECTABLE INFANTRY\n  TransportSlotCount = 1\n"
           "  Geometry = CYLINDER\n"
           "  GeometryMajorRadius = 5\n  GeometryMinorRadius = 5\n  GeometryHeight = 8\n  GeometryIsSmall = Yes\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n"
           "  Behavior = PhysicsBehavior ModuleTag_Physics\n    Mass = 5\n  End\n"
           "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL S9_Legs\nEnd\n" +
           s15_structure("S15_Net", "FS_INTERNET_CENTER",
                         "  Behavior = InternetHackContain ModuleTag_Contain\n    Slots = 8\n"
                         "    AllowInsideKindOf = INFANTRY\n  End\n");
}

enum { H_A, H_B, H_C, H_PLAIN, H_NET };
static const char* const kS15H[] = {"S15_HackA", "S15_HackB", "S15_HackC", "S15_Plain", "S15_Net"};

static std::string hack_text(Object* o) {
    if (!o) return "gone";
    const ExperienceTracker* xp = o->getExperienceTracker();
    return num(o->getAI()->isIdle() ? 1 : 0) + "," + num(xp->getCurrentExperience()) + "," +
           num(static_cast<int>(xp->getVeterancyLevel())) + "," + num(o->getContainedBy() ? 1 : 0);
}

static int hack_trace(oracle_wp51::World& w, const char* path,
                      const std::function<std::string(const std::string&)>& escape) {
    w.load_ini(s15_hack_ini());
    const std::string tmp = std::string(path) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    const int kScenarios = 16;
    const int kFrames = 360;
    std::fprintf(out, "{\"vector_count\":%d,\"cells\":%d,\"locomotors\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kCells, escape(locomotors_ini()).c_str(), escape(s15_hack_ini()).c_str());
    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 100 + pick(3000);
        const UnsignedInt seed = 1 + pick(1000000000);
        g_terrain->cliff.assign(kCells * kCells, '0');
        const int side = 1 + static_cast<int>(pick(2));
        const int count = 1 + scenario % 4;
        std::vector<Spawn> spawns;
        spawns.push_back({H_NET, side, 220.0f + between(-10.0f, 10.0f), 160.0f + between(-20.0f, 20.0f), 0.0f});
        for (int i = 0; i < count; ++i)
            spawns.push_back({i == 3 ? H_PLAIN : (scenario + i) % 3, side, 60.0f + 25.0f * i,
                              90.0f + between(-20.0f, 20.0f), between(-3.14f, 3.14f)});

        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000 + 100 * scenario));
        Pathfinder* pf = TheAI->pathfinder();
        pf->reset();
        PathfindCellInfo::allocateCellInfos();
        pf->newMap();
        ThePartitionManager->revealMapForPlayerPermanently(1);
        ThePartitionManager->revealMapForPlayerPermanently(2);

        g_ids.clear();
        std::ostringstream spawn_text;
        for (size_t i = 0; i < spawns.size(); ++i) {
            const Spawn& s = spawns[i];
            const ThingTemplate* tt = TheThingFactory->findTemplate(kS15H[s.kind]);
            if (!tt) return 3;
            Object* o = TheThingFactory->newObject(tt, s.team == 1 ? w.team_a : w.team_b);
            Coord3D p = at(s.x, s.y);
            o->setOrientation(s.angle);
            o->setPosition(&p);
            if (s.kind == H_NET) pf->addObjectToPathfindMap(o);
            g_ids.push_back(o->getID());
            spawn_text << (i ? ";" : "") << s.kind << "," << s.team << "," << c3(p) << "," << fx(s.angle);
        }
        const int units = static_cast<int>(g_ids.size());
        // Some scenes start with their hackers inside.
        const int inside_count = scenario % 4 == 2 ? count : (scenario % 4 == 3 ? count / 2 : 0);
        for (int i = 1; i <= inside_count; ++i)
            TheGameLogic->findObjectByID(g_ids[0])->getContain()->addToContain(
                TheGameLogic->findObjectByID(g_ids[i]));
        Player* player = ThePlayerList->getNthPlayer(side);
        const UnsignedInt money = player->getMoney()->countMoney();
        const Int earned = player->getScoreKeeper()->getTotalMoneyEarned();
        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"side\":%d,\"inside\":%d,\"spawns\":\"%s\"}",
                     first_row ? "" : ",\n", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     side, inside_count, spawn_text.str().c_str());
        first_row = false;

        std::vector<std::string> last(units);
        for (int f = 0; f < kFrames; ++f) {
            std::vector<std::string> ops;
            for (int u = 1; u < units; ++u) {
                Object* o = TheGameLogic->findObjectByID(g_ids[u]);
                Object* net = TheGameLogic->findObjectByID(g_ids[0]);
                if (!o) continue;
                int what = -1;
                if (f == 2 && u > inside_count) what = 0;
                else if (f > 2 && pick(45) == 0) what = static_cast<int>(pick(9));
                if (what < 0) continue;
                const CommandSourceType source =
                    f == 2 || pick(3) == 0 ? CMD_FROM_PLAYER : (pick(2) ? CMD_FROM_AI : CMD_FROM_SCRIPT);
                Coord3D goal = at(60.0f + between(0.0f, 100.0f), 150.0f + between(-60.0f, 60.0f));
                UnsignedInt extra = 0;
                if (what == 0) o->getAI()->aiHackInternet(source);
                else if (what == 1) o->getAI()->aiIdle(source);
                else if (what == 2) o->getAI()->aiMoveToPosition(&goal, source);
                else if (what == 3) {
                    if (!o->getContainedBy()) continue;
                    o->getAI()->aiExit(o->getContainedBy(), source);
                } else if (what == 4) {
                    if (!net || o->getContainedBy()) continue;
                    o->getAI()->aiEnter(net, source);
                } else if (what == 5) {
                    extra = TheGameLogic->getFrame() + 10 + pick(40);
                    o->setDisabledUntil(DISABLED_HACKED, extra);
                    extra -= frame;
                } else if (what == 6) {
                    extra = 1 + pick(6);
                    o->getExperienceTracker()->addExperiencePoints(static_cast<Int>(extra));
                } else if (what == 7) {
                    std::vector<Coord3D> points;
                    points.push_back(goal);
                    points.push_back(at(100.0f + between(0.0f, 60.0f), 220.0f + between(-30.0f, 30.0f)));
                    const std::string text = c3(points[0]) + "," + c3(points[1]);
                    o->getAI()->aiFollowPath(&points, nullptr, source);
                    ops.push_back(num(u) + ",7," + num(static_cast<int>(source)) + ",0," + text);
                    continue;
                } else {
                    extra = static_cast<UnsignedInt>(pick(3)) + 1;
                    o->getAI()->aiAttackPosition(&goal, static_cast<Int>(extra), source);
                }
                ops.push_back(num(u) + "," + num(what) + "," + num(static_cast<int>(source)) + "," +
                              num(static_cast<int>(extra)) + "," + c3(goal));
            }
            TheGameLogic->update();
            std::string ops_text, hack;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            for (int i = 1; i < units; ++i)
                hack += (i > 1 ? ";" : "") + hack_text(TheGameLogic->findObjectByID(g_ids[i]));
            std::ostringstream row;
            row << "{\"s\":" << scenario << ",\"f\":" << f << ",\"ops\":\"" << ops_text << "\",\"money\":"
                << (player->getMoney()->countMoney() - money)
                << ",\"earned\":" << (player->getScoreKeeper()->getTotalMoneyEarned() - earned) << ",\"seed\":\""
                << hex32(GetGameLogicRandomSeedCRC()) << "\",\"hack\":\"" << hack << "\",\"u\":\"";
            for (int i = 1; i < units; ++i) {
                const std::string now = observe(i);
                row << (i > 1 ? "~" : "") << (now == last[i] ? std::string("=") : now);
                last[i] = now;
            }
            row << "\"}";
            std::fprintf(out, ",\n%s", row.str().c_str());
        }
        std::fflush(out);

        for (ObjectID id : g_ids)
            if (Object* o = TheGameLogic->findObjectByID(id)) {
                if (!o->getAI()) pf->removeObjectFromPathfindMap(o);
                TheGameLogic->destroyObject(o);
            }
        w.flush_destroy_list();
        pf->processPathfindQueue();
        pf->processPathfindQueue();
        ThePartitionManager->update();
        if (TheGameLogic->getFirstObject()) return 4;
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return std::rename(tmp.c_str(), path) == 0 ? 0 : 1;
}

// --- the chinook trace --------------------------------------------------------

enum { C_BIG, C_SMALL, C_ONE, C_CENTER, C_HOME, C_CHINOOK, C_RANGER, C_TARGET };
static const char* const kS15C[] = {"S15_Big",     "S15_Small",   "S15_One",    "S15_Center", "S15_Home",
                                    "S17_Chinook", "S17_Ranger",  "S17_Target"};

static std::string s17_locomotor_ini() {
    return "Locomotor S17_Heli\n  Surfaces = AIR\n  Appearance = HOVER\n  Speed = 90\n  TurnRate = 180\n"
           "  Acceleration = 60\n  Braking = 60\n  MinSpeed = 0\n  Lift = 1800\n  PreferredHeight = 40\n"
           "  AllowAirborneMotiveForce = Yes\n  ZAxisBehavior = SURFACE_RELATIVE_HEIGHT\nEnd\n"
           "Locomotor S17_Taxi\n  Surfaces = AIR\n  Appearance = HOVER\n  Speed = 20\n  TurnRate = 180\n"
           "  Acceleration = 30\n  Braking = 30\n  MinSpeed = 0\nEnd\n";
}

static std::string s17_objects_ini() {
    return "Object S17_Chinook\n  KindOf = PRELOAD SELECTABLE VEHICLE HARVESTER AIRCRAFT CAN_ATTACK TRANSPORT\n"
           "  Geometry = CYLINDER\n  GeometryMajorRadius = 9\n  GeometryMinorRadius = 9\n  GeometryHeight = 10\n"
           "  GeometryIsSmall = Yes\n  VisionRange = 90\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 300.0\n    InitialHealth = 300.0\n  End\n"
           "  Behavior = ChinookAIUpdate ModuleTag_AI\n    MaxBoxes = 4\n    SupplyWarehouseActionDelay = 300\n"
           "    SupplyCenterActionDelay = 200\n    SupplyWarehouseScanDistance = 220\n"
           "    UpgradedSupplyBoost = 60\n    MinDropHeight = 40\n  End\n"
           "  Behavior = TransportContain ModuleTag_Contain\n    Slots = 4\n    PassengersAllowedToFire = Yes\n"
           "    AllowInsideKindOf = INFANTRY\n  End\n"
           "  Behavior = PhysicsBehavior ModuleTag_Physics\n    Mass = 50\n  End\n"
           "  Locomotor = SET_NORMAL S17_Heli\n  Locomotor = SET_TAXIING S17_Taxi\nEnd\n"
           "Object S17_Ranger\n  KindOf = PRELOAD SELECTABLE INFANTRY CAN_ATTACK\n  Geometry = CYLINDER\n"
           "  GeometryMajorRadius = 3\n  GeometryMinorRadius = 3\n  GeometryHeight = 6\n"
           "  GeometryIsSmall = Yes\n  VisionRange = 90\n  TransportSlotCount = 1\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n"
           "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n"
           "  Behavior = PhysicsBehavior ModuleTag_Physics\n    Mass = 5\n  End\n"
           "  Locomotor = SET_NORMAL S9_Legs\nEnd\n"
           "Object S17_Target\n  KindOf = PRELOAD SELECTABLE STRUCTURE IMMOBILE\n  Geometry = BOX\n"
           "  GeometryMajorRadius = 14\n  GeometryMinorRadius = 14\n  GeometryHeight = 25\n"
           "  GeometryIsSmall = No\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 1000.0\n    InitialHealth = 1000.0\n  End\n"
           "End\n";
}

/// Boxes, ferrying, preferred dock, flight status, a held back order, the
/// original position, riders; for a passenger what holds it.
static std::string chinook_text(Object* o) {
    if (!o) return "gone";
    AIUpdateInterface* ai = o->getAI();
    SupplyTruckAIInterface* truck = ai->getSupplyTruckAIInterface();
    if (!truck) return num(o->getContainedBy() ? static_cast<int>(o->getContainedBy()->getID()) : 0);
    ChinookAIUpdate* c = static_cast<ChinookAIUpdate*>(ai);
    return supply_text(o) + "," + num(c->*access_member(S17FlightTag())) + "," +
           num(c->*access_member(S17PendingTag()) ? 1 : 0) + "," + c3(c->*access_member(S17OriginTag())) +
           "," + num(static_cast<int>(o->getContain()->getContainCount())) + "," +
           num(c->isIdle() ? 1 : 0) + "," + num(c->isAvailableForSupplying() ? 1 : 0) + "," +
           num(static_cast<int>(o->getDisabledFlags().test(DISABLED_HELD)));
}

static int chinook_trace(oracle_wp51::World& w, const char* path,
                         const std::function<std::string(const std::string&)>& escape) {
    w.load_ini(s17_locomotor_ini());
    w.load_ini(s17_objects_ini());
    w.load_ini("Upgrade Upgrade_AmericaSupplyLines\n  Type = PLAYER\nEnd\n");
    const std::string tmp = std::string(path) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    const int kScenarios = 24;
    const int kFrames = 600;
    const std::string locomotors = locomotors_ini() + s17_locomotor_ini();
    const std::string objects = s15_objects_ini() + s17_objects_ini();
    std::fprintf(out, "{\"vector_count\":%d,\"cells\":%d,\"locomotors\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kCells, escape(locomotors).c_str(), escape(objects).c_str());

    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        // 0..7 gather, 8..17 carry and unload, 18..23 drop and attack.
        const int kind_of_scene = scenario < 8 ? 0 : (scenario < 18 ? 1 : 2);
        const UnsignedInt frame = 100 + pick(3000);
        const UnsignedInt seed = 1 + pick(1000000000);
        g_terrain->cliff.assign(kCells * kCells, '0');

        std::vector<Spawn> spawns;
        const int side = 1 + static_cast<int>(pick(2));
        spawns.push_back({static_cast<int>(pick(3)), 0, 60.0f + between(-10.0f, 10.0f),
                          80.0f + between(-20.0f, 20.0f), 0.0f});
        spawns.push_back({C_CENTER, side, 230.0f + between(-15.0f, 15.0f), 110.0f + between(-30.0f, 30.0f), 0.0f});
        spawns.push_back({C_TARGET, 3 - side, 80.0f + between(-15.0f, 15.0f), 250.0f + between(-15.0f, 15.0f), 0.0f});
        const int target = 2;
        const int structures = static_cast<int>(spawns.size());
        const int helis = 1 + scenario % 3;
        for (int i = 0; i < helis; ++i)
            spawns.push_back({C_CHINOOK, side, 130.0f + 35.0f * i + between(-5.0f, 5.0f),
                              150.0f + between(-30.0f, 30.0f), between(-3.14f, 3.14f)});
        const int riders = kind_of_scene == 0 ? (scenario % 4 == 3 ? 1 : 0) : 2 + scenario % 3;
        for (int i = 0; i < riders; ++i)
            spawns.push_back({C_RANGER, side, 120.0f + 14.0f * i + between(-3.0f, 3.0f),
                              200.0f + between(-10.0f, 10.0f), between(-3.14f, 3.14f)});
        const bool lines = scenario % 4 >= 2;

        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000 + 100 * scenario));
        Pathfinder* pf = TheAI->pathfinder();
        pf->reset();
        PathfindCellInfo::allocateCellInfos();
        pf->newMap();

        g_ids.clear();
        std::ostringstream spawn_text;
        for (size_t i = 0; i < spawns.size(); ++i) {
            const Spawn& s = spawns[i];
            const ThingTemplate* tt = TheThingFactory->findTemplate(kS15C[s.kind]);
            if (!tt) return 3;
            Team* team = s.team == 0 ? ThePlayerList->getNeutralPlayer()->getDefaultTeam()
                                     : (s.team == 1 ? w.team_a : w.team_b);
            Object* o = TheThingFactory->newObject(tt, team, ObjectStatusMaskType());
            Coord3D p = at(s.x, s.y);
            o->setOrientation(s.angle);
            o->setPosition(&p);
            if (static_cast<int>(i) < structures) pf->addObjectToPathfindMap(o);
            for (BehaviorModule** m = o->getBehaviorModules(); m && *m; ++m)
                if (CreateModuleInterface* create = (*m)->getCreate()) create->onBuildComplete();
            g_ids.push_back(o->getID());
            spawn_text << (i ? ";" : "") << s.kind << "," << s.team << "," << c3(p) << "," << fx(s.angle);
        }
        const int units = static_cast<int>(g_ids.size());
        Player* player = ThePlayerList->getNthPlayer(side);
        const UnsignedInt money = player->getMoney()->countMoney();
        const UpgradeTemplate* supply_lines = TheUpgradeCenter->findUpgrade("Upgrade_AmericaSupplyLines");
        if (lines) player->addUpgrade(supply_lines, UPGRADE_STATUS_COMPLETE);

        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"side\":%d,\"structures\":%d,\"spawns\":\"%s\",\"lines\":%d}",
                     first_row ? "" : ",\n", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     side, structures, spawn_text.str().c_str(), lines ? 1 : 0);
        first_row = false;

        std::vector<std::string> last(units);
        for (int f = 0; f < kFrames; ++f) {
            std::vector<std::string> ops;
            for (int u = structures; u < units; ++u) {
                Object* o = TheGameLogic->findObjectByID(g_ids[u]);
                if (!o) continue;
                const bool heli = o->getAI()->getSupplyTruckAIInterface() != nullptr;
                const int first_heli = structures;
                int what = -1;
                if (heli) {
                    if (kind_of_scene == 0) {
                        if (f == 1) what = pick(3) == 0 ? 1 : 0;
                        else if (f > 60 && pick(260) == 0) what = static_cast<int>(pick(4));
                    } else if (kind_of_scene == 1) {
                        if (f > 100 && pick(110) == 0) {
                            const int any[] = {2, 3, 4, 4, 5, 5, 6, 0, 3};
                            what = any[pick(9)];
                        }
                    } else {
                        if (f > 90 && pick(130) == 0) {
                            const int any[] = {2, 3, 8, 8, 10, 4, 3};
                            what = any[pick(7)];
                        }
                    }
                } else if (!o->getContainedBy()) {
                    if (f == 2 || (f > 40 && pick(150) == 0)) what = 7;
                } else if (f > 60 && pick(500) == 0) {
                    what = 9;
                }
                if (what < 0) continue;
                int other = -1;
                Coord3D goal = at(80.0f + between(0.0f, 160.0f), 150.0f + between(-70.0f, 70.0f));
                AIUpdateInterface* ai = o->getAI();
                if (what == 0) {
                    ai->getSupplyTruckAIInterface()->setForceWantingState(TRUE);
                } else if (what == 1) {
                    other = static_cast<int>(pick(2));
                    Object* dock = TheGameLogic->findObjectByID(g_ids[other]);
                    if (!dock) continue;
                    ai->aiDock(dock, CMD_FROM_PLAYER);
                } else if (what == 2) {
                    ai->aiIdle(CMD_FROM_PLAYER);
                } else if (what == 3) {
                    ai->aiMoveToPosition(&goal, CMD_FROM_PLAYER);
                } else if (what == 4) {
                    ai->aiEvacuate(FALSE, CMD_FROM_PLAYER);
                } else if (what == 5) {
                    ai->aiMoveToAndEvacuate(&goal, CMD_FROM_PLAYER);
                } else if (what == 6) {
                    ai->aiMoveToAndEvacuateAndExit(&goal, CMD_FROM_PLAYER);
                } else if (what == 7 || what == 9) {
                    other = first_heli + static_cast<int>(pick(helis));
                    Object* heli_object = what == 7 ? TheGameLogic->findObjectByID(g_ids[other]) : o->getContainedBy();
                    if (!heli_object) continue;
                    if (what == 7) ai->aiEnter(heli_object, CMD_FROM_PLAYER);
                    else ai->aiExit(heli_object, CMD_FROM_PLAYER);
                } else if (what == 8) {
                    // Onto the ground, or (by a script) into the enemy's building.
                    Object* house = pick(2) ? TheGameLogic->findObjectByID(g_ids[target]) : nullptr;
                    if (house) other = target;
                    ai->aiCombatDrop(house, goal, CMD_FROM_SCRIPT);
                } else {
                    Object* victim = TheGameLogic->findObjectByID(g_ids[target]);
                    if (!victim) continue;
                    other = target;
                    ai->aiAttackObject(victim, 999, CMD_FROM_PLAYER);
                }
                ops.push_back(num(u) + "," + num(what) + "," + num(other) + "," + c3(goal));
            }
            TheGameLogic->update();
            std::string ops_text;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            std::string docks, state;
            for (int i = 0; i < 2; ++i)
                docks += (i ? ";" : "") + dock_text(TheGameLogic->findObjectByID(g_ids[i]));
            for (int i = structures; i < units; ++i)
                state += (i > structures ? ";" : "") + chinook_text(TheGameLogic->findObjectByID(g_ids[i]));
            std::ostringstream row;
            row << "{\"s\":" << scenario << ",\"f\":" << f << ",\"ops\":\"" << ops_text << "\",\"money\":"
                << (player->getMoney()->countMoney() - money) << ",\"seed\":\"" << hex32(GetGameLogicRandomSeedCRC())
                << "\",\"map\":\"" << cells_digest() << "\",\"state\":\"" << state << "\",\"docks\":\"" << docks
                << "\",\"u\":\"";
            for (int i = structures; i < units; ++i) {
                const std::string now = observe(i);
                row << (i > structures ? "~" : "") << (now == last[i] ? std::string("=") : now);
                last[i] = now;
            }
            row << "\"}";
            std::fprintf(out, ",\n%s", row.str().c_str());
        }
        std::fflush(out);
        if (lines) player->removeUpgrade(supply_lines);

        // Riders first, so a transport dies empty.
        for (int i = units - 1; i >= 0; --i)
            if (Object* o = TheGameLogic->findObjectByID(g_ids[i])) {
                if (o->getContainedBy()) o->getContainedBy()->getContain()->removeFromContain(o);
                if (!o->getAI()) pf->removeObjectFromPathfindMap(o);
                TheGameLogic->destroyObject(o);
            }
        w.flush_destroy_list();
        pf->processPathfindQueue();
        pf->processPathfindQueue();
        ThePartitionManager->update();
        if (TheGameLogic->getFirstObject()) return 4;
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return std::rename(tmp.c_str(), path) == 0 ? 0 : 1;
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_s15_supply_gather <out.json> [worker]\n");
        return 2;
    }
    const bool workers = argc > 2 && std::strcmp(argv[2], "worker") == 0;
    g_state = workers ? 0x53313557u : 0x53313541u;
    oracle_wp51::World w;
    TheFramePacer = new FramePacer;
    TheCommandList = NEW CommandList;
    TheCommandList->init();
    TheRecorder = new RecorderClass;
    TheRecorder->init();
    S10Terrain* terrain = new S10Terrain;
    g_terrain = terrain;
    TheTerrainLogic = terrain;
    TheTerrainLogic->init();
    TheWritableGlobalData->m_gravity = -1.0f;
    TheWritableGlobalData->m_partitionCellSize = 20.0f;
    TheWritableGlobalData->m_baseValuePerSupplyBox = 75;
    ThePartitionManager = NEW PartitionManager;
    ThePartitionManager->init();
    TheActionManager = NEW ActionManager;
    if (workers) {
        // Without them a house is never finished.
        TheWritableGlobalData->m_MaxLowEnergyProductionSpeed = 0.8f;
        TheWritableGlobalData->m_MinLowEnergyProductionSpeed = 0.5f;
        TheWritableGlobalData->m_LowEnergyPenaltyModifier = 0.4f;
    }
    const_cast<TAiData*>(TheAI->getAiData())->m_forceIdleFramesCount = 45;
    w.load_ini(locomotors_ini());
    const std::string objects = s15_objects_ini() + (workers ? s15_worker_ini() : std::string());
    w.load_ini(objects);
    if (workers) w.load_ini("Upgrade Upgrade_GLAWorkerShoes\n  Type = PLAYER\nEnd\n");
    w.init_with_neutral_player();
    TheGameLogic->setDrawIconUI(FALSE);
    // Both are computer players: a human's shrouded dock would be refused.
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_COMPUTER, FALSE);
    ThePlayerList->getNthPlayer(2)->setPlayerType(PLAYER_COMPUTER, FALSE);

    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };
    if (argc > 2 && std::strcmp(argv[2], "hack") == 0) {
        g_state = 0x53313548u;
        return hack_trace(w, argv[1], escape);
    }
    if (argc > 2 && std::strcmp(argv[2], "chinook") == 0) {
        g_state = 0x53313743u;
        return chinook_trace(w, argv[1], escape);
    }
    if (argc > 2 && std::strcmp(argv[2], "transport") == 0) {
        g_state = 0x53313554u;
        return transport_trace(w, argv[1], escape);
    }
    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;

    const int kScenarios = workers ? 16 : 12;
    const int kFrames = workers ? 600 : 520;
    std::fprintf(out, "{\"vector_count\":%d,\"cells\":%d,\"locomotors\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kCells, escape(locomotors_ini()).c_str(), escape(objects).c_str());

    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 100 + pick(3000);
        const UnsignedInt seed = 1 + pick(1000000000);
        g_terrain->cliff.assign(kCells * kCells, '0');

        // kind, team (0 neutral, 1 and 2 the players), place.
        std::vector<Spawn> spawns;
        const int side = 1 + static_cast<int>(pick(2));
        const int first = scenario % 3 == 0 ? O_SMALL : static_cast<int>(pick(3));
        spawns.push_back({first, 0, 60.0f + between(-10.0f, 10.0f), 80.0f + between(-20.0f, 20.0f), 0.0f});
        if (scenario % 2 == 0)
            spawns.push_back({static_cast<int>(pick(3)), 0, 70.0f + between(-10.0f, 10.0f),
                              240.0f + between(-20.0f, 20.0f), 0.0f});
        spawns.push_back({O_CENTER, side, 230.0f + between(-15.0f, 15.0f), 110.0f + between(-30.0f, 30.0f), 0.0f});
        if (chance(50))
            spawns.push_back({O_HOME, side, 240.0f + between(-15.0f, 15.0f), 250.0f + between(-20.0f, 20.0f), 0.0f});
        // The house of the worker trace: 0 whole, 1 damaged, 2 unfinished.
        const int house_mode = workers ? scenario % 3 : 0;
        int house = -1;
        float damage = 0.0f;
        if (workers) {
            house = static_cast<int>(spawns.size());
            spawns.push_back({O_HOUSE, side, 150.0f + between(-20.0f, 20.0f), 60.0f + between(-10.0f, 10.0f),
                              between(-3.14f, 3.14f)});
            if (house_mode == 1) damage = between(20.0f, 150.0f);
        }
        const int structures = static_cast<int>(spawns.size());
        const int trucks = workers ? 1 + scenario % 3 : 1 + scenario % 4;
        for (int i = 0; i < trucks; ++i) {
            const int kind = !workers ? (pick(3) ? O_TRUCK : O_LORRY)
                                      : (i == 2 && scenario % 2 ? O_TRUCK : O_WORKER);
            spawns.push_back({kind, side, 130.0f + 20.0f * i + between(-5.0f, 5.0f),
                              150.0f + between(-30.0f, 30.0f), between(-3.14f, 3.14f)});
        }
        const bool shoes = workers && scenario % 4 >= 2;

        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        // A range of its own: the reference keeps dead docks in the player lists,
        // where a reused id would bring an earlier scene's dock back.
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000 + 100 * scenario));
        Pathfinder* pf = TheAI->pathfinder();
        pf->reset();
        PathfindCellInfo::allocateCellInfos();
        pf->newMap();
        if (workers) {
            // No house of a side is fogged for it, which the port cannot answer.
            ThePartitionManager->revealMapForPlayerPermanently(1);
            ThePartitionManager->revealMapForPlayerPermanently(2);
        }

        g_ids.clear();
        std::ostringstream spawn_text;
        for (size_t i = 0; i < spawns.size(); ++i) {
            const Spawn& s = spawns[i];
            const ThingTemplate* tt = TheThingFactory->findTemplate(kS15[s.kind]);
            if (!tt) return 3;
            Team* team = s.team == 0 ? ThePlayerList->getNeutralPlayer()->getDefaultTeam()
                                     : (s.team == 1 ? w.team_a : w.team_b);
            const bool unbuilt = s.kind == O_HOUSE && house_mode == 2;
            ObjectStatusMaskType status;
            if (unbuilt) status.set(OBJECT_STATUS_UNDER_CONSTRUCTION);
            Object* o = TheThingFactory->newObject(tt, team, status);
            Coord3D p = at(s.x, s.y);
            o->setOrientation(s.angle);
            o->setPosition(&p);
            if (static_cast<int>(i) < structures) pf->addObjectToPathfindMap(o);
            for (BehaviorModule** m = o->getBehaviorModules(); m && *m; ++m)
                if (CreateModuleInterface* create = (*m)->getCreate()) create->onBuildComplete();
            if (unbuilt) {
                // As `DozerAIUpdate::construct` leaves a building it ordered.
                o->setConstructionPercent(0.0f);
                BodyModuleInterface* body = o->getBodyModule();
                body->internalChangeHealth(-body->getHealth() + 1.0f);
                o->clearAndSetModelConditionFlags(
                    MAKE_MODELCONDITION_MASK2(MODELCONDITION_PARTIALLY_CONSTRUCTED,
                                              MODELCONDITION_ACTIVELY_BEING_CONSTRUCTED),
                    MAKE_MODELCONDITION_MASK(MODELCONDITION_AWAITING_CONSTRUCTION));
            } else if (s.kind == O_HOUSE && house_mode == 1) {
                o->getBodyModule()->internalChangeHealth(-damage);
            }
            g_ids.push_back(o->getID());
            spawn_text << (i ? ";" : "") << s.kind << "," << s.team << "," << c3(p) << "," << fx(s.angle);
        }
        const int units = static_cast<int>(g_ids.size());
        Player* player = ThePlayerList->getNthPlayer(side);
        const UnsignedInt money = player->getMoney()->countMoney();
        const UpgradeTemplate* shoe = workers ? TheUpgradeCenter->findUpgrade("Upgrade_GLAWorkerShoes") : nullptr;
        if (shoes) player->addUpgrade(shoe, UPGRADE_STATUS_COMPLETE);

        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"side\":%d,\"structures\":%d,\"spawns\":\"%s\"",
                     first_row ? "" : ",\n", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     side, structures, spawn_text.str().c_str());
        if (workers)
            std::fprintf(out, ",\"house\":%d,\"mode\":%d,\"damage\":\"%s\",\"shoes\":%d", house, house_mode,
                         fx(damage).c_str(), shoes ? 1 : 0);
        std::fprintf(out, "}");
        first_row = false;

        std::vector<std::string> last(units);
        for (int f = 0; f < kFrames; ++f) {
            std::vector<std::string> ops;
            for (int u = structures; u < units; ++u) {
                Object* o = TheGameLogic->findObjectByID(g_ids[u]);
                if (!o) continue;
                int what = -1;
                const bool builder = o->getAI()->getWorkerAIInterface() != nullptr;
                if (f == 1) what = pick(3) == 0 ? 1 : 0;
                else if (!workers && f > 40 && pick(400) == 0) what = static_cast<int>(pick(4));
                else if (workers && f > 40 && pick(220) == 0) what = static_cast<int>(pick(builder ? 6 : 4));
                // Every second worker scene calls its first worker to the house.
                if (workers && builder && scenario % 2 == 1 && u == structures && f == 90 + 15 * scenario) what = 4;
                if (what < 0) continue;
                int target = -1;
                Object* h = workers ? TheGameLogic->findObjectByID(g_ids[house]) : nullptr;
                if (what == 4) {
                    if (!h) continue;
                    if (h->testStatus(OBJECT_STATUS_UNDER_CONSTRUCTION))
                        o->getAI()->aiResumeConstruction(h, CMD_FROM_PLAYER);
                    else
                        o->getAI()->aiRepair(h, CMD_FROM_PLAYER);
                    target = house;
                } else if (what == 5) {
                    // Damage for a worker to find on its own, or to be sent to.
                    if (!h || h->testStatus(OBJECT_STATUS_UNDER_CONSTRUCTION)) continue;
                    h->getBodyModule()->internalChangeHealth(-40.0f);
                    target = house;
                } else if (what == 0) {
                    o->getAI()->getSupplyTruckAIInterface()->setForceWantingState(TRUE);
                } else if (what == 1) {
                    target = static_cast<int>(pick(structures));
                    Object* dock = TheGameLogic->findObjectByID(g_ids[target]);
                    if (!dock) continue;
                    o->getAI()->aiDock(dock, CMD_FROM_PLAYER);
                } else if (what == 2) {
                    o->getAI()->aiIdle(CMD_FROM_PLAYER);
                } else {
                    const Coord3D goal = at(100.0f + between(0.0f, 120.0f), 150.0f + between(-60.0f, 60.0f));
                    o->getAI()->aiMoveToPosition(&goal, CMD_FROM_PLAYER);
                    ops.push_back(num(u) + ",3,-1," + c3(goal));
                    continue;
                }
                ops.push_back(num(u) + "," + num(what) + "," + num(target));
            }
            TheGameLogic->update();
            std::string ops_text;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            std::string docks, supplies;
            for (int i = 0; i < structures; ++i)
                docks += (i ? ";" : "") + (i == house ? house_text(TheGameLogic->findObjectByID(g_ids[i]))
                                                      : dock_text(TheGameLogic->findObjectByID(g_ids[i])));
            for (int i = structures; i < units; ++i)
                supplies += (i > structures ? ";" : "") + supply_text(TheGameLogic->findObjectByID(g_ids[i]));
            std::ostringstream row;
            row << "{\"s\":" << scenario << ",\"f\":" << f << ",\"ops\":\"" << ops_text << "\",\"money\":"
                << (player->getMoney()->countMoney() - money) << ",\"seed\":\"" << hex32(GetGameLogicRandomSeedCRC())
                << "\",\"map\":\"" << cells_digest() << "\",\"supply\":\"" << supplies << "\",\"docks\":\"" << docks
                << "\",\"u\":\"";
            for (int i = structures; i < units; ++i) {
                const std::string now = observe(i);
                row << (i > structures ? "~" : "") << (now == last[i] ? std::string("=") : now);
                last[i] = now;
            }
            row << "\"}";
            std::fprintf(out, ",\n%s", row.str().c_str());
        }
        std::fflush(out);
        if (shoes) player->removeUpgrade(shoe);

        for (ObjectID id : g_ids)
            if (Object* o = TheGameLogic->findObjectByID(id)) {
                if (!o->getAI()) pf->removeObjectFromPathfindMap(o);
                TheGameLogic->destroyObject(o);
            }
        w.flush_destroy_list();
        pf->processPathfindQueue();
        pf->processPathfindQueue();
        ThePartitionManager->update();
        if (TheGameLogic->getFirstObject()) return 4;
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return std::rename(tmp.c_str(), argv[1]) == 0 ? 0 : 1;
}
