fn main() -> std::io::Result<()> {
    yetlet::sfc::compile(
        &[
            ("inventory", "src/Inventory.yetlet"),
            ("result-panel", "src/ResultPanel.yetlet"),
        ],
        std::env::var_os("OUT_DIR").expect("Cargo provides OUT_DIR"),
    )
}
