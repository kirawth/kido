use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Field, Ident, LitInt};

use crate::attr::{Errors, Shared, Text, docs, named_fields, plain, settings, text, value};
use crate::pattern;

#[derive(Default)]
struct Settings {
    label: Option<Text>,
    description: Option<Text>,
    placeholder: Option<Text>,
    paragraph: bool,
    expanded: bool,
    min: Option<LitInt>,
    max: Option<LitInt>,
}

impl Settings {
    fn read(field: &Field, errors: &mut Errors) -> Self {
        let mut read = Self::default();
        let known = "label, description, placeholder, paragraph, expanded, min, max";
        settings(
            &field.attrs,
            "input",
            errors,
            |meta| {
                match plain(meta.path.require_ident()?).as_str() {
                    "label" => read.label = text(meta)?,
                    "description" => read.description = text(meta)?,
                    "placeholder" => read.placeholder = text(meta)?,
                    "paragraph" => read.paragraph = true,
                    "expanded" => read.expanded = true,
                    "min" => read.min = Some(value(meta)?),
                    "max" => read.max = Some(value(meta)?),
                    _ => return Ok(false),
                }
                Ok(true)
            },
            known,
        );
        read
    }
}

/// Writes the label with one input.
fn input(name: &Ident, field: &Field, errors: &mut Errors) -> TokenStream {
    let set = Settings::read(field, errors);
    let label = set.label.or_else(|| docs(&field.attrs)).unwrap_or_else(|| {
        errors.add(name, "add a label with a doc comment or `#[input(label = \"…\")]`");
        Text { value: "…".into(), span: name.span() }
    });
    label.limit("the label", 45, errors);
    if let Some(description) = &set.description {
        description.limit("the description", 100, errors);
    }
    if let Some(placeholder) = &set.placeholder {
        placeholder.limit("the placeholder", 100, errors);
    }
    let description = set.description.map(|text| quote!(.description(#text)));
    let flag = |on: bool, name: TokenStream| on.then(|| quote!(style.#name = true;));
    let (paragraph, expanded) = (flag(set.paragraph, quote!(paragraph)), flag(set.expanded, quote!(expanded)));
    let placeholder = set.placeholder.map(|text| quote!(style.placeholder = ::core::option::Option::Some(#text);));
    let min = set.min.map(|min| quote!(style.min = ::core::option::Option::Some(#min);));
    let max = set.max.map(|max| quote!(style.max = ::core::option::Option::Some(#max);));
    let (ty, custom_id) = (&field.ty, plain(name));
    let build = quote_spanned!(ty.span()=> <#ty as ::kido::modal::Input>::build(#custom_id, style, true));
    quote! {{
        #[allow(unused_mut, reason = "inputs without settings keep the default")]
        let mut style = ::kido::modal::InputStyle::default();
        #paragraph #expanded #placeholder #min #max
        ::kido::model::component::Label::around(#label, #build) #description
    }}
}

pub fn derive(tokens: DeriveInput) -> TokenStream {
    let mut errors = Errors::default();
    let Some(fields) = named_fields(&tokens, "modal", &mut errors) else { return errors.into_tokens() };
    let name = &tokens.ident;
    let (mut shared, mut title, mut signed) = (Shared::default(), None, false);
    let pattern = pattern::read(
        &tokens.attrs,
        "modal",
        name.span(),
        &fields,
        &mut errors,
        |meta| {
            if meta.path.is_ident("signed") {
                signed = true;
                return Ok(true);
            }
            if !meta.path.is_ident("title") {
                return shared.read(meta);
            }
            title = text(meta)?;
            Ok(true)
        },
        "title, signed, middleware, defer, timeout, require, bot_permissions",
    );
    let title = title.unwrap_or_else(|| {
        errors.add(name, "add a title: `#[modal(\"…\", title = \"…\")]`");
        Text { value: "…".into(), span: name.span() }
    });
    title.limit("the title", 45, &mut errors);

    let (captured, asked): (Vec<_>, Vec<_>) = fields.iter().partition(|(name, _)| pattern.contains(name));
    for (_, field) in captured {
        if let Some(attr) = field.attrs.iter().find(|attr| attr.path().is_ident("input")) {
            errors.add(attr, "this field is part of the custom ID, so it is not an input");
        }
    }
    match asked.get(5) {
        _ if asked.is_empty() => {
            errors.add(name, "a modal needs at least one input, a field that is not in the pattern")
        }
        Some((sixth, _)) => errors.add(sixth, "a modal can have at most 5 inputs"),
        None => {}
    }
    let inputs: Vec<_> = asked.iter().map(|(name, field)| input(name, field, &mut errors)).collect();
    let asked_reads = asked.iter().map(|(name, field)| {
        let (ty, custom_id) = (&field.ty, plain(name));
        quote_spanned!(ty.span()=> #name: __inputs.get::<#ty>(#custom_id)?)
    });

    let handler = shared.handler(name, &quote!(Modal));
    let (visibility, text, reads) = (&tokens.vis, pattern.text(), pattern.captures());
    let custom_id = pattern.custom_id(|field| quote!(#field));
    let (custom_id, sign) =
        if signed { (quote!(::kido::__private::to_sign(&#custom_id)), quote!(Owner)) } else { (custom_id, quote!(No)) };
    let parameters = pattern.fields().map(|field| {
        let (name, ty) = (&field.ident, &field.ty);
        quote!(#name: #ty)
    });
    let captured = pattern.fields().map(|field| &field.ident);
    let unused = pattern.fields().next().is_none().then(|| quote!(let _ = &mut __captures;));
    let errors = errors.into_tokens();
    quote! {
        #errors
        #handler
        #[automatically_derived]
        impl #name {
            /// Builds the form.
            #visibility fn form(#(#parameters),*) -> ::kido::model::ModalForm {
                ::kido::model::ModalForm::new(#custom_id, #title) #(.child(#inputs))*
            }
        }
        #[automatically_derived]
        impl ::kido::modal::Modal for #name {
            const PATTERN: &'static str = #text;
            const SIGN: ::kido::component::Sign = ::kido::component::Sign::#sign;

            fn parse(
                mut __captures: ::kido::__private::Captures<'_>,
                __inputs: ::kido::modal::Inputs<'_>,
            ) -> ::core::option::Option<::kido::Result<Self, ::kido::command::OptionError>> {
                #unused
                #reads
                let read = move || -> ::kido::Result<Self, ::kido::command::OptionError> { ::core::result::Result::Ok(Self { #(#captured,)* #(#asked_reads,)* }) };
                ::core::option::Option::Some(read())
            }
        }
    }
}
