(() => {
    const controls = document.getElementById("dashboard-refresh");
    if (!controls) return;

    const interval = controls.querySelector("select");
    const message = controls.querySelector('[role="status"]');
    const checked = controls.querySelector("time");
    const timeFormat = new Intl.DateTimeFormat(document.documentElement.lang, {
        timeStyle: "medium",
    });
    const preference = "yetlet-jobs-refresh:" + location.pathname.replace(/\/$/, "");
    const refreshTargetIds = ["dashboard-counts", "dashboard-jobs", "dashboard-page-count"];
    let timer;
    let pending = false;

    async function refresh() {
        if (document.hidden || pending) return;
        const scheduled = timer;
        pending = true;
        try {
            const response = await fetch(location.href, {
                cache: "no-store",
                mode: "same-origin",
                redirect: "manual",
                signal: AbortSignal.timeout(10_000),
            });
            if (scheduled !== timer || document.hidden) return;
            if ([401, 403].includes(response.status) || response.type === "opaqueredirect") {
                clearInterval(timer);
                timer = undefined;
                interval.value = "0";
                for (const id of refreshTargetIds) {
                    document.getElementById(id)?.replaceChildren();
                }
                message.textContent = message.dataset.accessChanged;
                return;
            }
            if (!response.ok || !response.headers.get("content-type")?.startsWith("text/html")) {
                throw new Error("Dashboard HTML unavailable");
            }
            const html = await response.text();
            if (scheduled !== timer || document.hidden) return;

            // Reuse the server-rendered rows and links and keep the search form
            // in place, including any draft and keyboard focus.
            const next = new DOMParser().parseFromString(html, "text/html");
            const updates = refreshTargetIds.map(id => [document.getElementById(id), next.getElementById(id)]);
            if (updates.some(([current, fresh]) => !current || !fresh)) {
                throw new Error("Dashboard HTML incomplete");
            }
            const focus = document.activeElement;
            for (const [current, fresh] of updates) {
                if (current.isEqualNode(fresh)) continue;
                const restoreFocus = current.contains(focus);
                current.replaceWith(fresh);
                if (restoreFocus) {
                    // The next-page cursor can change as jobs enter or leave the list.
                    const links = Array.from(fresh.querySelectorAll("a"));
                    const match = links.find(link =>
                        focus.rel === "next" ? link.rel === "next" : link.href === focus.href
                    );
                    (match ?? links[0] ?? document.getElementById("job-id")).focus();
                }
            }
            const now = new Date();
            checked.dateTime = now.toISOString();
            checked.textContent = checked.dataset.checkedLabel + " " + timeFormat.format(now);
            message.textContent = "";
        } catch {
            if (scheduled === timer && !document.hidden) {
                message.textContent = message.dataset.unavailable;
            }
        } finally {
            pending = false;
        }
    }

    function schedule() {
        clearInterval(timer);
        const seconds = Number(interval.value);
        timer = seconds > 0 ? setInterval(refresh, seconds * 1000) : undefined;
    }

    try {
        const saved = sessionStorage.getItem(preference);
        if (Array.from(interval.options).some(option => option.value === saved)) {
            interval.value = saved;
        }
    } catch {
        // Still allow the current page to refresh when storage is unavailable.
    }
    interval.addEventListener("change", () => {
        try {
            sessionStorage.setItem(preference, interval.value);
        } catch {
            // The interval still applies for this page.
        }
        message.textContent = "";
        schedule();
    });
    controls.hidden = false;
    schedule();
})();
