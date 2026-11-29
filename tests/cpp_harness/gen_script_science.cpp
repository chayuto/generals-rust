// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for the script science actions (PKT-431): the unmodified reference
// ScriptActions::executeAction of PLAYER_SCIENCE_AVAILABILITY, PLAYER_PURCHASE_SCIENCE
// and PLAYER_GRANT_SCIENCE over real players, and what they leave behind.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_script_science.cpp -o <bin>
//   (also with --opt O0 and with --opt O2 --sanitize)
//   <bin> docs/golden_vectors/SCRIPT_SCIENCE.json
//
// One vector per line:
//   ini <text with \n escapes>
//   clear                      both players lose every science and list
//   points <player> <points>
//   <purchase|grant|avail> <player> <science> <availability> = <state of each player>
// A state is points/spent/known/disabled/hidden/acquired, the last four as science
// digits in list order; `acquired` is the script engine's list. `-` is no operand.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "Common/Science.h"
#include "Common/Team.h"
#include "Common/WellKnownKeys.h"
#include "GameClient/CampaignManager.h"
#include "GameLogic/ScriptActions.h"
#include "GameLogic/ScriptEngine.h"
#include "GameLogic/Scripts.h"

#include <cstdio>
#include <string>

using oracle_wp51::World;

struct ScPlayerNameTag { using type = NameKeyType Player::*; };
template struct MemberAccess<ScPlayerNameTag, &Player::m_playerNameKey>;
inline NameKeyType Player::* access_member(ScPlayerNameTag);
struct SciPointsTag { using type = Int Player::*; };
template struct MemberAccess<SciPointsTag, &Player::m_sciencePurchasePoints>;
Int Player::* access_member(SciPointsTag);
struct SciListTag { using type = ScienceVec Player::*; };
template struct MemberAccess<SciListTag, &Player::m_sciences>;
ScienceVec Player::* access_member(SciListTag);
struct SciOffTag { using type = ScienceVec Player::*; };
template struct MemberAccess<SciOffTag, &Player::m_sciencesDisabled>;
ScienceVec Player::* access_member(SciOffTag);
struct SciHidTag { using type = ScienceVec Player::*; };
template struct MemberAccess<SciHidTag, &Player::m_sciencesHidden>;
ScienceVec Player::* access_member(SciHidTag);
struct AcademySpentTag { using type = UnsignedInt AcademyStats::*; };
template struct MemberAccess<AcademySpentTag, &AcademyStats::m_generalsPointsSpent>;
UnsignedInt AcademyStats::* access_member(AcademySpentTag);
using AcquiredSciences = ScienceVec[MAX_PLAYER_COUNT];
struct AcquiredTag { using type = AcquiredSciences ScriptEngine::*; };
template struct MemberAccess<AcquiredTag, &ScriptEngine::m_acquiredSciences>;
AcquiredTag::type access_member(AcquiredTag);

static uint32_t g_state = 0x5c1a0b17u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string num(long long v) { return std::to_string(v); }

static const int kSciences = 6;
static const char* const kScience[kSciences] = {"SCI_A", "SCI_B", "SCI_C",
                                                "SCI_Free", "SCI_Locked", "SCI_Dear"};
static const char* const kScienceIni =
    "Science SCI_A\n  PrerequisiteSciences = None\n  SciencePurchasePointCost = 1\n"
    "  IsGrantable = Yes\nEnd\n"
    "Science SCI_B\n  PrerequisiteSciences = SCI_A\n  SciencePurchasePointCost = 1\n"
    "  IsGrantable = Yes\nEnd\n"
    "Science SCI_C\n  PrerequisiteSciences = SCI_A SCI_B\n  SciencePurchasePointCost = 3\n"
    "  IsGrantable = Yes\nEnd\n"
    "Science SCI_Free\n  PrerequisiteSciences = None\n  SciencePurchasePointCost = 0\n"
    "  IsGrantable = Yes\nEnd\n"
    "Science SCI_Locked\n  PrerequisiteSciences = None\n  SciencePurchasePointCost = 2\n"
    "  IsGrantable = No\nEnd\n"
    "Science SCI_Dear\n  PrerequisiteSciences = None\n  SciencePurchasePointCost = 5\n"
    "  IsGrantable = Yes\nEnd\n";

static std::string list(const ScienceVec& v) {
    std::string out;
    for (ScienceType sci : v)
        for (int i = 0; i < kSciences; ++i)
            if (TheScienceStore->getScienceFromInternalName(kScience[i]) == sci) out += num(i);
    return out.empty() ? "-" : out;
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    w.load_ini(kScienceIni);

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"vectors\":[\n");
    auto line = [&](const std::string& s) { std::fprintf(out, "\"%s\",\n", s.c_str()); };
    std::string ini;
    for (const char* c = kScienceIni; *c; ++c)
        ini += *c == '\n' ? std::string("\\n") : std::string(1, *c);
    line("ini " + ini);

    TheCampaignManager = new CampaignManager;
    TheScriptActions = new ScriptActions;
    static const char* kPlayers[3] = {"Neutral", "Alpha", "Bravo"};
    ThePlayerList->*access_member(Wp51PlayerListCountTag()) = 3;
    for (int i = 0; i < 3; ++i)
        ThePlayerList->getNthPlayer(i)->*access_member(ScPlayerNameTag()) = NAMEKEY(kPlayers[i]);
    TheScriptEngine->reset();
    for (int i = 0; i < 3; ++i) {
        Dict d;
        d.setAsciiString(TheKey_teamOwner, kPlayers[i]);
        const std::string name = std::string("team") + kPlayers[i];
        TheTeamFactory->initTeam(name.c_str(), kPlayers[i], true, &d);
        Team* t = TheTeamFactory->findTeam(name.c_str());
        if (!t) t = TheTeamFactory->createTeam(name.c_str());
        ThePlayerList->getNthPlayer(i)->*access_member(Wp51PlayerDefaultTeamTag()) = t;
    }
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(5));

    static const char* kNames[4] = {"", "Alpha", "Bravo", "Nobody"};
    static const char* kSci[8] = {"SCI_A", "SCI_B", "SCI_C", "SCI_Free",
                                  "SCI_Locked", "SCI_Dear", "SCI_Unknown", "None"};
    static const char* kAvail[6] = {"Available", "Disabled", "Hidden",
                                    "disabled", "HIDDEN", "Gone"};

    auto state = [&]() {
        std::string s;
        for (int p = 1; p < 3; ++p) {
            Player* player = ThePlayerList->getNthPlayer(p);
            s += " " + num(player->*access_member(SciPointsTag())) + "/" +
                 num(player->getAcademyStats()->*access_member(AcademySpentTag())) + "/" +
                 list(player->*access_member(SciListTag())) + "/" +
                 list(player->*access_member(SciOffTag())) + "/" +
                 list(player->*access_member(SciHidTag())) + "/" +
                 list((TheScriptEngine->*access_member(AcquiredTag()))[p]);
        }
        return s;
    };

    for (int step = 0; step < 900; ++step) {
        if (step % 60 == 0) {
            // Start again, so purchases keep happening.
            for (int p = 1; p < 3; ++p) {
                Player* player = ThePlayerList->getNthPlayer(p);
                (player->*access_member(SciListTag())).clear();
                (player->*access_member(SciOffTag())).clear();
                (player->*access_member(SciHidTag())).clear();
                (TheScriptEngine->*access_member(AcquiredTag()))[p].clear();
            }
            line("clear");
        }
        if (pick(5) == 0) {
            const int p = 1 + pick(2), points = pick(9);
            ThePlayerList->getNthPlayer(p)->*access_member(SciPointsTag()) = points;
            line("points " + num(p) + " " + num(points));
            continue;
        }
        const int kind = pick(10);
        const char* who = kNames[pick(10) == 0 ? pick(4) : 1 + pick(2)];
        const char* sci = kSci[pick(8) == 0 ? 6 + pick(2) : pick(6)];
        const char* avail = "-";
        const char* word;
        ScriptAction::ScriptActionType type;
        if (kind < 5) {
            word = "purchase";
            type = ScriptAction::PLAYER_PURCHASE_SCIENCE;
        } else if (kind < 7) {
            word = "grant";
            type = ScriptAction::PLAYER_GRANT_SCIENCE;
        } else {
            word = "avail";
            type = ScriptAction::PLAYER_SCIENCE_AVAILABILITY;
            avail = kAvail[pick(2) == 0 ? pick(3) : pick(6)];
        }
        ScriptAction* a = newInstance(ScriptAction)(type);
        a->getParameter(0)->friend_setString(who);
        a->getParameter(1)->friend_setString(sci);
        if (type == ScriptAction::PLAYER_SCIENCE_AVAILABILITY)
            a->getParameter(2)->friend_setString(avail);
        TheScriptActions->executeAction(a);
        deleteInstance(a);
        line(std::string(word) + " " + (*who ? who : "-") + " " + sci + " " + avail + " =" + state());
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
