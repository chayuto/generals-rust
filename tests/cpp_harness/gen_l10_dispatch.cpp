// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the L10 player commands, run through the unmodified
// `GameLogic::logicMessageDispatcher`: MSG_ENABLE_RETALIATION_MODE,
// MSG_DOZER_CANCEL_CONSTRUCT and the network messages that change nothing in the
// simulation, and the retaliation of `ActiveBody::attemptDamage` that the mode turns
// on, over real objects with real AI modules and the real partition.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_l10_dispatch.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/L10_Dispatch.json
//
// `aiDoCommand` is replaced (in each unit's vtable) by a recorder, so every unit
// stays idle and each order is seen with its parameters.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/ActionManager.h"
#include "Common/MessageStream.h"
#include "Common/Money.h"
#include "Common/Player.h"
#include "Common/Recorder.h"
#include "GameLogic/AI.h"
#include "GameLogic/AIPathfind.h"
#include "GameLogic/Damage.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <sstream>
#include <string>
#include <vector>

struct GameModeTag { using type = GameMode GameLogic::*; };
template struct MemberAccess<GameModeTag, &GameLogic::m_gameMode>;
GameModeTag::type access_member(GameModeTag);

struct NextGroupTag { using type = UnsignedInt AI::*; };
template struct MemberAccess<NextGroupTag, &AI::m_nextGroupID>;
NextGroupTag::type access_member(NextGroupTag);

struct L10PlayerTypeTag { using type = PlayerType Player::*; };
template struct MemberAccess<L10PlayerTypeTag, &Player::m_playerType>;
L10PlayerTypeTag::type access_member(L10PlayerTypeTag);

static uint32_t g_state = 0x10101010u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}

static std::string num(long long v) { return std::to_string(v); }

static std::vector<ObjectID> g_ids;
static std::vector<std::string> g_orders;

static int who(const Object* o) {
    if (!o) return -1;
    for (size_t i = 0; i < g_ids.size(); ++i)
        if (g_ids[i] == o->getID()) return static_cast<int>(i);
    return -2;
}

struct ObjectAccess : public AIUpdateInterface { Object* owner() { return getObject(); } };

static void record_command(AICommandInterface* iface, const AICommandParms* p) {
    AIUpdateInterface* self = static_cast<AIUpdateInterface*>(iface);
    char pos[64];
    std::snprintf(pos, sizeof pos, "%08x.%08x.%08x", oracle::fbits(p->m_pos.x),
                  oracle::fbits(p->m_pos.y), oracle::fbits(p->m_pos.z));
    g_orders.push_back(num(who(static_cast<ObjectAccess*>(self)->owner())) + "," + num(static_cast<int>(p->m_cmd)) +
                       "," + num(static_cast<int>(p->m_cmdSource)) + "," + pos + "," + num(who(p->m_obj)) + "," +
                       num(p->m_intValue));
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

static const char* const kNames[] = {"L_Inf", "L_Tank", "L_Drone", "L_Calm", "L_Gunpost",
                                     "L_House", "L_Unarmed", "L_Plane", "L_Hut"};
const int kKinds = 9;

static std::string object_ini(const char* name, const char* kind_of, int radius, int cost, bool ai, bool armed) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = " << radius << "\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
      << "  BuildCost = " << cost << "\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\n";
    if (ai) s << "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n";
    if (armed) s << "  WeaponSet\n    Conditions = None\n    Weapon = PRIMARY L_Gun\n  End\n";
    s << "End\n";
    return s.str();
}

static std::string weapons_ini() {
    return "Weapon L_Gun\n  PrimaryDamage = 10\n  AttackRange = 90\n  DelayBetweenShots = 500\nEnd\n";
}

static std::string objects_ini() {
    return object_ini("L_Inf", "PRELOAD SELECTABLE INFANTRY CAN_ATTACK", 5, 225, true, true) +
           object_ini("L_Tank", "PRELOAD SELECTABLE VEHICLE CAN_ATTACK", 14, 800, true, true) +
           object_ini("L_Drone", "PRELOAD SELECTABLE VEHICLE CAN_ATTACK DRONE", 4, 100, true, true) +
           object_ini("L_Calm", "PRELOAD SELECTABLE VEHICLE CAN_ATTACK CANNOT_RETALIATE", 9, 333, true, true) +
           object_ini("L_Gunpost", "PRELOAD SELECTABLE STRUCTURE IMMOBILE CAN_ATTACK", 18, 1001, true, true) +
           object_ini("L_House", "PRELOAD SELECTABLE STRUCTURE IMMOBILE", 30, 2000, false, false) +
           object_ini("L_Unarmed", "PRELOAD SELECTABLE INFANTRY", 5, 75, true, false) +
           object_ini("L_Plane", "PRELOAD SELECTABLE VEHICLE AIRCRAFT CAN_ATTACK", 11, 1200, true, true) +
           object_ini("L_Hut", "PRELOAD SELECTABLE STRUCTURE", 12, 457, false, false);
}

static std::string state(const char* tag) {
    std::string s = std::string(tag) + " g=" + num(TheAI->*access_member(NextGroupTag()));
    for (int p = 1; p <= 2; ++p) {
        Player* player = ThePlayerList->getNthPlayer(p);
        s += " p=" + num(player->isLogicalRetaliationModeEnabled() ? 1 : 0) + "," +
             num(player->getMoney()->countMoney());
    }
    s += " h=";
    for (ObjectID id : g_ids) {
        Object* o = TheGameLogic->findObjectByID(id);
        if (!o) { s += "x;"; continue; }
        s += num(static_cast<int>(o->getBodyModule()->getHealth())) + (o->isEffectivelyDead() ? "d" : "") + ";";
    }
    s += " o=";
    for (const std::string& order : g_orders) s += order + ";";
    g_orders.clear();
    return s;
}

static void send(GameMessage* m) {
    TheGameLogic->logicMessageDispatcher(m, nullptr);
    deleteInstance(m);
}

static GameMessage* message(int type, int player) {
    GameMessage* m = newInstance(GameMessage)(static_cast<GameMessage::Type>(type));
    m->friend_setPlayerIndex(player);
    return m;
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    oracle_wp51::World w;
    TheActionManager = NEW ActionManager;
    w.load_ini(weapons_ini());
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    TheGameLogic->*access_member(GameModeTag()) = GAME_SKIRMISH;
    // The dispatcher only asks the recorder whether it plays back: all zero says no.
    alignas(16) static unsigned char recorder[sizeof(RecorderClass)];
    TheRecorder = reinterpret_cast<RecorderClass*>(recorder);
    TAiData* data = const_cast<TAiData*>(TheAI->getAiData());
    data->m_retaliateFriendsRadius = 120.0f;
    data->m_maxRetaliateDistance = 210.0f;
    data->m_enableRepulsors = FALSE;

    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) {
            if (c == '\n') escaped += "\\n";
            else escaped += c;
        }
        return escaped;
    };

    std::string out = "{\n\"weapons\":\"" + escape(weapons_ini()) + "\",\"objects\":\"" + escape(objects_ini()) +
                      "\",\"vectors\":[\n";
    const int kScenarios = 90;
    const int kSteps = 40;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        for (ObjectID id : g_ids)
            if (Object* o = TheGameLogic->findObjectByID(id)) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
        g_ids.clear();
        g_orders.clear();

        std::string setup;
        for (int p = 1; p <= 2; ++p) {
            Player* player = ThePlayerList->getNthPlayer(p);
            const int human = pick(5) != 0;
            const int on = pick(3) != 0;
            player->*access_member(L10PlayerTypeTag()) = human ? PLAYER_HUMAN : PLAYER_COMPUTER;
            player->setLogicalRetaliationModeEnabled(on);
            player->getMoney()->withdraw(player->getMoney()->countMoney());
            setup += "player " + num(human) + " " + num(on) + ";";
        }
        const int count = 8 + static_cast<int>(pick(9));
        for (int i = 0; i < count; ++i) {
            const int kind = static_cast<int>(pick(kKinds));
            const int team = static_cast<int>(pick(2));
            // A coarse grid: several units share a partition cell.
            const int x = 300 + static_cast<int>(pick(50)) * 6;
            const int y = 300 + static_cast<int>(pick(50)) * 6;
            Object* o = w.spawn_object(kNames[kind], team ? w.team_b : w.team_a);
            if (!o) { std::fprintf(stderr, "spawn %s failed\n", kNames[kind]); return 1; }
            Coord3D pos;
            pos.set(static_cast<float>(x), static_cast<float>(y), 0.0f);
            o->setPosition(&pos);
            g_ids.push_back(o->getID());
            if (AIUpdateInterface* ai = o->getAI()) hook_orders(ai);
            int status = 0;
            if (kind == 7 && pick(2)) status |= 1;
            if (pick(9) == 0) status |= 2;
            if (pick(2) == 0) status |= 4;
            if (pick(12) == 0) status |= 8;
            if (kind == 4 || kind == 5 || kind == 8 ? pick(2) == 0 : pick(20) == 0) status |= 16;
            if (pick(5) == 0) status |= 32;
            if (status & 1) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_AIRBORNE_TARGET));
            if (status & 2) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_STEALTHED));
            if (status & 4) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_DETECTED));
            if (status & 8) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_IS_USING_ABILITY));
            if (status & 16) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNDER_CONSTRUCTION));
            if (status & 32) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_RECONSTRUCTING));
            setup += "unit " + num(kind) + " " + num(team) + " " + num(x) + " " + num(y) + " " + num(status) + ";";
        }
        ThePartitionManager->update();
        g_orders.clear();

        out += std::string(scenario ? ",\n" : "") + "{\"setup\":\"" + setup + "\",\"next_group\":" +
               num(TheAI->*access_member(NextGroupTag())) + ",\"steps\":[";
        for (int step = 0; step < kSteps; ++step) {
            const uint32_t what = pick(100);
            std::string op;
            if (what < 8) {

                const int player = 1 + static_cast<int>(pick(2));
                const int on = static_cast<int>(pick(2));
                GameMessage* m = message(GameMessage::MSG_ENABLE_RETALIATION_MODE, player);
                m->appendBooleanArgument(on);
                send(m);
                op = "retaliate " + num(player) + " " + num(on);
            } else if (what < 30) {
                const int index = static_cast<int>(pick(count));
                int player = 1 + static_cast<int>(pick(2));
                Object* o = TheGameLogic->findObjectByID(g_ids[index]);
                if (o && pick(5) != 0) player = o->getControllingPlayer()->getPlayerIndex();
                GameMessage* sel = message(GameMessage::MSG_CREATE_SELECTED_GROUP, player);
                sel->appendBooleanArgument(TRUE);
                sel->appendObjectIDArgument(g_ids[index]);
                send(sel);
                send(message(GameMessage::MSG_DOZER_CANCEL_CONSTRUCT, player));
                op = "cancel " + num(player) + " " + num(index);
            } else if (what < 40) {
                static const int kQuiet[] = {1005, 1036, 1058, 1080, 1081, 1082, 1083, 1084, 1085, 1088, 1092};
                const int type = kQuiet[pick(11)];
                // Players 3 to 15 are not in the game but have a `Player`, so the
                // dispatcher still makes a group; -1 and 16 on have none.
                static const int kStray[] = {-1, 3, 9, 15, 16, 40};
                const int player = pick(3) == 0 ? kStray[pick(6)] : 1 + static_cast<int>(pick(2));
                send(message(type, player));
                op = "quiet " + num(player) + " " + num(type);
            } else {
                const int victim = static_cast<int>(pick(count));
                const int source = pick(15) == 0 ? -1 : static_cast<int>(pick(count));
                if (Object* o = TheGameLogic->findObjectByID(g_ids[victim])) {
                    DamageInfo info;
                    info.in.m_sourceID = source < 0 ? INVALID_ID : g_ids[source];
                    info.in.m_damageType = DAMAGE_EXPLOSION;
                    info.in.m_deathType = DEATH_NORMAL;
                    info.in.m_amount = 1.0f;
                    o->attemptDamage(&info);
                }
                op = "damage " + num(victim) + " " + num(source);
            }
            out += std::string(step ? "," : "") + "\"" + state(op.c_str()) + "\"";
        }
        out += "]}";
    }
    out += "\n]\n}\n";
    oracle::write_file_atomic(argv[1], out);
    std::fflush(nullptr);
    _exit(0);
}
