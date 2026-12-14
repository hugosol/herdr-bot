//! Bounded display-only output from the two Bun pipes.
use std::collections::VecDeque;

use super::scripts::now;

const LINE_COUNT: usize = 5;
const LINE_BYTES: usize = 512;

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScriptOutputPreview {
    pub(crate) lines: Vec<String>,
    pub(crate) last_output_at: u64,
}

#[derive(Clone, Copy)]
pub(super) enum Pipe { Stdout, Stderr }

#[derive(Default)]
pub(crate) struct Tail {
    pipes: [LineReader; 2],
    complete: VecDeque<Line>,
    sequence: u64,
    last_output_at: Option<u64>,
}

impl Tail {
    pub(crate) fn snapshot(&self, observed: &mut u64) -> Option<ScriptOutputPreview> {
        if self.sequence == *observed { return None; }
        *observed = self.sequence;
        let mut lines = [None; LINE_COUNT + 2];
        for (slot, line) in lines.iter_mut().zip(self.complete.iter().chain(
            self.pipes.iter().map(|pipe| &pipe.pending).filter(|line| line.sequence != 0),
        )) {
            *slot = Some(line);
        }
        lines.sort_unstable_by_key(|line| line.map_or(0, |line| line.sequence));
        Some(ScriptOutputPreview {
            lines: lines[2..].iter().flatten().map(|line| line.text.clone()).collect(),
            last_output_at: self.last_output_at.expect("observed output"),
        })
    }

    // Lock acquisition is the observation order. Separate pipes cannot recover
    // the child's write order, and never share a partial line or UTF-8 decoder.
    pub(super) fn append(&mut self, pipe: Pipe, bytes: &[u8]) {
        if bytes.is_empty() { return; }
        self.last_output_at = Some(now());
        let reader = &mut self.pipes[pipe as usize];
        for part in bytes.split_inclusive(|byte| *byte == b'\n') {
            if let Some(line) = part.strip_suffix(b"\n") {
                reader.decode(line);
                reader.flush_utf8();
                reader.escape = Escape::Text;
                self.sequence += 1;
                reader.pending.sequence = self.sequence;
                if self.complete.len() == LINE_COUNT { self.complete.pop_front(); }
                self.complete.push_back(std::mem::take(&mut reader.pending));
            } else if reader.decode(part) {
                self.sequence += 1;
                reader.pending.sequence = self.sequence;
            }
        }
    }

    pub(super) fn end_pipe(&mut self, pipe: Pipe) {
        let reader = &mut self.pipes[pipe as usize];
        if reader.flush_utf8() {
            self.sequence += 1;
            reader.pending.sequence = self.sequence;
        }
    }
}

#[derive(Default)]
struct Line { sequence: u64, text: String, truncated: bool }

impl Line {
    fn append(&mut self, character: char) {
        if self.truncated { return; }
        if self.text.len() + character.len_utf8() <= LINE_BYTES {
            self.text.push(character);
        } else {
            while self.text.len() > LINE_BYTES - '…'.len_utf8() { self.text.pop(); }
            self.text.push('…');
            self.truncated = true;
        }
    }
}

#[derive(Default)]
struct LineReader {
    pending: Line,
    carry: [u8; 4],
    carry_len: usize,
    escape: Escape,
}

impl LineReader {
    fn decode(&mut self, mut bytes: &[u8]) -> bool {
        let mut changed = false;
        while self.carry_len != 0 && !bytes.is_empty() {
            self.carry[self.carry_len] = bytes[0];
            match std::str::from_utf8(&self.carry[..self.carry_len + 1]) {
                Ok(text) => {
                    let character = text.chars().next().expect("carried UTF-8 character");
                    changed |= self.character(character);
                    self.carry_len = 0;
                    bytes = &bytes[1..];
                }
                Err(error) if error.error_len().is_none() => {
                    self.carry_len += 1;
                    bytes = &bytes[1..];
                }
                Err(_) => changed |= self.flush_utf8(), // Reprocess the first non-continuation byte.
            }
        }
        while !bytes.is_empty() {
            match std::str::from_utf8(bytes) {
                Ok(text) => { changed |= self.text(text); break; }
                Err(error) => {
                    let (valid, rest) = bytes.split_at(error.valid_up_to());
                    changed |= self.text(std::str::from_utf8(valid).expect("valid UTF-8 prefix"));
                    if let Some(length) = error.error_len() {
                        changed |= self.character('\u{fffd}');
                        bytes = &rest[length..];
                    } else {
                        self.carry[..rest.len()].copy_from_slice(rest);
                        self.carry_len = rest.len();
                        break;
                    }
                }
            }
        }
        changed
    }

    fn flush_utf8(&mut self) -> bool {
        if std::mem::take(&mut self.carry_len) == 0 { return false; }
        self.character('\u{fffd}')
    }

    fn text(&mut self, text: &str) -> bool {
        let mut changed = false;
        for character in text.chars() { changed |= self.character(character); }
        changed
    }

    fn character(&mut self, character: char) -> bool {
        if let Some(character) = self.escape.visible(character) {
            self.pending.append(character);
            true
        } else { false }
    }
}

// Strip ANSI/VT sequences including OSC hyperlinks and titles. Never pass C0,
// C1, bidi overrides or Unicode line/paragraph separators into native output.
#[derive(Clone, Copy, Default)]
enum Escape { #[default] Text, Esc, Intermediate, Csi, String, StringEsc }

impl Escape {
    fn visible(&mut self, character: char) -> Option<char> {
        *self = match (*self, character) {
            (Self::String | Self::StringEsc, '\u{07}' | '\u{9c}') | (Self::StringEsc, '\\') => Self::Text,
            (Self::String | Self::StringEsc, '\x1b') => Self::StringEsc,
            (Self::String | Self::StringEsc, _) => Self::String,
            (_, '\x1b') => Self::Esc,
            (Self::Esc, '[') | (_, '\u{9b}') => Self::Csi,
            (Self::Esc, ']' | 'P' | 'X' | '^' | '_') | (_, '\u{90}' | '\u{98}' | '\u{9d}'..='\u{9f}') => Self::String,
            (Self::Esc | Self::Intermediate, ' '..='/') => Self::Intermediate,
            (Self::Esc | Self::Intermediate, '0'..='~') | (Self::Csi, '@'..='~') => Self::Text,
            (Self::Csi, _) => Self::Csi,
            (_, '\t') => { *self = Self::Text; return Some(' '); }
            (_, c) if c.is_control() || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{206f}') => Self::Text,
            (_, c) => { *self = Self::Text; return Some(c); }
        };
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Pipe, Tail};

    #[test]
    fn preview_keeps_each_partial_and_reorders_it_when_extended() {
        let mut tail = Tail::default();
        let mut observed = 0;
        tail.append(Pipe::Stdout, b"one\ntwo\nthree\nfour\n\x1b[");
        tail.append(Pipe::Stdout, b"31m\xe7\x95");
        tail.append(Pipe::Stderr, b"\x1b]0;hidden title\x07stderr\n");
        assert_eq!(tail.snapshot(&mut observed).unwrap().lines, ["one", "two", "three", "four", "stderr"]);

        tail.append(Pipe::Stdout, b"\x8c and");
        tail.append(Pipe::Stderr, b"waiting");
        assert_eq!(tail.snapshot(&mut observed).unwrap().lines, ["three", "four", "stderr", "界 and", "waiting"]);

        tail.append(Pipe::Stdout, b" now");
        tail.end_pipe(Pipe::Stdout);
        tail.end_pipe(Pipe::Stderr);
        assert_eq!(tail.snapshot(&mut observed).unwrap().lines, ["three", "four", "stderr", "waiting", "界 and now"]);
    }
}
