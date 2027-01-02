//! The bot in the current folder.

use std::path::{Path, PathBuf};

use crate::Result;

/// Finds the folder with `Cargo.toml`, here or above.
pub fn root() -> Result<PathBuf> {
    let here = std::env::current_dir()?;
    let found = here.ancestors().find(|folder| folder.join("Cargo.toml").is_file());
    Ok(found.ok_or("there is no Cargo.toml here. Go to the folder of your bot first")?.to_owned())
}

/// The name of the program, from `Cargo.toml`.
pub fn name(root: &Path) -> Result<String> {
    let manifest: toml::Table = std::fs::read_to_string(root.join("Cargo.toml"))?.parse()?;
    let name = manifest.get("package").and_then(|package| package.get("name")).and_then(toml::Value::as_str);
    Ok(name.ok_or("Cargo.toml has no package with a name")?.to_owned())
}

/// Writes a file that must not exist yet, and says so.
pub fn write(root: &Path, file: &str, text: &str) -> Result {
    let path = root.join(file);
    if path.exists() {
        return Err(format!("{} exists already, so nothing was changed there", path.display()).into());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(&path, text)?;
    println!("  wrote {file}");
    Ok(())
}

/// The variables in the file `.env`, as `NAME=value`, for a bot that is being developed.
pub fn variables(root: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(root.join(".env")).unwrap_or_default();
    text.lines().filter_map(variable).collect()
}

fn variable(line: &str) -> Option<(String, String)> {
    let line = line.trim().trim_start_matches("export ");
    let (name, value) = line.split_once('=')?;
    let value = value.trim();
    let quoted = ['"', '\''].iter().find_map(|&quote| value.strip_prefix(quote)?.strip_suffix(quote));
    (!line.starts_with('#')).then(|| (name.trim().to_owned(), quoted.unwrap_or(value).to_owned()))
}

/// Every file with Rust code of the bot.
pub fn sources(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![root.join("src")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// `admin/ban_user` and `BanUser` as the names of a file, a type and a command.
pub struct Names {
    /// Folders, with a slash at the end.
    pub folder: String,
    pub file: String,
    pub ty: String,
    pub command: String,
}

impl Names {
    pub fn new(text: &str) -> Result<Self> {
        let (folder, name) = text.rsplit_once('/').map_or(("", text), |(folder, name)| (folder, name));
        let mut words: Vec<String> = Vec::new();
        let mut inside = false;
        for letter in name.chars() {
            if !letter.is_ascii_alphanumeric() {
                inside = false;
                continue;
            }
            if !inside
                || letter.is_ascii_uppercase()
                    && words.last().is_some_and(|word| !word.ends_with(|last: char| last.is_ascii_uppercase()))
            {
                words.push(String::new());
            }
            inside = true;
            if let Some(word) = words.last_mut() {
                word.push(letter);
            }
        }
        words.iter_mut().for_each(|word| word.make_ascii_lowercase());
        let starts_well = name.starts_with(|first: char| first.is_ascii_alphabetic());
        let fits = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
        let folder_fits = folder.chars().all(|letter| letter.is_ascii_lowercase() || "_/".contains(letter));
        if !starts_well || !name.chars().all(fits) || !folder_fits {
            return Err(format!("`{text}` cannot be a name. Use letters, digits and `_`, such as `ban_user`").into());
        }
        let capital = |word: &String| {
            word.chars()
                .take(1)
                .map(|letter| letter.to_ascii_uppercase())
                .chain(word.chars().skip(1))
                .collect::<String>()
        };
        Ok(Self {
            folder: if folder.is_empty() { String::new() } else { format!("{folder}/") },
            file: words.join("_"),
            ty: words.iter().map(capital).collect(),
            command: words.join("-"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fit_their_places() {
        for text in ["ban_user", "ban-user", "BanUser"] {
            let names = Names::new(text).unwrap();
            assert_eq!((&*names.file, &*names.ty, &*names.command), ("ban_user", "BanUser", "ban-user"));
        }
        assert_eq!(Names::new("admin/ban").unwrap().folder, "admin/");
        for text in ["", "1up", "a b", "../x", "a.rs"] {
            assert!(Names::new(text).is_err(), "{text}");
        }
    }

    #[test]
    fn variables_are_read_like_docker_does() {
        let pair = |name: &str, value: &str| Some((name.to_owned(), value.to_owned()));
        assert_eq!(variable("A=b=c"), pair("A", "b=c"));
        assert_eq!(variable("export A = \"b c\""), pair("A", "b c"));
        assert_eq!(variable("# A=b"), None);
        assert_eq!(variable(""), None);
    }
}
