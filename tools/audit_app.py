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


def paren_block(text: str, open_idx: int):
    """Given the index of a '(', return (inner_text, close_idx) by balancing
    round parens. Strings/chars are already blanked by strip_code, so a naive
    paren balance is safe here. Returns (None, -1) if unbalanced."""
    depth = 0
    j = open_idx
    n = len(text)
    while j < n:
        if text[j] == "(":
            depth += 1
        elif text[j] == ")":
            depth -= 1
            if depth == 0:
                return text[open_idx + 1 : j], j
        j += 1
    return None, -1


def split_top_level(s: str) -> list[str]:
    """Split s on top-level commas, ignoring commas nested in ( [ { (closures,
    nested calls, array/struct literals)."""
    out, depth, cur = [], 0, []
    for ch in s:
        if ch in "([{":
            depth += 1
            cur.append(ch)
        elif ch in ")]}":
            depth -= 1
            cur.append(ch)
        elif ch == "," and depth == 0:
            out.append("".join(cur))
            cur = []
        else:
            cur.append(ch)
    out.append("".join(cur))
    return out


def _is_receiver(p: str) -> bool:
    t = p.strip()
    if t in ("self", "mut self"):
        return True
    if re.fullmatch(r"&\s*(?:'\w+\s*)?(?:mut\s+)?self", t):
        return True
    return False


def def_arities(text: str) -> dict[str, int]:
    """Map each `fn name` to the number of caller arguments (the `self`
    receiver is NOT counted — a `self.foo(a)` call passes exactly this many)."""
    ar: dict[str, int] = {}
    for m in re.finditer(r"(?m)^\s*(?:pub(?:\(crate\))? )?fn ([a-z_][a-z0-9_]*)", text):
        name = m.group(1)
        i = m.end()
        n = len(text)
        while i < n and text[i] != "(":
            i += 1
        if i >= n:
            continue
        inner, _ = paren_block(text, i)
        if inner is None:
            continue
        args = [p for p in split_top_level(inner) if p.strip() and not _is_receiver(p)]
        ar.setdefault(name, len(args))
    return ar


def call_inner(rest: str) -> str | None:
    """rest is the text starting right after a method name. Skip whitespace /
    optional turbofish <...>; if a call `(` follows, return its inner arg
    text. None if not a call / unbalanced."""
    k = 0
    n = len(rest)
    while k < n and rest[k] in " \t":
        k += 1
    if k < n and rest[k] == "<":
        depth = 0
        k += 1
        while k < n:
            if rest[k] == "<":
                depth += 1
            elif rest[k] == ">":
                depth -= 1
                if depth == 0:
                    k += 1
                    break
            k += 1
        while k < n and rest[k] in " \t":
            k += 1
    if k >= n or rest[k] != "(":
        return None
    inner, _ = paren_block(rest, k)
    return inner


def enum_variant_fields(text: str) -> dict[tuple[str, str], set[str]]:
    """Map (EnumName, VariantName) -> set of field names for struct variants.

    Only variants declared with a `{ field: Type, … }` body are recorded;
    unit/tuple variants are absent. Used to catch initializers that omit a
    declared field (E0063)."""
    out: dict[tuple[str, str], set[str]] = {}
    for em in re.finditer(r"(?m)^\s*(?:pub(?:\(crate\))? )?enum ([A-Z][A-Za-z0-9_]*)", text):
        enum_name = em.group(1)
        i = em.end()
        n = len(text)
        while i < n and text[i] != "{":
            i += 1
        if i >= n:
            continue
        depth, j = 0, i
        while j < n:
            if text[j] == "{":
                depth += 1
            elif text[j] == "}":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        if j >= n:
            continue
        body = text[i + 1 : j]
        for vm in re.finditer(r"([A-Z][A-Za-z0-9_]*)\s*\{", body):
            vname = vm.group(1)
            k = vm.end() - 1
            d, m2 = 0, k
            while m2 < len(body):
                if body[m2] == "{":
                    d += 1
                elif body[m2] == "}":
                    d -= 1
                    if d == 0:
                        break
                m2 += 1
            vbody = body[k + 1 : m2]
            fields = set(
                re.findall(r"(?m)^\s*(?:pub(?:\(crate\))? )?([a-z_][a-z0-9_]*)\s*:", vbody)
            )
            out[(enum_name, vname)] = fields
    return out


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

    # ---- arity check (call arg count vs fn definition) --------------------
    # Catches the class the name-only check above cannot: a call that resolves
    # to a real method but with the wrong number of arguments (e.g. the
    # no-arg `Self::journal()` pointed at a 3-arg writer).
    #
    # Conservative on purpose: a call whose argument list contains a `|`
    # (a closure parameter list, e.g. `self.spawn(move |_tx, _ctx| {…})`) is
    # skipped — counting through closure params reliably needs a real
    # tokenizer. Every plain-arg call (the common + the bug-bearing shape)
    # is checked exactly.
    app_arities: dict[str, int] = {}
    for text in app_text.values():
        for name, a in def_arities(text).items():
            app_arities.setdefault(name, a)
    cfg_arities = def_arities(config_rs)
    arity_mismatch: list[str] = []
    arity_checked = 0
    arity_skipped = 0

    def check_call(fname: str, text: str, pos: int, label: str, want: int) -> None:
        nonlocal arity_checked, arity_skipped
        inner = call_inner(text[pos:])
        if inner is None:
            return  # not a call (field access) or unbalanced
        if "|" in inner:
            arity_skipped += 1  # closure arg — can't reliably count
            return
        got = len([p for p in split_top_level(inner) if p.strip()])
        arity_checked += 1
        if got != want:
            line_no = text[:pos].count("\n") + 1
            arity_mismatch.append(f"{fname}:{line_no}: {label} got {got} arg(s), def has {want}")

    for fname, text in app_text.items():
        for m in re.finditer(r"(?<![\w.])self\.([a-z_][a-z0-9_]*)\b", text):
            ident = m.group(1)
            if ident in ("cfg", "draft"):
                continue
            if ident in app_arities:
                check_call(fname, text, m.end(), f"self.{ident}()", app_arities[ident])
            elif ident in cfg_arities:
                check_call(fname, text, m.end(), f"self.{ident}()", cfg_arities[ident])
        for m in re.finditer(r"Self::([a-z_][a-z0-9_]*)\b", text):
            ident = m.group(1)
            if ident in app_arities:
                check_call(fname, text, m.end(), f"Self::{ident}()", app_arities[ident])
        for m in re.finditer(r"(?<![\w.])self\.(cfg|draft)\.([a-z_][a-z0-9_]*)\b", text):
            ident = m.group(2)
            if ident in cfg_arities:
                check_call(
                    fname, text, m.end(),
                    f"self.{m.group(1)}.{ident}()", cfg_arities[ident],
                )
    if arity_mismatch:
        report("method calls with wrong arg count (arity)", sorted(set(arity_mismatch)))
        problems += 1
    else:
        print(
            f"arity check: {arity_checked} calls match, {arity_skipped} closure-args skipped"
        )

    # ---- struct-variant initializer completeness (E0063) ------------------
    # The class that has repeatedly reached the user's Windows build: a
    # `Msg::Checked { … }` construction that omits a declared field. Only
    # real initializers are checked — a `Variant {..} =>` / `let Variant {..} =`
    # pattern (followed by `=`) is skipped, and a `..` rest pattern may omit.
    variant_fields: dict[tuple[str, str], set[str]] = {}
    for text in app_text.values():
        for k, v in enum_variant_fields(text).items():
            variant_fields.setdefault(k, v)
    for p in (ROOT / "src").glob("*.rs"):
        for k, v in enum_variant_fields(load(p)).items():
            variant_fields.setdefault(k, v)
    incomplete: list[str] = []
    for fname, text in app_text.items():
        for m in re.finditer(r"([A-Z][A-Za-z0-9_]*)::([A-Z][A-Za-z0-9_]*)\s*\{", text):
            declared = variant_fields.get((m.group(1), m.group(2)))
            if not declared:
                continue
            k = m.end() - 1
            n = len(text)
            d, j = 0, k
            while j < n:
                if text[j] == "{":
                    d += 1
                elif text[j] == "}":
                    d -= 1
                    if d == 0:
                        break
                j += 1
            if j >= n:
                continue
            body = text[k + 1 : j]
            if text[j + 1 :].lstrip()[:1] == "=":  # a match/let pattern, not a value
                continue
            parts = split_top_level(body)
            if any(p.strip() in ("..", "..Default::default()") for p in parts):
                continue  # rest pattern: omission allowed
            provided = set()
            for part in parts:
                ps = part.strip()
                pm = re.match(r"([a-z_][a-z0-9_]*)\s*:", ps)
                if pm:
                    provided.add(pm.group(1))
                elif re.fullmatch(r"[a-z_][a-z0-9_]*", ps):
                    provided.add(ps)  # field shorthand: `x` == `x: x`
            missing = declared - provided
            if missing:
                line_no = text[: m.start()].count("\n") + 1
                incomplete.append(
                    f"{fname}:{line_no}: {m.group(1)}::{m.group(2)}{{..}} missing {sorted(missing)}"
                )
    if incomplete:
        report("struct-variant initializer missing declared field", sorted(set(incomplete)))
        problems += 1
    else:
        print("struct-variant initializers: all fields present (or .. used)")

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
