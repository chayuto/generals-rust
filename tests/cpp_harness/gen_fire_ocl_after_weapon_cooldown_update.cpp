// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-326 FireOCLAfterWeaponCooldownUpdate: the unmodified module on
// units whose weapons are made to look as if they fired and cooled down (the two shot frames
// are poked), with the weapon slot switched by locks and upgrades granted and removed. The
// object creation list makes one object with an unmodified LifetimeUpdate.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_fire_ocl_after_weapon_cooldown_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-326.json
//
// A step advances the frame and runs one operation, then the module's update. After every
// step a row records the logic seed, the update's sleep, the module's CRC and save bytes,
// and the id and lifetime module CRC and save bytes of every object created that step.
// Synthetic data only.
//
// Not covered: loading a save.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "Common/Upgrade.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/FireOCLAfterWeaponCooldownUpdate.h"
#include "GameLogic/Module/LifetimeUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/Weapon.h"

#include <cstdio>
#include <sstream>
#include <string>

struct LastShotTag { using type = UnsignedInt Weapon::*; };
template struct MemberAccess<LastShotTag, &Weapon::m_lastFireFrame>;
inline UnsignedInt Weapon::* access_member(LastShotTag);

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

static const char* kUnitData[] = {
    "    WeaponSlot = PRIMARY\n    OCL = FO_List\n    OCLLifetimeMaxCap = 1000\n",
    "    WeaponSlot = PRIMARY\n    OCL = FO_List\n    TriggeredBy = U_FO_A\n    MinShotsToCreateOCL = 3\n"
    "    OCLLifetimePerSecond = 500\n    OCLLifetimeMaxCap = 3000\n",
    "    WeaponSlot = SECONDARY\n    OCL = FO_List\n    TriggeredBy = U_FO_A U_FO_P\n    RequiresAllTriggers = Yes\n"
    "    MinShotsToCreateOCL = 2\n    OCLLifetimePerSecond = 1700\n    OCLLifetimeMaxCap = 60000\n",
    "    WeaponSlot = PRIMARY\n    OCL = FO_List\n    TriggeredBy = U_FO_A\n    ConflictsWith = U_FO_P\n"
    "    MinShotsToCreateOCL = 0\n    OCLLifetimePerSecond = 2500\n    OCLLifetimeMaxCap = 5000\n",
    "    WeaponSlot = SECONDARY\n    ConflictsWith = U_FO_A\n    MinShotsToCreateOCL = 2\n",
    "    WeaponSlot = PRIMARY\n    OCL = FO_List\n    MinShotsToCreateOCL = 0\n    OCLLifetimePerSecond = 0\n",
};
static const int kUnits = 6;
// The last unit has no weapon set.
static const int kUnarmed = 5;

static const char* kUpgrades = "Upgrade U_FO_A\n  Type = OBJECT\nEnd\nUpgrade U_FO_P\n  Type = PLAYER\nEnd\n";
static const char* kWeapons =
    "Weapon FO_Gun\n  PrimaryDamage = 1\n  AttackRange = 40\nEnd\n";
static const char* kOcl =
    "ObjectCreationList FO_List\n  CreateObject\n    ObjectNames = FO_Cloud\n  End\nEnd\n";

static std::string objects_ini() {
    std::ostringstream s;
    const char* geom = "  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  GeometryHeight = 8\n  GeometryIsSmall = No\n";
    const char* body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 500\n    InitialHealth = 500\n  End\n";
    s << "Object FO_Cloud\n  KindOf = INERT\n" << geom
      << "  Behavior = LifetimeUpdate ModuleTag_Life\n    MinLifetime = 5000\n    MaxLifetime = 9000\n  End\nEnd\n";
    for (int i = 0; i < kUnits; ++i) {
        s << "Object FO_Unit" << i << "\n  KindOf = SELECTABLE VEHICLE\n" << geom << body;
        if (i != kUnarmed)
            s << "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY FO_Gun\n    Weapon = SECONDARY FO_Gun\n  End\n";
        s << "  Behavior = FireOCLAfterWeaponCooldownUpdate ModuleTag_FO\n" << kUnitData[i] << "  End\nEnd\n";
    }
    return s.str();
}

static UpdateModule* module_of(Object* o, const char* name) {
    return static_cast<UpdateModule*>(o->findUpdateModule(NAMEKEY(name)));
}

static std::string state_of(Snapshot* m) {
    uint32_t unused = 0;
    return hex32(oracle_wp51::World::snapshot_crc(m)) + "," + oracle_wp51::World::snapshot_save_hex(m, &unused);
}

static std::string row(Object* unit, const std::string& did, ObjectID& next) {
    std::ostringstream s;
    s << hex32(GetGameLogicRandomSeedCRC()) << ';' << did << ';'
      << state_of(module_of(unit, "FireOCLAfterWeaponCooldownUpdate"));
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) {
        if (o->getID() < next) continue;
        s << ";" << static_cast<unsigned>(o->getID()) << ':' << state_of(module_of(o, "LifetimeUpdate"));
    }
    next = TheGameLogic->getObjectIDCounter();
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_fire_ocl_after_weapon_cooldown_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    w.load_ini(kUpgrades);
    w.load_ini(kWeapons);
    w.load_ini(kOcl);
    w.load_ini(objects_ini());

    w.init_with_neutral_player();
    const UpgradeTemplate* upgradeA = TheUpgradeCenter->findUpgrade("U_FO_A");
    const UpgradeTemplate* upgradeP = TheUpgradeCenter->findUpgrade("U_FO_P");
    if (!upgradeA || !upgradeP) return 3;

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

    const int kScenarios = 120;
    const int kSteps = 90;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"upgrades\":\"%s\",\"weapons\":\"%s\",\"ocl\":\"%s\",\"vectors\":[\n",
                 kScenarios, escape(objects_ini()).c_str(), escape(kUpgrades).c_str(), escape(kWeapons).c_str(),
                 escape(kOcl).c_str());

    int clouds = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt seed = 1 + pick(1000000000);
        UnsignedInt frame = 10 + pick(100);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));
        InitRandom(seed);
        const int kind = scenario % kUnits;
        Object* unit = TheThingFactory->newObject(
            TheThingFactory->findTemplate(("FO_Unit" + std::to_string(kind)).c_str()), w.team_a);
        Coord3D pos = {500.0f, 500.0f, 0.0f};
        unit->setPosition(&pos);
        Player* player = unit->getControllingPlayer();
        ThePartitionManager->update();

        ObjectID next = TheGameLogic->getObjectIDCounter();
        std::ostringstream ops, rows;
        const UnsignedInt start = frame;
        rows << row(unit, "", next);
        // 0: nothing special, 1: keep firing, 2: cooling down.
        int mode = 1;
        for (int step = 0; step < kSteps; ++step) {
            frame += pick(25) ? 1 : 1 + pick(400);
            TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
            const uint32_t roll = pick(100);
            if (pick(8) == 0) mode = pick(3);
            const char op = roll < 70 ? 'F' : roll < 78 ? 'L' : roll < 86 ? 'G' : roll < 92 ? 'R' : roll < 97 ? 'P' : 'Q';
            unsigned a = 0, b = 0, c = 0;
            if (op == 'F') {
                // Shot frames of the current weapon.
                if (Weapon* weapon = unit->getCurrentWeapon()) {
                    a = mode == 1 && pick(8) ? frame - 1 : frame - pick(4);
                    b = mode == 2 ? frame - 1 - pick(20) : frame + static_cast<int>(pick(5)) - 1;
                    weapon->*access_member(LastShotTag()) = a;
                    weapon->setPossibleNextShotFrame(b);
                }
            } else if (op == 'L') {
                a = pick(2);
                unit->setWeaponLock(static_cast<WeaponSlotType>(a), LOCKED_TEMPORARILY);
            } else if (op == 'G') {
                if (!unit->hasUpgrade(upgradeA)) unit->giveUpgrade(upgradeA);
            } else if (op == 'R') {
                if (unit->hasUpgrade(upgradeA)) unit->removeUpgrade(upgradeA);
            } else if (op == 'P') {
                player->addUpgrade(upgradeP, UPGRADE_STATUS_COMPLETE);
            } else {
                player->removeUpgrade(upgradeP);
            }
            const std::string did = std::to_string(static_cast<unsigned>(
                module_of(unit, "FireOCLAfterWeaponCooldownUpdate")->update()));
            const ObjectID before = next;
            const std::string r = row(unit, did, next);
            clouds += static_cast<int>(next) - static_cast<int>(before);
            ops << (step ? "|" : "") << op << frame << '.' << a << '.' << b;
            rows << "|" << r;
        }
        std::fprintf(out, "%s{\"i\":%d,\"seed\":%u,\"kind\":%d,\"start\":%u,\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, seed, kind, start, ops.str().c_str(), rows.str().c_str());
        player->removeUpgrade(upgradeP);
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), argv[1]);
    std::fprintf(stderr, "clouds %d\n", clouds);
    return 0;
}
