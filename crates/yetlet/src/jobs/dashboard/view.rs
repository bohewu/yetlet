use super::{Counts, Item, Listing, Pagination, StatusFilter};
use crate::web::prelude::*;

pub(super) const CSS: &str = include_str!("dashboard.css");

pub(super) fn stylesheet_path(request_path: &str) -> Option<String> {
    let path = format!("{}/dashboard.css", request_path.trim_end_matches('/'));
    crate::web::valid_asset_path(&path).then_some(path)
}

fn text(tag: &'static str, value: impl Into<String>) -> Element {
    Element::new(tag).child(View::text(value))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub(super) enum Locale {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-TW", alias = "zh-tw")]
    ZhTw,
}

impl Locale {
    fn pick(self, en: &'static str, zh: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::ZhTw => zh,
        }
    }

    fn tag(self) -> &'static str {
        self.pick("en", "zh-TW")
    }

    fn status(self, state: &str) -> &'static str {
        match state {
            "pending" => self.pick("Pending", "待處理"),
            "claimed" => self.pick("Claimed", "已領取"),
            "waiting" => self.pick("Waiting", "等待重試"),
            "succeeded" => self.pick("Succeeded", "已成功"),
            "failed" => self.pick("Failed", "已失敗"),
            "exhausted" => self.pick("Exhausted", "重試已耗盡"),
            _ => self.pick("Unknown", "未知"),
        }
    }
}

// Job IDs and cursors are validated URL-unreserved identifiers.
fn query(
    limit: usize,
    status: Option<StatusFilter>,
    id: Option<&str>,
    lang: Locale,
    after: Option<&str>,
) -> String {
    let mut url = match after {
        Some(cursor) => format!("?after={cursor}&limit={limit}"),
        None => format!("?limit={limit}"),
    };
    if let Some(status) = status {
        url.push_str("&status=");
        url.push_str(status.as_str());
    }
    if let Some(id) = id {
        url.push_str("&id=");
        url.push_str(id);
    }
    if lang == Locale::ZhTw {
        url.push_str("&lang=zh-TW");
    }
    url
}

fn overview(counts: Counts, page: &Pagination, lang: Locale) -> Element {
    use StatusFilter::*;
    let metrics = [
        (Pending, Some(counts.pending)),
        (Claimed, Some(counts.claimed)),
        (Waiting, counts.waiting),
        (Succeeded, Some(counts.succeeded)),
        (Failed, Some(counts.failed)),
        (Exhausted, counts.exhausted),
    ];
    Element::new("dl").children(metrics.into_iter().filter_map(|(status, count)| {
        let mut value = text("dd", count?.to_string());
        if status == Exhausted {
            value = value.child(text(
                "small",
                lang.pick("of failed jobs", "包含在已失敗工作中"),
            ));
        }
        let mut link = text("a", lang.status(status.as_str())).attribute(
            "href",
            query(page.limit(), Some(status), page.id.as_deref(), lang, None),
        );
        if page.status == Some(status) {
            link = link.attribute("aria-current", "true");
        }
        Some(
            Element::new("div")
                .attribute("class", status.as_str())
                .child(Element::new("dt").child(link))
                .child(value)
                .into(),
        )
    }))
}

fn search(page: &Pagination, lang: Locale) -> Element {
    let hidden = |name, value: String| {
        Element::new("input")
            .attribute("type", "hidden")
            .attribute("name", name)
            .attribute("value", value)
    };
    let mut form = Element::new("form")
        .attribute("method", "get")
        .attribute("role", "search")
        .child(hidden("limit", page.limit().to_string()));
    if let Some(status) = page.status {
        form = form.child(hidden("status", status.as_str().into()));
    }
    if lang == Locale::ZhTw {
        form = form.child(hidden("lang", lang.tag().into()));
    }
    form.child(text("label", lang.pick("Exact Job ID", "完整工作 ID")).attribute("for", "job-id"))
        .child(
            Element::new("input")
                .attribute("id", "job-id")
                .attribute("name", "id")
                .attribute("type", "search")
                .attribute("maxlength", "64")
                .attribute("spellcheck", "false")
                .attribute("autocapitalize", "none")
                .attribute("value", page.id.as_deref().unwrap_or_default()),
        )
        .child(text("button", lang.pick("Search", "搜尋")).attribute("type", "submit"))
        .child(
            text("a", lang.pick("Clear filters", "清除篩選"))
                .attribute("href", query(page.limit(), None, None, lang, None)),
        )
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

fn retry_time(ms: i64, lang: Locale) -> Element {
    match jiff::Timestamp::from_millisecond(ms) {
        Ok(utc) => cell(lang.pick("Next retry (UTC)", "下次重試 (UTC)")).child(
            text("time", utc.strftime("%F %T%.f").to_string())
                .attribute("datetime", utc.to_string()),
        ),
        Err(_) => {
            cell(lang.pick("Next retry (UTC)", "下次重試 (UTC)")).child(View::text(match lang {
                Locale::En => format!("{ms} ms since Unix epoch"),
                Locale::ZhTw => format!("距 Unix 紀元 {ms} 毫秒"),
            }))
        }
    }
}

fn row(job: Item, lang: Locale) -> View {
    let label = lang.status(&job.state);
    let mut line = Element::new("tr")
        .attribute("role", "row")
        .child(cell(lang.pick("Job ID", "工作 ID")).child(View::text(job.id)))
        .child(cell(lang.pick("Kind", "類型")).child(View::text(job.kind)))
        .child(
            cell(lang.pick("Status", "狀態"))
                .child(text("span", label).attribute("class", job.state)),
        );
    if let Some(retry) = job.retry {
        let mut attempts = cell(lang.pick("Attempts", "嘗試次數")).child(View::text(format!(
            "{} / {}",
            retry.attempts, retry.max_attempts
        )));
        if retry.exhausted {
            attempts = attempts
                .child(text("span", lang.status("exhausted")).attribute("class", "exhausted"));
        }
        line = line
            .child(attempts)
            .child(retry.next_retry_at_ms.map_or_else(
                || cell(lang.pick("Next retry (UTC)", "下次重試 (UTC)")).child(View::text("—")),
                |ms| retry_time(ms, lang),
            ));
    }
    line.into()
}

pub(super) fn render(
    counts: Counts,
    listing: Listing,
    retry_enabled: bool,
    stylesheet: Option<String>,
    page: &Pagination,
) -> Page {
    let lang = page.lang.unwrap_or_default();
    let other = match lang {
        Locale::En => Locale::ZhTw,
        Locale::ZhTw => Locale::En,
    };
    let url = |language, after| {
        query(
            page.limit(),
            page.status,
            page.id.as_deref(),
            language,
            after,
        )
    };
    let header = Element::new("header")
        .child(text("strong", "Yetlet"))
        .child(text("span", lang.pick("Jobs Dashboard", "工作儀表板")))
        .child(text("small", lang.pick("Read-only", "唯讀")))
        .child(
            text("a", other.pick("English", "繁體中文"))
                .attribute("lang", other.tag())
                .attribute("hreflang", other.tag())
                .attribute("href", url(other, page.after.as_deref())),
        );
    let title = lang.pick("Jobs by ID", "依 ID 排序的工作");
    let total = listing.jobs.len();
    let mut panel = Element::new("section")
        .child(Element::new("h2").child(View::text(title)).child(text(
            "small",
            match lang {
                Locale::En => format!("{total} on this page"),
                Locale::ZhTw => format!("本頁共 {total} 筆"),
            },
        )))
        .child(search(page, lang));
    if listing.jobs.is_empty() {
        let message = if page.after.is_none() && (page.status.is_some() || page.id.is_some()) {
            lang.pick("No jobs match these filters.", "沒有符合篩選條件的工作。")
        } else {
            lang.pick("No jobs on this page.", "本頁沒有工作。")
        };
        panel = panel.child(text("p", message));
    } else {
        let mut headings = vec![
            lang.pick("Job ID", "工作 ID"),
            lang.pick("Kind", "類型"),
            lang.pick("Status", "狀態"),
        ];
        if retry_enabled {
            headings.extend([
                lang.pick("Attempts", "嘗試次數"),
                lang.pick("Next retry (UTC)", "下次重試 (UTC)"),
            ]);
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
                .child(text("caption", title))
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
                        .children(listing.jobs.into_iter().map(|job| row(job, lang))),
                ),
        );
    }
    if page.after.is_some() || listing.next_after.is_some() {
        let mut pages =
            Element::new("nav").attribute("aria-label", lang.pick("Job pages", "工作分頁"));
        if page.after.is_some() {
            pages = pages.child(
                text("a", lang.pick("First page", "第一頁")).attribute("href", url(lang, None)),
            );
        }
        if let Some(id) = listing.next_after.as_deref() {
            pages = pages.child(
                text("a", lang.pick("Next page", "下一頁"))
                    .attribute("rel", "next")
                    .attribute("href", url(lang, Some(id))),
            );
        }
        panel = panel.child(pages);
    }
    let main = Element::new("main")
        .child(text("h1", lang.pick("Job overview", "工作總覽")))
        .child(overview(counts, page, lang))
        .child(panel);
    let page = Page::with_metadata(
        DocumentMetadata::with_language(
            lang.pick("Jobs", "工作"),
            LanguageTag::new(lang.tag()).expect("valid language"),
        ),
        Element::new("div").child(header).child(main),
    );
    match stylesheet {
        Some(path) => page.stylesheet(path),
        None => page,
    }
}
