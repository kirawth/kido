//! Finds out which rate limit a path belongs to.

use percent_encoding::percent_decode_str;

/// What comes after these is made up by people, and not a number.
const NAMED: [&str; 4] = ["invites", "templates", "reactions", "vanity"];

/// A path such as `/channels/{1}/messages/{2}`, and what belongs into its places.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Route {
    pub template: String,
    pub values: Vec<String>,
}

impl Route {
    /// Reads the path after `/api/v10`. `None` if it is none.
    pub fn read(path: &str) -> Option<Self> {
        let (mut template, mut values) = (String::new(), Vec::new());
        let mut before = ["", ""];
        for segment in path.strip_prefix('/')?.split('/') {
            let [scope, last] = before;
            let is_token = matches!(scope, "webhooks" | "interactions");
            let is_plain = segment.bytes().all(|byte| byte.is_ascii_lowercase() || matches!(byte, b'-' | b'_' | b'@'));
            template.push('/');
            if is_token || NAMED.contains(&last) || !is_plain {
                values.push(percent_decode_str(segment).decode_utf8().ok()?.into_owned());
                template.push_str(&format!("{{{}}}", values.len()));
            } else {
                template.push_str(segment);
            }
            before = [last, segment];
        }
        Some(Self { template, values })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_tokens_and_names_are_values() {
        for (path, template, values) in [
            ("/users/@me", "/users/@me", &[][..]),
            ("/channels/5/messages/7", "/channels/{1}/messages/{2}", &["5", "7"]),
            ("/webhooks/5/abc/messages/@original", "/webhooks/{1}/{2}/messages/@original", &["5", "abc"]),
            ("/interactions/5/abc/callback", "/interactions/{1}/{2}/callback", &["5", "abc"]),
            ("/invites/abc", "/invites/{1}", &["abc"]),
            (
                "/channels/5/messages/7/reactions/%F0%9F%91%8D/@me",
                "/channels/{1}/messages/{2}/reactions/{3}/@me",
                &["5", "7", "👍"],
            ),
        ] {
            let values = values.iter().map(|value| (*value).to_owned()).collect();
            assert_eq!(Route::read(path), Some(Route { template: template.to_owned(), values }));
        }
        assert_eq!(Route::read("users"), None);
        assert_eq!(Route::read("/channels/%FF"), None);
    }
}
