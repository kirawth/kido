//! Texts in several languages, from a folder with a file for each.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::{Attribute, Ident, LitStr, Token, Visibility, parenthesized};

/// `pub struct Texts("languages", default = "en-US");`
pub struct Languages {
    docs: Vec<Attribute>,
    vis: Visibility,
    name: Ident,
    folder: LitStr,
    default: LitStr,
}

impl Parse for Languages {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let (docs, vis) = (input.call(Attribute::parse_outer)?, input.parse()?);
        input.parse::<Token![struct]>()?;
        let name = input.parse()?;
        let inner;
        parenthesized!(inner in input);
        let folder = inner.parse()?;
        inner.parse::<Token![,]>()?;
        inner.parse::<Token![default]>()?;
        inner.parse::<Token![=]>()?;
        let default = inner.parse()?;
        inner.parse::<Option<Token![,]>>()?;
        input.parse::<Option<Token![;]>>()?;
        Ok(Self { docs, vis, name, folder, default })
    }
}

/// The forms of a word that languages have. Each has at least the last one.
const FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

enum Text {
    Plain(Vec<Part>),
    Plural(BTreeMap<String, Vec<Part>>),
}

#[derive(Clone, PartialEq)]
enum Part {
    Text(String),
    Value(String),
}

struct Language {
    /// Such as `de`.
    name: String,
    file: PathBuf,
    texts: BTreeMap<String, Text>,
}

pub fn expand(languages: &Languages) -> syn::Result<TokenStream> {
    let Languages { docs, vis, name, folder, default } = languages;
    let root = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_default().join(folder.value());
    let all = read(&root).map_err(|error| syn::Error::new(folder.span(), error))?;
    let Some(first) = all.iter().find(|language| language.name == default.value()) else {
        return Err(syn::Error::new(default.span(), format!("there is no `{}.toml` in the folder", default.value())));
    };
    let mut mistakes = Vec::new();
    let mut missing = Vec::new();
    for language in all.iter().filter(|language| language.name != first.name) {
        for (key, text) in &language.texts {
            match first.texts.get(key) {
                None => mistakes.push(format!("{}: `{key}` is not in {}", language.name, first.name)),
                Some(original) => {
                    let known = values(original);
                    for value in values(text).into_iter().filter(|value| !known.contains(value)) {
                        mistakes.push(format!("{}: `{key}` has no `{{{value}}}` in {}", language.name, first.name));
                    }
                    if matches!(text, Text::Plural(_)) != matches!(original, Text::Plural(_)) {
                        mistakes.push(format!("{}: `{key}` has forms in only one of the languages", language.name));
                    }
                }
            }
        }
        let gone = first.texts.keys().filter(|key| !language.texts.contains_key(*key));
        missing.extend(gone.map(|key| format!("{}: {key}", language.name)));
    }
    if !mistakes.is_empty() {
        return Err(syn::Error::new(folder.span(), mistakes.join("\n")));
    }

    let methods = first.texts.iter().map(|(key, original)| method(key, original, first, &all));
    let methods = methods.collect::<Result<Vec<_>, _>>().map_err(|error| syn::Error::new(folder.span(), error))?;
    let names: Vec<_> = all.iter().map(|language| &language.name).collect();
    let default = all.iter().position(|language| language.name == first.name).unwrap_or_default();
    let files = all.iter().map(|language| language.file.to_string_lossy().into_owned());
    Ok(quote! {
        #(#docs)*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #vis struct #name(usize);

        #[allow(dead_code, clippy::too_many_arguments, reason = "the bot decides what it uses")]
        impl #name {
            /// The languages that there are texts for.
            pub const LANGUAGES: &'static [&'static str] = &[#(#names),*];
            /// What is not translated, such as `de: hello`. The default language is used for it.
            pub const MISSING: &'static [&'static str] = &[#(#missing),*];

            /// The texts for whoever used a command, button or form. See
            /// [`BaseContext::languages`](::kido::context::BaseContext::languages).
            pub async fn of<S: ::kido::handler::State>(ctx: &::kido::context::BaseContext<S>) -> Self {
                Self::best(&ctx.languages().await)
            }

            /// The texts for the first of these languages that there is a file for, or for the default.
            pub fn best(languages: &[::kido::model::Locale]) -> Self {
                Self(::kido::languages::pick(Self::LANGUAGES, languages).unwrap_or(#default))
            }

            /// The language of these texts.
            pub fn language(self) -> &'static str {
                Self::LANGUAGES.get(self.0).copied().unwrap_or_default()
            }

            #(#methods)*
        }

        // So that Cargo notices a change.
        const _: &[&str] = &[#(include_str!(#files)),*];
    })
}

/// A method with a branch for each language.
fn method(key: &str, original: &Text, first: &Language, all: &[Language]) -> Result<TokenStream, String> {
    let ident = |name: &str| {
        syn::parse_str::<Ident>(name).map_err(|_| format!("`{key}`: `{name}` cannot be the name of a method or value"))
    };
    let name = ident(&key.replace('.', "_"))?;
    let mut seen = values(original);
    let plural = matches!(original, Text::Plural(_));
    seen.retain(|value| !plural || value != "count");
    let arguments = seen.iter().map(|value| ident(value)).collect::<Result<Vec<_>, _>>()?;
    let count = plural.then(|| quote!(count: u64,));
    let write = |parts: &[Part]| {
        let parts = parts.iter().map(|part| match part {
            Part::Text(text) => quote!(out.push_str(#text);),
            Part::Value(value) => {
                let value = Ident::new(value, Span::call_site());
                quote!({
                    let _ = ::std::fmt::Write::write_fmt(&mut out, format_args!("{}", #value));
                })
            }
        });
        quote!({ #(#parts)* })
    };
    let branch = |language: &Language| match language.texts.get(key) {
        Some(Text::Plain(parts)) => Some(write(parts)),
        Some(Text::Plural(forms)) => {
            let name = &language.name;
            let other = forms.get("other").map(|parts| write(parts));
            let arms = forms.iter().filter(|(form, _)| *form != "other").map(|(form, parts)| {
                let (form, text) = (form.as_str(), write(parts));
                quote!(#form => #text)
            });
            Some(quote!({ match ::kido::languages::form(#name, count) { #(#arms,)* _ => #other } }))
        }
        None => None,
    };
    let others = all.iter().enumerate().filter(|(_, language)| language.name != first.name);
    let arms = others.filter_map(|(index, language)| branch(language).map(|text| quote!(#index => #text)));
    let original_text = branch(first);
    let doc = match original {
        Text::Plain(parts) => show(parts),
        Text::Plural(forms) => forms.get("other").map(|parts| show(parts)).unwrap_or_default(),
    };
    Ok(quote! {
        #[doc = #doc]
        pub fn #name(self, #count #(#arguments: impl ::std::fmt::Display),*) -> String {
            let mut out = String::new();
            match self.0 { #(#arms,)* _ => #original_text }
            out
        }
    })
}

fn show(parts: &[Part]) -> String {
    let text: String = parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => text.clone(),
            Part::Value(value) => format!("{{{value}}}"),
        })
        .collect();
    format!("```text\n{}\n```", text.replace("```", "\u{27}\u{27}\u{27}"))
}

/// The values of a text, in the order they come.
fn values(text: &Text) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let parts: Vec<&Part> = match text {
        Text::Plain(parts) => parts.iter().collect(),
        Text::Plural(forms) => forms.values().flatten().collect(),
    };
    let values = parts.into_iter().filter_map(|part| match part {
        Part::Value(value) => Some(value.clone()),
        Part::Text(_) => None,
    });
    values.filter(|value| seen.insert(value.clone())).collect()
}

fn read(folder: &Path) -> Result<Vec<Language>, String> {
    let failed = |error: std::io::Error| format!("could not read {}: {error}", folder.display());
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(failed)? {
        let file = entry.map_err(failed)?.path();
        if file.extension().is_some_and(|extension| extension == "toml") {
            files.push(file);
        }
    }
    files.sort();
    let mut languages = Vec::new();
    for file in files {
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let content = std::fs::read_to_string(&file).map_err(failed)?;
        let texts = group(parse(&content).map_err(|error| format!("{name}.toml, {error}"))?);
        let texts = texts.map_err(|error| format!("{name}.toml: {error}"))?;
        languages.push(Language { name, file, texts });
    }
    Ok(languages)
}

/// Puts the forms of a text together.
fn group(lines: Vec<(Vec<String>, String)>) -> Result<BTreeMap<String, Text>, String> {
    let is_plural = |table: &[String]| {
        let mut inside = lines.iter().filter(|(path, _)| path.split_last().is_some_and(|(_, parent)| parent == table));
        let mut other = false;
        let all = inside.all(|(path, _)| {
            let form = path.last().map(String::as_str).unwrap_or_default();
            other |= form == "other";
            FORMS.contains(&form)
        });
        all && other
    };
    let mut texts = BTreeMap::new();
    for (path, text) in &lines {
        let (parts, whole) = (split(text).map_err(|error| format!("`{}`: {error}", path.join(".")))?, path.join("."));
        let (key, is_new) = match path.split_last() {
            Some((form, table)) if !table.is_empty() && is_plural(table) => {
                let Text::Plural(forms) = texts.entry(table.join(".")).or_insert_with(|| Text::Plural(BTreeMap::new()))
                else {
                    return Err(format!("`{}` is a text and a table", table.join(".")));
                };
                (whole, forms.insert(form.clone(), parts).is_none())
            }
            _ => (whole.clone(), texts.insert(whole, Text::Plain(parts)).is_none()),
        };
        if !is_new {
            return Err(format!("`{key}` is there twice"));
        }
    }
    Ok(texts)
}

/// Reads tables and texts, which is all of TOML that these files need.
fn parse(content: &str) -> Result<Vec<(Vec<String>, String)>, String> {
    let mut found = Vec::new();
    let mut table = Vec::new();
    let mut lines = content.lines().enumerate();
    while let Some((number, line)) = lines.next() {
        let wrong = |what: &str| format!("line {}: {what}", number + 1);
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let names = |path: &str| -> Result<Vec<String>, String> {
            let names = path.split('.').map(|name| name.trim().trim_matches('"').to_owned()).collect::<Vec<_>>();
            let fits = |name: &String| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
            let problem = "names have letters, digits and `_`";
            if names.iter().all(fits) { Ok(names) } else { Err(wrong(problem)) }
        };
        if let Some(name) = line.strip_prefix('[') {
            let (name, _) = name.split_once(']').ok_or_else(|| wrong("`]` is missing"))?;
            table = names(name)?;
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| wrong("expected `name = \"text\"`"))?;
        let path = [table.clone(), names(key)?].concat();
        let value = value.trim_start();
        if let Some(start) = value.strip_prefix("\"\"\"") {
            let mut text = start.to_owned();
            while !text.contains("\"\"\"") {
                let (_, next) = lines.next().ok_or_else(|| wrong("the text has no end"))?;
                // The first line break does not count.
                if !text.is_empty() || !start.is_empty() {
                    text.push('\n');
                }
                text.push_str(next);
                if start.is_empty() && next.is_empty() && text.is_empty() {
                    text.push('\n');
                }
            }
            let (text, _) = text.split_once("\"\"\"").unwrap_or_default();
            found.push((path, unescape(text).map_err(|error| wrong(&error))?));
            continue;
        }
        let quote = value.chars().next().filter(|quote| "\"'".contains(*quote));
        let quote = quote.ok_or_else(|| wrong("the text needs quotes"))?;
        let inside = value.get(1..).unwrap_or_default();
        let mut escaped = false;
        let end = inside.find(|char: char| {
            let end = char == quote && !escaped;
            escaped = quote == '"' && char == '\\' && !escaped;
            end
        });
        let text = end.and_then(|end| inside.get(..end)).ok_or_else(|| wrong("the text has no end"))?;
        let text = if quote == '"' { unescape(text).map_err(|error| wrong(&error))? } else { text.to_owned() };
        found.push((path, text));
    }
    Ok(found)
}

fn unescape(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        if char != '\\' {
            out.push(char);
            continue;
        }
        let code = |chars: &mut std::str::Chars<'_>, digits| {
            let hex: String = chars.take(digits).collect();
            u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).ok_or(format!("`\\u{hex}` is no character"))
        };
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(same @ ('"' | '\\')) => out.push(same),
            Some('u') => out.push(code(&mut chars, 4)?),
            Some('U') => out.push(code(&mut chars, 8)?),
            other => return Err(format!("`\\{}` means nothing", other.unwrap_or(' '))),
        }
    }
    Ok(out)
}

/// Finds `{values}`. Two brackets stand for one.
fn split(text: &str) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut plain = String::new();
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        match char {
            '{' | '}' if chars.peek() == Some(&char) => {
                chars.next();
                plain.push(char);
            }
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(next) => name.push(next),
                        None => return Err("`{` is not closed".into()),
                    }
                }
                let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
                if name.is_empty() || !name.chars().all(fits) {
                    return Err(format!("`{{{name}}}` should have a name in small letters"));
                }
                if !plain.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut plain)));
                }
                parts.push(Part::Value(name));
            }
            '}' => return Err("`}` was not opened. Write `}}` for the character".into()),
            _ => plain.push(char),
        }
    }
    if !plain.is_empty() {
        parts.push(Part::Text(plain));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(content: &str) -> String {
        match parse(content).and_then(group) {
            Ok(_) => "none".into(),
            Err(error) => error,
        }
    }

    #[test]
    fn says_what_is_wrong() {
        for (content, expected) in [
            ("hello", "line 1: expected `name = \"text\"`"),
            ("\n[a]\nb = no", "line 3: the text needs quotes"),
            ("a = \"b", "line 1: the text has no end"),
            (r#"a = "b\d""#, "line 1: `\\d` means nothing"),
            ("a = \"{b\"", "`a`: `{` is not closed"),
            ("a = \"{B c}\"", "`a`: `{B c}` should have a name in small letters"),
            ("a = \"1\"\na = \"2\"", "`a` is there twice"),
            ("a-b = \"1\"", "line 1: names have letters, digits and `_`"),
            ("a.one = \"1\"\na.other = \"2\"\na.more = \"3\"", "none"),
        ] {
            assert_eq!(problem(content), expected, "{content}");
        }
    }
}
