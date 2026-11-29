// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the script map reveals (PKT-431): the unmodified reference
// ScriptActions::executeAction of the eight reveal and shroud actions over a real
// PartitionManager, then every cell's shroud levels.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_shroud.cpp -o <bin>
//   (also with --opt O0 and with --opt O2 --sanitize)
//   <bin> docs/golden_vectors/SCRIPT_SHROUD.json
//
// The map is 10 by 10 cells of 100; players 1 and 3 are human. One vector per line:
//   way <name> <x> <y>                                 (float bits)
//   <action> <player> <waypoint> <radius bits> <look name> = <changes>
// <changes> lists the cells whose levels the action changed, as
// `cell.player:currentShroud/activeShroud`. `-` is no operand and no change.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "Common/Team.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/ScriptActions.h"
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"

#include <cstdio>
#include <cstring>
#include <string>

using oracle_wp51::World;

struct ScPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<ScPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(ScPlayerNameTag);
struct ShTypeTag { using type = PlayerType Player::*; };
template struct MemberAccess<ShTypeTag, &Player::m_playerType>;
PlayerType Player::* access_member(ShTypeTag);
struct PsCellsTag { using type = PartitionCell* PartitionManager::*; };
template struct MemberAccess<PsCellsTag, &PartitionManager::m_cells>;
inline PartitionCell* PartitionManager::* access_member(PsCellsTag);
struct PsLevelTag { using type = ShroudLevel (PartitionCell::*)[MAX_PLAYER_COUNT]; };
template struct MemberAccess<PsLevelTag, &PartitionCell::m_shroudLevel>;
inline ShroudLevel (PartitionCell::* access_member(PsLevelTag))[MAX_PLAYER_COUNT];

static uint32_t g_state = 0x5c10d5edu;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string num(long long v) { return std::to_string(v); }
static std::string bits(float f) {
    uint32_t u;
    std::memcpy(&u, &f, 4);
    return std::to_string(u);
}

class ShroudTerrain : public oracle_wp51::OracleTerrainLogic {
public:
    void addPoint(int id, const char* name, float x, float y) {
        Coord3D loc = {x, y, 0.0f};
        Waypoint* way = newInstance(Waypoint)(static_cast<WaypointID>(id), name, &loc, "", "", "", false);
        way->setNext(m_waypointListHead);
        m_waypointListHead = way;
    }
};

static const int kPlayerCount = 4;
static const int kCells = 100;
static int g_levels[kCells][kPlayerCount][2];

static std::string changes() {
    PartitionCell* cells = ThePartitionManager->*access_member(PsCellsTag());
    std::string out;
    for (int i = 0; i < kCells; ++i) {
        for (int p = 0; p < kPlayerCount; ++p) {
            const ShroudLevel& l = (cells[i].*access_member(PsLevelTag()))[p];
            if (l.m_currentShroud != g_levels[i][p][0] || l.m_activeShroudLevel != g_levels[i][p][1]) {
                g_levels[i][p][0] = l.m_currentShroud;
                g_levels[i][p][1] = l.m_activeShroudLevel;
                if (!out.empty()) out += ',';
                out += num(i) + "." + num(p) + ":" + num(l.m_currentShroud) + "/" +
                       num(l.m_activeShroudLevel);
            }
        }
    }
    return out.empty() ? "-" : out;
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    ShroudTerrain* terrain = new ShroudTerrain;
    TheTerrainLogic = terrain;
    terrain->extent.lo = {0.0f, 0.0f, 0.0f};
    terrain->extent.hi = {1000.0f, 1000.0f, 100.0f};
    TheWritableGlobalData->m_partitionCellSize = 100.0f;
    ThePartitionManager->reset();
    ThePartitionManager->init();
    if (ThePartitionManager->getCellCountX() * ThePartitionManager->getCellCountY() != kCells) return 3;

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"vectors\":[\n");
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };

    struct Point { const char* name; float x, y; };
    static const Point kPoints[5] = {{"WP1", 500.0f, 500.0f},
                                     {"WP2", 37.5f, 962.25f},
                                     {"WP3", 100.0f, 200.0f},
                                     {"WP4", 1100.0f, 450.0f},
                                     {"WP5", -250.0f, -250.0f}};
    for (int i = 0; i < 5; ++i) {
        terrain->addPoint(i + 1, kPoints[i].name, kPoints[i].x, kPoints[i].y);
        line(std::string("way ") + kPoints[i].name + " " + bits(kPoints[i].x) + " " + bits(kPoints[i].y));
    }

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;
    static const char* kPlayers[kPlayerCount] = {"", "Alpha", "Bravo", "Charlie"};
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = kPlayerCount;
    for (int i = 0; i < kPlayerCount; ++i) {
        Player* p = ThePlayerList->getNthPlayer(i);
        p->*access_member(ScPlayerNameTag()) = NAMEKEY(kPlayers[i]);
        p->*access_member(ShTypeTag()) = (i == 1 || i == 3) ? PLAYER_HUMAN : PLAYER_COMPUTER;
    }
    TheScriptEngine->reset();
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));
    changes();

    struct Act { ScriptAction::ScriptActionType type; const char* name; };
    static const Act kActs[8] = {
        {ScriptAction::MAP_REVEAL_AT_WAYPOINT, "reveal"},
        {ScriptAction::MAP_SHROUD_AT_WAYPOINT, "shroud"},
        {ScriptAction::MAP_REVEAL_ALL, "all"},
        {ScriptAction::MAP_SHROUD_ALL, "shroudall"},
        {ScriptAction::MAP_REVEAL_ALL_PERM, "perm"},
        {ScriptAction::MAP_REVEAL_ALL_UNDO_PERM, "unperm"},
        {ScriptAction::MAP_REVEAL_PERMANENTLY_AT_WAYPOINT, "look"},
        {ScriptAction::MAP_UNDO_REVEAL_PERMANENTLY_AT_WAYPOINT, "unlook"},
    };
    static const char* kWho[5] = {"", "Alpha", "Bravo", "Charlie", "Nobody"};
    static const char* kWay[6] = {"WP1", "WP2", "WP3", "WP4", "WP5", "Nowhere"};
    static const char* kLook[4] = {"L1", "L2", "L3", "L4"};
    static const float kRadius[7] = {0.0f, 50.0f, 100.0f, 149.5f, 260.0f, 420.0f, 1500.0f};

    for (int step = 0; step < 450; ++step) {
        if (step % 12 == 11) {
            // A fresh map, so that there is shroud to reveal. Looks are undone first.
            for (const char* name : kLook) {
                ScriptAction* a = newInstance(ScriptAction)(
                    ScriptAction::MAP_UNDO_REVEAL_PERMANENTLY_AT_WAYPOINT);
                a->getParameter(0)->friend_setString(name);
                TheScriptActions->executeAction(a);
                deleteInstance(a);
                line(std::string("unlook - - 0 ") + name + " = " + changes());
            }
            ThePartitionManager->reset();
            ThePartitionManager->init();
            std::memset(g_levels, 0, sizeof(g_levels));
            line("reset = " + changes());
        }
        // The shrouds and reveals of a spot and the permanent looks come more often.
        static const int kMix[14] = {0, 0, 0, 1, 1, 2, 3, 4, 5, 6, 6, 6, 7, 7};
        const int k = kMix[pick(14)];
        const char* who = kWho[pick(pick(8) == 0 ? 5 : 4)];
        const char* way = kWay[pick(pick(10) == 0 ? 6 : 5)];
        const float radius = kRadius[pick(7)];
        const char* look = kLook[pick(4)];
        ScriptAction* a = newInstance(ScriptAction)(kActs[k].type);
        std::string words;
        if (k == 0 || k == 1) {
            a->getParameter(0)->friend_setString(way);
            a->getParameter(1)->friend_setReal(radius);
            a->getParameter(2)->friend_setString(who);
            words = std::string(*who ? who : "-") + " " + way + " " + bits(radius) + " -";
        } else if (k <= 5) {
            a->getParameter(0)->friend_setString(who);
            words = std::string(*who ? who : "-") + " - 0 -";
        } else if (k == 6) {
            a->getParameter(0)->friend_setString(way);
            a->getParameter(1)->friend_setReal(radius);
            a->getParameter(2)->friend_setString(who);
            a->getParameter(3)->friend_setString(look);
            words = std::string(*who ? who : "-") + " " + way + " " + bits(radius) + " " + look;
        } else {
            a->getParameter(0)->friend_setString(look);
            words = std::string("- - 0 ") + look;
        }
        TheScriptActions->executeAction(a);
        deleteInstance(a);
        line(std::string(kActs[k].name) + " " + words + " = " + changes());
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
