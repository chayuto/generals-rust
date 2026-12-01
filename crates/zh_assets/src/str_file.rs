//! Text string tables, the `.str` path next to `.csf`
//! (`GameTextManager::parseStringFile`, `parseMapStringFile`, `readToEndOfQuote`,
//! `translateCopy`, `stripSpaces`, `removeLeadingAndTrailing` and `readLine` in
//! `vendor/GeneralsX/Core/GameEngine/Source/GameClient/GameText.cpp`).
//!
//! The format is a label line, one quoted string that may span lines and may be
//! followed by a speech file name, and an `END` line. Everything the engine
//! would flag with `DEBUG_CRASH` or silently drop is kept in [`StrFile::notes`].

/// `MAX_UITEXT_LENGTH`.
const MAX_UITEXT_LENGTH: usize = 10 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StringInfo {
    pub label: String,
    /// One UTF-16 unit per source byte, escapes resolved and spaces stripped.
    pub text: Vec<u16>,
    /// The speech file name after the closing quote, with the engine's trailing `e`
    /// after a digit; empty when there is none.
    pub speech: String,
}

#[derive(Clone, Debug, Default)]
pub struct StrFile {
    pub entries: Vec<StringInfo>,
    /// `m_maxLabelLen`.
    pub max_label_len: usize,
    /// The return value of `parseStringFile`: false after an unexpected end of file.
    pub ok: bool,
    /// What the engine reports: repeated labels, a second string under one label,
    /// an unexpected end of file, lines longer than the engine's buffer.
    pub notes: Vec<String>,
    /// Non-blank, non-comment lines inside an entry that are neither a string nor
    /// `END`, which the engine skips without a word. Retail files comment an
    /// entry out with a leading `;` on its label, so the lines under it land here.
    pub ignored: usize,
}

/// `iswspace` over a byte of the C locale.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `removeLeadingAndTrailing`.
fn trim(line: &[u8]) -> &[u8] {
    let start = line
        .iter()
        .position(|&b| !is_space(b))
        .unwrap_or(line.len());
    let line = &line[start..];
    let end = line
        .iter()
        .rposition(|&b| !is_space(b))
        .map_or(0, |i| i + 1);
    &line[..end]
}

struct File<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> File<'a> {
    /// `readLine`: `None` at the end of the file with nothing read.
    fn read_line(&mut self, max: usize, notes: &mut Vec<String>) -> Option<&'a [u8]> {
        if self.at >= self.data.len() {
            return None;
        }
        let start = self.at;
        let mut n = 0;
        while n < max && self.at < self.data.len() {
            let b = self.data[self.at];
            self.at += 1;
            if b == b'\n' {
                return Some(&self.data[start..start + n]);
            }
            n += 1;
        }
        if n == max {
            notes.push("line longer than the read buffer".into());
        }
        Some(&self.data[start..start + n])
    }

    /// `readChar`: 0 at the end of the file.
    fn read_char(&mut self) -> u8 {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        b
    }
}

/// `readToEndOfQuote`. `rest` is the line after its opening quote, with the `\n`
/// the caller appends. Returns the raw text and the speech name.
fn read_to_end_of_quote(
    file: &mut File,
    rest: &[u8],
    notes: &mut Vec<String>,
) -> (Vec<u8>, String) {
    let mut out = Vec::new();
    let mut input = Some(0usize);
    let next = |file: &mut File, input: &mut Option<usize>| -> u8 {
        if let Some(i) = *input {
            if let Some(&b) = rest.get(i) {
                *input = Some(i + 1);
                return b;
            }
            *input = None;
        }
        file.read_char()
    };
    let mut slash = false;
    let mut max_buf_len = MAX_UITEXT_LENGTH;
    while max_buf_len != 0 {
        let mut ch = next(file, &mut input);
        // `ch == EOF`: the signed `Char` 0xFF.
        if ch == 0xFF {
            notes.push("0xFF byte inside a quoted string ends it unterminated".into());
            return (out, String::new());
        }
        if ch == b'\n' {
            slash = false;
            ch = b' ';
        } else if ch == b'\\' && !slash {
            slash = true;
        } else if ch == b'\\' && slash {
            slash = false;
        } else if ch == b'"' && !slash {
            break;
        } else {
            slash = false;
        }
        if is_space(ch) {
            ch = b' ';
        }
        out.push(ch);
        max_buf_len -= 1;
    }

    // The speech file name: state 0 skips spaces and `=`, state 1 takes
    // `[A-Za-z0-9_]`, state 2 ignores the rest of the line.
    let mut speech = Vec::new();
    let mut state = 0;
    loop {
        let ch = next(file, &mut input);
        if ch == b'\n' || ch == 0xFF {
            break;
        }
        if state == 0 {
            if is_space(ch) || ch == b'=' {
                continue;
            }
            state = 1;
        }
        if state == 1 {
            if ch.is_ascii_alphanumeric() || ch == b'_' {
                speech.push(ch);
                continue;
            }
            state = 2;
        }
    }
    if speech.last().is_some_and(u8::is_ascii_digit) {
        speech.push(b'e');
    }
    (out, speech.iter().map(|&b| b as char).collect())
}

/// `translateCopy` (without the debug-only word reversal) followed by `stripSpaces`.
fn translate(raw: &[u8]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    let mut slash = false;
    for &b in raw.iter().take_while(|&&b| b != 0) {
        if slash {
            slash = false;
            out.push(match b {
                b't' => b'\t',
                b'n' => b'\n',
                other => other,
            } as u16);
        } else if b != b'\\' {
            out.push(b as u16);
        } else {
            slash = true;
        }
    }

    // `stripSpaces`.
    let space = u16::from(b' ');
    let mut kept: Vec<u16> = Vec::new();
    let mut last = 0u16;
    let mut skip_all = true;
    for &ch in &out {
        if ch == space && (last == space || skip_all) {
            continue;
        }
        if ch == u16::from(b'\n') || ch == u16::from(b'\t') {
            if last == space {
                kept.pop();
            }
            skip_all = true;
            last = ch;
            kept.push(ch);
            continue;
        }
        last = ch;
        kept.push(ch);
        skip_all = false;
    }
    if last == space {
        kept.pop();
    }
    kept
}

/// `parseStringFile`, and `parseMapStringFile`, which differs only in the language filter.
pub fn parse(data: &[u8]) -> StrFile {
    let mut file = File { data, at: 0 };
    let mut out = StrFile {
        ok: true,
        ..StrFile::default()
    };
    let mut notes = Vec::new();
    'labels: while let Some(line) = file.read_line(MAX_UITEXT_LENGTH, &mut notes) {
        let label = trim(line);
        if label.is_empty() || label.starts_with(b"//") {
            continue;
        }
        let label: String = label.iter().map(|&b| b as char).collect();
        if out
            .entries
            .iter()
            .any(|e| e.label.eq_ignore_ascii_case(&label))
        {
            notes.push(format!("label {label:?} defined twice"));
        }
        out.max_label_len = out.max_label_len.max(label.len());
        let mut entry = StringInfo {
            label,
            text: Vec::new(),
            speech: String::new(),
        };
        let mut read_string = false;
        loop {
            let Some(line) = file.read_line(MAX_UITEXT_LENGTH - 1, &mut notes) else {
                notes.push(format!("unexpected end of file in {:?}", entry.label));
                out.ok = false;
                break 'labels;
            };
            let line = trim(line);
            if line.first() == Some(&b'"') {
                let mut rest = line[1..].to_vec();
                rest.push(b'\n');
                let (raw, speech) = read_to_end_of_quote(&mut file, &rest, &mut notes);
                if read_string {
                    notes.push(format!("label {:?} has more than one string", entry.label));
                } else {
                    entry.text = translate(&raw);
                    entry.speech = speech;
                    read_string = true;
                }
            } else if line.eq_ignore_ascii_case(b"END") {
                break;
            } else if !line.is_empty() && !line.starts_with(b"//") {
                out.ignored += 1;
            }
        }
        out.entries.push(entry);
    }
    out.notes = notes;
    out
}

impl StrFile {
    /// The entry for `label`, found as the sorted lookup table finds it (case-blind).
    pub fn get(&self, label: &str) -> Option<&StringInfo> {
        self.entries
            .iter()
            .find(|e| e.label.eq_ignore_ascii_case(label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &StringInfo) -> String {
        t.text.iter().map(|&u| u as u8 as char).collect()
    }

    #[test]
    fn labels_strings_speech_and_escapes() {
        let f = parse(
            b"// comment\r\nMP:Hello\r\n  \"Hello,   \\\"world\\\"\\n  next\\\\\" = snd1\r\nEND\r\n\r\nB\r\n\"two\r\nlines\"\r\nEND\r\n",
        );
        assert!(f.ok && f.notes.is_empty(), "{:?}", f.notes);
        assert_eq!(f.entries.len(), 2);
        assert_eq!(s(&f.entries[0]), "Hello, \"world\"\nnext\\");
        assert_eq!(f.entries[0].speech, "snd1e");
        assert_eq!(s(&f.entries[1]), "two lines");
        assert_eq!(f.max_label_len, 8);
        assert!(f.get("mp:hello").is_some());
    }

    #[test]
    fn anomalies_are_reported() {
        let f = parse(b"A\n\"x\"\n\"y\"\nstray\nEND\nA\n\"z\"\n");
        assert!(!f.ok);
        assert_eq!(f.notes.len(), 3, "{:?}", f.notes);
        assert_eq!(f.ignored, 1);
        assert_eq!(s(&f.entries[0]), "x");
    }
}
