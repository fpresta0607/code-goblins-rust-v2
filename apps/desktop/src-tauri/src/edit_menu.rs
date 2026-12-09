use tauri::{
    Manager, Runtime,
    menu::{Submenu, SubmenuBuilder},
};

pub const IS_SHOWN: bool = cfg!(target_os = "macos");
pub const TITLE: &str = "Edit";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Undo,
    Redo,
    Separator,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

pub const ENTRIES: [Entry; 7] = [
    Entry::Undo,
    Entry::Redo,
    Entry::Separator,
    Entry::Cut,
    Entry::Copy,
    Entry::Paste,
    Entry::SelectAll,
];

pub fn build<R: Runtime, M: Manager<R>>(manager: &M) -> tauri::Result<Submenu<R>> {
    ENTRIES
        .iter()
        .fold(
            SubmenuBuilder::new(manager, TITLE),
            |menu, entry| match entry {
                Entry::Undo => menu.undo(),
                Entry::Redo => menu.redo(),
                Entry::Separator => menu.separator(),
                Entry::Cut => menu.cut(),
                Entry::Copy => menu.copy(),
                Entry::Paste => menu.paste(),
                Entry::SelectAll => menu.select_all(),
            },
        )
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edit_menu_holds_undo_redo_cut_copy_paste_and_select_all_in_the_mac_order() {
        assert_eq!(
            ENTRIES,
            [
                Entry::Undo,
                Entry::Redo,
                Entry::Separator,
                Entry::Cut,
                Entry::Copy,
                Entry::Paste,
                Entry::SelectAll,
            ]
        );
    }
}
