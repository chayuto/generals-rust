// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the script conditions "special power ready" and "tech
// building within distance" (PKT-432): the unmodified reference evaluates them
// with ScriptConditions over real objects, special power modules and the
// partition.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_power_tech.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_POWER_TECH.json
//
// One vector per line:
//   area <name> <x y>...            a polygon trigger
//   scene <n> <frame> <ally>        n objects follow; ally: Alpha and Bravo are allies
//   obj <team 0..2> <template> <x bits> <y bits> <built 0/1>
//   power <player 1..2> <name>      a SKIRMISH_SPECIAL_POWER_READY condition
//   tech <player> <distance bits> <area>
//   frame <f> | disable <obj> | enable <obj> | built <obj> <0/1>
//   pause <obj> <0/1> | ready <obj> <frame> | shared <player> <frame>
//   science <player> | move <obj> <x bits> <y bits>
//   eval <0/1 per power> <the power parameters' numbers>... t <0/1 per tech>

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/Science.h"
#include "Common/SpecialPower.h"
#include "Common/Team.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/Module/SpecialPowerModule.h"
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

struct PtPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<PtPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(PtPlayerNameTag);

static uint32_t g_state = 0x1234abcdu;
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
static const char* kTemplates[7] = {"PtOwn", "PtShared", "PtScience", "PtPaused",
                                    "PtTech", "PtPlain", "PtBoth"};
static const char* kPowers[4] = {"PtPowerOwn", "PtPowerShared", "PtPowerScience", "PtPowerNone"};
static const char* kAreas[2] = {"Square", "Slant"};
static const Int kPoints[2][8] = {
    {300, 300, 400, 300, 400, 400, 300, 400},
    {600, 620, 700, 520, 790, 530, 680, 670},
};

#define PT_BODY "  Body = ActiveBody B\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n"
#define PT_GEOM "  Geometry = CYLINDER\n  GeometryMajorRadius = 15.0\n  GeometryHeight = 10.0\n"
#define PT_POWER(tag, name) \
    "  Behavior = SpecialAbility " tag "\n    SpecialPowerTemplate = " name "\n  End\n"

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    TheTerrainLogic = new oracle_wp51::OracleTerrainLogic;
    w.load_ini(
        "Science SCIENCE_PtScience\n  SciencePurchasePointCost = 1\n  IsGrantable = Yes\nEnd\n"
        "SpecialPower PtPowerOwn\n  Enum = SPECIAL_CASH_HACK\n  ReloadTime = 900\nEnd\n"
        "SpecialPower PtPowerShared\n  Enum = SPECIAL_SPY_SATELLITE\n  ReloadTime = 1200\n"
        "  SharedSyncedTimer = Yes\nEnd\n"
        "SpecialPower PtPowerScience\n  Enum = SPECIAL_DAISY_CUTTER\n  ReloadTime = 300\n"
        "  RequiredScience = SCIENCE_PtScience\nEnd\n"
        "Object PtOwn\n  KindOf = STRUCTURE\n" PT_BODY PT_GEOM PT_POWER("M", "PtPowerOwn") "End\n"
        "Object PtShared\n  KindOf = STRUCTURE\n" PT_BODY PT_GEOM PT_POWER("M", "PtPowerShared") "End\n"
        "Object PtScience\n  KindOf = STRUCTURE\n" PT_BODY PT_GEOM PT_POWER("M", "PtPowerScience") "End\n"
        "Object PtPaused\n  KindOf = STRUCTURE\n" PT_BODY PT_GEOM
        "  Behavior = SpecialAbility M\n    SpecialPowerTemplate = PtPowerOwn\n    StartsPaused = Yes\n  End\nEnd\n"
        "Object PtTech\n  KindOf = STRUCTURE TECH_BUILDING\n" PT_BODY PT_GEOM "End\n"
        "Object PtPlain\n  KindOf = STRUCTURE\n" PT_BODY PT_GEOM "End\n"
        "Object PtBoth\n  KindOf = STRUCTURE\n" PT_BODY PT_GEOM
        PT_POWER("M1", "PtPowerShared") PT_POWER("M2", "PtPowerOwn") "End\n");

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"vectors\":[\n");
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };

    for (int a = 0; a < 2; ++a) {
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

    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    Player* players[3];
    for (int i = 0; i < 3; ++i) {
        players[i] = ThePlayerList->getNthPlayer(i);
        players[i]->*access_member(PtPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    }
    Team* teams[3];
    for (int i = 0; i < 3; ++i) {
        Dict d;
        TheTeamFactory->initTeam(kTeams[i], AsciiString::TheEmptyString, TRUE, &d);
        teams[i] = TheTeamFactory->findTeam(kTeams[i]);
        if (!teams[i]) teams[i] = TheTeamFactory->createTeam(kTeams[i]);
        teams[i]->setControllingPlayer(players[i]);
        teams[i]->setActive();
    }
    const ScienceType science = TheScienceStore->getScienceFromInternalName("SCIENCE_PtScience");
    if (science == SCIENCE_INVALID) return 4;

    // The shroud draws for the local player, and there is no display.
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));

    static std::vector<Object*> objects;
    UnsignedInt frame = 1;
    for (int scene = 0; scene < 120; ++scene) {
        for (Object* o : objects) TheGameLogic->destroyObject(o);
        objects.clear();
        TheGameLogic->processDestroyList();
        TheScriptEngine->reset();
        frame += 1 + pick(2000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;

        // The players forget their sciences and shared timers.
        for (int p = 0; p < 3; ++p) {
            players[p]->resetSciences();
            for (int k = 0; k < 3; ++k)
                players[p]->expressSpecialPowerReadyFrame(
                    TheSpecialPowerStore->findSpecialPowerTemplate(kPowers[k]), frame);
        }
        const bool allies = pick(4) == 0;
        players[1]->setPlayerRelationship(players[2], allies ? ALLIES : ENEMIES);
        players[2]->setPlayerRelationship(players[1], allies ? ALLIES : ENEMIES);

        const int count = 2 + pick(5);
        line("scene " + std::to_string(count) + " " + std::to_string(frame) + " " +
             std::to_string(int(allies)));
        const int area_of_scene = pick(2);
        for (int i = 0; i < count; ++i) {
            const int team = int(pick(3));
            const int tmpl = pick(3) == 0 ? 4 : int(pick(7));
            const bool built = pick(6) != 0;
            // Around the area, now and then beyond the map.
            Coord3D at = {Real(kPoints[area_of_scene][0]) + Real(pick(360)) - 130.0f,
                          Real(kPoints[area_of_scene][1]) + Real(pick(360)) - 130.0f, 0.0f};
            if (pick(10) == 0) at.x = 1000.0f + Real(pick(60));
            const ThingTemplate* tt = TheThingFactory->findTemplate(kTemplates[tmpl]);
            Object* obj = TheThingFactory->newObject(
                tt, teams[team],
                built ? OBJECT_STATUS_MASK_NONE
                      : MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNDER_CONSTRUCTION));
            if (!obj) return 3;
            obj->setPosition(&at);
            objects.push_back(obj);
            line("obj " + std::to_string(team) + " " + kTemplates[tmpl] + " " +
                 std::to_string(bits(at.x)) + " " + std::to_string(bits(at.y)) + " " +
                 std::to_string(int(built)));
        }

        std::vector<Condition*> powers, techs;
        const int npowers = 6;
        for (int k = 0; k < npowers; ++k) {
            const int p = 1 + k % 2;
            const int power = k < 4 ? k / 2 : (k == 4 ? 2 : int(pick(4)));
            Condition* c = newInstance(Condition)(Condition::SKIRMISH_SPECIAL_POWER_READY);
            c->getParameter(0)->friend_setString(kPlayers[p]);
            c->getParameter(1)->friend_setString(kPowers[power]);
            powers.push_back(c);
            line("power " + std::to_string(p) + " " + kPowers[power]);
        }
        for (int k = 0; k < 24; ++k) {
            const int p = 1 + int(pick(2));
            const int area = pick(8) == 0 ? 1 - area_of_scene : area_of_scene;
            const std::string name = pick(20) == 0 ? "Nowhere" : kAreas[area];
            const Real distance = Real(pick(700)) * 0.25f - (pick(4) == 0 ? 40.0f : 0.0f);
            Condition* c =
                newInstance(Condition)(Condition::SKIRMISH_TECH_BUILDING_WITHIN_DISTANCE);
            c->getParameter(0)->friend_setString(kPlayers[p]);
            c->getParameter(1)->friend_setReal(distance);
            c->getParameter(2)->friend_setString(name.c_str());
            techs.push_back(c);
            line("tech " + std::to_string(p) + " " + std::to_string(bits(distance)) + " " + name);
        }

        const int steps = 20 + pick(30);
        for (int step = 0; step < steps; ++step) {
            ThePartitionManager->update();
            std::string answers;
            for (Condition* c : powers)
                answers += TheScriptConditions->evaluateCondition(c) ? '1' : '0';
            for (Condition* c : powers)
                answers += " " + std::to_string(c->getParameter(1)->getInt());
            // Only a few at a time, so that later ones see the objects moved.
            std::string tech = " t ";
            const int upto = std::min<int>(int(techs.size()), 2 + step);
            for (int k = 0; k < upto; ++k)
                tech += TheScriptConditions->evaluateCondition(techs[k]) ? '1' : '0';
            line("eval " + answers + tech);

            const int ops = 1 + pick(3);
            for (int m = 0; m < ops; ++m) {
                const int i = pick(count);
                SpecialPowerModuleInterface* mod = nullptr;
                for (BehaviorModule** b = objects[i]->getBehaviorModules(); *b; ++b) {
                    mod = (*b)->getSpecialPower();
                    if (mod) break;
                }
                const int op = pick(10);
                if (op == 0) {
                    objects[i]->setDisabled(DISABLED_EMP);
                    line("disable " + std::to_string(i));
                } else if (op == 1) {
                    objects[i]->clearDisabled(DISABLED_EMP);
                    line("enable " + std::to_string(i));
                } else if (op == 2) {
                    const bool built = pick(2) == 0;
                    if (built)
                        objects[i]->clearStatus(
                            MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNDER_CONSTRUCTION));
                    else
                        objects[i]->setStatus(
                            MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNDER_CONSTRUCTION));
                    line("built " + std::to_string(i) + " " + std::to_string(int(built)));
                } else if (op == 3 && mod) {
                    const bool on = pick(2) == 0;
                    mod->pauseCountdown(on);
                    line("pause " + std::to_string(i) + " " + std::to_string(int(on)));
                } else if (op == 4 && mod) {
                    const UnsignedInt at = frame + pick(300) - std::min<UnsignedInt>(frame, 100);
                    mod->setReadyFrame(at);
                    line("ready " + std::to_string(i) + " " + std::to_string(at));
                } else if (op == 5) {
                    const int p = 1 + int(pick(2));
                    const UnsignedInt at = frame + pick(300) - std::min<UnsignedInt>(frame, 100);
                    players[p]->expressSpecialPowerReadyFrame(
                        TheSpecialPowerStore->findSpecialPowerTemplate("PtPowerShared"), at);
                    line("shared " + std::to_string(p) + " " + std::to_string(at));
                } else if (op == 6 && pick(3) == 0) {
                    const int p = 1 + int(pick(2));
                    players[p]->grantScience(science);
                    line("science " + std::to_string(p));
                } else if (op == 7) {
                    Coord3D to = {Real(kPoints[area_of_scene][0]) + Real(pick(300)) - 100.0f,
                                  Real(kPoints[area_of_scene][1]) + Real(pick(300)) - 100.0f, 0.0f};
                    objects[i]->setPosition(&to);
                    line("move " + std::to_string(i) + " " + std::to_string(bits(to.x)) + " " +
                         std::to_string(bits(to.y)));
                } else {
                    frame += 1 + pick(200);
                    TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
                    line("frame " + std::to_string(frame));
                }
            }
        }
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
