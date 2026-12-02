// Local-only oracle for slice U3 of docs/CLIENT_ARCHITECTURE_PLAN.md (input and the client's
// message translators). The real Keyboard and Mouse (subclassed only for their device layer),
// the real MessageStream with the real MetaEventTranslator and HintSpyTranslator, and the retail
// Data\INI\CommandMap (through the real INI parser and MetaMap::generateMetaMap) run seeded
// scenarios of raw key and mouse input; the digest holds, per scenario, a count and FNV-1a 64
// over the messages that come out of the chain (type and typed arguments), the keyboard
// modifiers and mouse position after each frame, and the hint calls TheInGameUI received.
// Also digested: the meta map itself (message, key, transition, modifiers, usable-in per record),
// the scan codes of KeyNames, and getPrintableKey for all keys. Retail data is only read, never
// written out.
//   argv[1]: digest JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
//   ORACLE_DUMP: optional file for the lines (do not commit). ORACLE_KEYS: optional file for the
//   KeyNames table (name and scan code, no retail data).
// Time: Keyboard::updateKeys reads timeGetTime(); a scenario frame is much shorter than the 333 ms
// repeat delay, so repeats are forced by zeroing the repeat timers (`expire` in the script).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_input_xlat.cpp -o <bin>
// The scenario script is mirrored by crates/zh_client_core/tests/golden_input_xlat.rs.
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
#include "Common/BIGFileSystem.h"
#include "Common/FileSystem.h"
#include "Common/INI.h"
#include "Common/INIException.h"
#include "Common/MessageStream.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "GameClient/GameClient.h"
#include "GameClient/InGameUI.h"
#include "GameClient/KeyDefs.h"
#include "GameClient/Keyboard.h"
#include "GameClient/MetaEvent.h"
#include "GameClient/HintSpy.h"
#include "GameClient/Mouse.h"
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

class OMouse : public Mouse {
public:
    std::deque<MouseIO> q;
    void setCursor(MouseCursor) override {}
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

static std::vector<std::string> g_hints;
class OUI : public oracle_wp51::NullInGameUI {
public:
    static void rec(const char* k, const GameMessage* m) { g_hints.push_back(std::string(k) + ":" + std::to_string((int)m->getType())); }
    void beginAreaSelectHint(const GameMessage* m) override { rec("begin", m); }
    void endAreaSelectHint(const GameMessage* m) override { rec("end", m); }
    void createMoveHint(const GameMessage* m) override { rec("move", m); }
    void createAttackHint(const GameMessage* m) override { rec("attack", m); }
    void createForceAttackHint(const GameMessage* m) override { rec("force", m); }
    void createMouseoverHint(const GameMessage* m) override { rec("over", m); }
    void createCommandHint(const GameMessage* m) override { rec("command", m); }
    void createGarrisonHint(const GameMessage* m) override { rec("garrison", m); }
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

static std::string dumpMsg(const GameMessage* m) {
    std::string s = "T" + I((int)m->getType()) + "(";
    for (int i = 0; i < m->getArgumentCount(); ++i) {
        if (i) s += ",";
        const GameMessageArgumentType* a = m->getArgument(i);
        switch (m->getArgumentDataType(i)) {
            case ARGUMENTDATATYPE_INTEGER: s += "i" + I(a->integer); break;
            case ARGUMENTDATATYPE_REAL: { uint32_t b; memcpy(&b, &a->real, 4); s += "r" + X(b); break; }
            case ARGUMENTDATATYPE_BOOLEAN: s += "b" + I(a->boolean); break;
            case ARGUMENTDATATYPE_PIXEL: s += "p" + I(a->pixel.x) + ":" + I(a->pixel.y); break;
            case ARGUMENTDATATYPE_PIXELREGION:
                s += "g" + I(a->pixelRegion.lo.x) + ":" + I(a->pixelRegion.lo.y) + ":" + I(a->pixelRegion.hi.x) + ":" + I(a->pixelRegion.hi.y);
                break;
            default: s += "?" + I((int)m->getArgumentDataType(i)); break;
        }
    }
    return s + ")";
}

int main(int argc, char** argv) {
    if (argc < 2) return 2;
    oracle_wp51::World world;
    std::string dir = getenv("ZH_DIR") ? getenv("ZH_DIR") : std::string(getenv("HOME")) + "/Games/generalszh";
    TheLocalFileSystem = new StdLocalFileSystem;
    BIGFileSystem* big = new BIGFileSystem;
    TheArchiveFileSystem = big;
    TheFileSystem = new FileSystem;
    big->loadArchiveFilesFromDirectory(dir.c_str(), "*.big", FALSE, TRUE);
    big->loadArchiveFilesFromDirectory((dir + "/ZH_Generals").c_str(), "*.big", FALSE, FALSE);

    TheGameText = new LabelText;
    TheInGameUI = new OUI;
    TheMetaMap = new MetaMap;
    {
        INI ini;
        // GameEngine::init: Data\<language>\CommandMap, then Data\INI\CommandMap (initSubsystem).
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
    TheGameClient->setFrame(5);
    ThePlayerList->setLocalPlayer(ThePlayerList->getNthPlayer(0));
    const int localActive = ThePlayerList->getLocalPlayer()->isPlayerActive() ? 1 : 0;

    std::vector<std::string> lines;
    std::map<std::string, Fnv> cats;
    auto put = [&](const char* cat, const std::string& line) {
        cats[cat].add(line);
        lines.push_back(std::string(cat) + "|" + line);
    };

    // the scan codes of KeyNames
    {
        FILE* kf = getenv("ORACLE_KEYS") ? fopen(getenv("ORACLE_KEYS"), "w") : nullptr;
        for (const LookupListRec* k = KeyNames; k->name; ++k) {
            put("KeyCodes", std::string(k->name) + "=" + I(k->value));
            if (kf) fprintf(kf, "%s %d\n", k->name, (int)k->value);
        }
        if (kf) fclose(kf);
    }
    // the meta map, by message type
    std::set<int> mapKeys;
    {
        std::map<int, const MetaMapRec*> recs;
        for (const MetaMapRec* r = TheMetaMap->getFirstMetaMapRec(); r; r = r->m_next) recs[(int)r->m_meta] = r;
        for (auto& kv : recs) {
            const MetaMapRec* r = kv.second;
            put("MetaMap", I(kv.first) + " key=" + I(r->m_key) + " tr=" + I(r->m_transition) + " mod=" + I(r->m_modState) +
                               " use=" + X((unsigned)r->m_usableIn));
            if (r->m_key != KEY_NONE) mapKeys.insert((int)r->m_key);
        }
    }

    OKeyboard probe;
    probe.init();
    for (int k = 0; k < 256; ++k)
        put("Printable", I(k) + "=" + I(probe.getPrintableKey((KeyDefType)k, 0)) + "," + I(probe.getPrintableKey((KeyDefType)k, 1)) + "," +
                             I(probe.getPrintableKey((KeyDefType)k, 2)));

    std::set<int> poolSet = {KEY_LCTRL, KEY_RCTRL, KEY_LSHIFT, KEY_RSHIFT, KEY_LALT, KEY_RALT, KEY_CAPS, KEY_TAB, KEY_UP, KEY_DOWN,
                             KEY_LEFT, KEY_RIGHT, KEY_A, KEY_Q, KEY_ENTER, KEY_SPACE, KEY_ESC, KEY_F1};
    poolSet.insert(mapKeys.begin(), mapKeys.end());
    const std::vector<int> pool(poolSet.begin(), poolSet.end());
    const GameMessage::Type hintTypes[] = {
        GameMessage::MSG_MOUSEOVER_DRAWABLE_HINT, GameMessage::MSG_DO_MOVETO_HINT, GameMessage::MSG_DO_MOVETO,
        GameMessage::MSG_ENTER, GameMessage::MSG_DO_ATTACK_OBJECT, GameMessage::MSG_BEGIN_AREA_SELECTION_HINT,
        GameMessage::MSG_DO_FORCE_ATTACK_GROUND, GameMessage::MSG_SABOTAGE_HINT, GameMessage::MSG_END_AREA_SELECTION_HINT,
        GameMessage::MSG_CREATE_SELECTED_GROUP};

    const int SCENARIOS = 96, FRAMES = 30;
    uint64_t totalMsgs = 0;
    for (int s = 0; s < SCENARIOS; ++s) {
        Gen g((uint32_t)s);
        const bool relative = (s % 3 == 2);
        OKeyboard* kb = new OKeyboard;
        OMouse* mouse = new OMouse;
        TheKeyboard = kb;
        TheMouse = mouse;
        kb->init();
        mouse->m_minX = 0; mouse->m_maxX = 799; mouse->m_minY = 0; mouse->m_maxY = 599;
        mouse->m_inputMovesAbsolute = relative ? FALSE : TRUE;
        mouse->m_dragTolerance = 8;
        TheMessageStream = new MessageStream;
        TheMessageStream->attachTranslator(new MetaEventTranslator, 20);
        TheMessageStream->attachTranslator(new HintSpyTranslator, 100);
        bool held[256] = {false};
        MouseButtonState btn[3] = {MBS_Up, MBS_Up, MBS_Up};
        uint32_t now = 1000;
        Fnv scen;
        g_hints.clear();
        for (int f = 0; f < FRAMES; ++f) {
            const uint32_t nk = g.next() % 4;
            for (uint32_t i = 0; i < nk; ++i) {
                const uint32_t r = g.next();
                KeyboardIO io;
                io.status = 0;
                if (r % 41 == 0) {
                    io.key = KEY_LOST; io.state = 0;
                } else {
                    const int key = pool[(r >> 8) % pool.size()];
                    io.key = (UnsignedByte)key;
                    if (held[key]) { io.state = KEY_STATE_UP; held[key] = false; }
                    else { io.state = KEY_STATE_DOWN; held[key] = true; }
                }
                kb->q.push_back(io);
            }
            if (g.next() % 6 == 0) memset(kb->m_keyRepeatTimeMsec, 0, sizeof kb->m_keyRepeatTimeMsec);
            const uint32_t nm = g.next() % 4;
            for (uint32_t i = 0; i < nm; ++i) {
                const uint32_t op = g.next() % 12;
                MouseIO io;
                memset(&io, 0, sizeof io);
                io.leftState = io.rightState = io.middleState = MBS_None;
                if (relative) {
                    io.pos.x = (Int)(g.next() % 61) - 30;
                    io.pos.y = (Int)(g.next() % 61) - 30;
                } else {
                    io.pos.x = (Int)(g.next() % 841) - 20;
                    io.pos.y = (Int)(g.next() % 641) - 20;
                }
                now += g.next() % 90 + 1;
                io.time = now;
                if (op < 3) {
                    MouseButtonState* st = op == 0 ? &io.leftState : op == 1 ? &io.middleState : &io.rightState;
                    const int b = op == 0 ? 0 : op == 1 ? 1 : 2;
                    *st = btn[b] == MBS_Up ? MBS_Down : MBS_Up;
                    btn[b] = *st;
                } else if (op == 3) {
                    io.leftState = MBS_DoubleClick; btn[0] = MBS_DoubleClick;
                } else if (op == 4) {
                    io.rightState = MBS_DoubleClick; btn[2] = MBS_DoubleClick;
                } else if (op == 5) {
                    io.wheelPos = ((Int)(g.next() % 5) - 2) * 120;
                }
                mouse->q.push_back(io);
            }
            if (g.next() % 5 == 0) {
                const GameMessage::Type t = hintTypes[g.next() % (sizeof hintTypes / sizeof hintTypes[0])];
                GameMessage* hm = TheMessageStream->appendMessage(t);
                ICoord2D p = {(Int)(g.next() % 800), (Int)(g.next() % 600)};
                hm->appendPixelArgument(p);
            }
            kb->update();
            mouse->update();
            kb->createStreamMessages();
            mouse->createStreamMessages();
            // the raw messages the devices made, before the chain runs
            for (GameMessage* m = TheMessageStream->getFirstMessage(); m; m = m->next()) put("Raw", I(s) + "|F" + I(f) + " " + dumpMsg(m));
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
        }
        for (const std::string& h : g_hints) { scen.add(h); put("Hints", I(s) + "|" + h); }
        { char nm[24]; snprintf(nm, sizeof nm, "Scenario%02d", s); cats[nm] = scen; }
        delete TheMessageStream;
        TheMessageStream = nullptr;
        TheKeyboard = nullptr;
        TheMouse = nullptr;
    }

    FILE* f = fopen(argv[1], "w");
    if (!f) return 1;
    fprintf(f, "[\n{\"cat\":\"Setup\",\"field\":\"localPlayerActive\",\"count\":%d,\"fnv\":\"0\"}", localActive);
    fprintf(f, ",\n{\"cat\":\"Setup\",\"field\":\"scenarios\",\"count\":%d,\"fnv\":\"0\"}", SCENARIOS);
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
    fprintf(stderr, "scenarios=%d messages=%llu localActive=%d\n", SCENARIOS, (unsigned long long)totalMsgs, localActive);
    return 0;
}
