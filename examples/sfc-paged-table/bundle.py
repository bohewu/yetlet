"""Version the optional assets served by the sample."""
import hashlib
import sys
import tempfile
from pathlib import Path

SAMPLE = Path(__file__).resolve().parent


def write_bundle(kind, paths):
    """Publish the shared loader and ordered widget files, then their digest."""
    files = {"loader.js": (SAMPLE / "src" / "panels.js").read_bytes()}
    for path in paths:
        files[path.name] = path.read_bytes()
    digest = hashlib.sha256()
    for contents in files.values():
        digest.update(len(contents).to_bytes(8, "big"))
        digest.update(contents)
    version = digest.hexdigest()
    root = SAMPLE / "dist" / kind
    output = root / version
    output.mkdir(parents=True, exist_ok=True)
    for name, contents in files.items():
        (output / name).write_bytes(contents)
    with tempfile.NamedTemporaryFile(dir=root, delete=False) as manifest:
        manifest.write((version + "\n").encode("ascii"))
    Path(manifest.name).replace(root / "manifest")
    print(f"{kind} assets: {output}")


if __name__ == "__main__":
    write_bundle(sys.argv[1], [Path(name) for name in sys.argv[2:]])
