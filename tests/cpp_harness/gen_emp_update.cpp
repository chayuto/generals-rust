// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for `EMPUpdate` and `LeafletDropBehavior` (`PKT-324`), run on the
// unmodified reference modules in `oracle_wp51::World`:
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_emp_update.cpp -o /tmp/gen --opt O0
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_emp_update.cpp -o /tmp/gen --opt O2
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_emp_update.cpp -o /tmp/gen --opt O2 --sanitize
//   /tmp/gen docs/golden_vectors/EMPUpdate.json
// The three builds write identical files.
//
// Synthetic templates. Per step: the sleep returned, the next call frame, the logic
// seed CRC, the pulse's death, orientation and drawable scale, and each victim's
// `DISABLED_EMP` expiry and death. Per vector: save bytes and `XferCRC`.
// Not covered: tints, the particle systems themselves, and the leaflet effect.

#include "oracle_wp51_world.h"

#include "Common/RandomValue.h"
#include "Common/ThingFactory.h"
#include "GameClient/Drawable.h"
#include "GameClient/ParticleSys.h"
#include "GameLogic/Damage.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/EMPUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <sstream>
#include <string>
#include <vector>

static uint32_t g_state = 0x3240c0deu;
static uint32_t pick(uint32_t n) {
    g_state ^= g_state << 13;
    g_state ^= g_state >> 17;
    g_state ^= g_state << 5;
    return g_state % n;
}
static uint32_t bits(Real v) {
    uint32_t u;
    std::memcpy(&u, &v, 4);
    return u;
}
static void die(const char* why) {
    std::fprintf(stderr, "gen_emp_update: %s\n", why);
    std::exit(1);
}

static const int kPulses = 12;
static const int kLeaflets = 6;
static const int kVictimKinds = 8;
static const char* const kVictimKind[kVictimKinds] = {
    "VEHICLE", "STRUCTURE FS_SUPERWEAPON", "STRUCTURE FS_POWER", "INFANTRY",
    "INFANTRY SPAWNS_ARE_THE_WEAPONS", "VEHICLE AIRCRAFT", "VEHICLE AIRCRAFT EMP_HARDENED",
    "AIRCRAFT"};
static const char* const kGeometry[kVictimKinds] = {
    "  Geometry = BOX\n  GeometryMajorRadius = 12.0\n  GeometryMinorRadius = 9.0\n  GeometryHeight = 7.5\n",
    "  Geometry = BOX\n  GeometryMajorRadius = 30.0\n  GeometryMinorRadius = 20.0\n  GeometryHeight = 24.0\n",
    "  Geometry = CYLINDER\n  GeometryMajorRadius = 18.0\n  GeometryHeight = 15.5\n",
    "  Geometry = CYLINDER\n  GeometryMajorRadius = 3.0\n  GeometryHeight = 6.0\n",
    "  Geometry = SPHERE\n  GeometryMajorRadius = 14.0\n",
    "  Geometry = CYLINDER\n  GeometryMajorRadius = 10.0\n  GeometryHeight = 5.0\n",
    "  Geometry = SPHERE\n  GeometryMajorRadius = 8.0\n",
    "  Geometry = BOX\n  GeometryMajorRadius = 6.0\n  GeometryMinorRadius = 6.0\n  GeometryHeight = 4.0\n"};

static std::string module_line(const char* name, const std::string& body) {
    return std::string("  Behavior = ") + name + " ModuleTag_01\n" + body + "  End\n";
}

static std::string object_block(const std::string& name, const std::string& body) {
    return "Object " + name + "\n" + body + "End\n";
}

static std::string fixture_ini() {
    std::string s;
    const std::string active = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n";
    for (int i = 0; i < kVictimKinds; ++i) {
        s += object_block("EV_" + std::to_string(i),
                          std::string("  KindOf = ") + kVictimKind[i] + "\n" + kGeometry[i] + active);
    }
    s += object_block("EV_PRODUCER",
                      "  KindOf = VEHICLE AIRCRAFT\n" + active +
                          "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n");
    static const char* const kLife[] = {"100", "200", "300", "400"};
    static const char* const kPlay[] = {"33", "66", "100", "0"};
    static const char* const kFade[] = {"0", "33", "100", "133"};
    static const char* const kDisabled[] = {"0", "500", "1000", "10000"};
    static const char* const kRadius[] = {"0.0", "10.0", "60.0", "200.0"};
    static const char* const kSparks[] = {"0.001", "0.01", "0.0"};
    for (int i = 0; i < kPulses; ++i) {
        std::string d;
        d += std::string("    Lifetime = ") + kLife[pick(4)] + "\n";
        d += std::string("    StartFadeTime = ") + kPlay[(i + i / 4) % 4] + "\n";
        d += std::string("    DisabledDuration = ") + kDisabled[1 + pick(3)] + "\n";
        d += "    StartScale = 0.5\n";
        d += std::string("    TargetScaleMin = ") + (pick(2) ? "1.5" : "3.0") + "\n";
        d += "    TargetScaleMax = 4.25\n";
        d += std::string("    EffectRadius = ") + kRadius[i < 4 ? i : 2 + pick(2)] + "\n";
        if (i % 3 != 0) d += "    DisableFXParticleSystem = EMP_PS\n";
        d += std::string("    SparksPerCubicFoot = ") + kSparks[i % 3] + "\n";
        if (i % 2 == 0) d += "    DoesNotAffect = ALLIES\n";
        if (i % 4 >= 2) d += "    DoesNotAffectMyOwnBuildings = Yes\n";
        s += object_block("EP_" + std::to_string(i), active + module_line("EMPUpdate", d));
    }
    for (int i = 0; i < kLeaflets; ++i) {
        std::string d;
        d += std::string("    Delay = ") + kFade[i % 4] + "\n";
        d += std::string("    DisabledDuration = ") + kDisabled[i % 4] + "\n";
        d += std::string("    AffectRadius = ") + kRadius[(i + 1) % 4] + "\n";
        s += object_block("EL_" + std::to_string(i), active + module_line("LeafletDropBehavior", d));
    }
    return s;
}

template <typename T>
static T* find_behavior(Object* obj) {
    for (BehaviorModule** m = obj->getBehaviorModules(); m && *m; ++m) {
        if (T* typed = dynamic_cast<T*>(*m)) return typed;
    }
    return nullptr;
}

static std::string num(uint32_t v) { return std::to_string(v); }


int main(int argc, char** argv) {
    if (argc < 2) die("usage: gen_emp_update <out.json>");
    oracle_wp51::World w;
    TheParticleSystemManager->newTemplate("EMP_PS");
    if (!TheParticleSystemManager->findTemplate("EMP_PS")) die("missing particle template");
    const std::string ini = fixture_ini();
    w.load_ini(ini);
    TheThingFactory->postProcessLoad();
    w.init_with_neutral_player();
    ThePartitionManager->revealMapForPlayerPermanently(1);
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(1));

    FILE* out = std::fopen(argv[1], "w");
    if (!out) die("cannot open output");
    std::string escaped;
    for (char c : ini) {
        if (c == '\n') escaped += "\\n";
        else escaped += c;
    }
    const int kTotal = 400;
    std::fprintf(out, "{\"packet\":\"PKT-324\",\"vector_count\":%d,\n\"ini\":\"%s\",\n\"vectors\":[",
                 kTotal, escaped.c_str());

    Team* teams[2] = {w.team_a, w.team_b};
    for (int i = 0; i < kTotal; ++i) {
        const int leaf = (i % 4 == 3) ? 1 : 0;
        const int variant = static_cast<int>(leaf ? pick(kLeaflets) : pick(kPulses));
        const uint32_t seed = 1 + pick(0x7fffffffu);
        const UnsignedInt start = 100 + pick(100000);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1));
        InitRandom(seed);
        w.set_frame(start);

        const int producer_mode = static_cast<int>(pick(4));  // 0: none
        Object* producer = nullptr;
        if (producer_mode) producer = w.spawn_object("EV_PRODUCER", w.team_a, Coord3D{50, 50, 80});

        const int count = 1 + static_cast<int>(pick(7));
        std::vector<Object*> victims;
        std::string inputs;
        for (int k = 0; k < count; ++k) {
            const int kind = static_cast<int>(pick(kVictimKinds));
            const int team = static_cast<int>(pick(2));
            const int airborne = (kind >= 5) ? static_cast<int>(pick(4) != 0) : static_cast<int>(pick(12) == 0);
            Coord3D p;
            const int spread = pick(2) ? 40 : 140;
            p.x = static_cast<Real>(500 + static_cast<int>(pick(2 * spread + 1)) - spread) + 0.25f;
            p.y = static_cast<Real>(500 + static_cast<int>(pick(2 * spread + 1)) - spread) - 0.125f;
            p.z = static_cast<Real>(pick(3) ? 0 : static_cast<int>(pick(60)));
            Object* v = w.spawn_object(("EV_" + std::to_string(kind)).c_str(), teams[team], p);
            if (airborne) v->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_AIRBORNE_TARGET));
            victims.push_back(v);
            inputs += num(kind) + "," + num(team) + "," + num(airborne) + "," + num(bits(p.x)) + "," +
                      num(bits(p.y)) + "," + num(bits(p.z)) + ";";
        }
        int intended = -1;
        if (producer && pick(4) != 0) {
            intended = static_cast<int>(pick(count));
            producer->getAI()->setCurrentVictim(victims[intended]);
        }

        Coord3D pos;
        pos.x = 500.0f + static_cast<Real>(pick(21)) - 10.0f;
        pos.y = 500.0f + static_cast<Real>(pick(21)) - 10.0f;
        pos.z = static_cast<Real>(pick(3) ? 0 : static_cast<int>(pick(40)));
        const int team = static_cast<int>(pick(2));
        const std::string tmpl = (leaf ? "EL_" : "EP_") + std::to_string(variant);
        Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(tmpl.c_str()), teams[team]);
        o->setPosition(&pos);
        if (producer) o->setProducer(producer);
        ThePartitionManager->update();

        UpdateModule* m = leaf ? static_cast<UpdateModule*>(find_behavior<LeafletDropBehavior>(o))
                               : static_cast<UpdateModule*>(find_behavior<EMPUpdate>(o));
        if (!m) die("missing module");
        const int die_step = (leaf && pick(2)) ? static_cast<int>(pick(8)) : -1;

        std::string rows;
        UnsignedInt frame = start;
        UnsignedInt next_call = 0;
        const int steps = 11;
        for (int step = -1; step < steps; ++step) {
            uint32_t ret = 0;
            if (step >= 0) {
                frame += 1;
                w.set_frame(frame);
                if (step == die_step) o->kill();
                // The pulse stops being called once it has killed itself.
                if (!o->isEffectivelyDead() && next_call <= frame) {
                    ret = static_cast<uint32_t>(m->update());
                    const uint32_t sleep = ret < 1 ? 1 : ret;
                    next_call = frame + sleep;
                    if (next_call > UPDATE_SLEEP_FOREVER) next_call = UPDATE_SLEEP_FOREVER;
                }
            }
            Drawable* dr = o->getDrawable();
            rows += num(ret) + ":" + num(GetGameLogicRandomSeedCRC()) + ":" +
                    num(o->isEffectivelyDead() ? 1 : 0) + ":" + num(bits(o->getOrientation())) + ":" +
                    num(leaf || !dr ? 0 : bits(dr->getInstanceScale())) + ":";
            for (Object* v : victims) {
                rows += num(v->getDisabledUntil(DISABLED_EMP)) + "/" + num(v->isEffectivelyDead() ? 1 : 0) + ",";
            }
            rows += "|";
        }
        uint32_t crc = 0;
        const std::string hex = oracle_wp51::World::snapshot_save_hex(m);
        crc = oracle_wp51::World::snapshot_crc(m);

        std::fprintf(out,
                     "%s\n{\"leaf\":%d,\"variant\":%d,\"seed\":%u,\"start\":%u,\"producer\":%d,\"intended\":%d,"
                     "\"team\":%d,\"die_step\":%d,\"x\":%u,\"y\":%u,\"z\":%u,\"victims\":\"%s\",\"save\":\"%s\","
                     "\"crc\":%u,\"rows\":\"%s\"}",
                     i ? "," : "", leaf, variant, seed, start, producer ? 1 : 0, intended + 1, team,
                     die_step + 1, bits(pos.x), bits(pos.y), bits(pos.z), inputs.c_str(), hex.c_str(),
                     crc, rows.c_str());

        TheGameLogic->destroyObject(o);
        for (Object* v : victims) TheGameLogic->destroyObject(v);
        if (producer) TheGameLogic->destroyObject(producer);
        w.flush_destroy_list();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return 0;
}
