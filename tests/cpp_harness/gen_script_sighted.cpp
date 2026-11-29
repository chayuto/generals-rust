// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the discovered and sighted script conditions (PKT-432):
// NAMED_DISCOVERED, TEAM_DISCOVERED, ENEMY_SIGHTED and TYPE_SIGHTED, evaluated
// by the unmodified reference ScriptConditions over real objects filed in a real
// PartitionManager, with its shroud and its range search.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_sighted.cpp -o <bin>
//   (also with --opt O0 and with --opt O2 --sanitize)
//   <bin> docs/golden_vectors/SCRIPT_SIGHTED.json
//
// The map is 10 by 10 cells of 100. One vector per line:
//   scene                              all objects go, the partition starts again
//   frame <n>
//   list <list> <type>                 OBJECTLIST_ADDOBJECTTYPE
//   make <name> <template> <team>      CREATE_NAMED_ON_TEAM_AT_WAYPOINT
//   cond <type> <parameter>...         s=text, i=integer
//   move <obj> <x> <y>
//   update                             PartitionManager::update
//   look <x> <y> <radius> <player mask>    doShroudReveal
//   unlook <x> <y> <radius> <player mask>  undoShroudReveal
//   status <obj> <bit> <0|1>
//   held <obj> <0|1>                   DISABLED_HELD
//   dead <obj> <0|1>                   setEffectivelyDead
//   defector <obj> <0|1>
//   vision <obj> <range>
//   relate <team> <team> <relation>    TEAM_SET_OVERRIDE_RELATION_TO_TEAM
//   enter <rider> <container>
//   leave <rider> <container>
//   destroy <obj>
//   eval <one 0/1 per condition>
// All coordinates and ranges are whole numbers.
//
// Not covered: a team of several instances, bridges, objects that move by their
// own logic, a saved game.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/ScriptActions.h"
#include "GameLogic/ScriptConditions.h"
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"

#include <cstdio>
#include <string>
#include <vector>

using oracle_wp51::World;

struct SgPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<SgPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(SgPlayerNameTag);

static_assert(Parameter::REL_ENEMY == 0 && Parameter::REL_NEUTRAL == 1 && Parameter::REL_FRIEND == 2,
              "the port compares the parameter with its relationship values");

static uint32_t g_state = 0x516478edu;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string num(long long v) { return std::to_string(v); }

class SgTerrain : public oracle_wp51::OracleTerrainLogic {
public:
    void addPoint(int id, const char* name) {
        Coord3D loc = {300.0f, 300.0f, 0.0f};
        Waypoint* way = newInstance(Waypoint)(static_cast<WaypointID>(id), name, &loc, "", "", "", false);
        way->setNext(m_waypointListHead);
        m_waypointListHead = way;
    }
};

// The neutral player's name is empty, as in a game.
static const char* kPlayers[3] = {"", "Alpha", "Bravo"};
static const char* kWho[5] = {"Alpha", "Bravo", "Alpha", "Bravo", "Nobody"};
static const char* kProtos[5] = {"teamNeutral", "teamAlpha", "teamBravo", "CdAlpha", "CdBravo"};
static const int kOwner[5] = {0, 1, 2, 1, 2};
static const int kTemplateCount = 6;
static const char* kTemplates[kTemplateCount] = {"CdUnit", "CdEye", "CdBlock", "CdTruck", "CdBeacon", "CdMast"};
static const char* kTypeArg[7] = {"CdUnit", "CdEye", "CdBlock", "CdTruck", "CdBeacon", "Picked", "Nothing"};
static const int kObjects = 10;
static const char* kNames[kObjects] = {"N0", "N1", "N2", "N3", "N4", "N5", "N6", "N7", "N8", "N9"};
static const int kStatus[3] = {OBJECT_STATUS_STEALTHED, OBJECT_STATUS_DETECTED, OBJECT_STATUS_DISGUISED};

static FILE* g_out = nullptr;
static void line(const std::string& s) { std::fprintf(g_out, "\"%s\",\n", s.c_str()); }

struct Arg {
    char kind;
    std::string text;
    int value;
};
static Arg S(const char* s) { return {'s', s, 0}; }
static Arg I(int v) { return {'i', "", v}; }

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
        } else {
            p->friend_setInt(a.value);
            out += " i" + num(a.value);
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

static void relate(const char* from, const char* to, int relation) {
    ScriptAction* a = newInstance(ScriptAction)(ScriptAction::TEAM_SET_OVERRIDE_RELATION_TO_TEAM);
    a->getParameter(0)->friend_setString(from);
    a->getParameter(1)->friend_setString(to);
    a->getParameter(2)->friend_setInt(relation);
    TheScriptActions->executeAction(a);
    deleteInstance(a);
    line(std::string("relate ") + from + " " + to + " " + num(relation));
}

// Positions: mostly in the middle of the map, so that things are near each
// other; sometimes anywhere, on an edge or off the map.
static void place(int& x, int& y) {
    static const int kEdge[6] = {-120, 0, 1, 999, 1000, 1120};
    const uint32_t how = pick(12);
    if (how < 7) {
        x = 200 + int(pick(500));
        y = 200 + int(pick(500));
    } else if (how < 9) {
        x = int(pick(1000));
        y = int(pick(1000));
    } else {
        x = kEdge[pick(6)];
        y = pick(2) ? kEdge[pick(6)] : 200 + int(pick(500));
    }
}

static void moveObject(Object* obj, int index) {
    int x, y;
    place(x, y);
    Coord3D at = {Real(x), Real(y), 0.0f};
    obj->setPosition(&at);
    line("move " + num(index) + " " + num(x) + " " + num(y));
}

static void update() {
    ThePartitionManager->update();
    line("update");
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    SgTerrain* terrain = new SgTerrain;
    TheTerrainLogic = terrain;
    terrain->extent.lo = {0.0f, 0.0f, 0.0f};
    terrain->extent.hi = {1000.0f, 1000.0f, 100.0f};
    TheWritableGlobalData->m_partitionCellSize = 100.0f;
    TheWritableGlobalData->m_unlookPersistDuration = 2;
    w.load_ini(
        "Object CdUnit\n  KindOf = INFANTRY SELECTABLE\n  TransportSlotCount = 1\n  VisionRange = 250\n  ShroudClearingRange = 0\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  Behavior = AIUpdateInterface AI\n  End\nEnd\n"
        "Object CdEye\n  KindOf = VEHICLE SELECTABLE\n  VisionRange = 200\n  ShroudClearingRange = 150\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n"
        "Object CdBlock\n  KindOf = STRUCTURE SELECTABLE IMMOBILE\n  VisionRange = 300\n  ShroudClearingRange = 0\n  Geometry = BOX\n  GeometryMajorRadius = 130\n  GeometryMinorRadius = 70\n  GeometryHeight = 20\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n"
        "Object CdTruck\n  KindOf = VEHICLE SELECTABLE\n  VisionRange = 180\n  ShroudClearingRange = 0\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  Behavior = TransportContain T\n    Slots = 3\n    AllowInsideKindOf = INFANTRY\n  End\nEnd\n"
        "Object CdBeacon\n  KindOf = INERT ALWAYS_VISIBLE\n  VisionRange = 400\n  ShroudClearingRange = 0\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n"
        "Object CdMast\n  KindOf = STRUCTURE IMMOBILE\n  VisionRange = 0\n  ShroudClearingRange = 0\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n");

    g_out = std::fopen(argv[1], "w");
    if (!g_out) return 1;
    std::fprintf(g_out, "{\"vectors\":[\n");
    terrain->addPoint(1, "WP1");

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;
    TheScriptConditions = new ScriptConditions;
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(SgPlayerNameTag()) = NAMEKEY(kPlayers[i]);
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
    // As in a game: allied to itself, Alpha and Bravo at war, the neutral
    // player neutral. (The oracle world sets its own pairs; replace them all.)
    for (int i = 0; i < 3; ++i)
        for (int j = 0; j < 3; ++j)
            ThePlayerList->getNthPlayer(i)->setPlayerRelationship(
                ThePlayerList->getNthPlayer(j), i == j ? ALLIES : i && j ? ENEMIES : NEUTRAL);

    std::vector<ObjectID> ids;
    UnsignedInt frame = 1;
    auto setFrame = [&]() {
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        line("frame " + num(frame));
    };
    for (int scene = 0; scene < 60; ++scene) {
        for (ObjectID id : ids)
            if (Object* o = TheGameLogic->findObjectByID(id)) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ids.clear();
        TheScriptEngine->reset();
        TheScriptConditions->reset();
        ThePartitionManager->reset();
        ThePartitionManager->init();
        if (ThePartitionManager->getCellCountX() * ThePartitionManager->getCellCountY() != 100) return 3;
        line("scene");
        setFrame();
        // A list of its own per scene, so that nothing carries over.
        const std::string picked = "Picked" + num(scene);
        for (int i = 0; i < 2; ++i) {
            const char* type = kTemplates[pick(5)];
            act(ScriptAction::OBJECTLIST_ADDOBJECTTYPE, {picked, type});
            line("list " + picked + " " + type);
        }
        // The overrides are kept by the teams, so they add up over the scenes.
        for (int i = 0; i < 6; ++i)
            relate(kProtos[pick(5)], kProtos[pick(5)], int(pick(3)));
        std::vector<int> tmpl;
        for (int i = 0; i < kObjects; ++i) {
            const int t = i < 2 ? 0 : i == 2 ? 3 : i == 3 ? 1 : int(pick(kTemplateCount));
            const int team = int(pick(5));
            const ObjectID before = TheGameLogic->getObjectIDCounter();
            act(ScriptAction::CREATE_NAMED_ON_TEAM_AT_WAYPOINT,
                {kNames[i], kTemplates[t], kProtos[team], "WP1"});
            if (TheGameLogic->getObjectIDCounter() != before + 1) return 4;
            ids.push_back(before);
            tmpl.push_back(t);
            line(std::string("make ") + kNames[i] + " " + kTemplates[t] + " " + kProtos[team]);
            moveObject(TheGameLogic->findObjectByID(before), i);
        }

        std::vector<Condition*> conds;
        auto name = [&]() { return pick(16) == 0 ? "Nobody" : kNames[pick(kObjects)]; };
        auto team = [&]() { return pick(16) == 0 ? "Nobody" : kProtos[pick(5)]; };
        for (int k = 0; k < 6; ++k) {
            const char* t = kTypeArg[pick(7)];
            const std::string wanted = std::string(t) == "Picked" ? picked : std::string(t);
            conds.push_back(make(Condition::NAMED_DISCOVERED, {S(name()), S(kWho[pick(5)])}));
            conds.push_back(make(Condition::TEAM_DISCOVERED, {S(team()), S(kWho[pick(5)])}));
            const int rel = int(pick(3));
            conds.push_back(make(Condition::ENEMY_SIGHTED, {S(name()), I(rel), S(kPlayers[pick(3)])}));
            conds.push_back(make(Condition::ENEMY_SIGHTED, {S(name()), I(int(pick(3))), S(kWho[pick(5)])}));
            conds.push_back(make(Condition::TYPE_SIGHTED, {S(name()), S(wanted.c_str()), S(kWho[pick(5)])}));
        }

        // The first answers come before any partition update.
        std::vector<std::pair<int, std::pair<int, int>>> circles;
        std::vector<int> circleMasks;
        for (int step = 0; step < 50; ++step) {
            std::string answers;
            for (Condition* c : conds) answers += TheScriptConditions->evaluateCondition(c) ? '1' : '0';
            line("eval " + answers);
            const int ops = 1 + int(pick(4));
            for (int op = 0; op < ops; ++op) {
                const uint32_t what = pick(30);
                const int a = int(pick(kObjects));
                Object* obj = TheGameLogic->findObjectByID(ids[a]);
                if (what < 5) {
                    const int x = 100 + int(pick(800)), y = 100 + int(pick(800));
                    const int radius = 50 + int(pick(400));
                    const int mask = 1 << pick(3);
                    ThePartitionManager->doShroudReveal(Real(x), Real(y), Real(radius), static_cast<PlayerMaskType>(mask));
                    circles.push_back({x, {y, radius}});
                    circleMasks.push_back(mask);
                    line("look " + num(x) + " " + num(y) + " " + num(radius) + " " + num(mask));
                    continue;
                }
                if (what < 9) {
                    if (circles.empty()) continue;
                    const size_t i = pick(uint32_t(circles.size()));
                    const int x = circles[i].first, y = circles[i].second.first, radius = circles[i].second.second;
                    const int mask = circleMasks[i];
                    ThePartitionManager->undoShroudReveal(Real(x), Real(y), Real(radius), static_cast<PlayerMaskType>(mask));
                    circles.erase(circles.begin() + i);
                    circleMasks.erase(circleMasks.begin() + i);
                    line("unlook " + num(x) + " " + num(y) + " " + num(radius) + " " + num(mask));
                    continue;
                }
                if (what < 11) {
                    relate(kProtos[pick(5)], kProtos[pick(5)], int(pick(3)));
                    continue;
                }
                if (!obj) continue;
                if (what < 16) {
                    // A rider stays where its container is.
                    if (obj->getContainedBy()) continue;
                    moveObject(obj, a);
                } else if (what < 19) {
                    const int bit = kStatus[pick(3)];
                    const int on = pick(3) != 0;
                    obj->setStatus(MAKE_OBJECT_STATUS_MASK(bit), on);
                    line("status " + num(a) + " " + num(bit) + " " + num(on));
                } else if (what < 20) {
                    if (obj->getContainedBy()) continue;
                    const int on = pick(2);
                    if (on) obj->setDisabled(DISABLED_HELD);
                    else obj->clearDisabled(DISABLED_HELD);
                    line("held " + num(a) + " " + num(on));
                } else if (what < 22) {
                    const int on = pick(3) == 0;
                    obj->setEffectivelyDead(on);
                    line("dead " + num(a) + " " + num(on));
                } else if (what < 23) {
                    const int on = pick(3) == 0;
                    obj->friend_setUndetectedDefector(on);
                    line("defector " + num(a) + " " + num(on));
                } else if (what < 24) {
                    const int range = 50 * int(pick(10));
                    obj->setVisionRange(Real(range));
                    line("vision " + num(a) + " " + num(range));
                } else if (what < 27) {
                    Object* box = TheGameLogic->findObjectByID(ids[2]);
                    if (tmpl[a] != 0 || obj->getContainedBy() || !box || !box->getContain()) continue;
                    if (!box->getContain()->isValidContainerFor(obj, TRUE)) continue;
                    box->getContain()->addToContain(obj);
                    line("enter " + num(a) + " 2");
                } else if (what < 29) {
                    Object* box = obj->getContainedBy();
                    if (!box) continue;
                    box->getContain()->removeFromContain(obj, FALSE);
                    line("leave " + num(a) + " 2");
                } else if (pick(4) == 0 && !obj->getContainedBy() &&
                           (!obj->getContain() || obj->getContain()->getContainCount() == 0)) {
                    TheGameLogic->destroyObject(obj);
                    TheGameLogic->processDestroyList();
                    line("destroy " + num(a));
                }
            }
            // Mostly updated; sometimes the answers see the old filing.
            if (step >= 1 && pick(4) != 0) update();
            frame += 1;
            setFrame();
        }
        for (Condition* c : conds) deleteInstance(c);
    }
    std::fprintf(g_out, "\"end\"\n]}\n");
    std::fclose(g_out);
    std::fflush(nullptr);
    _exit(0);
}
