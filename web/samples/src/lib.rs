//! The code samples of the website, which includes the regions marked here. Being part of this workspace
//! means that they compile.

#![allow(dead_code, reason = "the samples are only shown")]

mod activities;
mod cache;
mod cluster;
mod commands;
mod components;
mod config;
mod console;
mod errors;
mod events;
mod help;
mod http;
mod landing;
mod languages;
mod later;
mod lavalink;
mod messages;
mod middleware;
mod migrating;
mod modals;
mod monitor;
mod oauth;
mod options;
mod plugins;
mod prefixes;
mod raw;
mod screens;
mod state;
#[cfg(test)]
mod testing;
mod tools;
mod tour;
mod voice;

/// Tests the example of the README of the repository.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
