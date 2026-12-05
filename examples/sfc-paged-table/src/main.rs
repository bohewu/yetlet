use std::{net::Ipv4Addr, path::Path};

mod assets;

use axum::Router;
use serde::Deserialize;
use yetlet::web::{DocumentMetadata, LanguageTag, http::header, prelude::*};

#[allow(dead_code)] // The compiler also emits a SCRIPT constant for the empty block.
mod inventory {
    include!(concat!(env!("OUT_DIR"), "/sfc-inventory.rs"));
}

#[allow(dead_code)] // Only the ResultPanel's generated View is used.
mod result_panel {
    include!(concat!(env!("OUT_DIR"), "/sfc-result-panel.rs"));
}

const PAGE_SIZE: usize = 4;
const MAX_QUERY_UNITS: usize = 80;

const EQUIPMENT: &[(&str, &str, &str)] = &[
    ("Action camera", "Cameras", "Media desk"),
    ("Audio recorder", "Audio", "Media desk"),
    ("Cinema camera", "Cameras", "Studio A"),
    ("Field monitor", "Displays", "Studio B"),
    ("Film camera", "Cameras", "Media desk"),
    ("Handheld microphone", "Audio", "Studio A"),
    ("Instant camera", "Cameras", "Media desk"),
    ("Lighting kit", "Lighting", "Studio B"),
    ("Mirrorless camera", "Cameras", "Studio A"),
    ("Portable projector", "Displays", "Media desk"),
    ("USB conference camera", "Cameras", "Studio B"),
    ("Video camera", "Cameras", "Studio B"),
];

#[derive(Deserialize)]
struct TableQuery {
    #[serde(default)]
    q: String,
    page: Option<usize>,
}

fn page_button(label: &str, page: usize) -> View {
    Element::new("button")
        .attribute("type", "submit")
        .attribute("name", "page")
        .attribute("value", page.to_string())
        .child(View::text(label))
        .into()
}

async fn home(Query(query): Query<TableQuery>) -> Result<Page, (StatusCode, &'static str)> {
    render_inventory(query, "/")
}

fn render_inventory(query: TableQuery, route: &str) -> Result<Page, (StatusCode, &'static str)> {
    if query.q.encode_utf16().count() > MAX_QUERY_UNITS {
        return Err((
            StatusCode::BAD_REQUEST,
            "Search is limited to 80 characters.",
        ));
    }
    let q = query.q.trim();
    let needle = q.to_ascii_lowercase();
    let matches: Vec<_> = EQUIPMENT
        .iter()
        .filter(|(item, category, location)| {
            [item, category, location]
                .iter()
                .any(|value| value.to_ascii_lowercase().contains(&needle))
        })
        .collect();
    let last_page = matches.len().div_ceil(PAGE_SIZE).max(1);
    let page = query.page.unwrap_or(1).clamp(1, last_page);
    let headers = ["Item", "Category", "Location"].map(|label| {
        Element::new("th")
            .attribute("scope", "col")
            .child(View::text(label))
            .into()
    });
    let start = (page - 1) * PAGE_SIZE;
    let end = (start + PAGE_SIZE).min(matches.len());
    let rows: Vec<View> = matches[start..end]
        .iter()
        .map(|&&(item, category, location)| {
            Element::new("tr")
                .child(
                    Element::new("th")
                        .attribute("scope", "row")
                        .child(View::text(item)),
                )
                .child(Element::new("td").child(View::text(category)))
                .child(Element::new("td").child(View::text(location)))
                .into()
        })
        .collect();
    let mut controls = Vec::new();
    if page > 1 {
        controls.push(page_button("Previous page", page - 1));
    }
    if page < last_page {
        controls.push(page_button("Next page", page + 1));
    }
    let summary = if matches.is_empty() {
        String::from("No matching equipment.")
    } else {
        format!("Showing {}–{} of {} items", start + 1, end, matches.len())
    };
    let page_status = format!("Page {page} of {last_page}");
    let mut panels = Vec::new();
    if route != "/" {
        let mut group = Element::new("div").attribute("class", "review-panels");
        for (instance, heading, count) in [
            ("page-review", "Current page", rows.len()),
            ("results-review", "All matching equipment", matches.len()),
        ] {
            let summary = match count {
                1 => String::from("1 item"),
                _ => format!("{count} items"),
            };
            group = group.child(result_panel::render(&result_panel::Props {
                instance,
                heading,
                count: &count.to_string(),
                summary: &summary,
            }));
        }
        panels.push(group.into());
    }
    let view = inventory::render(&inventory::Props {
        q,
        route,
        panels: &panels,
        limit: &MAX_QUERY_UNITS.to_string(),
        headers: &headers,
        rows: &rows,
        summary: &summary,
        paginated: last_page > 1,
        page_status: &page_status,
        controls: &controls,
    });
    let metadata = DocumentMetadata::with_language(
        "Equipment inventory · Yetlet SFC",
        LanguageTag::new("en").unwrap(),
    );
    Ok(Page::with_metadata(metadata, view).stylesheet(format!("/assets/{}", inventory::STYLE.0)))
}

fn app() -> Router {
    app_with_assets(&Path::new(env!("CARGO_MANIFEST_DIR")).join("dist"))
}

fn app_with_assets(root: &Path) -> Router {
    let (wasm_base, wasm_assets) =
        match assets::bundle(root, "wasm", &["loader.js", "widget.js", "widget_bg.wasm"]) {
            Some((base, router)) => (Some(base), router),
            None => (None, Router::new()),
        };
    let (vue_base, vue_assets) =
        match assets::bundle(root, "vue", &["loader.js", "widget.js", "widget.css"]) {
            Some((base, router)) => (Some(base), router),
            None => (None, Router::new()),
        };
    let (name, contents) = inventory::STYLE;
    App::new()
        .get("/", home)
        .get("/wasm", move |Query(query): Query<TableQuery>| async move {
            let mut page = render_inventory(query, "/wasm")?;
            if let Some(base) = wasm_base {
                let csp = DEFAULT_CSP
                    .replace("script-src 'self'", "script-src 'self' 'wasm-unsafe-eval'");
                page = page
                    .deferred_script(format!("{base}/loader.js"))
                    .with_csp(csp.parse().expect("static CSP"));
            }
            Ok::<_, (StatusCode, &'static str)>(page)
        })
        .get("/vue", move |Query(query): Query<TableQuery>| async move {
            let mut page = render_inventory(query, "/vue")?;
            if let Some(base) = vue_base {
                page = page
                    .stylesheet(format!("{base}/widget.css"))
                    .deferred_script(format!("{base}/loader.js"));
            }
            Ok::<_, (StatusCode, &'static str)>(page)
        })
        .get(&format!("/assets/{name}"), move || async move {
            (
                [
                    (header::CONTENT_TYPE, "text/css; charset=utf-8"),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                ],
                contents,
            )
        })
        .into_router()
        .merge(wasm_assets)
        .merge(vue_assets)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = match std::env::var("YETLET_SFC_TABLE_PORT") {
        Ok(port) => port.parse()?,
        Err(std::env::VarError::NotPresent) => 3013,
        Err(error) => return Err(error.into()),
    };
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    println!(
        "Yetlet SFC Paged Table at http://{}/",
        listener.local_addr()?
    );
    axum::serve(listener, app()).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;

    use super::*;

    async fn get(uri: &str) -> Response {
        app()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn read(uri: &str) -> String {
        let response = get(uri).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_SECURITY_POLICY],
            DEFAULT_CSP
        );
        let body = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn missing_build_keeps_scoped_native_navigation_and_default_policy() {
        // A source file cannot contain an asset manifest.
        for route in ["/wasm", "/vue"] {
            let response = app_with_assets(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("Cargo.toml")
                    .as_path(),
            )
            .oneshot(
                Request::get(format!("{route}?q=camera&page=2"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                response.headers()[header::CONTENT_SECURITY_POLICY],
                DEFAULT_CSP
            );
            let bytes = to_bytes(response.into_body(), 16 * 1024).await.unwrap();
            let html = std::str::from_utf8(&bytes).unwrap();
            assert!(html.contains(&format!("action=\"{route}\"")));
            assert!(html.contains("id=\"page-review\" data-version=\"1\" data-count=\"3\""));
            assert!(html.contains("id=\"results-review\" data-version=\"1\" data-count=\"7\""));
            assert!(!html.contains("<script"));
        }
        let plain = read("/?q=camera").await;
        assert!(!plain.contains("id=\"page-review\"") && !plain.contains("<script"));
    }

    #[tokio::test]
    async fn filters_before_paging_and_preserves_search_in_pager() {
        let first = read("/?q=cAMera&page=0").await;
        let second = read("/?q=cAMera&page=99").await;
        assert!(first.contains("Page 1 of 2"));
        assert!(second.contains("Page 2 of 2"));
        assert!(first.contains("<thead><tr><th scope=\"col\">Item</th>"));
        assert!(first.contains("<tbody><tr><th scope=\"row\">Action camera</th>"));
        assert!(first.contains("Instant camera") && !first.contains("Audio recorder"));
        assert!(!second.contains("Instant camera") && second.contains("Mirrorless camera"));
        assert!(second.contains("<input type=\"hidden\" name=\"q\" value=\"cAMera\">"));
        assert!(second.contains("<button type=\"submit\" name=\"page\" value=\"1\">Previous page"));
        let reset = read("/").await;
        assert!(reset.contains("Audio recorder") && reset.contains("Page 1 of 3"));
    }

    #[tokio::test]
    async fn handles_empty_results_and_keeps_search_bounded_and_escaped() {
        let empty = read("/?q=%3C%22%26&page=5").await;
        assert!(empty.contains("No matching equipment."));
        assert!(empty.contains("<tbody></tbody>"));
        assert!(empty.contains("value=\"&lt;&quot;&amp;\""));
        assert!(!empty.contains("Next page"));
        let oversized = format!("/?q={}", "a".repeat(MAX_QUERY_UNITS + 1));
        assert_eq!(get(&oversized).await.status(), StatusCode::BAD_REQUEST);
    }
}
