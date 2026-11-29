// Hashes the running reference world as `GameLogic::getCRC` does, keeping the running
// value after each section and each object, and every transfer. Loaded into the
// stopped engine by `gen_game_crc.py`, which calls `zh_dump_crc` where the engine
// enters `getCRC` itself. The engine's `getCRC` is also called from here, and the
// script checks that the two totals agree.
//
// The `crc` functions are the engine's own; only the order of the five sections is
// restated here, from `GameLogic::getCRC`.

#include <cstdio>
#include <cstdlib>
#include <string>

#include "Common/PlayerList.h"
#include "Common/RandomValue.h"
#include "Common/ThingTemplate.h"
#include "Common/XferCRC.h"
#include "GameLogic/AI.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

namespace {

// `XferCRC` keeping every transfer. With `prefixed`, an ascii string is transferred
// as `XferDeepCRC::xferAsciiString` does it: this build has `DEEP_CRC_TO_MEMORY`, so
// its `getCRC` always goes through that class, in `XFER_CRC` mode.
class RecordingCRC : public XferCRC {
public:
    FILE* chunks = nullptr;
    bool prefixed = false;
    const char* section = "objects";
    unsigned key = 0;

    virtual void xferAsciiString(AsciiString* text) override {
        if (!prefixed) {
            XferCRC::xferAsciiString(text);
            return;
        }
        UnsignedShort length = text->getLength();
        xferUnsignedShort(&length);
        if (length > 0) xferUser(const_cast<char*>(text->str()), length);
    }

protected:
    virtual void xferImplementation(void* data, Int size) override {
        if (chunks) {
            std::fprintf(chunks, "%s\t%u\t", section, key);
            const unsigned char* bytes = static_cast<const unsigned char*>(data);
            for (Int i = 0; i < size; ++i) std::fprintf(chunks, "%02x", bytes[i]);
            std::fputc('\n', chunks);
        }
        XferCRC::xferImplementation(data, size);
    }
};

void marker(Xfer& xfer, const char* text) {
    AsciiString string = text;
    xfer.xferAsciiString(&string);
}

// The five sections of `GameLogic::getCRC`; `form` names the rows. The object rows
// are written with the prefixed form.
void hash_world(RecordingCRC& xfer, FILE* out, const char* form) {
    xfer.open("zh");
    marker(xfer, "MARKER:Objects");
    for (Object* obj = TheGameLogic->getFirstObject(); obj; obj = obj->getNextObject()) {
        xfer.key = static_cast<unsigned>(obj->getID());
        xfer.xferSnapshot(obj);
        if (xfer.prefixed) {
            std::fprintf(out, "obj\t%u\t%s\t%08x\n", xfer.key,
                obj->getTemplate()->getName().str(), xfer.getCRC());
        }
    }
    std::fprintf(out, "%s.objects\t%08x\n", form, xfer.getCRC());

    xfer.section = "seed";
    xfer.key = 0;
    UnsignedInt seed = GetGameLogicRandomSeedCRC();
    xfer.xferUnsignedInt(&seed);
    std::fprintf(out, "%s.seed\t%08x\n", form, xfer.getCRC());

    xfer.section = "partition";
    marker(xfer, "MARKER:ThePartitionManager");
    xfer.xferSnapshot(ThePartitionManager);
    std::fprintf(out, "%s.partition\t%08x\n", form, xfer.getCRC());

    xfer.section = "players";
    marker(xfer, "MARKER:ThePlayerList");
    xfer.xferSnapshot(ThePlayerList);
    std::fprintf(out, "%s.players\t%08x\n", form, xfer.getCRC());

    xfer.section = "ai";
    marker(xfer, "MARKER:TheAI");
    xfer.xferSnapshot(TheAI);
    std::fprintf(out, "%s.ai\t%08x\n", form, xfer.getCRC());
}

}  // namespace

// Writes `$ZH_CRC_DIR/f<frame>.txt` and `.chunks`; returns the frame. The `deep` rows
// are this build's `getCRC`; the `plain` rows are the same `crc` functions through
// `XferCRC` alone, as a build without `DEEP_CRC_TO_MEMORY` hashes. `.chunks` holds the
// deep transfers.
extern "C" __attribute__((visibility("default"), used)) unsigned zh_dump_crc() {
    const char* dir = std::getenv("ZH_CRC_DIR");
    if (!dir) return 0;
    const unsigned frame = static_cast<unsigned>(TheGameLogic->getFrame());
    char path[1024];
    std::snprintf(path, sizeof path, "%s/f%04u.chunks", dir, frame);
    FILE* chunks = std::fopen(path, "w");
    std::snprintf(path, sizeof path, "%s/f%04u.txt", dir, frame);
    FILE* out = std::fopen(path, "w");
    if (!out || !chunks) return 0;

    RecordingCRC deep;
    deep.prefixed = true;
    deep.chunks = chunks;
    hash_world(deep, out, "deep");
    RecordingCRC plain;
    hash_world(plain, out, "plain");
    // The engine's own, over the same state.
    std::fprintf(out, "engine\t%08x\n", TheGameLogic->getCRC(CRC_RECALC));

    std::fclose(out);
    std::fclose(chunks);
    return frame;
}
