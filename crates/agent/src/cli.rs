//! `xle`: command line for agents and scripts. Pure filesystem, no network.

use crate::util::{E, R};
use serde_json::{json, Value};
use std::io::Read;

/// What xle does, in one sentence. The same sentence is used in the README, the plugin
/// manifests, the skill, the MCP server instructions and the docs (checked by
/// scripts/docs/check-docs.mjs).
pub const DESCRIPTION: &str = "xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows you what changed.";

pub const USAGE: &str = "\
xle edits Excel files (.xlsx, .xlsm) without breaking them: it changes only the cells you
ask for, keeps charts, pivot tables, macros and formatting exactly as they were, and shows
you what changed.

START HERE
  xle summary report.xlsx                     what is in the workbook (sheets, tables, charts)
  xle read report.xlsx 'Sheet1!A1:D10'        the cells (add --formulas to see formulas)
  xle set report.xlsx -o new.xlsx B2=42       change cells and write a copy; the output
                                              proves nothing else changed
  xle diff report.xlsx new.xlsx               what changed between two files
  xle new budget.xlsx A1=Item B1=Cost         a new workbook from scratch
  xle import data.csv -o data.xlsx --header   a CSV as a workbook
  xle COMMAND --help                          help for one command
  Edits never touch the input file: -o writes a new file, --in-place overwrites it.
  Guides and examples: docs/README.md in the xle repository.

USAGE
  xle summary FILE [--json]
  xle read    FILE [TARGET] [--sheet S] [--formulas] [--formats] [--styles] [--records|--grid]
                   [--max-cells N] [--offset N] [--json]
  xle set     FILE (-o OUT | --in-place) [--sheet S] [ASSIGN...] [--edits JSON|@FILE|-]
                   [--as-values] [--no-recalc] [--no-extend-tables] [--dry-run] [--json]
                   formula results are computed and stored (what recalc does); --no-recalc
                   leaves them to Excel. A value written just right of a table (or just below
                   one without a totals row) grows the table, as Excel does; --no-extend-tables
                   leaves tables as they are. --as-values: compute the formulas you write and store their results as
                   values (Paste Values), e.g. 'B2:B900==PROPER(TRIM(A2))'; refused, with
                   nothing written, if any result cannot be computed with confidence
  xle fill    FILE (-o OUT | --in-place) [--sheet S] [KEY=VALUE...] [--values JSON|@FILE|-]
                   [--no-recalc] [--no-extend-tables] [--dry-run] [--json]
  xle fill-down  FILE (-o OUT | --in-place) RANGE [FORMULA] [--sheet S] [--no-extend-tables] [--dry-run] [--json]
  xle fill-right FILE (-o OUT | --in-place) RANGE [FORMULA] [--sheet S] [--no-extend-tables] [--dry-run] [--json]
  xle add-sheet  FILE (-o OUT | --in-place) NAME [--before S | --after S] [ASSIGN...] [--edits JSON]
  xle copy-sheet FILE (-o OUT | --in-place) SOURCE NAME [--before S | --after S]
  xle name    FILE (-o OUT | --in-place) NAME (REFERS_TO | --remove [--force]) [--scope SHEET]
                  define a name or point it elsewhere (Name Manager): Inputs!B2 or B2:B9 become
                  absolute (Inputs!$B$2); 0.2 or '=SUM(Sales!B:B)' are kept. --scope makes it local
                  to a sheet. --remove refuses while formulas, rules or charts use the name
                  (--force: they show #NAME?, as in Excel). Formulas using it are recalculated
  xle note    FILE (-o OUT | --in-place) CELL TEXT [CELL TEXT...] [--author NAME] [--sheet S]
                  add a note (Review > New Note) or replace its text; --remove CELL... deletes.
                  Cells with a threaded comment are refused
  xle table   FILE (-o OUT | --in-place) RANGE [--name N] [--style TableStyleMedium2] [--totals]
                  Insert > Table: RANGE has the column names in its first row (or give one cell
                  and the block around it is used). --totals adds a totals row under the data
                  (Total, and a SUBTOTAL sum under the last column, as Excel does)
  xle rows    FILE (-o OUT | --in-place) ROWS... (--hide | --unhide | --height N|default)
                  ROWS is Sheet!3:5, 7, or a range (its rows); rows with no cells get one
  xle hide-sheet FILE (-o OUT | --in-place) NAME [--very]   --very: only VBA can show it again;
                  the last visible sheet cannot be hidden; hiding the active sheet activates the first visible one
  xle unhide-sheet FILE (-o OUT | --in-place) NAME
  xle link    FILE (-o OUT | --in-place) CELL TARGET [--text T] [--tooltip T] [--no-style] [--sheet S]
                  Insert > Link: TARGET is https://…, mailto:…, or a place ('Sheet 2'!A1, a name);
                  an empty cell shows TARGET; --remove CELL... deletes links
  xle image   FILE (-o OUT | --in-place) PICTURE --at Sheet!E2 [--width PX] [--height PX]
                  [--name N] [--alt TEXT]   Insert > Pictures (PNG, JPEG, GIF); one of width/height
                  keeps the proportions; features lists pictures
  xle rename-sheet FILE (-o OUT | --in-place) OLD NEW   every reference follows (formulas,
                  names, charts, pivots, links); INDIRECT text and VBA are reported, not changed
  xle new     OUT [ASSIGN...] [--sheets 'Summary,Data'] [--edits JSON] [STYLE] [--force]
                  a new workbook from scratch (bare cells go to the first sheet)
  xle import  SRC.xls|.xlsb|.ods -o OUT.xlsx   values, formulas, merges, names, hidden sheets;
                  reports what is not carried over (formatting, charts, macros, …)
  xle import  SRC.csv -o OUT.xlsx [--sheet NAME] [--into BOOK.xlsx] [--delimiter ,|;|tab|auto]
                  [--encoding utf-8|utf-16|latin1] [--decimal-comma | --decimal-point] [--text] [--header] [--force]
  xle export-csv FILE [TARGET] -o OUT.csv|- [--sheet S] [--delimiter ,] [--bom]
  xle validate FILE (-o OUT | --in-place) RANGE... (--list 'Yes,No' | --list 'Lists!A2:A9' |
                  --whole 1:100 | --decimal '>=0' | --date 2025-01-01..2025-12-31 |
                  --text-length '<=50' | --custom '=COUNTIF(A:A,A2)=1') [--prompt TEXT]
                  [--error TEXT] [--style stop|warning|information] [--no-blank] [--replace]
                  (or --remove)
  xle cond-format FILE (-o OUT | --in-place) RANGE... RULE [--fill C] [--color C] [--bold]
                  RULE: --when '>100' | --when 'between 1 and 5' | --when '=\"Done\"' |
                  --formula '=$C2>$D2' | --contains TEXT | --duplicates | --unique |
                  --top N | --bottom N [--percent] | --above-average | --below-average |
                  --color-scale [--scale-colors red,yellow,green] | --data-bar [--bar-color C]
                  (or --remove); highlight default: light red fill, dark red text
  xle chart   FILE (-o OUT | --in-place) DATA [--type column|bar|line|pie|scatter] [--title T]
                  [--at Sheet!E2] [--size-cells 8x15] [--no-legend]   DATA like Sales!A1:C13: a text
                  first row names the series, a text/date first column holds the categories
  xle delete-sheet FILE (-o OUT | --in-place) NAME [--force]   refused while formulas, names,
                  charts, pivots, rules or links use the sheet; --force turns references in
                  formulas and names into #REF! (as Excel does) and lists them
  xle style   FILE (-o OUT | --in-place) TARGET... [STYLE]   format cells, values untouched
  xle columns FILE (-o OUT | --in-place) COLS... (--width N | --autofit | --hide | --unhide)
                  COLS is Sheet!B:D, B, or a range (autofit measures only its rows)
  xle freeze  FILE (-o OUT | --in-place) CELL|none [--sheet S]   B2 keeps row 1 and column A
                  visible, A2 row 1 only, none unfreezes
  xle merge   FILE (-o OUT | --in-place) RANGE... [--center] [--discard]
  xle sort    FILE (-o OUT | --in-place) RANGE --by COL[:desc][,COL2...] [--header] [--desc]
                  sort the rows of a range (Data > Sort): rows move whole, formulas follow,
                  blanks last; --header keeps the first row and lets --by name its columns
  xle unmerge FILE (-o OUT | --in-place) RANGE... [--fill]   --fill copies the top-left value into
                  every cell of each unmerged range (a formula: =<top-left cell>)
  xle calc    FILE [TARGET...] [ASSIGN...] [--sheet S] [--edits JSON] [--json]
  xle recalc  FILE (-o OUT | --in-place) [--json]
  xle insert-rows FILE (-o OUT | --in-place) WHERE [COUNT] [ASSIGN...]   (also delete-rows,
                  insert-cols, delete-cols; WHERE is Sheet!8, Sheet!8:10, Sheet!C or Sheet!C:E)
  xle features FILE [SHEET] [--only KINDS] [--json] comments, merged cells, conditional formats,
                  validations, links, tables, charts (series ranges), pictures, pivots, panes, all names
  xle xml     FILE [PART | CELLS] [--offset N] [--max-chars N]   raw XML, read-only: the part
                  list, a part (paged), or the stored <c> elements of cells (Sheet!A1:B3)
  xle find    FILE TERM... [--sheet S] [--max-cells N]  rows containing every term (text: case-
                  insensitive substring; numbers: equal), with the row's cells labelled by
                  header; streams the sheet, so it works on 100k+ row files
  xle errors  FILE [--json]                         formula cells whose result is an error, #REF!s
  xle audit   FILE [TARGET] [--since BEFORE] [--json]  model checks: double counting, typed numbers
                  among formulas, a formula unlike its neighbours, ranges that stop short,
                  approximate lookups, text in arithmetic, links to a differently labelled row
                  or period, broken colour coding. --since: only what is new vs BEFORE
  xle model   FILE [SHEET] [--max-rows N] [--json]  model map: notes (sign/unit/period conventions),
                  period header, every labelled row (inputs / formulas / links / empty), which
                  sheets feed which, outputs, empty cells that formulas read
  xle check   FILE [--since ORIGINAL] [SHEET] [--json]  self-check of a finished model: audit
                  findings new since ORIGINAL (signs included), then each input feeding the
                  formulas you wrote is raised 10% and the results recomputed: what moves,
                  which way, and what does not move at all
  xle trace   FILE CELL [--dependents] [--depth N]  what a cell reads, or what reads it
  xle goal-seek FILE SET_CELL TO_VALUE CHANGING_CELL  input value that gives a target result (no write)
  xle diff    BEFORE AFTER [--max-cells N] [--json]

TARGET   Table name (Sales), table column (Sales[Amount]), defined name (TaxRate),
         Sheet!A1:D20 ('My sheet'!B2), a sheet name (its used range), or A1:D20 /
         B:D / 3:5 on --sheet (default: first visible worksheet).
ASSIGN   TARGET=VALUE, e.g.  Summary!B2=42   B3==SUM(B1:B2)   TaxRate=0.2   'Q1 Plan'!A1=Hello
         VALUE typing: number, true/false, '=...' formula, empty clears the cell,
         leading apostrophe forces text ('007, '=not a formula); anything else is text.
         A JSON array fills a range: 'A2:A6=[2027,2028,2029,2030,2031]', 'A1:B2=[[1,2],[3,4]]'.
--edits  JSON array: [{\"sheet\":\"S\",\"cell\":\"B2\",\"value\":42}, {\"cell\":\"S!B3\",\"formula\":\"SUM(B1:B2)\"},
         {\"cell\":\"Inputs!D4\",\"value\":{\"date\":\"2025-01-31\"}}, {\"cell\":\"A2:C3\",\"value\":[[1,2,3],[4,5,6]]}]
--values JSON object for fill: {\"CustomerName\":\"Acme\",\"Inputs!B7\":1200,\"Sales[Qty]\":[3,4,5]}

fill-down RANGE [FORMULA]: like Excel's Ctrl+D. With FORMULA (written for the top-left
         cell, e.g. 'C2:C500' '=A2-B2'), every cell gets it with relative references
         adjusted. Without, the first row of RANGE is copied down (formulas adjusted,
         constants copied). fill-right does the same across columns. In set, a formula
         assigned to a range fills it the same way: 'D2:D500==B2*C2'.

add-sheet  adds an empty worksheet (at the end by default) and sets ASSIGN cells on it in
         the same step: xle add-sheet in.xlsx -o out.xlsx 'By Region' A1=Region 'B2==SUMIF(Sales!A:A,A2,Sales!F:F)'
copy-sheet duplicates a worksheet (cells, formats, merges, validation, print setup). Sheets
         with charts, images, tables, comments or pivots are refused, not half-copied.

STYLE    --bold --italic --underline (--no-bold …) --fill COLOR|none --color COLOR
         --format CODE (number format: '0.00%', '#,##0', 'yyyy-mm-dd', General, or a short name:
         integer, number, percent, percent1, percent2, currency, eur, gbp, accounting, date,
         datetime, time, text)
         --font NAME --size PT --align left|center|right|center-across --valign top|center|bottom
         --wrap --border thin|medium|thick|dashed|dotted|double|none [--border-color C]
         [--border-sides top,bottom]
         --like CELL|above|left (start from that cell's style: Sales!B5, or the cell above/left)
         COLOR is hex (FFFF00, #FFFF00) or yellow, red, green, blue, orange, gray, lightgray,
         lightblue, lightgreen, lightyellow, pink. set, fill, add-sheet and insert-rows take
         STYLE too (applied to the cells they write); --edits items take \"style\": {\"bold\": true,
         \"fill\": \"yellow\", \"number_format\": \"0.0%\", \"color\": \"red\", \"like\": \"above\",
         \"size\": 14, \"font\": \"Arial\", \"align\": \"center\", \"wrap\": true, \"border\": \"thin\"}.
         Formats are added as new style records; existing ones never change.
         Example: a total row styled like the row above, bold:
         xle set in.xlsx -o out.xlsx 'Sales!A26=Total' 'Sales!F26==SUM(F2:F25)' --like above --bold

new      creates OUT (refused if it exists, unless --force) and prints what it holds:
         xle new report.xlsx --sheets 'Summary,Data' 'Data!A1=Region' 'Data!B1=Sales' \\
           'Summary!B2==SUM(Data!B:B)' --bold
         Then format, size columns, freeze and merge with the commands below.
import   reads .xls, .xlsb and .ods (with calamine) into a new .xlsx, or CSV/TSV into a new workbook (or, with --into, a new sheet of BOOK, written to
         -o OUT). Encoding and delimiter are detected. Numbers, TRUE/FALSE, ISO dates
         (2024-01-31) and percentages become values; identifiers with leading zeros, numbers
         over 15 digits and ambiguous dates (03/04/2024) stay text; nothing becomes a formula.
         --text keeps every field as text; --header makes row 1 bold, frozen and autofit.
export-csv writes saved values (formula results as last calculated, dates as ISO), UTF-8;
         --bom for Excel. -o - prints to stdout.
merge    keeps the top-left value. Other non-empty cells are refused (Excel would silently
         drop them) unless --discard clears them. --center also centres the text (Merge & Center).
         Merges overlapping a table or another merge are refused.

calc       evaluates formulas without writing anything. TARGETs are cells, ranges, names or
         table columns to report; ASSIGN arguments (A1=5) are applied in memory first, so
         `xle calc in.xlsx Dashboard!B4 'Sales!D2=12'` is a what-if. With no TARGET it lists
         every formula whose value differs from the one saved in the file.
         A value is reported only if it can be trusted: the evaluator must reproduce the
         values Excel saved in the file, implement every function used, and every input
         must be trusted too. Other cells are reported as \"not computed\" with the reason.
recalc     writes the trusted results as cached values (formulas untouched), so tools
         that do not recalculate see current numbers. new, set, fill and fill-down/right
         do the same after their edits (unless --no-recalc).

insert-rows / delete-rows / insert-cols / delete-cols move cells the way Excel does and
         update every reference to them: formulas on all sheets, defined names and print
         areas, conditional formats, validation, merged cells, hyperlinks, autofilter,
         tables, pivot sources, chart series, drawings and comments. ASSIGN arguments are
         applied afterwards (bare cells refer to that sheet), so
         xle insert-rows in.xlsx -o out.xlsx Sales!8 A8=North B8=Glacier C8=120
         inserts and fills a row in one step. Copy formulas into the new row with fill-down.
         New rows take the format of the row above (columns: the column to the left), as in
         Excel; --format-from below|right|none changes that.
         The check proves it: deleting inserted rows again must give back the original.
         Changes that cannot be made safely (table headers, columns inside a table, split
         array formulas, pivot tables below the change, comments on deleted cells) are refused.

set/fill write a new file (atomically) and print the changed cells plus a lossless
         check (diff of input vs output). Untouched parts and cells stay byte-identical.
         Formula results: new/set/fill/fill-down store the computed results of the formulas
         they affect; one that cannot be computed with confidence is listed (\"not computed\")
         and its stale saved value dropped. Excel still recalculates on open (recalc-on-open
         is set). --no-recalc skips both: nothing computed, stale results dropped, no
         recalc-on-open flag.
Exit codes: 0 ok, 1 error, 2 usage error.
";

struct Args {
    pos: Vec<String>,
    flags: std::collections::HashMap<String, String>,
    switches: std::collections::HashSet<String>,
}

const VALUE_FLAGS: &[&str] = &[
    "--sheet",
    "--max-cells",
    "--max-rows",
    "--offset",
    "-o",
    "--out",
    "--edits",
    "--values",
    "--before",
    "--after",
    "--depth",
    "--only",
    "--max-chars",
    "--fill",
    "--color",
    "--format",
    "--like",
    "--format-from",
    "--since",
    "--sheets",
    "--width",
    "--size",
    "--font",
    "--align",
    "--valign",
    "--border",
    "--border-color",
    "--border-sides",
    "--into",
    "--delimiter",
    "--encoding",
    "--list",
    "--whole",
    "--decimal",
    "--date",
    "--text-length",
    "--custom",
    "--prompt",
    "--error",
    "--style",
    "--when",
    "--formula",
    "--contains",
    "--top",
    "--bottom",
    "--scale-colors",
    "--bar-color",
    "--type",
    "--title",
    "--at",
    "--size-cells",
    "--by",
    "--scope",
    "--alt",
    "--text",
    "--tooltip",
    "--height",
    "--name",
    "--author",
];

fn parse(args: &[String]) -> R<Args> {
    let mut a = Args { pos: vec![], flags: Default::default(), switches: Default::default() };
    let mut i = 0;
    while i < args.len() {
        let s = &args[i];
        if s == "--" {
            a.pos.extend(args[i + 1..].iter().cloned());
            break;
        }
        if let Some((k, v)) = s.split_once('=').filter(|(k, _)| k.starts_with("--") && VALUE_FLAGS.contains(k)) {
            a.flags.insert(k.to_string(), v.to_string());
        } else if VALUE_FLAGS.contains(&s.as_str()) && !(s == "--fill" && args.first().is_some_and(|c| c == "unmerge"))
        {
            let v = args.get(i + 1).ok_or_else(|| E(format!("{s} needs a value")))?;
            a.flags.insert(if s == "--out" { "-o".into() } else { s.clone() }, v.clone());
            i += 1;
        } else if s.starts_with("--") && s.len() > 2 {
            a.switches.insert(s.clone());
        } else {
            a.pos.push(s.clone());
        }
        i += 1;
    }
    Ok(a)
}

/// `--bold --italic --no-bold --no-italic --fill C --color C --format CODE --like CELL|above|left`.
fn style_flags(a: &Args) -> R<Option<crate::style::StyleSpec>> {
    let mut s = crate::style::StyleSpec::default();
    if let Some(l) = a.flags.get("--like") {
        s.like = crate::style::parse_like(l);
    }
    if a.switches.contains("--bold") {
        s.change.bold = Some(true);
    }
    if a.switches.contains("--no-bold") {
        s.change.bold = Some(false);
    }
    if a.switches.contains("--italic") {
        s.change.italic = Some(true);
    }
    if a.switches.contains("--no-italic") {
        s.change.italic = Some(false);
    }
    if let Some(c) = a.flags.get("--fill") {
        s.change.fill = Some(if c.eq_ignore_ascii_case("none") { None } else { Some(crate::style::color(c)?) });
    }
    if let Some(c) = a.flags.get("--color") {
        s.change.font_color = Some(crate::style::color(c)?);
    }
    if let Some(f) = a.flags.get("--format") {
        s.change.num_fmt = Some(crate::style::number_format(f));
    }
    if let Some(n) = a.flags.get("--size") {
        let n: f64 = n.parse().map_err(|_| E(format!("--size expects a number of points, got {n:?}")))?;
        s.change.font_size = Some(crate::style::font_size(n)?);
    }
    if let Some(f) = a.flags.get("--font") {
        s.change.font_name = Some(f.clone());
    }
    if a.switches.contains("--underline") {
        s.change.underline = Some(true);
    }
    if a.switches.contains("--no-underline") {
        s.change.underline = Some(false);
    }
    if let Some(x) = a.flags.get("--align") {
        s.change.h_align = Some(crate::style::h_align(x)?);
    }
    if let Some(x) = a.flags.get("--valign") {
        s.change.v_align = Some(crate::style::v_align(x)?);
    }
    if a.switches.contains("--wrap") {
        s.change.wrap = Some(true);
    }
    if a.switches.contains("--no-wrap") {
        s.change.wrap = Some(false);
    }
    if let Some(b) = a.flags.get("--border") {
        s.change.border = crate::style::border(b)?;
    }
    if let Some(x) = a.flags.get("--border-sides") {
        s.change.border_sides = crate::style::sides(&json!(x))?;
        if s.change.border.is_none() {
            s.change.border = Some(Some(("thin".into(), None)));
        }
    }
    if let Some(c) = a.flags.get("--border-color") {
        let c = crate::style::color(c)?;
        match &mut s.change.border {
            Some(Some((_, col))) => *col = Some(c),
            None => s.change.border = Some(Some(("thin".into(), Some(c)))),
            Some(None) => {}
        }
    }
    Ok((!s.is_empty()).then_some(s))
}

/// Give every edit without its own style the command-line style.
fn with_style(edits: &mut [crate::edit::EditSpec], a: &Args) -> Result<(), (i32, E)> {
    if let Some(st) = style_flags(a).map_err(|e| (2, e))? {
        for e in edits.iter_mut().filter(|e| e.style.is_none()) {
            e.style = Some(st.clone());
        }
    }
    Ok(())
}

fn read_file(p: &str) -> R<Vec<u8>> {
    std::fs::read(p).map_err(|e| E(format!("cannot read {p}: {e}")))
}

/// `JSON`, `@file.json`, or `-` for stdin.
fn json_arg(s: &str, stdin: &mut dyn Read) -> R<Value> {
    let text = if s == "-" {
        let mut t = String::new();
        stdin.read_to_string(&mut t)?;
        t
    } else if let Some(p) = s.strip_prefix('@') {
        String::from_utf8(read_file(p)?).map_err(|_| E(format!("{p} is not UTF-8")))?
    } else {
        s.to_string()
    };
    serde_json::from_str(&text).map_err(|e| E(format!("invalid JSON: {e}")))
}

/// Split `TARGET=VALUE`, honoring a quoted sheet name.
fn split_assign(s: &str) -> R<(String, String)> {
    let search_from = if s.starts_with('\'') {
        s.find("'!").map(|i| i + 2).ok_or_else(|| E(format!("bad assignment {s:?}")))?
    } else {
        0
    };
    let i = s[search_from..]
        .find('=')
        .map(|i| i + search_from)
        .ok_or_else(|| E(format!("expected TARGET=VALUE, got {s:?}")))?;
    Ok((s[..i].to_string(), s[i + 1..].to_string()))
}

/// Type a command-line value.
pub fn typed(v: &str) -> Value {
    if v.is_empty() {
        return Value::Null;
    }
    if v.starts_with('=') || v.starts_with('\'') {
        return json!(v); // formula / forced text: handled by the edit layer
    }
    // A JSON array fills a range: 'A2:A4=[1,2,3]', 'A1:B2=[[1,2],[3,4]]'.
    if v.starts_with('[') {
        if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(v) {
            return Value::Array(a);
        }
    }
    match v.to_ascii_lowercase().as_str() {
        "true" => return json!(true),
        "false" => return json!(false),
        _ => {}
    }
    let leading_zero = v.len() > 1 && v.starts_with('0') && !v.starts_with("0.");
    if !leading_zero && v.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')) {
        if let Ok(n) = v.parse::<f64>() {
            if n.is_finite() {
                return crate::util::num(n);
            }
        }
    }
    json!(v)
}

fn write_atomic(path: &str, bytes: &[u8]) -> R<()> {
    let p = std::path::Path::new(path);
    let tmp = p.with_file_name(format!(".{}.xle-tmp", p.file_name().and_then(|f| f.to_str()).unwrap_or("out")));
    std::fs::write(&tmp, bytes).map_err(|e| E(format!("cannot write {}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, p).map_err(|e| E(format!("cannot write {path}: {e}")))?;
    Ok(())
}

fn file_name(p: &str) -> String {
    std::path::Path::new(p).file_name().and_then(|f| f.to_str()).unwrap_or(p).to_string()
}

fn out_json(v: &Value) -> String {
    let mut s = serde_json::to_string(v).unwrap_or_default();
    s.push('\n');
    s
}

/// USAGE from its command list on (the START HERE examples above it are not entries).
fn usage_body() -> &'static str {
    USAGE.find("\nUSAGE\n").map_or(USAGE, |i| &USAGE[i + 1..])
}

/// Command names, as listed in USAGE (`  xle NAME ...`), plus the ones named in passing.
pub fn commands() -> Vec<&'static str> {
    let mut v: Vec<&str> = usage_body()
        .lines()
        .filter_map(|l| l.strip_prefix("  xle "))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|c| c.chars().all(|ch| ch.is_ascii_lowercase() || ch == '-'))
        .collect();
    v.extend(["delete-rows", "insert-cols", "delete-cols"]);
    v.sort_unstable();
    v.dedup();
    v
}

/// The USAGE entry for one command, its notes paragraph if any, and the shared TARGET /
/// ASSIGN / STYLE notes it refers to. None for an unknown command.
pub fn command_help(cmd: &str) -> Option<String> {
    let cmd = match cmd {
        "delete-rows" | "insert-cols" | "delete-cols" => "insert-rows",
        c => c,
    };
    if !commands().contains(&cmd) {
        return None;
    }
    let lines: Vec<&str> = usage_body().lines().collect();
    let mut out = format!("xle {cmd} (all commands: xle --help; guides: docs/README.md)\n\nUSAGE\n");
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let is_entry = l.strip_prefix("  xle ").and_then(|r| r.split_whitespace().next()) == Some(cmd);
        if is_entry {
            out.push_str(l);
            out.push('\n');
            i += 1;
            while i < lines.len() && lines[i].starts_with("    ") && !lines[i].starts_with("  xle ") {
                out.push_str(lines[i]);
                out.push('\n');
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    // Notes paragraphs start at column 0 with the command name ("calc       evaluates …",
    // "set/fill write …", "insert-rows / delete-rows …").
    let mut notes = String::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let head: String = l.chars().take_while(|c| !c.is_whitespace()).collect();
        let names: Vec<&str> = head.split('/').collect();
        if !l.starts_with(' ') && !head.is_empty() && (names.contains(&cmd) || head == cmd) {
            notes.push_str(l);
            notes.push('\n');
            i += 1;
            while i < lines.len() && lines[i].starts_with(' ') && !lines[i].starts_with("  xle ") {
                notes.push_str(lines[i]);
                notes.push('\n');
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    if !notes.is_empty() {
        out.push_str("\nNOTES\n");
        out.push_str(&notes);
    }
    let entry = out.clone();
    for key in ["TARGET", "ASSIGN", "STYLE"] {
        if entry.contains(key) {
            if let Some(p) = lines.iter().position(|l| l.starts_with(key) && l[key.len()..].starts_with(' ')) {
                out.push('\n');
                out.push_str(lines[p]);
                out.push('\n');
                for l in &lines[p + 1..] {
                    if !l.starts_with("         ") {
                        break;
                    }
                    out.push_str(l);
                    out.push('\n');
                }
            }
        }
    }
    Some(out)
}

/// The known command closest to a mistyped one (at most 2 edits away).
fn closest_command(s: &str) -> Option<&'static str> {
    fn dist(a: &str, b: &str) -> usize {
        let b: Vec<char> = b.chars().collect();
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut cur = vec![i + 1];
            for (j, cb) in b.iter().enumerate() {
                cur.push((prev[j] + usize::from(ca != *cb)).min(prev[j + 1] + 1).min(cur[j] + 1));
            }
            prev = cur;
        }
        prev[b.len()]
    }
    commands().into_iter().map(|c| (dist(s, c), c)).filter(|(d, _)| *d <= 2).min().map(|(_, c)| c)
}

/// Run the CLI. Returns (exit code, stdout, stderr).
pub fn run(args: &[String], stdin: &mut dyn Read) -> (i32, String, String) {
    match run_inner(args, stdin) {
        Ok(out) => (0, out, String::new()),
        Err((code, e)) => {
            (code, String::new(), format!("xle: {e}\n{}", if code == 2 { "run `xle --help` for usage\n" } else { "" }))
        }
    }
}

fn usage_err(msg: impl Into<String>) -> (i32, E) {
    (2, E(msg.into()))
}

/// `-o OUT`, `--in-place`, or nothing with `--dry-run`.
fn out_path(a: &Args, f: &str, cmd: &str) -> Result<Option<String>, (i32, E)> {
    let dry = a.switches.contains("--dry-run");
    match (a.flags.get("-o"), a.switches.contains("--in-place")) {
        (Some(o), _) => Ok(Some(o.clone())),
        (None, true) => Ok(Some(f.to_string())),
        (None, false) if dry => Ok(None),
        (None, false) => Err(usage_err(format!("{cmd} needs -o OUT or --in-place (or --dry-run)"))),
    }
}

/// Write the new file (unless --dry-run) and print the report plus the lossless check.
/// Drop the cached values that the edit made stale (formulas reading changed cells), so a reader
/// that trusts cached values computes them instead of showing old numbers. Best effort: on any
/// error the file is kept as written.
fn drop_stale(before: &[u8], new: Vec<u8>, rep: &mut Value) -> Vec<u8> {
    match crate::calc::clear_stale(before, &new) {
        Ok((b, cleared)) if !cleared.is_empty() => {
            let n = cleared.len();
            let shown: Vec<&str> = cleared.iter().take(8).map(String::as_str).collect();
            crate::add_notes(
                rep,
                vec![format!(
                    "{n} formula cell(s) read the cells you changed; their old saved results were dropped so they are recalculated ({}{}). Read them back with xle calc",
                    shown.join(", "),
                    if n > 8 { ", …" } else { "" }
                )],
            );
            rep["stale_values_cleared"] = json!(n);
            b
        }
        _ => new,
    }
}

/// Compute the formulas after a write and store the trusted results as cached values (what `xle
/// recalc` does), so the file reads back with current numbers. Formulas that cannot be computed with
/// confidence are listed; a stale saved value of theirs is dropped. With `--no-recalc`, or if the
/// evaluation fails, only the stale values are dropped (see [`drop_stale`]).
fn compute(a: &Args, before: &[u8], new: Vec<u8>, rep: &mut Value) -> Vec<u8> {
    if a.switches.contains("--no-recalc") {
        return drop_stale(before, new, rep);
    }
    if !has_formulas(&new) {
        return new;
    }
    match crate::recalc(before, &new, true) {
        Ok((b, c)) => {
            rep["calc"] = c;
            b
        }
        Err(e) => {
            crate::add_notes(
                rep,
                vec![format!("formula results not computed ({e}); run xle recalc, or open the file in Excel")],
            );
            drop_stale(before, new, rep)
        }
    }
}

/// Does any worksheet hold a formula?
fn has_formulas(bytes: &[u8]) -> bool {
    let Ok(mut w) = xle_core::Workbook::open(bytes.to_vec()) else { return true };
    let names: Vec<String> =
        w.sheets().iter().filter(|s| s.kind == xle_core::SheetKind::Worksheet).map(|s| s.name.clone()).collect();
    names.iter().any(|n| w.formula_cells(n).map_or(true, |v| !v.is_empty()))
}

fn finish(a: &Args, before: &[u8], new: Vec<u8>, rep: Value, out: Option<String>) -> Result<String, (i32, E)> {
    let e1 = |e: E| (1, e);
    let dry = a.switches.contains("--dry-run");
    let allow: Vec<String> = rep["settings_changed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect();
    // Cells listed (up to 5,000) so the check can name the cells written.
    let d = crate::diff::diff_allow(before, &new, 5000, &allow).map_err(e1)?;
    // Model checks on the cells this write changed (new findings only).
    let audit = if a.switches.contains("--no-audit") || rep.get("imported").is_some() {
        None
    } else {
        crate::audit::new_on_cells(before, &new, &crate::diff::changed_cells(&d)).unwrap_or(None)
    };
    if let Some(o) = &out {
        if !dry {
            write_atomic(o, &new).map_err(e1)?;
        }
    }
    let mut v = rep;
    v["output"] = match (&out, dry) {
        (Some(o), false) => json!(o),
        _ => Value::Null,
    };
    v["lossless"] = d["lossless"].clone();
    v["check"] = d["verdict"].clone();
    // The line to end a reply with. Not after inserts or deletes: moved cells are not changes.
    let proof = d["proof"].as_str().filter(|_| v.get("structure").is_none()).map(str::to_string);
    if let Some(p) = &proof {
        v["proof"] = json!(p);
    }
    if let Some(au) = &audit {
        v["audit"] = au.clone();
    }
    if a.switches.contains("--json") {
        Ok(out_json(&v))
    } else {
        let mut s = crate::report_text(&v);
        s.push_str(&format!("check: {}\n", d["verdict"].as_str().unwrap_or("")));
        if let Some(p) = &proof {
            s.push_str(&format!("in one line (end your reply with it): {p}\n"));
        }
        if let Some(au) = &audit {
            s.push_str(&crate::audit::audit_text(au).replacen("audit:", "audit of the cells you wrote:", 1));
        }
        s.push_str(&match (&out, dry) {
            (Some(o), false) => format!("wrote {o}\n"),
            _ => "dry run: nothing written\n".to_string(),
        });
        // Several formulas written: point at the model self-check.
        if let (Some(o), false, Some(src)) = (&out, dry, a.pos.get(1)) {
            if crate::report_text(&v).matches("→ =").count() >= 4 && o != src {
                s.push_str(&format!(
                    "next, when the model is complete: xle check {o} --since ORIGINAL (the file you started from) — signs, empty inputs, and which inputs move each result\n"
                ));
            }
        }
        Ok(s)
    }
}

fn run_inner(raw: &[String], stdin: &mut dyn Read) -> Result<String, (i32, E)> {
    let a = parse(raw).map_err(|e| (2, e))?;
    if a.switches.contains("--version") {
        return Ok(format!("xle {}\n", env!("CARGO_PKG_VERSION")));
    }
    let wants_help = a.switches.contains("--help") || a.pos.iter().skip(1).any(|p| p == "-h");
    let cmd = match a.pos.first().map(String::as_str) {
        None | Some("-h") => return Ok(USAGE.to_string()),
        Some("help") => return Ok(a.pos.get(1).and_then(|c| command_help(c)).unwrap_or_else(|| USAGE.to_string())),
        Some(c) if wants_help => return Ok(command_help(c).unwrap_or_else(|| USAGE.to_string())),
        Some(c) => c,
    };
    let as_json = a.switches.contains("--json");
    let e1 = |e: E| (1, e);
    let sheet = a.flags.get("--sheet").map(String::as_str);
    let num_flag = |k: &str| -> Result<Option<u64>, (i32, E)> {
        a.flags.get(k).map(|v| v.parse::<u64>().map_err(|_| usage_err(format!("{k} expects a number")))).transpose()
    };
    match cmd {
        "summary" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("summary needs FILE"))?;
            let bytes = read_file(f).map_err(e1)?;
            let v = crate::summary(&bytes, Some(&file_name(f))).map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::summary::summary_text(&v) })
        }
        "read" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("read needs FILE"))?;
            let bytes = read_file(f).map_err(e1)?;
            let args = crate::read::ReadArgs {
                target: a.pos.get(2).cloned(),
                sheet: sheet.map(str::to_string),
                formulas: a.switches.contains("--formulas"),
                formats: a.switches.contains("--formats"),
                styles: a.switches.contains("--styles"),
                records: if a.switches.contains("--records") {
                    Some(true)
                } else if a.switches.contains("--grid") {
                    Some(false)
                } else {
                    None
                },
                max_cells: num_flag("--max-cells")?.map(|n| n as usize),
                offset: num_flag("--offset")?.unwrap_or(0) as usize,
            };
            let v = crate::read(&bytes, &args).map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::read::read_markdown(&v) })
        }
        "set" | "fill" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err(format!("{cmd} needs FILE")))?;
            let out = out_path(&a, f, cmd)?;
            let mut edits = vec![];
            let json_flag = if cmd == "set" { "--edits" } else { "--values" };
            if let Some(j) = a.flags.get(json_flag) {
                let v = json_arg(j, stdin).map_err(|e| (2, e))?;
                edits.extend(
                    if cmd == "set" { crate::edit::parse_edits(&v, sheet) } else { crate::edit::fill_edits(&v, sheet) }
                        .map_err(|e| (2, e))?,
                );
            }
            for asg in &a.pos[2..] {
                let (t, v) = split_assign(asg).map_err(|e| (2, e))?;
                edits.push(crate::edit::EditSpec {
                    target: t,
                    sheet: sheet.map(str::to_string),
                    value: typed(&v),
                    style: None,
                });
            }
            if edits.is_empty() {
                return Err(usage_err(format!("{cmd}: nothing to do (give ASSIGN arguments or {json_flag})")));
            }
            with_style(&mut edits, &a)?;
            let bytes = read_file(f).map_err(e1)?;
            let (mut new, mut rep) = crate::apply_with(
                &bytes,
                &edits,
                !a.switches.contains("--no-recalc"),
                !a.switches.contains("--no-extend-tables"),
            )
            .map_err(e1)?;
            if a.switches.contains("--as-values") {
                let (b2, done) = crate::calc::formulas_to_values(&bytes, &new).map_err(e1)?;
                new = b2;
                let n = done.len();
                let vals: std::collections::HashMap<String, Value> = done.into_iter().collect();
                if let Some(ch) = rep["changes"].as_array_mut() {
                    for c in ch {
                        let Some(v) = c["cell"].as_str().and_then(|k| vals.get(k)) else { continue };
                        c["after"] = v.clone();
                    }
                }
                crate::add_notes(&mut rep, vec![format!("--as-values: {n} formula result(s) stored as values")]);
                rep["stored_as_values"] = json!(n);
            }
            new = compute(&a, &bytes, new, &mut rep);
            finish(&a, &bytes, new, rep, out)
        }
        "new" | "create" => {
            let out = a
                .flags
                .get("-o")
                .cloned()
                .or_else(|| a.pos.get(1).cloned())
                .ok_or_else(|| usage_err("new needs OUT (the .xlsx to create)"))?;
            if std::path::Path::new(&out).exists() && !a.switches.contains("--force") {
                return Err((1, E(format!("{out} already exists; pass --force to overwrite it, or edit it with set"))));
            }
            let rest = if a.flags.contains_key("-o") { &a.pos[1..] } else { &a.pos[2.min(a.pos.len())..] };
            let sheets: Vec<String> = a
                .flags
                .get("--sheets")
                .or(a.flags.get("--sheet"))
                .map(|x| x.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            let mut edits = vec![];
            if let Some(j) = a.flags.get("--edits") {
                let v = json_arg(j, stdin).map_err(|e| (2, e))?;
                edits.extend(crate::edit::parse_edits(&v, None).map_err(|e| (2, e))?);
            }
            for asg in rest {
                let (t, v) = split_assign(asg).map_err(|e| (2, e))?;
                edits.push(crate::edit::EditSpec { target: t, sheet: None, value: typed(&v), style: None });
            }
            with_style(&mut edits, &a)?;
            let (blank, new, mut rep) = crate::layout::create(&sheets, &edits).map_err(e1)?;
            let new = compute(&a, &blank, new, &mut rep);
            finish(&a, &blank, new, rep, Some(out))
        }
        "columns" | "cols" | "col-width" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("columns needs FILE and COLS"))?;
            let out = out_path(&a, f, cmd)?;
            let width = a
                .flags
                .get("--width")
                .map(|w| {
                    if w.eq_ignore_ascii_case("default") {
                        Ok(0.0)
                    } else {
                        w.parse::<f64>().map_err(|_| usage_err("--width expects a number of characters, or default"))
                    }
                })
                .transpose()?;
            let hidden = if a.switches.contains("--hide") {
                Some(true)
            } else if a.switches.contains("--unhide") {
                Some(false)
            } else {
                None
            };
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) =
                crate::layout::columns(&bytes, &a.pos[2..], sheet, width, a.switches.contains("--autofit"), hidden)
                    .map_err(e1)?;
            finish(&a, &bytes, new, rep, out)
        }
        "sort" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("sort needs FILE and RANGE"))?;
            let out = out_path(&a, f, cmd)?;
            let t = a.pos.get(2).ok_or_else(|| usage_err("sort needs RANGE (Sheet!A2:D50, a table, or Sheet!A:D)"))?;
            let by = a
                .flags
                .get("--by")
                .ok_or_else(|| usage_err("sort needs --by COL (B, 'B:desc,A', or a header name with --header)"))?;
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) =
                crate::sort::sort(&bytes, t, sheet, by, a.switches.contains("--desc"), a.switches.contains("--header"))
                    .map_err(e1)?;
            let mut rep = rep;
            let new = drop_stale(&bytes, new, &mut rep);
            finish(&a, &bytes, new, rep, out)
        }
        "freeze" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("freeze needs FILE and CELL"))?;
            let out = out_path(&a, f, cmd)?;
            let c = a.pos.get(2).ok_or_else(|| usage_err("freeze needs CELL (B2, A2, Sheet!C3) or none"))?;
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) = crate::layout::freeze(&bytes, c, sheet).map_err(e1)?;
            finish(&a, &bytes, new, rep, out)
        }
        "merge" | "unmerge" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err(format!("{cmd} needs FILE and RANGE")))?;
            let out = out_path(&a, f, cmd)?;
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) = crate::layout::merge_opts(
                &bytes,
                &a.pos[2..],
                sheet,
                cmd == "unmerge",
                a.switches.contains("--center"),
                a.switches.contains("--discard"),
                a.switches.contains("--fill"),
            )
            .map_err(e1)?;
            finish(&a, &bytes, new, rep, out)
        }
        "import" => {
            let src = a.pos.get(1).ok_or_else(|| usage_err("import needs SRC (.csv, .tsv, .xls, .xlsb or .ods)"))?;
            let into = a.flags.get("--into");
            let out = match (a.flags.get("-o"), a.switches.contains("--in-place"), into) {
                (Some(o), _, _) => o.clone(),
                (None, true, Some(i)) => i.clone(),
                _ => return Err(usage_err("import needs -o OUT.xlsx (or --into BOOK --in-place)")),
            };
            if into.is_none() && std::path::Path::new(&out).exists() && !a.switches.contains("--force") {
                return Err((
                    1,
                    E(format!("{out} already exists; pass --force to overwrite it, or --into it to add a sheet")),
                ));
            }
            let bytes = read_file(src).map_err(e1)?;
            if crate::legacy::kind(&bytes).is_some() {
                if into.is_some() {
                    return Err(usage_err("--into works with CSV; a .xls/.xlsb/.ods file becomes a new workbook"));
                }
                let (before, new, rep) = crate::legacy::import(&bytes).map_err(e1)?;
                return finish(&a, &before, new, rep, Some(out));
            }
            let into_bytes = into.map(|p| read_file(p)).transpose().map_err(e1)?;
            let stem = std::path::Path::new(src).file_stem().and_then(|x| x.to_str()).unwrap_or("Sheet1");
            let default_name: String = stem
                .chars()
                .filter(|c| !matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']'))
                .take(31)
                .collect::<String>()
                .trim_matches('\'')
                .to_string();
            let name = sheet.map(str::to_string).unwrap_or(
                if default_name.is_empty() || default_name.eq_ignore_ascii_case("history") {
                    "Sheet1".into()
                } else {
                    default_name
                },
            );
            let o = crate::csv::ImportOptions {
                delimiter: a
                    .flags
                    .get("--delimiter")
                    .map(|d| crate::csv::delimiter_arg(d))
                    .transpose()
                    .map_err(|e| (2, e))?
                    .flatten(),
                encoding: a.flags.get("--encoding").cloned(),
                decimal_comma: if a.switches.contains("--decimal-comma") {
                    Some(true)
                } else if a.switches.contains("--decimal-point") {
                    Some(false)
                } else {
                    None
                },
                no_types: a.switches.contains("--text"),
                header: a.switches.contains("--header"),
            };
            let (before, new, rep) = crate::csv::import(&bytes, into_bytes.as_deref(), Some(&name), &o).map_err(e1)?;
            finish(&a, &before, new, rep, Some(out))
        }
        "export-csv" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("export-csv needs FILE"))?;
            let out = a.flags.get("-o").ok_or_else(|| usage_err("export-csv needs -o OUT.csv (or -o - for stdout)"))?;
            let d = a
                .flags
                .get("--delimiter")
                .map(|d| crate::csv::delimiter_arg(d))
                .transpose()
                .map_err(|e| (2, e))?
                .flatten()
                .unwrap_or(',');
            let bytes = read_file(f).map_err(e1)?;
            let (csv, rep) =
                crate::csv::export(&bytes, a.pos.get(2).map(String::as_str), sheet, d, a.switches.contains("--bom"))
                    .map_err(e1)?;
            if out == "-" {
                return Ok(String::from_utf8_lossy(&csv).into_owned());
            }
            write_atomic(out, &csv).map_err(e1)?;
            Ok(if as_json {
                let mut v = rep;
                v["output"] = json!(out);
                out_json(&v)
            } else {
                format!("{}wrote {out}\n", crate::csv::export_text(&rep))
            })
        }
        "validate" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("validate needs FILE and RANGE"))?;
            let out = out_path(&a, f, cmd)?;
            let g = |k: &str| a.flags.get(k).cloned();
            let args = crate::rules::ValidateArgs {
                list: g("--list"),
                whole: g("--whole"),
                decimal: g("--decimal"),
                date: g("--date"),
                text_length: g("--text-length"),
                custom: g("--custom"),
                prompt: g("--prompt"),
                error: g("--error"),
                style: g("--style"),
                no_blank: a.switches.contains("--no-blank"),
                replace: a.switches.contains("--replace"),
                remove: a.switches.contains("--remove"),
            };
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) = crate::rules::validate(&bytes, &a.pos[2..], sheet, &args).map_err(e1)?;
            finish(&a, &bytes, new, rep, out)
        }
        "cond-format" | "conditional-format" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("cond-format needs FILE and RANGE"))?;
            let out = out_path(&a, f, cmd)?;
            let g = |k: &str| a.flags.get(k).cloned();
            let n = |k: &str| -> Result<Option<u32>, (i32, E)> {
                a.flags
                    .get(k)
                    .map(|v| v.parse::<u32>().map_err(|_| usage_err(format!("{k} expects a number"))))
                    .transpose()
            };
            let args = crate::rules::CondArgs {
                when: g("--when"),
                formula: g("--formula"),
                contains: g("--contains"),
                duplicates: a.switches.contains("--duplicates"),
                unique: a.switches.contains("--unique"),
                top: n("--top")?,
                bottom: n("--bottom")?,
                percent: a.switches.contains("--percent"),
                above_average: a.switches.contains("--above-average"),
                below_average: a.switches.contains("--below-average"),
                color_scale: (a.switches.contains("--color-scale") || a.flags.contains_key("--scale-colors")).then(
                    || {
                        g("--scale-colors")
                            .map(|c| c.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
                            .unwrap_or_default()
                    },
                ),
                data_bar: (a.switches.contains("--data-bar") || a.flags.contains_key("--bar-color"))
                    .then(|| g("--bar-color").unwrap_or_default()),
                fill: g("--fill"),
                color: g("--color"),
                bold: a.switches.contains("--bold"),
                italic: a.switches.contains("--italic"),
                remove: a.switches.contains("--remove"),
            };
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) = crate::rules::cond_format(&bytes, &a.pos[2..], sheet, &args).map_err(e1)?;
            finish(&a, &bytes, new, rep, out)
        }
        "chart" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("chart needs FILE and DATA (e.g. Sales!A1:C13)"))?;
            let out = out_path(&a, f, cmd)?;
            let data = a.pos.get(2).ok_or_else(|| usage_err("chart needs DATA (e.g. Sales!A1:C13)"))?;
            let args = crate::charts::ChartArgs {
                kind: a.flags.get("--type").cloned().unwrap_or_else(|| "column".into()),
                data: data.clone(),
                title: a.flags.get("--title").cloned(),
                at: a.flags.get("--at").cloned(),
                size: a.flags.get("--size-cells").cloned(),
                no_legend: a.switches.contains("--no-legend"),
            };
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) = crate::charts::chart(&bytes, &args, sheet).map_err(e1)?;
            finish(&a, &bytes, new, rep, out)
        }
        "delete-sheet" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("delete-sheet needs FILE NAME"))?;
            let out = out_path(&a, f, cmd)?;
            let n = a.pos.get(2).ok_or_else(|| usage_err("delete-sheet needs FILE NAME"))?;
            let bytes = read_file(f).map_err(e1)?;
            let (nb, rep) =
                crate::delete_sheet(&bytes, n, a.switches.contains("--force"), !a.switches.contains("--no-recalc"))
                    .map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "name" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("name needs FILE NAME [REFERS_TO]"))?;
            let out = out_path(&a, f, cmd)?;
            let n = a.pos.get(2).ok_or_else(|| usage_err("name needs FILE NAME [REFERS_TO]"))?;
            let bytes = read_file(f).map_err(e1)?;
            let args = crate::names::NameArgs {
                name: n,
                refers_to: a.pos.get(3).map(String::as_str),
                scope: a.flags.get("--scope").map(String::as_str),
                sheet,
                remove: a.switches.contains("--remove"),
                force: a.switches.contains("--force"),
            };
            let (nb, rep) =
                crate::names::define_name(&bytes, &args, !a.switches.contains("--no-recalc")).map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "note" => {
            let f = a
                .pos
                .get(1)
                .ok_or_else(|| usage_err("note needs FILE CELL TEXT [CELL TEXT...] (or --remove CELL...)"))?;
            let out = out_path(&a, f, cmd)?;
            let rest = &a.pos[2..];
            let specs: Vec<crate::notes::NoteSpec> = if a.switches.contains("--remove") {
                rest.iter().map(|c| crate::notes::NoteSpec { cell: c.clone(), text: None }).collect()
            } else {
                if rest.is_empty() || rest.len() % 2 != 0 {
                    return Err(usage_err(
                        "note needs CELL TEXT pairs, e.g. xle note in.xlsx -o out.xlsx B2 'Source: 2024 audit'",
                    ));
                }
                rest.chunks(2)
                    .map(|p| crate::notes::NoteSpec { cell: p[0].clone(), text: Some(p[1].clone()) })
                    .collect()
            };
            let bytes = read_file(f).map_err(e1)?;
            let (nb, rep) =
                crate::notes::notes(&bytes, &specs, a.flags.get("--author").map(String::as_str), sheet).map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "table" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("table needs FILE RANGE"))?;
            let out = out_path(&a, f, cmd)?;
            let t = a.pos.get(2).ok_or_else(|| usage_err("table needs RANGE, e.g. Sales!A1:D20 (header row first)"))?;
            let bytes = read_file(f).map_err(e1)?;
            let args = crate::tables::TableArgs {
                target: t,
                sheet,
                name: a.flags.get("--name").map(String::as_str),
                style: a.flags.get("--style").map(String::as_str),
                totals: a.switches.contains("--totals"),
            };
            let (nb, rep) =
                crate::tables::create_table(&bytes, &args, !a.switches.contains("--no-recalc")).map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "rows" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("rows needs FILE ROWS..."))?;
            let out = out_path(&a, f, cmd)?;
            let hidden = match (a.switches.contains("--hide"), a.switches.contains("--unhide")) {
                (true, true) => return Err(usage_err("--hide and --unhide are alternatives")),
                (true, false) => Some(true),
                (false, true) => Some(false),
                _ => None,
            };
            let height = match a.flags.get("--height").map(String::as_str) {
                None => None,
                Some(h) if h.eq_ignore_ascii_case("default") => Some(-1.0),
                Some(h) => Some(h.parse::<f64>().map_err(|_| usage_err("--height takes points (e.g. 30) or default"))?),
            };
            let bytes = read_file(f).map_err(e1)?;
            let (nb, rep) = crate::visibility::rows(&bytes, &a.pos[2..], sheet, hidden, height).map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "hide-sheet" | "unhide-sheet" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err(format!("{cmd} needs FILE NAME")))?;
            let out = out_path(&a, f, cmd)?;
            let n = a.pos.get(2).ok_or_else(|| usage_err(format!("{cmd} needs FILE NAME")))?;
            let state = match (cmd, a.switches.contains("--very")) {
                ("unhide-sheet", _) => "visible",
                (_, true) => "veryHidden",
                _ => "hidden",
            };
            let bytes = read_file(f).map_err(e1)?;
            let (nb, rep) = crate::visibility::sheet_visibility(&bytes, n, state).map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "link" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("link needs FILE CELL TARGET (or --remove CELL...)"))?;
            let out = out_path(&a, f, cmd)?;
            let rest = &a.pos[2..];
            let specs: Vec<crate::links::LinkSpec> = if a.switches.contains("--remove") {
                rest.iter()
                    .map(|c| crate::links::LinkSpec { cell: c.clone(), target: None, text: None, tooltip: None })
                    .collect()
            } else {
                if rest.len() != 2 {
                    return Err(usage_err(
                        "link needs CELL TARGET, e.g. xle link in.xlsx -o out.xlsx B2 https://example.com",
                    ));
                }
                vec![crate::links::LinkSpec {
                    cell: rest[0].clone(),
                    target: Some(rest[1].clone()),
                    text: a.flags.get("--text").cloned(),
                    tooltip: a.flags.get("--tooltip").cloned(),
                }]
            };
            let bytes = read_file(f).map_err(e1)?;
            let (nb, rep) =
                crate::links::links(&bytes, &specs, sheet, !a.switches.contains("--no-style")).map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "image" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("image needs FILE PICTURE --at CELL"))?;
            let out = out_path(&a, f, cmd)?;
            let pic = a.pos.get(2).ok_or_else(|| usage_err("image needs PICTURE (a .png, .jpg or .gif file)"))?;
            let at =
                a.flags.get("--at").ok_or_else(|| usage_err("image needs --at CELL (top-left), e.g. --at Sales!E2"))?;
            let px = |k: &str| -> Result<Option<u32>, (i32, E)> {
                a.flags
                    .get(k)
                    .map(|v| v.parse::<u32>().map_err(|_| usage_err(format!("{k} takes pixels, e.g. 300"))))
                    .transpose()
            };
            let bytes = read_file(f).map_err(e1)?;
            let picture = read_file(pic).map_err(e1)?;
            let args = crate::images::ImageArgs {
                at,
                sheet,
                width: px("--width")?,
                height: px("--height")?,
                name: a.flags.get("--name").map(String::as_str),
                alt: a.flags.get("--alt").map(String::as_str),
            };
            let (nb, rep) = crate::images::insert_image(&bytes, &picture, &args).map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "rename-sheet" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("rename-sheet needs FILE OLD NEW"))?;
            let out = out_path(&a, f, cmd)?;
            let (old, new) = match (a.pos.get(2), a.pos.get(3)) {
                (Some(o), Some(n)) => (o, n),
                _ => return Err(usage_err("rename-sheet needs FILE OLD NEW")),
            };
            let bytes = read_file(f).map_err(e1)?;
            let (nb, rep) = crate::rename_sheet(&bytes, old, new, !a.switches.contains("--no-recalc")).map_err(e1)?;
            finish(&a, &bytes, nb, rep, out)
        }
        "style" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("style needs FILE"))?;
            let out = out_path(&a, f, cmd)?;
            let spec = style_flags(&a)
                .map_err(|e| (2, e))?
                .ok_or_else(|| usage_err("style: give --bold, --italic, --fill, --color, --format or --like"))?;
            let targets: Vec<String> = a.pos[2..].to_vec();
            if targets.is_empty() {
                return Err(usage_err("style needs TARGET ranges, e.g. 'Sales!A1:H1'"));
            }
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) =
                crate::style::style(&bytes, &targets, sheet, &spec, !a.switches.contains("--no-recalc")).map_err(e1)?;
            finish(&a, &bytes, new, rep, out)
        }
        "calc" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("calc needs FILE"))?;
            let mut edits = vec![];
            let mut targets = vec![];
            if let Some(j) = a.flags.get("--edits") {
                let v = json_arg(j, stdin).map_err(|e| (2, e))?;
                edits.extend(crate::edit::parse_edits(&v, sheet).map_err(|e| (2, e))?);
            }
            for p in &a.pos[2..] {
                if p.contains('=') {
                    let (t, v) = split_assign(p).map_err(|e| (2, e))?;
                    edits.push(crate::edit::EditSpec {
                        target: t,
                        sheet: sheet.map(str::to_string),
                        value: typed(&v),
                        style: None,
                    });
                } else {
                    targets.push(p.clone());
                }
            }
            let bytes = read_file(f).map_err(e1)?;
            let max = num_flag("--max-cells")?.unwrap_or(200) as usize;
            let v = crate::calc(&bytes, &edits, &targets, sheet, max).map_err(e1)?;
            Ok(if as_json {
                out_json(&v)
            } else {
                let mut s = crate::calc::report_text(&v);
                if !edits.is_empty() {
                    s.push_str("what-if only: nothing written\n");
                }
                s
            })
        }
        "recalc" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("recalc needs FILE"))?;
            let out = out_path(&a, f, cmd)?;
            let bytes = read_file(f).map_err(e1)?;
            let (new, v) = crate::recalc(&bytes, &bytes, !a.switches.contains("--no-recalc")).map_err(e1)?;
            let mut rep = json!({"cells_set": 0, "changes": [], "calc": v});
            rep["cells_set"] = json!(0);
            finish(&a, &bytes, new, rep, out)
        }
        "fill-down" | "fill-right" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err(format!("{cmd} needs FILE")))?;
            let out = out_path(&a, f, cmd)?;
            let target = a.pos.get(2).ok_or_else(|| usage_err(format!("{cmd} needs RANGE")))?;
            let formula = a.pos.get(3).map(String::as_str);
            if a.pos.len() > 4 {
                return Err(usage_err(format!("{cmd}: too many arguments (quote the formula)")));
            }
            let bytes = read_file(f).map_err(e1)?;
            let (new, mut rep) = crate::fill(
                &bytes,
                target,
                sheet,
                formula,
                cmd == "fill-right",
                !a.switches.contains("--no-recalc"),
                !a.switches.contains("--no-extend-tables"),
            )
            .map_err(e1)?;
            let new = compute(&a, &bytes, new, &mut rep);
            finish(&a, &bytes, new, rep, out)
        }
        "add-sheet" | "copy-sheet" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err(format!("{cmd} needs FILE")))?;
            let out = out_path(&a, f, cmd)?;
            let (source, name, rest) = if cmd == "copy-sheet" {
                let s = a.pos.get(2).ok_or_else(|| usage_err("copy-sheet needs SOURCE and NAME"))?;
                let n = a.pos.get(3).ok_or_else(|| usage_err("copy-sheet needs SOURCE and NAME"))?;
                (Some(s.as_str()), n, &a.pos[4..])
            } else {
                (None, a.pos.get(2).ok_or_else(|| usage_err("add-sheet needs NAME"))?, &a.pos[3..])
            };
            let mut edits = vec![];
            if let Some(j) = a.flags.get("--edits") {
                let v = json_arg(j, stdin).map_err(|e| (2, e))?;
                edits.extend(crate::edit::parse_edits(&v, None).map_err(|e| (2, e))?);
            }
            for asg in rest {
                let (t, v) = split_assign(asg).map_err(|e| (2, e))?;
                edits.push(crate::edit::EditSpec { target: t, sheet: None, value: typed(&v), style: None });
            }
            with_style(&mut edits, &a)?;
            let bytes = read_file(f).map_err(e1)?;
            let (new, mut rep) = crate::add_sheet(
                &bytes,
                name,
                source,
                a.flags.get("--before").map(String::as_str),
                a.flags.get("--after").map(String::as_str),
                &edits,
                !a.switches.contains("--no-recalc"),
            )
            .map_err(e1)?;
            // Formulas written on the new sheet get their results, as set does.
            let new = if edits.is_empty() { new } else { compute(&a, &bytes, new, &mut rep) };
            finish(&a, &bytes, new, rep, out)
        }
        "insert-rows" | "delete-rows" | "insert-cols" | "delete-cols" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err(format!("{cmd} needs FILE")))?;
            let out = out_path(&a, f, cmd)?;
            let at = a.pos.get(2).ok_or_else(|| usage_err(format!("{cmd} needs WHERE (e.g. Sales!8 or Sales!C)")))?;
            let mut rest = &a.pos[3..];
            let mut count = None;
            if let Some(n) = rest.first().and_then(|x| x.parse::<u32>().ok()) {
                count = Some(n);
                rest = &rest[1..];
            }
            let mut edits = vec![];
            if let Some(j) = a.flags.get("--edits") {
                let v = json_arg(j, stdin).map_err(|e| (2, e))?;
                edits.extend(crate::edit::parse_edits(&v, None).map_err(|e| (2, e))?);
            }
            for asg in rest {
                let (t, v) = split_assign(asg).map_err(|e| (2, e))?;
                edits.push(crate::edit::EditSpec { target: t, sheet: None, value: typed(&v), style: None });
            }
            with_style(&mut edits, &a)?;
            let format_from = match a.flags.get("--format-from").map(|x| x.to_ascii_lowercase()) {
                None => None,
                Some(x) if matches!(x.as_str(), "above" | "below" | "left" | "right" | "none") => Some(x),
                Some(x) => {
                    return Err(usage_err(format!(
                        "--format-from {x:?}: use above, below (rows), left, right (columns) or none"
                    )))
                }
            };
            let bytes = read_file(f).map_err(e1)?;
            let (new, rep) = crate::shift_with(
                &bytes,
                at,
                sheet,
                count,
                cmd.starts_with("insert"),
                Some(cmd.ends_with("rows")),
                &edits,
                !a.switches.contains("--no-recalc"),
                format_from.as_deref(),
            )
            .map_err(e1)?;
            let dry = a.switches.contains("--dry-run");
            if let (Some(o), false) = (&out, dry) {
                write_atomic(o, &new).map_err(e1)?;
            }
            let mut v = rep;
            v["output"] = match (&out, dry) {
                (Some(o), false) => json!(o),
                _ => Value::Null,
            };
            Ok(if as_json {
                out_json(&v)
            } else {
                let mut s = crate::report_text(&v);
                s.push_str(&match (&out, dry) {
                    (Some(o), false) => format!("wrote {o}\n"),
                    _ => "dry run: nothing written\n".to_string(),
                });
                s
            })
        }
        "features" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("features needs FILE"))?;
            let bytes = read_file(f).map_err(e1)?;
            let only: Vec<String> = a
                .flags
                .get("--only")
                .map(|o| o.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
                .unwrap_or_default();
            let sh = a.pos.get(2).map(String::as_str).or(sheet);
            let v = crate::features::features(&bytes, sh, &only).map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::features::features_text(&v) })
        }
        "xml" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("xml needs FILE"))?;
            let bytes = read_file(f).map_err(e1)?;
            let v = crate::features::raw_xml(
                &bytes,
                a.pos.get(2).map(String::as_str),
                sheet,
                num_flag("--offset")?.unwrap_or(0) as usize,
                num_flag("--max-chars")?.unwrap_or(20_000) as usize,
            )
            .map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::features::raw_xml_text(&v) })
        }
        "find" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("find needs FILE and at least one TERM"))?;
            let terms: Vec<String> = a.pos[2..].to_vec();
            if terms.is_empty() {
                return Err(usage_err("find needs FILE and at least one TERM"));
            }
            let bytes = read_file(f).map_err(e1)?;
            let v = crate::find::find(&bytes, &terms, sheet, num_flag("--max-cells")?.unwrap_or(30) as usize)
                .map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::find::find_text(&v) })
        }
        "audit" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("audit needs FILE"))?;
            let bytes = read_file(f).map_err(e1)?;
            let since = a.flags.get("--since").map(|p| read_file(p)).transpose().map_err(e1)?;
            let v = crate::audit::audit(
                &bytes,
                a.pos.get(2).map(String::as_str),
                sheet,
                since.as_deref(),
                num_flag("--max-cells")?.unwrap_or(60) as usize,
                a.switches.contains("--all"),
            )
            .map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::audit::audit_text(&v) })
        }
        "model" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("model needs FILE"))?;
            let bytes = read_file(f).map_err(e1)?;
            let sh = a.pos.get(2).map(String::as_str).or(sheet);
            let v = crate::check::model(&bytes, sh, num_flag("--max-rows")?.unwrap_or(120) as usize).map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::check::model_text(&v) })
        }
        "check" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("check needs FILE"))?;
            let bytes = read_file(f).map_err(e1)?;
            let since = a.flags.get("--since").map(|p| read_file(p)).transpose().map_err(e1)?;
            let sh = a.pos.get(2).map(String::as_str).or(sheet);
            let v = crate::check::check(&bytes, since.as_deref(), sh, num_flag("--max-cells")?.unwrap_or(60) as usize)
                .map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::check::check_text(&v) })
        }
        "errors" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("errors needs FILE"))?;
            let bytes = read_file(f).map_err(e1)?;
            let v = crate::inspect::errors(&bytes, num_flag("--max-cells")?.unwrap_or(200) as usize).map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::inspect::errors_text(&v) })
        }
        "trace" => {
            let f = a.pos.get(1).ok_or_else(|| usage_err("trace needs FILE and CELL"))?;
            let t = a.pos.get(2).ok_or_else(|| usage_err("trace needs FILE and CELL"))?;
            let bytes = read_file(f).map_err(e1)?;
            let depth = num_flag("--depth")?.unwrap_or(1) as usize;
            let v =
                crate::inspect::trace(&bytes, t, sheet, a.switches.contains("--dependents"), depth, 100).map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::inspect::trace_text(&v) })
        }
        "goal-seek" => {
            let (f, set, to, ch) = match (a.pos.get(1), a.pos.get(2), a.pos.get(3), a.pos.get(4)) {
                (Some(f), Some(s), Some(t), Some(c)) => (f, s, t, c),
                _ => return Err(usage_err("goal-seek needs FILE SET_CELL TO_VALUE CHANGING_CELL")),
            };
            let to: f64 = to.parse().map_err(|_| usage_err("TO_VALUE must be a number"))?;
            let bytes = read_file(f).map_err(e1)?;
            let v = crate::inspect::goal_seek(&bytes, set, to, ch, sheet).map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::inspect::goal_seek_text(&v) })
        }
        "diff" => {
            let (fa, fb) = match (a.pos.get(1), a.pos.get(2)) {
                (Some(x), Some(y)) => (x, y),
                _ => return Err(usage_err("diff needs BEFORE and AFTER")),
            };
            let ba = read_file(fa).map_err(e1)?;
            let bb = read_file(fb).map_err(e1)?;
            let v = crate::diff(&ba, &bb, num_flag("--max-cells")?.unwrap_or(200) as usize).map_err(e1)?;
            Ok(if as_json { out_json(&v) } else { crate::diff::diff_text(&v) })
        }
        other => Err(usage_err(match closest_command(other) {
            Some(c) => format!("unknown command {other:?}; did you mean `xle {c}`?"),
            None => format!("unknown command {other:?}"),
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typing() {
        assert_eq!(typed("42"), json!(42));
        assert_eq!(typed("-1.5e3"), json!(-1500));
        assert_eq!(typed("007"), json!("007"));
        assert_eq!(typed("0.25"), json!(0.25));
        assert_eq!(typed("TRUE"), json!(true));
        assert_eq!(typed(""), Value::Null);
        assert_eq!(typed("=A1*2"), json!("=A1*2"));
        assert_eq!(typed("e"), json!("e"));
        assert_eq!(typed("[1,\"a\"]"), json!([1, "a"]));
        assert_eq!(typed("[draft]"), json!("[draft]"));
        assert_eq!(split_assign("'A=B'!C1==SUM(A1)").unwrap(), ("'A=B'!C1".into(), "=SUM(A1)".into()));
        assert_eq!(split_assign("Rate=0.2").unwrap(), ("Rate".into(), "0.2".into()));
    }
}
