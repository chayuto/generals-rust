//! The list box and combo box gadgets (slice U2): not ported. A list box or combo box window
//! gets no sub-windows and its callbacks ignore every message.

use crate::gadget::*;
use crate::window::*;

#[derive(Clone, Debug, Default)]
pub struct ListData {}

#[derive(Clone, Debug, Default)]
pub struct ComboData {}

impl WindowManager {
    pub(crate) fn create_list_box(&mut self, _win: WinId, _gadget: &GadgetData) {}
    pub(crate) fn create_combo_box(&mut self, _win: WinId, _gadget: &GadgetData) {}
    pub(crate) fn list_box_system(
        &mut self,
        _h: &mut dyn GuiHost,
        _w: WinId,
        _m: &mut Msg,
    ) -> Handled {
        Handled::Ignored
    }
    pub(crate) fn list_box_input(
        &mut self,
        _h: &mut dyn GuiHost,
        _w: WinId,
        _m: &mut Msg,
    ) -> Handled {
        Handled::Ignored
    }
    pub(crate) fn combo_box_system(
        &mut self,
        _h: &mut dyn GuiHost,
        _w: WinId,
        _m: &mut Msg,
    ) -> Handled {
        Handled::Ignored
    }
    pub(crate) fn combo_box_input(
        &mut self,
        _h: &mut dyn GuiHost,
        _w: WinId,
        _m: &mut Msg,
    ) -> Handled {
        Handled::Ignored
    }
}
