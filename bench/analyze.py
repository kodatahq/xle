"""Compare an original .xlsx with an edited copy and report what survived.

Stdlib only, engine-neutral (does not use any of the benchmarked libraries).

Usage: python -I analyze.py <original> <edited> <sheet> <cell> <expected-value>
Prints one JSON object.
"""

import json
import posixpath
import re
import sys
import zipfile
import xml.etree.ElementTree as ET
from pyexpat import ParserCreate

NS_ANY = rb"(?:[A-Za-z_][\w.-]*:)?"

# ---------------------------------------------------------------- package utils


def norm(name):
    return name.replace("\\", "/").lstrip("/")


class Pkg:
    def __init__(self, path):
        self.z = zipfile.ZipFile(path)
        self.names = {}
        for info in self.z.infolist():
            if not info.is_dir():
                self.names.setdefault(norm(info.filename).lower(), info.filename)

    def has(self, name):
        return norm(name).lower() in self.names

    def read(self, name):
        real = self.names.get(norm(name).lower())
        return self.z.read(real) if real else None

    def parts(self):
        return sorted(norm(n) for n in self.names.values())


def rels_path(part):
    d, f = posixpath.split(part)
    return posixpath.join(d, "_rels", f + ".rels")


REL_RE = re.compile(rb"<" + NS_ANY + rb"Relationship\b([^>]*)>")
ATTR_RE = re.compile(rb'([\w:]+)\s*=\s*("([^"]*)"|\'([^\']*)\')')


def attrs(raw):
    out = {}
    for m in ATTR_RE.finditer(raw):
        v = m.group(3) if m.group(3) is not None else m.group(4)
        out[m.group(1).decode()] = unescape(v.decode("utf-8", "replace"))
    return out


def unescape(s):
    if "&" not in s:
        return s
    s = re.sub(r"&#x([0-9a-fA-F]+);", lambda m: chr(int(m.group(1), 16)), s)
    s = re.sub(r"&#(\d+);", lambda m: chr(int(m.group(1))), s)
    return s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", '"').replace("&apos;", "'").replace("&amp;", "&")


def rels(pkg, part):
    data = pkg.read(rels_path(part))
    if data is None:
        return []
    out = []
    for m in REL_RE.finditer(data):
        a = attrs(m.group(1))
        tgt = a.get("Target", "")
        ext = a.get("TargetMode") == "External"
        if not ext:
            if tgt.startswith("/"):
                tgt = norm(tgt)
            else:
                tgt = posixpath.normpath(posixpath.join(posixpath.dirname(part), tgt))
        out.append((a.get("Type", ""), tgt, ext))
    return out


def workbook_part(pkg):
    for typ, tgt, ext in rels(pkg, ""):
        if typ.endswith("/officeDocument") and not ext:
            return tgt
    return "xl/workbook.xml"


SHEET_RE = re.compile(rb"<" + NS_ANY + rb"sheet\b([^>]*)/?>")


def sheets(pkg):
    """[(name, part or None, kind)] in workbook order."""
    wbp = workbook_part(pkg)
    wb = pkg.read(wbp) or b""
    rmap = {}
    data = pkg.read(rels_path(wbp)) or b""
    for m in REL_RE.finditer(data):
        a = attrs(m.group(1))
        tgt = a.get("Target", "")
        tgt = norm(tgt) if tgt.startswith("/") else posixpath.normpath(posixpath.join(posixpath.dirname(wbp), tgt))
        rmap[a.get("Id")] = (a.get("Type", ""), tgt)
    out = []
    for m in SHEET_RE.finditer(wb):
        a = attrs(m.group(1))
        rid = next((v for k, v in a.items() if k.endswith(":id")), None)
        typ, tgt = rmap.get(rid, ("", None))
        kind = typ.rsplit("/", 1)[-1] if typ else "?"
        out.append((a.get("name"), tgt, kind))
    return out


# ---------------------------------------------------------------- features


def count(pattern, data):
    return len(re.findall(pattern, data)) if data else 0


def el(name):
    return rb"<" + NS_ANY + name + rb"[\s/>]"


SHEET_FEATURES = {
    "cfRules": el(rb"cfRule"),
    "dataValidations": el(rb"dataValidation"),
    "mergeCells": el(rb"mergeCell"),
    "hyperlinks": el(rb"hyperlink"),
    "sparklines": el(rb"sparkline"),
    "autoFilters": el(rb"autoFilter"),
    "extLst": el(rb"extLst"),
    "sheetProtection": el(rb"sheetProtection"),
    "frozenPanes": rb"<" + NS_ANY + rb"pane\b[^>]*state=\"frozen",
    "dataTableFormulas": rb"t=\"dataTable\"",
}

PART_FEATURES = {
    "charts": r"^xl/charts/chart(ex)?\d*\.xml$",
    "chartsheets": r"^xl/chartsheets/[^/]+\.xml$",
    "drawings": r"^xl/drawings/drawing\d*\.xml$",
    "images": r"^xl/media/",
    "pivotTables": r"^xl/pivotTables/[^/]+\.xml$",
    "pivotCaches": r"^xl/pivotCache/pivotCacheDefinition",
    "tables": r"^xl/tables/[^/]+\.xml$",
    "vba": r"vbaProject\.bin$",
    "embeddings": r"^xl/embeddings/",
    "customXml": r"^customXml/",
    "xmlMaps": r"^xl/xmlMaps\.xml$",
    "slicers": r"^xl/slicers?(Caches)?/",
    "connections": r"^xl/connections\.xml$",
    "externalLinks": r"^xl/externalLinks/[^/]+\.xml$",
    "printerSettings": r"^xl/printerSettings/",
    "theme": r"^xl/theme/",
    "docProps": r"^docProps/",
}


def features(pkg, sheet_list):
    f = {}
    parts = pkg.parts()
    for k, pat in PART_FEATURES.items():
        f[k] = sum(1 for p in parts if re.search(pat, p, re.I))
    comments = 0
    for p in parts:
        if re.search(r"^xl/(comments/)?comments?\d*\.xml$|^xl/threadedComments/", p, re.I):
            comments += count(el(rb"comment") + rb"|" + el(rb"threadedComment"), pkg.read(p))
    f["comments"] = comments
    wb = pkg.read(workbook_part(pkg)) or b""
    f["sheets"] = count(el(rb"sheet"), wb)
    f["definedNames"] = count(el(rb"definedName"), wb)
    for k in SHEET_FEATURES:
        f[k] = 0
    for _, part, kind in sheet_list:
        if part and kind == "worksheet":
            data = pkg.read(part)
            for k, pat in SHEET_FEATURES.items():
                f[k] += count(pat, data)
    return f


# ---------------------------------------------------------------- styles


BUILTIN_NUMFMT = {
    0: "General", 1: "0", 2: "0.00", 3: "#,##0", 4: "#,##0.00", 9: "0%", 10: "0.00%", 11: "0.00E+00",
    12: "# ?/?", 13: "# ??/??", 14: "mm-dd-yy", 15: "d-mmm-yy", 16: "d-mmm", 17: "mmm-yy", 18: "h:mm AM/PM",
    19: "h:mm:ss AM/PM", 20: "h:mm", 21: "h:mm:ss", 22: "m/d/yy h:mm", 37: "#,##0 ;(#,##0)",
    38: "#,##0 ;[Red](#,##0)", 39: "#,##0.00;(#,##0.00)", 40: "#,##0.00;[Red](#,##0.00)", 45: "mm:ss",
    46: "[h]:mm:ss", 47: "mmss.0", 48: "##0.0E+0", 49: "@",
}


def local(tag):
    return tag.rsplit("}", 1)[-1]


DEFAULT_ATTRS = {
    # element: {attr: default value} — explicit defaults are equivalent to absent ones.
    "protection": {"locked": "1", "hidden": "0"},
    "alignment": {"horizontal": "general", "vertical": "bottom", "wrapText": "0", "shrinkToFit": "0", "indent": "0", "textRotation": "0"},
    "patternFill": {"patternType": "none"},
    "u": {"val": "single"},
    "border": {"diagonalUp": "0", "diagonalDown": "0", "outline": "1"},
}


def canon(e):
    """Canonical string for a style element: names, attributes and children,
    order-insensitive, with boolean spellings and explicit defaults normalized."""
    if e is None:
        return ""
    tag = local(e.tag)
    attrs_ = {}
    for k, v in e.attrib.items():
        k = local(k)
        v = {"true": "1", "false": "0"}.get(v, v)
        if k == "rgb":
            v = v.lstrip("#").upper()
            v = ("FF" + v) if len(v) == 6 else v
        else:
            try:
                v = f"{float(v):.12g}"  # 11.0 == 11, long tints compared to 12 digits
            except ValueError:
                pass
        attrs_[k] = v
    if tag == "patternFill":
        attrs_.setdefault("patternType", "none")
        if attrs_["patternType"] == "none":
            return "patternFill(none)"
    if tag in ("b", "i", "strike", "outline", "shadow", "condense", "extend") and attrs_.get("val") == "0":
        return ""
    if tag == "family" and attrs_.get("val") == "0":
        return ""  # 0 = "not applicable", same as absent
    if tag == "charset" and "val" not in attrs_:
        return ""  # empty <charset/> carries no information
    if attrs_.get("val") == "1" and tag != "u":
        attrs_.pop("val")
    for k, d in DEFAULT_ATTRS.get(tag, {}).items():
        if attrs_.get(k) == d:
            attrs_.pop(k)
    if tag == "color" and attrs_ == {"auto": "1"}:
        return ""  # automatic colour == no colour
    kids = sorted(c for c in (canon(c) for c in e) if c)
    if tag in ("protection", "alignment") and not attrs_ and not kids:
        return ""
    return tag + "(" + ",".join(f"{k}={v}" for k, v in sorted(attrs_.items())) + ")[" + ",".join(kids) + "]"


def style_table(pkg):
    data = pkg.read("xl/styles.xml")
    if data is None:
        for typ, tgt, ext in rels(pkg, workbook_part(pkg)):
            if typ.endswith("/styles"):
                data = pkg.read(tgt)
    if not data:
        return []
    try:
        root = ET.fromstring(data)
    except ET.ParseError:
        return []
    def find(name):
        for c in root:
            if local(c.tag) == name:
                return c
        return None
    numfmts = dict(BUILTIN_NUMFMT)
    nf = find("numFmts")
    if nf is not None:
        for c in nf:
            try:
                numfmts[int(c.attrib.get("numFmtId"))] = c.attrib.get("formatCode")
            except (TypeError, ValueError):
                pass
    def lst(name):
        e = find(name)
        return [canon(c) for c in e] if e is not None else []
    fonts, fills, borders = lst("fonts"), lst("fills"), lst("borders")
    def nf_norm(code):
        # "\ " and "\," display exactly like " " and ",": compare without the escape.
        return re.sub(r"\\([ ,\-()/:])", r"\1", code) if code else code
    numfmts = {k: nf_norm(v) for k, v in numfmts.items()}
    out = []
    xfs = find("cellXfs")
    for xf in (xfs if xfs is not None else []):
        def idx(attr, table):
            try:
                return table[int(xf.attrib.get(attr, 0))]
            except (ValueError, IndexError):
                return "?"
        try:
            nfid = int(xf.attrib.get("numFmtId", 0))
        except ValueError:
            nfid = 0
        align = prot = ""
        for c in xf:
            if local(c.tag) == "alignment":
                align = canon(c)
            elif local(c.tag) == "protection":
                prot = canon(c)
        out.append((numfmts.get(nfid, f"id{nfid}"), idx("fontId", fonts), idx("fillId", fills), idx("borderId", borders), align, prot))
    return out


# ---------------------------------------------------------------- cells

ROW_RE = re.compile(rb"<" + NS_ANY + rb"row\b([^>]*?)(/>|>(.*?)</" + NS_ANY + rb"row>)", re.S)
CELL_RE = re.compile(rb"<" + NS_ANY + rb"c\b([^>]*?)(/>|>(.*?)</" + NS_ANY + rb"c>)", re.S)
V_RE = re.compile(rb"<" + NS_ANY + rb"v>(.*?)</" + NS_ANY + rb"v>", re.S)
F_RE = re.compile(rb"<" + NS_ANY + rb"f\b")
T_RE = re.compile(rb"<" + NS_ANY + rb"t(?:\s[^>]*)?>(.*?)</" + NS_ANY + rb"t>", re.S)
RPH_RE = re.compile(rb"<" + NS_ANY + rb"rPh\b.*?</" + NS_ANY + rb"rPh>", re.S)
SI_RE = re.compile(rb"<" + NS_ANY + rb"si\b[^>]*?(?:/>|>(.*?)</" + NS_ANY + rb"si>)", re.S)
REF_RE = re.compile(rb"\br=\"\$?([A-Za-z]+)\$?(\d+)\"")
A_T = re.compile(rb"\bt=\"(\w+)\"")
A_S = re.compile(rb"\bs=\"(\d+)\"")
XSTR = re.compile(r"_x([0-9A-Fa-f]{4})_")


def col_num(letters):
    n = 0
    for ch in letters.upper():
        n = n * 26 + (ch - 64 if isinstance(ch, int) else ord(ch) - 64)
    return n


def eol(raw):
    """XML end-of-line handling: literal CR LF / CR in markup are read as LF
    by every conforming parser (escaped &#13; or _x000D_ survive)."""
    return raw.replace(b"\r\n", b"\n").replace(b"\r", b"\n")


def text_of(body):
    body = eol(RPH_RE.sub(b"", body))
    return XSTR.sub(lambda m: chr(int(m.group(1), 16)), unescape(b"".join(T_RE.findall(body)).decode("utf-8", "replace")))


def shared_strings(pkg):
    path = None
    for typ, tgt, ext in rels(pkg, workbook_part(pkg)):
        if typ.endswith("/sharedStrings"):
            path = tgt
    data = pkg.read(path) if path else None
    if not data:
        return []
    return [text_of(m.group(1) or b"") for m in SI_RE.finditer(data)]


def iter_cells(data, sst):
    """Yield ((row, col), value, has_formula, style_index) in document order."""
    rown = 0
    for rm in ROW_RE.finditer(data):
        ra = rm.group(1)
        m = re.search(rb"\br=\"(\d+)\"", ra)
        rown = int(m.group(1)) if m else rown + 1
        coln = 0
        body = rm.group(3) or b""
        for cm in CELL_RE.finditer(body):
            ca = cm.group(1)
            m = REF_RE.search(ca)
            coln = col_num(m.group(1).decode()) if m else coln + 1
            inner = cm.group(3) or b""
            t = A_T.search(ca)
            t = t.group(1).decode() if t else "n"
            s = A_S.search(ca)
            s = int(s.group(1)) if s else 0
            vm = V_RE.search(inner)
            v = unescape(eol(vm.group(1)).decode("utf-8", "replace")) if vm else None
            if t == "s":
                try:
                    val = ("s", sst[int(v)])
                except (TypeError, ValueError, IndexError):
                    val = None
            elif t == "inlineStr":
                val = ("s", text_of(inner))
            elif t == "str":
                val = ("s", XSTR.sub(lambda m: chr(int(m.group(1), 16)), v)) if v is not None else None
            elif t == "b":
                val = ("b", v.strip() in ("1", "true")) if v is not None else None
            elif t == "e":
                val = ("e", v) if v is not None else None
            elif t == "d":
                val = ("d", v) if v is not None else None
            else:
                try:
                    val = ("n", float(f"{float(v):.12g}")) if v not in (None, "") else None
                except ValueError:
                    val = ("s", v)
            if val == ("s", ""):
                val = None
            yield (rown, coln), val, bool(F_RE.search(inner)), s


def compare_sheet(orig, out, osst, nsst, ostyles, nstyles, skip):
    """Merge-walk both sheets (rows are in ascending order per the spec)."""
    res = {"cells": 0, "valueLost": 0, "valueChanged": 0, "precisionLoss": 0, "formulaLost": 0, "styled": 0, "styleChanged": 0}
    gen_o = iter_cells(orig, osst)
    gen_n = iter_cells(out, nsst)
    cur_n = next(gen_n, None)
    buffered = {}

    def style_sig(table, i):
        return table[i] if 0 <= i < len(table) else None

    for key, val, has_f, s in gen_o:
        # advance the output iterator up to key
        while cur_n is not None and cur_n[0] < key:
            buffered[cur_n[0]] = cur_n
            cur_n = next(gen_n, None)
        if cur_n is not None and cur_n[0] == key:
            n = cur_n
            cur_n = next(gen_n, None)
        else:
            n = buffered.pop(key, None)
        if len(buffered) > 100000:  # output not sorted; keep memory bounded
            buffered.clear()
        if key == skip or (isinstance(skip, (set, frozenset)) and key in skip):
            continue
        osig = style_sig(ostyles, s)
        if val is not None or has_f:
            res["cells"] += 1
        if n is None:
            if val is not None and not has_f:
                res["valueLost"] += 1
            if has_f:
                res["formulaLost"] += 1
            if s != 0 and osig is not None and osig != style_sig(ostyles, 0):
                res["styled"] += 1
                res["styleChanged"] += 1
            continue
        _, nval, nf, ns = n
        if has_f and not nf:
            res["formulaLost"] += 1
        elif not has_f and val is not None:
            if nval is None:
                res["valueLost"] += 1
            elif nval != val:
                if val[0] == "n" and nval[0] == "n" and abs(nval[1] - val[1]) <= 1e-6 * max(abs(val[1]), 1e-300):
                    res["precisionLoss"] += 1  # same number, fewer significant digits
                else:
                    res["valueChanged"] += 1
        if osig is not None:
            res["styled"] += 1
            if osig != style_sig(nstyles, ns):
                res["styleChanged"] += 1
    return res


def find_cell(data, sst, target):
    for key, val, has_f, s in iter_cells(data, sst):
        if key == target:
            return val
    return None


# ---------------------------------------------------------------- integrity


CT_DEFAULT = re.compile(rb"<" + NS_ANY + rb"Default\b([^>]*)>")
CT_OVERRIDE = re.compile(rb"<" + NS_ANY + rb"Override\b([^>]*)>")


def integrity(pkg):
    out = {"malformedXml": [], "danglingRels": [], "noContentType": []}
    ct = pkg.read("[Content_Types].xml") or b""
    defaults = {attrs(m.group(1)).get("Extension", "").lower() for m in CT_DEFAULT.finditer(ct)}
    overrides = {norm(attrs(m.group(1)).get("PartName", "")).lower() for m in CT_OVERRIDE.finditer(ct)}
    names = set(p.lower() for p in pkg.parts())
    for p in pkg.parts():
        lp = p.lower()
        if lp == "[content_types].xml":
            continue
        ext = lp.rsplit(".", 1)[-1] if "." in lp else ""
        if lp not in overrides and ext not in defaults:
            out["noContentType"].append(p)
        if lp.endswith((".xml", ".rels")):
            parser = ParserCreate()
            try:
                data = pkg.read(p)
                for i in range(0, len(data), 1 << 24):
                    parser.Parse(data[i:i + (1 << 24)], False)
                parser.Parse(b"", True)
            except Exception:  # noqa: BLE001
                out["malformedXml"].append(p)
        if lp.endswith(".rels"):
            d = posixpath.dirname(posixpath.dirname(p))
            src = posixpath.join(d, posixpath.basename(p)[:-5])
            for typ, tgt, ext in rels(pkg, src if d or posixpath.basename(p) != ".rels" else ""):
                if not ext and tgt.lower() not in names and not tgt.endswith("/"):
                    out["danglingRels"].append(f"{p} -> {tgt}")
    return out


TAG_RE = re.compile(rb"<([A-Za-z_][\w.-]*:)?([A-Za-z_][\w.-]*)([^>]*)>")
ATTR_NAME_RE = re.compile(rb"\s(?:[A-Za-z_][\w.-]*:)?([A-Za-z_][\w.-]*)\s*=")


def vocabulary(pkg, limit=64 << 20):
    """Local names of every element and attribute used in the package's XML
    parts (docProps and calcChain excluded). Used to detect content that an
    engine silently dropped *inside* parts it rewrote."""
    names = set()
    for p in pkg.parts():
        lp = p.lower()
        if not lp.endswith((".xml", ".rels", ".vml")) or lp.startswith("docprops/") or "calcchain" in lp:
            continue
        info = pkg.z.getinfo(pkg.names[lp])
        if info.file_size > limit:
            continue
        for m in TAG_RE.finditer(pkg.read(p)):
            el_name = m.group(2).decode("utf-8", "replace")
            names.add("<" + el_name)
            for a in ATTR_NAME_RE.findall(m.group(3)):
                if a != b"xmlns":
                    names.add(el_name + "@" + a.decode("utf-8", "replace"))
    return names


def category(part):
    p = part.lower()
    for k, pat in PART_FEATURES.items():
        if re.search(pat, p, re.I):
            return k
    if re.search(r"comments|vmldrawing", p):
        return "comments"
    if "/worksheets/" in p:
        return "worksheets"
    if p.endswith(".rels"):
        return "rels"
    return "other"


def main():
    orig_path, out_path, sheet, cell, expected = sys.argv[1:6]
    m = re.match(r"([A-Za-z]+)(\d+)$", cell)
    target = (int(m.group(2)), col_num(m.group(1)))
    o = Pkg(orig_path)
    try:
        n = Pkg(out_path)
    except Exception as e:  # noqa: BLE001
        print(json.dumps({"validZip": False, "error": str(e)[:200]}))
        return
    osheets, nsheets = sheets(o), sheets(n)
    res = {"validZip": True}
    op, np_ = set(o.parts()), set(n.parts())
    op_l = {p.lower(): p for p in op}
    np_l = {p.lower() for p in np_}
    lost = sorted(p for l, p in op_l.items() if l not in np_l and not l.endswith("calcchain.xml"))
    res["partsOrig"] = len(op)
    res["partsOut"] = len(np_)
    res["lostParts"] = lost
    cats = {}
    for p in lost:
        c = category(p)
        cats[c] = cats.get(c, 0) + 1
    res["lostByCategory"] = cats
    identical = 0
    for l, p in op_l.items():
        if l in np_l and o.read(p) == n.read(p):
            identical += 1
    res["identicalParts"] = identical
    res["featuresOrig"] = features(o, osheets)
    res["featuresOut"] = features(n, nsheets)
    res["integrity"] = integrity(n)
    res["xmlNamesLost"] = sorted(vocabulary(o) - vocabulary(n))

    osst, nsst = shared_strings(o), shared_strings(n)
    ost, nst = style_table(o), style_table(n)
    npart = {name: part for name, part, kind in nsheets if kind == "worksheet"}
    totals = {"cells": 0, "valueLost": 0, "valueChanged": 0, "precisionLoss": 0, "formulaLost": 0, "styled": 0, "styleChanged": 0, "sheetsMissing": 0}
    for name, part, kind in osheets:
        if kind != "worksheet" or not part:
            continue
        odata = o.read(part)
        ndata = n.read(npart[name]) if name in npart else None
        if odata is None:
            continue
        if ndata is None:
            totals["sheetsMissing"] += 1
            ndata = b""
        r = compare_sheet(odata, ndata, osst, nsst, ost, nst, target if name == sheet else None)
        for k, v in r.items():
            totals[k] += v
        del odata, ndata
    res["cells"] = totals
    edited = find_cell(n.read(npart[sheet]) or b"", nsst, target) if sheet in npart else None
    res["editOk"] = edited == ("s", expected)
    print(json.dumps(res))


if __name__ == "__main__":
    main()
