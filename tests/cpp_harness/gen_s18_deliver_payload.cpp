// SPDX-License-Identifier: GPL-3.0-or-later
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a Drawable.cpp.o __ZNK8Drawable24getPristineBonePositionsEPKciP7Coord3DP8Matrix3Di
// Trace of DeliverPayloadAIUpdate (PKT-317) on the unmodified reference:
// transports made by DeliverPayload object creation lists (and one ordered to
// move, evacuate and exit), the game stepped by TheGameLogic->update(). All
// data is synthetic.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s18_deliver_payload.cpp -o /tmp/gen
//   (also --opt O0, --opt O2, --opt O2 --sanitize; outputs byte-identical)
//   SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy /tmp/gen docs/golden_vectors/S18_DeliverPayload.json
//
// The fixture helpers (terrain, number text) are those of
// gen_s10_movement_states.cpp, included here with its main renamed. No module
// state is replaced.
//
// Headless drawables have no model, so the pristine bone query is answered
// here: the prefix "Bone" has three bones, every other query none.
//
// Not covered: sub-object hiding,
// the delivery decal of a local player, the dive sound and strafe effects,
// loading a save.
#define main s10_main
#include "gen_s10_movement_states.cpp"
#undef main
#include "GameLogic/ObjectCreationList.h"
#include "GameLogic/Weapon.h"

Int Drawable::getPristineBonePositions(const char* prefix, Int start, Coord3D* positions, Matrix3D*,
                                       Int max) const {
    if (std::strcmp(prefix, "Bone") != 0 || start < 1 || start > 3 || max < 1 || !positions) return 0;
    positions->x = 2.0f * start;
    positions->y = (start & 1) ? 3.0f : -3.0f;
    positions->z = -1.5f * start;
    return 1;
}

static const char* kPlaneKind = "PRELOAD SELECTABLE VEHICLE AIRCRAFT TRANSPORT";

static std::string d_locomotors() {
    return locomotors_ini() +
           "Locomotor S18_PlaneLoco\n  Surfaces = AIR\n  Appearance = WINGS\n  Speed = 90\n  MinSpeed = 45\n"
           "  TurnRate = 90\n  Acceleration = 60\n  Braking = 60\n  Lift = 120\n  PreferredHeight = 40\n"
           "  AllowAirborneMotiveForce = Yes\n  ZAxisBehavior = SURFACE_RELATIVE_HEIGHT\n  CirclingRadius = 30\n"
           "End\n"
           "Locomotor S18_Fall\n  Surfaces = AIR\n  Appearance = TWO_LEGS\n  Speed = 20\n  TurnRate = 60\n"
           "  Acceleration = 30\n  Braking = 30\n  PitchDamping = 0.5\n  RollDamping = 0.5\nEnd\n";
}

static std::string d_unit(const char* name, const char* kind, int health, int radius, int height,
                          const std::string& extra) {
    std::ostringstream u;
    u << "Object " << name << "\n  KindOf = " << kind << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = " << radius << "\n  GeometryHeight = " << height
      << "\n  GeometryIsSmall = No\n  VisionRange = 100\n  Body = ActiveBody ModuleTag_Body\n    MaxHealth = "
      << health << ".0\n    InitialHealth = " << health << ".0\n  End\n" << extra << "End\n";
    return u.str();
}

static std::string d_physics(int mass) {
    return "  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = " + std::to_string(mass) + "\n  End\n";
}

static std::string d_transport(const char* name, const std::string& data, const char* loco,
                               const std::string& extra) {
    return d_unit(name, kPlaneKind, 400, 8, 8,
                  "  Behavior = DeliverPayloadAIUpdate ModuleTag_AI\n" + data + "  End\n" +
                      "  Behavior = TransportContain ModuleTag_Contain\n    Slots = 8\n"
                      "    AllowInsideKindOf = INFANTRY PARACHUTE\n  End\n" +
                      d_physics(40) + "  Locomotor = SET_NORMAL " + loco + "\n" + extra);
}

static std::string d_weapons() {
    return "Weapon S18_Gun\n  PrimaryDamage = 7.0\n  PrimaryDamageRadius = 12\n  AttackRange = 4000.0\n"
           "  DamageType = EXPLOSION\n  WeaponSpeed = 999999\n  DelayBetweenShots = 100\n  ClipSize = 0\nEnd\n"
           "Weapon S18_Strafe\n  PrimaryDamage = 3.0\n  PrimaryDamageRadius = 8\n  AttackRange = 4000.0\n"
           "  DamageType = EXPLOSION\n  WeaponSpeed = 999999\n  DelayBetweenShots = 200\n  ClipSize = 6\n"
           "  ClipReloadTime = 5000\nEnd\n";
}

static std::string d_objects() {
    std::string s;
    const std::string module_data =
        "    DoorDelay = 200\n    PutInContainer = S18_Chute\n    DeliveryDistance = 70\n    MaxAttempts = 2\n"
        "    DropDelay = 300\n    DropOffset = X:0 Y:0 Z:-5\n    DropVariance = X:4 Y:4 Z:0\n";
    s += d_transport("S18_Plane", "    DoorDelay = 200\n", "S18_PlaneLoco", "");
    s += d_transport("S18_Slow", "    DoorDelay = 1200\n", "S18_PlaneLoco", "");
    s += d_transport("S18_Quick", "", "S18_PlaneLoco", "");
    s += d_transport("S18_Heli", "    DoorDelay = 100\n", "S9_Hover", "");
    s += d_transport("S18_Ordered", module_data, "S18_PlaneLoco", "");
    s += d_transport("S18_Armed", "    DoorDelay = 100\n", "S18_PlaneLoco",
                     "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY S18_Gun\n"
                     "    Weapon = SECONDARY S18_Strafe\n  End\n");
    // No contain: a contain with an empty list and visible payload left over
    // makes DeliveringState read the front of an empty list.
    s += d_unit("S18_Bomber", kPlaneKind, 400, 8, 8,
                "  Behavior = DeliverPayloadAIUpdate ModuleTag_AI\n    DoorDelay = 100\n  End\n" +
                    d_physics(40) + "  Locomotor = SET_NORMAL S18_PlaneLoco\n"
                    "  WeaponSet\n    Conditions = None\n    Weapon = SECONDARY S18_Strafe\n  End\n");
    s += d_unit("S18_Man", "PRELOAD INFANTRY", 120, 3, 8,
                "  TransportSlotCount = 1\n  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n" + d_physics(2) +
                    "  Locomotor = SET_NORMAL S9_Legs\n");
    s += d_unit("S18_Chute", "PRELOAD PARACHUTE", 50, 4, 10,
                "  TransportSlotCount = 1\n" + d_physics(2) +
                    "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n"
                    "  Locomotor = SET_FREEFALL S18_Fall\n  Locomotor = SET_NORMAL S18_Fall\n"
                    "  Behavior = ParachuteContain ModuleTag_Para\n    PitchRateMax = 30\n    RollRateMax = 30\n"
                    "    LowAltitudeDamping = 0.2\n    ParachuteOpenDist = 15.0\n    FreeFallDamagePercent = 50%\n"
                    "    AllowInsideKindOf = INFANTRY\n  End\n");
    s += d_unit("S18_Bomb", "PRELOAD PROJECTILE", 100, 2, 4, d_physics(5));
    s += d_unit("S18_Silo", "PRELOAD STRUCTURE IMMOBILE", 100000, 6, 6, "");
    s += d_unit("S18_Soft", "PRELOAD VEHICLE", 600, 6, 6, "");
    return s;
}

static const int kScenes = 14;

static std::string d_ocl(const char* name, const std::string& body) {
    return std::string("ObjectCreationList ") + name + "\n  DeliverPayload\n" + body + "  End\nEnd\n";
}

static std::string d_ocls() {
    std::string s;
    s += d_ocl("OCL_S18_0",
               "    Transport = S18_Plane\n    Payload = S18_Man 4\n    MaxAttempts = 3\n"
               "    DeliveryDistance = 60\n    DropDelay = 200\n");
    s += d_ocl("OCL_S18_1",
               "    Transport = S18_Plane\n    Payload = S18_Man 3\n    PutInContainer = S18_Chute\n"
               "    ParachuteDirectly = Yes\n    DropVariance = X:5 Y:7 Z:2\n    DropOffset = X:1 Y:-2 Z:-10\n"
               "    MaxAttempts = 4\n    DeliveryDistance = 80\n    PreOpenDistance = 25\n    DropDelay = 150\n");
    s += d_ocl("OCL_S18_2",
               "    Transport = S18_Bomber\n    VisibleNumBones = 5\n    VisibleItemsDroppedPerInterval = 2\n"
               "    VisiblePayloadTemplateName = S18_Bomb\n    VisibleDropBoneBaseName = Bone\n"
               "    VisibleSubObjectBaseName = Sub\n    InheritTransportVelocity = Yes\n    ExitPitchRate = 90\n"
               "    MaxAttempts = 2\n    DeliveryDistance = 90\n    DropDelay = 100\n");
    s += d_ocl("OCL_S18_3",
               "    Transport = S18_Armed\n    Payload = S18_Man 3\n    FireWeapon = Yes\n"
               "    DropOffset = X:3 Y:4 Z:0\n    MaxAttempts = 2\n    DeliveryDistance = 100\n    DropDelay = 200\n");
    s += d_ocl("OCL_S18_4",
               "    Transport = S18_Bomber\n    DiveStartDistance = 150\n    DiveEndDistance = 40\n"
               "    StrafingWeaponSlot = SECONDARY\n    StrafeLength = 80\n    MaxAttempts = 1\n"
               "    DeliveryDistance = 40\n    DropDelay = 100\n");
    s += d_ocl("OCL_S18_5",
               "    Transport = S18_Quick\n    Payload = S18_Man 2\n    SelfDestructObject = Yes\n"
               "    InheritTransportVelocity = Yes\n    MaxAttempts = 1\n    DeliveryDistance = 50\n    DropDelay = 100\n");
    s += d_ocl("OCL_S18_6",
               "    Transport = S18_Slow\n    Payload = S18_Man 4\n    MaxAttempts = 2\n"
               "    DeliveryDistance = 12\n    PreOpenDistance = 40\n    DropDelay = 500\n");
    s += d_ocl("OCL_S18_7",
               "    Transport = S18_Slow\n    Payload = S18_Man 6\n    MaxAttempts = 3\n"
               "    DeliveryDistance = 30\n    DropDelay = 600\n");
    s += d_ocl("OCL_S18_8",
               "    Transport = S18_Plane\n    Payload = S18_Man 1\n    FormationSize = 3\n"
               "    FormationSpacing = 30\n    WeaponConvergenceFactor = 0.25\n    WeaponErrorRadius = 12\n"
               "    DelayDeliveryMax = 900\n    MaxAttempts = 2\n    DeliveryDistance = 60\n    DropDelay = 200\n"
               "    DeliveryDecalRadius = 15\n    DeliveryDecal\n      Texture = S18Decal\n    End\n");
    s += d_ocl("OCL_S18_10",
               "    Transport = S18_Heli\n    Payload = S18_Man 3\n    StartAtMaxSpeed = Yes\n"
               "    StartAtPreferredHeight = No\n    MaxAttempts = 2\n    DeliveryDistance = 50\n    DropDelay = 300\n");
    s += d_ocl("OCL_S18_11",
               "    Transport = S18_Plane\n    Payload = S18_Man 5\n    StartAtMaxSpeed = Yes\n"
               "    MaxAttempts = 3\n    DeliveryDistance = 70\n    DropDelay = 400\n");
    return s;
}

static std::string module_save(Object* o, uint32_t* crc) {
    const NameKeyType key = TheNameKeyGenerator->nameToKey("DeliverPayloadAIUpdate");
    for (BehaviorModule** m = o->getBehaviorModules(); *m; ++m)
        if ((*m)->getModuleNameKey() == key) {
            UpdateModule* update = static_cast<UpdateModule*>(*m);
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
    return "";
}

static std::string d_status(Object* o) {
    std::string s;
    const ObjectStatusMaskType status = o->getStatusBits();
    for (int b = 0; b < OBJECT_STATUS_COUNT; ++b)
        if (status.test(b)) s += num(b) + ".";
    return s;
}

static std::string d_object(Object* o, std::map<int, size_t>& save_sizes, int frame) {
    const Coord3D* p = o->getPosition();
    std::string line = num(static_cast<int>(o->getID())) + "," + o->getTemplate()->getName().str() + "," +
                       c3(*p) + "," + fx(o->getOrientation()) + "," + fx(o->getBodyModule()->getHealth()) + "," +
                       who(o->getContainedBy()) + "," + d_status(o) + "," +
                       num(o->isEffectivelyDead() ? 1 : 0) + ",";
    if (o->getDrawable()) {
        const ModelConditionFlags& f = o->getDrawable()->getModelConditionFlags();
        line += std::string(f.test(MODELCONDITION_DOOR_1_OPENING) ? "o" : "-") +
                (f.test(MODELCONDITION_DOOR_1_CLOSING) ? "c" : "-");
    }
    line += ",";
    line += o->getPhysics() ? c3(*o->getPhysics()->getVelocity()) : std::string(",,");
    uint32_t crc = 0;
    const std::string save = module_save(o, &crc);
    if (!save.empty()) {
        const int id = static_cast<int>(o->getID());
        // The whole save when its size changes and every 40th frame; always its hash.
        const bool whole = save_sizes[id] != save.size() || frame % 40 == 0;
        save_sizes[id] = save.size();
        line += "," + hex32(crc) + "," + hex64(fnv(save)) + "," + (whole ? save : std::string("-"));
    }
    return line;
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_s18_deliver_payload <out.json>\n");
        return 2;
    }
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
    const std::string ini = d_locomotors() + d_weapons() + d_objects() + d_ocls();
    w.load_ini(ini);
    w.init_with_neutral_player();
    TheWeaponStore->postProcessLoad();
    TheGameLogic->setDrawIconUI(FALSE);
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_COMPUTER, FALSE);
    ThePlayerList->getNthPlayer(2)->setPlayerType(PLAYER_COMPUTER, FALSE);
    g_state = 0x53313870u;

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

        // Scenes 9 and 12 order a transport; scene 13 repeats list 0.
        const bool ordered = scene == 9 || scene == 12;
        const int list = scene == 13 ? 0 : scene;
        Coord3D origin = at(inside(between(30.0f, 60.0f)), inside(between(90.0f, 210.0f)));
        Coord3D target = at(between(190.0f, 230.0f), between(130.0f, 190.0f));
        if (scene == 7) target = at(between(292.0f, 300.0f), between(130.0f, 190.0f));
        if (scene == 6) origin = at(between(110.0f, 120.0f), between(140.0f, 180.0f));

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
            return o;
        };
        spawn("S18_Silo", 1, origin, between(-1.0f, 1.0f));
        spawn("S18_Soft", 2, at(inside(target.x + between(-8.0f, 8.0f)), target.y + between(-8.0f, 8.0f)), 0.3f);
        if (ordered) {
            Coord3D p = at(40.0f, between(120.0f, 200.0f));
            p.z = 40.0f;
            Object* plane = spawn("S18_Ordered", 1, p, 0.0f);
            for (int i = 0; i < 3; ++i) {
                Object* man = spawn("S18_Man", 1, p, 0.0f);
                plane->getContain()->addToContain(man);
            }
        }
        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"spawns\":\"%s\"}", first_row ? "" : ",\n", scene,
                     static_cast<unsigned>(frame), static_cast<unsigned>(seed), spawn_text.c_str());
        first_row = false;

        std::map<int, size_t> save_sizes;
        std::map<int, std::string> last;
        int quiet = 0;
        for (int f = 0; f < 420 && quiet < 25; ++f) {
            std::vector<std::string> ops;
            Object* silo = TheGameLogic->findObjectByID(units[0]);
            std::vector<Object*> carriers;
            for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
                if (o->isKindOf(KINDOF_TRANSPORT) && !o->isEffectivelyDead()) carriers.push_back(o);
            std::sort(carriers.begin(), carriers.end(), [](Object* a, Object* b) { return a->getID() < b->getID(); });
            Object* carrier = carriers.empty() ? nullptr : carriers.front();
            if (!ordered && f == 2) {
                const std::string name = "OCL_S18_" + std::to_string(list);
                const ObjectCreationList* ocl = TheObjectCreationListStore->findObjectCreationList(name.c_str());
                if (!ocl) return 3;
                ObjectCreationList::create(ocl, silo, &origin, &target, true);
                ops.push_back("ocl," + num(list) + "," + c3(origin) + "," + c3(target));
            }
            if (ordered && f == 3 && carrier) {
                carrier->getAI()->aiMoveToAndEvacuateAndExit(&target, CMD_FROM_SCRIPT);
                ops.push_back("deliver,0," + c3(target));
            }
            // Orders while flying: accepted on the way in, refused on the way out.
            if (carrier && (scene == 11 || scene == 12) && (f == 12 || f == 150)) {
                Coord3D p = at(between(60.0f, 260.0f), between(60.0f, 260.0f));
                carrier->getAI()->aiMoveToPosition(&p, CMD_FROM_PLAYER);
                ops.push_back("move," + num(static_cast<int>(carrier->getID())) + "," + c3(p));
            }
            if (carrier && (scene == 11 || scene == 13) && f == 20) {
                carrier->getAI()->aiIdle(CMD_FROM_PLAYER);
                ops.push_back("idle," + num(static_cast<int>(carrier->getID())));
            }
            if (carrier && scene == 13 && f == 62) {
                ops.push_back("kill," + num(static_cast<int>(carrier->getID())));
                carrier->kill();
            }
            TheGameLogic->update();
            std::string ops_text, objects_text;
            for (size_t k = 0; k < ops.size(); ++k) ops_text += (k ? ";" : "") + ops[k];
            std::vector<Object*> all;
            for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) all.push_back(o);
            std::sort(all.begin(), all.end(), [](Object* a, Object* b) { return a->getID() < b->getID(); });
            bool transports = false;
            for (size_t k = 0; k < all.size(); ++k) {
                const std::string line = d_object(all[k], save_sizes, f);
                const int id = static_cast<int>(all[k]->getID());
                transports = transports || all[k]->isKindOf(KINDOF_TRANSPORT);
                // A line that did not change is written as the bare id.
                objects_text += (k ? "~" : "") + (last[id] == line ? num(id) : line);
                last[id] = line;
            }
            quiet = (!transports && f > 5) ? quiet + 1 : 0;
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
