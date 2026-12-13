"""Make a portable server archive from the validated platform staging area."""
import hashlib
import json
import os
from pathlib import Path
import sys
import tarfile


def package(stage, product):
    manifest = json.loads((stage / "manifest.json").read_text(encoding="utf8"))
    version = manifest["version"]
    if os.getenv("GITHUB_REF_TYPE") == "tag" and os.getenv("GITHUB_REF_NAME") != "v" + version:
        raise ValueError("Release tag does not match Core")
    files = {manifest["file"]: manifest["sha256"], "LICENSES.txt": manifest["licenseSha256"]}
    metadata = ["manifest.json"]
    if product == "zed-one-hdl":
        report = json.loads((stage / "servers.json").read_text(encoding="utf8"))
        if any(report[key] != value for key, value in manifest.items()):
            raise ValueError("Server report and manifest differ")
        files[report["bsv"]["file"]] = report["bsv"]["sha256"]
        metadata.append("servers.json")
    elif product != "one-hdl-core":
        raise ValueError("Unknown server distribution")
    archive = stage.parent / f"{product}-{version}-{manifest['host']}.tar.gz"
    with tarfile.open(archive, "w:gz") as out:
        for name in [*files, *metadata]:
            source = stage / name
            if Path(name).name != name or source.is_symlink() or not source.is_file():
                raise ValueError(f"Invalid archive member {name}")
            if name in files and hashlib.sha256(source.read_bytes()).hexdigest() != files[name]:
                raise ValueError(f"Digest mismatch for {name}")
            entry = out.gettarinfo(str(source), arcname=name)
            entry.mode = 0o755 if name.startswith(("one-hdl-lsp", "bsv-lsp")) else 0o644
            entry.uid = entry.gid = entry.mtime = 0
            entry.uname = entry.gname = ""
            with source.open("rb") as stream:
                out.addfile(entry, stream)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_suffix(".gz.sha256").write_bytes(f"{digest}  {archive.name}\n".encode())
    print(archive.name, digest)


if __name__ == "__main__":
    package(Path(sys.argv[1]), sys.argv[2])
