//! The input chain: devices to raw messages to the translators to the commands for the logic
//! (`GameClient::init`'s `attachTranslator` calls and the input half of `GameClient::update`).
//!
//! Reference: `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameClient/GameClient.cpp`
//! (`init`, `update`) and `Core/GameEngine/Source/Common/MessageStream.cpp`. Translators run by
//! priority: `MetaEventTranslator` 20, `HotKeyTranslator` 25, `PlaceEventTranslator` 30,
//! `SelectionTranslator` 50, `LookAtTranslator` 60, `CommandTranslator` 70, `HintSpyTranslator`
//! 100, and `GUICommandTranslator` 40. Left out: the window translator (10), which the app
//! replaces with its own control bar routing (`App::input`).

use zh_client_core::command_xlat::CommandTranslator;
use zh_client_core::gui_command_xlat::GuiCommandTranslator;
use zh_client_core::input::{
    ButtonEvent, Keyboard, Mouse, MouseButtonState, MouseIO, KEY_STATE_DOWN, KEY_STATE_UP,
    MOUSE_WHEEL_DELTA,
};
use zh_client_core::look_at::LookAtTranslator;
use zh_client_core::place_xlat::PlaceEventTranslator;
use zh_client_core::select_xlat::SelectionTranslator;
use zh_client_core::xlat::{
    ClientHost, ClientStream, HintSpyTranslator, HotKeyTranslator, MetaEventTranslator, MetaMap,
    PRIORITY_COMMAND, PRIORITY_GUI_COMMAND, PRIORITY_HINT_SPY, PRIORITY_HOT_KEY, PRIORITY_LOOK_AT, PRIORITY_META_EVENT,
    PRIORITY_PLACE_EVENT, PRIORITY_SELECTION,
};
use zh_common::io::recorder::ReplayCommand;
use zh_common::math::ICoord2D;
use zh_common::types::{Int, UnsignedInt};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageType};
use zh_net::session::{game_message_to_net, is_message_type_within_network_range};

/// `Mouse.ini`'s `DragTolerance`, `DragTolerance3D` and `DragToleranceMS`.
const DRAG_TOLERANCE: UnsignedInt = 10;
const DRAG_TOLERANCE_3D: UnsignedInt = 4;
const DRAG_TOLERANCE_MS: UnsignedInt = 300;

/// A device event: what a window delivers, or a test scripts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputEvent {
    MouseMove {
        x: Int,
        y: Int,
    },
    LeftDown {
        x: Int,
        y: Int,
    },
    LeftUp {
        x: Int,
        y: Int,
    },
    RightDown {
        x: Int,
        y: Int,
    },
    RightUp {
        x: Int,
        y: Int,
    },
    MiddleDown {
        x: Int,
        y: Int,
    },
    MiddleUp {
        x: Int,
        y: Int,
    },
    /// Wheel notches (one is `MOUSE_WHEEL_DELTA`); positive is away from the user.
    Wheel {
        x: Int,
        y: Int,
        notches: Int,
    },
    KeyDown(u8),
    KeyUp(u8),
}

/// `Keyboard`, `Mouse`, and the translator chain behind them.
pub struct InputChain {
    pub keyboard: Keyboard,
    pub mouse: Mouse,
    pub stream: ClientStream,
    buttons: [MouseButtonState; 3],
    position: ICoord2D,
}

impl InputChain {
    /// A chain for a display of `width` by `height` pixels, the cursor in its middle.
    pub fn new(width: Int, height: Int) -> Self {
        let mut mouse = Mouse::new();
        mouse.min_x = 0;
        mouse.min_y = 0;
        mouse.max_x = width - 1;
        mouse.max_y = height - 1;
        mouse.input_moves_absolute = true;
        mouse.drag_tolerance = DRAG_TOLERANCE;
        mouse.drag_tolerance_3d = DRAG_TOLERANCE_3D;
        mouse.drag_tolerance_ms = DRAG_TOLERANCE_MS;
        let mut map = MetaMap::new();
        map.generate_meta_map();
        let mut stream = ClientStream::new();
        stream.attach_translator(
            Box::new(MetaEventTranslator::new(map, DRAG_TOLERANCE as Int)),
            PRIORITY_META_EVENT,
        );
        stream.attach_translator(Box::new(HotKeyTranslator), PRIORITY_HOT_KEY);
        stream.attach_translator(
            Box::new(PlaceEventTranslator::default()),
            PRIORITY_PLACE_EVENT,
        );
        stream.attach_translator(Box::new(GuiCommandTranslator), PRIORITY_GUI_COMMAND);
        stream.attach_translator(Box::new(SelectionTranslator::new()), PRIORITY_SELECTION);
        stream.attach_translator(Box::new(LookAtTranslator::new()), PRIORITY_LOOK_AT);
        stream.attach_translator(Box::new(CommandTranslator::new()), PRIORITY_COMMAND);
        stream.attach_translator(Box::new(HintSpyTranslator), PRIORITY_HINT_SPY);
        let position = ICoord2D {
            x: width / 2,
            y: height / 2,
        };
        mouse.move_mouse(position.x, position.y, true);
        Self {
            keyboard: Keyboard::new(),
            mouse,
            stream,
            buttons: [MouseButtonState::Up; 3],
            position,
        }
    }

    /// Sets the display size the cursor is kept inside.
    pub fn resize(&mut self, width: Int, height: Int) {
        self.mouse.max_x = width - 1;
        self.mouse.max_y = height - 1;
    }

    /// Queues a device event for the next [`poll`](Self::poll) (`Mouse::addWin32Event`,
    /// `Keyboard::getKey`).
    pub fn push(&mut self, event: InputEvent, now_ms: UnsignedInt) {
        let mut wheel = 0;
        let set = |this: &mut Self, button: usize, state: MouseButtonState, x: Int, y: Int| {
            this.buttons[button] = state;
            this.position = ICoord2D { x, y };
        };
        match event {
            InputEvent::MouseMove { x, y } => self.position = ICoord2D { x, y },
            InputEvent::LeftDown { x, y } => set(self, 0, MouseButtonState::Down, x, y),
            InputEvent::LeftUp { x, y } => set(self, 0, MouseButtonState::Up, x, y),
            InputEvent::RightDown { x, y } => set(self, 1, MouseButtonState::Down, x, y),
            InputEvent::RightUp { x, y } => set(self, 1, MouseButtonState::Up, x, y),
            InputEvent::MiddleDown { x, y } => set(self, 2, MouseButtonState::Down, x, y),
            InputEvent::MiddleUp { x, y } => set(self, 2, MouseButtonState::Up, x, y),
            InputEvent::Wheel { x, y, notches } => {
                self.position = ICoord2D { x, y };
                wheel = notches * MOUSE_WHEEL_DELTA;
            }
            InputEvent::KeyDown(key) => {
                self.keyboard.push_device_key(key, KEY_STATE_DOWN);
                return;
            }
            InputEvent::KeyUp(key) => {
                self.keyboard.push_device_key(key, KEY_STATE_UP);
                return;
            }
        }
        self.mouse.push_device_event(MouseIO {
            pos: self.position,
            time: now_ms,
            wheel_pos: wheel,
            delta_pos: ICoord2D { x: 0, y: 0 },
            left_state: self.buttons[0],
            left_event: ButtonEvent::None,
            right_state: self.buttons[1],
            right_event: ButtonEvent::None,
            middle_state: self.buttons[2],
            middle_event: ButtonEvent::None,
        });
    }

    /// The input half of `GameClient::update`: the frame tick, then the keyboard and the mouse
    /// make their messages.
    pub fn poll(&mut self, now_ms: UnsignedInt, client_frame: UnsignedInt) {
        let list = &mut self.stream.list;
        let mut tick = GameMessage::new(GameMessageType::MsgFrameTick, 0);
        tick.append_timestamp_argument(client_frame);
        list.append_message(tick);
        self.keyboard.update(now_ms, list);
        self.keyboard.create_stream_messages(list);
        self.mouse.update();
        let modifiers = self.keyboard.modifier_flags();
        self.mouse.create_stream_messages(modifiers, list);
    }

    /// `TheMessageStream->propagateMessages`, then the hand-over to the command list: the messages
    /// of the network range, as the commands of `player` that the logic runs.
    pub fn propagate(&mut self, host: &mut dyn ClientHost, player: Int) -> Vec<ReplayCommand> {
        let survivors = self
            .stream
            .propagate_messages(&self.keyboard, &self.mouse, host);
        network_commands(&survivors, player)
    }
}

/// The messages of the network range, as the commands of `player` that the logic runs.
pub fn network_commands(messages: &[GameMessage], player: Int) -> Vec<ReplayCommand> {
    messages
        .iter()
        .filter(|m| is_message_type_within_network_range(m.message_type() as i32))
        .map(|m| {
            // `GameMessage`s the translators make carry player 0; the command list stamps
            // the local player (`GameMessage::GameMessage`).
            let net = game_message_to_net(m);
            ReplayCommand {
                msg_type: net.game_message_type,
                player_index: player,
                args: net.args,
            }
        })
        .collect()
}
