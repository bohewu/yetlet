# YT-320 — Application-owned Admin UI design

**Status:** Independent design and implementation reviews passed for the
private Board helper. The original proposal and acceptance plan follow.

## Scope and consumer evidence

[YT-320](BACKLOG.md) evaluates reusable accessible UI patterns in existing
applications. The Admin dashboard composes the Lab Operations Board router and
options through `application` and `board_options` in its
[main module](../examples/admin-dashboard/src/main.rs). Admin therefore benefits
from Board view changes through composition. Independent demand is evaluated using
the SFC and forms-validation examples as well as the two Board views.

| Pattern | Existing consumers and shared structure | Design decision |
| --- | --- | --- |
| Forms | Board `edit` and `listing` use `field` for associated labels and controls. SFC Todo `TodoForm` and `TodoItem` use labeled native POST forms. The stateless forms-validation `form_view` uses POST and server validation. | Keep method, action, fields, submit/reset controls, CSRF, and expected version at the caller. The samples have different submission and security contracts. |
| Lists | SFC Todo `page` composes `TodoItem` views into the named `TodoList` `ul` slot and chooses a separate empty message. Each `li` includes native item actions and a completed label. The View guide uses ordinary Rust list composition. | Existing `children` and typed view slots cover this demand. Todo owns the item identity, actions, completion state and empty state. |
| Tables | Board `listing` and `detail` both render a caption, `thead` with scoped column headers, `tbody` with scoped row headers, and a focusable named scrolling region. The independent SFC Paged Table uses the same semantic structure with different styling and naming. | Extract the duplicated Board scaffold first. Table contents and empty states differ between applications. |
| Pagination | Board `listing` emits a named navigation region with Previous/Next links using `ListQuery::url` and 50 items per page. SFC Paged Table emits a named navigation region around native GET buttons and a hidden `q`, clamps the page and filters before paging. | Retain application-specific bounds, query encoding, previous/next availability and control type. A shared pagination algorithm or widget would need more common behavior. |
| Search | Board uses labeled case-sensitive title search, status, sort and preserved live state. SFC Paged Table has a labeled GET search within `search`, a clear link and case-insensitive matching across item, category and location. | Native forms already express the shared interaction. Search vocabulary, limits, matching and navigation remain application concerns. |
| Dialogs | `todo-ui` has a native `dialog` element in its controls reference with text assigning modal methods and focus to the application. The examined Board and SFC workflows provide no actual modal consumer. | Defer a reusable dialog until an interactive consumer establishes opening/closing, initial and restored focus, keyboard cancellation, confirmation policy and a usable no-JavaScript path. |
| Validation feedback | Board `field` adds conditional `aria-invalid`, `aria-describedby` and a matching error ID; `edit` adds an alert and conflict draft recovery. The independent stateless example has the same field associations with alert messages and first-invalid `autofocus`. SFC Todo retains the draft and uses a required input, error description and alert. | A field/error presentation helper is a plausible later candidate. Preserve distinct alert, focus and error-placeholder behavior and leave validation rules, failure status, authorization and recovery to handlers. |

Source references for these patterns:

- [Board views](../examples/lab-operations-board/src/views.rs), `field`, `edit`,
  `listing` and `detail`, and [query state](../examples/lab-operations-board/src/domain.rs),
  `ListQuery`.
- [SFC Todo form](../examples/sfc-todo/src/TodoForm.yetlet),
  [item](../examples/sfc-todo/src/TodoItem.yetlet),
  [list](../examples/sfc-todo/src/TodoList.yetlet) and
  [handler and composition](../examples/sfc-todo/src/main.rs), `page` and `add`.
- [SFC Paged Table template](../examples/sfc-paged-table/src/Inventory.yetlet) and
  [handler](../examples/sfc-paged-table/src/main.rs), `render_inventory` and
  `page_button`.
- [Independent forms-validation](../examples/forms-validation/src/lib.rs),
  `field`, `form_view`, `validate` and `submit`.
- [Native dialog reference](../examples/todo-ui/src/controls/content.rs) and
  [View and SFC composition guide](VIEW-COMPONENTS.md).

## First bounded component

Select a private function in `examples/lab-operations-board/src/views.rs` to
build the repeated table scaffold used by `listing` and `detail`. These are two
actual callsites with different data, headings, captions and classes. The SFC
Paged Table corroborates the structural pattern independently through its
`headers` and `rows` typed view slots. It names its focusable region with
`aria-labelledby="inventory-caption"` and retains an empty table with an
external results summary. Board uses explicit `aria-label` and a separate empty
listing branch. These differences support keeping the first extraction local.

The helper takes the region label, table class, caption text, ordered column
heading labels and caller-built row Views. It returns the wrapper as an owned
View or Element. The helper builds the existing structure in the existing order
using the View API:

- `div` with `class="table-responsive"`, `tabindex="0"`, `role="region"` and
  the supplied `aria-label`.
- Its `table` with the supplied class, followed by its children in order:
  `caption`, `thead` containing one `tr` with each `th scope="col"`, and `tbody`
  containing the supplied rows in order.

Each caller continues to construct its rows, including the leading `th
scope="row"` and subsequent `td` cells, using its original values, links and
order. The helper has no application data or request context. Keep existing
text and attribute constructors, attribute order and values, and stylesheet
selectors intact. The exact callsite-specific contract is:

| Detail | Work item listing | Work item history |
| --- | --- | --- |
| Region name | `Work items table; scroll horizontally for more columns` | `History table; scroll horizontally for more columns` |
| Table class | `table board-records align-middle` | `table` |
| Caption | `Project {project} — {matching} matching items; 50 per page.` | `Most recent 100 changes, committed with the work record.` |
| Ordered headings | Work item, Status, Priority, Assignee, Version | Version, Actor, Action, Title at change, Status, Unix seconds |
| Leading row header | Work item title link to its existing detail URL | Version text |
| Remaining cells | Status, priority, assignee (or `Unassigned`), version | Actor, action, title, status, timestamp |
| Empty state | Existing `No work items match this page and filter. Change the filters or create the first item.` paragraph replaces table | Existing History heading and table with empty `tbody` |

Preserve the listing position after the filter form and conditional New work item
link and before the page navigation. Preserve the detail table immediately after
its History heading, with the existing detail fields and conditional Edit work
item link preceding it. Keep native search, pagination, optional live status,
edit forms, state handling and authorization at their existing owners. The
handlers, `ListQuery::url`, database limits, project isolation, CSRF, optimistic
version handling and conflict recovery stay outside the extraction.

## Rendering and ownership boundaries

The existing [View API](../crates/yetlet/src/view/mod.rs) owns text and attribute
values, uses static tag/attribute names and appends attributes. Build each
attribute once and pass unescaped display values through the existing text and
attribute constructors. The [HTML renderer](../crates/yetlet/src/html/mod.rs)
provides escaping and rejects duplicate attributes, forbidden inline handlers
and style, unsafe URL schemes and nested forms. Continue rendering through the
existing [Web Page](../crates/yetlet/src/web/mod.rs) and strict CSP response
path. The semantic table, focusable scroll region, project links and GET/POST
navigation remain available with JavaScript and Wasm disabled.

Ordinary Rust composition meets the demonstrated demand. Keep this source-only
application helper private and use the existing dependencies, features, assets
and `View`/`Element` interfaces. Browser and hydration code remain isolated from
this server-side helper, and the application continues to own all authorization
and server data. This scope follows [ADR 0005](adr/0005-opt-in-capability-modules.md),
[ADR 0006](adr/0006-handler-first-mvc-optional.md) and the feature-first direction
of [ADR 0014](adr/0014-layered-host-resource-lifecycle.md).

## Acceptance and review gates

Independent design review must approve the demonstrated reuse and bounded
contract before implementation. If the reviewer selects a different candidate
or finds insufficient reuse, stop for the orchestrator's decision.

After approval, the implementation must satisfy the following focused checks.

- Both Board callsites use the private helper. Compare rendered native responses
  for the exact child order, scope attributes, captions, region names, classes,
  row order, link targets, escaped text and empty-state behavior above. Preserve
  the distinct row content and application workflows.
- Add focused assertions for both callsites to the existing
  [Board tests](../examples/lab-operations-board/src/tests.rs). Retain existing
  regression coverage such as `pagination_filter_sort_and_project_snapshot_use_real_records`
  and `persisted_text_history_and_conflict_keep_safe_drafts`, including application
  authorization and strict CSP header assertions in the suite. Run
  `cargo test --locked --offline -p yetlet-lab-operations-board --all-targets`
  and scoped compile, formatting and Clippy checks through the existing repo
  commands and policies.
- Use actual supported Chrome with JavaScript disabled against both populated
  Board tables. Inspect semantic DOM structure, captions, column/row scopes,
  accessible region names, focusability and visible keyboard focus. Check narrow
  scrolling, native filters and pagination, the empty listing and navigation to
  item history using ordinary links. Exercise the existing native form workflow.
  Record the platform, browser version, tested source identity, actions, strict
  CSP response header and observed browser CSP diagnostics. Keep the CSP header,
  observed execution and any deliberate negative enforcement tests as separate
  evidence. Report any unperformed or unsupported gate accurately.
- Run `cargo xtask check docs` or reuse an applicable unchanged-source receipt
  under the repository's ignored-evidence policy. Preserve the actual result
  and validate the touched files. Record scoped native and Chrome outcomes,
  limitations and task-owned runtime cleanup for independent final review.

The design selects one component. Additional components, any public SDK API or
feature, a general Admin framework and cross-application migration require
separate consumer evidence and approval.

## Source checkpoint

At `e95d61f` the [Board views](../examples/lab-operations-board/src/views.rs)
use `responsive_table` for listing and history. All 22 native tests passed.
On Ubuntu 26.04.1 x86_64 with Chrome 159.0.8154.112 and JavaScript disabled,
the Board checkout (`1.0.0-rc.9`) passed login, creation, filtering, pagination
over 51 records and history navigation. Both tables had scoped headers, named
focusable regions, visible focus and horizontal scrolling at narrow widths.
Ten documents carried strict CSP, with no security diagnostics observed.
The run omitted deliberate negative CSP probes. This evidence covers the
original Board source and browser environment only.
