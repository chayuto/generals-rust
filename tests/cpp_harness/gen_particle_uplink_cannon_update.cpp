// SPDX-License-Identifier: GPL-3.0-or-later
// Golden vectors for PKT-347 ParticleUplinkCannonUpdate: the unmodified module on cannons
// with an unmodified special power module, firing at targets on flat ground.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_particle_uplink_cannon_update.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/PKT-347.json
//
// The beams are real drawables with the real LaserUpdate; the laser draw module is a
// stand-in that answers the template width (half of OuterBeamWidth). After every operation
// a row records the logic seed, the scorch marks of the operation (the beam position and
// radius), every object's health and position, and for a cannon its save bytes and CRC,
// its special power module's save bytes, three model conditions and the three queries.
// The drawable ids of the beams are written as 1, which is all the port keeps of them. The
// display is a stand-in that does nothing: the local player's shroud is reported to it.
//
// Not covered: loading a save, outer node bones (no model), waypoint launches, sounds,
// particles, effects lists, the temporary shroud reveal.

#include "PreRTS.h"

#include "oracle_wp51_world.h"

#include "Common/DrawModule.h"
#include "Common/Player.h"
#include "Common/RandomValue.h"
#include "Common/SpecialPower.h"
#include "Common/Team.h"
#include "GameClient/Display.h"
#include "GameClient/Drawable.h"
#include "GameLogic/GameLogic.h"
#include "GameLogic/LogicRandomValue.h"
#include "GameLogic/Module/BodyModule.h"
#include "GameLogic/Module/ParticleUplinkCannonUpdate.h"
#include "GameLogic/Module/SpecialPowerModule.h"
#include "GameLogic/Object.h"
#include "GameLogic/PartitionManager.h"

#include <cstdio>
#include <cstring>
#include <map>
#include <sstream>
#include <string>
#include <vector>

struct ExposedFactory : public ModuleFactory { using ModuleFactory::addModuleInternal; };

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

static std::ostringstream g_marks;

// The partition manager tells the display about the local player's shroud, drawing only:
// every virtual call of this stand-in does nothing.
static void display_noop() {}
static void* g_display_table[1024];
static void* g_display_object = g_display_table;

class RecClient : public oracle_wp51::NullGameClient {
public:
    void addScorch(const Coord3D* p, Real radius, Scorches) override {
        g_marks << " S " << bits(p->x) << ' ' << bits(p->y) << ' ' << bits(p->z) << ' ' << bits(radius);
    }
};

class LaserDrawData : public ModuleData {
public:
    Real m_outer = 1.0f;
    static void buildFieldParse(MultiIniFieldParse& p) {
        ModuleData::buildFieldParse(p);
        static const FieldParse fields[] = {
            {"OuterBeamWidth", INI::parseReal, nullptr, offsetof(LaserDrawData, m_outer)},
            {nullptr, nullptr, nullptr, 0}};
        p.add(fields);
    }
};

class OracleLaserDraw : public DrawModule, public LaserDrawInterface {
    MEMORY_POOL_GLUE_WITH_EXPLICIT_CREATE(OracleLaserDraw, "OracleLaserDraw", 64, 64)
    MAKE_STANDARD_MODULE_MACRO_WITH_MODULE_DATA(OracleLaserDraw, LaserDrawData)
public:
    OracleLaserDraw(Thing* thing, const ModuleData* data) : DrawModule(thing, data) {}
    void doDrawModule(const Matrix3D*) override {}
    void setShadowsEnabled(Bool) override {}
    void releaseShadows() override {}
    void allocateShadows() override {}
    void setFullyObscuredByShroud(Bool) override {}
    void reactToTransformChange(const Matrix3D*, const Coord3D*, Real) override {}
    void reactToGeometryChange() override {}
    LaserDrawInterface* getLaserDrawInterface() override { return this; }
    const LaserDrawInterface* getLaserDrawInterface() const override { return this; }
    Real getLaserTemplateWidth() const override { return getLaserDrawData()->m_outer * 0.5f; }
};
OracleLaserDraw::~OracleLaserDraw() {}
void OracleLaserDraw::crc(Xfer*) {}
void OracleLaserDraw::xfer(Xfer*) {}
void OracleLaserDraw::loadPostProcess() {}

static const int kCannons = 8;

struct CannonData {
    int charge, raise, ready, grow, travel, fire;
    const char* beam;
    int scorches, pulses;
    const char* scorch_scalar;
    const char* damage_scalar;
    int dps;
    const char* distance;
    const char* amplitude;
    const char* slow;
    const char* fast;
    int click;
    const char* remnant;
    int bones;
};

static const CannonData kData[kCannons] = {
    {1000, 600, 400, 500, 300, 3000, "PUC_Beam", 20, 10, "1.2", "1.0", 400, "200", "50", "20", "60", 500, "PUC_Remnant", 0},
    {200, 100, 100, 200, 0, 1000, "PUC_BeamPlain", 7, 30, "1.0", "2.5", 90, "120", "80", "35", "140", 200, "", 0},
    {0, 0, 0, 0, 100, 600, "PUC_Beam", 3, 4, "0.5", "3.0", 300, "300", "0", "5", "9", 1000, "PUC_NoSuchThing", 0},
    {600, 300, 300, 300, 200, 2000, "PUC_BeamNoUpdate", 11, 13, "2.0", "1.5", 200, "75.5", "33.3", "50", "100", 400, "", 0},
    {300, 300, 300, 400, 100, 1500, "PUC_BeamNoDraw", 5, 6, "1.0", "1.0", 100, "100", "40", "30", "90", 500, "PUC_Remnant", 0},
    {300, 200, 100, 300, 200, 1200, "PUC_NoSuchBeam", 9, 9, "1.0", "1.4", 150, "150", "60", "25", "75", 300, "", 0},
    {500, 300, 200, 1000, 500, 800, "PUC_Beam", 1, 1, "1.0", "1.0", 1000, "10", "500", "600", "900", 100, "", 0},
    {300, 200, 100, 300, 200, 1200, "PUC_Beam", 9, 9, "1.0", "1.4", 150, "150", "60", "25", "75", 300, "", 3},
};

static std::string objects_ini() {
    std::ostringstream s;
    const char* geom = "  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  GeometryHeight = 8\n  GeometryIsSmall = No\n";
    const char* body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 5000\n    InitialHealth = 5000\n  End\n";
    const char* draw = "  Draw = W3DLaserDraw ModuleTag_Draw\n    OuterBeamWidth = 26\n  End\n";
    const char* laser = "  ClientUpdate = LaserUpdate ModuleTag_Laser\n  End\n";
    s << "SpecialPower P_SP0\n  Enum = SPECIAL_DAISY_CUTTER\n  ReloadTime = 3000\nEnd\n";
    s << "Object PUC_Beam\n  KindOf = INERT\n" << draw << laser << "End\n";
    s << "Object PUC_BeamPlain\n  KindOf = INERT\n  Draw = W3DLaserDraw ModuleTag_Draw\n  End\n" << laser << "End\n";
    s << "Object PUC_BeamNoUpdate\n  KindOf = INERT\n" << draw << "End\n";
    s << "Object PUC_BeamNoDraw\n  KindOf = INERT\n" << laser << "End\n";
    s << "Object PUC_Tank\n  KindOf = SELECTABLE VEHICLE\n" << geom << body << "End\n";
    s << "Object PUC_Prop\n  KindOf = INERT\n" << geom << "End\n";
    s << "Object PUC_Remnant\n  KindOf = INERT\n" << geom << body << "End\n";
    for (int i = 0; i < kCannons; ++i) {
        const CannonData& d = kData[i];
        s << "Object PUC_Cannon" << i << "\n  KindOf = SELECTABLE STRUCTURE\n" << geom
          << "  VisionRange = 150\n  ShroudClearingRange = 150\n" << body
          << "  Behavior = SpecialAbility ModuleTag_SP\n    SpecialPowerTemplate = P_SP0\n"
             "    UpdateModuleStartsAttack = Yes\n  End\n"
          << "  Behavior = ParticleUplinkCannonUpdate ModuleTag_PUC\n    SpecialPowerTemplate = P_SP0\n"
          << "    BeginChargeTime = " << d.charge << "\n    RaiseAntennaTime = " << d.raise
          << "\n    ReadyDelayTime = " << d.ready << "\n    WidthGrowTime = " << d.grow
          << "\n    BeamTravelTime = " << d.travel << "\n    TotalFiringTime = " << d.fire
          << "\n    ParticleBeamLaserName = " << d.beam << "\n    ConnectorMediumLaserName = PUC_BeamPlain"
          << "\n    ConnectorIntenseLaserName = " << d.beam << "\n    OuterEffectNumBones = " << d.bones
          << "\n    OuterEffectBoneName = FX\n    TotalScorchMarks = " << d.scorches
          << "\n    TotalDamagePulses = " << d.pulses << "\n    ScorchMarkScalar = " << d.scorch_scalar
          << "\n    DamageRadiusScalar = " << d.damage_scalar << "\n    DamagePerSecond = " << d.dps
          << "\n    SwathOfDeathDistance = " << d.distance << "\n    SwathOfDeathAmplitude = " << d.amplitude
          << "\n    ManualDrivingSpeed = " << d.slow << "\n    ManualFastDrivingSpeed = " << d.fast
          << "\n    DoubleClickToFastDriveDelay = " << d.click << "\n    RevealRange = 50\n";
        if (d.remnant[0]) s << "    DamagePulseRemnantObjectName = " << d.remnant << "\n";
        s << "  End\nEnd\n";
    }
    return s.str();
}

static ParticleUplinkCannonUpdate* module_of(Object* o) {
    if (!o) return nullptr;
    static NameKeyType key = NAMEKEY("ParticleUplinkCannonUpdate");
    return static_cast<ParticleUplinkCannonUpdate*>(o->findUpdateModule(key));
}

static SpecialPowerModule* power_of(Object* o) {
    if (!o) return nullptr;
    for (BehaviorModule** m = o->getBehaviorModules(); *m; ++m)
        if (SpecialPowerModule* p = dynamic_cast<SpecialPowerModule*>(*m)) return p;
    return nullptr;
}

// The 16 connector beam ids and the two beam ids become 0 or 1.
static std::string normalise(std::string hex) {
    const size_t status = hex.size() / 2 - 1221;
    auto flag = [&](size_t at) {
        const size_t from = (status + at) * 2;
        if (hex.compare(from, 8, "00000000") != 0) hex.replace(from, 8, "01000000");
    };
    for (int i = 0; i < 16; ++i) flag(76 + 4 * i);
    flag(140);
    flag(144);
    return hex;
}

// The node block (16 positions and 16 orientations) is written as `N` while it is unset.
static std::string pack(std::string hex) {
    const size_t status = hex.size() / 2 - 1221;
    std::string unset(384, '0');
    const std::string one = "0000803f", zero = "00000000";
    for (int i = 0; i < 16; ++i)
        unset += one + zero + zero + zero + zero + one + zero + zero + zero + zero + one + zero;
    const size_t from = (status + 156) * 2;
    if (hex.compare(from, unset.size(), unset) == 0) hex.replace(from, unset.size(), "N");
    return hex;
}

struct RadiusTag { using type = LaserRadiusUpdate ParticleUplinkCannonUpdate::*; };
template struct MemberAccess<RadiusTag, &ParticleUplinkCannonUpdate::m_orbitToTargetLaserRadius>;
inline RadiusTag::type access_member(RadiusTag);

// The reference writes version 3, which leaves out the beam radius: its bytes, in the order
// of `LaserRadiusUpdate::xfer`, follow the save.
static std::string radius_hex(ParticleUplinkCannonUpdate* m) {
    unsigned char raw[sizeof(LaserRadiusUpdate)];
    std::memcpy(raw, &(m->*access_member(RadiusTag())), sizeof(raw));
    static_assert(sizeof(LaserRadiusUpdate) == 24, "layout");
    std::ostringstream s;
    for (size_t i = 0; i < sizeof(raw); ++i) {
        if (i == 2 || i == 3) continue;
        char b[3];
        std::snprintf(b, sizeof(b), "%02x", raw[i]);
        s << b;
    }
    return s.str();
}

static std::string row(const std::string& did) {
    std::ostringstream s;
    s << hex32(GetGameLogicRandomSeedCRC()) << ';' << did;
    std::map<ObjectID, Object*> live;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) live[o->getID()] = o;
    for (auto& [id, o] : live) {
        s << ";" << static_cast<unsigned>(id) << ":" << (o->getBodyModule() ? bits(o->getBodyModule()->getHealth()) : 0)
          << ',' << bits(o->getPosition()->x) << ',' << bits(o->getPosition()->y);
        if (ParticleUplinkCannonUpdate* m = module_of(o)) {
            uint32_t unused = 0;
            s << ":m" << hex32(oracle_wp51::World::snapshot_crc(m)) << ","
              << pack(normalise(oracle_wp51::World::snapshot_save_hex(m, &unused))) << radius_hex(m);
            uint32_t other = 0;
            s << ":p" << oracle_wp51::World::snapshot_save_hex(power_of(o), &other);
            const ModelConditionFlags& f = o->getDrawable()->getModelConditionFlags();
            s << ":f" << (f.test(MODELCONDITION_PACKING) ? 1 : 0) << (f.test(MODELCONDITION_UNPACKING) ? 1 : 0)
              << (f.test(MODELCONDITION_DEPLOYED) ? 1 : 0);
            SpecialPowerUpdateInterface* u = m->getSpecialPowerUpdateInterface();
            s << ":q" << (u->isActive() ? 1 : 0) << (u->isPowerCurrentlyInUse() ? 1 : 0)
              << (u->doesSpecialPowerHaveOverridableDestinationActive() ? 1 : 0);
        }
    }
    return s.str();
}

int main(int argc, char** argv) {
    if (argc < 2) {
        std::fprintf(stderr, "usage: gen_particle_uplink_cannon_update <out.json>\n");
        return 2;
    }
    oracle_wp51::World w;
    TheGameClient = new RecClient;
    for (void*& slot : g_display_table) slot = reinterpret_cast<void*>(&display_noop);
    TheDisplay = reinterpret_cast<Display*>(&g_display_object);
    (TheModuleFactory->*(&ExposedFactory::addModuleInternal))(
        OracleLaserDraw::friend_newModuleInstance, OracleLaserDraw::friend_newModuleData, MODULETYPE_DRAW,
        "W3DLaserDraw", MODULEINTERFACE_DRAW);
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

    const int kScenarios = 64;
    const int kSteps = 60;
    std::fprintf(out, "{\"vector_count\":%d,\"objects\":\"%s\",\"vectors\":[\n", kScenarios,
                 escape(objects_ini().substr(objects_ini().find("Object "))).c_str());

    int born = 0, marks = 0, manual = 0, swath = 0, aborted = 0, hurt = 0;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const UnsignedInt start = 1 + pick(400);
        UnsignedInt frame = start;
        const UnsignedInt seed = 1 + pick(1000000000);
        const bool watcher = pick(4) == 0;
        ThePlayerList->setLocalPlayer(watcher ? ThePlayerList->getNeutralPlayer() : w.team_a->getControllingPlayer());
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000));

        const int kind = scenario % kCannons;
        const Real sx = 200.0f + pick(1200) * 0.5f, sy = 200.0f + pick(1200) * 0.5f;
        std::ostringstream spawns;
        Object* cannon = TheThingFactory->newObject(
            TheThingFactory->findTemplate(("PUC_Cannon" + std::to_string(kind)).c_str()), teams[0]);
        Coord3D pos = {sx, sy, 0.0f};
        cannon->setPosition(&pos);
        const ObjectID cannon_id = cannon->getID();
        spawns << kind << "," << bits(sx) << "," << bits(sy);

        const Real cx = 300.0f + pick(800) * 0.5f, cy = 300.0f + pick(800) * 0.5f;
        const int crowd = 3 + static_cast<int>(pick(8));
        for (int i = 0; i < crowd; ++i) {
            const int what = pick(10) < 8 ? 0 : 1;
            const int team = static_cast<int>(pick(3));
            const Real x = cx - 60 + pick(120), y = cy - 60 + pick(120);
            Object* o = TheThingFactory->newObject(
                TheThingFactory->findTemplate(what == 0 ? "PUC_Tank" : "PUC_Prop"), teams[team]);
            Coord3D at = {x, y, 0.0f};
            o->setPosition(&at);
            spawns << " " << what << "," << team << "," << bits(x) << "," << bits(y);
        }
        ThePartitionManager->update();
        InitRandom(seed);

        std::ostringstream ops, rows;
        rows << row("");
        Bool was_born = FALSE;
        for (int step = 0; step < kSteps; ++step) {
            const uint32_t roll = pick(100);
            char op = roll < 70 ? 'U' : roll < 78 ? 'I' : roll < 86 ? 'O' : roll < 91 ? 'D' : roll < 94 ? 'S'
                    : roll < 95 ? 'V' : 'F';
            if (step == 3) op = 'I';
            unsigned a = 0, b = 0, c = 0;
            ThePartitionManager->update();
            g_marks.str("");
            std::string did;
            cannon = TheGameLogic->findObjectByID(cannon_id);
            ParticleUplinkCannonUpdate* m = module_of(cannon);
            frame += 1 + (pick(3) ? pick(4) : pick(20));
            if (op == 'F') frame += 20 + pick(200);
            TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
            a = frame;
            if (op == 'U') {
                if (m) did = std::to_string(static_cast<unsigned>(m->update()));
            } else if (op == 'I') {
                b = static_cast<unsigned>(cx - 40 + pick(80));
                c = static_cast<unsigned>(cy - 40 + pick(80));
                const bool script = pick(2) == 0;
                if (cannon) {
                    Coord3D target = {static_cast<Real>(b), static_cast<Real>(c), 0.0f};
                    power_of(cannon)->doSpecialPowerAtLocation(&target, INVALID_ANGLE, script ? 0x00040000u : 0u);
                    (script ? swath : manual)++;
                }
                if (script) b += 100000;
            } else if (op == 'O') {
                b = static_cast<unsigned>(cx - 80 + pick(160));
                c = static_cast<unsigned>(cy - 80 + pick(160));
                Coord3D to = {static_cast<Real>(b), static_cast<Real>(c), 0.0f};
                if (m) m->setSpecialPowerOverridableDestination(&to);
            } else if (op == 'D') {
                static const DisabledType kinds[4] = {DISABLED_SUBDUED, DISABLED_UNDERPOWERED, DISABLED_EMP, DISABLED_HACKED};
                b = pick(3) == 0;
                c = pick(4);
                if (cannon) {
                    if (b) { cannon->setDisabled(kinds[c]); ++aborted; }
                    else cannon->clearDisabled(kinds[c]);
                }
            } else if (op == 'S') {
                b = pick(4) == 0;
                c = pick(2);
                const ObjectStatusTypes which = c ? OBJECT_STATUS_SOLD : OBJECT_STATUS_UNDER_CONSTRUCTION;
                if (cannon) cannon->setStatus(MAKE_OBJECT_STATUS_MASK(which), b != 0);
            } else if (op == 'V') {
                if (cannon) cannon->kill();
            }
            TheGameLogic->processDestroyList();
            if (!g_marks.str().empty()) { ++marks; was_born = TRUE; }
            did += g_marks.str();
            ops << (step ? "|" : "") << op << a << '.' << b << '.' << c;
            rows << "|" << row(did);
        }
        born += was_born;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
            if (o->getBodyModule() && o->getBodyModule()->getHealth() < 5000.0f) { ++hurt; break; }

        std::fprintf(out, "%s{\"i\":%d,\"start\":%u,\"seed\":%u,\"watcher\":%d,\"cx\":%u,\"cy\":%u,"
                          "\"spawns\":\"%s\",\"ops\":\"%s\",\"rows\":\"%s\"}",
                     scenario ? ",\n" : "", scenario, start, seed, watcher ? 1 : 0, bits(cx), bits(cy),
                     spawns.str().c_str(), ops.str().c_str(), rows.str().c_str());

        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
        ThePartitionManager->update();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), argv[1]);
    std::fprintf(stderr, "born %d marks %d manual %d swath %d aborted %d hurt %d\n", born, marks, manual, swath,
                 aborted, hurt);
    return 0;
}
