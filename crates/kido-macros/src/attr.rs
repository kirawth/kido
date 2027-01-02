//! Reading attributes, and what all derives share.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::meta::ParseNestedMeta;
use syn::parse::Parse;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Attribute, Data, DeriveInput, Expr, ExprLit, Field, Fields, Ident, Lit, LitInt, LitStr, Meta, Token, Type,
    parenthesized,
};

/// Mistakes found so far. The derives go on after one, so that all are shown at once and the code they
/// write does not go missing, which would cause further errors.
#[derive(Default)]
pub struct Errors(Option<syn::Error>);

impl Errors {
    pub fn add(&mut self, at: impl Spanned, message: impl std::fmt::Display) {
        self.push(syn::Error::new(at.span(), message));
    }

    pub fn push(&mut self, error: syn::Error) {
        match &mut self.0 {
            Some(errors) => errors.combine(error),
            None => self.0 = Some(error),
        }
    }

    pub fn check(&mut self, result: syn::Result<()>) {
        if let Err(error) = result {
            self.push(error);
        }
    }

    pub fn into_tokens(self) -> TokenStream {
        self.0.map(syn::Error::into_compile_error).unwrap_or_default()
    }
}

/// A text with the place it came from.
#[derive(Clone)]
pub struct Text {
    pub value: String,
    pub span: Span,
}

impl Text {
    /// Counts like Discord does.
    pub fn len(&self) -> usize {
        self.value.chars().count()
    }

    pub fn limit(&self, what: &str, max: usize, errors: &mut Errors) {
        match self.len() {
            0 => errors.add(self.span, format!("{what} cannot be empty")),
            length if length > max => {
                errors.add(self.span, format!("{what} has {length} characters, the limit is {max}"));
            }
            _ => {}
        }
    }
}

impl From<LitStr> for Text {
    fn from(literal: LitStr) -> Self {
        Self { value: literal.value(), span: literal.span() }
    }
}

impl ToTokens for Text {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        LitStr::new(&self.value, self.span).to_tokens(tokens);
    }
}

/// Reads `setting = value`.
pub fn value<T: Parse>(meta: &ParseNestedMeta<'_>) -> syn::Result<T> {
    meta.value()?.parse()
}

pub fn text(meta: &ParseNestedMeta<'_>) -> syn::Result<Option<Text>> {
    Ok(Some(value::<LitStr>(meta)?.into()))
}

/// Reads `setting(A, B)`.
pub fn list<T: Parse>(meta: &ParseNestedMeta<'_>) -> syn::Result<Vec<T>> {
    let content;
    parenthesized!(content in meta.input);
    Ok(Punctuated::<T, Token![,]>::parse_terminated(&content)?.into_iter().collect())
}

/// Reads settings from the attributes with this name.
pub fn settings(
    attrs: &[Attribute],
    name: &str,
    errors: &mut Errors,
    mut read: impl FnMut(&ParseNestedMeta<'_>) -> syn::Result<bool>,
    known: &str,
) {
    for attr in attrs.iter().filter(|attr| attr.path().is_ident(name)) {
        errors.check(attr.parse_nested_meta(|meta| known_setting(&meta, &mut read, known)));
    }
}

/// Reads one setting, or explains which ones there are.
pub fn known_setting(
    meta: &ParseNestedMeta<'_>,
    read: &mut impl FnMut(&ParseNestedMeta<'_>) -> syn::Result<bool>,
    known: &str,
) -> syn::Result<()> {
    if read(meta)? { Ok(()) } else { Err(meta.error(format!("unknown setting, expected one of: {known}"))) }
}

/// Text in several languages, as `("de" = "…", "fr" = "…")`.
#[derive(Default)]
pub struct Localized(Vec<(Text, Text)>);

struct Pair(Text, Text);

impl Parse for Pair {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let locale: LitStr = input.parse()?;
        input.parse::<Token![=]>()?;
        Ok(Self(locale.into(), input.parse::<LitStr>()?.into()))
    }
}

const LOCALES: &[&str] = &[
    "ar", "bg", "cs", "da", "de", "el", "en-GB", "en-US", "es-419", "es-ES", "fi", "fr", "he", "hi", "hr", "hu", "id",
    "it", "ja", "ko", "lt", "nl", "no", "pl", "pt-BR", "ro", "ru", "sv-SE", "th", "tr", "uk", "vi", "zh-CN", "zh-TW",
];

impl Localized {
    pub fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let pairs = list::<Pair>(meta)?;
        for (index, Pair(locale, _)) in pairs.iter().enumerate() {
            if !LOCALES.contains(&locale.value.as_str()) {
                let message = format!("Discord has no such language, expected one of: {}", LOCALES.join(", "));
                return Err(syn::Error::new(locale.span, message));
            }
            if pairs.iter().take(index).any(|Pair(other, _)| other.value == locale.value) {
                return Err(syn::Error::new(locale.span, "this language is here twice"));
            }
        }
        Ok(Self(pairs.into_iter().map(|Pair(locale, text)| (locale, text)).collect()))
    }

    pub fn texts(&self) -> impl Iterator<Item = &Text> {
        self.0.iter().map(|(_, text)| text)
    }
}

impl ToTokens for Localized {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let pairs = self.0.iter().map(|(locale, text)| quote!((#locale, #text)));
        tokens.extend(quote!(::kido::__private::localized(&[#(#pairs),*])));
    }
}

/// Settings of commands, components and modals alike.
#[derive(Default)]
pub struct Shared {
    middleware: Option<Type>,
    defer: Option<TokenStream>,
    bot_permissions: Option<Expr>,
    timeout: Option<LitInt>,
    pub require: Option<Expr>,
}

impl Shared {
    pub fn read(&mut self, meta: &ParseNestedMeta<'_>) -> syn::Result<bool> {
        if meta.path.is_ident("middleware") {
            self.middleware = Some(value(meta)?);
        } else if meta.path.is_ident("bot_permissions") {
            self.bot_permissions = Some(value(meta)?);
        } else if meta.path.is_ident("require") {
            self.require = Some(value(meta)?);
        } else if meta.path.is_ident("timeout") {
            let seconds: LitInt = value(meta)?;
            if seconds.base10_parse::<u64>()? == 0 {
                return Err(syn::Error::new(seconds.span(), "give it at least a second"));
            }
            self.timeout = Some(seconds);
        } else if meta.path.is_ident("defer") {
            self.defer = Some(if meta.input.peek(Token![=]) {
                let how: LitStr = value(meta)?;
                match how.value().as_str() {
                    "ephemeral" => quote!(Ephemeral),
                    "never" => quote!(Never),
                    _ => {
                        let message = "expected `defer`, `defer = \"ephemeral\"` or `defer = \"never\"`";
                        return Err(syn::Error::new(how.span(), message));
                    }
                }
            } else {
                quote!(Yes)
            });
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    pub fn middleware(&self) -> TokenStream {
        self.middleware.as_ref().map_or_else(|| quote!(()), ToTokens::to_token_stream)
    }

    /// Writes the implementation of `Handler`.
    pub fn handler(&self, name: &Ident, kind: &TokenStream) -> TokenStream {
        let middleware = self.middleware();
        let defer = self.defer.clone().unwrap_or_else(|| quote!(No));
        let permissions = |who: TokenStream, permissions: &Option<Expr>| {
            permissions.as_ref().map(|permissions| {
                quote_spanned! {permissions.span()=>
                    fn #who() -> ::kido::model::Permissions {
                        #permissions
                    }
                }
            })
        };
        let user_permissions = permissions(quote!(user_permissions), &self.require);
        let bot_permissions = permissions(quote!(bot_permissions), &self.bot_permissions);
        let timeout = self.timeout.as_ref().map(|seconds| {
            quote! {
                const TIMEOUT: ::core::option::Option<::std::time::Duration> =
                    ::core::option::Option::Some(::std::time::Duration::from_secs(#seconds));
            }
        });
        quote! {
            #[automatically_derived]
            impl ::kido::handler::Handler for #name {
                type Middleware = #middleware;
                type Kind = ::kido::handler::kind::#kind;
                const DEFER: ::kido::handler::Defer = ::kido::handler::Defer::#defer;
                #timeout
                #user_permissions
                #bot_permissions
            }
        }
    }
}

/// The lines of the doc comment.
fn doc_lines(attrs: &[Attribute]) -> impl Iterator<Item = Text> + '_ {
    attrs.iter().filter_map(|attr| {
        let Meta::NameValue(meta) = &attr.meta else { return None };
        let Expr::Lit(ExprLit { lit: Lit::Str(line), .. }) = &meta.value else { return None };
        let text = Text { value: line.value().trim().to_owned(), span: line.span() };
        meta.path.is_ident("doc").then_some(text)
    })
}

/// The first paragraph of the doc comment as one line.
pub fn docs(attrs: &[Attribute]) -> Option<Text> {
    let blank = |line: &Text| line.value.is_empty();
    let lines: Vec<_> = doc_lines(attrs).skip_while(blank).take_while(|line| !blank(line)).collect();
    let values: Vec<_> = lines.iter().map(|line| line.value.as_str()).collect();
    Some(Text { value: values.join(" "), span: lines.first()?.span })
}

/// The other paragraphs of the doc comment.
pub fn more_docs(attrs: &[Attribute]) -> Option<Text> {
    let blank = |line: &Text| line.value.is_empty();
    let mut lines = doc_lines(attrs).skip_while(blank).skip_while(|line| !blank(line)).skip_while(blank).peekable();
    let span = lines.peek()?.span;
    let values: Vec<_> = lines.map(|line| line.value).collect();
    Some(Text { value: values.join("\n").trim_end().to_owned(), span })
}

/// The name of a field or type without `r#`.
pub fn plain(ident: &Ident) -> String {
    ident.unraw().to_string()
}

/// Splits `UserInfo` into `User` and `Info`.
pub fn words(ident: &Ident) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut after_lowercase = true;
    for char in plain(ident).chars() {
        match words.last_mut() {
            Some(word) if !(char.is_uppercase() && after_lowercase) => word.push(char),
            _ => words.push(char.into()),
        }
        after_lowercase = !char.is_uppercase();
    }
    words
}

/// The named fields of a struct. `None` after reporting why there are none.
pub fn named_fields<'a>(
    input: &'a DeriveInput,
    what: &str,
    errors: &mut Errors,
) -> Option<Vec<(&'a Ident, &'a Field)>> {
    if !no_generics(input, what, errors) {
        return None;
    }
    match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Unit => return Some(Vec::new()),
            Fields::Named(fields) => {
                return Some(fields.named.iter().filter_map(|field| Some((field.ident.as_ref()?, field))).collect());
            }
            Fields::Unnamed(fields) => errors.add(fields, format!("a {what} needs named fields")),
        },
        _ => errors.add(&input.ident, format!("a {what} has to be a struct")),
    }
    None
}

pub fn no_generics(input: &DeriveInput, what: &str, errors: &mut Errors) -> bool {
    if input.generics.params.is_empty() {
        return true;
    }
    errors.add(&input.generics, format!("a {what} cannot have generic parameters"));
    false
}
