use gpui::{SharedString, actions};

actions!(menu, [SelectNext, SelectPrevious, Confirm, Cancel]);

pub enum MenuItem {
    Action { label: SharedString },
}
