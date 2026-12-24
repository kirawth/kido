//! Custom ID patterns such as `ticket:{id}:close`.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::{ParseStream, Parser};
use syn::spanned::Spanned;
use syn::{Attribute, Field, Ident, LitStr, Token};

use crate::attr::{Errors, Text, known_setting, plain};

pub struct Pattern<'a> {
    text: Text,
    /// Fixed text or the field to put there.
    parts: Vec<Result<String, &'a Field>>,
}

/// Reads `#[component("pattern", …)]`. The settings after the pattern go to `read`.
pub fn read<'a>(
    attrs: &[Attribute],
    name: &str,
    at: Span,
    fields: &[(&'a Ident, &'a Field)],
    errors: &mut Errors,
    mut read: impl FnMut(&syn::meta::ParseNestedMeta<'_>) -> syn::Result<bool>,
    known: &str,
) -> Pattern<'a> {
    let mut text = None;
    let mut found = attrs.iter().filter(|attr| attr.path().is_ident(name));
    if let Some(attr) = found.next() {
        errors.check(attr.parse_args_with(|input: ParseStream<'_>| {
            text = Some(Text::from(input.parse::<LitStr>().map_err(|error| {
                syn::Error::new(
                    error.span(),
                    format!("expected a pattern first, such as `#[{name}(\"{name}:close\")]`"),
                )
            })?));
            if input.is_empty() {
                return Ok(());
            }
            input.parse::<Token![,]>()?;
            syn::meta::parser(|meta| known_setting(&meta, &mut read, known)).parse2(input.parse()?)
        }));
    } else {
        errors.add(at, format!("add the pattern of the custom ID, such as `#[{name}(\"{name}:close\")]`"));
    }
    if let Some(second) = found.next() {
        errors.add(second, format!("put everything into one `#[{name}(…)]`"));
    }
    match text {
        Some(text) => Pattern::parse(text, fields, errors),
        None => Pattern { text: Text { value: name.to_owned(), span: at }, parts: vec![Ok(name.to_owned())] },
    }
}

impl<'a> Pattern<'a> {
    fn parse(text: Text, fields: &[(&'a Ident, &'a Field)], errors: &mut Errors) -> Self {
        let at = text.span;
        let mut parts: Vec<Result<String, &Field>> = Vec::new();
        for (index, part) in text.value.split(':').enumerate() {
            let Some(capture) = part.strip_prefix('{').and_then(|part| part.strip_suffix('}')) else {
                if part.is_empty() {
                    errors.add(at, "a part of the pattern is empty");
                } else if part.contains(['{', '}']) {
                    errors.add(at, format!("`{part}` mixes text and a field, separate them with `:`"));
                } else if part.contains('%') {
                    errors.add(at, "`%` is reserved for escaping values");
                }
                parts.push(Ok(part.replace(['{', '}'], "")));
                continue;
            };
            if index == 0 {
                errors.add(at, "the pattern has to start with fixed text, by which the handler is found");
            }
            let Some((_, field)) = fields.iter().find(|(name, _)| plain(name) == capture) else {
                errors.add(at, format!("there is no field `{capture}`"));
                continue;
            };
            if parts.iter().any(|part| matches!(part, Err(other) if other.ident == field.ident)) {
                errors.add(at, format!("`{capture}` is in the pattern twice"));
                continue;
            }
            parts.push(Err(field));
        }
        let fixed = parts.iter().map(|part| part.as_ref().map_or(1, |text| text.chars().count())).sum::<usize>()
            + parts.len().saturating_sub(1);
        if fixed > 100 {
            errors.add(at, "custom IDs are limited to 100 characters");
        }
        Self { text, parts }
    }

    pub fn text(&self) -> &Text {
        &self.text
    }

    /// The fields in the pattern, in its order.
    pub fn fields(&self) -> impl Iterator<Item = &'a Field> {
        self.parts.iter().filter_map(|part| part.as_ref().err().copied())
    }

    pub fn contains(&self, name: &Ident) -> bool {
        self.fields().any(|field| field.ident.as_ref() == Some(name))
    }

    /// Writes an expression for the custom ID. `value` says how to get at a field.
    pub fn custom_id(&self, value: impl Fn(&Ident) -> TokenStream) -> TokenStream {
        let template: Vec<_> = self.parts.iter().map(|part| part.as_deref().unwrap_or("{}")).collect();
        let template = template.join(":");
        let values = self.fields().filter_map(|field| {
            let value = value(field.ident.as_ref()?);
            Some(quote_spanned!(field.ty.span()=> ::kido::__private::Escaped(&#value)))
        });
        quote!(::std::format!(#template #(, #values)*))
    }

    /// Writes statements that read the fields into variables.
    pub fn captures(&self) -> TokenStream {
        let reads = self.fields().map(|field| {
            let (name, ty) = (&field.ident, &field.ty);
            quote_spanned!(ty.span()=> let #name: #ty = __captures.read()?;)
        });
        quote!(#(#reads)*)
    }
}
