// Local-only oracle for the gadget behaviour of slice U2 (docs/CLIENT_ARCHITECTURE_PLAN.md):
// every retail `Window\*.wnd` layout is loaded at 800x600 with winCreateFromScript, the
// screens' own callbacks are replaced by recorders, and each gadget (push button, check box,
// radio button, sliders, progress bar, static text, text entry, tab control) is fed a seeded
// script of events through the real winProcessMouseEvent / winProcessKey / winSendSystemMsg /
// winSendInputMsg. After each event one line holds the state of every window of the file and one
// line the messages the recorders saw; the digest is a count and FNV-1a 64 per (category, field)
// as in gen_window_layout.cpp. Files that hold a list box or a combo box are skipped until those
// gadgets are ported. The retail data itself is never written to the output.
//   argv[1]: digest JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
//   ORACLE_DUMP: optional file for the lines (do not commit).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_gadgets.cpp -o <bin>
// The script and line format are mirrored by crates/zh_client_core/tests/golden_gadgets.rs.
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <set>
#include <string>
#include <vector>

#define private public
#define protected public
#include "oracle_wp51_world.h"
#include "Common/BIGFileSystem.h"
#include "Common/FileSystem.h"
#include "Common/FunctionLexicon.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/StdDevice/Common/StdLocalFileSystem.h"
#include "GameClient/Display.h"
#include "GameClient/DisplayString.h"
#include "GameClient/DisplayStringManager.h"
#include "GameClient/Gadget.h"
#include "GameClient/GadgetSlider.h"
#include "GameClient/GadgetTabControl.h"
#include "GameClient/GameFont.h"
#include "GameClient/GameWindow.h"
#include "GameClient/GameWindowManager.h"
#include "GameClient/HeaderTemplate.h"
#include "GameClient/Image.h"
#include "GameClient/Mouse.h"
#include "GameClient/WindowLayout.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/W3DDevice/GameClient/W3DGameWindow.h"

class LabelText : public oracle_wp51::NullGameText {
public:
    UnicodeString fetch(const Char* label, Bool* exists = nullptr) override {
        if (exists) *exists = TRUE;
        return UnicodeString::TheEmptyString;
    }
    UnicodeString fetch(AsciiString label, Bool* exists = nullptr) override { return fetch(label.str(), exists); }
};

class OracleDisplay : public Display {
public:
    void setSize(int w, int h) { m_width = w; m_height = h; }
#include "oracle_display_stubs.inc"
};

class OracleWindowManager : public GameWindowManager {
public:
    GameWindow* allocateNewWindow() override { return newInstance(W3DGameWindow); }
    GameWinDrawFunc getPushButtonImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getPushButtonDrawFunc() override { return nullptr; }
    GameWinDrawFunc getCheckBoxImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getCheckBoxDrawFunc() override { return nullptr; }
    GameWinDrawFunc getRadioButtonImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getRadioButtonDrawFunc() override { return nullptr; }
    GameWinDrawFunc getTabControlImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getTabControlDrawFunc() override { return nullptr; }
    GameWinDrawFunc getListBoxImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getListBoxDrawFunc() override { return nullptr; }
    GameWinDrawFunc getComboBoxImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getComboBoxDrawFunc() override { return nullptr; }
    GameWinDrawFunc getHorizontalSliderImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getHorizontalSliderDrawFunc() override { return nullptr; }
    GameWinDrawFunc getVerticalSliderImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getVerticalSliderDrawFunc() override { return nullptr; }
    GameWinDrawFunc getProgressBarImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getProgressBarDrawFunc() override { return nullptr; }
    GameWinDrawFunc getStaticTextImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getStaticTextDrawFunc() override { return nullptr; }
    GameWinDrawFunc getTextEntryImageDrawFunc() override { return nullptr; }
    GameWinDrawFunc getTextEntryDrawFunc() override { return nullptr; }
};

static std::vector<std::string> g_lines;
static void put(const char* cat, const std::string& key, const char* field, const std::string& value) {
    g_lines.push_back(std::string(cat) + "|" + key + "|" + field + "=" + value);
}
static std::string I(long long v) { return std::to_string(v); }
static std::string X(unsigned long long v) {
    char b[24];
    snprintf(b, sizeof(b), "%llx", v);
    return b;
}

// ---- the recorders -------------------------------------------------------------------------
static std::map<GameWindow*, std::string> g_paths;
static std::vector<std::string> g_msgs;

static std::string ptrOrInt(WindowMsgData d) {
    for (auto& kv : g_paths)
        if ((WindowMsgData)kv.first == d) return "w:" + kv.second;
    return I((long long)(int)d);
}

static WindowMsgHandledType recSystem(GameWindow* w, UnsignedInt msg, WindowMsgData d1, WindowMsgData d2) {
    // `GWM_INPUT_FOCUS` carries a pointer in d2 and `GGM_FOCUS_CHANGE` a name key, which depends
    // on the order the keys were made in: both are written as a placeholder.
    // `GBM_SELECTED` echoes the key of a key press, in the numbering of the macOS build; it is
    // written as the DirectInput code the retail game (and zh_client_core) uses.
    static const int DI[][2] = {{KEY_ENTER, 0x1C}, {KEY_SPACE, 0x39}, {KEY_TAB, 0x0F}, {KEY_UP, 0xC8},
                                {KEY_DOWN, 0xD0}, {KEY_LEFT, 0xCB}, {KEY_RIGHT, 0xCD}, {KEY_BACKSPACE, 0x0E},
                                {KEY_ESC, 0x01}, {KEY_KPENTER, 0x9C}, {KEY_A, 0x1E}};
    long long shown = (long long)(int)d2;
    if (msg == GBM_SELECTED && d2 < 256)
        for (auto& k : DI)
            if ((int)d2 == k[0]) shown = k[1];
    const std::string second = (msg == GWM_INPUT_FOCUS || msg == GGM_FOCUS_CHANGE) ? "_" : I(shown);
    g_msgs.push_back(g_paths[w] + ":" + I(msg) + ":" + ptrOrInt(d1) + ":" + second);
    return MSG_HANDLED;
}
static WindowMsgHandledType recInput(GameWindow*, UnsignedInt, WindowMsgData, WindowMsgData) { return MSG_IGNORED; }

static bool builtinSystem(GameWinSystemFunc f) {
    return f == GameWinDefaultSystem || f == GadgetPushButtonSystem || f == GadgetCheckBoxSystem ||
           f == GadgetRadioButtonSystem || f == GadgetHorizontalSliderSystem || f == GadgetVerticalSliderSystem ||
           f == GadgetListBoxSystem || f == GadgetComboBoxSystem || f == GadgetProgressBarSystem ||
           f == GadgetStaticTextSystem || f == GadgetTextEntrySystem || f == GadgetTabControlSystem ||
           f == PassSelectedButtonsToParentSystem || f == PassMessagesToParentSystem;
}
static bool builtinInput(GameWinInputFunc f) {
    return f == GameWinDefaultInput || f == GadgetPushButtonInput || f == GadgetCheckBoxInput ||
           f == GadgetRadioButtonInput || f == GadgetHorizontalSliderInput || f == GadgetVerticalSliderInput ||
           f == GadgetListBoxInput || f == GadgetComboBoxInput || f == GadgetStaticTextInput ||
           f == GadgetTextEntryInput || f == GadgetTabControlInput;
}

static std::vector<GameWindow*> g_all;
static bool g_hasList = false;

static void walk(GameWindow* w, const std::string& path) {
    g_paths[w] = path;
    g_all.push_back(w);
    if (w->winGetStyle() & (GWS_SCROLL_LISTBOX | GWS_COMBO_BOX)) g_hasList = true;
    if (!builtinSystem(w->winGetSystemFunc())) w->winSetSystemFunc(recSystem);
    if (!builtinInput(w->winGetInputFunc())) w->winSetInputFunc(recInput);
    w->winSetTooltipFunc(nullptr);
    int i = 0;
    for (GameWindow* c = w->winGetChild(); c; c = c->winGetNext()) walk(c, path + "/" + I(i++));
}

static std::string textHex(const UnicodeString& s) {
    std::string r;
    for (int i = 0; i < s.getLength(); ++i) r += X((unsigned)s.str()[i]) + ".";
    return r;
}

static std::string stateLine() {
    std::string s;
    std::map<int, int> screens;  // name keys depend on the order they were made in: by first use
    for (GameWindow* w : g_all) {
        WinInstanceData* d = w->winGetInstanceData();
        const UnsignedInt style = w->winGetStyle();
        s += X(w->winGetStatus()) + "," + X(d->m_state) + "," + I(w->m_region.lo.x) + "," + I(w->m_region.lo.y) + "," +
             I(w->m_region.hi.x) + "," + I(w->m_region.hi.y) + "," + textHex(d->getText());
        if (style & GWS_ALL_SLIDER) {
            SliderData* sd = (SliderData*)w->winGetUserData();
            uint32_t bits;
            memcpy(&bits, &sd->numTicks, 4);
            s += ",S" + I(sd->position) + "," + I(sd->minVal) + "," + I(sd->maxVal) + "," + X(bits);
        } else if (style & GWS_RADIO_BUTTON) {
            RadioButtonData* rd = (RadioButtonData*)w->winGetUserData();
            s += ",R" + I(rd->group) + "," + I(screens.emplace(rd->screen, (int)screens.size()).first->second);
        } else if (style & GWS_PROGRESS_BAR) {
            s += ",P" + I((long long)(intptr_t)w->winGetUserData());
        } else if (style & GWS_STATIC_TEXT) {
            TextData* td = (TextData*)w->winGetUserData();
            s += ",T" + textHex(td->text->getText());
        } else if (style & GWS_ENTRY_FIELD) {
            EntryData* ed = (EntryData*)w->winGetUserData();
            s += ",E" + textHex(ed->text->getText()) + "," + I(ed->charPos) + "," + I(ed->conCharPos) + "," +
                 I(ed->maxTextLen) + "," + I(ed->sText->getTextLength());
        } else if (style & GWS_TAB_CONTROL) {
            TabControlData* td = (TabControlData*)w->winGetUserData();
            s += ",B" + I(td->activeTab) + "," + I(td->tabsLeftLimit) + "," + I(td->tabsRightLimit) + "," +
                 I(td->tabsTopLimit) + "," + I(td->tabsBottomLimit);
            for (int i = 0; i < NUM_TAB_PANES; ++i) s += td->subPanes[i] ? ";" + g_paths[td->subPanes[i]] : ";-";
        }
        s += "|";
    }
    return s;
}

// ---- the script ----------------------------------------------------------------------------
static uint32_t g_rng;
static uint32_t nextRng() {
    g_rng = g_rng * 1664525u + 1013904223u;
    return g_rng >> 8;
}
// The macOS build numbers the keys by its own enum (CompatLib dinput.h), not by the DirectInput
// scan codes of the retail game that zh_client_core uses; the script names the keys.
static const int KEYS[] = {KEY_ENTER, KEY_SPACE, KEY_TAB, KEY_UP, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_BACKSPACE, KEY_ESC, KEY_KPENTER, KEY_A};
static const wchar_t* const TEXTS[] = {L"", L"abc", L"42", L"Hello World"};
static const wchar_t IME[] = {L'a', L'1', L'Z', L' ', L'9'};

static void mouse(GameWindowMessage msg, int x, int y, int dx = 0, int dy = 0) {
    ICoord2D pos = {x, y}, delta = {dx, dy};
    TheWindowManager->winProcessMouseEvent(msg, &pos, &delta);
}

static void runEvent(GameWindow* t, int e, int W, int H_) {
    (void)e;
    const UnsignedInt style = t->winGetStyle();
    int sx, sy, w, h;
    t->winGetScreenPosition(&sx, &sy);
    t->winGetSize(&w, &h);
    const int px = sx + (int)(nextRng() % (w + 1)), py = sy + (int)(nextRng() % (h + 1));
    switch (nextRng() % 10) {
        case 0:
        case 1: mouse(GWM_MOUSE_POS, px, py); break;
        case 2:
        case 3:
            mouse(GWM_MOUSE_POS, px, py);
            mouse(GWM_LEFT_DOWN, px, py);
            mouse(GWM_LEFT_UP, px, py);
            break;
        case 4: {
            const int qx = sx + (int)(nextRng() % (w + 1)), qy = sy + (int)(nextRng() % (h + 1));
            mouse(GWM_MOUSE_POS, px, py);
            mouse(GWM_LEFT_DOWN, px, py);
            mouse(GWM_LEFT_DRAG, qx, qy, qx - px, qy - py);
            mouse(GWM_LEFT_UP, qx, qy);
            break;
        }
        case 5:
            mouse(GWM_MOUSE_POS, px, py);
            mouse(GWM_RIGHT_DOWN, px, py);
            mouse(GWM_RIGHT_UP, px, py);
            break;
        case 6: {
            const int key = KEYS[nextRng() % 11];
            const int state = (nextRng() & 1) ? KEY_STATE_DOWN : KEY_STATE_UP;
            TheWindowManager->winSetFocus(t);
            TheWindowManager->winProcessKey((UnsignedByte)key, (UnsignedByte)state);
            break;
        }
        case 7:
            if (style & GWS_ENTRY_FIELD)
                TheWindowManager->winSendInputMsg(t, GWM_IME_CHAR, (WindowMsgData)IME[nextRng() % 5], 0);
            else
                mouse(GWM_MOUSE_POS, px, py);
            break;
        case 8: {
            if (style & GWS_ALL_SLIDER) {
                SliderData* sd = (SliderData*)t->winGetUserData();
                const int span = sd->maxVal - sd->minVal + 5;
                TheWindowManager->winSendSystemMsg(t, GSM_SET_SLIDER, (WindowMsgData)(sd->minVal - 2 + (int)(nextRng() % span)), 0);
            } else if (style & GWS_RADIO_BUTTON) {
                Bool b = TRUE;
                TheWindowManager->winSendSystemMsg(t, GBM_SET_SELECTION, (WindowMsgData)&b, 0);
            } else if (style & GWS_PROGRESS_BAR) {
                TheWindowManager->winSendSystemMsg(t, GPM_SET_PROGRESS, (WindowMsgData)(-10 + (int)(nextRng() % 120)), 0);
            } else if (style & GWS_ENTRY_FIELD) {
                UnicodeString u(TEXTS[nextRng() % 4]);
                TheWindowManager->winSendSystemMsg(t, GEM_SET_TEXT, (WindowMsgData)&u, 0);
            } else if (style & (GWS_PUSH_BUTTON | GWS_CHECK_BOX | GWS_STATIC_TEXT)) {
                UnicodeString u(TEXTS[nextRng() % 4]);
                TheWindowManager->winSendSystemMsg(t, GGM_SET_LABEL, (WindowMsgData)&u, 0);
            } else
                mouse(GWM_MOUSE_POS, px, py);
            break;
        }
        default: mouse(GWM_MOUSE_POS, (int)(nextRng() % W), (int)(nextRng() % H_)); break;
    }
}

static uint32_t fnv32(const std::string& s) {
    uint32_t h = 2166136261u;
    for (unsigned char c : s) h = (h ^ c) * 16777619u;
    return h;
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
    static const char* PATHS[] = {"Data\\INI\\MappedImages\\TextureSize_512", "Data\\INI\\MappedImages\\HandCreated"};
    for (const char* p : PATHS) {
        INI ini;
        ini.loadFileDirectory(p, INI_LOAD_OVERWRITE, nullptr, INI::LoadFlags_SearchSubDirs);
    }
    TheFunctionLexicon = new FunctionLexicon;
    TheFunctionLexicon->init();
    TheFontLibrary = new FontLibraryDummy;
    TheFontLibrary->init();
    TheDisplayStringManager = new DisplayStringManagerDummy;
    TheHeaderTemplateManager = new HeaderTemplateManager;
    OracleDisplay* display = new OracleDisplay;
    TheDisplay = display;
    TheWindowManager = new OracleWindowManager;
    // winProcessMouseEvent clears the cursor tooltip with an empty string, which touches only
    // plain members of the mouse; tooltip callbacks are removed so nothing sets a real one.
    TheMouse = (Mouse*)calloc(1, sizeof(Mouse));

    FilenameList files;
    TheFileSystem->getFileListInDirectory("Window\\", "*.wnd", files, TRUE);
    const int W = 800, H_ = 600;
    display->setSize(W, H_);
    int used = 0, skipped = 0, targetsTotal = 0;
    for (const AsciiString& f : files) {
        std::string lower = f.str();
        std::transform(lower.begin(), lower.end(), lower.begin(), [](unsigned char c) { return (char)tolower(c); });
        const std::string fileKey = lower + "@800x600";
        WindowLayoutInfo info;
        GameWindow* first = TheWindowManager->winCreateFromScript(f, &info);
        if (!first) continue;
        g_paths.clear();
        g_all.clear();
        g_msgs.clear();
        g_hasList = false;
        int idx = 0;
        for (GameWindow* w = TheWindowManager->winGetWindowList(); w; w = w->winGetNext()) walk(w, I(idx++));
        if (g_hasList) {
            put("Stat", fileKey, "Skipped", "list");
            ++skipped;
        } else {
            ++used;
            std::vector<GameWindow*> targets;
            for (GameWindow* w : g_all)
                if (w->winGetStyle() & (GWS_PUSH_BUTTON | GWS_CHECK_BOX | GWS_RADIO_BUTTON | GWS_ALL_SLIDER |
                                        GWS_PROGRESS_BAR | GWS_STATIC_TEXT | GWS_ENTRY_FIELD | GWS_TAB_CONTROL))
                    targets.push_back(w);
            if (targets.size() > 10) targets.resize(10);
            targetsTotal += (int)targets.size();
            TheWindowManager->winSetFocus(nullptr);
            for (size_t ti = 0; ti < targets.size(); ++ti) {
                g_rng = fnv32(lower) ^ (uint32_t)(ti * 7919u);
                for (int e = 0; e < 20; ++e) {
                    g_msgs.clear();
                    runEvent(targets[ti], e, W, H_);
                    const std::string key = fileKey + "#" + g_paths[targets[ti]] + "#e" + I(e);
                    put("State", key, "All", stateLine());
                    std::string m;
                    for (auto& s : g_msgs) m += s + ";";
                    put("Msgs", key, "All", m);
                }
            }
        }
        TheWindowManager->winSetFocus(nullptr);
        TheWindowManager->winDestroyAll();
        TheWindowManager->processDestroyList();
        TheWindowManager->m_currMouseRgn = nullptr;
        TheWindowManager->m_grabWindow = nullptr;
    }
    fprintf(stdout, "%d files used, %d skipped, %d targets\n", used, skipped, targetsTotal);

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
        fprintf(out, "{\"cat\":\"%s\",\"field\":\"%s\",\"count\":%u,\"fnv\":\"%016llx\"}%s\n", kv.first.first.c_str(),
                kv.first.second.c_str(), kv.second.first, kv.second.second, ++i == sums.size() ? "" : ",");
    }
    fprintf(out, "]\n");
    fclose(out);
    _Exit(0);
}
