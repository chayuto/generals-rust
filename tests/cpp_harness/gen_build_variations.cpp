// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for build variations: the unmodified reference
// ThingFactory::newObject over templates with none, one and several variations,
// including a name no template has and a variation that has variations itself.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_build_variations.cpp -o <bin>
//   <bin> docs/golden_vectors/BUILD_VARIATIONS.json
//
// One vector per line: <seed> then, for each of a run of creations,
// <asked>:<made>:<logic seed CRC afterwards>.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/RandomValue.h"
#include "GameLogic/Object.h"

#include <cstdio>
#include <string>

using oracle_wp51::World;

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    static World w;
    const std::string body =
        "  KindOf = STRUCTURE\n  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n"
        "    InitialHealth = 100\n  End\nEnd\n";
    static const char* kNames[8] = {"BvPlain", "BvOne",   "BvThree", "BvLost",
                                    "BvNest",  "BvA",     "BvB",     "BvC"};
    static const char* kVariations[8] = {"",         "BvA",          "BvA BvB BvC", "BvNobody BvB",
                                         "BvThree BvC", "",          "",            ""};
    std::string ini;
    for (int i = 0; i < 8; ++i) {
        ini += std::string("Object ") + kNames[i] + "\n";
        if (kVariations[i][0]) ini += std::string("  BuildVariations = ") + kVariations[i] + "\n";
        ini += body;
    }
    w.load_ini(ini.c_str());
    w.init_with_neutral_player();

    FILE* out = std::fopen(argv[1], "w");
    if (!out) return 1;
    std::fprintf(out, "{\"ini\":\"");
    for (char c : ini) {
        if (c == '\n') std::fprintf(out, "\\n");
        else std::fputc(c, out);
    }
    std::fprintf(out, "\",\n\"vectors\":[\n");
    uint32_t state = 0x1badb002u;
    auto pick = [&](uint32_t n) {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        return state % n;
    };
    for (int i = 0; i < 300; ++i) {
        const uint32_t seed = 1 + pick(1000000);
        InitRandom(seed);
        std::string text = std::to_string(seed);
        for (int n = 0; n < 8; ++n) {
            const char* name = kNames[pick(5)];
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(name), w.team_a);
            if (!o) return 3;
            text += std::string(" ") + name + ":" + o->getTemplate()->getName().str() + ":" +
                    std::to_string(GetGameLogicRandomSeedCRC());
            TheGameLogic->destroyObject(o);
        }
        w.flush_destroy_list();
        std::fprintf(out, "\"%s\",\n", text.c_str());
    }
    std::fprintf(out, "\"end\"\n]}\n");
    std::fclose(out);
    std::fflush(nullptr);
    _exit(0);
}
