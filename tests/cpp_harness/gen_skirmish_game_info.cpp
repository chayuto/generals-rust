// Writes the `SkirmishGameInfo` block that `GameStateMap::xfer` appends to a skirmish
// game's `CHUNK_GameStateMap`. Loaded into the stopped engine by
// `gen_skirmish_game_info.py`, which calls `zh_dump_skirmish_info` once the engine runs, so
// that `TheGameState`, `TheMapCache`, `TheGameText` and `TheGlobalData` exist. Every
// `xfer` is the engine's own (`SkirmishGameInfo::xfer`, `Money::xfer`, `Xfer::xferMapName`).
//
// Three files go to `ZH_SAVE_DIR`:
//   populated.bin  a lobby of every slot state, with values that differ from the defaults
//   fresh.bin      what `GameStateMap::xfer` writes when it has no info: init, clear, reset
//   reloaded.bin   populated.bin loaded into a fresh info and saved again, which shows what
//                  loading does to a slot (`GameSlot::setState` and the setters it calls)
//
// A slot that is not a human's takes a localized name on load (`GameSlot::setState`); the
// names are set to fixed text before each save so that no game text reaches the files.

#include <cstdio>
#include <cstdlib>
#include <string>

#include "Common/GameState.h"
#include "Common/Money.h"
#include "Common/XferLoad.h"
#include "Common/XferSave.h"
#include "GameNetwork/GameInfo.h"

namespace {

void fresh(SkirmishGameInfo& info) {
    // As `GameStateMap::xfer` makes one.
    info.init();
    info.clearSlotList();
    info.reset();
    info.setSeed(0x1234);  // `reset` takes the tick count.
}

void name_slots(SkirmishGameInfo& info) {
    const wchar_t* names[MAX_SLOTS] = {L"Tester", L"Bot One", L"Bot Two", L"Bot Three",
                                       L"Shut", L"Watcher", L"", L"Z"};
    for (Int i = 0; i < MAX_SLOTS; ++i) {
        UnicodeString name;
        name.set(names[i]);
        info.getSlot(i)->setName(name);
    }
}

void populate(SkirmishGameInfo& info) {
    fresh(info);
    info.setLocalIP(0x0a000002);
    info.enterGame();
    info.markPlayerAsPreorder(0);
    info.markPlayerAsPreorder(5);
    info.setCRCInterval(50);
    const struct {
        SlotState state;
        Int color, start, house, team, oColor, oStart, oHouse;
        Bool accepted, muted;
    } slots[MAX_SLOTS] = {
        {SLOT_PLAYER, 3, 1, 5, 0, 2, 0, 4, TRUE, TRUE},
        {SLOT_EASY_AI, 4, 2, 6, 1, 4, 2, 6, FALSE, FALSE},
        {SLOT_MED_AI, 5, 3, 7, 1, -1, -1, -1, TRUE, FALSE},
        {SLOT_BRUTAL_AI, 6, 4, 8, -1, 6, -1, -1, TRUE, TRUE},
        {SLOT_CLOSED, -1, -1, -1, -1, -1, -1, -1, FALSE, FALSE},
        // An observer: setting its template drops a start position on load.
        {SLOT_PLAYER, 7, 5, PLAYERTEMPLATE_OBSERVER, -1, 7, 6, PLAYERTEMPLATE_OBSERVER, FALSE,
         FALSE},
        {SLOT_OPEN, -1, -1, -1, -1, -1, -1, -1, TRUE, FALSE},
        {SLOT_CLOSED, 1, 2, 3, 4, 5, 6, 7, FALSE, TRUE},
    };
    for (Int i = 0; i < MAX_SLOTS; ++i) {
        GameSlot* slot = info.getSlot(i);
        slot->setState(slots[i].state);
        slot->setPlayerTemplate(slots[i].oHouse);
        slot->setStartPos(slots[i].oStart);
        slot->setColor(slots[i].oColor);
        slot->saveOriginalSetup();
        slot->setTeamNumber(slots[i].team);
        slot->setColor(slots[i].color);
        slot->setStartPos(slots[i].start);
        slot->setPlayerTemplate(slots[i].house);
        if (slots[i].accepted) {
            slot->setAccept();
        } else {
            slot->unAccept();
        }
        slot->mute(slots[i].muted);
    }
    info.setMap("Maps\\Tournament Desert\\Tournament Desert.map");
    info.setMapCRC(0x89abcdef);
    info.setMapSize(123456);
    info.setMapContentsMask(7);
    info.setSeed(-98765);
    info.setSuperweaponRestriction(1);
    Money cash;
    cash.setStartingCash(25000);
    info.setStartingCash(cash);
    // Closes the open slots, which names them again.
    info.startGame(0);
    name_slots(info);
}

bool save(SkirmishGameInfo& info, const char* dir, const char* file) {
    std::string path = std::string(dir) + "/" + file;
    XferSave xfer;
    xfer.open(path.c_str());
    xfer.xferSnapshot(&info);
    xfer.close();
    return true;
}

}  // namespace

extern "C" __attribute__((visibility("default"), used)) unsigned zh_dump_skirmish_info() {
    const char* dir = std::getenv("ZH_SAVE_DIR");
    if (!dir) return 0;
    try {
        SkirmishGameInfo populated;
        populate(populated);
        save(populated, dir, "populated.bin");

        SkirmishGameInfo empty;
        fresh(empty);
        name_slots(empty);
        save(empty, dir, "fresh.bin");

        SkirmishGameInfo reloaded;
        fresh(reloaded);
        std::string path = std::string(dir) + "/populated.bin";
        XferLoad load;
        load.open(path.c_str());
        load.xferSnapshot(&reloaded);
        load.close();
        name_slots(reloaded);
        save(reloaded, dir, "reloaded.bin");
    } catch (...) {
        std::fprintf(stderr, "zh: skirmish info threw\n");
        return 0xffffffffu;
    }
    return 3;
}
