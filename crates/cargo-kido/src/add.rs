//! `cargo kido add`.

use kido_core::model::event::EventKind;

use crate::project::{self, Names};
use crate::{Result, new};

const COMMAND: &str = "\
use kido::prelude::*;

/// Describe what it does
#[derive(Command)]
pub struct {{type}} {
    /// Describe the option
    text: Option<String>,
}

impl<S: State> Run<S> for {{type}} {
    async fn run(self, ctx: Context<S>) -> kido::Result {
        ctx.reply(self.text.as_deref().unwrap_or(\"/{{command}} works!\")).await?;
        Ok(())
    }
}
";

const BUTTON: &str = "\
use kido::prelude::*;

/// Make one with `{{type}} { value: 1 }.button(\"Label\")`.
#[derive(Component)]
#[component(\"{{command}}:{value}\")]
pub struct {{type}} {
    pub value: u64,
}

impl<S: State> Run<S> for {{type}} {
    async fn run(self, ctx: ComponentContext<S>) -> kido::Result {
        ctx.update(format!(\"You clicked {}.\", self.value)).await
    }
}
";

const FORM: &str = "\
use kido::prelude::*;

/// Open it from a command or button with `ctx.open({{type}}::form()).await`.
#[derive(Modal)]
#[modal(\"{{command}}\", title = \"{{type}}\")]
pub struct {{type}} {
    /// Your name
    name: String,
    /// What is it about?
    #[input(paragraph, max = 1000)]
    details: Option<String>,
}

impl<S: State> Run<S> for {{type}} {
    async fn run(self, ctx: ModalContext<S>) -> kido::Result {
        let details = self.details.unwrap_or_default();
        ctx.reply(format!(\"Thank you, {}! {details}\", self.name)).await?;
        Ok(())
    }
}
";

const EVENT: &str = "\
use std::sync::Arc;

use kido::prelude::*;

#[event_fn]
pub async fn on_{{file}}<S: State>(_client: Client<S>, event: Arc<{{type}}>) -> kido::Result {
    println!(\"{event:?}\");
    Ok(())
}
";

pub fn run(kind: &str, name: &str) -> Result {
    let names = Names::new(name)?;
    let template = match kind {
        "command" => COMMAND,
        "button" => BUTTON,
        "form" => FORM,
        "event" => EVENT,
        _ => return Err(format!("`{kind}` cannot be added, only command, button, form or event").into()),
    };
    if kind == "event" && !EventKind::ALL.iter().any(|event| event.name().eq_ignore_ascii_case(&names.file)) {
        let words: Vec<&str> = names.file.split('_').collect();
        let close = EventKind::ALL.iter().map(|event| event.name().to_lowercase());
        let close: Vec<_> =
            close.filter(|event| words.iter().any(|word| word.len() > 3 && event.contains(word))).collect();
        return Err(format!("Discord has no event `{}`. Close to it: {}", names.file, close.join(", ")).into());
    }
    let text =
        template.replace("{{type}}", &names.ty).replace("{{command}}", &names.command).replace("{{file}}", &names.file);
    let root = project::root()?;
    project::write(&root, &format!("src/commands/{}{}.rs", names.folder, names.file), &text)?;
    let sources = project::sources(&root);
    let loads = sources.iter().any(|file| std::fs::read_to_string(file).is_ok_and(|text| text.contains("load!(")));
    if !loads {
        println!(
            "\nThe bot does not use the folder yet. Put this into src/main.rs, and `.plugin(commands::all)` on the builder:"
        );
        println!("  kido::load!(pub mod commands: () = \"src/commands\");");
        println!("and this into build.rs:\n  {}", new::WATCH);
    }
    Ok(())
}
