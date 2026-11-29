// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for `LaserRadiusUpdate` (`PKT-338`, the logic side of `LaserUpdate`),
// run on the unmodified reference class:
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_laser_radius.cpp -o /tmp/gen --opt O0
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_laser_radius.cpp -o /tmp/gen --opt O2
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_laser_radius.cpp -o /tmp/gen --opt O2 --sanitize
//   /tmp/gen docs/golden_vectors/LaserRadiusUpdate.json
// The three builds write identical files.
//
// Per operation: the frame, the operation and its argument, the return of
// `updateRadius`, the width scale, the saved bytes and `XferCRC`.
// Not covered: the rest of `LaserUpdate`, which only a drawable runs.

#include "oracle_wp51_world.h"

#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/LaserUpdate.h"

#include <cstdio>
#include <cstring>
#include <string>

static uint32_t g_state = 0x338a5e12u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}

static std::string row(LaserRadiusUpdate& r) {
    uint32_t bits;
    const Real width = r.getWidthScale();
    std::memcpy(&bits, &width, 4);
    oracle::MemoryXfer xs(XFER_SAVE);
    xs.open("save");
    r.xfer(&xs);
    xs.close();
    XferCRC xc;
    xc.open("crc");
    r.xfer(&xc);
    xc.close();
    return std::to_string(bits) + ":" + xs.hex() + ":" + std::to_string(xc.getCRC());
}

int main(int argc, char** argv) {
    if (argc < 2) return 1;
    oracle_wp51::World w;
    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    const int kTotal = 600;
    std::fprintf(out, "{\"packet\":\"PKT-338\",\"vector_count\":%d,\n\"vectors\":[", kTotal);
    for (int i = 0; i < kTotal; ++i) {
        LaserRadiusUpdate r;
        std::string rows = "0 n 0 0:" + row(r) + "|";
        uint32_t frame = pick(8) == 0 ? 0xffffff00u + pick(200) : pick(100000);
        for (int step = 0; step < 24; ++step) {
            frame += pick(4) == 0 ? 0 : pick(pick(10) == 0 ? 400u : 7u);
            w.set_frame(frame);
            const uint32_t kind = step == 0 ? pick(2) : pick(8);
            char op = 'u';
            int32_t arg = 0;
            uint32_t ret = 0;
            if (kind == 0) {
                op = 'i';
                arg = static_cast<int32_t>(pick(61)) - 30;
                if (pick(20) == 0) arg = pick(2) ? INT32_MIN : INT32_MAX;
                r.initRadius(arg);
            } else if (kind == 1) {
                op = 'd';
                arg = static_cast<int32_t>(pick(31));
                if (pick(20) == 0) arg = -1;  // 0xffffffff frames
                r.setDecayFrames(static_cast<UnsignedInt>(arg));
            } else {
                ret = r.updateRadius() ? 1 : 0;
            }
            rows += std::to_string(frame) + " " + op + " " + std::to_string(arg) + " " +
                    std::to_string(ret) + ":" + row(r) + "|";
        }
        std::fprintf(out, "%s\n{\"rows\":\"%s\"}", i ? "," : "", rows.c_str());
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return 0;
}
