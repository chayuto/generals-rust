// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for two places that choose which getRelationship they ask: the
// unmodified reference PartitionFilterStealthedAndUndetected::allow and
// Object::checkAndDetonateBoobyTrap, under random player relations, player-to-team
// relations, team override relations and undetected defectors.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_relation_filters.cpp -o <bin>
//   <bin> docs/golden_vectors/RELATION_FILTERS.json
//
// One case per line, space separated tokens:
//   pr <from> <to> <relation>        Player::setPlayerRelationship
//   pt <player> <team> <relation>    Player::setTeamRelationship
//   tp <team> <player> <relation>    Team::setOverridePlayerRelationship
//   tt <team> <team> <relation>      Team::setOverrideTeamRelationship
//   o <template> <team> <x> <status> an object; status bits: 1 stealthed, 2 detected,
//                                    4 disguised, 8 undetected defector
//   d <object> <object>              StealthUpdate::disguiseAsObject
//   in <container> <object>          addToContain
//   trap <object> <object>           StickyBombUpdate::initStickyBomb(target)
//   = <filter> <booby>               allow(other) of the filter made for object 0 with
//                                    allow = false, for each object; then
//                                    object[house]->checkAndDetonateBoobyTrap(victim)
// Teams and players share their indices; relations are 0 enemies, 1 neutral, 2 allies.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Module/StealthUpdate.h"
#include "GameLogic/Module/StickyBombUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <string>
#include <vector>

using oracle_wp51::World;

static uint32_t g_state = 0x0b00b7a9u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static bool chance(uint32_t percent) { return pick(100) < percent; }
static std::string num(long long v) { return std::to_string(v); }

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
    std::string ini;
    ini += object("RfUnit", "INFANTRY SELECTABLE", cylinder("3") + body + "  TransportSlotCount = 1\n");
    ini += object("RfRider", "INFANTRY STEALTH_GARRISON SELECTABLE",
                  cylinder("3") + body + "  TransportSlotCount = 1\n");
    ini += object("RfTruck", "VEHICLE DISGUISER SELECTABLE",
                  cylinder("7") + body +
                      "  Behavior = StealthUpdate ModuleTag_Stealth\n    DisguisesAsTeam = Yes\n"
                      "    DisguiseTransitionTime = 100\n    DisguiseRevealTransitionTime = 100\n  End\n");
    ini += object("RfGarrison", "STRUCTURE IMMOBILE SELECTABLE",
                  cylinder("12") + body +
                      "  Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 5\n"
                      "    AllowInsideKindOf = INFANTRY\n  End\n");
    ini += object("RfHouse", "STRUCTURE IMMOBILE SELECTABLE", cylinder("10") + body);
    ini += object("RfTrap", "BOOBY_TRAP NO_SELECT",
                  cylinder("1") + body + "  Behavior = StickyBombUpdate ModuleTag_Sticky\n  End\n");
    w.load_ini(ini.c_str());
    w.init_with_neutral_player();

    Team* teams[3] = {w.team_neutral, w.team_a, w.team_b};
    for (int i = 0; i < 3; ++i) {
        if (teams[i]->getControllingPlayer() != ThePlayerList->getNthPlayer(i) ||
            ThePlayerList->getNthPlayer(i)->getDefaultTeam() != teams[i])
            return 3;
    }

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"ini\":\"");
    for (char c : ini) {
        if (c == '\n') std::fprintf(out, "\\n");
        else std::fputc(c, out);
    }
    std::fprintf(out, "\",\n\"vectors\":[\n");

    for (int i = 0; i < 1500; ++i) {
        std::vector<Object*> old;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) old.push_back(o);
        for (Object* o : old) TheGameLogic->destroyObject(o);
        w.flush_destroy_list();
        ThePartitionManager->update();

        std::string text;
        auto token = [&](const std::string& s) { text += (text.empty() ? "" : " ") + s; };
        for (int from = 0; from < 3; ++from) {
            Player* p = ThePlayerList->getNthPlayer(from);
            for (int to = 0; to < 3; ++to) {
                const int r = from == to ? ALLIES : static_cast<int>(pick(3));
                p->setPlayerRelationship(ThePlayerList->getNthPlayer(to), static_cast<Relationship>(r));
                token("pr " + num(from) + " " + num(to) + " " + num(r));
            }
        }
        for (int k = 0; k < 3; ++k) {
            ThePlayerList->getNthPlayer(k)->removeTeamRelationship(nullptr);
            teams[k]->removeOverridePlayerRelationship(-1);
            teams[k]->removeOverrideTeamRelationship(TEAM_ID_INVALID);
        }
        for (int a = 0; a < 3; ++a) {
            for (int b = 0; b < 3; ++b) {
                if (chance(18)) {
                    const int r = static_cast<int>(pick(3));
                    ThePlayerList->getNthPlayer(a)->setTeamRelationship(teams[b], static_cast<Relationship>(r));
                    token("pt " + num(a) + " " + num(b) + " " + num(r));
                }
                if (chance(12)) {
                    const int r = static_cast<int>(pick(3));
                    teams[a]->setOverridePlayerRelationship(b, static_cast<Relationship>(r));
                    token("tp " + num(a) + " " + num(b) + " " + num(r));
                }
                if (chance(12)) {
                    const int r = static_cast<int>(pick(3));
                    teams[a]->setOverrideTeamRelationship(teams[b]->getID(), static_cast<Relationship>(r));
                    token("tt " + num(a) + " " + num(b) + " " + num(r));
                }
            }
        }

        std::vector<Object*> objects;
        auto make = [&](const char* name, int team, int x, int status) -> Object* {
            Coord3D pos = {static_cast<Real>(x), 500.0f, 0.0f};
            Object* o = w.spawn_object(name, teams[team], pos);
            if (!o) std::exit(4);
            token(std::string("o ") + name + " " + num(team) + " " + num(x) + " " + num(status));
            if (status & 1) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_STEALTHED), TRUE);
            if (status & 2) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_DETECTED), TRUE);
            if (status & 4) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_DISGUISED), TRUE);
            if (status & 8) o->friend_setUndetectedDefector(TRUE);
            objects.push_back(o);
            return o;
        };
        auto flags = [&]() {
            return (chance(60) ? 1 : 0) | (chance(25) ? 2 : 0) | (chance(70) ? 4 : 0);
        };

        const int mine = static_cast<int>(pick(3));
        make("RfUnit", mine, 100, chance(8) ? 8 : 0);                    // 0: the asker
        make("RfUnit", static_cast<int>(pick(3)), 200, flags() & 3);     // 1
        Object* truck = make("RfTruck", static_cast<int>(pick(3)), 300, 0);  // 2
        Object* garrison = make("RfGarrison", 0, 400, chance(8) ? 1 : 0);    // 3
        Object* like = make("RfUnit", static_cast<int>(pick(3)), 450, 0);    // 4
        // The truck's disguise comes before its status, as the status alone is a case too.
        if (chance(75)) {
            truck->getStealth()->disguiseAsObject(like);
            token("d 2 4");
        }
        {
            const int status = flags();
            token("s 2 " + num(status));
            truck->setStatus(MAKE_OBJECT_STATUS_MASK3(OBJECT_STATUS_STEALTHED, OBJECT_STATUS_DETECTED,
                                                      OBJECT_STATUS_DISGUISED), FALSE);
            if (status & 1) truck->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_STEALTHED), TRUE);
            if (status & 2) truck->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_DETECTED), TRUE);
            if (status & 4) truck->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_DISGUISED), TRUE);
        }
        const int riders = static_cast<int>(pick(3));
        const int rider_team = chance(50) ? 2 : 1;
        for (int r = 0; r < riders; ++r) {
            const int at = static_cast<int>(objects.size());
            Object* rider = make(chance(85) ? "RfRider" : "RfUnit", rider_team, 400, chance(20) ? 2 : 0);
            garrison->getContain()->addToContain(rider);
            token("in 3 " + num(at));
        }
        const int house_at = static_cast<int>(objects.size());
        Object* house = make("RfHouse", static_cast<int>(pick(3)), 700, 0);
        const int trap_at = static_cast<int>(objects.size());
        Object* trap = make("RfTrap", static_cast<int>(pick(3)), 700, chance(15) ? 8 : 0);
        StickyBombUpdate* sticky =
            static_cast<StickyBombUpdate*>(trap->findUpdateModule(NAMEKEY("StickyBombUpdate")));
        if (!sticky) return 5;
        sticky->initStickyBomb(house, nullptr);
        token("trap " + num(trap_at) + " " + num(house_at));
        const int victim_at = static_cast<int>(objects.size());
        Object* victim = make("RfUnit", static_cast<int>(pick(3)), 720, chance(20) ? 8 : 0);
        ThePartitionManager->update();

        PartitionFilterStealthedAndUndetected filter(objects[0], FALSE);
        std::string kept;
        for (int k = 0; k < house_at; ++k) {
            // A rider is inside the garrison; the filter is still defined for it.
            kept += filter.allow(objects[k]) ? '1' : '0';
        }
        const Bool booby = house->checkAndDetonateBoobyTrap(victim);
        token("v " + num(house_at) + " " + num(victim_at));
        token("= " + kept + " " + num(booby ? 1 : 0));
        std::fprintf(out, "\"%s\",\n", text.c_str());
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
