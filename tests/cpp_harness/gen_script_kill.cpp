// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the script actions that kill or remove (PKT-431): the unmodified
// reference ScriptActions::executeAction of NAMED_KILL, TEAM_KILL, TEAM_DELETE and
// TEAM_DELETE_LIVING over real teams, default teams and objects.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_kill.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_KILL.json
//
// One vector per line:
//   make <name> <template> <team>        CREATE_NAMED_ON_TEAM_AT_WAYPOINT
//   die <obj>                            effectively dead without damage
//   act <type> <argument> = <objects>    then the destroy list is processed
// <objects> is, per object in creation order, "-" once it is gone, else
// "team,effectivelyDead,destroyed,health".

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
#include <cstring>
#include <sstream>
#include <string>
#include <vector>

using oracle_wp51::World;

struct ScPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<ScPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(ScPlayerNameTag);
struct ScCoordTag { using type = Coord3D Parameter::*; };
template struct MemberAccess<ScCoordTag, &Parameter::m_coord>;
ScCoordTag::type access_member(ScCoordTag);

static uint32_t g_state = 0x7e57c0deu;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string fx(float f) {
    uint32_t u;
    std::memcpy(&u, &f, 4);
    char b[16];
    std::snprintf(b, sizeof(b), "%08x", u);
    return b;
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

static std::vector<ObjectID> g_ids;

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    CreateTerrain* terrain = new CreateTerrain;
    TheTerrainLogic = terrain;
    w.load_ini(
        "Object ScUnit\n  KindOf = INFANTRY SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n"
        "Object ScTank\n  KindOf = VEHICLE SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 350\n    InitialHealth = 200\n  End\nEnd\n"
        "Object ScTech\n  KindOf = STRUCTURE TECH_BUILDING\n  Body = ActiveBody B\n    MaxHealth = 500\n    InitialHealth = 500\n  End\nEnd\n");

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
    static const char* kProtos[6] = {"teamNeutral", "teamAlpha", "teamBravo", "TeamA", "Multi1", "TeamB"};
    static const int kOwner[6] = {0, 1, 2, 1, 1, 2};
    for (int i = 0; i < 6; ++i) {
        Dict d;
        d.setAsciiString(TheKey_teamOwner, kPlayers[kOwner[i]]);
        TheTeamFactory->initTeam(kProtos[i], kPlayers[kOwner[i]], i != 4, &d);
    }
    for (int i = 0; i < 6; ++i) {
        if (i == 4) continue;
        Team* t = TheTeamFactory->findTeam(kProtos[i]);
        if (!t) t = TheTeamFactory->createTeam(kProtos[i]);
        t->setActive();
    }
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(Wp51PlayerDefaultTeamTag()) =
            TheTeamFactory->findTeam(kProtos[i]);
    std::string defaults = "defaults";
    for (Player* p : {ThePlayerList->getNeutralPlayer(), ThePlayerList->getNthPlayer(1), ThePlayerList->getNthPlayer(2)}) {
        Team* t = p->getDefaultTeam();
        defaults += std::string(" ") + (t ? t->getName().str() : "-");
    }
    line(defaults);
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));

    static const char* kNames[8] = {"N0", "N1", "N2", "N3", "N4", "N5", "N6", "N7"};
    static const char* kTemplates[3] = {"ScUnit", "ScTank", "ScTech"};
    static const char* kTeams[5] = {"teamAlpha", "TeamA", "Multi1", "TeamB", "Nobody"};
    static const int kActions[4] = {ScriptAction::NAMED_KILL, ScriptAction::TEAM_KILL,
                                    ScriptAction::TEAM_DELETE, ScriptAction::TEAM_DELETE_LIVING};

    for (int step = 0; step < 600; ++step) {
        const uint32_t what = pick(10);
        if (what < 6) {
            const std::string name = std::string(kNames[pick(8)]) + "_" + num(pick(40));
            const std::string tmpl = kTemplates[pick(3)];
            const std::string team = kTeams[pick(4)];
            ScriptAction* a = newInstance(ScriptAction)(ScriptAction::CREATE_NAMED_ON_TEAM_AT_WAYPOINT);
            a->getParameter(0)->friend_setString(name.c_str());
            a->getParameter(1)->friend_setString(tmpl.c_str());
            a->getParameter(2)->friend_setString(team.c_str());
            a->getParameter(3)->friend_setString("WP1");
            const ObjectID before = TheGameLogic->getObjectIDCounter();
            TheScriptActions->executeAction(a);
            deleteInstance(a);
            for (ObjectID id = before; id < TheGameLogic->getObjectIDCounter(); id = static_cast<ObjectID>(id + 1))
                g_ids.push_back(id);
            line("make " + name + " " + tmpl + " " + team);
            continue;
        }
        if (what == 6) {
            if (g_ids.empty()) continue;
            const int i = pick(g_ids.size());
            Object* o = TheGameLogic->findObjectByID(g_ids[i]);
            if (!o) continue;
            o->setEffectivelyDead(true);
            line("die " + num(i));
            continue;
        }
        const int type = kActions[pick(4)];
        std::string arg = kTeams[pick(pick(6) == 0 ? 5 : 4)];
        if (type == ScriptAction::NAMED_KILL) {
            // The name of a live or dead object, or one nobody has.
            arg = "Nobody";
            if (!g_ids.empty() && pick(6) != 0) {
                Object* o = TheGameLogic->findObjectByID(g_ids[pick(g_ids.size())]);
                if (o && o->getName().isNotEmpty()) arg = o->getName().str();
            }
        }
        ScriptAction* a = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
        a->getParameter(0)->friend_setString(arg.c_str());
        TheScriptActions->executeAction(a);
        deleteInstance(a);
        std::string states;
        for (size_t i = 0; i < g_ids.size(); ++i) {
            Object* o = TheGameLogic->findObjectByID(g_ids[i]);
            if (!o) {
                states += " -";
                continue;
            }
            states += " " + std::string(o->getTeam()->getName().str()) + "," +
                      num(o->isEffectivelyDead() ? 1 : 0) + "," + num(o->isDestroyed() ? 1 : 0) + "," +
                      fx(o->getBodyModule()->getHealth());
        }
        line("act " + num(type) + " " + arg + " =" + states);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
