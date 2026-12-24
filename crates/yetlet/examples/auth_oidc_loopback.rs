//! Sign in from a private terminal using the system browser. See guides/auth-oidc.md.
use std::{env, error::Error, fs, process::Stdio, time::Duration};
use tokio::process::Command;
use yetlet::auth::{
    RevocationTarget,
    oidc::{
        NativeLoopbackClient, NativeLoopbackConfig, NativeLoopbackLogin, OidcClaimOptions,
        OidcClaimRefreshPolicy, OidcClaimSource, OidcOptions,
    },
};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    const USAGE: &str = "usage: auth_oidc_loopback ISSUER CLIENT_ID [--browser PROGRAM] [--ipv6] [--scope SCOPE]... [--user-info] [--claim-source id_token|user_info] [--username-claim NAME|--username-claim-pointer PATH] [--roles-claim NAME|--roles-claim-pointer PATH] [--refresh-once] [--claim-refresh login_snapshot|on_refresh] [--revoke access_token|refresh_token|both] [--timeout-seconds 1..300]";
    let mut args = env::args().skip(1);
    let mut config =
        NativeLoopbackConfig::new(args.next().ok_or(USAGE)?, args.next().ok_or(USAGE)?);
    let mut browser = "xdg-open".to_owned();
    let mut seconds = 180;
    let mut options = OidcOptions::default();
    let mut mapping = OidcClaimOptions::default();
    let mut revoke = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--browser" => browser = args.next().ok_or(USAGE)?,
            "--timeout-seconds" => {
                seconds = args.next().ok_or(USAGE)?.parse().map_err(|_| USAGE)?;
                if !(1..=300).contains(&seconds) {
                    return Err(USAGE.into());
                }
            }
            "--scope" => options.scopes.push(args.next().ok_or(USAGE)?),
            "--user-info" => options.user_info = true,
            "--claim-source" => {
                mapping.source = match args.next().as_deref() {
                    Some("id_token") => OidcClaimSource::IdToken,
                    Some("user_info") => OidcClaimSource::UserInfo,
                    _ => return Err(USAGE.into()),
                };
            }
            "--username-claim" => mapping.mapping.username_claim = Some(args.next().ok_or(USAGE)?),
            "--username-claim-pointer" => {
                mapping.mapping.username_claim_pointer = Some(args.next().ok_or(USAGE)?)
            }
            "--roles-claim-pointer" => {
                mapping.mapping.roles_claim_pointer = Some(args.next().ok_or(USAGE)?)
            }
            "--claim-refresh" => {
                mapping.refresh = match args.next().as_deref() {
                    Some("login_snapshot") => OidcClaimRefreshPolicy::LoginSnapshot,
                    Some("on_refresh") => OidcClaimRefreshPolicy::OnRefresh,
                    _ => return Err(USAGE.into()),
                };
            }
            "--roles-claim" => mapping.mapping.roles_claim = Some(args.next().ok_or(USAGE)?),
            "--revoke" => {
                revoke = Some(match args.next().as_deref() {
                    Some("access_token") => RevocationTarget::AccessToken,
                    Some("refresh_token") => RevocationTarget::RefreshToken,
                    Some("both") => RevocationTarget::Both,
                    _ => return Err(USAGE.into()),
                });
                options.revocation_enabled = true;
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
        result = sign_in(config, options, mapping, revoke, browser, Duration::from_secs(seconds)) => result,
    }
}

async fn sign_in(
    config: NativeLoopbackConfig,
    options: OidcOptions,
    mapping: OidcClaimOptions,
    revoke: Option<RevocationTarget>,
    browser: String,
    timeout: Duration,
) -> Result<(), Box<dyn Error>> {
    let refresh_once = config.refresh_enabled;
    let check_roles =
        mapping.mapping.roles_claim.is_some() || mapping.mapping.roles_claim_pointer.is_some();
    let client = NativeLoopbackClient::new_with_claim_options(config, options, mapping)?;
    let pending = client.begin(timeout).await?;
    let mut opener = Command::new(browser)
        .arg(pending.try_authorization_url()?)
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
    show_claims(&login, check_roles);
    if refresh_once {
        if login.can_refresh() {
            login.refresh().await?;
            println!(
                "Access renewed. Issuer {:?}, subject {:?}",
                login.identity().issuer(),
                login.identity().subject()
            );
            show_claims(&login, check_roles);
        } else {
            println!("No refresh grant issued. Sign in again when access expires.");
        }
    }
    if let Some(target) = revoke {
        let report = login.revoke(target).await;
        let mut incomplete = false;
        for (kind, result) in [("Refresh", report.refresh), ("Access", report.access)] {
            match result {
                Some(Ok(())) => println!("{kind} token revocation acknowledged."),
                Some(Err(error)) => {
                    eprintln!("{kind} token revocation incomplete: {error:?}");
                    incomplete = true;
                }
                None => {}
            }
        }
        if incomplete {
            return Err("credentials retired locally, remote revocation incomplete".into());
        }
    }
    Ok(())
}

fn show_claims(login: &NativeLoopbackLogin, check_roles: bool) {
    let principal = login.principal();
    if let Some(elapsed) = principal
        .claims_updated_at()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
    {
        println!("Claims observed at (Unix ms): {}", elapsed.as_millis());
    }
    if principal.username() != principal.subject() {
        println!("Username: {:?}", principal.username());
    }
    if check_roles {
        let status = if principal.has_any_role(&["report-reader", "report-editor"]) {
            "Report preview: allowed"
        } else {
            "Report preview: denied"
        };
        println!("{status}");
    }
    let claims = login.claims();
    if let Some(profile) = claims.user_info() {
        // This application only uses these observations to show a preview status.
        let id = claims.id_token();
        let eligible = id.get("sub") == profile.get("sub")
            && id.get_as::<bool>("example_preview") == Ok(Some(true))
            && matches!(profile.get_as::<Vec<String>>("groups"), Ok(Some(groups))
                if groups.iter().any(|group| group == "previewers"));
        let status = if eligible {
            "Profile preview: available"
        } else {
            "Profile preview: unavailable"
        };
        println!("{status}");
    }
}
