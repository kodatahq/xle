//! `xle validate` and `xle cond-format`: data validation and conditional
//! formatting, from short specs agents can write.

use crate::util::{err, quote_sheet, E, R};
use serde_json::{json, Value};
use xle_core::rules::{CfRule, Validation};
use xle_core::Range;

/// Converts a value in a rule spec to formula text.
type Conv = dyn Fn(&str) -> R<String>;

/// What to validate. Exactly one of the rule fields is set (or `remove`).
#[derive(Debug, Clone, Default)]
pub struct ValidateArgs {
    /// Items (`Yes,No,Maybe`) or a range/name (`=Lists!$A$1:$A$9`, `Lists!A1:A9`).
    pub list: Option<String>,
    pub whole: Option<String>,
    pub decimal: Option<String>,
    pub date: Option<String>,
    pub text_length: Option<String>,
    pub custom: Option<String>,
    pub prompt: Option<String>,
    pub error: Option<String>,
    /// stop (default), warning, information
    pub style: Option<String>,
    pub no_blank: bool,
    pub replace: bool,
    pub remove: bool,
}

impl ValidateArgs {
    pub fn from_json(v: &Value) -> R<ValidateArgs> {
        let s = |k: &str| -> Option<String> {
            match &v[k] {
                Value::String(x) => Some(x.clone()),
                Value::Number(n) => Some(n.to_string()),
                Value::Array(a) => Some(
                    a.iter()
                        .map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string()))
                        .collect::<Vec<_>>()
                        .join(","),
                ),
                _ => None,
            }
        };
        Ok(ValidateArgs {
            list: s("list"),
            whole: s("whole"),
            decimal: s("decimal"),
            date: s("date"),
            text_length: s("text_length"),
            custom: s("custom").or(s("formula")),
            prompt: s("prompt"),
            error: s("error").or(s("message")),
            style: s("style"),
            no_blank: v["allow_blank"].as_bool() == Some(false),
            replace: v["replace"].as_bool().unwrap_or(false),
            remove: v["remove"].as_bool().unwrap_or(false),
        })
    }
}

/// `1:10`, `1..10`, `between 1 and 10`, `not between 1 and 10`, `>=0`, `<5`, `=3`, `<>3`.
/// Values go through `val` (dates to serials, text quoted).
fn parse_cmp(s: &str, val: &dyn Fn(&str) -> R<String>) -> R<(String, String, Option<String>)> {
    let t = s.trim();
    let lower = t.to_ascii_lowercase();
    for (prefix, op) in [("not between ", "notBetween"), ("between ", "between")] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let rest_orig = &t[prefix.len()..];
            let i = rest.find(" and ").ok_or_else(|| E(format!("{s:?}: expected 'between A and B'")))?;
            return Ok((op.into(), val(&rest_orig[..i])?, Some(val(&rest_orig[i + 5..])?)));
        }
    }
    for (p, op) in [
        (">=", "greaterThanOrEqual"),
        ("<=", "lessThanOrEqual"),
        ("<>", "notEqual"),
        ("!=", "notEqual"),
        (">", "greaterThan"),
        ("<", "lessThan"),
        ("==", "equal"),
        ("=", "equal"),
    ] {
        if let Some(rest) = t.strip_prefix(p) {
            return Ok((op.into(), val(rest)?, None));
        }
    }
    for sep in ["..", ":"] {
        // Dates contain '-', not ':' or '..'; times are not supported here.
        if let Some((a, b)) = t.split_once(sep) {
            if !a.trim().is_empty() && !b.trim().is_empty() {
                return Ok(("between".into(), val(a)?, Some(val(b)?)));
            }
        }
    }
    err(format!("{s:?}: use MIN:MAX, between MIN and MAX, >=X, <=X, >X, <X, =X or <>X"))
}

fn number_or_formula(x: &str) -> R<String> {
    let x = x.trim();
    if let Some(f) = x.strip_prefix('=') {
        return Ok(f.to_string());
    }
    x.parse::<f64>().map(|_| x.to_string()).map_err(|_| E(format!("{x:?} is not a number (start a formula with =)")))
}

fn date_or_formula(x: &str) -> R<String> {
    let x = x.trim();
    if let Some(f) = x.strip_prefix('=') {
        return Ok(f.to_string());
    }
    crate::util::iso_to_serial(x, false)
        .map(|n| crate::util::num(n).to_string())
        .ok_or_else(|| E(format!("{x:?} is not a date like 2025-01-31 (or a formula starting with =)")))
}

fn targets_by_sheet(d: &mut crate::Doc, targets: &[String], sheet: Option<&str>) -> R<Vec<(String, Vec<Range>)>> {
    let mut out: Vec<(String, Vec<Range>)> = vec![];
    for t in targets {
        let res = crate::read::resolve(&mut d.wb, &d.meta, t, sheet).map_err(|e| E(format!("{t}: {e}")))?;
        let mut r = res.range;
        // Whole columns or rows (B:B, 3:5) mean all of them, as in Excel, not the used part.
        let area = crate::util::split_sheet(t).map(|(_, a)| a).unwrap_or_else(|| t.trim().to_string());
        let core: String = area.chars().filter(|c| *c != '$' && *c != ':').collect();
        let whole = area.contains(':')
            && (core.chars().all(|c| c.is_ascii_alphabetic()) || core.chars().all(|c| c.is_ascii_digit()));
        if whole {
            if let Some(full) = crate::util::parse_area(&area) {
                r = full;
            }
        }
        if res.kind == "table" {
            r.first.row = res.data_first_row.unwrap_or(r.first.row);
            r.last.row = res.data_last_row.unwrap_or(r.last.row);
        }
        match out.iter_mut().find(|(s, _)| *s == res.sheet) {
            Some((_, v)) => v.push(r),
            None => out.push((res.sheet, vec![r])),
        }
    }
    if out.is_empty() {
        return err("give the cells to apply it to, e.g. 'Orders!C2:C500'");
    }
    Ok(out)
}

fn ranges_text(sheet: &str, rs: &[Range]) -> String {
    rs.iter().map(|r| format!("{}!{}", quote_sheet(sheet), r.to_a1())).collect::<Vec<_>>().join(", ")
}

/// Add (or remove) data validation.
pub fn validate(bytes: &[u8], targets: &[String], sheet: Option<&str>, a: &ValidateArgs) -> R<(Vec<u8>, Value)> {
    let mut d = crate::Doc::open(bytes.to_vec())?;
    let groups = targets_by_sheet(&mut d, targets, sheet)?;
    let mut lines = vec![];
    if a.remove {
        for (s, rs) in &groups {
            let t = d.wb.remove_validation(s, rs)?;
            lines.push(if t.is_empty() {
                format!("{}: no validation there", ranges_text(s, rs))
            } else {
                format!("{}: validation removed (rules on {} changed)", ranges_text(s, rs), t.join(", "))
            });
        }
        let out = d.wb.save()?;
        return Ok((
            out,
            json!({"layout": lines, "cells_set": 0, "changes": [], "settings_changed": ["dataValidations"]}),
        ));
    }
    let set: Vec<&str> = [
        ("list", &a.list),
        ("whole", &a.whole),
        ("decimal", &a.decimal),
        ("date", &a.date),
        ("text-length", &a.text_length),
        ("custom", &a.custom),
    ]
    .iter()
    .filter(|(_, v)| v.is_some())
    .map(|(k, _)| *k)
    .collect();
    if set.len() != 1 {
        return err(
            "give exactly one rule: --list, --whole, --decimal, --date, --text-length or --custom (or --remove)",
        );
    }
    let mut v = Validation { allow_blank: !a.no_blank, ..Default::default() };
    let what;
    if let Some(l) = &a.list {
        v.kind = "list".into();
        let l = l.trim();
        let looks_range = l.starts_with('=')
            || crate::util::split_sheet(l).is_some()
            || crate::util::parse_area(l).is_some_and(|_| !l.contains(','));
        if looks_range {
            let f = l.trim_start_matches('=');
            v.formula1 = f.to_string();
            what = format!("list from {f}");
        } else {
            let items: Vec<&str> = l.split(',').map(str::trim).filter(|x| !x.is_empty()).collect();
            if items.is_empty() {
                return err("--list needs items (Yes,No) or a range (Lists!A1:A9)");
            }
            if items.iter().any(|i| i.contains('"')) {
                return err("list items cannot contain double quotes; put them in cells and use a range");
            }
            v.formula1 = format!("\"{}\"", items.join(","));
            what = format!("list {}", items.join(", "));
        }
    } else if let Some(c) = &a.custom {
        v.kind = "custom".into();
        v.formula1 = c.trim().trim_start_matches('=').to_string();
        what = format!("custom rule ={}", v.formula1);
    } else {
        let (kind, spec, conv): (&str, &String, &Conv) = if let Some(x) = &a.whole {
            ("whole", x, &number_or_formula)
        } else if let Some(x) = &a.decimal {
            ("decimal", x, &number_or_formula)
        } else if let Some(x) = &a.date {
            ("date", x, &date_or_formula)
        } else {
            ("textLength", a.text_length.as_ref().unwrap(), &number_or_formula)
        };
        let (op, f1, f2) = parse_cmp(spec, conv)?;
        v.kind = kind.into();
        v.operator = Some(op);
        v.formula1 = f1;
        v.formula2 = f2;
        what = format!("{kind} {spec}");
    }
    if let Some(p) = &a.prompt {
        v.prompt = Some((None, p.chars().take(255).collect()));
    }
    if let Some(e) = &a.error {
        v.error = Some((None, e.chars().take(225).collect()));
    }
    if let Some(s) = &a.style {
        let s = s.to_ascii_lowercase();
        if !matches!(s.as_str(), "stop" | "warning" | "information") {
            return err("style: stop, warning or information");
        }
        if s != "stop" {
            v.error_style = Some(s);
        }
    }
    for (s, rs) in &groups {
        let t = d.wb.add_validation(s, rs, &v, a.replace).map_err(|e| {
            let m = e.to_string();
            if m.contains("pass replace") {
                E(format!("{m} (CLI --replace, MCP replace=true)"))
            } else {
                E(m)
            }
        })?;
        let mut line = format!("{}: validation {what}", ranges_text(s, rs));
        if !t.is_empty() {
            line.push_str(&format!(" (replaced the rule there; old rules on {} narrowed)", t.join(", ")));
        }
        lines.push(line);
    }
    let out = d.wb.save()?;
    let mut rep = json!({"layout": lines, "cells_set": 0, "changes": [], "settings_changed": ["dataValidations"]});
    let mut notes = vec![];
    if !a.no_blank {
        notes.push("empty cells are allowed (--no-blank to require a value)".to_string());
    }
    notes.push("validation applies to typing in Excel; values already in the cells are not checked".into());
    crate::add_notes(&mut rep, notes);
    Ok((out, rep))
}

/// Conditional formatting rule and look.
#[derive(Debug, Clone, Default)]
pub struct CondArgs {
    /// `>100`, `between 1 and 5`, `="Done"`.
    pub when: Option<String>,
    pub formula: Option<String>,
    pub contains: Option<String>,
    pub duplicates: bool,
    pub unique: bool,
    pub top: Option<u32>,
    pub bottom: Option<u32>,
    pub percent: bool,
    pub above_average: bool,
    pub below_average: bool,
    /// Colours low→high (2 or 3), or empty for red-yellow-green.
    pub color_scale: Option<Vec<String>>,
    pub data_bar: Option<String>,
    pub fill: Option<String>,
    pub color: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub remove: bool,
}

impl CondArgs {
    pub fn from_json(v: &Value) -> R<CondArgs> {
        let s = |k: &str| v[k].as_str().map(str::to_string).or_else(|| v[k].as_f64().map(|n| n.to_string()));
        let b = |k: &str| v[k].as_bool().unwrap_or(false);
        let color_scale = match &v["color_scale"] {
            Value::Bool(true) => Some(vec![]),
            Value::String(x) => Some(x.split(',').map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect()),
            Value::Array(a) => Some(a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
            _ => None,
        };
        let data_bar = match &v["data_bar"] {
            Value::Bool(true) => Some(String::new()),
            Value::String(x) => Some(x.clone()),
            _ => None,
        };
        Ok(CondArgs {
            when: s("when"),
            formula: s("formula"),
            contains: s("contains"),
            duplicates: b("duplicates"),
            unique: b("unique"),
            top: v["top"].as_u64().map(|n| n as u32),
            bottom: v["bottom"].as_u64().map(|n| n as u32),
            percent: b("percent"),
            above_average: b("above_average"),
            below_average: b("below_average"),
            color_scale,
            data_bar,
            fill: s("fill"),
            color: s("color").or(s("font_color")),
            bold: b("bold"),
            italic: b("italic"),
            remove: b("remove"),
        })
    }
}

fn cf_value(x: &str) -> R<String> {
    let x = x.trim();
    if let Some(f) = x.strip_prefix('=') {
        return Ok(f.to_string());
    }
    if x.parse::<f64>().is_ok() {
        return Ok(x.to_string());
    }
    if x.starts_with('"') && x.ends_with('"') && x.len() >= 2 {
        return Ok(x.to_string());
    }
    // A cell reference stays a reference; anything else is text.
    if crate::util::parse_area(x).is_some() || crate::util::split_sheet(x).is_some() {
        return Ok(x.to_string());
    }
    Ok(format!("\"{}\"", x.replace('"', "\"\"")))
}

/// Add (or remove) a conditional format.
pub fn cond_format(bytes: &[u8], targets: &[String], sheet: Option<&str>, a: &CondArgs) -> R<(Vec<u8>, Value)> {
    let mut d = crate::Doc::open(bytes.to_vec())?;
    let groups = targets_by_sheet(&mut d, targets, sheet)?;
    let mut lines = vec![];
    if a.remove {
        for (s, rs) in &groups {
            let gone = d.wb.remove_cond_formats(s, rs)?;
            lines.push(if gone.is_empty() {
                format!("{}: no conditional format there", ranges_text(s, rs))
            } else {
                format!("{}: removed {} conditional format(s) on {}", ranges_text(s, rs), gone.len(), gone.join(", "))
            });
        }
        let out = d.wb.save()?;
        return Ok((
            out,
            json!({"layout": lines, "cells_set": 0, "changes": [], "settings_changed": ["conditionalFormatting"]}),
        ));
    }
    let n_rules = [
        a.when.is_some(),
        a.formula.is_some(),
        a.contains.is_some(),
        a.duplicates,
        a.unique,
        a.top.is_some(),
        a.bottom.is_some(),
        a.above_average,
        a.below_average,
        a.color_scale.is_some(),
        a.data_bar.is_some(),
    ]
    .iter()
    .filter(|x| **x)
    .count();
    if n_rules != 1 {
        return err("give exactly one rule: --when, --formula, --contains, --duplicates, --unique, --top N, --bottom N, --above-average, --below-average, --color-scale or --data-bar (or --remove)");
    }
    let col = |c: &str| crate::style::color(c);
    let (rule, what) = if let Some(w) = &a.when {
        let (op, f1, f2) = parse_cmp(w, &cf_value)?;
        let mut fs = vec![f1];
        fs.extend(f2);
        (CfRule::CellIs { operator: op, formulas: fs }, format!("value {w}"))
    } else if let Some(f) = &a.formula {
        let f = f.trim().trim_start_matches('=').to_string();
        (CfRule::Expression(f.clone()), format!("formula ={f}"))
    } else if let Some(t) = &a.contains {
        (CfRule::ContainsText(t.clone()), format!("text contains {t:?}"))
    } else if a.duplicates || a.unique {
        (
            CfRule::Duplicates { unique: a.unique },
            if a.unique { "unique values".into() } else { "duplicate values".into() },
        )
    } else if let Some(n) = a.top.or(a.bottom) {
        if n == 0 || n > 1000 {
            return err("--top/--bottom N: N from 1 to 1000");
        }
        let bottom = a.bottom.is_some();
        (
            CfRule::Top { rank: n, percent: a.percent, bottom },
            format!("{} {n}{}", if bottom { "bottom" } else { "top" }, if a.percent { "%" } else { "" }),
        )
    } else if a.above_average || a.below_average {
        (
            CfRule::Average { below: a.below_average },
            if a.below_average { "below average".into() } else { "above average".into() },
        )
    } else if let Some(cs) = &a.color_scale {
        let cs: Vec<String> = if cs.is_empty() {
            vec!["FFF8696B".into(), "FFFFEB84".into(), "FF63BE7B".into()]
        } else {
            cs.iter().map(|c| col(c)).collect::<R<_>>()?
        };
        if !(2..=3).contains(&cs.len()) {
            return err("--color-scale takes 2 or 3 colours, low to high (e.g. red,yellow,green)");
        }
        (CfRule::ColorScale(cs.clone()), format!("{}-colour scale", cs.len()))
    } else {
        let c = a.data_bar.as_deref().filter(|c| !c.is_empty()).map(col).transpose()?.unwrap_or("FF638EC6".into());
        (CfRule::DataBar(c), "data bars".into())
    };
    let dxf = if rule.needs_dxf() {
        let (fill, color) = if a.fill.is_none() && a.color.is_none() && !a.bold && !a.italic {
            // Excel's default: light red fill with dark red text.
            (Some("FFFFC7CE".to_string()), Some("FF9C0006".to_string()))
        } else {
            (a.fill.as_deref().map(col).transpose()?, a.color.as_deref().map(col).transpose()?)
        };
        Some(d.wb.add_dxf(color.as_deref(), a.bold, a.italic, fill.as_deref())?)
    } else {
        None
    };
    let look = match dxf {
        Some(i) => {
            let st = d.wb.styles()?;
            let l = st.describe_dxf(i).join(", ");
            if l.is_empty() {
                String::new()
            } else {
                format!(" → {l}")
            }
        }
        None => String::new(),
    };
    for (s, rs) in &groups {
        let p = d.wb.add_cond_format(s, rs, &rule, dxf)?;
        lines.push(format!("{}: conditional format {what}{look} (priority {p})", ranges_text(s, rs)));
    }
    let out = d.wb.save()?;
    Ok((out, json!({"layout": lines, "cells_set": 0, "changes": [], "settings_changed": ["conditionalFormatting"]})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn comparisons() {
        assert_eq!(parse_cmp("1:10", &number_or_formula).unwrap(), ("between".into(), "1".into(), Some("10".into())));
        assert_eq!(parse_cmp(">=0", &number_or_formula).unwrap(), ("greaterThanOrEqual".into(), "0".into(), None));
        assert_eq!(parse_cmp("not between 1 and 5", &number_or_formula).unwrap().0, "notBetween");
        assert_eq!(parse_cmp("2025-01-01..2025-12-31", &date_or_formula).unwrap().1, "45658");
        assert_eq!(parse_cmp("=Done", &cf_value).unwrap(), ("equal".into(), "\"Done\"".into(), None));
        assert_eq!(parse_cmp(">$B$1", &cf_value).unwrap().1, "$B$1");
        assert!(parse_cmp("lots", &number_or_formula).is_err());
    }
}
