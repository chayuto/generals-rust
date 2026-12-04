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
#include <cstring>
#include <set>
#include <string>

#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "Common/RandomValue.h"
#include "Common/ThingTemplate.h"
#include "Common/NameKeyGenerator.h"
#include "Common/XferCRC.h"
#include "GameLogic/AI.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

namespace {

// `GameLogic::m_sleepyUpdates` is private: its member pointer is taken through an explicit
// instantiation, which the access rules leave unchecked.
struct SleepyUpdatesTag {
    typedef std::vector<UpdateModulePtr> GameLogic::*type;
    friend type sleepyUpdatesOf(SleepyUpdatesTag);
};
template <typename Tag, typename Tag::type Member>
struct Reach {
    friend typename Tag::type sleepyUpdatesOf(Tag) { return Member; }
};
template struct Reach<SleepyUpdatesTag, &GameLogic::m_sleepyUpdates>;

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

// `f<frame>.who` in `dir`: who owns and holds what, for `gen_orders.py` to check that a
// human's orders took effect. One row per object:
// `<id> <template> <player> <contained by> <contain count> <built> <x> <y>`.
static void write_who(const char* dir, unsigned frame) {
    char path[1024];
    std::snprintf(path, sizeof path, "%s/f%04u.who", dir, frame);
    FILE* rows = std::fopen(path, "w");
    if (!rows) return;
    for (Object* obj = TheGameLogic->getFirstObject(); obj; obj = obj->getNextObject()) {
        Player* owner = obj->getControllingPlayer();
        Object* holder = obj->getContainedBy();
        ContainModuleInterface* contain = obj->getContain();
        const Coord3D* pos = obj->getPosition();
        std::fprintf(rows, "%u\t%s\t%d\t%u\t%u\t%d\t%.1f\t%.1f\n",
            static_cast<unsigned>(obj->getID()), obj->getTemplate()->getName().str(),
            owner ? owner->getPlayerIndex() : -1,
            holder ? static_cast<unsigned>(holder->getID()) : 0u,
            contain ? contain->getContainCount() : 0u,
            obj->testStatus(OBJECT_STATUS_UNDER_CONSTRUCTION) ? 0 : 1, pos->x, pos->y);
    }
    std::fclose(rows);
}

// Writes `$ZH_CRC_DIR/f<frame>.txt` and `.chunks`; returns the frame. The `deep` rows
// are this build's `getCRC`; the `plain` rows are the same `crc` functions through
// `XferCRC` alone, as a build without `DEEP_CRC_TO_MEMORY` hashes. `.chunks` holds the
// deep transfers.
extern "C" __attribute__((visibility("default"), used)) unsigned zh_dump_crc() {
    const char* dir = std::getenv("ZH_CRC_DIR");
    if (!dir) return 0;
    const unsigned frame = static_cast<unsigned>(TheGameLogic->getFrame());
    // `ZH_WHO=1` adds the `.who` rows; `ZH_WHO=only` writes nothing else (no hashing).
    const char* who = std::getenv("ZH_WHO");
    if (who && std::strcmp(who, "only") == 0) {
        write_who(dir, frame);
        return frame;
    }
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
    if (who && who[0] == '1') write_who(dir, frame);
    return frame;
}

// The frame the engine is on: a cheap call for the driver to follow time by.
extern "C" __attribute__((visibility("default"), used)) unsigned zh_frame() {
    return static_cast<unsigned>(TheGameLogic->getFrame());
}

// The logic seed's CRC, as the `seed` section hashes it: `--rng` of `gen_game_crc.py`.
extern "C" __attribute__((visibility("default"), used)) unsigned zh_seed() {
    return static_cast<unsigned>(GetGameLogicRandomSeedCRC());
}

// `$ZH_WINDOW` is `lo:hi`; `$ZH_OBJECTS` the object ids to dump, comma separated (every
// object if unset). Writes `$ZH_CRC_DIR/f<frame>.chunks` and `.txt` for a frame in the
// window, holding only those objects' transfers (what the `objects` section of
// `zh_dump_crc` holds for them, and its `obj` rows), and returns the frame whatever it is.
extern "C" __attribute__((visibility("default"), used)) unsigned zh_dump_objects() {
    const unsigned frame = static_cast<unsigned>(TheGameLogic->getFrame());
    const char* dir = std::getenv("ZH_CRC_DIR");
    const char* window = std::getenv("ZH_WINDOW");
    unsigned lo = 0, hi = 0xFFFFFFFFu;
    if (window) std::sscanf(window, "%u:%u", &lo, &hi);
    if (!dir || frame < lo || frame > hi) return frame;
    std::set<unsigned> wanted;
    if (const char* list = std::getenv("ZH_OBJECTS")) {
        const char* at = list;
        while (*at) {
            char* end = nullptr;
            wanted.insert(static_cast<unsigned>(std::strtoul(at, &end, 10)));
            if (end == at) break;
            at = (*end == ',') ? end + 1 : end;
        }
    }
    char path[1024];
    std::snprintf(path, sizeof path, "%s/f%04u.chunks", dir, frame);
    FILE* chunks = std::fopen(path, "w");
    std::snprintf(path, sizeof path, "%s/f%04u.txt", dir, frame);
    FILE* out = std::fopen(path, "w");
    if (!out || !chunks) return frame;
    RecordingCRC xfer;
    xfer.prefixed = true;
    xfer.chunks = chunks;
    xfer.open("zh");
    for (Object* obj = TheGameLogic->getFirstObject(); obj; obj = obj->getNextObject()) {
        const unsigned id = static_cast<unsigned>(obj->getID());
        if (!wanted.empty() && !wanted.count(id)) continue;
        xfer.key = id;
        xfer.xferSnapshot(obj);
        std::fprintf(out, "obj\t%u\t%s\t%08x\n", id, obj->getTemplate()->getName().str(),
                     xfer.getCRC());
    }
    std::fclose(out);
    std::fclose(chunks);
    return frame;
}

// `$ZH_CRC_DIR/f<frame>.heap` for a frame in `$ZH_WINDOW`: the sleepy update heap in array
// order, `heap TAB index TAB owner id TAB module tag TAB next call frame TAB phase`, as
// `scripts/heap_trace.py` reads it. Returns the frame whatever it is.
extern "C" __attribute__((visibility("default"), used)) unsigned zh_dump_heap() {
    const unsigned frame = static_cast<unsigned>(TheGameLogic->getFrame());
    const char* dir = std::getenv("ZH_CRC_DIR");
    const char* window = std::getenv("ZH_WINDOW");
    unsigned lo = 0, hi = 0xFFFFFFFFu;
    if (window) std::sscanf(window, "%u:%u", &lo, &hi);
    if (!dir || frame < lo || frame > hi) return frame;
    char path[1024];
    std::snprintf(path, sizeof path, "%s/f%04u.heap", dir, frame);
    FILE* out = std::fopen(path, "w");
    if (!out) return frame;
    const std::vector<UpdateModulePtr>& heap = TheGameLogic->*sleepyUpdatesOf(SleepyUpdatesTag());
    for (size_t i = 0; i < heap.size(); ++i) {
        UpdateModulePtr update = heap[i];
        const Module* module = dynamic_cast<const Module*>(update);
        const char* tag = module ? TheNameKeyGenerator->keyToName(module->getModuleTagNameKey()).str() : "?";
        std::fprintf(out, "heap\t%zu\t%u\t%s\t%u\t%u\n", i,
                     static_cast<unsigned>(update->friend_getObject()->getID()), tag,
                     static_cast<unsigned>(update->friend_getNextCallFrame()),
                     static_cast<unsigned>(update->friend_getNextCallPhase()));
    }
    std::fclose(out);
    return frame;
}
