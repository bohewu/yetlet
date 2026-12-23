//! Sign in from a private terminal using the system browser. See guides/auth-oidc.md.
use std::{env, error::Error, fs, process::Stdio, time::Duration};
use tokio::process::Command;
use yetlet::auth::oidc::{NativeLoopbackClient, NativeLoopbackConfig};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    const USAGE: &str = "usage: auth_oidc_loopback ISSUER CLIENT_ID [--browser PROGRAM] [--ipv6] [--refresh-once] [--timeout-seconds 1..300]";
    let mut args = env::args().skip(1);
    let mut config =
        NativeLoopbackConfig::new(args.next().ok_or(USAGE)?, args.next().ok_or(USAGE)?);
    let mut browser = "xdg-open".to_owned();
    let mut seconds = 180;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--browser" => browser = args.next().ok_or(USAGE)?,
            "--timeout-seconds" => {
                seconds = args.next().ok_or(USAGE)?.parse().map_err(|_| USAGE)?;
                if !(1..=300).contains(&seconds) {
                    return Err(USAGE.into());
                }
            }
            "--ipv6" => config.ipv6 = true,
            "--refresh-once" => config.refresh_enabled = true,
            _ => return Err(USAGE.into()),
        }
    }
    config.provider_ca_pem = env::var_os("YT_OIDC_PROVIDER_CA")
        .map(fs::read_to_string)
        .transpose()?;
    tokio::select! {
        biased;
        signal = tokio::signal::ctrl_c() => {
            signal?;
            Err("sign-in cancelled".into())
        }
        result = sign_in(config, browser, Duration::from_secs(seconds)) => result,
    }
}

async fn sign_in(
    config: NativeLoopbackConfig,
    browser: String,
    timeout: Duration,
) -> Result<(), Box<dyn Error>> {
    let refresh_once = config.refresh_enabled;
    let client = NativeLoopbackClient::new(config)?;
    let pending = client.begin(timeout).await?;
    let mut opener = Command::new(browser)
        .arg(pending.authorization_url())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    println!("Complete sign-in in your browser. Press Ctrl-C to cancel.");
    // A browser can stay open after the callback. A launcher can exit immediately.
    let finish = pending.finish();
    tokio::pin!(finish);
    let mut login = tokio::select! {
        status = opener.wait() => {
            if !status?.success() {
                return Err("browser launch failed".into());
            }
            finish.await?
        }
        result = &mut finish => result?,
    };
    println!(
        "Signed in. Issuer {:?}, subject {:?}",
        login.identity().issuer(),
        login.identity().subject()
    );
    if refresh_once {
        if login.can_refresh() {
            login.refresh().await?;
            println!(
                "Access renewed. Issuer {:?}, subject {:?}",
                login.identity().issuer(),
                login.identity().subject()
            );
        } else {
            println!("No refresh grant issued. Sign in again when access expires.");
        }
    }
    Ok(())
}
