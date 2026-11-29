// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for `Player::update` of the unmodified reference in a small real
// world: the end of a power sabotage and the brown-out it applies, the academy
// statistics poll, the retaliation mode message of the local player and the
// income bucket. Each vector is one script of operations on three players, the
// neutral one, an American one and one of a side the academy does not know; after
// every operation `update` runs for all three in order.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_player_update.cpp -o /tmp/gen
//   (also with --opt O0 and with --opt O2 --sanitize)
//   /tmp/gen docs/golden_vectors/PlayerUpdate.json
//
// Not covered: the computer player and the teams' generic scripts, which `update`
// runs first.

#include "oracle_wp51_world.h"

#include "Common/AcademyStats.h"
#include "Common/Energy.h"
#include "Common/MessageStream.h"
#include "Common/Money.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "Common/ThingFactory.h"
#include "Common/ThingTemplate.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Object.h"

#include <cstdio>
#include <sstream>
#include <string>
#include <vector>

#define PEEK(Tag, Class, Type, member)                       \
    struct Tag { using type = Type Class::*; };              \
    template struct MemberAccess<Tag, &Class::member>;       \
    inline Type Class::* access_member(Tag);

PEEK(URadarTag, Player, Int, m_radarCount)
PEEK(UOffTag, Player, Bool, m_radarDisabled)
PEEK(UAiTag, Player, AIPlayer*, m_ai)
PEEK(ULocalTag, PlayerList, Player*, m_local)

static uint32_t g_state = 0x0b50137eu;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}

struct Kind {
    const char* name;
    const char* kinds;
    int energy;
    bool tunnel;
};

static const Kind kKinds[] = {
    {"G_Supply", "STRUCTURE FS_SUPPLY_CENTER", 0, false},
    {"G_Dozer", "VEHICLE DOZER", 0, false},
    {"G_Truck", "VEHICLE HARVESTER", 0, false},
    {"G_Tank", "VEHICLE POWERED", 0, false},
    {"G_Hero", "INFANTRY HERO", 0, false},
    {"G_Strategy", "STRUCTURE FS_STRATEGY_CENTER", 0, false},
    {"G_Barracks", "STRUCTURE FS_BARRACKS", 0, false},
    {"G_Factory", "STRUCTURE FS_WARFACTORY", 0, false},
    {"G_Tech", "STRUCTURE FS_ADVANCED_TECH", 0, false},
    {"G_Market", "STRUCTURE FS_BLACK_MARKET", 0, false},
    {"G_Drop", "STRUCTURE FS_SUPPLY_DROPZONE", 0, false},
    {"G_Hacker", "INFANTRY MONEY_HACKER", 0, false},
    {"G_Spy", "VEHICLE DISGUISER", 0, false},
    {"G_Tunnel", "STRUCTURE", 0, true},
    {"G_Plant", "STRUCTURE", 10, false},
    {"G_Eater", "STRUCTURE POWERED", -15, false},
};
static const int kKindCount = static_cast<int>(sizeof(kKinds) / sizeof(kKinds[0]));

static std::string objects_ini() {
    std::string s;
    for (const Kind& k : kKinds) {
        s += std::string("Object ") + k.name + "\n  KindOf = " + k.kinds +
             "\n  BuildCost = 100\n  EnergyProduction = " + std::to_string(k.energy) +
             "\n  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n"
             "    InitialHealth = 100.0\n  End\n" +
             (k.tunnel ? "  Behavior = TunnelContain ModuleTag_Tunnel\n    TimeForFullHeal = 5000\n"
                         "  End\n"
                       : "") +
             "End\n";
    }
    return s;
}

static const char* const kTemplateIni =
    "PlayerTemplate FactionAmerica\n  Side = America\n  BaseSide = USA\n"
    "  PlayableSide = Yes\nEnd\n"
    "PlayerTemplate FactionCivilian\n  Side = Civilian\n  BaseSide = Civilian\nEnd\n";

static std::string escaped(const std::string& text) {
    std::string out;
    for (char c : text) {
        if (c == '\n') out += "\\n";
        else out += c;
    }
    return out;
}

static std::string hex(const std::vector<uint8_t>& bytes) {
    std::string out;
    char buf[3];
    for (uint8_t b : bytes) {
        std::snprintf(buf, sizeof(buf), "%02x", b);
        out += buf;
    }
    return out;
}

struct Trial {
    std::vector<Team*> teams;  // the default teams of players 1 and 2
    std::vector<Object*> objects;  // nullptr once destroyed
    std::string academy[3];
};

// The messages `update` posted, "type:player:value;", taking them off the stream.
static std::string take_messages(int* player, int* value) {
    std::ostringstream out;
    *player = -1;
    while (GameMessage* msg = TheMessageStream->getFirstMessage()) {
        if (msg->getArgumentCount() != 1) {
            std::fprintf(stderr, "argument count\n");
            std::exit(1);
        }
        *player = msg->getPlayerIndex();
        *value = msg->getArgument(0)->boolean ? 1 : 0;
        out << static_cast<int>(msg->getType()) << ':' << *player << ':' << *value << ';';
        TheMessageStream->removeMessage(msg);
        deleteInstance(msg);
    }
    return out.str();
}

// The academy statistics are written as their `XferSave` bytes, "=" when they are
// the bytes of the row before.
static std::string row(Trial& s, const std::string& messages) {
    std::ostringstream out;
    for (int p = 1; p < 3; ++p) {
        Player* player = ThePlayerList->getNthPlayer(p);
        Energy* e = player->getEnergy();
        oracle::MemoryXfer xfer(XFER_SAVE);
        xfer.open("academy");
        xfer.xferSnapshot(player->getAcademyStats());
        out << player->*access_member(URadarTag()) << ','
            << (player->*access_member(UOffTag()) ? 1 : 0) << ' ' << e->getProduction() << ','
            << e->getConsumption() << ',' << e->getPowerSabotagedTillFrame() << ' '
            << player->getMoney()->countMoney() << ',' << player->getMoney()->getCashPerMinute()
            << ' ' << (player->isLogicalRetaliationModeEnabled() ? 1 : 0) << ' ';
        const std::string academy = hex(xfer.bytes);
        out << (academy == s.academy[p] ? "=" : academy) << '|';
        s.academy[p] = academy;
    }
    for (size_t i = 0; i < s.objects.size(); ++i) {
        Object* o = s.objects[i];
        if (!o) continue;
        out << i << ' ' << (o->isDisabledByType(DISABLED_UNDERPOWERED) ? 1 : 0) << ';';
    }
    out << '|' << messages;
    return out.str();
}

static void reset_players() {
    std::vector<Object*> all;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) all.push_back(o);
    for (Object* o : all) TheGameLogic->destroyObject(o);
    TheGameLogic->processDestroyList();
    if (TheGameLogic->getFirstObject()) {
        std::fprintf(stderr, "objects left over\n");
        std::exit(1);
    }
    for (int p = 0; p < 3; ++p) {
        Player* player = ThePlayerList->getNthPlayer(p);
        player->getEnergy()->init(player);
        player->*access_member(URadarTag()) = 0;
        player->*access_member(UOffTag()) = FALSE;
        player->getMoney()->init();
        player->getMoney()->setPlayerIndex(p);
        player->setLogicalRetaliationModeEnabled(FALSE);
        if (player->*access_member(UAiTag())) {
            std::fprintf(stderr, "a computer player\n");
            std::exit(1);
        }
    }
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_player_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    w.load_ini(kTemplateIni);
    w.load_ini(objects_ini());
    TheThingFactory->postProcessLoad();
    w.init_with_neutral_player("FactionAmerica", "FactionCivilian");

    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    const int kTotal = 80;
    std::fprintf(out, "{\"vector_count\":%d,\n\"source_sha256\":{", kTotal);
    const char* const kSources[] = {
        "GeneralsMD/Code/GameEngine/Source/Common/RTS/Player.cpp",
        "Core/GameEngine/Source/Common/RTS/AcademyStats.cpp",
        "GeneralsMD/Code/GameEngine/Source/Common/RTS/Energy.cpp",
        "GeneralsMD/Code/GameEngine/Source/Common/RTS/Money.cpp"};
    for (int i = 0; i < 4; ++i) {
        const std::string path = std::string("vendor/GeneralsX/") + kSources[i];
        std::fprintf(out, "%s\"%s\":\"%s\"", i ? "," : "", kSources[i],
                     oracle::sha256_file(path.c_str()).c_str());
    }
    std::fprintf(out, "},\n\"objects\":\"%s\",\n\"vectors\":[", escaped(objects_ini()).c_str());

    // The thresholds of the barracks, war factory and tech structure advice.
    const UnsignedInt kBases[] = {1, 29, 30, 8999, 9000, 9001, 17999, 18001, 26999, 27001};

    for (int v = 0; v < kTotal; ++v) {
        reset_players();
        Trial s;
        s.teams.push_back(w.team_a);
        s.teams.push_back(w.team_b);

        const UnsignedInt base = kBases[v % 10];
        UnsignedInt frame = base;
        w.set_frame(frame);
        for (int p = 1; p < 3; ++p) {
            Player* player = ThePlayerList->getNthPlayer(p);
            player->getAcademyStats()->init(player);
        }
        int local = 0;
        Bool enabled = TRUE;
        int msg_player = -1;
        int msg_value = 0;

        std::ostringstream ops;
        std::ostringstream rows;
        // Operations "code,a,b,c,frame": 0 create (team, kind), 1 destroy (object),
        // 2 adjust power (team, delta, adding), 3 sabotage (team, frames),
        // 4 deposit (team, amount, tracked), 5 withdraw (team, amount), 6 local
        // player, 7 the client retaliation option, 8 a player's retaliation mode,
        // 9 the last message takes effect, 10 nothing.
        const int steps = 50;
        const int setup = v % 4 == 3 ? 0 : 3 + static_cast<int>(pick(14));
        for (int step = 0; step < setup + steps; ++step) {
            int code = 0;
            int a = static_cast<int>(pick(2));
            int b = 0;
            int c = 0;
            if (step >= setup) {
                const uint32_t advance = pick(12);
                if (advance < 5) frame += 1;
                else if (advance < 9) frame += 30 - frame % 30;
                else if (advance < 11) frame += 1 + pick(29);
                else frame += pick(4) == 0 ? 31 + pick(90) : 30 - frame % 30;
                static const int kCodes[] = {0, 0, 1, 2, 2, 3, 3, 4, 4, 5, 6, 6, 7, 8, 9, 9,
                                             10, 10, 10, 10};
                code = kCodes[pick(20)];
                w.set_frame(frame);
            }
            std::vector<int> live;
            for (size_t i = 0; i < s.objects.size(); ++i)
                if (s.objects[i]) live.push_back(static_cast<int>(i));
            if (code == 1 && live.empty()) code = 0;
            Player* player = s.teams[a]->getControllingPlayer();
            switch (code) {
                case 0: {
                    b = static_cast<int>(pick(kKindCount));
                    const ThingTemplate* tt = TheThingFactory->findTemplate(kKinds[b].name);
                    Object* o = TheThingFactory->newObject(tt, s.teams[a]);
                    s.objects.push_back(o);
                    break;
                }
                case 1:
                    a = live[pick(static_cast<uint32_t>(live.size()))];
                    TheGameLogic->destroyObject(s.objects[a]);
                    TheGameLogic->processDestroyList();
                    s.objects[a] = nullptr;
                    break;
                case 2:
                    b = static_cast<int>(pick(41)) - 20;
                    c = static_cast<int>(pick(2));
                    player->getEnergy()->adjustPower(b, c != 0);
                    break;
                case 3:
                    // `SabotagePowerPlantCrateCollide::executeCrateBehavior`.
                    b = static_cast<int>(pick(80));
                    player->getEnergy()->setPowerSabotagedTillFrame(frame + b);
                    player->onPowerBrownOutChange(TRUE);
                    break;
                case 4:
                    b = static_cast<int>(pick(1500));
                    c = pick(4) == 0 ? 0 : 1;
                    player->getMoney()->deposit(b, TRUE, c != 0);
                    break;
                case 5:
                    b = static_cast<int>(pick(1500));
                    player->getMoney()->withdraw(b);
                    break;
                case 6:
                    a = static_cast<int>(pick(3));
                    local = a;
                    break;
                case 7:
                    a = static_cast<int>(pick(2));
                    enabled = a != 0;
                    break;
                case 8:
                    b = static_cast<int>(pick(2));
                    player->setLogicalRetaliationModeEnabled(b != 0);
                    break;
                case 9:
                    if (msg_player < 0) {
                        code = 10;
                        break;
                    }
                    ThePlayerList->getNthPlayer(msg_player)->setLogicalRetaliationModeEnabled(
                        msg_value != 0);
                    msg_player = -1;
                    break;
                default:
                    break;
            }
            ThePlayerList->*access_member(ULocalTag()) = ThePlayerList->getNthPlayer(local);
            TheWritableGlobalData->m_clientRetaliationModeEnabled = enabled;
            ops << (step ? ";" : "") << code << ',' << a << ',' << b << ',' << c << ',' << frame;

            // Set-up steps build the world the first update sees.
            std::string messages;
            if (step >= setup) {
                for (int p = 0; p < 3; ++p) ThePlayerList->getNthPlayer(p)->update();
                int player_index = -1;
                int value = 0;
                messages = take_messages(&player_index, &value);
                if (player_index >= 0) {
                    msg_player = player_index;
                    msg_value = value;
                }
            }
            rows << (step ? "\n" : "") << row(s, messages);
        }

        std::fprintf(out, "%s\n{\"base\":%u,\"setup\":%d,\"ops\":\"%s\",\"rows\":\"%s\"}",
                     v ? "," : "", base, setup, ops.str().c_str(), escaped(rows.str()).c_str());
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    if (std::rename(tmp.c_str(), argv[1]) != 0) return 1;
    return 0;
}
