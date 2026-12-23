//! `cat` and `ls`.

use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use kido::Result;
use kido::handler::State;

use crate::mode::{Mode, Output};
use crate::redact::{Cut, Redactor, from_settings};
use crate::text::{bytes, counted, table};

/// Most of a file that is read.
const LIMIT: u64 = 1024 * 1024;
/// Most entries of a folder that are listed.
const ENTRIES: usize = 200;

pub(crate) fn modes<S: State>(folder: Arc<Path>) -> Vec<Mode<S>> {
    let mode = Mode::new("cat", "Show a file, some of its lines, or a folder", move |ctx| {
        let folder = folder.clone();
        async move {
            let redactor = ctx.console.redactor.clone();
            let input = if ctx.input().is_empty() { "." } else { ctx.input() }.to_owned();
            // Files can be on a slow disk, so reading them must not hold up the bot.
            tokio::task::spawn_blocking(move || show(&folder, &input, &redactor)).await?
        }
    });
    vec![
        mode.alias("ls")
            .usage("cat <path>[:first[-last]]")
            .example("cat Cargo.toml")
            .example("cat src/main.rs:1-40")
            .example("ls src"),
    ]
}

/// Splits `path:12-40`, `path:12` and `path#L12-L40`.
fn with_lines(input: &str) -> (&str, Option<(usize, usize)>) {
    let read = |separator: &str| {
        let (path, lines) = input.rsplit_once(separator)?;
        let (first, last) = lines.split_once('-').unwrap_or((lines, lines));
        let (first, last) = (first.parse::<usize>().ok()?, last.trim_start_matches('L').parse::<usize>().ok()?);
        (!path.is_empty()).then(|| (path, (first.min(last).max(1), first.max(last).max(1))))
    };
    read("#L").or_else(|| read(":")).map_or((input, None), |(path, lines)| (path, Some(lines)))
}

fn show(folder: &Path, input: &str, redactor: &Redactor) -> Result<Output> {
    let (name, lines) = with_lines(input);
    let path = folder.join(name);
    let problem = |error: std::io::Error| format!("{name}: {error}");
    let about = path.metadata().map_err(problem)?;
    if about.is_dir() {
        return list(&path, name).map_err(|error| problem(error).into());
    }
    let mut content = Vec::new();
    std::fs::File::open(&path).map_err(problem)?.take(LIMIT).read_to_end(&mut content).map_err(problem)?;
    if content.iter().take(8000).any(|&byte| byte == 0) {
        return Ok(Output::code(format!("{name} is not a text file.")).status(bytes(about.len())));
    }
    let text = String::from_utf8_lossy(&content);
    // The first part of a file can end in half a secret.
    let text = redactor.redact_cut(&text, Cut { start: false, end: about.len() > LIMIT });
    // A file with settings can have secrets that the bot itself does not use.
    let mut text = Redactor::new(from_settings(&text)).redact(&text).into_owned();
    let mut shown = name.to_owned();
    if let Some((first, last)) = lines {
        let count = text.lines().count();
        if first > count {
            return Ok(Output::code(format!("{name} only has {}.", counted(count, "line"))).failed());
        }
        text = text.lines().skip(first - 1).take(last - first + 1).collect::<Vec<_>>().join("\n");
        shown = format!("{name}:{first}-{}", last.min(count));
    }
    if about.len() > LIMIT {
        text.push_str(&format!("\n\n… only the first {} of {}", bytes(LIMIT), bytes(about.len())));
    }
    let language = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_lowercase();
    let known = language.len() <= 10 && language.chars().all(|char| char.is_ascii_alphanumeric());
    Ok(Output::code(text).language(if known { &language } else { "" }).status(shown).status(bytes(about.len())))
}

fn list(path: &Path, name: &str) -> std::io::Result<Output> {
    let mut entries = Vec::new();
    for entry in path.read_dir()? {
        let entry = entry?;
        // An entry can be gone by now, or not be readable.
        let about = entry.metadata().ok();
        let is_folder = about.as_ref().is_some_and(std::fs::Metadata::is_dir);
        let size = about.filter(|_| !is_folder).map(|about| bytes(about.len()));
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push((!is_folder, if is_folder { name + "/" } else { name }, size.unwrap_or("-".to_owned())));
    }
    entries.sort();
    let count = entries.len();
    let rows = entries.into_iter().take(ENTRIES).map(|(_, name, size)| [name, size]).collect();
    let mut text = table(["name", "size"], rows);
    if count > ENTRIES {
        text.push_str(&format!("\n… {} more", count - ENTRIES));
    }
    Ok(Output::code(text).status(name.to_owned()).status(counted(count, "entry").replace("entrys", "entries")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode::Body;

    #[test]
    fn a_path_can_name_lines() {
        assert_eq!(with_lines("src/a.rs:3-9"), ("src/a.rs", Some((3, 9))));
        assert_eq!(with_lines("src/a.rs:9-3"), ("src/a.rs", Some((3, 9))));
        assert_eq!(with_lines("src/a.rs#L12-L40"), ("src/a.rs", Some((12, 40))));
        assert_eq!(with_lines("a:0"), ("a", Some((1, 1))));
        for path in ["C:\\a.rs", "a.rs", ":3", "a:b", "a:3-"] {
            assert_eq!(with_lines(path), (path, None), "{path}");
        }
        assert_eq!(with_lines("C:\\a.rs:7").0, "C:\\a.rs");
    }

    #[test]
    fn shows_files_and_folders() {
        let folder = std::env::temp_dir().join(format!("gyo-files-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::write(folder.join("a.rs"), "one\ntwo\nthree").unwrap();
        std::fs::write(folder.join(".env"), "PORT=80\nAPI_TOKEN=unknown-to-the-bot").unwrap();
        std::fs::write(folder.join("b.bin"), [0, 1, 2]).unwrap();
        std::fs::write(folder.join("large.txt"), "x".repeat(LIMIT as usize - 8) + "supersecretvalue").unwrap();
        let hide = Redactor::new(["supersecretvalue".to_owned()]);
        let read = |input: &str| {
            let output = show(&folder, input, &hide).unwrap();
            let Body::Code(text) = output.body else { return Default::default() };
            (text, output.language, output.status)
        };
        assert_eq!(read("a.rs"), ("one\ntwo\nthree".into(), "rs".into(), vec!["a.rs".into(), "13 B".into()]));
        assert_eq!(read("a.rs:2-9").0, "two\nthree");
        assert_eq!(read("a.rs:2-9").2[0], "a.rs:2-3");
        assert_eq!(read("a.rs:7").0, "a.rs only has 3 lines.");
        assert_eq!(read(".env").0, "PORT=80\nAPI_TOKEN=[redacted]");
        assert_eq!(read("b.bin").0, "b.bin is not a text file.");
        assert!(read("large.txt").0.ends_with("x[redacted]\n\n… only the first 1.0 MB of 1.0 MB"));
        let (text, _, status) = read(".");
        assert!(text.starts_with("name       size\n"), "{text}");
        assert_eq!(text.lines().nth(2), Some("sub/       -"));
        assert_eq!(status[1], "5 entries");
        assert!(show(&folder, "missing", &hide).unwrap_err().to_string().starts_with("missing: "));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
