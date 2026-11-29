// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-371 SpectreGunshipUpdate: the unmodified module on gunships with
// an unmodified OpenContain and special power module, among targets of two players.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_spectre_gunship_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-371.json
//
// The AI is the real AIUpdateInterface with aiDoCommand recorded. After every operation a
// row records the logic seed, the orders and sleep time of the operation, every object's
// health, position, disabled and destroyed state, and for the gunship its save bytes and
// CRC, its special power module's save bytes, three model conditions and its current
// locomotor. The ground is flat.
//
// Not covered: radius decals, sounds and particles (the client's), loading a save, a
// gunship without an AI.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/SpecialPower.h"
#include "Common/Team.h"
#include "GameClient/Drawable.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Locomotor.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Module/SpecialPowerModule.h"
#include "GameLogic/Module/SpectreGunshipUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <map>
#include <sstream>
#include <string>
#include <vector>

#define ACCESS(tag, cls, field, member)              \
    struct tag { using type = field cls::*; };       \
    template struct MemberAccess<tag, &cls::member>; \
    inline tag::type access_member(tag);
#define M(obj, tag) ((obj)->*access_member(tag()))
ACCESS(LocoFlagsTag, Locomotor, UnsignedInt, m_flags)

struct ExposedFactory : public ModuleFactory { using ModuleFactory::addModuleInternal; };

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

static std::ostringstream g_orders;

class RecAI : public AIUpdateInterface {
    MEMORY_POOL_GLUE_WITH_EXPLICIT_CREATE(RecAI, "OracleGunRecAI", 64, 64)
public:
    RecAI(Thing* thing, const ModuleData* data) : AIUpdateInterface(thing, data) {}
    void aiDoCommand(const AICommandParms* parms) override {
        const unsigned me = static_cast<unsigned>(getObject()->getID());
        const int source = static_cast<int>(parms->m_cmdSource);
        const Coord3D& p = parms->m_pos;
        if (parms->m_cmd == AICMD_MOVE_TO_POSITION) {
            g_orders << " M " << me << ' ' << bits(p.x) << ' ' << bits(p.y) << ' ' << bits(p.z) << ' ' << source;
        } else if (parms->m_cmd == AICMD_ATTACK_OBJECT) {
            g_orders << " A " << me << ' ' << static_cast<unsigned>(parms->m_obj->getID()) << ' '
                     << parms->m_intValue << ' ' << source;
        } else if (parms->m_cmd == AICMD_ATTACK_POSITION) {
            g_orders << " P " << me << ' ' << bits(p.x) << ' ' << bits(p.y) << ' ' << bits(p.z) << ' '
                     << parms->m_intValue << ' ' << source;
        } else {
            g_orders << " ? " << me << ' ' << static_cast<int>(parms->m_cmd);
        }
    }
};
RecAI::~RecAI() {}

static Module* make_rec_ai(Thing* t, const ModuleData* d) { return newInstance(RecAI)(t, d); }

static const int kShips = 8;

struct ShipData {
    int rate, lag, orbit_time;
    const char* slope;
    int orbit_radius, attack_radius, reticle, strafe;
    const char* howitzer;
    const char* offset;
    const char* gattling;
    bool contain;
    int clearing;
};

static const ShipData kShipData[kShips] = {
    {100, 0, 1500, "0.7", 100, 200, 25, 20, "SG_Howitzer", "20", "SG_Gattling", true, 2000},
    {1, 1, 800, "0.2", 60, 150, 40, 5, "SG_Howitzer", "7.5", "SG_Gattling", true, 2000},
    {200, 2, 3000, "0.95", 80, 90, 25, 60, "SG_Howitzer", "0", "SG_Gattling", true, 120},
    {100, 0, 2000, "0.6", 50, 250, 60, 30, "SG_NoSuchWeapon", "20", "SG_Gattling", true, 2000},
    {0, 0, 1200, "0.7", 100, 200, 25, 20, "SG_Howitzer", "20", "SG_Gattling", true, 2000},
    {1, 0, 2500, "0.5", 70, 220, 30, 15, "None", "20", "SG_NoSuchThing", true, 2000},
    {100, 0, 2500, "0.8", 40, 200, 50, 10, "SG_Howitzer", "12", "SG_Gattling", false, 2000},
    {1, 3, 5000, "0.65", 120, 300, 80, 100, "SG_Howitzer", "3", "SG_Gattling", true, 260},
};

// The ships, then the targets.
static const char* const kTargets[] = {"SG_Tank", "SG_Hut", "SG_Prop"};

static std::string objects_ini() {
    std::ostringstream s;
    const char* body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 1000\n    InitialHealth = 1000\n  End\n";
    const char* geom = "  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  GeometryHeight = 8\n  GeometryIsSmall = No\n";
    const char* ai = "  Behavior = OracleGunAI ModuleTag_AI\n  End\n";
    s << "Locomotor SG_Orbit\n  Surfaces = AIR\n  Speed = 60\n  TurnRate = 180\n  Acceleration = 60\n"
         "  Braking = 60\n  MinSpeed = 0\n  Lift = 100\n  PreferredHeight = 70\nEnd\n"
         "Locomotor SG_Rush\n  Surfaces = AIR\n  Speed = 120\n  TurnRate = 180\n  Acceleration = 120\n"
         "  Braking = 120\n  MinSpeed = 0\n  Lift = 100\n  PreferredHeight = 90\nEnd\n"
         "Weapon SG_ShipGun\n  PrimaryDamage = 5\n  AttackRange = 2000\n  DelayBetweenShots = 500\nEnd\n"
         "Weapon SG_Howitzer\n  PrimaryDamage = 40\n  PrimaryDamageRadius = 45\n  SecondaryDamage = 10\n"
         "  SecondaryDamageRadius = 90\n  AttackRange = 2000\n  DamageType = EXPLOSION\n"
         "  DeathType = EXPLODED\n  WeaponSpeed = 999999999\n  DelayBetweenShots = 500\n  ClipSize = 0\nEnd\n"
         "SpecialPower P_SP0\n  Enum = SPECIAL_DAISY_CUTTER\n  ReloadTime = 3000\nEnd\n";
    for (int i = 0; i < kShips; ++i) {
        const ShipData& d = kShipData[i];
        s << "Object SG_Ship" << i << "\n  KindOf = SELECTABLE VEHICLE AIRCRAFT\n" << geom
          << "  VisionRange = 0\n  ShroudClearingRange = " << d.clearing << "\n" << body << ai
          << "  Locomotor = SET_NORMAL SG_Orbit\n  Locomotor = SET_PANIC SG_Rush\n"
          << "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY SG_ShipGun\n  End\n";
        if (d.contain) s << "  Behavior = OpenContain ModuleTag_Hold\n    ContainMax = 5\n  End\n";
        s << "  Behavior = SpecialAbility ModuleTag_SP\n    SpecialPowerTemplate = P_SP0\n"
             "    UpdateModuleStartsAttack = Yes\n  End\n"
          << "  Behavior = SpectreGunshipUpdate ModuleTag_Gun\n    SpecialPowerTemplate = P_SP0\n"
          << "    GattlingTemplateName = " << d.gattling << "\n    HowitzerFiringRate = " << d.rate
          << "\n    HowitzerFollowLag = " << d.lag << "\n    OrbitTime = " << d.orbit_time
          << "\n    OrbitInsertionSlope = " << d.slope << "\n    GunshipOrbitRadius = " << d.orbit_radius
          << "\n    AttackAreaRadius = " << d.attack_radius << "\n    TargetingReticleRadius = " << d.reticle
          << "\n    StrafingIncrement = " << d.strafe << "\n    HowitzerWeaponTemplate = " << d.howitzer
          << "\n    RandomOffsetForHowitzer = " << d.offset << "\n  End\nEnd\n";
    }
    s << "Object SG_Gattling\n  KindOf = INFANTRY\n" << geom << body << ai
      << "  Locomotor = SET_NORMAL SG_Orbit\nEnd\n";
    s << "Object SG_Tank\n  KindOf = SELECTABLE VEHICLE\n" << geom << body << ai
      << "  Locomotor = SET_NORMAL SG_Orbit\nEnd\n";
    s << "Object SG_Hut\n  KindOf = SELECTABLE STRUCTURE\n" << geom << body << "End\n";
    s << "Object SG_Prop\n  KindOf = INERT\n" << geom << "End\n";
    return s.str();
}

static SpectreGunshipUpdate* module_of(Object* o) {
    if (!o) return nullptr;
    static NameKeyType key = NAMEKEY("SpectreGunshipUpdate");
    return static_cast<SpectreGunshipUpdate*>(o->findUpdateModule(key));
}

static SpecialPowerModule* power_of(Object* o) {
    if (!o) return nullptr;
    for (BehaviorModule** m = o->getBehaviorModules(); *m; ++m)
        if (SpecialPowerModule* p = dynamic_cast<SpecialPowerModule*>(*m)) return p;
    return nullptr;
}

static bool g_ordered = false;

static std::string row(const std::string& did) {
    std::ostringstream s;
    s << hex32(GetGameLogicRandomSeedCRC()) << ';' << did;
    std::map<ObjectID, Object*> live;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
    for (auto& [id, o] : live) {
        s << ";" << static_cast<unsigned>(id) << ":" << (o->getBodyModule() ? bits(o->getBodyModule()->getHealth()) : 0)
          << ',' << bits(o->getPosition()->x) << ',' << bits(o->getPosition()->y) << ','
          << (o->isDisabledByType(DISABLED_PARALYZED) ? 1 : 0) << (o->isEffectivelyDead() ? 1 : 0);
        if (SpectreGunshipUpdate* m = module_of(o)) {
            uint32_t unused = 0;
            s << ":m" << hex32(oracle_wp51::World::snapshot_crc(m)) << ","
              << oracle_wp51::World::snapshot_save_hex(m, &unused);
            if (SpecialPowerModule* p = power_of(o)) {
                uint32_t other = 0;
                s << ":p" << oracle_wp51::World::snapshot_save_hex(p, &other);
            }
            const ModelConditionFlags& f = o->getDrawable()->getModelConditionFlags();
            s << ":f" << (f.test(MODELCONDITION_JETAFTERBURNER) ? 1 : 0) << (f.test(MODELCONDITION_DOOR_1_OPENING) ? 1 : 0)
              << (f.test(MODELCONDITION_DOOR_1_CLOSING) ? 1 : 0);
            if (g_ordered) {
                AIUpdateInterface* ship = o->getAIUpdateInterface();
                const UnsignedInt flags = M(ship->getCurLocomotor(), LocoFlagsTag);
                s << ":l" << bits(ship->getCurLocomotor()->getMaxSpeedForCondition(BODY_PRISTINE)) << ',' << flags;
            }
        }
    }
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_spectre_gunship_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    (TheModuleFactory->*(&ExposedFactory::addModuleInternal))(
        make_rec_ai, AIUpdateInterface::friend_newModuleData, MODULETYPE_BEHAVIOR,
        "OracleGunAI", AIUpdateInterface::getInterfaceMask());
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Team* teams[3] = {w.team_a, w.team_b, ThePlayerList->getNeutralPlayer()->getDefaultTeam()};
    Player* owner = w.team_a->getControllingPlayer();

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

    const int kScenarios = 200;
    const int kSteps = 40;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini().substr(objects_ini().find("Object "))).c_str());

    int orbits = 0, departed = 0, destroyed = 0, attacks = 0, plinks = 0, howitzers = 0, scripted = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt start = 1 + pick(1000);
        UnsignedInt frame = start;
        const UnsignedInt seed = 1 + pick(1000000000);
        const bool human = pick(3) == 0;
        owner->setPlayerType(human ? PLAYER_HUMAN : PLAYER_COMPUTER, FALSE);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));
        g_ordered = false;

        const int kind = static_cast<int>(pick(kShips));
        const Real sx = 300.0f + pick(800) * 0.5f, sy = 300.0f + pick(800) * 0.5f;
        std::ostringstream spawns;
        Object* ship = TheThingFactory->newObject(
            TheThingFactory->findTemplate(("SG_Ship" + std::to_string(kind)).c_str()), teams[0]);
        Coord3D pos = {sx, sy, 0.0f};
        ship->setPosition(&pos);
        const ObjectID ship_id = ship->getID();
        spawns << kind << "," << bits(sx) << "," << bits(sy);

        // The targets stand around one spot, which the first order aims near.
        const Real cx = 400.0f + pick(400) * 0.5f, cy = 400.0f + pick(400) * 0.5f;
        std::vector<ObjectID> others;
        const int crowd = 2 + static_cast<int>(pick(7));
        for (int i = 0; i < crowd; ++i) {
            const int what = pick(10) < 6 ? 0 : (pick(3) < 2 ? 1 : 2);
            const int team = pick(10) < 7 ? 1 : static_cast<int>(pick(3));
            const unsigned reach = pick(3) ? 120 : 500;
            const Real x = cx - reach * 0.5f + pick(reach), y = cy - reach * 0.5f + pick(reach);
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(kTargets[what]), teams[team]);
            Coord3D at = {x, y, 0.0f};
            o->setPosition(&at);
            spawns << " " << what << "," << team << "," << bits(x) << "," << bits(y);
            others.push_back(o->getID());
        }
        ThePartitionManager->update();
        InitRandom(seed);

        std::ostringstream ops, rows;
        rows << row("");
        for (int step = 0; step < kSteps; ++step) {
            const uint32_t roll = pick(100);
            char op = roll < 50 ? 'U' : roll < 60 ? 'M' : roll < 66 ? 'I' : roll < 71 ? 'O' : roll < 78 ? 'G'
                    : roll < 82 ? 'S' : roll < 85 ? 'K' : roll < 89 ? 'F' : roll < 94 ? 'T' : roll < 97 ? 'R'
                    : roll < 99 ? 'D' : 'V';
            if (step == 0) op = 'I';
            unsigned a = 0, b = 0, c = 0;
            ThePartitionManager->update();
            g_orders.str("");
            std::string did;
            ship = TheGameLogic->findObjectByID(ship_id);
            SpectreGunshipUpdate* m = module_of(ship);
            frame += pick(3) ? 50 : (pick(4) ? 100 : 1);
            if (pick(2)) frame = (frame / 200 + 1) * 200;
            if (op == 'F') frame += 200 + pick(1500);
            TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
            a = frame;
            if (op == 'U') {
                if (m) {
                    const UpdateSleepTime sleep = m->update();
                    did = std::to_string(static_cast<unsigned>(sleep)) + g_orders.str();
                    const std::string& o = g_orders.str();
                    if (o.find(" A ") != std::string::npos) ++attacks;
                    if (o.find(" P ") != std::string::npos) ++plinks;
                }
            } else if (op == 'I') {
                b = static_cast<unsigned>(cx - 40 + pick(80));
                c = static_cast<unsigned>(cy - 40 + pick(80));
                const bool script = pick(4) == 0;
                if (ship) {
                    Coord3D target = {static_cast<Real>(b), static_cast<Real>(c), 0.0f};
                    if (script) ++scripted;
                    power_of(ship)->doSpecialPowerAtLocation(&target, INVALID_ANGLE, script ? 0x00040000u : 0u);
                    g_ordered = true;
                    did = g_orders.str();
                }
                if (script) b += 100000;
            } else if (op == 'M') {
                // Near the target, on the orbit, anywhere, or off the map.
                const uint32_t where = pick(10);
                if (where < 7) {
                    b = static_cast<unsigned>(cx - 80 + pick(160));
                    c = static_cast<unsigned>(cy - 80 + pick(160));
                } else if (where < 8) {
                    b = pick(1000);
                    c = pick(1000);
                } else {
                    b = 1001 + pick(100);
                    c = pick(1000);
                }
                if (ship) {
                    Coord3D to = {static_cast<Real>(b), static_cast<Real>(c), 0.0f};
                    ship->setPosition(&to);
                }
            } else if (op == 'O') {
                const unsigned reach = pick(3) ? 100 : 600;
                b = static_cast<unsigned>(cx - reach * 0.5f + pick(reach));
                c = static_cast<unsigned>(cy - reach * 0.5f + pick(reach));
                Coord3D to = {static_cast<Real>(b), static_cast<Real>(c), 0.0f};
                if (m) m->setSpecialPowerOverridableDestination(&to);
            } else if (op == 'G') {
                // The gattling starts or stops firing.
                b = pick(4) ? 1 : 0;
                for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) {
                    if (o->getTemplate()->getName() != "SG_Gattling") continue;
                    if (b) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_IS_FIRING_WEAPON));
                    else o->clearStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_IS_FIRING_WEAPON));
                }
            } else if (op == 'R') {
                b = pick(360);
                if (ship) ship->setOrientation(static_cast<Real>(b) * 0.0174532925f);
            } else if (op == 'D') {
                b = pick(2);
                if (ship) {
                    if (b) ship->setDisabled(DISABLED_HACKED);
                    else ship->clearDisabled(DISABLED_HACKED);
                }
            } else if (op == 'V') {
                if (ship) ship->kill();
            } else if (op == 'S' || op == 'K' || op == 'T') {
                b = static_cast<unsigned>(others[pick(static_cast<uint32_t>(others.size()))]);
                Object* o = TheGameLogic->findObjectByID(static_cast<ObjectID>(b));
                if (op == 'S') {
                    c = pick(3);
                    if (o) {
                        o->clearStatus(MAKE_OBJECT_STATUS_MASK2(OBJECT_STATUS_STEALTHED, OBJECT_STATUS_DETECTED));
                        if (c) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_STEALTHED));
                        if (c == 2) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_DETECTED));
                    }
                } else if (op == 'K') {
                    if (o && o->getBodyModule()) o->kill();
                } else {
                    c = pick(120);
                    if (o) {
                        Coord3D to = {cx - 60 + c, cy + 60 - c, 0.0f};
                        o->setPosition(&to);
                    }
                }
            }
            TheGameLogic->processDestroyList();
            ops << (step ? " " : "") << op << a << "." << b << "." << c;
            const std::string r = row(did);
            rows << "|" << r;
            if (r.find("01000000", r.find(":m")) != std::string::npos) ++orbits;
            if (op == 'U' && g_ordered && module_of(TheGameLogic->findObjectByID(ship_id)) && !module_of(TheGameLogic->findObjectByID(ship_id))->isActive()) ++departed;
            if (op == 'U' && m && !TheGameLogic->findObjectByID(ship_id)) ++destroyed;
            if (did.find(" P ") != std::string::npos || did.find(" A ") != std::string::npos) ++howitzers;
        }
        std::fprintf(out, "%s{\"i\":%d,\"start\":%u,\"cx\":%u,\"cy\":%u,\"seed\":%u,\"human\":%d,\"spawns\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, static_cast<unsigned>(start), bits(cx), bits(cy), static_cast<unsigned>(seed),
                     human ? 1 : 0, spawns.str().c_str(), ops.str().c_str(), rows.str().c_str());

        std::vector<Object*> rest;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) rest.push_back(o);
        for (Object* o : rest) TheGameLogic->destroyObject(o);
        ThePartitionManager->processEntirePendingUndoShroudRevealQueue();
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    if (std::fclose(out) != 0) return 1;
    std::fprintf(stderr, "orbit rows %d departing %d destroyed %d attacks %d positions %d scripted %d (%d)\n", orbits,
                 departed, destroyed, attacks, plinks, scripted, howitzers);
    if (!orbits || !departed || !howitzers || !destroyed || !attacks || !plinks || !scripted) return 5;
    return std::rename(tmp.c_str(), argv[1]) ? 1 : 0;
}
