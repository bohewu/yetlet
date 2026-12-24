//! Authorize a native client from a private terminal. See guides/auth-oauth2.md.
use std::{collections::BTreeMap, env, error::Error, fs::File};
use yetlet::{
    auth::{
        RevocationTarget,
        oauth2::{DeviceAuthorizationClient, DeviceAuthorizationConfig},
    },
    secrets::{SecretString, SettingsSecrets},
};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (path, refresh_once) = match args.as_slice() {
        [path] => (path, false),
        [path, flag] if flag == "--refresh-once" => (path, true),
        _ => return Err("usage: auth_oauth2_device SETTINGS.json [--refresh-once]".into()),
    };
    let mut config: DeviceAuthorizationConfig =
        serde_json::from_reader(File::open(path)?).map_err(|_| "invalid device settings")?;
    config.refresh_enabled = refresh_once;
    let mut secrets = BTreeMap::new();
    if let Some(reference) = &config.client_secret_ref {
        let value = env::var("YT_OAUTH_CLIENT_SECRET")
            .map_err(|_| "set YT_OAUTH_CLIENT_SECRET for this confidential client")?;
        secrets.insert(reference.clone(), SecretString::from(value));
    }
    let endpoint = env::var_os("YT_OAUTH_DEVICE_REVOCATION_ENDPOINT")
        .map(|value| {
            value
                .into_string()
                .map_err(|_| "invalid revocation endpoint")
        })
        .transpose()?;
    let revoke = endpoint.is_some();
    let client = DeviceAuthorizationClient::new_with_revocation(
        config,
        &SettingsSecrets::new(secrets),
        endpoint,
    )
    .await?;
    tokio::select! {
        biased;
        signal = tokio::signal::ctrl_c() => {
            signal?;
            Err("device authorization cancelled".into())
        }
        result = authorize(client, refresh_once, revoke) => result,
    }
}

async fn authorize(
    client: DeviceAuthorizationClient,
    refresh_once: bool,
    revoke: bool,
) -> Result<(), Box<dyn Error>> {
    let pending = client.begin().await?;
    println!("Open {} on a trusted device.", pending.verification_uri());
    println!("Check the provider and enter code {}", pending.user_code());
    println!("Review the requested access. Press Ctrl-C to cancel.");
    let mut grant = pending.poll().await?;
    println!("Device authorized.");
    if refresh_once {
        if grant.can_refresh() {
            grant.refresh().await?;
            println!("Access renewed.");
        } else {
            println!("No refresh token issued. Authorize again when access expires.");
        }
    }
    if revoke {
        let target = if grant.can_refresh() {
            RevocationTarget::Both
        } else {
            RevocationTarget::AccessToken
        };
        let report = grant.revoke(target).await;
        if report.access != Some(Ok(())) || report.refresh.is_some_and(|result| result.is_err()) {
            return Err(format!("Local grant retired. Revocation incomplete: {report:?}").into());
        }
        println!("Local grant retired. Provider acknowledged revocation.");
    }
    Ok(())
}
