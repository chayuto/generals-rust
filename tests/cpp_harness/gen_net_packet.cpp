// Local oracle for the lockstep packet codec (docs/CLIENT_ARCHITECTURE_PLAN.md slice N1,
// `crates/zh_net`): `NetPacket::addCommand`, `getCommandList`, `ConstructBigCommandList`,
// `ConstructNetCommandMsgFromRawData`, `NetCommandList` and `NetCommandWrapperList`.
//
// It builds seeded scenarios (every command kind except the wrapper, random arguments,
// many commands per packet, commands that do not fit one packet and so fragment), packs
// them into packets with the reference `NetPacket`, decodes the packets again with the
// reference decoder and reassembles the fragments. Per seed it writes the packet count, a
// hash of the packet bytes and a hash of the decoded command lines. The first seeds also
// carry the bytes and lines in the clear, and every command kind has a single-command
// vector in the small (in-packet) and the full (inside a fragment) layout.
//
//   argv[1]: output JSON (default docs/golden_vectors/NetPacket.json). argv[2]: seed count.
//   Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_net_packet.cpp -o <bin>
//   The generator below is mirrored by crates/zh_net/tests/golden_net_packet.rs; keep the
//   order of the random draws identical in both.
#define private public
#define protected public
#include "oracle_common.h"

#include <cstdarg>
#include <string>
#include <vector>

#include "Common/GameMemory.h"
#include "Common/Player.h"
#include "Common/PlayerList.h"
#include "GameNetwork/NetCommandList.h"
#include "GameNetwork/NetCommandMsg.h"
#include "GameNetwork/NetCommandWrapperList.h"
#include "GameNetwork/NetPacket.h"
#include "GameNetwork/NetworkDefs.h"
#include "GameNetwork/Transport.h"
#include "GameNetwork/networkutil.h"

ORACLE_DEFINE_LINK_GLOBALS("gen_net_packet")

// ---------------------------------------------------------------- generator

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

static const int KINDS[26] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 14,
                              15, 16, 18, 19, 20, 21, 23, 24, 25, 26, 27, 28, 29};

static bool requiresId(int kind) {
    return DoesCommandRequireACommandID((NetCommandType)kind);
}

static UnicodeString genText(Rng& r, bool small) {
    uint32_t x = r.below(100);
    uint32_t len = small ? r.below(41) : (x < 90 ? r.below(41) : 100 + r.below(201));
    WideChar buf[512];
    for (uint32_t i = 0; i < len; ++i) buf[i] = (WideChar)(1 + r.below(65535));
    buf[len] = 0;
    UnicodeString u;
    u.set(buf);
    return u;
}

static AsciiString genName(Rng& r) {
    static const char CH[] = "abcdefghijklmnopqrstuvwxyz0123456789_/.";
    uint32_t len = 1 + r.below(40);
    char buf[64];
    for (uint32_t i = 0; i < len; ++i) buf[i] = CH[r.below(39)];
    buf[len] = 0;
    return AsciiString(buf);
}

static Real genReal(Rng& r) { return (Real)((int)r.below(2000001) - 1000000) / 1000.0f; }

static GameMessageArgumentType genArg(Rng& r, int kind) {
    GameMessageArgumentType a;
    memset(&a, 0, sizeof(a));
    switch (kind) {
        case ARGUMENTDATATYPE_INTEGER: a.integer = (Int)r.next(); break;
        case ARGUMENTDATATYPE_REAL: a.real = genReal(r); break;
        case ARGUMENTDATATYPE_BOOLEAN: a.boolean = r.below(2) != 0; break;
        case ARGUMENTDATATYPE_OBJECTID: a.objectID = (ObjectID)r.next(); break;
        case ARGUMENTDATATYPE_DRAWABLEID: a.drawableID = (DrawableID)r.next(); break;
        case ARGUMENTDATATYPE_TEAMID: a.teamID = r.next(); break;
        case ARGUMENTDATATYPE_LOCATION:
            a.location.x = genReal(r);
            a.location.y = genReal(r);
            a.location.z = genReal(r);
            break;
        case ARGUMENTDATATYPE_PIXEL:
            a.pixel.x = (Int)r.next();
            a.pixel.y = (Int)r.next();
            break;
        case ARGUMENTDATATYPE_PIXELREGION:
            a.pixelRegion.lo.x = (Int)r.next();
            a.pixelRegion.lo.y = (Int)r.next();
            a.pixelRegion.hi.x = (Int)r.next();
            a.pixelRegion.hi.y = (Int)r.next();
            break;
        case ARGUMENTDATATYPE_TIMESTAMP: a.timestamp = r.next(); break;
        case ARGUMENTDATATYPE_WIDECHAR: a.wChar = (WideChar)(r.next() & 0xFFFF); break;
    }
    return a;
}

// Draws the body of a command of `kind`. Header fields are left at zero.
static NetCommandMsg* genBody(int kind, Rng& r, bool small) {
    switch (kind) {
        case NETCOMMANDTYPE_ACKBOTH:
        case NETCOMMANDTYPE_ACKSTAGE1:
        case NETCOMMANDTYPE_ACKSTAGE2: {
            NetAckCommandMsg* m = kind == 0   ? (NetAckCommandMsg*)newInstance(NetAckBothCommandMsg)
                                  : kind == 1 ? (NetAckCommandMsg*)newInstance(NetAckStage1CommandMsg)
                                              : (NetAckCommandMsg*)newInstance(NetAckStage2CommandMsg);
            m->setCommandID((UnsignedShort)(r.next() & 0xFFFF));
            m->setOriginalPlayerID((UnsignedByte)r.below(8));
            return m;
        }
        case NETCOMMANDTYPE_FRAMEINFO: {
            NetFrameCommandMsg* m = newInstance(NetFrameCommandMsg);
            m->setCommandCount((UnsignedShort)r.below(20));
            return m;
        }
        case NETCOMMANDTYPE_GAMECOMMAND: {
            NetGameCommandMsg* m = newInstance(NetGameCommandMsg);
            m->setGameMessageType((GameMessage::Type)r.below(2100));
            uint32_t x = r.below(100);
            uint32_t n = small ? r.below(7) : (x < 70 ? r.below(7) : x < 97 ? 7 + r.below(24) : 120 + r.below(81));
            int prev = 0;
            for (uint32_t i = 0; i < n; ++i) {
                int k = (i > 0 && r.below(100) < 60) ? prev : (int)r.below(11);
                prev = k;
                m->addArgument((GameMessageArgumentDataType)k, genArg(r, k));
            }
            return m;
        }
        case NETCOMMANDTYPE_PLAYERLEAVE: {
            NetPlayerLeaveCommandMsg* m = newInstance(NetPlayerLeaveCommandMsg);
            m->setLeavingPlayerID((UnsignedByte)r.below(8));
            return m;
        }
        case NETCOMMANDTYPE_RUNAHEADMETRICS: {
            NetRunAheadMetricsCommandMsg* m = newInstance(NetRunAheadMetricsCommandMsg);
            m->setAverageLatency(genReal(r));
            m->setAverageFps((Int)r.below(200));
            return m;
        }
        case NETCOMMANDTYPE_RUNAHEAD: {
            NetRunAheadCommandMsg* m = newInstance(NetRunAheadCommandMsg);
            m->setRunAhead((UnsignedShort)(r.next() & 0xFFFF));
            m->setFrameRate((UnsignedByte)r.below(256));
            return m;
        }
        case NETCOMMANDTYPE_DESTROYPLAYER: {
            NetDestroyPlayerCommandMsg* m = newInstance(NetDestroyPlayerCommandMsg);
            m->setPlayerIndex(r.next());
            return m;
        }
        case NETCOMMANDTYPE_KEEPALIVE: return newInstance(NetKeepAliveCommandMsg);
        case NETCOMMANDTYPE_DISCONNECTCHAT: {
            NetDisconnectChatCommandMsg* m = newInstance(NetDisconnectChatCommandMsg);
            m->setText(genText(r, true));  // never wrapped: it carries no command id
            return m;
        }
        case NETCOMMANDTYPE_CHAT: {
            NetChatCommandMsg* m = newInstance(NetChatCommandMsg);
            m->setText(genText(r, small));
            m->setPlayerMask((Int)r.next());
            return m;
        }
        case NETCOMMANDTYPE_PROGRESS: {
            NetProgressCommandMsg* m = newInstance(NetProgressCommandMsg);
            m->setPercentage((UnsignedByte)r.below(101));
            return m;
        }
        case NETCOMMANDTYPE_LOADCOMPLETE: return newInstance(NetLoadCompleteCommandMsg);
        case NETCOMMANDTYPE_TIMEOUTSTART: return newInstance(NetTimeOutGameStartCommandMsg);
        case NETCOMMANDTYPE_WRAPPER: {
            NetWrapperCommandMsg* m = newInstance(NetWrapperCommandMsg);
            m->setWrappedCommandID((UnsignedShort)(r.next() & 0xFFFF));
            m->setChunkNumber(r.below(10));
            m->setNumChunks(10 + r.below(10));
            m->setTotalDataLength(r.next() % 100000);
            m->setDataOffset(r.next() % 100000);
            uint32_t len = r.below(40);
            UnsignedByte d[64];
            for (uint32_t i = 0; i < len; ++i) d[i] = (UnsignedByte)(r.next() & 0xFF);
            m->setData(d, len);
            return m;
        }
        case NETCOMMANDTYPE_FILE: {
            NetFileCommandMsg* m = newInstance(NetFileCommandMsg);
            m->setPortableFilename(genName(r));
            uint32_t x = r.below(100);
            uint32_t len = small ? r.below(61) : (x < 85 ? r.below(61) : 400 + r.below(1101));
            std::vector<UnsignedByte> d(len + 1);
            for (uint32_t i = 0; i < len; ++i) d[i] = (UnsignedByte)(r.next() & 0xFF);
            m->setFileData(d.data(), len);
            return m;
        }
        case NETCOMMANDTYPE_FILEANNOUNCE: {
            NetFileAnnounceCommandMsg* m = newInstance(NetFileAnnounceCommandMsg);
            m->setPortableFilename(genName(r));
            m->setFileID((UnsignedShort)(r.next() & 0xFFFF));
            m->setPlayerMask((UnsignedByte)r.below(256));
            return m;
        }
        case NETCOMMANDTYPE_FILEPROGRESS: {
            NetFileProgressCommandMsg* m = newInstance(NetFileProgressCommandMsg);
            m->setFileID((UnsignedShort)(r.next() & 0xFFFF));
            m->setProgress((Int)r.next());
            return m;
        }
        case NETCOMMANDTYPE_FRAMERESENDREQUEST: {
            NetFrameResendRequestCommandMsg* m = newInstance(NetFrameResendRequestCommandMsg);
            m->setFrameToResend(r.next());
            return m;
        }
        case NETCOMMANDTYPE_DISCONNECTKEEPALIVE: return newInstance(NetDisconnectKeepAliveCommandMsg);
        case NETCOMMANDTYPE_DISCONNECTPLAYER: {
            NetDisconnectPlayerCommandMsg* m = newInstance(NetDisconnectPlayerCommandMsg);
            m->setDisconnectSlot((UnsignedByte)r.below(8));
            m->setDisconnectFrame(r.next());
            return m;
        }
        case NETCOMMANDTYPE_PACKETROUTERQUERY: return newInstance(NetPacketRouterQueryCommandMsg);
        case NETCOMMANDTYPE_PACKETROUTERACK: return newInstance(NetPacketRouterAckCommandMsg);
        case NETCOMMANDTYPE_DISCONNECTVOTE: {
            NetDisconnectVoteCommandMsg* m = newInstance(NetDisconnectVoteCommandMsg);
            m->setSlot((UnsignedByte)r.below(8));
            m->setVoteFrame(r.next());
            return m;
        }
        case NETCOMMANDTYPE_DISCONNECTFRAME: {
            NetDisconnectFrameCommandMsg* m = newInstance(NetDisconnectFrameCommandMsg);
            m->setDisconnectFrame(r.next());
            return m;
        }
        case NETCOMMANDTYPE_DISCONNECTSCREENOFF: {
            NetDisconnectScreenOffCommandMsg* m = newInstance(NetDisconnectScreenOffCommandMsg);
            m->setNewFrame(r.next());
            return m;
        }
    }
    return nullptr;
}

// ---------------------------------------------------------------- dumps

static uint64_t fnv(uint64_t h, const void* p, size_t n) {
    const unsigned char* b = (const unsigned char*)p;
    for (size_t i = 0; i < n; ++i) {
        h ^= b[i];
        h *= 0x100000001b3ull;
    }
    return h;
}
static const uint64_t FNV0 = 0xcbf29ce484222325ull;

static std::string hex(const unsigned char* p, size_t n) {
    static const char H[] = "0123456789abcdef";
    std::string s;
    for (size_t i = 0; i < n; ++i) {
        s += H[p[i] >> 4];
        s += H[p[i] & 15];
    }
    return s;
}

static std::string fmt(const char* f, ...) {
    char buf[512];
    va_list ap;
    va_start(ap, f);
    vsnprintf(buf, sizeof(buf), f, ap);
    va_end(ap);
    return buf;
}

static uint32_t bits(Real r) {
    uint32_t u;
    memcpy(&u, &r, 4);
    return u;
}

static std::string textCodes(const UnicodeString& u) {
    std::string s;
    const WideChar* p = u.str();
    for (Int i = 0; i < u.getLength(); ++i) s += fmt("%u,", (unsigned)p[i]);
    return s;
}

static std::string dumpArg(const GameMessageArgument* a) {
    const GameMessageArgumentType& d = a->m_data;
    switch (a->m_type) {
        case ARGUMENTDATATYPE_INTEGER: return fmt("i%d", d.integer);
        case ARGUMENTDATATYPE_REAL: return fmt("r%08x", bits(d.real));
        case ARGUMENTDATATYPE_BOOLEAN: return fmt("b%d", d.boolean ? 1 : 0);
        case ARGUMENTDATATYPE_OBJECTID: return fmt("o%u", (unsigned)d.objectID);
        case ARGUMENTDATATYPE_DRAWABLEID: return fmt("d%u", (unsigned)d.drawableID);
        case ARGUMENTDATATYPE_TEAMID: return fmt("t%u", (unsigned)d.teamID);
        case ARGUMENTDATATYPE_LOCATION: return fmt("l%08x:%08x:%08x", bits(d.location.x), bits(d.location.y), bits(d.location.z));
        case ARGUMENTDATATYPE_PIXEL: return fmt("p%d:%d", d.pixel.x, d.pixel.y);
        case ARGUMENTDATATYPE_PIXELREGION: return fmt("g%d:%d:%d:%d", d.pixelRegion.lo.x, d.pixelRegion.lo.y, d.pixelRegion.hi.x, d.pixelRegion.hi.y);
        case ARGUMENTDATATYPE_TIMESTAMP: return fmt("s%u", (unsigned)d.timestamp);
        case ARGUMENTDATATYPE_WIDECHAR: return fmt("w%u", (unsigned)d.wChar);
        default: return "?";
    }
}

static std::string dumpCommand(NetCommandRef* ref) {
    NetCommandMsg* m = ref->getCommand();
    std::string s = fmt("type=%d id=%u player=%u frame=%u relay=%u", (int)m->getNetCommandType(), (unsigned)m->getID(),
                        (unsigned)m->getPlayerID(), (unsigned)m->getExecutionFrame(), (unsigned)ref->getRelay());
    switch (m->getNetCommandType()) {
        case NETCOMMANDTYPE_ACKBOTH:
        case NETCOMMANDTYPE_ACKSTAGE1:
        case NETCOMMANDTYPE_ACKSTAGE2: {
            NetAckCommandMsg* a = (NetAckCommandMsg*)m;
            s += fmt(" ack=%u orig=%u", (unsigned)a->getCommandID(), (unsigned)a->getOriginalPlayerID());
            break;
        }
        case NETCOMMANDTYPE_FRAMEINFO: s += fmt(" count=%u", (unsigned)((NetFrameCommandMsg*)m)->getCommandCount()); break;
        case NETCOMMANDTYPE_GAMECOMMAND: {
            NetGameCommandMsg* g = (NetGameCommandMsg*)m;
            s += fmt(" msg=%d args=", (int)g->m_type);
            for (size_t i = 0; i < g->m_argList.size(); ++i) s += dumpArg(g->m_argList[i]) + ";";
            break;
        }
        case NETCOMMANDTYPE_PLAYERLEAVE: s += fmt(" leaving=%u", (unsigned)((NetPlayerLeaveCommandMsg*)m)->getLeavingPlayerID()); break;
        case NETCOMMANDTYPE_RUNAHEADMETRICS: {
            NetRunAheadMetricsCommandMsg* a = (NetRunAheadMetricsCommandMsg*)m;
            s += fmt(" latency=%08x fps=%d", bits(a->getAverageLatency()), (int)a->getAverageFps());
            break;
        }
        case NETCOMMANDTYPE_RUNAHEAD: {
            NetRunAheadCommandMsg* a = (NetRunAheadCommandMsg*)m;
            s += fmt(" runahead=%u rate=%u", (unsigned)a->getRunAhead(), (unsigned)a->getFrameRate());
            break;
        }
        case NETCOMMANDTYPE_DESTROYPLAYER: s += fmt(" index=%u", (unsigned)((NetDestroyPlayerCommandMsg*)m)->getPlayerIndex()); break;
        case NETCOMMANDTYPE_DISCONNECTCHAT: s += " text=" + textCodes(((NetDisconnectChatCommandMsg*)m)->getText()); break;
        case NETCOMMANDTYPE_CHAT: {
            NetChatCommandMsg* c = (NetChatCommandMsg*)m;
            s += fmt(" mask=%d text=", (int)c->getPlayerMask()) + textCodes(c->getText());
            break;
        }
        case NETCOMMANDTYPE_PROGRESS: s += fmt(" pct=%u", (unsigned)((NetProgressCommandMsg*)m)->getPercentage()); break;
        case NETCOMMANDTYPE_WRAPPER: {
            NetWrapperCommandMsg* w = (NetWrapperCommandMsg*)m;
            s += fmt(" wrapped=%u chunk=%u of=%u total=%u len=%u offset=%u data=%016llx", (unsigned)w->getWrappedCommandID(), w->getChunkNumber(),
                     w->getNumChunks(), w->getTotalDataLength(), w->getDataLength(), w->getDataOffset(),
                     (unsigned long long)fnv(FNV0, w->getData(), w->getDataLength()));
            break;
        }
        case NETCOMMANDTYPE_FILE: {
            NetFileCommandMsg* f = (NetFileCommandMsg*)m;
            s += fmt(" name=%s len=%u data=%016llx", f->getPortableFilename().str(), f->getFileLength(),
                     (unsigned long long)fnv(FNV0, f->getFileData(), f->getFileLength()));
            break;
        }
        case NETCOMMANDTYPE_FILEANNOUNCE: {
            NetFileAnnounceCommandMsg* f = (NetFileAnnounceCommandMsg*)m;
            s += fmt(" name=%s file=%u mask=%u", f->getPortableFilename().str(), (unsigned)f->getFileID(), (unsigned)f->getPlayerMask());
            break;
        }
        case NETCOMMANDTYPE_FILEPROGRESS: {
            NetFileProgressCommandMsg* f = (NetFileProgressCommandMsg*)m;
            s += fmt(" file=%u progress=%d", (unsigned)f->getFileID(), (int)f->getProgress());
            break;
        }
        case NETCOMMANDTYPE_FRAMERESENDREQUEST: s += fmt(" resend=%u", ((NetFrameResendRequestCommandMsg*)m)->getFrameToResend()); break;
        case NETCOMMANDTYPE_DISCONNECTPLAYER: {
            NetDisconnectPlayerCommandMsg* d = (NetDisconnectPlayerCommandMsg*)m;
            s += fmt(" slot=%u frame=%u", (unsigned)d->getDisconnectSlot(), d->getDisconnectFrame());
            break;
        }
        case NETCOMMANDTYPE_DISCONNECTVOTE: {
            NetDisconnectVoteCommandMsg* d = (NetDisconnectVoteCommandMsg*)m;
            s += fmt(" slot=%u vote=%u", (unsigned)d->getSlot(), d->getVoteFrame());
            break;
        }
        case NETCOMMANDTYPE_DISCONNECTFRAME: s += fmt(" frame2=%u", ((NetDisconnectFrameCommandMsg*)m)->getDisconnectFrame()); break;
        case NETCOMMANDTYPE_DISCONNECTSCREENOFF: s += fmt(" newframe=%u", ((NetDisconnectScreenOffCommandMsg*)m)->getNewFrame()); break;
        default: break;
    }
    return s;
}

// ---------------------------------------------------------------- scenarios

struct Cmd {
    NetCommandRef* ref;
    int kind;
};

struct Scenario {
    std::vector<std::vector<unsigned char>> packets;
    std::vector<std::string> lines;      // decoded commands, packet by packet
    std::vector<std::string> reassembled;
    int commands = 0;
    int fragments = 0;
    unsigned idBase = 0;
};

static NetCommandRef* mkRef(NetCommandMsg* m, int kind, uint32_t player, uint32_t relay, uint32_t frame, uint32_t id) {
    m->setNetCommandType((NetCommandType)kind);
    m->setPlayerID(player);
    m->setExecutionFrame(frame);
    m->setID((UnsignedShort)id);
    NetCommandRef* ref = NEW_NETCOMMANDREF(m);
    ref->setRelay((UnsignedByte)relay);
    m->detach();
    return ref;
}

static void packAll(const std::vector<Cmd>& cmds, Scenario& sc) {
    NetPacket pk;
    auto flush = [&]() {
        if (pk.getLength() > 0) sc.packets.emplace_back(pk.getData(), pk.getData() + pk.getLength());
        pk.reset();
    };
    for (const Cmd& c : cmds) {
        if (pk.addCommand(c.ref)) continue;
        flush();
        if (pk.addCommand(c.ref)) continue;
        NetCommandList* big = NetPacket::ConstructBigCommandList(c.ref);
        if (!big) continue;
        for (NetCommandRef* ch = big->getFirstMessage(); ch; ch = ch->getNext()) {
            ++sc.fragments;
            if (!pk.addCommand(ch)) {
                flush();
                pk.addCommand(ch);
            }
        }
        deleteInstance(big);
    }
    flush();
}

static void decodeAll(Scenario& sc) {
    NetCommandWrapperList* wl = newInstance(NetCommandWrapperList);
    wl->init();
    for (auto& bytes : sc.packets) {
        TransportMessage tm;
        memset(&tm, 0, sizeof(tm));
        tm.length = (Int)bytes.size();
        memcpy(tm.data, bytes.data(), bytes.size());
        NetPacket dp(tm);
        NetCommandList* list = dp.getCommandList();
        for (NetCommandRef* r = list->getFirstMessage(); r; r = r->getNext()) {
            sc.lines.push_back(dumpCommand(r));
            if (r->getCommand()->getNetCommandType() == NETCOMMANDTYPE_WRAPPER) wl->processWrapper(r);
        }
        deleteInstance(list);
        NetCommandList* ready = wl->getReadyCommands();
        for (NetCommandRef* r = ready->getFirstMessage(); r; r = r->getNext()) sc.reassembled.push_back(dumpCommand(r));
        deleteInstance(ready);
    }
    deleteInstance(wl);
}

static Scenario runScenario(uint32_t seed) {
    Scenario sc;
    sc.idBase = GenerateNextCommandID();  // peeks the counter; see below
    Rng r;
    r.seed(seed);
    uint32_t player = r.below(8), relay = r.below(256), frame = r.below(100000), curId = r.below(65536);
    uint32_t n = 1 + r.below(40);
    std::vector<Cmd> cmds;
    struct Last { int kind; uint32_t player, relay, frame, id, ack; } last = {-1, 0, 0, 0, 0, 0};
    while (cmds.size() < n) {
        if (r.below(100) >= 70) player = r.below(8);
        if (r.below(100) >= 80) relay = r.below(256);
        uint32_t fx = r.below(100);
        if (fx >= 75) frame = r.next();
        else if (fx >= 50) frame = frame + 1;
        uint32_t px = r.below(100);
        int kind = px < 25 ? 4 : px < 45 ? 3 : px < 55 ? (int)r.below(3) : KINDS[r.below(26)];
        NetCommandMsg* m = genBody(kind, r, false);
        uint32_t cx = r.below(100);
        bool frameChain = kind == 3 && last.kind == 3 && cx < 60;
        bool ackChain = kind <= 2 && last.kind == kind && cx < 60;
        uint32_t ackId = 0;
        if (frameChain) {
            ((NetFrameCommandMsg*)m)->setCommandCount(0);
            frame = last.frame + 1;
            player = last.player;
            relay = last.relay;
        }
        if (ackChain) {
            NetAckCommandMsg* a = (NetAckCommandMsg*)m;
            a->setCommandID((UnsignedShort)(last.ack + 1));
            a->setOriginalPlayerID((UnsignedByte)last.id);
            player = last.player;
            relay = last.relay;
        }
        if (kind <= 2) ackId = ((NetAckCommandMsg*)m)->getCommandID();
        uint32_t id = 0;
        if (requiresId(kind)) {
            uint32_t ix = r.below(100);
            if (frameChain) {
                id = (last.id + 1) & 0xFFFF;
                curId = id;
            } else if (ix < 80) {
                curId = (curId + 1) & 0xFFFF;
                id = curId;
            } else {
                curId = r.next() & 0xFFFF;
                id = curId;
            }
        }
        cmds.push_back({mkRef(m, kind, player, relay, frame, id), kind});
        last.kind = kind;
        last.player = player;
        last.relay = relay;
        last.frame = frame;
        last.ack = ackId;
        last.id = kind <= 2 ? (uint32_t)((NetAckCommandMsg*)m)->getOriginalPlayerID() : id;
    }
    sc.commands = (int)cmds.size();
    packAll(cmds, sc);
    decodeAll(sc);
    for (Cmd& c : cmds) deleteInstance(c.ref);
    return sc;
}

int main(int argc, char** argv) {
    const char* out_path = argc > 1 ? argv[1] : "docs/golden_vectors/NetPacket.json";
    int seeds = argc > 2 ? atoi(argv[2]) : 1000;
    oracle::init_memory();
    ThePlayerList = (PlayerList*)calloc(1, sizeof(PlayerList));
    for (int i = 0; i < 8; ++i) {
        ThePlayerList->m_players[i] = (Player*)calloc(1, sizeof(Player));
        ThePlayerList->m_slotToPlayerIndices[i] = i;
    }
    ThePlayerList->m_playerCount = 8;
    ThePlayerList->m_local = ThePlayerList->m_players[0];

    FILE* f = fopen(out_path, "w");
    if (!f) return 2;
    fprintf(f, "{\n\"packet\": \"NetPacket\",\n\"widechar_size\": %d,\n\"retail_compatible_networking\": %d,\n\"max_packet_size\": %d,\n",
            (int)sizeof(WideChar), (int)RETAIL_COMPATIBLE_NETWORKING, (int)MAX_PACKET_SIZE);
    fprintf(f, "\"bool_size\": %d,\n\"seeds\": %d,\n", (int)sizeof(Bool), seeds);

    // One vector per kind: the small layout (as the only command of a packet) and the full one.
    fprintf(f, "\"kinds\": [\n");
    bool first = true;
    for (int kind = 0; kind <= 29; ++kind) {
        if (kind == 12 || kind == 13 || kind == 22) continue;
        Rng r;
        r.seed(5000 + kind);
        NetCommandMsg* m = genBody(kind, r, true);
        NetCommandRef* ref = mkRef(m, kind, 3, 5, 1234, requiresId(kind) ? 77 : 0);
        NetPacket pk;
        pk.addCommand(ref);
        std::vector<unsigned char> full(m->getSizeForNetPacket() + 8);
        size_t fl = m->copyBytesForNetPacket(full.data(), *ref);
        // The full layout must be decodable on its own.
        NetCommandRef* back = NetPacket::ConstructNetCommandMsgFromRawData(full.data(), (UnsignedShort)fl);
        fprintf(f, "%s{\"kind\": %d, \"small\": \"%s\", \"full\": \"%s\", \"full_decoded\": \"%s\", \"size_full\": %d}", first ? "" : ",\n", kind,
                hex(pk.getData(), pk.getLength()).c_str(), hex(full.data(), fl).c_str(), back ? dumpCommand(back).c_str() : "null",
                (int)m->getSizeForNetPacket());
        first = false;
        deleteInstance(ref);
    }
    fprintf(f, "\n],\n\"vectors\": [\n");

    for (int seed = 0; seed < seeds; ++seed) {
        Scenario sc = runScenario(seed);
        uint64_t bh = FNV0, dh = FNV0, rh = FNV0;
        for (auto& p : sc.packets) {
            uint32_t len = (uint32_t)p.size();
            bh = fnv(bh, &len, 4);
            bh = fnv(bh, p.data(), p.size());
        }
        for (auto& l : sc.lines) {
            dh = fnv(dh, l.data(), l.size());
            dh = fnv(dh, "\n", 1);
        }
        for (auto& l : sc.reassembled) {
            rh = fnv(rh, l.data(), l.size());
            rh = fnv(rh, "\n", 1);
        }
        fprintf(f,
                "{\"seed\": %d, \"id_base\": %u, \"commands\": %d, \"fragments\": %d, \"packets\": %d, \"decoded\": %d, \"reassembled\": %d, "
                "\"bytes_hash\": %llu, \"decoded_hash\": %llu, \"reassembled_hash\": %llu}%s\n",
                seed, sc.idBase, sc.commands, sc.fragments, (int)sc.packets.size(), (int)sc.lines.size(), (int)sc.reassembled.size(),
                (unsigned long long)bh, (unsigned long long)dh, (unsigned long long)rh, seed + 1 < seeds ? "," : "");
    }
    fprintf(f, "],\n\"wire\": [\n");

    // `Transport::queueSend` leaves the CRC, the magic number and the packet, obfuscated, in
    // `m_outBuffer`: those are the bytes `doSend` writes to the socket.
    Transport* transport = new Transport;
    for (int i = 0; i < 300; ++i) {
        Rng r;
        r.seed(9000 + i);
        uint32_t len = 1 + r.below(476);
        std::vector<UnsignedByte> payload(len);
        for (uint32_t k = 0; k < len; ++k) payload[k] = (UnsignedByte)(r.next() & 0xFF);
        for (int k = 0; k < MAX_MESSAGES; ++k) transport->m_outBuffer[k].length = 0;
        bool ok = transport->queueSend(0x7F000001, 1234, payload.data(), (Int)len);
        const unsigned char* wire = (const unsigned char*)&transport->m_outBuffer[0];
        fprintf(f, "{\"wire_seed\": %d, \"len\": %u, \"queued\": %d, \"hash\": %llu, \"head\": \"%s\"}%s\n", i, len, ok ? 1 : 0,
                (unsigned long long)fnv(FNV0, wire, len + 6), hex(wire, 12).c_str(), i + 1 < 300 ? "," : "");
    }
    fprintf(f, "],\n\"detail\": [\n");

    // The bytes and decoded lines of the first seeds, in the clear, for diagnosing a mismatch.
    for (int seed = 0; seed < 3 && seed < seeds; ++seed) {
        Scenario sc = runScenario(seed + 100000);
        fprintf(f, "{\"detail_seed\": %d, \"id_base\": %u, \"packets\": [", seed + 100000, sc.idBase);
        for (size_t i = 0; i < sc.packets.size(); ++i) fprintf(f, "%s\"%s\"", i ? ", " : "", hex(sc.packets[i].data(), sc.packets[i].size()).c_str());
        fprintf(f, "], \"lines\": [");
        for (size_t i = 0; i < sc.lines.size(); ++i) fprintf(f, "%s\"%s\"", i ? ", " : "", sc.lines[i].c_str());
        fprintf(f, "]}%s\n", seed + 1 < 3 && seed + 1 < seeds ? "," : "");
    }
    fprintf(f, "]\n}\n");
    fclose(f);
    return 0;
}
