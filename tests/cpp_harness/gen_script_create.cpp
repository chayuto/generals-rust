// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the script actions that create one object (PKT-431): the
// unmodified reference ScriptActions::executeAction over real teams, objects,
// the script engine's name cache and waypoints.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_create.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_CREATE.json
//
// One vector per line:
//   way <name> <x> <y> <z>               a waypoint
//   kill <obj> | destroy <obj>           effectively dead, or destroyed
//   act <type> <name> <template> <team> <way> <x> <y> <z> <angle> = <new> / <names> / <teams>
// <new> is "-" or "team,x,y,z,angle". <names> answers, per unit name, the
// object it finds and whether the name is known without one. <teams> is, per
// team name, "instances.active-first.members".
// Floats are bits in hex; objects are numbered in creation order.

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

static const char* kNames[4] = {"N0", "N1", "N2", "N3"};
static const char* kTeams[6] = {"TeamA", "Single1", "Single2", "Multi1", "Multi2", "TeamB"};
static const bool kSingle[6] = {true, true, true, false, false, true};
static const int kOwner[6] = {1, 1, 2, 1, 2, 2};

static std::vector<ObjectID> g_ids;

static int index_of(const Object* o) {
    if (!o) return -1;
    for (size_t i = 0; i < g_ids.size(); ++i)
        if (g_ids[i] == o->getID()) return static_cast<int>(i);
    return -2;
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    CreateTerrain* terrain = new CreateTerrain;
    TheTerrainLogic = terrain;
    w.load_ini(
        "Object ScUnit\n  KindOf = INFANTRY SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n"
        "Object ScRock\n  KindOf = SHRUBBERY\nEnd\n");

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"vectors\":[\n");
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };

    for (int i = 1; i <= 5; ++i) {
        const std::string name = "WP" + num(i);
        const float x = static_cast<float>(pick(900)) + static_cast<float>(pick(8)) * 0.125f;
        const float y = static_cast<float>(pick(900));
        const float z = static_cast<float>(pick(5)) * 0.5f;
        terrain->addPoint(i, name.c_str(), x, y, z);
        line("way " + name + " " + fx(x) + " " + fx(y) + " " + fx(z));
    }

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;
    static const char* kPlayers[3] = {"Neutral", "Alpha", "Bravo"};
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(ScPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    TheScriptEngine->reset();
    for (int i = 0; i < 6; ++i) {
        Dict d;
        d.setAsciiString(TheKey_teamOwner, kPlayers[kOwner[i]]);
        TheTeamFactory->initTeam(kTeams[i], kPlayers[kOwner[i]], kSingle[i], &d);
    }
    // TeamA and TeamB start with an active instance; the others do not.
    for (int i = 0; i < 6; i += 5) {
        Team* t = TheTeamFactory->findTeam(kTeams[i]);
        if (!t) t = TheTeamFactory->createTeam(kTeams[i]);
        t->setActive();
    }
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));

    static const int kActions[4] = {
        ScriptAction::CREATE_OBJECT, ScriptAction::CREATE_NAMED_ON_TEAM_AT_WAYPOINT,
        ScriptAction::CREATE_UNNAMED_ON_TEAM_AT_WAYPOINT,
        ScriptAction::UNIT_SPAWN_NAMED_LOCATION_ORIENTATION,
    };

    for (int step = 0; step < 500; ++step) {
        if (!g_ids.empty() && pick(3) == 0) {
            const int i = pick(g_ids.size());
            Object* o = TheGameLogic->findObjectByID(g_ids[i]);
            if (o) {
                if (pick(2) == 0) {
                    o->setEffectivelyDead(true);
                    line("kill " + num(i));
                } else {
                    TheGameLogic->destroyObject(o);
                    TheGameLogic->processDestroyList();
                    line("destroy " + num(i));
                }
            }
        }
        const int type = kActions[pick(4)];
        const std::string name = kNames[pick(4)];
        const std::string tmpl = pick(10) == 0 ? "ScMissing" : (pick(4) == 0 ? "ScRock" : "ScUnit");
        const std::string team = kTeams[pick(6)];
        const std::string way = pick(8) == 0 ? "Nowhere" : "WP" + num(1 + pick(5));
        Coord3D at;
        at.x = static_cast<float>(pick(900)) + static_cast<float>(pick(8)) * 0.125f;
        at.y = static_cast<float>(pick(900));
        at.z = static_cast<float>(pick(3));
        const float angle = (static_cast<float>(pick(1400)) - 700.0f) * 0.01f;

        ScriptAction* a = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
        auto text = [&](int i, const std::string& s) { a->getParameter(i)->friend_setString(s.c_str()); };
        auto place = [&](int i) {
            a->getParameter(i)->*access_member(ScCoordTag()) = at;
            a->getParameter(i + 1)->friend_setReal(angle);
        };
        if (type == ScriptAction::CREATE_OBJECT) {
            text(0, tmpl);
            text(1, team);
            place(2);
        } else if (type == ScriptAction::CREATE_NAMED_ON_TEAM_AT_WAYPOINT) {
            text(0, name);
            text(1, tmpl);
            text(2, team);
            text(3, way);
        } else if (type == ScriptAction::CREATE_UNNAMED_ON_TEAM_AT_WAYPOINT) {
            text(0, tmpl);
            text(1, team);
            text(2, way);
        } else {
            text(0, name);
            text(1, tmpl);
            text(2, team);
            place(3);
        }

        const ObjectID before = TheGameLogic->getObjectIDCounter();
        TheScriptActions->executeAction(a);
        deleteInstance(a);

        std::string made = "-";
        for (ObjectID id = before; id < TheGameLogic->getObjectIDCounter(); id = static_cast<ObjectID>(id + 1)) {
            Object* o = TheGameLogic->findObjectByID(id);
            if (!o) return 3;
            g_ids.push_back(id);
            const Coord3D* p = o->getPosition();
            const std::string entry = std::string(o->getTeam()->getName().str()) + "," + fx(p->x) + "," +
                                      fx(p->y) + "," + fx(p->z) + "," + fx(o->getOrientation());
            made = made == "-" ? entry : made + ";" + entry;
        }
        std::string names;
        for (int k = 0; k < 4; ++k) {
            names += " " + num(index_of(TheScriptEngine->getUnitNamed(kNames[k]))) + "." +
                     num(TheScriptEngine->didUnitExist(kNames[k]) ? 1 : 0);
        }
        std::string teams;
        for (int k = 0; k < 6; ++k) {
            TeamPrototype* proto = TheTeamFactory->findTeamPrototype(kTeams[k]);
            int instances = 0, members = 0, active = 0;
            for (DLINK_ITERATOR<Team> it = proto->iterate_TeamInstanceList(); !it.done(); it.advance()) {
                Team* t = it.cur();
                if (instances == 0) active = t->isActive() ? 1 : 0;
                ++instances;
                for (DLINK_ITERATOR<Object> m = t->iterate_TeamMemberList(); !m.done(); m.advance()) ++members;
            }
            teams += " " + num(instances) + "." + num(active) + "." + num(members);
        }
        line("act " + num(type) + " " + name + " " + tmpl + " " + team + " " + way + " " + fx(at.x) + " " +
             fx(at.y) + " " + fx(at.z) + " " + fx(angle) + " = " + made + " /" + names + " /" + teams);
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
