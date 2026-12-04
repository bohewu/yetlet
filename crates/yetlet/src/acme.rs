//! Experimental ACME HTTP-01 provisioning for managed Web Hosts.
//!
//! Add both Hosts returned by [AcmeHost::http01] to the same async HostGroup.
//! Plain HTTP can serve while the HTTPS identity is being obtained.

mod issuer;

use std::{
    collections::{HashMap, HashSet},
    future::{Future, poll_fn},
    io,
    net::SocketAddr,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, SystemTime},
};

use axum::{
    Router,
    extract::{Path, Request, State},
    http::{StatusCode, Uri, header, uri::Authority},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::{StreamExt, stream::FuturesUnordered};
use instant_acme::ExternalAccountKey;
use tokio::sync::{oneshot, watch};

use crate::{
    Host, HostGroup, ResourceGroup,
    composition::{
        AdmissionOutcome, ExclusiveClaim, HostActivity, HostRunMode, StartStatus, WorkerCompletion,
    },
    web::{WebError, WebHandle, WebHost, WebTls},
};

const CHALLENGE_PATH: &str = "/.well-known/acme-challenge/{token}";
const DEFAULT_RETRY: Duration = Duration::from_secs(60);
const MAX_RETRY: Duration = Duration::from_secs(24 * 60 * 60);

/// Inert configuration for one DNS name and one ACME directory.
pub struct AcmeConfig {
    domain: String,
    directory: String,
    store: PathBuf,
    directory_root: Option<PathBuf>,
    issuance_root: Option<PathBuf>,
    eab: Option<ExternalAccountKey>,
    terms_agreed: bool,
    renew_before: Option<Duration>,
    retry_initial: Duration,
    retry_max: Duration,
}

impl AcmeConfig {
    /// Configure an HTTPS ACME directory and a private, dedicated state directory.
    ///
    /// Constructing the configuration does not access the network or filesystem.
    pub fn new(
        domain: impl Into<String>,
        directory: impl Into<String>,
        store: impl Into<PathBuf>,
    ) -> Result<Self, WebError> {
        let domain = domain.into().trim_end_matches('.').to_ascii_lowercase();
        let directory = directory.into();
        let store = store.into();
        if !matches!(
            rustls::pki_types::ServerName::try_from(domain.as_str()),
            Ok(rustls::pki_types::ServerName::DnsName(_))
        ) || domain.contains('*')
        {
            return Err(invalid("ACME HTTP-01 requires a single DNS name"));
        }
        let uri: Uri = directory
            .parse()
            .map_err(|_| invalid("invalid ACME directory URL"))?;
        if uri.scheme_str() != Some("https")
            || uri
                .authority()
                .is_none_or(|authority| authority.as_str().contains('@'))
            || directory.contains('#')
            || store.as_os_str().is_empty()
        {
            return Err(invalid(
                "ACME requires an HTTPS directory and a state directory",
            ));
        }
        Ok(Self {
            domain,
            directory: uri.to_string(),
            store,
            directory_root: None,
            issuance_root: None,
            eab: None,
            terms_agreed: false,
            renew_before: None,
            retry_initial: DEFAULT_RETRY,
            retry_max: MAX_RETRY,
        })
    }

    /// Supply a private CA root for the ACME API's HTTPS connection.
    pub fn with_directory_root(mut self, root_pem: impl Into<PathBuf>) -> Self {
        self.directory_root = Some(root_pem.into());
        self
    }

    /// Supply a private CA root for verification of issued identities.
    pub fn with_issuance_root(mut self, root_pem: impl Into<PathBuf>) -> Self {
        self.issuance_root = Some(root_pem.into());
        self
    }

    /// Bind the first ACME account registration with a CA-issued key.
    ///
    /// Supply the decoded MAC key bytes. The SDK persists the resulting account
    /// credential and reuses it on restart.
    pub fn with_eab(mut self, key_id: impl Into<String>, mac_key: &[u8]) -> Self {
        self.eab = Some(ExternalAccountKey::new(key_id.into(), mac_key));
        self
    }

    /// Indicate that the application operator has accepted the CA's terms.
    pub fn with_terms_of_service_agreed(mut self) -> Self {
        self.terms_agreed = true;
        self
    }

    /// Select how far before expiry to renew a certificate. A lead as long as
    /// the certificate's lifetime uses the lifetime-based default.
    pub fn with_renew_before(mut self, lead: Duration) -> Result<Self, WebError> {
        if lead.is_zero() {
            return Err(invalid("ACME renewal lead must be positive"));
        }
        self.renew_before = Some(lead);
        Ok(self)
    }

    /// Set initial and maximum automatic retry delays, with exponential backoff.
    pub fn with_retry_policy(
        mut self,
        initial: Duration,
        maximum: Duration,
    ) -> Result<Self, WebError> {
        if initial.as_millis() == 0 || maximum < initial || maximum > MAX_RETRY {
            return Err(invalid(
                "ACME retry delays must be ordered, between 1 ms and 24 hours",
            ));
        }
        self.retry_initial = initial;
        self.retry_max = maximum;
        Ok(self)
    }
}

/// A safe category for the last unsuccessful automatic attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[non_exhaustive]
pub enum AcmeFailure {
    Account,
    Order,
    Challenge,
    Certificate,
    Timeout,
}

/// Current certificate and retry observations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AcmeStatus {
    pub certificate_expires_at: Option<SystemTime>,
    pub last_failure: Option<AcmeFailure>,
    pub retry_at: Option<SystemTime>,
    pub https_address: Option<SocketAddr>,
}

/// A persisted certificate chain and its matching private key for one DNS name.
/// The issuer verified the name, trust chain, validity period and key at
/// publication. A retained snapshot can outlive the certificate or issuer.
pub struct AcmeIdentity {
    domain: String,
    chain: String,
    key: String,
    expires: SystemTime,
}

impl AcmeIdentity {
    /// The normalized DNS name of this identity.
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// The PEM certificate chain, starting with the leaf.
    pub fn certificate_chain_pem(&self) -> &[u8] {
        self.chain.as_bytes()
    }

    /// The matching PEM private key. Restrict access to trusted TLS consumers.
    pub fn private_key_pem(&self) -> &[u8] {
        self.key.as_bytes()
    }

    /// The end of the leaf certificate's validity period.
    pub fn expires_at(&self) -> SystemTime {
        self.expires
    }
}

/// A private-key capability for one site configured by [AcmeHost::http01_issuer].
#[derive(Clone)]
pub struct AcmeIdentityHandle(watch::Receiver<Option<Arc<AcmeIdentity>>>);

impl AcmeIdentityHandle {
    /// Read the latest snapshot, including after issuer shutdown. Returns
    /// `None` until the first verified handoff. Reading leaves updates unseen.
    pub fn current(&self) -> Option<Arc<AcmeIdentity>> {
        self.0.borrow().clone()
    }

    /// Wait for the latest unseen snapshot, marking it seen for this handle.
    /// Updates can coalesce. Returns `None` once the issuer has closed and
    /// this handle has observed its final update.
    pub async fn changed(&mut self) -> Option<Arc<AcmeIdentity>> {
        self.0.changed().await.ok()?;
        self.0.borrow_and_update().clone()
    }
}

/// Cloneable, non-secret status observer.
#[derive(Clone)]
pub struct AcmeHandle {
    site: watch::Receiver<SiteStatus>,
    listener: watch::Receiver<Option<SocketAddr>>,
}

impl AcmeHandle {
    pub fn status(&self) -> AcmeStatus {
        let site = self.site.borrow();
        AcmeStatus {
            https_address: if site.installed {
                *self.listener.borrow()
            } else {
                None
            },
            ..site.status
        }
    }
}

#[derive(Default)]
struct SiteStatus {
    status: AcmeStatus,
    installed: bool,
}

type Service = Pin<Box<dyn Future<Output = Result<(), WebError>> + Send>>;
type ChallengeSlot = watch::Sender<Option<(String, String)>>;

enum Publication {
    Managed(issuer::Publisher),
    Handoff(watch::Sender<Option<Arc<AcmeIdentity>>>),
}

struct Site {
    publication: Publication,
    config: AcmeConfig,
    challenge: ChallengeSlot,
    status: watch::Sender<SiteStatus>,
}

impl Site {
    fn new(config: AcmeConfig, publication: Publication) -> Self {
        let (challenge, _) = watch::channel(None);
        let (status, _) = watch::channel(SiteStatus::default());
        Self {
            config,
            challenge,
            status,
            publication,
        }
    }
}

struct ManagedHttps {
    router: Router,
    address: SocketAddr,
    initial: oneshot::Receiver<WebTls>,
}

/// The background HTTP-01 certificate Host with optional managed HTTPS.
pub struct AcmeHost {
    sites: Vec<Site>,
    http: WebHandle,
    https: Option<ManagedHttps>,
    listener: watch::Sender<Option<SocketAddr>>,
}

impl AcmeHost {
    /// Mount HTTP-01 beside the supplied plaintext routes and manage HTTPS on
    /// the supplied address. The challenge path is reserved on `http_router`.
    ///
    /// Add both returned Hosts to one Tokio-driven HostGroup. The plaintext and
    /// HTTPS routers are explicit so applications can choose HTTPS-only routes.
    pub fn http01(
        config: AcmeConfig,
        http_router: Router,
        http_address: SocketAddr,
        https_router: Router,
        https_address: SocketAddr,
    ) -> (WebHost, Self) {
        Self::compose(
            vec![config],
            false,
            http_router,
            http_address,
            Some((https_router, https_address)),
        )
    }

    /// Obtain separate HTTP-01 identities for several domains on one HTTPS
    /// listener. Each configuration owns its state directory and retry policy.
    ///
    /// The first verified identity enables HTTPS. Each site is selected by
    /// TLS SNI. Forward the original HTTP authority to the plaintext Host
    /// so that each challenge is served only for its configured name.
    /// The list must be nonempty with unique DNS names and state paths.
    ///
    /// Add both returned Hosts to the same Tokio-driven HostGroup.
    pub fn http01_sni(
        configs: impl IntoIterator<Item = AcmeConfig>,
        http_router: Router,
        http_address: SocketAddr,
        https_router: Router,
        https_address: SocketAddr,
    ) -> Result<(WebHost, Self), WebError> {
        Self::named_sites(
            configs,
            http_router,
            http_address,
            Some((https_router, https_address)),
        )
    }

    /// Obtain HTTP-01 identities for an application that owns its HTTPS listener.
    /// Add both returned Hosts to one Tokio-driven HostGroup. Each configured
    /// DNS name and state directory must be unique. Forward the original HTTP
    /// authority to the plaintext Host so challenges can match both name and token.
    ///
    /// Obtain a private-key capability via [Self::identity_for] before moving
    /// this Host into the group. The application owns TLS configuration and reload.
    pub fn http01_issuer(
        configs: impl IntoIterator<Item = AcmeConfig>,
        http_router: Router,
        http_address: SocketAddr,
    ) -> Result<(WebHost, Self), WebError> {
        Self::named_sites(configs, http_router, http_address, None)
    }

    fn named_sites(
        configs: impl IntoIterator<Item = AcmeConfig>,
        http_router: Router,
        http_address: SocketAddr,
        https: Option<(Router, SocketAddr)>,
    ) -> Result<(WebHost, Self), WebError> {
        let configs: Vec<_> = configs.into_iter().collect();
        if configs.is_empty() {
            return Err(invalid("ACME SNI requires at least one domain"));
        }
        let mut names = HashSet::new();
        let mut stores = HashSet::new();
        for config in &configs {
            if !names.insert(config.domain.as_str()) || !stores.insert(config.store.as_path()) {
                return Err(invalid(
                    "ACME SNI requires unique domains and state directories",
                ));
            }
        }
        Ok(Self::compose(
            configs,
            true,
            http_router,
            http_address,
            https,
        ))
    }

    fn compose(
        configs: Vec<AcmeConfig>,
        sni: bool,
        http_router: Router,
        http_address: SocketAddr,
        https: Option<(Router, SocketAddr)>,
    ) -> (WebHost, Self) {
        let (publisher, https) = match https {
            Some((router, address)) => {
                let (sender, initial) = oneshot::channel();
                (
                    Some(issuer::Publisher::new(sender, sni)),
                    Some(ManagedHttps {
                        router,
                        address,
                        initial,
                    }),
                )
            }
            None => (None, None),
        };
        let sites: Vec<_> = configs
            .into_iter()
            .map(|config| {
                let publication = match &publisher {
                    Some(publisher) => Publication::Managed(publisher.clone()),
                    None => Publication::Handoff(watch::channel(None).0),
                };
                Site::new(config, publication)
            })
            .collect();
        let challenge_route = if sni {
            let by_domain: HashMap<_, _> = sites
                .iter()
                .map(|site| (site.config.domain.clone(), site.challenge.clone()))
                .collect();
            Router::new()
                .route(CHALLENGE_PATH, get(sni_challenge))
                .with_state(Arc::new(by_domain))
        } else {
            Router::new()
                .route(CHALLENGE_PATH, get(http01_challenge))
                .with_state(sites[0].challenge.clone())
        };
        let http = WebHost::new(http_router.merge(challenge_route))
            .with_name("acme-http")
            .with_address(http_address);
        let (listener, _) = watch::channel(None);
        let acme = Self {
            sites,
            http: http.handle(),
            https,
            listener,
        };
        (http, acme)
    }

    /// Observe the only site, or the first configured site in SNI mode.
    pub fn handle(&self) -> AcmeHandle {
        self.observe(&self.sites[0])
    }

    /// Observe a configured domain. Its HTTPS address is available after its
    /// identity is installed and the managed listener starts. In issuer-only
    /// mode the address stays `None`.
    pub fn handle_for(&self, domain: &str) -> Option<AcmeHandle> {
        self.site(domain).map(|site| self.observe(site))
    }

    /// Subscribe to the verified, persisted private identity for an issuer-only
    /// site. Returns `None` for unknown names and for managed HTTPS Hosts.
    pub fn identity_for(&self, domain: &str) -> Option<AcmeIdentityHandle> {
        match &self.site(domain)?.publication {
            Publication::Managed(_) => None,
            Publication::Handoff(sender) => Some(AcmeIdentityHandle(sender.subscribe())),
        }
    }

    fn site(&self, domain: &str) -> Option<&Site> {
        self.sites.iter().find(|site| {
            site.config
                .domain
                .eq_ignore_ascii_case(domain.trim_end_matches('.'))
        })
    }

    fn observe(&self, site: &Site) -> AcmeHandle {
        AcmeHandle {
            site: site.status.subscribe(),
            listener: self.listener.subscribe(),
        }
    }

    async fn run(
        self,
        gate: Arc<AtomicBool>,
        mut shutdown: watch::Receiver<()>,
    ) -> Result<(), WebError> {
        tokio::select! { biased;
            _ = shutdown.changed() => return Ok(()),
            _ = async {
                while !self.http.is_admitting() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            } => {}
        }
        let (stop, stopping) = watch::channel(());
        let mut orders: FuturesUnordered<_> = self
            .sites
            .into_iter()
            .map(|site| issuer::run(site, stopping.clone()))
            .collect();
        let managed = self.https.is_some();
        let serve = async {
            if let Some(https) = self.https {
                serve_https(
                    https.initial,
                    https.router,
                    https.address,
                    self.listener.clone(),
                    gate.clone(),
                    stopping,
                )
                .await?;
            }
            Ok(())
        };
        tokio::pin!(serve);
        let (result, serve_done) = tokio::select! { biased;
            _ = shutdown.changed() => (Ok(()), false),
            result = orders.next() => (result.unwrap_or(Ok(())), false),
            result = &mut serve, if managed => (result, true),
        };
        gate.store(false, Ordering::Release);
        drop(stop);
        let (ordered, served) = tokio::join!(
            async {
                let mut result = Ok(());
                while let Some(ordered) = orders.next().await {
                    result = result.and(ordered);
                }
                result
            },
            async { if serve_done { Ok(()) } else { serve.await } },
        );
        self.listener.send_replace(None);
        result.and(ordered).and(served)
    }
}

async fn http01_challenge(
    State(challenge): State<ChallengeSlot>,
    Path(token): Path<String>,
) -> Response {
    challenge_response(&challenge, &token)
}

async fn sni_challenge(
    State(by_domain): State<Arc<HashMap<String, ChallengeSlot>>>,
    Path(token): Path<String>,
    request: Request,
) -> Response {
    // RFC 9112 section 3.2.2 gives absolute-form request targets precedence.
    let authority = request.uri().authority().cloned().or_else(|| {
        let mut hosts = request.headers().get_all(header::HOST).iter();
        let value = hosts.next()?.to_str().ok()?;
        if hosts.next().is_some() {
            return None;
        }
        value.parse::<Authority>().ok()
    });
    if let Some(authority) = authority {
        let host = authority.host();
        let valid_suffix = authority.as_str().strip_prefix(host).is_some_and(|suffix| {
            suffix.is_empty()
                || suffix.strip_prefix(':').is_some_and(|port| {
                    port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok()
                })
        });
        if valid_suffix
            && let Some(challenge) =
                by_domain.get(&host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase())
        {
            return challenge_response(challenge, &token);
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

fn challenge_response(challenge: &ChallengeSlot, token: &str) -> Response {
    match &*challenge.borrow() {
        Some((expected, key)) if *expected == token => {
            (StatusCode::OK, key.clone()).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn serve_https(
    initial: oneshot::Receiver<WebTls>,
    router: Router,
    address: SocketAddr,
    listener: watch::Sender<Option<SocketAddr>>,
    gate: Arc<AtomicBool>,
    mut stop: watch::Receiver<()>,
) -> Result<(), WebError> {
    let tls = tokio::select! { biased;
        _ = stop.changed() => return Ok(()),
        tls = initial => tls.map_err(|_| io::Error::other("ACME initial identity owner stopped"))?,
    };
    let router = router.layer(middleware::from_fn_with_state(
        gate,
        |State(gate): State<Arc<AtomicBool>>, req: Request, next: Next| async move {
            if gate.load(Ordering::Acquire) {
                next.run(req).await
            } else {
                StatusCode::SERVICE_UNAVAILABLE.into_response()
            }
        },
    ));
    let host = WebHost::new(router).with_address(address).with_tls(tls);
    let handle = host.handle();
    let mut group = HostGroup::new()
        .with_host(host)
        .build()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let shutdown = group.shutdown_handle();
    let drive = async {
        if poll_fn(|cx| group.poll_start(cx)).await == StartStatus::Running {
            listener.send_replace(handle.local_addr());
        }
        group
            .run_async()
            .await
            .map_err(|error| io::Error::other(error.to_string()).into())
    };
    tokio::pin!(drive);
    tokio::select! { biased;
        _ = stop.changed() => {
            shutdown.request_shutdown();
            drive.await
        }
        result = &mut drive => result,
    }
}

impl Host for AcmeHost {
    type Error = WebError;
    type Activity = AcmeActivity;
    type Resources = ();

    fn name(&self) -> &'static str {
        "acme"
    }

    fn exclusive_claims(&self) -> Vec<ExclusiveClaim> {
        let mut claims: Vec<_> = self
            .sites
            .iter()
            .map(|site| {
                ExclusiveClaim::new(
                    "acme-store",
                    site.config.store.to_string_lossy().into_owned(),
                )
            })
            .collect();
        if let Some(https) = &self.https
            && https.address.port() != 0
        {
            claims.push(ExclusiveClaim::new(
                "tcp-listener",
                https.address.to_string(),
            ));
        }
        claims
    }

    fn into_resources(self) -> ResourceGroup<Self::Activity> {
        let (stop, _) = watch::channel(());
        ResourceGroup::new(AcmeActivity {
            host: Some(self),
            service: None,
            result: None,
            gate: Arc::new(AtomicBool::new(false)),
            stop: Some(stop),
        })
    }
}

/// Retained lifetime of an [AcmeHost].
pub struct AcmeActivity {
    host: Option<AcmeHost>,
    service: Option<Service>,
    result: Option<Result<(), WebError>>,
    gate: Arc<AtomicBool>,
    stop: Option<watch::Sender<()>>,
}

impl AcmeActivity {
    fn stop(&mut self) {
        self.gate.store(false, Ordering::Release);
        self.stop.take();
    }
}

impl HostActivity for AcmeActivity {
    type Error = WebError;

    fn prepare_driver(&mut self, mode: HostRunMode) -> Result<(), Self::Error> {
        if mode != HostRunMode::Async || tokio::runtime::Handle::try_current().is_err() {
            return Err(invalid(
                "ACME requires an async HostGroup on a Tokio runtime",
            ));
        }
        Ok(())
    }

    fn poll_start(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn open_admission(&mut self) -> Result<AdmissionOutcome, Self::Error> {
        let Some(stop) = &self.stop else {
            return Ok(AdmissionOutcome::Closed);
        };
        let host = self
            .host
            .take()
            .ok_or_else(|| invalid("ACME admission already opened"))?;
        self.gate.store(true, Ordering::Release);
        self.service = Some(Box::pin(host.run(self.gate.clone(), stop.subscribe())));
        Ok(AdmissionOutcome::Opened)
    }

    fn close_admission(&mut self, _: &mut Context<'_>) -> Result<(), Self::Error> {
        self.stop();
        Ok(())
    }

    fn request_shutdown(&mut self, _: &mut Context<'_>) -> Result<(), Self::Error> {
        self.stop();
        Ok(())
    }

    fn poll_finished(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if let Some(service) = &mut self.service {
            if let Poll::Ready(result) = service.as_mut().poll(cx) {
                self.service = None;
                self.result = Some(result);
                self.gate.store(false, Ordering::Release);
                return Poll::Ready(());
            }
            return Poll::Pending;
        }
        if self.result.is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }

    fn poll_join(
        &mut self,
        cx: &mut Context<'_>,
        _: Duration,
    ) -> Result<WorkerCompletion<Self::Error>, Self::Error> {
        let _ = self.poll_finished(cx);
        if self.service.is_some() {
            return Ok(WorkerCompletion::Pending);
        }
        Ok(WorkerCompletion::Joined(
            self.result.take().unwrap_or(Ok(())),
        ))
    }
}

fn invalid(message: &'static str) -> WebError {
    io::Error::new(io::ErrorKind::InvalidInput, message).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use tower::ServiceExt;

    fn config(name: &str, store: &str) -> AcmeConfig {
        AcmeConfig::new(name, "https://ca.example.test/directory", store).unwrap()
    }

    #[test]
    fn sni_setup_rejects_empty_and_repeated_ownership() {
        for configs in [
            vec![],
            vec![
                config("a.example.test", "a"),
                config("A.example.test.", "b"),
            ],
            vec![config("a.example.test", "a"), config("b.example.test", "a")],
        ] {
            assert!(
                AcmeHost::http01_sni(
                    configs,
                    Router::new(),
                    "127.0.0.1:0".parse().unwrap(),
                    Router::new(),
                    "127.0.0.1:0".parse().unwrap(),
                )
                .is_err()
            );
        }
    }

    #[test]
    fn issuer_owns_only_its_store_and_managed_hosts_keep_their_keys_private() {
        let name = "a.example.test";
        let store = "a";
        let http = "127.0.0.1:8080".parse().unwrap();
        let https = "127.0.0.1:8443".parse().unwrap();
        let (_, issuer) =
            AcmeHost::http01_issuer([config(name, store)], Router::new(), http).unwrap();
        assert_eq!(
            issuer.exclusive_claims(),
            [ExclusiveClaim::new("acme-store", store)]
        );
        assert!(
            issuer
                .identity_for("A.EXAMPLE.TEST.")
                .unwrap()
                .current()
                .is_none()
        );
        assert!(issuer.identity_for("other.example.test").is_none());
        assert!(issuer.handle().status().https_address.is_none());

        let (_, single) = AcmeHost::http01(
            config(name, store),
            Router::new(),
            http,
            Router::new(),
            https,
        );
        let (_, sni) = AcmeHost::http01_sni(
            [config(name, store)],
            Router::new(),
            http,
            Router::new(),
            https,
        )
        .unwrap();
        for managed in [single, sni] {
            assert!(managed.identity_for(name).is_none());
            assert!(
                managed
                    .exclusive_claims()
                    .contains(&ExclusiveClaim::new("tcp-listener", https.to_string()))
            );
        }
    }

    #[tokio::test]
    async fn sni_challenge_requires_the_matching_host_and_token() {
        let (a, _) = watch::channel(Some(("a-token".into(), "a-proof".into())));
        let (b, _) = watch::channel(Some(("b-token".into(), "b-proof".into())));
        let router = Router::new()
            .route(CHALLENGE_PATH, get(sni_challenge))
            .with_state(Arc::new(HashMap::from([
                ("a.example.test".to_owned(), a),
                ("b.example.test".to_owned(), b),
            ])));
        let request = |origin: &str, host: Option<&str>| {
            let mut request =
                Request::builder().uri(format!("{origin}/.well-known/acme-challenge/a-token"));
            if let Some(host) = host {
                request = request.header(header::HOST, host);
            }
            request.body(Body::empty()).unwrap()
        };
        for matching in [
            request("", Some("a.example.test")),
            request("", Some("A.example.test:8080")),
            request("", Some("A.example.test.:8080")),
            request("http://A.example.test:8080", Some("b.example.test")),
            request("http://A.example.test.:8080", Some("b.example.test")),
        ] {
            let result = router.clone().oneshot(matching).await.unwrap();
            assert_eq!(result.status(), StatusCode::OK);
            assert_eq!(to_bytes(result.into_body(), 16).await.unwrap(), "a-proof");
        }

        let mut duplicate = request("", Some("a.example.test"));
        duplicate
            .headers_mut()
            .append(header::HOST, "b.example.test".parse().unwrap());
        let malformed_authority = "a.example.test:[]:8080";
        for wrong in [
            request("", Some("b.example.test")),
            request("", Some("unknown.example.test")),
            request("", Some("a.example.test:bad")),
            request("", Some("a.example.test:+8080")),
            request("", Some(malformed_authority)),
            request("", None),
            duplicate,
            request("http://b.example.test", Some("a.example.test")),
            request(
                &format!("http://{malformed_authority}"),
                Some("a.example.test"),
            ),
            request("http://a.example.test:65536", Some("a.example.test")),
            request("http://a.example.test..", Some("a.example.test")),
        ] {
            assert_eq!(
                router.clone().oneshot(wrong).await.unwrap().status(),
                StatusCode::NOT_FOUND
            );
        }
    }
}
