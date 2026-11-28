// Golden vectors for RailroadBehavior (PKT-362), run on the unmodified reference:
// trains of one to four cars on made-up tracks, driven through update(). Each row is
// every car's transform; some rows add each module's save bytes and CRC.
// The track is built directly from the module header's TrainTrack, so reading the
// map's waypoints and making the cars are not covered here.
//
//   python3 scripts/build_oracle.py -o <exe> tests/cpp_harness/gen_pkt362_railroad.cpp
//   <exe> docs/golden_vectors/PKT362_Railroad.json

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/Team.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/RailroadGuideAIUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/ScriptEngine.h"

#include <cstdio>
#include <cstring>
#include <sstream>
#include <string>
#include <vector>

struct P362TrackTag { using type = TrainTrack* RailroadBehavior::*; };
template struct MemberAccess<P362TrackTag, &RailroadBehavior::m_track>;
inline TrainTrack* RailroadBehavior::* access_member(P362TrackTag);
struct P362LoadedTag { using type = Bool RailroadBehavior::*; };
template struct MemberAccess<P362LoadedTag, &RailroadBehavior::m_trackDataLoaded>;
inline Bool RailroadBehavior::* access_member(P362LoadedTag);
struct P362TrailerTag { using type = ObjectID RailroadBehavior::*; };
template struct MemberAccess<P362TrailerTag, &RailroadBehavior::m_trailerID>;
inline ObjectID RailroadBehavior::* access_member(P362TrailerTag);

struct P362NextIdTag { using type = ObjectID GameLogic::*; };
template struct MemberAccess<P362NextIdTag, &GameLogic::m_nextObjID>;
inline ObjectID GameLogic::* access_member(P362NextIdTag);

// Sloped ground, so that the height a car is set to is visible.
class P362Terrain : public oracle_wp51::OracleTerrainLogic {
public:
    Real getGroundHeight(Real x, Real y, Coord3D* normal = nullptr) const override {
        if (normal) { normal->x = 0.0f; normal->y = 0.0f; normal->z = 1.0f; }
        return x * 0.01f + y * 0.02f;
    }
};

static uint32_t g_state = 0x362362u;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static float spread(float r) { return (static_cast<float>(pick(20001)) / 10000.0f - 1.0f) * r; }

static std::string hx(float v) {
    uint32_t u;
    std::memcpy(&u, &v, 4);
    char b[9];
    std::snprintf(b, sizeof b, "%08x", u);
    return b;
}

static std::string fixture_ini() {
    std::string s;
    const char* locos[] = {
        "    WaitAtStationTime = 100\n",
        "    SpeedMax = 11\n    Acceleration = 1.07\n    Braking = 0.5\n    Friction = 0.9\n    WaitAtStationTime = 500\n",
        "    SpeedMax = 2\n    Braking = 0.8\n    WaitAtStationTime = 0\n",
    };
    for (int i = 0; i < 3; ++i) {
        s += "Object P362_Loco" + std::to_string(i) +
             "\n  KindOf = PRELOAD VEHICLE\n  Geometry = BOX\n  GeometryMajorRadius = " + (i == 1 ? "17.5" : "12") +
             "\n  GeometryMinorRadius = 5\n  GeometryHeight = 8\n  Body = ActiveBody ModuleTag_Body\n"
             "    MaxHealth = 100\n    InitialHealth = 100\n  End\n"
             "  Behavior = RailroadBehavior ModuleTag_Rail\n    IsLocomotive = Yes\n" + locos[i] + "  End\nEnd\n";
    }
    for (int i = 0; i < 2; ++i) {
        s += "Object P362_Car" + std::to_string(i) +
             "\n  KindOf = PRELOAD VEHICLE\n  Geometry = BOX\n  GeometryMajorRadius = " + (i == 1 ? "23.5" : "8") +
             "\n  GeometryMinorRadius = 5\n  GeometryHeight = 8\n  Body = ActiveBody ModuleTag_Body\n"
             "    MaxHealth = 100\n    InitialHealth = 100\n  End\n"
             "  Behavior = RailroadBehavior ModuleTag_Rail\n  End\nEnd\n";
    }
    return s;
}

static RailroadBehavior* railroad_of(Object* obj) {
    for (BehaviorModule** m = obj->getBehaviorModules(); m && *m; ++m)
        if (RailroadBehavior* r = dynamic_cast<RailroadBehavior*>(*m)) return r;
    return nullptr;
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_pkt362_railroad <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheTerrainLogic = NEW P362Terrain;
    TheTerrainLogic->init();
    if (!TheScriptEngine) {
        TheScriptEngine = NEW ScriptEngine;
        TheScriptEngine->init();
    }
    w.load_ini(fixture_ini());
    w.init_with_neutral_player();

    const std::string tmp = std::string(argv[1]) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    const int kTotal = 120;
    std::fprintf(out, "{\"vector_count\":%d,\"vectors\":[", kTotal);

    for (int v = 0; v < kTotal; ++v) {
        w.set_frame(10);
        std::ostringstream setup;
        TrainTrack* track = NEW TrainTrack;
        TrackPointList* points = track->getWritablePointList();
        const int npoints = 2 + static_cast<int>(pick(7));
        const bool looping = pick(2) == 0;
        Coord3D at{200.0f + spread(50.0f), 200.0f + spread(50.0f), spread(5.0f)};
        setup << looping << ' ' << npoints;
        float length = 0.0f;
        for (int i = 0; i < npoints; ++i) {
            TrackPoint p;
            if (i) {
                Coord3D next{at.x + spread(60.0f), at.y + spread(60.0f), at.z + spread(4.0f)};
                Coord3D d{at.x - next.x, at.y - next.y, at.z - next.z};
                const float step = d.length();
                length += step;
                p.m_distanceFromPrev = step;
                at = next;
            }
            p.m_distanceFromFirst = length;
            p.m_position = at;
            p.m_handle = 100 + i - (pick(6) == 0 && i ? 1 : 0);
            const uint32_t flags = pick(3) == 0 ? (1u << pick(4)) : 0u;
            p.m_isTunnelOrBridge = (flags & 1u) != 0;
            p.m_isStation = (flags & 2u) != 0;
            p.m_isDisembark = (flags & 4u) != 0;
            p.m_isPingPong = (flags & 8u) != 0;
            points->push_back(p);
            setup << ' ' << hx(at.x) << ' ' << hx(at.y) << ' ' << hx(at.z) << ' ' << hx(length) << ' ' << p.m_handle
                  << ' ' << flags;
        }
        track->m_length = length;
        track->m_isLooping = looping;

        const int count = 1 + static_cast<int>(pick(4));
        setup << ' ' << count;
        TheGameLogic->*access_member(P362NextIdTag()) = static_cast<ObjectID>(1);
        std::vector<Object*> cars;
        std::vector<RailroadBehavior*> rails;
        for (int k = 0; k < count; ++k) {
            const int tmpl = k == 0 ? static_cast<int>(pick(3)) : 3 + static_cast<int>(pick(2));
            const std::string name = tmpl < 3 ? "P362_Loco" + std::to_string(tmpl) : "P362_Car" + std::to_string(tmpl - 3);
            const Coord3D pos{200.0f + spread(60.0f), 200.0f + spread(60.0f), spread(5.0f)};
            const float angle = spread(3.0f);
            Object* obj = w.spawn_object(name.c_str(), w.team_a, pos, angle);
            if (!obj || !railroad_of(obj)) {
                std::fprintf(stderr, "no train %s\n", name.c_str());
                return 1;
            }
            RailroadBehavior* r = railroad_of(obj);
            track->incReference();
            r->*access_member(P362TrackTag()) = track;
            r->*access_member(P362LoadedTag()) = TRUE;
            if (k) rails[k - 1]->*access_member(P362TrailerTag()) = obj->getID();
            cars.push_back(obj);
            rails.push_back(r);
            setup << ' ' << tmpl << ' ' << obj->getID() << ' ' << hx(pos.x) << ' ' << hx(pos.y) << ' ' << hx(pos.z)
                  << ' ' << hx(angle);
        }

        std::fprintf(out, "%s\n{\"v\":%d,\"setup\":\"%s\",\"rows\":[", v ? "," : "", v, setup.str().c_str());
        const int frames = 90;
        for (int f = 0; f < frames; ++f) {
            w.set_frame(11 + f);
            for (RailroadBehavior* r : rails) r->update();
            std::ostringstream row;
            bool gone = false;
            for (int k = 0; k < count; ++k) {
                const Matrix3D* m = cars[k]->getTransformMatrix();
                for (int a = 0; a < 3; ++a)
                    for (int b = 0; b < 4; ++b) row << hx((*m)[a][b]) << (a == 2 && b == 3 ? "" : ",");
                row << (cars[k]->isDestroyed() ? "x " : " ");
                gone = gone || cars[k]->isDestroyed();
            }
            const bool last = gone || f + 1 == frames;
            if (last || f % 11 == 0) {
                for (RailroadBehavior* r : rails) {
                    row << oracle_wp51::World::snapshot_save_hex(r) << ':' << oracle_wp51::World::snapshot_crc(r) << ' ';
                }
            }
            std::fprintf(out, "%s\n\"%s\"", f ? "," : "", row.str().c_str());
            if (gone) break;
        }
        std::fprintf(out, "]}");
        for (Object* obj : cars) TheGameLogic->destroyObject(obj);
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return std::rename(tmp.c_str(), argv[1]) == 0 ? 0 : 1;
}
