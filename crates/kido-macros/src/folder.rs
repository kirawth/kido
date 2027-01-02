//! Modules and handlers from a folder.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Attribute, Fields, Ident, Item, LitStr, Token, Type, Visibility};

/// `pub mod commands: Bot = "src/commands";`
pub struct Folder {
    docs: Vec<Attribute>,
    vis: Visibility,
    name: Ident,
    state: Type,
    path: LitStr,
}

impl Parse for Folder {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let (docs, vis) = (input.call(Attribute::parse_outer)?, input.parse()?);
        input.parse::<Token![mod]>()?;
        let name = input.parse()?;
        input.parse::<Token![:]>()?;
        let state = input.parse()?;
        input.parse::<Token![=]>()?;
        let path = input.parse()?;
        input.parse::<Option<Token![;]>>()?;
        Ok(Self { docs, vis, name, state, path })
    }
}

/// What a folder holds so far.
#[derive(Default)]
struct Found {
    /// Method of the builder and path of the type.
    handlers: Vec<(&'static str, Vec<Ident>, Ident)>,
    /// Functions with `#[event_fn]`.
    events: Vec<(Vec<Ident>, Ident)>,
    /// Types that are part of another command.
    subcommands: HashSet<String>,
}

pub fn expand(folder: &Folder) -> syn::Result<TokenStream> {
    let Folder { docs, vis, name, state, path } = folder;
    let root = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_default().join(path.value());
    if !root.is_dir() {
        return Err(syn::Error::new(path.span(), format!("there is no folder at {}", root.display())));
    }
    let mut found = Found::default();
    let modules = modules(&root, &mut Vec::new(), &mut found)
        .map_err(|error| syn::Error::new(path.span(), format!("could not read the folder: {error}")))?;
    let calls = found.handlers.iter().filter(|(_, _, ty)| !found.subcommands.contains(&ty.to_string()));
    let calls = calls.map(|(method, path, ty)| {
        let method = Ident::new(method, Span::call_site());
        quote!(.#method::<#(#path::)*#ty>())
    });
    let events = found.events.iter().map(|(path, name)| quote!(.event(#(#path::)*#name)));
    Ok(quote! {
        #(#docs)*
        #vis mod #name {
            use super::*;

            #modules

            /// Adds everything in this folder.
            pub fn all(
                bot: ::kido::client::ClientBuilder<#state>,
            ) -> ::kido::client::ClientBuilder<#state> {
                bot #(#calls)* #(#events)*
            }
        }
    })
}

/// Writes a module for each file and folder.
fn modules(folder: &Path, path: &mut Vec<Ident>, found: &mut Found) -> std::io::Result<TokenStream> {
    let mut entries: Vec<_> = std::fs::read_dir(folder)?.collect::<Result<_, _>>()?;
    // The order of a folder differs between systems.
    entries.sort_by_key(std::fs::DirEntry::file_name);
    let mut modules = Vec::new();
    for entry in entries {
        let file = entry.path();
        let is_rust = file.extension().is_some_and(|extension| extension == "rs");
        let stem = file.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
        let Ok(name) = syn::parse_str::<Ident>(stem) else { continue };
        if !file.is_dir() && !is_rust || stem == "mod" {
            continue;
        }
        path.push(name.clone());
        if file.is_dir() {
            let inner = self::modules(&file, path, found)?;
            modules.push(quote!(pub mod #name { #inner }));
        } else {
            // What does not parse is reported by the compiler when it reads the module.
            if let Ok(content) = syn::parse_file(&std::fs::read_to_string(&file)?) {
                content.items.iter().for_each(|item| found.read(item, path));
            }
            let file = file.to_string_lossy().into_owned();
            modules.push(quote!(#[path = #file] pub mod #name;));
        }
        path.pop();
    }
    Ok(quote!(#(#modules)*))
}

impl Found {
    fn read(&mut self, item: &Item, path: &[Ident]) {
        let (attrs, name) = match item {
            Item::Struct(item) => (&item.attrs, &item.ident),
            Item::Enum(item) => (&item.attrs, &item.ident),
            Item::Fn(item) => {
                let has = |wanted: &str| item.attrs.iter().filter_map(last).any(|name| name == wanted);
                if has("command_fn") {
                    self.handlers.push(("command", path.to_vec(), item.sig.ident.clone()));
                }
                if has("event_fn") {
                    self.events.push((path.to_vec(), item.sig.ident.clone()));
                }
                return;
            }
            _ => return,
        };
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("derive")) {
            let Ok(derives) = attr.parse_args_with(Punctuated::<syn::Path, Token![,]>::parse_terminated) else {
                continue;
            };
            for derive in derives {
                let method = match derive.segments.last().map(|last| last.ident.to_string()).as_deref() {
                    Some("Command") => "command",
                    Some("Component") => "component",
                    Some("Modal") => "modal",
                    _ => continue,
                };
                self.handlers.push((method, path.to_vec(), name.clone()));
                if let ("command", Item::Enum(item)) = (method, item) {
                    self.subcommands.extend(item.variants.iter().filter_map(|variant| held(&variant.fields)));
                }
            }
        }
    }
}

fn last(attr: &Attribute) -> Option<&Ident> {
    attr.path().segments.last().map(|segment| &segment.ident)
}

/// The name of the type that a variant holds.
fn held(fields: &Fields) -> Option<String> {
    match &fields.iter().next()?.ty {
        Type::Path(path) => path.path.segments.last().map(|last| last.ident.to_string()),
        _ => None,
    }
}
