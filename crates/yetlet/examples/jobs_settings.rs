//! Replay one UTC date against a disposable store with no competing workers or unrelated pending jobs.
//! The application owns the Settings snapshot, secret source and TLS policy.

use jiff::{Timestamp, civil::Date, tz::TimeZone};
use postgres::{Config, NoTls, config::Host};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap, env, error::Error, fs::File, io::Read, path::PathBuf, process::ExitCode,
};
use yetlet::{
    config::{Loader, MAX_FILE_BYTES, SecretBinding},
    jobs::{
        JobStore, Outcome, Status,
        postgres::PostgresStore,
        runner::{Handlers, Runner},
        schedule::{Daily, Missed, Overlap},
        sqlite::SqliteStore,
    },
    secrets::{ExposeSecret, SecretString, SettingsSecrets},
};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Backend {
    Sqlite,
    Postgres,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    backend: Backend,
    path: PathBuf,
    schema: String,
    dsn: SecretString,
}

#[derive(Serialize, Deserialize)]
struct Index {
    record: u32,
}

fn run<S: JobStore>(
    backend: &str,
    date: &str,
    slot_ms: i64,
    open: impl Fn() -> Result<S, S::Error> + Sync,
) -> Result<(), Box<dyn Error>>
where
    S::Error: Error + 'static,
{
    const KIND: &str = "index";
    // Start at the selected date and tick at its midnight, even on a later replay.
    let daily = Daily::new("daily-index", "UTC", 0, 0, Missed::CatchUp, Overlap::Allow)?;
    let mut checkpoint = daily.checkpoint(date, None)?;
    let mut store = open()?;
    let tick = daily.tick(
        &mut store,
        &mut checkpoint,
        slot_ms,
        KIND,
        &Index { record: 42 },
    )?;
    let id = checkpoint.last_id().ok_or("missing occurrence")?;
    let admission = if tick.submitted == 1 {
        "submitted"
    } else {
        "existing"
    };
    let activity = match store.status(id)? {
        Some(Status::Succeeded) => "replay",
        Some(Status::Pending { available_at_ms }) if available_at_ms == slot_ms => {
            let runner = Runner::new(1, 30_000, 100)?;
            let stop = runner.stop_handle();
            let expected = id.clone();
            let mut handlers = Handlers::new();
            handlers.register::<Index, _>(KIND, move |original, payload| {
                stop.stop();
                if original == &expected && payload.record == 42 {
                    Outcome::Succeeded
                } else {
                    Outcome::Failed
                }
            })?;
            runner.run(handlers, open)?;
            if store.status(id)? != Some(Status::Succeeded) {
                return Err("job not settled".into());
            }
            "handled"
        }
        _ => return Err("unexpected job state".into()),
    };
    println!("{backend} {} {admission} {activity} Succeeded", id.as_str());
    Ok(())
}

fn example() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let directory = args.next().ok_or("missing settings directory")?;
    let date = args
        .next()
        .ok_or("missing UTC date")?
        .into_string()
        .map_err(|_| "invalid date")?;
    let midnight = TimeZone::UTC.to_timestamp(date.parse::<Date>()?.at(0, 0, 0, 0))?;
    if args.next().is_some() || midnight > Timestamp::now() {
        return Err("expected one due UTC date".into());
    }
    let slot_ms = midnight.as_millisecond();

    // Always replace the placeholder. With no DSN file, only SQLite can run.
    let mut secret = String::new();
    if let Some(path) = env::var_os("YETLET_JOBS_DSN_FILE") {
        File::open(path)?
            .take(MAX_FILE_BYTES as u64 + 1)
            .read_to_string(&mut secret)?;
    }
    let provider = SettingsSecrets::new(BTreeMap::from([(
        "jobs-connection".into(),
        SecretString::from(secret),
    )]));
    let settings: Settings =
        futures::executor::block_on(Loader::new(directory, "YTJOB").load_with_secrets(
            &provider,
            &[SecretBinding::new("jobs-connection", |s: &mut Settings| {
                &mut s.dsn
            })],
        ))?;

    match settings.backend {
        Backend::Sqlite => run("sqlite", &date, slot_ms, || {
            SqliteStore::open(&settings.path)
        }),
        Backend::Postgres => {
            // NoTls is only for this isolated, single-host loopback demo.
            let dsn = settings.dsn.expose_secret().trim();
            let config = dsn.parse::<Config>()?;
            if !matches!(config.get_hosts(), [Host::Tcp(host)] if host == "127.0.0.1")
                || !config.get_hostaddrs().is_empty()
            {
                return Err("local PostgreSQL required".into());
            }
            run("postgres", &date, slot_ms, || {
                PostgresStore::open(dsn, &settings.schema, NoTls)
            })
        }
    }
}

fn main() -> ExitCode {
    if example().is_err() {
        eprintln!("Jobs example failed. Check settings, connection, job state and UTC date.");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
