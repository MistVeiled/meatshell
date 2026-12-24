use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SerialLineStamp {
    pub(crate) number: u64,
    pub(crate) seconds: u32,
}

/// Only the start of a source line is tagged. Keep absolute replay offsets so
/// front truncation can evict metadata without renumbering retained lines.
#[derive(Default)]
pub(crate) struct SerialLogRows {
    next: u64,
    in_line: bool,
    pub(super) pending_cr: bool,
    pub(super) raw_end: u64,
    pub(super) marks: VecDeque<(u64, SerialLineStamp)>,
    pub(super) live: VecDeque<Option<SerialLineStamp>>,
}

impl SerialLogRows {
    pub(super) fn accept(
        &mut self,
        seconds: u32,
        content: bool,
        newline: bool,
    ) -> Option<SerialLineStamp> {
        let stamp = if !self.in_line && (content || newline) {
            self.next = self.next.saturating_add(1);
            Some(SerialLineStamp {
                number: self.next,
                seconds,
            })
        } else {
            None
        };
        self.in_line = !newline && (self.in_line || content);
        stamp
    }

    pub(super) fn reset_numbering(&mut self) {
        self.next = 0;
        self.in_line = false;
    }

    pub(super) fn trim_replay(&mut self, raw_len: usize) {
        let start = self.raw_end - raw_len as u64;
        while self
            .marks
            .front()
            .is_some_and(|(offset, _)| *offset < start)
        {
            self.marks.pop_front();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TextShape {
    Append,
    RewriteRow,
    MoveCursor,
}

/// SGR is safe to annotate. CR used as a line ending is also safe; a bare
/// CR followed by more text (or a backspace) makes only that row ambiguous.
pub(super) fn serial_text_shape(bytes: &[u8]) -> (bool, TextShape) {
    use TextShape::*;
    let mut shape = Append;
    let mut content = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\x1b' if bytes.get(i + 1) == Some(&b'[') => {
                i += 2;
                while bytes.get(i).is_some_and(|b| (0x20..=0x3f).contains(b)) {
                    i += 1;
                }
                match bytes.get(i) {
                    Some(b'm') => (),
                    Some(b'K') if shape == Append => shape = RewriteRow,
                    Some(b'K') => (),
                    _ => shape = MoveCursor,
                }
            }
            b'\x1b' | 0x0b | 0x0c => shape = MoveCursor,
            0x08 if shape == Append => shape = RewriteRow,
            b'\r' if shape == Append && bytes.get(i + 1).is_some_and(|b| *b != b'\n') => {
                shape = RewriteRow;
            }
            0x00..=0x1f | 0x7f => (),
            _ => content = true,
        }
        i += 1;
    }
    (content, shape)
}
