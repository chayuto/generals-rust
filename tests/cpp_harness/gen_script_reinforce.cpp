// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for CREATE_REINFORCEMENT_TEAM (PKT-431): the unmodified reference
// ScriptActions::executeAction over team prototypes, real objects with real AI, transport,
// parachute and delivery modules, and waypoints. The orders are carried out, and the state
// they leave is recorded.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_reinforce.cpp -o <bin>
//   <bin> docs/golden_vectors/SCRIPT_REINFORCE.json
//
// The pathfinder calls get fixed answers: destinations unchanged, lines passable, no
// ground path. The ground is flat at height 0; waypoints are not.
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder30chooseBestLocomotorForPositionE17PathfindLayerEnumP12LocomotorSetPK7Coord3D
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder10removeGoalEP6Object
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder10updateGoalEP6ObjectPK7Coord3D17PathfindLayerEnum
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder9updatePosEP6ObjectPK7Coord3D
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder17adjustDestinationEP6ObjectRK12LocomotorSetP7Coord3DPKS5_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder14isLinePassableEPK6Objecti17PathfindLayerEnumRK7Coord3DS6_bb
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder14findGroundPathEPK7Coord3DS2_ib
//
// The text holds the INI, then one vector per line:
//   way <id> <name> <x> <y> <z>
//   team <name> <owner> <singleton> <transport> <exit> <full> <origin> (<type> <max>)*
//        ("-" for an empty string)
//   act <team> <waypoint> = <objects made> | <team lists>
// An object is "i:template,team,position,angle,containedBy,held,contents,state,goal,source,
// locomotorSet,deliverMoveTo,deliverTarget", `i` its index in creation order. Every object
// is recorded after every action.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "Common/ThingTemplate.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/AI.h"
#include "GameLogic/AIPathfind.h"
#include "GameLogic/LocomotorSet.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Module/DeliverPayloadAIUpdate.h"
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

struct RfPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<RfPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(RfPlayerNameTag);
struct RfLocoVectorTag { using type = std::vector<Locomotor*> LocomotorSet::*; };
template struct MemberAccess<RfLocoVectorTag, &LocomotorSet::m_locomotors>;
RfLocoVectorTag::type access_member(RfLocoVectorTag);
struct RfSetTag { using type = LocomotorSetType AIUpdateInterface::*; };
template struct MemberAccess<RfSetTag, &AIUpdateInterface::m_curLocomotorSet>;
RfSetTag::type access_member(RfSetTag);

static uint32_t g_state = 0x2e1f0c5du;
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
static std::string c3(const Coord3D& c) { return fx(c.x) + "/" + fx(c.y) + "/" + fx(c.z); }
static std::string num(long long v) { return std::to_string(v); }

Locomotor* Pathfinder::chooseBestLocomotorForPosition(PathfindLayerEnum, LocomotorSet* set, const Coord3D*) {
    std::vector<Locomotor*>& all = set->*access_member(RfLocoVectorTag());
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

class RfTerrain : public oracle_wp51::OracleTerrainLogic {
public:
    void addPoint(int id, const char* name, float x, float y, float z) {
        Coord3D loc = {x, y, z};
        Waypoint* way = newInstance(Waypoint)(static_cast<WaypointID>(id), name, &loc, "", "", "", false);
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

static std::string object_ini(const char* name, const char* kind_of, const char* radius, const char* loco,
                              const std::string& modules) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = " << radius << "\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n"
      << modules;
    if (loco) s << "  Locomotor = SET_NORMAL " << loco << "\n  Locomotor = SET_WANDER RfSlow\n";
    s << "End\n";
    return s.str();
}

static std::string objects_ini() {
    const std::string ai = "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n";
    auto carrier = [](int slots, const char* allow) {
        std::ostringstream s;
        s << "  Behavior = TransportContain ModuleTag_Contain\n    Slots = " << slots << "\n";
        if (allow) s << "    AllowInsideKindOf = " << allow << "\n";
        s << "  End\n";
        return s.str();
    };
    auto plane = [&](int slots, const char* box) {
        std::ostringstream s;
        s << "  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 10.0\n  End\n"
          << carrier(slots, nullptr)
          << "  Behavior = DeliverPayloadAIUpdate ModuleTag_DP\n    DoorDelay = 100\n"
          << "    DeliveryDistance = 50.0\n";
        if (box) s << "    PutInContainer = " << box << "\n";
        s << "  End\n";
        return s.str();
    };
    std::string out;
    // Riders: one slot, three slots, no slot count, and one without AI.
    out += object_ini("RfInf", "SELECTABLE INFANTRY", "7.3", "RfFoot", "  TransportSlotCount = 1\n" + ai);
    out += object_ini("RfBig", "SELECTABLE INFANTRY", "5.7", "RfFoot", "  TransportSlotCount = 3\n" + ai);
    out += object_ini("RfVeh", "SELECTABLE VEHICLE", "13.1", "RfWheel", ai);
    out += object_ini("RfRock", "SELECTABLE INFANTRY", "3.9", nullptr, "  TransportSlotCount = 1\n");
    // A rider with a slot that a parachute does not take.
    out += object_ini("RfCrate", "SELECTABLE VEHICLE", "6.1", "RfWheel", "  TransportSlotCount = 1\n" + ai);
    // Carriers: infantry only, anything small, one without a container.
    out += object_ini("RfTruck", "SELECTABLE VEHICLE TRANSPORT", "12.7", "RfWheel", ai + carrier(5, "INFANTRY"));
    out += object_ini("RfSmall", "SELECTABLE VEHICLE TRANSPORT", "9.9", "RfWheel", ai + carrier(2, nullptr));
    out += object_ini("RfBare", "SELECTABLE VEHICLE TRANSPORT", "11.3", "RfWheel", ai);
    out += object_ini("RfPlane", "SELECTABLE AIRCRAFT VEHICLE", "21.7", "RfFly", plane(3, "RfChute"));
    out += object_ini("RfPlaneBare", "SELECTABLE AIRCRAFT VEHICLE", "17.3", "RfFly", plane(4, nullptr));
    out += "Object RfChute\n  KindOf = PARACHUTE\n  TransportSlotCount = 1\n"
           "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 50\n    InitialHealth = 50\n  End\n"
           "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n"
           "  Locomotor = SET_NORMAL RfFly\n"
           "  Behavior = ParachuteContain ModuleTag_Para\n    PitchRateMax = 0\n    RollRateMax = 0\n"
           "    ParachuteOpenDist = 0\n    FreeFallDamagePercent = 0%\n    AllowInsideKindOf = INFANTRY\n  End\n"
           "End\n";
    return out;
}

static std::vector<ObjectID> g_ids;

static int index_of(const Object* o) {
    if (!o) return -1;
    for (size_t i = 0; i < g_ids.size(); ++i)
        if (g_ids[i] == o->getID()) return static_cast<int>(i);
    return -2;
}

static std::string describe(size_t i) {
    Object* o = TheGameLogic->findObjectByID(g_ids[i]);
    if (!o) return num(i) + ":gone";
    std::string s = num(i) + ":" + o->getTemplate()->getName().str() + "," + o->getTeam()->getName().str() + "," +
                    c3(*o->getPosition()) + "," + fx(o->getOrientation()) + "," +
                    num(index_of(o->getContainedBy())) + "," + num(o->isDisabledByType(DISABLED_HELD) ? 1 : 0) + ",";
    ContainModuleInterface* contain = o->getContain();
    if (!contain) {
        s += "-";
    } else {
        s += "[";
        const ContainedItemsList* items = contain->getContainedItemsList();
        if (items)
            for (Object* item : *items) s += num(index_of(item)) + ".";
        s += "]";
    }
    AIUpdateInterface* ai = o->getAIUpdateInterface();
    if (!ai) return s + ",-";
    s += "," + num(ai->getCurrentStateID()) + "," + c3(*ai->getGoalPosition()) + "," +
         num(static_cast<int>(ai->getLastCommandSource())) + "," +
         num(static_cast<int>(ai->*access_member(RfSetTag())));
    static const NameKeyType key = NAMEKEY("DeliverPayloadAIUpdate");
    if (DeliverPayloadAIUpdate* dp = static_cast<DeliverPayloadAIUpdate*>(o->findUpdateModule(key)))
        s += "," + c3(*dp->getMoveToPos()) + "," + c3(*dp->getTargetPos());
    return s;
}

static std::string escaped(const std::string& s) {
    std::string out;
    for (char c : s) {
        if (c == '\n') out += "\\n";
        else out += c;
    }
    return out;
}

static const char* kRiders[5] = {"RfInf", "RfBig", "RfVeh", "RfRock", "RfCrate"};
static const char* kCarriers[5] = {"RfTruck", "RfSmall", "RfBare", "RfPlane", "RfPlaneBare"};

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    RfTerrain* terrain = new RfTerrain;
    TheTerrainLogic = terrain;
    const std::string locomotors = locomotor("RfFoot", "GROUND", "TWO_LEGS", 30) +
                                   locomotor("RfSlow", "GROUND", "TWO_LEGS", 12) +
                                   locomotor("RfWheel", "GROUND", "FOUR_WHEELS", 90) +
                                   locomotor("RfFly", "AIR", "HOVER", 120);
    const std::string objects = objects_ini();
    w.load_ini(locomotors);
    w.load_ini(objects);

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"locomotors\":\"%s\",\n\"objects\":\"%s\",\n\"vectors\":[\n",
                 escaped(locomotors).c_str(), escaped(objects).c_str());
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };

    static const char* kWays[6] = {"WP1", "WP2", "WP3", "WP4", "WP5", "WP6"};
    float wx[6], wy[6];
    for (int i = 0; i < 6; ++i) {
        wx[i] = 100.0f + static_cast<float>(pick(700)) + static_cast<float>(pick(64)) * 0.015625f + 0.1f;
        wy[i] = 100.0f + static_cast<float>(pick(700)) + 0.3f;
        // WP6 lies over WP1: an origin there needs no move to the destination.
        if (i == 5) {
            wx[i] = wx[0];
            wy[i] = wy[0];
        }
        // WP4 shares only its x with WP2, WP5 only its y with WP3.
        if (i == 3) wx[i] = wx[1];
        if (i == 4) wy[i] = wy[2];
        const float z = static_cast<float>(i) * 1.5f;
        terrain->addPoint(i + 1, kWays[i], wx[i], wy[i], z);
        line("way " + num(i + 1) + " " + kWays[i] + " " + fx(wx[i]) + " " + fx(wy[i]) + " " + fx(z));
    }

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;
    static const char* kPlayers[2] = {"Neutral", "Alpha"};
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 2;
    for (int i = 0; i < 2; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(RfPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    ThePlayerList->getNthPlayer(1)->setPlayerType(PLAYER_HUMAN, FALSE);
    TheScriptEngine->reset();

    const int kTeamCount = 48;
    std::vector<std::string> names;
    for (int t = 0; t < kTeamCount; ++t) {
        const std::string name = "Rf" + num(t);
        names.push_back(name);
        const std::string transport = pick(7) < 5 ? kCarriers[pick(5)] : (pick(2) ? "" : "NoSuchThing");
        const bool exit = pick(2) != 0;
        const bool full = pick(3) == 0;
        // Loading riders that are already inside something is not a case the reference
        // supports, so a team that starts full is not a singleton.
        const bool singleton = !full && pick(4) == 0;
        const std::string origin = pick(5) == 0 ? "" : kWays[pick(6)];
        Dict d;
        d.setAsciiString(TheKey_teamName, name.c_str());
        d.setAsciiString(TheKey_teamOwner, "Alpha");
        d.setBool(TheKey_teamIsSingleton, singleton);
        d.setAsciiString(TheKey_teamTransport, transport.c_str());
        d.setBool(TheKey_teamTransportsExit, exit);
        d.setBool(TheKey_teamStartsFull, full);
        d.setAsciiString(TheKey_teamReinforcementOrigin, origin.c_str());
        std::string text = "team " + name + " Alpha " + num(singleton) + " " + (transport.empty() ? "-" : transport) +
                           " " + num(exit) + " " + num(full) + " " + (origin.empty() ? "-" : origin);
        const int kinds = 1 + pick(4);
        const NameKeyType types[4] = {TheKey_teamUnitType1, TheKey_teamUnitType2, TheKey_teamUnitType3,
                                      TheKey_teamUnitType4};
        const NameKeyType mins[4] = {TheKey_teamUnitMinCount1, TheKey_teamUnitMinCount2, TheKey_teamUnitMinCount3,
                                     TheKey_teamUnitMinCount4};
        const NameKeyType maxs[4] = {TheKey_teamUnitMaxCount1, TheKey_teamUnitMaxCount2, TheKey_teamUnitMaxCount3,
                                     TheKey_teamUnitMaxCount4};
        for (int k = 0; k < kinds; ++k) {
            std::string type = kRiders[pick(5)];
            // Now and then a carrier among the units, or a name with no template.
            if (full && k == 0 && pick(3) != 0) type = kCarriers[pick(3)];
            else if (pick(8) == 0) type = pick(3) == 0 ? "NoSuchThing" : kCarriers[pick(3)];
            const int count = pick(7);
            d.setAsciiString(types[k], type.c_str());
            d.setInt(mins[k], 0);
            d.setInt(maxs[k], count);
            text += " " + type + " " + num(count);
        }
        TheTeamFactory->initTeam(name.c_str(), "Alpha", singleton, &d);
        line(text);
    }
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));

    for (int step = 0; step < 90; ++step) {
        std::string team = step < kTeamCount ? names[step] : names[pick(kTeamCount)];
        std::string way = kWays[pick(5)];
        if (pick(25) == 0) way = "Nowhere";
        if (step >= kTeamCount && pick(20) == 0) team = "Nobody";
        ScriptAction* a = newInstance(ScriptAction)(ScriptAction::CREATE_REINFORCEMENT_TEAM);
        a->getParameter(0)->friend_setString(team.c_str());
        a->getParameter(1)->friend_setString(way.c_str());
        const ObjectID before = TheGameLogic->getObjectIDCounter();
        TheScriptActions->executeAction(a);
        deleteInstance(a);
        for (ObjectID id = before; id < TheGameLogic->getObjectIDCounter(); id = static_cast<ObjectID>(id + 1))
            g_ids.push_back(id);
        std::string states = "act " + team + " " + way + " =";
        for (size_t i = g_ids.size(); i-- > 0 && g_ids[i] >= before;) {}
        for (size_t i = 0; i < g_ids.size(); ++i)
            if (g_ids[i] >= before) states += " " + describe(i);
        states += " |";
        TeamPrototype* proto = TheTeamFactory->findTeamPrototype(team.c_str());
        if (proto) {
            for (DLINK_ITERATOR<Team> it = proto->iterate_TeamInstanceList(); !it.done(); it.advance()) {
                states += " [" + num(it.cur()->isActive() ? 1 : 0) + ":";
                for (DLINK_ITERATOR<Object> m = it.cur()->iterate_TeamMemberList(); !m.done(); m.advance())
                    states += num(index_of(m.cur())) + ".";
                states += "]";
                // A singleton's earlier members are ordered again.
                if (proto->getIsSingleton())
                    for (DLINK_ITERATOR<Object> m = it.cur()->iterate_TeamMemberList(); !m.done(); m.advance())
                        if (m.cur()->getID() < before) states += " " + describe(index_of(m.cur()));
            }
        }
        line(states);
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
