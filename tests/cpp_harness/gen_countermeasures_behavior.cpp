// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-266 CountermeasuresBehavior: the unmodified module on aircraft
// with an unmodified PhysicsBehavior, told of missiles (objects with a
// DumbProjectileBehavior, whose diversion hook does nothing, and objects without one),
// launching flare objects with an unmodified PhysicsBehavior.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_countermeasures_behavior.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-266.json
//
// A step advances the frame, runs the module's update and then one operation. After every
// step a row records the logic seed, the answer of the operation, and for
// every object its position bits, the countermeasures save bytes, CRC and isActive, and
// its physics save bytes and CRC. Synthetic data only.
//
// Not covered: loading a save, the diversion of a real missile (the jet taxi reload and the
// missile hooks belong to their modules), flare particles.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "Common/Upgrade.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/CountermeasuresBehavior.h"
#include "GameLogic/Module/PhysicsUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <map>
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

struct PlaneData {
    int volley;
    const char* arc;
    const char* factor;
    int between;
    int volleys;
    int reload;
    const char* evasion;
    int latency;
    const char* flare;
};

static const int kPlanes = 8;
static const PlaneData kData[kPlanes] = {
    {2, "60", "2.0", 200, 3, 1000, "100%", 100, "CM_Flare"},
    {3, "90", "1.0", 100, 2, 300, "100%", 200, "CM_Flare"},
    {1, "45", "0.5", 0, 4, 500, "100%", 0, "CM_Flare"},
    {4, "33.5", "1.5", 66, 2, 0, "75%", 66, "CM_Flare"},
    {0, "60", "1.0", 100, 3, 200, "100%", 100, "CM_Flare"},
    {2, "180", "3.0", 33, 2, 133, "50%", 33, "CM_Flare"},
    {2, "20", "1.0", 100, 3, 400, "0%", 100, "CM_Flare"},
    {3, "270", "1.25", 100, 3, 400, "100%", 133, "CM_NoSuchFlare"},
};

static std::string objects_ini() {
    std::ostringstream s;
    const char* geom = "  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  GeometryHeight = 8\n  GeometryIsSmall = No\n";
    const char* body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 500\n    InitialHealth = 500\n  End\n";
    s << "Object CM_Flare\n  KindOf = INERT\n" << geom
      << "  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\nEnd\n";
    s << "Object CM_Missile\n  KindOf = PROJECTILE SMALL_MISSILE\n" << geom << body
      << "  Behavior = DumbProjectileBehavior ModuleTag_Proj\n  End\nEnd\n";
    s << "Object CM_Junk\n  KindOf = INERT\n" << geom << "End\n";
    for (int i = 0; i < kPlanes; ++i) {
        const PlaneData& d = kData[i];
        s << "Object CM_Plane" << i << "\n  KindOf = SELECTABLE VEHICLE AIRCRAFT\n" << geom << body
          << "  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 50\n  End\n"
          << "  Behavior = CountermeasuresBehavior ModuleTag_CM\n    TriggeredBy = U_CM\n"
          << "    FlareTemplateName = " << d.flare << "\n    VolleySize = " << d.volley
          << "\n    VolleyArcAngle = " << d.arc << "\n    VolleyVelocityFactor = " << d.factor
          << "\n    DelayBetweenVolleys = " << d.between << "\n    NumberOfVolleys = " << d.volleys
          << "\n    ReloadTime = " << d.reload << "\n    EvasionRate = " << d.evasion
          << "\n    ReactionLaunchLatency = " << d.latency << "\n    MissileDecoyDelay = 500\n  End\nEnd\n";
    }
    return s.str();
}

static const char* kUpgrades = "Upgrade U_CM\n  Type = OBJECT\nEnd\n";

static CountermeasuresBehavior* module_of(Object* o) {
    if (!o) return nullptr;
    static NameKeyType key = NAMEKEY("CountermeasuresBehavior");
    return static_cast<CountermeasuresBehavior*>(o->findUpdateModule(key));
}

static std::map<ObjectID, Object*> live_objects() {
    std::map<ObjectID, Object*> live;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
    return live;
}

static std::string row(const std::string& did) {
    std::ostringstream s;
    s << hex32(GetGameLogicRandomSeedCRC()) << ';' << did;
    for (auto& [id, o] : live_objects()) {
        s << ";" << static_cast<unsigned>(id) << ":" << bits(o->getPosition()->x) << ','
          << bits(o->getPosition()->y) << ',' << bits(o->getPosition()->z) << ',' << bits(o->getOrientation());
        if (CountermeasuresBehavior* m = module_of(o)) {
            uint32_t unused = 0;
            s << ":m" << hex32(oracle_wp51::World::snapshot_crc(m)) << ","
              << oracle_wp51::World::snapshot_save_hex(m, &unused) << (m->isActive() ? "+" : "-");
        }
        if (PhysicsBehavior* p = o->getPhysics()) {
            uint32_t unused = 0;
            s << ":p" << hex32(oracle_wp51::World::snapshot_crc(p)) << ","
              << oracle_wp51::World::snapshot_save_hex(p, &unused);
        }
    }
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_countermeasures_behavior <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    w.load_ini(kUpgrades);
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Team* teams[3] = {w.team_a, w.team_b, ThePlayerList->getNeutralPlayer()->getDefaultTeam()};
    const UpgradeTemplate* upgrade = TheUpgradeCenter->findUpgrade("U_CM");
    if (!upgrade) return 3;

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

    const int kScenarios = 80;
    const int kSteps = 60;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"upgrades\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini()).c_str(), escape(kUpgrades).c_str());

    int flares = 0, found = 0, killed = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt start = 1 + pick(400);
        UnsignedInt frame = start;
        const UnsignedInt seed = 1 + pick(1000000000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));

        const int kind = scenario % kPlanes;
        const int team = static_cast<int>(pick(3));
        const Real x = 300.0f + pick(800) * 0.5f, y = 300.0f + pick(800) * 0.5f;
        const Real z = 50.0f + pick(100);
        const Real angle = (static_cast<int>(pick(6284)) - 3142) / 1000.0f;
        Object* plane = TheThingFactory->newObject(
            TheThingFactory->findTemplate(("CM_Plane" + std::to_string(kind)).c_str()), teams[team]);
        Coord3D pos = {x, y, z};
        plane->setPosition(&pos);
        plane->setOrientation(angle);
        const ObjectID plane_id = plane->getID();
        ThePartitionManager->update();
        InitRandom(seed);

        std::ostringstream ops, rows;
        rows << row("");
        for (int step = 0; step < kSteps; ++step) {
            const uint32_t roll = pick(100);
            char op = roll < 52 ? 'U' : roll < 66 ? 'R' : roll < 74 ? 'C' : roll < 76 ? 'L' : roll < 81 ? 'K'
                    : roll < 83 ? 'G' : roll < 87 ? 'A' : roll < 94 ? 'P' : roll < 99 ? 'O' : 'V';
            if (step == 0) op = pick(5) ? 'G' : 'U';
            if (step == 1) op = pick(5) ? 'A' : 'U';
            if (step == 2) op = 'R';
            unsigned a = 0, b = 0, c = 0;
            ThePartitionManager->update();
            std::string did;
            plane = TheGameLogic->findObjectByID(plane_id);
            CountermeasuresBehavior* m = module_of(plane);
            // Each step is a frame with the module's update, rarely skipping some frames.
            frame += pick(30) ? 1 : 1 + pick(40);
            TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
            a = frame;
            if (m) did = std::to_string(static_cast<unsigned>(m->update())) + ",";
            TheGameLogic->processDestroyList();
            if (op == 'R') {
                b = pick(5) == 0;
                Object* missile = TheThingFactory->newObject(
                    TheThingFactory->findTemplate(b ? "CM_Junk" : "CM_Missile"), teams[(team + 1) % 3]);
                if (m) {
                    m->reportMissileForCountermeasures(missile);
                    if (pick(8) == 0) m->reportMissileForCountermeasures(nullptr);
                }
                // The missile is only needed for the report.
                TheGameLogic->destroyObject(missile);
            } else if (op == 'C') {
                if (m) {
                    const ObjectID id = m->calculateCountermeasureToDivertTo(*plane);
                    found += id != INVALID_ID;
                    did += std::to_string(static_cast<unsigned>(id));
                }
            } else if (op == 'L') {
                if (m) m->reloadCountermeasures();
            } else if (op == 'K') {
                std::vector<Object*> alive;
                for (auto& [id, o] : live_objects())
                    if (id != plane_id) alive.push_back(o);
                b = pick(1000);
                // Mostly the newest, which the diversion looks at first.
                if (!alive.empty()) {
                    const size_t at = b % 2 ? alive.size() - 1 : (b / 2) % alive.size();
                    TheGameLogic->destroyObject(alive[at]);
                    ++killed;
                }
            } else if (op == 'G') {
                if (plane) plane->giveUpgrade(upgrade);
            } else if (op == 'A') {
                b = step == 1 || pick(3) != 0;
                if (plane) plane->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_AIRBORNE_TARGET), b != 0);
            } else if (op == 'P') {
                b = pick(400);
                c = pick(400);
                Coord3D force = {static_cast<Real>(b) - 200.0f, static_cast<Real>(c) - 200.0f, 0.0f};
                if (plane) {
                    plane->getPhysics()->applyMotiveForce(&force);
                    plane->getPhysics()->update();
                }
            } else if (op == 'O') {
                const Real turned = (static_cast<int>(pick(6284)) - 3142) / 1000.0f;
                b = bits(turned);
                c = pick(800);
                if (plane) {
                    plane->setOrientation(turned);
                    Coord3D to = *plane->getPosition();
                    to.x = 300.0f + c * 0.5f;
                    plane->setPosition(&to);
                }
            } else if (op == 'V') {
                if (plane) plane->kill();
            }
            TheGameLogic->processDestroyList();
            ops << (step ? "|" : "") << op << a << '.' << b << '.' << c;
            rows << "|" << row(did);
        }

        for (auto& [id, o] : live_objects())
            if (id != plane_id) ++flares;

        std::fprintf(out, "%s{\"i\":%d,\"start\":%u,\"seed\":%u,\"kind\":%d,\"team\":%d,\"x\":%u,\"y\":%u,"
                          "\"z\":%u,\"angle\":%u,\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, start, seed, kind, team, bits(x), bits(y), bits(z),
                     bits(angle), ops.str().c_str(), rows.str().c_str());

        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), argv[1]);
    std::fprintf(stderr, "flares %d found %d killed %d\n", flares, found, killed);
    return 0;
}
