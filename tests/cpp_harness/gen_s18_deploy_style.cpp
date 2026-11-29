// SPDX-License-Identifier: GPL-3.0-or-later
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
// Trace of DeployStyleAIUpdate (PKT-319) on the unmodified reference: units
// that deploy to attack and pack to move, with and without turrets, under
// random orders and attack priority sets against targets that move and die,
// the game stepped by TheGameLogic->update(). All data is synthetic.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s18_deploy_style.cpp -o /tmp/gen
//   (also --opt O0, --opt O2, --opt O2 --sanitize; outputs byte-identical)
//   SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy /tmp/gen docs/golden_vectors/S18_DeployStyle.json
//
// The fixture helpers (terrain, number text) are those of
// gen_s10_movement_states.cpp, included here with its main renamed. The
// searches and mood targets are the reference's own. No module state is
// replaced.
//
// Not covered: the sounds, the drawable's animation frame (manual animations),
// loading a save, a build with RETAIL_COMPATIBLE_CRC.
#define main s10_main
#include "gen_s10_movement_states.cpp"
#undef main
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"
#include "GameLogic/Weapon.h"

static const int kScenes = 20;
static const int kFrames = 360;

static std::string d_weapons() {
    return "Weapon S18D_Cannon\n  PrimaryDamage = 4.0\n  PrimaryDamageRadius = 0\n  AttackRange = 90.0\n"
           "  DamageType = EXPLOSION\n  WeaponSpeed = 999999\n  DelayBetweenShots = 400\n  ClipSize = 0\nEnd\n"
           "Weapon S18D_Siege\n  PrimaryDamage = 9.0\n  PrimaryDamageRadius = 8\n  AttackRange = 140.0\n"
           "  MinimumAttackRange = 30\n  DamageType = EXPLOSION\n  WeaponSpeed = 999999\n"
           "  DelayBetweenShots = 900\n  ClipSize = 0\nEnd\n";
}

static std::string d_unit(const char* name, const char* kind, int health, int radius, const std::string& extra) {
    std::ostringstream u;
    u << "Object " << name << "\n  KindOf = " << kind << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = " << radius << "\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
      << "  VisionRange = 170\n  Body = ActiveBody ModuleTag_Body\n    MaxHealth = " << health
      << ".0\n    InitialHealth = " << health << ".0\n  End\n" << extra << "End\n";
    return u.str();
}

static std::string d_mobile(const std::string& ai) {
    return "  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n" + ai +
           "  Locomotor = SET_NORMAL S9_Treads\n";
}

static std::string d_deployer(const char* name, const std::string& data, const char* weapon) {
    return d_unit(name, "PRELOAD SELECTABLE VEHICLE", 400, 7,
                  d_mobile("  Behavior = DeployStyleAIUpdate ModuleTag_AI\n" + data + "  End\n") +
                      "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY " + weapon + "\n  End\n");
}

static const char* const kDeployers[] = {"S18D_Nuke", "S18D_Gun", "S18D_Manual", "S18D_Instant", "S18D_Wait",
                                         "S18D_Slow"};

static std::string d_objects() {
    std::string s;
    const std::string mood = "    AutoAcquireEnemiesWhenIdle = Yes\n    MoodAttackCheckRate = 500\n";
    s += d_deployer("S18D_Nuke",
                    "    UnpackTime = 1000\n    PackTime = 800\n    TurretsFunctionOnlyWhenDeployed = Yes\n"
                    "    TurretsMustCenterBeforePacking = Yes\n    Turret\n      TurretTurnRate = 90\n"
                    "      ControlledWeaponSlots = PRIMARY\n      InitiallyDisabled = Yes\n"
                    "      RecenterTime = 400\n    End\n" + mood,
                    "S18D_Siege");
    s += d_deployer("S18D_Gun",
                    "    UnpackTime = 600\n    PackTime = 1500\n    Turret\n      TurretTurnRate = 150\n"
                    "      ControlledWeaponSlots = PRIMARY\n      RecenterTime = 300\n    End\n" + mood,
                    "S18D_Cannon");
    s += d_deployer("S18D_Manual",
                    "    UnpackTime = 700\n    PackTime = 500\n    ManualDeployAnimations = Yes\n" + mood,
                    "S18D_Cannon");
    s += d_deployer("S18D_Instant", mood, "S18D_Cannon");
    // The turret is on a slot without a weapon: no turret for the weapon.
    s += d_deployer("S18D_Wait",
                    "    UnpackTime = 1300\n    PackTime = 300\n    TurretsFunctionOnlyWhenDeployed = Yes\n"
                    "    TurretsMustCenterBeforePacking = Yes\n    Turret\n      TurretTurnRate = 60\n"
                    "      ControlledWeaponSlots = SECONDARY\n    End\n",
                    "S18D_Cannon");
    s += d_deployer("S18D_Slow",
                    "    UnpackTime = 1500\n    PackTime = 1600\n    TurretsMustCenterBeforePacking = Yes\n"
                    "    Turret\n      TurretTurnRate = 30\n      ControlledWeaponSlots = PRIMARY\n    End\n",
                    "S18D_Siege");
    const std::string plain = "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n";
    s += d_unit("S18D_Truck", "PRELOAD SELECTABLE VEHICLE", 150, 6, d_mobile(plain));
    s += d_unit("S18D_Man", "PRELOAD SELECTABLE INFANTRY", 60, 3, d_mobile(plain));
    s += d_unit("S18D_Silo", "PRELOAD STRUCTURE IMMOBILE", 3000, 9, "");
    return s;
}

static const char* const kTargets[] = {"S18D_Truck", "S18D_Man", "S18D_Silo"};

// One script-made attack priority set.
static std::string make_set() {
    TheScriptEngine->reset();
    const auto run = [](ScriptAction::ScriptActionType type, const char* thing, int value) {
        ScriptAction* a = newInstance(ScriptAction)(type);
        a->getParameter(0)->friend_setString("PrioD");
        if (thing) {
            a->getParameter(1)->friend_setString(thing);
            a->getParameter(2)->friend_setInt(value);
        } else {
            a->getParameter(1)->friend_setInt(value);
        }
        TheScriptEngine->friend_executeAction(a);
        deleteInstance(a);
    };
    run(ScriptAction::SET_DEFAULT_ATTACK_PRIORITY, nullptr, static_cast<int>(pick(4)));
    for (const char* name : kTargets) run(ScriptAction::SET_ATTACK_PRIORITY_THING, name, static_cast<int>(pick(8)));
    const AttackPriorityInfo* info = TheScriptEngine->getAttackInfo("PrioD");
    std::string text;
    for (const char* name : kTargets)
        text += (text.empty() ? "" : ",") + num(info->getPriority(TheThingFactory->findTemplate(name)));
    return text;
}

static bool is_deployer(Object* o) {
    for (const char* name : kDeployers)
        if (o->getTemplate()->getName() == name) return true;
    return false;
}

static std::string module_save(Object* o, uint32_t* crc) {
    UpdateModule* update = static_cast<AIUpdateInterface*>(o->getAI());
    *crc = oracle_wp51::World::snapshot_crc(update);
    std::string save = oracle_wp51::World::snapshot_save_hex(update);
    // `Path::xfer` writes an uninitialized word before its last byte; zero it.
    if (Path* path = o->getAI()->getPath()) {
        const std::string bytes = oracle_wp51::World::snapshot_save_hex(path);
        const size_t at_path = save.find(bytes.substr(0, bytes.size() - 10));
        if (at_path == std::string::npos) std::abort();
        for (size_t k = at_path + bytes.size() - 10; k < at_path + bytes.size() - 2; ++k) save[k] = '0';
    }
    return save;
}

static std::string d_object(Object* o, std::map<int, size_t>& save_sizes, int frame) {
    const Coord3D* p = o->getPosition();
    std::string status;
    const ObjectStatusMaskType bits = o->getStatusBits();
    for (int b = 0; b < OBJECT_STATUS_COUNT; ++b)
        if (bits.test(b)) status += num(b) + ".";
    std::string line = num(static_cast<int>(o->getID())) + "," + o->getTemplate()->getName().str() + "," +
                       c3(*p) + "," + fx(o->getOrientation()) + "," + fx(o->getBodyModule()->getHealth()) + "," +
                       status + "," + num(o->isEffectivelyDead() ? 1 : 0) + ",";
    if (o->getDrawable()) {
        const ModelConditionFlags& f = o->getDrawable()->getModelConditionFlags();
        line += std::string(f.test(MODELCONDITION_ATTACKING) ? "a" : "-") +
                (f.test(MODELCONDITION_TURRET_ROTATE) ? "t" : "-") + (f.test(MODELCONDITION_MOVING) ? "m" : "-") +
                (f.test(MODELCONDITION_PACKING) ? "p" : "-") + (f.test(MODELCONDITION_UNPACKING) ? "u" : "-") +
                (f.test(MODELCONDITION_DEPLOYED) ? "d" : "-");
    }
    Real angle = 0.0f, pitch = 0.0f;
    if (o->getAI()) o->getAI()->getTurretRotAndPitch(TURRET_MAIN, &angle, &pitch);
    line += "," + fx(angle);
    if (o->getAI() && is_deployer(o) && !o->isEffectivelyDead()) {
        const int id = static_cast<int>(o->getID());
        uint32_t crc = 0;
        const std::string save = module_save(o, &crc);
        // The whole save when its size changes and every 30th frame; always its hash.
        const bool whole = save_sizes[id] != save.size() || frame % 30 == 0;
        save_sizes[id] = save.size();
        line += "," + hex32(crc) + "," + hex64(fnv(save)) + "," + (whole ? save : std::string("-"));
    }
    return line;
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_s18_deploy_style <out.json>\n");
        return 2;
    }
    g_s10_reference_answers = true;
    oracle_wp51::World w;
    TheGameClient = new oracle_wp51::NullGameClient;
    TheFramePacer = new FramePacer;
    TheCommandList = NEW CommandList;
    TheCommandList->init();
    TheRecorder = new RecorderClass;
    TheRecorder->init();
    g_terrain = new S10Terrain;
    TheTerrainLogic = g_terrain;
    TheTerrainLogic->init();
    TheWritableGlobalData->m_gravity = -1.0f;
    TheWritableGlobalData->m_partitionCellSize = 20.0f;
    ThePartitionManager = NEW PartitionManager;
    ThePartitionManager->init();
    const std::string ini = locomotors_ini() + d_weapons() + d_objects();
    w.load_ini(ini);
    w.init_with_neutral_player();
    TheWeaponStore->postProcessLoad();
    TheGameLogic->setDrawIconUI(FALSE);
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_COMPUTER, FALSE);
    ThePlayerList->getNthPlayer(2)->setPlayerType(PLAYER_COMPUTER, FALSE);
    g_state = 0x53313864u;

    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };
    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    std::fprintf(out, "{\"vector_count\":%d,\"cells\":%d,\"ini\":\"%s\",\"vectors\":[\n", kScenes, kCells,
                 escape(ini).c_str());
    bool first_row = true;
    for (int scene = 0; scene < kScenes; ++scene) {
        const UnsignedInt frame = 100 + pick(3000);
        const UnsignedInt seed = 1 + pick(1000000000);
        g_terrain->cliff.assign(kCells * kCells, '0');
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000 + 100 * scene));
        Pathfinder* pf = TheAI->pathfinder();
        pf->reset();
        PathfindCellInfo::allocateCellInfos();
        pf->newMap();
        const std::string priorities = make_set();

        std::string spawn_text;
        std::vector<ObjectID> units;
        auto spawn = [&](const char* name, int team, const Coord3D& p, float angle) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(name),
                                                   team == 1 ? w.team_a : w.team_b);
            o->setOrientation(angle);
            o->setPosition(&p);
            units.push_back(o->getID());
            spawn_text += (spawn_text.empty() ? "" : ";") + std::string(name) + "," + num(team) + "," + c3(p) +
                          "," + fx(angle);
        };
        // Odd scenes have two deployers; every third scene has no enemy that
        // does not move.
        const int deployers = 1 + scene % 2;
        for (int i = 0; i < deployers; ++i)
            spawn(kDeployers[(scene + 3 * i) % 6], 1, at(between(60.0f, 100.0f), 120.0f + 60.0f * i),
                  between(-3.0f, 3.0f));
        const int targets = 2 + static_cast<int>(pick(2));
        for (int i = 0; i < targets; ++i)
            spawn(kTargets[(i == 2 && scene % 3 == 0) ? 1 : (scene / 2 + i) % 3], 2,
                  at(between(170.0f, 290.0f), 60.0f + 80.0f * i + between(0.0f, 30.0f)), between(-3.0f, 3.0f));

        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"prio\":\"%s\",\"spawns\":\"%s\"}",
                     first_row ? "" : ",\n", scene, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     priorities.c_str(), spawn_text.c_str());
        first_row = false;

        std::map<int, size_t> save_sizes;
        std::map<int, std::string> last;
        int next_order = 2;
        for (int f = 0; f < kFrames; ++f) {
            std::vector<std::string> ops;
            std::vector<Object*> mine, theirs;
            for (size_t i = 0; i < units.size(); ++i) {
                Object* o = TheGameLogic->findObjectByID(units[i]);
                if (o && !o->isEffectivelyDead()) (static_cast<int>(i) < deployers ? mine : theirs).push_back(o);
            }
            if (f == next_order && !mine.empty()) {
                // Short gaps reverse a deploy or a pack under way.
                next_order = f + 1 + static_cast<int>(chance(40) ? pick(14) : 10 + pick(70));
                Object* o = mine[pick(static_cast<uint32_t>(mine.size()))];
                AIUpdateInterface* ai = o->getAI();
                Object* enemy = theirs.empty() ? nullptr : theirs[pick(static_cast<uint32_t>(theirs.size()))];
                const std::string id = num(static_cast<int>(o->getID()));
                const int what = static_cast<int>(pick(100));
                Coord3D p = at(between(40.0f, 230.0f), between(60.0f, 260.0f));
                if (what < 26) {
                    ai->aiMoveToPosition(&p, CMD_FROM_PLAYER);
                    ops.push_back("move," + id + "," + c3(p));
                } else if (what < 46 && enemy) {
                    ai->aiAttackObject(enemy, NO_MAX_SHOTS_LIMIT, CMD_FROM_PLAYER);
                    ops.push_back("attack," + id + "," + who(enemy));
                } else if (what < 58) {
                    // Near the unit, in range of its weapon or not.
                    p = *o->getPosition();
                    p.x = inside(p.x + between(-60.0f, 150.0f));
                    p.y = inside(p.y + between(-60.0f, 60.0f));
                    ai->aiAttackPosition(&p, NO_MAX_SHOTS_LIMIT, CMD_FROM_PLAYER);
                    ops.push_back("attackpos," + id + "," + c3(p));
                } else if (what < 70) {
                    ai->aiAttackMoveToPosition(&p, NO_MAX_SHOTS_LIMIT, CMD_FROM_PLAYER);
                    ops.push_back("amove," + id + "," + c3(p));
                } else if (what < 82) {
                    if (chance(50)) p = *o->getPosition();
                    ai->aiGuardPosition(&p, GUARDMODE_NORMAL, CMD_FROM_PLAYER);
                    ops.push_back("guard," + id + "," + c3(p));
                } else if (what < 90) {
                    ai->aiIdle(CMD_FROM_PLAYER);
                    ops.push_back("idle," + id);
                } else {
                    const int set = chance(70) ? 1 : 0;
                    ai->setAttackInfo(set ? TheScriptEngine->getAttackInfo("PrioD") : nullptr);
                    ops.push_back("info," + id + "," + num(set));
                }
            }
            // Targets walk in and out of range, some die.
            if (f > 20 && !theirs.empty() && chance(4)) {
                Object* o = theirs[pick(static_cast<uint32_t>(theirs.size()))];
                if (o->getAI()) {
                    Coord3D p = at(between(90.0f, 300.0f), between(40.0f, 280.0f));
                    o->getAI()->aiMoveToPosition(&p, CMD_FROM_PLAYER);
                    ops.push_back("move," + num(static_cast<int>(o->getID())) + "," + c3(p));
                }
            }
            if (f > 90 && !theirs.empty() && chance(1)) {
                Object* o = theirs[pick(static_cast<uint32_t>(theirs.size()))];
                ops.push_back("kill," + num(static_cast<int>(o->getID())));
                o->kill();
            }
            TheGameLogic->update();
            std::string ops_text, objects_text;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            std::vector<Object*> all;
            for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) all.push_back(o);
            std::sort(all.begin(), all.end(), [](Object* a, Object* b) { return a->getID() < b->getID(); });
            for (size_t k = 0; k < all.size(); ++k) {
                const std::string line = d_object(all[k], save_sizes, f);
                const int id = static_cast<int>(all[k]->getID());
                // A line that did not change is written as the bare id.
                objects_text += (k ? "~" : "") + (last[id] == line ? num(id) : line);
                last[id] = line;
            }
            std::fprintf(out, ",\n{\"s\":%d,\"f\":%d,\"ops\":\"%s\",\"seed\":\"%s\",\"o\":\"%s\"}", scene, f,
                         ops_text.c_str(), hex32(GetGameLogicRandomSeedCRC()).c_str(), objects_text.c_str());
        }
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
            TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    if (std::rename(tmp.c_str(), argv[1]) != 0) return 1;
    return 0;
}
