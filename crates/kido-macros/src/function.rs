//! Commands written as functions.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{FnArg, GenericArgument, Ident, ItemFn, Pat, PathArguments, Type};

use crate::attr::Errors;

/// Turns a function into a type of the same name with `Command` and `Run`.
pub fn expand(settings: &TokenStream, function: ItemFn) -> TokenStream {
    let mut errors = Errors::default();
    let ItemFn { attrs, vis, sig, block } = function;
    let name = &sig.ident;
    if sig.asyncness.is_none() {
        errors.add(sig.fn_token, "a command has to be an `async fn`");
    }
    let mut inputs = sig.inputs.iter();
    let Some((ctx, ctx_type)) = inputs.next().and_then(context) else {
        errors.add(name, "a command takes its context first, such as `ctx: Context<S>`");
        return errors.into_tokens();
    };
    let Some(state) = first_argument(ctx_type) else {
        errors.add(ctx_type, "the first parameter has to be a `Context<…>`");
        return errors.into_tokens();
    };
    let (mut fields, mut names) = (Vec::new(), Vec::new());
    for input in inputs {
        let (Some((ident, ty)), FnArg::Typed(typed)) = (named(input), input) else {
            errors.add(input, "an option needs a plain name, such as `user: User`");
            continue;
        };
        let attrs = &typed.attrs;
        fields.push(quote!(#(#attrs)* #ident: #ty));
        names.push(ident);
    }
    // What describes the command belongs to the type, and the rest to the code.
    let (docs, others): (Vec<_>, Vec<_>) = attrs
        .iter()
        .partition(|attr| ["doc", "cfg", "command", "deprecated"].iter().any(|name| attr.path().is_ident(name)));
    let output = &sig.output;
    let (generics, _, bounds) = sig.generics.split_for_impl();
    let body = if fields.is_empty() { quote!(;) } else { quote!({ #(#fields),* }) };
    let unpack = (!names.is_empty()).then(|| quote!(let Self { #(#names),* } = self;));
    let statements = &block.stmts;
    let errors = errors.into_tokens();
    quote! {
        #errors
        #(#docs)*
        #[derive(::kido::Command)]
        #[command(#settings)]
        #[allow(non_camel_case_types, reason = "it is used like a function")]
        #vis struct #name #body

        #[automatically_derived]
        impl #generics ::kido::handler::Run<#state> for #name #bounds {
            #(#others)*
            async fn run(self, #ctx: #ctx_type) #output {
                #unpack
                #(#statements)*
            }
        }
    }
}

fn named(input: &FnArg) -> Option<(&Ident, &Type)> {
    let FnArg::Typed(input) = input else { return None };
    match &*input.pat {
        Pat::Ident(name) => Some((&name.ident, &input.ty)),
        _ => None,
    }
}

/// The context may also be unused, as in `_: Context<S>`.
fn context(input: &FnArg) -> Option<(&Pat, &Type)> {
    let FnArg::Typed(input) = input else { return None };
    Some((&input.pat, &input.ty))
}

/// `S` of `Context<S, M>`.
fn first_argument(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else { return None };
    let PathArguments::AngleBracketed(arguments) = &path.path.segments.last()?.arguments else { return None };
    arguments.args.iter().find_map(|argument| match argument {
        GenericArgument::Type(ty) => Some(ty),
        _ => None,
    })
}
