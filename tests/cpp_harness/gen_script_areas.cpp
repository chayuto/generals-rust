// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the trigger area conditions (PKT-432): the unmodified
// reference moves objects through polygon triggers and evaluates the
// conditions with ScriptConditions.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_areas.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_AREAS.json
//
// One vector per line:
//   area <name> <x y>...            a polygon trigger
//   scene <n>                       n objects follow, each `obj ...`
//   obj <team 0..2> <template>
//   cond <type> <parameters>...
//   move <obj> <x bits> <y bits> | dead <obj> | unmanned <obj> | changed
//   eval <frame> <one 0/1 per condition>
//
// Not covered: units with an AI (their locomotor surfaces), the skirmish
// perimeter names. Special power readiness and tech buildings are
// `gen_script_power_tech.cpp`.

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/Object.h"
#include "GameLogic/PolygonTrigger.h"
#include "GameLogic/ScriptConditions.h"
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"

#include <cstdio>
#include <cstring>
#include <sstream>
#include <string>
#include <vector>

using oracle_wp51::World;

struct SaPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<SaPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(SaPlayerNameTag);

static uint32_t g_state = 0x5eedu;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static uint32_t bits(Real r) {
    uint32_t u;
    std::memcpy(&u, &r, 4);
    return u;
}

static const char* kPlayers[3] = {"Neutral", "Alpha", "Bravo"};
static const char* kTeams[3] = {"TeamN", "TeamA", "TeamB"};
static const char* kTemplates[4] = {"SaUnit", "SaCar", "SaRock", "SaBox"};
static const char* kAreas[3] = {"Square", "Overlap", "Slant"};
static const Int kPoints[3][8] = {
    {100, 100, 200, 100, 200, 200, 100, 200},
    {150, 150, 260, 150, 260, 260, 150, 260},
    {60, 220, 140, 90, 230, 130, 120, 270},
};

static Condition* make(Condition::ConditionType type, const std::vector<std::string>& s,
                       const std::vector<int>& n, std::ostringstream& out) {
    Condition* c = newInstance(Condition)(type);
    out << "cond " << int(type);
    // Strings fill the string parameters in order, numbers the others.
    size_t si = 0, ni = 0;
    for (int i = 0; i < c->getNumParameters(); ++i) {
        Parameter* p = c->getParameter(i);
        const Parameter::ParameterType t = p->getParameterType();
        if (t == Parameter::COMPARISON || t == Parameter::INT || t == Parameter::KIND_OF_PARAM ||
            t == Parameter::SURFACES_ALLOWED) {
            p->friend_setInt(n.at(ni));
            out << " i" << n.at(ni++);
        } else {
            p->friend_setString(s.at(si).c_str());
            out << " s" << s.at(si++);
        }
    }
    out << '\n';
    return c;
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    TheTerrainLogic = new oracle_wp51::OracleTerrainLogic;
    w.load_ini(
        "Object SaUnit\n  KindOf = INFANTRY SELECTABLE\n  BuildCost = 200\n  Body = ActiveBody B\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\nEnd\n"
        "Object SaCar\n  KindOf = VEHICLE SELECTABLE\n  BuildCost = 700\n  Body = ActiveBody B\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\nEnd\n"
        "Object SaRock\n  KindOf = INERT\n  BuildCost = 5\nEnd\n"
        "Object SaBox\n  KindOf = CRATE\n  BuildCost = 9\n  Body = ActiveBody B\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\nEnd\n");

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"vectors\":[\n");
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };

    for (int a = 0; a < 3; ++a) {
        PolygonTrigger* t = newInstance(PolygonTrigger)(4);
        std::ostringstream o;
        o << "area " << kAreas[a];
        for (int k = 0; k < 4; ++k) {
            ICoord3D p = {kPoints[a][2 * k], kPoints[a][2 * k + 1], 0};
            t->addPoint(p);
            o << ' ' << p.x << ' ' << p.y;
        }
        t->setTriggerName(kAreas[a]);
        PolygonTrigger::addPolygonTrigger(t);
        line(o.str());
    }

    TheCampaignManager = new CampaignManager;
    TheScriptConditions = new ScriptConditions;

    // The world fills three players but counts two.
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    for (int i = 0; i < 3; ++i) {
        Player* p = ThePlayerList->getNthPlayer(i);
        p->*access_member(SaPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    }
    Team* teams[3];
    for (int i = 0; i < 3; ++i) {
        Dict d;
        TheTeamFactory->initTeam(kTeams[i], AsciiString::TheEmptyString, TRUE, &d);
        teams[i] = TheTeamFactory->findTeam(kTeams[i]);
        if (!teams[i]) teams[i] = TheTeamFactory->createTeam(kTeams[i]);
        teams[i]->setControllingPlayer(ThePlayerList->getNthPlayer(i));
        teams[i]->setActive();
    }

    UnsignedInt frame = 1;
    for (int scene = 0; scene < 30; ++scene) {
        // Fresh objects; the old ones leave their teams.
        static std::vector<Object*> objects;
        for (Object* o : objects) {
            o->setTeam(nullptr);
        }
        objects.clear();
        TheScriptEngine->reset();
        const int count = 2 + pick(5);
        line("scene " + std::to_string(count));
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        for (int i = 0; i < count; ++i) {
            const int team = pick(8) == 0 ? 0 : 1 + int(pick(2));
            const int tmpl = pick(10) < 6 ? int(pick(2)) : int(pick(4));
            Object* obj = w.spawn_object(kTemplates[tmpl], teams[team]);
            if (!obj) return 3;
            objects.push_back(obj);
            line("obj " + std::to_string(team) + " " + kTemplates[tmpl]);
        }
        objects[0]->setName("U1");
        TheScriptEngine->addObjectToCache(objects[0]);

        std::vector<Condition*> conds;
        auto add = [&](Condition::ConditionType t, const std::vector<std::string>& s,
                       const std::vector<int>& n) {
            std::ostringstream o;
            conds.push_back(make(t, s, n, o));
            std::string text = o.str();
            text.pop_back();
            line(text);
        };
        for (int k = 0; k < 6; ++k) {
            const std::string team = kTeams[1 + pick(2)];
            const std::string area = pick(12) == 0 ? "Nowhere" : kAreas[pick(3)];
            const int surfaces = pick(6) == 0 ? 2 : (pick(2) ? 1 : 3);
            const std::vector<std::string> ts = {team, area};
            add(Condition::TEAM_INSIDE_AREA_PARTIALLY, ts, {surfaces});
            add(Condition::TEAM_INSIDE_AREA_ENTIRELY, ts, {surfaces});
            add(Condition::TEAM_OUTSIDE_AREA_ENTIRELY, ts, {surfaces});
            add(Condition::TEAM_ENTERED_AREA_ENTIRELY, ts, {surfaces});
            add(Condition::TEAM_ENTERED_AREA_PARTIALLY, ts, {surfaces});
            add(Condition::TEAM_EXITED_AREA_ENTIRELY, ts, {surfaces});
            add(Condition::TEAM_EXITED_AREA_PARTIALLY, ts, {surfaces});
            const std::string player = kPlayers[1 + pick(2)];
            const std::string type = kTemplates[pick(4)];
            add(Condition::PLAYER_HAS_COMPARISON_UNIT_TYPE_IN_TRIGGER_AREA, {player, type, area},
                {int(pick(6)), int(pick(3))});
            add(Condition::PLAYER_HAS_COMPARISON_UNIT_KIND_IN_TRIGGER_AREA, {player, area},
                {int(pick(6)), int(pick(3)),
                 pick(2) ? int(KINDOF_INFANTRY) : int(KINDOF_VEHICLE)});
            add(Condition::SKIRMISH_VALUE_IN_AREA, {player, area},
                {int(pick(6)), int(pick(4)) * 450});
            add(Condition::SKIRMISH_PLAYER_HAS_UNITS_IN_AREA, {player, area}, {});
            add(Condition::SKIRMISH_PLAYER_IS_OUTSIDE_AREA, {player, area}, {});
            add(Condition::NAMED_INSIDE_AREA, {"U1", area}, {});
            add(Condition::NAMED_OUTSIDE_AREA, {"U1", area}, {});
            add(Condition::NAMED_ENTERED_AREA, {"U1", area}, {});
            add(Condition::NAMED_EXITED_AREA, {"U1", area}, {});
        }
        add(Condition::SKIRMISH_UNOWNED_FACTION_UNIT_EXISTS, {"Alpha"}, {int(pick(6)), int(pick(2))});

        const int steps = 20 + pick(20);
        for (int step = 0; step < steps; ++step) {
            TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
            if (step == 0 || pick(6) == 0) {
                TheScriptEngine->notifyOfObjectCreationOrDestruction();
                line("changed");
            }
            std::string answers;
            for (Condition* c : conds) answers += TheScriptConditions->evaluateCondition(c) ? '1' : '0';
            line("eval " + std::to_string(frame) + " " + answers);
            for (int i = 0; i < 3; ++i) teams[i]->updateState();
            const int moves = pick(4);
            for (int m = 0; m < moves; ++m) {
                const int i = pick(count);
                const int op = pick(30);
                if (op == 0) {
                    objects[i]->setEffectivelyDead(TRUE);
                    line("dead " + std::to_string(i));
                } else if (op == 1) {
                    objects[i]->setDisabled(DISABLED_UNMANNED);
                    line("unmanned " + std::to_string(i));
                } else {
                    // Half units, so that positions often truncate alike.
                    Coord3D to = {Real(40 + pick(260)) + 0.5f * pick(2), Real(60 + pick(230)), 0.0f};
                    objects[i]->setPosition(&to);
                    line("move " + std::to_string(i) + " " + std::to_string(bits(to.x)) + " " +
                         std::to_string(bits(to.y)));
                }
            }
            // The next logic frame, sometimes two on.
            frame += pick(5) == 0 ? 2 : 1;
        }
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
