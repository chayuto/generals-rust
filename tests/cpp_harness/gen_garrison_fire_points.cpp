// SPDX-License-Identifier: GPL-3.0-or-later
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a Drawable.cpp.o __ZNK8Drawable24getPristineBonePositionsEPKciP7Coord3DP8Matrix3Di
// Golden vectors for garrison fire points: the unmodified reference
// GarrisonContain loadGarrisonPoints, calcBestGarrisonPosition and both
// attemptBestFirePointPosition forms, and what a TransportContain answers.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_garrison_fire_points.cpp -o <bin>
//   <bin> docs/golden_vectors/GARRISON_FIRE_POINTS.json
//
// Headless drawables have no model, so the pristine bone query is answered here:
// "FIREPOINT" bones that depend on the drawable's garrisoned and damage
// condition flags, as the reference sets them while it loads the points.
//
// One case per line:
//   <house> <angle bits> <riders> <vx> <vy> ; <op> -> <answer> ; ...
// ops: c <x> <y>      calcBestGarrisonPosition toward (x, y)
//      p <r> <x> <y>  rider r attemptBestFirePointPosition at the position
//      v <r>          rider r attemptBestFirePointPosition at the victim
//      d <state>      setDamageState
// An answer is the Bool and the three position words (the calc result, or the
// rider's place afterwards).

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/ModelState.h"
#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "GameClient/Drawable.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/Weapon.h"

#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

using oracle_wp51::World;

Int Drawable::getPristineBonePositions(const char* prefix, Int start, Coord3D* positions, Matrix3D* transforms,
                                       Int max) const {
    static const float kPristine[4][3] = {{10, 0, 5}, {-10, 0, 5}, {0.25f, 10.5f, 5}, {0, -10, 5.125f}};
    static const float kDamaged[3][3] = {{12.5f, 3.3f, 4}, {-12.1f, -3.7f, 4}, {1.9f, 14.2f, 2}};
    static const float kReally[2][3] = {{7.7f, 8.8f, 1}, {-9.9f, -6.6f, 0.5f}};
    if (std::strcmp(prefix, "FIREPOINT") != 0 || start != 1) return 0;
    const ModelConditionFlags& flags = getModelConditionFlags();
    if (!flags.test(MODELCONDITION_GARRISONED)) return 0;
    const float(*bones)[3] = kPristine;
    Int count = 4;
    if (flags.test(MODELCONDITION_REALLY_DAMAGED)) {
        bones = kReally;
        count = 2;
    } else if (flags.test(MODELCONDITION_DAMAGED)) {
        bones = kDamaged;
        count = 3;
    }
    if (count > max) count = max;
    for (Int i = 0; i < count; ++i) {
        if (positions) positions[i].set(bones[i][0], bones[i][1], bones[i][2]);
        if (transforms) {
            transforms[i].Make_Identity();
            transforms[i].Set_Translation(Vector3(bones[i][0], bones[i][1], bones[i][2]));
        }
    }
    return count;
}

static uint32_t g_state = 0x9a4415f1u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string num(long long v) { return std::to_string(v); }
static std::string word(float f) {
    uint32_t u;
    std::memcpy(&u, &f, 4);
    char b[16];
    std::snprintf(b, sizeof b, "%08x", u);
    return b;
}
static std::string answer(Bool ok, const Coord3D& p) {
    return std::string(ok ? "1" : "0") + " " + word(p.x) + " " + word(p.y) + " " + word(p.z);
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    const std::string body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
    const auto cylinder = [](const char* r) {
        return std::string("  Geometry = CYLINDER\n  GeometryMajorRadius = ") + r +
               "\n  GeometryHeight = 8\n  GeometryIsSmall = No\n";
    };
    const auto object = [&](const char* name, const char* kinds, const std::string& rest) {
        return std::string("Object ") + name + "\n  KindOf = " + kinds + "\n" + rest + "End\n";
    };
    std::string ini =
        "Weapon GgGun\n  PrimaryDamage = 5\n  PrimaryDamageRadius = 0\n  AttackRange = 60\n"
        "  DamageType = SMALL_ARMS\n  WeaponSpeed = 999999\n  DelayBetweenShots = 100\nEnd\n";
    ini += object("GgGunner", "INFANTRY SELECTABLE",
                  cylinder("3") + body + "  TransportSlotCount = 1\n  WeaponSet\n    Conditions = None\n"
                                         "    Weapon = PRIMARY GgGun\n  End\n");
    ini += object("GgVictim", "INFANTRY SELECTABLE", cylinder("5") + body);
    ini += object("GgHouse", "STRUCTURE IMMOBILE SELECTABLE",
                  cylinder("15") + body +
                      "  Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 6\n"
                      "    AllowInsideKindOf = INFANTRY\n  End\n");
    ini += object("GgBunker", "STRUCTURE IMMOBILE SELECTABLE",
                  cylinder("15") + body +
                      "  Behavior = TransportContain ModuleTag_Contain\n    Slots = 6\n"
                      "    AllowInsideKindOf = INFANTRY\n    PassengersAllowedToFire = Yes\n  End\n");
    w.load_ini(ini.c_str());
    w.init_with_neutral_player();

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"ini\":\"");
    for (char c : ini) {
        if (c == '\n') std::fprintf(out, "\\n");
        else std::fputc(c, out);
    }
    std::fprintf(out, "\",\n\"vectors\":[\n");

    for (int i = 0; i < 300; ++i) {
        std::vector<Object*> old;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) old.push_back(o);
        for (Object* o : old) TheGameLogic->destroyObject(o);
        w.flush_destroy_list();
        ThePartitionManager->update();

        const char* house_name = pick(6) == 0 ? "GgBunker" : "GgHouse";
        const float angle = static_cast<float>(static_cast<int>(pick(6284)) - 3142) / 1000.0f;
        Coord3D at = {500.0f, 500.0f, 0.0f};
        Object* house = w.spawn_object(house_name, w.team_neutral, at, angle);
        if (!house || !house->getDrawable()) return 3;
        const int riders = 1 + static_cast<int>(pick(5));
        std::vector<Object*> gunners;
        for (int r = 0; r < riders; ++r) {
            Coord3D p = {300.0f, 300.0f, 0.0f};
            Object* g = w.spawn_object("GgGunner", w.team_a, p);
            if (!g) return 4;
            gunners.push_back(g);
        }
        const int vx = 420 + static_cast<int>(pick(161)), vy = 420 + static_cast<int>(pick(161));
        Coord3D vp = {static_cast<Real>(vx), static_cast<Real>(vy), 0.0f};
        Object* victim = w.spawn_object("GgVictim", w.team_b, vp);
        if (!victim) return 5;
        for (Object* g : gunners) house->getContain()->addToContain(g);
        ThePartitionManager->update();

        std::string line = std::string(house_name) + " " + word(angle) + " " + num(riders) + " " + num(vx) + " " +
                           num(vy);
        ContainModuleInterface* contain = house->getContain();
        auto spot = [&]() { return 420 + static_cast<int>(pick(161)); };
        auto step = [&](bool may_place) {
            const int kind = static_cast<int>(pick(may_place ? 8 : 1));
            if (kind == 0 || kind == 1) {
                const int x = spot(), y = spot();
                Coord3D t = {static_cast<Real>(x), static_cast<Real>(y), 0.0f}, result = {0, 0, 0};
                const Bool ok = contain->calcBestGarrisonPosition(&result, &t);
                line += " ; c " + num(x) + " " + num(y) + " -> " + answer(ok, result);
                return;
            }
            const int r = static_cast<int>(pick(riders));
            Object* g = gunners[r];
            Weapon* weapon = g->getCurrentWeapon();
            if (!weapon) std::exit(6);
            if (kind <= 4) {
                const int x = spot(), y = spot();
                Coord3D t = {static_cast<Real>(x), static_cast<Real>(y), 0.0f};
                const Bool ok = contain->attemptBestFirePointPosition(g, weapon, &t);
                line += " ; p " + num(r) + " " + num(x) + " " + num(y) + " -> " + answer(ok, *g->getPosition());
            } else {
                const Bool ok = contain->attemptBestFirePointPosition(g, weapon, victim);
                line += " ; v " + num(r) + " -> " + answer(ok, *g->getPosition());
            }
        };
        for (int k = 0; k < 8; ++k) step(true);
        if (pick(2)) {
            house->getBodyModule()->setDamageState(BODY_DAMAGED);
            line += " ; d 1";
            for (int k = 0; k < 6; ++k) step(true);
        }
        if (pick(2)) {
            // The riders are thrown out, so only the range question is left.
            house->getBodyModule()->setDamageState(BODY_REALLYDAMAGED);
            line += " ; d 2";
            for (int k = 0; k < 3; ++k) step(false);
        }
        std::fprintf(out, "\"%s\",\n", line.c_str());
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
