// Local-only oracle for slice U3 of docs/CLIENT_ARCHITECTURE_PLAN.md, the selection part of the
// client's message translators. The real Keyboard, Mouse, MessageStream, MetaEventTranslator,
// SelectionTranslator and HintSpyTranslator (with the retail Data\INI\CommandMap) run seeded
// scenarios of raw input over a small scripted world: real Objects and Drawables made from
// in-memory INI (my soldiers, tanks and a barracks, an enemy tank and hut, a civilian, a tree, a
// crate, a bunker that can be garrisoned, a unit that cannot be selected, a hidden one and one
// that is only ever force-attackable), hot-key squads on the local player, a tactical view that
// maps world x,y straight to pixels and finds drawables within 12 pixels, and an in-game UI
// whose selection list and mode flags are plain state. The context command a point click would
// evaluate (GameClient::evaluateContextCommand) is canned: attack for an enemy, enter for my
// barracks. The digest holds, per scenario, a count and FNV-1a 64 over what comes out of the
// chain (type and typed arguments of every message), and over the UI state after each frame
// (selection list, force-attack, selecting, scrolling, cursor, view look-at, hint calls).
// The "World" category digests what the real Object and Drawable answer for every scripted
// object, which the Rust test checks against its own table. Retail data is only read.
//   argv[1]: digest JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
//   ORACLE_DUMP: optional file for the lines (do not commit).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_input_orders.cpp -o <bin>
// The scenario script is mirrored by crates/zh_client_core/tests/golden_input_orders.rs.
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <map>
#include <set>
#include <string>
#include <vector>

#define private public
#define protected public
#include "oracle_wp51_world.h"
#include "Common/ActionManager.h"
#include "Common/BIGFileSystem.h"
#include "Common/FileSystem.h"
#include "Common/INI.h"
#include "Common/INIException.h"
#include "Common/MessageStream.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "Common/ThingTemplate.h"
#include "GameClient/ControlBar.h"
#include "GameClient/Drawable.h"
#include "GameClient/GameClient.h"
#include "GameClient/HintSpy.h"
#include "GameClient/InGameUI.h"
#include "GameClient/KeyDefs.h"
#include "GameClient/Keyboard.h"
#include "GameClient/MetaEvent.h"
#include "GameClient/Mouse.h"
#include "GameClient/SelectionInfo.h"
#include "GameClient/SelectionXlat.h"
#include "GameClient/View.h"
#include "GameLogic/Squad.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/StdDevice/Common/StdLocalFileSystem.h"

class OKeyboard : public Keyboard {
public:
    std::deque<KeyboardIO> q;
    Bool caps = FALSE;
    Bool getCapsState() override { return caps; }
    void getKey(KeyboardIO* k) override {
        if (q.empty()) {
            k->key = KEY_NONE;
            k->state = 0;
            k->status = 0;
        } else {
            *k = q.front();
            q.pop_front();
        }
    }
};

static std::string g_ui;  // the UI events of the frame
static int g_cursor = 0;

class OMouse : public Mouse {
public:
    std::deque<MouseIO> q;
    void setCursor(MouseCursor c) override { g_cursor = (int)c; g_ui += " cur" + std::to_string((int)c); }
    void initCursorResources() override {}
    void capture() override {}
    void releaseCapture() override {}
    UnsignedByte getMouseEvent(MouseIO* r, Bool) override {
        if (q.empty()) return MOUSE_NONE;
        *r = q.front();
        q.pop_front();
        return MOUSE_OK;
    }
};

class LabelText : public oracle_wp51::NullGameText {
public:
    UnicodeString fetch(const Char* label, Bool* exists = nullptr) override {
        if (exists) *exists = TRUE;
        UnicodeString text;
        text.set(L"x");  // INI::parseAndTranslateLabel rejects an empty text
        return text;
    }
    UnicodeString fetch(AsciiString label, Bool* exists = nullptr) override { return fetch(label.str(), exists); }
};

struct Fnv {
    uint64_t h = 14695981039346656037ull;
    uint64_t n = 0;
    void add(const std::string& s) {
        for (unsigned char c : s) { h ^= c; h *= 1099511628211ull; }
        h ^= '\n'; h *= 1099511628211ull;
        ++n;
    }
};

struct Gen {
    uint32_t x;
    explicit Gen(uint32_t s) : x((0x9E3779B9u ^ (s * 2654435761u)) | 1u) {}
    uint32_t next() { x ^= x << 13; x ^= x >> 17; x ^= x << 5; return x; }
};
static std::string I(long long v) { return std::to_string(v); }
static std::string X(unsigned long long v) { char b[24]; snprintf(b, sizeof b, "%llx", v); return b; }
static std::string F(float f) { uint32_t b; memcpy(&b, &f, 4); return X(b); }

static std::string dumpMsg(const GameMessage* m) {
    std::string s = "T" + I((int)m->getType()) + "(";
    for (int i = 0; i < m->getArgumentCount(); ++i) {
        if (i) s += ",";
        const GameMessageArgumentType* a = m->getArgument(i);
        switch (m->getArgumentDataType(i)) {
            case ARGUMENTDATATYPE_INTEGER: s += "i" + I(a->integer); break;
            case ARGUMENTDATATYPE_REAL: s += "r" + F(a->real); break;
            case ARGUMENTDATATYPE_BOOLEAN: s += "b" + I(a->boolean); break;
            case ARGUMENTDATATYPE_OBJECTID: s += "o" + I(a->objectID); break;
            case ARGUMENTDATATYPE_DRAWABLEID: s += "d" + I(a->drawableID); break;
            case ARGUMENTDATATYPE_LOCATION: s += "l" + F(a->location.x) + ":" + F(a->location.y) + ":" + F(a->location.z); break;
            case ARGUMENTDATATYPE_PIXEL: s += "p" + I(a->pixel.x) + ":" + I(a->pixel.y); break;
            case ARGUMENTDATATYPE_PIXELREGION:
                s += "g" + I(a->pixelRegion.lo.x) + ":" + I(a->pixelRegion.lo.y) + ":" + I(a->pixelRegion.hi.x) + ":" + I(a->pixelRegion.hi.y);
                break;
            default: s += "?" + I((int)m->getArgumentDataType(i)); break;
        }
    }
    return s + ")";
}

// ------------------------------------------------------------------ the scripted world

struct Spec { const char* tmpl; char team; int x, y; int flags; };  // flags: 1 hidden, 2 unselectable
static const Spec SPECS[] = {
    {"XSoldier", 'A', 100, 100, 0},  // 0
    {"XSoldier", 'A', 130, 100, 0},  // 1
    {"XSoldier", 'A', 400, 300, 0},  // 2
    {"XTank", 'A', 200, 200, 0},     // 3
    {"XTank", 'A', 230, 210, 0},     // 4
    {"XBarracks", 'A', 600, 100, 0}, // 5
    {"XTank", 'B', 300, 400, 0},     // 6
    {"XHut", 'B', 500, 450, 0},      // 7
    {"XCivilian", 'N', 350, 150, 0}, // 8
    {"XTree", 'N', 150, 450, 0},     // 9
    {"XCrate", 'N', 700, 500, 0},    // 10
    {"XSoldier", 'A', 100, 300, 1},  // 11 hidden
    {"XSoldier", 'A', 150, 300, 2},  // 12 unselectable
    {"XGhost", 'A', 250, 50, 0},     // 13 force-attackable only
    {"XBunker", 'A', 500, 250, 0},   // 14 garrisonable
    {"XSoldier", 'A', 420, 310, 0},  // 15 next to 2
};
static const int NSPEC = sizeof SPECS / sizeof SPECS[0];
static std::vector<Drawable*> g_draws;  // creation order

class OGameClient : public oracle_wp51::NullGameClient {
public:
    GameMessage::Type evaluateContextCommand(Drawable* draw, const Coord3D*, CommandTranslator::CommandEvaluateType) override {
        const Object* o = draw ? draw->getObject() : nullptr;
        if (!o) return GameMessage::MSG_INVALID;
        if (!o->isLocallyControlled() && ThePlayerList->getLocalPlayer()->getRelationship(o->getTeam()) == ENEMIES) return GameMessage::MSG_DO_ATTACK_OBJECT;
        if (!strcmp(o->getTemplate()->getName().str(), "XBarracks")) return GameMessage::MSG_ENTER;
        return GameMessage::MSG_INVALID;
    }
};

class OView : public View {
public:
    static Bool callbackFilterPoint(Drawable*, void*) { return TRUE; }
    Drawable* pickDrawable(const ICoord2D* s, Bool, PickType pickType) override {
        KindOfMaskType want;
        translatePickTypesToKindof((UnsignedInt)pickType, want);
        for (Drawable* d = TheGameClient->firstDrawable(); d; d = d->getNextDrawable()) {
            if (d->isDrawableEffectivelyHidden()) continue;
            if (!d->getTemplate()->isAnyKindOf(want)) continue;
            const Coord3D* p = d->getPosition();
            if (std::abs((int)p->x - s->x) <= 12 && std::abs((int)p->y - s->y) <= 12) return d;
        }
        return nullptr;
    }
    Int iterateDrawablesInRegion(IRegion2D* r, Bool (*cb)(Drawable*, void*), void* ud) override {
        const int pad = (r->hi.x == r->lo.x && r->hi.y == r->lo.y) ? 12 : 0;
        Int n = 0;
        for (Drawable* d = TheGameClient->firstDrawable(); d; d = d->getNextDrawable()) {
            const Coord3D* p = d->getPosition();
            const int x = (int)p->x, y = (int)p->y;
            if (x >= r->lo.x - pad && x <= r->hi.x + pad && y >= r->lo.y - pad && y <= r->hi.y + pad)
                if (cb(d, ud)) ++n;
        }
        return n;
    }
    void forceRedraw() override {}
    Bool isDoingScriptedCamera() override { return FALSE; }
    void stopDoingScriptedCamera() override {}
    WorldToScreenReturn worldToScreenTriReturn(const Coord3D* w, ICoord2D* s) override {
        s->x = (Int)w->x; s->y = (Int)w->y;
        return WTS_INSIDE_FRUSTUM;
    }
    Bool screenToTerrain(const ICoord2D* s, Coord3D* w) override { w->x = (Real)s->x; w->y = (Real)s->y; w->z = 0; return TRUE; }
    PlaneClass::IntersectionResType screenToWorldAtZ(const ICoord2D*, Coord3D*, Real) override { return PlaneClass::NO_INTERSECTION; }
    void drawView() override {}
    void updateView() override {}
    void stepView() override {}
    void setGuardBandBias(const Coord2D*) override {}
    void lookAt(const Coord3D* o) override { m_pos = *o; g_ui += " look" + F(o->x) + ":" + F(o->y); ++looks; }
    void setMouseLock(Bool l) override { View::setMouseLock(l); g_ui += l ? " lock1" : " lock0"; }
    int looks = 0;
};

static CommandButton g_guiButtons[3];
class OUI : public oracle_wp51::NullInGameUI {
public:
    const CommandButton* gui = nullptr;
    Bool inputEnabled = TRUE, quit = FALSE, prevent = FALSE, scrolling = FALSE;
    ObjectID place = INVALID_ID;
    int messages = 0;
    static void rec(const char* k, const GameMessage* m) { g_ui += std::string(" ") + k + (m ? I((int)m->getType()) : std::string("null")); }
    void beginAreaSelectHint(const GameMessage* m) override { rec("begin", m); }
    void endAreaSelectHint(const GameMessage* m) override { rec("end", m); }
    void createMoveHint(const GameMessage* m) override { rec("move", m); }
    void createAttackHint(const GameMessage* m) override { rec("attack", m); }
    void createForceAttackHint(const GameMessage* m) override { rec("force", m); }
    void createMouseoverHint(const GameMessage* m) override { rec("over", m); }
    void createCommandHint(const GameMessage* m) override { rec("command", m); }
    void createGarrisonHint(const GameMessage* m) override { rec("garrison", m); }
    void message(UnicodeString, ...) override { ++messages; g_ui += " msg"; }
    const CommandButton* getGUICommand() const override { return gui; }
    void setGUICommand(const CommandButton* c) override { gui = c; g_ui += " clearGui"; }
    void setSelecting(Bool s) override { g_ui += s ? " selecting1" : " selecting0"; m_isSelecting = s; }
    void setScrolling(Bool s) override { scrolling = s; g_ui += s ? " scroll1" : " scroll0"; }
    Bool isScrolling() override { return scrolling; }
    Bool getInputEnabled() override { return inputEnabled; }
    Bool isQuitMenuVisible() const override { return quit; }
    ObjectID getPendingPlaceSourceObjectID() override { return place; }
    void placeBuildAvailable(const ThingTemplate*, Drawable*) override { g_ui += " cancelPlace"; place = INVALID_ID; }
    Bool getPreventLeftClickDeselectionInAlternateMouseModeForOneClick() const override { return prevent; }
    void setPreventLeftClickDeselectionInAlternateMouseModeForOneClick(Bool s) override { prevent = s; g_ui += s ? " prevent1" : " prevent0"; }
    // the selection list without the control bar
    void selectDrawable(Drawable* d) override {
        if (!d->isSelected()) {
            d->friend_setSelected();
            m_selectedDrawables.push_front(d);
            incrementSelectCount();
        }
    }
    void deselectDrawable(Drawable* d) override {
        if (d->isSelected()) {
            d->friend_clearSelected();
            m_selectedDrawables.erase(std::find(m_selectedDrawables.begin(), m_selectedDrawables.end(), d));
            decrementSelectCount();
        }
    }
    void deselectAllDrawables() override {
        const bool had = !m_selectedDrawables.empty();
        while (!m_selectedDrawables.empty()) deselectDrawable(m_selectedDrawables.front());
        if (had) TheMessageStream->appendMessage(GameMessage::MSG_DESTROY_SELECTED_GROUP);
    }
    Int getSelectCount() override { return (Int)m_selectedDrawables.size(); }
};

static std::string kindsHex(const ThingTemplate* t) {
    unsigned __int128 v = 0;
    for (int k = 0; k < KINDOF_COUNT; ++k)
        if (t->isKindOf((KindOfType)k)) v |= (unsigned __int128)1 << k;
    return X((unsigned long long)(v >> 64)) + "_" + X((unsigned long long)v);
}

int main(int argc, char** argv) {
    if (argc < 2) return 2;
    static oracle_wp51::World world;
    oracle_wp51::World& w = world;
    std::string dir = getenv("ZH_DIR") ? getenv("ZH_DIR") : std::string(getenv("HOME")) + "/Games/generalszh";
    TheLocalFileSystem = new StdLocalFileSystem;
    BIGFileSystem* big = new BIGFileSystem;
    TheArchiveFileSystem = big;
    TheFileSystem = new FileSystem;
    big->loadArchiveFilesFromDirectory(dir.c_str(), "*.big", FALSE, TRUE);
    big->loadArchiveFilesFromDirectory((dir + "/ZH_Generals").c_str(), "*.big", FALSE, FALSE);

    TheGameText = new LabelText;
    TheMetaMap = new MetaMap;
    {
        INI ini;
        try {
            ini.loadFileDirectory("Data\\English\\CommandMap", INI_LOAD_OVERWRITE, nullptr);
            ini.loadFileDirectory("Data\\INI\\CommandMap", INI_LOAD_OVERWRITE, nullptr);
        } catch (const INIException& e) {
            fprintf(stderr, "INI error: %s\n", e.mFailureMessage);
            return 3;
        }
    }
    TheMetaMap->generateMetaMap();
    TheCommandList = new CommandList;

    const std::string body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
    const std::string geom = "  Geometry = CYLINDER\n  GeometryMajorRadius = 5\n  GeometryHeight = 8\n  GeometryIsSmall = No\n";
    auto object = [&](const char* name, const char* kinds, const std::string& rest) {
        return std::string("Object ") + name + "\n  KindOf = " + kinds + "\n" + geom + rest + "End\n";
    };
    std::string ini;
    ini += object("XSoldier", "INFANTRY SELECTABLE", body);
    ini += object("XTank", "VEHICLE SELECTABLE", body);
    ini += object("XBarracks", "STRUCTURE IMMOBILE SELECTABLE", body);
    ini += object("XHut", "STRUCTURE IMMOBILE SELECTABLE", body);
    ini += object("XCivilian", "INFANTRY SELECTABLE", body);
    ini += object("XTree", "SHRUBBERY IMMOBILE", body);
    ini += object("XCrate", "CRATE SELECTABLE", body);
    ini += object("XGhost", "VEHICLE FORCEATTACKABLE", body);
    ini += object("XBunker", "STRUCTURE IMMOBILE SELECTABLE",
                  body + "  Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 6\n    AllowInsideKindOf = INFANTRY\n  End\n");
    w.load_ini(ini.c_str());
    w.init_with_neutral_player();
    TheGameClient = new OGameClient;
    TheGameClient->setFrame(5);
    TheActionManager = new ActionManager;
    TheInGameUI = new OUI;
    OUI* ui = static_cast<OUI*>(TheInGameUI);
    OView* view = new OView;
    TheTacticalView = view;
    view->m_width = 800; view->m_height = 600; view->m_originX = 0; view->m_originY = 0;
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(1));
    Player* local = ThePlayerList->getLocalPlayer();
    std::vector<Object*> objs;
    for (int k = 0; k < NSPEC; ++k) {
        const Spec& sp = SPECS[k];
        Team* t = sp.team == 'A' ? w.team_a : sp.team == 'B' ? w.team_b : w.team_neutral;
        Coord3D pos = {(Real)sp.x, (Real)sp.y, 0.0f};
        Object* o = w.spawn_object(sp.tmpl, t, pos);
        if (!o || !o->getDrawable()) { fprintf(stderr, "spawn %d failed\n", k); return 4; }
        o->getDrawable()->setPosition(&pos);
        if (sp.flags & 1) o->getDrawable()->setDrawableHidden(true);
        if (sp.flags & 2) o->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNSELECTABLE));
        objs.push_back(o);
        g_draws.push_back(o->getDrawable());
    }
    const int squads[][4] = {{1, 0, 1, 3}, {2, 5, -1, -1}};
    for (auto& sq : squads)
        for (int j = 1; j < 4; ++j)
            if (sq[j] >= 0) local->getHotkeySquad(sq[0])->addObject(objs[sq[j]]);

    std::vector<std::string> lines;
    std::map<std::string, Fnv> cats;
    auto put = [&](const char* cat, const std::string& line) {
        cats[cat].add(line);
        lines.push_back(std::string(cat) + "|" + line);
    };
    // what the real Object and Drawable answer, per scripted object
    for (int k = 0; k < NSPEC; ++k) {
        Object* o = objs[k];
        Drawable* d = o->getDrawable();
        const Relationship rel = local->getRelationship(o->getTeam());
        put("World", I(k) + " " + o->getTemplate()->getName().str() + " d" + I(d->getID()) + " o" + I(o->getID()) + " kinds=" + kindsHex(o->getTemplate()) +
                         " sel=" + I(o->isSelectable()) + " msel=" + I(o->isMassSelectable()) + " loc=" + I(o->isLocallyControlled()) + " rel=" + I((int)rel) +
                         " cont=" + I(o->getContainedBy() != nullptr) + " dead=" + I(o->isEffectivelyDead()) + " hid=" + I(d->isDrawableEffectivelyHidden()) +
                         " dsel=" + I(d->isSelectable()) + " dmsel=" + I(d->isMassSelectable()) + " pos=" + F(d->getPosition()->x) + ":" + F(d->getPosition()->y) + ":" + F(d->getPosition()->z) +
                         " garrison=" + I(TheActionManager->canPlayerGarrison(local, o, CMD_FROM_PLAYER)) +
                         " ctx=" + I((int)TheGameClient->evaluateContextCommand(d, d->getPosition(), CommandTranslator::EVALUATE_ONLY)));
    }
    for (int g = 0; g < 10; ++g) {
        std::string l = I(g);
        for (Object* o : local->getHotkeySquad(g)->getLiveObjects()) l += " o" + I(o->getID());
        put("Squads", l);
    }

    OKeyboard probe;
    probe.init();
    const int pool[] = {KEY_LCTRL, KEY_LSHIFT, KEY_LALT, KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_A, KEY_Q, KEY_TAB, KEY_ESC};
    const int NPOOL = sizeof pool / sizeof pool[0];
    const GameMessage::Type injects[] = {
        GameMessage::MSG_META_CREATE_TEAM1, GameMessage::MSG_META_CREATE_TEAM2, GameMessage::MSG_META_SELECT_TEAM1,
        GameMessage::MSG_META_SELECT_TEAM1, GameMessage::MSG_META_SELECT_TEAM2, GameMessage::MSG_META_SELECT_TEAM4,
        GameMessage::MSG_META_ADD_TEAM1, GameMessage::MSG_META_ADD_TEAM2, GameMessage::MSG_META_VIEW_TEAM1,
        GameMessage::MSG_META_VIEW_TEAM2, GameMessage::MSG_META_VIEW_TEAM9, GameMessage::MSG_META_BEGIN_FORCEATTACK,
        GameMessage::MSG_META_END_FORCEATTACK, GameMessage::MSG_META_OPTIONS, GameMessage::MSG_MOUSEOVER_DRAWABLE_HINT};
    const int NINJ = sizeof injects / sizeof injects[0];
    // GUI commands the UI may wait for: none, attack-move, guard, a special-power-like target with mines and shrubbery
    g_guiButtons[0].m_command = GUI_COMMAND_ATTACK_MOVE;
    g_guiButtons[0].m_options = 0;
    g_guiButtons[1].m_command = GUI_COMMAND_GUARD;
    g_guiButtons[1].m_options = 0;
    g_guiButtons[2].m_command = GUI_COMMAND_FIRE_WEAPON;
    g_guiButtons[2].m_options = (1u << 4) | (1u << 11);

    const int SCENARIOS = 64, FRAMES = 24;
    uint64_t totalMsgs = 0;
    for (int s = 0; s < SCENARIOS; ++s) {
        Gen g((uint32_t)s);
        const bool alt = (s % 4 == 3);
        const int maxSel = (s % 5 == 4) ? 3 : 0;
        // a fresh world state
        while (!ui->m_selectedDrawables.empty()) ui->deselectDrawable(ui->m_selectedDrawables.front());
        ui->gui = nullptr; ui->inputEnabled = TRUE; ui->quit = FALSE; ui->prevent = FALSE; ui->scrolling = FALSE; ui->place = INVALID_ID;
        ui->m_forceAttackMode = FALSE; ui->m_preferSelection = FALSE; ui->m_forceMoveToMode = FALSE; ui->m_maxSelectCount = maxSel;
        ui->m_displayedMaxWarning = FALSE; ui->messages = 0;
        view->m_pos.set(0, 0, 0); view->looks = 0; view->m_mouseLocked = FALSE;
        TheWritableGlobalData->m_useAlternateMouse = alt;
        g_cursor = 0;
        OKeyboard* kb = new OKeyboard;
        OMouse* mouse = new OMouse;
        TheKeyboard = kb;
        TheMouse = mouse;
        kb->init();
        mouse->m_minX = 0; mouse->m_maxX = 799; mouse->m_minY = 0; mouse->m_maxY = 599;
        mouse->m_inputMovesAbsolute = TRUE;
        mouse->m_dragTolerance = 8;
        mouse->m_dragToleranceMS = 100;
        mouse->m_dragTolerance3D = 3;
        TheMessageStream = new MessageStream;
        TheMessageStream->attachTranslator(new MetaEventTranslator, 20);
        TheMessageStream->attachTranslator(new SelectionTranslator, 50);
        TheMessageStream->attachTranslator(new HintSpyTranslator, 100);
        bool held[256] = {false};
        MouseButtonState btn[3] = {MBS_Up, MBS_Up, MBS_Up};
        uint32_t now = 1000;
        Fnv scen;
        for (int f = 0; f < FRAMES; ++f) {
            const uint32_t nk = g.next() % 3;
            for (uint32_t i = 0; i < nk; ++i) {
                const uint32_t r = g.next();
                KeyboardIO io;
                io.status = 0;
                const int key = pool[(r >> 8) % NPOOL];
                io.key = (UnsignedByte)key;
                if (held[key]) { io.state = KEY_STATE_UP; held[key] = false; }
                else { io.state = KEY_STATE_DOWN; held[key] = true; }
                kb->q.push_back(io);
            }
            if (g.next() % 5 == 0) {
                switch (g.next() % 6) {
                    case 0: ui->m_preferSelection = !ui->m_preferSelection; break;
                    case 1: ui->m_forceMoveToMode = !ui->m_forceMoveToMode; break;
                    case 2: { const uint32_t c = g.next() % 4; ui->gui = c == 0 ? nullptr : &g_guiButtons[c - 1]; break; }
                    case 3: if (g.next() % 4 == 0) ui->quit = !ui->quit; break;
                    case 4: ui->place = ui->place == INVALID_ID ? objs[5]->getID() : INVALID_ID; break;
                    default: ui->inputEnabled = !(g.next() % 8 == 0); break;
                }
            }
            const uint32_t nm = g.next() % 4;
            for (uint32_t i = 0; i < nm; ++i) {
                const uint32_t op = g.next() % 10;
                const uint32_t near = g.next() % 10, k = g.next() % NSPEC, jx = g.next() % 13, jy = g.next() % 13;
                const Int rx = (Int)(g.next() % 800), ry = (Int)(g.next() % 600);
                MouseIO io;
                memset(&io, 0, sizeof io);
                io.leftState = io.rightState = io.middleState = MBS_None;
                if (near < 7 || op == 9 || op == 5) { io.pos.x = SPECS[k].x + (Int)jx - 6; io.pos.y = SPECS[k].y + (Int)jy - 6; }
                else { io.pos.x = rx; io.pos.y = ry; }
                now += g.next() % 90 + 1;
                io.time = now;
                auto emit = [&](MouseButtonState l, MouseButtonState r) {
                    MouseIO e = io;
                    e.leftState = l; e.rightState = r;
                    e.time = now;
                    if (l != MBS_None) btn[0] = l;
                    if (r != MBS_None) btn[2] = r;
                    mouse->q.push_back(e);
                    now += 5;
                };
                if (op <= 2 || op == 8) {
                    emit(btn[0] == MBS_Up ? MBS_Down : MBS_Up, MBS_None);
                } else if (op == 3 || op == 4) {
                    emit(MBS_None, btn[2] == MBS_Up ? MBS_Down : MBS_Up);
                } else if (op == 5) {  // a double click: down, up, double click, up
                    emit(MBS_Down, MBS_None); emit(MBS_Up, MBS_None); emit(MBS_DoubleClick, MBS_None); emit(MBS_Up, MBS_None);
                } else if (op == 6) {  // a right click
                    emit(MBS_None, MBS_Down); emit(MBS_None, MBS_Up);
                } else if (op == 7) {
                    emit(MBS_DoubleClick, MBS_None);
                } else if (op == 9) {  // a left click
                    emit(MBS_Down, MBS_None); emit(MBS_Up, MBS_None);
                }
            }
            if (g.next() % 6 == 0) {
                const GameMessage::Type t = injects[g.next() % NINJ];
                GameMessage* hm = TheMessageStream->appendMessage(t);
                if (t == GameMessage::MSG_MOUSEOVER_DRAWABLE_HINT) hm->appendDrawableIDArgument(g_draws[g.next() % NSPEC]->getID());
            }
            g_ui.clear();
            kb->update();
            mouse->update();
            kb->createStreamMessages();
            mouse->createStreamMessages();
            TheMessageStream->propagateMessages();
            std::string fl = "F" + I(f) + " mods=" + I(kb->getModifierFlags()) + " pos=" + I(mouse->m_currMouse.pos.x) + ":" + I(mouse->m_currMouse.pos.y);
            scen.add(fl);
            put("Chain", I(s) + "|" + fl);
            for (GameMessage* m = TheCommandList->getFirstMessage(); m; m = m->next()) {
                const std::string ml = dumpMsg(m);
                scen.add(ml);
                put("Chain", I(s) + "|" + ml);
                ++totalMsgs;
            }
            TheCommandList->reset();
            std::string st = "F" + I(f) + " sel=";
            for (Drawable* d : ui->m_selectedDrawables) st += I(d->getID()) + ",";
            st += " fa=" + I(ui->m_forceAttackMode) + " pref=" + I(ui->m_preferSelection) + " gui=" + I(ui->gui ? (int)ui->gui->getCommandType() : -1) +
                  " cur=" + I(g_cursor) + " msgs=" + I(ui->messages) + " looks=" + I(view->looks) + " pos=" + F(view->m_pos.x) + ":" + F(view->m_pos.y) +
                  " place=" + I(ui->place) + " prevent=" + I(ui->prevent) + " lock=" + I(view->m_mouseLocked) + " ev=" + g_ui;
            scen.add(st);
            put("Ui", I(s) + "|" + st);
        }
        { char nm[24]; snprintf(nm, sizeof nm, "Scenario%02d", s); cats[nm] = scen; }
        delete TheMessageStream;
        TheMessageStream = nullptr;
        TheKeyboard = nullptr;
        TheMouse = nullptr;
    }

    FILE* f = fopen(argv[1], "w");
    if (!f) return 1;
    fprintf(f, "[\n{\"cat\":\"Setup\",\"field\":\"scenarios\",\"count\":%d,\"fnv\":\"0\"}", SCENARIOS);
    fprintf(f, ",\n{\"cat\":\"Setup\",\"field\":\"localPlayerActive\",\"count\":%d,\"fnv\":\"0\"}", local->isPlayerActive() ? 1 : 0);
    fprintf(f, ",\n{\"cat\":\"Setup\",\"field\":\"firstDrawableId\",\"count\":%d,\"fnv\":\"0\"}", (int)g_draws[0]->getID());
    fprintf(f, ",\n{\"cat\":\"Setup\",\"field\":\"firstObjectId\",\"count\":%d,\"fnv\":\"0\"}", (int)objs[0]->getID());
    fprintf(f, ",\n{\"cat\":\"Setup\",\"field\":\"doubleClickMs\",\"count\":%u,\"fnv\":\"0\"}", (unsigned)TheGlobalData->m_doubleClickTimeMS);
    for (auto& kv : cats)
        fprintf(f, ",\n{\"cat\":\"Digest\",\"field\":\"%s\",\"count\":%llu,\"fnv\":\"%016llx\"}", kv.first.c_str(),
                (unsigned long long)kv.second.n, (unsigned long long)kv.second.h);
    fprintf(f, "\n]\n");
    fclose(f);
    if (const char* d = getenv("ORACLE_DUMP")) {
        if (FILE* df = fopen(d, "w")) {
            for (auto& l : lines) fprintf(df, "%s\n", l.c_str());
            fclose(df);
        }
    }
    fprintf(stderr, "scenarios=%d messages=%llu\n", SCENARIOS, (unsigned long long)totalMsgs);
    return 0;
}
