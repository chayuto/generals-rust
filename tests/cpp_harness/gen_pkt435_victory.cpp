// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for VictoryConditions (PKT-435), run on the unmodified reference
// library with real players, teams and objects. All data is synthetic.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_pkt435_victory.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-435.json
//
// Not covered: TheGameInfo slots, the beacon exception of Team::killTeam, and the
// client side of a defeat.

#include "oracle_wp51_world.h"

#include "Common/Money.h"
#include "Common/PlayerList.h"
#include "Common/Recorder.h"
#include "Common/Team.h"
#include "Common/WellKnownKeys.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"
#include "GameLogic/SidesList.h"
#include "GameLogic/VictoryConditions.h"
#include "GameNetwork/GameInfo.h"

#include <cstdarg>
#include <cstdio>
#include <string>
#include <vector>


static uint64_t g_state = 0x435043350435ull;
static uint32_t pick(uint32_t n) {
    return n ? static_cast<uint32_t>(oracle::splitmix64(g_state) % n) : 0;
}
static bool chance(uint32_t percent) {
    return pick(100) < percent;
}

static std::vector<std::string> g_rows;

static std::string fmt(const char* f, ...) {
    static char buf[4096];
    va_list args;
    va_start(args, f);
    std::vsnprintf(buf, sizeof(buf), f, args);
    va_end(args);
    return buf;
}

static void row(const std::string& s) {
    g_rows.push_back(s);
}

struct Kind {
    const char* name;
    const char* kinds;
    bool dies;
};

static const Kind kKinds[] = {
    {"VBuilding", "STRUCTURE MP_COUNT_FOR_VICTORY", true},
    {"VWall", "STRUCTURE", true},
    {"VTank", "VEHICLE", true},
    {"VShell", "PROJECTILE", true},
    {"VMine", "MINE", true},
    {"VField", "INERT", true},
    {"VTech", "STRUCTURE TECH_BUILDING MP_COUNT_FOR_VICTORY", true},
    {"VCorpse", "INFANTRY", false},
    {"VRuin", "STRUCTURE MP_COUNT_FOR_VICTORY", false},
    {"VCamp", "MP_COUNT_FOR_VICTORY", true},
};

static std::string fixture_ini() {
    std::string s;
    s += "PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n";
    s += "PlayerTemplate FactionAmerica\n  Side = America\nEnd\n";
    s += "PlayerTemplate FactionChina\n  Side = China\nEnd\n";
    s += "PlayerTemplate FactionObserver\n  Side = Observer\n  IsObserver = Yes\nEnd\n";
    for (const Kind& k : kKinds) {
        s += std::string("Object ") + k.name + "\n  KindOf = " + k.kinds +
             "\n  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
        if (k.dies) s += "  Behavior = DestroyDie ModuleTag_Die\n  End\n";
        s += "End\n";
    }
    return s;
}

struct Team_ {
    std::string name;
    int owner;
};

static std::vector<Team_> g_teams;
static std::vector<ObjectID> g_objects;
static int g_players = 0;

static Team* team_named(const std::string& name) {
    Team* t = TheTeamFactory->findTeam(name.c_str());
    if (!t) {
        std::fprintf(stderr, "no team %s\n", name.c_str());
        std::exit(2);
    }
    return t;
}

static std::string team_name_of(Object* o) {
    Team* t = o->getTeam();
    return t ? std::string(t->getName().str()) : std::string("-");
}

static void observe(bool multiplayer) {
    std::string s = "= p";
    for (int i = 0; i < g_players; ++i) {
        Player* p = ThePlayerList->getNthPlayer(i);
        Coord3D at = {50.0f, 50.0f, 0.0f};
        s += fmt(" %d%d%d%d:%u:%d", TheVictoryConditions->hasSinglePlayerBeenDefeated(p) ? 1 : 0,
                 TheVictoryConditions->hasAchievedVictory(p) ? 1 : 0,
                 TheVictoryConditions->hasBeenDefeated(p) ? 1 : 0, p->isPlayerDead() ? 1 : 0,
                 p->getMoney()->countMoney(),
                 static_cast<int>(ThePartitionManager->getShroudStatusForPlayer(i, &at)));
    }
    row(s);
    // The reference reads out of bounds for these two when nothing was cached.
    const int av = multiplayer ? (TheVictoryConditions->isLocalAlliedVictory() ? 1 : 0) : 0;
    const int ad = multiplayer ? (TheVictoryConditions->isLocalAlliedDefeat() ? 1 : 0) : 0;
    row(fmt("= local av=%d ad=%d ld=%d obs=%d end=%u", av, ad,
            TheVictoryConditions->isLocalDefeat() ? 1 : 0, TheVictoryConditions->amIObserver() ? 1 : 0,
            TheVictoryConditions->getEndFrame()));
    std::string o = "= o";
    for (ObjectID id : g_objects) {
        Object* obj = TheGameLogic->findObjectByID(id);
        if (!obj) {
            o += " -";
            continue;
        }
        const int held = obj->getContainedBy() ? 1 : 0;
        o += fmt(" %d%d%d:%s", obj->isEffectivelyDead() ? 1 : 0, obj->isDestroyed() ? 1 : 0, held,
                 team_name_of(obj).c_str());
    }
    row(o);
}

static void add_side(const std::string& name, const char* faction, bool human, bool local) {
    Dict d;
    d.setAsciiString(TheKey_playerName, name.c_str());
    d.setAsciiString(TheKey_playerFaction, faction);
    d.setBool(TheKey_playerIsHuman, human);
    d.setBool(TheKey_multiplayerIsLocal, local);
    TheSidesList->addSide(&d);
}

static void add_team(const std::string& name, const std::string& owner, int owner_index) {
    Dict d;
    d.setAsciiString(TheKey_teamName, name.c_str());
    d.setAsciiString(TheKey_teamOwner, owner.c_str());
    d.setBool(TheKey_teamIsSingleton, TRUE);
    TheSidesList->addTeam(&d);
    g_teams.push_back({name, owner_index});
}

static void run_case(oracle_wp51::World& w, SkirmishGameInfo& skirmish) {
    for (ObjectID id : g_objects) {
        if (Object* o = TheGameLogic->findObjectByID(id)) TheGameLogic->destroyObject(o);
    }
    w.flush_destroy_list();
    g_objects.clear();
    g_teams.clear();
    ThePartitionManager->reset();
    ThePartitionManager->init();
    TheSidesList->reset();
    TheVictoryConditions->reset();

    const bool multiplayer = chance(92);
    TheSkirmishGameInfo = multiplayer ? &skirmish : nullptr;

    const int sides = 2 + static_cast<int>(pick(pick(3) ? 4 : 7));
    const int local = chance(90) ? 1 + static_cast<int>(pick(sides - 1)) : -1;
    row(fmt("mp %d", multiplayer ? 1 : 0));
    add_side("", "FactionCivilian", false, false);
    add_team("team", "", 0);
    row("side - FactionCivilian 0 0");
    row("team team -");
    for (int i = 1; i < sides; ++i) {
        const uint32_t k = pick(100);
        const char* faction = k < 55 ? "FactionAmerica" : k < 80 ? "FactionChina" : k < 88 ? "FactionCivilian"
                              : k < 95 ? "FactionObserver" : "";
        const std::string name = fmt("p%d", i);
        const bool human = chance(60);
        add_side(name, faction, human, i == local);
        add_team("team" + name, name, i);
        row(fmt("side %s %s %d %d", name.c_str(), *faction ? faction : "-", human ? 1 : 0, i == local ? 1 : 0));
        row(fmt("team team%s %s", name.c_str(), name.c_str()));
    }
    for (int i = 1; i < sides; ++i) {
        if (!chance(30)) continue;
        const std::string name = fmt("p%d", i);
        add_team("extra" + name, name, i);
        row(fmt("team extra%s %s", name.c_str(), name.c_str()));
    }
    ThePlayerList->newGame();
    row("newgame");
    g_players = ThePlayerList->getPlayerCount();

    // Alliances: sides of one group are allied both ways, with some exceptions.
    std::vector<int> group(g_players, 0);
    const uint32_t groups = 1 + pick(3);
    for (int i = 0; i < g_players; ++i) group[i] = static_cast<int>(pick(groups));
    for (int a = 0; a < g_players; ++a) {
        for (int b = 0; b < g_players; ++b) {
            if (chance(8)) continue;
            Relationship r = group[a] == group[b] ? ALLIES : ENEMIES;
            if (chance(8)) r = static_cast<Relationship>(pick(3));
            ThePlayerList->getNthPlayer(a)->setPlayerRelationship(ThePlayerList->getNthPlayer(b), r);
            row(fmt("rel %d %d %d", a, b, static_cast<int>(r)));
        }
    }
    if (chance(25)) {
        const int a = static_cast<int>(pick(g_players));
        const Team_& t = g_teams[pick(static_cast<uint32_t>(g_teams.size()))];
        const int r = static_cast<int>(pick(3));
        ThePlayerList->getNthPlayer(a)->setTeamRelationship(team_named(t.name), static_cast<Relationship>(r));
        row(fmt("trel %d %s %d", a, t.name.c_str(), r));
    }
    for (int i = 0; i < g_players; ++i) {
        const UnsignedInt amount = pick(5000);
        ThePlayerList->getNthPlayer(i)->getMoney()->deposit(amount, FALSE, FALSE);
        row(fmt("money %d %u", i, amount));
    }

    const int objects = static_cast<int>(pick(4 * static_cast<uint32_t>(g_players)));
    const uint32_t kinds = static_cast<uint32_t>(sizeof(kKinds) / sizeof(kKinds[0]));
    for (int i = 0; i < objects; ++i) {
        const Team_& t = g_teams[pick(static_cast<uint32_t>(g_teams.size()))];
        const Kind& k = kKinds[chance(35) ? 0 : pick(kinds)];
        Coord3D pos = {20.0f + 30.0f * static_cast<Real>(i % 10), 400.0f + 40.0f * static_cast<Real>(i / 10), 0.0f};
        Object* o = w.spawn_object(k.name, team_named(t.name), pos);
        if (!o) std::exit(2);
        g_objects.push_back(o->getID());
        row(fmt("obj %s %s %08x %08x", k.name, t.name.c_str(), oracle::fbits(pos.x), oracle::fbits(pos.y)));
    }

    const int flags = chance(70) ? VICTORY_NOBUILDINGS : static_cast<int>(pick(4));
    TheVictoryConditions->cachePlayerPtrs();
    // As a replay does at the start of a game: someone else is watched from now on.
    // (A defeated local player changes the control bar, which is not loaded.)
    ThePlayerList->setLocalPlayer(ThePlayerList->getNeutralPlayer());
    TheVictoryConditions->setVictoryConditions(flags);
    row(fmt("cache %d", flags));
    observe(multiplayer);

    UnsignedInt frame = pick(3);
    const int steps = 2 + static_cast<int>(pick(5));
    for (int s = 0; s < steps; ++s) {
        const int kills = static_cast<int>(pick(4));
        for (int i = 0; i < kills && !g_objects.empty(); ++i) {
            const uint32_t n = pick(static_cast<uint32_t>(g_objects.size()));
            Object* o = TheGameLogic->findObjectByID(g_objects[n]);
            if (!o || o->isDestroyed()) continue;
            if (chance(75)) {
                o->kill();
                row(fmt("kill %u", n));
            } else {
                TheGameLogic->destroyObject(o);
                row(fmt("destroy %u", n));
            }
        }
        w.set_frame(frame);
        TheVictoryConditions->update();
        row(fmt("update %u", frame));
        observe(multiplayer);
        frame += pick(3) ? 1 + pick(50) : 0;
    }
}

int main(int argc, char** argv) {
    if (argc < 2) return 2;
    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 2;
    oracle_wp51::World w;
    const std::string ini = fixture_ini();
    w.load_ini(ini);
    TheRecorder = NEW RecorderClass;
    SkirmishGameInfo skirmish;

    std::string escaped;
    for (char c : ini) {
        if (c == '\n') escaped += "\\n";
        else escaped += c;
    }
    std::fprintf(out, "{\"ini\":\"%s\",\"cases\":[", escaped.c_str());
    const int cases = 600;
    for (int c = 0; c < cases; ++c) {
        g_rows.clear();
        run_case(w, skirmish);
        std::fprintf(out, "%s\n{\"case\":%d,\"rows\":[", c ? "," : "", c);
        for (size_t r = 0; r < g_rows.size(); ++r)
            std::fprintf(out, "%s\n\"%s\"", r ? "," : "", g_rows[r].c_str());
        std::fprintf(out, "]}");
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return 0;
}
