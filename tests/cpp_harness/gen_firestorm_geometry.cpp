// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for `FirestormDynamicGeometryInfoUpdate` (`PKT-328`), run on the
// unmodified reference module in `oracle_wp51::World`:
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_firestorm_geometry.cpp -o /tmp/gen --opt O0
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_firestorm_geometry.cpp -o /tmp/gen --opt O2
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_firestorm_geometry.cpp -o /tmp/gen --opt O2 --sanitize
//   /tmp/gen docs/golden_vectors/FirestormDynamicGeometryInfoUpdate.json
// The three builds write identical files.
//
// Synthetic templates; the storms are `ALWAYS_VISIBLE` so that the local player's shroud
// does not drop the `FXList`. Per step: the sleep returned, the logic seed CRC, the major
// radius and height, the `FXList` calls, the player's firestorm count and each
// object's health. Per vector: save bytes and `XferCRC`.
// Not covered: particle systems (none are named, as headless retail loads no particle
// templates) and the scorch mark.

#include "oracle_wp51_world.h"

#include "Common/AcademyStats.h"
#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/ThingFactory.h"
#include "GameClient/FXList.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/FirestormDynamicGeometryInfoUpdate.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

struct FsCountTag { using type = UnsignedInt AcademyStats::*; };
template struct MemberAccess<FsCountTag, &AcademyStats::m_firestormsCreated>;
inline UnsignedInt AcademyStats::* access_member(FsCountTag);

static uint32_t g_state = 0x3280c0deu;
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
    std::fprintf(stderr, "gen_firestorm_geometry: %s\n", why);
    std::exit(1);
}
static std::string num(uint32_t v) { return std::to_string(v); }

static std::string g_fx;
class RecordingFx : public FXNugget {
public:
    void doFXPos(const Coord3D* p, const Matrix3D*, const Real, const Coord3D*, const Real) const override {
        g_fx += num(bits(p->x)) + "," + num(bits(p->y)) + "," + num(bits(p->z)) + ";";
    }
    void doFXObj(const Object* primary, const Object* = nullptr) const override {
        doFXPos(primary->getPosition(), nullptr, 0.0f, nullptr, 0.0f);
    }
protected:
    MemoryPool* getObjectMemoryPool() override { return nullptr; }
};
static RecordingFx g_nugget;

static const int kStorms = 24;

static std::string fixture_ini() {
    std::string s;
    const std::string active =
        "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 500.0\n    InitialHealth = 500.0\n  End\n";
    s += "Object FSV_CYL\n  KindOf = VEHICLE\n  Geometry = CYLINDER\n  GeometryMajorRadius = 6.0\n"
         "  GeometryHeight = 8.0\n" + active + "End\n";
    s += "Object FSV_BOX\n  KindOf = STRUCTURE\n  Geometry = BOX\n  GeometryMajorRadius = 14.0\n"
         "  GeometryMinorRadius = 9.0\n  GeometryHeight = 20.0\n" + active + "End\n";
    static const char* const kTime[] = {"33", "100", "200", "300"};
    static const char* const kDelay[] = {"0", "33", "67", "100", "250"};
    static const char* const kInitialDelay[] = {"0", "33", "67", "133"};
    static const char* const kMajor[] = {"0.0", "1.0", "20.0", "45.5", "80.0"};
    static const char* const kHeight[] = {"-5.0", "0.0", "5.5", "20.0"};
    for (int i = 0; i < kStorms; ++i) {
        std::string d;
        d += std::string("    InitialDelay = ") + kInitialDelay[pick(4)] + "\n";
        d += "    InitialHeight = 4.0\n";
        d += std::string("    InitialMajorRadius = ") + kMajor[pick(3)] + "\n";
        d += "    InitialMinorRadius = 2.5\n";
        d += "    FinalHeight = 30.0\n";
        d += std::string("    FinalMajorRadius = ") + kMajor[pick(5)] + "\n";
        d += "    FinalMinorRadius = 11.0\n";
        d += std::string("    TransitionTime = ") + kTime[pick(4)] + "\n";
        if (pick(2)) d += "    ReverseAtTransitionTime = Yes\n";
        d += std::string("    DelayBetweenDamageFrames = ") + kDelay[i % 5] + "\n";
        if (i != 1) d += std::string("    DamageAmount = ") + (pick(3) ? "7.5" : "260.0") + "\n";
        if (i % 3) d += std::string("    MaxHeightForDamage = ") + kHeight[pick(4)] + "\n";
        if (i % 4) d += "    FXList = FS_FX\n";
        d += "    ScorchSize = 12.0\n";
        s += "Object FS_" + num(i) + "\n  KindOf = ALWAYS_VISIBLE\n  Geometry = CYLINDER\n  GeometryMajorRadius = 3.0\n"
             "  GeometryHeight = 4.0\n";
        if (i % 2) s += active;
        s += "  Behavior = FirestormDynamicGeometryInfoUpdate ModuleTag_01\n" + d + "  End\nEnd\n";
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

static std::string health(const Object* o) {
    BodyModuleInterface* body = o->getBodyModule();
    return body ? num(bits(body->getHealth())) + "/" + num(o->isEffectivelyDead() ? 1 : 0) : "-";
}

int main(int argc, char** argv) {
    if (argc < 2) die("usage: gen_firestorm_geometry <out.json>");
    oracle_wp51::World w;
    w.load_ini("FXList FS_FX\nEnd\n");
    const FXList* list = TheFXListStore->findFXList("FS_FX");
    if (!list) die("missing FXList");
    const_cast<FXList*>(list)->addFXNugget(&g_nugget);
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
    const int kTotal = 240;
    std::fprintf(out, "{\"packet\":\"PKT-328\",\"vector_count\":%d,\n\"ini\":\"%s\",\n\"vectors\":[",
                 kTotal, escaped.c_str());

    for (int i = 0; i < kTotal; ++i) {
        const int variant = i < kStorms ? i : static_cast<int>(pick(kStorms));
        const uint32_t seed = 1 + pick(0x7fffffffu);
        const UnsignedInt start = 100 + pick(100000);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1));
        InitRandom(seed);
        w.set_frame(start);
        Player* player = w.team_a->getControllingPlayer();
        player->getAcademyStats()->*access_member(FsCountTag()) = 0;

        const int count = 1 + static_cast<int>(pick(6));
        std::vector<Object*> victims;
        std::string inputs;
        for (int k = 0; k < count; ++k) {
            const int box = static_cast<int>(pick(3) == 0);
            Coord3D p;
            p.x = static_cast<Real>(500 + static_cast<int>(pick(181)) - 90) + 0.25f;
            p.y = static_cast<Real>(500 + static_cast<int>(pick(181)) - 90) - 0.125f;
            p.z = static_cast<Real>(static_cast<int>(pick(40)) - 10);
            victims.push_back(w.spawn_object(box ? "FSV_BOX" : "FSV_CYL", w.team_b, p));
            inputs += num(box) + "," + num(bits(p.x)) + "," + num(bits(p.y)) + "," + num(bits(p.z)) + ";";
        }
        Coord3D pos;
        pos.x = 500.0f + static_cast<Real>(pick(21)) - 10.0f;
        pos.y = 500.0f + static_cast<Real>(pick(21)) - 10.0f;
        pos.z = static_cast<Real>(pick(2) ? 0 : static_cast<int>(pick(15)));
        Object* o = w.spawn_object(("FS_" + num(variant)).c_str(), w.team_a, pos);
        ThePartitionManager->update();
        FirestormDynamicGeometryInfoUpdate* m = find_behavior<FirestormDynamicGeometryInfoUpdate>(o);
        if (!m) die("missing module");

        std::string rows;
        for (int step = 0; step < 18; ++step) {
            w.set_frame(start + 1 + step);
            g_fx.clear();
            uint32_t ret = 0;
            if (!o->isEffectivelyDead()) ret = static_cast<uint32_t>(static_cast<UpdateModule*>(m)->update());
            rows += num(ret) + ":" + num(GetGameLogicRandomSeedCRC()) + ":" +
                    num(bits(o->getGeometryInfo().getMajorRadius())) + ":" +
                    num(bits(o->getGeometryInfo().getMaxHeightAbovePosition())) + ":" + g_fx + ":" +
                    num(player->getAcademyStats()->*access_member(FsCountTag())) + ":" + health(o) + ",";
            for (Object* v : victims) rows += health(v) + ",";
            rows += "|";
        }
        const std::string hex = oracle_wp51::World::snapshot_save_hex(m);
        const uint32_t crc = oracle_wp51::World::snapshot_crc(m);
        std::fprintf(out,
                     "%s\n{\"variant\":%d,\"seed\":%u,\"start\":%u,\"x\":%u,\"y\":%u,\"z\":%u,"
                     "\"victims\":\"%s\",\"save\":\"%s\",\"crc\":%u,\"rows\":\"%s\"}",
                     i ? "," : "", variant, seed, start, bits(pos.x), bits(pos.y), bits(pos.z),
                     inputs.c_str(), hex.c_str(), crc, rows.c_str());

        TheGameLogic->destroyObject(o);
        for (Object* v : victims) TheGameLogic->destroyObject(v);
        w.flush_destroy_list();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    return 0;
}
