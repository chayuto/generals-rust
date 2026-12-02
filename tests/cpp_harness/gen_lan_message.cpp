// Local oracle for the LAN lobby wire layout (docs/CLIENT_ARCHITECTURE_PLAN.md slice N4,
// `crates/zh_net/src/lan/message.rs`): the packed `LANMessage` of `LANAPI.h`.
//
// It records `sizeof(LANMessage)`, the offset of every member of the union, and for each seed a
// zeroed message of one kind filled field by field through the reference struct, hashed over its
// `sizeof` bytes. The Rust test builds the same messages through its accessors and compares the
// hashes. Only the struct is used from the reference; nothing of `LANAPI` is run.
//
//   argv[1]: output JSON (default docs/golden_vectors/LanLobby.json). argv[2]: seed count.
//   Build: python3 scripts/build_oracle.py tests/cpp_harness/gen_lan_message.cpp -o <bin>
//   The generator below is mirrored by crates/zh_net/tests/golden_lan_lobby.rs; keep the order of
//   the random draws identical in both.
#define private public
#define protected public
#include "oracle_common.h"

#include <cstddef>
#include <cstring>

#include "GameNetwork/LANAPI.h"

ORACLE_DEFINE_LINK_GLOBALS("gen_lan_message")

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

static uint64_t fnv(const unsigned char* p, size_t n) {
    uint64_t h = 0xcbf29ce484222325ull;
    for (size_t i = 0; i < n; ++i) {
        h ^= p[i];
        h *= 0x100000001b3ull;
    }
    return h;
}

// A wide string of 0..cap characters, none zero; the field is zeroed beforehand.
static void fillWide(Rng& r, WideCharWindows* dst, unsigned cap) {
    unsigned len = r.below(cap + 1);
    for (unsigned i = 0; i < len; ++i) dst[i] = (WideCharWindows)(1 + r.below(0xD000));
}

static void fillChars(Rng& r, char* dst, unsigned cap) {
    unsigned len = r.below(cap + 1);
    for (unsigned i = 0; i < len; ++i) dst[i] = (char)('a' + r.below(26));
}

static void fillMessage(LANMessage& m, int type, Rng& r) {
    memset(&m, 0, sizeof(m));
    m.messageType = (LANMessage::Type)type;
    fillWide(r, m.name, g_lanPlayerNameLength);
    m.userName[0] = (char)('a' + r.below(26));
    m.hostName[0] = (char)('a' + r.below(26));
    switch (type) {
    case LANMessage::MSG_GAME_START_TIMER:
        m.StartTimer.seconds = (Int)r.next();
        break;
    case LANMessage::MSG_REQUEST_GAME_LEAVE:
    case LANMessage::MSG_REQUEST_GAME_INFO:
        m.PlayerInfo.ip = r.next();
        fillWide(r, m.PlayerInfo.playerName, g_lanPlayerNameLength);
        break;
    case LANMessage::MSG_GAME_ANNOUNCE:
        fillWide(r, m.GameInfo.gameName, g_lanGameNameLength);
        m.GameInfo.inProgress = r.below(2) != 0;
        fillChars(r, m.GameInfo.options, m_lanMaxOptionsLength);
        m.GameInfo.isDirectConnect = r.below(2) != 0;
        break;
    case LANMessage::MSG_REQUEST_JOIN:
        m.GameToJoin.gameIP = r.next();
        m.GameToJoin.exeCRC = r.next();
        m.GameToJoin.iniCRC = r.next();
        fillChars(r, m.GameToJoin.serial, g_maxSerialLength - 1);
        break;
    case LANMessage::MSG_JOIN_ACCEPT:
        fillWide(r, m.GameJoined.gameName, g_lanGameNameLength);
        m.GameJoined.gameIP = r.next();
        m.GameJoined.playerIP = r.next();
        m.GameJoined.slotPosition = (Int)r.below(8);
        break;
    case LANMessage::MSG_JOIN_DENY:
        fillWide(r, m.GameNotJoined.gameName, g_lanGameNameLength);
        m.GameNotJoined.gameIP = r.next();
        m.GameNotJoined.playerIP = r.next();
        m.GameNotJoined.reason = (LANAPIInterface::ReturnType)r.below(11);
        break;
    case LANMessage::MSG_SET_ACCEPT:
        fillWide(r, m.Accept.gameName, g_lanGameNameLength);
        m.Accept.isAccepted = r.below(2) != 0;
        break;
    case LANMessage::MSG_MAP_AVAILABILITY:
        fillWide(r, m.MapStatus.gameName, g_lanGameNameLength);
        m.MapStatus.mapCRC = r.next();
        m.MapStatus.hasMap = r.below(2) != 0;
        break;
    case LANMessage::MSG_CHAT:
        fillWide(r, m.Chat.gameName, g_lanGameNameLength);
        m.Chat.chatType = (LANAPIInterface::ChatType)r.below(3);
        fillWide(r, m.Chat.message, g_lanMaxChatLength);
        break;
    case LANMessage::MSG_GAME_OPTIONS:
        fillChars(r, m.GameOptions.options, m_lanMaxOptionsLength);
        break;
    default:
        break;  // locations, lobby announce, lobby leave, game start, inactive: no body
    }
}

int main(int argc, char** argv) {
    const char* out_path = argc > 1 ? argv[1] : "docs/golden_vectors/LanLobby.json";
    int seeds = argc > 2 ? atoi(argv[2]) : 800;
    oracle::init_memory();
    FILE* f = fopen(out_path, "w");
    if (!f) return 2;
    fprintf(f, "{\n\"packet\": \"LanLobby\",\n\"bool_size\": %d,\n\"enum_size\": %d,\n\"seeds\": %d,\n",
            (int)sizeof(Bool), (int)sizeof(LANMessage::Type), seeds);
    fprintf(f, "\"sizeof_lan_message\": %d,\n\"max_lanapi_packet_size\": %d,\n\"max_options_length\": %d,\n",
            (int)sizeof(LANMessage), (int)MAX_LANAPI_PACKET_SIZE, (int)m_lanMaxOptionsLength);
    fprintf(f, "\"offsets\": {\"name\": %d, \"userName\": %d, \"hostName\": %d, \"body\": %d, "
               "\"gameInfo_inProgress\": %d, \"gameInfo_options\": %d, \"gameInfo_isDirectConnect\": %d, "
               "\"playerInfo_playerName\": %d, \"gameToJoin_serial\": %d, \"gameJoined_slot\": %d, "
               "\"accept_flag\": %d, \"mapStatus_hasMap\": %d, \"chat_message\": %d, \"gameOptions_options\": %d},\n",
            (int)offsetof(LANMessage, name), (int)offsetof(LANMessage, userName),
            (int)offsetof(LANMessage, hostName), (int)offsetof(LANMessage, StartTimer),
            (int)offsetof(LANMessage, GameInfo.inProgress), (int)offsetof(LANMessage, GameInfo.options),
            (int)offsetof(LANMessage, GameInfo.isDirectConnect), (int)offsetof(LANMessage, PlayerInfo.playerName),
            (int)offsetof(LANMessage, GameToJoin.serial), (int)offsetof(LANMessage, GameJoined.slotPosition),
            (int)offsetof(LANMessage, Accept.isAccepted), (int)offsetof(LANMessage, MapStatus.hasMap),
            (int)offsetof(LANMessage, Chat.message), (int)offsetof(LANMessage, GameOptions.options));
    fprintf(f, "\"vectors\": [\n");
    for (int seed = 0; seed < seeds; ++seed) {
        Rng r;
        r.seed(seed);
        int type = (int)r.below(16);
        LANMessage m;
        fillMessage(m, type, r);
        fprintf(f, "{\"seed\": %d, \"type\": %d, \"hash\": \"%016llx\"}%s\n", seed, type,
                (unsigned long long)fnv((const unsigned char*)&m, sizeof(m)), seed + 1 < seeds ? "," : "");
    }
    fprintf(f, "]\n}\n");
    fclose(f);
    return 0;
}
