// SPDX-License-Identifier: GPL-3.0-or-later
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
// Direct vectors for ActionManager (PKT-401): the unmodified reference's
// TheActionManager asked about pairs of real objects over varied types, players,
// relations, command sources, shroud, status bits, disabled states and
// containment. All data is synthetic.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s19_action_manager.cpp -o <gen>
//   <gen> docs/golden_vectors/S19_ActionManager.json
//
// The fixture helpers are those of gen_s10_movement_states.cpp, included here
// with its main renamed (its link wraps are needed to link and are not reached by
// these questions). No module is replaced.
//
// One row is a scene: the operations that build it and, per command source
// (player, script, AI), one character per question (see answers()).
//
// Not set up: RiderChangeContain (its behaviour is not ported, so a snipe at an
// empty bike has no vector), an unmanned car bomb candidate.
// Not asked: canDoSpecialPower family, canOverrideSpecialPowerDestination,
// canFireWeapon and its forms. canBribeUnit and canCutBuildingPower are constant.
#define main s10_main
#include "gen_s10_movement_states.cpp"
#undef main
#include "Common/ActionManager.h"
#include "GameLogic/Module/DozerAIUpdate.h"
#include "GameLogic/Module/SupplyTruckAIUpdate.h"

// --- data -------------------------------------------------------------------

static std::string a_weapon(const char* name, const char* damage, int range, const char* extra) {
    return std::string("Weapon ") + name + "\n  PrimaryDamage = 10\n  PrimaryDamageRadius = 0\n  AttackRange = " +
           std::to_string(range) + "\n  DamageType = " + damage +
           "\n  WeaponSpeed = 999999\n  DelayBetweenShots = 100\n" + extra + "End\n";
}

static std::string a_powers_ini() {
    auto power = [](const char* name, const char* type, int reload) {
        return std::string("SpecialPower ") + name + "\n  Enum = " + type +
               "\n  ReloadTime = " + std::to_string(reload) + "\nEnd\n";
    };
    return power("AM_CapInf", "SPECIAL_INFANTRY_CAPTURE_BUILDING", 0) +
           power("AM_CapLotus", "SPECIAL_BLACKLOTUS_CAPTURE_BUILDING", 0) +
           power("AM_VHack", "SPECIAL_BLACKLOTUS_DISABLE_VEHICLE_HACK", 0) +
           power("AM_Cash", "SPECIAL_BLACKLOTUS_STEAL_CASH_HACK", 0) +
           power("AM_BHack", "SPECIAL_HACKER_DISABLE_BUILDING", 0) +
           power("AM_SlowCap", "SPECIAL_INFANTRY_CAPTURE_BUILDING", 600000) +
           power("AM_SlowVHack", "SPECIAL_BLACKLOTUS_DISABLE_VEHICLE_HACK", 600000) +
           power("AM_SlowCash", "SPECIAL_BLACKLOTUS_STEAL_CASH_HACK", 600000) +
           power("AM_SlowBHack", "SPECIAL_HACKER_DISABLE_BUILDING", 600000) +
           power("AM_Tnt", "SPECIAL_TANKHUNTER_TNT_ATTACK", 0) + power("AM_Booby", "SPECIAL_BOOBY_TRAP", 0) +
           power("AM_Laser", "SPECIAL_MISSILE_DEFENDER_LASER_GUIDED_MISSILES", 0) +
           power("AM_Bombard", "SPECIAL_BATTLESHIP_BOMBARDMENT", 0) + power("AM_CashHack", "SPECIAL_CASH_HACK", 0) +
           power("AM_Disguise", "SPECIAL_DISGUISE_AS_VEHICLE", 0) + power("AM_Defect", "SPECIAL_DEFECTOR", 0);
}

// canDoSpecialPowerAtObject, asked with and then without the source's own requirements.
static const char* const kAimed[] = {"AM_CapInf", "AM_CapLotus", "AM_VHack",   "AM_Cash",     "AM_BHack",
                                     "AM_Tnt",    "AM_Booby",    "AM_Laser",   "AM_Bombard",  "AM_CashHack",
                                     "AM_Disguise", "AM_Defect"};

static std::string a_weapons_ini() {
    return a_weapon("AM_Gun", "SMALL_ARMS", 100, "") + a_weapon("AM_Short", "SMALL_ARMS", 12, "") +
           a_weapon("AM_Disarm", "DISARM", 100, "  AntiMine = Yes\n  AntiGround = Yes\n");
}

static std::string a_object(const char* name, const char* kind_of, const std::string& body) {
    return std::string("Object ") + name + "\n  KindOf = PRELOAD " + kind_of +
           "\n  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  GeometryHeight = 8\n"
           "  GeometryIsSmall = Yes\n  VisionRange = 60\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n" +
           body + "End\n";
}

static std::string a_mobile(const char* ai, const char* loco) {
    return std::string("  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n  Behavior = ") + ai +
           "  End\n  Locomotor = SET_NORMAL " + loco + "\n";
}

static std::string a_man(const char* name, const char* kind_of, const std::string& extra, int slots = 1,
                         const char* weapons = "    Weapon = PRIMARY AM_Gun\n") {
    std::string body = "  TransportSlotCount = " + std::to_string(slots) + "\n";
    if (weapons[0]) body += std::string("  WeaponSet\n    Conditions = None\n") + weapons + "  End\n";
    body += a_mobile("AIUpdateInterface ModuleTag_AI\n", "S9_Legs") + extra;
    return a_object(name, kind_of, body);
}

static std::string a_power_module(const char* power, int tag) {
    return "  Behavior = SpecialAbility ModuleTag_P" + std::to_string(tag) +
           "\n    SpecialPowerTemplate = " + power + "\n  End\n";
}

static std::string a_collide(const char* module, const char* required, bool building = false) {
    return std::string("  Behavior = ") + module + " ModuleTag_Collide\n    RequiredKindOf = " + required +
           (building ? "\n    BuildingPickup = Yes" : "") + "\n  End\n";
}

static std::string a_contain(const char* contain) { return std::string("  Behavior = ") + contain + "  End\n"; }

static std::string a_dock(const char* module, int boxes) {
    return std::string("  Behavior = ") + module + " ModuleTag_Dock\n    NumberApproachPositions = 2\n" +
           (boxes >= 0 ? "    StartingBoxes = " + std::to_string(boxes) + "\n" : std::string()) + "  End\n";
}

static std::string a_open(const char* extra) {
    return a_contain((std::string("OpenContain ModuleTag_Hold\n    ContainMax = 3\n"
                                  "    AllowInsideKindOf = INFANTRY\n    NumberOfExitPaths = 1\n") + extra).c_str());
}
static std::string a_garrison(int max) {
    return a_contain(("GarrisonContain ModuleTag_Hold\n    ContainMax = " + std::to_string(max) +
                      "\n    AllowInsideKindOf = INFANTRY\n").c_str());
}
static std::string a_transport(int slots) {
    return a_contain(("TransportContain ModuleTag_Hold\n    Slots = " + std::to_string(slots) +
                      "\n    AllowInsideKindOf = INFANTRY\n    NumberOfExitPaths = 1\n").c_str());
}

static std::vector<std::pair<std::string, std::string>> g_defs;
static std::vector<std::string> g_sources, g_targets;

static void def(std::vector<std::string>* list, const std::string& ini) {
    const size_t from = 7;  // "Object "
    const std::string name = ini.substr(from, ini.find('\n') - from);
    g_defs.push_back({name, ini});
    if (list) list->push_back(name);
}

static void build_defs() {
    auto* s = &g_sources;
    auto* t = &g_targets;
    def(s, a_man("AM_Man", "SELECTABLE INFANTRY", ""));
    def(s, a_man("AM_NoSlot", "SELECTABLE INFANTRY", "", 0));
    def(s, a_man("AM_Reject", "SELECTABLE INFANTRY REJECT_UNMANNED NO_GARRISON", ""));
    def(s, a_man("AM_Squad", "SELECTABLE INFANTRY", a_open("")));
    def(s, a_man("AM_Gui", "SELECTABLE INFANTRY IGNORED_IN_GUI", ""));
    def(s, a_man("AM_Nexus", "SELECTABLE INFANTRY MOB_NEXUS", ""));
    def(s, a_man("AM_Quiet", "SELECTABLE INFANTRY", "", 1,
                 "    Weapon = PRIMARY AM_Gun\n    AutoChooseSources = PRIMARY NONE\n"
                 "    AutoChooseSources = SECONDARY NONE\n    AutoChooseSources = TERTIARY NONE\n"));
    def(s, a_man("AM_Unarmed", "SELECTABLE INFANTRY", "", 1, ""));
    def(s, a_man("AM_Capper", "SELECTABLE INFANTRY",
                 a_power_module("AM_CapInf", 1) + a_power_module("AM_BHack", 2) + a_power_module("AM_Tnt", 3) +
                     a_power_module("AM_Booby", 4) + a_power_module("AM_Laser", 5) +
                     a_power_module("AM_Bombard", 6) + a_power_module("AM_CashHack", 7) +
                     a_power_module("AM_Disguise", 8) + a_power_module("AM_Defect", 9)));
    def(s, a_man("AM_Lotus", "SELECTABLE INFANTRY",
                 a_power_module("AM_CapLotus", 1) + a_power_module("AM_VHack", 2) + a_power_module("AM_Cash", 3)));
    def(s, a_man("AM_Slow", "SELECTABLE INFANTRY",
                 a_power_module("AM_SlowCap", 1) + a_power_module("AM_SlowVHack", 2) +
                     a_power_module("AM_SlowCash", 3) + a_power_module("AM_SlowBHack", 4)));
    def(s, a_man("AM_Bomber", "SELECTABLE INFANTRY", a_collide("ConvertToCarBombCrateCollide", "VEHICLE")));
    def(s, a_man("AM_Thief", "SELECTABLE INFANTRY", a_collide("ConvertToHijackedVehicleCrateCollide", "VEHICLE")));
    def(s, a_man("AM_Wrecker", "SELECTABLE INFANTRY", a_collide("SabotageSupplyCenterCrateCollide", "STRUCTURE", true)));
    def(s, a_man("AM_Sapper", "SELECTABLE INFANTRY", a_collide("SabotagePowerPlantCrateCollide", "STRUCTURE", true)));
    def(s, a_object("AM_Dozer", "SELECTABLE VEHICLE DOZER",
                    std::string("  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY AM_Disarm\n  End\n") +
                        a_mobile("DozerAIUpdate ModuleTag_AI\n    RepairHealthPercentPerSecond = 2%\n"
                                 "    BoredTime = 900000\n    BoredRange = 10\n",
                                 "S9_Wheels")));
    def(s, a_object("AM_Car", "SELECTABLE VEHICLE", a_mobile("AIUpdateInterface ModuleTag_AI\n", "S9_Wheels")));
    def(s, a_object("AM_Jet", "SELECTABLE VEHICLE AIRCRAFT",
                    a_mobile("JetAIUpdate ModuleTag_AI\n", "S9_Wings")));
    def(s, a_object("AM_Truck", "SELECTABLE VEHICLE HARVESTER",
                    a_mobile("SupplyTruckAIUpdate ModuleTag_AI\n    MaxBoxes = 3\n", "S9_Wheels")));
    def(s, a_object("AM_Post", "SELECTABLE STRUCTURE", ""));
    def(s, a_object("AM_Rooted", "SELECTABLE INFANTRY IMMOBILE", ""));
    def(s, a_man("AM_Mob", "SELECTABLE INFANTRY SPAWNS_ARE_THE_WEAPONS",
                 "  Behavior = SpawnBehavior ModuleTag_Spawn\n    SpawnTemplateName = AM_Member\n"
                 "    SpawnNumber = 2\n    SpawnReplaceDelay = 600000\n    CanReclaimOrphans = No\n  End\n",
                 1, ""));
    def(s, a_object("AM_Base", "SELECTABLE STRUCTURE SPAWNS_ARE_THE_WEAPONS",
                    a_contain("TransportContain ModuleTag_Hold\n    Slots = 3\n    AllowInsideKindOf = INFANTRY\n"
                              "    PassengersAllowedToFire = Yes\n")));
    def(s, a_object("AM_Carrier", "SELECTABLE VEHICLE",
                    a_transport(3) + a_mobile("AIUpdateInterface ModuleTag_AI\n", "S9_Wheels")));

    def(t, a_object("AT_Apc", "SELECTABLE VEHICLE",
                    a_transport(2) + a_mobile("AIUpdateInterface ModuleTag_AI\n", "S9_Wheels")));
    def(t, a_object("AT_Tank", "SELECTABLE VEHICLE", a_mobile("AIUpdateInterface ModuleTag_AI\n", "S9_Wheels")));
    // Has a car bomb weapon set, so it can be converted. Never unmanned: the
    // reference kills such a vehicle when it loses its pilot.
    def(t, a_object("AT_Wired", "SELECTABLE VEHICLE",
                    std::string("  WeaponSet\n    Conditions = CARBOMB\n    Weapon = PRIMARY AM_Short\n  End\n") +
                        a_mobile("AIUpdateInterface ModuleTag_AI\n", "S9_Wheels")));
    def(t, a_object("AT_Drone", "SELECTABLE VEHICLE DRONE", ""));
    def(t, a_object("AT_Plane", "SELECTABLE VEHICLE AIRCRAFT", a_mobile("JetAIUpdate ModuleTag_AI\n", "S9_Wings")));
    def(t, a_object("AT_Hall", "SELECTABLE STRUCTURE IMMOBILE CAPTURABLE", a_open("")));
    def(t, a_object("AT_Bunker", "SELECTABLE STRUCTURE IMMOBILE", a_garrison(2)));
    def(t, a_object("AT_Barracks", "SELECTABLE STRUCTURE IMMOBILE FS_BARRACKS CAPTURABLE", a_garrison(2)));
    def(t, a_object("AT_Hospital", "SELECTABLE STRUCTURE IMMOBILE HEAL_PAD",
                    a_contain("HealContain ModuleTag_Hold\n    ContainMax = 3\n    TimeForFullHeal = 5000\n"
                              "    AllowInsideKindOf = INFANTRY\n")));
    def(t, a_object("AT_Pad", "SELECTABLE STRUCTURE IMMOBILE REPAIR_PAD", ""));
    def(t, a_object("AT_Field", "SELECTABLE STRUCTURE IMMOBILE FS_AIRFIELD",
                    "  Behavior = ProductionUpdate ModuleTag_Prod\n    NumDoorAnimations = 4\n  End\n"
                    "  Behavior = ParkingPlaceBehavior ModuleTag_Park\n    NumRows = 1\n    NumCols = 2\n    HasRunways = Yes\n  End\n"));
    def(t, a_object("AT_Depot", "STRUCTURE IMMOBILE", a_dock("SupplyWarehouseDockUpdate", 8)));
    def(t, a_object("AT_Empty", "STRUCTURE IMMOBILE", a_dock("SupplyWarehouseDockUpdate", 0)));
    def(t, a_object("AT_Center", "STRUCTURE IMMOBILE FS_SUPPLY_CENTER CASH_GENERATOR CAPTURABLE",
                    a_dock("SupplyCenterDockUpdate", -1)));
    def(t, a_object("AT_Plant", "STRUCTURE IMMOBILE FS_POWER CASH_GENERATOR", ""));
    def(t, a_object("AT_Tech", "STRUCTURE IMMOBILE FS_TECHNOLOGY", ""));
    def(t, a_object("AT_Sealed", "STRUCTURE IMMOBILE FS_TECHNOLOGY IMMUNE_TO_CAPTURE CAPTURABLE", ""));
    def(t, a_object("AT_Bank", "STRUCTURE IMMOBILE CASH_GENERATOR CAPTURABLE", ""));
    def(t, a_object("AT_Hole", "STRUCTURE IMMOBILE REBUILD_HOLE CAPTURABLE CASH_GENERATOR", ""));
    def(t, a_object("AT_Bridge", "STRUCTURE IMMOBILE BRIDGE", ""));
    def(t, a_object("AT_Pier", "STRUCTURE IMMOBILE BRIDGE_TOWER", ""));
    def(t, a_object("AT_Man", "SELECTABLE INFANTRY", ""));
    def(t, a_object("AT_Gui", "SELECTABLE VEHICLE IGNORED_IN_GUI", a_transport(2)));

    // Only riders, members and scouts.
    def(nullptr, a_man("AM_Member", "SELECTABLE INFANTRY", ""));
    def(nullptr, a_man("AM_Sneak", "SELECTABLE INFANTRY STEALTH_GARRISON", ""));
    def(nullptr, a_man("AM_Reach", "SELECTABLE INFANTRY", "", 1, "    Weapon = PRIMARY AM_Short\n"));
    def(nullptr, a_object("AM_Scout", "SELECTABLE INFANTRY", ""));
}

static std::string a_objects_ini() {
    // Members before the mob that names them.
    std::string head, rest;
    for (const auto& d : g_defs) (d.first == "AM_Member" ? head : rest) += d.second;
    return head + rest;
}

// --- scenes -----------------------------------------------------------------

struct Scene {
    std::vector<ObjectID> ids;
    std::string ops;
};

static Team* g_teams[3];

static Object* obj(const Scene& s, int i) { return TheGameLogic->findObjectByID(s.ids[i]); }

static void note(Scene& s, const std::string& op) { s.ops += (s.ops.empty() ? "" : ";") + op; }

static int a_new(Scene& s, const std::string& kind, int player, int x, int y, int z) {
    const ThingTemplate* tt = TheThingFactory->findTemplate(kind.c_str());
    if (!tt) std::exit(3);
    Object* o = TheThingFactory->newObject(tt, g_teams[player]);
    Coord3D p;
    p.x = static_cast<float>(x);
    p.y = static_cast<float>(y);
    p.z = static_cast<float>(z);
    o->setPosition(&p);
    s.ids.push_back(o->getID());
    note(s, "new " + kind + " " + num(player) + " " + num(x) + " " + num(y) + " " + num(z));
    return static_cast<int>(s.ids.size()) - 1;
}

static void a_relation(Scene* s, int a, int b, Relationship r) {
    ThePlayerList->getNthPlayer(a)->setPlayerRelationship(ThePlayerList->getNthPlayer(b), r);
    ThePlayerList->getNthPlayer(b)->setPlayerRelationship(ThePlayerList->getNthPlayer(a), r);
    if (s) note(*s, "rel " + num(a) + " " + num(b) + " " + num(r));
}

static void a_contain_op(Scene& s, int holder, int rider) {
    Object* h = obj(s, holder);
    if (!h || !h->getContain()) return;
    h->getContain()->addToContain(obj(s, rider));
    note(s, "contain " + num(holder) + " " + num(rider));
}

static void a_dead(Scene& s, int i) {
    obj(s, i)->setEffectivelyDead(TRUE);
    note(s, "dead " + num(i));
}
static void a_status(Scene& s, int i, ObjectStatusTypes bit) {
    obj(s, i)->setStatus(MAKE_OBJECT_STATUS_MASK(bit));
    note(s, "status " + num(i) + " " + num(bit));
}
static void a_disable(Scene& s, int i, DisabledType type) {
    if (type == DISABLED_UNMANNED && obj(s, i)->getTemplate()->getName() == "AT_Wired") return;
    obj(s, i)->setDisabled(type);
    note(s, "disable " + num(i) + " " + num(type));
}
static void a_hurt(Scene& s, int i) {
    obj(s, i)->getBodyModule()->setInitialHealth(50);
    note(s, "hurt " + num(i));
}
static void a_boxes(Scene& s, int i) {
    Object* o = obj(s, i);
    SupplyTruckAIInterface* truck = o->getAI() ? o->getAI()->getSupplyTruckAIInterface() : nullptr;
    if (!truck) return;
    truck->gainOneBox(5);
    note(s, "box " + num(i));
}
static void a_build(Scene& s, int builder, int target) {
    Object* b = obj(s, builder);
    Object* t = obj(s, target);
    DozerAIInterface* dozer = b->getAI() ? b->getAI()->getDozerAIInterface() : nullptr;
    if (!dozer) return;
    t->setBuilder(b);
    dozer->newTask(DOZER_TASK_BUILD, t);
    note(s, "build " + num(builder) + " " + num(target));
}
static void a_update(Scene& s) {
    ThePartitionManager->update();
    note(s, "upd");
}
static void a_remove(Scene& s, int i) {
    TheGameLogic->destroyObject(obj(s, i));
    TheGameLogic->processDestroyList();
    note(s, "remove " + num(i));
}

static const int kPerts = 40;
enum { ST_SELF_HURT = 1 };

// One difference from the plain scene.
static void perturb(Scene& s, int p, int src, int tgt, int source_player, int target_player, bool far_away) {
    const int near_x = far_away ? 270 : 66, near_y = far_away ? 270 : 40;
    auto rider = [&](const char* kind, int player, int holder) {
        const int r = a_new(s, kind, player, near_x, near_y, 0);
        a_contain_op(s, holder, r);
    };
    const int enemy = source_player == 1 ? 2 : 1;
    switch (p) {
        case 0: break;
        case 1: a_dead(s, src); break;
        case 2: a_dead(s, tgt); break;
        case 3: a_status(s, src, OBJECT_STATUS_UNDER_CONSTRUCTION); break;
        case 4: a_status(s, tgt, OBJECT_STATUS_UNDER_CONSTRUCTION); break;
        case 5: a_status(s, tgt, OBJECT_STATUS_SOLD); break;
        case 6: a_disable(s, tgt, DISABLED_SUBDUED); break;
        case 7: a_disable(s, tgt, DISABLED_UNMANNED); break;
        case 8: a_disable(s, src, DISABLED_HELD); break;
        case 9: a_status(s, tgt, OBJECT_STATUS_STEALTHED); break;
        case 10: a_status(s, tgt, OBJECT_STATUS_STEALTHED); a_status(s, tgt, OBJECT_STATUS_DETECTED); break;
        case 11: a_status(s, tgt, OBJECT_STATUS_STEALTHED); a_status(s, tgt, OBJECT_STATUS_DISGUISED); break;
        case 12: a_status(s, tgt, OBJECT_STATUS_AIRBORNE_TARGET); break;
        case 13: rider("AM_Man", target_player, tgt); break;
        case 14: rider("AM_Sneak", target_player, tgt); break;
        case 15: rider("AM_Man", source_player, tgt); break;
        case 16: rider("AM_Sneak", enemy, tgt); break;
        case 17: rider("AM_Man", target_player, tgt); rider("AM_Man", target_player, tgt); break;
        case 18: {
            const int carrier = a_new(s, "AM_Carrier", source_player, 40, 52, 0);
            a_contain_op(s, carrier, src);
            break;
        }
        case 19: a_status(s, src, OBJECT_STATUS_DECK_HEIGHT_OFFSET); break;
        case 20: a_boxes(s, src); break;
        case 21: a_status(s, tgt, OBJECT_STATUS_UNDER_CONSTRUCTION); a_build(s, src, tgt); break;
        case 22: {
            // Another dozer of the source's player is building it.
            a_status(s, tgt, OBJECT_STATUS_UNDER_CONSTRUCTION);
            const int other = a_new(s, "AM_Dozer", source_player, 40, 60, 0);
            a_build(s, other, tgt);
            if (pick(2)) a_dead(s, other);
            break;
        }
        case 23: a_status(s, src, OBJECT_STATUS_IS_CARBOMB); break;
        case 24: a_status(s, tgt, OBJECT_STATUS_IS_CARBOMB); break;
        case 25: a_status(s, tgt, OBJECT_STATUS_HIJACKED); break;
        case 26: rider("AM_Man", source_player, src); break;
        case 27: rider("AM_Reach", source_player, src); rider("AM_Man", source_player, src); break;
        case 28: a_status(s, tgt, OBJECT_STATUS_NO_ATTACK); break;
        case 29: a_status(s, src, OBJECT_STATUS_NO_ATTACK); break;
        case 30: a_status(s, tgt, OBJECT_STATUS_MASKED); break;
        case 31: a_disable(s, tgt, DISABLED_HACKED); break;
        case 32: {
            // Park the source at the target if it is an airfield, and fill it.
            Object* field = obj(s, tgt);
            for (BehaviorModule** m = field->getBehaviorModules(); *m; ++m) {
                ParkingPlaceBehaviorInterface* pp = (*m)->getParkingPlaceBehaviorInterface();
                if (!pp) continue;
                const int a = a_new(s, "AM_Jet", target_player, 40, 70, 20);
                const int b = a_new(s, "AM_Jet", target_player, 40, 80, 20);
                for (int i : {a, b}) {
                    ParkingPlaceBehaviorInterface::PPInfo info;
                    if (pp->reserveSpace(s.ids[i], 0.0f, &info)) note(s, "reserve " + num(tgt) + " " + num(i));
                }
                break;
            }
            break;
        }
        case 33: {
            Object* field = obj(s, tgt);
            for (BehaviorModule** m = field->getBehaviorModules(); *m; ++m) {
                ParkingPlaceBehaviorInterface* pp = (*m)->getParkingPlaceBehaviorInterface();
                if (!pp) continue;
                ParkingPlaceBehaviorInterface::PPInfo info;
                if (pp->reserveSpace(s.ids[src], 0.0f, &info)) note(s, "reserve " + num(tgt) + " " + num(src));
                const int a = a_new(s, "AM_Jet", target_player, 40, 70, 20);
                if (pp->reserveSpace(s.ids[a], 0.0f, &info)) note(s, "reserve " + num(tgt) + " " + num(a));
                break;
            }
            break;
        }
        case 34: a_boxes(s, src); a_boxes(s, src); break;
        case 35: {
            const int scout = a_new(s, "AM_Scout", source_player, near_x, near_y + 10, 0);
            a_update(s);
            a_remove(s, scout);
            break;
        }
        case 36: a_status(s, tgt, OBJECT_STATUS_DETECTED); break;
        case 37: a_status(s, src, OBJECT_STATUS_STEALTHED); break;
        case 38: a_disable(s, src, DISABLED_UNMANNED); break;
        case 39: a_dead(s, tgt); a_status(s, tgt, OBJECT_STATUS_UNDER_CONSTRUCTION); break;
    }
}

static const char kAttack[] = "nimp";

static std::string answers(const Object* a, const Object* b, CommandSourceType c) {
    ActionManager& m = *TheActionManager;
    std::string r;
    auto bit = [&](Bool v) { r += v ? '1' : '0'; };
    auto attack = [&](CanAttackResult v) {
        r += v == ATTACKRESULT_NOT_POSSIBLE ? kAttack[0]
             : v == ATTACKRESULT_INVALID_SHOT ? kAttack[1]
             : v == ATTACKRESULT_POSSIBLE_AFTER_MOVING ? kAttack[2]
             : v == ATTACKRESULT_POSSIBLE ? kAttack[3]
                                          : '?';
    };
    bit(m.canGetRepairedAt(a, b, c));
    bit(m.canTransferSuppliesAt(a, b));
    bit(m.canDockAt(a, b, c));
    bit(m.canGetHealedAt(a, b, c));
    bit(m.canRepairObject(a, b, c));
    bit(m.canResumeConstructionOf(a, b, c));
    bit(m.canEnterObject(a, b, c, CHECK_CAPACITY));
    bit(m.canEnterObject(a, b, c, DONT_CHECK_CAPACITY));
    bit(m.canEnterObject(a, b, c, COMBATDROP_INTO));
    attack(m.getCanAttackObject(a, b, c, ATTACK_NEW_TARGET));
    attack(m.getCanAttackObject(a, b, c, ATTACK_NEW_TARGET_FORCED));
    bit(m.canConvertObjectToCarBomb(a, b, c));
    bit(m.canHijackVehicle(a, b, c));
    bit(m.canSabotageBuilding(a, b, c));
    bit(m.canMakeObjectDefector(a, b, c));
    bit(m.canCaptureBuilding(a, b, c));
    bit(m.canDisableVehicleViaHacking(a, b, c, true));
    bit(m.canDisableVehicleViaHacking(a, b, c, false));
    bit(m.canStealCashViaHacking(a, b, c));
    bit(m.canDisableBuildingViaHacking(a, b, c));
    bit(m.canSnipeVehicle(a, b, c));
    bit(m.canGarrison(a, b, c));
    bit(m.canPlayerGarrison(a->getControllingPlayer(), b, c));
    for (int requirements = 1; requirements >= 0; --requirements)
        for (const char* name : kAimed)
            bit(m.canDoSpecialPowerAtObject(a, b, c, TheSpecialPowerStore->findSpecialPowerTemplate(name), 0,
                                            requirements != 0));
    return r;
}

static int index_of(const std::vector<std::string>& list, const char* name) {
    for (size_t i = 0; i < list.size(); ++i)
        if (list[i] == name) return static_cast<int>(i);
    std::exit(3);
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_s19_action_manager <out.json>\n");
        return 2;
    }
    g_state = 0x53313941u;
    build_defs();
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
    TheActionManager = NEW ActionManager;
    w.load_ini(locomotors_ini());
    w.load_ini(a_weapons_ini());
    w.load_ini(a_powers_ini());
    w.load_ini(a_objects_ini());
    w.init_with_neutral_player();
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_HUMAN, FALSE);
    ThePlayerList->getNthPlayer(2)->setPlayerType(PLAYER_COMPUTER, FALSE);
    // The local player owns nothing: no radar or display is told of the shroud.
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));
    g_teams[0] = w.team_neutral;
    g_teams[1] = w.team_a;
    g_teams[2] = w.team_b;
    Pathfinder* pf = TheAI->pathfinder();
    pf->reset();
    PathfindCellInfo::allocateCellInfos();
    pf->newMap();

    // Pairs for which some question can be answered yes.
    const char* const kGood[][2] = {
        {"AM_Man", "AT_Apc"},     {"AM_NoSlot", "AT_Apc"},   {"AM_Man", "AT_Hall"},      {"AM_Man", "AT_Bunker"},
        {"AM_Man", "AT_Barracks"}, {"AM_Man", "AT_Hospital"}, {"AM_Squad", "AT_Bunker"},  {"AM_Squad", "AT_Barracks"},
        {"AM_Man", "AT_Tank"},    {"AM_Carrier", "AT_Tank"},{"AM_Man", "AT_Plant"},     {"AM_Car", "AT_Pad"},
        {"AM_Jet", "AT_Field"},   {"AM_Dozer", "AT_Hall"},   {"AM_Dozer", "AT_Bank"},    {"AM_Dozer", "AT_Pier"},
        {"AM_Truck", "AT_Depot"}, {"AM_Truck", "AT_Empty"},  {"AM_Truck", "AT_Center"},  {"AM_Capper", "AT_Hall"},
        {"AM_Capper", "AT_Barracks"}, {"AM_Capper", "AT_Tech"}, {"AM_Capper", "AT_Sealed"}, {"AM_Capper", "AT_Bank"},
        {"AM_Capper", "AT_Hole"}, {"AM_Lotus", "AT_Bank"},   {"AM_Lotus", "AT_Center"},  {"AM_Lotus", "AT_Tank"},
        {"AM_Lotus", "AT_Apc"},   {"AM_Lotus", "AT_Hall"},   {"AM_Lotus", "AT_Hole"},    {"AM_Slow", "AT_Bank"},
        {"AM_Slow", "AT_Tank"},   {"AM_Bomber", "AT_Wired"},{"AM_Thief", "AT_Tank"},    {"AM_Thief", "AT_Drone"},
        {"AM_Thief", "AT_Plane"}, {"AM_Wrecker", "AT_Center"}, {"AM_Sapper", "AT_Plant"}, {"AM_Dozer", "AT_Tank"},
        {"AM_Mob", "AT_Tank"},    {"AM_Base", "AT_Tank"},    {"AM_Carrier", "AT_Man"},   {"AM_Quiet", "AT_Tank"},
        {"AM_Man", "AT_Gui"},     {"AM_Reject", "AT_Tank"},  {"AM_Reject", "AT_Bunker"}, {"AM_Man", "AT_Field"},
    };
    const int kGoodCount = static_cast<int>(sizeof(kGood) / sizeof(kGood[0]));

    struct Spec {
        int src, tgt, owner, pert, player;
        bool far_away, hurt_src, hurt_tgt, self;
    };
    std::vector<Spec> specs;
    const int ns = static_cast<int>(g_sources.size()), nt = static_cast<int>(g_targets.size());
    // Owners: 0 the source's player, 1 the other as enemy, 2 as ally, 3 as
    // neutral, 4 the neutral player.
    for (int s = 0; s < ns; ++s)
        for (int t = 0; t < nt; ++t) {
            specs.push_back({s, t, 0, 0, 1, false, true, true, false});
            specs.push_back({s, t, 1, 0, 1, false, true, true, false});
            specs.push_back({s, t, 2 + static_cast<int>(pick(3)), 0, 1 + static_cast<int>(pick(2)), false,
                             pick(4) != 0, pick(4) != 0, false});
        }
    for (int g = 0; g < kGoodCount; ++g) {
        const int s = index_of(g_sources, kGood[g][0]), t = index_of(g_targets, kGood[g][1]);
        for (int p = 0; p < kPerts; ++p)
            for (int owner = 0; owner < 2; ++owner) specs.push_back({s, t, owner, p, 1, false, true, true, false});
        for (int owner = 0; owner < 5; ++owner) {
            specs.push_back({s, t, owner, 0, 1, true, true, true, false});
            specs.push_back({s, t, owner, 35, 1, true, true, true, false});
            specs.push_back({s, t, owner, 0, 2, true, true, true, false});
            specs.push_back({s, t, owner, 0, 2, false, true, true, false});
        }
        specs.push_back({s, t, 1, 0, 1, false, false, true, false});
        specs.push_back({s, t, 0, 0, 1, false, false, true, false});
        specs.push_back({s, t, 0, 0, 1, false, true, false, false});
    }
    for (int s = 0; s < ns; ++s) specs.push_back({s, 0, 0, 0, 1, false, true, true, true});
    for (int i = 0; i < 1500; ++i) {
        const int g = static_cast<int>(pick(kGoodCount));
        specs.push_back({index_of(g_sources, kGood[g][0]), index_of(g_targets, kGood[g][1]),
                         static_cast<int>(pick(5)), -1, 1 + static_cast<int>(pick(2)), pick(5) == 0, pick(5) != 0,
                         pick(5) != 0, false});
    }

    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };
    std::fprintf(out,
                 "{\"vector_count\":%d,\"locomotors\":\"%s\",\"weapons\":\"%s\",\"powers\":\"%s\",\"objects\":\"%s\","
                 "\"vectors\":[\n",
                 static_cast<int>(specs.size()), escape(locomotors_ini()).c_str(), escape(a_weapons_ini()).c_str(),
                 escape(a_powers_ini()).c_str(), escape(a_objects_ini()).c_str());

    for (size_t v = 0; v < specs.size(); ++v) {
        const Spec& k = specs[v];
        Scene s;
        ThePartitionManager->reset();
        ThePartitionManager->init();
        TheGameLogic->*access_member(Wp51GLFrameTag()) = 100;
        InitRandom(1);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));
        a_relation(nullptr, 1, 2, ENEMIES);
        const int source_player = k.player;
        const int other = source_player == 1 ? 2 : 1;
        int target_player = source_player;
        if (k.owner >= 1 && k.owner <= 3) target_player = other;
        if (k.owner == 4) target_player = 0;
        if (k.owner == 2) a_relation(&s, 1, 2, ALLIES);
        if (k.owner == 3) a_relation(&s, 1, 2, NEUTRAL);
        const std::string& src_kind = g_sources[k.src];
        const int src_z = src_kind == "AM_Jet" && pick(8) != 0 ? 30 : 0;
        const int src = a_new(s, src_kind, source_player, 40, 40, src_z);
        const int tgt = k.self ? src
                               : a_new(s, g_targets[k.tgt], target_player, k.far_away ? 270 : 66,
                                       k.far_away ? 270 : 40, 0);
        if (k.hurt_src) a_hurt(s, src);
        if (k.hurt_tgt && !k.self) a_hurt(s, tgt);
        if (k.pert >= 0) {
            perturb(s, k.pert, src, tgt, source_player, target_player, k.far_away);
        } else {
            // A few differences at once.
            for (int n = 1 + static_cast<int>(pick(3)); n > 0; --n)
                perturb(s, static_cast<int>(pick(kPerts)), src, tgt, source_player, target_player, k.far_away);
        }
        a_update(s);
        const Object* a = obj(s, src);
        const Object* b = obj(s, tgt);
        if (!a || !b) return 5;
        const std::string row = answers(a, b, CMD_FROM_PLAYER) + "," + answers(a, b, CMD_FROM_SCRIPT) + "," +
                                answers(a, b, CMD_FROM_AI);
        std::fprintf(out, "%s{\"v\":%d,\"q\":\"%d %d\",\"ops\":\"%s\",\"a\":\"%s\"}", v ? ",\n" : "",
                     static_cast<int>(v), src, tgt, s.ops.c_str(), row.c_str());
        std::fflush(out);

        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        w.flush_destroy_list();
        if (TheGameLogic->getFirstObject()) w.flush_destroy_list();
        pf->processPathfindQueue();
        if (TheGameLogic->getFirstObject()) return 4;
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return std::rename(tmp.c_str(), argv[1]) == 0 ? 0 : 1;
}
