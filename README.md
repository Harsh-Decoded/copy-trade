# Trade mirroring app

A Windows desktop app that mirrors the executed trades of one master account to many client accounts through the XTS
broker API. The name people see is in `brand/brand.json` and nowhere else in the code (`brand/README.txt`).

Status: parts 1 to 8 of 10 are built: the window, users with three rights, the record of every action, the mirroring rules,
the master's trades from files or from an XTS account, XTS log ins, clients, prices, the daily contract list, mirroring in TEST and LIVE, and corrections
with limits of the day. LIVE orders were tried only against the pretend XTS: a development build sends orders to this
computer only. What comes next is in `.agent/memory/TASK_TRACKER.txt`. Project rules and memory: `.agent/README.txt`. Decisions: `docs/decisions/`.

## Install the app

Windows 10 or 11. Run the setup outside market hours (09:15 to 15:45 IST). It is not signed, so Windows warns once: More
info, then Run anyway. It installs for your Windows user, without administrator rights. PostgreSQL needs Microsoft's
Visual C++ runtime 14.44 or newer: if the PC has none or an older one, the setup downloads it from Microsoft and Windows asks for
permission.

At the first start the app creates its own database (10 to 20 seconds) and asks for the first admin. Closing the window
keeps the app running near the clock; Quit in that menu stops the app and its database.

- **Your data** is in `%APPDATA%\TradeMirroring`: `settings.toml`, `logs\` and `database\`. The two passwords of the
  database are only in the Windows Credential Manager, under "trade-mirroring database".
- **Update**: Quit the app, then run the newer setup. It does not go on while the app runs, and it keeps all data.
- **Uninstall**: Windows Settings > Apps. The data folder stays, and installing again uses it.
- **No admin can log in**: Start menu > "Reset … admin password".

More, including power cuts and going back to an older version: `docs/runbooks/INSTALL_AND_OPERATE.txt`.

## Develop

| Tool | Version |
|---|---|
| Rust | `rust-toolchain.toml` (rustup installs it) |
| Node.js | `.nvmrc` |
| just | 1.59 |
| PostgreSQL | 18; on Windows `just postgresql` gets it into `.dev\pgsql`, then set `PG_BIN` to its `bin` folder |
| PowerShell | 7 (`pwsh`), for `just postgresql` and `just installer` |
| cargo-deny, gitleaks | 0.22, 8.30, for `just check` |
| cargo-about | 0.9, for `just installer` |
| tauri-driver and msedgedriver | 2.2 and the version of your Edge, for `just e2e` |

On Windows also Microsoft's C++ Build Tools. The code also builds and runs on Linux for development (with
`libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `libxdo-dev`, `librsvg2-dev`); it is only released for Windows.

    just setup      # UI packages, .env with a random development password, .dev/settings.toml
    just db-up      # development PostgreSQL on 127.0.0.1:54439
    just run        # the app; UI changes reload at once
    just fake-xts   # a pretend XTS server; prints its address and keys to type into the app. Type "hold" to leave new
                    # orders open, "fill" to fill them, "refuse <words>" to refuse the next one
    just test       # Rust and UI tests (needs just db-up)
    just e2e        # builds the real app and uses it from the first admin to the log out
    just check      # everything GitHub checks; run it before every commit
    just installer  # the Windows setup, with PostgreSQL and the third-party notices in it

The window test needs a session bus on Linux (`dbus-run-session`) and a time between 08:30 and 15:30 IST, because XTS has no
contract list of the day before that; at other times `faketime` can shift the clock. On Linux it also opens a second window as an
office PC; Windows runs one copy of the app for one person. The backup tests take `pg_dump` and
`pg_restore` from `PG_BIN` or `PATH`.

Development keeps everything in `.dev/` and `.env`, which git ignores. Every setting is described in
`config/settings.example.toml`.

## Where things are

| Folder | Holds |
|---|---|
| `crates/domain` | The rules, without network, database or clock |
| `crates/engine` | Users, rights, records, logs, the own database, the trade files, accounts, prices and the calls to XTS |
| `tests/fake-xts` | The pretend XTS server for development and tests |
| `src-tauri` | The window, the tray, one running copy, the installer's own steps |
| `ui` | The screens |
| `brand` | The name and the mark |
| `scripts` | `devtool` behind the just commands, and what makes and tries the installer |
| `docs` | Decisions, runbooks, what XTS does, approved screens |

## Give the app a new name

Change `product` in `brand/brand.json` and make a new setup. It updates an installed copy in place: users, records and
settings stay, and the shortcuts change their name. `brand/README.txt` has the details.

## Release

On the owner's word only: raise `version` in `Cargo.toml` and `ui/package.json`, add its section to `CHANGELOG`, and push
the tag `v<version>`. GitHub checks, builds, tries the setup on a fresh Windows machine and makes a draft release.
