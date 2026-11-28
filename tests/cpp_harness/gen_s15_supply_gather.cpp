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
#include "GameLogic/Module/DozerAIUpdate.h"
#include "GameLogic/Module/WorkerAIUpdate.h"

#define S15_TAG(Tag, Type, Class, Member)                       \
    struct Tag { using type = Type Class::*; };                \
    template struct MemberAccess<Tag, &Class::Member>;         \
    Tag::type access_member(Tag);
S15_TAG(S15WorkerMachineTag, WorkerStateMachine*, WorkerAIUpdate, m_workerMachine)
S15_TAG(S15WorkerSupplyTag, SupplyTruckStateMachine*, WorkerAIUpdate, m_supplyTruckStateMachine)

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

    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };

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
