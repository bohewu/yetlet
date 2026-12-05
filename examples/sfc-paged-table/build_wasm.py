"""Build the sample's release Wasm widget and publish its versioned local assets."""
import json
import subprocess
import tempfile
from pathlib import Path

from bundle import SAMPLE, write_bundle


def main():
    package = "yetlet-sfc-review-island"
    target = "wasm32-unknown-unknown"
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", package, "--target", target],
        cwd=SAMPLE, check=True,
    )
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"], cwd=SAMPLE
    )
    binary = Path(json.loads(metadata)["target_directory"]) / target / "release" / "yetlet_sfc_review_island.wasm"
    with tempfile.TemporaryDirectory() as temporary:
        subprocess.run(
            ["wasm-bindgen", "--target", "web", "--no-typescript", "--out-dir", temporary,
             "--out-name", "widget", binary], check=True,
        )
        output = Path(temporary)
        write_bundle("wasm", [output / "widget.js", output / "widget_bg.wasm"])


if __name__ == "__main__":
    main()
