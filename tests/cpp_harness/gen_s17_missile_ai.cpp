// SPDX-License-Identifier: GPL-3.0-or-later
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
// Trace of MissileAIUpdate (PKT-340) on the unmodified reference: weapons fired
// with createAndFireTempWeapon, the missiles stepped by TheGameLogic->update().
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s17_missile_ai.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S17_MissileAI.json
//
// The fixture helpers (terrain, observation text) are those of
// gen_s10_movement_states.cpp, included here with its main renamed. No missile
// state is replaced.
//
// Not covered: garrisoned buildings, countermeasures, exhaust particle systems,
// bridges, model bones (headless), loading a save.
#define main s10_main
#include "gen_s10_movement_states.cpp"
#undef main
#include "GameLogic/Module/MissileAIUpdate.h"
#include "GameLogic/Weapon.h"
#include <algorithm>

#define S17_TAG(Tag, Type, Member)                                       \
    struct Tag { using type = Type MissileAIUpdate::*; };                \
    template struct MemberAccess<Tag, &MissileAIUpdate::Member>;         \
    Tag::type access_member(Tag);
S17_TAG(S17State, MissileAIUpdate::MissileStateType, m_state)
S17_TAG(S17Victim, ObjectID, m_victimID)
S17_TAG(S17Fuel, UnsignedInt, m_fuelExpirationDate)
S17_TAG(S17NoTurn, Real, m_noTurnDistLeft)

static std::string s17_loco(const char* name, int speed, int turn, int accel, const char* extra) {
    std::ostringstream s;
    s << "Locomotor " << name << "\n  Surfaces = AIR\n  Appearance = THRUST\n  Speed = " << speed
      << "\n  TurnRate = " << turn << "\n  Acceleration = " << accel
      << "\n  Braking = 0\n  MinSpeed = 60\n  AllowAirborneMotiveForce = Yes\n"
      << "  CloseEnoughDist = 1.0\n  CloseEnoughDist3D = Yes\n" << extra << "End\n";
    return s.str();
}
static std::string s17_locomotors() {
    return s17_loco("S17_Rocket", 150, 540, 900, "  MaxThrustAngle = 45\n") +
           s17_loco("S17_Wobble", 120, 180, 600,
                    "  MaxThrustAngle = 60\n  ThrustRoll = 0.06\n  ThrustWobbleRate = 0.008\n"
                    "  ThrustMinWobble = -0.04\n  ThrustMaxWobble = 0.04\n") +
           s17_loco("S17_Lofted", 180, 360, 600,
                    "  MaxThrustAngle = 30\n  PreferredHeight = 60\n");
}

static std::string s17_missile(const char* name, const char* loco, const char* ai) {
    return std::string("Object ") + name +
           "\n  KindOf = PRELOAD PROJECTILE\n  Geometry = SPHERE\n  GeometryMajorRadius = 2\n"
           "  GeometryHeight = 4\n  GeometryIsSmall = Yes\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n"
           "  Behavior = MissileAIUpdate ModuleTag_AI\n" + ai +
           "  End\n  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 2\n  End\n"
           "  Behavior = DestroyDie ModuleTag_Die\n  End\n"
           "  Locomotor = SET_NORMAL " + loco + "\nEnd\n";
}
static const char* const kS17M[] = {"S17_Homing", "S17_Dumb",   "S17_Speedy", "S17_Burst",
                                    "S17_Glide",  "S17_Lofted", "S17_Killer"};
static const int kKinds = 7;
static std::string s17_unit(const char* name, const char* kind_of, int health, float radius) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = " << radius << "\n  GeometryHeight = 10\n  GeometryIsSmall = No\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = " << health << ".0\n    InitialHealth = "
      << health << ".0\n  End\nEnd\n";
    return s.str();
}
static std::string s17_objects() {
    return s17_missile(kS17M[0], "S17_Rocket", "") +
           s17_missile(kS17M[1], "S17_Wobble",
                       "    TryToFollowTarget = No\n    IgnitionDelay = 200\n    InitialVelocity = 90\n"
                       "    DistanceToTravelBeforeTurning = 40\n    DistanceToTargetForLock = 40\n") +
           s17_missile(kS17M[2], "S17_Rocket",
                       "    UseWeaponSpeed = Yes\n    DistanceScatterWhenJammed = 30\n    KillSelfDelay = 400\n") +
           s17_missile(kS17M[3], "S17_Wobble",
                       "    FuelLifetime = 600\n    DetonateOnNoFuel = Yes\n    InitialVelocity = 60\n") +
           s17_missile(kS17M[4], "S17_Rocket", "    FuelLifetime = 500\n    DistanceToTargetForLock = 0\n") +
           s17_missile(kS17M[5], "S17_Lofted",
                       "    DistanceToTravelBeforeTurning = 60\n    DistanceToTargetBeforeDiving = 120\n"
                       "    InitialVelocity = 120\n    FuelLifetime = 4000\n") +
           s17_missile(kS17M[6], "S17_Rocket",
                       "    DetonateCallsKill = Yes\n    KillSelfDelay = 100\n    IgnitionDelay = 100\n") +
           s17_unit("S17_Launcher", "PRELOAD STRUCTURE IMMOBILE", 500, 8) +
           s17_unit("S17_Tank", "PRELOAD VEHICLE", 4000, 9) +
           s17_unit("S17_Weak", "PRELOAD VEHICLE", 60, 5) +
           s17_unit("S17_Flyer", "PRELOAD VEHICLE AIRCRAFT", 300, 6);
}
static std::string s17_weapons() {
    std::string all;
    for (int k = 0; k < kKinds; ++k) {
        std::ostringstream s;
        s << "Weapon S17_W" << k << "\n  PrimaryDamage = " << (25 + 5 * k)
          << ".0\n  PrimaryDamageRadius = " << (k % 2 ? 15 : 0)
          << ".0\n  AttackRange = 2000.0\n  DamageType = EXPLOSION\n  DeathType = EXPLODED\n"
          << "  WeaponSpeed = " << (k == 2 ? 200 : 999999) << "\n  ProjectileObject = " << kS17M[k]
          << "\n  ProjectileCollidesWith = STRUCTURES ENEMIES\n"
          << (k == 6 || k == 3 ? "  MissileCallsOnDie = Yes\n" : "")
          << "  DelayBetweenShots = 100\n  ClipSize = 0\nEnd\n";
        all += s.str();
    }
    return all;
}

static std::vector<ObjectID> g_s17_units;

static std::string missile_text(Object* o) {
    MissileAIUpdate* m = static_cast<MissileAIUpdate*>(o->getAI());
    const Matrix3D* mtx = o->getTransformMatrix();
    std::string s = num(static_cast<int>(o->getID())) + ",";
    for (int r = 0; r < 3; ++r)
        for (int c = 0; c < 4; ++c) s += fx((*mtx)[r][c]) + ".";
    s += "," + c3(*o->getPosition());
    s += "," + num(static_cast<int>(m->*access_member(S17State())));
    s += "," + num(static_cast<int>(m->*access_member(S17Victim())));
    s += "," + num(static_cast<long long>(m->*access_member(S17Fuel())));
    s += "," + fx(m->*access_member(S17NoTurn()));
    s += "," + fx(o->getBodyModule()->getHealth()) + ",";
    const ObjectStatusMaskType status = o->getStatusBits();
    for (int b = 0; b < OBJECT_STATUS_COUNT; ++b)
        if (status.test(b)) s += num(b) + ".";
    s += "," + num(o->getAI()->isIdle() ? 1 : 0);
    UpdateModule* update = static_cast<UpdateModule*>(static_cast<AIUpdateInterface*>(m));
    std::string save = oracle_wp51::World::snapshot_save_hex(update);
    // `Path::xfer` writes an uninitialized word before its last byte; zero it.
    if (Path* path = o->getAI()->getPath()) {
        const std::string bytes = oracle_wp51::World::snapshot_save_hex(path);
        const size_t at = save.find(bytes.substr(0, bytes.size() - 10));
        if (at == std::string::npos) std::abort();
        for (size_t k = at + bytes.size() - 10; k < at + bytes.size() - 2; ++k) save[k] = '0';
    }
    s += "," + hex64(fnv(save)) + "," + hex32(oracle_wp51::World::snapshot_crc(update)) + "," + save;
    return s;
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_s17_missile_ai <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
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
    w.load_ini(s17_locomotors());
    w.load_ini(s17_objects());
    w.load_ini(s17_weapons());
    w.init_with_neutral_player();
    // Resolves each weapon's `ProjectileObject`.
    TheWeaponStore->postProcessLoad();
    TheGameLogic->setDrawIconUI(FALSE);
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_COMPUTER, FALSE);
    ThePlayerList->getNthPlayer(2)->setPlayerType(PLAYER_COMPUTER, FALSE);
    g_state = 0x53313700u;

    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };
    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    const int kScenarios = 56;
    const int kFrames = 120;
    std::fprintf(out, "{\"vector_count\":%d,\"cells\":%d,\"locomotors\":\"%s\",\"weapons\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kCells, escape(s17_locomotors()).c_str(), escape(s17_weapons()).c_str(),
                 escape(s17_objects()).c_str());
    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const int kind = scenario % kKinds;
        const int how = (scenario / kKinds) % 4;  // object, position, flyer, weak
        const UnsignedInt frame = 100 + pick(3000);
        const UnsignedInt seed = 1 + pick(1000000000);
        g_terrain->cliff.assign(kCells * kCells, '0');
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000 + 100 * scenario));
        Pathfinder* pf = TheAI->pathfinder();
        pf->reset();
        PathfindCellInfo::allocateCellInfos();
        pf->newMap();
        ThePartitionManager->revealMapForPlayerPermanently(1);
        ThePartitionManager->revealMapForPlayerPermanently(2);

        const float tx = between(160.0f, 290.0f);
        const float ty = between(60.0f, 240.0f);
        const float tz = how == 2 ? between(40.0f, 90.0f) : 0.0f;
        const char* target_name = how == 2 ? "S17_Flyer" : (how == 3 ? "S17_Weak" : "S17_Tank");
        std::string spawn_text;
        g_s17_units.clear();
        auto spawn = [&](const char* name, int team, float x, float y, float z, float angle) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(name),
                                                   team == 1 ? w.team_a : w.team_b);
            Coord3D p = at(x, y);
            p.z += z;
            o->setOrientation(angle);
            o->setPosition(&p);
            g_s17_units.push_back(o->getID());
            spawn_text += (spawn_text.empty() ? "" : ";") + std::string(name) + "," + num(team) + "," + c3(p) +
                          "," + fx(angle);
        };
        spawn("S17_Launcher", 1, between(30.0f, 60.0f), between(100.0f, 200.0f), between(0.0f, 20.0f),
              between(-1.0f, 1.0f));
        spawn(target_name, 2, tx, ty, tz, between(-3.14f, 3.14f));
        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"spawns\":\"%s\"}", first_row ? "" : ",\n",
                     scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed), spawn_text.c_str());
        first_row = false;

        const std::string weapon = "S17_W" + std::to_string(kind);
        const WeaponTemplate* tmpl = TheWeaponStore->findWeaponTemplate(weapon.c_str());
        if (!tmpl) return 3;
        for (int f = 0; f < kFrames; ++f) {
            std::vector<std::string> ops;
            Object* launcher = TheGameLogic->findObjectByID(g_s17_units[0]);
            Object* target = TheGameLogic->findObjectByID(g_s17_units[1]);
            // The target drifts, is destroyed, or the missiles are jammed.
            if (target && f > 1 && (how == 2 || scenario % 3 == 0) && pick(3) == 0) {
                Coord3D p = *target->getPosition();
                p.x = inside(p.x + between(-8.0f, 8.0f));
                p.y = inside(p.y + between(-8.0f, 8.0f));
                target->setPosition(&p);
                ops.push_back("move," + c3(p));
            }
            if (target && f > 8 && (scenario % 5 == 1) && pick(25) == 0) {
                TheGameLogic->destroyObject(target);
                ops.push_back("destroy");
            }
            if (f > 4 && (kind == 2 || scenario % 8 == 5) && pick(12) == 0) {
                for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) {
                    if (o->isKindOf(KINDOF_PROJECTILE) && !o->isDestroyed()) {
                        o->getProjectileUpdateInterface()->projectileNowJammed();
                        ops.push_back("jam," + num(static_cast<int>(o->getID())));
                    }
                }
            }
            if (launcher && (f == 1 || (f > 1 && f < 60 && pick(22) == 0))) {
                Object* victim = TheGameLogic->findObjectByID(g_s17_units[1]);
                if (how == 1 || !victim || victim->isDestroyed()) {
                    Coord3D goal = at(inside(tx + between(-30.0f, 30.0f)), inside(ty + between(-30.0f, 30.0f)));
                    if (pick(4) == 0) goal.z += between(0.0f, 50.0f);
                    TheWeaponStore->createAndFireTempWeapon(tmpl, launcher, &goal);
                    ops.push_back("firepos," + num(kind) + "," + c3(goal));
                } else {
                    TheWeaponStore->createAndFireTempWeapon(tmpl, launcher, victim);
                    ops.push_back("fire," + num(kind));
                }
            }
            TheGameLogic->update();
            std::vector<Object*> missiles;
            for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
                if (o->isKindOf(KINDOF_PROJECTILE)) missiles.push_back(o);
            std::sort(missiles.begin(), missiles.end(),
                      [](Object* a, Object* b) { return a->getID() < b->getID(); });
            std::string ops_text, m_text, units_text;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            for (size_t k = 0; k < missiles.size(); ++k) m_text += (k ? "~" : "") + missile_text(missiles[k]);
            for (size_t k = 0; k < g_s17_units.size(); ++k) {
                Object* o = TheGameLogic->findObjectByID(g_s17_units[k]);
                units_text += (k ? ";" : "") + (o ? fx(o->getBodyModule()->getHealth()) : std::string("gone"));
            }
            std::fprintf(out, ",\n{\"s\":%d,\"f\":%d,\"ops\":\"%s\",\"health\":\"%s\",\"seed\":\"%s\",\"m\":\"%s\"}",
                         scenario, f, ops_text.c_str(), units_text.c_str(),
                         hex32(GetGameLogicRandomSeedCRC()).c_str(), m_text.c_str());
        }
        // Clear the scene.
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), argv[1]);
    std::_Exit(0);
}
