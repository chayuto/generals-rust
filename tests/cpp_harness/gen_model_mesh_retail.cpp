// Local-only oracle for the prepared mesh data of every model a retail template's default state uses
// (docs/CLIENT_ARCHITECTURE_PLAN.md, R2 second slice): creates each model with the stock W3D asset
// manager reading out of the archives, walks its HLod levels and the `MeshModelClass` of each mesh, and
// writes one count and FNV-1a 64 digest per field over the sorted "field|key=value" lines. The retail
// data itself is never written.
//   argv[1]: digest JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
//   ORACLE_DUMP: optional file for the lines (do not commit).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_model_mesh_retail.cpp -o <bin>
// The line format is mirrored by crates/zh_client_core/src/mesh_prep.rs (`digest_lines`).
//
// Keys are the lower-case model name (`lods`) or mesh name (the rest). Fields:
//   lods:      HLod `CurLod` and, per level, the max screen size and each `sub-object@bone#class`; then
//              the additional (aggregate) models; a plain model is `plain:<name>#<class>`
//   geometry:  vertex and polygon counts, skin / two-sided / cast-shadow flags, positions, polygons
//   normals:   `Get_Vertex_Normal_Array`
//   bones:     `Get_Vertex_Bone_Links` of a skin, `-` otherwise
//   uvs:       per pass and stage with a UV source, the array as the loader stores it (V flipped)
//   materials: per pass the vertex material of each vertex (first-seen numbering), then each
//              material's colours and scalars
//   shaders:   per pass the `ShaderClass::Get_Bits` of each polygon
//   textures:  per pass and stage the lower-case texture name of each polygon
//   colors:    the colour arrays of the material description, when present
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <set>
#include <string>
#include <vector>

#include "oracle_common.h"
#include "oracle_wp51_world.h"
#include "WWMath/wwmath.h"
#include "WWLib/hashtemplate.h"
#include "WWLib/wwstring.h"
#include "WWLib/ffactory.h"
#include "WWLib/ramfile.h"
#include "Common/BIGFileSystem.h"
#include "Common/FileSystem.h"
#include "Common/ThingFactory.h"
#include "Common/ThingTemplate.h"
#include "GameClient/Drawable.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/StdDevice/Common/StdLocalFileSystem.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/W3DDevice/Common/W3DModuleFactory.h"

struct SDL_Window;

#define private public
#define protected public
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/W3DDevice/GameClient/Module/W3DModelDraw.h"
#include "../../vendor/GeneralsX/GeneralsMD/Code/GameEngineDevice/Include/W3DDevice/GameClient/W3DAssetManager.h"
#include "WW3D2/hlod.h"
#include "WW3D2/mesh.h"
#include "WW3D2/meshmdl.h"
#include "WW3D2/meshmatdesc.h"
#include "WW3D2/vertmaterial.h"
#include "WW3D2/texture.h"
#undef private
#undef protected

// The one member of `W3DDisplay` used here; its header does not stand alone.
class W3DDisplay {
public:
    static W3DAssetManager* m_assetManager;
};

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
static void put(const char* field, const std::string& key, const std::string& value) {
    g_lines.push_back(std::string(field) + "|" + key + "=" + value);
}
static std::string R(Real v) {
    UnsignedInt u;
    memcpy(&u, &v, 4);
    char b[16];
    snprintf(b, sizeof(b), "%08x", u);
    return b;
}
static std::string I(long long v) { return std::to_string(v); }
static std::string M(const Matrix3D& m) {
    std::string s;
    for (int r = 0; r < 3; ++r)
        for (int c = 0; c < 4; ++c) s += R(m[r][c]) + (r == 2 && c == 3 ? "" : ",");
    return s;
}

// The models come out of the archives as the game's file factory finds them.
static int g_missing = 0;
struct ArchiveFactory : FileFactoryClass {
    FileClass* Get_File(const char* name) override {
        static const char* const kDirs[] = {"Data\\English\\Art\\W3D\\", "Art\\W3D\\"};
        for (const char* dir : kDirs) {
            File* f = TheFileSystem->openFile((std::string(dir) + name).c_str(), File::READ | File::BINARY);
            if (!f) continue;
            const int size = f->size();
            char* bytes = new char[size > 0 ? size : 1];
            f->seek(0, File::START);
            f->read(bytes, size);
            f->close();
            return new RAMFileClass(bytes, size);
        }
        ++g_missing;
        return new RAMFileClass((void*)nullptr, 0);
    }
    void Return_File(FileClass* f) override { delete f; }
};

struct InUpdateTag { using type = Bool GameLogic::*; };
template struct MemberAccess<InUpdateTag, &GameLogic::m_isInUpdate>;
inline Bool GameLogic::*access_member(InUpdateTag);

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

    TheModuleFactory = new W3DModuleFactory;
    TheModuleFactory->init();

    static const char* PATHS[] = {
        "Data\\INI\\Default\\GameData", "Data\\INI\\GameData",
        "Data\\INI\\Default\\Science", "Data\\INI\\Science",
        "Data\\INI\\Default\\Roads", "Data\\INI\\Roads",
        "Data\\INI\\ParticleSystem",
        "Data\\INI\\Default\\FXList", "Data\\INI\\FXList",
        "Data\\INI\\Weapon",
        "Data\\INI\\Default\\ObjectCreationList", "Data\\INI\\ObjectCreationList",
        "Data\\INI\\Locomotor",
        "Data\\INI\\Default\\SpecialPower", "Data\\INI\\SpecialPower",
        "Data\\INI\\DamageFX", "Data\\INI\\Armor",
        "Data\\INI\\Default\\Object", "Data\\INI\\Object",
        "Data\\INI\\Default\\Upgrade", "Data\\INI\\Upgrade",
        "Data\\INI\\Default\\CommandButton", "Data\\INI\\CommandButton", "Data\\INI\\CommandSet",
        "Data\\INI\\Default\\AIData", "Data\\INI\\AIData",
        "Data\\INI\\Default\\Crate", "Data\\INI\\Crate",
    };
    for (const char* p : PATHS) {
        try {
            INI ini;
            ini.loadFileDirectory(p, INI_LOAD_OVERWRITE, nullptr, INI::LoadFlags_SearchSubDirs);
        } catch (...) {
            fprintf(stderr, "FAILED %s\n", p);
            return 1;
        }
    }

    static ArchiveFactory factory;
    _TheFileFactory = &factory;
    WWMath::Init();
    W3DDisplay::m_assetManager = new W3DAssetManager;
    W3DDisplay::m_assetManager->Set_WW3D_Load_On_Demand(true);
    // Bones are only validated inside a logic update.
    TheGameLogic->*access_member(InUpdateTag()) = TRUE;

    int templates = 0, failed = 0, missing_models = 0, meshes = 0, with_colors = 0;
    std::set<std::string> models;
    for (const ThingTemplate* t = TheThingFactory->firstTemplate(); t; t = t->friend_getNextTemplate()) {
        Drawable* draw = nullptr;
        try {
            draw = TheThingFactory->newDrawable(t);
        } catch (...) {
            failed++;
            continue;
        }
        if (!draw) continue;
        bool any = false;
        for (DrawModule** dm = draw->getDrawModules(); *dm; ++dm)
            if (auto* m = dynamic_cast<W3DModelDraw*>(*dm)) {
                const ModelConditionInfo* st = m->findBestInfo(ModelConditionFlags());
                if (!st || st->m_modelName.isEmpty()) continue;
                std::string model = st->m_modelName.str();
                for (char& c : model) c = (char)tolower((unsigned char)c);
                models.insert(model);
                any = true;
            }
        if (any) templates++;
    }

    std::set<std::string> seen;
    for (const std::string& model : models) {
        RenderObjClass* ro = W3DDisplay::m_assetManager->Create_Render_Obj(model.c_str());
        if (!ro) {
            missing_models++;
            continue;
        }
        std::vector<RenderObjClass*> parts;
        std::string lods;
        if (ro->Class_ID() == RenderObjClass::CLASSID_HLOD) {
            HLodClass* h = (HLodClass*)ro;
            lods = "hlod;cur=" + I(h->CurLod) + ";";
            for (int i = 0; i < h->LodCount; ++i) {
                lods += I(i) + ":" + R(h->Lod[i].MaxScreenSize) + ":";
                for (int n = 0; n < h->Lod[i].Count(); ++n) {
                    RenderObjClass* m = h->Lod[i][n].Model;
                    std::string nm = m ? m->Get_Name() : "?";
                    for (char& c : nm) c = (char)tolower((unsigned char)c);
                    lods += nm + "@" + I(h->Lod[i][n].BoneIndex) + "#" + I(m ? m->Class_ID() : -1) + ",";
                    if (m) parts.push_back(m);
                }
                lods += ";";
            }
            lods += "add:";
            for (int n = 0; n < h->AdditionalModels.Count(); ++n) {
                RenderObjClass* m = h->AdditionalModels[n].Model;
                std::string nm = m ? m->Get_Name() : "?";
                for (char& c : nm) c = (char)tolower((unsigned char)c);
                lods += nm + "@" + I(h->AdditionalModels[n].BoneIndex) + "#" + I(m ? m->Class_ID() : -1) + ",";
                if (m) parts.push_back(m);
            }
        } else {
            std::string nm = ro->Get_Name();
            for (char& c : nm) c = (char)tolower((unsigned char)c);
            lods = "plain:" + nm + "#" + I(ro->Class_ID());
            parts.push_back(ro);
        }
        put("lods", model, lods);
        for (RenderObjClass* p : parts) {
            if (p->Class_ID() != RenderObjClass::CLASSID_MESH) continue;
            MeshClass* mesh = (MeshClass*)p;
            std::string key = mesh->Get_Name();
            for (char& c : key) c = (char)tolower((unsigned char)c);
            if (!seen.insert(key).second) continue;
            MeshModelClass* mm = mesh->Peek_Model();
            if (!mm) continue;
            meshes++;
            const int nv = mm->Get_Vertex_Count(), np = mm->Get_Polygon_Count();
            const int passes = mm->Get_Pass_Count();
            {
                std::string s = I(nv) + "," + I(np) + "," + I(mm->Get_Flag(MeshGeometryClass::SKIN) ? 1 : 0) + "," +
                                I(mm->Get_Flag(MeshGeometryClass::TWO_SIDED) ? 1 : 0) + "," +
                                I(mm->Get_Flag(MeshGeometryClass::CAST_SHADOW) ? 1 : 0) + ";";
                const Vector3* v = mm->Get_Vertex_Array();
                for (int i = 0; i < nv; ++i) s += R(v[i].X) + "," + R(v[i].Y) + "," + R(v[i].Z) + ";";
                const TriIndex* tri = mm->Get_Polygon_Array();
                for (int i = 0; i < np; ++i) s += I(tri[i].I) + "," + I(tri[i].J) + "," + I(tri[i].K) + ";";
                put("geometry", key, s);
            }
            {
                std::string s;
                const Vector3* n = mm->Get_Vertex_Normal_Array();
                for (int i = 0; i < nv; ++i) s += R(n[i].X) + "," + R(n[i].Y) + "," + R(n[i].Z) + ";";
                put("normals", key, s);
            }
            {
                std::string s = "-";
                if (mm->Get_Flag(MeshGeometryClass::SKIN)) {
                    const unsigned short* b = mm->Get_Vertex_Bone_Links();
                    s.clear();
                    for (int i = 0; i < nv; ++i) s += I(b[i]) + ",";
                }
                put("bones", key, s);
            }
            MeshMatDescClass* md = mm->CurMatDesc;
            {
                std::string s = I(passes) + ";";
                for (int pass = 0; pass < passes; ++pass)
                    for (int stage = 0; stage < MeshMatDescClass::MAX_TEX_STAGES; ++stage) {
                        if (!md->Has_UV(pass, stage)) continue;
                        const Vector2* uv = md->Get_UV_Array(pass, stage);
                        s += I(pass) + "." + I(stage) + ":";
                        if (!uv) { s += "null;"; continue; }
                        for (int i = 0; i < nv; ++i) s += R(uv[i].X) + "," + R(uv[i].Y) + ";";
                    }
                put("uvs", key, s);
            }
            {
                std::string s = I(passes) + ";";
                std::vector<VertexMaterialClass*> uniq;
                for (int pass = 0; pass < passes; ++pass) {
                    s += "p" + I(pass) + ":";
                    for (int i = 0; i < nv; ++i) {
                        VertexMaterialClass* vm = md->Peek_Material(i, pass);
                        int id = -1;
                        if (vm) {
                            auto it = std::find(uniq.begin(), uniq.end(), vm);
                            if (it == uniq.end()) { uniq.push_back(vm); it = uniq.end() - 1; }
                            id = (int)(it - uniq.begin());
                        }
                        s += I(id) + ",";
                    }
                    s += ";";
                }
                for (VertexMaterialClass* vm : uniq) {
                    Vector3 a, d, e, sp;
                    vm->Get_Ambient(&a); vm->Get_Diffuse(&d); vm->Get_Emissive(&e); vm->Get_Specular(&sp);
                    s += "m:" + R(a.X) + R(a.Y) + R(a.Z) + "," + R(d.X) + R(d.Y) + R(d.Z) + "," + R(e.X) + R(e.Y) + R(e.Z) +
                         "," + R(sp.X) + R(sp.Y) + R(sp.Z) + "," + R(vm->Get_Shininess()) + "," + R(vm->Get_Opacity()) + ";";
                }
                put("materials", key, s);
            }
            {
                std::string s;
                for (int pass = 0; pass < passes; ++pass) {
                    s += "p" + I(pass) + ":";
                    for (int i = 0; i < np; ++i) {
                        char b[16];
                        snprintf(b, sizeof(b), "%x,", md->Get_Shader(i, pass).Get_Bits());
                        s += b;
                    }
                    s += ";";
                }
                put("shaders", key, s);
            }
            {
                std::string s;
                for (int pass = 0; pass < passes; ++pass)
                    for (int stage = 0; stage < MeshMatDescClass::MAX_TEX_STAGES; ++stage) {
                        if (!md->Has_Texture_Data(pass, stage)) continue;
                        s += I(pass) + "." + I(stage) + ":";
                        for (int i = 0; i < np; ++i) {
                            TextureClass* tx = md->Peek_Texture(i, pass, stage);
                            std::string nm = tx ? ((StringClass&)tx->Get_Texture_Name()).Peek_Buffer() : "-";
                            for (char& c : nm) c = (char)tolower((unsigned char)c);
                            s += nm + ",";
                        }
                        s += ";";
                    }
                put("textures", key, s);
            }
            {
                std::string s;
                for (int a = 0; a < 2; ++a) {
                    if (!md->Has_Color_Array(a)) continue;
                    s += I(a) + ":";
                    unsigned* c = md->Get_Color_Array(a, false);
                    for (int i = 0; i < nv; ++i) { char b[16]; snprintf(b, sizeof(b), "%x,", c[i]); s += b; }
                    s += ";";
                }
                if (!s.empty()) { with_colors++; put("colors", key, s); }
            }
        }
    }
    fprintf(stderr, "templates=%d models=%zu missing_models=%d meshes=%d with_colors=%d failed=%d missing_files=%d\n",
            templates, models.size(), missing_models, meshes, with_colors, failed, g_missing);

    std::sort(g_lines.begin(), g_lines.end());
    if (const char* dump = getenv("ORACLE_DUMP")) {
        FILE* f = fopen(dump, "wb");
        for (const std::string& l : g_lines) fprintf(f, "%s\n", l.c_str());
        fclose(f);
    }
    std::map<std::string, std::pair<size_t, unsigned long long>> digest;
    for (auto& l : g_lines) {
        auto& d =
            digest.emplace(l.substr(0, l.find('|')), std::make_pair((size_t)0, 0xcbf29ce484222325ULL)).first->second;
        d.first++;
        for (unsigned char c : l + "\n") d.second = (d.second ^ c) * 0x100000001b3ULL;
    }
    FILE* f = fopen(argv[1], "wb");
    fprintf(f, "{\n  \"templates\": %d,\n  \"models\": %zu,\n  \"meshes\": %d,\n  \"vectors\": [\n", templates,
            models.size(), meshes);
    size_t i = 0;
    for (auto& kv : digest)
        fprintf(f, "    { \"seed\": 0, \"field\": \"%s\", \"count\": %zu, \"digest\": \"%016llx\" }%s\n",
                kv.first.c_str(), kv.second.first, kv.second.second, ++i == digest.size() ? "" : ",");
    fprintf(f, "  ]\n}\n");
    fclose(f);
    fflush(stdout);
    _Exit(0);
}
