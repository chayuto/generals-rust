// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-335 HijackerUpdate: the unmodified module and the hijack collide
// that arms it, on hijackers among enemy vehicles.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_hijacker_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-335.json
//
// Each vector is a script of operations. After every operation a row records the logic
// seed, every live object (id, template, status, position, veterancy, experience, health,
// team, container, found by the partition manager) and each hijacker module's save bytes
// and CRC. The ground is flat at height 0.
//
// Not covered: a hijacker with an AI, a parachute without a contain module (the reference
// dereferences it) and loading a save.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameLogic/ExperienceTracker.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/CollideModule.h"
#include "GameLogic/Module/HijackerUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <map>
#include <sstream>
#include <string>
#include <vector>

struct SnapshotLoadPostTag { using type = void (Snapshot::*)(); };
template struct MemberAccess<SnapshotLoadPostTag, &Snapshot::loadPostProcess>;
inline void (Snapshot::*access_member(SnapshotLoadPostTag))();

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

static const char* const kTemplates[] = {"HJ_Jacker", "HJ_Walker", "HJ_Tank", "HJ_Car", "HJ_Chute"};
static const int kTemplateCount = 5;

static std::string object_ini(const char* name, const char* kind_of, int health, const std::string& rest) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = 4\n  GeometryHeight = 6\n  GeometryIsSmall = No\n"
      << "  VisionRange = " << health << "\n  ShroudClearingRange = " << health + 10 << "\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = " << health << "\n    InitialHealth = " << health
      << "\n  End\n"
      << "  IsTrainable = Yes\n  ExperienceRequired = 0 50 100 200\n  ExperienceValue = 1 2 3 4\n"
      << rest << "End\n";
    return s.str();
}

static std::string jacker(const char* name, const char* parachute, int health) {
    return object_ini(name, "SELECTABLE INFANTRY", health,
                      std::string("  TransportSlotCount = 1\n  Behavior = HijackerUpdate ModuleTag_Hijack\n") + parachute +
                          "  End\n  Behavior = ConvertToHijackedVehicleCrateCollide ModuleTag_Collide\n  End\n");
}

static const char* const kAi = "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n";

static std::string objects_ini() {
    return jacker("HJ_Jacker", "    ParachuteName = HJ_Chute\n", 50) + jacker("HJ_Walker", "", 60) +
           object_ini("HJ_Tank", "SELECTABLE VEHICLE", 200,
                      std::string(kAi) + "  Behavior = EjectPilotDie ModuleTag_Eject\n  End\n") +
           object_ini("HJ_Car", "SELECTABLE VEHICLE", 150, kAi) +
           object_ini("HJ_Chute", "PARACHUTE", 20,
                      "  Behavior = TransportContain ModuleTag_Contain\n    Slots = 1\n"
                      "    AllowInsideKindOf = INFANTRY\n  End\n");
}

static int template_index(const Object* o) {
    for (int i = 0; i < kTemplateCount; ++i)
        if (o->getTemplate()->getName() == kTemplates[i]) return i;
    return -1;
}

static HijackerUpdate* module_of(Object* o) {
    if (!o) return nullptr;
    static NameKeyType key = NAMEKEY("HijackerUpdate");
    return static_cast<HijackerUpdate*>(o->findUpdateModule(key));
}

static Bool in_partition(Object* o) {
    ObjectIterator* it = ThePartitionManager->iterateObjectsInRange(o->getPosition(), 1.0f, FROM_CENTER_2D);
    MemoryPoolObjectHolder holder(it);
    for (Object* other = it->first(); other; other = it->next())
        if (other == o) return TRUE;
    return FALSE;
}

static std::string row(Team* const teams[3]) {
    ThePartitionManager->update();
    std::ostringstream s;
    s << hex32(GetGameLogicRandomSeedCRC());
    std::map<ObjectID, Object*> live;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
    for (auto& [id, o] : live) {
        std::string status;
        for (int bit = 0; bit < OBJECT_STATUS_COUNT; ++bit)
            if (o->getStatusBits().test(bit)) status += std::to_string(bit) + ".";
        int team = -1;
        for (int i = 0; i < 3; ++i)
            if (o->getTeam() == teams[i]) team = i;
        const Coord3D* p = o->getPosition();
        s << ";" << static_cast<unsigned>(id) << ":" << template_index(o) << ":" << status << ":" << hex32(bits(p->x))
          << "," << hex32(bits(p->y)) << "," << hex32(bits(p->z)) << ":"
          << static_cast<int>(o->getVeterancyLevel()) << ":" << o->getExperienceTracker()->getCurrentExperience() << ":"
          << hex32(bits(o->getBodyModule()->getHealth())) << ":" << team << ":"
          << (o->getContainedBy() ? static_cast<unsigned>(o->getContainedBy()->getID()) : 0u) << ":"
          << (in_partition(o) ? 1 : 0);
        if (HijackerUpdate* m = module_of(o)) {
            uint32_t unused = 0;
            const std::string save = oracle_wp51::World::snapshot_save_hex(m, &unused);
            s << ":m" << hex32(oracle_wp51::World::snapshot_crc(m)) << "," << save;
        }
    }
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_hijacker_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheTerrainLogic = NEW oracle_wp51::OracleTerrainLogic;
    TheTerrainLogic->init();
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Team* neutral = ThePlayerList->getNeutralPlayer()->getDefaultTeam();
    Team* teams[3] = {w.team_a, w.team_b, neutral};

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

    const int kScenarios = 250;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini()).c_str());

    int hijacks = 0, rides = 0, walks = 0, drops = 0, removed = 0, reloads = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 1 + pick(100000);
        const UnsignedInt seed = 1 + pick(1000000000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));

        std::ostringstream spawns;
        std::vector<ObjectID> ids;
        // Two hijackers, then four vehicles.
        const int kinds[6] = {0, 1, 2, 2, 2, 3};
        for (int i = 0; i < 6; ++i) {
            const int team = i < 2 ? 0 : 1;
            const Real x = 300.0f + pick(400) * 0.5f, y = 300.0f + pick(400) * 0.5f;
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(kTemplates[kinds[i]]), teams[team]);
            Coord3D pos = {x, y, 0.0f};
            o->setPosition(&pos);
            spawns << (i ? " " : "") << kinds[i] << "," << team << "," << bits(x) << "," << bits(y);
            ids.push_back(o->getID());
        }

        std::ostringstream ops, rows;
        rows << row(teams);
        const int steps = 30;
        for (int step = 0; step < steps; ++step) {
            char op = 'U';
            const uint32_t roll = pick(100);
            if (roll < 22) op = 'C';
            else if (roll < 52) op = 'U';
            else if (roll < 68) op = 'M';
            else if (roll < 76) op = 'V';
            else if (roll < 84) op = 'K';
            else if (roll < 87) op = 'D';
            else if (roll < 94) op = 'S';
            else op = 'P';
            const unsigned who = static_cast<unsigned>(ids[pick(2)]);
            const unsigned vehicle = static_cast<unsigned>(ids[2 + pick(4)]);
            unsigned a = who, b = vehicle, c = 0;
            Object* me = TheGameLogic->findObjectByID(static_cast<ObjectID>(who));
            Object* other = TheGameLogic->findObjectByID(static_cast<ObjectID>(vehicle));
            ThePartitionManager->update();
            if (op == 'C') {
                if (me && other && !me->getContainedBy() && !me->testStatus(OBJECT_STATUS_MASKED)) {
                    const Bool was_hijacked = other->testStatus(OBJECT_STATUS_HIJACKED);
                    Coord3D pos = *other->getPosition(), normal = {0.0f, 0.0f, 1.0f};
                    for (BehaviorModule** m = me->getBehaviorModules(); *m; ++m)
                        if (CollideModuleInterface* collide = (*m)->getCollide()) collide->onCollide(other, &pos, &normal);
                    if (!was_hijacked && other->testStatus(OBJECT_STATUS_HIJACKED)) ++hijacks;
                } else {
                    c = 1;
                }
            } else if (op == 'U') {
                if (HijackerUpdate* m = module_of(me)) {
                    const Bool masked = me->testStatus(OBJECT_STATUS_MASKED);
                    const ObjectID target = m->getTargetObject() ? m->getTargetObject()->getID() : INVALID_ID;
                    m->update();
                    if (masked && target != INVALID_ID) ++rides;
                    if (masked && me->getContainedBy()) ++drops;
                    else if (masked && !me->testStatus(OBJECT_STATUS_MASKED)) ++walks;
                }
            } else if (op == 'M') {
                c = pick(2) == 0 ? 60 + pick(80) : 0;
                a = 300 + pick(200);
                const unsigned y = 300 + pick(200);
                ops << (step ? " " : "") << op << a << "." << b << "." << c << "." << y;
                if (other) {
                    Coord3D pos = {static_cast<Real>(a), static_cast<Real>(y), static_cast<Real>(c)};
                    other->setPosition(&pos);
                }
            } else if (op == 'V') {
                if (pick(2) == 0) a = vehicle;
                b = pick(4);
                if (Object* o = TheGameLogic->findObjectByID(static_cast<ObjectID>(a)))
                    o->getExperienceTracker()->setVeterancyLevel(static_cast<VeterancyLevel>(b));
            } else if (op == 'K' || op == 'D') {
                if (other) {
                    TheGameLogic->destroyObject(other);
                    ++removed;
                }
            } else if (op == 'S') {
                // Set the target (0 for none) and the two flags.
                if (pick(4) == 0) b = 0;
                c = pick(4);
                if (HijackerUpdate* m = module_of(me)) {
                    m->setTargetObject(b ? TheGameLogic->findObjectByID(static_cast<ObjectID>(b)) : nullptr);
                    m->setUpdate((c & 1) ? TRUE : FALSE);
                    m->setIsInVehicle((c & 2) ? TRUE : FALSE);
                }
            } else if (HijackerUpdate* m = module_of(me)) {
                (static_cast<Snapshot*>(m)->*access_member(SnapshotLoadPostTag()))();
                ++reloads;
            }
            // `D` leaves the destroyed object findable until the next operation ends.
            if (op != 'D') TheGameLogic->processDestroyList();
            if (op != 'M') ops << (step ? " " : "") << op << a << "." << b << "." << c << ".0";
            rows << "|" << row(teams);
        }
        std::fprintf(out, "%s{\"i\":%d,\"frame\":%u,\"seed\":%u,\"spawns\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     spawns.str().c_str(), ops.str().c_str(), rows.str().c_str());

        TheGameLogic->processDestroyList();
        std::vector<Object*> rest;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) rest.push_back(o);
        for (Object* o : rest) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    if (std::fclose(out) != 0) return 1;
    std::fprintf(stderr, "hijacks %d rides %d walks %d drops %d removed %d reloads %d\n", hijacks, rides, walks, drops,
                 removed, reloads);
    if (!hijacks || !rides || !walks || !drops || !reloads) return 5;
    return std::rename(tmp.c_str(), argv[1]) ? 1 : 0;
}
