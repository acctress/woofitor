use gpui::{SharedString, actions};

actions!(menu, [SelectNext, SelectPrevious, Confirm, Cancel]);

#[allow(dead_code)]
pub enum MenuItem {
    Action { label: SharedString },
}
