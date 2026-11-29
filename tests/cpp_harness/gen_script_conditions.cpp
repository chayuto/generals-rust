// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the script conditions that read the state of single objects
// (PKT-432): attackers, status bits, containers, completed waypoint paths,
// garrisons and the destroyed-buildings condition, evaluated by the unmodified
// reference ScriptConditions over real teams and objects.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_conditions.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_CONDITIONS.json
//
// One vector per line:
//   way <id> <label> <label> <label>
//   scene                              all objects, names and object lists go
//   list <list> <type>                 OBJECTLIST_ADDOBJECTTYPE
//   make <name> <template> <team>      CREATE_NAMED_ON_TEAM_AT_WAYPOINT
//   cond <type> <parameter>...         s=text, i=integer, o=object status bit
//   damage <obj> <attacker|-1> <player mask> <attacker template|->
//   status <obj> <bit> <0|1>
//   enter <rider> <container>
//   leave <rider> <container>
//   reached <obj> <waypoint id|0>      the AI's completed waypoint
//   destroy <obj>
//   frame <n>
//   eval <one 0/1 per condition>
//
// Not covered: AI states other than the completed waypoint, TEAM_ATTACKED_*
// on a team of several instances.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/Damage.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/ScriptActions.h"
#include "GameLogic/ScriptConditions.h"
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"

#include <cstdio>
#include <string>
#include <vector>

using oracle_wp51::World;

struct CdPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<CdPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(CdPlayerNameTag);
struct CdStatusTag { using type = ObjectStatusMaskType Parameter::*; };
template struct MemberAccess<CdStatusTag, &Parameter::m_objectStatus>;
CdStatusTag::type access_member(CdStatusTag);
struct CdWayTag { using type = const Waypoint* AIUpdateInterface::*; };
template struct MemberAccess<CdWayTag, &AIUpdateInterface::m_completedWaypoint>;
CdWayTag::type access_member(CdWayTag);

static uint32_t g_state = 0x0c0d1710u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string num(long long v) { return std::to_string(v); }

class CdTerrain : public oracle_wp51::OracleTerrainLogic {
public:
    Waypoint* addPoint(int id, const char* name, const char* a, const char* b, const char* c) {
        Coord3D loc = {300.0f, 300.0f, 0.0f};
        Waypoint* way = newInstance(Waypoint)(static_cast<WaypointID>(id), name, &loc, a, b, c, false);
        way->setNext(m_waypointListHead);
        m_waypointListHead = way;
        return way;
    }
};

// The neutral player's name is empty, as in a game.
static const char* kPlayers[3] = {"", "Alpha", "Bravo"};
static const char* kWho[5] = {"", "Alpha", "Bravo", "Nobody", "Alpha"};
// The oracle world already has teams called TeamA and TeamB, with other owners.
static const char* kProtos[5] = {"teamNeutral", "teamAlpha", "teamBravo", "CdAlpha", "CdBravo"};
static const int kOwner[5] = {0, 1, 2, 1, 2};
static const char* kTeamArg[6] = {"teamNeutral", "teamAlpha", "teamBravo", "CdAlpha", "CdBravo", "Nobody"};
static const char* kTemplates[5] = {"CdUnit", "CdTank", "CdBunker", "CdTruck", "CdRock"};
static const char* kTypeArg[5] = {"CdUnit", "CdTank", "CdTruck", "Picked", "Nothing"};
static const char* kNames[8] = {"N0", "N1", "N2", "N3", "N4", "N5", "N6", "N7"};
static const char* kPaths[5] = {"North", "South", "East", "", "West"};
static const int kStatus[4] = {OBJECT_STATUS_STEALTHED, OBJECT_STATUS_DETECTED,
                               OBJECT_STATUS_UNSELECTABLE, OBJECT_STATUS_REPULSOR};

static FILE* g_out = nullptr;
static void line(const std::string& s) { std::fprintf(g_out, "\"%s\",\n", s.c_str()); }

struct Arg {
    char kind;
    std::string text;
    int value;
};
static Arg S(const char* s) { return {'s', s, 0}; }
static Arg I(int v) { return {'i', "", v}; }
static Arg O(int bit) { return {'o', "", bit}; }

static Condition* make(Condition::ConditionType type, const std::vector<Arg>& args) {
    Condition* c = newInstance(Condition)(type);
    if (static_cast<size_t>(c->getNumParameters()) != args.size()) _exit(5);
    std::string out = "cond " + num(type);
    for (size_t i = 0; i < args.size(); ++i) {
        Parameter* p = c->getParameter(static_cast<Int>(i));
        const Arg& a = args[i];
        if (a.kind == 's') {
            p->friend_setString(a.text.c_str());
            out += " s" + a.text;
        } else if (a.kind == 'i') {
            p->friend_setInt(a.value);
            out += " i" + num(a.value);
        } else {
            p->*access_member(CdStatusTag()) = MAKE_OBJECT_STATUS_MASK(a.value);
            out += " o" + num(a.value);
        }
    }
    line(out);
    return c;
}

static void act(int type, const std::vector<std::string>& s) {
    ScriptAction* a = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
    for (size_t i = 0; i < s.size(); ++i)
        a->getParameter(static_cast<Int>(i))->friend_setString(s[i].c_str());
    TheScriptActions->executeAction(a);
    deleteInstance(a);
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    CdTerrain* terrain = new CdTerrain;
    TheTerrainLogic = terrain;
    w.load_ini(
        "Object CdUnit\n  KindOf = INFANTRY SELECTABLE\n  TransportSlotCount = 1\n  Body = ActiveBody B\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\n  Behavior = AIUpdateInterface AI\n  End\nEnd\n"
        "Object CdTank\n  KindOf = VEHICLE SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\nEnd\n"
        "Object CdBunker\n  KindOf = STRUCTURE SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\n  Behavior = GarrisonContain G\n    ContainMax = 3\n  End\nEnd\n"
        "Object CdTruck\n  KindOf = VEHICLE SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\n  Behavior = TransportContain T\n    Slots = 2\n    AllowInsideKindOf = INFANTRY\n  End\nEnd\n"
        "Object CdRock\n  KindOf = INERT\nEnd\n");

    g_out = std::fopen(argv[1], "w");
    if (!g_out) return 1;
    std::fprintf(g_out, "{\"vectors\":[\n");

    terrain->addPoint(1, "WP1", "", "", "");
    Waypoint* ways[3];
    ways[0] = terrain->addPoint(2, "WP2", "North", "", "");
    ways[1] = terrain->addPoint(3, "WP3", "West", "South", "");
    ways[2] = terrain->addPoint(4, "WP4", "West", "West", "East");
    line("way 2 North - -");
    line("way 3 West South -");
    line("way 4 West West East");

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;
    TheScriptConditions = new ScriptConditions;
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(CdPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    TheScriptEngine->reset();
    for (int i = 0; i < 5; ++i) {
        Dict d;
        d.setAsciiString(TheKey_teamOwner, kPlayers[kOwner[i]]);
        TheTeamFactory->initTeam(kProtos[i], kPlayers[kOwner[i]], TRUE, &d);
    }
    for (int i = 0; i < 5; ++i) {
        Team* t = TheTeamFactory->findTeam(kProtos[i]);
        if (!t) t = TheTeamFactory->createTeam(kProtos[i]);
        t->setActive();
        if (t->getControllingPlayer() != ThePlayerList->getNthPlayer(kOwner[i])) return 6;
    }
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(Wp51PlayerDefaultTeamTag()) =
            TheTeamFactory->findTeam(kProtos[i]);
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));

    std::vector<ObjectID> ids;
    UnsignedInt frame = 1;
    for (int scene = 0; scene < 40; ++scene) {
        for (ObjectID id : ids)
            if (Object* o = TheGameLogic->findObjectByID(id)) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ids.clear();
        TheScriptEngine->reset();
        TheScriptConditions->reset();
        line("scene");
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        line("frame " + num(frame));
        // A list of its own per scene, so that nothing carries over.
        const std::string picked = "Picked" + num(scene);
        for (int i = 0; i < 2; ++i) {
            const char* type = kTemplates[pick(4)];
            act(ScriptAction::OBJECTLIST_ADDOBJECTTYPE, {picked, type});
            line("list " + picked + " " + type);
        }
        auto wanted = [&]() {
            const char* t = kTypeArg[pick(5)];
            return std::string(t) == "Picked" ? picked : std::string(t);
        };
        std::vector<int> tmpl;
        for (int i = 0; i < 8; ++i) {
            // Enough containers and riders for entering to happen.
            const int t = i < 3 ? 0 : i == 3 ? 2 : i == 4 ? 3 : int(pick(5));
            const int team = int(pick(5));
            const ObjectID before = TheGameLogic->getObjectIDCounter();
            act(ScriptAction::CREATE_NAMED_ON_TEAM_AT_WAYPOINT,
                {kNames[i], kTemplates[t], kProtos[team], "WP1"});
            if (TheGameLogic->getObjectIDCounter() != before + 1) return 3;
            ids.push_back(before);
            tmpl.push_back(t);
            line(std::string("make ") + kNames[i] + " " + kTemplates[t] + " " + kProtos[team]);
        }

        std::vector<Condition*> conds;
        auto name = [&]() { return pick(12) == 0 ? "Nobody" : kNames[pick(8)]; };
        auto holder = [&]() { return pick(4) == 0 ? name() : kNames[3 + pick(2)]; };
        auto team = [&]() { return kTeamArg[pick(pick(5) == 0 ? 6 : 5)]; };
        for (int k = 0; k < 4; ++k) {
            const std::string byName = wanted(), byTeam = wanted();
            conds.push_back(make(Condition::NAMED_ATTACKED_BY_OBJECTTYPE, {S(name()), S(byName.c_str())}));
            conds.push_back(make(Condition::TEAM_ATTACKED_BY_OBJECTTYPE, {S(team()), S(byTeam.c_str())}));
            conds.push_back(make(Condition::NAMED_ATTACKED_BY_PLAYER, {S(name()), S(kWho[pick(5)])}));
            conds.push_back(make(Condition::TEAM_ATTACKED_BY_PLAYER, {S(team()), S(kWho[pick(5)])}));
            conds.push_back(make(Condition::UNIT_HAS_OBJECT_STATUS, {S(name()), O(kStatus[pick(4)])}));
            conds.push_back(make(Condition::TEAM_ALL_HAS_OBJECT_STATUS, {S(team()), O(kStatus[pick(4)])}));
            conds.push_back(make(Condition::TEAM_SOME_HAVE_OBJECT_STATUS, {S(team()), O(kStatus[pick(4)])}));
            conds.push_back(make(Condition::BUILDING_ENTERED_BY_PLAYER, {S(kWho[pick(5)]), S(holder())}));
            conds.push_back(make(Condition::NAMED_BUILDING_IS_EMPTY, {S(holder())}));
            conds.push_back(make(Condition::NAMED_HAS_FREE_CONTAINER_SLOTS, {S(holder())}));
            conds.push_back(make(Condition::UNIT_EMPTIED, {S(holder())}));
            conds.push_back(make(Condition::SKIRMISH_PLAYER_HAS_COMPARISON_GARRISONED,
                                 {S(kWho[pick(5)]), I(int(pick(6))), I(int(pick(3)))}));
            conds.push_back(make(Condition::NAMED_REACHED_WAYPOINTS_END, {S(kNames[pick(3)]), S(kPaths[pick(5)])}));
            conds.push_back(make(Condition::TEAM_REACHED_WAYPOINTS_END, {S(team()), S(kPaths[pick(5)])}));
            conds.push_back(make(Condition::PLAYER_DESTROYED_N_BUILDINGS_PLAYER,
                                 {S(kWho[pick(5)]), I(int(pick(3))), S(kWho[pick(5)])}));
        }

        for (int step = 0; step < 40; ++step) {
            std::string answers;
            for (Condition* c : conds) answers += TheScriptConditions->evaluateCondition(c) ? '1' : '0';
            line("eval " + answers);
            const int ops = 1 + int(pick(3));
            for (int op = 0; op < ops; ++op) {
                const uint32_t what = pick(20);
                const int a = int(pick(8));
                Object* obj = TheGameLogic->findObjectByID(ids[a]);
                if (!obj) continue;
                if (what < 4) {
                    const int by = pick(8) == 0 ? -1 : int(pick(8));
                    Object* attacker = by < 0 ? nullptr : TheGameLogic->findObjectByID(ids[by]);
                    DamageInfo info;
                    info.in.m_damageType = DAMAGE_UNRESISTABLE;
                    info.in.m_amount = 1.0f;
                    info.in.m_sourceID = attacker ? ids[by] : INVALID_ID;
                    const int mask = pick(3) == 0 ? (1 << pick(3)) : 0;
                    info.in.m_sourcePlayerMask = static_cast<PlayerMaskType>(mask);
                    const char* source = "-";
                    if (pick(4) == 0) {
                        source = kTemplates[pick(4)];
                        info.in.m_sourceTemplate = TheThingFactory->findTemplate(source);
                    }
                    if (!obj->getBodyModule()) continue;
                    obj->attemptDamage(&info);
                    line("damage " + num(a) + " " + num(attacker ? by : -1) + " " + num(mask) + " " + source);
                } else if (what < 8) {
                    const int bit = kStatus[pick(4)];
                    const int on = pick(4) != 0;
                    obj->setStatus(MAKE_OBJECT_STATUS_MASK(bit), on);
                    line("status " + num(a) + " " + num(bit) + " " + num(on));
                } else if (what < 12) {
                    // Mostly the truck, so that it is often full.
                    const int into = pick(2) ? 4 : 3 + int(pick(5));
                    Object* box = TheGameLogic->findObjectByID(ids[into]);
                    if (tmpl[a] != 0 || obj->getContainedBy() || !box || !box->getContain()) continue;
                    if (!box->getContain()->isValidContainerFor(obj, TRUE)) continue;
                    box->getContain()->addToContain(obj);
                    line("enter " + num(a) + " " + num(into));
                } else if (what < 15) {
                    Object* box = obj->getContainedBy();
                    if (!box) continue;
                    int into = -1;
                    for (int i = 0; i < 8; ++i)
                        if (ids[i] == box->getID()) into = i;
                    box->getContain()->removeFromContain(obj, FALSE);
                    line("leave " + num(a) + " " + num(into));
                } else if (what < 19) {
                    AIUpdateInterface* ai = obj->getAIUpdateInterface();
                    if (!ai) continue;
                    const int which = int(pick(4));
                    ai->*access_member(CdWayTag()) = which == 3 ? nullptr : ways[which];
                    line("reached " + num(a) + " " + num(which == 3 ? 0 : which + 2));
                } else if (pick(3) == 0 && !obj->getContainedBy() &&
                           (!obj->getContain() || obj->getContain()->getContainCount() == 0)) {
                    TheGameLogic->destroyObject(obj);
                    TheGameLogic->processDestroyList();
                    line("destroy " + num(a));
                }
            }
            frame += pick(6) == 0 ? 2 : pick(8) == 0 ? 0 : 1;
            TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
            line("frame " + num(frame));
        }
        for (Condition* c : conds) deleteInstance(c);
    }
    std::fprintf(g_out, "\"end\"\n]}\n");
    std::fclose(g_out);
    std::fflush(nullptr);
    _exit(0);
}
