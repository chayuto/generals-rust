//! The list box and the combo box gadgets (slice U2, second part; no packet: device code,
//! golden test in `tests/golden_gadgets.rs`).
//!
//! Counterparts (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/`):
//! `Gadget/GadgetListBox.cpp`, `Gadget/GadgetComboBox.cpp`, and `gogoGadgetListBox`,
//! `gogoGadgetComboBox` of `GameWindowManager.cpp`.
//!
//! A list box keeps rows of cells, each row with the pixel height of its text, and the
//! running total of those heights (`listHeight`); the scroll position is a pixel offset
//! into that total. The row heights come from the host's text measure
//! ([`GuiHost::text_height`], [`GuiHost::font_height`]). The scroll bar is three windows the
//! list builds inside itself (up and down buttons and a vertical slider), which send their
//! messages to the list as their owner. A combo box builds a drop-down button, an edit box
//! and a hidden list box.
//!
//! Where the reference reads or writes outside an array (a full list with auto scroll, a
//! delete in the middle of a list, which leaves a stale row that shares its cells with the
//! row before it) this port stays inside the list and does not model the damage. The loops
//! the reference would never leave (a list too short to show one row) end after a fixed
//! number of rounds.
//!
//! Left out: drawing, the audio (the host is asked for `GUIComboBoxClick` and `GUIClick`),
//! images in a cell beyond keeping their handle, the text colour of the edit box, and the
//! destroy message.

use crate::gadget::*;
use crate::window::*;

pub const LISTBOX_TEXT: i32 = 1;
pub const LISTBOX_IMAGE: i32 = 2;
/// `GP_DONT_UPDATE`.
pub const GP_DONT_UPDATE: isize = 1;
const TEXT_WIDTH_OFFSET: i32 = 7;
const TOTAL_OUTLINE_HEIGHT: i32 = 2;
const WIN_STATUS_BORDER: u32 = 0x0000_1000;
const WIN_STATUS_ONE_LINE: u32 = 0x0000_4000;
/// The reference loops that never end on a list too short to scroll are cut after this many rounds.
const LOOP_CAP: i32 = 4096;

/// `ListEntryCell`.
#[derive(Clone, Debug, Default)]
pub struct ListCell {
    pub cell_type: i32,
    /// The text of a text cell.
    pub text: String,
    /// The word wrap width the text was given (`DisplayString::setWordWrap`).
    pub wrap: i32,
    /// The handle of an image cell.
    pub image: u32,
    pub color: u32,
    pub user_data: isize,
    pub width: i32,
    pub height: i32,
}

/// `ListEntryRow`.
#[derive(Clone, Debug, Default)]
pub struct ListRow {
    pub list_height: i32,
    pub height: i32,
    pub cells: Option<Vec<ListCell>>,
}

/// `ListboxData`.
#[derive(Clone, Debug, Default)]
pub struct ListData {
    pub list_length: i32,
    pub columns: i32,
    pub column_width_percentage: Vec<i32>,
    pub auto_scroll: bool,
    pub auto_purge: bool,
    pub scroll_bar: bool,
    pub multi_select: bool,
    pub force_select: bool,
    pub scroll_if_at_end: bool,
    pub audio_feedback: bool,
    pub column_width: Vec<i32>,
    pub rows: Vec<ListRow>,
    pub up_button: Option<WinId>,
    pub down_button: Option<WinId>,
    pub slider: Option<WinId>,
    pub total_height: i32,
    pub end_pos: i32,
    pub insert_pos: i32,
    pub select_pos: i32,
    /// The selected rows of a multi select list, ended by -1.
    pub selections: Vec<i32>,
    pub display_height: i32,
    pub double_click_time: u32,
    pub display_pos: i32,
}

/// `ComboBoxData`.
#[derive(Clone, Debug, Default)]
pub struct ComboData {
    pub is_editable: bool,
    pub max_display: i32,
    pub max_chars: i32,
    pub ascii_only: bool,
    pub letters_and_numbers_only: bool,
    pub dont_hide: bool,
    pub entry_count: i32,
    pub drop_down_button: Option<WinId>,
    pub edit_box: Option<WinId>,
    pub list_box: Option<WinId>,
}

/// `AddMessageStruct`.
#[derive(Clone, Debug, Default)]
pub struct ListAdd {
    pub row: i32,
    pub column: i32,
    /// `LISTBOX_TEXT` or `LISTBOX_IMAGE`.
    pub kind: i32,
    pub text: String,
    pub image: u32,
    pub overwrite: bool,
    pub width: i32,
    pub height: i32,
}

fn bit(v: u32, b: u32) -> bool {
    v & b != 0
}

impl WindowManager {
    // ---- access --------------------------------------------------------------------------

    pub fn list_data(&self, w: WinId) -> Option<&ListData> {
        match &self.windows[w.0].user {
            UserData::List(l) => Some(l),
            _ => None,
        }
    }

    fn ld(&self, w: WinId) -> &ListData {
        self.list_data(w).expect("a list box")
    }

    fn ld_mut(&mut self, w: WinId) -> &mut ListData {
        match &mut self.windows[w.0].user {
            UserData::List(l) => l,
            _ => panic!("a list box"),
        }
    }

    pub fn combo_data(&self, w: WinId) -> Option<&ComboData> {
        match &self.windows[w.0].user {
            UserData::Combo(c) => Some(c),
            _ => None,
        }
    }

    fn cd(&self, w: WinId) -> ComboData {
        self.combo_data(w).cloned().unwrap_or_default()
    }

    fn cd_mut(&mut self, w: WinId) -> &mut ComboData {
        match &mut self.windows[w.0].user {
            UserData::Combo(c) => c,
            _ => panic!("a combo box"),
        }
    }

    /// `winFontHeight( window's font )`: a window with no font of its own has the default one.
    fn font_height_of(&self, host: &mut dyn GuiHost, w: WinId) -> i32 {
        let f = match self.windows[w.0].font.clone() {
            Some(f) => f,
            None => host.default_font(),
        };
        host.font_height(&f)
    }

    fn row_height_at(&self, w: WinId, i: i32) -> i32 {
        if i < 0 {
            return 0;
        }
        self.ld(w)
            .rows
            .get(i as usize)
            .map(|r| r.list_height)
            .unwrap_or(0)
    }

    // ---- creation -----------------------------------------------------------------------

    /// A push button the way `gogoGadgetPushButton` makes one inside a gadget.
    fn make_button(
        &mut self,
        parent: WinId,
        status: u32,
        rect: (i32, i32, i32, i32),
        style: u32,
    ) -> WinId {
        let b = self.win_create(Some(parent), status, rect.0, rect.1, rect.2, rect.3);
        let w = &mut self.windows[b.0];
        w.style = style;
        w.owner = Some(parent);
        w.system = Callback::Builtin(Builtin::PushButton);
        w.input = Callback::Builtin(Builtin::PushButton);
        b
    }

    /// `gogoGadgetListBox` after the window: the data, the scroll bar, the column widths.
    pub(crate) fn create_list_box(&mut self, win: WinId, gadget: &GadgetData) {
        let t = match gadget {
            GadgetData::ListBox(d) => d.clone(),
            _ => zh_assets::wnd::ListboxData {
                list_length: 0,
                auto_scroll: false,
                scroll_if_at_end: false,
                auto_purge: false,
                scroll_bar: false,
                multi_select: false,
                columns: 0,
                column_width_percentage: Vec::new(),
                force_select: false,
            },
        };
        self.build_list_box(win, &t);
    }

    fn build_list_box(&mut self, win: WinId, t: &zh_assets::wnd::ListboxData) {
        let (width, height) = self.windows[win.0].size;
        let length = t.list_length as i32;
        let list = ListData {
            list_length: length,
            columns: t.columns as i32,
            column_width_percentage: t.column_width_percentage.clone(),
            auto_scroll: t.auto_scroll,
            auto_purge: t.auto_purge,
            scroll_bar: t.scroll_bar,
            multi_select: t.multi_select,
            force_select: t.force_select,
            scroll_if_at_end: t.scroll_if_at_end,
            rows: vec![ListRow::default(); length.max(0) as usize],
            selections: if t.multi_select {
                vec![-1; length.max(0) as usize]
            } else {
                Vec::new()
            },
            display_height: height,
            select_pos: -1,
            ..ListData::default()
        };
        self.windows[win.0].user = UserData::List(Box::new(list));
        self.windows[win.0].input = Callback::Builtin(if t.multi_select {
            Builtin::ListBoxMulti
        } else {
            Builtin::ListBox
        });
        if t.scroll_bar {
            self.create_scroll_bar(win);
        }
        let slider_w = self
            .ld(win)
            .slider
            .map(|s| self.windows[s.0].size.0 + 2)
            .unwrap_or(0);
        if t.columns == 1 {
            self.ld_mut(win).column_width = vec![width - slider_w];
        } else if !t.column_width_percentage.is_empty() {
            let total = width - slider_w;
            let cw = (0..t.columns as usize)
                .map(|i| t.column_width_percentage.get(i).copied().unwrap_or(0) * total / 100)
                .collect();
            self.ld_mut(win).column_width = cw;
        }
    }

    /// `GadgetListboxCreateScrollbar`. The list has no title yet when it is made.
    fn create_scroll_bar(&mut self, listbox: WinId) {
        let (width, height) = self.windows[listbox.0].size;
        let status = self.windows[listbox.0].status
            & !(WIN_STATUS_BORDER | WIN_STATUS_HIDDEN | WIN_STATUS_NO_INPUT);
        let (top, bottom) = (0, height);
        let (button_w, button_h) = (21, 22);
        let status = status | WIN_STATUS_IMAGE;
        let track = self.windows[listbox.0].style & GWS_MOUSE_TRACK;
        let up = self.make_button(
            listbox,
            status | WIN_STATUS_ACTIVE | WIN_STATUS_ENABLED,
            (width - button_w - 2, top + 2, button_w, button_h),
            GWS_PUSH_BUTTON | track,
        );
        let down = self.make_button(
            listbox,
            status | WIN_STATUS_ACTIVE | WIN_STATUS_ENABLED,
            (
                width - button_w - 2,
                top + bottom - button_h - 2,
                button_w,
                button_h,
            ),
            GWS_PUSH_BUTTON | track,
        );
        let slider = self.win_create(
            Some(listbox),
            status | WIN_STATUS_ACTIVE | WIN_STATUS_ENABLED,
            width - button_w - 2,
            top + button_h + 3,
            button_w,
            bottom - 2 * button_h - 6,
        );
        {
            let s = &mut self.windows[slider.0];
            s.style = GWS_VERT_SLIDER | track;
            s.owner = Some(listbox);
            s.system = Callback::Builtin(Builtin::VertSlider);
            s.input = Callback::Builtin(Builtin::VertSlider);
        }
        self.create_slider_parts(slider, 0, 0);
        let l = self.ld_mut(listbox);
        l.up_button = Some(up);
        l.down_button = Some(down);
        l.slider = Some(slider);
        l.scroll_bar = true;
    }

    /// `gogoGadgetComboBox` after the window.
    pub(crate) fn create_combo_box(&mut self, win: WinId, gadget: &GadgetData) {
        let t = match gadget {
            GadgetData::ComboBox(d) => d.clone(),
            _ => zh_assets::wnd::ComboBoxData {
                is_editable: false,
                max_chars: 0,
                max_display: 0,
                ascii_only: false,
                letters_and_numbers_only: false,
            },
        };
        let (width, height) = self.windows[win.0].size;
        let status = self.windows[win.0].status & !(WIN_STATUS_BORDER | WIN_STATUS_HIDDEN);
        let track = self.windows[win.0].style & GWS_MOUSE_TRACK;
        self.windows[win.0].user = UserData::Combo(Box::new(ComboData {
            is_editable: t.is_editable,
            max_display: t.max_display,
            max_chars: t.max_chars,
            ascii_only: t.ascii_only,
            letters_and_numbers_only: t.letters_and_numbers_only,
            ..ComboData::default()
        }));
        let button_w = 21;
        let drop = self.make_button(
            win,
            status | WIN_STATUS_ACTIVE | WIN_STATUS_ENABLED,
            (width - button_w, 0, button_w, height),
            GWS_PUSH_BUTTON | track,
        );
        let edit_status = if t.is_editable {
            status
        } else {
            status | WIN_STATUS_NO_INPUT
        };
        let edit = self.win_create(Some(win), edit_status, 0, 0, width - button_w, height);
        {
            let e = &mut self.windows[edit.0];
            e.style = GWS_ENTRY_FIELD | track;
            e.owner = Some(win);
            e.system = Callback::Builtin(Builtin::TextEntry);
            e.input = Callback::Builtin(Builtin::TextEntry);
            e.user = UserData::Entry(EntryState {
                ascii_only: t.ascii_only,
                alpha_numerical_only: t.letters_and_numbers_only,
                max_text_len: t.max_chars.min(ENTRY_TEXT_LEN),
                ..EntryState::default()
            });
        }
        // The edit box starts with its label text, "Entry".
        self.text_entry_set_text(&mut NoHost, edit, "Entry");
        let list_status = (status & !WIN_STATUS_IMAGE) | WIN_STATUS_ABOVE | WIN_STATUS_ONE_LINE;
        let list = self.win_create(Some(win), list_status, 0, height, width, height);
        {
            let l = &mut self.windows[list.0];
            // `BitSet( winInstData.m_style, WIN_STATUS_HIDDEN )` sets a style bit by a status
            // value: the horizontal slider bit.
            l.style = track | WIN_STATUS_HIDDEN | GWS_SCROLL_LISTBOX;
            l.owner = Some(win);
            l.system = Callback::Builtin(Builtin::ListBox);
        }
        let lt = zh_assets::wnd::ListboxData {
            list_length: 10,
            auto_scroll: false,
            scroll_if_at_end: false,
            auto_purge: false,
            scroll_bar: true,
            multi_select: false,
            columns: 1,
            column_width_percentage: Vec::new(),
            force_select: true,
        };
        self.build_list_box(list, &lt);
        self.win_hide(list, true);
        self.ld_mut(list).audio_feedback = true;
        // The text colours of the combo box go to its edit box and list box.
        let (en, dis, hil) = {
            let c = &self.windows[win.0];
            (c.enabled_text, c.disabled_text, c.hilite_text)
        };
        // `winSetFont` of a combo box sets the font of its edit box and list box.
        let font = self.windows[win.0].font.clone();
        for part in [list, edit] {
            let p = &mut self.windows[part.0];
            p.font = font.clone();
            p.enabled_text = en;
            p.disabled_text = dis;
            p.hilite_text = hil;
        }
        let c = self.cd_mut(win);
        c.drop_down_button = Some(drop);
        c.edit_box = Some(edit);
        c.list_box = Some(list);
        c.dont_hide = false;
    }

    // ---- row arithmetic ---------------------------------------------------------------------

    fn top_entry(&self, w: WinId) -> i32 {
        let l = self.ld(w);
        let mut entry = 0;
        loop {
            if self.row_height_at(w, entry) > l.display_pos {
                return entry;
            }
            if entry >= l.end_pos {
                return 0;
            }
            entry += 1;
        }
    }

    fn bottom_entry(&self, w: WinId) -> i32 {
        let l = self.ld(w);
        let target = l.display_pos + l.display_height;
        let mut entry = l.end_pos - 1;
        loop {
            if entry < 0 {
                return 0;
            }
            let h = self.row_height_at(w, entry);
            if h == target {
                return entry;
            }
            if h < target && entry != l.end_pos - 1 {
                return entry + 1;
            }
            if h < target {
                return entry;
            }
            entry -= 1;
        }
    }

    /// `removeSelection`: the list shifts down over the removed place.
    fn remove_selection(&mut self, w: WinId, i: usize) {
        let l = self.ld_mut(w);
        let n = l.selections.len();
        for k in i..n.saturating_sub(1) {
            l.selections[k] = l.selections[k + 1];
        }
        if n > 0 {
            l.selections[n - 1] = -1;
        }
    }

    fn selection_at(&self, w: WinId, i: usize) -> i32 {
        self.ld(w).selections.get(i).copied().unwrap_or(-1)
    }

    fn set_selection_at(&mut self, w: WinId, i: usize, v: i32) {
        if let Some(s) = self.ld_mut(w).selections.get_mut(i) {
            *s = v;
        }
    }

    /// `adjustDisplay`.
    fn adjust_display(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        adjustment: i32,
        update_slider: bool,
    ) {
        let mut entry = self.top_entry(w) + adjustment;
        let end_pos = self.ld(w).end_pos;
        if entry < 0 {
            entry = 0;
        } else if entry >= end_pos {
            entry = end_pos - 1;
        }
        if update_slider {
            let pos = if entry > 0 {
                self.row_height_at(w, entry - 1) + 1
            } else {
                0
            };
            self.ld_mut(w).display_pos = pos;
        }
        if let Some(s) = self.ld(w).slider {
            let l = self.ld(w);
            let mut max_val = l.total_height - (l.display_height - TOTAL_OUTLINE_HEIGHT) + 1;
            if max_val < 0 {
                max_val = 0;
            }
            let size = self.windows[s.0].size;
            let child_size = self
                .first_child(s)
                .map(|c| self.windows[c.0].size)
                .unwrap_or((0, 0));
            let sd = self.slider_mut(s);
            sd.max_val = max_val;
            sd.num_ticks = (size.1 - child_size.1) as f32 / max_val as f32;
            if update_slider {
                let pos = self.ld(w).display_pos;
                self.sys_i(host, Some(s), GSM_SET_SLIDER, (max_val - pos) as isize, 0);
            }
        }
    }

    /// `computeTotalHeight`.
    fn compute_total_height(&mut self, host: &mut dyn GuiHost, w: WinId) {
        let one_line = bit(self.windows[w.0].status, WIN_STATUS_ONE_LINE);
        let font_h = self.font_height_of(host, w);
        let end_pos = self.ld(w).end_pos.max(0) as usize;
        let columns = self.ld(w).columns.max(0) as usize;
        let mut height = 0;
        for i in 0..end_pos {
            let Some(cells) = self.ld(w).rows.get(i).and_then(|r| r.cells.clone()) else {
                continue;
            };
            let mut temp = 0;
            for c in cells.iter().take(columns) {
                let cell_h = match c.cell_type {
                    LISTBOX_TEXT => {
                        if one_line {
                            font_h
                        } else {
                            host.text_height(&c.text, c.wrap)
                        }
                    }
                    LISTBOX_IMAGE => {
                        if c.height > 0 {
                            c.height + 1
                        } else {
                            font_h
                        }
                    }
                    _ => 0,
                };
                temp = temp.max(cell_h);
            }
            height += temp + 1;
            let r = &mut self.ld_mut(w).rows[i];
            r.height = temp;
            r.list_height = height;
        }
        self.ld_mut(w).total_height = height;
        self.adjust_display(host, w, 0, true);
    }

    /// `moveRowsDown`: room for a row at `start`; the rows from there to the end move
    /// down one place, the places past the end keep what they held.
    fn move_rows_down(&mut self, w: WinId, start: i32) {
        let l = self.ld_mut(w);
        let end = l.end_pos.max(0) as usize;
        let start_u = start.max(0) as usize;
        for k in (start_u..end).rev() {
            if k + 1 < l.rows.len() {
                l.rows[k + 1] = l.rows[k].clone();
            }
        }
        l.end_pos += 1;
        l.insert_pos = l.end_pos;
        if let Some(r) = l.rows.get_mut(start_u) {
            r.cells = None;
            r.height = 0;
            r.list_height = 0;
        }
        if l.multi_select {
            for s in l.selections.iter_mut() {
                if *s < 0 {
                    break;
                }
                if start <= *s {
                    *s += 1;
                }
            }
        } else if l.select_pos >= start {
            l.select_pos += 1;
        }
    }

    fn blank_cells(&self, w: WinId) -> Vec<ListCell> {
        vec![ListCell::default(); self.ld(w).columns.max(0) as usize]
    }

    /// `addEntry`.
    fn add_text_entry(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        text: &str,
        color: u32,
        row: i32,
        column: i32,
        overwrite: bool,
    ) -> i32 {
        let (columns, length) = {
            let l = self.ld(w);
            (l.columns, l.list_length)
        };
        if column >= columns || row >= length {
            return -1;
        }
        let mut row = row;
        if row == -1 {
            let l = self.ld_mut(w);
            row = l.insert_pos;
            l.insert_pos += 1;
            l.end_pos += 1;
        }
        let column = if column == -1 { 0 } else { column };
        let width = self
            .ld(w)
            .column_width
            .get(column as usize)
            .copied()
            .unwrap_or(0)
            - TEXT_WIDTH_OFFSET;
        if row < 0 || row as usize >= self.ld(w).rows.len() {
            return -1;
        }
        let one_line = bit(self.windows[w.0].status, WIN_STATUS_ONE_LINE);
        let mut rows_added = 0;
        if self.ld(w).rows[row as usize].cells.is_none() {
            let b = self.blank_cells(w);
            self.ld_mut(w).rows[row as usize].cells = Some(b);
            rows_added = 1;
        } else if !overwrite {
            self.move_rows_down(w, row);
            let b = self.blank_cells(w);
            self.ld_mut(w).rows[row as usize].cells = Some(b);
            rows_added = 1;
        }
        let wrap = {
            let cell =
                &mut self.ld_mut(w).rows[row as usize].cells.as_mut().unwrap()[column as usize];
            cell.cell_type = LISTBOX_TEXT;
            cell.color = color;
            if !one_line {
                cell.wrap = width;
            }
            cell.text = text.to_string();
            cell.wrap
        };
        if overwrite {
            let (old_row_height, mut old_total) = {
                let r = &self.ld(w).rows[row as usize];
                (r.height, r.list_height)
            };
            if old_total == 0 && row != 0 {
                old_total = self.row_height_at(w, row - 1);
            }
            let row_height = host.text_height(text, wrap);
            if row_height > old_row_height {
                let total = old_total + (row_height - old_row_height);
                let l = self.ld_mut(w);
                l.rows[row as usize].height = row_height;
                l.rows[row as usize].list_height = total + rows_added;
                l.total_height += (row_height - old_row_height) + rows_added;
                self.adjust_display(host, w, 0, true);
            }
        } else {
            self.compute_total_height(host, w);
        }
        row
    }

    /// `addImageEntry`.
    fn add_image_entry(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        image: u32,
        color: u32,
        row: i32,
        column: i32,
        width: i32,
        height: i32,
    ) -> i32 {
        let (columns, length) = {
            let l = self.ld(w);
            (l.columns, l.list_length)
        };
        if column >= columns || row >= length {
            return -1;
        }
        let mut row = row;
        if row == -1 {
            let l = self.ld_mut(w);
            row = l.insert_pos;
            l.insert_pos += 1;
            l.end_pos += 1;
        }
        let column = if column == -1 { 0 } else { column };
        if row < 0 || row as usize >= self.ld(w).rows.len() {
            return -1;
        }
        if self.ld(w).rows[row as usize].cells.is_none() {
            let b = self.blank_cells(w);
            self.ld_mut(w).rows[row as usize].cells = Some(b);
        }
        let cell = &mut self.ld_mut(w).rows[row as usize].cells.as_mut().unwrap()[column as usize];
        cell.cell_type = LISTBOX_IMAGE;
        cell.image = image;
        cell.text.clear();
        cell.color = color;
        cell.height = height;
        cell.width = width;
        self.compute_total_height(host, w);
        row
    }

    /// `GLM_ADD_ENTRY`: the row the entry went to, or -1.
    pub(crate) fn list_box_add(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        add: &mut ListAdd,
        color: u32,
    ) -> i32 {
        let (insert_pos, length, auto_purge) = {
            let l = self.ld(w);
            (l.insert_pos, l.list_length, l.auto_purge)
        };
        let mut success = true;
        let mut added = -1;
        if add.row >= insert_pos {
            add.row = -1;
        }
        let mut row = add.row;
        if add.row == -1 && insert_pos == length {
            row = insert_pos;
            if auto_purge {
                self.list_box_system(host, w, &mut Msg::new(GLM_SCROLL_BUFFER, 1, 0));
            } else {
                success = false;
            }
        } else if add.row != -1 && !add.overwrite && insert_pos == length {
            if auto_purge {
                self.list_box_system(host, w, &mut Msg::new(GLM_SCROLL_BUFFER, 1, 0));
            } else {
                success = false;
            }
        }
        if success {
            match add.kind {
                LISTBOX_TEXT => {
                    added = self.add_text_entry(
                        host,
                        w,
                        &add.text.clone(),
                        color,
                        add.row,
                        add.column,
                        add.overwrite,
                    )
                }
                LISTBOX_IMAGE => {
                    added = self.add_image_entry(
                        host, w, add.image, color, add.row, add.column, add.width, add.height,
                    )
                }
                _ => success = false,
            }
        }
        if success {
            if self.ld(w).auto_scroll {
                for _ in 0..LOOP_CAP {
                    let l = self.ld(w);
                    let probe = if row == -1 { l.insert_pos - 1 } else { row };
                    if self.row_height_at(w, probe) >= l.display_pos + l.display_height {
                        self.adjust_display(host, w, 1, true);
                    } else {
                        break;
                    }
                }
            }
            if self.ld(w).multi_select {
                let mut i = 0;
                while self.selection_at(w, i) >= 0 {
                    if self.selection_at(w, i) != 0 {
                        self.set_selection_at(w, i, -1);
                    }
                    i += 1;
                }
            } else {
                let l = self.ld_mut(w);
                if row == l.select_pos {
                    l.select_pos = -1;
                }
            }
        }
        added
    }

    // ---- the calls of the screens (`GadgetListBox*`) ---------------------------------------

    /// `GadgetListBoxAddEntryText`: the row the text went to, or -1. An empty text becomes one space.
    #[allow(clippy::too_many_arguments)]
    pub fn list_box_add_entry_text(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        text: &str,
        color: u32,
        row: i32,
        column: i32,
        overwrite: bool,
    ) -> i32 {
        let text = if text.is_empty() { " " } else { text };
        let add = ListAdd {
            row,
            column,
            kind: LISTBOX_TEXT,
            text: text.to_string(),
            overwrite,
            height: -1,
            width: -1,
            ..ListAdd::default()
        };
        let (was_full, _) = {
            let l = self.ld(w);
            (l.list_length <= l.end_pos, 0)
        };
        let offset = if was_full { 0 } else { 1 };
        let old_bottom = self.bottom_entry(w);
        let mut m = Msg::new(GLM_ADD_ENTRY, 0, color as isize);
        m.add = Some(add);
        let index = self.int_result(host, w, &mut m);
        if self.ld(w).scroll_if_at_end && index - old_bottom == offset && self.list_box_is_full(w) {
            self.list_box_set_bottom_visible_entry(host, w, index);
        }
        index
    }

    /// `GadgetListBoxAddEntryImage`.
    #[allow(clippy::too_many_arguments)]
    pub fn list_box_add_entry_image(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        image: u32,
        row: i32,
        column: i32,
        height: i32,
        width: i32,
        color: u32,
    ) -> i32 {
        let add = ListAdd {
            row,
            column,
            kind: LISTBOX_IMAGE,
            image,
            overwrite: true,
            height,
            width,
            ..ListAdd::default()
        };
        let mut m = Msg::new(GLM_ADD_ENTRY, 0, color as isize);
        m.add = Some(add);
        self.int_result(host, w, &mut m)
    }

    /// `GadgetListBoxIsFull`.
    pub fn list_box_is_full(&self, w: WinId) -> bool {
        let l = self.ld(w);
        let entry = self.bottom_entry(w);
        self.row_height_at(w, entry) >= l.display_pos + l.display_height - 5
    }

    /// `GadgetListBoxSetBottomVisibleEntry`.
    pub fn list_box_set_bottom_visible_entry(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        new_pos: i32,
    ) {
        let prev = self.bottom_entry(w);
        self.adjust_display(host, w, new_pos - prev + 1, true);
    }

    /// `GadgetListBoxSetTopVisibleEntry`.
    pub fn list_box_set_top_visible_entry(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        new_pos: i32,
    ) {
        let prev = self.top_entry(w);
        self.adjust_display(host, w, new_pos - prev, true);
    }

    pub fn list_box_top_visible_entry(&self, w: WinId) -> i32 {
        self.top_entry(w)
    }

    pub fn list_box_bottom_visible_entry(&self, w: WinId) -> i32 {
        self.bottom_entry(w)
    }

    pub fn list_box_num_entries(&self, w: WinId) -> i32 {
        self.list_data(w).map(|l| l.end_pos).unwrap_or(0)
    }

    pub fn list_box_num_columns(&self, w: WinId) -> i32 {
        self.list_data(w).map(|l| l.columns).unwrap_or(0)
    }

    /// `GadgetListBoxGetColumnWidth`.
    pub fn list_box_column_width(&self, w: WinId, column: i32) -> i32 {
        match self.list_data(w) {
            Some(l) if column >= 0 && column < l.columns => {
                l.column_width.get(column as usize).copied().unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// `GadgetListBoxSetAudioFeedback`.
    pub fn list_box_set_audio_feedback(&mut self, w: WinId, enable: bool) {
        if let UserData::List(l) = &mut self.windows[w.0].user {
            l.audio_feedback = enable;
        }
    }

    /// `GadgetListBoxGetTextAndColor`.
    pub fn list_box_get_text(&self, w: WinId, row: i32, column: i32) -> (String, u32) {
        if row == -1 || column == -1 {
            return (String::new(), 0);
        }
        let Some(l) = self.list_data(w) else {
            return (String::new(), 0);
        };
        if column >= l.columns || row >= l.list_length || row < 0 {
            return (String::new(), 0);
        }
        match l.rows.get(row as usize).and_then(|r| r.cells.as_ref()) {
            Some(cells) if cells[column as usize].cell_type == LISTBOX_TEXT => (
                cells[column as usize].text.clone(),
                cells[column as usize].color,
            ),
            _ => (String::new(), 0),
        }
    }

    /// `GadgetListBoxSetItemData`.
    pub fn list_box_set_item_data(&mut self, w: WinId, data: isize, row: i32, column: i32) {
        let l = self.ld_mut(w);
        if row >= 0 && row < l.end_pos {
            if let Some(cells) = l.rows[row as usize].cells.as_mut() {
                if let Some(c) = cells.get_mut(column.max(0) as usize) {
                    c.user_data = data;
                }
            }
        }
    }

    /// `GadgetListBoxGetItemData`.
    pub fn list_box_get_item_data(&self, w: WinId, row: i32, column: i32) -> isize {
        let l = self.ld(w);
        if row >= 0 && row < l.end_pos {
            if let Some(cells) = l.rows[row as usize].cells.as_ref() {
                return cells
                    .get(column.max(0) as usize)
                    .map(|c| c.user_data)
                    .unwrap_or(0);
            }
        }
        0
    }

    /// `GadgetListBoxSetSelected( listbox, index )`.
    pub fn list_box_set_selected(&mut self, host: &mut dyn GuiHost, w: WinId, index: i32) {
        self.list_box_set_selection(host, w, &[index], 1);
    }

    /// `GadgetListBoxSetSelected( listbox, list, count )`: the system message `GLM_SET_SELECTION`.
    pub fn list_box_set_selection(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        list: &[i32],
        count: i32,
    ) {
        let mut m = Msg::new(GLM_SET_SELECTION, 0, count as isize);
        m.list = list.to_vec();
        self.send_system_msg(host, Some(w), &mut m);
    }

    /// `GadgetListBoxGetSelected`: the selected row of a single select list, the selected
    /// rows of a multi select one.
    pub fn list_box_get_selected(&self, w: WinId) -> Vec<i32> {
        let l = self.ld(w);
        if l.multi_select {
            l.selections
                .iter()
                .copied()
                .take_while(|&s| s >= 0)
                .collect()
        } else {
            vec![l.select_pos]
        }
    }

    /// `GadgetListBoxReset`.
    pub fn list_box_reset(&mut self, host: &mut dyn GuiHost, w: WinId) {
        self.send_system_msg(host, Some(w), &mut Msg::new(GLM_DEL_ALL, 0, 0));
    }

    /// `(Int)winSendSystemMsg(...)` of a message a gadget answers with a number: what the
    /// gadget put in `ret`, or whether a screen's callback took the message (1) or not (0).
    fn int_result(&mut self, host: &mut dyn GuiHost, w: WinId, m: &mut Msg) -> i32 {
        let h = self.send_system_msg(host, Some(w), m);
        if matches!(self.windows[w.0].system, Callback::Builtin(_)) {
            m.ret as i32
        } else {
            (h == Handled::Handled) as i32
        }
    }

    /// `GadgetListBoxSetListLength`.
    pub fn list_box_set_list_length(&mut self, host: &mut dyn GuiHost, w: WinId, new_length: i32) {
        let l = self.ld_mut(w);
        if l.columns < 1 {
            return;
        }
        let new_len = new_length.max(0) as usize;
        if new_length < l.list_length {
            if l.display_pos > new_length {
                l.display_pos = new_length;
            }
            if l.select_pos > new_length || l.multi_select {
                l.select_pos = -1;
            }
            if l.insert_pos > new_length {
                l.insert_pos = new_length;
            }
            l.end_pos = new_length;
        }
        l.rows.resize(new_len, ListRow::default());
        l.list_length = new_length;
        self.compute_total_height(host, w);
        if self.ld(w).multi_select {
            let l = self.ld_mut(w);
            l.selections = vec![-1; new_len];
        }
    }

    // ---- hit rows ---------------------------------------------------------------------------

    /// The loop of the mouse handlers: the row index the loop stops at and whether it ran
    /// off the list or the display (the reference then answers -1).
    fn find_row(&self, host: &mut dyn GuiHost, w: WinId, mousey: i32) -> (i32, bool) {
        let (_, mut y) = self.win_get_screen_position(w);
        if !self.windows[w.0].text.is_empty() {
            y += self.font_height_of(host, w) + 1;
        }
        let l = self.ld(w);
        let mut i = 0;
        loop {
            if i > 0 && self.row_height_at(w, i - 1) > l.display_pos + l.display_height {
                return (i, true);
            }
            if i == l.end_pos {
                return (i, true);
            }
            if self.row_height_at(w, i) > mousey - y + l.display_pos {
                return (i, false);
            }
            i += 1;
        }
    }

    /// `GadgetListBoxGetEntryBasedOnXY`: the row and the column under a point.
    pub fn list_box_entry_at(
        &self,
        host: &mut dyn GuiHost,
        w: WinId,
        x: i32,
        y: i32,
    ) -> (i32, i32) {
        let (i, oob) = self.find_row(host, w, y);
        if oob {
            return (-1, -1);
        }
        let (winx, _) = self.win_get_screen_position(w);
        let l = self.ld(w);
        let mut total = 0;
        for c in 0..l.columns {
            total += l.column_width.get(c as usize).copied().unwrap_or(0);
            if x - winx < total {
                return (i, c);
            }
        }
        (i, -1)
    }

    fn audio_feedback(&mut self, host: &mut dyn GuiHost, w: WinId) {
        if self.list_data(w).map(|l| l.audio_feedback).unwrap_or(false) {
            host.sound("GUIComboBoxClick");
        }
    }

    // ---- input ---------------------------------------------------------------------------------

    pub(crate) fn list_box_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let owner = self.owner_of(w);
        match m.msg {
            GWM_CHAR => {
                let state = m.d2 as i32;
                let down = state & KEY_STATE_DOWN != 0;
                match m.d1 as i32 {
                    KEY_ENTER | KEY_SPACE => {
                        if state & KEY_STATE_UP != 0 {
                            self.audio_feedback(host, w);
                            let sel = self.ld(w).select_pos;
                            self.sys(host, owner, GLM_DOUBLE_CLICKED, w, sel as isize);
                        }
                    }
                    KEY_DOWN => {
                        if down {
                            let (sel, end) = {
                                let l = self.ld(w);
                                (l.select_pos, l.end_pos)
                            };
                            if sel == -1 {
                                self.ld_mut(w).select_pos = 0;
                                self.adjust_display(host, w, 0, true);
                            } else if sel < end - 1 {
                                self.ld_mut(w).select_pos += 1;
                                for _ in 0..LOOP_CAP {
                                    let l = self.ld(w);
                                    let cell_bottom = self.row_height_at(w, l.select_pos);
                                    let height = l
                                        .rows
                                        .get(l.select_pos as usize)
                                        .map(|r| r.height)
                                        .unwrap_or(0);
                                    let cell_top = cell_bottom - height;
                                    let display_top = l.display_pos;
                                    let display_bottom = l.display_pos + l.display_height - 1;
                                    if cell_top < display_top {
                                        self.adjust_display(host, w, -1, true);
                                    } else if cell_bottom < display_bottom {
                                        self.adjust_display(host, w, 0, true);
                                        break;
                                    } else {
                                        self.adjust_display(host, w, 1, true);
                                    }
                                }
                            }
                            let sel = self.ld(w).select_pos;
                            self.sys(host, owner, GLM_SELECTED, w, sel as isize);
                        }
                    }
                    KEY_UP => {
                        if down {
                            let sel = self.ld(w).select_pos;
                            if sel == -1 {
                                self.ld_mut(w).select_pos = 0;
                                self.adjust_display(host, w, 0, true);
                            } else if sel > 0 {
                                self.ld_mut(w).select_pos -= 1;
                                for _ in 0..LOOP_CAP {
                                    let l = self.ld(w);
                                    let sp = l.select_pos;
                                    let bottom = self.row_height_at(w, sp);
                                    let height =
                                        l.rows.get(sp as usize).map(|r| r.height).unwrap_or(0);
                                    if bottom - height < l.display_pos {
                                        self.ld_mut(w).display_pos = bottom + 1;
                                        self.adjust_display(host, w, -1, true);
                                    } else if bottom > l.display_pos + l.display_height {
                                        self.ld_mut(w).display_pos = bottom - l.display_height;
                                        self.adjust_display(host, w, 1, true);
                                    } else {
                                        self.adjust_display(host, w, 0, true);
                                        break;
                                    }
                                }
                            }
                            let sel = self.ld(w).select_pos;
                            self.sys(host, owner, GLM_SELECTED, w, sel as isize);
                        }
                    }
                    KEY_RIGHT | KEY_TAB => {
                        if down {
                            self.win_next_tab(host, w);
                        }
                    }
                    KEY_LEFT => {
                        if down {
                            self.win_prev_tab(host, w);
                        }
                    }
                    key => {
                        let mut found = false;
                        if down {
                            let chars = host.printable_chars(key);
                            let (end, columns) = {
                                let l = self.ld(w);
                                (l.end_pos, l.columns)
                            };
                            let mut position = self.ld(w).select_pos;
                            for _ in 0..end {
                                position += 1;
                                if position >= end {
                                    position = 0;
                                }
                                let text = self
                                    .ld(w)
                                    .rows
                                    .get(position as usize)
                                    .and_then(|r| r.cells.as_ref())
                                    .and_then(|cells| {
                                        cells
                                            .iter()
                                            .take(columns as usize)
                                            .find(|c| c.cell_type == LISTBOX_TEXT)
                                            .map(|c| c.text.clone())
                                    });
                                let Some(text) = text else { continue };
                                let first = text.chars().next().unwrap_or('\0');
                                if chars.contains(&first) {
                                    self.ld_mut(w).select_pos = position;
                                    let prev = self.top_entry(w);
                                    self.adjust_display(host, w, position - prev, true);
                                    found = true;
                                    self.audio_feedback(host, w);
                                    break;
                                }
                            }
                        }
                        if !found {
                            return Handled::Ignored;
                        }
                    }
                }
            }
            GWM_WHEEL_DOWN => {
                let l = self.ld(w);
                if l.end_pos > 0
                    && self.row_height_at(w, l.end_pos - 1) > l.display_height + l.display_pos
                {
                    self.adjust_display(host, w, 1, true);
                }
            }
            GWM_WHEEL_UP => {
                if self.ld(w).end_pos > 0 {
                    self.adjust_display(host, w, -1, true);
                }
            }
            GWM_LEFT_UP => {
                self.win_set_focus_msg(host, Some(w));
                let mousey = unpack_y(m.d1);
                let old_pos = self.ld(w).select_pos;
                let (i, oob) = self.find_row(host, w, mousey);
                self.ld_mut(w).select_pos = if oob { -1 } else { -2 };
                let now = host.time_ms();
                let dct = host.double_click_ms();
                let (last, end, force) = {
                    let l = self.ld(w);
                    (l.double_click_time, l.end_pos, l.force_select)
                };
                if last.wrapping_add(dct) > now
                    && (i == old_pos || (old_pos == -1 && i >= 0 && i < end))
                {
                    self.ld_mut(w).double_click_time = 0;
                    let temp = if old_pos == -1 { i } else { old_pos };
                    self.sys(host, owner, GLM_DOUBLE_CLICKED, w, temp as isize);
                }
                if i == old_pos && !force {
                    self.ld_mut(w).select_pos = -1;
                }
                if self.ld(w).select_pos == -2 && i < end {
                    self.ld_mut(w).select_pos = i;
                }
                if self.ld(w).select_pos < 0 && force {
                    self.ld_mut(w).select_pos = old_pos;
                }
                self.ld_mut(w).double_click_time = now;
                let sel = self.ld(w).select_pos;
                self.sys(host, owner, GLM_SELECTED, w, sel as isize);
            }
            GWM_RIGHT_DOWN => self.audio_feedback(host, w),
            GWM_RIGHT_UP => self.list_box_right_up(host, w, m),
            GWM_MOUSE_ENTERING | GWM_MOUSE_LEAVING | GWM_LEFT_DRAG => {
                self.list_box_track(host, w, m.msg)
            }
            GWM_LEFT_DOWN => {
                self.audio_feedback(host, w);
                return Handled::Handled;
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// The mouse-track cases both input functions share.
    fn list_box_track(&mut self, host: &mut dyn GuiHost, w: WinId, msg: u32) {
        let owner = self.owner_of(w);
        let track = bit(self.windows[w.0].style, GWS_MOUSE_TRACK);
        match msg {
            GWM_MOUSE_ENTERING => {
                if track {
                    self.set_state(w, WIN_STATE_HILITED);
                    self.sys_i_from(host, owner, GBM_MOUSE_ENTERING, w);
                }
            }
            GWM_MOUSE_LEAVING => {
                if track {
                    self.clear_state(w, WIN_STATE_HILITED);
                    self.sys_i_from(host, owner, GBM_MOUSE_LEAVING, w);
                }
            }
            _ => {
                if track {
                    self.sys_i_from(host, owner, GGM_LEFT_DRAG, w);
                }
            }
        }
    }

    fn sys_i_from(&mut self, host: &mut dyn GuiHost, to: Option<WinId>, msg: u32, from: WinId) {
        self.sys(host, to, msg, from, 0);
    }

    /// `GWM_RIGHT_UP` of both input functions: the owner is told the row and the mouse
    /// position (`RightClickStruct`, here `d2` the row and `ret` the packed position).
    fn list_box_right_up(&mut self, host: &mut dyn GuiHost, w: WinId, m: &mut Msg) {
        let owner = self.owner_of(w);
        self.win_set_focus_msg(host, Some(w));
        let mousey = unpack_y(m.d1);
        let (i, oob) = self.find_row(host, w, mousey);
        let pos = if oob { -1 } else { i };
        let mut out = Msg::from_window(GLM_RIGHT_CLICKED, w, pos as isize);
        out.ret = m.d1;
        self.send_system_msg(host, owner, &mut out);
    }

    pub(crate) fn list_box_multi_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let owner = self.owner_of(w);
        match m.msg {
            GWM_CHAR => {
                if m.d1 as i32 == KEY_TAB {
                    if m.d2 as i32 & KEY_STATE_DOWN != 0 {
                        self.win_next_tab(host, w);
                    }
                } else {
                    return Handled::Ignored;
                }
            }
            GWM_LEFT_UP => {
                self.win_set_focus_msg(host, Some(w));
                let mousey = unpack_y(m.d1);
                let (i, oob) = self.find_row(host, w, mousey);
                let select_pos = if oob { -1 } else { i };
                let mut idx = 0;
                let mut removed = false;
                while self.selection_at(w, idx) >= 0 {
                    if self.selection_at(w, idx) == select_pos {
                        self.remove_selection(w, idx);
                        removed = true;
                        break;
                    }
                    idx += 1;
                }
                if !removed {
                    self.set_selection_at(w, idx, select_pos);
                    self.set_selection_at(w, idx + 1, -1);
                }
                self.sys(host, owner, GLM_SELECTED, w, select_pos as isize);
            }
            GWM_RIGHT_UP => self.list_box_right_up(host, w, m),
            GWM_WHEEL_DOWN => {
                let l = self.ld(w);
                if l.down_button.is_some() && l.display_pos + l.display_height <= l.total_height {
                    self.adjust_display(host, w, 1, true);
                }
            }
            GWM_WHEEL_UP => {
                let l = self.ld(w);
                if l.up_button.is_some() && l.display_pos > 0 {
                    self.adjust_display(host, w, -1, true);
                }
            }
            GWM_MOUSE_ENTERING | GWM_MOUSE_LEAVING | GWM_LEFT_DRAG => {
                self.list_box_track(host, w, m.msg)
            }
            GWM_LEFT_DOWN => {
                self.audio_feedback(host, w);
                return Handled::Handled;
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    // ---- the system callback -----------------------------------------------------------------------

    /// `winSetSize` with the resize message to the window's system callback.
    pub fn win_set_size_msg(&mut self, host: &mut dyn GuiHost, w: WinId, width: i32, height: i32) {
        self.win_set_size(w, width, height);
        self.send_system_msg(
            host,
            Some(w),
            &mut Msg::new(GGM_RESIZED, width as isize, height as isize),
        );
    }

    pub(crate) fn list_box_system(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        if self.list_data(w).is_none() {
            return Handled::Ignored;
        }
        let owner = self.owner_of(w);
        match m.msg {
            GGM_SET_LABEL => {
                let t = m.text.clone();
                self.win_set_text(w, &t);
            }
            GLM_GET_TEXT => {
                // d1 the column, d2 the row; the text is answered in `text` and the colour in `ret`.
                let (text, color) = self.list_box_get_text(w, m.d2 as i32, m.d1 as i32);
                m.text = text;
                m.ret = color as isize;
            }
            GBM_SELECTED | GGM_LEFT_DRAG => {
                let l = self.ld(w);
                if m.from.is_some() && m.from == l.up_button {
                    if l.display_pos > 0 {
                        self.adjust_display(host, w, -1, true);
                    }
                } else if m.from.is_some() && m.from == l.down_button {
                    if l.display_pos + l.display_height <= l.total_height {
                        self.adjust_display(host, w, 1, true);
                    }
                }
            }
            GLM_DEL_ALL => {
                let l = self.ld_mut(w);
                for r in l.rows.iter_mut() {
                    *r = ListRow::default();
                }
                if m.d1 != GP_DONT_UPDATE {
                    l.display_pos = 0;
                }
                if l.multi_select {
                    for s in l.selections.iter_mut() {
                        *s = -1;
                    }
                } else {
                    l.select_pos = -1;
                }
                l.insert_pos = 0;
                l.end_pos = 0;
                l.total_height = 0;
                self.adjust_display(host, w, 0, true);
            }
            GLM_DEL_ENTRY => {
                let at = m.d1 as i32;
                let l = self.ld_mut(w);
                if l.end_pos <= at || at < 0 {
                    return Handled::Handled;
                }
                // The cells go; the rows after the deleted one move up, and the last place
                // keeps what it held (the row heights are not cleared either).
                l.rows[at as usize].cells = None;
                let end = l.end_pos as usize;
                for k in at as usize..end - 1 {
                    l.rows[k] = l.rows[k + 1].clone();
                }
                l.end_pos -= 1;
                l.insert_pos = l.end_pos;
                if l.multi_select {
                    let mut i = 0;
                    while l.selections.get(i).copied().unwrap_or(-1) >= 0 {
                        let s = l.selections[i];
                        if at < s {
                            l.selections[i] -= 1;
                        } else if at == s {
                            let n = l.selections.len();
                            for k in i..n - 1 {
                                l.selections[k] = l.selections[k + 1];
                            }
                            l.selections[n - 1] = -1;
                            // `i--` then `i++`: the same place again.
                            continue;
                        }
                        i += 1;
                    }
                } else if at < l.select_pos {
                    l.select_pos -= 1;
                } else if at == l.select_pos {
                    l.select_pos = -1;
                }
                self.compute_total_height(host, w);
            }
            GLM_ADD_ENTRY => {
                if let Some(mut add) = m.add.take() {
                    let color = m.d2 as u32;
                    m.ret = self.list_box_add(host, w, &mut add, color) as isize;
                    m.add = Some(add);
                }
            }
            GLM_TOGGLE_MULTI_SELECTION => {
                let at = m.d1 as i32;
                if at < 0 {
                    let l = self.ld_mut(w);
                    if l.multi_select {
                        for s in l.selections.iter_mut() {
                            *s = -1;
                        }
                    }
                    return Handled::Handled;
                }
                let has_cell = self
                    .ld(w)
                    .rows
                    .get(at as usize)
                    .map(|r| r.cells.is_some())
                    .unwrap_or(false);
                if !has_cell {
                    return Handled::Handled;
                }
                if self.ld(w).multi_select {
                    let mut i = 0;
                    let mut removed = false;
                    while self.selection_at(w, i) >= 0 {
                        if self.selection_at(w, i) == at {
                            self.remove_selection(w, i);
                            removed = true;
                            break;
                        }
                        i += 1;
                    }
                    if !removed {
                        self.set_selection_at(w, i, at);
                        self.set_selection_at(w, i + 1, -1);
                    }
                }
            }
            GLM_SET_SELECTION => return self.list_box_set_selection_msg(host, w, m),
            GLM_SCROLL_BUFFER => {
                let n = m.d1 as i32;
                if self.ld(w).end_pos < n || n < 0 {
                    return Handled::Handled;
                }
                {
                    let l = self.ld_mut(w);
                    let (n_u, end) = (n as usize, l.end_pos as usize);
                    for r in l.rows.iter_mut().take(n_u) {
                        r.cells = None;
                    }
                    for k in 0..end - n_u {
                        l.rows[k] = l.rows[k + n_u].clone();
                    }
                    l.end_pos -= n;
                    l.insert_pos = l.end_pos;
                    for i in 0..n_u {
                        if let Some(r) = l.rows.get_mut(l.end_pos as usize + i) {
                            r.cells = None;
                        }
                    }
                    if l.multi_select {
                        let mut i = 0;
                        while l.selections.get(i).copied().unwrap_or(-1) >= 0 {
                            if n >= l.selections[i] {
                                l.selections[i] -= n;
                            } else {
                                let len = l.selections.len();
                                for k in i..len - 1 {
                                    l.selections[k] = l.selections[k + 1];
                                }
                                l.selections[len - 1] = -1;
                                continue;
                            }
                            i += 1;
                        }
                    } else if l.select_pos > 0 {
                        l.select_pos -= n;
                    }
                }
                if self.ld(w).display_pos > 0 {
                    self.adjust_display(host, w, -n, true);
                }
                self.compute_total_height(host, w);
            }
            GLM_GET_SELECTION => {
                m.list = self.list_box_get_selected(w);
                m.d2 = m.list.first().copied().unwrap_or(-1) as isize;
            }
            GLM_SET_UP_BUTTON => self.ld_mut(w).up_button = m.from,
            GLM_SET_DOWN_BUTTON => self.ld_mut(w).down_button = m.from,
            GLM_SET_SLIDER => self.ld_mut(w).slider = m.from,
            GWM_CREATE => {}
            GGM_RESIZED => self.list_box_resized(host, w, m.d1 as i32, m.d2 as i32),
            GLM_UPDATE_DISPLAY => {
                let at = m.d1 as i32;
                let pos = if at > 0 {
                    self.row_height_at(w, at - 1) + 1
                } else {
                    0
                };
                let l = self.ld_mut(w);
                l.display_pos = pos;
                if l.display_pos + l.display_height >= l.total_height {
                    l.display_pos = l.total_height - l.display_height;
                }
                self.adjust_display(host, w, 0, true);
            }
            GWM_DESTROY => {}
            GWM_INPUT_FOCUS => {
                if m.d1 == 0 {
                    self.clear_state(w, WIN_STATE_HILITED);
                } else {
                    self.set_state(w, WIN_STATE_HILITED);
                }
                let id = self.windows[w.0].id as isize;
                self.sys_i(host, owner, GGM_FOCUS_CHANGE, m.d1, id);
                m.d2 = 1;
            }
            GSM_SLIDER_TRACK => {
                let Some(s) = self.ld(w).slider else {
                    return Handled::Handled;
                };
                let max_val = self.slider(s).max_val;
                let l = self.ld_mut(w);
                l.display_pos = max_val - m.d2 as i32;
                if l.display_pos > l.total_height - l.display_height + 1 {
                    l.display_pos = l.total_height - l.display_height + 1;
                }
                if l.display_pos < 0 {
                    l.display_pos = 0;
                }
                self.adjust_display(host, w, 0, false);
            }
            GLM_SET_ITEM_DATA => {
                // d1 the column, d2 the row, `ret` the data.
                let (col, row, data) = (m.d1 as i32, m.d2 as i32, m.ret);
                self.list_box_set_item_data(w, data, row, col);
            }
            GLM_GET_ITEM_DATA => {
                m.ret = self.list_box_get_item_data(w, m.d2 as i32, m.d1 as i32);
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// `GLM_SET_SELECTION`.
    fn list_box_set_selection_msg(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let owner = self.owner_of(w);
        let count = m.d2 as i32;
        let first = m.list.first().copied().unwrap_or(-1);
        let (length, multi) = {
            let l = self.ld(w);
            (l.list_length, l.multi_select)
        };
        if first < 0 || length <= first {
            {
                let l = self.ld_mut(w);
                if multi {
                    for s in l.selections.iter_mut() {
                        *s = -1;
                    }
                } else {
                    l.select_pos = -1;
                }
            }
            let sel = self.ld(w).select_pos;
            self.sys(host, owner, GLM_SELECTED, w, sel as isize);
            return Handled::Handled;
        }
        if multi {
            let end = self.ld(w).end_pos;
            let mut i = 0;
            while i < count && i < end {
                let s = m.list.get(i as usize).copied().unwrap_or(-1);
                if length <= s {
                    break;
                }
                let has_cell = s >= 0
                    && self
                        .ld(w)
                        .rows
                        .get(s as usize)
                        .map(|r| r.cells.is_some())
                        .unwrap_or(false);
                if !has_cell {
                    break;
                }
                self.set_selection_at(w, i as usize, s);
                i += 1;
            }
            self.set_selection_at(w, i as usize, -1);
        } else {
            let has_cell = self
                .ld(w)
                .rows
                .get(first as usize)
                .map(|r| r.cells.is_some())
                .unwrap_or(false);
            if !has_cell {
                return Handled::Handled;
            }
            self.ld_mut(w).select_pos = first;
            let in_combo = self.windows[w.0]
                .parent
                .map(|p| bit(self.windows[p.0].style, GWS_COMBO_BOX))
                .unwrap_or(false);
            if in_combo {
                self.sys(host, owner, GLM_SELECTED, w, first as isize);
                return Handled::Handled;
            }
            let (height_at, display_pos, display_height) = {
                let l = self.ld(w);
                (
                    self.row_height_at(w, first),
                    l.display_pos,
                    l.display_height,
                )
            };
            if height_at < display_pos {
                self.list_box_system(
                    host,
                    w,
                    &mut Msg::new(GLM_UPDATE_DISPLAY, first as isize, 0),
                );
            } else if height_at > display_pos + display_height {
                self.ld_mut(w).display_pos = if first > 0 {
                    height_at - display_height
                } else {
                    0
                };
                self.adjust_display(host, w, 0, true);
            }
        }
        let sel = self.ld(w).select_pos;
        self.sys(host, owner, GLM_SELECTED, w, sel as isize);
        Handled::Handled
    }

    /// `GGM_RESIZED` of a list box.
    fn list_box_resized(&mut self, host: &mut dyn GuiHost, w: WinId, width: i32, height: i32) {
        let l = self.ld(w).clone();
        let size_of = |mgr: &WindowManager, c: Option<WinId>| {
            c.map(|c| mgr.windows[c.0].size).unwrap_or((0, 0))
        };
        let down = size_of(self, l.down_button);
        let up = size_of(self, l.up_button);
        let slider = size_of(self, l.slider);
        if let Some(u) = l.up_button {
            self.win_set_position(u, width - up.0 - 2, 2);
        }
        if let Some(d) = l.down_button {
            self.win_set_position(d, width - down.0 - 2, height - down.1 - 2);
        }
        if let Some(s) = l.slider {
            self.win_set_size_msg(host, s, slider.0, height - 2 * up.1 - 6);
            self.win_set_position(s, width - slider.0 - 2, up.1 + 3);
        }
        let mut display_height = height;
        if !self.windows[w.0].text.is_empty() {
            display_height -= self.font_height_of(host, w);
        }
        self.ld_mut(w).display_height = display_height;
        let slider_w = l.slider.map(|s| self.windows[s.0].size.0).unwrap_or(0);
        if l.columns == 1 {
            self.ld_mut(w).column_width = vec![width - slider_w];
        } else if !l.column_width_percentage.is_empty() && !l.column_width.is_empty() {
            let total = width - slider_w;
            let cw: Vec<i32> = (0..l.columns as usize)
                .map(|i| l.column_width_percentage.get(i).copied().unwrap_or(0) * total / 100)
                .collect();
            self.ld_mut(w).column_width = cw;
        } else {
            return;
        }
        self.compute_total_height(host, w);
    }

    // ---- the combo box -------------------------------------------------------------------------------

    /// `HideListBox`.
    fn combo_hide_list(&mut self, host: &mut dyn GuiHost, w: WinId) {
        let c = self.cd(w);
        let Some(list) = c.list_box else { return };
        if !self.windows[list.0].has_status(WIN_STATUS_HIDDEN) {
            self.win_hide(list, true);
            let edit_h = c.edit_box.map(|e| self.windows[e.0].size.1).unwrap_or(0);
            let width = self.windows[w.0].size.0;
            self.win_set_size_msg(host, w, width, edit_h);
        }
    }

    /// The list of a combo box under its scroll bar rule: the buttons show only when the
    /// entries do not all fit.
    fn combo_scroll_parts(&mut self, list: WinId, hide: bool) {
        let l = self.ld(list).clone();
        for p in [l.up_button, l.down_button, l.slider].into_iter().flatten() {
            self.win_hide(p, hide);
        }
    }

    pub(crate) fn combo_box_input(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let c = self.cd(w);
        let owner = self.owner_of(w);
        match m.msg {
            GWM_CHAR => {
                let down = m.d2 as i32 & KEY_STATE_DOWN != 0;
                match m.d1 as i32 {
                    KEY_DOWN | KEY_RIGHT | KEY_TAB => {
                        if down {
                            self.win_next_tab(host, w);
                        }
                    }
                    KEY_UP | KEY_LEFT => {
                        if down {
                            self.win_prev_tab(host, w);
                        }
                    }
                    _ => {
                        let mut fwd = Msg::new(GWM_CHAR, m.d1, m.d2);
                        return self.send_input_msg(host, c.edit_box, &mut fwd);
                    }
                }
            }
            GWM_WHEEL_DOWN | GWM_WHEEL_UP | GWM_RIGHT_UP => {}
            GWM_LEFT_UP => self.combo_toggle_list(host, w, true),
            // The enter and leave cases of the reference are commented out.
            GWM_LEFT_DRAG => {
                if bit(self.windows[w.0].style, GWS_MOUSE_TRACK) {
                    self.sys(host, owner, GGM_LEFT_DRAG, w, 0);
                }
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    /// What a click on the combo box or its drop-down button does to the list.
    fn combo_toggle_list(&mut self, host: &mut dyn GuiHost, w: WinId, click_sound: bool) {
        self.cd_mut(w).dont_hide = false;
        if click_sound {
            host.sound("GUIClick");
        }
        let c = self.cd(w);
        let Some(list) = c.list_box else { return };
        self.win_set_lone_window_msg_set(host, w);
        if self.windows[list.0].has_status(WIN_STATUS_HIDDEN) {
            self.win_hide(list, false);
            let win_size = self.windows[w.0].size;
            let multiplier;
            if c.entry_count <= c.max_display {
                multiplier = c.entry_count;
                self.combo_scroll_parts(list, true);
            } else {
                multiplier = c.max_display;
                self.combo_scroll_parts(list, false);
            }
            let list_x = win_size.0;
            let font_h = self.font_height_of(host, list);
            let new_h = font_h * multiplier + multiplier * 2 + 4;
            self.win_set_size_msg(host, w, win_size.0, win_size.1 + new_h);
            self.win_set_position(list, 0, win_size.1);
            self.win_set_size_msg(host, list, list_x, new_h);
        } else {
            self.combo_hide_list(host, w);
        }
    }

    /// `winSetLoneWindow( window )`: the old lone window is sent `GGM_CLOSE`.
    fn win_set_lone_window_msg_set(&mut self, host: &mut dyn GuiHost, w: WinId) {
        self.win_set_lone_window_msg(host, Some(w));
    }

    pub(crate) fn combo_box_system(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        let Some(c) = self.combo_data(w).cloned() else {
            return Handled::Ignored;
        };
        let owner = self.owner_of(w);
        match m.msg {
            GGM_SET_LABEL => {
                let t = m.text.clone();
                self.win_set_text(w, &t);
            }
            GCM_GET_TEXT => {
                if let Some(e) = c.edit_box {
                    m.text = self.combo_text(e);
                }
            }
            GCM_SET_TEXT => {
                if let Some(e) = c.edit_box {
                    let t = m.text.clone();
                    self.text_entry_set_text(host, e, &t);
                }
            }
            GEM_UPDATE_TEXT => {
                self.sys(host, owner, GCM_UPDATE_TEXT, w, 0);
                if let Some(l) = c.list_box {
                    self.list_box_set_selected(host, l, -1);
                    self.combo_hide_list(host, w);
                }
            }
            GEM_EDIT_DONE => {
                if m.from.is_some() && m.from == c.edit_box {
                    self.combo_hide_list(host, w);
                    self.sys(host, owner, GCM_SELECTED, w, 0);
                }
            }
            GCM_SET_SELECTION => {
                if let Some(l) = c.list_box {
                    if !self.windows[l.0].has_status(WIN_STATUS_HIDDEN) && m.d2 != 0 {
                        self.cd_mut(w).dont_hide = true;
                    }
                    self.list_box_set_selected(host, l, m.d1 as i32);
                }
            }
            GCM_GET_SELECTION => {
                m.d2 = match c.list_box {
                    Some(l) => {
                        self.list_box_get_selected(l).first().copied().unwrap_or(-1) as isize
                    }
                    None => -1,
                };
            }
            GCM_SET_ITEM_DATA => {
                if let Some(l) = c.list_box {
                    self.list_box_set_item_data(l, m.ret, m.d1 as i32, 0);
                }
            }
            GCM_GET_ITEM_DATA => {
                if let Some(l) = c.list_box {
                    m.ret = self.list_box_get_item_data(l, m.d1 as i32, 0);
                }
            }
            GLM_SELECTED => {
                if m.from.is_some() && m.from == c.list_box {
                    if c.dont_hide {
                        self.cd_mut(w).dont_hide = false;
                    } else {
                        self.combo_hide_list(host, w);
                    }
                    if m.d2 == -1 {
                        return Handled::Handled;
                    }
                    let (text, _color) =
                        self.list_box_get_text(c.list_box.unwrap(), m.d2 as i32, 0);
                    if let Some(e) = c.edit_box {
                        self.text_entry_set_text(host, e, &text);
                    }
                    self.sys(host, owner, GCM_SELECTED, w, 0);
                }
            }
            GGM_LEFT_DRAG | GCM_DEL_ENTRY | GWM_CREATE | GWM_DESTROY => {}
            GCM_DEL_ALL => {
                if let Some(l) = c.list_box {
                    self.list_box_reset(host, l);
                }
                if let Some(e) = c.edit_box {
                    self.text_entry_set_text(host, e, "");
                }
                self.cd_mut(w).entry_count = 0;
            }
            GGM_CLOSE => self.combo_hide_list(host, w),
            GCM_ADD_ENTRY => {
                m.ret = -1;
                let Some(list) = c.list_box else {
                    return Handled::Handled;
                };
                self.cd_mut(w).entry_count += 1;
                let entry_count = self.cd(w).entry_count;
                let length = self.ld(list).list_length;
                if entry_count >= length {
                    self.list_box_set_list_length(host, list, length * 2);
                }
                let color = m.d2 as u32;
                let text = m.text.clone();
                let added = self.list_box_add_entry_text(host, list, &text, color, -1, 0, true);
                let win_size = self.windows[w.0].size;
                let edit_h = c.edit_box.map(|e| self.windows[e.0].size.1).unwrap_or(0);
                let multiplier;
                let list_x;
                if entry_count <= c.max_display {
                    multiplier = entry_count;
                    list_x = win_size.0 + 16;
                    self.combo_scroll_parts(list, true);
                } else {
                    multiplier = c.max_display;
                    list_x = win_size.0;
                    self.combo_scroll_parts(list, false);
                }
                let font_h = self.font_height_of(host, list);
                let new_h = font_h * multiplier + multiplier * 2 + 4;
                self.win_set_position(list, 0, edit_h);
                self.win_set_size_msg(host, list, list_x, new_h);
                m.ret = added as isize;
            }
            GGM_RESIZED => {
                let (width, height) = (m.d1 as i32, m.d2 as i32);
                let drop_size = c
                    .drop_down_button
                    .map(|d| self.windows[d.0].size)
                    .unwrap_or((0, 0));
                if let Some(l) = c.list_box {
                    if self.windows[l.0].has_status(WIN_STATUS_HIDDEN) {
                        self.win_set_size_msg(host, l, width, height);
                        if let Some(d) = c.drop_down_button {
                            self.win_set_position(d, width - drop_size.0, 0);
                        }
                        if let Some(e) = c.edit_box {
                            self.win_set_position(e, 0, 0);
                            self.win_set_size_msg(host, e, width - drop_size.0, height);
                        }
                    }
                }
            }
            GWM_INPUT_FOCUS => {
                if m.d1 == 0 {
                    self.clear_state(w, WIN_STATE_HILITED);
                } else {
                    self.set_state(w, WIN_STATE_HILITED);
                }
                let id = self.windows[w.0].id as isize;
                self.sys_i(host, owner, GGM_FOCUS_CHANGE, m.d1, id);
                let mut ask = Msg::new(GWM_INPUT_FOCUS, m.d1, 0);
                self.send_system_msg(host, c.edit_box, &mut ask);
                m.d2 = 1;
            }
            GBM_SELECTED => {
                if m.from.is_some() && m.from == c.drop_down_button {
                    self.combo_toggle_list(host, w, false);
                }
            }
            _ => return Handled::Ignored,
        }
        Handled::Handled
    }

    fn combo_text(&self, edit: WinId) -> String {
        match &self.windows[edit.0].user {
            UserData::Entry(e) => e.text.iter().collect(),
            _ => String::new(),
        }
    }

    // ---- the calls of the screens (`GadgetComboBox*`) ---------------------------------------------

    /// `GadgetComboBoxAddEntry`: the row the entry went to, or -1.
    pub fn combo_box_add_entry(
        &mut self,
        host: &mut dyn GuiHost,
        w: WinId,
        text: &str,
        color: u32,
    ) -> i32 {
        let mut m = Msg::new(GCM_ADD_ENTRY, 0, color as isize);
        m.text = text.to_string();
        self.int_result(host, w, &mut m)
    }

    /// `GadgetComboBoxGetText`.
    pub fn combo_box_get_text(&self, w: WinId) -> String {
        match self.combo_data(w).and_then(|c| c.edit_box) {
            Some(e) => self.combo_text(e),
            None => String::new(),
        }
    }

    /// `GadgetComboBoxReset`.
    pub fn combo_box_reset(&mut self, host: &mut dyn GuiHost, w: WinId) {
        self.send_system_msg(host, Some(w), &mut Msg::new(GCM_DEL_ALL, 0, 0));
    }

    /// `GadgetComboBoxHideList`.
    pub fn combo_box_hide_list(&mut self, host: &mut dyn GuiHost, w: WinId) {
        self.send_system_msg(host, Some(w), &mut Msg::new(GGM_CLOSE, 0, 0));
    }
}
