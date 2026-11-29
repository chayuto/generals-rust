// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the relationship overrides (PKT-431): the unmodified reference
// ScriptActions::executeAction of the seven override relation actions, then
// Object::getRelationship and Player::getRelationship over real players, teams and
// objects.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_relations.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_RELATIONS.json
//
// One vector per line:
//   ally <player> <player> <relation>
//   <action> <name> <name> <relation> = <teams> <players>
// <teams> is Object::getRelationship between one object of each of the five teams, row
// by row; <players> is Player::getRelationship of each player toward each team. 0 is
// enemies, 1 neutral, 2 allies.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/Object.h"
#include "GameLogic/ScriptActions.h"
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"

#include <cstdio>
#include <string>

using oracle_wp51::World;

struct ScPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<ScPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(ScPlayerNameTag);
struct ScCoordTag { using type = Coord3D Parameter::*; };
template struct MemberAccess<ScCoordTag, &Parameter::m_coord>;
ScCoordTag::type access_member(ScCoordTag);

static uint32_t g_state = 0x5e1a7e01u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string num(long long v) { return std::to_string(v); }

class CreateTerrain : public oracle_wp51::OracleTerrainLogic {
public:
    void addPoint(int id, const char* name, float x, float y, float z) {
        Coord3D loc = {x, y, z};
        Waypoint* way = newInstance(Waypoint)(static_cast<WaypointID>(id), name, &loc, "", "", "", false);
        way->setNext(m_waypointListHead);
        m_waypointListHead = way;
    }
};

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    CreateTerrain* terrain = new CreateTerrain;
    TheTerrainLogic = terrain;
    w.load_ini(
        "Object TtTech\n  KindOf = STRUCTURE\n  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n"
        "  GeometryHeight = 8\n  GeometryIsSmall = No\n"
        "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n");

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"vectors\":[\n");
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };
    terrain->addPoint(1, "WP1", 300.0f, 300.0f, 0.0f);

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;
    static const char* kPlayers[3] = {"Neutral", "Alpha", "Bravo"};
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(ScPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    TheScriptEngine->reset();
    static const char* kProtos[5] = {"teamNeutral", "teamAlpha", "teamBravo", "TtA", "TtB"};
    static const int kOwner[5] = {0, 1, 2, 1, 2};
    for (int i = 0; i < 5; ++i) {
        Dict d;
        d.setAsciiString(TheKey_teamOwner, kPlayers[kOwner[i]]);
        TheTeamFactory->initTeam(kProtos[i], kPlayers[kOwner[i]], true, &d);
    }
    for (int i = 0; i < 5; ++i) {
        Team* t = TheTeamFactory->findTeam(kProtos[i]);
        if (!t) t = TheTeamFactory->createTeam(kProtos[i]);
        t->setActive();
    }
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(Wp51PlayerDefaultTeamTag()) =
            TheTeamFactory->findTeam(kProtos[i]);
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));

    ObjectID ids[5];
    for (int i = 0; i < 5; ++i) {
        const std::string name = "U" + num(i);
        ScriptAction* a = newInstance(ScriptAction)(ScriptAction::CREATE_NAMED_ON_TEAM_AT_WAYPOINT);
        a->getParameter(0)->friend_setString(name.c_str());
        a->getParameter(1)->friend_setString("TtTech");
        a->getParameter(2)->friend_setString(kProtos[i]);
        a->getParameter(3)->friend_setString("WP1");
        ids[i] = TheGameLogic->getObjectIDCounter();
        TheScriptActions->executeAction(a);
        deleteInstance(a);
        line("make " + name + " TtTech " + kProtos[i]);
    }

    auto ally = [&](int p, int q, int r) {
        ThePlayerList->getNthPlayer(p)->setPlayerRelationship(ThePlayerList->getNthPlayer(q),
                                                              static_cast<Relationship>(r));
        line("ally " + num(p) + " " + num(q) + " " + num(r));
    };
    for (int p = 0; p < 3; ++p)
        for (int q = 0; q < 3; ++q) ally(p, q, pick(3));

    static const char* kTeams[6] = {"teamNeutral", "teamAlpha", "teamBravo", "TtA", "TtB", "Nobody"};
    static const char* kTo[4] = {"Neutral", "Alpha", "Bravo", "Nobody"};
    struct Act { ScriptAction::ScriptActionType type; const char* name; int first, second; bool set; };
    // first and second: 0 a team name, 1 a player name, -1 none.
    static const Act kActs[7] = {
        {ScriptAction::TEAM_SET_OVERRIDE_RELATION_TO_TEAM, "tt+", 0, 0, true},
        {ScriptAction::TEAM_REMOVE_OVERRIDE_RELATION_TO_TEAM, "tt-", 0, 0, false},
        {ScriptAction::TEAM_REMOVE_ALL_OVERRIDE_RELATIONS, "t0", 0, -1, false},
        {ScriptAction::TEAM_SET_OVERRIDE_RELATION_TO_PLAYER, "tp+", 0, 1, true},
        {ScriptAction::TEAM_REMOVE_OVERRIDE_RELATION_TO_PLAYER, "tp-", 0, 1, false},
        {ScriptAction::PLAYER_SET_OVERRIDE_RELATION_TO_TEAM, "pt+", 1, 0, true},
        {ScriptAction::PLAYER_REMOVE_OVERRIDE_RELATION_TO_TEAM, "pt-", 1, 0, false},
    };

    auto operand = [&](int kind) -> std::string {
        if (kind == 0) return kTeams[pick(pick(10) == 0 ? 6 : 5)];
        if (kind == 1) return kTo[pick(pick(10) == 0 ? 4 : 3)];
        return "-";
    };

    for (int step = 0; step < 800; ++step) {
        if (pick(12) == 0) {
            const int p = pick(3), q = pick(3), r = pick(3);
            ally(p, q, r);
            continue;
        }
        // Removing everything is rarer than the rest, so overrides pile up.
        int k = pick(7);
        if (k == 2 && pick(3) != 0) k = pick(2) ? 0 : 3;
        const Act& act = kActs[k];
        const std::string first = operand(act.first);
        const std::string second = operand(act.second);
        const int rel = act.set ? pick(3) : 0;
        ScriptAction* a = newInstance(ScriptAction)(act.type);
        a->getParameter(0)->friend_setString(first.c_str());
        if (act.second >= 0) a->getParameter(1)->friend_setString(second.c_str());
        if (act.set) a->getParameter(2)->friend_setInt(rel);
        TheScriptActions->executeAction(a);
        deleteInstance(a);
        std::string teams, players;
        for (int i = 0; i < 5; ++i)
            for (int j = 0; j < 5; ++j)
                teams += num(TheGameLogic->findObjectByID(ids[i])->getRelationship(
                    TheGameLogic->findObjectByID(ids[j])));
        for (int p = 0; p < 3; ++p)
            for (int j = 0; j < 5; ++j)
                players += num(ThePlayerList->getNthPlayer(p)->getRelationship(
                    TheTeamFactory->findTeam(kProtos[j])));
        line(std::string(act.name) + " " + first + " " + second + " " + num(rel) + " = " + teams + " " +
             players);
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
