"""Build the host server and stage its executable, dependency notices and metadata."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

root = Path(__file__).resolve().parents[1]


def run(*args):
    return subprocess.check_output(args, cwd=root, text=True)


def main(output):
    host = next(line.split(": ")[1] for line in run("rustc", "-vV").splitlines()
                if line.startswith("host: "))
    if sys.platform == "darwin":
        # Use the platform strip tool on the staged executable.
        os.environ["CARGO_PROFILE_RELEASE_STRIP"] = "none"
    run("cargo", "build", "--locked", "--release", "--bin", "one-hdl-lsp")
    data = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1",
                          "--filter-platform", host))
    packages = data["packages"]
    dirs = {p["name"]: Path(p["manifest_path"]).parent for p in packages}
    notices = [(root / "LICENSE").read_text(encoding="utf-8")]
    notices.append("Vivado 2024.2 command and option names (Gladtbam/vivado-completion)\n" +
                   (root / "crates/hdl-tcl/data/LICENSE.Gladtbam-MIT").read_text(encoding="utf-8"))
    # The Rust runtime and proc-macro crates omit license files in their crates.io archives.
    siblings = {"tree-sitter": "tree-sitter-language", "tower-lsp-macros": "tower-lsp"}
    for p in sorted(packages, key=lambda x: (x["name"], x["version"])):
        name = p["name"]
        if not p["source"]:
            continue
        folder = dirs[siblings[name]] if name in siblings else Path(p["manifest_path"]).parent
        legal = [f for f in sorted(folder.iterdir()) if f.is_file()
                 and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE"))]
        if not legal:
            raise SystemExit(f"Missing notices for {name}")
        notices.append(f"{name} {p['version']} ({p['license']})")
        notices.extend(f.read_text(encoding="utf-8") for f in legal)
    output.mkdir(parents=True, exist_ok=True)
    filename = "one-hdl-lsp" + (".exe" if sys.platform == "win32" else "")
    binary = output / filename
    shutil.copy2(Path(data["target_directory"]) / "release" / filename, binary)
    if sys.platform == "darwin":
        run("strip", "-x", str(binary))
    version = next(p["version"] for p in packages if p["name"] == "hdl-lsp")
    assert run(str(binary), "--version").strip() == f"one-hdl-lsp {version}"
    (output / "LICENSES.txt").write_text("\n\n".join(notices), encoding="utf-8")
    metadata = {"version": version, "host": host, "file": filename,
                "sha256": hashlib.sha256(binary.read_bytes()).hexdigest()}
    capabilities = json.loads(run(str(binary), "--capabilities"))
    if capabilities.get("version") != version or any(capabilities.get("experimental", {}).get(k) != 1
          for k in ("OneHDLProject", "OneHDLStructure")):
        raise RuntimeError("Core protocol probe failed")
    metadata.update(licenseSha256=hashlib.sha256((output / "LICENSES.txt").read_bytes()).hexdigest(),
                    capabilities=capabilities)
    (output / "manifest.json").write_text(json.dumps(metadata, indent=2)+"\n", encoding="utf-8")
    print(metadata)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
