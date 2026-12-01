// Oracle for `AdaptiveDeltaMotionChannelClass` (motchan.cpp), the compressed animation channel no retail file
// uses: sixteen channels of synthetic data are loaded through the reference's chunk reader and read at a
// pseudo-random sequence of frames (steps of one, two, a jump ahead, back, to any frame, and the same frame
// again), so that the reference's cache of the last two decoded frames takes every path. One FNV-1a 64 digest
// per channel over the result bits (a NaN as 0x7fc00000).
//   argv[1]: digest JSON (docs/golden_vectors/AdaptiveDelta.json). No game data is read.
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_adaptive_delta.cpp -o <bin>
// The generator is mirrored by crates/zh_assets/tests/adaptive_delta.rs.
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

#include "WW3D2/motchan.h"
#include "WWLib/chunkio.h"
#include "WWLib/ramfile.h"
#include "WWMath/wwmath.h"

struct Rng {
    unsigned long long x;
    unsigned long long next() {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        return x * 2685821657736338717ULL;
    }
};

static void put32(std::vector<unsigned char>& v, unsigned int u) {
    for (int i = 0; i < 4; ++i) v.push_back((unsigned char)(u >> (8 * i)));
}
static unsigned int bits(float f) {
    unsigned int u;
    memcpy(&u, &f, 4);
    return u;
}

int main(int argc, char** argv) {
    if (argc < 2) return 2;
    WWMath::Init();
    static const int NF[8] = {2, 3, 17, 18, 40, 100, 260, 33};
    std::string json = "{\n  \"channels\": 16,\n  \"vectors\": [\n";
    for (int c = 0; c < 16; ++c) {
        Rng r{0x9E3779B97F4A7C15ULL + (unsigned long long)c * 0x100000001b3ULL};
        const int vlen = (c % 2 == 0) ? 1 : 4;
        const unsigned int n = NF[c / 2];
        const float scale = (float)(1 + r.next() % 1000) * 0.001f;
        std::vector<unsigned char> body;
        for (int v = 0; v < vlen; ++v) put32(body, bits((float)((int)(r.next() % 2001) - 1000) * 0.01f));
        const int packets = ((n - 1) + 15) / 16;
        for (int p = 0; p < packets; ++p)
            for (int v = 0; v < vlen; ++v) {
                unsigned char filter = (r.next() % 8 == 0) ? (unsigned char)(r.next() % 16) : (unsigned char)(16 + r.next() % 240);
                body.push_back(filter);
                for (int k = 0; k < 8; ++k) body.push_back((unsigned char)r.next());
            }
        while (body.size() % 4) body.push_back(0);

        std::vector<unsigned char> payload;
        put32(payload, n);
        payload.push_back((unsigned char)(c & 0xff));  // pivot, low
        payload.push_back(0);                          // pivot, high
        payload.push_back((unsigned char)vlen);
        payload.push_back(vlen == 4 ? 6 : 0);          // type
        put32(payload, bits(scale));
        payload.insert(payload.end(), body.begin(), body.end());
        std::vector<unsigned char> chunk;
        put32(chunk, 0x282);
        put32(chunk, (unsigned int)payload.size());
        chunk.insert(chunk.end(), payload.begin(), payload.end());

        unsigned char* copy = new unsigned char[chunk.size()];
        memcpy(copy, chunk.data(), chunk.size());
        RAMFileClass file(copy, (int)chunk.size());
        file.Open(FileClass::READ);  // an unopened file reads from its start every time
        ChunkLoadClass cload(&file);
        if (!cload.Open_Chunk()) return 3;
        AdaptiveDeltaMotionChannelClass channel;
        if (!channel.Load_W3D(cload)) return 4;

        unsigned long long h = 0xcbf29ce484222325ULL;
        auto mix = [&](float f) {
            unsigned int u = (f != f) ? 0x7fc00000u : bits(f);
            for (int i = 0; i < 4; ++i) h = (h ^ (unsigned char)(u >> (8 * i))) * 0x100000001b3ULL;
        };
        long cur = 0;
        for (int a = 0; a < 64; ++a) {
            long target = 0;
            switch (r.next() % 6) {
                case 0: target = cur + 1; break;
                case 1: target = cur + 2; break;
                case 2: target = cur + 3 + (long)(r.next() % 10); break;
                case 3: target = cur - 1 - (long)(r.next() % 5); break;
                case 4: target = (long)(r.next() % (n + 2)); break;
                default: target = cur; break;
            }
            if (target < 0) target = 0;
            if (target > (long)n + 1) target = (long)n + 1;
            cur = target;
            const float frame = (float)cur + (float)(r.next() % 4) * 0.25f;
            if (vlen == 1) {
                float v = 0;
                channel.Get_Vector(frame, &v);
                mix(v);
            } else {
                Quaternion q = channel.Get_QuatVector(frame);
                mix(q.X);
                mix(q.Y);
                mix(q.Z);
                mix(q.W);
            }
        }
        char line[160];
        snprintf(line, sizeof(line), "    { \"seed\": 0, \"field\": \"c%02d\", \"count\": 1, \"digest\": \"%016llx\" }%s\n", c, h,
                 c == 15 ? "" : ",");
        json += line;
    }
    json += "  ]\n}\n";
    FILE* f = fopen(argv[1], "wb");
    fputs(json.c_str(), f);
    fclose(f);
    _Exit(0);  // the reference's file wrapper frees the buffer a second time on destruction
}
