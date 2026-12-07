// Local-only oracle for the client INI blocks `ParticleSystem`, `FXList` and `MappedImage`
// (docs/CLIENT_ARCHITECTURE_PLAN.md slice A2): loads the installed game's files with the
// reference parsers and writes one digest per (category, field) in the format of
// gen_game_data_load.cpp: count and FNV-1a 64 over the sorted "category|entry|field=value"
// lines. The retail data itself is never written to the output.
//   argv[1]: digest JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
//   ORACLE_DUMP: optional file for the lines (do not commit).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_client_ini.cpp -o <bin>
// The line format is mirrored by crates/zh_logic/tests/data/golden_client_ini.rs.
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <string>
#include <vector>

#define private public
#define protected public
#include "oracle_wp51_world.h"
// The nugget classes are local to their source file.
#include "../../vendor/GeneralsX/Core/GameEngine/Source/GameClient/FXList.cpp"
#include "Common/BIGFileSystem.h"
#include "Common/FileSystem.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/StdDevice/Common/StdLocalFileSystem.h"

class LabelText : public oracle_wp51::NullGameText {
public:
    UnicodeString fetch(const Char* label, Bool* exists = nullptr) override {
        if (exists) *exists = TRUE;
        UnicodeString u;
        u.translate(label);
        return u;
    }
    UnicodeString fetch(AsciiString label, Bool* exists = nullptr) override {
        return fetch(label.str(), exists);
    }
};

static std::vector<std::string> g_lines;

static std::string R(Real v) {
    UnsignedInt u;
    memcpy(&u, &v, 4);
    char b[16];
    snprintf(b, sizeof(b), "%08x", u);
    return b;
}
static std::string I(long long v) { return std::to_string(v); }
static std::string V3(const Coord3D& c) { return R(c.x) + "," + R(c.y) + "," + R(c.z); }
static std::string Rgb3(const RGBColor& c) { return R(c.red) + "," + R(c.green) + "," + R(c.blue); }
static std::string RV(const GameClientRandomVariable& v) {
    return I((int)v.getDistributionType()) + "," + R(v.getMinimumValue()) + "," + R(v.getMaximumValue());
}
static void put(const char* cat, const std::string& name, const std::string& field, const std::string& value) {
    g_lines.push_back(std::string(cat) + "|" + name + "|" + field + "=" + value);
}

static std::string fxListName(const FXList* fx) {
    for (auto& kv : TheFXListStore->m_fxmap)
        if (&kv.second == fx) return TheNameKeyGenerator->keyToName(kv.first).str();
    return "";
}

static std::string nugget(FXNugget* n) {
    if (auto* s = dynamic_cast<SoundFXNugget*>(n)) return "Sound:" + std::string(s->m_soundName.str());
    if (auto* t = dynamic_cast<TracerFXNugget*>(n))
        return "Tracer:" + std::string(t->m_tracerName.str()) + "," + t->m_boneName.str() + "," + R(t->m_speed) + "," +
               R(t->m_decayAt) + "," + R(t->m_length) + "," + R(t->m_width) + "," + Rgb3(t->m_color) + "," + R(t->m_probability);
    if (auto* r = dynamic_cast<RayEffectFXNugget*>(n))
        return "RayEffect:" + std::string(r->m_templateName.str()) + "," + V3(r->m_primaryOffset) + "," + V3(r->m_secondaryOffset);
    if (auto* l = dynamic_cast<LightPulseFXNugget*>(n))
        return "LightPulse:" + Rgb3(l->m_color) + "," + R(l->m_radius) + "," + R(l->m_boundingCirclePct) + "," +
               I(l->m_increaseFrames) + "," + I(l->m_decreaseFrames);
    if (auto* v = dynamic_cast<ViewShakeFXNugget*>(n)) return "ViewShake:" + I((int)v->m_shake);
    if (auto* t = dynamic_cast<TerrainScorchFXNugget*>(n)) return "TerrainScorch:" + I(t->m_scorch) + "," + R(t->m_radius);
    if (auto* p = dynamic_cast<ParticleSystemFXNugget*>(n))
        return "ParticleSystem:" + std::string(p->m_name.str()) + "," + I(p->m_count) + "," + V3(p->m_offset) + "," +
               RV(p->m_radius) + "," + RV(p->m_height) + "," + RV(p->m_delay) + "," + R(p->m_rotateX) + "," +
               R(p->m_rotateY) + "," + R(p->m_rotateZ) + "," + I(p->m_orientToObject) + "," + I(p->m_ricochet) + "," +
               I(p->m_attachToObject) + "," + I(p->m_createAtGroundHeight) + "," + I(p->m_useCallersRadius);
    if (auto* b = dynamic_cast<FXListAtBonePosFXNugget*>(n))
        return "FXListAtBonePos:" + fxListName(b->m_fx) + "," + std::string(b->m_boneName.str()) + "," + I(b->m_orientToBone);
    return "Unknown";
}

static void dumpParticleSystems() {
    for (auto it = TheParticleSystemManager->beginParticleSystemTemplate();
         it != TheParticleSystemManager->endParticleSystemTemplate(); ++it) {
        const ParticleSystemTemplate* t = it->second;
        const std::string n = t->m_name.str();
        put("ParticleSystem", n, "Priority", I(t->m_priority));
        put("ParticleSystem", n, "IsOneShot", I(t->m_isOneShot));
        put("ParticleSystem", n, "Shader", I(t->m_shaderType));
        put("ParticleSystem", n, "Type", I(t->m_particleType));
        put("ParticleSystem", n, "ParticleName", t->m_particleTypeName.str());
        put("ParticleSystem", n, "AngleZ", RV(t->m_angleZ));
        put("ParticleSystem", n, "AngularRateZ", RV(t->m_angularRateZ));
        put("ParticleSystem", n, "AngularDamping", RV(t->m_angularDamping));
        put("ParticleSystem", n, "VelocityDamping", RV(t->m_velDamping));
        put("ParticleSystem", n, "Gravity", R(t->m_gravity));
        put("ParticleSystem", n, "SlaveSystem", t->m_slaveSystemName.str());
        put("ParticleSystem", n, "SlavePosOffset", V3(t->m_slavePosOffset));
        put("ParticleSystem", n, "PerParticleAttachedSystem", t->m_attachedSystemName.str());
        put("ParticleSystem", n, "Lifetime", RV(t->m_lifetime));
        put("ParticleSystem", n, "SystemLifetime", I(t->m_systemLifetime));
        put("ParticleSystem", n, "Size", RV(t->m_startSize));
        put("ParticleSystem", n, "StartSizeRate", RV(t->m_startSizeRate));
        put("ParticleSystem", n, "SizeRate", RV(t->m_sizeRate));
        put("ParticleSystem", n, "SizeRateDamping", RV(t->m_sizeRateDamping));
        put("ParticleSystem", n, "VolParticleDepth", I(t->m_volumeParticleDepth));
        put("ParticleSystem", n, "ColorScale", RV(t->m_colorScale));
        put("ParticleSystem", n, "BurstDelay", RV(t->m_burstDelay));
        put("ParticleSystem", n, "BurstCount", RV(t->m_burstCount));
        put("ParticleSystem", n, "InitialDelay", RV(t->m_initialDelay));
        put("ParticleSystem", n, "DriftVelocity", V3(t->m_driftVelocity));
        put("ParticleSystem", n, "VelocityType", I(t->m_emissionVelocityType));
        put("ParticleSystem", n, "VolumeType", I(t->m_emissionVolumeType));
        put("ParticleSystem", n, "IsHollow", I(t->m_isEmissionVolumeHollow));
        put("ParticleSystem", n, "IsGroundAligned", I(t->m_particleAlignment));
        put("ParticleSystem", n, "IsEmitAboveGroundOnly", I(t->m_isEmitAboveGroundOnly));
        put("ParticleSystem", n, "IsParticleUpTowardsEmitter", I(t->m_isParticleUpTowardsEmitter));
        put("ParticleSystem", n, "WindMotion", I(t->m_windMotion));
        put("ParticleSystem", n, "WindAngleChange", R(t->m_windAngleChangeMin) + "," + R(t->m_windAngleChangeMax));
        put("ParticleSystem", n, "WindPingPongStart", R(t->m_windMotionStartAngleMin) + "," + R(t->m_windMotionStartAngleMax));
        put("ParticleSystem", n, "WindPingPongEnd", R(t->m_windMotionEndAngleMin) + "," + R(t->m_windMotionEndAngleMax));
        std::string alpha, color;
        for (int i = 0; i < MAX_KEYFRAMES; ++i) {
            alpha += RV(t->m_alphaKey[i].var) + "@" + I(t->m_alphaKey[i].frame) + ";";
            color += Rgb3(t->m_colorKey[i].color) + "@" + I(t->m_colorKey[i].frame) + ";";
        }
        put("ParticleSystem", n, "AlphaKeys", alpha);
        put("ParticleSystem", n, "ColorKeys", color);
        const GameClientRandomVariable* vel = reinterpret_cast<const GameClientRandomVariable*>(&t->m_emissionVelocity);
        put("ParticleSystem", n, "EmissionVelocity", RV(vel[0]) + ";" + RV(vel[1]) + ";" + RV(vel[2]));
        const Real* vol = reinterpret_cast<const Real*>(&t->m_emissionVolume);
        std::string v;
        for (int i = 0; i < 6; ++i) v += R(vol[i]) + ",";
        put("ParticleSystem", n, "EmissionVolume", v);
    }
}

static void dumpFXLists() {
    for (auto& kv : TheFXListStore->m_fxmap) {
        const std::string n = TheNameKeyGenerator->keyToName(kv.first).str();
        std::string all;
        for (FXNugget* nug : kv.second.m_nuggets) all += nugget(nug) + ";";
        put("FXList", n, "Nuggets", all);
    }
}

static void dumpImages() {
    for (auto& kv : TheMappedImageCollection->m_imageMap) {
        const Image* im = kv.second;
        const std::string n = im->m_name.str();
        put("MappedImage", n, "Texture", im->m_filename.str());
        put("MappedImage", n, "TextureSize", I(im->m_textureSize.x) + "," + I(im->m_textureSize.y));
        put("MappedImage", n, "UV", R(im->m_UVCoords.lo.x) + "," + R(im->m_UVCoords.lo.y) + "," +
                                        R(im->m_UVCoords.hi.x) + "," + R(im->m_UVCoords.hi.y));
        put("MappedImage", n, "ImageSize", I(im->m_imageSize.x) + "," + I(im->m_imageSize.y));
        put("MappedImage", n, "Status", I(im->m_status));
    }
}

int main(int argc, char** argv) {
    if (argc < 2) return 2;
    oracle_wp51::World world;
    TheGameText = new LabelText;
    std::string dir = getenv("ZH_DIR") ? getenv("ZH_DIR") : std::string(getenv("HOME")) + "/Games/generalszh";
    TheLocalFileSystem = new StdLocalFileSystem;
    BIGFileSystem* big = new BIGFileSystem;
    TheArchiveFileSystem = big;
    TheFileSystem = new FileSystem;
    big->loadArchiveFilesFromDirectory(dir.c_str(), "*.big", FALSE, TRUE);
    big->loadArchiveFilesFromDirectory((dir + "/ZH_Generals").c_str(), "*.big", FALSE, FALSE);

    // `GameEngine::init` order: particles, FX lists, then the client's images.
    static const char* PATHS[] = {
        "Data\\INI\\ParticleSystem",
        "Data\\INI\\Default\\FXList", "Data\\INI\\FXList",
        "Data\\INI\\MappedImages\\TextureSize_512", "Data\\INI\\MappedImages\\HandCreated",
    };
    for (const char* p : PATHS) {
        fprintf(stdout, "load %s\n", p);
        fflush(stdout);
        try {
            INI ini;
            ini.loadFileDirectory(p, INI_LOAD_OVERWRITE, nullptr, INI::LoadFlags_SearchSubDirs);
        } catch (...) {
            fprintf(stdout, "FAILED %s\n", p);
            return 1;
        }
    }
    dumpParticleSystems();
    dumpFXLists();
    dumpImages();

    std::sort(g_lines.begin(), g_lines.end());
    if (const char* dump = getenv("ORACLE_DUMP")) {
        FILE* f = fopen(dump, "wb");
        for (const std::string& l : g_lines) fprintf(f, "%s\n", l.c_str());
        fclose(f);
    }
    std::map<std::pair<std::string, std::string>, std::pair<unsigned, unsigned long long>> sums;
    for (const std::string& l : g_lines) {
        const size_t a = l.find('|');
        const size_t b = l.find('|', a + 1);
        const size_t c = l.find('=', b + 1);
        auto& s = sums[{l.substr(0, a), l.substr(b + 1, c - b - 1)}];
        if (s.first == 0) s.second = 0xcbf29ce484222325ULL;
        ++s.first;
        for (char ch : l + "\n") s.second = (s.second ^ (unsigned char)ch) * 0x100000001b3ULL;
    }
    FILE* out = fopen(argv[1], "wb");
    fprintf(out, "[\n");
    size_t i = 0;
    for (auto& kv : sums) {
        fprintf(out, "{\"cat\":\"%s\",\"field\":\"%s\",\"count\":%u,\"fnv\":\"%016llx\"}%s\n",
            kv.first.first.c_str(), kv.first.second.c_str(), kv.second.first, kv.second.second,
            ++i == sums.size() ? "" : ",");
    }
    fprintf(out, "]\n");
    fclose(out);
    _Exit(0);
}
