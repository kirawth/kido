//! Derive macros for [kido](https://docs.rs/kido), which re-exports them. Use that crate instead of
//! this one.

#![forbid(unsafe_code)]

mod attr;
mod choice;
mod command;
mod component;
mod folder;
mod function;
mod languages;
mod modal;
mod pattern;

use proc_macro::TokenStream;
use syn::{DeriveInput, ItemFn, parse_macro_input};

/// Makes a struct a command, or an enum a command with subcommands.
///
/// - A struct with named fields is a slash command. Each field is an option, described by its doc
///   comment. Fields of the type `Option` are optional.
/// - A tuple struct with a `User`, `Member` or `Message` is a context menu command.
/// - An enum is a command with subcommands. Each variant holds another command, such as `Add(Add)`.
///   One of those can be an enum again, which makes it a group.
///
/// The code goes into an implementation of `Run`. Enums get theirs from the derive.
///
/// ```ignore
/// /// Ban a member
/// #[derive(Command)]
/// #[command(permissions = Permissions::BAN_MEMBERS, contexts(Guild))]
/// struct Ban {
///     /// Who to ban
///     user: User,
///     /// Why they are being banned
///     #[option(max_length = 200)]
///     reason: Option<String>,
/// }
/// ```
///
/// # `#[command(…)]`
///
/// | Setting | Meaning |
/// |---|---|
/// | `name = "ban"` | Name of the command. Without it, the name of the struct |
/// | `description = "…"` | Description. Without it, the doc comment |
/// | `middleware = Type` | Middleware that runs first. A tuple for several |
/// | `defer`, `defer = "ephemeral"` | Show "thinking" from the start |
/// | `defer = "never"` | Do not show it either if the command is slow |
/// | `timeout = 30` | Stops the command after this many seconds and tells the user |
/// | `permissions = …` | `Permissions` a member needs to see the command. Servers can change that |
/// | `require = …` | The same, and checked each time, whatever the server has changed |
/// | `contexts(Guild, BotDm, PrivateChannel)` | Where the command can be used |
/// | `integrations(GuildInstall, UserInstall)` | For which kinds of installation it exists |
/// | `nsfw` | Only for age-restricted channels |
/// | `names("de" = "…")`, `descriptions("de" = "…")` | Translations |
/// | `prefix` | Also works in messages that start with the bot's prefix |
/// | `prefix_only` | The same, without a slash command, which does not count towards Discord's limit of 100 |
/// | `aliases("b")` | Further names for the prefix version, also of a subcommand |
/// | `shortcuts("pb")` | Names of their own for a subcommand in the prefix version |
/// | `bot_permissions = Permissions::…` | What the bot needs to be allowed to do |
/// | `category = "…"` | For lists of commands, such as a help command |
/// | `examples("ban @mia spam")` | The same, each without a prefix |
/// | `long_description = "…"` | The same. Without it, what follows the first paragraph of the doc comment |
/// | `hidden` | Leaves the command out of such lists |
/// | `data = …` | A value of your own, which `ctx.command()` returns. Can be used several times |
/// | `entry_point` | Makes a struct without fields the command that launches the app's Activity |
///
/// # `#[option(…)]`
///
/// | Setting | Meaning |
/// |---|---|
/// | `name = "…"`, `description = "…"` | Instead of the field's name and doc comment |
/// | `min = 1`, `max = 10` | Limits of a number |
/// | `min_length = 1`, `max_length = 200` | Limits of a text |
/// | `channel_types(GuildText)` | Which channels can be picked |
/// | `autocomplete = Type` | Suggests values while the user types |
/// | `names("de" = "…")`, `descriptions("de" = "…")` | Translations |
#[proc_macro_derive(Command, attributes(command, option))]
pub fn command(input: TokenStream) -> TokenStream {
    command::derive(parse_macro_input!(input as DeriveInput)).into()
}

/// Makes the variants of an enum choices, for command options, string selects and modals.
///
/// ```ignore
/// #[derive(Choice)]
/// enum Color {
///     Red,
///     #[choice(name = "Navy blue", names("de" = "Marineblau"))]
///     Navy,
/// }
/// ```
///
/// `#[choice(…)]` on a variant takes `name`, `value` and `names`. Without them, `DarkRed` is shown as
/// `Dark Red` and its value is `DarkRed`.
#[proc_macro_derive(Choice, attributes(choice))]
pub fn choice(input: TokenStream) -> TokenStream {
    choice::derive(parse_macro_input!(input as DeriveInput)).into()
}

/// Makes a struct a button or select menu. Its fields travel in the custom ID.
///
/// ```ignore
/// #[derive(Component)]
/// #[component("ticket:{id}:close")]
/// struct CloseTicket {
///     id: u64,
/// }
/// ```
///
/// The pattern consists of parts separated by `:`. The first part is fixed text. A part is either
/// fixed text or a field in braces, and every field has to be in the pattern. Fields need `Display`
/// and `FromStr`.
///
/// With `owner_only` after the pattern, only the user it was made for can use it, and nobody can change its
/// values. `signed` is for everybody, and only protects the values. Both need `ctx.sign(..)` to make the
/// button: `ctx.sign(CloseTicket { id }).button("Close")`.
///
/// Further settings are `middleware = Type`, `defer`, `defer = "ephemeral"`,
/// `timeout = 30`, `require = Permissions::…` for the user and `bot_permissions = Permissions::…`.
///
/// Users can send any custom ID they like. Check that the user is allowed to do what the values say.
#[proc_macro_derive(Component, attributes(component))]
pub fn component(input: TokenStream) -> TokenStream {
    component::derive(parse_macro_input!(input as DeriveInput)).into()
}

/// Makes a struct a form. Its fields are the inputs.
///
/// ```ignore
/// #[derive(Modal)]
/// #[modal("report:{user}", title = "Report a user")]
/// struct Report {
///     user: UserId,
///     /// What happened?
///     #[input(paragraph, max = 1000)]
///     details: String,
///     /// Screenshots
///     files: Option<Vec<Attachment>>,
/// }
/// ```
///
/// Fields in the pattern travel in the custom ID, like those of a component. The others are inputs.
/// The derive adds a function `form` that takes the fields in the pattern and returns the form to open.
///
/// After the pattern, `#[modal(…)]` takes `title`, `signed`, which protects the values in the custom ID, `middleware`, `defer`, `defer = "ephemeral"`,
/// `timeout`, `require` and `bot_permissions`.
///
/// # `#[input(…)]`
///
/// | Setting | Meaning |
/// |---|---|
/// | `label = "…"` | Text above the input. Without it, the doc comment |
/// | `description = "…"` | Text below the label |
/// | `placeholder = "…"` | Text shown while the input is empty |
/// | `paragraph` | Several lines of text |
/// | `expanded` | Shows the choices as radio buttons or checkboxes instead of a menu |
/// | `min = 1`, `max = 1000` | Limits: characters of a text, entries of a list |
#[proc_macro_derive(Modal, attributes(modal, input))]
pub fn modal(input: TokenStream) -> TokenStream {
    modal::derive(parse_macro_input!(input as DeriveInput)).into()
}

/// Makes an async function a command. This is a shorter form of `#[derive(Command)]` for small commands.
///
/// The first parameter is the context. The others are options, described by their doc comments, with the same
/// `#[option(…)]` as on fields. The settings of `#[command(…)]` go into the attribute.
///
/// ```ignore
/// /// Roll a die
/// #[command_fn(prefix)]
/// async fn roll<S: State>(
///     ctx: Context<S>,
///     /// How many sides it has
///     #[option(min = 2)]
///     sides: Option<u32>,
/// ) -> kido::Result {
///     ctx.reply(format!("Up to {}", sides.unwrap_or(6))).await?;
///     Ok(())
/// }
/// ```
///
/// The function becomes a type of the same name, which is added like any other: `.command::<roll>()`.
/// Subcommands and menus need a type.
#[proc_macro_attribute]
pub fn command_fn(settings: TokenStream, function: TokenStream) -> TokenStream {
    function::expand(&settings.into(), parse_macro_input!(function as ItemFn)).into()
}

/// Makes a module from a folder, and adds all commands, components and modals in it.
///
/// ```ignore
/// kido::load!(pub mod commands: MyState = "src/commands");
///
/// Client::builder(token).state(state).plugin(commands::all)
/// ```
///
/// The path starts at the folder with `Cargo.toml`. Each file becomes a module, and each folder in it too, so
/// there is no `mod.rs`. Types have to be `pub`. Commands that are a subcommand of another one in the folder
/// are left to that.
///
/// Cargo only notices a new file if the program has a `build.rs` that says so:
///
/// ```ignore
/// fn main() {
///     println!("cargo::rerun-if-changed=src/commands");
/// }
/// ```
#[proc_macro]
pub fn load(input: TokenStream) -> TokenStream {
    let folder = parse_macro_input!(input as folder::Folder);
    folder::expand(&folder).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Makes a method for each text in a folder with a file per language, such as `en-US.toml` and `de.toml`.
///
/// ```ignore
/// kido::languages!(pub struct Texts("languages", default = "en-US"));
///
/// let texts = Texts::of(&ctx).await;
/// ctx.reply(texts.hello("Mia")).await?;
/// ctx.reply(texts.members(3)).await?;
/// ```
///
/// A file has names and texts. `{name}` is a value, and becomes an argument of the method. Names in a table are put
/// together, so this also makes `ticket_closed`:
///
/// ```toml
/// hello = "Hello, {name}!"
///
/// [ticket]
/// closed = "The ticket is closed."
///
/// [members]
/// one = "{count} member"
/// other = "{count} members"
/// ```
///
/// A table with the forms `zero`, `one`, `two`, `few`, `many` and `other` is one text that depends on `count`. Each
/// language needs `other` and the forms it has.
///
/// A text or value that the default language does not have is an error while compiling. A text that is not translated
/// is taken from the default language, and listed in `Texts::MISSING`.
#[proc_macro]
pub fn languages(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as languages::Languages);
    languages::expand(&input).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Marks a function that handles an event, so that [`load!`] finds it.
///
/// ```ignore
/// use std::sync::Arc;
///
/// use kido::prelude::*;
///
/// #[event_fn]
/// pub async fn greet<S: State>(_: Client<S>, joined: Arc<GuildMemberAdd>) -> kido::Result {
///     println!("{:?} joined", joined.user);
///     Ok(())
/// }
/// ```
///
/// Without `load!`, add it with `.event(greet)`. The attribute is not needed then.
#[proc_macro_attribute]
pub fn event_fn(settings: TokenStream, function: TokenStream) -> TokenStream {
    let item = function.clone();
    let function = parse_macro_input!(item as ItemFn);
    if !settings.is_empty() || function.sig.asyncness.is_none() || function.sig.inputs.len() != 2 {
        let problem = "an event handler is an `async fn` that takes the client and the event, such as \
                       `async fn greet<S: State>(client: Client<S>, joined: Arc<GuildMemberAdd>) -> kido::Result`";
        return syn::Error::new_spanned(&function.sig, problem).into_compile_error().into();
    }
    quote::quote!(#function).into()
}

/// Makes a command option from a type that can be read from text.
///
/// The type needs [`FromStr`](std::str::FromStr). Users see its error as a text.
///
/// ```ignore
/// #[derive(TextOption)]
/// struct Ticket(u32);
///
/// impl FromStr for Ticket {
///     type Err = &'static str;
///
///     fn from_str(text: &str) -> Result<Self, Self::Err> {
///         let number = text.strip_prefix("T-").and_then(|text| text.parse().ok());
///         number.map(Self).ok_or("has to be a ticket such as `T-15`")
///     }
/// }
/// ```
///
/// The error follows the name of the option: "`ticket` has to be a ticket such as `T-15`."
#[proc_macro_derive(TextOption)]
pub fn derive_text_option(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let ident = &input.ident;
    let (generics, arguments, conditions) = input.generics.split_for_impl();
    quote::quote! {
        #[automatically_derived]
        impl #generics ::kido::command::OptionValue for #ident #arguments #conditions {
            const KIND: ::kido::model::CommandOptionType = ::kido::model::CommandOptionType::String;

            fn read(value: &::kido::__private::Value, _: &::kido::model::ResolvedData) -> ::core::option::Option<Self> {
                ::kido::command::read_text(value).ok()
            }

            fn try_read(
                value: &::kido::__private::Value,
                _: &::kido::model::ResolvedData,
            ) -> ::core::result::Result<Self, ::kido::denied::Problem> {
                ::kido::command::read_text(value)
            }
        }
    }
    .into()
}
