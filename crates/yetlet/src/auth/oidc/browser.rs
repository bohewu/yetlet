//! Short-lived, one-shot bindings for redirects that do not open a main Session.
use super::*;
use OidcRequestError::{Forbidden, InvalidRequest, Unavailable};
use cookie::{Cookie, SameSite, time::Duration as MaxAge};
use std::sync::Mutex;

pub(super) struct BrowserBindings<T> {
    name: String,
    pub(super) path: String,
    same_site: SameSite,
    capacity: usize,
    entries: Mutex<BTreeMap<String, (Instant, T)>>,
}

impl<T> BrowserBindings<T> {
    pub(super) fn new(
        config: &OidcConfig,
        suffix: &str,
        path: &str,
        same_site: SameSite,
    ) -> Result<Self, OidcSetupError> {
        let name = format!("{}-{suffix}", config.session_cookie);
        SessionConfig::new(&name, PENDING_TTL, config.session_capacity)
            .map_err(|_| OidcSetupError::InvalidConfiguration)?;
        // __Host- cookies must use Path=/, unlike these narrowly scoped cookies.
        if name.to_ascii_lowercase().starts_with("__host-") || path.contains(';') {
            return Err(OidcSetupError::InvalidConfiguration);
        }
        Ok(Self {
            name,
            path: path.into(),
            same_site,
            capacity: config.session_capacity,
            entries: Mutex::new(BTreeMap::new()),
        })
    }

    fn cookie(&self, value: &str, seconds: u64) -> Result<HeaderValue, OidcRequestError> {
        let cookie = Cookie::build((self.name.as_str(), value))
            .secure(true)
            .http_only(true)
            .same_site(self.same_site)
            .path(self.path.as_str())
            .max_age(MaxAge::seconds(seconds as i64))
            .build();
        let mut value = HeaderValue::from_str(&cookie.to_string()).map_err(|_| Unavailable)?;
        value.set_sensitive(true);
        Ok(value)
    }

    pub(super) fn insert(
        &self,
        deadline: Instant,
        value: T,
        live: impl Fn(&T) -> bool,
    ) -> Result<HeaderValue, OidcRequestError> {
        let key = CsrfToken::new_random();
        let mut entries = self.entries.lock().map_err(|_| Unavailable)?;
        let now = Instant::now();
        entries.retain(|_, (end, _)| *end > now);
        if entries.len() >= self.capacity {
            entries.retain(|_, (_, item)| live(item));
        }
        let seconds = deadline
            .saturating_duration_since(Instant::now())
            .min(PENDING_TTL)
            .as_secs();
        if seconds == 0 || entries.len() >= self.capacity || entries.contains_key(key.secret()) {
            return Err(Unavailable);
        }
        let cookie = self.cookie(key.secret(), seconds)?;
        entries.insert(key.secret().clone(), (deadline, value));
        Ok(cookie)
    }

    pub(super) fn take(&self, headers: &HeaderMap) -> Result<T, OidcRequestError> {
        let mut key = None;
        for header in headers.get_all(header::COOKIE) {
            for parsed in Cookie::split_parse(header.to_str().map_err(|_| InvalidRequest)?) {
                let cookie = parsed.map_err(|_| InvalidRequest)?;
                if cookie.name() == self.name {
                    if key.is_some() || cookie.value().len() != 22 {
                        return Err(Forbidden);
                    }
                    key = Some(cookie.value().to_owned());
                }
            }
        }
        let key = key.ok_or(Forbidden)?;
        let mut entries = self.entries.lock().map_err(|_| Unavailable)?;
        let now = Instant::now();
        entries.retain(|_, (end, _)| *end > now);
        entries
            .remove(&key)
            .map(|(_, value)| value)
            .ok_or(Forbidden)
    }

    pub(super) fn clear(&self, response: &mut Response) -> Result<(), OidcRequestError> {
        response
            .headers_mut()
            .append(header::SET_COOKIE, self.cookie("", 0)?);
        Ok(())
    }
}

// The URL form decoder is deliberately forgiving. Reject malformed escapes and invalid
// UTF-8 instead of accepting lossy state, issuer or code values.
pub(super) fn callback_fields(raw: &[u8]) -> Result<OidcCallback, OidcRequestError> {
    if raw.len() > 8192
        || raw.iter().enumerate().any(|(i, b)| {
            *b == b'%'
                && !raw
                    .get(i + 1..i + 3)
                    .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return Err(InvalidRequest);
    }
    let mut fields = BTreeMap::new();
    for (key, value) in ::oauth2::url::form_urlencoded::parse(raw).into_owned() {
        if key.is_empty()
            || key.contains(char::REPLACEMENT_CHARACTER)
            || value.contains(char::REPLACEMENT_CHARACTER)
            || fields.insert(key, value).is_some()
        {
            return Err(InvalidRequest);
        }
    }
    Ok(OidcCallback {
        state: fields.remove("state").ok_or(InvalidRequest)?,
        code: fields.remove("code"),
        iss: fields.remove("iss"),
        error: fields.remove("error"),
    })
}
