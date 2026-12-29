//! Start-up and the cross-cutting parts every module uses: paths, settings, logs, the one-copy lock and the database.

pub mod codes;
pub mod config;
pub mod db;
pub mod disk;
pub mod folders;
pub mod keystore;
pub mod logfile;
pub mod logging;
pub mod one_copy;
pub mod own_database;
pub mod paths;
pub mod redact;
pub mod startup;
pub mod tls;
pub mod vc_runtime;
