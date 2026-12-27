#!/usr/bin/env bash
if [ -z "${BASH_VERSION:-}" ]; then
    exec bash "$0" "$@"
fi
# scripts/check-architecture-map.sh — STD-02 R43 & STD-09 R21/R23: the architecture docs map every unit.
#
# Reads ARCHITECTURE.md as the workspace overview (which must link each crate's
# component page), docs/architecture/README.md (required when there are multiple
# crates and must link each crate page), and docs/architecture/<crate>.md for
# each workspace crate. Fails when a crate has no component page or link, when
# a top-level module (`src/<name>.rs` or `src/<name>/`, `tests` and `bin`
# excluded, the crate roots excluded) is neither a top-level entry of its
# page's fenced file tree nor a code span `<name>.rs` / `<name>/`, when a
# documented path does not exist, when a unit's production imports (of external
# crates, or of the crate's other units, directly or through a named crate-root
# re-export) exceed its `may import` sentence, or when a crate root or top-level module lacks a
# matching first-line `//!` doc comment. The crate list comes from
# `cargo metadata`, so a new crate or module fails until the docs name it.
# Needs cargo and python3.
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v cargo >/dev/null 2>&1; then
  echo "architecture-map: cannot run: cargo is not installed" >&2
  exit 2
fi
if ! command -v python3 >/dev/null 2>&1; then
  echo "architecture-map: cannot run: python3 is not installed" >&2
  exit 2
fi

if ! compgen -G "crates/*/Cargo.toml" >/dev/null; then
  echo "architecture-map: ok (no workspace crates)"
  exit 0
fi

python3 - "$@" <<'PY'
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path.cwd()
DOC = ROOT / "ARCHITECTURE.md"
ARCH_DIR = ROOT / "docs" / "architecture"

fail = 0

def err(msg):
    global fail
    print(f"architecture-map: {msg}", file=sys.stderr)
    fail = 1

try:
    arch_text = DOC.read_text(encoding="utf-8")
except FileNotFoundError:
    print("architecture-map: ARCHITECTURE.md is missing", file=sys.stderr)
    sys.exit(1)

try:
    proc = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"],
        capture_output=True,
        text=True,
        check=False,
    )
except FileNotFoundError:
    print("architecture-map: cannot run: cargo metadata failed", file=sys.stderr)
    sys.exit(2)
if proc.returncode != 0:
    print("architecture-map: cannot run: cargo metadata failed", file=sys.stderr)
    sys.exit(2)
try:
    meta = json.loads(proc.stdout)
    packages = meta["packages"]
    if not packages:
        raise ValueError("no packages")
except Exception:
    print("architecture-map: cannot run: cargo metadata gave no package list", file=sys.stderr)
    sys.exit(2)

# crate name -> (crate dir, package dict)
crates = {}
for pkg in packages:
    name = pkg.get("name", "")
    manifest = pkg.get("manifest_path", "")
    if not name or not manifest:
        continue
    crate_dir = Path(manifest).parent
    try:
        crate_dir = crate_dir.relative_to(ROOT)
    except ValueError:
        crate_dir = Path(manifest).parent
    crates[name] = (ROOT / crate_dir, pkg)

CODE_SPAN_RE = re.compile(r"`([^`]+)`")
FENCE_RE = re.compile(r"^```.*$")
PLACEHOLDER_CHARS = ("<", "$", "*", "…")

def doc_lines(text):
    """Return 1-based (lineno, line) pairs after any leading YAML frontmatter."""
    raw = text.splitlines()
    start = 0
    if raw and raw[0] == "---":
        for i in range(1, len(raw)):
            if raw[i] == "---":
                start = i + 1
                break
    return [(idx, line) for idx, line in enumerate(raw, start=1) if idx > start]

def looks_like_path(span):
    s = span.strip()
    if not s:
        return False
    if any(c in s for c in PLACEHOLDER_CHARS):
        return False
    # A path has a slash (with an alphanumeric, so `//!` is prose, not a path)
    # or a file extension.
    if "/" in s:
        return bool(re.search(r"[A-Za-z0-9]", s))
    if re.search(r"\.[A-Za-z0-9]{1,5}$", s):
        return True
    return False

def resolve_span(span, crate_dir, crate_src):
    """Try repo root, crate dir, crate src, and suffix inside crate src."""
    s = span.strip()
    candidates = [
        ROOT / s,
        crate_dir / s,
        crate_src / s,
    ]
    for cand in candidates:
        try:
            if cand.exists():
                return True
        except OSError:
            continue
    norm = s.strip("./")
    norm_noslash = norm.rstrip("/")
    try:
        for p in crate_src.rglob("*"):
            try:
                rel = p.relative_to(crate_src).as_posix()
            except ValueError:
                continue
            if rel == norm or rel == norm_noslash or rel.endswith("/" + norm) or rel.endswith("/" + norm_noslash):
                return True
            try:
                repo_rel = p.relative_to(ROOT).as_posix()
            except ValueError:
                continue
            if repo_rel == norm or repo_rel.endswith("/" + norm):
                return True
    except OSError:
        pass
    if "/" in norm:
        cand = ROOT / norm
        try:
            if cand.exists():
                return True
        except OSError:
            pass
    return False

def resolve_overview_span(span, doc_dir):
    s = span.strip()
    for base in (ROOT, doc_dir):
        try:
            if (base / s).exists():
                return True
        except OSError:
            continue
    for crate_dir, _pkg in crates.values():
        if resolve_span(span, crate_dir, crate_dir / "src"):
            return True
    return False

# Fenced blocks are file trees, not code spans: strip them before span checks
# so the fence delimiters do not join the tree into one pseudo-span.
def prose_text(body):
    out = []
    in_fence = False
    for _lineno, line in body:
        if FENCE_RE.match(line.strip()):
            in_fence = not in_fence
            continue
        if not in_fence:
            out.append(line)
    return "\n".join(out)

def check_overview_spans(doc_name, doc_dir, body):
    in_fence = False
    for idx, line in body:
        if FENCE_RE.match(line.strip()):
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        for span in CODE_SPAN_RE.findall(line):
            if not looks_like_path(span):
                continue
            if not resolve_overview_span(span, doc_dir):
                err(f"{doc_name} documents path `{span}` which does not exist (line {idx})")

# Validate ARCHITECTURE.md links and spans.
check_overview_spans("ARCHITECTURE.md", ROOT, doc_lines(arch_text))
for crate in sorted(crates):
    page_rel = f"docs/architecture/{crate}.md"
    if page_rel not in arch_text:
        err(f"ARCHITECTURE.md does not link `{page_rel}` for crate '{crate}'")

# Validate docs/architecture/README.md (required when there are multiple crates).
readme_path = ARCH_DIR / "README.md"
if len(crates) > 1 and not readme_path.is_file():
    err("docs/architecture/README.md is missing (required when workspace has multiple crates)")
elif readme_path.is_file():
    readme_text = readme_path.read_text(encoding="utf-8")
    check_overview_spans("docs/architecture/README.md", ARCH_DIR, doc_lines(readme_text))
    if len(crates) > 1:
        for crate in sorted(crates):
            if f"{crate}.md" not in readme_text:
                err(f"docs/architecture/README.md does not link `{crate}.md` for crate '{crate}'")

# Import sentences. A crate or unit sentence "may import ..." must name every
# non-std crate its production code imports, a unit sentence also every other
# unit of the crate, and the unit's first-line `//!` comment must state the same
# sentence. Units without a "may import" sentence are not checked. A local module
# named like a dependency counts as an import.
def strip_comments(text):
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    return re.sub(r"(?m)//.*$", "", text)

def strip_test_items(text):
    """Drop every `#[cfg(test)]` item: a braced block or a `;`-ended item."""
    out = []
    pos = 0
    for m in re.finditer(r"#\[cfg\(test\)\]", text):
        if m.start() < pos:
            continue
        out.append(text[pos:m.start()])
        i = m.end()
        depth = 0
        while i < len(text):
            c = text[i]
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
                if depth <= 0:
                    i += 1
                    break
            elif c == ";" and depth == 0:
                i += 1
                break
            i += 1
        pos = i
    out.append(text[pos:])
    return "".join(out)

CFG_TEST_MOD_RE = re.compile(
    r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;"
)
USE_RE = re.compile(r"(?m)^[ \t]*(?:pub(?:\([^)]*\))?\s+)?use\s+([^;]*);")
INLINE_PATH_RE = re.compile(r"(?<![\w:$])(?:crate|super(?:::super)*)(?:::\w+)+")

def production_files(root, crate_src):
    """Rust files under `root` that are not test-only modules."""
    skipped = []
    files = sorted(root.rglob("*.rs")) if root.is_dir() else [root]
    for path in files:
        if path.name in ("mod.rs", "lib.rs", "main.rs"):
            children = path.parent
        else:
            children = path.parent / path.stem
        try:
            text = strip_comments(path.read_text(encoding="utf-8"))
        except OSError:
            continue
        for m in CFG_TEST_MOD_RE.finditer(text):
            skipped.append(children / f"{m.group(1)}.rs")
            skipped.append(children / m.group(1))
    result = []
    for path in files:
        rel_parts = path.relative_to(crate_src).parts if crate_src in path.parents else ()
        if "tests" in rel_parts or path.name == "tests.rs":
            continue
        if any(path == s or s in path.parents for s in skipped):
            continue
        result.append(path)
    return result

def norm_crate(name):
    return name.replace("-", "_")

def imported_crates(files, deps):
    """Map each normal dependency (normalized) to the first file importing it."""
    used = {}
    for path in files:
        try:
            code = strip_test_items(strip_comments(path.read_text(encoding="utf-8")))
        except OSError:
            continue
        def take_use(m):
            root = re.match(r"\s*(?:::)?(\w+)", m.group(1))
            if root and root.group(1) in deps:
                used.setdefault(root.group(1), path)
            return ""
        code = USE_RE.sub(take_use, code)
        for dep in deps:
            if dep not in used or used[dep] != path:
                if re.search(r"(?<![\w:])" + re.escape(dep) + r"::", code):
                    used.setdefault(dep, path)
    return used

def use_paths(tree):
    """Every (segments, local name) a `use` tree names."""
    tree = tree.strip()
    brace = tree.find("{")
    if brace < 0:
        path, *alias = re.split(r"\s+as\s+", tree)
        segments = [s for s in re.split(r"\s*::\s*", path) if s]
        if not segments:
            return []
        named = segments[:-1] if segments[-1] == "self" else segments
        return [(segments, alias[0] if alias else (named[-1] if named else "self"))]
    prefix = [s for s in re.split(r"\s*::\s*", tree[:brace]) if s]
    items = []
    depth = 0
    item = ""
    for c in tree[brace + 1 : tree.rfind("}")] + ",":
        if c == "," and depth == 0:
            items.append(item)
            item = ""
            continue
        depth += (c == "{") - (c == "}")
        item += c
    return [
        (prefix + segments, prefix[-1] if name == "self" and prefix else name)
        for item in items
        for segments, name in use_paths(item)
    ]

def root_exports(root_file, units):
    """Map each name the crate root takes from a unit to that unit."""
    if root_file is None or not root_file.is_file():
        return {}
    exports = {}
    code = strip_test_items(strip_comments(root_file.read_text(encoding="utf-8")))
    for m in USE_RE.finditer(code):
        for segments, name in use_paths(m.group(1)):
            if segments[0] in ("crate", "self"):
                segments = segments[1:]
            if segments and segments[0] in units:
                exports[name] = segments[0]
    return exports

def imported_units(files, crate_src, units, exports):
    """Map each unit reached through `crate::` or `super::` to the first file doing so."""
    used = {}
    for path in files:
        try:
            code = strip_test_items(strip_comments(path.read_text(encoding="utf-8")))
        except OSError:
            continue
        module = list(path.relative_to(crate_src).with_suffix("").parts)
        if module[-1] == "mod":
            module.pop()
        paths = []
        def take_use(m):
            paths.extend(segments for segments, _name in use_paths(m.group(1)))
            return ""
        code = USE_RE.sub(take_use, code)
        paths.extend(m.group(0).split("::") for m in INLINE_PATH_RE.finditer(code))
        for segments in paths:
            if segments[0] == "crate":
                rest = segments[1:]
            else:
                # `super::` reaches another unit only once it climbs to the root.
                climbed = 0
                while climbed < len(segments) and segments[climbed] == "super":
                    climbed += 1
                if climbed == 0 or climbed < len(module):
                    continue
                rest = segments[climbed:]
            if not rest:
                continue
            unit = rest[0] if rest[0] in units else exports.get(rest[0])
            if unit is not None and unit != module[0]:
                used.setdefault(unit, path)
    return used

def plain(sentence):
    return " ".join(sentence.replace("`", "").split())

def named_in(sentence):
    after = sentence.split("may import", 1)[1] if "may import" in sentence else ""
    return {norm_crate(tok) for tok in re.findall(r"[A-Za-z0-9_-]+", after.replace("`", " "))}

def first_doc_paragraph(path):
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except OSError:
        return ""
    out = []
    for line in lines:
        stripped = line.lstrip()
        if not stripped.startswith("//!"):
            break
        text = stripped[3:].strip()
        if not text:
            break
        out.append(text)
    return " ".join(out)

def check_import_sentence(label, sentence, doc_path, files, deps, page_rel):
    """`sentence` is the map's text; `doc_path` holds the `//!` comment that repeats it."""
    if "may import" not in sentence:
        return
    named = named_in(sentence)
    for dep, path in sorted(imported_crates(files, deps).items()):
        if dep not in named:
            try:
                where = path.relative_to(ROOT)
            except ValueError:
                where = path
            err(f"{label} imports `{deps[dep]}` in {where} but its {page_rel} sentence does not name it")
    if doc_path is not None and doc_path.is_file() and first_doc_paragraph(doc_path) != plain(sentence):
        try:
            where = doc_path.relative_to(ROOT)
        except ValueError:
            where = doc_path
        err(f"{where} first-line `//!` comment differs from the {page_rel} sentence of {label}")

def check_import_sentences(crate, crate_dir, crate_src, pkg, body, units, page_rel):
    deps = {
        norm_crate(d.get("rename") or d["name"]): d.get("rename") or d["name"]
        for d in pkg.get("dependencies", [])
        if d.get("kind") is None
    }
    if not crate_src.is_dir():
        return
    prose = prose_text(body)
    paragraph = []
    sentence = ""
    for line in prose.splitlines() + [""]:
        if line.strip():
            paragraph.append(line.strip())
            continue
        joined = " ".join(paragraph)
        if joined.startswith(f"`{crate}`") and "may import" in joined:
            sentence = joined
            break
        paragraph = []
    root_doc = None
    for target in pkg.get("targets", []):
        if "lib" in target.get("kind", []):
            root_doc = Path(target.get("src_path", ""))
    if root_doc is None:
        for target in pkg.get("targets", []):
            if "bin" in target.get("kind", []):
                root_doc = Path(target.get("src_path", ""))
                break
    if sentence:
        check_import_sentence(
            f"crate '{crate}'",
            sentence,
            root_doc,
            production_files(crate_src, crate_src),
            deps,
            page_rel,
        )
    exports = root_exports(root_doc, units)
    for _lineno, line in body:
        if not line.lstrip().startswith("|"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 2:
            continue
        spans = CODE_SPAN_RE.findall(cells[0])
        if not spans:
            continue
        unit = spans[0].strip().rstrip("/")
        if unit.endswith(".rs"):
            unit = unit[:-3]
        if unit not in units:
            continue
        files = []
        if units[unit]["file"]:
            mod_file = crate_src / f"{unit}.rs"
            files += production_files(mod_file, crate_src)
        else:
            mod_file = crate_src / unit / "mod.rs"
        if (crate_src / unit).is_dir():
            files += production_files(crate_src / unit, crate_src)
        label = f"crate '{crate}' unit '{unit}'"
        check_import_sentence(label, cells[1], mod_file, files, deps, page_rel)
        if "may import" not in cells[1]:
            continue
        named = named_in(cells[1])
        for other, path in sorted(imported_units(files, crate_src, units, exports).items()):
            if norm_crate(other) not in named:
                where = path.relative_to(ROOT)
                err(f"{label} imports unit `{other}` in {where} but its {page_rel} sentence does not name it")

# Per-crate page and module checks.
for crate in sorted(crates):
    crate_dir, pkg = crates[crate]
    crate_src = crate_dir / "src"
    page_rel = f"docs/architecture/{crate}.md"
    page_path = ARCH_DIR / f"{crate}.md"
    if not page_path.is_file():
        err(f"crate '{crate}' has no architecture page at {page_rel}")
        continue

    body = doc_lines(page_path.read_text(encoding="utf-8"))
    body_text = prose_text(body)
    for span in CODE_SPAN_RE.findall(body_text):
        if not looks_like_path(span):
            continue
        if not resolve_span(span, crate_dir, crate_src):
            err(f"crate '{crate}' documents path `{span}` which does not exist")

    if not crate_src.is_dir():
        continue

    # Discover top-level modules: src/<name>.rs or src/<name>/, excluding
    # tests, bin and the crate roots (lib.rs, main.rs, bin/*.rs).
    roots = set()
    for target in pkg.get("targets", []):
        kind = target.get("kind", [])
        src_path = target.get("src_path", "")
        if any(k in ("lib", "bin") for k in kind):
            try:
                rel = Path(src_path).relative_to(crate_src)
                roots.add(rel.as_posix())
            except ValueError:
                # A target outside src (such as tools/worker.rs) is not a src entry, so it must
                # not shadow a same-named module under src. Its doc comment is checked below.
                pass
    roots.update({"lib.rs", "main.rs"})
    bindir = crate_src / "bin"
    if bindir.is_dir():
        for p in bindir.iterdir():
            if p.suffix == ".rs":
                roots.add(f"bin/{p.name}")

    units = {}  # name -> {"file": bool, "dir": bool}
    try:
        entries = sorted(crate_src.iterdir(), key=lambda p: p.name)
    except OSError:
        entries = []
    for entry in entries:
        name = entry.name
        if name in ("tests", "bin"):
            continue
        if entry.is_file() and entry.suffix == ".rs":
            if name in roots or name == "mod.rs":
                continue
            stem = entry.stem
            if stem in ("lib", "main", "mod", "tests", "bin"):
                continue
            units.setdefault(stem, {"file": False, "dir": False})["file"] = True
        elif entry.is_dir():
            if name in ("tests", "bin"):
                continue
            units.setdefault(name, {"file": False, "dir": False})["dir"] = True

    # Fenced file trees in the crate page.
    fence_blocks = []  # list of list of (indent, entry, lineno)
    in_fence = False
    current_block = []
    for lineno, line in body:
        if FENCE_RE.match(line.strip()):
            if not in_fence:
                in_fence = True
                current_block = []
            else:
                in_fence = False
                fence_blocks.append(current_block)
                current_block = []
            continue
        if in_fence:
            if line.strip() == "":
                continue
            stripped = line.lstrip()
            indent = len(line) - len(stripped)
            current_block.append((indent, stripped.strip(), lineno))
    for block in fence_blocks:
        stack = []  # (indent, name)
        for indent, entry, lineno in block:
            if entry.startswith("#"):
                continue
            while stack and stack[-1][0] >= indent:
                stack.pop()
            parts = [name for _, name in stack] + [entry]
            full = "/".join(parts)
            cand = crate_src / full
            try:
                exists = cand.exists()
            except OSError:
                exists = False
            if not exists:
                rel = crate_dir / "src" / full
                err(f"crate '{crate}' lists `{full}` in its file tree which does not exist ({rel})")
            name = entry.rstrip("/")
            try:
                if (crate_src / full.rstrip("/")).is_dir() or entry.endswith("/"):
                    stack.append((indent, name))
            except OSError:
                pass

    top_entries = set()
    for block in fence_blocks:
        if not block:
            continue
        min_indent = min(indent for indent, _, _ in block)
        for indent, entry, _ in block:
            if indent != min_indent:
                continue
            norm = entry.rstrip("/").strip()
            if norm.endswith(".rs"):
                norm = norm[:-3]
            norm = norm.split("/")[0]
            if norm:
                top_entries.add(norm)

    spans_in_section = set(s.strip() for s in CODE_SPAN_RE.findall(body_text))

    for unit in sorted(units):
        in_tree = unit in top_entries
        in_spans = f"{unit}.rs" in spans_in_section or f"{unit}/" in spans_in_section
        if not (in_tree or in_spans):
            err(f"crate '{crate}' top-level module '{unit}' is missing from {page_rel} (add `{unit}.rs` or `{unit}/` to its file tree or text)")

    # Doc comments: crate roots plus each top-level module file.
    def first_line_is_doc(path):
        try:
            with open(path, encoding="utf-8") as f:
                first = f.readline()
        except OSError:
            return False
        return first.lstrip().startswith("//!")

    for target in pkg.get("targets", []):
        kind = target.get("kind", [])
        if not any(k in ("lib", "bin") for k in kind):
            continue
        src_path = target.get("src_path", "")
        p = Path(src_path)
        if not p.is_absolute():
            p = ROOT / p
        try:
            p.relative_to(crate_dir)
        except ValueError:
            continue
        if not p.is_file():
            continue
        if not first_line_is_doc(p):
            try:
                rel = p.relative_to(ROOT)
            except ValueError:
                rel = p
            err(f"{rel} lacks a first-line `//!` doc comment")

    for unit, kinds in sorted(units.items()):
        if kinds["file"]:
            mod_file = crate_src / f"{unit}.rs"
        else:
            mod_file = crate_src / unit / "mod.rs"
        if not mod_file.is_file():
            try:
                rel = (crate_src / unit).relative_to(ROOT)
            except ValueError:
                rel = crate_src / unit
            err(f"crate '{crate}' module '{unit}' has no file {rel}.rs or {rel}/mod.rs")
            continue
        if not first_line_is_doc(mod_file):
            try:
                rel = mod_file.relative_to(ROOT)
            except ValueError:
                rel = mod_file
            err(f"{rel} lacks a first-line `//!` doc comment")

    check_import_sentences(crate, crate_dir, crate_src, pkg, body, units, page_rel)

if fail == 0:
    print("architecture-map: ok")
sys.exit(fail)
PY
