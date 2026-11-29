// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the movement, guard (tunnel network included), stop, hunt, attack-area, load
// transports, team command button and move-towards-nearest script actions (PKT-431): the unmodified reference ScriptActions::executeAction over
// real objects with real AI modules, teams, waypoints and polygon triggers.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_orders.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_ORDERS.json
//
// `aiDoCommand` is replaced (in each unit's vtable) by a recorder. The
// pathfinder calls of the groups get fixed answers: destinations unchanged,
// lines passable, no ground path.
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder30chooseBestLocomotorForPositionE17PathfindLayerEnumP12LocomotorSetPK7Coord3D
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder10removeGoalEP6Object
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder10updateGoalEP6ObjectPK7Coord3D17PathfindLayerEnum
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder9updatePosEP6ObjectPK7Coord3D
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder17adjustDestinationEP6ObjectRK12LocomotorSetP7Coord3DPKS5_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder14isLinePassableEPK6Objecti17PathfindLayerEnumRK7Coord3DS6_bb
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder14findGroundPathEPK7Coord3DS2_ib
//
// One vector per line:
//   area <name> <x y>x4                 a polygon trigger
//   way <id> <name> <x> <y> <label>     a waypoint (label "-" for none)
//   scene <n>                           n objects follow
//   obj <team> <template> <x> <y> <name or ->
//   wander <obj> | queue <obj> <n> | move <obj> <x> <y>
//   act <type> <string> <string> <int> = <commands> / <group.set.queue per obj>
//   disable <obj>                        disabled as hacked
//   probe <next group id>
// Coordinates are float bits in hex; objects are named by scene index; group
// ids count from the scene's start.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/AI.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/AIPathfind.h"
#include "GameLogic/Module/OpenContain.h"
#include "GameLogic/LocomotorSet.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PolygonTrigger.h"
#include "GameLogic/ScriptActions.h"
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"

#include <cstdio>
#include <cstring>
#include <sstream>
#include <string>
#include <vector>

using oracle_wp51::World;

struct SoPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<SoPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(SoPlayerNameTag);
struct SoLocoVectorTag { using type = std::vector<Locomotor*> LocomotorSet::*; };
template struct MemberAccess<SoLocoVectorTag, &LocomotorSet::m_locomotors>;
SoLocoVectorTag::type access_member(SoLocoVectorTag);
struct SoSetTag { using type = LocomotorSetType AIUpdateInterface::*; };
template struct MemberAccess<SoSetTag, &AIUpdateInterface::m_curLocomotorSet>;
SoSetTag::type access_member(SoSetTag);
struct SoQueueTag { using type = Int AIUpdateInterface::*; };
template struct MemberAccess<SoQueueTag, &AIUpdateInterface::m_waypointCount>;
SoQueueTag::type access_member(SoQueueTag);
struct SoEnteredTag { using type = PlayerMaskType OpenContain::*; };
template struct MemberAccess<SoEnteredTag, &OpenContain::m_playerEnteredMask>;
SoEnteredTag::type access_member(SoEnteredTag);
struct SoStartTag { using type = Int Player::*; };
template struct MemberAccess<SoStartTag, &Player::m_mpStartIndex>;
SoStartTag::type access_member(SoStartTag);
struct SoTypeTag { using type = PlayerType Player::*; };
template struct MemberAccess<SoTypeTag, &Player::m_playerType>;
SoTypeTag::type access_member(SoTypeTag);
struct SoCurrentTag { using type = Player* ScriptEngine::*; };
template struct MemberAccess<SoCurrentTag, &ScriptEngine::m_currentPlayer>;
SoCurrentTag::type access_member(SoCurrentTag);

static uint32_t g_state = 0x51a7c0deu;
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
static std::string c3(const Coord3D& c) { return fx(c.x) + "," + fx(c.y) + "," + fx(c.z); }
static std::string num(long long v) { return std::to_string(v); }

static std::vector<Object*> g_objects;
static std::string g_tape;
static bool g_recording = false;

static std::string who(const Object* o) {
    if (!o) return "-";
    for (size_t i = 0; i < g_objects.size(); ++i)
        if (g_objects[i] == o) return num(i);
    return "?";
}

Locomotor* Pathfinder::chooseBestLocomotorForPosition(PathfindLayerEnum, LocomotorSet* set, const Coord3D*) {
    std::vector<Locomotor*>& all = set->*access_member(SoLocoVectorTag());
    return all.empty() ? nullptr : all[0];
}
void Pathfinder::removeGoal(Object*) {}
void Pathfinder::updateGoal(Object*, const Coord3D*, PathfindLayerEnum) {}
void Pathfinder::updatePos(Object*, const Coord3D*) {}
Bool Pathfinder::adjustDestination(Object*, const LocomotorSet&, Coord3D*, const Coord3D*) { return TRUE; }
Bool Pathfinder::isLinePassable(const Object*, LocomotorSurfaceTypeMask, PathfindLayerEnum, const Coord3D&,
                                const Coord3D&, Bool, Bool) {
    return TRUE;
}
Path* Pathfinder::findGroundPath(const Coord3D*, const Coord3D*, Int, Bool) { return nullptr; }

static std::string command_name(AICommandType cmd) {
    switch (cmd) {
        case AICMD_MOVE_TO_POSITION: return "move";
        case AICMD_MOVE_TO_OBJECT: return "moveobj";
        case AICMD_TIGHTEN_TO_POSITION: return "tighten";
        case AICMD_IDLE: return "idle";
        case AICMD_FOLLOW_PATH: return "path";
        case AICMD_FOLLOW_WAYPOINT_PATH: return "way";
        case AICMD_FOLLOW_WAYPOINT_PATH_AS_TEAM: return "wayteam";
        case AICMD_FOLLOW_WAYPOINT_PATH_EXACT: return "wayexact";
        case AICMD_FOLLOW_WAYPOINT_PATH_AS_TEAM_EXACT: return "wayteamexact";
        case AICMD_GUARD_POSITION: return "guardpos";
        case AICMD_GUARD_OBJECT: return "guardobj";
        case AICMD_GUARD_AREA: return "guardarea";
        case AICMD_GUARD_TUNNEL_NETWORK: return "guardtunnel";
        case AICMD_HUNT: return "hunt";
        case AICMD_ATTACK_AREA: return "attackarea";
        case AICMD_ENTER: return "enter";
        case AICMD_HACK_INTERNET: return "hack";
        case AICMD_ATTACK_POSITION: return "attackpos";
        case AICMD_EXIT: return "exit";
        case AICMD_EVACUATE: return "evacuate";
        case AICMD_MOVE_TO_POSITION_AND_EVACUATE: return "moveevacuate";
        default: return "?" + num(static_cast<int>(cmd));
    }
}

struct ObjectAccess : public AIUpdateInterface { Object* owner() { return getObject(); } };
struct AttitudeAccess : public AIUpdateInterface { using AIUpdateInterface::getAttitude; };

static void record_command(AICommandInterface* iface, const AICommandParms* p) {
    if (!g_recording) return;
    AIUpdateInterface* self = static_cast<AIUpdateInterface*>(iface);
    std::string e = who(static_cast<ObjectAccess*>(self)->owner()) + "," + command_name(p->m_cmd) + "," +
                    num(static_cast<int>(p->m_cmdSource)) + "," + c3(p->m_pos) + "," + who(p->m_obj) + "," +
                    num(p->m_intValue) + "," + num(static_cast<long long>(p->m_coords.size()));
    if (p->m_waypoint) e += ",w" + num(p->m_waypoint->getID()) + ":" + p->m_waypoint->getName().str();
    if (p->m_polygon) {
        Coord3D c;
        p->m_polygon->getCenterPoint(&c);
        e += ",a" + std::string(p->m_polygon->getTriggerName().str()) + ":" + c3(c);
    }
    if (!g_tape.empty()) g_tape += ";";
    g_tape += e;
}

static void** g_original_table = nullptr;

// The real `aiBusy`, past the recorder, so that a unit stops being idle.
static void make_busy(AIUpdateInterface* ai) {
    AICommandInterface* iface = ai;
    void*** slot = reinterpret_cast<void***>(iface);
    void** hooked = *slot;
    *slot = g_original_table;
    ai->aiBusy(CMD_FROM_SCRIPT);
    *slot = hooked;
}

static void hook_orders(AIUpdateInterface* ai) {
    static void* table[3];
    AICommandInterface* iface = ai;
    void*** slot = reinterpret_cast<void***>(iface);
    void** original = *slot;
    if (original == table + 2) return;
    g_original_table = original;
    table[0] = original[-2];
    table[1] = original[-1];
    table[2] = reinterpret_cast<void*>(&record_command);
    *slot = table + 2;
}

class OrderTerrain : public oracle_wp51::OracleTerrainLogic {
public:
    void addPoint(int id, const char* name, float x, float y, const char* label) {
        Coord3D loc = {x, y, 0.0f};
        Waypoint* way = newInstance(Waypoint)(static_cast<WaypointID>(id), name, &loc, label, "", "", false);
        way->setNext(m_waypointListHead);
        m_waypointListHead = way;
    }
};

static std::string locomotor(const char* name, const char* surfaces, const char* appearance, int speed) {
    std::ostringstream s;
    s << "Locomotor " << name << "\n  Surfaces = " << surfaces << "\n  Appearance = " << appearance
      << "\n  Speed = " << speed << "\n  SpeedDamaged = " << speed / 2 << "\n  TurnRate = 180\n  Acceleration = 60\n"
      << "  Braking = 60\n  MinTurnSpeed = 0\nEnd\n";
    return s.str();
}

static std::string object_ini(const char* name, const char* kind_of, int radius, const char* loco, bool has_ai,
                              bool holds = false) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = " << radius << "\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
    if (has_ai) s << "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n";
    if (holds) s << "  Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 5\n  End\n";
    if (loco) s << "  Locomotor = SET_NORMAL " << loco << "\n  Locomotor = SET_WANDER SoSlow\n";
    s << "End\n";
    return s.str();
}

// Riders of one to three slots, and carriers of four and six.
static std::string load_ini_text() {
    std::ostringstream s;
    for (int n = 1; n <= 3; ++n)
        s << "Object SoRider" << n << "\n  KindOf = SELECTABLE INFANTRY\n  TransportSlotCount = " << n << "\n"
          << "  Geometry = CYLINDER\n  GeometryMajorRadius = 5\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
          << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n"
          << "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n"
          << "  Locomotor = SET_NORMAL SoFoot\n  Locomotor = SET_WANDER SoSlow\nEnd\n";
    for (int n = 4; n <= 6; n += 2)
        s << "Object SoCarrier" << n << "\n  KindOf = SELECTABLE VEHICLE TRANSPORT\n"
          << "  Geometry = CYLINDER\n  GeometryMajorRadius = 12\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
          << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n"
          << "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n"
          << "  Behavior = TransportContain ModuleTag_Contain\n    Slots = " << n << "\n  End\n"
          << "  Locomotor = SET_NORMAL SoWheel\n  Locomotor = SET_WANDER SoSlow\nEnd\n";
    return s.str();
}

static const char* kButtons[6] = {"SoStop", "SoHack", "SoFire", "SoFireThrice", "SoFireAt", "SoGuard"};

static std::string button_ini_text() {
    return "CommandButton SoStop\n  Command = STOP\nEnd\n"
           "CommandButton SoHack\n  Command = HACK_INTERNET\nEnd\n"
           "CommandButton SoFire\n  Command = FIRE_WEAPON\n  WeaponSlot = PRIMARY\nEnd\n"
           "CommandButton SoFireThrice\n  Command = FIRE_WEAPON\n  WeaponSlot = SECONDARY\n  MaxShotsToFire = 3\nEnd\n"
           "CommandButton SoFireAt\n  Command = FIRE_WEAPON\n  Options = NEED_TARGET_POS\n  WeaponSlot = PRIMARY\nEnd\n"
           "CommandButton SoGuard\n  Command = GUARD\nEnd\n";
}

static const char* kTemplates[7] = {"SoInf", "SoVeh", "SoTank", "SoAir", "SoFixed", "SoHouse", "SoRock"};

static std::string escaped(const std::string& s) {
    std::string out;
    for (char c : s) {
        if (c == '\n') out += "\\n";
        else out += c;
    }
    return out;
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    OrderTerrain* terrain = new OrderTerrain;
    TheTerrainLogic = terrain;
    const std::string locomotors = locomotor("SoFoot", "GROUND", "TWO_LEGS", 30) +
                                   locomotor("SoSlow", "GROUND", "TWO_LEGS", 12) +
                                   locomotor("SoWheel", "GROUND", "FOUR_WHEELS", 90) +
                                   locomotor("SoTreads", "GROUND CLIFF", "TREADS", 60) +
                                   locomotor("SoHover", "AIR", "HOVER", 120);
    const std::string objects = object_ini("SoInf", "SELECTABLE INFANTRY", 5, "SoFoot", true) +
                                object_ini("SoVeh", "SELECTABLE VEHICLE", 12, "SoWheel", true) +
                                object_ini("SoTank", "SELECTABLE VEHICLE", 18, "SoTreads", true) +
                                object_ini("SoAir", "SELECTABLE VEHICLE AIRCRAFT", 11, "SoHover", true) +
                                object_ini("SoFixed", "SELECTABLE STRUCTURE IMMOBILE", 20, "SoFoot", true) +
                                object_ini("SoHouse", "SELECTABLE STRUCTURE IMMOBILE", 30, nullptr, false, true) +
                                object_ini("SoRock", "SHRUBBERY", 3, nullptr, false);
    w.load_ini(locomotors);
    w.load_ini(objects);
    const std::string loading = load_ini_text();
    w.load_ini(loading);
    const std::string buttons = button_ini_text();
    w.mem_ini.parse_blocks(buttons, INI_LOAD_OVERWRITE, [](INI* in, const char* tok) {
        if (std::strcmp(tok, "CommandButton") == 0) INI::parseCommandButtonDefinition(in);
    });

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"locomotors\":\"%s\",\n\"objects\":\"%s\",\n\"vectors\":[\n",
                 escaped(locomotors).c_str(), escaped(objects + loading + buttons).c_str());
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };

    static const char* kAreas[2] = {"Square", "Slant"};
    static const Int kPoints[2][8] = {
        {300, 300, 400, 300, 400, 400, 300, 400},
        {600, 620, 700, 520, 790, 530, 681, 673},
    };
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
    static const char* kLabels[4] = {"Ring", "Line", "ring", "-"};
    for (int i = 1; i <= 12; ++i) {
        const std::string name = "WP" + num(i);
        const float x = static_cast<float>(pick(900)) + static_cast<float>(pick(8)) * 0.125f;
        const float y = static_cast<float>(pick(900));
        const char* label = kLabels[i % 4];
        terrain->addPoint(i, name.c_str(), x, y, std::strcmp(label, "-") ? label : "");
        line("way " + num(i) + " " + name + " " + fx(x) + " " + fx(y) + " " + label);
    }

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;

    static const char* kPlayers[3] = {"Neutral", "Alpha", "Bravo"};
    static const char* kTeams[4] = {"TeamN", "TeamA", "TeamB", "TeamE"};
    static const int kOwner[4] = {0, 1, 2, 1};
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(SoPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    // Alpha is a person: only a computer player's units can be put to sleep.
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_HUMAN, FALSE);
    Team* teams[4];
    for (int i = 0; i < 4; ++i) {
        Dict d;
        TheTeamFactory->initTeam(kTeams[i], AsciiString::TheEmptyString, TRUE, &d);
        teams[i] = TheTeamFactory->findTeam(kTeams[i]);
        if (!teams[i]) teams[i] = TheTeamFactory->createTeam(kTeams[i]);
        teams[i]->setControllingPlayer(ThePlayerList->getNthPlayer(kOwner[i]));
        teams[i]->setActive();
    }
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));

    static const int kActions[24] = {
        ScriptAction::NAMED_ENTER_NAMED,    ScriptAction::TEAM_ENTER_NAMED,
        ScriptAction::NAMED_EXIT_ALL,       ScriptAction::TEAM_EXIT_ALL,
        ScriptAction::TEAM_GARRISON_SPECIFIC_BUILDING,
        ScriptAction::TEAM_EXIT_ALL_BUILDINGS,
        ScriptAction::NAMED_SET_ATTITUDE,   ScriptAction::TEAM_SET_ATTITUDE,
        ScriptAction::MOVE_TEAM_TO,         ScriptAction::MOVE_NAMED_UNIT_TO,
        ScriptAction::TEAM_FOLLOW_WAYPOINTS, ScriptAction::TEAM_FOLLOW_WAYPOINTS_EXACT,
        ScriptAction::NAMED_FOLLOW_WAYPOINTS, ScriptAction::NAMED_FOLLOW_WAYPOINTS_EXACT,
        ScriptAction::NAMED_GUARD,          ScriptAction::TEAM_GUARD,
        ScriptAction::TEAM_GUARD_POSITION,  ScriptAction::TEAM_GUARD_OBJECT,
        ScriptAction::TEAM_GUARD_AREA,      ScriptAction::NAMED_STOP,
        ScriptAction::TEAM_STOP,            ScriptAction::TEAM_ATTACK_AREA,
        ScriptAction::NAMED_ATTACK_AREA,    ScriptAction::TEAM_GUARD_IN_TUNNEL_NETWORK,
    };

    for (int scene = 0; scene < 90; ++scene) {
        for (Object* o : g_objects) TheGameLogic->destroyObject(o);
        g_objects.clear();
        TheGameLogic->processDestroyList();
        TheScriptEngine->reset();

        AIGroupPtr first_probe = TheAI->createGroup();
        const UnsignedInt base = first_probe->getID();
        TheAI->destroyGroup(first_probe);

        const int count = 3 + pick(6);
        line("scene " + num(count));
        int named = 0;
        for (int i = 0; i < count; ++i) {
            const int team = pick(10) == 0 ? 0 : 1 + int(pick(2));
            const int tmpl = pick(4) == 0 ? 4 + int(pick(3)) : int(pick(4));
            const float x = 100.0f + static_cast<float>(pick(700)) + static_cast<float>(pick(8)) * 0.125f;
            const float y = 100.0f + static_cast<float>(pick(700));
            const Coord3D at = {x, y, 0.0f};
            Object* obj = w.spawn_object(kTemplates[tmpl], teams[team], at);
            if (!obj) return 3;
            g_objects.push_back(obj);
            if (obj->getAIUpdateInterface()) hook_orders(obj->getAIUpdateInterface());
            std::string name = "-";
            if (named < 4 && pick(2) == 0) {
                name = "U" + num(named++);
                obj->setName(name.c_str());
                TheScriptEngine->addObjectToCache(obj);
            }
            line("obj " + num(team) + " " + kTemplates[tmpl] + " " + fx(x) + " " + fx(y) + " " + name);
        }

        const int steps = 20 + pick(12);
        for (int step = 0; step < steps; ++step) {
            const int i = pick(count);
            AIUpdateInterface* ai = g_objects[i]->getAIUpdateInterface();
            const int op = pick(16);
            if (op == 0 && ai) {
                ai->chooseLocomotorSet(LOCOMOTORSET_WANDER);
                line("wander " + num(i));
            } else if (op == 1 && ai) {
                const int n = 1 + pick(5);
                ai->*access_member(SoQueueTag()) = n;
                line("queue " + num(i) + " " + num(n));
            } else if (op == 2) {
                const float x = 100.0f + static_cast<float>(pick(700));
                const float y = 100.0f + static_cast<float>(pick(700)) + static_cast<float>(pick(8)) * 0.125f;
                Coord3D to = {x, y, 0.0f};
                g_objects[i]->setPosition(&to);
                line("move " + num(i) + " " + fx(x) + " " + fx(y));
            } else if (op == 3 && ai) {
                make_busy(ai);
                line("busy " + num(i));
            } else if (op == 4 && pick(2) == 0) {
                g_objects[i]->setEffectivelyDead(TRUE);
                line("dead " + num(i));
            } else if (op >= 5 && op <= 7) {
                // A container's entered mask: none, one player's, or two.
                for (int k = 0; k < count; ++k) {
                    ContainModuleInterface* c = g_objects[k]->getContain();
                    if (!c) continue;
                    static const int kMasks[5] = {0, 1, 2, 4, 6};
                    const int mask = kMasks[pick(5)];
                    static_cast<OpenContain*>(c)->*access_member(SoEnteredTag()) = static_cast<PlayerMaskType>(mask);
                    line("entered " + num(k) + " " + num(mask));
                    break;
                }
            }
            if (pick(4) == 0) {
                const std::string asked = kTeams[pick(4)];
                Team* t = TheScriptEngine->getTeamNamed(asked.c_str());
                if (t) {
                    AIGroupPtr g1 = TheAI->createGroup();
                    t->getTeamAsAIGroup(g1);
                    const bool idle = g1->isIdle();
                    AIGroupPtr g2 = TheAI->createGroup();
                    t->getTeamAsAIGroup(g2);
                    const bool dead = g2->isGroupAiDead();
                    line("idle " + asked + " " + num(idle) + " " + num(dead));
                }
            }

            const int type = kActions[pick(24)];
            const std::string team = pick(12) == 0 ? "Nobody" : kTeams[pick(10) == 0 ? 3 : (pick(8) == 0 ? 0 : 1 + pick(2))];
            const std::string unit = pick(12) == 0 || named == 0 ? "Ghost" : "U" + num(pick(named));
            const std::string way = pick(12) == 0 ? "Nowhere" : "WP" + num(1 + pick(12));
            static const char* kAsked[5] = {"Ring", "ring", "Line", "None", "LINE"};
            const std::string label = kAsked[pick(5)];
            const std::string area = pick(10) == 0 ? "Missing" : kAreas[pick(2)];

            std::string first = team, second = "-";
            int third = 0;
            switch (type) {
                case ScriptAction::MOVE_TEAM_TO: second = way; break;
                case ScriptAction::MOVE_NAMED_UNIT_TO: first = unit; second = way; break;
                case ScriptAction::TEAM_FOLLOW_WAYPOINTS:
                case ScriptAction::TEAM_FOLLOW_WAYPOINTS_EXACT: second = label; third = pick(2); break;
                case ScriptAction::NAMED_FOLLOW_WAYPOINTS:
                case ScriptAction::NAMED_FOLLOW_WAYPOINTS_EXACT: first = unit; second = label; break;
                case ScriptAction::NAMED_GUARD:
                case ScriptAction::NAMED_STOP: first = unit; break;
                case ScriptAction::TEAM_GUARD_POSITION: second = way; break;
                case ScriptAction::TEAM_GUARD_OBJECT: second = unit; break;
                case ScriptAction::TEAM_GUARD_AREA:
                case ScriptAction::TEAM_ATTACK_AREA: second = area; break;
                case ScriptAction::NAMED_ATTACK_AREA: first = unit; second = area; break;
                case ScriptAction::NAMED_ENTER_NAMED:
                    first = unit;
                    second = pick(8) == 0 || named == 0 ? "Ghost" : "U" + num(pick(named));
                    break;
                case ScriptAction::TEAM_ENTER_NAMED: second = unit; break;
                case ScriptAction::NAMED_EXIT_ALL: first = unit; break;
                case ScriptAction::TEAM_GARRISON_SPECIFIC_BUILDING:
                    // Mostly a container, when one has a name.
                    second = unit;
                    for (Object* o : g_objects)
                        if (o->getContain() && o->getName().isNotEmpty() && pick(4) != 0) second = o->getName().str();
                    break;
                case ScriptAction::NAMED_SET_ATTITUDE: first = unit; third = int(pick(5)) - 2; break;
                case ScriptAction::TEAM_SET_ATTITUDE: third = int(pick(5)) - 2; break;
                default: break;
            }
            const bool attitude =
                type == ScriptAction::NAMED_SET_ATTITUDE || type == ScriptAction::TEAM_SET_ATTITUDE;
            ScriptAction* action = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
            const int params = action->getNumParameters();
            if (params > 0) action->getParameter(0)->friend_setString(first.c_str());
            if (params > 1) {
                if (attitude) action->getParameter(1)->friend_setInt(third);
                else action->getParameter(1)->friend_setString(second.c_str());
            }
            if (params > 2) action->getParameter(2)->friend_setInt(third);

            g_tape.clear();
            g_recording = true;
            TheScriptActions->executeAction(action);
            g_recording = false;
            deleteInstance(action);

            std::string seen;
            for (Object* o : g_objects) {
                AIGroup* g = o->getGroup();
                AIUpdateInterface* a = o->getAIUpdateInterface();
                seen += " " + num(g ? g->getID() - base : 0);
                if (a)
                    seen += "." + num(static_cast<int>(a->*access_member(SoSetTag()))) + "." +
                            num(a->*access_member(SoQueueTag())) + "." + num(static_cast<int>(static_cast<AttitudeAccess*>(a)->getAttitude()));
            }
            line("act " + num(type) + " " + first + " " + second + " " + num(third) + " = " +
                 (g_tape.empty() ? std::string("-") : g_tape) + " /" + seen);
        }
        AIGroupPtr last_probe = TheAI->createGroup();
        line("probe " + num(last_probe->getID() - base));
        TheAI->destroyGroup(last_probe);
    }
    // Load transports and the team command button, appended so that the rows
    // above keep their draws.
    static const char* kLoadTemplates[7] = {"SoRider1", "SoRider2", "SoRider3", "SoCarrier4",
                                            "SoCarrier6", "SoInf",    "SoHouse"};
    for (int scene = 0; scene < 40; ++scene) {
        for (Object* o : g_objects) TheGameLogic->destroyObject(o);
        g_objects.clear();
        TheGameLogic->processDestroyList();
        TheScriptEngine->reset();

        AIGroupPtr first_probe = TheAI->createGroup();
        const UnsignedInt base = first_probe->getID();
        TheAI->destroyGroup(first_probe);

        const int count = 4 + pick(9);
        line("scene " + num(count));
        for (int i = 0; i < count; ++i) {
            const int team = pick(6) == 0 ? 2 : 1;
            const int tmpl = pick(7);
            const float x = 100.0f + static_cast<float>(pick(700)) + static_cast<float>(pick(8)) * 0.125f;
            const float y = 100.0f + static_cast<float>(pick(700));
            const Coord3D at = {x, y, 0.0f};
            Object* obj = w.spawn_object(kLoadTemplates[tmpl], teams[team], at);
            if (!obj) return 3;
            g_objects.push_back(obj);
            if (obj->getAIUpdateInterface()) hook_orders(obj->getAIUpdateInterface());
            line("obj " + num(team) + " " + kLoadTemplates[tmpl] + " " + fx(x) + " " + fx(y) + " -");
        }
        for (int step = 0; step < 12; ++step) {
            if (pick(3) == 0) {
                const int i = pick(count);
                g_objects[i]->setDisabled(DISABLED_HACKED);
                line("disable " + num(i));
            }
            const bool load = pick(3) == 0;
            const int type = load ? ScriptAction::TEAM_LOAD_TRANSPORTS : ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY;
            const std::string first = pick(12) == 0 ? "Nobody" : kTeams[pick(6) == 0 ? 2 : 1];
            const std::string second = load ? "-" : (pick(10) == 0 ? "SoMissing" : kButtons[pick(6)]);
            ScriptAction* action = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
            const int params = action->getNumParameters();
            if (params > 0) action->getParameter(0)->friend_setString(first.c_str());
            if (params > 1) action->getParameter(1)->friend_setString(second.c_str());
            g_tape.clear();
            g_recording = true;
            TheScriptActions->executeAction(action);
            g_recording = false;
            deleteInstance(action);

            std::string seen;
            for (Object* o : g_objects) {
                AIGroup* g = o->getGroup();
                AIUpdateInterface* a = o->getAIUpdateInterface();
                seen += " " + num(g ? g->getID() - base : 0);
                if (a)
                    seen += "." + num(static_cast<int>(a->*access_member(SoSetTag()))) + "." +
                            num(a->*access_member(SoQueueTag())) + "." + num(static_cast<int>(static_cast<AttitudeAccess*>(a)->getAttitude()));
            }
            line("act " + num(type) + " " + first + " " + second + " 0 = " +
                 (g_tape.empty() ? std::string("-") : g_tape) + " /" + seen);
        }
        AIGroupPtr last_probe = TheAI->createGroup();
        line("probe " + num(last_probe->getID() - base));
        TheAI->destroyGroup(last_probe);
    }
    // Moving a team towards the nearest object of a type or a type list inside an
    // area, appended so that the rows above keep their draws.
    static const char* kWanted[7] = {"SoInf", "SoHouse", "SoRock", "SoListA", "SoListB", "SoListC", "SoUnknown"};
    static const char* kListed[6][2] = {{"SoListA", "SoHouse"},  {"SoListA", "SoRock"},    {"SoListB", "SoMissing"},
                                        {"SoListB", "SoFixed"},  {"SoListB", "SoInf"},     {"SoListC", "SoMissing"}};
    for (int scene = 0; scene < 40; ++scene) {
        for (Object* o : g_objects) TheGameLogic->destroyObject(o);
        g_objects.clear();
        TheGameLogic->processDestroyList();
        TheScriptEngine->reset();

        AIGroupPtr first_probe = TheAI->createGroup();
        const UnsignedInt base = first_probe->getID();
        TheAI->destroyGroup(first_probe);

        const int count = 5 + pick(10);
        line("scene " + num(count));
        for (int i = 0; i < count; ++i) {
            const int team = pick(10) == 0 ? 0 : 1 + int(pick(2));
            const int tmpl = pick(3) == 0 ? int(pick(4)) : 4 + int(pick(3));
            const float x = 300.0f + static_cast<float>(pick(500)) + static_cast<float>(pick(8)) * 0.125f;
            const float y = 300.0f + static_cast<float>(pick(400));
            const Coord3D at = {x, y, 0.0f};
            Object* obj = w.spawn_object(kTemplates[tmpl], teams[team], at);
            if (!obj) return 3;
            g_objects.push_back(obj);
            if (obj->getAIUpdateInterface()) hook_orders(obj->getAIUpdateInterface());
            line("obj " + num(team) + " " + kTemplates[tmpl] + " " + fx(x) + " " + fx(y) + " -");
        }
        for (int step = 0; step < 6 + 10; ++step) {
            const bool listing = step < 6;
            const int type = listing ? ScriptAction::OBJECTLIST_ADDOBJECTTYPE
                                     : ScriptAction::TEAM_MOVE_TOWARDS_NEAREST_OBJECT_TYPE;
            const std::string first = listing ? kListed[step][0]
                                              : (pick(12) == 0 ? "Nobody" : kTeams[pick(8) == 0 ? 0 : 1 + pick(2)]);
            const std::string second = listing ? kListed[step][1] : kWanted[pick(7)];
            const std::string third = listing ? "0" : (pick(10) == 0 ? "Missing" : kAreas[pick(2)]);
            ScriptAction* action = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
            const int params = action->getNumParameters();
            if (params > 0) action->getParameter(0)->friend_setString(first.c_str());
            if (params > 1) action->getParameter(1)->friend_setString(second.c_str());
            if (params > 2) action->getParameter(2)->friend_setString(third.c_str());
            g_tape.clear();
            g_recording = true;
            // The partition takes up spawns and moves in its update.
            ThePartitionManager->update();
            TheScriptActions->executeAction(action);
            g_recording = false;
            deleteInstance(action);

            std::string seen;
            for (Object* o : g_objects) {
                AIGroup* g = o->getGroup();
                AIUpdateInterface* a = o->getAIUpdateInterface();
                seen += " " + num(g ? g->getID() - base : 0);
                if (a)
                    seen += "." + num(static_cast<int>(a->*access_member(SoSetTag()))) + "." +
                            num(a->*access_member(SoQueueTag())) + "." + num(static_cast<int>(static_cast<AttitudeAccess*>(a)->getAttitude()));
            }
            line("act " + num(type) + " " + first + " " + second + " " + third + " = " +
                 (g_tape.empty() ? std::string("-") : g_tape) + " /" + seen);
        }
        AIGroupPtr last_probe = TheAI->createGroup();
        line("probe " + num(last_probe->getID() - base));
        TheAI->destroyGroup(last_probe);
    }
    // The skirmish approach paths, appended so that the rows above keep their
    // draws. A path's label ends in the enemy's start position number.
    static const char* kFlanks[8] = {"Flank1", "Flank2", "Flank3", "Center1", "Center2", "Center3", "flank2", "Flank"};
    for (int i = 13; i <= 36; ++i) {
        const std::string name = "WP" + num(i);
        const float x = static_cast<float>(pick(900)) + static_cast<float>(pick(8)) * 0.125f;
        const float y = static_cast<float>(pick(900));
        const char* label = kFlanks[i % 8];
        terrain->addPoint(i, name.c_str(), x, y, label);
        line("way " + num(i) + " " + name + " " + fx(x) + " " + fx(y) + " " + label);
    }
    for (int scene = 0; scene < 40; ++scene) {
        for (Object* o : g_objects) TheGameLogic->destroyObject(o);
        g_objects.clear();
        TheGameLogic->processDestroyList();
        TheScriptEngine->reset();

        AIGroupPtr first_probe = TheAI->createGroup();
        const UnsignedInt base = first_probe->getID();
        TheAI->destroyGroup(first_probe);

        const int count = 3 + pick(8);
        line("scene " + num(count));
        for (int i = 0; i < count; ++i) {
            const int team = 1 + int(pick(2));
            const int tmpl = int(pick(5));
            const float x = 100.0f + static_cast<float>(pick(700)) + static_cast<float>(pick(8)) * 0.125f;
            const float y = 100.0f + static_cast<float>(pick(700)) + static_cast<float>(pick(16)) * 0.0625f;
            const Coord3D at = {x, y, 0.0f};
            Object* obj = w.spawn_object(kTemplates[tmpl], teams[team], at);
            if (!obj) return 3;
            g_objects.push_back(obj);
            if (obj->getAIUpdateInterface()) hook_orders(obj->getAIUpdateInterface());
            line("obj " + num(team) + " " + kTemplates[tmpl] + " " + fx(x) + " " + fx(y) + " -");
        }
        for (int step = 0; step < 16; ++step) {
            for (int p = 0; p < 3; ++p) {
                if (step != 0 && pick(3) != 0) continue;
                const int human = pick(3) == 0 ? 1 : 0;
                const int start = int(pick(3));
                Player* player = ThePlayerList->getNthPlayer(p);
                player->*access_member(SoTypeTag()) = human ? PLAYER_HUMAN : PLAYER_COMPUTER;
                player->*access_member(SoStartTag()) = start;
                line("player " + num(p) + " " + num(human) + " " + num(start));
            }
            if (pick(5) == 0) {
                const int i = pick(count);
                const float x = 100.0f + static_cast<float>(pick(700)) + static_cast<float>(pick(8)) * 0.125f;
                const float y = 100.0f + static_cast<float>(pick(700));
                Coord3D to = {x, y, 0.0f};
                g_objects[i]->setPosition(&to);
                line("move " + num(i) + " " + fx(x) + " " + fx(y));
            }
            const int current = pick(8) == 0 ? -1 : int(pick(3));
            TheScriptEngine->*access_member(SoCurrentTag()) =
                current < 0 ? nullptr : ThePlayerList->getNthPlayer(current);
            line("current " + num(current));

            const bool follow = pick(2) == 0;
            const int type = follow ? ScriptAction::SKIRMISH_FOLLOW_APPROACH_PATH
                                    : ScriptAction::SKIRMISH_MOVE_TO_APPROACH_PATH;
            const std::string first = pick(14) == 0 ? "Nobody" : kTeams[pick(10) == 0 ? 3 : 1 + pick(2)];
            static const char* kAskedPaths[4] = {"Flank", "Center", "flank", "Missing"};
            const std::string second = kAskedPaths[pick(8) < 6 ? pick(2) : 2 + pick(2)];
            const int third = follow ? int(pick(2)) : 0;
            ScriptAction* action = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
            const int params = action->getNumParameters();
            if (params > 0) action->getParameter(0)->friend_setString(first.c_str());
            if (params > 1) action->getParameter(1)->friend_setString(second.c_str());
            if (params > 2) action->getParameter(2)->friend_setInt(third);
            g_tape.clear();
            g_recording = true;
            TheScriptActions->executeAction(action);
            g_recording = false;
            deleteInstance(action);

            std::string seen;
            for (Object* o : g_objects) {
                AIGroup* g = o->getGroup();
                AIUpdateInterface* a = o->getAIUpdateInterface();
                seen += " " + num(g ? g->getID() - base : 0);
                if (a)
                    seen += "." + num(static_cast<int>(a->*access_member(SoSetTag()))) + "." +
                            num(a->*access_member(SoQueueTag())) + "." + num(static_cast<int>(static_cast<AttitudeAccess*>(a)->getAttitude()));
            }
            line("act " + num(type) + " " + first + " " + second + " " + num(third) + " = " +
                 (g_tape.empty() ? std::string("-") : g_tape) + " /" + seen);
        }
        AIGroupPtr last_probe = TheAI->createGroup();
        line("probe " + num(last_probe->getID() - base));
        TheAI->destroyGroup(last_probe);
    }
    TheScriptEngine->*access_member(SoCurrentTag()) = nullptr;

    // Attack priority sets: made and changed by script, then given to units and
    // teams.
    static const char* kSets[4] = {"PrioA", "PrioB", "PrioC", ""};
    static const int kKindsAsked[4] = {KINDOF_INFANTRY, KINDOF_VEHICLE, KINDOF_STRUCTURE, KINDOF_AIRCRAFT};
    for (int scene = 0; scene < 40; ++scene) {
        for (Object* o : g_objects) TheGameLogic->destroyObject(o);
        g_objects.clear();
        TheGameLogic->processDestroyList();
        TheScriptEngine->reset();
        for (int t = 1; t < 3; ++t)
            const_cast<TeamPrototype*>(teams[t]->getPrototype())->setAttackPriorityName(AsciiString::TheEmptyString);

        const int count = 4 + pick(5);
        line("scene " + num(count));
        int named = 0;
        for (int i = 0; i < count; ++i) {
            const int team = 1 + int(pick(2));
            const int tmpl = int(pick(7));
            const float x = 100.0f + static_cast<float>(pick(700));
            const float y = 100.0f + static_cast<float>(pick(700));
            const Coord3D at = {x, y, 0.0f};
            Object* obj = w.spawn_object(kTemplates[tmpl], teams[team], at);
            if (!obj) return 3;
            g_objects.push_back(obj);
            std::string name = "-";
            if (named < 4 && (pick(2) == 0 || i == 0)) {
                name = "U" + num(named++);
                obj->setName(name.c_str());
                TheScriptEngine->addObjectToCache(obj);
            }
            line("obj " + num(team) + " " + kTemplates[tmpl] + " " + fx(x) + " " + fx(y) + " " + name);
        }
        for (int step = 0; step < 24; ++step) {
            const int roll = int(pick(10));
            const int type = roll < 3   ? ScriptAction::SET_ATTACK_PRIORITY_THING
                             : roll < 4 ? ScriptAction::SET_ATTACK_PRIORITY_KIND_OF
                             : roll < 6 ? ScriptAction::SET_DEFAULT_ATTACK_PRIORITY
                             : roll < 8 ? ScriptAction::NAMED_APPLY_ATTACK_PRIORITY_SET
                                        : ScriptAction::TEAM_APPLY_ATTACK_PRIORITY_SET;
            const bool applying = roll >= 6;
            const std::string set = kSets[pick(3)];
            const std::string asked = pick(6) == 0 ? "Unmade" : set;
            std::string first = set, second = "-";
            int third = 0;
            if (type == ScriptAction::SET_ATTACK_PRIORITY_THING) {
                second = pick(8) == 0 ? "SoUnknown" : kTemplates[pick(7)];
                third = int(pick(8));
            } else if (type == ScriptAction::SET_ATTACK_PRIORITY_KIND_OF) {
                second = num(kKindsAsked[pick(4)]);
                third = int(pick(8));
            } else if (type == ScriptAction::SET_DEFAULT_ATTACK_PRIORITY) {
                second = num(int(pick(8)));
            } else if (type == ScriptAction::NAMED_APPLY_ATTACK_PRIORITY_SET) {
                first = pick(10) == 0 ? "Ghost" : "U" + num(pick(named));
                second = asked;
            } else {
                first = pick(10) == 0 ? "Nobody" : kTeams[1 + pick(2)];
                second = asked;
            }
            ScriptAction* action = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
            action->getParameter(0)->friend_setString(first.c_str());
            if (type == ScriptAction::SET_ATTACK_PRIORITY_THING) {
                action->getParameter(1)->friend_setString(second.c_str());
                action->getParameter(2)->friend_setInt(third);
            } else if (type == ScriptAction::SET_ATTACK_PRIORITY_KIND_OF) {
                action->getParameter(1)->friend_setInt(std::stoi(second));
                action->getParameter(2)->friend_setInt(third);
            } else if (type == ScriptAction::SET_DEFAULT_ATTACK_PRIORITY) {
                action->getParameter(1)->friend_setInt(std::stoi(second));
            } else {
                action->getParameter(1)->friend_setString(second.c_str());
            }
            if (applying) TheScriptActions->executeAction(action);
            else TheScriptEngine->friend_executeAction(action);
            deleteInstance(action);

            std::string sets;
            for (int s = 0; s < 3; ++s) {
                const AttackPriorityInfo* info = TheScriptEngine->getAttackInfo(kSets[s]);
                sets += " ";
                if (info->getName().isEmpty()) {
                    sets += "-";
                    continue;
                }
                for (int t = 0; t < 7; ++t)
                    sets += (t ? "," : "") + num(info->getPriority(TheThingFactory->findTemplate(kTemplates[t])));
            }
            std::string units;
            for (Object* o : g_objects) {
                AIUpdateInterface* a = o->getAIUpdateInterface();
                const AttackPriorityInfo* info = a ? a->getAttackInfo() : nullptr;
                units += " ";
                if (!info || info->getName().isEmpty()) units += "-";
                else units += info->getName().str();
            }
            std::string named_teams;
            for (int t = 1; t < 3; ++t) {
                const AsciiString n = teams[t]->getPrototype()->getAttackPriorityName();
                named_teams += n.isEmpty() ? std::string(" -") : " " + std::string(n.str());
            }
            line("prio " + num(type) + " " + first + " " + second + " " + num(third) + " =" + sets + " /" + units +
                 " /" + named_teams);
        }
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
