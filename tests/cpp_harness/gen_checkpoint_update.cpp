// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-311 CheckpointUpdate: the unmodified module on gates of box and
// cylinder geometry among allies, enemies and neutrals that move, hide, appear and vanish.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_checkpoint_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-311.json
//
// A step runs one operation. After every step a row records the logic seed, the update's
// sleep, the module's CRC and save bytes, the gate's minor and bounding circle radii and the
// drawable's two door conditions. Synthetic data only.
//
// Not covered: loading a save, a gate without a drawable.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameClient/Drawable.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/CheckpointUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <sstream>
#include <string>
#include <vector>

static uint32_t g_state = 0x9e3779b9u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static std::string hex32(uint32_t v) {
    char b[9];
    std::snprintf(b, sizeof(b), "%08x", v);
    return b;
}
static uint32_t bits(Real value) {
    uint32_t out = 0;
    std::memcpy(&out, &value, sizeof(out));
    return out;
}

struct GateData {
    const char* geometry;
    const char* major;
    const char* minor;
    const char* vision;
    int delay;
    const char* kindof;
};
static const int kGates = 4;
static const GateData kData[kGates] = {
    {"BOX", "30", "20", "60", 1000, "STRUCTURE"},
    {"BOX", "10", "1.0", "45.5", 0, "STRUCTURE"},
    {"CYLINDER", "12", "12", "50", 333, "STRUCTURE"},
    {"BOX", "8", "40", "35", 5000, "VEHICLE"},
};
static const int kOthers = 4;
static const char* kOtherKinds[kOthers] = {"VEHICLE", "STRUCTURE", "INFANTRY", "INERT"};

static std::string objects_ini() {
    std::ostringstream s;
    const char* body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 500\n    InitialHealth = 500\n  End\n";
    for (int i = 0; i < kOthers; ++i) {
        s << "Object CK_Other" << i << "\n  KindOf = " << kOtherKinds[i]
          << "\n  Geometry = CYLINDER\n  GeometryMajorRadius = " << (3 + 2 * i)
          << "\n  GeometryHeight = 8\n  GeometryIsSmall = No\n" << body << "End\n";
    }
    for (int i = 0; i < kGates; ++i) {
        const GateData& d = kData[i];
        s << "Object CK_Gate" << i << "\n  KindOf = " << d.kindof << "\n  Geometry = " << d.geometry
          << "\n  GeometryMajorRadius = " << d.major << "\n  GeometryMinorRadius = " << d.minor
          << "\n  GeometryHeight = 8\n  GeometryIsSmall = No\n  VisionRange = " << d.vision << "\n" << body
          << "  Behavior = CheckpointUpdate ModuleTag_CP\n    ScanDelayTime = " << d.delay << "\n  End\nEnd\n";
    }
    return s.str();
}

static CheckpointUpdate* module_of(Object* o) {
    static NameKeyType key = NAMEKEY("CheckpointUpdate");
    return static_cast<CheckpointUpdate*>(o->findUpdateModule(key));
}

static std::string row(Object* gate, const std::string& did) {
    std::ostringstream s;
    CheckpointUpdate* m = module_of(gate);
    uint32_t unused = 0;
    Drawable* draw = gate->getDrawable();
    s << hex32(GetGameLogicRandomSeedCRC()) << ';' << did << ';'
      << hex32(oracle_wp51::World::snapshot_crc(m)) << ',' << oracle_wp51::World::snapshot_save_hex(m, &unused)
      << ';' << hex32(bits(gate->getGeometryInfo().getMinorRadius())) << ','
      << hex32(bits(gate->getGeometryInfo().getBoundingCircleRadius())) << ';';
    if (draw) {
        s << (draw->getModelConditionFlags().test(MODELCONDITION_DOOR_1_OPENING) ? 1 : 0)
          << (draw->getModelConditionFlags().test(MODELCONDITION_DOOR_1_CLOSING) ? 1 : 0);
    }
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_checkpoint_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Team* teams[3] = {w.team_a, w.team_b, ThePlayerList->getNeutralPlayer()->getDefaultTeam()};

    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) {
            if (c == '\n') escaped += "\\n";
            else escaped += c;
        }
        return escaped;
    };

    const int kScenarios = 160;
    const int kSteps = 60;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini()).c_str());

    int opens = 0, closes = 0, undrawn = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt seed = 1 + pick(1000000000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = 1;
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));

        const int kind = scenario % kGates;
        // Some scenarios sit at the map corner, so that objects can leave the map.
        const Real base = pick(5) == 0 ? 20.0f : 500.0f;
        auto offset = [&](int span) { return base + (static_cast<int>(pick(4 * span + 1)) - 2 * span) * 0.5f; };
        InitRandom(seed);

        auto place = [&](const std::string& name, int team, Real x, Real y) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(name.c_str()), teams[team]);
            Coord3D pos = {x, y, 0.0f};
            o->setPosition(&pos);
            return o;
        };
        Object* gate = place("CK_Gate" + std::to_string(kind), 0, base, base);
        if (!gate->getDrawable()) ++undrawn;
        std::vector<ObjectID> others;
        std::ostringstream setup;
        setup << bits(base);
        const int count = static_cast<int>(pick(4));
        for (int i = 0; i < count; ++i) {
            const int type = pick(kOthers), team = pick(3);
            const Real x = offset(90), y = offset(90);
            others.push_back(place("CK_Other" + std::to_string(type), team, x, y)->getID());
            setup << ';' << type << ',' << team << ',' << bits(x) << ',' << bits(y);
        }
        ThePartitionManager->update();

        std::ostringstream ops, rows;
        rows << row(gate, "");
        for (int step = 0; step < kSteps; ++step) {
            const uint32_t roll = pick(100);
            const char op = roll < 68 ? 'U' : roll < 82 ? 'H' : roll < 90 ? 'N' : roll < 95 ? 'K' : 'Q';
            unsigned a = 0, b = 0, c = 0;
            std::string did;
            if (op == 'U') {
                did = std::to_string(static_cast<unsigned>(module_of(gate)->update()));
            } else if (op == 'H') {
                if (!others.empty()) {
                    a = pick(others.size());
                    // Often far outside, so that the gate changes back and forth.
                    const Real x = offset(pick(2) ? 40 : 200), y = offset(pick(2) ? 40 : 200);
                    b = bits(x);
                    c = bits(y);
                    Coord3D pos = {x, y, 0.0f};
                    if (Object* o = TheGameLogic->findObjectByID(others[a])) o->setPosition(&pos);
                }
            } else if (op == 'N') {
                const int type = pick(kOthers), team = pick(3);
                const Real x = offset(60), y = offset(60);
                a = type * 4 + team;
                b = bits(x);
                c = bits(y);
                others.push_back(place("CK_Other" + std::to_string(type), team, x, y)->getID());
            } else if (op == 'K') {
                if (!others.empty()) {
                    a = pick(others.size());
                    if (Object* o = TheGameLogic->findObjectByID(others[a])) TheGameLogic->destroyObject(o);
                }
            } else if (op == 'Q') {
                if (!others.empty()) {
                    a = pick(others.size());
                    if (Object* o = TheGameLogic->findObjectByID(others[a]))
                        o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_STEALTHED));
                }
            }
            TheGameLogic->processDestroyList();
            ThePartitionManager->update();
            const std::string r = row(gate, did);
            opens += r.size() > 2 && r.compare(r.size() - 3, 3, ";10") == 0;
            closes += r.size() > 2 && r.compare(r.size() - 3, 3, ";01") == 0;
            ops << (step ? "|" : "") << op << a << '.' << b << '.' << c;
            rows << "|" << r;
        }

        std::fprintf(out, "%s{\"i\":%d,\"seed\":%u,\"kind\":%d,\"setup\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, seed, kind, setup.str().c_str(), ops.str().c_str(),
                     rows.str().c_str());

        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), argv[1]);
    std::fprintf(stderr, "opening %d closing %d undrawn %d\n", opens, closes, undrawn);
    return 0;
}
