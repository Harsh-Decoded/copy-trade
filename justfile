# Developer commands (standard 19.1). Run "just" to list them; README.md says what to install first.

set dotenv-load
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-Command"]

# Development keeps its settings and logs in .dev/; installed copies use the user data folder.
export APP_DATA_DIR := justfile_directory() / ".dev"
# Where the Tauri command line finds the desktop crate and the UI.
export TAURI_APP_PATH := justfile_directory() / "src-tauri"
export TAURI_FRONTEND_PATH := justfile_directory() / "ui"
brand_config := justfile_directory() / "target" / "brand.conf.json"

# List the commands
default:
    @just --list --unsorted

# First run after cloning: UI packages, .env with a random dev password, .dev/settings.toml
setup:
    npm --prefix ui ci
    cargo run -q -p devtool -- setup

# Start the dev database: PostgreSQL 18 from PATH or PG_BIN, in .dev/postgres on 127.0.0.1:54439
db-up:
    cargo run -q -p devtool -- db-up

# Stop the dev database
db-down:
    cargo run -q -p devtool -- db-down

# Write the name of the app (brand/brand.json) for the Tauri command line
brand:
    cargo run -q -p devtool -- brand

# Run the desktop app; UI changes reload at once
run: brand
    npm --prefix ui run tauri -- dev --config "{{ brand_config }}"

# A pretend XTS with made-up keys, clients, contracts and prices on 127.0.0.1:18080, to try Accounts and Market Data
fake-xts *args:
    cargo run -q -p fake-xts -- {{ args }}

# Get PostgreSQL for the dev database into .dev/pgsql (on Windows); then set PG_BIN to its bin folder
postgresql:
    pwsh scripts/postgresql/fetch.ps1 -Destination .dev/pgsql

# Make the Windows setup (on Windows), with PostgreSQL and the third-party notices in it
installer: brand
    pwsh scripts/installer/resources.ps1
    npm --prefix ui run tauri -- build --bundles nsis --config "{{ brand_config }}" --config "{{ justfile_directory() }}/src-tauri/tauri.release.conf.json"

# Unit, property and integration tests (the Rust integration tests need "just db-up"), then the UI tests
test:
    cargo test --workspace --no-fail-fast
    npm --prefix ui test

# End-to-end test: build the app, start it through tauri-driver, create the first admin, use every page, log out
# (needs "just db-up")
e2e: brand
    npm --prefix ui run tauri -- build --debug --no-bundle --config "{{ brand_config }}"
    cargo build -q -p fake-xts
    node --test ui/e2e/app.e2e.mjs

# Every check before a commit, in the order of standard 16.1; GitHub runs the same after every push (decision 0019)
check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    npm --prefix ui run lint
    npm --prefix ui run typecheck
    cargo test --workspace --no-fail-fast
    npm --prefix ui test
    npm --prefix ui run build
    cargo deny check licenses advisories bans sources
    npm --prefix ui run licences
    gitleaks git --redact --no-banner
    gitleaks dir --redact --no-banner .

# Make the app icons again from brand/mark.svg after a brand change
icons:
    cargo run -q -p devtool -- icons
