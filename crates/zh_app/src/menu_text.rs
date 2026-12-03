//! The game's strings for the menus (`TheGameText->fetch`): `Data\English\Generals.csf` read into
//! a table by label (`GameText::init`, `GameText::fetch`).
//!
//! The text drawing of the windows is the renderer's; this table is only for the strings the menu
//! code itself puts into gadgets (the entries of the combo boxes and the lists, the map names).

use std::collections::BTreeMap;

use zh_assets::csf;

use crate::render::FileReader;

/// Where the strings live in the archives.
pub const GENERALS_CSF: &str = "Data\\English\\Generals.csf";

/// The strings by lower-case label.
#[derive(Debug, Clone, Default)]
pub struct MenuText {
    strings: BTreeMap<String, String>,
}

impl MenuText {
    /// An empty table: every `fetch` is a miss.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Reads the table from the game's files (an empty one when the file is missing).
    pub fn load(read: &FileReader) -> Self {
        read(GENERALS_CSF)
            .and_then(|bytes| csf::parse(&bytes).ok())
            .map(|csf| Self::from_csf(&csf))
            .unwrap_or_default()
    }

    pub fn from_csf(csf: &csf::Csf) -> Self {
        let strings = csf
            .entries
            .iter()
            .map(|e| {
                (
                    e.label.to_ascii_lowercase(),
                    String::from_utf16_lossy(&e.text),
                )
            })
            .collect();
        Self { strings }
    }

    /// Adds one string (tests and fallbacks).
    pub fn insert(&mut self, label: &str, text: &str) {
        self.strings
            .insert(label.to_ascii_lowercase(), text.to_owned());
    }

    /// `GameText::fetch`: the string of a label.
    pub fn fetch(&self, label: &str) -> Option<String> {
        self.strings.get(&label.to_ascii_lowercase()).cloned()
    }

    /// The string of a label, or the label itself (what the reference shows for a missing one).
    pub fn text(&self, label: &str) -> String {
        self.fetch(label).unwrap_or_else(|| label.to_owned())
    }

    pub fn len(&self) -> usize {
        self.strings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_found_without_regard_to_case() {
        let mut t = MenuText::empty();
        t.insert("GUI:Start", "Start");
        assert_eq!(t.fetch("gui:start").as_deref(), Some("Start"));
        assert_eq!(t.text("GUI:Missing"), "GUI:Missing");
    }
}
