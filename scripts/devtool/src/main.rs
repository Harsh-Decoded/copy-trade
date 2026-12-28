//! Developer commands behind the justfile. One Rust tool instead of shell scripts (standard 19.1). Run from the
//! repository root:
//!
//!   devtool setup                  write .env (a random secret) and .dev/settings.toml when missing
//!   devtool db-up                  create (first time) and start the dev PostgreSQL in .dev/postgres
//!   devtool db-down                stop the dev PostgreSQL
//!   devtool test-db create|drop    a throwaway database for one end-to-end test run
//!   devtool brand                  write target/brand.conf.json, the name of the app for the Tauri command line
//!   devtool icons                  make the app icons from brand/mark.svg
//!
//! It never leaves this computer and never sends an order.

mod brand;
mod database;
mod icons;
mod setup;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("setup") => setup::run(),
        Some("db-up") => database::up(),
        Some("db-down") => database::down(),
        Some("test-db") => database::test_db(&args[1..]),
        Some("brand") => brand::run(),
        Some("icons") => icons::run(),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("devtool: {message}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage: devtool <setup | db-up | db-down | test-db create | test-db drop NAME | brand | icons>";

/// Reads an environment variable that `just` loads from .env.
fn env_var(name: &str) -> Result<String, String> {
    std::env::var(name).ok().filter(|value| !value.is_empty()).ok_or_else(|| {
        format!("{name} is not set. Run \"just setup\" first (it writes .env), then use the just commands.")
    })
}

/// A random secret of 32 hexadecimal characters (122 random bits from the operating system).
fn random_secret() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
