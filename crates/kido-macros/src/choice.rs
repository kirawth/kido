use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Fields};

use crate::attr::{Errors, Localized, Text, no_generics, plain, settings, text, words};

pub fn derive(input: DeriveInput) -> TokenStream {
    let mut errors = Errors::default();
    if !no_generics(&input, "choice", &mut errors) {
        return errors.into_tokens();
    }
    let name = &input.ident;
    let Data::Enum(data) = &input.data else {
        errors.add(name, "choices have to be an enum");
        return errors.into_tokens();
    };
    if data.variants.is_empty() {
        errors.add(name, "add at least one variant");
    }
    if let Some(variant) = data.variants.iter().nth(25) {
        errors.add(variant, "Discord allows 25 choices, use autocomplete for more");
    }

    let (mut choices, mut to_values, mut from_values) = (Vec::new(), Vec::new(), Vec::new());
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut size = 0;
    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) {
            errors.add(&variant.fields, "choices cannot have fields");
        }
        let (mut label, mut sent, mut names) = (None, None, Localized::default());
        settings(
            &variant.attrs,
            "choice",
            &mut errors,
            |meta| {
                match plain(meta.path.require_ident()?).as_str() {
                    "name" => label = text(meta)?,
                    "value" => sent = text(meta)?,
                    "names" => names = Localized::parse(meta)?,
                    _ => return Ok(false),
                }
                Ok(true)
            },
            "name, value, names",
        );
        let ident = &variant.ident;
        let label = label.unwrap_or_else(|| Text { value: words(ident).join(" "), span: ident.span() });
        let sent = sent.unwrap_or_else(|| Text { value: plain(ident), span: ident.span() });
        for text in [&label].into_iter().chain(names.texts()) {
            text.limit("the name", 100, &mut errors);
        }
        sent.limit("the value", 100, &mut errors);
        if seen.iter().any(|(label_seen, _)| *label_seen == label.value) {
            errors.add(label.span, format!("two choices have the name `{}`", label.value));
        }
        if seen.iter().any(|(_, sent_seen)| *sent_seen == sent.value) {
            errors.add(sent.span, format!("two choices have the value `{}`", sent.value));
        }
        size += label.len() + sent.len();
        seen.push((label.value.clone(), sent.value.clone()));
        choices.push(quote!(::kido::__private::choice(#label, #sent, #names)));
        to_values.push(quote!(Self::#ident { .. } => #sent));
        from_values.push(quote!(#sent => ::core::option::Option::Some(Self::#ident)));
    }
    let errors = errors.into_tokens();
    if !errors.is_empty() {
        return errors;
    }

    quote! {
        #[automatically_derived]
        impl ::kido::command::Choice for #name {
            fn choices() -> ::std::vec::Vec<::kido::model::CommandChoice> {
                ::std::vec![#(#choices),*]
            }

            fn value(&self) -> &'static str {
                match self { #(#to_values,)* }
            }

            fn from_value(value: &str) -> ::core::option::Option<Self> {
                match value { #(#from_values,)* _ => ::core::option::Option::None }
            }
        }

        #[automatically_derived]
        impl ::kido::command::OptionValue for #name {
            const KIND: ::kido::model::CommandOptionType = ::kido::model::CommandOptionType::String;
            const SIZE: usize = #size;

            fn describe(option: &mut ::kido::model::CommandOption) {
                option.choices = <Self as ::kido::command::Choice>::choices();
            }

            fn read(
                value: &::kido::__private::Value,
                _: &::kido::model::ResolvedData,
            ) -> ::core::option::Option<Self> {
                <Self as ::kido::command::Choice>::from_value(value.as_str()?)
            }
        }

        #[automatically_derived]
        impl ::kido::component::SelectValue for #name {
            fn read(value: &str, _: &::kido::model::ResolvedData) -> ::core::option::Option<Self> {
                <Self as ::kido::command::Choice>::from_value(value)
            }
        }

        #[automatically_derived]
        impl ::kido::modal::Pick for #name {
            fn build(
                custom_id: &str,
                style: ::kido::modal::InputStyle,
                required: bool,
                many: bool,
            ) -> ::kido::model::AnyComponent {
                ::kido::__private::build_choice::<Self>(custom_id, style, required, many)
            }
        }

        #[automatically_derived]
        impl ::kido::modal::Input for #name {
            fn build(custom_id: &str, style: ::kido::modal::InputStyle, required: bool) -> ::kido::model::AnyComponent {
                ::kido::__private::build_choice::<Self>(custom_id, style, required, false)
            }

            fn read(
                value: ::core::option::Option<&::kido::model::ModalValue>,
                resolved: &::kido::model::ResolvedData,
            ) -> ::core::option::Option<Self> {
                ::kido::__private::read_choice(value, resolved)
            }
        }
    }
}
