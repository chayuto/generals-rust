// Local-only oracle for slice U4 of docs/CLIENT_ARCHITECTURE_PLAN.md, the command bar's button
// states. The real ControlBar::getCommandAvailability runs over real Objects (a factory with a
// production update, a dozer, a plain unit) in several conditions (normal, held, subdued,
// underpowered, script-disabled, unmanned, single-use command used) and with and without money,
// for a table of real CommandButtons (unit build, dozer construct, player and object upgrades,
// stop, sell, guard, evacuate, exit container, overcharge and the option gates NEED_UPGRADE,
// NOT_QUEUEABLE, IGNORES_UNDERPOWERED). Each case is one JSON row: the answers the real world gave
// to the questions the Rust bar asks of its host (field, space separated numbers) and the
// availability the real bar chose (count). Everything is synthetic (inline INI); no retail data.
//   argv[1]: output JSON.
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_control_bar.cpp -o <bin>
// Mirrored by crates/zh_client_core/tests/golden_control_bar.rs.
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#define private public
#define protected public
#include "oracle_wp51_world.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "Common/ThingTemplate.h"
#include "Common/Upgrade.h"
#include "Common/BuildAssistant.h"
#include "GameClient/ControlBar.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/ProductionUpdate.h"

static std::string I(long long v) { return std::to_string(v); }

int main(int argc, char** argv) {
    if (argc < 2) return 2;
    static oracle_wp51::World world;
    oracle_wp51::World& w = world;
    const std::string body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
    const std::string geom = "  Geometry = CYLINDER\n  GeometryMajorRadius = 5\n  GeometryHeight = 8\n  GeometryIsSmall = No\n";
    auto object = [&](const char* name, const char* kinds, const std::string& rest) {
        return std::string("Object ") + name + "\n  KindOf = " + kinds + "\n" + geom + rest + "End\n";
    };
    std::string ini;
    ini += object("XFactory", "STRUCTURE IMMOBILE SELECTABLE", body + "  Behavior = ProductionUpdate ModuleTag_Prod\n    MaxQueueEntries = 9\n  End\n");
    ini += object("XDozer", "VEHICLE DOZER SELECTABLE", body + "  Behavior = DozerAIUpdate ModuleTag_AI\n  End\n");
    ini += object("XPlain", "VEHICLE SELECTABLE", body);
    ini += object("XCheap", "INFANTRY SELECTABLE", body + "  BuildCost = 100\n  BuildTime = 1\n");
    ini += object("XPricey", "VEHICLE SELECTABLE", body + "  BuildCost = 3000\n  BuildTime = 1\n");
    ini += object("XNever", "INFANTRY SELECTABLE", body + "  Buildable = No\n");
    ini += object("XAiOnly", "INFANTRY SELECTABLE", body + "  Buildable = Only_By_AI\n");
    ini += "Upgrade Upgrade_P\n  Type = PLAYER\n  BuildTime = 1\n  BuildCost = 500\nEnd\n";
    ini += "Upgrade Upgrade_O\n  Type = OBJECT\n  BuildTime = 1\n  BuildCost = 100\nEnd\n";
    w.load_ini(ini.c_str());
    w.init_with_neutral_player();
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(1));

    struct Btn { const char* name; const char* body; };
    const Btn BTNS[] = {
        {"B_BuildCheap", "Command = UNIT_BUILD\n Object = XCheap\n"},
        {"B_BuildPricey", "Command = UNIT_BUILD\n Object = XPricey\n"},
        {"B_BuildNever", "Command = UNIT_BUILD\n Object = XNever\n"},
        {"B_BuildAiOnly", "Command = UNIT_BUILD\n Object = XAiOnly\n"},
        {"B_Dozer", "Command = DOZER_CONSTRUCT\n Object = XCheap\n"},
        {"B_DozerNever", "Command = DOZER_CONSTRUCT\n Object = XNever\n"},
        {"B_UpgP", "Command = PLAYER_UPGRADE\n Upgrade = Upgrade_P\n"},
        {"B_UpgO", "Command = OBJECT_UPGRADE\n Upgrade = Upgrade_O\n"},
        {"B_Stop", "Command = STOP\n"},
        {"B_Sell", "Command = SELL\n"},
        {"B_Guard", "Command = GUARD\n"},
        {"B_Evac", "Command = EVACUATE\n"},
        {"B_Exit", "Command = EXIT_CONTAINER\n"},
        {"B_Overcharge", "Command = TOGGLE_OVERCHARGE\n"},
        {"B_NeedUpg", "Command = GUARD\n Options = NEED_UPGRADE\n Upgrade = Upgrade_O\n"},
        {"B_NotQueue", "Command = GUARD\n Options = NOT_QUEUEABLE\n"},
        {"B_IgnUnder", "Command = GUARD\n Options = IGNORES_UNDERPOWERED\n"},
        {"B_MustStop", "Command = GUARD\n Options = MUST_BE_STOPPED\n"},
    };
    const int NB = sizeof BTNS / sizeof BTNS[0];
    {
        std::string text;
        for (const Btn& b : BTNS) text += std::string("CommandButton ") + b.name + "\n " + b.body + "End\n";
        w.mem_ini.parse_blocks(text, INI_LOAD_OVERWRITE, [](INI* ini, const char* tok) {
            if (std::strcmp(tok, "CommandButton") == 0) ControlBar::parseCommandButtonDefinition(ini);
        });
    }
    const char* OBJS[] = {"XFactory", "XDozer", "XPlain"};
    const char* STATES[] = {"normal", "held", "subdued", "underpowered", "scriptdisabled", "unmanned", "singleuse", "held+underpowered"};
    const int NS = sizeof STATES / sizeof STATES[0];
    const int MONEY[] = {0, 5000};
    Player* local = ThePlayerList->getLocalPlayer();
    const UpgradeTemplate* upP = TheUpgradeCenter->findUpgrade("Upgrade_P");
    const UpgradeTemplate* upO = TheUpgradeCenter->findUpgrade("Upgrade_O");
    if (!upP || !upO) { fprintf(stderr, "upgrades missing\n"); return 3; }

    FILE* f = fopen(argv[1], "w");
    if (!f) return 1;
    fprintf(f, "[");
    int cases = 0;
    int counts[8] = {0};
    for (const char* on : OBJS) {
        for (int s = 0; s < NS; ++s) {
            for (int m : MONEY) {
                Money* money = local->getMoney();
                money->withdraw(money->countMoney(), FALSE);
                money->deposit(m, FALSE);
                Object* o = w.spawn_object(on, w.team_a, Coord3D{10, 10, 0});
                if (!o) { fprintf(stderr, "spawn %s failed\n", on); return 4; }
                switch (s) {
                    case 1: o->setDisabled(DISABLED_HELD); break;
                    case 2: o->setDisabled(DISABLED_SUBDUED); break;
                    case 3: o->setDisabled(DISABLED_UNDERPOWERED); break;
                    case 4: o->setScriptStatus(OBJECT_STATUS_SCRIPT_DISABLED); break;
                    case 5: o->setDisabled(DISABLED_UNMANNED); break;
                    case 6: o->markSingleUseCommandUsed(); break;
                    case 7: o->setDisabled(DISABLED_HELD); o->setDisabled(DISABLED_UNDERPOWERED); break;
                }
                ProductionUpdateInterface* pu = o->getProductionUpdateInterface();
                for (int bi = 0; bi < NB; ++bi) {
                    const CommandButton* b = TheControlBar->findCommandButton(BTNS[bi].name);
                    if (!b) { fprintf(stderr, "button %s missing\n", BTNS[bi].name); return 5; }
                    const ThingTemplate* tt = b->getThingTemplate();
                    const UpgradeTemplate* up = b->getUpgradeTemplate();
                    std::string facts;
                    auto add = [&](long long v) { facts += I(v) + " "; };
                    // object
                    add(o->isDisabled());
                    add(o->isDisabled() && o->getDisabledFlags().test(DISABLED_UNDERPOWERED) && o->getDisabledFlags().count() == 1);
                    add(o->isDisabledByType(DISABLED_UNMANNED));
                    add(o->isDisabledByType(DISABLED_SUBDUED));
                    add(o->testScriptStatusBit(OBJECT_STATUS_SCRIPT_DISABLED) || o->testScriptStatusBit(OBJECT_STATUS_SCRIPT_UNPOWERED));
                    add(o->testScriptStatusBit(OBJECT_STATUS_SCRIPT_UNSELLABLE));
                    add(o->hasSingleUseCommandBeenUsed());
                    add(o->getAI() != nullptr);
                    add(o->getAI() && o->getAI()->isMoving());
                    add(o->getAIUpdateInterface() && o->getAIUpdateInterface()->getDozerAIInterface() != nullptr);
                    add(o->isKindOf(KINDOF_DOZER));
                    add(pu != nullptr);
                    add(pu ? pu->getProductionCount() : 0);
                    add(local->getPlayerType() == PLAYER_COMPUTER);
                    // button
                    add(tt ? (int)tt->getBuildable() : -1);
                    add(tt ? local->canBuild(tt) : -1);
                    add(tt ? local->canAffordBuild(tt) : -1);
                    add(tt ? (int)TheBuildAssistant->canMakeUnit(o, tt) : -1);
                    add(up ? local->hasUpgradeComplete(up) : -1);
                    add(up ? local->hasUpgradeInProduction(up) : -1);
                    add(up ? TheUpgradeCenter->canAffordUpgrade(local, up) : -1);
                    add(up ? (up->getUpgradeType() == UPGRADE_TYPE_PLAYER) : -1);
                    add(up ? o->hasUpgrade(up) : -1);
                    add(up ? o->affectedByUpgrade(up) : -1);
                    add(up && pu ? pu->isUpgradeInQueue(up) : 0);
                    const CommandAvailability a = TheControlBar->getCommandAvailability(b, o, nullptr, nullptr);
                    fprintf(f, "%s\n{\"cat\":\"Case\",\"field\":\"%s %s %d %s| %s\",\"count\":%d,\"fnv\":\"0\"}", cases ? "," : "", on, STATES[s], m, BTNS[bi].name, facts.c_str(), (int)a);
                    counts[(int)a]++;
                    ++cases;
                }
                TheGameLogic->destroyObject(o);
                w.flush_destroy_list();
            }
        }
    }
    fprintf(f, ",\n{\"cat\":\"Setup\",\"field\":\"cases\",\"count\":%d,\"fnv\":\"0\"}", cases);
    for (int a = 0; a < 6; ++a) fprintf(f, ",\n{\"cat\":\"Tally\",\"field\":\"availability%d\",\"count\":%d,\"fnv\":\"0\"}", a, counts[a]);
    fprintf(f, "\n]\n");
    fclose(f);
    fprintf(stderr, "cases=%d\n", cases);
    return 0;
}
