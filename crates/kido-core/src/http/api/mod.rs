// Written by spec/generate.py. Edit spec/config.py instead of this file.

use hyper::Method;

use super::request::Builder;
use super::{Http, Request, Search, UserHttp};
use crate::model::{body::*, query::*, *};
use bytes::Bytes;
use std::collections::HashMap;

mod application;
mod by_hand;
mod channel;
mod guild;
mod invite;
mod lobby;
mod misc;
mod user;
mod webhook;
