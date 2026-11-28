// SPDX-License-Identifier: GPL-3.0-or-later
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
// Trace of JetAIUpdate (PKT-337) with ParkingPlaceBehavior (PKT-286) on the
// unmodified reference: jets leave an airfield through its exit doors, are given
// orders and stepped by TheGameLogic->update().
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s17_jet_ai.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S17_JetAI.json
//
// The fixture helpers (terrain, observation text) are those of
// gen_s10_movement_states.cpp, included here with its main renamed. Layout bones
// come from the stand-in draw module of gen_pkt286_parking_place.cpp, because the
// headless drawable has none. No jet or parking state is replaced.
//
// Not covered (part two): attacks, a lost airfield, helipads, lock-on.
//
// A jet or airfield field equal to the one of the previous frame is written `~`;
// the save bytes follow `|` when the state changed and every 150 frames.
#define main s10_main
#include "gen_s10_movement_states.cpp"
#undef main
#include "Common/DrawModule.h"
#include "Common/Module.h"
#include "Common/ModuleFactory.h"
#include "GameClient/Drawable.h"
#include "GameLogic/Module/JetAIUpdate.h"
#include "GameLogic/Weapon.h"
#include <map>

struct DrawArrayTag { using type = Module** (Drawable::*)[NUM_DRAWABLE_MODULE_TYPES]; };
template struct MemberAccess<DrawArrayTag, &Drawable::m_modules>;
DrawArrayTag::type access_member(DrawArrayTag);

static std::map<std::string, Matrix3D> g_bones;

class OracleDraw : public DrawModule, public ObjectDrawInterface {
    MEMORY_POOL_GLUE_WITH_EXPLICIT_CREATE(OracleDraw, "OracleJetDraw", 64, 64)
public:
    OracleDraw(Thing* thing, const ModuleData* data) : DrawModule(thing, data) {}

    NameKeyType getModuleNameKey() const override { return NAMEKEY("OracleJetDraw"); }
    void doDrawModule(const Matrix3D*) override {}
    void setShadowsEnabled(Bool) override {}
    void releaseShadows() override {}
    void allocateShadows() override {}
    void setFullyObscuredByShroud(Bool) override {}
    void reactToTransformChange(const Matrix3D*, const Coord3D*, Real) override {}
    void reactToGeometryChange() override {}
    ObjectDrawInterface* getObjectDrawInterface() override { return this; }
    const ObjectDrawInterface* getObjectDrawInterface() const override { return this; }

    Int getPristineBonePositionsForConditionState(const ModelConditionFlags&, const char* name,
                                                  Int start, Coord3D* positions,
                                                  Matrix3D* transforms, Int max) const override {
        if (start != 0 || max < 1) std::exit(4);
        auto it = g_bones.find(name);
        if (it == g_bones.end()) return 0;
        if (positions) {
            const Vector3 t = it->second.Get_Translation();
            positions->x = t.X;
            positions->y = t.Y;
            positions->z = t.Z;
        }
        if (transforms) *transforms = it->second;
        return 1;
    }

    Bool clientOnly_getRenderObjInfo(Coord3D*, Real*, Matrix3D*) const override { return FALSE; }
    Bool clientOnly_getRenderObjBoundBox(OBBoxClass*) const override { return FALSE; }
    Bool clientOnly_getRenderObjBoneTransform(const AsciiString&, Matrix3D*) const override { return FALSE; }
    Int getCurrentBonePositions(const char*, Int, Coord3D*, Matrix3D*, Int) const override { return 0; }
    Bool getCurrentWorldspaceClientBonePositions(const char*, Matrix3D&) const override { return FALSE; }
    Bool getProjectileLaunchOffset(const ModelConditionFlags&, WeaponSlotType, Int, Matrix3D*,
                                   WhichTurretType, Coord3D*, Coord3D*) const override { return FALSE; }
    void updateProjectileClipStatus(UnsignedInt, UnsignedInt, WeaponSlotType) override {}
    void updateDrawModuleSupplyStatus(Int, Int) override {}
    void notifyDrawModuleDependencyCleared() override {}
    void setHidden(Bool) override {}
    void replaceModelConditionState(const ModelConditionFlags&) override {}
    void replaceIndicatorColor(Color) override {}
    Bool handleWeaponFireFX(WeaponSlotType, Int, const FXList*, Real, const Coord3D*, Real) override { return FALSE; }
    Int getBarrelCount(WeaponSlotType) const override { return 0; }
    void setSelectable(Bool) override {}
    void setAnimationLoopDuration(UnsignedInt) override {}
    void setAnimationCompletionTime(UnsignedInt) override {}
    Bool updateBonesForClientParticleSystems() override { return FALSE; }
    void setAnimationFrame(int) override {}
    void setPauseAnimation(Bool) override {}
    void updateSubObjects() override {}
    void showSubObject(const AsciiString&, Bool) override {}

protected:
    void crc(Xfer*) override {}
    void xfer(Xfer*) override {}
    void loadPostProcess() override {}
};
OracleDraw::~OracleDraw() {}

class OracleDrawData : public ModuleData {};

static std::string jet_ini_locomotors() {
    auto loco = [](const char* name, const char* body) {
        return std::string("Locomotor ") + name + "\n" + body + "End\n";
    };
    return loco("S17_Fly",
                "  Surfaces = AIR\n  Appearance = WINGS\n  Speed = 120\n  MinSpeed = 60\n  TurnRate = 120\n"
                "  Acceleration = 60\n  Braking = 60\n  Lift = 90\n  PreferredHeight = 70\n"
                "  AllowAirborneMotiveForce = Yes\n  CirclingRadius = 40\n") +
           loco("S17_Slow",
                "  Surfaces = AIR\n  Appearance = WINGS\n  Speed = 90\n  MinSpeed = 45\n  TurnRate = 150\n"
                "  Acceleration = 45\n  Braking = 45\n  Lift = 70\n  PreferredHeight = 50\n"
                "  AllowAirborneMotiveForce = Yes\n") +
           loco("S17_Taxi",
                "  Surfaces = GROUND\n  Appearance = TREADS\n  Speed = 30\n  TurnRate = 180\n"
                "  Acceleration = 60\n  Braking = 60\n");
}

static std::string jet_ini_weapons() {
    return "Weapon S17_Bomb\n  PrimaryDamage = 20.0\n  PrimaryDamageRadius = 0\n  AttackRange = 100.0\n"
           "  DamageType = EXPLOSION\n  DeathType = EXPLODED\n  WeaponSpeed = 999999\n"
           "  DelayBetweenShots = 200\n  ClipSize = 4\n  ClipReloadTime = 4000\n"
           "  AutoReloadsClip = RETURN_TO_BASE\nEnd\n";
}

static const char* const kJets[] = {"S17_Raptor", "S17_Bomber"};

static std::string jet_object(const char* name, const char* ai) {
    return std::string("Object ") + name +
           "\n  KindOf = PRELOAD SELECTABLE VEHICLE AIRCRAFT CAN_ATTACK\n  Geometry = BOX\n"
           "  GeometryMajorRadius = 6\n  GeometryMinorRadius = 4\n  GeometryHeight = 4\n  GeometryIsSmall = Yes\n"
           "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY S17_Bomb\n  End\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 120.0\n    InitialHealth = 120.0\n  End\n"
           "  Behavior = JetAIUpdate ModuleTag_AI\n" + ai +
           "  End\n  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 20\n  End\n"
           "  Locomotor = SET_NORMAL S17_Fly\n  Locomotor = SET_SLUGGISH S17_Slow\n"
           "  Locomotor = SET_TAXIING S17_Taxi\nEnd\n";
}

static std::string jet_ini_objects() {
    std::ostringstream s;
    for (int i = 0; i < 2; ++i)
        s << "Object S17_Field" << i << "\n  KindOf = PRELOAD STRUCTURE IMMOBILE FS_AIRFIELD\n"
          << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 1000\n    InitialHealth = 1000\n  End\n"
          << "  Behavior = ProductionUpdate ModuleTag_Prod\n    NumDoorAnimations = 4\n"
             "    DoorOpeningTime = 100\n    DoorWaitOpenTime = 200\n    DoorCloseTime = 100\n  End\n"
          << "  Behavior = ParkingPlaceBehavior ModuleTag_Park\n    NumRows = 2\n    NumCols = 2\n"
          << "    HasRunways = Yes\n    ParkInHangars = " << (i ? "Yes" : "No")
          << "\n    HealAmountPerSecond = 10\n    ApproachHeight = 40\n  End\nEnd\n";
    s << jet_object(kJets[0],
                    "    TakeoffPause = 500\n    TakeoffDistForMaxLift = 50%\n    MinHeight = 3\n"
                    "    OutOfAmmoDamagePerSecond = 10%\n    SneakyOffsetWhenAttacking = -20\n")
      << jet_object(kJets[1],
                    "    TakeoffDistForMaxLift = 25%\n    ParkingOffset = 2\n    KeepsParkingSpaceWhenAirborne = No\n"
                    "    ReturnToBaseIdleTime = 3000\n    ReturnForAmmoLocomotorType = SET_SLUGGISH\n"
                    "    AttackersMissPersistTime = 1000\n    AttackLocomotorPersistTime = 500\n");
    return s.str();
}

// The layout of the airfield in its own space: two runways along x, their
// parking places beside them.
static std::string jet_bones() {
    g_bones.clear();
    std::string text;
    auto add = [&](const std::string& name, float x, float y, float z, float angle) {
        Matrix3D m(true);
        m.Translate(x, y, z);
        m.Rotate_Z(angle);
        g_bones.insert({name, m});
        text += (text.empty() ? "" : ";") + name + "=";
        for (int r = 0; r < 3; ++r)
            for (int c = 0; c < 4; ++c) text += (r || c ? "," : "") + fx(m[r][c]);
    };
    for (int c = 0; c < 2; ++c) {
        const std::string base = "Runway" + std::to_string(c + 1);
        const float side = c ? 1.0f : -1.0f;
        for (int r = 0; r < 2; ++r) {
            const float x = -40.0f + 36.0f * r + between(-3.0f, 3.0f);
            const float turn = pick(2) ? 0.0f : side * -1.5707963f + between(-0.2f, 0.2f);
            add(base + "Park" + std::to_string(r + 1) + "Han", x, side * 62.0f, 0.0f, turn);
            add(base + "Parking" + std::to_string(r + 1), x, side * 45.0f, 0.0f, turn);
            add(base + "Prep" + std::to_string(r + 1), x + 8.0f, side * 28.0f, 0.0f, 0.0f);
        }
        add("RunwayStart" + std::to_string(c + 1), -60.0f, side * 14.0f, 0.0f, 0.0f);
        add("RunwayEnd" + std::to_string(c + 1), 55.0f + between(-5.0f, 5.0f), side * 14.0f, 0.0f, 0.0f);
    }
    return text;
}

static std::vector<ObjectID> g_jets;
static std::map<int, std::string> g_last;

static std::string jet_delta(int key, const std::string& now) {
    std::string& last = g_last[key];
    if (last == now) return "~";
    last = now;
    return now;
}

// state, idle, transform, health, ammo, model conditions, status, save digest, CRC
static std::string jet_text(Object* o, std::string* save_out) {
    AIUpdateInterface* ai = o->getAI();
    std::string s = num(static_cast<int>(ai->getCurrentStateID())) + "," + num(ai->isIdle() ? 1 : 0) + ",";
    const Matrix3D* mtx = o->getTransformMatrix();
    for (int r = 0; r < 3; ++r)
        for (int c = 0; c < 4; ++c) s += fx((*mtx)[r][c]) + ".";
    s += "," + fx(o->getBodyModule()->getHealth());
    const Weapon* weapon = o->getWeaponInWeaponSlot(PRIMARY_WEAPON);
    s += "," + num(weapon ? static_cast<int>(weapon->getRemainingAmmo()) : -1) + ",";
    const ModelConditionFlags& flags = o->getDrawable()->getModelConditionFlags();
    for (int b = 0; b < MODELCONDITION_COUNT; ++b)
        if (flags.test(b)) s += num(b) + ".";
    s += ",";
    const ObjectStatusMaskType status = o->getStatusBits();
    for (int b = 0; b < OBJECT_STATUS_COUNT; ++b)
        if (status.test(b)) s += num(b) + ".";
    UpdateModule* update = static_cast<UpdateModule*>(ai);
    std::string save = oracle_wp51::World::snapshot_save_hex(update);
    // `Path::xfer` writes an uninitialized word before its last byte; zero it.
    if (Path* path = ai->getPath()) {
        const std::string bytes = oracle_wp51::World::snapshot_save_hex(path);
        const size_t at_path = save.find(bytes.substr(0, bytes.size() - 10));
        if (at_path == std::string::npos) std::abort();
        for (size_t k = at_path + bytes.size() - 10; k < at_path + bytes.size() - 2; ++k) save[k] = '0';
    }
    s += "," + hex64(fnv(save)) + "," + hex32(oracle_wp51::World::snapshot_crc(update));
    if (save_out) *save_out = save;
    return s;
}

static std::string field_text(Object* o) {
    Snapshot* snapshot = nullptr;
    for (BehaviorModule** m = o->getBehaviorModules(); *m; ++m)
        if ((*m)->getParkingPlaceBehaviorInterface()) snapshot = static_cast<UpdateModule*>(*m);
    if (!snapshot) std::exit(5);
    const std::string save = oracle_wp51::World::snapshot_save_hex(snapshot);
    return hex64(fnv(save)) + "," + hex32(oracle_wp51::World::snapshot_crc(snapshot));
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_s17_jet_ai <out.json>\n");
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
    w.load_ini(jet_ini_locomotors());
    w.load_ini(jet_ini_weapons());
    w.load_ini(jet_ini_objects());
    w.init_with_neutral_player();
    TheGameLogic->setDrawIconUI(FALSE);
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_COMPUTER, FALSE);
    ThePlayerList->getNthPlayer(2)->setPlayerType(PLAYER_COMPUTER, FALSE);
    g_state = 0x53314a00u;

    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };
    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    const int kScenarios = 16;
    const int kFrames = 750;
    std::fprintf(out, "{\"vector_count\":%d,\"frames\":%d,\"cells\":%d,\"locomotors\":\"%s\",\"weapons\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kFrames, kCells, escape(jet_ini_locomotors()).c_str(),
                 escape(jet_ini_weapons()).c_str(), escape(jet_ini_objects()).c_str());
    static OracleDrawData draw_data;
    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const int hangars = scenario % 2;
        const int kind = (scenario / 2) % 2;
        const int jets = 1 + (scenario / 4) % 3;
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

        const std::string bones = jet_bones();
        const std::string field_name = "S17_Field" + std::to_string(hangars);
        const float fx0 = between(145.0f, 175.0f);
        const float fy0 = between(145.0f, 175.0f);
        const Coord3D field_at = at(fx0, fy0);
        const float field_angle = scenario % 4 == 0 ? 0.0f : between(-3.14f, 3.14f);
        Object* field = TheThingFactory->newObject(TheThingFactory->findTemplate(field_name.c_str()), w.team_a);
        field->setOrientation(field_angle);
        field->setPosition(&field_at);
        Drawable* d = field->getDrawable();
        if (!d) return 6;
        Module* fake[2] = {newInstance(OracleDraw)(d, &draw_data), nullptr};
        Module** saved = (d->*access_member(DrawArrayTag()))[0];
        (d->*access_member(DrawArrayTag()))[0] = fake;
        g_jets.clear();
        g_last.clear();
        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"field\":\"%s\",\"at\":\"%s\",\"angle\":\"%s\",\"jets\":%d,\"kind\":\"%s\",\"bones\":\"%s\"}",
                     first_row ? "" : ",\n", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     field_name.c_str(), c3(*field->getPosition()).c_str(), fx(field_angle).c_str(), jets,
                     kJets[kind], bones.c_str());
        first_row = false;

        std::vector<int> last_state(8, -1);
        for (int f = 0; f < kFrames; ++f) {
            std::vector<std::string> ops;
            // Jets leave the airfield one after another.
            if (f >= 2 && (f - 2) % 20 == 0 && static_cast<int>(g_jets.size()) < jets) {
                const ThingTemplate* tt = TheThingFactory->findTemplate(kJets[kind]);
                ExitInterface* exit = field->getObjectExitInterface();
                const ExitDoorType door = exit->reserveDoorForExit(tt, nullptr);
                if (door != DOOR_NONE_AVAILABLE) {
                    Object* jet = TheThingFactory->newObject(tt, w.team_a);
                    jet->setProducer(field);
                    exit->exitObjectViaDoor(jet, door);
                    g_jets.push_back(jet->getID());
                    ops.push_back("exit," + num(static_cast<int>(door)));
                }
            }
            for (size_t k = 0; k < g_jets.size(); ++k) {
                Object* jet = TheGameLogic->findObjectByID(g_jets[k]);
                if (!jet || jet->isEffectivelyDead()) continue;
                AIUpdateInterface* ai = jet->getAI();
                const std::string who_k = num(static_cast<int>(k));
                // Scripted points first, so that every phase is reached, then chance.
                const int t = f - static_cast<int>(k) * 25;
                int what = -1;
                if (t == 90 && scenario % 8 != 7) what = 0;
                else if (t == 330 && scenario % 3 == 0) what = 1;
                else if (t == 300 && scenario % 3 == 1) what = 2;
                else if (t == 320 && scenario % 3 == 2) what = 3;
                else if (t > 90 && pick(160) == 0) what = static_cast<int>(pick(4));
                if (what == 0) {
                    const float gx = between(40.0f, 280.0f);
                    const float gy = between(40.0f, 280.0f);
                    const Coord3D goal = at(gx, gy);
                    ai->aiMoveToPosition(&goal, CMD_FROM_SCRIPT);
                    ops.push_back("move," + who_k + "," + c3(goal));
                } else if (what == 1) {
                    ai->aiIdle(CMD_FROM_SCRIPT);
                    ops.push_back("idle," + who_k);
                } else if (what == 2) {
                    ai->aiEnter(field, CMD_FROM_SCRIPT);
                    ops.push_back("enter," + who_k);
                } else if (what == 3) {
                    Weapon* weapon = jet->getWeaponInWeaponSlot(PRIMARY_WEAPON);
                    weapon->setClipPercentFull(pick(3) ? 0.0f : 0.25f, true);
                    ops.push_back("drain," + who_k + "," + num(static_cast<int>(weapon->getRemainingAmmo())));
                }
            }
            TheGameLogic->update();
            std::string ops_text, jets_text;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            for (size_t k = 0; k < g_jets.size(); ++k) {
                Object* o = TheGameLogic->findObjectByID(g_jets[k]);
                std::string t = "gone";
                if (o) {
                    const int state = static_cast<int>(o->getAI()->getCurrentStateID());
                    const bool want = state != last_state[k] || f % 150 == 0;
                    last_state[k] = state;
                    std::string save;
                    t = jet_delta(static_cast<int>(k), jet_text(o, &save));
                    if (want) t += "|" + save;
                }
                jets_text += (k ? "~~" : "") + t;
            }
            std::fprintf(out, ",\n{\"s\":%d,\"f\":%d,\"ops\":\"%s\",\"j\":\"%s\",\"p\":\"%s\",\"seed\":\"%s\"}", scenario, f,
                         ops_text.c_str(), jets_text.c_str(), jet_delta(100, field_text(field)).c_str(),
                         hex32(GetGameLogicRandomSeedCRC()).c_str());
        }
        (d->*access_member(DrawArrayTag()))[0] = saved;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), argv[1]);
    std::_Exit(0);
}
