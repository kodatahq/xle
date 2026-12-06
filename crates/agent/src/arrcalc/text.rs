//! TEXT() number formats: the common date and number codes. Anything else is unknown.

use super::value::num_text;
use super::{ymd, S};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Round half away from zero after removing binary noise (Excel's ROUND).
pub fn round_half_away(n: f64, d: i32) -> f64 {
    if !n.is_finite() {
        return n;
    }
    let f = 10f64.powi(d);
    let x = n * f;
    let x: f64 = format!("{:.14e}", x).parse().unwrap_or(x);
    let r = x.round();
    let out = r / f;
    let out: f64 = format!("{:.14e}", out).parse().unwrap_or(out);
    if out == 0.0 {
        0.0
    } else {
        out
    }
}

fn split_sections(f: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut q = false;
    let mut esc = false;
    for ch in f.chars() {
        if esc {
            out.last_mut().unwrap().push(ch);
            esc = false;
            continue;
        }
        match ch {
            '"' => q = !q,
            '\\' if !q => esc = true,
            ';' if !q => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        out.last_mut().unwrap().push(ch);
    }
    out
}

#[derive(Debug)]
enum Piece {
    Lit(String),
    Code(String),
}

fn pieces(sec: &str) -> Option<Vec<Piece>> {
    let mut out = vec![];
    let ch: Vec<char> = sec.chars().collect();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        match c {
            '"' => {
                let mut s = String::new();
                i += 1;
                while i < ch.len() && ch[i] != '"' {
                    s.push(ch[i]);
                    i += 1;
                }
                i += 1;
                out.push(Piece::Lit(s));
            }
            '\\' => {
                out.push(Piece::Lit(ch.get(i + 1)?.to_string()));
                i += 2;
            }
            '[' | '*' | '_' | '?' | '@' | 'E' | 'e' | 'G' | 'g' | 'B' | 'b' => {
                // Colours, conditions, elapsed time, fill, padding, scientific, General inside codes,
                // Buddhist years: not modelled.
                return None;
            }
            ' ' | '-' | '/' | ',' | '.' | ':' | '(' | ')' | '$' | '+' | '%' | '0' | '#' => {
                out.push(Piece::Code(c.to_string()));
                i += 1;
            }
            _ if c.is_ascii_alphabetic() => {
                let mut j = i;
                let lc = c.to_ascii_lowercase();
                if sec[sec.char_indices().nth(i).map(|x| x.0).unwrap_or(0)..].to_ascii_lowercase().starts_with("am/pm")
                {
                    out.push(Piece::Code("am/pm".into()));
                    i += 5;
                    continue;
                }
                while j < ch.len() && ch[j].to_ascii_lowercase() == lc {
                    j += 1;
                }
                out.push(Piece::Code(std::iter::repeat_n(lc, j - i).collect()));
                i = j;
            }
            // Letters of other languages' format codes (Swedish ÅÅÅÅ, …): not modelled.
            _ if c.is_alphabetic() => return None,
            _ => {
                out.push(Piece::Lit(c.to_string()));
                i += 1;
            }
        }
    }
    Some(out)
}

fn text_section(sec: &str, text: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = sec.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                for d in it.by_ref() {
                    if d == '"' {
                        break;
                    }
                    out.push(d);
                }
            }
            '\\' => out.push(it.next()?),
            '@' => out.push_str(text),
            c if c.is_alphanumeric() || matches!(c, '[' | '*' | '_' | '?') => return None,
            c => out.push(c),
        }
    }
    Some(out)
}

fn is_date_code(p: &Piece) -> bool {
    matches!(p, Piece::Code(c) if c.starts_with(['d', 'm', 'y', 'h', 's']) || c == "am/pm")
}

/// TEXT(value, format). `None` = this format is not modelled.
pub fn format(v: &S, fmt: &str) -> Option<S> {
    let n = match v {
        S::Num(n) => *n,
        S::Empty => 0.0,
        S::Bool(_) => return Some(S::Text(if *v == S::Bool(true) { "TRUE" } else { "FALSE" }.into())),
        S::Text(t) => match super::value::text_num(t) {
            Ok(n) => n,
            Err(true) => return None,
            // Text: the fourth section formats it (`@` is the text); without one it is unchanged.
            Err(false) => {
                let secs = split_sections(fmt);
                return match secs.get(3) {
                    Some(sec) => text_section(sec, t).map(S::Text),
                    None => Some(S::Text(t.clone())),
                };
            }
        },
        S::Err(e) => return Some(S::Err(e)),
    };
    let secs = split_sections(fmt);
    if secs.len() > 4 {
        return None;
    }
    let (sec, val, neg_sign) = if n < 0.0 && secs.len() >= 2 {
        (secs[1].as_str(), -n, false)
    } else if n == 0.0 && secs.len() >= 3 {
        (secs[2].as_str(), n, false)
    } else {
        (secs[0].as_str(), n.abs(), n < 0.0)
    };
    if sec.eq_ignore_ascii_case("general") {
        return num_text(n).map(S::Text);
    }
    if sec == "@" {
        return num_text(n).map(S::Text);
    }
    let ps = pieces(sec)?;
    if ps.iter().any(is_date_code) {
        if n < 0.0 {
            return Some(S::Err("#VALUE!"));
        }
        return date_format(&ps, n).map(S::Text);
    }
    number_format(&ps, val, neg_sign).map(S::Text)
}

fn date_format(ps: &[Piece], n: f64) -> Option<String> {
    let (y, mo, d) = ymd(n)?;
    let secs_total = ((n - n.floor()) * 86400.0).round() as i64;
    let (hh, mi, ss) = (secs_total / 3600, (secs_total / 60) % 60, secs_total % 60);
    if secs_total >= 86400 {
        return None;
    }
    let ampm = ps.iter().any(|p| matches!(p, Piece::Code(c) if c == "am/pm"));
    let wd = ((n.floor() as i64 + 6) % 7) as usize;
    let mut out = String::new();
    for (i, p) in ps.iter().enumerate() {
        match p {
            Piece::Lit(s) => out.push_str(s),
            Piece::Code(c) => {
                let prev_h = ps[..i].iter().rev().find_map(|q| match q {
                    Piece::Code(x) if x.starts_with(['h', 'm', 's', 'd', 'y']) => Some(x.starts_with('h')),
                    _ => None,
                });
                let next_s = ps[i + 1..].iter().find_map(|q| match q {
                    Piece::Code(x) if x.starts_with(['h', 'm', 's', 'd', 'y']) => Some(x.starts_with('s')),
                    _ => None,
                });
                match c.as_str() {
                    "yy" => out.push_str(&format!("{:02}", y % 100)),
                    "yyy" | "yyyy" => out.push_str(&format!("{y:04}")),
                    "y" => out.push_str(&format!("{:02}", y % 100)),
                    "m" | "mm" if prev_h == Some(true) || next_s == Some(true) => {
                        out.push_str(&if c == "m" { mi.to_string() } else { format!("{mi:02}") })
                    }
                    "m" => out.push_str(&mo.to_string()),
                    "mm" => out.push_str(&format!("{mo:02}")),
                    "mmm" => out.push_str(&MONTHS[mo as usize - 1][..3]),
                    "mmmm" => out.push_str(MONTHS[mo as usize - 1]),
                    "mmmmm" => out.push_str(&MONTHS[mo as usize - 1][..1]),
                    "d" => out.push_str(&d.to_string()),
                    "dd" => out.push_str(&format!("{d:02}")),
                    "ddd" => out.push_str(&DAYS[wd][..3]),
                    "dddd" => out.push_str(DAYS[wd]),
                    "h" | "hh" => {
                        let h = if ampm {
                            let h = hh % 12;
                            if h == 0 {
                                12
                            } else {
                                h
                            }
                        } else {
                            hh
                        };
                        out.push_str(&if c == "h" { h.to_string() } else { format!("{h:02}") })
                    }
                    "s" => out.push_str(&ss.to_string()),
                    "ss" => out.push_str(&format!("{ss:02}")),
                    "am/pm" => out.push_str(if hh < 12 { "AM" } else { "PM" }),
                    " " | "-" | "/" | "," | "." | ":" | "(" | ")" | "$" | "+" => out.push_str(c),
                    _ => return None,
                }
            }
        }
    }
    Some(out)
}

fn number_format(ps: &[Piece], val: f64, neg_sign: bool) -> Option<String> {
    // Layout: literals, digit placeholders (0 #), one optional '.', ',' between placeholders, '%'.
    let codes: Vec<&str> =
        ps.iter().filter_map(|p| if let Piece::Code(c) = p { Some(c.as_str()) } else { None }).collect();
    if codes.iter().any(|c| c.chars().any(|ch| ch.is_ascii_alphabetic())) {
        return None;
    }
    let first_ph = ps.iter().position(|p| matches!(p, Piece::Code(c) if c == "0" || c == "#"));
    let last_ph = ps.iter().rposition(|p| matches!(p, Piece::Code(c) if c == "0" || c == "#"));
    let pct = codes.contains(&"%");
    let mut v = if pct { val * 100.0 } else { val };
    let (Some(fp), Some(lp)) = (first_ph, last_ph) else {
        // No digits: only literals (and maybe %).
        let mut out = String::new();
        if neg_sign {
            out.push('-');
        }
        for p in ps {
            match p {
                Piece::Lit(s) => out.push_str(s),
                Piece::Code(c) => out.push_str(c),
            }
        }
        return Some(out);
    };
    let mut int_ph = String::new();
    let mut frac_ph = String::new();
    let mut seen_dot = false;
    let mut comma = false;
    for p in &ps[fp..=lp] {
        match p {
            Piece::Code(c) if c == "0" || c == "#" => {
                if seen_dot {
                    frac_ph.push_str(c)
                } else {
                    int_ph.push_str(c)
                }
            }
            Piece::Code(c) if c == "." => {
                if seen_dot {
                    return None;
                }
                seen_dot = true;
            }
            Piece::Code(c) if c == "," => {
                if seen_dot {
                    return None;
                }
                comma = true;
            }
            _ => return None,
        }
    }
    // A trailing comma right after the last placeholder scales by 1000: not modelled.
    if let Some(Piece::Code(c)) = ps.get(lp + 1) {
        if c == "," {
            return None;
        }
    }
    let decimals = frac_ph.len() as i32;
    v = super::text::round_half_away(v, decimals);
    let s = format!("{:.*}", decimals as usize, v);
    let (ip, fpart) = s.split_once('.').unwrap_or((&s, ""));
    let min_int = int_ph.chars().filter(|&c| c == '0').count();
    let mut ip = ip.trim_start_matches('0').to_string();
    while ip.len() < min_int {
        ip.insert(0, '0');
    }
    if comma {
        let b: Vec<char> = ip.chars().collect();
        let mut g = String::new();
        for (i, ch) in b.iter().enumerate() {
            if i > 0 && (b.len() - i).is_multiple_of(3) {
                g.push(',');
            }
            g.push(*ch);
        }
        ip = g;
    }
    // '#' decimals drop trailing zeros beyond the '0' decimals.
    let min_frac = frac_ph.chars().filter(|&c| c == '0').count();
    let mut fpart = fpart.to_string();
    while fpart.len() > min_frac && fpart.ends_with('0') {
        fpart.pop();
    }
    let mut digits = ip;
    if seen_dot {
        digits.push('.');
        digits.push_str(&fpart);
    }
    let mut out = String::new();
    let is_zero = v == 0.0;
    if neg_sign && !is_zero {
        out.push('-');
    }
    for p in &ps[..fp] {
        match p {
            Piece::Lit(s) => out.push_str(s),
            Piece::Code(c) => out.push_str(c),
        }
    }
    out.push_str(&digits);
    for p in &ps[lp + 1..] {
        match p {
            Piece::Lit(s) => out.push_str(s),
            Piece::Code(c) => out.push_str(c),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(v: f64, f: &str) -> String {
        match format(&S::Num(v), f) {
            Some(S::Text(s)) => s,
            x => panic!("{v} {f}: {x:?}"),
        }
    }
    #[test]
    fn formats() {
        assert_eq!(t(44197.0, "mmmm"), "January");
        assert_eq!(t(44197.0, "DD/MM/YYYY"), "01/01/2021");
        assert_eq!(t(44197.0, "mmm d, yyyy"), "Jan 1, 2021");
        assert_eq!(t(44197.0, "dddd"), "Friday");
        assert_eq!(t(44197.75, "h:mm AM/PM"), "6:00 PM");
        assert_eq!(t(44197.5, "hh:mm:ss"), "12:00:00");
        assert_eq!(t(1234.567, "#,##0.00"), "1,234.57");
        assert_eq!(t(0.125, "0.00"), "0.13");
        assert_eq!(t(0.5, "0%"), "50%");
        assert_eq!(t(-3.0, "0"), "-3");
        assert_eq!(t(5.0, "000"), "005");
        assert_eq!(t(0.5, "#.##"), ".5");
        assert_eq!(t(1234.0, "$#,##0"), "$1,234");
        assert_eq!(t(2.5, "General"), "2.5");
        assert!(format(&S::Num(1.0), "[Red]0").is_none());
        assert!(format(&S::Num(1.0), "0.0E+00").is_none());
        assert!(format(&S::Num(44926.0), "ÅÅÅÅ-MM-DD").is_none());
        assert_eq!(format(&S::Text("abc".into()), "0.00"), Some(S::Text("abc".into())));
        assert_eq!(format(&S::Text("abc".into()), "0;;;\\0"), Some(S::Text("0".into())));
        assert_eq!(format(&S::Text("abc".into()), "0;-0;0;\"<\"@\">\""), Some(S::Text("<abc>".into())));
        assert_eq!(t(-2.0, "0;;;\\0"), "");
        assert_eq!(t(15.0, "0;;;\\0"), "15");
    }
}
