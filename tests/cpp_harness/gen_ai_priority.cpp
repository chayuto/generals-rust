// The attack priority set of every unit of the running reference game, read at the
// entry of one logic update. Loaded into the stopped engine by `gen_ai_priority.py`.
// One row per object with an AI: `<id> <name of getAttackInfo(), or nothing>`.

#include "gen_game_start.cpp"

#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/ScriptEngine.h"

// Writes `$ZH_PRIORITY_DIR/f<frame>.txt` and returns the frame.
extern "C" __attribute__((visibility("default"), used)) unsigned zh_dump_priority() {
    const char* dir = std::getenv("ZH_PRIORITY_DIR");
    if (!dir) return 0;
    const unsigned frame = static_cast<unsigned>(TheGameLogic->getFrame());
    char path[1024];
    std::snprintf(path, sizeof path, "%s/f%04u.txt", dir, frame);
    FILE* out = std::fopen(path, "w");
    if (!out) return 0;
    for (Object* obj = TheGameLogic->getFirstObject(); obj; obj = obj->getNextObject()) {
        AIUpdateInterface* ai = obj->getAI();
        if (!ai) continue;
        const AttackPriorityInfo* info = ai->getAttackInfo();
        std::fprintf(out, "%u\t%s\n", static_cast<unsigned>(obj->getID()),
            info ? info->getName().str() : "");
    }
    std::fclose(out);
    return frame;
}
