#![cfg(all(feature = "jobs-postgres", not(target_arch = "wasm32")))]

//! Opt in only with a fresh, disposable loopback database. The tests create
//! schemas and write fixture data. Discard the whole database after testing.

use postgres::{Client, Config, NoTls, config::Host};
use secrecy::{ExposeSecret, SecretString};
use std::{env, fs, sync::Barrier, thread};
use yetlet::jobs::{
    Job, JobStore, Outcome, Status,
    postgres::{Error, PostgresStore},
};

fn disposable_connection() -> SecretString {
    let path = env::var_os("YETLET_TEST_POSTGRES_DSN_FILE")
        .expect("supply a private connection file for an empty loopback test database");
    let text = fs::read_to_string(path).expect("read test connection file");
    let config = text
        .trim()
        .parse::<Config>()
        .unwrap_or_else(|_| panic!("invalid test connection"));
    assert!(matches!(config.get_hosts(), [Host::Tcp(host)] if host == "127.0.0.1"));
    assert!(config.get_hostaddrs().is_empty());
    assert!(config.get_dbname() == Some("yetlet_jobs_test"));
    SecretString::from(text.trim())
}

#[test]
#[ignore = "requires a fresh local PostgreSQL database named yetlet_jobs_test"]
fn competing_sessions_handover_and_preserve_application_data() {
    let secret = disposable_connection();
    let dsn = secret.expose_secret();
    let mut app =
        Client::connect(dsn, NoTls).unwrap_or_else(|_| panic!("test database connection failed"));
    app.batch_execute(
        "CREATE SCHEMA app_data;
        SET search_path TO app_data,public;
        CREATE TABLE jobs(id text PRIMARY KEY, label text NOT NULL);
        INSERT INTO jobs VALUES ('invoice-42','original')",
    )
    .unwrap();
    assert!(matches!(
        PostgresStore::open(dsn, "app_data", NoTls),
        Err(Error::IncompatibleSchema)
    ));

    let open = || PostgresStore::open(dsn, "yetlet_jobs", NoTls).unwrap();
    let mut first = open();
    let mut second = open();
    let job = Job::new("invoice-42", "invoice", 10, &42_u64).unwrap();
    assert!(first.submit(&job).unwrap());
    assert!(
        !second
            .submit(&Job::new("invoice-42", "other", 0, &0).unwrap())
            .unwrap()
    );
    assert_eq!(
        second.status(job.id()).unwrap(),
        Some(Status::Pending {
            available_at_ms: 10
        })
    );
    assert!(first.claim(9, 20).unwrap().is_none());
    let start = &Barrier::new(2);
    let [a, b] = thread::scope(|s| {
        let workers = [&mut first, &mut second].map(|store| {
            s.spawn(move || {
                start.wait();
                store.claim(10, 20).unwrap()
            })
        });
        workers.map(|w| w.join().unwrap())
    });
    let (old, holder, successor) = match (a, b) {
        (Some(c), None) => (c, &mut first, &mut second),
        (None, Some(c)) => (c, &mut second, &mut first),
        _ => panic!("expected one claim winner"),
    };
    assert_eq!(old.job, job);
    assert_eq!((old.generation, old.expires_at_ms), (1, 30));
    assert!(successor.claim(29, 20).unwrap().is_none());
    let current = successor.claim(30, 20).unwrap().unwrap();
    assert_eq!(current.job, job);
    assert_eq!(current.job.decode::<u64>().unwrap(), 42);
    assert_eq!((current.generation, current.expires_at_ms), (2, 50));
    for outcome in [Outcome::Succeeded, Outcome::Failed] {
        assert!(!holder.finish(&old, 31, outcome).unwrap());
    }

    // A valid bytea with invalid JSON must not allow an unreadable terminal record.
    app.execute(
        "UPDATE yetlet_jobs.jobs SET payload=decode('ff','hex') WHERE id=$1",
        &[&job.id().as_str()],
    )
    .unwrap();
    assert_eq!(
        successor.finish(&current, 32, Outcome::Succeeded),
        Err(Error::InvalidRecord)
    );
    assert_eq!(holder.status(job.id()), Err(Error::InvalidRecord));
    app.execute(
        "UPDATE yetlet_jobs.jobs SET payload=$1 WHERE id=$2",
        &[&job.payload(), &job.id().as_str()],
    )
    .unwrap();
    assert_eq!(
        holder.status(job.id()).unwrap(),
        Some(Status::Claimed {
            generation: 2,
            expires_at_ms: 50
        })
    );
    assert!(successor.finish(&current, 33, Outcome::Succeeded).unwrap());
    drop(first);
    drop(second);
    let mut reopened = open();
    assert_eq!(reopened.status(job.id()).unwrap(), Some(Status::Succeeded));
    assert!(reopened.claim(50, 20).unwrap().is_none());
    let row = app
        .query_one(
            "SELECT a.label,j.state FROM jobs a JOIN yetlet_jobs.jobs j USING(id) WHERE a.id=$1",
            &[&job.id().as_str()],
        )
        .unwrap();
    assert_eq!(row.get::<_, &str>(0), "original");
    assert_eq!(row.get::<_, &str>(1), "succeeded");
    assert_eq!(
        app.execute(
            "UPDATE jobs SET label='changed' WHERE id=$1",
            &[&job.id().as_str()]
        )
        .unwrap(),
        1
    );
    let row = app
        .query_one(
            "SELECT label FROM app_data.jobs WHERE id=$1",
            &[&job.id().as_str()],
        )
        .unwrap();
    assert_eq!(row.get::<_, &str>(0), "changed");
    assert_eq!(reopened.status(job.id()).unwrap(), Some(Status::Succeeded));
}

#[cfg(feature = "secret-provider")]
#[test]
#[ignore = "requires a fresh local PostgreSQL database named yetlet_jobs_test"]
fn typed_application_settings_select_schema_and_protected_connection() {
    use serde::Deserialize;
    use std::collections::BTreeMap;
    use yetlet::config::{Loader, SecretBinding};
    use yetlet::secrets::SettingsSecrets;

    #[derive(Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Backend {
        Sqlite,
        Postgres,
    }
    #[derive(Deserialize)]
    struct Settings {
        backend: Backend,
        schema: String,
        dsn: SecretString,
    }

    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("base.toml"),
        "backend='sqlite'\nschema='base'\ndsn=''\n",
    )
    .unwrap();
    fs::write(dir.path().join("development.toml"), "schema='profile'\n").unwrap();
    let environment = [
        ("APP_ENVIRONMENT", "Development"),
        ("APP_BACKEND", "postgres"),
        ("APP_SCHEMA", "yetlet_jobs"),
        ("APP_DSN", "synthetic-environment"),
    ]
    .map(|(key, value)| (key.into(), value.into()));
    let expected = disposable_connection();
    let provider = SettingsSecrets::new(BTreeMap::from([(
        "jobs-connection".into(),
        expected.clone(),
    )]));
    let loader = Loader::new(dir.path(), "APP");
    let settings: Settings = futures::executor::block_on(loader.load_with_env_and_secrets(
        environment,
        &provider,
        &[SecretBinding::new("jobs-connection", |s: &mut Settings| {
            &mut s.dsn
        })],
    ))
    .unwrap();
    assert_eq!(settings.schema, "yetlet_jobs");
    assert!(settings.dsn.expose_secret() == expected.expose_secret());
    let mut store = match settings.backend {
        Backend::Postgres => {
            PostgresStore::open(settings.dsn.expose_secret(), &settings.schema, NoTls).unwrap()
        }
        Backend::Sqlite => panic!("environment did not override backend"),
    };
    assert_eq!(
        store
            .status(&yetlet::jobs::JobId::new("settings-read").unwrap())
            .unwrap(),
        None
    );
}
