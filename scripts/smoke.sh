#!/usr/bin/env bash
# Headless checks: renders scenes (and one scripted wheel) and asserts on the element tree.
# Needs the tooling feature, which is why it builds with it.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --features tooling
bin=./target/debug/kern-terminal
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export XDG_CONFIG_HOME="$tmp/xdg-config"
mkdir -p "$XDG_CONFIG_HOME"

# rows <tree.json>: "pane row text" for every terminal row in the tree.
rows() {
  python3 - "$1" <<'PY'
import json, sys
tree = json.load(open(sys.argv[1]))
out = []
def walk(e):
    key = e.get("key", "")
    if key.startswith("row-"):
        _, pane, y = key.split("-")
        out.append((int(pane), int(y), e.get("name", "").strip()))
    for child in e.get("children", []):
        walk(child)
walk(tree["accessibility"])
for pane, y, name in sorted(out):
    print(pane, y, name)
PY
}

fail() {
  echo "smoke: $1" >&2
  exit 1
}

# The demo scene draws the banner and the tab strip.
"$bin" --scene demo --tree "$tmp/demo.json" --settle >/dev/null 2>&1
rows "$tmp/demo.json" | grep -q '^0 0 kern terminal' || fail "demo scene: no banner"

# The wheel scrolls the history without moving the rows off their grid.
rect() {
  python3 - "$1" "$2" <<'PY'
import json, sys
tree = json.load(open(sys.argv[1]))
out = []
def walk(e):
    if e.get("key") == sys.argv[2]:
        out.append(e.get("rect"))
    for child in e.get("children", []):
        walk(child)
els = tree["elements"]
for e in (els if isinstance(els, list) else [els]):
    walk(e)
print(out[0] if out else None)
PY
}
"$bin" --scene history --tree "$tmp/h0.json" --settle >/dev/null 2>&1
"$bin" --scene history --script scripts/wheel.json --tree "$tmp/h1.json" --settle --at 0.6 >/dev/null 2>&1
[ "$(rows "$tmp/h0.json" | head -1)" != "$(rows "$tmp/h1.json" | head -1)" ] || fail "wheel: viewport did not move"
[ "$(rect "$tmp/h0.json" row-0-0)" = "$(rect "$tmp/h1.json" row-0-0)" ] || fail "wheel: rows moved inside the grid"

# On the alternate screen the wheel has no scrollback to move.
"$bin" --scene alt --tree "$tmp/alt0.json" --settle >/dev/null 2>&1
"$bin" --scene alt --script scripts/wheel.json --tree "$tmp/alt1.json" --settle --at 0.6 >/dev/null 2>&1
[ "$(rows "$tmp/alt0.json")" = "$(rows "$tmp/alt1.json")" ] || fail "wheel: moved the alternate screen"

# Three panes side by side, each with its own terminal.
"$bin" --scene split --tree "$tmp/split.json" --settle >/dev/null 2>&1
[ "$(rows "$tmp/split.json" | cut -d' ' -f1 | sort -u | tr '\n' ' ')" = "0 1 2 " ] || fail "split: expected three panes"

# Searching the scrollback parks the viewport with the match in the top third.
"$bin" --scene hsearch --tree "$tmp/hsearch.json" --settle >/dev/null 2>&1
rows "$tmp/hsearch.json" | grep -Eq '^0 [0-9] linha 010' || fail "search: match not in the top third"

echo "smoke: ok"
