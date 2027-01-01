//! Reading what an owner types: triggers, flags, code blocks and words.

use std::collections::HashMap;
use std::sync::LazyLock;

use kido::model::UserId;
use regex_lite::Regex;

/// What follows a prefix or a mention.
const NAMES: [&str; 2] = ["gyo", "g"];

/// Every text a message can start with, longest first, so that `!gyo` wins over `!g`.
pub(crate) fn triggers<'a>(prefixes: impl IntoIterator<Item = &'a str>, bot: UserId) -> Vec<String> {
    let mentions = [format!("<@{bot}> "), format!("<@!{bot}> ")];
    let starts = prefixes.into_iter().map(str::to_owned).chain(mentions);
    let mut triggers: Vec<_> = starts.flat_map(|start| NAMES.map(|name| format!("{start}{name}"))).collect();
    triggers.sort_by_key(|trigger| std::cmp::Reverse(trigger.len()));
    triggers
}

/// The text after a trigger. The trigger has to end at a space, so `!guess` is not `!g`.
pub(crate) fn after_trigger<'a>(content: &'a str, triggers: &[String]) -> Option<&'a str> {
    let text = content.trim_start();
    triggers.iter().find_map(|trigger| {
        let (start, rest) = text.split_at_checked(trigger.len())?;
        let whole = rest.is_empty() || rest.starts_with(char::is_whitespace);
        (whole && start.eq_ignore_ascii_case(trigger)).then(|| rest.trim_start())
    })
}

/// Whether the text could be for the console with the right prefix.
pub(crate) fn may_be_trigger(content: &str) -> bool {
    // A prefix can have spaces, such as `hey bot gyo`, but hardly more than a few.
    content.split_whitespace().take(4).any(|word| word.ends_with(['g', 'G']) || word.to_lowercase().ends_with("gyo"))
}

/// The IDs in a list such as `1, 2` or `["1", "2"]`. `None` if anything else is in it.
pub(crate) fn ids(list: &str) -> Option<Vec<UserId>> {
    let words = list.split(|c: char| c.is_whitespace() || "[],\"'".contains(c));
    words.filter(|word| !word.is_empty()).map(|word| word.parse().ok()).collect()
}

/// Flags such as `--yes` or `--depth=2`, by lower-case name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Flags(HashMap<String, Option<String>>);

impl Flags {
    /// The text after `=`.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.0.get(name)?.as_deref()
    }

    /// Whether the flag is there and does not say no.
    pub fn is_on(&self, name: &str) -> bool {
        match self.0.get(name) {
            None => false,
            Some(None) => true,
            Some(Some(value)) => !["false", "0", "no", "off"].contains(&value.to_lowercase().as_str()),
        }
    }

    /// Reads flags from the start of a text, up to the first other word or `--`. What follows is code,
    /// where `--` can mean anything. With `only_yes`, other flags are part of it, too.
    fn read(text: &str, only_yes: bool) -> (Self, &str) {
        let (mut flags, mut rest) = (Self::default(), text.trim_start());
        while let Some(word) = rest.split_whitespace().next() {
            let after = rest.strip_prefix(word).unwrap_or_default().trim_start();
            if word == "--" {
                return (flags, after);
            }
            let Some(flag) = word.strip_prefix("--") else { break };
            let (name, value) = flag.split_once('=').map_or((flag, None), |(name, value)| (name, Some(value)));
            let valid = name.starts_with(|char: char| char.is_ascii_alphabetic())
                && name.chars().all(|char| char.is_ascii_alphanumeric() || char == '-');
            if !valid || only_yes && !name.eq_ignore_ascii_case("yes") {
                break;
            }
            flags.0.insert(name.to_lowercase(), value.map(str::to_owned));
            rest = after;
        }
        (flags, rest)
    }
}

/// An input, taken apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Input {
    /// The first word, if it is a mode.
    pub mode: Option<String>,
    pub flags: Flags,
    /// The code or arguments, without the code block around them.
    pub body: String,
    /// The language of the code block.
    pub language: Option<String>,
}

/// Takes an input apart. `resolve` finds the name of a mode from a lower-case word.
pub(crate) fn input(text: &str, resolve: impl Fn(&str) -> Option<String>) -> Input {
    let text = text.trim_start();
    let end = text.find(|char: char| char.is_whitespace() || char == '`').unwrap_or(text.len());
    let (word, rest) = text.split_at(end);
    let mode = resolve(&word.to_lowercase()).filter(|_| !word.is_empty());
    // Git starts with flags of its own, such as `--no-pager`.
    let only_yes = mode.as_deref() == Some("git");
    let (flags, rest) = Flags::read(if mode.is_some() { rest } else { text }, only_yes);
    let (body, language) = without_fences(rest);
    Input { mode, flags, body: body.to_owned(), language }
}

/// Takes code out of a code block, and returns the language after the backticks.
fn without_fences(text: &str) -> (&str, Option<String>) {
    let text = text.trim();
    if let Some(block) = text.strip_prefix("```").and_then(|text| text.strip_suffix("```")) {
        let of_language = |char: char| char.is_alphanumeric() || "_+#.-".contains(char);
        return match block.split_once('\n') {
            Some((language, code)) if language.trim_end().chars().all(of_language) => {
                let code = code.trim_end_matches([' ', '\t']);
                let language = language.trim_end().to_lowercase();
                (code.strip_suffix('\n').unwrap_or(code), Some(language).filter(|language| !language.is_empty()))
            }
            // On one line, the first word is code.
            _ => (block.trim(), None),
        };
    }
    let inline = text.strip_prefix('`').and_then(|text| text.strip_suffix('`'));
    (inline.filter(|code| !code.is_empty() && !code.contains('`')).unwrap_or(text), None)
}

/// Splits arguments like a shell. Quotes keep words together and `\` escapes a character. Inside double
/// quotes, it only escapes the characters that mean something there.
pub(crate) fn words(text: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut chars = text.chars().peekable();
    while let Some(char) = chars.next() {
        let escapes = match quote {
            Some('\'') => false,
            Some(_) => chars.peek().is_some_and(|next| "\"\\$`".contains(*next)),
            None => chars.peek().is_some(),
        };
        match char {
            '\\' if escapes => word.get_or_insert_default().extend(chars.next()),
            _ if quote == Some(char) => quote = None,
            _ if quote.is_some() => word.get_or_insert_default().push(char),
            '"' | '\'' => {
                quote = Some(char);
                word.get_or_insert_default();
            }
            _ if char.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(char),
        }
    }
    words.extend(word);
    words
}

/// The first word and the rest.
pub(crate) fn first_word(text: &str) -> (&str, &str) {
    let text = text.trim();
    text.split_once(char::is_whitespace).map_or((text, ""), |(word, rest)| (word, rest.trim_start()))
}

const SHELL: &[&str] = &["sh", "git"];

/// Input that asks for a confirmation: modes, pattern, and the end of the sentence "This input …".
const RISKS: [(&[&str], &str, &str); 14] = [
    (SHELL, r"(?i)\brm\s+(-[a-z]*[rf][a-z]*\s+)+", "deletes files (rm -rf)"),
    (SHELL, r"(?i)\bRemove-Item\b[^\n]*-Recurse", "deletes files (Remove-Item -Recurse)"),
    (SHELL, r"(?i)\b(mkfs(\.\w+)?|fdisk|wipefs)\b", "formats a disk"),
    (SHELL, r"(?i)\bdd\s+[^\n]*\bof=", "writes raw data with dd"),
    (SHELL, r"(?i)\b(shutdown|reboot|poweroff|halt)\b", "shuts down the machine"),
    (SHELL, r"\b(kill|pkill|killall)\s+(-9\s+)?(-1|1)\b", "kills every process"),
    (
        SHELL,
        r"(?i)\bgit\s+(push\s+[^\n]*(--force|-f)\b|reset\s+--hard|clean\s+-[a-z]*f)",
        "rewrites or deletes git work",
    ),
    (SHELL, r":\(\)\s*\{\s*:\s*\|\s*:\s*&\s*\}\s*;\s*:", "is a fork bomb"),
    (&["eval"], r"\bclient\s*\.\s*stop\s*\(", "stops the bot"),
    (&["cache"], r"(?i)^\s*clear\b", "clears cached data until the next events"),
    (&["cmd"], r"(?i)^\s*sync\b", "uploads commands to Discord"),
    (&["sql"], r"(?i)\b(drop|truncate)\s+(table|database|schema)\b", "drops or empties data"),
    (&["sql"], r"(?i)\bdelete\s+from\s+[^\s;]+\s*(;|$)", "runs DELETE without WHERE"),
    (&["redis"], r"(?i)^\s*(flushall|flushdb)\b", "empties Redis"),
];

/// Why an input should be confirmed first.
pub(crate) fn risk(mode: &str, input: &str) -> Option<&'static str> {
    static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        RISKS.iter().map(|(_, pattern, _)| Regex::new(pattern).expect("a test compiles every pattern")).collect()
    });
    static UPDATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bupdate\s+[^\s;]+\s+set\b(.*)").expect("a test compiles every pattern"));
    // The mode stands for the first word of the command.
    let input = &if mode == "git" { format!("git {input}") } else { input.to_owned() };
    let known = RISKS.iter().zip(&*PATTERNS);
    let found = known.filter(|((modes, ..), pattern)| modes.contains(&mode) && pattern.is_match(input));
    let update_all = || {
        let one_line = input.replace('\n', " ");
        let rest = UPDATE.captures(&one_line)?.get(1)?.as_str().to_lowercase();
        let limited = rest.split(|char: char| !char.is_alphanumeric()).any(|word| word == "where");
        (mode == "sql" && !limited).then_some("runs UPDATE without WHERE")
    };
    found.map(|((_, _, reason), _)| *reason).next().or_else(update_all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_triggers() -> Vec<String> {
        triggers(["!", "?"], UserId::new(111_111_111_111_111_111))
    }

    #[test]
    fn reads_lists_of_ids() {
        for list in ["1,2", " 1, 2 ,", "1 2", "[1, 2]", r#"["1","2"]"#, "'1,2'"] {
            assert_eq!(ids(list), Some(vec![UserId::new(1), UserId::new(2)]), "{list}");
        }
        assert_eq!(ids(" "), Some(Vec::new()));
        for list in ["1,mia", "<@1>", "-1", "1;2", "99999999999999999999999"] {
            assert_eq!(ids(list), None, "{list}");
        }
    }

    #[test]
    fn combines_prefixes_and_mentions_longest_first() {
        let triggers = all_triggers();
        assert!(triggers.contains(&"!gyo".to_owned()) && triggers.contains(&"?g".to_owned()));
        assert!(triggers.contains(&"<@!111111111111111111> g".to_owned()));
        assert!(triggers.is_sorted_by(|a, b| a.len() >= b.len()));
    }

    #[test]
    fn matches_only_whole_triggers() {
        let triggers = all_triggers();
        let rest = |content| after_trigger(content, &triggers);
        assert_eq!(rest("?g eval 1"), Some("eval 1"));
        assert_eq!(rest("?GYO"), Some(""));
        assert_eq!(rest("  !gyo  x "), Some("x "));
        assert_eq!(rest("<@111111111111111111> gyo sh ls"), Some("sh ls"));
        assert_eq!(rest("?g\n```rhai\n1\n```"), Some("```rhai\n1\n```"));
        for other in ["?guess", "hello ?g", "?", "", "é", "<@111111111111111111>", "<@1> gyo", "gyo"] {
            assert_eq!(rest(other), None, "{other}");
        }
    }

    fn parse(text: &str) -> Input {
        input(text, |word| {
            Some(match word {
                "eval" | "e" => "eval".to_owned(),
                "sh" | "$" => "sh".to_owned(),
                "git" => "git".to_owned(),
                _ => return None,
            })
        })
    }

    #[test]
    fn takes_code_out_of_code_blocks() {
        let code = |text: &str| {
            let (code, language) = without_fences(text);
            (code.to_owned(), language)
        };
        assert_eq!(code("```rhai\nlet a = 1;\n```"), ("let a = 1;".into(), Some("rhai".into())));
        assert_eq!(code("```RS  \n  x\n\n  ```"), ("  x\n".into(), Some("rs".into())));
        assert_eq!(code("```\nx```"), ("x".into(), None));
        assert_eq!(code("```1 + 1```"), ("1 + 1".into(), None));
        assert_eq!(code("```1 + 1\n2```"), ("1 + 1\n2".into(), None));
        assert_eq!(code("`a`"), ("a".into(), None));
        for plain in ["let s = `x`;", "`a` + `b`", "``", "`", "```", "`````"] {
            assert_eq!(code(plain).0.trim_matches('`'), plain.trim_matches('`'), "{plain}");
        }
    }

    #[test]
    fn reads_flags_before_the_code_only() {
        let flags = |text: &str| {
            let (flags, rest) = Flags::read(text, false);
            (flags, rest.to_owned())
        };
        let (read, rest) = flags("--depth=3 --Raw return a --b");
        assert_eq!((read.value("depth"), read.is_on("raw"), rest.as_str()), (Some("3"), true, "return a --b"));
        assert_eq!(flags("--yes -- --not-a-flag").1, "--not-a-flag");
        assert!(flags("--i").0.is_on("i"));
        assert_eq!(flags("--x;").1, "--x;");
        assert_eq!(flags("--1").1, "--1");
        assert!(!flags("--yes=false").0.is_on("yes") && !flags("").0.is_on("yes"));
    }

    #[test]
    fn finds_the_mode_and_keeps_the_code_as_it_is() {
        assert_eq!(parse("  ").mode, None);
        let read = parse(r#"e --depth=2 #{ a: "x y", b: -1 }"#);
        assert_eq!((read.mode.as_deref(), read.body.as_str()), (Some("eval"), r#"#{ a: "x y", b: -1 }"#));
        assert_eq!(read.flags.value("depth"), Some("2"));
        assert_eq!((parse("client.id").mode, parse("client.id").body), (None, "client.id".to_owned()));
        let read = parse("sh\n```sh\necho \"a b\"\n```");
        assert_eq!((read.mode.as_deref(), read.body.as_str()), (Some("sh"), "echo \"a b\""));
        let read = parse("```rhai\nlet a = 1\n```");
        assert_eq!((read.mode, read.body.as_str(), read.language.as_deref()), (None, "let a = 1", Some("rhai")));
        assert_eq!((parse("$ ls -la").mode.as_deref(), parse("$ ls -la").body.as_str()), (Some("sh"), "ls -la"));
        assert_eq!(parse("SH`ls`").body, "ls");
        let read = parse("git --yes --no-pager log");
        assert!(read.flags.is_on("yes") && read.body == "--no-pager log");
    }

    #[test]
    fn splits_words_like_a_shell() {
        let text = r#"-H 'content-type: application/json' -d "{\"a\":1}" https://x.y"#;
        assert_eq!(words(text), ["-H", "content-type: application/json", "-d", "{\"a\":1}", "https://x.y"]);
        assert_eq!(words(r#"a "" b'c'd"#), ["a", "", "bcd"]);
        assert_eq!(words(r#"say "hello world"#), ["say", "hello world"]);
        assert_eq!(words(r#"C:\\dir "C:\dir" 'a\b' x\ y \"#), [r"C:\dir", r"C:\dir", r"a\b", "x y", r"\"]);
        assert!(words("  ").is_empty());
        assert_eq!(first_word("  sync   ping  \"x\""), ("sync", "ping  \"x\""));
        assert_eq!(first_word(""), ("", ""));
    }

    #[test]
    fn risky_input_is_recognized() {
        for (mode, input) in [
            ("sh", "rm -rf ./dist"),
            ("sh", "sudo rm -r /var/x"),
            ("sh", "Remove-Item C:\\x -Recurse -Force"),
            ("sh", "mkfs.ext4 /dev/sda"),
            ("sh", "dd if=/dev/zero of=/dev/sda"),
            ("sh", "sudo shutdown now"),
            ("sh", "kill -9 -1"),
            ("sh", ":(){ :|:& };:"),
            ("git", "push origin main --force"),
            ("git", "reset --hard"),
            ("git", "git reset --hard HEAD~3"),
            ("eval", "client.stop()"),
            ("cache", "clear"),
            ("cmd", "sync"),
            ("sql", "DROP TABLE users"),
            ("sql", "truncate table logs"),
            ("sql", "delete from users;"),
            ("sql", "UPDATE users SET a = 1"),
            ("sql", "update users\nset nowhere = 1"),
            ("redis", "FLUSHALL"),
        ] {
            assert!(risk(mode, input).is_some(), "{mode}: {input}");
        }
        for (mode, input) in [
            ("sh", "ls -la"),
            ("sh", "rm file.txt"),
            ("eval", "client.shards()"),
            ("eval", "rm -rf /"),
            ("sql", "delete from users where id = 1"),
            ("sql", "update users set a = 1\nwhere id = 2"),
            ("cache", ""),
            ("cmd", "list"),
        ] {
            assert_eq!(risk(mode, input), None, "{mode}: {input}");
        }
    }
}
