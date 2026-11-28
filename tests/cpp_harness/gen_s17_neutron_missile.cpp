// SPDX-License-Identifier: GPL-3.0-or-later
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
// Trace of NeutronMissileUpdate (PKT-345) and NeutronMissileSlowDeathBehavior
// (PKT-344) on the unmodified reference: weapons fired with
// createAndFireTempWeapon, the game stepped by TheGameLogic->update(). All data
// is synthetic.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s17_neutron_missile.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S17_NeutronMissile.json
//
// The fixture helpers (terrain, observation text) are those of
// gen_s10_movement_states.cpp, included here with its main renamed. No module
// state is replaced. GameClient::addScorch is recorded.
//
// Not covered: exhaust particle systems, model bones (headless), the delivery
// decal, a LaunchFX or IgnitionFX call, loading a save.
#define main s10_main
#include "gen_s10_movement_states.cpp"
#undef main
#include "GameClient/FXList.h"
#include "GameLogic/Weapon.h"

static std::string g_scorches;
class ScorchClient : public oracle_wp51::NullGameClient {
public:
    void addScorch(const Coord3D* pos, Real radius, Scorches) override {
        g_scorches += (g_scorches.empty() ? "" : ";") + c3(*pos) + "," + fx(radius);
    }
};

static std::string n_missile(const char* name, bool physics, const std::string& update,
                             const std::string& death) {
    return std::string("Object ") + name +
           "\n  KindOf = PRELOAD PROJECTILE\n  Geometry = SPHERE\n  GeometryMajorRadius = 6\n"
           "  GeometryHeight = 12\n  GeometryIsSmall = Yes\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n"
           "  Behavior = NeutronMissileUpdate ModuleTag_Fly\n" + update + "  End\n" +
           (physics ? "  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n" : "") +
           "  Behavior = NeutronMissileSlowDeathBehavior ModuleTag_Death\n" + death + "  End\nEnd\n";
}
static std::string n_blast(int n, int delay, int scorch, int inner, int outer, int max, int min,
                           int topple) {
    std::ostringstream s;
    const std::string p = "    Blast" + std::to_string(n);
    s << p << "Enabled = Yes\n" << p << "Delay = " << delay << "\n" << p << "ScorchDelay = " << scorch
      << "\n" << p << "InnerRadius = " << inner << "\n" << p << "OuterRadius = " << outer << "\n"
      << p << "MaxDamage = " << max << "\n" << p << "MinDamage = " << min << "\n"
      << p << "ToppleSpeed = 0." << topple << "\n" << p << "PushForce = 4\n";
    return s.str();
}
static std::string n_death(int which) {
    std::string s = "    DestructionDelay = " + std::to_string(which % 2 ? 900 : 2600) + "\n";
    s += which == 4 ? "" : "    FXList = FX_S17Nuke\n";
    s += "    ScorchMarkSize = " + std::to_string(30 + 7 * which) + "\n";
    if (which == 2) s += "    SinkRate = 3\n    SinkDelay = 300\n";
    s += n_blast(1, 0, 200, 20, 60, 400, 100, 4);
    s += n_blast(2, 300, 0, 10, 100, 120, 0, 3);
    s += n_blast(3, 333, 600, 0, 0, 500, 500, 2);
    if (which != 1) s += n_blast(5, 700, 800, 40, 140, 80, 30, 5);
    if (which % 2 == 0) s += n_blast(9, 1500, 1200, 90, 90, 0, 0, 1);
    s += "    Blast4Delay = 100\n    Blast4OuterRadius = 200\n    Blast4MaxDamage = 999\n";
    return s;
}
static const int kKinds = 5;
static std::string n_objects() {
    const std::string full =
        "    DistanceToTravelBeforeTurning = 60\n    MaxTurnRate = 120\n    ForwardDamping = 0.25\n"
        "    RelativeSpeed = 4\n    TargetFromDirectlyAbove = 90\n    SpecialSpeedTime = 700\n"
        "    SpecialSpeedHeight = 70\n    SpecialAccelFactor = 1.6\n    SpecialJitterDistance = 0.7\n";
    std::string s;
    s += n_missile("S17_N0", true, full, n_death(0));
    s += n_missile("S17_N1", true,
                   "    RelativeSpeed = 6\n    ForwardDamping = 0.3\n    DistanceToTravelBeforeTurning = 30\n",
                   n_death(1));
    s += n_missile("S17_N2", false,
                   "    RelativeSpeed = 5\n    ForwardDamping = 0.2\n    MaxTurnRate = 200\n"
                   "    TargetFromDirectlyAbove = 60\n",
                   n_death(2));
    s += n_missile("S17_N3", true,
                   "    RelativeSpeed = 3\n    ForwardDamping = 0.1\n    MaxTurnRate = 60\n"
                   "    SpecialSpeedTime = 500\n    SpecialSpeedHeight = 40\n    SpecialAccelFactor = 0.0\n"
                   "    DistanceToTravelBeforeTurning = 20\n",
                   n_death(3));
    s += n_missile("S17_N4", true,
                   "    RelativeSpeed = 4\n    ForwardDamping = 0.2\n    MaxTurnRate = 400\n"
                   "    TargetFromDirectlyAbove = 50\n    SpecialSpeedTime = 300\n"
                   "    SpecialSpeedHeight = 60\n    SpecialJitterDistance = 2\n",
                   n_death(4));
    auto unit = [](const char* name, const char* kind, int health, int radius, int height,
                   const char* extra) {
        std::ostringstream u;
        u << "Object " << name << "\n  KindOf = " << kind << "\n  Geometry = CYLINDER\n"
          << "  GeometryMajorRadius = " << radius << "\n  GeometryHeight = " << height
          << "\n  GeometryIsSmall = No\n  Body = ActiveBody ModuleTag_Body\n    MaxHealth = " << health
          << ".0\n    InitialHealth = " << health << ".0\n  End\n" << extra << "End\n";
        return u.str();
    };
    s += unit("S17_Silo", "PRELOAD STRUCTURE IMMOBILE", 100000, 8, 6, "");
    s += unit("S17_Carrier", "PRELOAD VEHICLE", 100000, 6, 8,
              "  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 3\n  End\n");
    s += unit("S17_Block", "PRELOAD STRUCTURE IMMOBILE", 100000, 18, 25, "");
    s += unit("S17_Soft", "PRELOAD VEHICLE", 150, 4, 6, "  Behavior = DestroyDie ModuleTag_Die\n  End\n");
    s += unit("S17_Tree", "PRELOAD SHRUBBERY IMMOBILE", 100000, 3, 20,
              "  Behavior = ToppleUpdate ModuleTag_Topple\n  End\n");
    s += unit("S17_High", "PRELOAD VEHICLE AIRCRAFT", 5000, 9, 10, "");
    return s;
}
static std::string n_weapons() {
    std::string all;
    for (int k = 0; k < kKinds; ++k)
        all += "Weapon S17_NW" + std::to_string(k) +
               "\n  PrimaryDamage = 1.0\n  AttackRange = 4000.0\n  DamageType = EXPLOSION\n"
               "  WeaponSpeed = 999999\n  ProjectileObject = S17_N" + std::to_string(k) +
               "\n  DelayBetweenShots = 100\n  ClipSize = 0\nEnd\n";
    return all;
}

static std::string module_save(Object* o, const char* name) {
    const NameKeyType key = TheNameKeyGenerator->nameToKey(name);
    for (BehaviorModule** m = o->getBehaviorModules(); *m; ++m)
        if ((*m)->getModuleNameKey() == key) {
            UpdateModule* update = static_cast<UpdateModule*>(*m);
            return oracle_wp51::World::snapshot_save_hex(update) + "," +
                   hex32(oracle_wp51::World::snapshot_crc(update));
        }
    return "-,-";
}
static std::string status_text(Object* o) {
    std::string s;
    const ObjectStatusMaskType status = o->getStatusBits();
    for (int b = 0; b < OBJECT_STATUS_COUNT; ++b)
        if (status.test(b)) s += num(b) + ".";
    return s;
}
static std::string matrix_text(Object* o) {
    const Matrix3D* mtx = o->getTransformMatrix();
    std::string s;
    for (int r = 0; r < 3; ++r)
        for (int c = 0; c < 4; ++c) s += fx((*mtx)[r][c]) + ".";
    return s;
}
static std::string missile_text(Object* o) {
    return num(static_cast<int>(o->getID())) + "," + matrix_text(o) + "," + c3(*o->getPosition()) + "," +
           fx(o->getBodyModule()->getHealth()) + "," + status_text(o) + "," +
           num(o->isEffectivelyDead() ? 1 : 0) + "," + module_save(o, "NeutronMissileUpdate") + "," +
           module_save(o, "NeutronMissileSlowDeathBehavior");
}
static std::string unit_text(Object* o) {
    if (!o) return "gone";
    std::string s = fx(o->getBodyModule()->getHealth()) + "," +
                    num(o->testScriptStatusBit(OBJECT_STATUS_SCRIPT_DISABLED) ? 1 : 0) + "," +
                    num(o->getDrawable() && o->getDrawable()->getModelConditionFlags().test(MODELCONDITION_BURNED) ? 1 : 0) +
                    "," + status_text(o);
    const std::string topple = module_save(o, "ToppleUpdate");
    if (topple != "-,-") s += "," + hex64(fnv(topple));
    return s;
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_s17_neutron_missile <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheGameClient = new ScorchClient;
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
    const std::string fx_ini = "FXList FX_S17Nuke\nEnd\n";
    w.load_ini(fx_ini);
    w.load_ini(n_objects());
    w.load_ini(n_weapons());
    w.init_with_neutral_player();
    TheWeaponStore->postProcessLoad();
    TheGameLogic->setDrawIconUI(FALSE);
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_COMPUTER, FALSE);
    ThePlayerList->getNthPlayer(2)->setPlayerType(PLAYER_COMPUTER, FALSE);
    g_state = 0x53314e00u;

    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };
    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    const int kScenarios = 20;
    const int kFrames = 150;
    std::fprintf(out, "{\"vector_count\":%d,\"cells\":%d,\"weapons\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kCells, escape(n_weapons()).c_str(), escape(n_objects()).c_str());
    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const int kind = scenario % kKinds;
        const int how = scenario / kKinds;  // position, victim, carrier, mishaps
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

        const float tx = between(200.0f, 260.0f);
        const float ty = between(120.0f, 200.0f);
        std::string spawn_text;
        std::vector<ObjectID> units;
        auto spawn = [&](const char* name, int team, float x, float y, float z, float angle) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(name),
                                                   team == 1 ? w.team_a : w.team_b);
            Coord3D p = at(inside(x), inside(y));
            p.z += z;
            o->setOrientation(angle);
            o->setPosition(&p);
            units.push_back(o->getID());
            spawn_text += (spawn_text.empty() ? "" : ";") + std::string(name) + "," + num(team) + "," + c3(p) +
                          "," + fx(angle);
        };
        spawn(how == 2 ? "S17_Carrier" : "S17_Silo", 1, between(30.0f, 60.0f), between(80.0f, 220.0f), 0.0f,
              between(-1.5f, 1.5f));
        spawn(pick(2) ? "S17_Soft" : "S17_Block", 2, tx, ty, 0.0f, between(-3.14f, 3.14f));
        spawn("S17_Tree", 2, tx + between(-45.0f, 45.0f), ty + between(-45.0f, 45.0f), 0.0f, 0.0f);
        spawn("S17_Soft", 2, tx + between(-90.0f, 90.0f), ty + between(-70.0f, 70.0f), 0.0f, 1.0f);
        spawn("S17_Block", 1, tx + between(25.0f, 80.0f), ty + between(-60.0f, 60.0f), 0.0f, 0.5f);
        spawn("S17_High", 2, tx + between(-40.0f, 40.0f), ty + between(-40.0f, 40.0f), between(20.0f, 110.0f),
              0.0f);
        spawn("S17_Tree", 2, tx + between(-110.0f, 110.0f), ty + between(-90.0f, 90.0f), 0.0f, 0.0f);
        spawn("S17_Soft", 2, tx + between(-150.0f, 150.0f), ty + between(-90.0f, 90.0f), 0.0f, 2.0f);
        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"spawns\":\"%s\"}", first_row ? "" : ",\n",
                     scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed), spawn_text.c_str());
        first_row = false;

        std::string last_units;
        for (int f = 0; f < kFrames; ++f) {
            std::vector<std::string> ops;
            g_scorches.clear();
            Object* silo = TheGameLogic->findObjectByID(units[0]);
            if (silo && how == 2 && f == 1) {
                Coord3D force = {between(-9.0f, 9.0f), between(-9.0f, 9.0f), between(6.0f, 30.0f)};
                silo->getPhysics()->applyForce(&force);
                ops.push_back("force," + c3(force));
            }
            if (silo && !silo->isDestroyed() && (f == 3 || (f == 40 && scenario % 4 == 1))) {
                const WeaponTemplate* tmpl =
                    TheWeaponStore->findWeaponTemplate(("S17_NW" + std::to_string(kind)).c_str());
                if (!tmpl) return 3;
                Object* victim = TheGameLogic->findObjectByID(units[1]);
                if (how == 1 && victim && !victim->isDestroyed()) {
                    TheWeaponStore->createAndFireTempWeapon(tmpl, silo, victim);
                    ops.push_back("fire," + num(kind));
                } else {
                    Coord3D goal = at(inside(tx + between(-15.0f, 15.0f)), inside(ty + between(-15.0f, 15.0f)));
                    TheWeaponStore->createAndFireTempWeapon(tmpl, silo, &goal);
                    ops.push_back("firepos," + num(kind) + "," + c3(goal));
                }
                // The launcher is lost before the missile leaves it.
                if (how == 3 && scenario % 2 == 0 && f == 3) {
                    TheGameLogic->destroyObject(silo);
                    ops.push_back("destroy,0");
                }
            }
            if (how == 3 && scenario % 2 == 1 && f == 12 + 3 * scenario % 17) {
                for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
                    if (o->isKindOf(KINDOF_PROJECTILE) && !o->isEffectivelyDead()) {
                        ops.push_back("kill," + num(static_cast<int>(o->getID())));
                        o->kill();
                    }
            }
            TheGameLogic->update();
            std::string ops_text, m_text, units_text;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            std::vector<Object*> missiles;
            for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
                if (o->isKindOf(KINDOF_PROJECTILE)) missiles.push_back(o);
            std::sort(missiles.begin(), missiles.end(),
                      [](Object* a, Object* b) { return a->getID() < b->getID(); });
            for (size_t k = 0; k < missiles.size(); ++k) m_text += (k ? "~" : "") + missile_text(missiles[k]);
            for (size_t k = 0; k < units.size(); ++k)
                units_text += (k ? ";" : "") + unit_text(TheGameLogic->findObjectByID(units[k]));
            const bool same = units_text == last_units;
            last_units = units_text;
            std::fprintf(out,
                         ",\n{\"s\":%d,\"f\":%d,\"ops\":\"%s\",\"units\":\"%s\",\"scorch\":\"%s\",\"seed\":\"%s\",\"m\":\"%s\"}",
                         scenario, f, ops_text.c_str(), same ? "=" : units_text.c_str(), g_scorches.c_str(),
                         hex32(GetGameLogicRandomSeedCRC()).c_str(), m_text.c_str());
        }
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
            TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return 0;
}
