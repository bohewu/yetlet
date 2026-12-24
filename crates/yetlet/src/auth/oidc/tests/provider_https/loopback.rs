use super::*;

const WINDOW: Duration = Duration::from_secs(10);

async fn public(signing: &CoreRsaPrivateSigningKey) -> (Fixture, NativeLoopbackConfig) {
    let server = Fixture::new_at(signing, "localhost").await;
    server.data.lock().unwrap().metadata["token_endpoint_auth_methods_supported"] = json!(["none"]);
    let mut config = NativeLoopbackConfig::new(&server.issuer, "native");
    config.provider_ca_pem = Some(server.ca.clone());
    (server, config)
}

fn browser() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(WINDOW)
        .build()
        .unwrap()
}

fn callback(server: &Fixture, fields: &BTreeMap<String, String>) -> Url {
    let mut url = Url::parse(&fields["redirect_uri"]).unwrap();
    assert_eq!(url.scheme(), "http");
    assert!(url.port().is_some_and(|port| port > 0));
    assert_eq!(url.path(), "/callback");
    url.query_pairs_mut()
        .append_pair("state", &fields["state"])
        .append_pair("code", CsrfToken::new_random().secret())
        .append_pair("iss", &server.issuer);
    url
}

async fn closed(url: &Url) {
    assert!(
        tokio::net::TcpStream::connect(url.authority())
            .await
            .is_err()
    );
}

fn claims(server: &Fixture, fields: &BTreeMap<String, String>) -> Value {
    let now = unix_seconds().unwrap();
    json!({"iss":server.issuer,"aud":"native","sub":"local-user","iat":now,
        "exp":now+300,"nonce":fields["nonce"]})
}

#[tokio::test]
async fn one_shot_public_par_pkce_and_verified_rotation() {
    let signing = key();
    let (server, mut config) = public(&signing).await;
    config.refresh_enabled = true;
    let client = NativeLoopbackClient::new_with_claim_mapping(
        config,
        OidcOptions {
            scopes: vec![
                "openid".into(),
                "profile".into(),
                "profile".into(),
                "offline_access".into(),
            ],
            ..Default::default()
        },
        OidcClaimMapping {
            mapping: ClaimMapping {
                username_claim: "handle".into(),
                roles_claim: Some("groups".into()),
            },
            ..Default::default()
        },
    )
    .unwrap();
    let pending = client.begin(WINDOW).await.unwrap();
    let url = Url::parse(pending.authorization_url()).unwrap();
    assert!(url.query_pairs().any(|(key, _)| key == "request_uri"));
    let fields = server.data.lock().unwrap().forms[0].1.clone();
    assert_eq!(fields["code_challenge_method"], "S256");
    assert_eq!(fields["scope"], "openid profile offline_access");
    assert_eq!(fields["prompt"], "consent");
    let mut claims = claims(&server, &fields);
    claims["tier"] = json!(1);
    claims["handle"] = json!("first");
    claims["groups"] = json!(["reader", "writer", "reader"]);
    let initial = token(&signing, claims.clone());
    server.data.lock().unwrap().token = initial.clone();
    let url = callback(&server, &fields);
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let visit = async {
        let browser = browser();
        let mut wrong = url.clone();
        wrong.set_path("/other");
        let mut other_state = url.clone();
        other_state.set_query(None);
        other_state
            .query_pairs_mut()
            .append_pair("state", CsrfToken::new_random().secret())
            .append_pair("code", CsrfToken::new_random().secret())
            .append_pair("iss", &server.issuer);
        let mut other_issuer = url.clone();
        other_issuer.set_query(None);
        other_issuer
            .query_pairs_mut()
            .append_pair("state", &fields["state"])
            .append_pair("code", CsrfToken::new_random().secret())
            .append_pair("iss", "https://other.invalid");
        for request in [
            browser.post(url.clone()),
            browser.get(url.clone()).header(header::HOST, "localhost"),
            browser.get(wrong),
            browser.get(other_state),
            browser.get(other_issuer),
            browser.get(format!("{url}&state=x")),
            browser.get(format!("{url}&x=%zz")),
            browser.get(format!("{url}&error=denied")),
        ] {
            assert_eq!(
                request.send().await.unwrap().status(),
                StatusCode::BAD_REQUEST
            );
        }
        assert_eq!(server.data.lock().unwrap().forms.len(), 1);
        let reply = browser.get(url.clone()).send().await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        assert_eq!(reply.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(reply.headers()[header::REFERRER_POLICY], "no-referrer");
        assert!(
            reply.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("default-src 'none'")
        );
        assert_eq!(
            reply.text().await.unwrap(),
            "Response received. Return to the application."
        );
    };
    let (result, ()) = tokio::join!(pending.finish(), visit);
    let mut login = result.unwrap();
    closed(&url).await;
    assert_eq!(login.identity().issuer(), server.issuer);
    assert_eq!(login.identity().subject(), "local-user");
    assert_eq!(login.principal().issuer(), server.issuer);
    assert_eq!(login.principal().subject(), "local-user");
    assert_eq!(login.principal().username(), "first");
    assert_eq!(login.principal().roles(), ["reader", "writer"]);
    assert!(login.can_refresh());
    assert!(login.access_token() == initial["access_token"].as_str());
    assert!(login.access_token_expires_at() > Instant::now());
    claims["tier"] = json!(2);
    claims["handle"] = json!("second");
    claims["groups"] = json!("other");
    let rotated = token(&signing, claims.clone());
    server.data.lock().unwrap().token = rotated.clone();
    login.refresh().await.unwrap();
    assert!(login.access_token() == rotated["access_token"].as_str());
    let mut omitted = token(&signing, claims.clone());
    omitted.as_object_mut().unwrap().remove("id_token");
    omitted.as_object_mut().unwrap().remove("refresh_token");
    server.data.lock().unwrap().token = omitted.clone();
    login.refresh().await.unwrap();
    assert!(login.access_token() == omitted["access_token"].as_str());
    assert_eq!(login.claims().id_token().get("tier").unwrap(), 1);
    assert_eq!(login.principal().username(), "first");
    assert_eq!(login.principal().roles(), ["reader", "writer"]);
    assert!(login.claims().user_info().is_none());
    claims["sub"] = json!("different-user");
    server.data.lock().unwrap().token = token(&signing, claims);
    assert_eq!(login.refresh().await, Err(OidcRequestError::Forbidden));
    assert_eq!(login.identity().subject(), "local-user");
    assert!(!login.can_refresh() && login.access_token().is_none());
    assert!(login.refresh().await.is_err());
    {
        let data = server.data.lock().unwrap();
        assert_eq!(data.forms.len(), 5);
        for (basic, form) in &data.forms {
            assert!(!basic && !form.contains_key("client_secret"));
            assert_eq!(form["client_id"], "native");
        }
        let exchange = &data.forms[1].1;
        assert_eq!(exchange["redirect_uri"], fields["redirect_uri"]);
        assert!(
            BASE64_URL_SAFE_NO_PAD
                .encode(openssl::sha::sha256(exchange["code_verifier"].as_bytes()))
                == fields["code_challenge"]
        );
        assert!(data.forms[2].1["refresh_token"] == initial["refresh_token"]);
        for (_, form) in &data.forms[3..] {
            assert!(form["refresh_token"] == rotated["refresh_token"]);
        }
    }
    server.stop().await;
}

fn retired(login: &NativeLoopbackLogin) {
    assert!(!login.can_refresh() && login.access_token().is_none());
    assert_eq!(login.principal().subject(), "subject-1");
    assert_eq!(login.principal().username(), "subject-1");
    assert!(login.principal().roles().is_empty());
    assert!(login.principal().claims_updated_at().is_none());
}

#[tokio::test]
async fn native_refresh_replaces_or_retires_attributes_and_allows_new_login() {
    let signing = key();
    let (server, _) = public(&signing).await;
    for source in [OidcClaimSource::IdToken, OidcClaimSource::UserInfo] {
        for policy in [
            OidcClaimRefreshPolicy::default(),
            OidcClaimRefreshPolicy::OnRefresh,
        ] {
            let mut config = NativeLoopbackConfig::new(&server.issuer, "native");
            config.provider_ca_pem = Some(server.ca.clone());
            config.refresh_enabled = true;
            let client = NativeLoopbackClient::new_with_claim_options(
                config,
                OidcOptions {
                    user_info: true,
                    ..Default::default()
                },
                nested_options(source, policy),
            )
            .unwrap();
            let sign_in = async |account: Value, grant: bool| {
                let pending = client.begin(WINDOW).await.unwrap();
                let fields = server.data.lock().unwrap().forms.last().unwrap().1.clone();
                server.attributes(&signing, source, account);
                if !grant {
                    server
                        .data
                        .lock()
                        .unwrap()
                        .token
                        .as_object_mut()
                        .unwrap()
                        .remove("refresh_token");
                }
                let url = callback(&server, &fields);
                let (result, reply) =
                    tokio::join!(pending.finish(), browser().get(url.clone()).send());
                assert_eq!(reply.unwrap().status(), StatusCode::OK);
                closed(&url).await;
                result.unwrap()
            };
            let mut login = sign_in(json!({"handle":"first","roles":"writer"}), true).await;
            let initial = login.claims().clone();
            assert_attributes(login.principal(), &initial, source, "first", &["writer"]);
            server.attributes(&signing, source, json!({"handle":"second","roles":[]}));
            if source == OidcClaimSource::UserInfo {
                server
                    .data
                    .lock()
                    .unwrap()
                    .token
                    .as_object_mut()
                    .unwrap()
                    .remove("id_token");
            }
            let before = SystemTime::now();
            login.refresh().await.unwrap();
            assert!(login.can_refresh());
            assert!(
                login.access_token() == server.data.lock().unwrap().token["access_token"].as_str()
            );
            let (old, retained) = observations(&initial, source);
            let (new, other) = observations(login.claims(), source);
            assert_eq!(retained.observed_at(), other.observed_at());
            if policy == OidcClaimRefreshPolicy::LoginSnapshot {
                assert_attributes(
                    login.principal(),
                    login.claims(),
                    source,
                    "first",
                    &["writer"],
                );
                assert_eq!(new.observed_at(), old.observed_at());
                continue;
            }
            assert_attributes(login.principal(), login.claims(), source, "second", &[]);
            assert!((before..=SystemTime::now()).contains(&new.observed_at()));
            server.attributes(&signing, source, json!({"handle":"third","roles":"editor"}));
            login.refresh().await.unwrap();
            assert_attributes(
                login.principal(),
                login.claims(),
                source,
                "third",
                &["editor"],
            );
            let last = login.principal().claims_updated_at();
            server.attributes(
                &signing,
                source,
                json!({"handle":"invalid","roles":["reader",1]}),
            );
            assert_eq!(login.refresh().await, Err(OidcRequestError::Forbidden));
            retired(&login);
            assert_eq!(
                Some(observations(login.claims(), source).0.observed_at()),
                last
            );

            let again = json!({"handle":"again","roles":["reader"]});
            let mut fresh = sign_in(again.clone(), true).await;
            assert_attributes(
                fresh.principal(),
                fresh.claims(),
                source,
                "again",
                &["reader"],
            );
            if source == OidcClaimSource::UserInfo {
                server.data.lock().unwrap().user_info_status = StatusCode::SERVICE_UNAVAILABLE;
                assert_eq!(fresh.refresh().await, Err(OidcRequestError::Unavailable));
            } else {
                assert!(futures::FutureExt::now_or_never(fresh.refresh()).is_none());
            }
            retired(&fresh);
            let mut no_grant = sign_in(again, false).await;
            assert_eq!(no_grant.refresh().await, Err(OidcRequestError::Forbidden));
            assert!(no_grant.access_token().is_some());
            assert_attributes(
                no_grant.principal(),
                no_grant.claims(),
                source,
                "again",
                &["reader"],
            );
        }
    }
    server.stop().await;
}

#[tokio::test]
async fn direct_login_optional_grant_and_cancelled_renewal() {
    let signing = key();
    let (server, mut config) = public(&signing).await;
    server
        .data
        .lock()
        .unwrap()
        .metadata
        .as_object_mut()
        .unwrap()
        .remove("pushed_authorization_request_endpoint");
    for (enabled, issued) in [(false, true), (true, false), (true, true)] {
        config.refresh_enabled = enabled;
        let client = NativeLoopbackClient::new(config).unwrap();
        let pending = client.begin(WINDOW).await.unwrap();
        assert_eq!(pending.delivery_deadline(), pending.callback_deadline());
        let fields: BTreeMap<_, _> = Url::parse(pending.try_authorization_url().unwrap())
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect();
        assert_eq!(fields["scope"].contains("offline_access"), enabled);
        let mut response = token(&signing, claims(&server, &fields));
        if !issued {
            response.as_object_mut().unwrap().remove("refresh_token");
        }
        server.data.lock().unwrap().token = response;
        let url = callback(&server, &fields);
        let (login, reply) = tokio::join!(pending.finish(), browser().get(url.clone()).send());
        assert_eq!(reply.unwrap().status(), StatusCode::OK);
        let mut login = login.unwrap();
        assert_eq!(login.can_refresh(), enabled && issued);
        if login.can_refresh() {
            assert!(futures::FutureExt::now_or_never(login.refresh()).is_none());
            assert!(login.access_token().is_none());
        }
        assert!(!login.can_refresh());
        assert!(login.refresh().await.is_err());
        closed(&url).await;
        config = NativeLoopbackConfig::new(&server.issuer, "native");
        config.provider_ca_pem = Some(server.ca.clone());
    }
    server.stop().await;
}

#[tokio::test]
async fn registration_policy_expiry_and_cancellation_close_the_port() {
    let signing = key();
    let (server, mut config) = public(&signing).await;
    for path in ["//host", "/a/../callback", "/callback?arg", "/%2f", "/a#b"] {
        let mut invalid = NativeLoopbackConfig::new(&server.issuer, "native");
        invalid.callback_path = path.into();
        assert!(NativeLoopbackClient::new(invalid).is_err());
    }
    assert!(
        NativeLoopbackClient::new(NativeLoopbackConfig::new("http://localhost", "native")).is_err()
    );
    config.ipv6 = TcpListener::bind("[::1]:0").await.is_ok();
    let expected = if config.ipv6 { "[::1]" } else { "127.0.0.1" };
    let client = NativeLoopbackClient::new(config).unwrap();
    for mode in 0..3 {
        let window = if mode == 2 {
            Duration::from_secs(1)
        } else {
            WINDOW
        };
        let pending = client.begin(window).await.unwrap();
        let fields = server.data.lock().unwrap().forms.last().unwrap().1.clone();
        let url = callback(&server, &fields);
        assert_eq!(url.host_str(), Some(expected));
        match mode {
            0 => drop(pending),
            1 => assert!(
                tokio::time::timeout(Duration::from_millis(20), pending.finish())
                    .await
                    .is_err()
            ),
            _ => {
                tokio::time::sleep(window).await;
                assert!(pending.try_authorization_url().is_err());
                closed(&url).await;
                assert!(pending.finish().await.is_err());
            }
        }
        closed(&url).await;
    }
    server.data.lock().unwrap().par["expires_in"] = json!(1);
    let pending = client.begin(WINDOW).await.unwrap();
    let fields = server.data.lock().unwrap().forms.last().unwrap().1.clone();
    assert!(pending.try_authorization_url().is_ok());
    assert!(pending.delivery_deadline() < pending.callback_deadline());
    server.data.lock().unwrap().token = token(&signing, claims(&server, &fields));
    let url = callback(&server, &fields);
    tokio::time::sleep_until(pending.delivery_deadline().into()).await;
    assert!(pending.try_authorization_url().is_err());
    let (login, reply) = tokio::join!(pending.finish(), browser().get(url.clone()).send());
    assert_eq!(reply.unwrap().status(), StatusCode::OK);
    assert_eq!(login.unwrap().identity().subject(), "local-user");
    closed(&url).await;
    server.data.lock().unwrap().par["expires_in"] = json!(0);
    assert!(client.begin(WINDOW).await.is_err());
    server.data.lock().unwrap().metadata["token_endpoint_auth_methods_supported"] =
        json!(["client_secret_basic"]);
    assert!(matches!(
        client.begin(WINDOW).await,
        Err(OidcRequestError::Misconfigured)
    ));
    server.stop().await;
}

#[tokio::test]
async fn public_login_revokes_only_current_credentials_after_refresh() {
    let signing = key();
    let (server, mut config) = public(&signing).await;
    config.refresh_enabled = true;
    {
        let mut data = server.data.lock().unwrap();
        data.metadata["revocation_endpoint_auth_methods_supported"] = json!(["none"]);
        data.user_info = json!({"sub":"local-user", "region":"east"}).to_string();
    }
    let client = NativeLoopbackClient::new_with_options(
        config,
        OidcOptions {
            user_info: true,
            revocation_enabled: true,
            ..Default::default()
        },
    )
    .unwrap();
    let pending = client.begin(WINDOW).await.unwrap();
    let fields = server.data.lock().unwrap().forms[0].1.clone();
    let claims = claims(&server, &fields);
    server.data.lock().unwrap().token = token(&signing, claims.clone());
    let url = callback(&server, &fields);
    let (login, reply) = tokio::join!(pending.finish(), browser().get(url.clone()).send());
    assert_eq!(reply.unwrap().status(), StatusCode::OK);
    let mut login = login.unwrap();
    closed(&url).await;
    assert_eq!(
        login.claims().user_info().unwrap().get("region").unwrap(),
        "east"
    );
    let rotated = token(&signing, claims);
    server.data.lock().unwrap().token = rotated.clone();
    login.refresh().await.unwrap();
    let report = login.revoke(RevocationTarget::Both).await;
    assert_eq!(report.refresh, Some(Ok(())));
    assert_eq!(report.access, Some(Ok(())));
    {
        let data = server.data.lock().unwrap();
        assert_eq!(data.user_info_reads, 1);
        assert_eq!(data.forms.len(), 5);
        for ((basic, form), hint) in data.forms[3..]
            .iter()
            .zip(["refresh_token", "access_token"])
        {
            assert!(!basic && !form.contains_key("client_secret"));
            assert_eq!(form["client_id"], "native");
            assert_eq!(form["token_type_hint"], hint);
            assert!(form["token"] == rotated[hint]);
        }
    }
    server.stop().await;
}

#[tokio::test]
async fn returned_scopes_gate_user_info_and_refresh_installation() {
    let signing = key();
    let (server, mut config) = public(&signing).await;
    config.refresh_enabled = true;
    server.data.lock().unwrap().user_info = json!({"sub":"local-user"}).to_string();
    let client = NativeLoopbackClient::new_with_options(
        config,
        OidcOptions {
            user_info: true,
            ..Default::default()
        },
    )
    .unwrap();
    let repeated = "x".repeat(8192);
    for invalid in [
        json!("openid bad\\scope"),
        json!(format!("{repeated} {repeated}")),
        Value::Null,
    ] {
        for reject_initial in [true, false] {
            let pending = client.begin(WINDOW).await.unwrap();
            let fields = server.data.lock().unwrap().forms.last().unwrap().1.clone();
            let claims = claims(&server, &fields);
            let mut response = token(&signing, claims.clone());
            response["scope"] = if reject_initial {
                invalid.clone()
            } else {
                json!("openid offline_access")
            };
            server.data.lock().unwrap().token = response;
            let before = server.data.lock().unwrap().user_info_reads;
            let url = callback(&server, &fields);
            let (result, reply) = tokio::join!(pending.finish(), browser().get(url.clone()).send());
            assert_eq!(reply.unwrap().status(), StatusCode::OK);
            closed(&url).await;
            if reject_initial {
                assert!(matches!(result, Err(OidcRequestError::InvalidRequest)));
                assert_eq!(server.data.lock().unwrap().user_info_reads, before);
                continue;
            }
            let mut login = result.unwrap();
            assert_eq!(server.data.lock().unwrap().user_info_reads, before + 1);
            let mut renewal = token(&signing, claims);
            renewal["scope"] = json!("openid");
            server.data.lock().unwrap().token = renewal.clone();
            login.refresh().await.unwrap();
            assert!(login.can_refresh() && login.access_token().is_some());
            renewal["scope"] = invalid.clone();
            server.data.lock().unwrap().token = renewal;
            assert_eq!(login.refresh().await, Err(OidcRequestError::Forbidden));
            assert!(!login.can_refresh() && login.access_token().is_none());
        }
    }
    server.stop().await;
}
