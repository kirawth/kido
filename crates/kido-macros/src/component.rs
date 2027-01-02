use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::DeriveInput;

use crate::attr::{Errors, Shared, named_fields, plain};
use crate::pattern;

pub fn derive(input: DeriveInput) -> TokenStream {
    let mut errors = Errors::default();
    let Some(fields) = named_fields(&input, "component", &mut errors) else { return errors.into_tokens() };
    let name = &input.ident;
    let (mut shared, mut sign) = (Shared::default(), quote!(No));
    let pattern = pattern::read(
        &input.attrs,
        "component",
        name.span(),
        &fields,
        &mut errors,
        |meta| {
            if meta.path.is_ident("signed") {
                sign = quote!(Value);
            } else if meta.path.is_ident("owner_only") {
                sign = quote!(Owner);
            } else {
                return shared.read(meta);
            }
            Ok(true)
        },
        "owner_only, signed, middleware, defer, timeout, require, bot_permissions",
    );
    for (field, _) in fields.iter().filter(|(field, _)| !pattern.contains(field)) {
        errors.add(field, format!("`{0}` is not in the pattern, add `:{{{0}}}`", plain(field)));
    }

    let handler = shared.handler(name, &quote!(Component));
    let (text, reads) = (pattern.text(), pattern.captures());
    let custom_id = pattern.custom_id(|field| quote!(self.#field));
    let values = pattern.fields().map(|field| &field.ident);
    // Without fields, nothing is read.
    let captures = if fields.is_empty() { format_ident!("_captures") } else { format_ident!("__captures") };
    let errors = errors.into_tokens();
    // With a wrong pattern, fields would be missing here, which would only cause a second error.
    let parsed = if errors.is_empty() {
        quote!(#reads ::core::option::Option::Some(Self { #(#values),* }))
    } else {
        quote!(let _ = &mut #captures; ::core::option::Option::None)
    };
    quote! {
        #errors
        #handler
        #[automatically_derived]
        impl ::kido::component::Component for #name {
            const PATTERN: &'static str = #text;

            const SIGN: ::kido::component::Sign = ::kido::component::Sign::#sign;

            fn write_id(&self) -> ::std::string::String {
                #custom_id
            }

            fn parse(mut #captures: ::kido::__private::Captures<'_>) -> ::core::option::Option<Self> {
                #parsed
            }
        }
    }
}
