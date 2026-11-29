# First CSS and JavaScript

This source overlay uses the checkout's `Page::stylesheet` and
`Page::deferred_script` with the `web,html` features. To run it, copy
the three files below into the `src/` directory of a native scaffold, set
its `yetlet` dependency to the local `crates/yetlet` path, and run
`cargo run` from the app directory. For the published SDK `1.0.0-rc.1`
and CLI `0.4.2`, use the pinned overlay in
[First App](../../docs/FIRST-APP.md#add-your-first-css-and-javascript).

| File | Role |
| --- | --- |
| [`src/main.rs`](src/main.rs) | Declares the stylesheet and deferred script on an English-language Page, serves both files and handles the form POST. |
| [`src/app.css`](src/app.css) | Styles the form and its server-rendered result. |
| [`src/app.js`](src/app.js) | Shows a local text preview as you type. |

The browser submits an ordinary form. The server renders the submitted value
as escaped text in the returned page. The optional preview uses `textContent`.

The app embeds both asset files at build time and serves them at fixed
same-origin routes with explicit media types, `nosniff` and `no-store`.
The page and assets use `DEFAULT_CSP`. Edit either file and rebuild to see
a change.
