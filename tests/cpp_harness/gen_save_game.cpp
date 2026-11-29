// Writes a saved game of the running reference world. Loaded into the stopped engine
// by `gen_save_game.py`, which calls `zh_dump_save` where the engine enters
// `getCRC`. The block list, the block framing and every `xfer` are the engine's own:
// `GameState::friend_xferSaveDataForCRC` with `SNAPSHOT_SAVELOAD`, which is what
// `GameState::saveGame` runs after opening its file. The file goes to the scratch
// directory, not to the user's save folder.

#include <cstdio>
#include <cstdlib>

#include "Common/GameState.h"
#include "Common/XferSave.h"
#include "GameLogic/GameLogic.h"

namespace {

// `XferSave` that also lists where each transfer landed: `<offset> <length>`.
class RecordingSave : public XferSave {
public:
    FILE* transfers = nullptr;

protected:
    virtual void xferImplementation(void* data, Int size) override {
        XferSave::xferImplementation(data, size);
        if (transfers) {
            std::fprintf(transfers, "%ld %d\n", std::ftell(m_fileFP) - size, size);
        }
    }
};

}  // namespace

extern "C" __attribute__((visibility("default"), used)) unsigned zh_dump_save() {
    const char* dir = std::getenv("ZH_SAVE_DIR");
    if (!dir) return 0;
    const unsigned frame = static_cast<unsigned>(TheGameLogic->getFrame());
    char path[1024];
    std::snprintf(path, sizeof path, "%s/f%04u.transfers", dir, frame);
    RecordingSave xfer;
    xfer.transfers = std::fopen(path, "w");
    std::snprintf(path, sizeof path, "%s/f%04u.sav", dir, frame);
    try {
        xfer.open(path);
        TheGameState->getSaveGameInfo()->saveFileType = SAVE_FILE_TYPE_NORMAL;
        TheGameState->friend_xferSaveDataForCRC(&xfer, SNAPSHOT_SAVELOAD);
        xfer.close();
    } catch (...) {
        std::fprintf(stderr, "zh: save threw at frame %u\n", frame);
        if (xfer.transfers) std::fclose(xfer.transfers);
        return 0xffffffffu;
    }
    if (xfer.transfers) std::fclose(xfer.transfers);
    return frame;
}
