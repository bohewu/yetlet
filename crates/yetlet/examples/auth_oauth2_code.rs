//! Obtain delegated API access in a system browser. See guides/auth-oauth2.md.
use std::{env, error::Error, fs::File, process::Stdio, time::Duration};
use tokio::process::Command;
use yetlet::auth::{
    RevocationTarget,
    oauth2::{AuthorizationCodeConfig, NativeCodeLoopbackClient},
};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    const USAGE: &str = "usage: auth_oauth2_code SETTINGS.json [--browser PROGRAM] [--ipv6] [--timeout-seconds 1..300] [--refresh-once]";
    let mut args = env::args().skip(1);
    let mut config: AuthorizationCodeConfig =
        serde_json::from_reader(File::open(args.next().ok_or(USAGE)?)?)
            .map_err(|_| "invalid authorization settings")?;
    let mut browser = "xdg-open".to_owned();
    let mut ipv6 = false;
    let mut seconds = 180;
    config.refresh_enabled = false;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--browser" => browser = args.next().ok_or(USAGE)?,
            "--ipv6" => ipv6 = true,
            "--timeout-seconds" => {
                seconds = args.next().ok_or(USAGE)?.parse().map_err(|_| USAGE)?;
                if !(1..=300).contains(&seconds) {
                    return Err(USAGE.into());
                }
            }
            "--refresh-once" => config.refresh_enabled = true,
            _ => return Err(USAGE.into()),
        }
    }
    let refresh_once = config.refresh_enabled;
    let revoke = config.revocation_endpoint.is_some();
    let client = NativeCodeLoopbackClient::new(config, "/callback".into(), ipv6)?;
    tokio::select! {
        biased;
        signal = tokio::signal::ctrl_c() => {
            signal?;
            Err("authorization cancelled".into())
        }
        result = authorize(client, browser, Duration::from_secs(seconds), refresh_once, revoke) => result,
    }
}

async fn authorize(
    client: NativeCodeLoopbackClient,
    browser: String,
    timeout: Duration,
    refresh_once: bool,
    revoke: bool,
) -> Result<(), Box<dyn Error>> {
    let pending = client.begin(timeout).await?;
    let mut opener = Command::new(browser)
        .arg(pending.authorization_url())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    println!("Review access in your browser. Press Ctrl-C to cancel.");
    let finish = pending.finish();
    tokio::pin!(finish);
    let mut grant = tokio::select! {
        status = opener.wait() => {
            if !status?.success() {
                return Err("browser launch failed".into());
            }
            finish.await?
        }
        result = &mut finish => result?,
    };
    println!("Access granted.");
    if refresh_once {
        if grant.can_refresh() {
            grant.refresh().await?;
            println!("Access renewed.");
        } else {
            println!("No refresh token issued. Authorize again when access expires.");
        }
    }
    // Only the intended resource server can establish verified access claims.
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
