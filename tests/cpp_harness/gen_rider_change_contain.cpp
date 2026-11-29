// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-294 RiderChangeContain: the unmodified module on a bike with the
// stock AI, with riders of several kinds mounting, swapping, leaving and the scuttle that
// follows.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_rider_change_contain.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-294.json
//
// Synthetic data only. Not covered: loading a save, the selection handover (client only),
// the AI of a rider or bike running between operations.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameClient/Drawable.h"
#include "GameLogic/ExperienceTracker.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/Module/AIUpdate.h"
#include "GameLogic/Module/ContainModule.h"
#include "GameLogic/Module/RiderChangeContain.h"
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

static const int kRiderKinds = 4;
static const int kBikes = 3;
static const char* kBikeExtra[kBikes] = {
    "    ScuttleDelay = 100\n    ScuttleStatus = TOPPLED\n",
    "    ScuttleDelay = 0\n    ScuttleStatus = RUBBLE\n    InitialPayload = RC_Rider0 1\n",
    "    ScuttleDelay = 333\n    InitialPayload = RC_Rider2 1\n",
};

static const char* kLocomotors =
    "Locomotor RC_Fast\n  Surfaces = GROUND\n  Speed = 30\n  TurnRate = 180\n  ZAxisBehavior = NO_Z_MOTIVE_FORCE\nEnd\n"
    "Locomotor RC_Slow\n  Surfaces = GROUND\n  Speed = 10\n  TurnRate = 90\n  ZAxisBehavior = NO_Z_MOTIVE_FORCE\nEnd\n";

static std::string objects_ini() {
    std::ostringstream s;
    const char* body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 500\n    InitialHealth = 500\n  End\n";
    const char* ai = "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n";
    // Kind 3 is not a listed rider; kind 2 starts untrainable.
    for (int i = 0; i < kRiderKinds; ++i) {
        s << "Object RC_Rider" << i
          << "\n  KindOf = INFANTRY SELECTABLE\n  TransportSlotCount = 1\n"
          << "  Geometry = CYLINDER\n  GeometryMajorRadius = 3\n  GeometryHeight = 8\n  GeometryIsSmall = Yes\n"
          << "  IsTrainable = " << (i == 2 ? "No" : "Yes")
          << "\n  ExperienceRequired = 0 10 20 30\n  ExperienceValue = 1 1 1 1\n"
          << body << ai << "End\n";
    }
    for (int i = 0; i < kBikes; ++i) {
        s << "Object RC_Bike" << i
          << "\n  KindOf = VEHICLE SELECTABLE\n"
          << "  Geometry = BOX\n  GeometryMajorRadius = 9\n  GeometryMinorRadius = 4\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
          << "  IsTrainable = Yes\n  ExperienceRequired = 0 100 200 300\n  ExperienceValue = 1 1 1 1\n"
          << body << ai
          << "  Locomotor = SET_NORMAL RC_Fast\n  Locomotor = SET_SLUGGISH RC_Slow\n  Locomotor = SET_NORMAL_UPGRADED RC_Fast\n"
          << "  Behavior = RiderChangeContain ModuleTag_RC\n    Slots = 1\n    ContainMax = 1\n"
          << "    AllowInsideKindOf = INFANTRY\n"
          << "    Rider1 = RC_Rider0 RIDER1 WEAPON_RIDER1 STATUS_RIDER1 RC_Set1 SET_NORMAL\n"
          << "    Rider2 = RC_Rider1 RIDER2 WEAPON_RIDER2 STATUS_RIDER2 RC_Set2 SET_SLUGGISH\n"
          << "    Rider3 = RC_Rider2 RIDER3 WEAPON_RIDER3 STATUS_RIDER3 RC_Set3 SET_NORMAL_UPGRADED\n"
          << kBikeExtra[i] << "  End\nEnd\n";
    }
    return s.str();
}

static std::string row(Object* bike, const std::vector<ObjectID>& riders, const std::string& did) {
    std::ostringstream s;
    s << hex32(GetGameLogicRandomSeedCRC()) << ';' << did << ';';
    Object* live = bike;
    ContainModuleInterface* c = live->getContain();
    RiderChangeContain* m = static_cast<RiderChangeContain*>(c);
    uint32_t unused = 0;
    s << hex32(oracle_wp51::World::snapshot_crc(m)) << ',' << oracle_wp51::World::snapshot_save_hex(m, &unused) << ';';
    for (Object* o : *c->getContainedItemsList()) s << static_cast<int>(o->getID()) << ' ';
    s << ';';
    for (int bit = 0; bit < OBJECT_STATUS_COUNT; ++bit)
        if (live->getStatusBits().test(static_cast<ObjectStatusTypes>(bit))) s << bit << ' ';
    s << ';';
    if (Drawable* d = live->getDrawable()) {
        for (int bit = 0; bit < MODELCONDITION_COUNT; ++bit)
            if (d->getModelConditionFlags().test(static_cast<ModelConditionFlagType>(bit))) s << bit << ' ';
    }
    s << ';';
    for (int f = 0; f < WEAPONSET_COUNT; ++f)
        if (live->testWeaponSetFlag(static_cast<WeaponSetType>(f))) s << f << ' ';
    s << ';' << live->getCommandSetString().str() << ';';
    AIUpdateInterface* ai = live->getAI();
    s << static_cast<int>(ai->getCurLocomotorSetType()) << ' ' << static_cast<int>(ai->getLastCommandSource()) << ';';
    ExperienceTracker* x = live->getExperienceTracker();
    s << static_cast<int>(x->getVeterancyLevel()) << ' ' << x->getCurrentExperience() << ' ' << (x->isTrainable() ? 1 : 0)
      << ' ' << (live->isEffectivelyDead() ? 1 : 0) << ';';
    for (ObjectID id : riders) {
        Object* o = TheGameLogic->findObjectByID(id);
        if (!o) {
            s << "- ";
            continue;
        }
        ExperienceTracker* r = o->getExperienceTracker();
        s << static_cast<int>(r->getVeterancyLevel()) << ',' << r->getCurrentExperience() << ','
          << (o->getContainedBy() ? 1 : 0) << (o->isEffectivelyDead() ? 1 : 0)
          << (c->isValidContainerFor(o, TRUE) ? 1 : 0) << ' ';
    }
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_rider_change_contain <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    w.load_ini(kLocomotors);
    w.load_ini(objects_ini());
    w.init_with_neutral_player();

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

    const int kScenarios = 54;
    const int kSteps = 30;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"locomotors\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini()).c_str(), escape(kLocomotors).c_str());

    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt seed = 1 + pick(1000000000);
        UnsignedInt frame = 1;
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));
        InitRandom(seed);

        auto place = [&](const std::string& name, Real x, Real y) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(name.c_str()), w.team_a);
            Coord3D pos = {x, y, 0.0f};
            o->setPosition(&pos);
            return o;
        };
        const int kind = scenario % kBikes;
        Object* bike = place("RC_Bike" + std::to_string(kind), 500.0f, 500.0f);
        const ObjectID bikeId = bike->getID();
        std::vector<ObjectID> riders;
        std::ostringstream setup;
        const int count = 2 + static_cast<int>(pick(3));
        for (int i = 0; i < count; ++i) {
            const int type = pick(5) == 0 ? 3 : pick(3);
            Object* o = place("RC_Rider" + std::to_string(type), 520.0f + 10.0f * i, 500.0f);
            riders.push_back(o->getID());
            setup << (i ? ";" : "") << type;
        }
        ThePartitionManager->update();

        std::ostringstream ops, rows;
        rows << row(bike, riders, "");
        int steps = 0;
        for (int step = 0; step < kSteps; ++step) {
            const uint32_t roll = pick(100);
            const char op = roll < 30 ? 'A' : roll < 48 ? 'R' : roll < 66 ? 'U' : roll < 76 ? 'V' : roll < 82 ? 'X'
                          : roll < 91 ? 'T' : roll < 96 ? 'Q' : 'K';
            const unsigned a = pick(riders.size());
            unsigned b = 0;
            std::string did;
            ContainModuleInterface* c = bike->getContain();
            Object* rider = TheGameLogic->findObjectByID(riders[a]);
            if (op == 'A') {
                if (rider && !rider->getContainedBy() && !rider->isEffectivelyDead() && c->isValidContainerFor(rider, TRUE)) {
                    c->addToContain(rider);
                    did = "added";
                }
            } else if (op == 'R') {
                if (rider && rider->getContainedBy() == bike) c->removeFromContain(rider);
            } else if (op == 'U') {
                did = std::to_string(static_cast<unsigned>(static_cast<RiderChangeContain*>(c)->update()));
            } else if (op == 'V') {
                b = pick(4);
                if (rider) rider->getExperienceTracker()->setVeterancyLevel(static_cast<VeterancyLevel>(b), FALSE);
            } else if (op == 'X') {
                b = pick(4);
                bike->getExperienceTracker()->setVeterancyLevel(static_cast<VeterancyLevel>(b), FALSE);
            } else if (op == 'T') {
                b = 1 + pick(8);
                frame += b;
                TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
            } else if (op == 'Q') {
                did = std::to_string(static_cast<RiderChangeContain*>(c)->isExitBusy() ? 1 : 0) + std::to_string(c->getContainMax()) + ' ' +
                      std::to_string(static_cast<RiderChangeContain*>(c)->getExtraSlotsInUse());
            } else if (op == 'K') {
                DamageInfo damage;
                damage.in.m_damageType = DAMAGE_KILLPILOT;
                damage.in.m_sourceID = INVALID_ID;
                damage.in.m_amount = 1.0f;
                bike->attemptDamage(&damage);
            }
            TheGameLogic->processDestroyList();
            ThePartitionManager->update();
            ops << (step ? "|" : "") << op << a << '.' << b << ".0";
            ++steps;
            if (!TheGameLogic->findObjectByID(bikeId)) {
                rows << "|gone";
                break;
            }
            rows << "|" << row(bike, riders, did);
            if (bike->isEffectivelyDead()) break;
        }

        std::fprintf(out, "%s{\"i\":%d,\"seed\":%u,\"kind\":%d,\"setup\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, seed, kind, setup.str().c_str(), ops.str().c_str(),
                     rows.str().c_str());
        std::fflush(out);

        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), argv[1]);
    return 0;
}
