//! The code samples of the website, which includes the regions marked here. Being part of this workspace
//! means that they compile.

#![allow(dead_code, reason = "the samples are only shown")]

mod cache;
mod commands;
mod components;
mod console;
mod errors;
mod events;
mod landing;
mod middleware;
mod migrating;
mod modals;
mod plugins;
mod raw;
mod state;
#[cfg(test)]
mod testing;
mod tour;

/// Tests the example of the README of the repository.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
