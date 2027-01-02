//! Messages drawn with letters, for people who read a failed test and for comparing.

use serde_json::Value;

/// Draws a message or form the way a user reads it.
pub(super) fn draw(message: &Value) -> String {
    let mut lines = Vec::new();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    if let Some(title) = message["title"].as_str() {
        lines.push(format!("== {title} =="));
    }
    push(&mut lines, "", &text(&message["content"]));
    for embed in message["embeds"].as_array().into_iter().flatten() {
        push(&mut lines, "┃ ", &text(&embed["author"]["name"]));
        push(&mut lines, "┃ # ", &text(&embed["title"]));
        push(&mut lines, "┃ ", &text(&embed["description"]));
        for field in embed["fields"].as_array().into_iter().flatten() {
            push(&mut lines, "┃ ", &format!("{}: {}", text(&field["name"]), text(&field["value"])));
        }
        for image in ["image", "thumbnail"] {
            if let Some(url) = embed[image]["url"].as_str() {
                lines.push(format!("┃ ({image} {url})"));
            }
        }
        push(&mut lines, "┃ ", &text(&embed["footer"]["text"]));
    }
    for file in message["attachments"].as_array().into_iter().flatten() {
        lines.push(format!("(file {})", text(&file["filename"])));
    }
    for component in message["components"].as_array().into_iter().flatten() {
        draw_component(component, "", &mut lines);
    }
    lines.join("\n")
}

fn push(lines: &mut Vec<String>, start: &str, text: &str) {
    if !text.is_empty() {
        lines.extend(text.lines().map(|line| format!("{start}{line}").trim_end().to_owned()));
    }
}

fn draw_component(component: &Value, start: &str, lines: &mut Vec<String>) {
    let children = || component["components"].as_array().into_iter().flatten();
    match component["type"].as_u64() {
        Some(1) => {
            let row: Vec<_> = children().map(one).collect();
            lines.push(format!("{start}{}", row.join(" ")));
        }
        Some(9) => {
            children().for_each(|child| draw_component(child, start, lines));
            lines.push(format!("{start}{}", one(&component["accessory"])));
        }
        Some(10) => push(lines, start, component["content"].as_str().unwrap_or_default()),
        Some(12) => {
            for item in component["items"].as_array().into_iter().flatten() {
                lines.push(format!("{start}(picture {})", item["media"]["url"].as_str().unwrap_or_default()));
            }
        }
        Some(14) => lines.push(format!("{start}───")),
        Some(17) => children().for_each(|child| draw_component(child, &format!("{start}┃ "), lines)),
        Some(18) => {
            push(lines, start, component["label"].as_str().unwrap_or_default());
            push(lines, start, component["description"].as_str().unwrap_or_default());
            lines.push(format!("{start}{}", one(&component["component"])));
        }
        Some(24) => {
            for item in component["items"].as_array().into_iter().flatten() {
                push(
                    lines,
                    &format!("{start}> "),
                    item["label"].as_str().or(item["title"].as_str()).unwrap_or_default(),
                );
                for child in item["components"].as_array().into_iter().flatten() {
                    draw_component(child, &format!("{start}  "), lines);
                }
            }
        }
        Some(25) => {
            let groups = component["groups"].as_array().into_iter().flatten();
            let items: Vec<_> =
                groups.flat_map(|group| group["components"].as_array().into_iter().flatten()).map(one).collect();
            lines.push(format!("{start}[…] {}", items.join(" ")));
        }
        _ => lines.push(format!("{start}{}", one(component))),
    }
}

/// Something to click or fill in, within a line.
fn one(component: &Value) -> String {
    let text = |name: &str| component[name].as_str().unwrap_or_default();
    let mut drawn = match component["type"].as_u64() {
        Some(2 | 26) => {
            let emoji = component["emoji"]["name"].as_str().unwrap_or_default();
            let label = format!("{emoji} {}", text("label"));
            if text("url").is_empty() {
                format!("[{}]", label.trim())
            } else {
                format!("[{}]({})", label.trim(), text("url"))
            }
        }
        Some(3 | 21 | 22) => {
            let options = component["options"].as_array().into_iter().flatten();
            let options: Vec<_> = options
                .map(|option| {
                    format!(
                        "{}{}",
                        option["label"].as_str().unwrap_or_default(),
                        if option["default"] == true { "*" } else { "" }
                    )
                })
                .collect();
            format!("<{}: {}>", text("placeholder"), options.join(" | ")).replace("<: ", "<")
        }
        Some(4) => format!("[{}{}____]", text("value"), text("placeholder")),
        Some(5..=8) => format!("<{}>", if text("placeholder").is_empty() { "pick" } else { text("placeholder") }),
        Some(11) => format!("(picture {})", component["media"]["url"].as_str().unwrap_or_default()),
        Some(23) => "[ ]".into(),
        other => format!("(component {})", other.unwrap_or_default()),
    };
    if component["disabled"] == true {
        drawn.push_str(" off");
    }
    drawn
}
