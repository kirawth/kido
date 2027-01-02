//! Messages as web pages: a transcript of a channel, and a preview of a message that you are writing.
//!
//! ```
//! use kido_core::Result;
//! use kido_core::client::Client;
//! use kido_core::handler::State;
//! use kido_core::model::ChannelId;
//! use kido_core::model::body::CreateMessage;
//!
//! async fn close_ticket<S: State>(client: &Client<S>, ticket: ChannelId, log: ChannelId) -> Result {
//!     let transcript = client.transcript(ticket, 5_000).await?;
//!     let text = format!("{} messages", transcript.messages);
//!     log.send(client, CreateMessage::new().content(text).file(transcript.into_file("ticket.html"))).await?;
//!     Ok(())
//! }
//!
//! // While you design a message, open this file in a browser.
//! let html = CreateMessage::new().content("**Hello!**").preview();
//! # assert!(html.contains("<strong>Hello!</strong>"));
//! # std::fs::write(std::env::temp_dir().join("preview.html"), html).unwrap();
//! ```
//!
//! What people wrote is escaped, and the pages run no scripts. They link to pictures and files at Discord, and those
//! links stop working after about a day. So a page shows texts for good, and pictures only for a while.

#![allow(clippy::indexing_slicing, reason = "reading a missing field of a JSON value gives `null`")]

use std::collections::HashMap;
use std::fmt::Write;

use serde_json::Value;

use crate::Result;
use crate::client::Client;
use crate::model::body::{CreateMessage, File};
use crate::model::*;

/// A channel as a web page, from [`Client::transcript`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Transcript {
    /// The page. It is complete in itself.
    pub html: String,
    /// How many messages it has.
    pub messages: usize,
}

impl Transcript {
    /// The page as a file to send.
    pub fn into_file(self, name: impl Into<String>) -> File {
        File::new(name, self.html)
    }
}

impl<S> Client<S> {
    /// Saves the last messages of a channel, at most this many, as a web page.
    pub async fn transcript(&self, channel: impl Into<ChannelId>, most: usize) -> Result<Transcript> {
        let channel = channel.into();
        let name = self.http().get_channel(channel).await?.name.unwrap_or_else(|| "Direct messages".to_owned());
        // The newest one comes first.
        let mut messages = self.http().all_messages(channel).most(most).all().await?;
        messages.reverse();
        Ok(transcript(&name, &messages))
    }
}

/// Draws messages, the oldest first, as a web page. [`Client::transcript`] also loads them.
pub fn transcript(title: &str, messages: &[Message]) -> Transcript {
    let mut names = Names::default();
    let messages: Vec<_> = messages.iter().filter_map(|message| crate::model::to_value(message).ok()).collect();
    messages.iter().for_each(|message| names.learn(message));
    let mut body = String::new();
    let count = messages.len();
    let _ = write!(body, "<h1>#{}</h1><p class=\"note\">{count} messages</p>", escape(title));
    for message in &messages {
        let id = message["author"]["id"].as_str().unwrap_or_default();
        let user: Option<User> = serde_json::from_value(message["author"].clone()).ok();
        let avatar = user.as_ref().map(User::avatar_url).unwrap_or_default();
        let time = time(message["timestamp"].as_str().unwrap_or_default());
        let edited = if message["edited_timestamp"].is_null() { "" } else { " (edited)" };
        let bot = if message["author"]["bot"] == true { "<span class=\"bot\">APP</span>" } else { "" };
        let _ = write!(
            body,
            "<div class=\"message\"><img class=\"avatar\" src=\"{}\" alt=\"\"><div><b title=\"{}\">{}</b>{bot} \
             <small>{time}{edited}</small>",
            address(&avatar),
            escape(id),
            escape(names.users.get(id).map_or("somebody", String::as_str)),
        );
        if let Some(content) = message["referenced_message"]["content"].as_str() {
            let short: String = content.chars().take(100).collect();
            let _ = write!(body, "<div class=\"reply\">↱ {}</div>", escape(&short));
        }
        draw(&mut body, message, &names);
        body.push_str("</div></div>");
    }
    Transcript { html: page(title, &body), messages: count }
}

impl CreateMessage {
    /// The message as a web page that looks about like Discord, to open in a browser while you design it. Files that
    /// belong to the message are not shown.
    pub fn preview(&self) -> String {
        let message = crate::model::to_value(self).unwrap_or_default();
        let mut body = "<div class=\"message\"><div>".to_owned();
        draw(&mut body, &message, &Names::default());
        body.push_str("</div></div>");
        page("Preview", &body)
    }
}

const STYLE: &str = "
:root{color-scheme:dark;--back:#313338;--card:#2b2d31;--line:#4e5058;--text:#dbdee1;--dim:#a3a6ab;--link:#4ba6ff}
@media (prefers-color-scheme:light){:root{color-scheme:light;--back:#fff;--card:#f2f3f5;--line:#c4c9ce;--text:#2e3338;\
--dim:#5c5e66;--link:#0067c0}}
body{background:var(--back);color:var(--text);font:16px/1.4 system-ui,sans-serif;max-width:900px;margin:0 auto;padding:16px}
a{color:var(--link)}small,.note,.reply,.sub{color:var(--dim);font-size:13px}
.message{display:flex;gap:16px;margin:16px 0;overflow-wrap:anywhere}.message>div{min-width:0}
.avatar{width:40px;height:40px;border-radius:50%;flex:none}.bot{background:#5865f2;color:#fff;border-radius:4px;\
font-size:10px;padding:1px 4px;margin-left:4px}
code,pre{background:var(--card);border-radius:4px;font-family:ui-monospace,monospace;font-size:14px;padding:2px 4px}
pre{border:1px solid var(--line);padding:8px;white-space:pre-wrap}
blockquote{border-left:4px solid var(--line);margin:0;padding-left:12px}
.mention{background:#5865f24d;border-radius:3px;padding:0 2px}
.spoiler{background:var(--line);color:transparent;border-radius:3px}.spoiler:hover{color:inherit;background:var(--card)}
.emoji{height:1.375em;vertical-align:middle}.picture{max-width:min(100%,420px);max-height:320px;border-radius:8px;display:block;margin:4px 0}
.card{background:var(--card);border:1px solid var(--line);border-left-width:4px;border-radius:4px;max-width:520px;\
padding:8px 16px 12px;margin:4px 0}
.fields{display:flex;flex-wrap:wrap;gap:8px 16px}.field{flex:1 1 100%}.field.inline{flex:1 1 28%}
.row{display:flex;flex-wrap:wrap;gap:8px;margin:4px 0}.section{display:flex;justify-content:space-between;gap:16px}
.button,.select{background:var(--line);color:#fff;border-radius:8px;padding:6px 16px;font-size:14px;text-decoration:none}
.s1{background:#5865f2}.s3{background:#248046}.s4{background:#da373c}.off{opacity:.5}
.select{background:var(--card);color:var(--dim);border:1px solid var(--line);min-width:200px}
h1,h2,h3{margin:8px 0 4px}h1{font-size:24px}h2{font-size:20px}h3{font-size:16px}ul{margin:4px 0;padding-left:24px}hr{border:0;border-top:1px solid var(--line)}
";

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src https:; style-src 'unsafe-inline'\">\
         <meta name=\"referrer\" content=\"no-referrer\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>{}</title><style>{STYLE}</style></head>\
         <body>{body}</body></html>\n",
        escape(title)
    )
}

/// What mentions stand for.
#[derive(Default)]
struct Names {
    users: HashMap<String, String>,
    channels: HashMap<String, String>,
}

impl Names {
    fn learn(&mut self, message: &Value) {
        let mentions = message["mentions"].as_array().into_iter().flatten();
        for user in mentions.chain([&message["author"]]) {
            let name = user["global_name"].as_str().or(user["username"].as_str());
            if let (Some(id), Some(name)) = (user["id"].as_str(), name) {
                self.users.insert(id.to_owned(), name.to_owned());
            }
        }
        for channel in message["mention_channels"].as_array().into_iter().flatten() {
            if let (Some(id), Some(name)) = (channel["id"].as_str(), channel["name"].as_str()) {
                self.channels.insert(id.to_owned(), name.to_owned());
            }
        }
    }
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for char in text.chars() {
        match char {
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(char),
        }
    }
    escaped
}

/// An address for an attribute. Nothing but the web, so that a link cannot run a script.
fn address(url: &str) -> String {
    if url.starts_with("https://") || url.starts_with("http://") { escape(url) } else { String::new() }
}

fn time(text: &str) -> String {
    escape(text).get(..16).map(|time| time.replace('T', " ")).unwrap_or_default()
}

fn each(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn draw(out: &mut String, message: &Value, names: &Names) {
    if let Some(content) = message["content"].as_str() {
        let _ = write!(out, "<div>{}</div>", markdown(content, names));
    }
    for file in each(&message["attachments"]) {
        attachment(out, file);
    }
    for embed in each(&message["embeds"]) {
        draw_embed(out, embed, names);
    }
    for component in each(&message["components"]) {
        draw_component(out, component, names);
    }
    for sticker in each(&message["sticker_items"]) {
        let _ = write!(out, "<div class=\"note\">Sticker: {}</div>", escape(string(&sticker["name"])));
    }
    if let Some(question) = message["poll"]["question"]["text"].as_str() {
        let _ = write!(out, "<div class=\"card\"><b>{}</b><ul>", escape(question));
        for answer in each(&message["poll"]["answers"]) {
            let _ = write!(out, "<li>{}</li>", escape(string(&answer["poll_media"]["text"])));
        }
        out.push_str("</ul></div>");
    }
    let reactions = each(&message["reactions"]).map(|reaction| {
        let emoji = escape(string(&reaction["emoji"]["name"]));
        format!("<span class=\"note\">{emoji} {}</span>", reaction["count"].as_u64().unwrap_or_default())
    });
    let reactions: Vec<_> = reactions.collect();
    if !reactions.is_empty() {
        let _ = write!(out, "<div class=\"row\">{}</div>", reactions.join(""));
    }
}

fn attachment(out: &mut String, file: &Value) {
    let (url, name) = (address(string(&file["url"])), escape(string(&file["filename"])));
    if string(&file["content_type"]).starts_with("image/") && !url.is_empty() {
        let _ = write!(out, "<a href=\"{url}\"><img class=\"picture\" src=\"{url}\" alt=\"{name}\"></a>");
    } else {
        let _ = write!(out, "<div>📎 <a href=\"{url}\">{name}</a></div>");
    }
}

fn picture(out: &mut String, url: &str) {
    if url.starts_with("https://") {
        let _ = write!(out, "<img class=\"picture\" src=\"{}\" alt=\"\">", escape(url));
    } else if !url.is_empty() {
        let _ = write!(out, "<div class=\"note\">🖼 {}</div>", escape(url));
    }
}

fn border(color: &Value) -> String {
    color.as_u64().map(|color| format!(" style=\"border-left-color:#{:06x}\"", color & 0xFF_FF_FF)).unwrap_or_default()
}

fn draw_embed(out: &mut String, embed: &Value, names: &Names) {
    let _ = write!(out, "<div class=\"card\"{}>", border(&embed["color"]));
    if let Some(author) = embed["author"]["name"].as_str() {
        let _ = write!(out, "<small>{}</small>", escape(author));
    }
    if let Some(title) = embed["title"].as_str() {
        let title = inline(title, names, 0);
        let _ = match embed["url"].as_str().map(address).filter(|url| !url.is_empty()) {
            Some(url) => write!(out, "<h3><a href=\"{url}\">{title}</a></h3>"),
            None => write!(out, "<h3>{title}</h3>"),
        };
    }
    if let Some(description) = embed["description"].as_str() {
        out.push_str(&markdown(description, names));
    }
    out.push_str("<div class=\"fields\">");
    for field in each(&embed["fields"]) {
        let kind = if field["inline"] == true { "field inline" } else { "field" };
        let (name, value) = (string(&field["name"]), string(&field["value"]));
        let _ = write!(out, "<div class=\"{kind}\"><b>{}</b><br>", inline(name, names, 0));
        let _ = write!(out, "{}</div>", markdown(value, names));
    }
    out.push_str("</div>");
    picture(out, string(&embed["image"]["url"]));
    picture(out, string(&embed["thumbnail"]["url"]));
    if let Some(footer) = embed["footer"]["text"].as_str() {
        let _ = write!(out, "<small>{}</small>", escape(footer));
    }
    out.push_str("</div>");
}

fn draw_component(out: &mut String, component: &Value, names: &Names) {
    let inside = |out: &mut String| each(&component["components"]).for_each(|one| draw_component(out, one, names));
    let off = if component["disabled"] == true { " off" } else { "" };
    match component["type"].as_u64().unwrap_or_default() {
        1 => {
            out.push_str("<div class=\"row\">");
            inside(out);
            out.push_str("</div>");
        }
        2 => {
            let emoji = component["emoji"]["name"].as_str().filter(|_| component["emoji"]["id"].is_null());
            let label = format!("{} {}", emoji.unwrap_or_default(), string(&component["label"]));
            let style = component["style"].as_u64().unwrap_or_default();
            let _ = write!(out, "<span class=\"button s{style}{off}\">{}</span>", escape(label.trim()));
        }
        3 | 5..=8 => {
            let text = component["placeholder"].as_str().unwrap_or("Make a selection");
            let _ = write!(out, "<span class=\"select{off}\">{} ▾</span>", escape(text));
        }
        9 => {
            out.push_str("<div class=\"section\"><div>");
            inside(out);
            out.push_str("</div><div>");
            draw_component(out, &component["accessory"], names);
            out.push_str("</div></div>");
        }
        10 => {
            let _ = write!(out, "<div>{}</div>", markdown(string(&component["content"]), names));
        }
        11 => picture(out, string(&component["media"]["url"])),
        12 => each(&component["items"]).for_each(|item| picture(out, string(&item["media"]["url"]))),
        13 => {
            let _ = write!(out, "<div>📎 {}</div>", escape(string(&component["file"]["url"])));
        }
        14 => out.push_str("<hr>"),
        17 => {
            let _ = write!(out, "<div class=\"card\"{}>", border(&component["accent_color"]));
            inside(out);
            out.push_str("</div>");
        }
        _ => {}
    }
}

/// Blocks of code, headings, quotes and lists.
fn markdown(text: &str, names: &Names) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("```") {
        let Some((code, next)) = after.split_once("```") else { break };
        lines(&mut out, before.strip_suffix('\n').unwrap_or(before), names);
        // The first line is the language if there is nothing else in it.
        let named =
            |line: &str| !line.is_empty() && line.chars().all(|c| c.is_ascii_alphanumeric() || "+-#_".contains(c));
        let code =
            code.split_once('\n').filter(|(first, _)| first.is_empty() || named(first)).map_or(code, |(_, code)| code);
        let _ = write!(out, "<pre>{}</pre>", escape(code.trim_end()));
        rest = next.strip_prefix('\n').unwrap_or(next);
    }
    lines(&mut out, rest, names);
    out
}

fn lines(out: &mut String, text: &str, names: &Names) {
    if text.is_empty() {
        return;
    }
    let mut open = "";
    let mut lines = text.split('\n').peekable();
    while let Some(line) = lines.next() {
        if let Some(first) = line.strip_prefix(">>> ") {
            let rest: Vec<_> = std::iter::once(first).chain(lines).collect();
            out.push_str(open);
            let _ = write!(out, "<blockquote>{}</blockquote>", inline(&rest.join("\n"), names, 0));
            return;
        }
        let words = line.trim_start();
        let item = words.strip_prefix("- ").or_else(|| words.strip_prefix("* "));
        let quote = line.strip_prefix("> ");
        let close = match (item, quote) {
            (Some(_), _) => "</ul>",
            (_, Some(_)) => "</blockquote>",
            _ => "",
        };
        if open != close {
            out.push_str(open);
            out.push_str(match close {
                "</ul>" => "<ul>",
                "</blockquote>" => "<blockquote>",
                _ => "",
            });
            open = close;
        }
        let heading = |start| line.strip_prefix(start).map(|text| inline(text, names, 0));
        let _ = if let Some(item) = item {
            write!(out, "<li>{}</li>", inline(item, names, 0))
        } else if let Some(text) = heading("# ") {
            write!(out, "<h1>{text}</h1>")
        } else if let Some(text) = heading("## ") {
            write!(out, "<h2>{text}</h2>")
        } else if let Some(text) = heading("### ") {
            write!(out, "<h3>{text}</h3>")
        } else if let Some(text) = heading("-# ") {
            write!(out, "<div class=\"sub\">{text}</div>")
        } else {
            let end = if lines.peek().is_some() { "<br>" } else { "" };
            write!(out, "{}{end}", inline(quote.unwrap_or(line), names, 0))
        };
    }
    out.push_str(open);
}

/// Marks that stand on both sides of a text.
const MARKS: [(&str, &str, &str); 7] = [
    ("||", "<span class=\"spoiler\">", "</span>"),
    ("**", "<strong>", "</strong>"),
    ("__", "<u>", "</u>"),
    ("~~", "<s>", "</s>"),
    ("*", "<em>", "</em>"),
    ("_", "<em>", "</em>"),
    ("`", "<code>", "</code>"),
];

/// Everything inside of a line.
fn inline(text: &str, names: &Names, depth: usize) -> String {
    let mut out = String::new();
    let mut rest = text;
    'next: while let Some(char) = rest.chars().next() {
        let (_, after) = rest.split_at(char.len_utf8());
        match char {
            '\\' if after.starts_with(|next: char| next.is_ascii_punctuation()) => {
                let (escaped, next) = after.split_at(1);
                out.push_str(&escape(escaped));
                rest = next;
                continue;
            }
            '<' => {
                if let Some((inside, next)) = after.split_once('>')
                    && let Some(html) = token(inside, names)
                {
                    out.push_str(&html);
                    rest = next;
                    continue;
                }
            }
            '[' => {
                if let Some((label, after)) = after.split_once("](")
                    && let Some((url, next)) = after.split_once(')')
                    && !label.contains(['\n', ']'])
                    && !address(url).is_empty()
                {
                    let label = if depth < 4 { inline(label, names, depth + 1) } else { escape(label) };
                    let _ = write!(out, "<a href=\"{}\">{label}</a>", address(url));
                    rest = next;
                    continue;
                }
            }
            'h' if rest.starts_with("https://") || rest.starts_with("http://") => {
                let end = rest.find(|c: char| c.is_whitespace() || "<>\"|".contains(c)).unwrap_or(rest.len());
                let (url, next) = rest.split_at(end);
                let _ = write!(out, "<a href=\"{0}\">{0}</a>", address(url));
                rest = next;
                continue;
            }
            '|' | '*' | '_' | '~' | '`' if depth < 8 => {
                for (mark, open, close) in MARKS {
                    let Some(inside) = rest.strip_prefix(mark) else { continue };
                    let Some((inside, next)) = inside.split_once(mark).filter(|(inside, _)| !inside.is_empty()) else {
                        continue;
                    };
                    let inside = if mark == "`" { escape(inside) } else { inline(inside, names, depth + 1) };
                    let _ = write!(out, "{open}{inside}{close}");
                    rest = next;
                    continue 'next;
                }
            }
            _ => {}
        }
        match char {
            '\n' => out.push_str("<br>"),
            _ => out.push_str(&escape(char.encode_utf8(&mut [0; 4]))),
        }
        rest = after;
    }
    out
}

/// What stands between `<` and `>`.
fn token(inside: &str, names: &Names) -> Option<String> {
    let mention = |sign: &str, name: Option<&String>, other: &str| {
        let name = name.map_or(other, String::as_str);
        Some(format!("<span class=\"mention\">{sign}{}</span>", escape(name)))
    };
    let is_id = |id: &str| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
    if let Some(id) = inside.strip_prefix("@&").filter(|id| is_id(id)) {
        return mention("@", None, &format!("role {id}"));
    }
    if let Some(id) = inside.strip_prefix('@').map(|id| id.trim_start_matches('!')).filter(|id| is_id(id)) {
        return mention("@", names.users.get(id), id);
    }
    if let Some(id) = inside.strip_prefix('#').filter(|id| is_id(id)) {
        return mention("#", names.channels.get(id), id);
    }
    if let Some((name, _)) = inside.strip_prefix('/').and_then(|command| command.split_once(':')) {
        return mention("/", None, name);
    }
    if let Some(seconds) = inside.strip_prefix("t:") {
        let seconds = seconds.split(':').next()?.parse().ok()?;
        return Some(format!(
            "<span class=\"mention\">{} UTC</span>",
            time(&Timestamp::from_secs(seconds).to_string())
        ));
    }
    if inside.starts_with("http") && !address(inside).is_empty() {
        return Some(format!("<a href=\"{0}\">{0}</a>", address(inside)));
    }
    let (animated, emoji) = inside.strip_prefix('a').map_or((false, inside), |emoji| (true, emoji));
    let (name, id) = emoji.strip_prefix(':')?.split_once(':')?;
    let id = id.parse::<u64>().ok()?;
    let (url, name) = (emoji_url(EmojiId::new(id), animated), escape(name));
    Some(format!("<img class=\"emoji\" src=\"{url}\" alt=\":{name}:\" title=\":{name}:\">"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn markup_becomes_html() {
        let mut names = Names::default();
        names.users.insert("5".into(), "Mia <3".into());
        for (text, html) in [
            ("**a *b*** c", "<strong>a *b</strong>* c"),
            ("__a__ ~~b~~ ||c|| `*d*`", "<u>a</u> <s>b</s> <span class=\"spoiler\">c</span> <code>*d*</code>"),
            ("\\*a\\*\nb", "*a*<br>b"),
            ("# A\n- x\n- y\n> q\nz", "<h1>A</h1><ul><li>x</li><li>y</li></ul><blockquote>q<br></blockquote>z"),
            ("a\n```rs\nx < y\n```\nb", "a<pre>x &lt; y</pre>b"),
            ("<@5> <@&7>", "<span class=\"mention\">@Mia &lt;3</span> <span class=\"mention\">@role 7</span>"),
            ("[x](https://a.b)", "<a href=\"https://a.b\">x</a>"),
            ("<t:0:R>", "<span class=\"mention\">1970-01-01 00:00 UTC</span>"),
            ("2 * 3 * 4 _", "2 <em> 3 </em> 4 _"),
        ] {
            assert_eq!(markdown(text, &names), html, "{text}");
        }
    }

    #[test]
    fn nobody_can_write_html() {
        let evil = "<script>alert(1)</script> [x](javascript:alert(1)) https://a\"onclick=x <:a\"b:1> <@5\"> ```<b>``` \
                    [<img src=x>](https://a\"b) >>> <i> ||<b>||";
        let message = json!({
            "id": "1", "channel_id": "1", "type": 0, "content": evil, "timestamp": "2027-01-01T10:20:30+00:00",
            "author": { "id": "5", "username": "<img src=x onerror=y>" },
            "embeds": [{ "title": evil, "description": evil, "url": "javascript:x", "image": { "url": "\"><script>" },
                "fields": [{ "name": evil, "value": evil }] }],
            "components": [{ "type": 1, "components": [{ "type": 2, "style": 1, "label": evil, "custom_id": "x" }] }],
            "attachments": [{ "id": "1", "filename": evil, "url": "javascript:x", "size": 1, "proxy_url": "" }],
        });
        let message: Message = serde_json::from_value(message).unwrap();
        let Transcript { html, messages } = transcript(evil, &[message]);
        assert_eq!(messages, 1);
        let body = html.split_once("<body>").unwrap().1;
        for bad in ["<script", "<img src=x", "<i>", "href=\"javascript", "src=\"javascript", "\"onclick"] {
            assert!(!body.contains(bad), "{bad} in {body}");
        }
        assert!(body.contains("2027-01-01 10:20"));
    }

    #[test]
    fn many_marks_are_no_problem() {
        let started = std::time::Instant::now();
        for text in ["*", "**_", "[", "<@", "||~~", "`"] {
            markdown(&text.repeat(4_000 / text.len()), &Names::default());
        }
        assert!(started.elapsed().as_secs() < 2);
    }
}
