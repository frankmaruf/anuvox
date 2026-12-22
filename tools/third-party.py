#!/usr/bin/env python3
"""Writes the licences of the Rust libraries that are compiled into Anuvox's programs, for a
package that is given to others.
usage: third-party.py <target triple> <Cargo.toml> <package>... > THIRD-PARTY.txt"""
import collections, json, os, subprocess, sys

target, manifest, roots = sys.argv[1], sys.argv[2], sys.argv[3:]
def cargo(*args):
    return subprocess.run(["cargo", *args, "--locked", "--manifest-path", manifest], check=True, stdout=subprocess.PIPE, text=True).stdout

meta = json.loads(cargo("metadata", "--format-version", "1"))
packages = {(p["name"], p["version"]): p for p in meta["packages"]}
own = {p for p, about in packages.items() if about["id"] in meta["workspace_members"]}
# What is linked in for this target with the features in use; not what only builds or tests it.
tree = cargo("tree", "--target", target, "--edges", "normal", "--prefix", "none", "--format", "{p}", *[a for r in roots for a in ("--package", r)])
used = {(words[0], words[1].removeprefix("v")) for words in map(str.split, tree.splitlines()) if words} - own
if not used:
    sys.exit("no libraries found")

texts, bare = collections.defaultdict(list), []
for i in sorted(used):
    p = packages[i]
    folder = os.path.dirname(p["manifest_path"])
    found = []
    for at, _, files in os.walk(folder):
        if os.path.relpath(at, folder) in (".", "LICENSES"):
            found += [os.path.join(at, f) for f in files if at.endswith("LICENSES") or f.lower().startswith(("licen", "copying", "copyright", "notice", "unlicense"))]
    name = f'{p["name"]} {p["version"]} ({p["license"] or "see its text"})'
    print(f'{name}  {p["repository"] or ""}')
    for f in sorted(found):
        texts[open(f, encoding="utf-8", errors="replace").read().strip()].append(name)
    if not found:
        bare.append(f'{name}, by {", ".join(p["authors"]) or "its authors"}')
line = "\n" + "=" * 78 + "\n"
if bare:
    print(line + "These come without a licence text of their own; the usual texts of the licences named are below:\n" + "\n".join(bare))
for text, names in texts.items():
    print(line + "\n".join(names) + "\n" + "-" * 78 + "\n" + text)
