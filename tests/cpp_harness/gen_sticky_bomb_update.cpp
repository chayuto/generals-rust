// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-375 StickyBombUpdate: the unmodified module on a bomb in a
// small world, with RebuildHoleBehavior::transferBombs moving it to a new target.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_sticky_bomb_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-375.json
//
// Each vector is a script of operations on one bomb; the module is called directly.
// After every operation a row records the logic seed, every live object (id, template,
// status, producer, effectively dead, health, position) and the module's save bytes
// and CRC. The ground is flat at height 0.
//
// Not covered: onObjectCreated with a shooter (the producer is not set yet while an
// object is constructed), sounds, FX, sloped ground and loading a save.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/Team.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/RebuildHoleBehavior.h"
#include "GameLogic/Module/StickyBombUpdate.h"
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

static const char* const kTemplates[] = {"SB_Timed", "SB_Remote", "SB_Plain", "SB_Truck",
                                         "SB_House", "SB_Hole",   "SB_Guy"};
static const int kTemplateCount = 7;

static std::string weapons_ini() {
    return "Weapon SB_Blast\n  PrimaryDamage = 40\n  PrimaryDamageRadius = 15\n  SecondaryDamage = 12.5\n"
           "  SecondaryDamageRadius = 55\n  DamageType = EXPLOSION\n  DeathType = EXPLODED\nEnd\n"
           "Weapon SB_Wide\n  PrimaryDamage = 90\n  PrimaryDamageRadius = 45\n  SecondaryDamage = 7\n"
           "  SecondaryDamageRadius = 5\n  DamageType = SMALL_ARMS\n  DeathType = NORMAL\nEnd\n";
}

static std::string object_ini(const char* name, const char* kind_of, int health, int radius,
                              const std::string& rest) {
    std::ostringstream s;
    s << "Object " << name << "\n  KindOf = " << kind_of << "\n  Geometry = CYLINDER\n"
      << "  GeometryMajorRadius = " << radius << "\n  GeometryHeight = 8\n  GeometryIsSmall = No\n"
      << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = " << health << "\n    InitialHealth = " << health
      << "\n  End\n"
      << rest << "End\n";
    return s.str();
}

static std::string sticky(const char* fields) {
    return std::string("  Behavior = StickyBombUpdate ModuleTag_Sticky\n") + fields + "  End\n";
}

static const char* const kDestroyDie = "  Behavior = DestroyDie ModuleTag_Die\n  End\n";

static std::string objects_ini() {
    return object_ini("SB_Timed", "MINE BOOBY_TRAP", 50, 3,
                      sticky("    OffsetZ = 7.5\n    GeometryBasedDamageWeapon = SB_Blast\n") +
                          "  Behavior = LifetimeUpdate ModuleTag_Life\n    MinLifetime = 500\n"
                          "    MaxLifetime = 4000\n  End\n" +
                          kDestroyDie) +
           object_ini("SB_Remote", "MINE", 50, 3, sticky("") + kDestroyDie) +
           object_ini("SB_Plain", "BOOBY_TRAP", 50, 3,
                      sticky("    OffsetZ = -2\n    GeometryBasedDamageWeapon = SB_Wide\n")) +
           object_ini("SB_Truck", "SELECTABLE VEHICLE", 120, 11, kDestroyDie) +
           object_ini("SB_House", "STRUCTURE IMMOBILE SELECTABLE", 300, 24, "") +
           object_ini("SB_Hole", "STRUCTURE IMMOBILE REBUILD_HOLE", 200, 17,
                      "  Behavior = RebuildHoleBehavior ModuleTag_Hole\n    WorkerObjectName = SB_Guy\n"
                      "    WorkerRespawnDelay = 90000\n    HoleHealthRegen%PerSecond = 10%\n  End\n") +
           object_ini("SB_Guy", "SELECTABLE INFANTRY", 60, 4, kDestroyDie);
}

static int template_index(const Object* o) {
    for (int i = 0; i < kTemplateCount; ++i)
        if (o->getTemplate()->getName() == kTemplates[i]) return i;
    return -1;
}

struct Scene {
    oracle_wp51::World& w;
    ObjectID bomb_id = INVALID_ID;

    Object* find(ObjectID id) const { return TheGameLogic->findObjectByID(id); }
    StickyBombUpdate* module() const {
        Object* o = find(bomb_id);
        if (!o) return nullptr;
        static NameKeyType key = NAMEKEY("StickyBombUpdate");
        return static_cast<StickyBombUpdate*>(o->findUpdateModule(key));
    }

    std::string row() {
        std::ostringstream s;
        s << hex32(GetGameLogicRandomSeedCRC());
        std::map<ObjectID, Object*> live;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
        for (auto& [id, o] : live) {
            std::string status;
            for (int bit = 0; bit < OBJECT_STATUS_COUNT; ++bit)
                if (o->getStatusBits().test(bit)) status += std::to_string(bit) + ".";
            const Coord3D* p = o->getPosition();
            s << ";" << static_cast<unsigned>(id) << ":" << template_index(o) << ":" << status << ":"
              << static_cast<unsigned>(o->getProducerID()) << ":" << (o->isEffectivelyDead() ? 1 : 0) << ":"
              << hex32(bits(o->getBodyModule()->getHealth())) << ":" << hex32(bits(p->x)) << hex32(bits(p->y))
              << hex32(bits(p->z));
        }
        if (StickyBombUpdate* m = module()) {
            uint32_t unused = 0;
            const std::string save = oracle_wp51::World::snapshot_save_hex(m, &unused);
            s << ";m" << hex32(oracle_wp51::World::snapshot_crc(m)) << ":" << save;
        }
        return s.str();
    }
};

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_sticky_bomb_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheTerrainLogic = NEW oracle_wp51::OracleTerrainLogic;
    TheTerrainLogic->init();
    w.load_ini(weapons_ini());
    w.load_ini(objects_ini());
    w.init_with_neutral_player();
    Player* owner = w.team_a->getControllingPlayer();
    owner->*access_member(Wp51PlayerDefaultTeamTag()) = w.team_a;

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

    const int kScenarios = 300;
    std::fprintf(out, "{\"vector_count\":%d,\"weapons\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(weapons_ini()).c_str(), escape(objects_ini()).c_str());

    int detonated = 0, transferred = 0, hurt = 0, trapped = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt frame = 1 + pick(100000);
        const UnsignedInt seed = 1 + pick(1000000000);
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));

        Scene scene{w};
        // Spawn list: template, position, and whether the object is on the neutral team.
        std::ostringstream spawns;
        auto spawn = [&](int kind, Real x, Real y, Real z) {
            Object* o = TheThingFactory->newObject(TheThingFactory->findTemplate(kTemplates[kind]), w.team_a);
            Coord3D pos = {x, y, z};
            o->setPosition(&pos);
            spawns << (spawns.tellp() > 0 ? " " : "") << kind << "," << bits(x) << "," << bits(y) << "," << bits(z);
            return o->getID();
        };
        const int bomb_kind = scenario % 3;
        const int target_kind = 3 + static_cast<int>(pick(3));
        const Real tx = 300.0f + pick(200) * 0.25f, ty = 300.0f + pick(200) * 0.25f;
        scene.bomb_id = spawn(bomb_kind, 100.0f, 100.0f, 3.0f);
        const ObjectID target_id = spawn(target_kind, tx, ty, pick(40) * 0.5f);
        const ObjectID bomber_id = spawn(6, tx + 20.0f - pick(80) * 0.5f, ty - 30.0f, pick(10) * 0.5f);
        const ObjectID other_id = spawn(3 + static_cast<int>(pick(3)), tx + 60.0f, ty + 15.0f, 0.0f);
        const int crowd = 2 + static_cast<int>(pick(5));
        for (int i = 0; i < crowd; ++i)
            spawn(6, tx - 90.0f + pick(360) * 0.5f, ty - 90.0f + pick(360) * 0.5f, pick(20) * 0.5f);
        ObjectID current = target_id;

        std::ostringstream ops, rows;
        rows << scene.row();
        const int steps = 22;
        for (int step = 0; step < steps; ++step) {
            StickyBombUpdate* m = scene.module();
            if (!m) break;
            Object* target = scene.find(current);
            char op = 'U';
            const uint32_t roll = pick(100);
            if (step == 0 && roll < 80) op = 'I';
            else if (roll < 30) op = 'U';
            else if (roll < 40) op = 'F';
            else if (roll < 50) op = 'M';
            else if (roll < 56) op = 'I';
            else if (roll < 60) op = 'N';
            else if (roll < 66) op = 'P';
            else if (roll < 73) op = 'T';
            else if (roll < 79) op = 'D';
            else if (roll < 83) op = 'K';
            else if (roll < 86) op = 'X';
            else if (roll < 89) op = 'R';
            else if (roll < 92) op = 'Q';
            else op = 'U';
            // initStickyBomb dereferences its target.
            if ((op == 'I' || op == 'N' || op == 'P') && !target) op = 'U';
            unsigned arg = 0;
            ThePartitionManager->update();
            if (op == 'I') {
                m->initStickyBomb(target, scene.find(bomber_id));
            } else if (op == 'N') {
                m->initStickyBomb(target, nullptr);
            } else if (op == 'P') {
                arg = pick(100);
                Coord3D at = {tx + arg * 0.5f, ty - arg * 0.25f, 99.0f};
                m->initStickyBomb(target, scene.find(bomber_id), &at);
            } else if (op == 'U') {
                m->update();
            } else if (op == 'F') {
                arg = 1 + pick(90);
                TheGameLogic->*access_member(Wp51GLFrameTag()) = TheGameLogic->getFrame() + arg;
            } else if (op == 'M') {
                arg = pick(200);
                if (target) {
                    Coord3D pos = *target->getPosition();
                    pos.x += (static_cast<int>(arg) - 100) * 0.25f;
                    pos.z = (arg % 17) * 0.75f;
                    target->setPosition(&pos);
                }
            } else if (op == 'T') {
                // transferBombs is called on the hole that holds the bombs, or not.
                Object* from = scene.find(current);
                if (from && template_index(from) == 5) {
                    static NameKeyType key = NAMEKEY("RebuildHoleBehavior");
                    auto* hole = static_cast<RebuildHoleBehavior*>(from->findUpdateModule(key));
                    const ObjectID before = m->getTargetObject() ? m->getTargetObject()->getID() : INVALID_ID;
                    const ObjectID to = pick(4) == 0 ? bomber_id : other_id;
                    arg = static_cast<unsigned>(to);
                    hole->transferBombs(scene.find(to));
                    const ObjectID after = m->getTargetObject() ? m->getTargetObject()->getID() : INVALID_ID;
                    if (before != after) {
                        ++transferred;
                        current = after != INVALID_ID ? after : current;
                    }
                } else {
                    op = 'U';
                    m->update();
                }
            } else if (op == 'D') {
                std::vector<std::pair<Object*, Real>> before;
                for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
                    before.push_back({o, o->getBodyModule()->getHealth()});
                m->detonate();
                ++detonated;
                for (auto& [o, health] : before)
                    if (o->getID() != scene.bomb_id && o->getBodyModule()->getHealth() < health) ++hurt;
            } else if (op == 'K') {
                if (target) target->kill();
            } else if (op == 'X') {
                if (target) TheGameLogic->destroyObject(target);
            } else if (op == 'R') {
                TheGameLogic->destroyObject(scene.find(scene.bomb_id));
            } else if (op == 'Q') {
                // Switch the object the next init goes to.
                current = current == target_id ? other_id : target_id;
                arg = static_cast<unsigned>(current);
            }
            TheGameLogic->processDestroyList();
            for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
                if (o->testStatus(OBJECT_STATUS_BOOBY_TRAPPED)) {
                    ++trapped;
                    break;
                }
            ops << (step ? " " : "") << op << arg;
            rows << "|" << scene.row();
        }
        std::fprintf(out,
                     "%s{\"i\":%d,\"frame\":%u,\"seed\":%u,\"bomb\":%u,\"target\":%u,\"bomber\":%u,\"other\":%u,"
                     "\"tx\":%u,\"ty\":%u,\"spawns\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     static_cast<unsigned>(scene.bomb_id), static_cast<unsigned>(target_id),
                     static_cast<unsigned>(bomber_id), static_cast<unsigned>(other_id), bits(tx), bits(ty),
                     spawns.str().c_str(), ops.str().c_str(), rows.str().c_str());

        std::vector<Object*> rest;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) rest.push_back(o);
        for (Object* o : rest) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\n]}\n");
    if (std::fclose(out) != 0) return 1;
    std::fprintf(stderr, "detonated %d transferred %d hurt %d trapped_rows %d\n", detonated, transferred, hurt,
                 trapped);
    if (detonated == 0 || transferred == 0 || hurt == 0 || trapped == 0) return 5;
    return std::rename(tmp.c_str(), argv[1]) ? 1 : 0;
}
