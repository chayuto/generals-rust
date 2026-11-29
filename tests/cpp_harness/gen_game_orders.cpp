// Probes two orders in the running reference engine: rally point orders to the first
// command center and group moves of its player's first dozer. Loaded into the
// stopped engine by `gen_game_orders.py`, which calls `zh_dump_frame` at the entry
// of every logic update; the probes run once, after `PROBE_FRAME - 1` frames.
//
// The probe points are the command center's position plus integer offsets from a
// small generator that `golden_game_frames.rs` repeats.
//
//   rally <i> <x> <y> <z> <seed crc>      the rally point held after order i
//   move <i> <gx> <gy> <gz> <cx> <cy>     goal position and goal cell after order i
//
// Reals are written as bits; `-` is no rally point.

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "Common/MessageStream.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "Common/RandomValue.h"
#include "Common/ThingTemplate.h"
#include "GameLogic/AI.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/UpdateModule.h"
#include "GameLogic/Object.h"

namespace {

const unsigned PROBE_FRAME = 6;
const int PROBES = 64;

unsigned bits(float value) {
    unsigned out;
    std::memcpy(&out, &value, sizeof out);
    return out;
}

struct Offsets {
    std::uint32_t state;
    float next(std::uint32_t span) {
        state = state * 1103515245u + 12345u;
        return static_cast<float>((state >> 16) % (2 * span + 1))
            - static_cast<float>(span);
    }
};

Coord3D probe(Offsets& offsets, const Coord3D& anchor, std::uint32_t span) {
    Coord3D p;
    const float dx = offsets.next(span);
    const float dy = offsets.next(span);
    p.x = anchor.x + dx;
    p.y = anchor.y + dy;
    p.z = 0.0f;
    return p;
}

Object* first_of(KindOfType kind, const Player* player) {
    Object* found = nullptr;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) {
        if (!o->isKindOf(kind)) continue;
        if (player && o->getControllingPlayer() != player) continue;
        if (!found || o->getID() < found->getID()) found = o;
    }
    return found;
}

void run(FILE* out) {
    Object* center = first_of(KINDOF_COMMANDCENTER, nullptr);
    if (!center) return;
    Object* dozer = first_of(KINDOF_DOZER, center->getControllingPlayer());
    if (!dozer) return;
    const Coord3D anchor = *center->getPosition();
    std::fprintf(out, "probed\t%u\t%u\n", static_cast<unsigned>(center->getID()),
        static_cast<unsigned>(dozer->getID()));

    Offsets rally = {1u};
    for (int i = 0; i < PROBES; ++i) {
        GameMessage* msg = newInstance(GameMessage)(GameMessage::MSG_SET_RALLY_POINT);
        msg->friend_setPlayerIndex(center->getControllingPlayer()->getPlayerIndex());
        msg->appendObjectIDArgument(center->getID());
        msg->appendLocationArgument(probe(rally, anchor, 600));
        TheGameLogic->logicMessageDispatcher(msg, nullptr);
        deleteInstance(msg);
        ExitInterface* exit = center->getObjectExitInterface();
        const Coord3D* held = exit ? exit->getRallyPoint() : nullptr;
        if (held) {
            std::fprintf(out, "rally\t%d\t%08x\t%08x\t%08x", i, bits(held->x),
                bits(held->y), bits(held->z));
        } else {
            std::fprintf(out, "rally\t%d\t-\t-\t-", i);
        }
        std::fprintf(out, "\t%08x\n", static_cast<unsigned>(GetGameLogicRandomSeedCRC()));
    }

    Offsets moves = {2u};
    for (int i = 0; i < PROBES; ++i) {
        const Coord3D to = probe(moves, anchor, 150);
        auto group = TheAI->createGroup();
        group->add(dozer);
        group->groupMoveToPosition(&to, false, CMD_FROM_PLAYER);
        AIUpdateInterface* ai = dozer->getAI();
        const Coord3D* goal = ai->getGoalPosition();
        const ICoord2D* cell = ai->getPathfindGoalCell();
        std::fprintf(out, "move\t%d\t%08x\t%08x\t%08x\t%d\t%d\n", i, bits(goal->x),
            bits(goal->y), bits(goal->z), cell->x, cell->y);
    }
}

}  // namespace

extern "C" __attribute__((visibility("default"), used)) unsigned zh_dump_frame() {
    const unsigned frame = TheGameLogic->getFrame() + 1;
    if (frame == PROBE_FRAME) {
        if (const char* path = std::getenv("ZH_ORDERS_PATH")) {
            if (FILE* out = std::fopen(path, "w")) {
                run(out);
                std::fclose(out);
            }
        }
    }
    return frame;
}
