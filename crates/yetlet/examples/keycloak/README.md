# Local Keycloak sign-in and claim renewal

Run the checkout's [Web example](../auth_oidc.rs) with a disposable Keycloak
26.8.4 realm. Change a user's name and remove a role while the same Yetlet
session is active. An optional exercise uses [OAuth 2.0 introspection](../auth_oauth2.rs)
with a separate service account. Use synthetic data on a private development
machine. These instructions describe local setup and expected results.

## Prepare the issuer

Use Bash at the repository root, a non-root Linux user, Docker, OpenSSL 3,
curl, Python 3, Rust and a fresh browser profile. Keep the same terminal for
the commands below. Reserve ports 8443 and 3012. Use a private directory
outside the checkout and do not enable shell tracing.

```bash
umask 077
sample="$PWD/crates/yetlet/examples/keycloak"
demo=$(mktemp -d)
(
  cd "$demo" || exit 1
  openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=Yetlet-Demo-CA \
    -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign,cRLSign \
    -keyout ca.key -out ca.pem
  openssl req -newkey rsa:2048 -nodes -subj /CN=localhost -keyout tls.key -out tls.csr
  printf '%s\n' 'subjectAltName=DNS:localhost' 'basicConstraints=critical,CA:FALSE' \
    'extendedKeyUsage=serverAuth' 'keyUsage=digitalSignature,keyEncipherment' > tls.ext
  openssl x509 -req -in tls.csr -CA ca.pem -CAkey ca.key -CAcreateserial \
    -days 2 -extfile tls.ext -out tls.pem
  openssl verify -CAfile ca.pem -verify_hostname localhost tls.pem
)
printf 'Trust this public CA only in the disposable profile: %s/ca.pem\n' "$demo"
```

Import **ca.pem** as a website authority in that profile (for example, Firefox
Settings → Privacy & Security → Certificates → View Certificates → Authorities
→ Import). Keep the CA private key on the host. Never disable TLS verification.
Choose a fresh random administrator password in a password manager and enter
it at the prompt. Only the leaf certificate, its private key and the
[realm import](yetlet-realm.json) are mounted, all read-only.

```bash
read -rsp 'Temporary admin password: ' KC_BOOTSTRAP_ADMIN_PASSWORD
echo
export KC_BOOTSTRAP_ADMIN_PASSWORD
kc_id=$(docker run --rm -d --user "$(id -u):0" --memory=1g \
  -p 127.0.0.1:8443:8443 \
  -e KC_BOOTSTRAP_ADMIN_USERNAME=demo-admin -e KC_BOOTSTRAP_ADMIN_PASSWORD \
  --mount "type=bind,src=$sample/yetlet-realm.json,dst=/opt/keycloak/data/import/yetlet-realm.json,readonly" \
  --mount "type=bind,src=$demo/tls.pem,dst=/opt/keycloak/conf/tls.pem,readonly" \
  --mount "type=bind,src=$demo/tls.key,dst=/opt/keycloak/conf/tls.key,readonly" \
  quay.io/keycloak/keycloak:26.8.4 start-dev --import-realm \
  --hostname=https://localhost:8443 --http-enabled=false \
  --https-certificate-file=/opt/keycloak/conf/tls.pem \
  --https-certificate-key-file=/opt/keycloak/conf/tls.key)
unset KC_BOOTSTRAP_ADMIN_PASSWORD
curl --cacert "$demo/ca.pem" --fail --silent --show-error \
  --retry 30 --retry-delay 2 --retry-connrefused --output /dev/null \
  https://localhost:8443/realms/yetlet/.well-known/openid-configuration
```

Continue only once discovery succeeds. The bootstrap password is visible to
local Docker administrators until removal. Use the [Admin Console](https://localhost:8443/admin/)
as `demo-admin`, switch to **yetlet** and open **Users → reader → Credentials**.
Set a fresh random password with **Temporary** off. Check **Role mapping**
for `report-reader` and `offline_access`. Under **Clients → yetlet-web**,
check that client authentication is on and the sole redirect URI is
`http://127.0.0.1:3012/auth/callback`. Leave the hostname difference intact.
The provider uses HTTPS on localhost. Only the application's explicit
loopback callback uses HTTP.

## Start Yetlet

The Config Loader requires overlay keys to exist in the base. Insert the
public CA directly in each local copy and create empty development overlays.

```bash
python3 - "$sample" "$demo" <<'PY'
from pathlib import Path
import sys
sample, demo = map(Path, sys.argv[1:])
ca = (demo / "ca.pem").read_text()
for app, sections in [("web", ["oidc"]), ("service", ["client", "resource"])]:
    target = demo / app
    target.mkdir()
    settings = (sample / app / "base.toml").read_text()
    for section in sections:
        header = f"[{section}]"
        settings = settings.replace(header, header + '\nprovider_ca_pem = """' + ca + '"""')
    (target / "base.toml").write_text(settings)
    (target / "development.toml").touch()
PY
```

In **Clients → yetlet-web → Credentials**, copy the generated client secret
(regenerate it if absent). Paste it only into the hidden prompt.

```bash
read -rsp 'Web client secret: ' YT_OIDC_CLIENT_SECRET
echo
YT_OIDC_CLIENT_SECRET="$YT_OIDC_CLIENT_SECRET" YT_OIDC_APP_ENVIRONMENT=Development \
  cargo run --locked -p yetlet --features auth-oidc,config --example auth_oidc -- "$demo/web"
unset YT_OIDC_CLIENT_SECRET
```

## Observe a change and sign in again

1. Open [the application](http://127.0.0.1:3012/) in a private window of
   the trusted profile. Select **Your signed-in identity**, then **Sign in**.
   Sign in as `reader` and approve offline access. Expect **Username: Robin**
   and **Report preview: allowed**. Note the subject and **Claims observed at
   (Unix ms)**.
2. In the Admin Console, edit **Users → reader → Details**, change the first
   name to Taylor and save. In **Role mapping** unassign only `report-reader`.
   Keep `offline_access`. Wait 21 seconds and reload **/account**. The example
   uses a 20-second access-token lifetime and renews on a due protected
   request. Expect the same subject, Taylor, a later local observation and
   **Report preview: denied**. No report data or role list is displayed.
3. In **Users → reader → Consents**, revoke the grant for `yetlet-web`,
   including offline access. Browser logout alone can leave offline access
   valid. Wait 21 seconds and reload. A rejected renewal returns 403. Visit
   **/account** again and expect the sign-in page. If the grant is still live,
   check the client's offline sessions and revoke the user's offline token.
4. Reassign the realm role in **Role mapping → Assign role**. Start sign-in
   again and grant consent. Expect a new observation and allowed preview.
   Use **Sign out** and confirm local logout. Stop Yetlet with Ctrl-C.

The [Web settings](web/base.toml) opt into `on_refresh`. To compare the
default, change that setting to `login_snapshot` in the temporary copy,
restart and repeat steps 1–2. Grant renewal retains both attributes and the
original observation until a new sign-in. For both policies, provider grant
failure ends continuity. Always check current local permissions before
performing a business operation.

### How the claims reach the application

[Keycloak's role mappers](https://www.keycloak.org/docs/latest/server_admin/#_role_scope_mappings)
normally target access tokens and introspection. The Web client's dedicated
mappers explicitly put the first name at `profile_data.display` and realm roles
at `realm_access.roles` in the **signed ID token**. Yetlet selects
`/profile_data/display` and `/realm_access/roles` from that verified source.
The application checks for `report-reader` or `report-editor`.

For a client-specific alternative, create a `report-reader` client role on
`reports-api`, assign it to the synthetic user and include it in the Web
client's role scope. In **Clients → yetlet-web → Client scopes → yetlet-web-dedicated
→ Mappers**, add a **User Client Role** mapper for `reports-api`. Use token
claim name `resource_access.reports-api.roles`, multivalued strings and **Add
to ID token**. Replace the roles pointer with
`/resource_access/reports-api/roles`. This selects just that client's roles.
The same pointer works for introspection when that profile includes the
client role and the service account has the role in scope. See the
[OIDC guide](../../guides/auth-oidc.md) for source and renewal requirements.

## Renew an application-owned login

Stop the Web example first. The [provider example](../auth_oidc_provider.rs)
uses the same Keycloak client, callback and synthetic user. It owns the
pending transaction and grant in a 15-minute Memory Session. It requires
PAR and trusts only the CA certificates in `provider_ca_pem`. Choose the
reader's exact user ID in **Users → reader** and prepare a separate copy
of the [provider settings](provider.toml).

```bash
read -rp 'Reader ID: ' reader_id
python3 - "$sample" "$demo" "$reader_id" <<'PYTHON'
from pathlib import Path
import json, sys
sample, demo = map(Path, sys.argv[1:3])
settings = (sample / "provider.toml").read_text()
settings = settings.replace('"replace-with-reader-id"', json.dumps(sys.argv[3]))
ca = (demo / "ca.pem").read_text()
settings = settings.replace("[oidc]", '[oidc]\nprovider_ca_pem = """' + ca + '"""')
target = demo / "provider"
target.mkdir()
(target / "base.toml").write_text(settings)
(target / "development.toml").touch()
PYTHON
read -rsp 'Web client secret: ' YT_OIDC_CLIENT_SECRET
echo
YT_OIDC_CLIENT_SECRET="$YT_OIDC_CLIENT_SECRET" YT_OIDC_APP_ENVIRONMENT=Development \
  cargo run --locked -p yetlet --features auth-oidc,config --example auth_oidc_provider -- "$demo/provider"
unset YT_OIDC_CLIENT_SECRET
```

For a CA rollover, include both trusted public CA blocks in that multiline
field before starting. Configure browser trust separately. Use a fresh
private window and open [the application](http://127.0.0.1:3012/).
Select **Sign in** and approve offline access. Change the reader's first
name and select **Refresh** before the current ID token expires. With the
short demo lifetime, make the change promptly. Expect the new name, the
same subject and a refresh count of one. Revoke the offline grant as above
and select **Refresh** again. Expect 403 and **Sign in** on revisiting
the application. After signing in again, select **Sign out** for local
logout and stop the process. The [OIDC guide](../../guides/auth-oidc.md#renew-an-application-owned-login)
explains the ownership and deadline checks. Provider logout requires a
separate HTTPS registration and a trusted HTTPS listener.

## Optional service request

1. In the **yetlet** realm create an OpenID Connect client scope named
   `reports.read` with **Include in token scope** enabled. Choose **None**
   as its realm-wide assignment type. In **Clients → report-worker → Client
   scopes**, add it as **Optional**. Verify **Service account roles** includes
   the realm role `report-reader`. The import grants that role to the worker's
   scope and uses an audience mapper for `reports-api`.
2. Open the linked service account from **Service account roles** and check
   its user ID against `policy.subject` in [the settings](service/base.toml).
   If Keycloak generated a different ID, copy that ID into the local
   `$demo/service/base.toml`. Keep the exact subject, client, scope, role and
   audience checks. Use the two clients' separate **Credentials** tabs.
3. Run the following in the original terminal after stopping the Web app.

```bash
read -rsp 'report-worker secret: ' YT_OAUTH_CLIENT_SECRET
echo
read -rsp 'reports-api secret: ' YT_OAUTH_INTROSPECTION_SECRET
echo
YT_OAUTH_CLIENT_SECRET="$YT_OAUTH_CLIENT_SECRET" \
  YT_OAUTH_INTROSPECTION_SECRET="$YT_OAUTH_INTROSPECTION_SECRET" \
  YT_OAUTH_APP_ENVIRONMENT=Development cargo run --locked -p yetlet \
  --features auth-oauth2,config --example auth_oauth2 -- "$demo/service"
unset YT_OAUTH_CLIENT_SECRET YT_OAUTH_INTROSPECTION_SECRET
```

The worker requests a grant and calls the in-process report API. Expect an
observation time and 200 for a valid authorized grant. Remove the worker's
`report-reader` role and run with a new grant for 403. A 401 means the
credential failed verification. Check the issuer, audience and required
active Bearer access-token fields against the [introspection profile](../../guides/auth-oauth2.md#choose-the-api-validation-profile).
Keep that profile intact. A JWT-shaped token alone does not establish RFC 9068
compatibility.

## Clean up

Stop only this disposable container with `docker stop "$kc_id"`. The
`--rm` option removes its realm and generated credentials. Close and discard
the temporary browser profile, remove the private `$demo` directory including
its keys, clear copied secrets and discard the temporary passwords. The
[container guide](https://www.keycloak.org/server/containers) and
[offline access documentation](https://www.keycloak.org/docs/latest/server_admin/#_offline-access)
describe the underlying Keycloak options.
