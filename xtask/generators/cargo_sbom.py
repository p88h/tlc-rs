#!/usr/bin/env python3
import json
import subprocess
import sys


def main(manifest_dir, output):
    raw = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=manifest_dir,
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    meta = json.loads(raw)
    members = set(meta["workspace_members"])
    components = []
    for pkg in meta["packages"]:
        if pkg["id"] in members or pkg.get("source") is None:
            continue
        components.append(
            {
                "type": "library",
                "name": pkg["name"],
                "version": pkg["version"],
                "purl": f"pkg:cargo/{pkg['name']}@{pkg['version']}",
                "licenses": [{"expression": pkg["license"]}] if pkg.get("license") else [],
            }
        )
    components.sort(key=lambda c: (c["name"], c["version"]))
    document = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "components": components,
    }
    with open(output, "w") as handle:
        json.dump(document, handle, indent=1)
    print(f"{len(components)} external crates written to {output}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("usage: cargo_sbom.py <manifest_dir> <output.cdx.json>")
    main(sys.argv[1], sys.argv[2])
