//! Wallos HTTP server, background jobs and local maintenance commands.
#![forbid(unsafe_code)]
#![recursion_limit = "512"]
use jiff::{
    SignedDuration, Timestamp, ZonedDateTime,
    civil::{Date, DateTime, Weekday},
    tz::TimeZone as Tz,
};
use parking_lot::{Mutex, RwLock};
use regex::Regex;
use serde_json::{Value as J, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
// Isolate allocation-heavy parallel page renders from musl's shared heap.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod value;
use value::*;
type Result<T> = std::result::Result<T, Fault>;
const VERSION: &str = env!("CARGO_PKG_VERSION");
#[macro_use]
mod db;
use db::*;
mod cycle;
mod schema;
use cycle::*;
mod i18n;
use i18n::*;
mod keys;
use keys::*;
mod subscriptions;
use subscriptions::*;
mod contract;
use contract::*;
mod payments;
use payments::*;
mod batch;
use batch::*;
mod outbound;
use outbound::*;
mod snapshot;
use snapshot::*;
mod reports;
use reports::*;
mod analytics;
use analytics::*;
mod agent;
use agent::*;
mod insights;
mod server;
use server::*;
mod mcp;
mod web;
use web::*;
mod session;
use session::*;
mod auth;
use auth::*;
mod activity;
mod otp;
use activity::*;
mod assets;
use assets::*;
mod templates;
use templates::*;
mod display;
mod ui;
use display::*;
mod list;
use list::*;
mod calendar;
mod dashboard;
use dashboard::*;
mod details;
mod images;
mod statistics;
mod web_subscriptions;
use images::*;
mod media;
use media::*;
mod proxy;
use proxy::*;
mod endpoints;
mod feeds;
mod settings;
use settings::*;
mod instance;
use instance::*;
mod profile;
use profile::*;
mod oidc;
use oidc::*;
mod admin;
mod admin_settings;
mod maintenance;
use maintenance::*;
mod backup;
mod maintenance_media;
use backup::*;
mod restore;
use restore::*;
mod backup_http;
mod mobile;
mod mobile_auth;
mod mobile_subscriptions;
use mobile_subscriptions::*;
mod mail;
mod mobile_admin;
mod mobile_dictionary;
mod mobile_service;
use mail::*;
mod notifications;
use notifications::*;
mod delivery;
use delivery::*;
mod ai;
mod push;
use ai::*;
mod ai_generation;
mod exchange;
mod icons;
use icons::*;
mod transfer;
use transfer::*;
mod import;
mod jobs;
mod references;
mod reminders;
use references::*;

fn main() {
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    if let Err(e) = run() {
        eprintln!("wallos: {e}");
        std::process::exit(1)
    }
}

fn run() -> Result<()> {
    let mut a = std::env::args().skip(1);
    let mut root = PathBuf::from(env("WALLOS_ROOT", "/var/www/html"));
    let mut database = env("WALLOS_DB_PATH", "");
    let mut bind = env("WALLOS_LISTEN", ":8282");
    let mut exist = enabled("WALLOS_REQUIRE_EXISTING_DB", false);
    let mut cron = enabled("WALLOS_CRON_ENABLED", true);
    let command = loop {
        let Some(key) = a.next() else {
            break String::from("serve");
        };
        if !key.starts_with('-') {
            break key;
        }
        let (k, v) = key
            .split_once('=')
            .map_or((key.as_str(), None), |(k, v)| (k, Some(v.to_owned())));
        let mut arg = || {
            v.clone()
                .or_else(|| a.next())
                .ok_or_else(|| invalid("Missing flag value."))
        };
        let boolean = || match v.as_deref() {
            None | Some("true" | "1") => Ok(true),
            Some("false" | "0") => Ok(false),
            _ => Err(invalid("Expected true or false.")),
        };
        match k.trim_start_matches('-') {
            "root" => root = PathBuf::from(arg()?),
            "listen" => bind = arg()?,
            "db" => database = arg()?,
            "existing" => exist = boolean()?,
            "cron" => cron = boolean()?,
            "help" | "h" => {
                println!(
                    "wallos [-root DIR] [-db FILE] [-listen ADDR] [-existing] [-cron=false] [serve|version|health|verify|preflight [--keep]|migrate|job NAME|agent-key]"
                );
                return Ok(());
            }
            _ => return Err(invalid("Unrecognized flag.")),
        }
    };
    let tail: Vec<_> = a.collect();
    let path = std::path::absolute(if database.is_empty() {
        root.join("db/wallos.db")
    } else {
        PathBuf::from(database)
    })?;
    match command.as_str() {
        "agent-key" if enabled("DEMO_MODE", false) => {
            Err(invalid("agent-key is unavailable in demo mode"))
        }
        "agent-key" => Db::open(&path, true)?.agent_key_cli(&tail),
        "health" if tail.is_empty() => health_probe(&bind),
        "job" if tail.len() == 1 => {
            let mut app = App::open(root, &path, true)?;
            app.load_instance()?;
            let access = Access::new(&app.db);
            if let Some(result) = app.perform_job(&access, &tail[0])? {
                println!("{}", compact(&result))
            } else {
                println!("Completed {}", tail[0])
            }
            Ok(())
        }
        "serve" if tail.is_empty() => serve(App::open(root, &path, exist)?, &bind, cron),
        "version" => {
            println!("{VERSION}");
            Ok(())
        }
        "verify" if tail.is_empty() => schema::verify_file(&path),
        "preflight" if tail.is_empty() || tail == ["--keep"] => {
            schema::preflight(&path, &root.join("backups"), !tail.is_empty())
        }
        "migrate" if tail.is_empty() => {
            let _db = Db::open(&path, true)?;
            println!("Schema 87, native 1, integrity and foreign keys OK");
            Ok(())
        }
        _ => Err(invalid("Unknown database command or invalid arguments.")),
    }
}

#[cfg(test)]
mod agent_tests;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod transfer_tests;
