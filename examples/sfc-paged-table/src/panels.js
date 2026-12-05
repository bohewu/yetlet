// The server registers these siblings only after validating the build's digest.
(() => {
  const moduleUrl = new URL("widget.js", document.currentScript.src);
  let modulePromise;
  function loadWidget() {
    modulePromise ??= import(moduleUrl).then(async (widget) => {
      if (widget.default) await widget.default();
      return widget;
    }).catch((error) => {
      modulePromise = undefined;
      throw error;
    });
    return modulePromise;
  }

  for (const [id, limit] of [["page-review", 4], ["results-review", 12]]) {
    const panel = document.getElementById(id);
    if (!panel) continue;
    const toggle = panel.querySelector(".toggle-review");
    const target = panel.querySelector(".review-target");
    const status = panel.querySelector(".review-status");
    let generation = 0;
    let open = false;
    let handle;

    function close() {
      ++generation;
      open = false;
      handle?.dispose();
      handle = undefined;
      target.replaceChildren();
      toggle.textContent = "Open tracker";
      toggle.setAttribute("aria-expanded", "false");
      status.textContent = "";
    }

    toggle.hidden = false;
    toggle.setAttribute("aria-expanded", "false");
    toggle.addEventListener("click", async () => {
      if (open) {
        close();
        return;
      }
      const current = ++generation;
      const ownsTarget = () => current === generation && document.getElementById(id) === panel
        && panel.querySelector(".review-target") === target;
      open = true;
      toggle.textContent = "Close tracker";
      toggle.setAttribute("aria-expanded", "true");
      status.textContent = "Opening tracker…";
      try {
        const readCount = () => {
          const raw = panel.dataset.count;
          if (panel.dataset.version !== "1" || !/^(0|[1-9][0-9]?)$/.test(raw)
              || Number(raw) > limit) throw new Error("Invalid tracker state");
          return Number(raw);
        };
        readCount();
        const widget = await loadWidget();
        if (!ownsTarget()) return;
        handle = widget.mount(target, readCount());
        status.textContent = "";
      } catch {
        if (!ownsTarget()) return;
        close();
        status.textContent = "Tracker unavailable. The inventory is still available.";
      }
    });
    window.addEventListener("pagehide", close);
  }
})();
