//! One lookup in a compiled string table (`Generals.csf`), as `TheGameText->fetch`
//! answers from it (`GameTextManager::parseCSF`). The simulation keeps a few of
//! these strings in its saved state.
//!
//! Omitted: `Generals.str`, which the reference reads in place of the table when it
//! is there, and the collapsing of spaces in a fetched string.

/// `Some(next)` and the four bytes at `at`, when the file has them.
fn word(bytes: &[u8], at: usize) -> Option<(u32, usize)> {
    let end = at.checked_add(4)?;
    let found = bytes.get(at..end)?.try_into().ok()?;
    Some((u32::from_le_bytes(found), end))
}

/// `length` bytes at `at`.
fn run(bytes: &[u8], at: usize, length: usize) -> Option<(&[u8], usize)> {
    let end = at.checked_add(length)?;
    Some((bytes.get(at..end)?, end))
}

const fn id(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// The first string of `label`, whose case does not matter. `None` when the table
/// lacks it or is cut short before it.
pub fn csf_fetch(bytes: &[u8], label: &str) -> Option<Vec<u16>> {
    // The header: id, version, label and string counts, a skipped word, language.
    let (magic, _) = word(bytes, 0)?;
    if magic != id(b"CSF ") {
        return None;
    }
    let mut at = 24;
    while let Some((kind, next)) = word(bytes, at) {
        if kind != id(b"LBL ") {
            return None;
        }
        let (strings, next) = word(bytes, next)?;
        let (length, next) = word(bytes, next)?;
        let (name, mut next) = run(bytes, next, length as usize)?;
        let wanted = name.eq_ignore_ascii_case(label.as_bytes());
        for index in 0..strings {
            let (kind, after) = word(bytes, next)?;
            if kind != id(b"STR ") && kind != id(b"STRW") {
                return None;
            }
            let (length, after) = word(bytes, after)?;
            let (text, mut after) = run(bytes, after, (length as usize).checked_mul(2)?)?;
            if wanted && index == 0 {
                // Each unit is stored complemented.
                return Some(
                    text.chunks_exact(2)
                        .map(|pair| !u16::from_le_bytes([pair[0], pair[1]]))
                        .collect(),
                );
            }
            if kind == id(b"STRW") {
                let (length, wave) = word(bytes, after)?;
                after = run(bytes, wave, length as usize)?.1;
            }
            next = after;
        }
        at = next;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(labels: &[(&str, &str, Option<&str>)]) -> Vec<u8> {
        let mut out = Vec::new();
        for value in [
            id(b"CSF "),
            3,
            labels.len() as u32,
            labels.len() as u32,
            0,
            0,
        ] {
            out.extend(value.to_le_bytes());
        }
        for &(label, text, wave) in labels {
            for value in [id(b"LBL "), 1, label.len() as u32] {
                out.extend(value.to_le_bytes());
            }
            out.extend(label.as_bytes());
            let kind = id(if wave.is_some() { b"STRW" } else { b"STR " });
            out.extend(kind.to_le_bytes());
            out.extend((text.encode_utf16().count() as u32).to_le_bytes());
            for unit in text.encode_utf16() {
                out.extend((!unit).to_le_bytes());
            }
            if let Some(wave) = wave {
                out.extend((wave.len() as u32).to_le_bytes());
                out.extend(wave.as_bytes());
            }
        }
        out
    }

    #[test]
    fn fetches_a_label_after_one_with_a_wave() {
        let bytes = table(&[("A:One", "first", Some("sound")), ("A:Two", "second", None)]);
        let units = |s: &str| Some(s.encode_utf16().collect::<Vec<_>>());
        assert_eq!(csf_fetch(&bytes, "a:two"), units("second"));
        assert_eq!(csf_fetch(&bytes, "A:One"), units("first"));
        assert_eq!(csf_fetch(&bytes, "A:Three"), None);
        assert_eq!(csf_fetch(&bytes[..bytes.len() - 1], "A:Two"), None);
        assert_eq!(csf_fetch(&bytes[4..], "A:One"), None);
    }
}
