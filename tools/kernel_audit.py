#!/usr/bin/env python3
"""Counts the kernel as FS-60 and FS-61 of specs/FUNCTIONAL-SPECS.md say (BS-61), and looks
at one thing FS-59 rests on.

Five checks, each with a line `check <name>: passed` or `check <name>: FAILED: <how many>`,
and before it a line `<name>: <what was found>` for each finding:

  lines         the kernel has at most 15,000 lines of Rust, comments and blank lines apart
  dependencies  it is built from no crate outside this repository
  confined      no `unsafe` is outside the modules for the processor and for memory
  explained     every `unsafe` states why it is sound
  overflow      both build profiles of the workspace stop on an arithmetic overflow

    tools/kernel_audit.py                 the kernel of this repository
    tools/kernel_audit.py --kernel DIR    another copy of code/kernel, its crates beside it

The exit code is 0 when all five hold and 1 when one does not: one command for CI (#13).

How each is counted.

- **Lines.** Every `.rs` file under the kernel's directory, the build script among them. A
  line counts if something is left of it once comments are taken out: line comments, doc
  comments, and block comments, which nest. A `//` inside a string or a character is no
  comment. The crates of this repository the kernel is built from are counted and reported
  beside it, and do not count toward the limit: FS-60 sets it for the kernel.
- **Dependencies.** The `[dependencies]` of the kernel's Cargo.toml, with those written for
  one target, and in turn those of every crate they name: each must be named by a path that
  lies inside this repository. A crate named by a version, a registry or a git address is
  from outside. Crates used only to build or to test (`[build-dependencies]`,
  `[dev-dependencies]`) are not the kernel (ARCHITECTURE.md, "The code") and are listed only.
- **Confined.** Every `unsafe` in the kernel's source that is code: the keyword, wherever it
  stands, in a block, a function, an implementation, an `extern` or an attribute. It must be
  in `src/arch` or `src/mem`, as a directory or as `arch.rs` and `mem.rs`.
- **Explained.** Each `unsafe` has a comment that says why it is sound: a comment with
  `SAFETY:` on the same line, or ending on the line above the statement the `unsafe` is in.
  Attributes may stand between the two, and lines of the same statement: lines before the
  `unsafe` that end neither a statement nor a block. An `unsafe fn` or `unsafe trait` may
  have a doc comment with a `# Safety` section in the same place. One comment explains one `unsafe`.
- **Overflow.** The manifest of the workspace the kernel is in sets `overflow-checks = true`
  under both `[profile.dev]` and `[profile.release]` (FS-59). A release build refuses the
  test seams, so no scenario would see the checks off there. No other profile may turn them
  off, and the kernel's own manifest names none: cargo reads profiles from the workspace's alone.
"""

import argparse
import re
import sys
import tomllib
from pathlib import Path

LIMIT = 15_000
ROOT = Path(__file__).resolve().parents[1]
MODULES = ("arch", "mem")


def lex(text):
    """The text of a Rust file split in two, each as long as the text and with its line ends:
    the code, with spaces where comments, strings and characters were; and the comments."""
    code, comments = [], []
    n, length = 0, len(text)

    def take(piece, into_code):
        blank = "".join(char if char == "\n" else " " for char in piece)
        code.append(piece if into_code else blank)
        comments.append(blank if into_code or into_code is None else piece)

    while n < length:
        char = text[n]
        two = text[n:n + 2]
        if two == "//":
            end = text.find("\n", n)
            end = length if end == -1 else end
            take(text[n:end], False)
            n = end
        elif two == "/*":
            depth, end = 1, n + 2
            while end < length and depth:
                if text[end:end + 2] == "/*":
                    depth, end = depth + 1, end + 2
                elif text[end:end + 2] == "*/":
                    depth, end = depth - 1, end + 2
                else:
                    end += 1
            take(text[n:end], False)
            n = end
        elif char == '"' or (char in "bc" and text[n + 1:n + 2] == '"'):
            start = n + (char != '"')
            end = start + 1
            while end < length and text[end] != '"':
                end += 2 if text[end] == "\\" else 1
            # The quotes stay, so that a line holding only a string still counts as code.
            take(text[n:start + 1], True)
            take(text[start + 1:end], None)
            take(text[end:end + 1], True)
            n = end + 1
        elif (match := re.match(r"(?:b|c)?r(#*)\"", text[n:])) and (n == 0 or not (text[n - 1].isalnum() or text[n - 1] == "_")):
            closing = '"' + match.group(1)
            end = text.find(closing, n + match.end())
            end = length if end == -1 else end
            take(text[n:n + match.end()], True)
            take(text[n + match.end():end], None)
            take(text[end:end + len(closing)], True)
            n = end + len(closing)
        elif char == "'" or (char == "b" and text[n + 1:n + 2] == "'"):
            start = n + (char == "b")
            # A character, or a lifetime: a character closes after one char or an escape.
            match = re.match(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^\\'\n])'", text[start:])
            if match:
                take(text[n:start + 1], True)
                take(text[start + 1:start + match.end() - 1], None)
                take("'", True)
                n = start + match.end()
            else:
                take(text[n:start + 1], True)
                n = start + 1
        else:
            take(char, True)
            n += 1
    return "".join(code), "".join(comments)


def sources(directory):
    return sorted(path for path in directory.rglob("*.rs") if "target" not in path.relative_to(directory).parts)


def count_lines(directory):
    """The lines of Rust under a directory, comments and blank lines apart, file by file."""
    counted = {}
    for path in sources(directory):
        code, _ = lex(path.read_text(encoding="utf-8"))
        counted[path] = sum(1 for line in code.split("\n") if line.strip())
    return counted


def manifest(directory):
    with open(directory / "Cargo.toml", "rb") as file:
        return tomllib.load(file)


def workspace_of(directory, repository):
    """The table `[workspace.dependencies]` of the workspace a crate is in, and its directory."""
    for above in [directory, *directory.parents]:
        if (above / "Cargo.toml").is_file():
            table = manifest(above)
            if "workspace" in table:
                return table["workspace"].get("dependencies", {}), above
        if above == repository:
            break
    return {}, directory


def named(table):
    """The dependencies a manifest names for the crate itself, on every target: name and how."""
    found = dict(table.get("dependencies", {}))
    for target in table.get("target", {}).values():
        found.update(target.get("dependencies", {}))
    return found


def dependencies(kernel, repository):
    """Every crate the kernel is built from, each with its directory, or with why it is from
    outside; and the crates named only for the build and the tests."""
    inside, outside, seen = {}, [], set()
    beside = []
    queue = [kernel]
    while queue:
        directory = queue.pop()
        if directory in seen:
            continue
        seen.add(directory)
        table = manifest(directory)
        of = table.get("package", {}).get("name", directory.name)
        shared, shared_at = workspace_of(directory, repository)
        if directory == kernel:
            for kind in ("build-dependencies", "dev-dependencies"):
                beside += [f"{name} ({kind})" for name in table.get(kind, {})]
        for name, how in named(table).items():
            base = directory
            if isinstance(how, dict) and how.get("workspace"):
                how, base = shared.get(name, {}), shared_at
            if not isinstance(how, dict) or "path" not in how:
                source = how if isinstance(how, str) else ", ".join(f"{key} = {value!r}" for key, value in how.items()) or "nothing"
                outside.append(f"{of} depends on `{name}`, named by {source}: not a path in this repository")
                continue
            if "git" in how or "registry" in how or "version" in how and "path" not in how:
                outside.append(f"{of} depends on `{name}`, named by a git address or a registry")
                continue
            where = (base / how["path"]).resolve()
            if repository.resolve() not in [where, *where.parents]:
                outside.append(f"{of} depends on `{name}` at {where}, which is outside this repository")
                continue
            if not (where / "Cargo.toml").is_file():
                outside.append(f"{of} depends on `{name}` at {where}, where no crate is")
                continue
            inside[name] = where
            queue.append(where)
    return inside, outside, beside


UNSAFE = re.compile(r"\bunsafe\b")
SAYS = re.compile(r"SAFETY\s*:|#\s*Safety\b")


def uses_of_unsafe(path):
    """Every `unsafe` of a file that is code: its line, the line's text, and whether a
    comment says why it is sound."""
    text = path.read_text(encoding="utf-8")
    code, comments = lex(text)
    code_lines, comment_lines, lines = code.split("\n"), comments.split("\n"), text.split("\n")
    explained_by = set()
    found = []
    for number, line in enumerate(code_lines):
        for match in UNSAFE.finditer(line):
            said = None
            if SAYS.search(comment_lines[number]):
                said = number
            else:
                # Up through the statement the `unsafe` is in, and the attributes above it,
                # to the comment that ends just above.
                at = number - 1
                while at >= 0:
                    above = code_lines[at].strip()
                    if not above:
                        break
                    if above.startswith("#[") or above.startswith("#!["):
                        at -= 1
                        continue
                    if above.endswith((";", "{", "}")):
                        at = -2
                        break
                    at -= 1
                if at >= 0:
                    # `at` is a line with no code: a comment's, or blank.
                    top = at
                    while top >= 0 and not code_lines[top].strip() and comment_lines[top].strip():
                        if SAYS.search(comment_lines[top]):
                            said = top
                        top -= 1
            if said is not None and (said, number) not in explained_by and any(line_ == said for line_, _ in explained_by):
                # The comment already explains an `unsafe` of another line.
                said = None
            if said is not None:
                explained_by.add((said, number))
            found.append((number + 1, lines[number].strip(), said is not None))
    return found


def main():
    parser = argparse.ArgumentParser(description="Counts the kernel as FS-60 and FS-61 say.")
    parser.add_argument("--kernel", type=Path, default=ROOT / "code" / "kernel", help="the kernel's crate")
    parser.add_argument("--repository", type=Path, default=None, help="what counts as this repository; default: two above the kernel")
    arguments = parser.parse_args()
    kernel = arguments.kernel.resolve()
    repository = (arguments.repository or kernel.parents[1]).resolve()
    if not (kernel / "Cargo.toml").is_file() or not (kernel / "src").is_dir():
        print(f"{kernel} is no crate with a src directory", file=sys.stderr)
        return 1
    results = {}

    # Lines.
    counted = count_lines(kernel)
    total = sum(counted.values())
    print(f"the kernel, {kernel}: {total} lines of Rust in {len(counted)} files, comments and blank lines apart; the limit is {LIMIT}")
    for path, lines in sorted(counted.items(), key=lambda item: -item[1])[:8]:
        print(f"    {lines:6}  {path.relative_to(kernel)}")
    findings = [f"lines: the kernel has {total} lines, {total - LIMIT} more than {LIMIT}"] if total > LIMIT else []
    if not counted:
        findings.append("lines: no Rust file was found")
    results["lines"] = findings

    # Dependencies.
    inside, outside, beside = dependencies(kernel, repository)
    for name, where in sorted(inside.items()):
        lines = sum(count_lines(where).values())
        print(f"the kernel is built from the crate `{name}` of this repository, {where.relative_to(repository)}: {lines} lines")
    if not inside:
        print("the kernel is built from no other crate")
    if beside:
        print(f"named for its build or its tests only, and not counted: {', '.join(beside)}")
    results["dependencies"] = [f"dependencies: {one}" for one in outside]

    # Unsafe.
    confined, explained, uses = [], [], 0
    for path in sources(kernel / "src"):
        relative = path.relative_to(kernel / "src")
        allowed = relative.parts[0] in MODULES or relative.as_posix() in [f"{module}.rs" for module in MODULES]
        for line, text, said in uses_of_unsafe(path):
            uses += 1
            where = f"{path.relative_to(kernel)}:{line}"
            if not allowed:
                confined.append(f"confined: {where}: `{text[:100]}`")
            if not said:
                explained.append(f"explained: {where}: no comment with `SAFETY:` for `{text[:100]}`")
    print(f"the kernel uses `unsafe` {uses} times")
    results["confined"], results["explained"] = confined, explained

    # Overflow checks, in both profiles of the workspace.
    overflow = []
    workspace = next(
        (above for above in [kernel, *kernel.parents] if (above / "Cargo.toml").is_file() and "workspace" in manifest(above)),
        None,
    )
    if workspace is None:
        overflow.append("overflow: the kernel is in no workspace whose manifest could set the profiles")
    else:
        profiles = manifest(workspace).get("profile", {})
        for profile in ("dev", "release"):
            value = profiles.get(profile, {}).get("overflow-checks")
            if value is not True:
                said = "does not set `overflow-checks`" if value is None else f"sets `overflow-checks = {str(value).lower()}`"
                overflow.append(f"overflow: [profile.{profile}] of {workspace / 'Cargo.toml'} {said}")
        for profile, table in profiles.items():
            if profile not in ("dev", "release") and table.get("overflow-checks") is False:
                overflow.append(f"overflow: [profile.{profile}] of {workspace / 'Cargo.toml'} sets `overflow-checks = false`")
        if "profile" in manifest(kernel):
            overflow.append(f"overflow: {kernel / 'Cargo.toml'} has profiles of its own, which cargo does not read in a workspace")
        print(
            f"the profiles of {workspace / 'Cargo.toml'}: "
            + ", ".join(f"{name} with overflow-checks {table.get('overflow-checks')}" for name, table in profiles.items())
        )
    results["overflow"] = overflow

    for name in ("lines", "dependencies", "confined", "explained", "overflow"):
        for finding in results[name]:
            print(finding)
        print(f"check {name}: " + (f"FAILED: {len(results[name])}" if results[name] else "passed"))
    return 1 if any(results.values()) else 0


if __name__ == "__main__":
    sys.exit(main())
