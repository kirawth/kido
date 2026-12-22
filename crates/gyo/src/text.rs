//! Text for Discord: pages, tables, differences and numbers.

use std::fmt::Write;
use std::time::Duration;

/// Characters per page. The rest of the 2000 is for the code block and the line below it.
pub(crate) const PAGE: usize = 1850;

pub(crate) fn code_block(text: &str, language: &str) -> String {
    // Discord does not show an empty code block.
    format!("```{language}\n{}\n```", if text.is_empty() { " " } else { text })
}

/// Separates three or more backticks with an invisible character, so that output cannot end the code
/// block it is in.
pub(crate) fn escape_fences(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("```") {
        let (before, run) = rest.split_at(at);
        let after = run.trim_start_matches('`');
        escaped.push_str(before);
        escaped.push_str(&vec!["`"; run.len() - after.len()].join("\u{200d}"));
        rest = after;
    }
    escaped.push_str(rest);
    escaped
}

/// Takes out the characters that [`escape_fences`] added.
pub(crate) fn unescape_fences(text: &str) -> String {
    text.replace("`\u{200d}", "`")
}

pub(crate) fn duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match seconds {
        0 if duration.as_millis() < 10 => format!("{:.1} ms", duration.as_secs_f64() * 1000.0),
        0 => format!("{} ms", duration.as_millis()),
        1..60 => format!("{:.1} s", duration.as_secs_f64()),
        60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

pub(crate) fn bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let (mut value, mut units) = (bytes as f64 / 1024.0, UNITS.iter().peekable());
    while value >= 1024.0 && units.len() > 1 {
        value /= 1024.0;
        units.next();
    }
    match units.next() {
        Some(unit) if bytes >= 1024 => format!("{value:.1} {unit}"),
        _ => format!("{bytes} B"),
    }
}

/// `1 row` or `2 rows`.
pub(crate) fn counted(count: usize, thing: &str) -> String {
    format!("{count} {thing}{}", if count == 1 { "" } else { "s" })
}

/// Cuts a text to `limit` characters.
pub(crate) fn truncate(text: &str, limit: usize) -> String {
    if text.chars().nth(limit).is_none() {
        return text.to_owned();
    }
    text.chars().take(limit.saturating_sub(1)).chain(['…']).collect()
}

/// Lines up columns.
pub(crate) fn table<const N: usize>(head: [&str; N], rows: Vec<[String; N]>) -> String {
    let head: Vec<_> = head.iter().map(|&title| title.to_owned()).collect();
    table_of(head, rows.into_iter().map(Vec::from).collect())
}

pub(crate) fn table_of(head: Vec<String>, rows: Vec<Vec<String>>) -> String {
    let width = |column: usize| {
        let cells = rows.iter().chain([&head]).filter_map(|row| row.get(column));
        cells.map(|cell| cell.chars().count()).max().unwrap_or_default()
    };
    let widths: Vec<_> = (0..head.len()).map(width).collect();
    let lines: Vec<_> = widths.iter().map(|&width| "─".repeat(width)).collect();
    let mut text = String::new();
    for row in [&head, &lines].into_iter().chain(&rows) {
        let cells: Vec<_> = row.iter().zip(&widths).map(|(cell, &width)| format!("{cell:width$}")).collect();
        text.push_str(cells.join("  ").trim_end());
        text.push('\n');
    }
    text.pop();
    text
}

/// Splits a text into pages at line breaks. Lines that are too long are cut, but never inside a color
/// code.
pub(crate) fn pages(text: &str) -> Vec<String> {
    let (mut pages, mut page, mut length) = (Vec::new(), String::new(), 0);
    for line in text.lines() {
        let mut line = line;
        let mut count = line.chars().count();
        if length + 1 + count > PAGE && length > 0 {
            pages.push(std::mem::take(&mut page));
            length = 0;
        }
        while count > PAGE {
            let (start, rest) = line.split_at(place_to_cut(line));
            pages.push(start.to_owned());
            line = rest;
            count = line.chars().count();
        }
        if length > 0 {
            page.push('\n');
            length += 1;
        }
        page.push_str(line);
        // An empty first line still counts, so that the next one goes below it.
        length += count.max(1);
    }
    if length > 0 || pages.is_empty() {
        pages.push(page);
    }
    pages
}

/// Where to cut a line that is longer than a page, in bytes.
fn place_to_cut(line: &str) -> usize {
    let end = line.char_indices().nth(PAGE).map_or(line.len(), |(index, _)| index);
    let start = line.get(..end).unwrap_or(line);
    if let Some(space) = start.rfind(' ').filter(|&space| space > end * 85 / 100) {
        return space + 1;
    }
    let escape = start.rfind('\u{1b}').filter(|&escape| {
        let code = start.get(escape + 1..).unwrap_or_default();
        code.len() < 16 && code.chars().all(|char| char.is_ascii_digit() || "[;?".contains(char))
    });
    escape.filter(|&escape| escape > 0).unwrap_or(end)
}

/// The end of a growing text that fits on a page. It starts with a whole line if that loses little.
pub(crate) fn last_page(text: &str) -> String {
    let count = text.chars().count();
    if count <= PAGE {
        return text.to_owned();
    }
    let tail: String = text.chars().skip(count + 1 - PAGE).collect();
    let whole = tail.split_once('\n').filter(|(start, _)| start.len() < PAGE / 4).map(|(_, rest)| rest);
    format!("…{}", whole.unwrap_or(&tail))
}

/// What changed between two texts, by line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Difference {
    pub text: String,
    pub added: usize,
    pub removed: usize,
}

/// Unchanged lines to show around a change.
const CONTEXT: usize = 3;
/// Most cells of the table that finds common lines. Larger changes are shown as one block.
const CELLS: usize = 4_000_000;

pub(crate) fn difference(before: &str, after: &str) -> Difference {
    if before == after {
        return Difference { text: "  (no changes)".into(), added: 0, removed: 0 };
    }
    let (old, new): (Vec<_>, Vec<_>) = (before.lines().collect(), after.lines().collect());
    let same_start = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    let (old_rest, new_rest) = (old.get(same_start..).unwrap_or_default(), new.get(same_start..).unwrap_or_default());
    let same_end = old_rest.iter().rev().zip(new_rest.iter().rev()).take_while(|(old, new)| old == new).count();
    let (old_changed, end) = old_rest.split_at(old_rest.len() - same_end);
    let new_changed = new_rest.get(..new_rest.len() - same_end).unwrap_or_default();

    let mut lines: Vec<(char, &str)> = old.iter().take(same_start).map(|&line| (' ', line)).collect();
    if old_changed.len().saturating_mul(new_changed.len()) <= CELLS {
        compare(old_changed, new_changed, &mut lines);
    } else {
        lines.extend(old_changed.iter().map(|&line| ('-', line)));
        lines.extend(new_changed.iter().map(|&line| ('+', line)));
    }
    lines.extend(end.iter().map(|&line| (' ', line)));
    let count = |sign| lines.iter().filter(|(found, _)| *found == sign).count();
    Difference { text: fold(&lines), added: count('+'), removed: count('-') }
}

/// Finds the longest common lines.
fn compare<'a>(old: &[&'a str], new: &[&'a str], lines: &mut Vec<(char, &'a str)>) {
    let width = new.len() + 1;
    let mut common = vec![0u32; (old.len() + 1) * width];
    let at = |common: &[u32], row: usize, column: usize| common.get(row * width + column).copied().unwrap_or_default();
    for (row, old) in old.iter().enumerate().rev() {
        for (column, new) in new.iter().enumerate().rev() {
            let best = if old == new {
                at(&common, row + 1, column + 1) + 1
            } else {
                at(&common, row + 1, column).max(at(&common, row, column + 1))
            };
            if let Some(cell) = common.get_mut(row * width + column) {
                *cell = best;
            }
        }
    }
    let (mut row, mut column) = (0, 0);
    loop {
        match (old.get(row), new.get(column)) {
            (Some(a), Some(b)) if a == b => {
                lines.push((' ', a));
                (row, column) = (row + 1, column + 1);
            }
            (Some(a), b) if b.is_none() || at(&common, row + 1, column) >= at(&common, row, column + 1) => {
                lines.push(('-', a));
                row += 1;
            }
            (_, Some(b)) => {
                lines.push(('+', b));
                column += 1;
            }
            _ => return,
        }
    }
}

fn fold(lines: &[(char, &str)]) -> String {
    let mut text = String::new();
    let runs: Vec<_> = lines.chunk_by(|a, b| (a.0 == ' ') == (b.0 == ' ')).collect();
    for (index, run) in runs.iter().enumerate() {
        let unchanged = run.first().is_some_and(|line| line.0 == ' ');
        let head = if index == 0 { 0 } else { CONTEXT };
        let tail = if index + 1 == runs.len() { 0 } else { CONTEXT };
        let hidden = if unchanged && run.len() > head + tail + 1 { head..run.len() - tail } else { 0..0 };
        for (index, (sign, line)) in run.iter().enumerate() {
            if index == hidden.start && !hidden.is_empty() {
                text.push_str(&format!("@@ {} unchanged lines @@\n", hidden.len()));
            }
            if !hidden.contains(&index) {
                // Writing to a string cannot fail.
                let _ = writeln!(text, "{sign} {line}");
            }
        }
    }
    text.pop();
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_cannot_end_its_code_block() {
        let escaped = escape_fences("a ``` b ````js `` `c`");
        assert!(!escaped.contains("```"));
        assert_eq!(unescape_fences(&escaped), "a ``` b ````js `` `c`");
        assert_eq!(code_block("", "ansi"), "```ansi\n \n```");
    }

    #[test]
    fn numbers_are_readable() {
        let millis = |millis| duration(Duration::from_millis(millis));
        assert_eq!([millis(3), millis(999), millis(1500)], ["3.0 ms", "999 ms", "1.5 s"]);
        assert_eq!([millis(61_000), millis(3_660_000)], ["1m 01s", "1h 01m"]);
        assert_eq!([bytes(0), bytes(1023), bytes(1536), bytes(5 << 30)], ["0 B", "1023 B", "1.5 KB", "5.0 GB"]);
        assert_eq!([counted(1, "row"), counted(0, "row")], ["1 row", "0 rows"]);
        assert_eq!([truncate("🦀🦀🦀", 3), truncate("🦀🦀🦀", 2)], ["🦀🦀🦀", "🦀…"]);
    }

    #[test]
    fn a_table_lines_up() {
        let rows = vec![["é".to_owned(), "1".to_owned()], ["long".to_owned(), String::new()]];
        assert_eq!(table(["name", "n"], rows), "name  n\n────  ─\né     1\nlong");
    }

    #[test]
    fn pages_break_at_lines() {
        assert_eq!(pages(""), [""]);
        assert_eq!(pages("a\r\n\nb"), ["a\n\nb"]);
        assert_eq!(pages("\n\na"), ["\n\na"]);
        let line = "x".repeat(1000);
        assert_eq!(pages(&format!("{line}\n{line}\nend")), [line.clone(), format!("{line}\nend")]);
        let text: String = (0..5000).map(|number| format!("{number}{}", ["\n", " ", "🦀"][number % 3])).collect();
        let pages = pages(&text);
        assert!(pages.iter().all(|page| page.chars().count() <= PAGE));
        assert_eq!(pages.concat().replace('\n', ""), text.replace('\n', ""));
    }

    #[test]
    fn long_lines_are_cut_at_a_good_place() {
        let words = format!("{} {}", "a".repeat(1800), "b".repeat(1800));
        assert_eq!(pages(&words).first().unwrap().len(), 1801);
        let crabs = "🦀".repeat(PAGE + 1);
        assert_eq!(pages(&crabs).iter().map(|page| page.chars().count()).collect::<Vec<_>>(), [PAGE, 1]);
        let colored = format!("{}\u{1b}[31mred", "a".repeat(PAGE - 3));
        assert!(pages(&colored).last().unwrap().starts_with("\u{1b}[31m"));
    }

    #[test]
    fn the_last_page_follows_the_end() {
        assert_eq!(last_page("short"), "short");
        let text: String = (0..1000).map(|number| format!("line {number}\n")).collect();
        let page = last_page(&text);
        assert!(page.starts_with("…line ") && page.ends_with("line 999\n") && page.chars().count() <= PAGE);
        assert_eq!(last_page(&"x".repeat(3000)).chars().count(), PAGE);
    }

    #[test]
    fn differences_are_marked_and_folded() {
        assert_eq!(difference("a", "a").text, "  (no changes)");
        let changed = difference("a\nb\nc", "a\nx\nc\nd");
        assert_eq!((changed.text.as_str(), changed.added, changed.removed), ("  a\n- b\n+ x\n  c\n+ d", 2, 1));
        let before: Vec<_> = (0..40).map(|number| number.to_string()).collect();
        let mut after = before.clone();
        after[20] = "changed".into();
        let changed = difference(&before.join("\n"), &after.join("\n"));
        assert_eq!(
            changed.text,
            "@@ 17 unchanged lines @@\n  17\n  18\n  19\n- 20\n+ changed\n  21\n  22\n  23\n@@ 16 unchanged lines @@"
        );
    }

    #[test]
    fn a_huge_difference_is_one_block() {
        let numbers =
            |start: u32| (start..start + 3000).map(|number| number.to_string()).collect::<Vec<_>>().join("\n");
        let changed = difference(&numbers(0), &numbers(5000));
        assert_eq!((changed.added, changed.removed), (3000, 3000));
    }
}
