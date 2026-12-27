use super::{Counts, Item, Listing};
use crate::web::prelude::*;

pub(super) const CSS: &str = include_str!("dashboard.css");

pub(super) fn stylesheet_path(request_path: &str) -> Option<String> {
    let path = format!("{}/dashboard.css", request_path.trim_end_matches('/'));
    crate::web::valid_asset_path(&path).then_some(path)
}

fn text(tag: &'static str, value: impl Into<String>) -> Element {
    Element::new(tag).child(View::text(value))
}

fn overview(counts: Counts) -> Element {
    let metrics = [
        ("pending", "Pending", Some(counts.pending)),
        ("claimed", "Claimed", Some(counts.claimed)),
        ("waiting", "Waiting", counts.waiting),
        ("succeeded", "Succeeded", Some(counts.succeeded)),
        ("failed", "Failed", Some(counts.failed)),
        ("exhausted", "Exhausted", counts.exhausted),
    ];
    Element::new("dl").children(metrics.into_iter().filter_map(|(state, label, count)| {
        let mut value = text("dd", count?.to_string());
        if state == "exhausted" {
            value = value.child(text("small", "of failed jobs"));
        }
        Some(
            Element::new("div")
                .attribute("class", state)
                .child(text("dt", label))
                .child(value)
                .into(),
        )
    }))
}

// Stacked rows retain their table roles. Screen readers already have
// associated column headers and can skip the repeated visual labels.
fn cell(label: &str) -> Element {
    Element::new("td").attribute("role", "cell").child(
        text("span", label)
            .attribute("class", "field")
            .attribute("hidden", "")
            .attribute("aria-hidden", "true"),
    )
}

fn retry_time(ms: i64) -> Element {
    match jiff::Timestamp::from_millisecond(ms) {
        Ok(utc) => cell("Next retry (UTC)").child(
            text("time", utc.strftime("%F %T%.f").to_string())
                .attribute("datetime", utc.to_string()),
        ),
        Err(_) => cell("Next retry (UTC)").child(View::text(format!("{ms} ms since Unix epoch"))),
    }
}

fn row(job: Item) -> View {
    let label = match job.state.as_str() {
        "pending" => "Pending",
        "claimed" => "Claimed",
        "waiting" => "Waiting",
        "succeeded" => "Succeeded",
        "failed" => "Failed",
        _ => "Unknown",
    };
    let mut line = Element::new("tr")
        .attribute("role", "row")
        .child(cell("Job ID").child(View::text(job.id)))
        .child(cell("Kind").child(View::text(job.kind)))
        .child(cell("Status").child(text("span", label).attribute("class", job.state)));
    if let Some(retry) = job.retry {
        let mut attempts = cell("Attempts").child(View::text(format!(
            "{} / {}",
            retry.attempts, retry.max_attempts
        )));
        if retry.exhausted {
            attempts = attempts.child(text("span", "Exhausted").attribute("class", "exhausted"));
        }
        line = line
            .child(attempts)
            .child(retry.next_retry_at_ms.map_or_else(
                || cell("Next retry (UTC)").child(View::text("—")),
                retry_time,
            ));
    }
    line.into()
}

pub(super) fn render(
    counts: Counts,
    listing: Listing,
    limit: usize,
    retry_enabled: bool,
    stylesheet: Option<String>,
    has_previous: bool,
) -> Page {
    let header = Element::new("header")
        .child(text("strong", "Yetlet"))
        .child(text("span", "Jobs Dashboard"))
        .child(text("small", "Read-only"));
    let mut panel =
        Element::new("section").child(Element::new("h2").child(View::text("Jobs by ID")).child(
            text("small", format!("{} on this page", listing.jobs.len())),
        ));
    if listing.jobs.is_empty() {
        panel = panel.child(text("p", "No jobs on this page."));
    } else {
        let mut headings = vec!["Job ID", "Kind", "Status"];
        if retry_enabled {
            headings.extend(["Attempts", "Next retry (UTC)"]);
        }
        let columns = headings.into_iter().map(|label| {
            text("th", label)
                .attribute("role", "columnheader")
                .attribute("scope", "col")
                .into()
        });
        panel = panel.child(
            Element::new("table")
                .attribute("role", "table")
                .child(text("caption", "Jobs by ID"))
                .child(
                    Element::new("thead").attribute("role", "rowgroup").child(
                        Element::new("tr")
                            .attribute("role", "row")
                            .children(columns),
                    ),
                )
                .child(
                    Element::new("tbody")
                        .attribute("role", "rowgroup")
                        .children(listing.jobs.into_iter().map(row)),
                ),
        );
    }
    if has_previous || listing.next_after.is_some() {
        let mut pages = Element::new("nav").attribute("aria-label", "Job pages");
        if has_previous {
            pages =
                pages.child(text("a", "First page").attribute("href", format!("?limit={limit}")));
        }
        if let Some(id) = listing.next_after {
            pages = pages.child(
                text("a", "Next page")
                    .attribute("rel", "next")
                    .attribute("href", format!("?after={id}&limit={limit}")),
            );
        }
        panel = panel.child(pages);
    }
    let main = Element::new("main")
        .child(text("h1", "Job overview"))
        .child(overview(counts))
        .child(panel);
    let page = Page::with_metadata(
        DocumentMetadata::with_language("Jobs", LanguageTag::new("en").expect("valid language")),
        Element::new("div").child(header).child(main),
    );
    match stylesheet {
        Some(path) => page.stylesheet(path),
        None => page,
    }
}
