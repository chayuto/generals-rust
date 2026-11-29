// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the script actions that press a command button or fire a special
// power (PKT-431): the unmodified reference ScriptActions::executeAction, so
// Object::doCommandButton, doCommandButtonAtObject, doCommandButtonAtPosition, the
// AIGroup forms and SpecialPowerModule, over real command sets, units and teams.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_named_orders.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_NAMED_ORDERS.json
//
// `aiDoCommand` is replaced (in each unit's vtable) by a recorder. The pathfinder
// calls of the groups get fixed answers.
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
//   way <id> <name> <x> <y>
//   scene <n>                      n objects follow
//   obj <team> <template> <x> <y> <name>
//   disable <obj>                  disabled as hacked
//   frame <n>
//   act <type> <string> <string> <string> = <commands> / <per obj>
//   probe <next group id>
// <per obj> is "group,weaponSlot,weaponLocked" and, per special power module,
// ",readyFrame". Coordinates are float bits in hex; objects are named by scene index.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/SpecialPower.h"
#include "Common/Team.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/AI.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/AIPathfind.h"
#include "GameLogic/LocomotorSet.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/SpecialPowerModule.h"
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

struct SnPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<SnPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(SnPlayerNameTag);
struct SnLocoVectorTag { using type = std::vector<Locomotor*> LocomotorSet::*; };
template struct MemberAccess<SnLocoVectorTag, &LocomotorSet::m_locomotors>;
SnLocoVectorTag::type access_member(SnLocoVectorTag);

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
    std::vector<Locomotor*>& all = set->*access_member(SnLocoVectorTag());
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
        case AICMD_ENTER: return "enter";
        case AICMD_HACK_INTERNET: return "hack";
        case AICMD_ATTACK_POSITION: return "attackpos";
        case AICMD_ATTACK_OBJECT: return "attackobj";
        case AICMD_ATTACKMOVE_TO_POSITION: return "attackmove";
        case AICMD_COMBATDROP: return "combatdrop";
        default: return "?" + num(static_cast<int>(cmd));
    }
}

struct ObjectAccess : public AIUpdateInterface { Object* owner() { return getObject(); } };

static void record_command(AICommandInterface* iface, const AICommandParms* p) {
    if (!g_recording) return;
    AIUpdateInterface* self = static_cast<AIUpdateInterface*>(iface);
    std::string e = who(static_cast<ObjectAccess*>(self)->owner()) + "," + command_name(p->m_cmd) + "," +
                    num(static_cast<int>(p->m_cmdSource)) + "," + c3(p->m_pos) + "," + who(p->m_obj) + "," +
                    num(p->m_intValue) + "," + num(static_cast<long long>(p->m_coords.size()));
    if (!g_tape.empty()) g_tape += ";";
    g_tape += e;
}

static void hook_orders(AIUpdateInterface* ai) {
    static void* table[3];
    AICommandInterface* iface = ai;
    void*** slot = reinterpret_cast<void***>(iface);
    void** original = *slot;
    if (original == table + 2) return;
    table[0] = original[-2];
    table[1] = original[-1];
    table[2] = reinterpret_cast<void*>(&record_command);
    *slot = table + 2;
}

class OrderTerrain : public oracle_wp51::OracleTerrainLogic {
public:
    void addPoint(int id, const char* name, float x, float y) {
        Coord3D loc = {x, y, 0.0f};
        Waypoint* way = newInstance(Waypoint)(static_cast<WaypointID>(id), name, &loc, "", "", "", false);
        way->setNext(m_waypointListHead);
        m_waypointListHead = way;
    }
};

static std::string escaped(const std::string& s) {
    std::string out;
    for (char c : s) {
        if (c == '\n') out += "\\n";
        else out += c;
    }
    return out;
}

static const char* kTemplates[6] = {"NoTank", "NoBot", "NoCaster", "NoTower", "NoRock", "NoPlain"};
static const char* kButtons[18] = {"NoStop", "NoHack", "NoFire", "NoFireThrice", "NoFireAt", "NoFireOn",
                                   "NoFireOnAny", "NoFireOnSpot", "NoSwitch", "NoGuard", "NoAttackMove",
                                   "NoPowerA", "NoPowerB", "NoBomb", "NoHijack", "NoSabotage", "NoDrop",
                                   "NoSwitchB"};

static std::string button_ini_text() {
    auto b = [](const char* name, const std::string& body) {
        return std::string("CommandButton ") + name + "\n" + body + "End\n";
    };
    const std::string enemy = "  Options = NEED_TARGET_ENEMY_OBJECT\n";
    return b("NoStop", "  Command = STOP\n") + b("NoHack", "  Command = HACK_INTERNET\n") +
           b("NoFire", "  Command = FIRE_WEAPON\n  WeaponSlot = PRIMARY\n") +
           b("NoFireThrice", "  Command = FIRE_WEAPON\n  WeaponSlot = SECONDARY\n  MaxShotsToFire = 3\n") +
           b("NoFireAt", "  Command = FIRE_WEAPON\n  Options = NEED_TARGET_POS\n  WeaponSlot = SECONDARY\n  MaxShotsToFire = 2\n") +
           b("NoFireOn", "  Command = FIRE_WEAPON\n" + enemy + "  WeaponSlot = SECONDARY\n") +
           b("NoFireOnAny", "  Command = FIRE_WEAPON\n  Options = NEED_TARGET_ENEMY_OBJECT NEED_TARGET_NEUTRAL_OBJECT NEED_TARGET_ALLY_OBJECT\n  WeaponSlot = PRIMARY\n  MaxShotsToFire = 4\n") +
           b("NoFireOnSpot", "  Command = FIRE_WEAPON\n  Options = NEED_TARGET_ENEMY_OBJECT ATTACK_OBJECTS_POSITION\n  WeaponSlot = SECONDARY\n") +
           b("NoSwitch", "  Command = SWITCH_WEAPON\n  WeaponSlot = PRIMARY\n") +
           b("NoGuard", "  Command = GUARD\n") +
           b("NoAttackMove", "  Command = ATTACK_MOVE\n  MaxShotsToFire = 5\n") +
           b("NoPowerA", "  Command = SPECIAL_POWER\n  SpecialPower = NoPowA\n") +
           b("NoPowerB", "  Command = SPECIAL_POWER\n  SpecialPower = NoPowB\n  Options = NEED_TARGET_ENEMY_OBJECT NEED_TARGET_POS\n") +
           b("NoBomb", "  Command = CONVERT_TO_CARBOMB\n" + enemy) +
           b("NoHijack", "  Command = HIJACK_VEHICLE\n" + enemy) +
           b("NoSabotage", "  Command = SABOTAGE_BUILDING\n" + enemy) +
           b("NoDrop", "  Command = COMBATDROP\n  Options = NEED_TARGET_ENEMY_OBJECT NEED_TARGET_POS\n") +
           b("NoSwitchB", "  Command = SWITCH_WEAPON\n  WeaponSlot = SECONDARY\n");
}

// NoSetA holds every button in order; NoSetB every other one backwards, with one twice.
static std::string set_ini_text() {
    std::string a = "CommandSet NoSetA\n", b = "CommandSet NoSetB\n";
    for (int i = 0; i < 18; ++i) {
        a += "  " + num(i + 1) + " = " + kButtons[i] + "\n";
        if (i < 9) b += "  " + num(i + 1) + " = " + kButtons[17 - 2 * i] + "\n";
    }
    b += "  10 = NoPowerA\n  11 = NoPowerA\n  12 = NoStop\nEnd\n";
    return a + "End\n" + b;
}

static std::string fixture_ini() {
    std::string s =
        "Weapon NoGun\n  PrimaryDamage = 5\n  AttackRange = 100\nEnd\n"
        "Weapon NoCannon\n  PrimaryDamage = 9\n  AttackRange = 150\nEnd\n"
        "SpecialPower NoPowA\n  Enum = SPECIAL_CASH_HACK\n  ReloadTime = 3000\nEnd\n"
        "SpecialPower NoPowB\n  Enum = SPECIAL_DAISY_CUTTER\n  ReloadTime = 12000\nEnd\n";
    auto object = [&](const char* name, const char* kind, bool ai, bool arms, int powers, const char* set) {
        s += std::string("Object ") + name + "\n  KindOf = " + kind +
             "\n  Geometry = CYLINDER\n  GeometryMajorRadius = 10\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
             "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
        if (ai) s += "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n";
        if (powers & 1) s += "  Behavior = SpecialAbility ModuleTag_A\n    SpecialPowerTemplate = NoPowA\n  End\n";
        if (powers & 2) s += "  Behavior = SpecialAbility ModuleTag_B\n    SpecialPowerTemplate = NoPowB\n  End\n";
        if (arms) s += "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY NoGun\n    Weapon = SECONDARY NoCannon\n  End\n";
        if (ai) s += "  Locomotor = SET_NORMAL SoFoot\n";
        if (set) s += std::string("  CommandSet = ") + set + "\n";
        s += "End\n";
    };
    object("NoTank", "SELECTABLE VEHICLE", true, true, 0, "NoSetA");
    object("NoBot", "SELECTABLE INFANTRY", true, true, 3, "NoSetB");
    object("NoCaster", "SELECTABLE INFANTRY", true, false, 3, "NoSetA");
    object("NoTower", "STRUCTURE IMMOBILE", false, true, 1, "NoSetA");
    object("NoRock", "SHRUBBERY", false, false, 0, nullptr);
    object("NoPlain", "SELECTABLE INFANTRY", true, true, 2, nullptr);
    return s;
}

static const char* kLocomotor =
    "Locomotor SoFoot\n  Surfaces = GROUND\n  Appearance = TWO_LEGS\n  Speed = 30\n  SpeedDamaged = 15\n"
    "  TurnRate = 180\n  Acceleration = 60\n  Braking = 60\n  MinTurnSpeed = 0\nEnd\n";

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    OrderTerrain* terrain = new OrderTerrain;
    TheTerrainLogic = terrain;
    const std::string objects = std::string(kLocomotor) + fixture_ini();
    w.load_ini(objects);
    const std::string commands = button_ini_text() + set_ini_text();
    w.mem_ini.parse_blocks(commands, INI_LOAD_OVERWRITE, [](INI* in, const char* tok) {
        if (std::strcmp(tok, "CommandButton") == 0) INI::parseCommandButtonDefinition(in);
        else if (std::strcmp(tok, "CommandSet") == 0) INI::parseCommandSetDefinition(in);
    });

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"objects\":\"%s\",\n\"commands\":\"%s\",\n\"vectors\":[\n", escaped(objects).c_str(),
                 escaped(commands).c_str());
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };

    for (int i = 1; i <= 4; ++i) {
        const std::string name = "WP" + num(i);
        const float x = static_cast<float>(pick(900)) + static_cast<float>(pick(8)) * 0.125f;
        const float y = static_cast<float>(pick(900));
        terrain->addPoint(i, name.c_str(), x, y);
        line("way " + num(i) + " " + name + " " + fx(x) + " " + fx(y));
    }

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;

    static const char* kPlayers[3] = {"Neutral", "Alpha", "Bravo"};
    static const char* kTeams[3] = {"TeamN", "TeamA", "TeamB"};
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(SnPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    Team* teams[3];
    for (int i = 0; i < 3; ++i) {
        Dict d;
        TheTeamFactory->initTeam(kTeams[i], AsciiString::TheEmptyString, TRUE, &d);
        teams[i] = TheTeamFactory->findTeam(kTeams[i]);
        if (!teams[i]) teams[i] = TheTeamFactory->createTeam(kTeams[i]);
        teams[i]->setControllingPlayer(ThePlayerList->getNthPlayer(i));
        teams[i]->setActive();
    }

    // Every pair is set: own side allies, Alpha and Bravo enemies, the rest neutral.
    static const Relationship kRelations[3][3] = {{ALLIES, NEUTRAL, NEUTRAL}, {NEUTRAL, ALLIES, ENEMIES}, {NEUTRAL, ENEMIES, ALLIES}};
    for (int i = 0; i < 3; ++i)
        for (int k = 0; k < 3; ++k)
            ThePlayerList->getNthPlayer(i)->setPlayerRelationship(ThePlayerList->getNthPlayer(k), kRelations[i][k]);

    static const int kActions[8] = {
        ScriptAction::NAMED_USE_COMMANDBUTTON_ABILITY,
        ScriptAction::NAMED_USE_COMMANDBUTTON_ABILITY_ON_NAMED,
        ScriptAction::NAMED_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT,
        ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY_ON_NAMED,
        ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT,
        ScriptAction::NAMED_FIRE_SPECIAL_POWER_AT_WAYPOINT,
        ScriptAction::NAMED_FIRE_SPECIAL_POWER_AT_NAMED,
        ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY,
    };

    UnsignedInt frame = 100;
    for (int scene = 0; scene < 120; ++scene) {
        for (Object* o : g_objects) TheGameLogic->destroyObject(o);
        g_objects.clear();
        TheGameLogic->processDestroyList();
        TheScriptEngine->reset();

        AIGroupPtr first_probe = TheAI->createGroup();
        const UnsignedInt base = first_probe->getID();
        TheAI->destroyGroup(first_probe);

        const int count = 4 + pick(5);
        line("scene " + num(count));
        for (int i = 0; i < count; ++i) {
            const int team = pick(8) == 0 ? 0 : 1 + int(pick(2));
            const int tmpl = pick(6);
            const float x = 100.0f + static_cast<float>(pick(700)) + static_cast<float>(pick(8)) * 0.125f;
            const float y = 100.0f + static_cast<float>(pick(700));
            const Coord3D at = {x, y, 0.0f};
            Object* obj = w.spawn_object(kTemplates[tmpl], teams[team], at);
            if (!obj) return 3;
            g_objects.push_back(obj);
            if (obj->getAIUpdateInterface()) hook_orders(obj->getAIUpdateInterface());
            const std::string name = "U" + num(i);
            obj->setName(name.c_str());
            TheScriptEngine->addObjectToCache(obj);
            line("obj " + num(team) + " " + kTemplates[tmpl] + " " + fx(x) + " " + fx(y) + " " + name);
        }

        for (int step = 0; step < 24; ++step) {
            if (pick(14) == 0) {
                const int i = pick(count);
                g_objects[i]->setDisabled(DISABLED_HACKED);
                line("disable " + num(i));
            }
            frame += 1 + pick(5);
            w.set_frame(frame);
            line("frame " + num(frame));

            const int type = kActions[pick(8)];
            const bool team_action = type == ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY_ON_NAMED ||
                                     type == ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT ||
                                     type == ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY;
            const bool power = type == ScriptAction::NAMED_FIRE_SPECIAL_POWER_AT_WAYPOINT ||
                               type == ScriptAction::NAMED_FIRE_SPECIAL_POWER_AT_NAMED;
            const std::string unit = pick(20) == 0 ? "Nobody" : "U" + num(pick(count));
            const std::string first = team_action ? std::string(kTeams[1 + pick(2)]) : unit;
            std::string second;
            if (power)
                second = pick(8) == 0 ? "NoPowNone" : (pick(2) ? "NoPowA" : "NoPowB");
            else
                second = pick(20) == 0 ? "NoMissing" : kButtons[pick(18)];
            std::string third = "-";
            if (type == ScriptAction::NAMED_USE_COMMANDBUTTON_ABILITY_ON_NAMED ||
                type == ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY_ON_NAMED ||
                type == ScriptAction::NAMED_FIRE_SPECIAL_POWER_AT_NAMED)
                third = pick(12) == 0 ? std::string("Nobody") : "U" + num(pick(count));
            else if (type == ScriptAction::NAMED_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT ||
                     type == ScriptAction::TEAM_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT ||
                     type == ScriptAction::NAMED_FIRE_SPECIAL_POWER_AT_WAYPOINT)
                third = pick(8) == 0 ? std::string("WPnone") : "WP" + num(1 + pick(4));

            ScriptAction* action = newInstance(ScriptAction)(static_cast<ScriptAction::ScriptActionType>(type));
            action->getParameter(0)->friend_setString(first.c_str());
            action->getParameter(1)->friend_setString(second.c_str());
            if (third != "-") action->getParameter(2)->friend_setString(third.c_str());
            g_tape.clear();
            g_recording = true;
            TheScriptActions->executeAction(action);
            g_recording = false;
            deleteInstance(action);

            std::string seen;
            for (Object* o : g_objects) {
                AIGroup* g = o->getGroup();
                WeaponSlotType slot = PRIMARY_WEAPON;
                o->getCurrentWeapon(&slot);
                seen += " " + num(g ? g->getID() - base : 0) + "," + num(static_cast<int>(slot)) + "," +
                        num(o->isCurWeaponLocked() ? 1 : 0);
                for (BehaviorModule** b = o->getBehaviorModules(); *b; ++b)
                    if (SpecialPowerModuleInterface* mod = (*b)->getSpecialPower())
                        seen += "," + num(mod->getReadyFrame());
            }
            line("act " + num(type) + " " + first + " " + second + " " + third + " = " +
                 (g_tape.empty() ? std::string("-") : g_tape) + " /" + seen);
        }
        AIGroupPtr last_probe = TheAI->createGroup();
        line("probe " + num(last_probe->getID() - base));
        TheAI->destroyGroup(last_probe);
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    return 0;
}
