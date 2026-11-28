// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-318 DemoTrapUpdate: the unmodified module on a trap among
// enemies, friends and neutrals in a small world.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_demo_trap_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-318.json
//
// Each vector is a script of operations; the module's update is called directly. After
// every operation a row records the logic seed, every live object (id, template,
// status, effectively dead, health, current weapon slot) and the trap module's save
// bytes and CRC. The ground is flat at height 0.
//
// Not covered: a trap without a weapon in the current slot (the reference dereferences
// it) and loading a save.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/DemoTrapUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/Weapon.h"

#include <cstdio>
#include <cstring>
#include <map>
#include <sstream>
#include <string>
#include <vector>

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

static const char* const kTemplates[] = {"DT_TrapA", "DT_TrapB",  "DT_TrapC", "DT_Inf",   "DT_Veh",
                                         "DT_Drone", "DT_Dozer", "DT_Worker", "DT_Block"};
static const int kTemplateCount = 9;

static std::string weapon(const char* name, int damage, int radius, const char* type) {
    std::ostringstream s;
    s << "Weapon " << name << "\n  PrimaryDamage = " << damage << "\n  PrimaryDamageRadius = " << radius
      << "\n  AttackRange = 120\n  DamageType = " << type
      << "\n  DeathType = EXPLODED\n  RadiusDamageAffects = ALLIES ENEMIES NEUTRALS\nEnd\n";
    return s.str();
}

static std::string weapons_ini() {
    return weapon("DT_Blast", 45, 30, "EXPLOSION") + weapon("DT_Dummy", 1, 0, "SMALL_ARMS") +
           weapon("DT_Defuse", 1, 0, "DISARM");
}

static std::string object_ini(const char* name, const char* kind_of, int health, const std::string& rest) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = 6\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = " << health << "\n    InitialHealth = " << health
      << "\n  End\n"
      << rest << "End\n";
    return s.str();
}

static const char* const kDestroyDie = "  Behavior = DestroyDie ModuleTag_Die\n  End\n";

static std::string trap(const char* name, const char* fields, const char* die) {
    return object_ini(name, "STRUCTURE IMMOBILE DEMOTRAP", 60,
                      std::string("  WeaponSet\n    Conditions = VETERAN\n    Weapon = PRIMARY DT_Dummy\n"
                                  "    Weapon = SECONDARY DT_Dummy\n    Weapon = TERTIARY DT_Dummy\n  End\n"
                                  "  Behavior = DemoTrapUpdate ModuleTag_Trap\n"
                                  "    DetonationWeaponSlot = PRIMARY\n    ProximityModeWeaponSlot = SECONDARY\n"
                                  "    ManualModeWeaponSlot = TERTIARY\n    DetonationWeapon = DT_Blast\n") +
                          fields + "  End\n" + die);
}

static std::string armed(const char* weapon_name) {
    return std::string("  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY ") + weapon_name + "\n  End\n" +
           kDestroyDie;
}

static std::string objects_ini() {
    return trap("DT_TrapA",
                "    DefaultProximityMode = Yes\n    TriggerDetonationRange = 40\n    ScanRate = 100\n"
                "    IgnoreTargetTypes = DRONE PROJECTILE\n    DetonateWhenKilled = Yes\n",
                "") +
           trap("DT_TrapB",
                "    TriggerDetonationRange = 25.5\n    AutoDetonationWithFriendsInvolved = Yes\n",
                kDestroyDie) +
           trap("DT_TrapC", "    DefaultProximityMode = Yes\n    TriggerDetonationRange = 55\n    ScanRate = 40\n", "") +
           object_ini("DT_Inf", "SELECTABLE INFANTRY", 90, armed("DT_Dummy")) +
           object_ini("DT_Veh", "SELECTABLE VEHICLE", 200, armed("DT_Dummy")) +
           object_ini("DT_Drone", "VEHICLE DRONE", 40, armed("DT_Dummy")) +
           object_ini("DT_Dozer", "SELECTABLE VEHICLE DOZER", 150, armed("DT_Defuse")) +
           object_ini("DT_Worker", "SELECTABLE INFANTRY DOZER", 80, armed("DT_Dummy")) +
           object_ini("DT_Block", "STRUCTURE", 5000, "");
}

static int template_index(const Object* o) {
    for (int i = 0; i < kTemplateCount; ++i)
        if (o->getTemplate()->getName() == kTemplates[i]) return i;
    return -1;
}

struct Scene {
    oracle_wp51::World& w;
    ObjectID trap_id = INVALID_ID;

    Object* find(ObjectID id) const { return TheGameLogic->findObjectByID(id); }
    DemoTrapUpdate* module() const {
        Object* o = find(trap_id);
        if (!o) return nullptr;
        static NameKeyType key = NAMEKEY("DemoTrapUpdate");
        return static_cast<DemoTrapUpdate*>(o->findUpdateModule(key));
    }

    std::string row() {
        std::ostringstream s;
        s << hex32(GetGameLogicRandomSeedCRC());
        std::map<ObjectID, Object*> live;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
        for (auto& [id, o] : live) {
            std::string status;
            for (int bit = 0; bit < OBJECT_STATUS_COUNT; ++bit)
                if (o->getStatusBits().test(bit)) status += std::to_string(bit) + ".";
            WeaponSlotType slot = PRIMARY_WEAPON;
            const Bool has_weapon = o->getCurrentWeapon(&slot) != nullptr;
            s << ";" << static_cast<unsigned>(id) << ":" << template_index(o) << ":" << status << ":"
              << (o->isEffectivelyDead() ? 1 : 0) << ":" << hex32(bits(o->getBodyModule()->getHealth())) << ":"
              << (has_weapon ? static_cast<int>(slot) : -1);
        }
        if (DemoTrapUpdate* m = module()) {
            uint32_t unused = 0;
            const std::string save = oracle_wp51::World::snapshot_save_hex(m, &unused);
            s << ";m" << hex32(oracle_wp51::World::snapshot_crc(m)) << ":" << save;
        }
        return s.str();
    }
};

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_demo_trap_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheTerrainLogic = NEW oracle_wp51::OracleTerrainLogic;
    TheTerrainLogic->init();
    w.load_ini(weapons_ini());
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Team* neutral = ThePlayerList->getNeutralPlayer()->getDefaultTeam();
    // Owner, enemy, neutral.
    Team* teams[3] = {w.team_a, w.team_b, neutral};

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

    const int kScenarios = 300;
    std::fprintf(out, "{\"vector_count\":%d,\"weapons\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(weapons_ini()).c_str(), escape(objects_ini()).c_str());

    int detonated = 0, proximity = 0, killed = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 1 + pick(100000);
        const UnsignedInt seed = 1 + pick(1000000000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));

        Scene scene{w};
        std::ostringstream spawns;
        std::vector<ObjectID> ids;
        auto spawn = [&](int kind, int team, Real x, Real y, Real z) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(kTemplates[kind]), teams[team]);
            Coord3D pos = {x, y, z};
            o->setPosition(&pos);
            spawns << (spawns.tellp() > 0 ? " " : "") << kind << "," << team << "," << bits(x) << "," << bits(y)
                   << "," << bits(z);
            ids.push_back(o->getID());
            return o->getID();
        };
        const Real tx = 500.0f, ty = 500.0f;
        scene.trap_id = spawn(scenario % 3, 0, tx, ty, 0.0f);
        // Mostly far away at first, so that the trap lives for a while.
        const int crowd = 1 + static_cast<int>(pick(5));
        for (int i = 0; i < crowd; ++i) {
            const int kind = 3 + static_cast<int>(pick(6));
            const int team = pick(10) < 8 ? 1 : static_cast<int>(pick(3));
            const Real x = tx + 80.0f + pick(100) * 0.5f, y = ty - 60.0f + pick(240) * 0.5f;
            spawn(kind, team, x, y, pick(5) == 0 ? 4.0f : 0.0f);
        }

        std::ostringstream ops, rows;
        rows << scene.row();
        const int steps = 24;
        for (int step = 0; step < steps; ++step) {
            DemoTrapUpdate* m = scene.module();
            if (!m) break;
            Object* me = scene.find(scene.trap_id);
            char op = 'U';
            const uint32_t roll = pick(100);
            if (roll < 40) op = 'U';
            else if (roll < 70) op = 'M';
            else if (roll < 77) op = 'W';
            else if (roll < 81) op = 'C';
            else if (roll < 84) op = 'S';
            else if (roll < 91) op = 'A';
            else if (roll < 95) op = 'K';
            else if (roll < 93) op = 'H';
            else op = 'U';
            unsigned a = 0, b = 0, c = 0;
            ThePartitionManager->update();
            if (op == 'U') {
                int before = 0;
                for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) ++before;
                WeaponSlotType slot = PRIMARY_WEAPON;
                me->getCurrentWeapon(&slot);
                const Bool was_dead = me->isEffectivelyDead();
                m->update();
                if (!was_dead && me->isEffectivelyDead()) {
                    ++detonated;
                    if (slot == SECONDARY_WEAPON) ++proximity;
                } else if (was_dead) {
                    ++killed;
                }
            } else if (op == 'M') {
                // Object `a` goes to an offset near the trap, on or above the ground.
                a = static_cast<unsigned>(ids[1 + pick(static_cast<uint32_t>(crowd))]);
                b = 20 + pick(81);
                c = 20 + pick(81);
                if (Object* o = scene.find(static_cast<ObjectID>(a))) {
                    Coord3D pos = {tx + (static_cast<int>(b) - 60), ty + (static_cast<int>(c) - 60),
                                   (b % 7) == 0 ? 3.0f : 0.0f};
                    o->setPosition(&pos);
                }
            } else if (op == 'W') {
                a = pick(3);
                // The detonation slot is the manual trigger; keep it rare.
                if (a == 0 && pick(2) == 0) a = 1;
                me->setWeaponLock(static_cast<WeaponSlotType>(a), LOCKED_TEMPORARILY);
            } else if (op == 'C' || op == 'S') {
                const ObjectStatusTypes bit = op == 'C' ? OBJECT_STATUS_UNDER_CONSTRUCTION : OBJECT_STATUS_SOLD;
                a = me->testStatus(bit) ? 0 : 1;
                if (a) me->setStatus(MAKE_OBJECT_STATUS_MASK(bit));
                else me->clearStatus(MAKE_OBJECT_STATUS_MASK(bit));
            } else if (op == 'A') {
                a = static_cast<unsigned>(ids[1 + pick(static_cast<uint32_t>(crowd))]);
                if (Object* o = scene.find(static_cast<ObjectID>(a))) {
                    b = o->testStatus(OBJECT_STATUS_IS_ATTACKING) ? 0 : 1;
                    if (b) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_IS_ATTACKING));
                    else o->clearStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_IS_ATTACKING));
                }
            } else if (op == 'K') {
                a = static_cast<unsigned>(ids[1 + pick(static_cast<uint32_t>(crowd))]);
                if (Object* o = scene.find(static_cast<ObjectID>(a))) o->kill();
            } else {
                me->kill();
            }
            TheGameLogic->processDestroyList();
            ops << (step ? " " : "") << op << a << "." << b << "." << c;
            rows << "|" << scene.row();
        }
        std::fprintf(out, "%s{\"i\":%d,\"frame\":%u,\"seed\":%u,\"spawns\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     spawns.str().c_str(), ops.str().c_str(), rows.str().c_str());

        std::vector<Object*> rest;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) rest.push_back(o);
        for (Object* o : rest) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    if (std::fclose(out) != 0) return 1;
    std::fprintf(stderr, "detonated %d proximity %d updates_while_dead %d\n", detonated, proximity, killed);
    if (detonated == 0 || proximity == 0 || killed == 0) return 5;
    return std::rename(tmp.c_str(), argv[1]) ? 1 : 0;
}
