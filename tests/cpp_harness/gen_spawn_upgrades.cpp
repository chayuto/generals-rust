// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the upgrades a new object takes from its player
// (`Object::initObject` -> `updateUpgradeModules`): the unmodified reference
// ThingFactory::newObject for players holding different upgrades.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_spawn_upgrades.cpp -o <bin>
//   (also with --opt O0 and with --opt O2 --sanitize)
//   <bin> docs/golden_vectors/SPAWN_UPGRADES.json
//
// One vector per line:
//   ini <text with \n escapes>
//   new <team a|b> <player A upgrades> <player B upgrades> <under construction> =
//       <health bits> <max health bits> <immobile> <no attack> <weapon set flag>
//       <armor set flag> <weapon bonus flag> <executed flag of each upgrade module>

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/ThingFactory.h"
#include "Common/ThingTemplate.h"
#include "Common/Upgrade.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/UpgradeModule.h"
#include "GameLogic/Object.h"

#include <cstdio>
#include <cstring>
#include <string>

struct PlayerUpgTag { using type = UpgradeMaskType Player::*; };
template struct MemberAccess<PlayerUpgTag, &Player::m_upgradesCompleted>;
UpgradeMaskType Player::* access_member(PlayerUpgTag);

static uint32_t g_state = 0x5ba3b17du;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string num(long long v) { return std::to_string(v); }
static std::string bits(float f) {
    uint32_t u;
    std::memcpy(&u, &f, 4);
    return std::to_string(u);
}

static const char* const kIni =
    "Upgrade UpgA\n  Type = PLAYER\n  BuildTime = 1.0\n  BuildCost = 100\nEnd\n"
    "Upgrade UpgB\n  Type = PLAYER\n  BuildTime = 1.0\n  BuildCost = 100\nEnd\n"
    "Upgrade UpgC\n  Type = PLAYER\n  BuildTime = 1.0\n  BuildCost = 100\nEnd\n"
    "Object SuThing\n"
    "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 80\n  End\n"
    "  Behavior = MaxHealthUpgrade ModuleTag_Max\n    TriggeredBy = UpgA\n"
    "    AddMaxHealth = 55\n    ChangeType = ADD_CURRENT_HEALTH_TOO\n  End\n"
    "  Behavior = StatusBitsUpgrade ModuleTag_Still\n    TriggeredBy = UpgB\n"
    "    StatusToSet = IMMOBILE\n  End\n"
    "  Behavior = StatusBitsUpgrade ModuleTag_Quiet\n    TriggeredBy = UpgC\n"
    "    ConflictsWith = UpgA\n    StatusToSet = NO_ATTACK\n  End\n"
    "  Behavior = WeaponSetUpgrade ModuleTag_Weapons\n    TriggeredBy = UpgA UpgB\n"
    "    RequiresAllTriggers = Yes\n  End\n"
    "  Behavior = ArmorUpgrade ModuleTag_Armor\n    TriggeredBy = UpgB UpgC\n  End\n"
    "  Behavior = WeaponBonusUpgrade ModuleTag_Bonus\n    TriggeredBy = UpgC\n  End\n"
    "End\n";

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static oracle_wp51::World w;
    w.load_ini(kIni);
    TheThingFactory->postProcessLoad();

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"vectors\":[\n");
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };
    std::string ini;
    for (const char* c = kIni; *c; ++c)
        ini += *c == '\n' ? std::string("\\n") : std::string(1, *c);
    line("ini " + ini);

    Player* players[2] = {ThePlayerList->getNthPlayer(0), ThePlayerList->getNthPlayer(1)};
    Team* teams[2] = {w.team_a, w.team_b};
    for (int i = 0; i < 2; ++i)
        if (teams[i]->getControllingPlayer() != players[i]) return 3;
    static const char* kUpg[3] = {"UpgA", "UpgB", "UpgC"};
    const ThingTemplate* thing = TheThingFactory->findTemplate("SuThing");
    if (!thing) return 4;

    for (int step = 0; step < 160; ++step) {
        int held[2];
        for (int p = 0; p < 2; ++p) {
            held[p] = pick(8);
            UpgradeMaskType mask;
            for (int u = 0; u < 3; ++u)
                if (held[p] & (1 << u))
                    mask.set(TheUpgradeCenter->findUpgrade(kUpg[u])->getUpgradeMask());
            players[p]->*access_member(PlayerUpgTag()) = mask;
        }
        const int team = pick(2);
        const int building = pick(6) == 0;
        Object* o = building
                        ? TheThingFactory->newObject(
                              thing, teams[team],
                              MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNDER_CONSTRUCTION))
                        : TheThingFactory->newObject(thing, teams[team]);
        BodyModuleInterface* body = o->getBodyModule();
        std::string row = "new " + std::string(team ? "b" : "a") + " " + num(held[0]) + " " +
                          num(held[1]) + " " + num(building) + " = " + bits(body->getHealth()) + " " +
                          bits(body->getMaxHealth()) + " " +
                          num(o->testStatus(OBJECT_STATUS_IMMOBILE)) + " " +
                          num(o->testStatus(OBJECT_STATUS_NO_ATTACK)) + " " +
                          num(o->testWeaponSetFlag(WEAPONSET_PLAYER_UPGRADE)) + " " +
                          num(body->testArmorSetFlag(ARMORSET_PLAYER_UPGRADE)) + " " +
                          num((o->getWeaponBonusCondition() &
                               (1 << WEAPONBONUSCONDITION_PLAYER_UPGRADE)) != 0) +
                          " ";
        for (BehaviorModule** m = o->getBehaviorModules(); *m; ++m) {
            UpgradeModuleInterface* up = (*m)->getUpgrade();
            if (up) row += num(up->isAlreadyUpgraded());
        }
        line(row);
        TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
