#!/usr/bin/env python3
"""Static cross-reference audit for src/app/* (no compiler needed).

Dev-only helper for environments that cannot build the GUI (the
agent sandbox): catches the failure classes that used to surface
only on the Windows build — self.<field>/<method> that don't
exist, Action/Msg variants used but not declared (or declared
but never handled), duplicate fn definitions after the module
split, and free-fn calls that resolve to nothing known.
Output is a suspect list for eyeballing, not a proof.

Usage: python3 tools/audit_app.py
"""
import pathlib
import re
import sys
from collections import Counter

ROOT = pathlib.Path(__file__).resolve().parent.parent
APP_DIR = ROOT / "src" / "app"


def strip_code(text: str) -> str:
    """Blank out // comments and string literal contents (keep newlines)."""
    out = []
    i = 0
    n = len(text)
    while i < n:
        c = text[i]
        if c == "/" and i + 1 < n and text[i + 1] == "/":
            j = text.find("\n", i)
            if j == -1:
                break
            out.append("\n")
            i = j + 1
        elif c == "r" and i + 1 < n and (text[i + 1] == '"' or text[i + 1] == "#"):
            # raw string r"..." / r#"..."#
            j = i + 1
            hashes = 0
            while j < n and text[j] == "#":
                hashes += 1
                j += 1
            if j < n and text[j] == '"':
                end = '"' + "#" * hashes
                k = text.find(end, j + 1)
                if k == -1:
                    i = n
                else:
                    out.append('""')
                    i = k + len(end)
            else:
                out.append(c)
                i += 1
        elif c == "'":
            # char literal ('x', '\n', '\'', '"') vs lifetime ('a)
            m = re.match(r"'(\\.|[^'\\])'", text[i : i + 6])
            if m:
                out.append("'x'")
                i += m.end()
            else:
                out.append(c)
                i += 1
        elif c == '"':
            out.append('"')
            i += 1
            while i < n:
                if text[i] == "\\":
                    i += 2
                    continue
                if text[i] == '"':
                    i += 1
                    break
                if text[i] == "\n":
                    out.append("\n")
                i += 1
            out.append('"')
        else:
            out.append(c)
            i += 1
    return "".join(out)


def load(p: pathlib.Path) -> str:
    return strip_code(p.read_text(encoding="utf-8"))


def lines_of(text: str):
    return text.split("\n")


def struct_fields(text: str, struct_decl: str) -> set[str]:
    ls = lines_of(text)
    try:
        start = next(i for i, l in enumerate(ls) if struct_decl in l)
    except StopIteration:
        return set()
    fields = set()
    for l in ls[start + 1 :]:
        if l == "}":
            break
        m = re.match(r"^    (?:pub(?:\(crate\))? )?([a-z_][a-z0-9_]*):", l)
        if m:
            fields.add(m.group(1))
    return fields


def enum_variants(text: str, enum_decl: str) -> set[str]:
    ls = lines_of(text)
    try:
        start = next(i for i, l in enumerate(ls) if enum_decl in l)
    except StopIteration:
        return set()
    variants = set()
    for l in ls[start + 1 :]:
        if l == "}":
            break
        m = re.match(r"^    ([A-Z][A-Za-z0-9_]*)", l)
        if m:
            variants.add(m.group(1))
    return variants


def struct_field_dups(text: str, struct_decl: str) -> list[str]:
    ls = lines_of(text)
    try:
        start = next(i for i, l in enumerate(ls) if struct_decl in l)
    except StopIteration:
        return []
    seen: Counter[str] = Counter()
    for l in ls[start + 1:]:
        if l == "}":
            break
        m = re.match(r"^    (?:pub(?:\(crate\))? )?([a-z_][a-z0-9_]*):", l)
        if m:
            seen[m.group(1)] += 1
    return sorted(f"{n} x{c}" for n, c in seen.items() if c > 1)


def self_literal_dups(text: str) -> list[str]:
    """Duplicate field initializers inside the App::new Self{...} literal."""
    ls = lines_of(text)
    try:
        new_fn = next(i for i, l in enumerate(ls) if "fn new(" in l)
        start = next(i for i in range(new_fn, len(ls)) if "Self {" in ls[i])
    except StopIteration:
        return []
    indent = len(ls[start]) - len(ls[start].lstrip())
    seen: Counter[str] = Counter()
    for l in ls[start + 1:]:
        stripped = l.strip()
        cur_indent = len(l) - len(l.lstrip())
        if stripped == "}" and cur_indent == indent:
            break
        m = re.match(r"^\s+([a-z_][a-z0-9_]*):", l)
        if m and cur_indent == indent + 4:
            seen[m.group(1)] += 1
    return sorted(f"{n} x{c}" for n, c in seen.items() if c > 1)


# Long lines that legitimately repeat within a few lines (eyeballed):
# parallel error handling for copy A/B in compare.rs, diff-line
# coloring branches (char literals normalize to 'x' after stripping),
# and the delete-arm flag resets in disk.rs.
DUP_ALLOW = {
    '.ok_or_else(|| "".to_string())?;',
    "} else if line.starts_with('x') {",
    "self.disk_delete_armed = false;",
}


def adjacent_dup_lines(text: str, fname: str) -> list[str]:
    """Signature of a double-applied edit: the same long line repeated
    within the next few lines (block insertion ran twice)."""
    ls = lines_of(text)
    out = []
    for i, l in enumerate(ls):
        s = l.strip()
        if len(s) <= 30:
            continue
        if s in DUP_ALLOW:
            continue
        for d in (1, 2, 3):
            if i + d < len(ls) and ls[i + d].strip() == s:
                out.append(f"{fname}:{i + 1} duplicated at line {i + 1 + d}: {s[:60]}")
                break
    return out


def type_dups_in_file(text: str, fname: str) -> list[str]:
    """Same top-level type defined twice in one module (E0428)."""
    names = Counter(
        re.findall(r"(?m)^(?:pub(?:\(crate\))? )?(?:struct|enum) ([A-Z][A-Za-z0-9_]*)", text)
    )
    return sorted(f"{fname}: {n} x{c}" for n, c in names.items() if c > 1)


def report(title: str, items: list[str]):
    print(f"\n== {title} ({len(items)}) ==")
    for it in items[:40]:
        print(" ", it)
    if len(items) > 40:
        print(f"  … and {len(items) - 40} more")


def main() -> int:
    app_files = sorted(APP_DIR.glob("*.rs"))
    app_text = {p.name: load(p) for p in app_files}
    mod_rs = app_text["mod.rs"]
    dispatch_rs = app_text["dispatch.rs"]
    msg_rs = load(ROOT / "src" / "msg.rs")
    config_rs = load(ROOT / "src" / "config.rs")

    problems = 0

    # ---- module declarations line up with files -------------------------
    declared = set(re.findall(r"^mod ([a-z_][a-z0-9_]*);", mod_rs, re.M))
    on_disk = {p.stem for p in app_files if p.stem != "mod"}
    if declared != on_disk:
        report("mod decls vs files mismatch", sorted(declared ^ on_disk))
        problems += 1
    else:
        print(f"modules: {len(on_disk)} files, declarations match")

    # ---- definitions -----------------------------------------------------
    fn_defs: Counter[str] = Counter()
    fn_where: dict[str, str] = {}
    for name, text in app_text.items():
        for m in re.finditer(r"(?m)^\s*(?:pub(?:\(crate\))? )?fn ([a-z_][a-z0-9_]*)", text):
            fn_defs[m.group(1)] += 1
            fn_where.setdefault(m.group(1), name)
    dups = [f"{n} x{c}" for n, c in fn_defs.items() if c > 1]
    if dups:
        report("duplicate fn definitions in app/*", sorted(dups))
        problems += 1
    else:
        print(f"fn definitions: {sum(fn_defs.values())} unique, no duplicates")

    # pub fns of sibling crate modules (usable from app code)
    lib_fns = set()
    for p in (ROOT / "src").glob("*.rs"):
        if p.name in ("main.rs",):
            continue
        lib_fns |= set(re.findall(r"pub(?:\(crate\))? fn ([a-z_][a-z0-9_]*)", load(p)))

    app_fields = struct_fields(mod_rs, "pub struct App")
    cfg_fields = struct_fields(config_rs, "pub struct Config")
    cfg_methods = set(
        re.findall(r"(?m)^\s*(?:pub(?:\(crate\))? )?fn ([a-z_][a-z0-9_]*)", config_rs)
    )
    cfg_methods |= {"clone"}
    print(f"App fields: {len(app_fields)} · Config fields: {len(cfg_fields)}")
    for label, dups in [
        ("duplicate fields in struct App", struct_field_dups(mod_rs, "pub struct App")),
        ("duplicate fields in struct Config", struct_field_dups(config_rs, "pub struct Config")),
        ("duplicate initializers in App::new Self literal", self_literal_dups(mod_rs)),
    ]:
        if dups:
            report(label, dups)
            problems += 1
    type_dups: list[str] = []
    for p in sorted((ROOT / "src").glob("*.rs")):
        type_dups += type_dups_in_file(load(p), p.name)
    if type_dups:
        report("duplicate type definitions in lib modules", type_dups)
        problems += 1
    dup_lines: list[str] = []
    for fname, text in app_text.items():
        dup_lines += adjacent_dup_lines(text, fname)
    if dup_lines:
        report("adjacent duplicated lines (double-applied edit?)", dup_lines)
        problems += 1

    # ---- self.<ident> audit ----------------------------------------------
    bad_methods, bad_fields, bad_cfg = [], [], []
    for fname, text in app_text.items():
        for ln, line in enumerate(lines_of(text), 1):
            for m in re.finditer(r"self\.(cfg|draft)\.([a-z_][a-z0-9_]*)", line):
                rest = line[m.end() :].lstrip()
                known = cfg_methods if rest.startswith("(") else cfg_fields
                if m.group(2) not in known:
                    bad_cfg.append(f"{fname}:{ln}: self.{m.group(1)}.{m.group(2)}")
            for m in re.finditer(r"(?<![\w.])self\.([a-z_][a-z0-9_]*)", line):
                ident = m.group(1)
                rest = line[m.end() :].lstrip()
                if rest.startswith("("):
                    if ident not in fn_defs:
                        bad_methods.append(f"{fname}:{ln}: self.{ident}()")
                else:
                    if ident not in app_fields:
                        bad_fields.append(f"{fname}:{ln}: self.{ident}")
            for m in re.finditer(r"Self::([a-z_][a-z0-9_]*)", line):
                if m.group(1) not in fn_defs:
                    bad_methods.append(f"{fname}:{ln}: Self::{m.group(1)}")
    for title, lst in [
        ("self.<method>() with no definition", bad_methods),
        ("self.<field> not in struct App", bad_fields),
        ("self.cfg/draft.<member> not in Config", bad_cfg),
    ]:
        if lst:
            report(title, sorted(set(lst)))
            problems += 1
    if not (bad_methods or bad_fields or bad_cfg):
        print("self.* audit: all fields and methods resolve")

    # ---- Action / Msg variants --------------------------------------------
    def variant_audit(enum_name: str, declared: set[str], handler_text: str):
        used = {}
        for fname, text in app_text.items():
            for m in re.finditer(rf"{enum_name}::([A-Z][A-Za-z0-9_]*)", text):
                used.setdefault(m.group(1), fname)
        undeclared = sorted(set(used) - declared)
        handled = set(re.findall(rf"{enum_name}::([A-Z][A-Za-z0-9_]*)", handler_text))
        unhandled = sorted(declared - handled)
        out = []
        if undeclared:
            out.append(f"USED but NOT declared: {undeclared}")
        if unhandled:
            out.append(f"declared but never in dispatch.rs: {unhandled}")
        return out

    actions = enum_variants(mod_rs, "enum Action")
    msgs = enum_variants(msg_rs, "pub enum Msg")
    for label, res in [
        ("Action variants", variant_audit("Action", actions, dispatch_rs)),
        ("Msg variants", variant_audit("Msg", msgs, dispatch_rs)),
    ]:
        if res:
            report(label, res)
            problems += 1
        else:
            print(f"{label}: all declared, all handled")

    # Msg variants produced anywhere in the crate must exist too
    crate_msgs = set()
    for p in list((ROOT / "src").glob("*.rs")):
        crate_msgs |= set(re.findall(r"Msg::([A-Z][A-Za-z0-9_]*)", load(p)))
    ghost = sorted(crate_msgs - msgs)
    if ghost:
        report("Msg:: used in crate but not declared", ghost)
        problems += 1

    # ---- free-function calls -----------------------------------------------
    keywords = {
        "if", "while", "match", "return", "loop", "for", "else", "in", "as",
        "move", "unsafe", "let", "fn", "sizeof", "alignof",
        # attribute / visibility noise
        "pub", "allow", "derive", "serde", "cfg", "cfg_attr", "must_use",
        "deprecated", "inline", "repr", "non_exhaustive", "track_caller",
    }
    # names brought in by `use` lines in app files (types count too:
    # tuple structs/variants are callable)
    for text in app_text.values():
        for m in re.finditer(r"(?m)^\s*(?:pub(?:\(crate\))? )?use ([^;]+);", text):
            for tok in re.split(r"::|[{} ,\s]+", m.group(1)):
                if tok and tok not in ("crate", "std", "super", "self", "as"):
                    keywords.add(tok)
    lets = set()
    for text in app_text.values():
        lets |= set(re.findall(r"let (?:mut )?([a-z_][a-z0-9_]*)", text))
    known = set(fn_defs) | lib_fns | lets | keywords
    unknown = Counter()
    for fname, text in app_text.items():
        for ln, line in enumerate(lines_of(text), 1):
            for m in re.finditer(r"(?<![\w.:])([a-z_][a-z0-9_]*)\(", line):
                name = m.group(1)
                if name not in known:
                    unknown[f"{name} ({fname}:{ln})"] += 1
    if unknown:
        report("free-fn calls resolving to nothing known", sorted(unknown))
        problems += 1
    else:
        print("free-fn calls: everything resolves")

    print("\nRESULT:", "PROBLEMS FOUND" if problems else "CLEAN")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
