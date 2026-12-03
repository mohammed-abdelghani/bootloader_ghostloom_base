#!/usr/bin/env python3
"""sbom.py — minimal CycloneDX-1.5 SBOM from `cargo metadata` (P5-06).

Emits JSON on stdout: one component per workspace crate + every resolved
dependency, with name/version/purl/licenses where cargo reports them.
"""
import json, subprocess, sys

def main():
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1"], text=True))
    comps = []
    for p in meta["packages"]:
        lic = (p.get("license") or "").split(" OR ")[0].split("/")[0].strip() or None
        comp = {
            "type": "library",
            "name": p["name"],
            "version": p["version"],
            "purl": f"pkg:cargo/{p['name']}@{p['version']}",
        }
        if lic:
            comp["licenses"] = [{"license": {"name": lic}}]
        if p.get("source") is None:
            comp["scope"] = "required"
            comp["properties"] = [{"name": "ghostloom:workspace", "value": "true"}]
        comps.append(comp)
    comps.sort(key=lambda c: (c["name"], c["version"]))
    doc = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {"component": {"type": "application", "name": "ghostloom", "version": "0.1.0"}},
        "components": comps,
    }
    json.dump(doc, sys.stdout, indent=1)
    sys.stdout.write("\n")

if __name__ == "__main__":
    main()
