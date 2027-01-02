use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Data, DataEnum, DeriveInput, Expr, ExprLit, ExprUnary, Field, Fields, Ident, Lit, LitInt, LitStr, Type, UnOp,
};

use crate::attr::{
    Errors, Localized, Shared, Text, docs, list, more_docs, no_generics, plain, settings, text, value, words,
};

#[derive(Default)]
struct Settings {
    shared: Shared,
    name: Option<Text>,
    description: Option<Text>,
    names: Localized,
    descriptions: Localized,
    permissions: Option<Expr>,
    contexts: Option<Vec<Ident>>,
    integrations: Option<Vec<Ident>>,
    nsfw: bool,
    prefix: Option<Span>,
    prefix_only: bool,
    aliases: Vec<Text>,
    shortcuts: Vec<Text>,
    entry_point: Option<Span>,
    category: Option<Text>,
    examples: Vec<Text>,
    hidden: bool,
    long_description: Option<Text>,
    data: Vec<Expr>,
}

impl Settings {
    fn read(input: &DeriveInput, errors: &mut Errors) -> Self {
        let mut read = Self::default();
        settings(
            &input.attrs,
            "command",
            errors,
            |meta| {
                match plain(meta.path.require_ident()?).as_str() {
                    "name" => read.name = text(meta)?,
                    "description" => read.description = text(meta)?,
                    "names" => read.names = Localized::parse(meta)?,
                    "descriptions" => read.descriptions = Localized::parse(meta)?,
                    "permissions" => read.permissions = Some(value(meta)?),
                    "contexts" => read.contexts = Some(list(meta)?),
                    "integrations" => read.integrations = Some(list(meta)?),
                    "nsfw" => read.nsfw = true,
                    "prefix" => read.prefix = Some(meta.path.span()),
                    "prefix_only" => (read.prefix, read.prefix_only) = (Some(meta.path.span()), true),
                    "aliases" => read.aliases = list::<LitStr>(meta)?.into_iter().map(Text::from).collect(),
                    "shortcuts" => read.shortcuts = list::<LitStr>(meta)?.into_iter().map(Text::from).collect(),
                    "category" => read.category = text(meta)?,
                    "examples" => read.examples = list::<LitStr>(meta)?.into_iter().map(Text::from).collect(),
                    "hidden" => read.hidden = true,
                    "long_description" => read.long_description = text(meta)?,
                    "data" => read.data.push(value(meta)?),
                    "entry_point" => read.entry_point = Some(meta.path.span()),
                    _ => return read.shared.read(meta),
                }
                Ok(true)
            },
            "name, description, middleware, defer, timeout, permissions, require, bot_permissions, contexts, integrations, nsfw, names, descriptions, \
             prefix, prefix_only, aliases, shortcuts, entry_point, category, examples, hidden, long_description, data",
        );
        read
    }
}

/// Discord's rules for the names of slash commands and options.
fn check_slash_name(name: &Text, errors: &mut Errors) {
    name.limit("the name", 32, errors);
    let allowed = |char: char| {
        char.is_alphanumeric() || "-_'".contains(char) || matches!(char, '\u{900}'..='\u{97f}' | '\u{e00}'..='\u{e7f}')
    };
    if let Some(char) = name.value.chars().find(|&char| !allowed(char)) {
        errors.add(name.span, format!("`{char}` is not allowed in a name, use letters, digits, `-` and `_`"));
    } else if name.value.to_lowercase() != name.value {
        errors.add(name.span, format!("names are lowercase, use `{}`", name.value.to_lowercase()));
    }
}

/// Name, description and translations of a slash command or option.
fn check_slash_texts(
    name: &Text,
    names: &Localized,
    description: &Text,
    descriptions: &Localized,
    errors: &mut Errors,
) {
    for name in [name].into_iter().chain(names.texts()) {
        check_slash_name(name, errors);
    }
    for description in [description].into_iter().chain(descriptions.texts()) {
        description.limit("the description", 100, errors);
    }
}

pub fn derive(input: DeriveInput) -> TokenStream {
    let mut errors = Errors::default();
    if !no_generics(&input, "command", &mut errors) {
        return errors.into_tokens();
    }
    let mut set = Settings::read(&input, &mut errors);
    let ident = &input.ident;
    let default_name = |separator: &str| Text { value: words(ident).join(separator), span: ident.span() };

    let body = match &input.data {
        _ if set.entry_point.is_some() => entry_point(&input, &set, &mut errors),
        Data::Struct(data) if matches!(data.fields, Fields::Unnamed(_)) => {
            context_menu(ident, &data.fields, &set, &mut errors)
        }
        Data::Struct(data) => chat(ident, &data.fields, &mut errors),
        Data::Enum(data) => subcommands(&input, data, &set, &mut errors),
        Data::Union(_) => {
            errors.add(ident, "a command has to be a struct or an enum");
            return errors.into_tokens();
        }
    };

    let name = if body.slash {
        let name = set.name.take().unwrap_or_else(|| {
            let name = default_name("-");
            // A function has underscores.
            Text { value: name.value.to_lowercase().replace('_', "-"), ..name }
        });
        let description = set.description.take().or_else(|| docs(&input.attrs)).unwrap_or_else(|| {
            errors.add(ident, "describe the command with a doc comment or `#[command(description = \"…\")]`");
            Text { value: "…".into(), span: ident.span() }
        });
        check_slash_texts(&name, &set.names, &description, &set.descriptions, &mut errors);
        set.description = Some(description);
        name
    } else {
        let name = set.name.take().unwrap_or_else(|| default_name(" "));
        for name in [&name].into_iter().chain(set.names.texts()) {
            name.limit("the name", 32, &mut errors);
        }
        if let Some(description) = &set.description {
            errors.add(description.span, "only slash commands have a description");
        }
        set.description = None;
        name
    };
    for alias in set.aliases.iter().chain(&set.shortcuts) {
        alias.limit("an alias", 32, &mut errors);
        if alias.value.contains(char::is_whitespace) {
            errors.add(alias.span, "an alias cannot contain spaces");
        }
    }

    let handler = set.shared.handler(ident, &quote!(Command));
    let Body { kind, options, parse, depth, size, subcommands, extra, .. } = body;
    let Settings { names, descriptions, aliases, shortcuts, description, .. } = &set;
    let description = description.as_ref().map(|text| quote!(command.description = #text.into();));
    let permissions = set.permissions.as_ref().or(set.shared.require.as_ref()).map(|permissions| {
        quote_spanned!(permissions.span()=> command.default_member_permissions = ::core::option::Option::Some(#permissions);)
    });
    let contexts = set.contexts.as_ref().map(|contexts| {
        quote!(command.contexts = ::core::option::Option::Some(
            ::std::vec![#(::kido::model::InteractionContext::#contexts),*]
        );)
    });
    let integrations = set
        .integrations
        .as_ref()
        .map(|kinds| quote!(command.integration_types = ::std::vec![#(::kido::model::InstallationKind::#kinds),*];));
    let app_handler = set
        .entry_point
        .is_some()
        .then(|| quote!(command.handler = ::core::option::Option::Some(::kido::model::CommandHandler::AppHandler);));
    let nsfw = set.nsfw.then(|| quote!(command.nsfw = true;));
    let (prefix, slash) = (set.prefix.is_some(), !set.prefix_only);
    let top_level = !body.slash || prefix || integrations.is_some();
    let long_description = set.long_description.clone().or_else(|| more_docs(&input.attrs));
    let long_description =
        long_description.map(|text| quote!(info.long_description = ::core::option::Option::Some(#text);));
    let category = set.category.as_ref().map(|text| quote!(info.category = ::core::option::Option::Some(#text);));
    let (examples, hidden, data) = (&set.examples, set.hidden, &set.data);
    let own_size = name.len() + set.description.as_ref().map_or(0, Text::len);
    let errors = errors.into_tokens();
    quote! {
        #errors
        #handler
        const _: () = ::core::assert!(
            <#ident as ::kido::command::Command>::SIZE <= 8000,
            "the names, descriptions and choices of a command can have 8000 characters in total"
        );
        #[automatically_derived]
        impl ::kido::command::Command for #ident {
            const NAME: &'static str = #name;
            const ALIASES: &'static [&'static str] = &[#(#aliases),*];
            const SHORTCUTS: &'static [&'static str] = &[#(#shortcuts),*];
            const PREFIX: bool = #prefix;
            const SLASH: bool = #slash;
            const DEPTH: u8 = #depth;
            const TOP_LEVEL: bool = #top_level;
            const SIZE: usize = #own_size + #size;

            fn definition() -> ::kido::model::ApplicationCommand {
                let mut command = ::kido::model::ApplicationCommand::default();
                command.kind = #kind;
                command.name = #name.into();
                command.name_localizations = #names;
                #description
                command.description_localizations = #descriptions;
                command.options = #options;
                #permissions #contexts #integrations #nsfw #app_handler
                command
            }

            fn info() -> ::kido::command::CommandInfo {
                let mut info = ::kido::command::CommandInfo::new::<Self>();
                #category #long_description
                info.examples = &[#(#examples),*];
                info.hidden = #hidden;
                info.subcommands = ::std::vec![#(<#subcommands as ::kido::command::Command>::info()),*];
                #(info.add_data(#data);)*
                info
            }

            fn parse(options: ::kido::command::Options<'_>) -> ::kido::Result<Self, ::kido::command::OptionError> {
                #parse
            }
        }
        #extra
    }
}

/// What depends on the shape of the type.
struct Body {
    /// Whether it is typed, so that it has a description and strict names.
    slash: bool,
    kind: TokenStream,
    options: TokenStream,
    parse: TokenStream,
    depth: TokenStream,
    /// Characters besides its own name and description.
    size: TokenStream,
    subcommands: Vec<Type>,
    /// Further implementations and checks.
    extra: TokenStream,
}

fn no_suggestions(ident: &Ident) -> TokenStream {
    quote!(#[automatically_derived] impl<S: ::kido::handler::State> ::kido::command::Complete<S> for #ident {})
}

fn entry_point(input: &DeriveInput, set: &Settings, errors: &mut Errors) -> Body {
    let ident = &input.ident;
    if !matches!(&input.data, Data::Struct(data) if data.fields.is_empty()) {
        errors.add(ident, "an entry point has no options, use a struct without fields");
    }
    if let Some(at) = set.prefix {
        errors.add(at, "an entry point cannot be used with a prefix");
    }
    Body {
        slash: false,
        kind: quote!(::kido::model::CommandType::PrimaryEntryPoint),
        options: quote!(::std::vec::Vec::new()),
        parse: quote!(let _ = options; ::core::result::Result::Ok(Self {})),
        depth: quote!(0),
        size: quote!(0),
        subcommands: Vec::new(),
        extra: no_suggestions(ident),
    }
}

fn context_menu(ident: &Ident, fields: &Fields, set: &Settings, errors: &mut Errors) -> Body {
    let mut types = fields.iter().map(|field| &field.ty);
    let unit: Type = syn::parse_quote!(::kido::model::User);
    let target = types.next().unwrap_or(&unit);
    let mut parse = quote_spanned!(target.span()=> options.target().map(Self));
    if fields.len() != 1 {
        errors.add(fields, "a context menu command holds one `User`, `Member` or `Message`");
        parse = quote!(let _ = options; ::core::result::Result::Err(::kido::command::OptionError::SUBCOMMAND));
    }
    if let Some(at) = set.prefix {
        errors.add(at, "a context menu command cannot be used with a prefix");
    }
    Body {
        slash: false,
        kind: quote_spanned!(target.span()=> <#target as ::kido::command::MenuTarget>::KIND),
        options: quote!(::std::vec::Vec::new()),
        parse,
        depth: quote!(0),
        size: quote!(0),
        subcommands: Vec::new(),
        extra: no_suggestions(ident),
    }
}

fn subcommands(input: &DeriveInput, data: &DataEnum, set: &Settings, errors: &mut Errors) -> Body {
    let ident = &input.ident;
    let (mut variants, mut types) = (Vec::new(), Vec::new());
    for variant in &data.variants {
        match &variant.fields {
            Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                variants.push(&variant.ident);
                types.extend(fields.unnamed.iter().map(|field| &field.ty));
            }
            _ => errors.add(variant, format!("a subcommand holds another command, such as `{0}({0})`", variant.ident)),
        }
    }
    if data.variants.is_empty() {
        errors.add(ident, "add at least one subcommand");
    }
    if let Some(variant) = data.variants.iter().nth(25) {
        errors.add(variant, "Discord allows 25 subcommands, use groups for more");
    }
    let checks = types.iter().map(|ty| {
        quote_spanned! {ty.span()=>
            const _: () = ::core::assert!(
                <#ty as ::kido::command::Command>::DEPTH < 2,
                "a group of subcommands cannot contain further groups"
            );
            const _: () = ::core::assert!(
                !<#ty as ::kido::command::Command>::TOP_LEVEL,
                "a subcommand cannot be a context menu command or have `prefix` or `integrations`, set them on the \
                 command it belongs to"
            );
        }
    });
    let options = types.iter().map(|ty| quote_spanned!(ty.span()=> ::kido::__private::subcommand::<#ty>()));
    let middleware = set.shared.middleware();
    Body {
        slash: true,
        kind: quote!(::kido::model::CommandType::Chat),
        options: quote!(::std::vec![#(#options),*]),
        parse: quote! {
            match options.subcommand() {
                #(::core::option::Option::Some((name, options)) if name == <#types as ::kido::command::Command>::NAME => {
                    <#types as ::kido::command::Command>::parse(options).map(Self::#variants)
                })*
                _ => ::core::result::Result::Err(::kido::command::OptionError::SUBCOMMAND),
            }
        },
        depth: quote!({
            let mut depth = 0;
            #(if <#types as ::kido::command::Command>::DEPTH > depth {
                depth = <#types as ::kido::command::Command>::DEPTH;
            })*
            depth + 1
        }),
        size: quote!(0 #(+ <#types as ::kido::command::Command>::SIZE)*),
        subcommands: types.iter().map(|&ty| ty.clone()).collect(),
        extra: quote! {
            #(#checks)*
            const _: () = ::core::assert!(
                ::kido::__private::all_different(&[#(<#types as ::kido::command::Command>::NAME),*]),
                "two subcommands have the same name"
            );

            #[automatically_derived]
            impl<S: ::kido::handler::State> ::kido::handler::Run<S> for #ident
            where
                #middleware: ::kido::middleware::Middleware<S>,
                #(
                    #types: ::kido::handler::Run<S>,
                    <#types as ::kido::handler::Handler>::Middleware: ::kido::middleware::Middleware<S>,
                )*
            {
                async fn guard(
                    ctx: &::kido::context::BaseContext<S>,
                    options: ::kido::command::Options<'_>,
                ) -> ::kido::Result<::kido::middleware::Flow> {
                    if ::kido::__private::guard::<S, Self>(ctx).await? == ::kido::middleware::Flow::Stop {
                        return ::core::result::Result::Ok(::kido::middleware::Flow::Stop);
                    }
                    match options.subcommand() {
                        #(::core::option::Option::Some((name, options)) if name == <#types as ::kido::command::Command>::NAME => {
                            <#types as ::kido::handler::Run<S>>::guard(ctx, options).await
                        })*
                        _ => ::core::result::Result::Ok(::kido::middleware::Flow::Continue(())),
                    }
                }

                async fn run(self, ctx: ::kido::Context<S, #middleware>) -> ::kido::Result {
                    match self {
                        #(Self::#variants(command) => ::kido::__private::run_subcommand(command, ctx).await,)*
                        #[allow(unreachable_patterns, reason = "only reachable without variants")]
                        _ => ::core::result::Result::Ok(()),
                    }
                }
            }

            #[automatically_derived]
            impl<S: ::kido::handler::State> ::kido::command::Complete<S> for #ident
            where
                #(#types: ::kido::command::Complete<S>,)*
            {
                async fn complete(
                    ctx: ::kido::context::AutocompleteContext<S>,
                ) -> ::kido::Result<::std::vec::Vec<::kido::model::CommandChoice>> {
                    let (name, ctx) = ctx.into_subcommand()?;
                    #(if name == <#types as ::kido::command::Command>::NAME {
                        return <#types as ::kido::command::Complete<S>>::complete(ctx).await;
                    })*
                    ::core::result::Result::Ok(::std::vec::Vec::new())
                }
            }
        },
    }
}

fn chat(ident: &Ident, fields: &Fields, errors: &mut Errors) -> Body {
    let options: Vec<_> =
        fields.iter().filter_map(|field| Some(ChatOption::read(field.ident.as_ref()?, field, errors))).collect();
    if let Some(option) = options.get(25) {
        errors.add(option.field, "Discord allows 25 options");
    }
    for (index, option) in options.iter().enumerate() {
        if options.iter().take(index).any(|other| other.name.value == option.name.value) {
            errors.add(option.name.span, format!("two options have the name `{}`", option.name.value));
        }
    }
    let (definitions, checks) = (options.iter().map(ChatOption::definition), options.iter().map(ChatOption::checks));
    let reads = options.iter().map(|option| {
        let (field, ty, name) = (option.field, option.ty, &option.name);
        quote_spanned!(ty.span()=> #field: options.get::<#ty>(#name)?)
    });
    let texts: usize = options.iter().map(|option| option.name.len() + option.description.len()).sum();
    let sizes = options.iter().map(|option| {
        let ty = option.ty;
        quote_spanned!(ty.span()=> <#ty as ::kido::command::OptionValue>::SIZE)
    });
    let unused = options.is_empty().then(|| quote!(let _ = options;));
    let suggestions = options.iter().filter_map(|option| Some((&option.name, option.autocomplete.as_ref()?)));
    let (suggested, sources): (Vec<_>, Vec<_>) = suggestions.unzip();
    let complete = (!sources.is_empty()).then(|| {
        quote! {
            async fn complete(
                ctx: ::kido::context::AutocompleteContext<S>,
            ) -> ::kido::Result<::std::vec::Vec<::kido::model::CommandChoice>> {
                match ctx.focused() {
                    #(::core::option::Option::Some((#suggested, input)) => ctx.suggest::<#sources>(&input).await,)*
                    _ => ::core::result::Result::Ok(::std::vec::Vec::new()),
                }
            }
        }
    });
    Body {
        slash: true,
        kind: quote!(::kido::model::CommandType::Chat),
        options: quote!(::kido::__private::required_first(::std::vec![#(#definitions),*])),
        parse: quote!(#unused ::core::result::Result::Ok(Self { #(#reads),* })),
        depth: quote!(0),
        size: quote!(#texts #(+ #sizes)*),
        subcommands: Vec::new(),
        extra: quote! {
            #(#checks)*
            #[automatically_derived]
            impl<S: ::kido::handler::State> ::kido::command::Complete<S> for #ident
            where
                #(#sources: ::kido::command::Autocomplete<S>,)*
            {
                #complete
            }
        },
    }
}

/// An option from one field.
struct ChatOption<'a> {
    field: &'a Ident,
    ty: &'a Type,
    name: Text,
    description: Text,
    names: Localized,
    descriptions: Localized,
    min: Option<Limit>,
    max: Option<Limit>,
    min_length: Option<LitInt>,
    max_length: Option<LitInt>,
    channel_types: Vec<Ident>,
    autocomplete: Option<Type>,
}

impl<'a> ChatOption<'a> {
    fn read(ident: &'a Ident, field: &'a Field, errors: &mut Errors) -> Self {
        let mut option = ChatOption {
            field: ident,
            ty: &field.ty,
            name: Text { value: plain(ident), span: ident.span() },
            description: Text { value: String::new(), span: ident.span() },
            names: Localized::default(),
            descriptions: Localized::default(),
            min: None,
            max: None,
            min_length: None,
            max_length: None,
            channel_types: Vec::new(),
            autocomplete: None,
        };
        let mut description = None;
        settings(
            &field.attrs,
            "option",
            errors,
            |meta| {
                match plain(meta.path.require_ident()?).as_str() {
                    "name" => option.name = value::<LitStr>(meta)?.into(),
                    "description" => description = text(meta)?,
                    "names" => option.names = Localized::parse(meta)?,
                    "descriptions" => option.descriptions = Localized::parse(meta)?,
                    "min" => option.min = Some(Limit::parse(value(meta)?)?),
                    "max" => option.max = Some(Limit::parse(value(meta)?)?),
                    "min_length" => option.min_length = Some(value(meta)?),
                    "max_length" => option.max_length = Some(value(meta)?),
                    "channel_types" => option.channel_types = list(meta)?,
                    "autocomplete" => option.autocomplete = Some(value(meta)?),
                    _ => return Ok(false),
                }
                Ok(true)
            },
            "name, description, min, max, min_length, max_length, channel_types, autocomplete, names, descriptions",
        );
        option.description = description.or_else(|| docs(&field.attrs)).unwrap_or_else(|| {
            errors.add(ident, "describe this option with a doc comment or `#[option(description = \"…\")]`");
            Text { value: "…".into(), span: ident.span() }
        });
        check_slash_texts(&option.name, &option.names, &option.description, &option.descriptions, errors);
        option.check_limits(errors);
        option
    }

    fn check_limits(&self, errors: &mut Errors) {
        if let (Some(min), Some(max)) = (&self.min, &self.max)
            && min.value > max.value
        {
            errors.add(&max.expr, "`max` is less than `min`");
        }
        let length = |limit: &Option<LitInt>, least: u32, errors: &mut Errors| {
            let limit = limit.as_ref()?;
            let value = limit.base10_parse::<u32>().ok().filter(|value| (least..=6000).contains(value));
            if value.is_none() {
                errors.add(limit, format!("this has to be from {least} to 6000"));
            }
            value
        };
        let (min, max) = (length(&self.min_length, 0, errors), length(&self.max_length, 1, errors));
        if let (Some(min), Some(max), Some(at)) = (min, max, &self.max_length)
            && min > max
        {
            errors.add(at, "`max_length` is less than `min_length`");
        }
    }

    /// Checks that need the type, which only the compiler knows.
    fn checks(&self) -> TokenStream {
        let ty = self.ty;
        let check = |used: bool, kinds: TokenStream, message: &str| {
            used.then(|| {
                quote_spanned! {ty.span()=>
                    const _: () = ::core::assert!(
                        ::core::matches!(<#ty as ::kido::command::OptionValue>::KIND, #kinds),
                        #message
                    );
                }
            })
        };
        let kind = quote!(::kido::model::CommandOptionType);
        let whole = |limit: &Option<Limit>| limit.as_ref().is_none_or(|limit| limit.whole);
        let numbers = check(
            self.min.is_some() || self.max.is_some(),
            quote!(#kind::Integer | #kind::Number),
            "`min` and `max` are for numbers, use `min_length` and `max_length` for text",
        );
        let fractions = check(
            !whole(&self.min) || !whole(&self.max),
            quote!(#kind::Number),
            "the limits of an integer have to be integers",
        );
        let lengths = check(
            self.min_length.is_some() || self.max_length.is_some(),
            quote!(#kind::String),
            "`min_length` and `max_length` are for text",
        );
        let channels = check(!self.channel_types.is_empty(), quote!(#kind::Channel), "`channel_types` is for channels");
        let autocomplete = check(
            self.autocomplete.is_some(),
            quote!(#kind::String | #kind::Integer | #kind::Number),
            "`autocomplete` is for text and numbers",
        );
        quote!(#numbers #fractions #lengths #channels #autocomplete)
    }

    fn definition(&self) -> TokenStream {
        let Self { ty, name, description, names, descriptions, channel_types, .. } = self;
        let set = |name: &str, value: Option<TokenStream>| {
            let name = Ident::new(name, Span::call_site());
            value.map(|value| quote!(option.#name = ::core::option::Option::Some(#value);))
        };
        let min = set("min_value", self.min.as_ref().map(Limit::to_token_stream));
        let max = set("max_value", self.max.as_ref().map(Limit::to_token_stream));
        let min_length = set("min_length", self.min_length.as_ref().map(ToTokens::to_token_stream));
        let max_length = set("max_length", self.max_length.as_ref().map(ToTokens::to_token_stream));
        let channels = (!channel_types.is_empty())
            .then(|| quote!(option.channel_types = ::std::vec![#(::kido::model::ChannelType::#channel_types),*];));
        let autocomplete = self.autocomplete.is_some().then(|| quote!(option.autocomplete = true;));
        let new =
            quote_spanned!(ty.span()=> ::kido::__private::option::<#ty>(#name, #description, #names, #descriptions));
        quote! {{
            #[allow(unused_mut, reason = "options without settings stay as they are")]
            let mut option = #new;
            #min #max #min_length #max_length #channels #autocomplete
            option
        }}
    }
}

/// A number written in an attribute, maybe with a minus.
struct Limit {
    expr: Expr,
    value: f64,
    whole: bool,
}

impl Limit {
    fn parse(expr: Expr) -> syn::Result<Self> {
        let error = || syn::Error::new_spanned(&expr, "expected a number");
        let (literal, sign) = match &expr {
            Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr, .. }) => (&**expr, -1.0),
            expr => (expr, 1.0),
        };
        let Expr::Lit(ExprLit { lit, .. }) = literal else { return Err(error()) };
        let (value, whole) = match lit {
            Lit::Int(literal) => (literal.base10_parse::<u64>()? as f64, true),
            Lit::Float(literal) => (literal.base10_parse()?, false),
            _ => return Err(error()),
        };
        if whole && value > 9_007_199_254_740_991.0 {
            return Err(syn::Error::new_spanned(&expr, "Discord allows numbers up to 2^53"));
        }
        Ok(Self { value: sign * value, whole, expr })
    }
}

impl ToTokens for Limit {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let expr = &self.expr;
        let variant = if self.whole { quote!(Integer) } else { quote!(Float) };
        tokens.extend(quote!(::kido::model::Number::#variant(#expr)));
    }
}
