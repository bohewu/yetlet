"use strict";

async function start() {
  const response = await fetch("./swagger-config.json", { redirect: "error" });
  if (!response.ok) throw new Error();
  const config = await response.json();
  const options = {
    dom_id: "#swagger-ui",
    url: "./openapi.json",
    validatorUrl: null,
    queryConfigEnabled: false,
    persistAuthorization: false,
    oauth2RedirectUrl: new URL("./oauth2-redirect.html", location.href).href,
  };
  if (config.tryItOut !== true) options.supportedSubmitMethods = [];
  const ui = SwaggerUIBundle(options);
  if (config.clientId) {
    ui.initOAuth({
      clientId: config.clientId,
      scopes: config.scopes,
      usePkceWithAuthorizationCodeGrant: true,
    });
  }
}

start().catch(() => {
  document.getElementById("swagger-ui").textContent = "Unable to load Swagger UI.";
});
