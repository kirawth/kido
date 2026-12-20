"""Lists what changed between two versions of Discord's API spec, as Markdown.

Usage: python spec/compare.py spec/openapi.json new.json
Prints nothing if nothing changed.
"""

import json
import sys


def load(path):
    with open(path, encoding="utf8") as file:
        spec = json.load(file)
    operations = {
        f"{method.upper()} {path}": operation
        for path, methods in spec["paths"].items()
        for method, operation in methods.items()
        if method in ("get", "post", "put", "patch", "delete")
    }
    return {"Operations": operations, "Schemas": spec["components"]["schemas"]}


def main():
    old, new = load(sys.argv[1]), load(sys.argv[2])
    for kind in old:
        before, after = old[kind], new[kind]
        for title, names in {
            "added": after.keys() - before.keys(),
            "removed": before.keys() - after.keys(),
            "changed": {name for name in before.keys() & after.keys() if before[name] != after[name]},
        }.items():
            if names:
                print(f"### {kind} {title}\n")
                print("\n".join(f"- `{name}`" for name in sorted(names)) + "\n")


main()
