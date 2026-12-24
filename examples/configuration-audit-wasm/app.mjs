const select = document.querySelector("#size");
const preview = document.querySelector("#preview");
const apply = document.querySelector("#apply");
const other = document.querySelector("#other");
const status = document.querySelector("#status");
const example = document.querySelector("#example");
const readback = document.querySelector("#readback");

const messages = {
    1: "Preview ready.",
    2: "Local preference committed.",
    3: "The preference is unchanged.",
    4: "Revision conflict. Preview again before applying.",
    5: "Select a supported font size.",
    6: "Create a preview first.",
    7: "Change could not be completed.",
};

try {
    const response = await fetch("./target/wasm32-unknown-unknown/debug/yetlet_configuration_audit_wasm.wasm");
    if (!response.ok) throw new Error("Wasm unavailable");
    const { instance } = await WebAssembly.instantiate(await response.arrayBuffer(), {});
    const wasm = instance.exports;
    const decoder = new TextDecoder();

    function refresh() {
        const ptr = wasm.readback_ptr() >>> 0;
        const length = wasm.readback_len() >>> 0;
        readback.textContent = decoder.decode(new Uint8Array(wasm.memory.buffer, ptr, length));
        example.className = `font-size-${wasm.font_size()}`;
    }

    function show(result) {
        status.textContent = messages[result] ?? "Unexpected result.";
        refresh();
    }

    function now() {
        return BigInt(Math.floor(Date.now() / 1000));
    }

    preview.addEventListener("click", () => {
        const result = wasm.preview(Number(select.value));
        apply.disabled = result !== 1;
        show(result);
    });
    apply.addEventListener("click", () => {
        const result = wasm.apply(now());
        apply.disabled = true;
        show(result);
    });
    other.addEventListener("click", () => show(wasm.other_edit(now())));
    select.addEventListener("change", () => {
        // An edited choice requires an explicit new preview before approval.
        apply.disabled = true;
        status.textContent = "Preview the selected size before applying.";
    });
    preview.disabled = false;
    other.disabled = false;
    status.textContent = "Ready.";
    refresh();
} catch {
    status.textContent = "Wasm could not be loaded. Build the sample and serve its directory.";
}
