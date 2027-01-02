//! Which language to use, and how it counts. `kido::languages!` makes the texts.

use crate::model::Locale;

/// Finds the first of the `wanted` languages among those that there are texts for, which are names like `en-US`.
/// Without an exact match, another variant of the language counts, such as `en-US` for `en-GB`.
pub fn pick(available: &[&str], wanted: &[Locale]) -> Option<usize> {
    fn base(language: &str) -> &str {
        language.split('-').next().unwrap_or(language)
    }
    wanted.iter().map(Locale::as_str).find_map(|wanted| {
        let exact = available.iter().position(|language| *language == wanted);
        exact.or_else(|| available.iter().position(|language| base(language) == base(wanted)))
    })
}

/// The form of a word for a number of things: `zero`, `one`, `two`, `few`, `many` or `other`, by the rules of
/// Unicode CLDR for whole numbers. Knows all languages of Discord.
pub fn form(language: &str, count: u64) -> &'static str {
    let (ten, hundred) = (count % 10, count % 100);
    let few = (2..=4).contains(&ten) && !(12..=14).contains(&hundred);
    let one_of_ten = ten == 1 && hundred != 11;
    let million = count != 0 && count.is_multiple_of(1_000_000);
    match language.split('-').next().unwrap_or(language) {
        "ja" | "ko" | "th" | "vi" | "id" | "zh" => "other",
        "fr" | "pt" if count <= 1 => "one",
        "hi" if count <= 1 => "one",
        "es" | "it" | "fr" | "pt" if million => "many",
        "ru" | "uk" if one_of_ten => "one",
        "ru" | "uk" if few => "few",
        "ru" | "uk" => "many",
        "hr" if one_of_ten => "one",
        "hr" if few => "few",
        "hr" => "other",
        "lt" if ten == 1 && !(11..=19).contains(&hundred) => "one",
        "lt" if ten >= 2 && !(11..=19).contains(&hundred) => "few",
        "lt" => "other",
        "ar" if count == 0 => "zero",
        "ar" if (3..=10).contains(&hundred) => "few",
        "ar" if hundred >= 11 => "many",
        _ if count == 1 => "one",
        "ar" | "he" if count == 2 => "two",
        "cs" if (2..=4).contains(&count) => "few",
        "pl" if few => "few",
        "pl" => "many",
        "ro" if count == 0 || (1..=19).contains(&hundred) => "few",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_like_each_language() {
        for (language, expected) in [
            ("en-US", "0 other, 1 one, 2 other, 11 other, 21 other, 101 other"),
            ("fr", "0 one, 1 one, 2 other, 1000000 many"),
            ("pl", "0 many, 1 one, 2 few, 5 many, 12 many, 21 many, 22 few"),
            ("ru", "0 many, 1 one, 3 few, 5 many, 11 many, 21 one, 24 few, 112 many"),
            ("cs", "1 one, 4 few, 5 other, 22 other"),
            ("ar", "0 zero, 1 one, 2 two, 3 few, 11 many, 100 other, 103 few"),
            ("ro", "0 few, 1 one, 19 few, 20 other, 101 few"),
            ("lt", "1 one, 9 few, 11 other, 21 one, 20 other"),
            ("hr", "1 one, 21 one, 3 few, 5 other"),
            ("he", "1 one, 2 two, 3 other"),
            ("ja", "1 other"),
        ] {
            for case in expected.split(", ") {
                let (count, form) = case.split_once(' ').unwrap();
                assert_eq!(super::form(language, count.parse().unwrap()), form, "{language} {count}");
            }
        }
    }

    #[test]
    fn finds_the_nearest_language() {
        let pick = |wanted: &[&str]| {
            let wanted: Vec<_> = wanted.iter().map(|&name| Locale::from(name)).collect();
            super::pick(&["de", "en-US", "pt-BR"], &wanted)
        };
        assert_eq!(pick(&["en-GB"]), Some(1));
        assert_eq!(pick(&["ja", "de"]), Some(0));
        assert_eq!((pick(&["ja"]), pick(&[])), (None, None));
    }
}
