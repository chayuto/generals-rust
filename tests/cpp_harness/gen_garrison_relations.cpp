// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for which relationship ActionManager::canGarrison and
// canPlayerGarrison ask: the unmodified reference, with targets on default and
// other teams, under random player relations, player-to-team relations and team
// override relations.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_garrison_relations.cpp -o <bin>
//   <bin> docs/golden_vectors/GARRISON_RELATIONS.json
//
// One case per line, space separated tokens:
//   pr <from> <to> <relation>        Player::setPlayerRelationship
//   pt <player> <team> <relation>    Player::setTeamRelationship
//   tp <team> <player> <relation>    Team::setOverridePlayerRelationship
//   tt <team> <team> <relation>      Team::setOverrideTeamRelationship
//   o <template> <team>              an object
//   in <container> <object>          addToContain
//   = <canGarrison> <canPlayerGarrison>   object 0 about object 1, player command
// Teams 0..2 are the default teams of players 0..2; team 3+p is a second team of
// player p. Relations are 0 enemies, 1 neutral, 2 allies.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/ActionManager.h"
#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <string>
#include <vector>

using oracle_wp51::World;

static uint32_t g_state = 0x6a5517e5u;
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
    // The asker needs a contain module of its own for canGarrison.
    ini += object("GrUnit", "INFANTRY SELECTABLE",
                  cylinder("3") + body +
                      "  TransportSlotCount = 1\n  Behavior = TransportContain ModuleTag_Own\n"
                      "    Slots = 1\n  End\n");
    ini += object("GrRider", "INFANTRY SELECTABLE", cylinder("3") + body + "  TransportSlotCount = 1\n");
    ini += object("GrHouse", "STRUCTURE IMMOBILE SELECTABLE",
                  cylinder("12") + body +
                      "  Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 5\n"
                      "    AllowInsideKindOf = INFANTRY\n  End\n");
    w.load_ini(ini.c_str());
    w.init_with_neutral_player();

    Team* teams[6] = {w.team_neutral, w.team_a, w.team_b, nullptr, nullptr, nullptr};
    const char* others[3] = {"GrSecond0", "GrSecond1", "GrSecond2"};
    for (int p = 0; p < 3; ++p) {
        Dict d;
        TheTeamFactory->initTeam(others[p], AsciiString::TheEmptyString, TRUE, &d);
        Team* t = TheTeamFactory->findTeam(others[p]);
        if (!t) t = TheTeamFactory->createTeam(others[p]);
        if (!t) return 3;
        t->setControllingPlayer(ThePlayerList->getNthPlayer(p));
        teams[3 + p] = t;
    }
    for (int i = 0; i < 6; ++i) {
        if (teams[i]->getControllingPlayer() != ThePlayerList->getNthPlayer(i % 3)) return 4;
        if (i < 3 && ThePlayerList->getNthPlayer(i)->getDefaultTeam() != teams[i]) return 5;
    }

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"ini\":\"");
    for (char c : ini) {
        if (c == '\n') std::fprintf(out, "\\n");
        else std::fputc(c, out);
    }
    std::fprintf(out, "\",\n\"vectors\":[\n");

    for (int i = 0; i < 1200; ++i) {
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
        for (int k = 0; k < 3; ++k) ThePlayerList->getNthPlayer(k)->removeTeamRelationship(nullptr);
        for (int k = 0; k < 6; ++k) {
            teams[k]->removeOverridePlayerRelationship(-1);
            teams[k]->removeOverrideTeamRelationship(TEAM_ID_INVALID);
        }
        for (int a = 0; a < 3; ++a) {
            for (int b = 0; b < 6; ++b) {
                if (chance(25)) {
                    const int r = static_cast<int>(pick(3));
                    ThePlayerList->getNthPlayer(a)->setTeamRelationship(teams[b], static_cast<Relationship>(r));
                    token("pt " + num(a) + " " + num(b) + " " + num(r));
                }
            }
        }
        for (int a = 0; a < 6; ++a) {
            if (chance(10)) {
                const int b = static_cast<int>(pick(3)), r = static_cast<int>(pick(3));
                teams[a]->setOverridePlayerRelationship(b, static_cast<Relationship>(r));
                token("tp " + num(a) + " " + num(b) + " " + num(r));
            }
            if (chance(10)) {
                const int b = static_cast<int>(pick(6)), r = static_cast<int>(pick(3));
                teams[a]->setOverrideTeamRelationship(teams[b]->getID(), static_cast<Relationship>(r));
                token("tt " + num(a) + " " + num(b) + " " + num(r));
            }
        }

        std::vector<Object*> objects;
        auto make = [&](const char* name, int team, int x) -> Object* {
            Coord3D pos = {static_cast<Real>(x), 500.0f, 0.0f};
            Object* o = w.spawn_object(name, teams[team], pos);
            if (!o) std::exit(6);
            token(std::string("o ") + name + " " + num(team));
            objects.push_back(o);
            return o;
        };
        Object* asker = make("GrUnit", static_cast<int>(pick(6)), 100);
        Object* house = make("GrHouse", static_cast<int>(pick(6)), 400);
        if (chance(30)) {
            // A rider of the house's own team keeps the house on that team.
            const int team = static_cast<int>(pick(6));
            Object* rider = make("GrRider", team, 400);
            house->getContain()->addToContain(rider);
            token("in 1 2");
        }
        ThePartitionManager->update();

        const Bool g = TheActionManager->canGarrison(asker, house, CMD_FROM_PLAYER);
        const Bool pg = TheActionManager->canPlayerGarrison(asker->getControllingPlayer(), house, CMD_FROM_PLAYER);
        token(std::string("= ") + (g ? "1" : "0") + " " + (pg ? "1" : "0"));
        std::fprintf(out, "\"%s\",\n", text.c_str());
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
