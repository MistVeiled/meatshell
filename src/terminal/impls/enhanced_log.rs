use std::sync::LazyLock;

use regex::Regex;
use unicode_width::UnicodeWidthChar as _;

use super::presentation::{custom_rule_eligible, log_level_marker, text_cell_width};
use super::state::HistSpan;

static PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*([VDIWEF])\([0-9]+\)[\w./-]+:").unwrap());

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)
        \b not \s+ (?:success|successful|succeeded|passed|sucess) \b
      | \b (?:swver(?:sion)?|hwver(?:sion)?|version) \s* [=:] \s*
            (?P<version> [a-z0-9_-]* [0-9] [a-z0-9_-]* (?:[._][a-z0-9_-]+)+ ) \b
      | (?P<good> \b (?:success|successful|succeeded|passed|sucess) \b )
      | (?P<bad> \b (?:failed|failure|error|denied) \b )
      | (?P<warning> \b (?:unknown|unknow|timeout|retrying) \b )
      | (?P<number> \b (?:0x[0-9a-f]+|[0-9]+(?:\.[0-9]+)?) \b )
      | (?P<structure> -> | \[ | \] )
    ",
    )
    .unwrap()
});

#[derive(Clone, Copy)]
struct Mark {
    start: usize,
    end: usize,
    color: u8,
    bold: bool,
}

pub(super) fn highlight(plain: &str, runs: Vec<HistSpan>) -> Vec<HistSpan> {
    if !runs.iter().any(custom_rule_eligible) {
        return runs;
    }
    let plain = plain.trim_end();
    let level = if let Some(prefix) = PREFIX.captures(plain) {
        let color = match &prefix[1] {
            "V" => 14,
            "D" => 12,
            "I" => 10,
            "W" => 11,
            _ => 9,
        };
        let range = prefix.get(0).unwrap();
        Some(Mark {
            start: range.start(),
            end: range.end(),
            color,
            bold: true,
        })
    } else {
        log_level_marker(plain, 96).map(|(start, end, color)| Mark {
            start,
            end,
            color,
            bold: true,
        })
    };
    let mut marks = Vec::new();
    marks.extend(level);
    for token in TOKENS.captures_iter(plain) {
        let Some((token, color)) = [
            ("version", 13),
            ("number", 13),
            ("good", 10),
            ("bad", 9),
            ("warning", 11),
            ("structure", 8),
        ]
        .into_iter()
        .find_map(|(name, color)| token.name(name).map(|m| (m, color))) else {
            continue;
        };
        if level.is_some_and(|l| token.start() < l.end && token.end() > l.start) {
            continue;
        }
        marks.push(Mark {
            start: token.start(),
            end: token.end(),
            color,
            bold: false,
        });
    }
    if marks.is_empty() {
        return runs;
    }
    marks.sort_unstable_by_key(|m| m.start);
    // Convert byte ranges to terminal grid coordinates in one forward pass.
    let (mut byte, mut col) = (0, 0);
    for mark in &mut marks {
        col += text_cell_width(&plain[byte..mark.start]) as usize;
        let end = col + text_cell_width(&plain[mark.start..mark.end]) as usize;
        byte = mark.end;
        mark.start = col;
        mark.end = end;
        col = end;
    }
    let mut out = Vec::with_capacity(runs.len() + marks.len() * 2);
    let mut next = 0;
    for run in runs {
        let start = run.col as usize;
        let end = start + run.cells as usize;
        while next < marks.len() && marks[next].end <= start {
            next += 1;
        }
        if !custom_rule_eligible(&run) || next == marks.len() || marks[next].start >= end {
            out.push(run);
            continue;
        }
        let (mut from_byte, mut from_col, mut cell) = (0, start, start);
        let mut prev = None;
        for (at, ch) in run.text.char_indices() {
            let width = ch.width().unwrap_or(0);
            if width == 0 {
                continue; // keep combining code points attached to their base
            }
            while next < marks.len() && marks[next].end <= cell {
                next += 1;
            }
            let style = marks
                .get(next)
                .filter(|m| m.start <= cell && cell + width <= m.end)
                .map(|m| (m.color, m.bold));
            if style != prev {
                append(&mut out, &run, from_byte, at, from_col, cell, prev);
                (from_byte, from_col, prev) = (at, cell, style);
            }
            cell += width;
        }
        append(
            &mut out,
            &run,
            from_byte,
            run.text.len(),
            from_col,
            end,
            prev,
        );
    }
    out
}

fn append(
    out: &mut Vec<HistSpan>,
    run: &HistSpan,
    start: usize,
    end: usize,
    col: usize,
    end_col: usize,
    style: Option<(u8, bool)>,
) {
    if start == end {
        return;
    }
    let (fg, bold) = style.map_or((run.fg, run.bold), |(color, bold)| {
        (vt100::Color::Idx(color), bold)
    });
    out.push(HistSpan {
        text: run.text[start..end].to_owned(),
        col: col as i32,
        cells: end_col.saturating_sub(col) as i32,
        fg,
        bold,
        bg: run.bg,
        inverse: run.inverse,
        underline: run.underline,
    });
}
