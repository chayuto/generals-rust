// Local oracle for the lockstep frame layer (docs/CLIENT_ARCHITECTURE_PLAN.md slice N2,
// `crates/zh_net`): `FrameDataManager` / `FrameData` (the frame-ready decision), the command
// queue of `Connection`, `FrameMetrics::addCushion` and the router's `updateRunAhead`.
//
// Four parts, all through the reference objects with no stubs:
//   A. `FrameDataManager`: seeded scripts of add / set count / allCommandsReady / resetFrame /
//      zeroFrames / quit frame / list / init, on a ring that wraps. Per seed a hash of every
//      value the reference returns, and the number of ready / not ready / resend answers.
//   B. `Connection`: seeded scripts of sendNetCommandMsg (small and wrapped commands), processAck,
//      clearCommandsExceptFrom and isQueueEmpty. Per seed a hash of the queue after each step.
//      `doSend` is not driven: it reads `timeGetTime()`.
//   C. `FrameMetrics::addCushion` and the minimum cushion.
//   D. `ConnectionManager::updateRunAhead`, once per forked child (the reference keeps its
//      "last sent" time in a function static, so each case needs a fresh process). The inputs
//      of each case are in the JSON, and what the connections were handed.
//
// What cannot be driven without the wall clock: `FrameMetrics::doPerFrameMetrics` and
// `processLatencyResponse` (`timeGetTime`, `TheDisplay`), `Connection::doSend` and the latency
// average of `processAck`. The Rust port takes the time as an argument; the virtual-network
// simulator in crates/zh_net/tests/lockstep_sim.rs covers them.
//
//   argv[1]: output JSON (default docs/golden_vectors/NetFrames.json). argv[2]: seed count.
//   Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_net_frames.cpp -o <bin>
//   Parts A to C are mirrored by crates/zh_net/tests/golden_net_frames.rs; keep the order of
//   the random draws identical in both.
#define private public
#define protected public
#include "oracle_common.h"

#include <string>
#include <vector>
#include <unistd.h>
#include <sys/wait.h>

#include "Common/GameMemory.h"
#include "Common/GlobalData.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "GameLogic/GameLogic.h"
#include "GameNetwork/Connection.h"
#include "GameNetwork/ConnectionManager.h"
#include "GameNetwork/FrameData.h"
#include "GameNetwork/FrameDataManager.h"
#include "GameNetwork/FrameMetrics.h"
#include "GameNetwork/NetCommandList.h"
#include "GameNetwork/NetCommandMsg.h"
#include "GameNetwork/NetworkDefs.h"
#include "GameNetwork/User.h"
#include "GameNetwork/networkutil.h"

ORACLE_DEFINE_LINK_GLOBALS("gen_net_frames")

struct Rng {
    uint64_t s;
    void seed(uint64_t n) { s = (n + 1) * 0x9E3779B97F4A7C15ull; }
    uint32_t next() {
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        return (uint32_t)((s * 0x2545F4914F6CDD1Dull) >> 32);
    }
    uint32_t below(uint32_t n) { return next() % n; }
};

static const uint64_t FNV0 = 0xcbf29ce484222325ull;
static uint64_t fnv(uint64_t h, const void* p, size_t n) {
    const unsigned char* b = (const unsigned char*)p;
    for (size_t i = 0; i < n; ++i) {
        h ^= b[i];
        h *= 0x100000001b3ull;
    }
    return h;
}

// A transcript: every value is hashed as 8 bytes, and kept for the clear dump.
struct Transcript {
    uint64_t h = FNV0;
    std::vector<uint64_t> v;
    void rec(uint64_t x) {
        h = fnv(h, &x, 8);
        v.push_back(x);
    }
};

static std::string joined(const std::vector<uint64_t>& v) {
    std::string s;
    for (size_t i = 0; i < v.size(); ++i) {
        if (i) s += ",";
        s += std::to_string((unsigned long long)v[i]);
    }
    return s;
}

// A command of kind `sel` (0 game, 1 frame info, 2 player leave, 3 run ahead).
static NetCommandMsg* mkcmd(int sel, uint32_t a, uint32_t b, UnsignedByte player, UnsignedShort id,
                            UnsignedInt frame) {
    NetCommandMsg* m = nullptr;
    switch (sel) {
        case 0: {
            NetGameCommandMsg* g = newInstance(NetGameCommandMsg);
            g->setGameMessageType((GameMessage::Type)(a % 2100));
            GameMessageArgumentType arg;
            memset(&arg, 0, sizeof(arg));
            arg.integer = (Int)b;
            g->addArgument(ARGUMENTDATATYPE_INTEGER, arg);
            m = g;
            break;
        }
        case 1: {
            NetFrameCommandMsg* f = newInstance(NetFrameCommandMsg);
            f->setCommandCount((UnsignedShort)(a % 20));
            m = f;
            break;
        }
        case 2: {
            NetPlayerLeaveCommandMsg* p = newInstance(NetPlayerLeaveCommandMsg);
            p->setLeavingPlayerID((UnsignedByte)(a % 8));
            m = p;
            break;
        }
        default: {
            NetRunAheadCommandMsg* r = newInstance(NetRunAheadCommandMsg);
            r->setRunAhead((UnsignedShort)(a % 64));
            r->setFrameRate((UnsignedByte)(b % 31));
            m = r;
            break;
        }
    }
    m->setPlayerID(player);
    m->setID(id);
    m->setExecutionFrame(frame);
    return m;
}

static void recList(Transcript& t, NetCommandList* l) {
    uint64_t n = 0;
    for (NetCommandRef* r = l->getFirstMessage(); r; r = r->getNext()) {
        NetCommandMsg* m = r->getCommand();
        t.rec(m->getNetCommandType());
        t.rec(m->getID());
        t.rec(m->getPlayerID());
        t.rec(m->getExecutionFrame());
        t.rec(r->getRelay());
        ++n;
    }
    t.rec(n);
}

// ---- A. FrameDataManager -----------------------------------------------------------------

struct FdResult {
    Transcript t;
    int ready = 0, notready = 0, resend = 0;
};

static FdResult runFrameData(int seed) {
    FdResult out;
    Rng r;
    r.seed(seed);
    FrameDataManager* m = newInstance(FrameDataManager)((seed & 1) != 0);
    m->init();
    uint32_t base = r.below(1000);
    for (int k = 0; k < 120; ++k) {
        uint32_t a = r.below(100);
        UnsignedInt frame = base + r.below(48);
        uint32_t b = r.next();
        uint32_t c = r.next();
        Transcript& t = out.t;
        if (a < 40) {
            NetCommandMsg* msg = mkcmd(b % 4, c, b >> 8, (UnsignedByte)(c % 8), (UnsignedShort)((b >> 4) % 30), frame);
            m->addNetCommandMsg(msg);
            msg->detach();
            t.rec(m->getCommandCount(frame));
            t.rec(m->getFrameCommandCount(frame));
        } else if (a < 60) {
            m->setFrameCommandCount(frame, b % 5);
            t.rec(m->getFrameCommandCount(frame));
        } else if (a < 80) {
            FrameDataReturnType ret = m->allCommandsReady(frame, FALSE);
            t.rec((uint64_t)ret);
            if (ret == FRAMEDATA_READY) ++out.ready;
            else if (ret == FRAMEDATA_RESEND) ++out.resend;
            else ++out.notready;
            t.rec(m->getCommandCount(frame));
            t.rec(m->getFrameCommandCount(frame));
        } else if (a < 85) {
            m->resetFrame(frame, (b & 1) != 0);
            t.rec(m->getCommandCount(frame));
            t.rec(m->getFrameCommandCount(frame));
        } else if (a < 90) {
            uint32_t n = b % 6;
            m->zeroFrames(frame, n);
            for (uint32_t i = 0; i < n; ++i) {
                t.rec(m->getCommandCount(frame + i));
                t.rec(m->getFrameCommandCount(frame + i));
            }
        } else if (a < 93) {
            m->setQuitFrame(frame);
            t.rec(m->getIsQuitting());
            t.rec(m->getQuitFrame());
        } else if (a < 98) {
            recList(t, m->getFrameCommandList(frame));
        } else {
            m->init();
            t.rec(m->getCommandCount(frame));
            t.rec(m->getFrameCommandCount(frame));
            t.rec(m->getIsQuitting());
        }
    }
    deleteInstance(m);
    return out;
}

// ---- B. Connection -----------------------------------------------------------------------

struct ConnResult {
    Transcript t;
    int sent = 0, acked = 0;
};

static ConnResult runConnection(int seed) {
    ConnResult out;
    Rng r;
    r.seed(seed);
    Connection* c = newInstance(Connection);
    c->init();
    struct Sent { UnsignedShort id; UnsignedByte player; };
    std::vector<Sent> sent;
    UnsignedShort nextId = 100;
    for (int k = 0; k < 60; ++k) {
        uint32_t a = r.below(100);
        uint32_t b = r.next();
        uint32_t d = r.next();
        Transcript& t = out.t;
        if (a < 50) {
            UnsignedByte player = (UnsignedByte)(b % 8);
            UnsignedShort id = nextId++;
            NetCommandMsg* msg = mkcmd(b >> 8 & 1 ? 0 : (int)(b >> 9) % 4, d, b >> 12, player, id, 200 + (d >> 20) % 60);
            c->sendNetCommandMsg(msg, (UnsignedByte)(d & 0xff));
            msg->detach();
            sent.push_back({id, player});
            ++out.sent;
        } else if (a < 60) {
            // A game command too big for one packet: it goes as wrapper commands.
            UnsignedByte player = (UnsignedByte)(b % 8);
            UnsignedShort id = nextId++;
            NetGameCommandMsg* g = newInstance(NetGameCommandMsg);
            g->setGameMessageType((GameMessage::Type)(d % 2100));
            for (int i = 0; i < 100 + (int)(b >> 20) % 100; ++i) {
                GameMessageArgumentType arg;
                memset(&arg, 0, sizeof(arg));
                arg.integer = (Int)(b * 2654435761u + i);
                g->addArgument(ARGUMENTDATATYPE_INTEGER, arg);
            }
            g->setPlayerID(player);
            g->setID(id);
            g->setExecutionFrame(300 + d % 50);
            c->sendNetCommandMsg(g, (UnsignedByte)(d >> 8 & 0xff));
            g->detach();
            sent.push_back({id, player});
            ++out.sent;
        } else if (a < 85) {
            if (!sent.empty()) {
                Sent s = sent[b % sent.size()];
                UnsignedShort id = (d & 1) ? s.id : (UnsignedShort)(s.id + 1000);
                NetCommandRef* ref = c->processAck(id, s.player);
                t.rec(ref != nullptr);
                if (ref) {
                    t.rec(ref->getCommand()->getID());
                    deleteInstance(ref);
                    ++out.acked;
                }
            } else {
                t.rec(7777);
            }
        } else if (a < 92) {
            c->clearCommandsExceptFrom((Int)(b % 8));
        } else {
            t.rec(c->isQueueEmpty());
        }
        t.rec(c->isQueueEmpty());
        recList(t, c->m_netCommandList);
    }
    deleteInstance(c);
    return out;
}

// ---- C. FrameMetrics cushion -------------------------------------------------------------

static Transcript runCushion(int seed) {
    Transcript t;
    Rng r;
    r.seed(seed);
    FrameMetrics* m = NEW FrameMetrics;
    m->init();
    t.rec(m->getAverageFPS());
    t.rec((uint64_t)(Int)m->getMinimumCushion());
    uint32_t calls = 40 + r.below(60);
    for (uint32_t i = 0; i < calls; ++i) {
        Int cushion = (Int)r.below(40) - (r.below(10) == 0 ? 5 : 0);
        m->addCushion(cushion);
        t.rec((uint64_t)(Int)m->getMinimumCushion());
    }
    delete m;
    return t;
}

// ---- D. updateRunAhead -------------------------------------------------------------------

struct RunAheadCase {
    int local, n;
    uint32_t gameFrame;
    int oldRunAhead, frameRate, nextExec;
    uint32_t latBits[8];
    int fps[8];
    uint32_t ownLatBits;
    int ownFps;
};

static std::string dumpQueue(NetCommandList* l) {
    std::string s;
    for (NetCommandRef* r = l->getFirstMessage(); r; r = r->getNext()) {
        NetCommandMsg* m = r->getCommand();
        char buf[200];
        if (m->getNetCommandType() == NETCOMMANDTYPE_RUNAHEAD) {
            NetRunAheadCommandMsg* ra = (NetRunAheadCommandMsg*)m;
            snprintf(buf, sizeof buf, "RA(id=%u,pl=%u,fr=%u,relay=%u,ra=%u,rate=%u)", m->getID(), m->getPlayerID(),
                     m->getExecutionFrame(), r->getRelay(), ra->getRunAhead(), ra->getFrameRate());
        } else if (m->getNetCommandType() == NETCOMMANDTYPE_RUNAHEADMETRICS) {
            NetRunAheadMetricsCommandMsg* mm = (NetRunAheadMetricsCommandMsg*)m;
            Real lat = mm->getAverageLatency();
            uint32_t bits;
            memcpy(&bits, &lat, 4);
            snprintf(buf, sizeof buf, "RM(id=%u,pl=%u,relay=%u,lat=%u,fps=%d)", m->getID(), m->getPlayerID(),
                     r->getRelay(), bits, mm->getAverageFps());
        } else {
            snprintf(buf, sizeof buf, "T%d", (int)m->getNetCommandType());
        }
        if (!s.empty()) s += ";";
        s += buf;
    }
    return s;
}

static std::string runRunAhead(const RunAheadCase& rc) {
    TheGameLogic->m_frame = rc.gameFrame;
    ConnectionManager* cm = new ConnectionManager;
    for (int i = 0; i < MAX_SLOTS; ++i) {
        cm->m_connections[i] = nullptr;
        cm->m_frameData[i] = nullptr;
        cm->m_latencyAverages[i] = 0.0f;
        cm->m_fpsAverages[i] = -1;
    }
    cm->m_pendingCommands = newInstance(NetCommandList);
    cm->m_pendingCommands->init();
    cm->m_relayedCommands = newInstance(NetCommandList);
    cm->m_relayedCommands->init();
    cm->m_localSlot = rc.local;
    cm->m_packetRouterSlot = 0;
    for (int i = 0; i < rc.n; ++i) {
        if (i != rc.local) {
            cm->m_connections[i] = newInstance(Connection);
            cm->m_connections[i]->init();
            cm->m_connections[i]->setUser(newInstance(User)(UnicodeString(L"n"), 0x7f000001, 9000 + i));
            cm->m_frameData[i] = newInstance(FrameDataManager)(FALSE);
        } else {
            cm->m_frameData[i] = newInstance(FrameDataManager)(TRUE);
        }
        cm->m_frameData[i]->init();
        memcpy(&cm->m_latencyAverages[i], &rc.latBits[i], 4);
        cm->m_fpsAverages[i] = rc.fps[i];
    }
    cm->m_frameMetrics.init();
    memcpy(&cm->m_frameMetrics.m_averageLatency, &rc.ownLatBits, 4);
    cm->m_frameMetrics.m_averageFps = (Real)rc.ownFps;
    cm->updateRunAhead(rc.oldRunAhead, rc.frameRate, FALSE, rc.nextExec);
    std::string res;
    for (int i = 0; i < MAX_SLOTS; ++i) {
        if (cm->m_connections[i]) {
            res += "c" + std::to_string(i) + "=[" + dumpQueue(cm->m_connections[i]->m_netCommandList) + "] ";
        }
    }
    res += "local=[" + dumpQueue(cm->m_frameData[rc.local]->getFrameCommandList(rc.nextExec > (int)rc.gameFrame + rc.oldRunAhead ? rc.nextExec : rc.gameFrame + rc.oldRunAhead)) + "]";
    return res;
}

// Runs one case in a forked child and returns what it printed.
static std::string forkRunAhead(const RunAheadCase& rc) {
    int fd[2];
    if (pipe(fd) != 0) return "pipe-failed";
    pid_t pid = fork();
    if (pid == 0) {
        close(fd[0]);
        std::string s = runRunAhead(rc);
        write(fd[1], s.data(), s.size());
        close(fd[1]);
        _exit(0);
    }
    close(fd[1]);
    std::string out;
    char buf[1024];
    ssize_t n;
    while ((n = read(fd[0], buf, sizeof buf)) > 0) out.append(buf, (size_t)n);
    close(fd[0]);
    int status = 0;
    waitpid(pid, &status, 0);
    if (!WIFEXITED(status) || WEXITSTATUS(status) != 0) return "child-failed";
    return out;
}

int main(int argc, char** argv) {
    const char* out_path = argc > 1 ? argv[1] : "docs/golden_vectors/NetFrames.json";
    int seeds = argc > 2 ? atoi(argv[2]) : 300;
    oracle::init_memory();
    TheWritableGlobalData = NEW GlobalData;
    ThePlayerList = (PlayerList*)calloc(1, sizeof(PlayerList));
    for (int i = 0; i < 8; ++i) {
        ThePlayerList->m_players[i] = (Player*)calloc(1, sizeof(Player));
        ThePlayerList->m_slotToPlayerIndices[i] = i;
    }
    ThePlayerList->m_playerCount = 8;
    ThePlayerList->m_local = ThePlayerList->m_players[0];
    TheGameLogic = (GameLogic*)calloc(1, sizeof(GameLogic));

    FILE* f = fopen(out_path, "w");
    if (!f) return 2;
    fprintf(f, "{\n\"packet\": \"NetFrames\",\n\"seeds\": %d,\n", seeds);
    fprintf(f, "\"max_frames_ahead\": %d, \"frame_data_length\": %d, \"frames_to_keep\": %d,\n", (int)MAX_FRAMES_AHEAD,
            (int)FRAME_DATA_LENGTH, (int)FRAMES_TO_KEEP);
    fprintf(f, "\"min_runahead\": %d, \"min_logic_frames\": %d, \"fps_limit\": %d, \"slack\": %u,\n", (int)MIN_RUNAHEAD,
            (int)MIN_LOGIC_FRAMES, (int)TheGlobalData->m_framesPerSecondLimit,
            (unsigned)TheGlobalData->m_networkRunAheadSlack);

    fprintf(f, "\"frame_data\": [\n");
    for (int s = 0; s < seeds; ++s) {
        FdResult r = runFrameData(s);
        fprintf(f, "{\"seed\": %d, \"hash\": %llu, \"ready\": %d, \"notready\": %d, \"resend\": %d, \"values\": %zu%s}%s\n",
                s, (unsigned long long)r.t.h, r.ready, r.notready, r.resend, r.t.v.size(),
                s < 3 ? (std::string(", \"transcript\": \"") + joined(r.t.v) + "\"").c_str() : "",
                s + 1 < seeds ? "," : "");
    }
    fprintf(f, "],\n\"connection\": [\n");
    for (int s = 0; s < seeds; ++s) {
        ConnResult r = runConnection(s);
        fprintf(f, "{\"seed\": %d, \"hash\": %llu, \"sent\": %d, \"acked\": %d, \"values\": %zu%s}%s\n", s,
                (unsigned long long)r.t.h, r.sent, r.acked, r.t.v.size(),
                s < 3 ? (std::string(", \"transcript\": \"") + joined(r.t.v) + "\"").c_str() : "",
                s + 1 < seeds ? "," : "");
    }
    fprintf(f, "],\n\"cushion\": [\n");
    for (int s = 0; s < seeds; ++s) {
        Transcript t = runCushion(s);
        fprintf(f, "{\"seed\": %d, \"hash\": %llu, \"values\": %zu%s}%s\n", s, (unsigned long long)t.h, t.v.size(),
                s < 3 ? (std::string(", \"transcript\": \"") + joined(t.v) + "\"").c_str() : "",
                s + 1 < seeds ? "," : "");
    }
    fprintf(f, "],\n\"run_ahead\": [\n");
    int cases = 120;
    for (int s = 0; s < cases; ++s) {
        Rng r;
        r.seed(900000 + s);
        RunAheadCase rc;
        memset(&rc, 0, sizeof rc);
        rc.n = 2 + (int)r.below(5);
        // Even cases are the router's (slot 0); odd cases are another player's.
        rc.local = (s % 2 == 0) ? 0 : 1 + (int)r.below(rc.n - 1);
        rc.gameFrame = 100 + r.below(5000);
        rc.oldRunAhead = 4 + (int)r.below(60);
        rc.frameRate = 5 + (int)r.below(40);
        rc.nextExec = (int)rc.gameFrame + (int)r.below(80);
        for (int i = 0; i < 8; ++i) {
            Real lat = r.below(5) == 0 ? 0.0f : (Real)(1 + r.below(900)) / 1000.0f;
            memcpy(&rc.latBits[i], &lat, 4);
            rc.fps[i] = r.below(6) == 0 ? -1 : 3 + (int)r.below(60);
        }
        Real own = (Real)(1 + r.below(900)) / 1000.0f;
        memcpy(&rc.ownLatBits, &own, 4);
        rc.ownFps = 3 + (int)r.below(60);
        std::string res = forkRunAhead(rc);
        fprintf(f,
                "{\"case\": %d, \"local\": %d, \"n\": %d, \"game_frame\": %u, \"old_run_ahead\": %d, \"frame_rate\": %d, "
                "\"next_exec\": %d, \"own_lat\": %u, \"own_fps\": %d, \"lat\": [",
                s, rc.local, rc.n, rc.gameFrame, rc.oldRunAhead, rc.frameRate, rc.nextExec, rc.ownLatBits, rc.ownFps);
        for (int i = 0; i < 8; ++i) fprintf(f, "%s%u", i ? ", " : "", rc.latBits[i]);
        fprintf(f, "], \"fps\": [");
        for (int i = 0; i < 8; ++i) fprintf(f, "%s%d", i ? ", " : "", rc.fps[i]);
        fprintf(f, "], \"result\": \"%s\"}%s\n", res.c_str(), s + 1 < cases ? "," : "");
    }
    fprintf(f, "]\n}\n");
    fclose(f);
    return 0;
}
