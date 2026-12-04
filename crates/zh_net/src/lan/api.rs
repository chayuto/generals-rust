//! `LANAPI` (`LANAPI.cpp`, `LANAPIhandlers.cpp`, `LANAPICallbacks.cpp`): the LAN lobby.
//!
//! A [`LanApi`] finds games, joins them, hosts them and starts them, over a [`NetTransport`]
//! on the lobby port. Time is a parameter: [`LanApi::update`] sets the clock the request
//! functions read, as `timeGetTime` does for the reference. The reference's `On*` callbacks
//! split in two here: what they do to the game (accept a slot change, open the slot of a
//! player who left) is ported, and what they show on screen becomes a [`LanEvent`] the caller
//! drains with [`LanApi::take_events`].
//!
//! The reference has no host migration: when the host leaves, `OnHostLeave` pops the lobby
//! menu and every player goes back to the lobby.
//!
//! Reference: `Core/GameEngine/Source/GameNetwork/LANAPI*.cpp`.
//! Tests: `crates/zh_net/tests/lan_lobby_sim.rs` (in-memory network),
//! `crates/zh_net/tests/golden_lan_lobby.rs` (C++ layout).

use zh_common::crc::Crc;
use zh_common::io::recorder::{slot_state, MAX_SLOTS};

use super::game_info::{
    cmp_no_case, eq_no_case, is_local_host_address, new_slot, set_player_template, wstr,
    LanGameInfo, LanRules, LocalWho, SlotExtra, WStr, LAN_GAME_NAME_LENGTH,
    NETWORK_BASE_PORT_NUMBER, PLAYERTEMPLATE_OBSERVER,
};
use super::message::{ChatType, LanMessage, LanReturn, MessageType};
use crate::config::NetConfig;
use crate::connection::User;
use crate::connection_manager::ConnectionManager;
use crate::net_transport::NetTransport;
use crate::network::Network;
use crate::packet::CommandIdGenerator;

/// `lobbyPort`: the UDP port of all LANAPI traffic.
pub const LOBBY_PORT: u16 = 8086;
/// `s_resendDelta`: how often a lobby announces itself, in milliseconds.
pub const RESEND_DELTA: u32 = 10 * 1000;
/// `LANAPIUpdateDelay`.
const UPDATE_DELAY: u32 = 200;
/// `INADDR_BROADCAST`.
pub const BROADCAST_ADDR: u32 = 0xFFFF_FFFF;

/// `LANAPI::PendingActionType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingAction {
    None,
    Join,
    JoinDirectConnect,
    Leave,
}

/// `LANPlayer`: someone in the lobby.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LanPlayer {
    pub ip: u32,
    pub name: WStr,
    pub login: Vec<u8>,
    pub host: Vec<u8>,
    pub last_heard: u32,
}

/// What the reference's `On*` callbacks show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanEvent {
    GameList,
    PlayerList,
    NameChange {
        ip: u32,
        name: WStr,
    },
    GameCreate(LanReturn),
    GameJoin {
        ret: LanReturn,
        game: Option<WStr>,
    },
    PlayerJoin {
        slot: usize,
        name: WStr,
    },
    HostLeave,
    PlayerLeave(WStr),
    Accept {
        ip: u32,
        status: bool,
    },
    HasMap {
        ip: u32,
        status: bool,
    },
    Chat {
        player: WStr,
        ip: u32,
        message: WStr,
        kind: ChatType,
    },
    GameStart,
    GameStartTimer(i32),
    /// `lanUpdateSlotList`.
    SlotListChanged,
    /// `updateGameOptions`.
    OptionsChanged,
    /// `LANEnableStartButton`.
    StartButton(bool),
}

/// The hand-off to the lockstep layer, built when a game starts (`OnGameStart`).
#[derive(Debug, Clone)]
pub struct LanGameStart {
    /// The game as every peer sees it at the start: open slots closed, in progress.
    pub game: LanGameInfo,
    /// `Network::parseUserList`: the human slots, by slot number.
    pub users: Vec<Option<User>>,
    pub local_slot: usize,
    /// `InitRandom( m_currentGame->getSeed() )`.
    pub seed: i32,
    pub local_ip: u32,
    pub map: Vec<u8>,
}

impl LanGameStart {
    /// `NetworkInterface::createNetwork`, `setLocalAddress`, `parseUserList`: the session over
    /// `transport`, which must be bound to the game port (`NETWORK_BASE_PORT_NUMBER`).
    pub fn into_network(
        &self,
        cfg: NetConfig,
        transport: Box<dyn NetTransport>,
    ) -> Option<Network> {
        let mut cm = ConnectionManager::new(cfg.clone(), CommandIdGenerator::new(0));
        cm.attach_transport(transport);
        cm.set_local_address(self.local_ip, NETWORK_BASE_PORT_NUMBER);
        if !cm.parse_user_list(&self.users, self.local_slot) {
            return None;
        }
        let mut net = Network::new(cfg, cm);
        net.start_game();
        Some(net)
    }
}

/// The lobby.
pub struct LanApi {
    transport: Box<dyn NetTransport>,
    rules: Box<dyn LanRules>,
    now: u32,
    last_update: u32,
    last_resend_time: u32,
    pending_action: PendingAction,
    expiration: u32,
    action_timeout: u32,
    direct_connect_remote_ip: u32,
    game_start_time: u32,
    game_start_seconds: i32,
    name: WStr,
    user_name: Vec<u8>,
    host_name: Vec<u8>,
    local_ip: u32,
    broadcast_addr: u32,
    subnet_broadcasts: Vec<u32>,
    /// The broadcast address of every active subnet, for the discovery messages.
    discovery_broadcasts: Vec<u32>,
    /// The machine's own interface addresses (`LANInterfaceDevice::isLocalHostAddress`).
    own_addresses: Vec<u32>,
    in_lobby: bool,
    is_in_lan_menu: bool,
    lobby_players: Vec<LanPlayer>,
    games: Vec<LanGameInfo>,
    /// The name of the game we are in; `None` in the lobby.
    current: Option<WStr>,
    /// `LANPreferences`: what a joiner asks for, and the map a host starts on.
    pub preferred_faction: i32,
    pub preferred_color: i32,
    pub preferred_map: Vec<u8>,
    events: Vec<LanEvent>,
    started: Option<LanGameStart>,
}

impl LanApi {
    /// `LANAPI::LANAPI`, `init` and `SetLocalIP`.
    pub fn new(
        transport: Box<dyn NetTransport>,
        rules: Box<dyn LanRules>,
        local_ip: u32,
    ) -> LanApi {
        LanApi {
            transport,
            rules,
            now: 0,
            last_update: 0,
            last_resend_time: 0,
            pending_action: PendingAction::None,
            expiration: 0,
            action_timeout: 5000,
            direct_connect_remote_ip: 0,
            game_start_time: 0,
            game_start_seconds: 0,
            name: Vec::new(),
            user_name: Vec::new(),
            host_name: Vec::new(),
            local_ip,
            broadcast_addr: BROADCAST_ADDR,
            subnet_broadcasts: Vec::new(),
            discovery_broadcasts: Vec::new(),
            own_addresses: Vec::new(),
            in_lobby: true,
            is_in_lan_menu: true,
            lobby_players: Vec::new(),
            games: Vec::new(),
            current: None,
            preferred_faction: -1,
            preferred_color: -1,
            preferred_map: b"NOMAP".to_vec(),
            events: Vec::new(),
            started: None,
        }
    }

    /// `LANAPI::init`: what the lobby menu runs when it opens. We are in the lobby, with no game
    /// and no action pending. Games already heard of stay in the list.
    pub fn init(&mut self) {
        self.game_start_time = 0;
        self.game_start_seconds = 0;
        self.pending_action = PendingAction::None;
        self.expiration = 0;
        self.in_lobby = true;
        self.is_in_lan_menu = true;
        self.current = None;
        self.direct_connect_remote_ip = 0;
    }

    /// The broadcast addresses of the machine's subnets (`getSubnetBroadcastAddresses`). With
    /// none, everything goes to `INADDR_BROADCAST`.
    pub fn set_subnet_broadcasts(&mut self, addrs: Vec<u32>) {
        self.subnet_broadcasts = addrs;
    }

    /// The broadcast address of every active subnet: where `MSG_REQUEST_LOCATIONS`,
    /// `MSG_GAME_ANNOUNCE` and `MSG_LOBBY_ANNOUNCE` go (`getSubnetBroadcastAddresses( 0, ... )`).
    pub fn set_discovery_broadcasts(&mut self, addrs: Vec<u32>) {
        self.discovery_broadcasts = addrs;
    }

    /// The addresses of this machine's interfaces. A packet from one of them is the machine's
    /// own (a broadcast comes back, and a second interface's copy of it too).
    pub fn set_own_addresses(&mut self, addrs: Vec<u32>) {
        self.own_addresses = addrs;
    }

    /// `LANInterfaceDevice::isLocalHostAddress`: the loopback network or an address of one of
    /// this machine's interfaces.
    fn is_local_host_address(&self, ip: u32) -> bool {
        is_local_host_address(ip) || (ip != 0 && self.own_addresses.contains(&ip))
    }

    pub fn set_user_host_names(&mut self, user: &[u8], host: &[u8]) {
        self.user_name = user.to_vec();
        self.host_name = host.to_vec();
    }

    pub fn set_now(&mut self, now: u32) {
        self.now = now;
    }

    pub fn now(&self) -> u32 {
        self.now
    }

    pub fn local_ip(&self) -> u32 {
        self.local_ip
    }

    pub fn my_name(&self) -> &WStr {
        &self.name
    }

    pub fn in_lobby(&self) -> bool {
        self.in_lobby
    }

    pub fn pending_action(&self) -> PendingAction {
        self.pending_action
    }

    pub fn games(&self) -> &[LanGameInfo] {
        &self.games
    }

    pub fn lobby_players(&self) -> &[LanPlayer] {
        &self.lobby_players
    }

    pub fn take_events(&mut self) -> Vec<LanEvent> {
        std::mem::take(&mut self.events)
    }

    /// The hand-off a started game leaves, once.
    pub fn take_game_start(&mut self) -> Option<LanGameStart> {
        self.started.take()
    }

    fn who(&self) -> LocalWho {
        LocalWho {
            ip: self.local_ip,
            name: self.name.clone(),
        }
    }

    fn game_index(&self, name: &[u32]) -> Option<usize> {
        self.games.iter().position(|g| g.name == name)
    }

    fn cur_index(&self) -> Option<usize> {
        self.current.as_ref().and_then(|n| self.game_index(n))
    }

    /// `GetMyGame`.
    pub fn my_game(&self) -> Option<&LanGameInfo> {
        self.cur_index().map(|i| &self.games[i])
    }

    pub fn my_game_mut(&mut self) -> Option<&mut LanGameInfo> {
        let i = self.cur_index()?;
        Some(&mut self.games[i])
    }

    /// `LANAPI::AmIHost`.
    pub fn am_i_host(&self) -> bool {
        self.my_game()
            .is_some_and(|g| g.ip(0) == self.local_ip || self.is_local_host_address(g.ip(0)))
    }

    /// `LookupGame`.
    pub fn lookup_game(&self, name: &[u32]) -> Option<&LanGameInfo> {
        self.game_index(name).map(|i| &self.games[i])
    }

    /// `LookupGameByListOffset`.
    pub fn lookup_game_by_list_offset(&self, offset: i32) -> Option<&LanGameInfo> {
        usize::try_from(offset).ok().and_then(|i| self.games.get(i))
    }

    /// `LookupGameByHost`: the most recently heard of that host's games.
    pub fn lookup_game_by_host(&self, host_ip: u32) -> Option<&LanGameInfo> {
        let mut last: Option<&LanGameInfo> = None;
        let mut last_heard = 0;
        for g in &self.games {
            if g.host_ip() == host_ip && g.last_heard >= last_heard {
                last = Some(g);
                last_heard = g.last_heard;
            }
        }
        last
    }

    /// `LookupPlayer`.
    pub fn lookup_player(&self, ip: u32) -> Option<&LanPlayer> {
        self.lobby_players.iter().find(|p| p.ip == ip)
    }

    // ---- lists ----

    /// `addGame`, with its odd walk: the name has to sort below the head to go first, and
    /// otherwise the walk stops at the first entry that is not above it.
    fn add_game(&mut self, game: LanGameInfo) {
        if self.games.is_empty() {
            self.games.push(game);
            return;
        }
        if cmp_no_case(&game.name, &self.games[0].name).is_lt() {
            self.games.insert(0, game);
            return;
        }
        let mut at = 0;
        while at + 1 < self.games.len() && cmp_no_case(&self.games[at + 1].name, &game.name).is_gt()
        {
            at += 1;
        }
        self.games.insert(at + 1, game);
    }

    fn remove_game(&mut self, name: &[u32]) {
        if let Some(i) = self.game_index(name) {
            self.games.remove(i);
        }
    }

    /// `addPlayer`, with the same walk.
    fn add_player(&mut self, player: LanPlayer) {
        if self.lobby_players.is_empty() {
            self.lobby_players.push(player);
            return;
        }
        if cmp_no_case(&player.name, &self.lobby_players[0].name).is_lt() {
            self.lobby_players.insert(0, player);
            return;
        }
        let mut at = 0;
        while at + 1 < self.lobby_players.len()
            && cmp_no_case(&self.lobby_players[at + 1].name, &player.name).is_gt()
        {
            at += 1;
        }
        self.lobby_players.insert(at + 1, player);
    }

    fn remove_player(&mut self, ip: u32) {
        self.lobby_players.retain(|p| p.ip != ip);
    }

    /// The "look the player up, take it out of the list, fill it, put it back" the handlers share.
    fn record_player(&mut self, ip: u32, name: WStr, login: Vec<u8>, host: Vec<u8>) {
        self.remove_player(ip);
        let now = self.now;
        self.add_player(LanPlayer {
            ip,
            name: name.clone(),
            login,
            host,
            last_heard: now,
        });
        self.events.push(LanEvent::NameChange { ip, name });
        self.on_player_list();
    }

    // ---- sending ----

    /// `fillInLANMessage`.
    pub fn fill_in_lan_message(&self, msg: &mut LanMessage) {
        msg.set_player_name(&self.name);
        msg.set_login_host(&self.user_name, &self.host_name);
    }

    fn new_message(&self, kind: MessageType) -> LanMessage {
        let mut m = LanMessage::new(kind);
        self.fill_in_lan_message(&mut m);
        m
    }

    /// `m_transport->update()`.
    fn pump_transport(&mut self) {
        self.transport.do_recv();
        self.transport.do_send(self.now);
    }

    /// `LANAPI::sendMessage`: a direct send when `ip` is set, then the fan-out to the game's
    /// players or the broadcast.
    fn send_message(&mut self, msg: &LanMessage, ip: u32) {
        let bytes = msg.to_bytes();
        if ip != 0 {
            self.transport.queue_send(ip, LOBBY_PORT, &bytes);
        }
        let kind = msg.kind();
        let fanout_kind = matches!(
            kind,
            Some(
                MessageType::GameOptions
                    | MessageType::GameStart
                    | MessageType::GameStartTimer
                    | MessageType::RequestGameLeave
                    | MessageType::SetAccept
                    | MessageType::MapAvailability
                    | MessageType::Chat
                    | MessageType::Inactive
            )
        );
        let who = self.who();
        let directed = self
            .my_game()
            .map(|g| {
                if g.is_direct_connect || (!self.in_lobby && fanout_kind) {
                    let local = g.local_slot_num(&who);
                    Some(
                        (0..MAX_SLOTS)
                            .filter(|&i| i as i32 != local && g.opts.slots[i].is_human())
                            .map(|i| g.opts.slots[i].ip)
                            .collect::<Vec<u32>>(),
                    )
                } else {
                    None
                }
            })
            .unwrap_or(None);
        if let Some(targets) = directed {
            for t in &targets {
                self.transport.queue_send(*t, LOBBY_PORT, &bytes);
            }
            if targets.is_empty() {
                self.transport
                    .queue_send(self.broadcast_addr, LOBBY_PORT, &bytes);
            }
        } else {
            // `broadcastFilterIP`: the subnet of this machine's address, or every active subnet
            // for the messages that find games and players.
            let discovery = matches!(
                kind,
                Some(
                    MessageType::RequestLocations
                        | MessageType::GameAnnounce
                        | MessageType::LobbyAnnounce
                )
            );
            let list = if discovery && !self.discovery_broadcasts.is_empty() {
                self.discovery_broadcasts.clone()
            } else {
                self.subnet_broadcasts.clone()
            };
            if list.is_empty() {
                self.transport
                    .queue_send(self.broadcast_addr, LOBBY_PORT, &bytes);
            }
            for dst in list {
                self.transport.queue_send(dst, LOBBY_PORT, &bytes);
            }
        }
    }

    // ---- requests ----

    /// `RequestLocations`.
    pub fn request_locations(&mut self) {
        let msg = self.new_message(MessageType::RequestLocations);
        self.send_message(&msg, 0);
    }

    /// `RequestSetName`: announces ourselves to the lobby.
    pub fn request_set_name(&mut self, new_name: &[u32]) {
        let mut name = new_name.to_vec();
        while name.first() == Some(&32) {
            name.remove(0);
        }
        while name.last() == Some(&32) {
            name.pop();
        }
        if self.pending_action != PendingAction::None {
            self.events.push(LanEvent::NameChange {
                ip: self.local_ip,
                name,
            });
            self.on_player_list();
            return;
        }
        self.last_resend_time = self.now;
        if self.in_lobby {
            self.name = name;
            let msg = self.new_message(MessageType::LobbyAnnounce);
            self.send_message(&msg, 0);
            let (ip, name) = (self.local_ip, self.name.clone());
            self.record_player(ip, name, self.user_name.clone(), self.host_name.clone());
        }
    }

    /// `RequestGameCreate`.
    pub fn request_game_create(&mut self, game_name: &[u32], is_direct_connect: bool) {
        if (!self.in_lobby || self.current.is_some()) && !is_direct_connect {
            self.events.push(LanEvent::GameCreate(LanReturn::Busy));
            return;
        }
        if self.pending_action != PendingAction::None {
            self.events.push(LanEvent::GameCreate(LanReturn::Busy));
            return;
        }
        self.in_lobby = false;
        let seed = self.now as i32;
        let mut game = LanGameInfo::new(&*self.rules, seed);
        game.enter_game(&*self.rules, seed);
        let mut name = wstr(&format!("{:08X}{:08X}", self.local_ip, seed as u32));
        name.extend_from_slice(if game_name.is_empty() {
            &self.name
        } else {
            game_name
        });
        name.truncate(LAN_GAME_NAME_LENGTH);
        game.name = name.clone();
        let mut slot = new_slot(slot_state::PLAYER, self.name.clone(), self.local_ip);
        slot.port = NETWORK_BASE_PORT_NUMBER;
        game.set_slot(0, slot);
        game.extras[0] = SlotExtra {
            login: self.user_name.clone(),
            host: self.host_name.clone(),
            serial: Vec::new(),
            last_heard: 0,
        };
        let who = self.who();
        let map = self.preferred_map.clone();
        game.set_map(&map, &who, &*self.rules);
        game.is_direct_connect = is_direct_connect;
        game.last_heard = self.now;
        self.current = Some(name);
        self.add_game(game);
        self.on_game_create(LanReturn::Ok);
    }

    /// `RequestGameJoin`. `game` names a game of the list; `ip` is a direct address or 0.
    pub fn request_game_join(&mut self, game: Option<&[u32]>, ip: u32) {
        if self.pending_action != PendingAction::None
            && self.pending_action != PendingAction::JoinDirectConnect
        {
            self.on_game_join(LanReturn::Busy, None);
            return;
        }
        let Some(idx) = game.and_then(|n| self.game_index(n)) else {
            self.on_game_join(LanReturn::GameGone, None);
            return;
        };
        let mut msg = self.new_message(MessageType::RequestJoin);
        msg.set_game_to_join(self.games[idx].ip(0), 0, 0, &[]);
        self.send_message(&msg, ip);
        self.pending_action = PendingAction::Join;
        self.expiration = self.now.wrapping_add(self.action_timeout);
    }

    /// `RequestGameJoinDirectConnect`.
    pub fn request_game_join_direct_connect(&mut self, ip: u32) {
        if self.pending_action != PendingAction::None {
            self.on_game_join(LanReturn::Busy, None);
            return;
        }
        if ip == 0 {
            self.on_game_join(LanReturn::GameGone, None);
            return;
        }
        self.direct_connect_remote_ip = ip;
        let mut msg = self.new_message(MessageType::RequestGameInfo);
        msg.set_player_info(self.local_ip, &self.name);
        self.send_message(&msg, ip);
        self.pending_action = PendingAction::JoinDirectConnect;
        self.expiration = self.now.wrapping_add(self.action_timeout);
    }

    /// `RequestGameLeave`.
    pub fn request_game_leave(&mut self) {
        let mut msg = self.new_message(MessageType::RequestGameLeave);
        msg.set_player_info(0, &self.name);
        self.send_message(&msg, 0);
        self.pump_transport();
        if self.am_i_host() {
            let name = self.name.clone();
            self.on_player_leave(&name);
            if let Some(cur) = self.current.take() {
                self.remove_game(&cur);
            }
            self.in_lobby = true;
        } else {
            self.pending_action = PendingAction::Leave;
            self.expiration = self.now.wrapping_add(self.action_timeout);
        }
    }

    /// `RequestGameAnnounce`.
    pub fn request_game_announce(&mut self) {
        let Some(g) = self.my_game() else { return };
        if g.is_direct_connect {
            return;
        }
        if self.am_i_host() {
            let opts = g.to_options_string(&*self.rules);
            if opts.is_empty() {
                return;
            }
            let mut reply = self.new_message(MessageType::GameAnnounce);
            let g = self.my_game().expect("game checked above");
            reply.set_game_info(&g.name, g.in_progress, &opts, g.is_direct_connect);
            self.send_message(&reply, 0);
        }
    }

    /// `RequestAccept`.
    pub fn request_accept(&mut self) {
        if self.in_lobby {
            return;
        }
        let Some(g) = self.my_game() else { return };
        let mut msg = self.new_message(MessageType::SetAccept);
        msg.set_accept(&g.name, true);
        self.send_message(&msg, 0);
    }

    /// The CRC of the portable name of the map, as `MAP_AVAILABILITY` carries it.
    fn map_name_crc(&self, map: &[u8]) -> u32 {
        let portable = self.rules.portable_map_path(map);
        let mut crc = Crc::new();
        crc.compute_crc(&portable, portable.len() as i32);
        crc.get()
    }

    /// `RequestHasMap`.
    pub fn request_has_map(&mut self) {
        if self.in_lobby {
            return;
        }
        let who = self.who();
        let Some(g) = self.my_game() else { return };
        let local = g.local_slot_num(&who);
        if local < 0 {
            return;
        }
        let has_map = g.opts.slots[local as usize].has_map;
        let crc = self.map_name_crc(&g.opts.map);
        let name = g.name.clone();
        let mut msg = self.new_message(MessageType::MapAvailability);
        msg.set_map_status(&name, crc, has_map);
        self.send_message(&msg, 0);
        if !has_map {
            let text = wstr("You do not have the map for this game.");
            self.events.push(LanEvent::Chat {
                player: wstr("SYSTEM"),
                ip: self.local_ip,
                message: text,
                kind: ChatType::System,
            });
        }
    }

    /// `RequestChat`.
    pub fn request_chat(&mut self, message: &[u32], kind: ChatType) {
        let game_name = self.my_game().map(|g| g.name.clone()).unwrap_or_default();
        let mut msg = self.new_message(MessageType::Chat);
        msg.set_chat(&game_name, kind, message);
        self.send_message(&msg, 0);
        let (name, ip) = (self.name.clone(), self.local_ip);
        self.on_chat(name, ip, message.to_vec(), kind);
    }

    /// `RequestPlayerChat`: `/me` is an emote.
    pub fn request_player_chat(&mut self, message: &[u32]) {
        let me = wstr("/me ");
        if message.len() >= 4
            && message[..4].iter().zip(&me).all(|(&a, &b)| {
                a == b || char::from_u32(a).map(|c| c.to_ascii_lowercase()) == char::from_u32(b)
            })
        {
            self.request_chat(&message[4..], ChatType::Emote);
            return;
        }
        self.request_chat(message, ChatType::Normal);
    }

    /// `RequestGameStart`.
    pub fn request_game_start(&mut self) {
        if self.in_lobby || !self.am_i_host() {
            return;
        }
        let msg = self.new_message(MessageType::GameStart);
        self.send_message(&msg, 0);
        self.pump_transport();
        self.on_game_start();
    }

    /// `ResetGameStartTimer`.
    pub fn reset_game_start_timer(&mut self) {
        self.game_start_time = 0;
        self.game_start_seconds = 0;
    }

    /// `RequestGameStartTimer`.
    pub fn request_game_start_timer(&mut self, seconds: i32) {
        if self.in_lobby || !self.am_i_host() {
            return;
        }
        self.game_start_time = self.now.wrapping_add(1000);
        self.game_start_seconds = if seconds != 0 { seconds - 1 } else { 0 };
        let mut msg = self.new_message(MessageType::GameStartTimer);
        msg.set_start_timer_seconds(seconds);
        self.send_message(&msg, 0);
        self.pump_transport();
        self.on_game_start_timer(seconds);
    }

    /// `RequestGameOptions`.
    pub fn request_game_options(&mut self, options: &[u8], _is_public: bool, ip: u32) {
        if self.current.is_none() || options.is_empty() {
            return;
        }
        let mut msg = self.new_message(MessageType::GameOptions);
        msg.set_game_options(options);
        self.send_message(&msg, ip);
        let Some(g) = self.my_game() else { return };
        if let Some(player) = (0..MAX_SLOTS).find(|&p| g.ip(p) == self.local_ip) {
            let sent = msg.game_options();
            self.on_game_options(self.local_ip, player, &sent);
        }
    }

    /// `RequestLobbyLeave`.
    pub fn request_lobby_leave(&mut self, forced: bool) {
        let msg = self.new_message(MessageType::RequestLobbyLeave);
        self.send_message(&msg, 0);
        if forced {
            self.pump_transport();
        }
    }

    /// `setIsActive`: leaving the window unaccepts us at the host.
    pub fn set_is_active(&mut self, active: bool) {
        if !active && !self.in_lobby && self.current.is_some() {
            let msg = self.new_message(MessageType::Inactive);
            self.send_message(&msg, 0);
        }
    }

    /// `GenerateGameOptionsString`: the options string of our game when we host it.
    pub fn generate_game_options_string(&self) -> Vec<u8> {
        match self.my_game() {
            Some(g) if self.am_i_host() => g.to_options_string(&*self.rules),
            _ => Vec::new(),
        }
    }

    // ---- what the host's menu does to its own game ----

    /// The menu changes a slot (open, close, an AI, a player) and tells everyone, as
    /// `LanGameOptionsMenu` does: the slot is set, nobody stays accepted, the options go out.
    pub fn host_set_slot(&mut self, index: usize, state: i32) {
        if !self.am_i_host() || index == 0 || index >= MAX_SLOTS {
            return;
        }
        if let Some(g) = self.my_game_mut() {
            g.set_slot(index, new_slot(state, Vec::new(), 0));
        }
        self.host_changed_options();
    }

    /// The host picks a map (and so its CRC and size), as the menu does.
    pub fn host_set_map(&mut self, map: &[u8], crc: u32, size: u32) {
        if !self.am_i_host() {
            return;
        }
        let who = self.who();
        let rules = &*self.rules;
        let Some(i) = self
            .current
            .as_ref()
            .and_then(|n| self.games.iter().position(|g| &g.name == n))
        else {
            return;
        };
        let g = &mut self.games[i];
        g.set_map(map, &who, rules);
        g.opts.map_crc = crc;
        g.opts.map_size = size;
        g.adjust_slots_for_map(rules);
        self.host_changed_options();
    }

    /// The host changes the superweapon limit or the starting cash.
    pub fn host_set_rules(&mut self, superweapon_restriction: u16, starting_cash: u32) {
        if !self.am_i_host() {
            return;
        }
        if let Some(g) = self.my_game_mut() {
            g.opts.superweapon_restriction = superweapon_restriction;
            g.opts.starting_cash = starting_cash;
        }
        self.host_changed_options();
    }

    fn host_changed_options(&mut self) {
        self.reset_accepted();
        let opts = self.generate_game_options_string();
        self.request_game_options(&opts, true, 0);
        self.events.push(LanEvent::SlotListChanged);
    }

    /// `LANGameInfo::resetAccepted`.
    fn reset_accepted(&mut self) {
        self.reset_game_start_timer();
        let host = self.am_i_host();
        if let Some(g) = self.my_game_mut() {
            g.un_accept_all();
        }
        if host {
            self.events.push(LanEvent::StartButton(true));
        }
    }

    /// A joiner asks the host for a change of its own slot: `Color=3`, `PlayerTemplate=2`,
    /// `StartPos=1`, `Team=0` or `NAT=1`.
    pub fn request_slot_value(&mut self, key: &str, value: i32) {
        let text = format!("{key}={value}");
        self.request_game_options(text.as_bytes(), true, 0);
    }

    // ---- the update loop ----

    /// `LANAPI::update`: reads what arrived, re-announces, drops what went quiet and ends the
    /// actions that ran out of time.
    pub fn update(&mut self, now: u32) {
        self.now = now;
        if now > self.last_update.wrapping_add(UPDATE_DELAY) {
            self.last_update = now;
        } else {
            return;
        }
        self.pump_transport();
        while let Some(m) = self.transport.take_incoming() {
            let sender = m.addr;
            if sender == self.local_ip || self.is_local_host_address(sender) {
                continue;
            }
            let Some(msg) = LanMessage::from_bytes(&m.data) else {
                continue;
            };
            match msg.kind() {
                Some(MessageType::RequestLocations) => self.handle_request_locations(&msg, sender),
                Some(MessageType::GameAnnounce) => self.handle_game_announce(&msg, sender),
                Some(MessageType::LobbyAnnounce) => self.handle_lobby_announce(&msg, sender),
                Some(MessageType::RequestGameInfo) => self.handle_request_game_info(sender),
                Some(MessageType::RequestJoin) => self.handle_request_join(&msg, sender),
                Some(MessageType::JoinAccept) => self.handle_join_accept(&msg, sender),
                Some(MessageType::JoinDeny) => self.handle_join_deny(&msg),
                Some(MessageType::RequestGameLeave) => self.handle_request_game_leave(&msg, sender),
                Some(MessageType::RequestLobbyLeave) => self.handle_request_lobby_leave(sender),
                Some(MessageType::SetAccept) => self.handle_set_accept(&msg, sender),
                Some(MessageType::MapAvailability) => self.handle_has_map(&msg, sender),
                Some(MessageType::Chat) => self.handle_chat(&msg, sender),
                Some(MessageType::GameStart) => self.handle_game_start(sender),
                Some(MessageType::GameStartTimer) => self.handle_game_start_timer(&msg, sender),
                Some(MessageType::GameOptions) => self.handle_game_options(&msg, sender),
                Some(MessageType::Inactive) => self.handle_inactive(&msg, sender),
                None => {}
            }
        }

        if now > RESEND_DELTA.wrapping_add(self.last_resend_time) {
            self.last_resend_time = now;
            if self.in_lobby {
                let name = self.name.clone();
                self.request_set_name(&name);
            } else if self.my_game().is_some_and(|g| !g.in_progress) {
                if self.am_i_host() {
                    let opts = self.generate_game_options_string();
                    self.request_game_options(&opts, true, 0);
                    self.request_game_announce();
                } else {
                    self.request_game_options(b"HELLO", false, 0);
                }
            } else if self.my_game().is_some() {
                self.request_game_announce();
            }
        }

        let mut player_list_changed = false;
        let mut game_list_changed = false;
        let before = self.lobby_players.len();
        self.lobby_players
            .retain(|p| p.last_heard.wrapping_add(RESEND_DELTA * 2) >= now);
        player_list_changed |= self.lobby_players.len() != before;
        let current = self.current.clone();
        let before = self.games.len();
        self.games.retain(|g| {
            Some(&g.name) == current.as_ref() || g.last_heard.wrapping_add(RESEND_DELTA * 2) >= now
        });
        game_list_changed |= self.games.len() != before;

        if self.my_game().is_some_and(|g| !g.in_progress) {
            let host_ip0 = self.my_game().map_or(0, |g| g.ip(0));
            if !self.am_i_host()
                && self
                    .my_game()
                    .is_some_and(|g| g.last_heard.wrapping_add(RESEND_DELTA * 16) < now)
            {
                let mut msg = self.new_message(MessageType::RequestGameLeave);
                let host_name = self.my_game().map(|g| g.player_name(0)).unwrap_or_default();
                msg.set_player_name(&host_name);
                self.handle_request_game_leave(&msg, host_ip0);
                self.events.push(LanEvent::Chat {
                    player: Vec::new(),
                    ip: self.local_ip,
                    message: wstr("The host is not responding."),
                    kind: ChatType::System,
                });
            } else if self.am_i_host() {
                for p in 1..MAX_SLOTS {
                    let Some(g) = self.my_game() else { break };
                    if g.ip(p) != 0 && g.player_last_heard(p).wrapping_add(RESEND_DELTA * 8) < now {
                        let (pname, pip) = (g.player_name(p), g.ip(p));
                        let mut msg = self.new_message(MessageType::RequestGameLeave);
                        msg.set_player_name(&pname);
                        self.handle_request_game_leave(&msg, pip);
                        let mut text = pname;
                        text.extend(wstr(" has dropped."));
                        self.events.push(LanEvent::Chat {
                            player: Vec::new(),
                            ip: self.local_ip,
                            message: text,
                            kind: ChatType::System,
                        });
                    }
                }
            }
        }
        if player_list_changed {
            self.on_player_list();
        }
        if game_list_changed {
            self.on_game_list();
        }

        if self.pending_action != PendingAction::None && now > self.expiration {
            match self.pending_action {
                PendingAction::Join | PendingAction::JoinDirectConnect => {
                    self.on_game_join(LanReturn::Timeout, None);
                    self.pending_action = PendingAction::None;
                    self.current = None;
                    self.in_lobby = true;
                }
                PendingAction::Leave => {
                    let name = self.name.clone();
                    self.on_player_leave(&name);
                    self.pending_action = PendingAction::None;
                    self.current = None;
                    self.in_lobby = true;
                }
                PendingAction::None => {}
            }
        }

        if self.game_start_time != 0 && self.game_start_seconds != 0 && self.game_start_time <= now
        {
            self.request_game_start_timer(self.game_start_seconds);
        } else if self.game_start_time != 0 && self.game_start_time <= now {
            self.reset_game_start_timer();
            self.request_game_start();
        }
    }

    // ---- the handlers (LANAPIhandlers.cpp) ----

    fn handle_request_locations(&mut self, msg: &LanMessage, sender: u32) {
        if self.in_lobby {
            let reply = self.new_message(MessageType::LobbyAnnounce);
            self.send_message(&reply, 0);
            self.last_resend_time = self.now;
        } else if self.am_i_host() {
            let opts = self.generate_game_options_string();
            if !opts.is_empty() {
                let mut reply = self.new_message(MessageType::GameAnnounce);
                if let Some(g) = self.my_game() {
                    reply.set_game_info(&g.name, g.in_progress, &opts, g.is_direct_connect);
                }
                self.send_message(&reply, 0);
            }
        }
        self.record_player(sender, msg.player_name(), msg.login(), msg.host());
    }

    fn handle_game_announce(&mut self, msg: &LanMessage, sender: u32) {
        if sender == self.local_ip || self.is_local_host_address(sender) {
            return;
        }
        if self.my_game().is_some_and(|g| g.in_progress) {
            return;
        }
        let direct = sender == self.direct_connect_remote_ip;
        if direct && self.current.is_some() {
            return;
        }
        let name = msg.body_game_name();
        if self.game_index(&name).is_none() {
            let mut g = LanGameInfo::new(&*self.rules, self.now as i32);
            g.name = name.clone();
            self.add_game(g);
        }
        let ok = self.parse_game_options_string(&name, &msg.game_info_options());
        if let Some(i) = self.game_index(&name) {
            self.games[i].in_progress = msg.game_info_in_progress();
            self.games[i].is_direct_connect = msg.game_info_is_direct_connect();
            self.games[i].last_heard = self.now;
        }
        if !ok {
            self.remove_game(&name);
            if direct {
                return;
            }
        } else if direct {
            let ip = self.direct_connect_remote_ip;
            self.request_game_join(Some(&name), ip);
            return;
        }
        self.on_game_list();
    }

    fn handle_lobby_announce(&mut self, msg: &LanMessage, sender: u32) {
        self.record_player(sender, msg.player_name(), msg.login(), msg.host());
    }

    fn handle_request_game_info(&mut self, sender: u32) {
        if self.my_game().is_none() || !self.am_i_host() {
            return;
        }
        let opts = self.generate_game_options_string();
        if opts.is_empty() {
            return;
        }
        let mut reply = self.new_message(MessageType::GameAnnounce);
        if let Some(g) = self.my_game() {
            reply.set_game_info(&g.name, g.in_progress, &opts, g.is_direct_connect);
        }
        self.send_message(&reply, sender);
    }

    fn handle_request_join(&mut self, msg: &LanMessage, sender: u32) {
        let game_ip = msg.game_to_join_ip();
        if game_ip != self.local_ip && !self.is_local_host_address(game_ip) {
            return;
        }
        let mut reply = self.new_message(MessageType::RequestLocations);
        let deny = |reply: &mut LanMessage, reason: LanReturn, name: &[u32], gip: u32| {
            reply.message_type = MessageType::JoinDeny as i32;
            reply.set_game_joined(name, gip, sender, reason as i32);
        };
        let joiner = msg.player_name();
        if !self.in_lobby && self.am_i_host() {
            let (in_progress, game_name) = self
                .my_game()
                .map(|g| (g.in_progress, g.name.clone()))
                .unwrap_or_default();
            if in_progress {
                deny(&mut reply, LanReturn::GameStarted, &[], game_ip);
            } else {
                let mut can_join = true;
                if invalid_player_name(&joiner) {
                    deny(&mut reply, LanReturn::DuplicateName, &[], game_ip);
                    can_join = false;
                }
                if can_join {
                    let dup = self.my_game().is_some_and(|g| {
                        g.opts
                            .slots
                            .iter()
                            .any(|s| s.is_human() && s.name == joiner)
                    });
                    if dup {
                        deny(&mut reply, LanReturn::DuplicateName, &[], game_ip);
                        can_join = false;
                    }
                }
                if can_join {
                    let open = self.my_game().and_then(|g| {
                        g.opts
                            .slots
                            .iter()
                            .position(|s| s.state == slot_state::OPEN)
                    });
                    match open {
                        Some(player) => {
                            reply.message_type = MessageType::JoinAccept as i32;
                            reply.set_game_joined(&game_name, game_ip, sender, player as i32);
                            let mut slot = new_slot(slot_state::PLAYER, joiner.clone(), sender);
                            slot.port = NETWORK_BASE_PORT_NUMBER;
                            let now = self.now;
                            let serial = msg.game_to_join_serial();
                            if let Some(g) = self.my_game_mut() {
                                g.set_slot(player, slot);
                                g.extras[player] = SlotExtra {
                                    login: Vec::new(),
                                    host: Vec::new(),
                                    serial,
                                    last_heard: now,
                                };
                            }
                            self.on_player_join(player, joiner.clone());
                        }
                        None => {
                            reply.message_type = MessageType::JoinDeny as i32;
                            reply.set_game_joined(
                                &game_name,
                                self.local_ip,
                                sender,
                                LanReturn::GameFull as i32,
                            );
                        }
                    }
                }
            }
        } else {
            deny(&mut reply, LanReturn::GameGone, &[], self.local_ip);
        }
        self.send_message(&reply, sender);
        let opts = self.generate_game_options_string();
        self.request_game_options(&opts, true, 0);
    }

    fn handle_join_accept(&mut self, msg: &LanMessage, sender: u32) {
        let player_ip = msg.joined_player_ip();
        if player_ip != self.local_ip && !self.is_local_host_address(player_ip) {
            return;
        }
        if self.pending_action != PendingAction::Join {
            return;
        }
        let name = msg.body_game_name();
        match self.game_index(&name) {
            None => {
                self.current = None;
                self.on_game_join(LanReturn::Unknown, None);
            }
            Some(i) => {
                self.current = Some(name.clone());
                self.in_lobby = false;
                let who = self.who();
                let now = self.now as i32;
                let rules = &*self.rules;
                let options = self.games[i].to_options_string(rules);
                self.games[i].enter_game(rules, now);
                self.games[i].apply_options(&options, &who, rules);
                let pos = (msg.joined_slot_or_reason().max(0) as usize).min(MAX_SLOTS - 1);
                let mut slot = new_slot(slot_state::PLAYER, self.name.clone(), self.local_ip);
                slot.port = NETWORK_BASE_PORT_NUMBER;
                let (user, host) = (self.user_name.clone(), self.host_name.clone());
                let g = &mut self.games[i];
                g.set_slot(pos, slot);
                g.extras[pos] = SlotExtra {
                    login: user,
                    host,
                    serial: Vec::new(),
                    last_heard: 0,
                };
                g.extras[0].host = msg.host();
                g.extras[0].login = msg.login();
                let _ = sender;
                self.on_game_join(LanReturn::Ok, Some(name));
            }
        }
        self.pending_action = PendingAction::None;
        self.expiration = 0;
    }

    fn handle_join_deny(&mut self, msg: &LanMessage) {
        let player_ip = msg.joined_player_ip();
        if (player_ip == self.local_ip || self.is_local_host_address(player_ip))
            && self.pending_action == PendingAction::Join
        {
            let name = msg.body_game_name();
            let game = self.game_index(&name).map(|_| name);
            self.on_game_join(LanReturn::from_i32(msg.joined_slot_or_reason()), game);
            self.pending_action = PendingAction::None;
            self.expiration = 0;
        }
    }

    fn handle_request_game_leave(&mut self, msg: &LanMessage, sender: u32) {
        if !self.in_lobby && self.my_game().is_some_and(|g| !g.in_progress) {
            let Some(player) = self
                .my_game()
                .and_then(|g| (0..MAX_SLOTS).find(|&p| g.ip(p) == sender))
            else {
                return;
            };
            if player == 0 {
                self.on_host_leave();
                if let Some(cur) = self.current.take() {
                    self.remove_game(&cur);
                }
                let (ip, name) = (self.local_ip, self.name.clone());
                self.record_player(ip, name, self.user_name.clone(), self.host_name.clone());
            } else {
                if self.am_i_host() {
                    if let Some(g) = self.my_game_mut() {
                        g.set_slot(player, new_slot(slot_state::OPEN, Vec::new(), 0));
                    }
                }
                self.on_player_leave(&msg.player_name());
                if let Some(g) = self.my_game_mut() {
                    g.opts.slots[player].set_state(slot_state::OPEN, Vec::new(), 0);
                }
                self.reset_accepted();
                let opts = self.generate_game_options_string();
                self.request_game_options(&opts, false, sender);
            }
        } else if self.in_lobby {
            let name = msg.body_game_name();
            if self.game_index(&name).is_some() {
                self.remove_game(&name);
                self.on_game_list();
            }
        }
    }

    fn handle_request_lobby_leave(&mut self, sender: u32) {
        if self.in_lobby && self.lobby_players.iter().any(|p| p.ip == sender) {
            self.remove_player(sender);
            self.on_player_list();
        }
    }

    fn handle_set_accept(&mut self, msg: &LanMessage, sender: u32) {
        if !self.in_lobby && self.my_game().is_some_and(|g| !g.in_progress) {
            let known = self
                .my_game()
                .is_some_and(|g| (0..MAX_SLOTS).any(|p| g.ip(p) == sender));
            if known {
                self.on_accept(sender, msg.accept_flag());
            }
        }
    }

    fn handle_has_map(&mut self, msg: &LanMessage, sender: u32) {
        if self.in_lobby {
            return;
        }
        let Some(g) = self.my_game() else { return };
        if self.map_name_crc(&g.opts.map) != msg.map_status_crc() {
            return;
        }
        if (0..MAX_SLOTS).any(|p| g.ip(p) == sender) {
            self.on_has_map(sender, msg.map_status_has_map());
        }
    }

    fn handle_chat(&mut self, msg: &LanMessage, sender: u32) {
        if self.in_lobby {
            let now = self.now;
            let found = self
                .lobby_players
                .iter_mut()
                .find(|p| p.ip == sender)
                .map(|p| {
                    p.last_heard = now;
                    (p.name.clone(), p.ip)
                });
            if let Some((name, ip)) = found {
                self.on_chat(name, ip, msg.chat_text(), msg.chat_type());
            }
        } else {
            let game = msg.body_game_name();
            if self.lookup_game(&game).map(|g| &g.name) != self.my_game().map(|g| &g.name) {
                return;
            }
            let known = self
                .my_game()
                .is_some_and(|g| (0..MAX_SLOTS).any(|p| g.ip(p) == sender));
            if known {
                self.on_chat(msg.player_name(), sender, msg.chat_text(), msg.chat_type());
            }
        }
    }

    fn handle_game_start(&mut self, sender: u32) {
        if !self.in_lobby
            && self
                .my_game()
                .is_some_and(|g| g.ip(0) == sender && !g.in_progress)
        {
            self.on_game_start();
        }
    }

    fn handle_game_start_timer(&mut self, msg: &LanMessage, sender: u32) {
        if !self.in_lobby
            && self
                .my_game()
                .is_some_and(|g| g.ip(0) == sender && !g.in_progress)
        {
            self.on_game_start_timer(msg.start_timer_seconds());
        }
    }

    fn handle_game_options(&mut self, msg: &LanMessage, sender: u32) {
        if self.in_lobby {
            return;
        }
        let Some(g) = self.my_game() else { return };
        if g.in_progress {
            return;
        }
        if let Some(player) = (0..MAX_SLOTS).find(|&p| g.ip(p) == sender) {
            self.on_game_options(sender, player, &msg.game_options());
        }
    }

    fn handle_inactive(&mut self, msg: &LanMessage, sender: u32) {
        if self.in_lobby || self.my_game().is_none_or(|g| g.in_progress) || !self.am_i_host() {
            return;
        }
        let who_name = msg.player_name();
        let Some(slot_num) = self
            .my_game()
            .map(|g| g.slot_num_by_name(&who_name))
            .filter(|&n| n >= 0)
        else {
            return;
        };
        let slot_num = slot_num as usize;
        if self.my_game().map_or(0, |g| g.ip(slot_num)) != sender {
            return;
        }
        if sender == self.local_ip || self.game_start_time != 0 {
            return;
        }
        if let Some(g) = self.my_game_mut() {
            super::game_info::un_accept(&mut g.opts.slots[slot_num]);
        }
        let opts = self.generate_game_options_string();
        self.request_game_options(&opts, false, 0);
        self.events.push(LanEvent::SlotListChanged);
    }

    /// `ParseGameOptionsString`.
    fn parse_game_options_string(&mut self, game: &[u32], options: &[u8]) -> bool {
        let Some(i) = self.game_index(game) else {
            return false;
        };
        let who = self.who();
        let now = self.now;
        let rules = &*self.rules;
        let g = &mut self.games[i];
        let old_local = if g.in_game {
            g.local_slot_num(&who)
        } else {
            -1
        };
        let old_crc = g.opts.map_crc;
        let old_people: Vec<(WStr, Vec<u8>, Vec<u8>)> = (0..MAX_SLOTS)
            .filter(|&s| g.opts.slots[s].is_human())
            .map(|s| {
                (
                    g.opts.slots[s].name.clone(),
                    g.extras[s].login.clone(),
                    g.extras[s].host.clone(),
                )
            })
            .collect();
        if !g.apply_options(options, &who, rules) {
            return false;
        }
        let new_local = if g.in_game {
            g.local_slot_num(&who)
        } else {
            -1
        };
        let is_in_game = new_local >= 0;
        let map_changed = old_crc != g.opts.map_crc || (old_local < 0 && is_in_game);
        for s in 0..MAX_SLOTS {
            if g.opts.slots[s].is_human() {
                g.extras[s].last_heard = now;
                if let Some((_, login, host)) = old_people
                    .iter()
                    .find(|(n, _, _)| *n == g.opts.slots[s].name)
                {
                    g.extras[s].login = login.clone();
                    g.extras[s].host = host.clone();
                }
            }
        }
        if !self.am_i_host() && is_in_game && map_changed {
            self.request_has_map();
            self.events.push(LanEvent::SlotListChanged);
            self.events.push(LanEvent::OptionsChanged);
        }
        true
    }

    // ---- the callbacks (LANAPICallbacks.cpp) ----

    fn on_game_list(&mut self) {
        if self.in_lobby {
            self.events.push(LanEvent::GameList);
        }
    }

    fn on_player_list(&mut self) {
        if self.in_lobby {
            self.events.push(LanEvent::PlayerList);
        }
    }

    fn on_game_create(&mut self, ret: LanReturn) {
        self.events.push(LanEvent::GameCreate(ret));
        if ret == LanReturn::Ok {
            self.request_lobby_leave(false);
        }
    }

    fn on_game_join(&mut self, ret: LanReturn, game: Option<WStr>) {
        self.events.push(LanEvent::GameJoin { ret, game });
        if ret == LanReturn::Ok {
            let template = format!("PlayerTemplate={}", self.preferred_faction);
            self.request_game_options(template.as_bytes(), true, 0);
            let color = format!("Color={}", self.preferred_color);
            self.request_game_options(color.as_bytes(), true, 0);
            let user = [b"User=".as_slice(), &self.user_name].concat();
            self.request_game_options(&user, true, 0);
            let host = [b"Host=".as_slice(), &self.host_name].concat();
            self.request_game_options(&host, true, 0);
            self.request_game_options(b"NAT=1", true, 0);
        }
    }

    fn on_player_join(&mut self, slot: usize, name: WStr) {
        if self.am_i_host() {
            self.reset_accepted();
            let opts = self.generate_game_options_string();
            self.request_game_options(&opts, true, 0);
        }
        self.events.push(LanEvent::PlayerJoin { slot, name });
        self.events.push(LanEvent::SlotListChanged);
    }

    fn on_host_leave(&mut self) {
        if !self.in_lobby && self.current.is_some() {
            self.events.push(LanEvent::HostLeave);
        }
    }

    fn on_player_leave(&mut self, player: &[u32]) {
        if self.in_lobby || self.my_game().is_none_or(|g| g.in_progress) {
            return;
        }
        if self.name == player {
            self.events.push(LanEvent::PlayerLeave(player.to_vec()));
        } else if self.am_i_host() {
            self.last_resend_time = 0;
            self.events.push(LanEvent::SlotListChanged);
            let opts = self.generate_game_options_string();
            self.request_game_options(&opts, true, 0);
        }
    }

    fn on_accept(&mut self, ip: u32, status: bool) {
        if self.am_i_host() {
            let Some(g) = self.my_game_mut() else { return };
            let Some(i) = (0..MAX_SLOTS).find(|&i| g.ip(i) == ip) else {
                return;
            };
            if status {
                g.opts.slots[i].accepted = true;
            } else {
                super::game_info::un_accept(&mut g.opts.slots[i]);
            }
            let opts = self.generate_game_options_string();
            self.request_game_options(&opts, false, 0);
            self.events.push(LanEvent::SlotListChanged);
        } else if self.my_game().is_some_and(|g| g.ip(0) == ip) {
            self.events.push(LanEvent::Chat {
                player: wstr("SYSTEM"),
                ip: self.local_ip,
                message: wstr("The host wants to start the game."),
                kind: ChatType::System,
            });
        }
        self.events.push(LanEvent::Accept { ip, status });
    }

    fn on_has_map(&mut self, ip: u32, status: bool) {
        if self.am_i_host() {
            let Some(g) = self.my_game_mut() else { return };
            let Some(i) = (0..MAX_SLOTS).find(|&i| g.ip(i) == ip) else {
                return;
            };
            super::game_info::set_map_availability(&mut g.opts.slots[i], status);
            self.events.push(LanEvent::SlotListChanged);
        }
        self.events.push(LanEvent::HasMap { ip, status });
    }

    fn on_game_start_timer(&mut self, seconds: i32) {
        self.events.push(LanEvent::GameStartTimer(seconds));
    }

    fn on_chat(&mut self, player: WStr, ip: u32, message: WStr, kind: ChatType) {
        self.events.push(LanEvent::Chat {
            player,
            ip,
            message,
            kind,
        });
    }

    /// `OnGameStart`: every peer builds the same game, seed and slot-to-player map.
    fn on_game_start(&mut self) {
        let Some(g) = self.my_game() else { return };
        let who = self.who();
        let local = g.local_slot_num(&who);
        let meta = self.rules.find_map(&g.opts.map);
        let map_ok = meta.is_some_and(|m| m.available);
        if local < 0 || !map_ok {
            let name = self.name.clone();
            self.on_player_leave(&name);
            if let Some(cur) = self.current.take() {
                self.remove_game(&cur);
            }
            self.in_lobby = true;
            self.events.push(LanEvent::Chat {
                player: Vec::new(),
                ip: 0,
                message: wstr("Could not transfer the map."),
                kind: ChatType::System,
            });
            return;
        }
        self.is_in_lan_menu = false;
        let Some(g) = self.my_game_mut() else { return };
        let users: Vec<Option<User>> = (0..MAX_SLOTS)
            .map(|i| {
                let s = &g.opts.slots[i];
                s.is_human()
                    .then(|| User::new(&super::game_info::wstr_to_string(&s.name), s.ip, s.port))
            })
            .collect();
        g.start_game(0);
        let game = g.clone();
        self.started = Some(LanGameStart {
            seed: game.opts.seed,
            map: game.opts.map.clone(),
            users,
            local_slot: local as usize,
            local_ip: self.local_ip,
            game,
        });
        self.events.push(LanEvent::GameStart);
    }

    /// `OnGameOptions`: the host takes a joiner's request about its own slot; a joiner takes
    /// the host's whole options string.
    fn on_game_options(&mut self, player_ip: u32, player_slot: usize, options: &[u8]) {
        let Some(g) = self.my_game() else { return };
        if g.ip(player_slot) != player_ip || g.in_progress {
            return;
        }
        let who = self.who();
        let am_host = g.am_i_host(&who);
        if player_slot == 0 && !am_host {
            let now = self.now;
            let old_options = g.to_options_string(&*self.rules);
            let game_name = g.name.clone();
            if let Some(g) = self.my_game_mut() {
                g.last_heard = now;
            }
            if self.parse_game_options_string(&game_name, options) {
                self.events.push(LanEvent::SlotListChanged);
                self.events.push(LanEvent::OptionsChanged);
            }
            let booted = !self
                .my_game()
                .is_some_and(|g| (1..MAX_SLOTS).any(|p| g.ip(p) == self.local_ip));
            if booted {
                self.parse_game_options_string(&game_name, &old_options);
                let name = self.name.clone();
                self.on_player_leave(&name);
            }
            return;
        }
        // "User=x" and "Host=x" fill in the slot's login and machine names.
        let mut rest = options.to_vec();
        let key = ascii_next_token(&mut rest, b"=");
        let value: Vec<u8> = rest.iter().skip(1).copied().collect();
        if key == b"User" || key == b"Host" {
            let Some(g) = self.my_game_mut() else { return };
            if key == b"User" {
                g.extras[player_slot].login = value;
            } else {
                g.extras[player_slot].host = value;
            }
            return;
        }
        if !(self.am_i_host() && self.local_ip != player_ip) {
            return;
        }
        let now = self.now;
        if options == b"HELLO" {
            if let Some(g) = self.my_game_mut() {
                g.set_player_last_heard(player_slot, now);
            }
            return;
        }
        let num_colors = self.rules.num_colors();
        let template_count = self.rules.player_template_count();
        let val = atoi(&value);
        let Some(g) = self.my_game_mut() else { return };
        g.set_player_last_heard(player_slot, now);
        let observer = g.opts.slots[player_slot].player_template == PLAYERTEMPLATE_OBSERVER;
        let mut change = false;
        let mut should_unaccept = false;
        match key.as_slice() {
            b"Color" => {
                if val >= -1
                    && val < num_colors
                    && val != g.opts.slots[player_slot].color
                    && !observer
                {
                    let taken = val != -1 && g.is_color_taken(val, Some(player_slot));
                    if !taken {
                        g.opts.slots[player_slot].color = val;
                    }
                    change = true;
                }
            }
            b"PlayerTemplate" => {
                if val >= PLAYERTEMPLATE_OBSERVER
                    && val < template_count
                    && val != g.opts.slots[player_slot].player_template
                {
                    set_player_template(&mut g.opts.slots[player_slot], val);
                    if val == PLAYERTEMPLATE_OBSERVER {
                        let s = &mut g.opts.slots[player_slot];
                        s.color = -1;
                        s.start_pos = -1;
                        s.team_number = -1;
                    }
                    change = true;
                    should_unaccept = true;
                }
            }
            b"StartPos" if !observer => {
                if val >= -1 && val < MAX_SLOTS as i32 && val != g.opts.slots[player_slot].start_pos
                {
                    let taken = val != -1 && g.is_start_position_taken(val, Some(player_slot));
                    if !taken {
                        g.opts.slots[player_slot].start_pos = val;
                    }
                    change = true;
                    should_unaccept = true;
                }
            }
            b"Team" => {
                if val >= -1
                    && val < MAX_SLOTS as i32 / 2
                    && val != g.opts.slots[player_slot].team_number
                    && !observer
                {
                    g.opts.slots[player_slot].team_number = val;
                    change = true;
                    should_unaccept = true;
                }
            }
            b"NAT" => {
                // FIREWALL_TYPE_SIMPLE (1) to FIREWALL_TYPE_DESTINATION_PORT_DELTA (7).
                if (1..=7).contains(&val) {
                    g.opts.slots[player_slot].nat_behavior = val;
                    change = true;
                }
            }
            _ => {}
        }
        if change {
            if should_unaccept {
                self.reset_accepted();
            }
            let opts = self.generate_game_options_string();
            self.request_game_options(&opts, true, 0);
            self.events.push(LanEvent::SlotListChanged);
        }
    }
}

/// `AsciiString::nextToken`: skips leading separators, cuts at the next one and leaves it in
/// `rest`.
fn ascii_next_token(rest: &mut Vec<u8>, seps: &[u8]) -> Vec<u8> {
    let start = rest
        .iter()
        .position(|b| !seps.contains(b))
        .unwrap_or(rest.len());
    let end = rest[start..]
        .iter()
        .position(|b| seps.contains(b))
        .map_or(rest.len(), |n| start + n);
    if end > start {
        let token = rest[start..end].to_vec();
        rest.drain(..end);
        token
    } else {
        rest.clear();
        Vec::new()
    }
}

/// `atoi`.
fn atoi(s: &[u8]) -> i32 {
    let text = String::from_utf8_lossy(s);
    let t = text.trim_start();
    let (neg, digits) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let n: i64 = digits
        .chars()
        .take_while(char::is_ascii_digit)
        .fold(0i64, |a, c| {
            a.saturating_mul(10)
                .saturating_add(i64::from(c as u8 - b'0'))
        });
    (if neg { -n } else { n }).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// `ContainsInvalidChars` or no readable character: the names a host refuses.
fn invalid_player_name(name: &[u32]) -> bool {
    let invalid = |c: u32| {
        c < 0x20
            || c == u32::from(b',')
            || c == u32::from(b':')
            || c == u32::from(b';')
            || (0x7f..=0x9f).contains(&c)
            || c == 0x2028
            || c == 0x2029
            || (0xd800..=0xdfff).contains(&c)
    };
    let space = |c: u32| {
        c == 0x20
            || c == 0xA0
            || c == 0x1680
            || (0x2000..=0x200A).contains(&c)
            || c == 0x202F
            || c == 0x205F
            || c == 0x3000
    };
    name.iter().any(|&c| invalid(c)) || !name.iter().any(|&c| !space(c))
}

/// Used by the tests to compare names the way the lobby does.
pub fn same_name(a: &[u32], b: &[u32]) -> bool {
    eq_no_case(a, b)
}
