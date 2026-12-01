// Local-only oracle for the window tree built from retail `.wnd` layouts
// (docs/CLIENT_ARCHITECTURE_PLAN.md slice U1): every `Window\*.wnd` file of the installed
// game is loaded with `GameWindowManager::winCreateFromScript` at two display sizes and the
// tree is digested, window by window, in the format of gen_client_ini.cpp: one count and
// FNV-1a 64 per (category, field) over the sorted "category|key|field=value" lines. The
// retail data itself is never written to the output.
//   argv[1]: digest JSON. ZH_DIR: game directory (default $HOME/Games/generalszh).
//   ORACLE_DUMP: optional file for the lines (do not commit).
// Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_window_layout.cpp -o <bin>
// The line format is mirrored by crates/zh_client_core/tests/golden_window_layout.rs.
//
// Only windows the script names (`NAME = ...`) are digested: the sub-windows a gadget makes
// inside itself (scroll bars, slider thumbs, combo box parts) are gadget behaviour, slice U2.
// Draw callbacks are never called; the display is a fixed-size stub.
#include <algorithm>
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
#include "GameClient/GameFont.h"
#include "GameClient/GameWindow.h"
#include "GameClient/GameWindowManager.h"
#include "GameClient/HeaderTemplate.h"
#include "GameClient/Image.h"
#include "GameClient/WindowLayout.h"
#include "../../vendor/GeneralsX/Core/GameEngineDevice/Include/W3DDevice/GameClient/W3DGameWindow.h"

class LabelText : public oracle_wp51::NullGameText {
public:
    UnicodeString fetch(const Char* label, Bool* exists = nullptr) override {
        if (exists) *exists = TRUE;
        // The text itself is not digested (it needs a display string per gadget, which the
        // headless build gives, but a text entry's own string is not set up here); the
        // label is, from the instance data.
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
static std::string H(unsigned v) {
    char b[16];
    snprintf(b, sizeof(b), "%08x", v);
    return b;
}

static std::string imageName(const Image* im) { return im ? std::string(im->getName().str()) : "-"; }

static std::string drawRow(const WinDrawData* d) {
    std::string s;
    for (int i = 0; i < MAX_DRAW_DATA; ++i)
        s += imageName(d[i].image) + "," + H((unsigned)d[i].color) + "," + H((unsigned)d[i].borderColor) + ";";
    return s;
}

static std::map<GameWindow*, std::string> g_paths;
// Combo boxes build windows inside themselves that decide what a click on them finds (slice
// U2): a hit on one, or on nothing inside one, is recorded as "combo".
static std::set<std::string> g_comboPaths;
struct Rect { int x, y, w, h; };
static std::vector<Rect> g_comboRects;

// The script-named windows below `win`, in list order.
static void emit(const std::string& fileKey, GameWindow* win, const std::string& path) {
    WinInstanceData* d = win->winGetInstanceData();
    const std::string key = fileKey + "#" + path;
    g_paths[win] = path;
    int sx, sy, x, y, w, h;
    win->winGetScreenPosition(&sx, &sy);
    win->winGetPosition(&x, &y);
    win->winGetSize(&w, &h);
    if (win->winGetStyle() & GWS_COMBO_BOX) {
        g_comboPaths.insert(fileKey + "#" + path);
        g_comboRects.push_back({sx, sy, w, h});
    }
    int named = 0;
    for (GameWindow* c = win->winGetChild(); c; c = c->winGetNext())
        if (c->winGetInstanceData()->m_decoratedNameString.isNotEmpty()) ++named;
    put("Window", key, "Shape",
        H(win->winGetStatus()) + "," + H(win->winGetStyle()) + "," + I(x) + "," + I(y) + "," + I(w) + "," + I(h) + "," +
            I(sx) + "," + I(sy) + "," + I(named));
    put("Window", key, "Name", d->m_decoratedNameString.str());
    put("Window", key, "Text",
        std::string(d->m_textLabelString.str()) + "|" + d->m_tooltipString.str() + "|" + I(d->m_tooltipDelay) + "|" +
            d->m_headerTemplateName.str() + "|" +
            (d->m_font ? std::string(d->m_font->nameString.str()) + "," + I(d->m_font->pointSize) + "," + I(d->m_font->bold) : "-"));
    put("Window", key, "Draw",
        drawRow(d->m_enabledDrawData) + "|" + drawRow(d->m_disabledDrawData) + "|" + drawRow(d->m_hiliteDrawData) + "|" +
            H((unsigned)d->m_enabledText.color) + "," + H((unsigned)d->m_enabledText.borderColor) + "," +
            H((unsigned)d->m_disabledText.color) + "," + H((unsigned)d->m_disabledText.borderColor) + "," +
            H((unsigned)d->m_hiliteText.color) + "," + H((unsigned)d->m_hiliteText.borderColor) + "|" +
            I(d->m_imageOffset.x) + "," + I(d->m_imageOffset.y));
    int idx = 0;
    for (GameWindow* c = win->winGetChild(); c; c = c->winGetNext()) {
        if (c->winGetInstanceData()->m_decoratedNameString.isEmpty()) continue;
        emit(fileKey, c, path + "/" + I(idx++));
    }
}

// The nearest script-named window at or above `w`.
static std::string pathOf(const std::string& fileKey, GameWindow* w, int px, int py) {
    std::string found = "-";
    for (GameWindow* c = w; c; c = c->winGetParent()) {
        auto it = g_paths.find(c);
        if (it != g_paths.end()) {
            found = it->second;
            break;
        }
    }
    if (g_comboPaths.count(fileKey + "#" + found)) return "combo";
    if (!w)
        for (const Rect& r : g_comboRects)
            if (px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h) return "combo";
    return found;
}

static void scanCallbacks(const std::string& text, std::set<std::string>& out) {
    static const char* KINDS[] = {"SYSTEMCALLBACK", "INPUTCALLBACK", "TOOLTIPCALLBACK", "DRAWCALLBACK"};
    for (const char* k : KINDS) {
        size_t p = 0;
        const size_t kl = strlen(k);
        while ((p = text.find(k, p)) != std::string::npos) {
            size_t q = text.find('"', p);
            size_t r = q == std::string::npos ? q : text.find('"', q + 1);
            if (r != std::string::npos) out.insert(std::string(k) + ":" + text.substr(q + 1, r - q - 1));
            p += kl;
        }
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

    FilenameList files;
    TheFileSystem->getFileListInDirectory("Window\\", "*.wnd", files, TRUE);
    fprintf(stdout, "%zu .wnd files\n", files.size());
    std::set<std::string> callbacks;
    static const int SIZES[2][2] = {{800, 600}, {1024, 768}};
    for (const AsciiString& f : files) {
        std::string lower = f.str();
        std::transform(lower.begin(), lower.end(), lower.begin(), [](unsigned char c) { return (char)tolower(c); });
        if (File* raw = TheFileSystem->openFile(f.str(), File::READ)) {
            const Int n = raw->seek(0, File::END);
            raw->seek(0, File::START);
            std::string text((size_t)n, '\0');
            raw->read(&text[0], n);
            raw->close();
            scanCallbacks(text, callbacks);
        }
        for (const auto& sz : SIZES) {
            const int W = sz[0], H_ = sz[1];
            display->setSize(W, H_);
            const std::string fileKey = lower + "@" + I(W) + "x" + I(H_);
            WindowLayoutInfo info;
            GameWindow* first = TheWindowManager->winCreateFromScript(f, &info);
            if (!first) {
                put("Layout", fileKey, "Load", "FAILED");
                continue;
            }
            put("Layout", fileKey, "Callbacks",
                std::string(info.initNameString.str()) + "," + (info.init ? "1" : "0") + "|" +
                    info.updateNameString.str() + "," + (info.update ? "1" : "0") + "|" +
                    info.shutdownNameString.str() + "," + (info.shutdown ? "1" : "0"));
            g_paths.clear();
            g_comboPaths.clear();
            g_comboRects.clear();
            // The file-level windows in list order (each was linked in front of the last).
            int idx = 0;
            for (GameWindow* w = TheWindowManager->winGetWindowList(); w; w = w->winGetNext())
                if (w->winGetInstanceData()->m_decoratedNameString.isNotEmpty()) emit(fileKey, w, I(idx++));
            // A grid of hit tests.
            for (int j = 0; j < 12; ++j)
                for (int i = 0; i < 16; ++i) {
                    const int px = i * W / 16 + 3, py = j * H_ / 12 + 5;
                    GameWindow* hit = TheWindowManager->getWindowUnderCursor(px, py, FALSE);
                    put("Hit", fileKey, "Grid", I(px) + "," + I(py) + "=" + pathOf(fileKey, hit, px, py));
                }
            TheWindowManager->winDestroyAll();
            TheWindowManager->processDestroyList();
        }
    }
    for (const std::string& c : callbacks) {
        const size_t colon = c.find(':');
        const std::string kind = c.substr(0, colon), name = c.substr(colon + 1);
        const NameKeyType key = TheNameKeyGenerator->nameToKey(name.c_str());
        bool resolved = false;
        if (kind == "SYSTEMCALLBACK") resolved = TheFunctionLexicon->gameWinSystemFunc(key) != nullptr;
        else if (kind == "INPUTCALLBACK") resolved = TheFunctionLexicon->gameWinInputFunc(key) != nullptr;
        else if (kind == "TOOLTIPCALLBACK") resolved = TheFunctionLexicon->gameWinTooltipFunc(key) != nullptr;
        else resolved = TheFunctionLexicon->gameWinDrawFunc(key) != nullptr;
        put("Callback", c, "Resolved", resolved ? "1" : "0");
    }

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
