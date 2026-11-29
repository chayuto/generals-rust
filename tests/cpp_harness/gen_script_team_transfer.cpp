// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the script action that gives a team to another player (PKT-431): the
// unmodified reference ScriptActions::executeAction of TEAM_TRANSFER_TO_PLAYER, so
// Team::setControllingPlayer, Object::onCapture and updateUpgradeModules, over real
// players, teams, upgrades, dozers and AI units, and the sale of a faction structure that
// a skirmish computer player takes.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_team_transfer.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_TEAM_TRANSFER.json
//
// One vector per line:
//   make <name> <template> <team>        CREATE_NAMED_ON_TEAM_AT_WAYPOINT
//   busy <obj>                           aiBusy
//   repair <dozer> <obj>                 newTask(DOZER_TASK_REPAIR)
//   lock <obj>                           the SCRIPT_UNSELLABLE status
//   ally <player> <player> <relation>
//   ai <player> <0|1>                    the player has a skirmish AI, or none
//   give <team> <player> = <objects> | <players> $ <sales> $ <sell list>
// <sales> is, per object, "sold,unselectable,constructionPercent" ("-" once gone) and
// <sell list> is BuildAssistant's, as "object:frame".
// <objects> is, per object in creation order, "-" once it is gone, else
// "player,health,unsellable,idle,repairTarget" ("-" for no AI, or no dozer). <players>
// is, per player, "radars,tech,faction,production,consumption[prototype,...]", with the
// counts of captured buildings.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/BuildAssistant.h"
#include "Common/Energy.h"
#include "Common/PlayerList.h"
#include "Common/ScoreKeeper.h"
#include "Common/Team.h"
#include "Common/Upgrade.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/AISkirmishPlayer.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/DozerAIUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/ScriptActions.h"
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"

#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

using oracle_wp51::World;

struct ScPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<ScPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(ScPlayerNameTag);
struct ScCoordTag { using type = Coord3D Parameter::*; };
template struct MemberAccess<ScCoordTag, &Parameter::m_coord>;
ScCoordTag::type access_member(ScCoordTag);
#define TT_TAG(tag, type_, cls, member)                 \
    struct tag { using type = type_ cls::*; };          \
    template struct MemberAccess<tag, &cls::member>;    \
    type_ cls::* access_member(tag);
TT_TAG(TtRadarTag, Int, Player, m_radarCount)
TT_TAG(TtTechTag, Int, ScoreKeeper, m_totalTechBuildingsCaptured)
TT_TAG(TtFactionTag, Int, ScoreKeeper, m_totalFactionBuildingsCaptured)
TT_TAG(TtProtoListTag, Player::PlayerTeamList, Player, m_playerTeamPrototypes)
TT_TAG(TtAiTag, AIPlayer*, Player, m_ai)
TT_TAG(TtSellListTag, ObjectSellList, BuildAssistant, m_sellList)

static uint32_t g_state = 0x7ea0517eu;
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

static std::string unit(const char* name, const char* kind_of, const std::string& rest) {
    return std::string("Object ") + name + "\n  KindOf = " + kind_of +
           "\n  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n" + rest +
           "End\n";
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    CreateTerrain* terrain = new CreateTerrain;
    TheTerrainLogic = terrain;
    w.load_ini(
        std::string("Locomotor TtWheels\n  Surfaces = GROUND\n  Appearance = FOUR_WHEELS\n  Speed = 30\n"
                    "  TurnRate = 180\n  Acceleration = 100\n  Braking = 100\nEnd\n"
                    "Upgrade Upgrade_TtRadar\n  Type = PLAYER\nEnd\n"
                    "Upgrade Upgrade_TtHealth\n  Type = PLAYER\nEnd\n") +
        unit("TtDozer", "SELECTABLE VEHICLE DOZER",
             "  Behavior = DozerAIUpdate ModuleTag_AI\n    RepairHealthPercentPerSecond = 10%\n"
             "    BoredTime = 600\n    BoredRange = 60\n  End\n  Locomotor = SET_NORMAL TtWheels\n") +
        unit("TtUnit", "SELECTABLE VEHICLE",
             "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL TtWheels\n"
             "  Behavior = MaxHealthUpgrade ModuleTag_Health\n    TriggeredBy = Upgrade_TtHealth\n"
             "    AddMaxHealth = 50\n    ChangeType = ADD_CURRENT_HEALTH_TOO\n  End\n") +
        unit("TtRadar", "STRUCTURE FS_POWER",
             "  EnergyProduction = 10\n  Behavior = RadarUpgrade ModuleTag_Radar\n"
             "    TriggeredBy = Upgrade_TtRadar\n  End\n") +
        unit("TtDrain", "STRUCTURE", "  EnergyProduction = -4\n") +
        unit("TtTech", "STRUCTURE TECH_BUILDING", "") +
        // A faction structure, a structure that is none, and a faction kind that is no structure.
        unit("TtFactory", "STRUCTURE FS_FACTORY", "") + unit("TtHome", "STRUCTURE COMMANDCENTER", "") +
        unit("TtTruck", "VEHICLE FS_FACTORY", ""));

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
    static const char* kProtos[6] = {"teamNeutral", "teamAlpha", "teamBravo", "TtA", "Multi1", "TtB"};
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
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));
    // Alpha owns the radar upgrade and Bravo the health upgrade, from the start.
    ThePlayerList->getNthPlayer(1)->addUpgrade(TheUpgradeCenter->findUpgrade("Upgrade_TtRadar"),
                                               UPGRADE_STATUS_COMPLETE);
    ThePlayerList->getNthPlayer(2)->addUpgrade(TheUpgradeCenter->findUpgrade("Upgrade_TtHealth"),
                                               UPGRADE_STATUS_COMPLETE);

    static AIPlayer* ai[3] = {nullptr, nullptr, nullptr};
    static const char* kNames[8] = {"N0", "N1", "N2", "N3", "N4", "N5", "N6", "N7"};
    static const char* kTemplates[8] = {"TtDozer", "TtUnit",    "TtRadar", "TtDrain",
                                        "TtTech",  "TtFactory", "TtHome",  "TtTruck"};
    static const char* kTeams[6] = {"teamAlpha", "TtA", "Multi1", "TtB", "teamBravo", "Nobody"};
    static const char* kTo[4] = {"Neutral", "Alpha", "Bravo", "Nobody"};

    auto some = [&]() -> int {
        if (g_ids.empty()) return -1;
        const int i = pick(g_ids.size());
        return TheGameLogic->findObjectByID(g_ids[i]) ? i : -1;
    };
    auto at = [&](ObjectID id) -> std::string {
        for (size_t i = 0; i < g_ids.size(); ++i)
            if (g_ids[i] == id) return num(i);
        return "x";
    };

    for (int step = 0; step < 1200; ++step) {
        const uint32_t what = pick(16);
        if (what < 4) {
            if (g_ids.size() >= 60) continue;
            const std::string name = std::string(kNames[pick(8)]) + "_" + num(pick(40));
            const std::string tmpl = kTemplates[pick(8)];
            const std::string team = kTeams[pick(5)];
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
        if (what < 6) {
            const int i = some();
            if (i < 0) continue;
            AIUpdateInterface* ai = TheGameLogic->findObjectByID(g_ids[i])->getAIUpdateInterface();
            if (!ai) continue;
            ai->aiBusy(CMD_FROM_SCRIPT);
            line("busy " + num(i));
            continue;
        }
        if (what < 8) {
            const int i = some(), j = some();
            if (i < 0 || j < 0) continue;
            AIUpdateInterface* ai = TheGameLogic->findObjectByID(g_ids[i])->getAIUpdateInterface();
            if (!ai || !ai->getDozerAIInterface()) continue;
            ai->getDozerAIInterface()->newTask(DOZER_TASK_REPAIR, TheGameLogic->findObjectByID(g_ids[j]));
            line("repair " + num(i) + " " + num(j));
            continue;
        }
        if (what == 8) {
            const int i = some();
            if (i < 0) continue;
            TheGameLogic->findObjectByID(g_ids[i])->setScriptStatus(OBJECT_STATUS_SCRIPT_UNSELLABLE, true);
            line("lock " + num(i));
            continue;
        }
        if (what == 9) {
            const int p = 1 + pick(2), q = 3 - p;
            const int r = pick(3);
            ThePlayerList->getNthPlayer(p)->setPlayerRelationship(ThePlayerList->getNthPlayer(q), static_cast<Relationship>(r));
            line("ally " + num(p) + " " + num(q) + " " + num(r));
            continue;
        }
        if (what == 10) {
            // The player is a skirmish computer player, or stops being one.
            const int p = 1 + pick(2);
            const int on = pick(3) != 0;
            Player* player = ThePlayerList->getNthPlayer(p);
            if (!ai[p]) ai[p] = newInstance(AISkirmishPlayer)(player);
            player->*access_member(TtAiTag()) = on ? ai[p] : nullptr;
            line("ai " + num(p) + " " + num(on));
            continue;
        }
        const std::string team = kTeams[pick(pick(8) == 0 ? 6 : 5)];
        const std::string to = kTo[pick(pick(8) == 0 ? 4 : 3)];
        ScriptAction* a = newInstance(ScriptAction)(ScriptAction::TEAM_TRANSFER_TO_PLAYER);
        a->getParameter(0)->friend_setString(team.c_str());
        a->getParameter(1)->friend_setString(to.c_str());
        TheScriptActions->executeAction(a);
        deleteInstance(a);
        std::string states;
        for (size_t i = 0; i < g_ids.size(); ++i) {
            Object* o = TheGameLogic->findObjectByID(g_ids[i]);
            if (!o) {
                states += " -";
                continue;
            }
            AIUpdateInterface* ai = o->getAIUpdateInterface();
            DozerAIInterface* dozer = ai ? ai->getDozerAIInterface() : nullptr;
            const ObjectID task = dozer ? dozer->getTaskTarget(DOZER_TASK_REPAIR) : INVALID_ID;
            states += " " + num(o->getControllingPlayer()->getPlayerIndex()) + "," +
                      fx(o->getBodyModule()->getHealth()) + "," +
                      num(o->testScriptStatusBit(OBJECT_STATUS_SCRIPT_UNSELLABLE) ? 1 : 0) + "," +
                      (ai ? num(ai->isIdle() ? 1 : 0) : std::string("-")) + "," +
                      (dozer ? (task == INVALID_ID ? std::string("none") : at(task)) : std::string("-"));
        }
        states += " |";
        for (int p = 0; p < 3; ++p) {
            Player* player = ThePlayerList->getNthPlayer(p);
            ScoreKeeper* score = player->getScoreKeeper();
            states += " " + num(player->*access_member(TtRadarTag())) + "," +
                      num(score->*access_member(TtTechTag())) + "," +
                      num(score->*access_member(TtFactionTag())) + "," +
                      num(player->getEnergy()->getProduction()) + "," +
                      num(player->getEnergy()->getConsumption()) + "[";
            for (TeamPrototype* proto : player->*access_member(TtProtoListTag()))
                if (proto->getName() != "TeamA" && proto->getName() != "TeamB")  // the oracle world's own
                    states += std::string(proto->getName().str()) + ",";
            states += "]";
        }
        // What selling did: per object the SOLD and UNSELECTABLE status, the construction
        // percent and the two construction model conditions; then the sell list in order.
        states += " $";
        for (size_t i = 0; i < g_ids.size(); ++i) {
            Object* o = TheGameLogic->findObjectByID(g_ids[i]);
            if (!o) {
                states += " -";
                continue;
            }
            states += " " + num(o->testStatus(OBJECT_STATUS_SOLD) ? 1 : 0) + "," +
                      num(o->testStatus(OBJECT_STATUS_UNSELECTABLE) ? 1 : 0) + "," +
                      fx(o->getConstructionPercent());
        }
        states += " $";
        for (ObjectSellInfo* info : TheBuildAssistant->*access_member(TtSellListTag()))
            states += " " + at(info->m_id) + ":" + num(info->m_sellFrame);
        line("give " + team + " " + to + " =" + states);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
