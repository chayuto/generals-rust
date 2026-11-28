// SPDX-License-Identifier: GPL-3.0-or-later
// Golden trace vectors for the enter, exit and instant exit states, then the face,
// wait, move-and-evacuate and move-and-delete states (AI plan slice S11): the unmodified reference AIStates.cpp states, entered by real orders on the
// real pathfind map and stepped by the real GameLogic::update, with the real
// contain modules.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s11_container_states.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S11_ContainerStates.json
//
// The fixture, observation, searches and tape are those of
// gen_s10_movement_states.cpp, included here with its main renamed. Replaced by a
// state that records its calls: every state of another slice. What ActionManager
// answers is recorded: canEnterObject (the real answer, now and then refused) and
// getCanAttackObject (random).
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a ActionManager.cpp.o __ZN13ActionManager14canEnterObjectEPK6ObjectS2_17CommandSourceType12CanEnterType
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a ActionManager.cpp.o __ZN13ActionManager18getCanAttackObjectEPK6ObjectS2_17CommandSourceType16AbleToAttackType
//
// Not covered: garrisons, tunnels and caves, the combat drop, a container with an
// AI that is not free to exit, loading a save.

#define main s10_main
#include "gen_s10_movement_states.cpp"
#undef main

#include "Common/ActionManager.h"
#include "GameLogic/Module/ContainModule.h"

static int g_refuse = 0;

Bool real_can_enter(ActionManager*, const Object*, const Object*, CommandSourceType, CanEnterType) __asm__(
    "_oracle_real__ZN13ActionManager14canEnterObjectEPK6ObjectS2_17CommandSourceType12CanEnterType");
Bool ActionManager::canEnterObject(const Object* obj, const Object* target, CommandSourceType source,
                                   CanEnterType mode) {
    Bool result = real_can_enter(this, obj, target, source, mode);
    if (chance(g_refuse)) result = FALSE;
    tape("A," + num(mode == CHECK_CAPACITY ? 3 : 2) + "," + who(obj) + "," + who(target) + "," +
         num(static_cast<int>(source)) + "=" + num(result ? 1 : 0));
    return result;
}

CanAttackResult ActionManager::getCanAttackObject(const Object* obj, const Object* target, CommandSourceType source,
                                                  AbleToAttackType) {
    const int r = static_cast<int>(pick(4));
    const CanAttackResult result = r == 0   ? ATTACKRESULT_NOT_POSSIBLE
                                   : r == 1 ? ATTACKRESULT_INVALID_SHOT
                                   : r == 2 ? ATTACKRESULT_POSSIBLE_AFTER_MOVING
                                            : ATTACKRESULT_POSSIBLE;
    tape("A,4," + who(obj) + "," + who(target) + "," + num(static_cast<int>(source)) + "=" + num(r >= 2 ? 1 : 0));
    return result;
}

static void replace_for_containers(AIUpdateInterface* ai) {
    AIStateMachine* machine = ai->*access_member(MachineTag());
    StateMap& states = machine->*access_member(StateMapTag());
    for (auto& entry : states) {
        switch (entry.first) {
        case AI_IDLE:
        case AI_DEAD:
        case AI_BUSY:
        case AI_MOVE_TO:
        case AI_MOVE_OUT_OF_THE_WAY:
        case AI_MOVE_AND_TIGHTEN:
        case AI_FOLLOW_PATH:
        case AI_FOLLOW_EXITPRODUCTION_PATH:
        case AI_ENTER:
        case AI_EXIT:
        case AI_EXIT_INSTANTLY:
        case AI_FACE_OBJECT:
        case AI_FACE_POSITION:
        case AI_WAIT:
        case AI_MOVE_AND_EVACUATE:
        case AI_MOVE_AND_EVACUATE_AND_EXIT:
        case AI_MOVE_AND_DELETE:
            break;
        case AI_ATTACK_MOVE_TO: {
            StateMachine* sub = static_cast<AIAttackMoveToState*>(entry.second)->*access_member(SubMachineTag());
            for (auto& inner : sub->*access_member(StateMapTag()))
                if (inner.first != AI_IDLE) replace_state(sub, inner, true);
            break;
        }
        default:
            replace_state(machine, entry, false);
        }
    }
}

// --- fixture ----------------------------------------------------------------

static std::string holder_ini(const char* name, const char* kind_of, const char* geometry, bool mobile,
                              const char* contain) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n" << geometry
      << "  GeometryHeight = 8\n  GeometryIsSmall = No\n  VisionRange = 100\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 400\n    InitialHealth = 400\n  End\n"
      << "  Behavior = " << contain << "  End\n";
    if (mobile) {
        s << "  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n"
          << "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n"
          << "  Locomotor = SET_NORMAL S9_Wheels\n";
    }
    s << "End\n";
    return s.str();
}

static std::string container_objects_ini() {
    const char* round = "  Geometry = CYLINDER\n  GeometryMajorRadius = 9\n";
    const char* wide = "  Geometry = CYLINDER\n  GeometryMajorRadius = 17\n";
    const char* box = "  Geometry = BOX\n  GeometryMajorRadius = 18\n  GeometryMinorRadius = 11\n";
    return objects_ini() +
           object_ini("S11_Man", "PRELOAD SELECTABLE INFANTRY", "S9_Legs", 3, true,
                      "  TransportSlotCount = 1\n") +
           object_ini("S11_Team", "PRELOAD SELECTABLE INFANTRY", "S9_Legs", 4, true,
                      "  TransportSlotCount = 2\n") +
           holder_ini("S11_Apc", "PRELOAD SELECTABLE VEHICLE", round, true,
                      "TransportContain ModuleTag_Hold\n    Slots = 4\n    AllowInsideKindOf = INFANTRY\n"
                      "    NumberOfExitPaths = 1\n    DoorOpenTime = 300\n") +
           holder_ini("S11_Bus", "PRELOAD SELECTABLE VEHICLE", wide, true,
                      "TransportContain ModuleTag_Hold\n    Slots = 3\n    AllowInsideKindOf = INFANTRY\n"
                      "    NumberOfExitPaths = 0\n    ExitDelay = 500\n") +
           holder_ini("S11_Hall", "PRELOAD STRUCTURE IMMOBILE", box, false,
                      "OpenContain ModuleTag_Hold\n    ContainMax = 3\n    AllowInsideKindOf = INFANTRY\n"
                      "    NumberOfExitPaths = 1\n") +
           holder_ini("S11_Hut", "PRELOAD STRUCTURE IMMOBILE", wide, false,
                      "OpenContain ModuleTag_Hold\n    ContainMax = 2\n    NumberOfExitPaths = 3\n"
                      "    DoorOpenTime = 200\n");
}

static const char* const kHolderTemplates[] = {"S11_Man", "S11_Team", "S11_Apc", "S11_Bus", "S11_Hall", "S11_Hut"};
enum { H_MAN, H_TEAM, H_APC, H_BUS, H_HALL, H_HUT };

static BehaviorModule* contain_module(Object* o) {
    for (BehaviorModule** m = o->getBehaviorModules(); *m; ++m)
        if ((*m)->getContain()) return *m;
    return nullptr;
}

// "<holder>,<held>[,<passenger>..][,<contain save digest>]" per object.
static std::string contain_text(int i) {
    Object* o = unit(i);
    if (!o) return "gone";
    std::string s = who(o->getContainedBy()) + "," + num(o->isDisabledByType(DISABLED_HELD) ? 1 : 0);
    if (BehaviorModule* module = contain_module(o)) {
        for (Object* rider : *module->getContain()->getContainedItemsList()) s += "," + who(rider);
        uint32_t unused = 0;
        s += "," + hex64(fnv(oracle_wp51::World::snapshot_save_hex(module, &unused)));
    }
    return s;
}

// --- operations -------------------------------------------------------------

static void s11_order(int u, const char* name, AICommandType type, bool player, int target) {
    op_order(u, name, type, player, target, {});
}

static void container_op(int men, int holders, int total) {
    const int man = static_cast<int>(pick(men));
    const int holder = men + static_cast<int>(pick(holders));
    Object* o = unit(man);
    Object* h = unit(holder);
    if (!o || !h) return;
    const bool player = chance(55);
    const uint32_t r = pick(100);
    if (r < 38) {
        s11_order(man, "enter", AICMD_ENTER, player, chance(92) ? holder : static_cast<int>(pick(total)));
    } else if (r < 50) {
        s11_order(man, "out", AICMD_EXIT, player, chance(50) ? -1 : holder);
    } else if (r < 57) {
        s11_order(man, "outnow", AICMD_EXIT_INSTANTLY, player, chance(50) ? -1 : holder);
    } else if (r < 66) {
        s11_order(holder, "evac", AICMD_EVACUATE, player, -1);
    } else if (r < 70) {
        s11_order(holder, "evacnow", AICMD_EVACUATE_INSTANTLY, player, -1);
    } else if (r < 80) {
        // The container drives off, perhaps with someone on the way to it.
        if (h->getAI()) op_order(holder, "move", AICMD_MOVE_TO_POSITION, player, -1, {some_point(h)});
    } else if (r < 85) {
        s11_order(man, "idle", AICMD_IDLE, player, -1);
    } else if (r < 90) {
        op_order(man, "move", AICMD_MOVE_TO_POSITION, player, -1, {some_point(o)});
    } else if (r < 95) {
        s11_order(holder, "idle", AICMD_IDLE, player, -1);
    } else {
        if (o->getContainedBy()) return;
        // Next to the container.
        const Coord3D p = at(inside(h->getPosition()->x + between(-22.0f, 22.0f)),
                             inside(h->getPosition()->y + between(-22.0f, 22.0f)));
        const float angle = between(-3.14f, 3.14f);
        g_ops.push_back("pos " + num(man) + " " + c3(p) + " " + fx(angle));
        o->setPosition(&p);
        o->setOrientation(angle);
    }
}

// The scenes after the boarding ones. A wait is entered by setting the state: no
// order does it.
static void errand_op(int men, int holders, int total) {
    const int man = static_cast<int>(pick(men));
    const int holder = men + static_cast<int>(pick(holders));
    const int any = static_cast<int>(pick(total));
    Object* o = unit(any);
    Object* h = unit(holder);
    const bool player = chance(55);
    const uint32_t r = pick(100);
    if (r < 18) {
        const int target = chance(90) ? static_cast<int>(pick(total)) : -1;
        s11_order(any, "face", AICMD_FACE_OBJECT, player, target);
    } else if (r < 32) {
        if (o) op_order(any, "facepos", AICMD_FACE_POSITION, player, -1, {some_point(o)});
    } else if (r < 38) {
        if (!o || !o->getAI()) return;
        AIStateMachine* machine = o->getAI()->*access_member(MachineTag());
        g_ops.push_back("wait " + num(any));
        machine->clear();
        machine->setState(AI_WAIT);
    } else if (r < 52) {
        if (h && h->getAI())
            op_order(holder, "mevac", AICMD_MOVE_TO_POSITION_AND_EVACUATE, player, -1, {some_point(h)});
    } else if (r < 58) {
        if (h && h->getAI())
            op_order(holder, "mevacx", AICMD_MOVE_TO_POSITION_AND_EVACUATE_AND_EXIT, player, -1, {some_point(h)});
    } else if (r < 82) {
        s11_order(man, "enter", AICMD_ENTER, player, holder);
    } else if (r < 88) {
        s11_order(any, "idle", AICMD_IDLE, player, -1);
    } else if (o) {
        op_order(any, "move", AICMD_MOVE_TO_POSITION, player, -1, {some_point(o)});
    }
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_s11_container_states <out.json>\n");
        return 2;
    }
    g_state = 0x53313143u;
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
    ThePartitionManager = NEW PartitionManager;
    ThePartitionManager->init();
    TheActionManager = NEW ActionManager;
    const_cast<TAiData*>(TheAI->getAiData())->m_forceIdleFramesCount = 45;
    w.load_ini(locomotors_ini());
    w.load_ini(container_objects_ini());
    w.init_with_neutral_player();
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_HUMAN, FALSE);
    ThePlayerList->getNthPlayer(2)->setPlayerType(PLAYER_COMPUTER, FALSE);

    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };

    const int kScenarios = 75;
    const int kErrandFrom = 50;
    const int kFrames = 140;
    std::fprintf(out, "{\"vector_count\":%d,\"cells\":%d,\"locomotors\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kCells, escape(locomotors_ini()).c_str(), escape(container_objects_ini()).c_str());

    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = scenario % 9 == 0 ? 1 : 100 + pick(3000);
        const UnsignedInt seed = 1 + pick(1000000000);
        g_refuse = scenario % 3 == 0 ? 12 : 0;
        std::string& cliff = g_terrain->cliff;
        cliff.assign(kCells * kCells, '0');
        g_pen = false;
        if (chance(25))
            blob(cliff, 4 + static_cast<int>(pick(24)), 4 + static_cast<int>(pick(24)), 1 + pick(3), 1 + pick(3));

        // The men first, then the containers around the middle.
        std::vector<Spawn> spawns;
        const int men = 3 + static_cast<int>(pick(4));
        const int holders = 1 + static_cast<int>(pick(3));
        const int home = chance(70) ? 0 : 1;
        for (int i = 0; i < men; ++i) {
            const int team = chance(75) ? home : 1 - home;
            const int kind = chance(75) ? H_MAN : H_TEAM;
            const float x = 100.0f + between(-55.0f, 55.0f);
            const float y = 100.0f + between(-55.0f, 55.0f);
            spawns.push_back({kind, team, x, y, between(-3.14f, 3.14f)});
        }
        for (int i = 0; i < holders; ++i) {
            static const int kKinds[] = {H_APC, H_APC, H_BUS, H_HALL, H_HUT};
            const int team = chance(85) ? home : 1 - home;
            const float x = 60.0f + 55.0f * i + between(-8.0f, 8.0f);
            const float y = 100.0f + between(-40.0f, 40.0f);
            spawns.push_back({kKinds[(scenario + i * 2) % 5], team, x, y, between(-3.14f, 3.14f)});
        }

        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));
        Pathfinder* pf = TheAI->pathfinder();
        pf->reset();
        PathfindCellInfo::allocateCellInfos();
        pf->newMap();

        g_ids.clear();
        g_ops.clear();
        g_tape.clear();
        std::ostringstream spawn_text;
        for (size_t i = 0; i < spawns.size(); ++i) {
            const Spawn& s = spawns[i];
            const ThingTemplate* tt = TheThingFactory->findTemplate(kHolderTemplates[s.kind]);
            if (!tt) return 3;
            Object* o = TheThingFactory->newObject(tt, s.team ? w.team_b : w.team_a);
            if (o->getAI()) replace_for_containers(o->getAI());
            Coord3D p = at(s.x, s.y);
            o->setOrientation(s.angle);
            o->setPosition(&p);
            g_ids.push_back(o->getID());
            spawn_text << (i ? ";" : "") << s.kind << "," << s.team << "," << c3(p) << "," << fx(s.angle);
        }
        const int units = static_cast<int>(g_ids.size());

        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"spawns\":\"%s\",\"cliff\":\"%s\",\"tape\":\"%s\"}",
                     first_row ? "" : ",\n", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     spawn_text.str().c_str(), cliff.c_str(), g_tape.c_str());
        first_row = false;

        std::vector<std::string> last(units);
        for (int f = 0; f < kFrames; ++f) {
            g_ops.clear();
            g_tape.clear();
            if (f == 1) {
                for (int u = 0; u < men; ++u) {
                    if (!chance(85)) continue;
                    const bool player = chance(55);
                    s11_order(u, "enter", AICMD_ENTER, player, men + static_cast<int>(pick(holders)));
                }
            } else if (f > 1 && chance(14)) {
                for (int n = 1 + static_cast<int>(pick(2)); n > 0; --n) {
                    if (scenario < kErrandFrom) container_op(men, holders, units);
                    else errand_op(men, holders, units);
                }
            }
            TheGameLogic->update();
            std::string ops_text;
            for (size_t k = 0; k < g_ops.size(); ++k) ops_text += (k ? ";" : "") + g_ops[k];
            std::string inside_text;
            for (int i = 0; i < units; ++i) inside_text += (i ? ";" : "") + contain_text(i);
            std::ostringstream row;
            row << "{\"s\":" << scenario << ",\"f\":" << f << ",\"ops\":\"" << ops_text << "\",\"tape\":\"" << g_tape
                << "\",\"seed\":\"" << hex32(GetGameLogicRandomSeedCRC()) << "\",\"map\":\"" << cells_digest()
                << "\",\"in\":\"" << inside_text << "\",\"u\":\"";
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
    return std::rename(tmp.c_str(), argv[1]) == 0 ? 0 : 1;
}
