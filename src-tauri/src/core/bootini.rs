// ./src-tauri/src/core/bootini.rs
//! A line-preserving reader and editor for Hekate's boot menu files (`bootloader/hekate_ipl.ini` and `bootloader/ini/*.ini`).
//! Operational Notes: the file is kept as its own lines, each with the exact line ending it had (`\r\n`, `\n`, or none on the
//! last line), so writing a file nobody edited gives back the same bytes, a BOM stays where it was, mixed line endings stay mixed
//! and every comment, unknown key, duplicate key and caption survives. Nothing is parsed into a model and written back: the model
//! (`Block`) is only a view of those lines, and an edit changes or inserts the few lines it is about. The shapes follow Hekate's own
//! reader: `[Name]` starts an entry, `{text}` is a caption (a label shown between entries), `#` starts a comment, `key=value` is a
//! setting; the section called exactly `config` holds the loader's settings and is never an entry. A caption directly above a
//! `[Name]` line belongs to that entry's block (it moves with it); a caption that is not directly above a header stays inside the
//! block above it. When a key is repeated Hekate reads them in order, so the LAST one wins and is the one an edit changes.
use std::collections::BTreeMap;

/// One line of the file: its text without the line ending, and the line ending it had (`""` only on the last line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub eol: String,
}

impl Line {
    fn new(text: impl Into<String>, eol: &str) -> Self {
        Self {
            text: text.into(),
            eol: eol.to_string(),
        }
    }
}

/// What a line is, read from its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineKind {
    Blank,
    Comment,
    /// `{text}`: the text between the braces (a caption may hold braces of its own).
    Caption(String),
    /// `[name]`: the text between the brackets, exactly as written.
    Header(String),
    Pair {
        key: String,
        value: String,
    },
    /// Anything else: kept, never edited.
    Other,
}

/// Reads one line (its BOM, when it has one, is not part of what it says).
pub fn classify(text: &str) -> LineKind {
    let trimmed = text.trim_start_matches('\u{feff}').trim();
    let Some(first) = trimmed.chars().next() else {
        return LineKind::Blank;
    };
    match first {
        '#' | ';' => LineKind::Comment,
        '[' => match trimmed.find(']') {
            Some(end) => LineKind::Header(trimmed[1..end].to_string()),
            None => LineKind::Other,
        },
        '{' => {
            let inner = trimmed[1..].trim_end();
            let inner = inner.strip_suffix('}').unwrap_or(inner);
            LineKind::Caption(inner.to_string())
        }
        _ => match trimmed.split_once('=') {
            Some((key, value)) if !key.trim().is_empty() => LineKind::Pair {
                key: key.trim().to_string(),
                value: value.trim().to_string(),
            },
            _ => LineKind::Other,
        },
    }
}

/// One section of the file: its captions (directly above), its `[Name]` line and everything up to the next block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Stays the same while the block is moved or edited, so a caller can find it again.
    pub uid: u32,
    pub lines: Vec<Line>,
    /// The index in `lines` of the `[Name]` line (everything before it is a caption).
    pub header: usize,
}

impl Block {
    pub fn name(&self) -> String {
        match classify(&self.lines[self.header].text) {
            LineKind::Header(name) => name,
            _ => String::new(),
        }
    }

    /// Hekate compares the name with `config` exactly.
    pub fn is_config(&self) -> bool {
        self.name() == "config"
    }

    /// The caption directly above the entry (the one nearest to the `[Name]` line), without its braces.
    pub fn caption(&self) -> Option<String> {
        self.lines[..self.header]
            .iter()
            .rev()
            .find_map(|l| match classify(&l.text) {
                LineKind::Caption(text) => Some(text),
                _ => None,
            })
    }

    /// Every `key=value` line below the header: (index in `lines`, key, value).
    pub fn pairs(&self) -> Vec<(usize, String, String)> {
        self.lines
            .iter()
            .enumerate()
            .skip(self.header + 1)
            .filter_map(|(i, l)| match classify(&l.text) {
                LineKind::Pair { key, value } => Some((i, key, value)),
                _ => None,
            })
            .collect()
    }

    /// The value Hekate ends up with for a key: the last one written. Keys are compared as written.
    pub fn get(&self, key: &str) -> Option<String> {
        self.pairs()
            .into_iter()
            .rev()
            .find(|(_, k, _)| k == key)
            .map(|(_, _, v)| v)
    }

    /// Every value of a key that may be repeated (`kip1`), in order.
    pub fn get_all(&self, key: &str) -> Vec<String> {
        self.pairs()
            .into_iter()
            .filter(|(_, k, _)| k == key)
            .map(|(_, _, v)| v)
            .collect()
    }

    pub fn flag(&self, key: &str) -> bool {
        self.get(key).is_some_and(|v| v == "1")
    }
}

/// A whole file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ini {
    /// Lines before the first block (comments, a BOM line, blank lines).
    pub prefix: Vec<Line>,
    pub blocks: Vec<Block>,
    next_uid: u32,
}

/// The line ending a file mostly uses, in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEndings {
    Crlf,
    Lf,
    Mixed,
    None,
}

impl LineEndings {
    pub fn word(self) -> &'static str {
        match self {
            LineEndings::Crlf => "crlf",
            LineEndings::Lf => "lf",
            LineEndings::Mixed => "mixed",
            LineEndings::None => "none",
        }
    }
}

fn split_lines(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for piece in text.split_inclusive('\n') {
        match piece.strip_suffix('\n') {
            Some(body) => match body.strip_suffix('\r') {
                Some(body) => lines.push(Line::new(body, "\r\n")),
                None => lines.push(Line::new(body, "\n")),
            },
            None => lines.push(Line::new(piece, "")),
        }
    }
    lines
}

impl Ini {
    /// Reads a file. Never fails: a line that means nothing is kept as it is.
    pub fn parse(text: &str) -> Ini {
        let lines = split_lines(text);
        let headers: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| matches!(classify(&l.text), LineKind::Header(_)))
            .map(|(i, _)| i)
            .collect();
        // Where each block starts: its header, pulled up over the captions directly above it.
        let mut starts: Vec<usize> = Vec::new();
        for (n, &h) in headers.iter().enumerate() {
            let floor = if n == 0 { 0 } else { headers[n - 1] + 1 };
            let mut start = h;
            while start > floor && matches!(classify(&lines[start - 1].text), LineKind::Caption(_))
            {
                start -= 1;
            }
            starts.push(start);
        }
        let mut ini = Ini::default();
        let first = starts.first().copied().unwrap_or(lines.len());
        ini.prefix = lines[..first].to_vec();
        for (n, &start) in starts.iter().enumerate() {
            let end = starts.get(n + 1).copied().unwrap_or(lines.len());
            let uid = ini.fresh_uid();
            ini.blocks.push(Block {
                uid,
                lines: lines[start..end].to_vec(),
                header: headers[n] - start,
            });
        }
        ini
    }

    fn fresh_uid(&mut self) -> u32 {
        self.next_uid += 1;
        self.next_uid
    }

    fn all_lines(&self) -> impl DoubleEndedIterator<Item = &Line> {
        self.prefix
            .iter()
            .chain(self.blocks.iter().flat_map(|b| b.lines.iter()))
    }

    /// The file as bytes of text. A line in the middle that lost its ending (a block moved from the end of a file that had no final
    /// newline) gets the ending of the line before it; nothing else is touched.
    pub fn to_text(&self) -> String {
        let all: Vec<&Line> = self.all_lines().collect();
        let mut out = String::new();
        let mut previous_eol = "\n".to_string();
        for (i, line) in all.iter().enumerate() {
            out.push_str(&line.text);
            if line.eol.is_empty() {
                if i + 1 < all.len() {
                    out.push_str(&previous_eol);
                }
            } else {
                out.push_str(&line.eol);
                previous_eol = line.eol.clone();
            }
        }
        out
    }

    pub fn line_count(&self) -> usize {
        self.all_lines().count()
    }

    pub fn line_endings(&self) -> LineEndings {
        let (mut crlf, mut lf) = (0, 0);
        for line in self.all_lines() {
            match line.eol.as_str() {
                "\r\n" => crlf += 1,
                "\n" => lf += 1,
                _ => {}
            }
        }
        match (crlf, lf) {
            (0, 0) => LineEndings::None,
            (_, 0) => LineEndings::Crlf,
            (0, _) => LineEndings::Lf,
            _ => LineEndings::Mixed,
        }
    }

    /// The index in `blocks` of the settings section, when the file has one.
    pub fn config_index(&self) -> Option<usize> {
        self.blocks.iter().position(Block::is_config)
    }

    /// The indexes in `blocks` of the entries, in file order (the order Hekate numbers them).
    pub fn entry_indexes(&self) -> Vec<usize> {
        self.blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.is_config())
            .map(|(i, _)| i)
            .collect()
    }

    pub fn index_of(&self, uid: u32) -> Option<usize> {
        self.blocks.iter().position(|b| b.uid == uid)
    }

    /// The ending a new line next to `lines[at]` should have: its own, else the nearest one the file uses, else `\n`.
    fn eol_near(&self, block: usize, at: usize) -> String {
        let b = &self.blocks[block];
        if !b.lines[at].eol.is_empty() {
            return b.lines[at].eol.clone();
        }
        self.all_lines()
            .rev()
            .find(|l| !l.eol.is_empty())
            .map_or_else(|| "\n".to_string(), |l| l.eol.clone())
    }

    /// Changes the value of a key in a block (the last one written), keeping the text before the value. Adds the key after the block's
    /// last setting when it is not there. Returns whether anything changed.
    pub fn set_pair(&mut self, block: usize, key: &str, value: &str) -> bool {
        let existing = self.blocks[block]
            .pairs()
            .into_iter()
            .rev()
            .find(|(_, k, _)| k == key);
        if let Some((at, _, old)) = existing {
            if old == value {
                return false;
            }
            let text = &self.blocks[block].lines[at].text;
            let eq = text.find('=').unwrap_or(text.len().saturating_sub(1));
            let after = &text[eq + 1..];
            let gap = after.len() - after.trim_start().len();
            let new_text = format!("{}{}", &text[..eq + 1 + gap], value);
            self.blocks[block].lines[at].text = new_text;
            return true;
        }
        let b = &self.blocks[block];
        let after = b.pairs().last().map_or(b.header, |(i, _, _)| *i);
        let eol = self.eol_near(block, after);
        let was_last_without_ending =
            self.blocks[block].lines[after].eol.is_empty() && self.is_last_line(block, after);
        let line = if was_last_without_ending {
            self.blocks[block].lines[after].eol = eol.clone();
            Line::new(format!("{key}={value}"), "")
        } else {
            Line::new(format!("{key}={value}"), &eol)
        };
        self.blocks[block].lines.insert(after + 1, line);
        true
    }

    fn is_last_line(&self, block: usize, at: usize) -> bool {
        block + 1 == self.blocks.len() && at + 1 == self.blocks[block].lines.len()
    }

    /// Removes every line that sets a key in a block. Returns how many went.
    pub fn remove_pair(&mut self, block: usize, key: &str) -> usize {
        let at: Vec<usize> = self.blocks[block]
            .pairs()
            .into_iter()
            .filter(|(_, k, _)| k == key)
            .map(|(i, _, _)| i)
            .collect();
        for i in at.iter().rev() {
            self.blocks[block].lines.remove(*i);
        }
        at.len()
    }

    /// Changes the name in a block's `[Name]` line, keeping its indentation and whatever follows the `]`.
    pub fn rename(&mut self, block: usize, name: &str) -> bool {
        let header = self.blocks[block].header;
        if self.blocks[block].name() == name {
            return false;
        }
        let text = self.blocks[block].lines[header].text.clone();
        let (Some(open), Some(close)) = (text.find('['), text.find(']')) else {
            return false;
        };
        self.blocks[block].lines[header].text =
            format!("{}[{name}{}", &text[..open], &text[close..]);
        true
    }

    /// Sets, replaces or (with `None`) removes the caption directly above an entry.
    pub fn set_caption(&mut self, block: usize, caption: Option<&str>) -> bool {
        let header = self.blocks[block].header;
        let current = self.blocks[block].lines[..header]
            .iter()
            .rposition(|l| matches!(classify(&l.text), LineKind::Caption(_)));
        match (current, caption) {
            (Some(at), Some(text)) => {
                if self.blocks[block].caption().as_deref() == Some(text) {
                    return false;
                }
                let old = self.blocks[block].lines[at].text.clone();
                let open = old.find('{').unwrap_or(0);
                self.blocks[block].lines[at].text = format!("{}{{{text}}}", &old[..open]);
                true
            }
            (Some(at), None) => {
                self.blocks[block].lines.remove(at);
                self.blocks[block].header -= 1;
                true
            }
            (None, Some(text)) => {
                let eol = self.eol_near(block, header);
                self.blocks[block]
                    .lines
                    .insert(0, Line::new(format!("{{{text}}}"), &eol));
                self.blocks[block].header += 1;
                true
            }
            (None, None) => false,
        }
    }

    /// Moves an entry one place up or down among the entries of this file (the settings section stays where it is). The blank lines
    /// that end a block stay in their place, so the spacing of the file does not change. Returns false when it is already at the edge.
    pub fn move_entry(&mut self, block: usize, up: bool) -> bool {
        let entries = self.entry_indexes();
        let Some(pos) = entries.iter().position(|&i| i == block) else {
            return false;
        };
        let other = if up {
            if pos == 0 {
                return false;
            }
            entries[pos - 1]
        } else {
            match entries.get(pos + 1) {
                Some(&i) => i,
                None => return false,
            }
        };
        let (a, b) = (block.min(other), block.max(other));
        let tail_a = take_trailing_blanks(&mut self.blocks[a]);
        let tail_b = take_trailing_blanks(&mut self.blocks[b]);
        self.blocks.swap(a, b);
        self.blocks[a].lines.extend(tail_a);
        self.blocks[b].lines.extend(tail_b);
        true
    }

    /// Removes an entry with its captions, its keys and the comments inside it. Blank lines that ended it go with it unless the block
    /// above has none to separate it from the next.
    pub fn remove_block(&mut self, block: usize) {
        self.blocks.remove(block);
    }

    /// Makes sure the file has a settings section; one is added at the top when it has none. Returns its index.
    pub fn ensure_config(&mut self) -> usize {
        if let Some(i) = self.config_index() {
            return i;
        }
        let eol = self
            .all_lines()
            .find(|l| !l.eol.is_empty())
            .map_or_else(|| "\n".to_string(), |l| l.eol.clone());
        let uid = self.fresh_uid();
        self.blocks.insert(
            0,
            Block {
                uid,
                lines: vec![Line::new("[config]", &eol), Line::new("", &eol)],
                header: 0,
            },
        );
        0
    }

    /// Adds an entry at the end of the file: a blank line, its caption when it has one, `[name]` and the keys. A file that did not end
    /// in a newline still does not. Returns the new block's uid.
    pub fn append_entry(
        &mut self,
        name: &str,
        caption: Option<&str>,
        pairs: &[(String, String)],
    ) -> u32 {
        let last = self.all_lines().last().cloned();
        let eol = self
            .all_lines()
            .rev()
            .find(|l| !l.eol.is_empty())
            .map_or_else(|| "\n".to_string(), |l| l.eol.clone());
        let ends_without_newline = last.as_ref().is_some_and(|l| l.eol.is_empty());
        let last_is_blank = last
            .as_ref()
            .is_some_and(|l| classify(&l.text) == LineKind::Blank);
        // The line that was last without its ending gets one, then a blank line separates the new entry from what is above it.
        let tail: &mut Vec<Line> = match self.blocks.last_mut() {
            Some(block) => &mut block.lines,
            None => &mut self.prefix,
        };
        if ends_without_newline && let Some(l) = tail.last_mut() {
            l.eol = eol.clone();
        }
        if last.is_some() && !last_is_blank {
            tail.push(Line::new("", &eol));
        }
        let mut texts: Vec<String> = Vec::new();
        if let Some(c) = caption {
            texts.push(format!("{{{c}}}"));
        }
        let header = texts.len();
        texts.push(format!("[{name}]"));
        for (k, v) in pairs {
            texts.push(format!("{k}={v}"));
        }
        let count = texts.len();
        let lines: Vec<Line> = texts
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                Line::new(
                    t,
                    if ends_without_newline && i + 1 == count {
                        ""
                    } else {
                        eol.as_str()
                    },
                )
            })
            .collect();
        let uid = self.fresh_uid();
        self.blocks.push(Block { uid, lines, header });
        uid
    }
}

fn take_trailing_blanks(block: &mut Block) -> Vec<Line> {
    let mut tail = Vec::new();
    while block.lines.len() > block.header + 1
        && classify(&block.lines[block.lines.len() - 1].text) == LineKind::Blank
    {
        if let Some(line) = block.lines.pop() {
            tail.push(line);
        }
    }
    tail.reverse();
    tail
}

/// How the lines of two versions of a file differ, ignoring order: lines only the old one has, lines only the new one has, and how
/// many are in both. Line endings count (a line that changed its ending is one removed and one added).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct LineDiff {
    pub kept: usize,
    pub removed: usize,
    pub added: usize,
}

pub fn line_diff(old: &str, new: &str) -> LineDiff {
    let count = |text: &str| {
        let mut map: BTreeMap<String, usize> = BTreeMap::new();
        for line in split_lines(text) {
            *map.entry(format!("{}\u{0}{}", line.text, line.eol))
                .or_default() += 1;
        }
        map
    };
    let (a, b) = (count(old), count(new));
    let mut diff = LineDiff::default();
    for (line, n) in &a {
        let m = b.get(line).copied().unwrap_or(0);
        diff.kept += (*n).min(m);
        diff.removed += n.saturating_sub(m);
    }
    for (line, m) in &b {
        let n = a.get(line).copied().unwrap_or(0);
        diff.added += m.saturating_sub(n);
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "[config]\r\nautoboot=0\r\nbootwait=3\r\n\r\n{TESTSD - emuMMC only (firmware built offline)}\r\n[CFW - emuMMC]\r\npkg3=atmosphere/package3\r\nemummcforce=1\r\n\r\n{TESTSD - SysNAND with Atmosphere (the console's own storage: backup it first)}\n[CFW - SysNAND]\npkg3=atmosphere/package3\nemummc_force_disable=1\n";

    fn round(text: &str) {
        assert_eq!(Ini::parse(text).to_text(), text, "round trip of {text:?}");
    }

    #[test]
    fn awkward_files_come_back_byte_for_byte() {
        for text in [
            "",
            "\n",
            "\r\n",
            "   ",
            "[a]",
            "[a]\n",
            "[a]\r\nk=v",
            "\u{feff}[config]\r\nautoboot=1\r\n",
            "\u{feff}",
            OWNER,
            "[a]\nk=1\nk=2\n[b]\n{x {y} z}\n[c]\n",
            "# only a comment\n; another\n\n\n",
            "junk line\n[a\nk\n=v\n[b]x\n",
            "[a]\r\nk=1\nj=2\r\n\r\n",
            "{orphan}\n\n[a]\n",
            "a=1\n[b]\n",
            "[a]\n\n\n\n",
            "[a]\r",
            "[a]\r\r\n",
            "é=ü\n[ß]\n",
        ] {
            round(text);
        }
    }

    /// A tiny deterministic generator, so the property test needs no extra crate.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
            of[(self.next() % of.len() as u64) as usize]
        }
    }

    #[test]
    fn any_mix_of_lines_round_trips_and_stays_a_view_of_the_same_lines() {
        let words = [
            "[config]",
            "[CFW - emuMMC]",
            "[a]",
            "[",
            "]",
            "{cap}",
            "{a {b} c}",
            "{",
            "# note",
            "; note",
            "",
            "  ",
            "k=v",
            "k = v ",
            " key=value",
            "=x",
            "pkg3=atmosphere/package3",
            "emummcforce=1",
            "\u{feff}[a]",
            "ünï=çødé",
            "x",
        ];
        let endings = ["\n", "\r\n", "\n", "\r\n", "", "\r"];
        let mut rng = Rng(0x9e3779b97f4a7c15);
        for _ in 0..3000 {
            let count = (rng.next() % 14) as usize;
            let mut text = String::new();
            for i in 0..count {
                text.push_str(rng.pick(&words));
                let end = rng.pick(&endings);
                // Only the last line may lack its ending (a line with no ending cannot be followed by another one).
                text.push_str(if i + 1 == count {
                    end
                } else if end.is_empty() {
                    "\n"
                } else {
                    end
                });
            }
            let ini = Ini::parse(&text);
            assert_eq!(ini.to_text(), text, "round trip of {text:?}");
            let lines: usize = ini.line_count();
            assert_eq!(lines, text.split_inclusive('\n').count(), "{text:?}");
            // Every block starts at its captions or header and its header is a header.
            for b in &ini.blocks {
                assert!(
                    matches!(classify(&b.lines[b.header].text), LineKind::Header(_)),
                    "{text:?}"
                );
                assert!(
                    b.lines[..b.header]
                        .iter()
                        .all(|l| matches!(classify(&l.text), LineKind::Caption(_))),
                    "{text:?}"
                );
            }
        }
    }

    #[test]
    fn the_owners_file_has_two_entries_with_their_captions_and_keeps_mixed_endings() {
        let ini = Ini::parse(OWNER);
        assert_eq!(ini.line_endings(), LineEndings::Mixed);
        let entries = ini.entry_indexes();
        assert_eq!(entries.len(), 2);
        let a = &ini.blocks[entries[0]];
        let b = &ini.blocks[entries[1]];
        assert_eq!(a.name(), "CFW - emuMMC");
        assert_eq!(
            a.caption().as_deref(),
            Some("TESTSD - emuMMC only (firmware built offline)")
        );
        assert_eq!(
            b.caption().as_deref(),
            Some("TESTSD - SysNAND with Atmosphere (the console's own storage: backup it first)")
        );
        assert!(a.flag("emummcforce") && b.flag("emummc_force_disable"));
        assert_eq!(
            ini.blocks[ini.config_index().unwrap()]
                .get("bootwait")
                .as_deref(),
            Some("3")
        );
    }

    #[test]
    fn a_caption_with_braces_inside_keeps_them() {
        assert_eq!(
            classify("{a {b} c}"),
            LineKind::Caption("a {b} c".to_string())
        );
        assert_eq!(
            classify("{no close"),
            LineKind::Caption("no close".to_string())
        );
        let mut ini = Ini::parse("{x {y}}\n[a]\n");
        assert_eq!(ini.blocks[0].caption().as_deref(), Some("x {y}"));
        assert!(ini.set_caption(0, Some("n {m}")));
        assert_eq!(ini.to_text(), "{n {m}}\n[a]\n");
    }

    #[test]
    fn a_caption_not_directly_above_a_header_stays_in_the_block_above() {
        let ini = Ini::parse("[a]\nk=1\n{between}\n\n[b]\n");
        assert_eq!(ini.blocks.len(), 2);
        assert_eq!(ini.blocks[0].lines.len(), 4);
        assert_eq!(ini.blocks[1].caption(), None);
    }

    #[test]
    fn a_repeated_key_reads_as_the_last_and_an_edit_changes_the_last() {
        let mut ini = Ini::parse("[a]\nicon=one\nother=x\nicon=two\n");
        assert_eq!(ini.blocks[0].get("icon").as_deref(), Some("two"));
        assert_eq!(ini.blocks[0].get_all("icon"), vec!["one", "two"]);
        assert!(ini.set_pair(0, "icon", "three"));
        assert_eq!(ini.to_text(), "[a]\nicon=one\nother=x\nicon=three\n");
        assert!(
            !ini.set_pair(0, "icon", "three"),
            "the same value changes nothing"
        );
        assert_eq!(ini.remove_pair(0, "icon"), 2);
        assert_eq!(ini.to_text(), "[a]\nother=x\n");
    }

    #[test]
    fn an_edited_value_keeps_the_spacing_around_the_equals_sign() {
        let mut ini = Ini::parse("[config]\r\nbootwait = 3\r\nautoboot=0\r\n");
        ini.set_pair(0, "bootwait", "4");
        assert_eq!(ini.to_text(), "[config]\r\nbootwait = 4\r\nautoboot=0\r\n");
    }

    #[test]
    fn a_new_key_goes_after_the_last_setting_with_the_neighbours_ending() {
        let mut ini = Ini::parse("[a]\r\nx=1\r\n\r\n[b]\ny=2\n");
        ini.set_pair(0, "z", "9");
        ini.set_pair(1, "w", "8");
        assert_eq!(ini.to_text(), "[a]\r\nx=1\r\nz=9\r\n\r\n[b]\ny=2\nw=8\n");
    }

    #[test]
    fn a_new_key_in_a_file_with_no_final_newline_keeps_it_that_way() {
        let mut ini = Ini::parse("[a]\nx=1");
        ini.set_pair(0, "z", "9");
        assert_eq!(ini.to_text(), "[a]\nx=1\nz=9");
    }

    #[test]
    fn rename_changes_only_the_name_and_keeps_what_follows_the_bracket() {
        let mut ini = Ini::parse("\u{feff}  [Old]  # keep me\r\nk=v\r\n");
        assert!(ini.rename(0, "New"));
        assert_eq!(ini.to_text(), "\u{feff}  [New]  # keep me\r\nk=v\r\n");
        assert!(!ini.rename(0, "New"));
    }

    #[test]
    fn captions_are_added_replaced_and_removed() {
        let mut ini = Ini::parse("[a]\r\nk=1\r\n");
        assert!(ini.set_caption(0, Some("Hello")));
        assert_eq!(ini.to_text(), "{Hello}\r\n[a]\r\nk=1\r\n");
        assert!(ini.set_caption(0, Some("Bye")));
        assert_eq!(ini.to_text(), "{Bye}\r\n[a]\r\nk=1\r\n");
        assert!(!ini.set_caption(0, Some("Bye")));
        assert!(ini.set_caption(0, None));
        assert_eq!(ini.to_text(), "[a]\r\nk=1\r\n");
        assert!(!ini.set_caption(0, None));
    }

    #[test]
    fn moving_an_entry_moves_its_caption_and_leaves_the_spacing_where_it_was() {
        let text = "[config]\nautoboot=1\n\n{A}\n[a]\nk=1\n\n{B}\n[b]\nk=2\n";
        let mut ini = Ini::parse(text);
        let b = ini.entry_indexes()[1];
        assert!(ini.move_entry(b, true));
        assert_eq!(
            ini.to_text(),
            "[config]\nautoboot=1\n\n{B}\n[b]\nk=2\n\n{A}\n[a]\nk=1\n"
        );
        // Moving it back gives the original file again, byte for byte.
        let a = ini.entry_indexes()[0];
        assert!(ini.move_entry(a, false));
        assert_eq!(ini.to_text(), text);
        assert!(
            !ini.move_entry(ini.entry_indexes()[0], true),
            "already first"
        );
        assert!(
            !ini.move_entry(ini.entry_indexes()[1], false),
            "already last"
        );
    }

    #[test]
    fn the_settings_section_never_moves() {
        let mut ini = Ini::parse("[a]\n[config]\nx=1\n[b]\n");
        let b = ini.entry_indexes()[1];
        assert!(ini.move_entry(b, true));
        assert_eq!(
            ini.blocks[ini.config_index().unwrap()].get("x").as_deref(),
            Some("1")
        );
        assert_eq!(
            ini.blocks
                .iter()
                .filter(|b| !b.is_config())
                .map(Block::name)
                .collect::<Vec<_>>(),
            vec!["b", "a"]
        );
    }

    #[test]
    fn appending_follows_the_files_own_ending_and_final_newline() {
        let pairs = vec![("pkg3".to_string(), "atmosphere/package3".to_string())];
        let mut crlf = Ini::parse("[config]\r\nautoboot=0\r\n");
        crlf.append_entry("N", Some("cap"), &pairs);
        assert_eq!(
            crlf.to_text(),
            "[config]\r\nautoboot=0\r\n\r\n{cap}\r\n[N]\r\npkg3=atmosphere/package3\r\n"
        );
        let mut none = Ini::parse("[config]\nautoboot=0");
        none.append_entry("N", None, &pairs);
        assert_eq!(
            none.to_text(),
            "[config]\nautoboot=0\n\n[N]\npkg3=atmosphere/package3"
        );
        let mut blank = Ini::parse("[a]\nk=1\n\n");
        blank.append_entry("N", None, &[]);
        assert_eq!(blank.to_text(), "[a]\nk=1\n\n[N]\n");
        let mut empty = Ini::parse("");
        empty.append_entry("N", None, &pairs);
        assert_eq!(empty.to_text(), "[N]\npkg3=atmosphere/package3\n");
    }

    #[test]
    fn a_missing_settings_section_is_added_at_the_top() {
        let mut ini = Ini::parse("[a]\r\nk=1\r\n");
        let c = ini.ensure_config();
        ini.set_pair(c, "autoboot", "1");
        assert_eq!(
            ini.to_text(),
            "[config]\r\nautoboot=1\r\n\r\n[a]\r\nk=1\r\n"
        );
    }

    #[test]
    fn removing_an_entry_removes_its_lines_and_nothing_else() {
        let mut ini = Ini::parse("# top\n[config]\nx=1\n\n{A}\n[a]\nk=1\n\n[b]\nk=2\n");
        let a = ini.entry_indexes()[0];
        ini.remove_block(a);
        assert_eq!(ini.to_text(), "# top\n[config]\nx=1\n\n[b]\nk=2\n");
    }

    #[test]
    fn line_diff_counts_lines_not_order() {
        let d = line_diff("a\nb\nc\n", "c\nb\na\nx\n");
        assert_eq!(
            d,
            LineDiff {
                kept: 3,
                removed: 0,
                added: 1
            }
        );
        let e = line_diff("a\r\nb\n", "a\nb\n");
        assert_eq!(
            (e.kept, e.removed, e.added),
            (1, 1, 1),
            "a changed line ending is a changed line"
        );
        assert_eq!(line_diff("", ""), LineDiff::default());
    }
}
