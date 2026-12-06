//! Worksheet functions with Excel's array behaviour.

use super::value::{num, text_num, Area, Arr, S, UNKNOWN, V};
use super::{compare, plain_text, to_bool, to_num, to_text, Ev, Node, R};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

const DENSE_LIMIT: usize = 2_000_000;

fn unknown_v() -> V {
    V::S(S::unknown())
}

fn is_unknown(s: &S) -> bool {
    matches!(s, S::Err(e) if *e == UNKNOWN)
}

fn arg_count(name: &str, args: &[Node], min: usize, max: usize) -> R<()> {
    if args.len() < min || args.len() > max {
        return Err(format!("{name}: wrong number of arguments"));
    }
    Ok(())
}

pub fn call(ev: &Ev, name: &str, args: &[Node]) -> R<V> {
    // Functions with lazy arguments first.
    match name {
        "IF" => return if_(ev, args),
        "IFERROR" | "IFNA" => return iferror(ev, name, args),
        "CHOOSE" => return choose(ev, args),
        _ => {}
    }
    let vals: Vec<V> = args.iter().map(|a| ev.eval(a)).collect::<R<_>>()?;
    let missing: Vec<bool> = args.iter().map(|a| matches!(a, Node::Missing)).collect();
    call_vals(ev, name, &vals, &missing)
}

fn int_of(s: &S) -> Result<f64, S> {
    to_num(s).map(|n| n.trunc())
}

fn call_vals(ev: &Ev, name: &str, v: &[V], missing: &[bool]) -> R<V> {
    let n = v.len();
    let need = |min: usize, max: usize| -> R<()> {
        if n < min || n > max {
            Err(format!("{name}: wrong number of arguments"))
        } else {
            Ok(())
        }
    };
    // Legacy functions read an empty argument (`MATCH(x,r,)`) as 0/FALSE; dynamic-array functions
    // read it as omitted.
    let given = |i: usize| i < n;
    let present = |i: usize| i < n && !missing[i];
    Ok(match name {
        // ---- Logical and information ----
        "TRUE" => V::S(S::Bool(true)),
        "FALSE" => V::S(S::Bool(false)),
        "NA" => V::err("#N/A"),
        "NOT" => {
            need(1, 1)?;
            ev.map1(&v[0], &mut |s| match to_bool(s) {
                Ok(b) => S::Bool(!b),
                Err(e) => e,
            })?
        }
        "AND" | "OR" | "XOR" => {
            // (trues, falses) with multiplicity; text and blanks in arrays/references are skipped.
            let (mut t, mut f) = (0usize, 0usize);
            for x in v {
                if let V::S(s) = x {
                    if matches!(s, S::Empty) {
                        continue;
                    }
                    match to_bool(s) {
                        Ok(true) => t += 1,
                        Ok(false) => f += 1,
                        Err(e) => return Ok(V::S(e)),
                    }
                    continue;
                }
                let a = ev.arr(x)?;
                for (s, k) in a.runs() {
                    match s {
                        S::Num(x) if *x != 0.0 => t += k,
                        S::Num(_) => f += k,
                        S::Bool(true) => t += k,
                        S::Bool(false) => f += k,
                        S::Err(e) => return Ok(V::err(e)),
                        _ => {}
                    }
                }
            }
            if t + f == 0 {
                return Ok(V::err("#VALUE!"));
            }
            V::S(S::Bool(match name {
                "AND" => f == 0,
                "OR" => t > 0,
                _ => t % 2 == 1,
            }))
        }
        "ISNUMBER" | "ISTEXT" | "ISNONTEXT" | "ISBLANK" | "ISERROR" | "ISERR" | "ISNA" | "ISLOGICAL" => {
            need(1, 1)?;
            let nm = name.to_string();
            ev.map1(&v[0], &mut |s| {
                if is_unknown(s) {
                    return S::unknown();
                }
                S::Bool(match nm.as_str() {
                    "ISNUMBER" => matches!(s, S::Num(_)),
                    "ISTEXT" => matches!(s, S::Text(_)),
                    "ISNONTEXT" => !matches!(s, S::Text(_)),
                    "ISBLANK" => matches!(s, S::Empty),
                    "ISERROR" => s.is_err(),
                    "ISERR" => matches!(s, S::Err(e) if *e != "#N/A"),
                    "ISNA" => matches!(s, S::Err("#N/A")),
                    _ => matches!(s, S::Bool(_)),
                })
            })?
        }
        "N" | "T" => {
            need(1, 1)?;
            if Ev::is_multi(&v[0]) {
                return Ok(unknown_v());
            }
            let s = ev.scalar(&v[0])?.unwrap_or(S::Empty);
            V::S(match (name, s) {
                (_, S::Err(e)) => S::Err(e),
                ("N", S::Num(x)) => S::Num(x),
                ("N", S::Bool(b)) => S::Num(if b { 1.0 } else { 0.0 }),
                ("N", _) => S::Num(0.0),
                (_, S::Text(t)) => S::Text(t),
                _ => S::Text(String::new()),
            })
        }
        // ---- Math ----
        "ABS" | "INT" | "SQRT" | "SIGN" | "EXP" | "LN" | "LOG10" => {
            need(1, 1)?;
            let nm = name.to_string();
            ev.map1(&v[0], &mut |s| match to_num(s) {
                Ok(x) => match nm.as_str() {
                    "ABS" => num(x.abs()),
                    "INT" => num(x.floor()),
                    "SQRT" if x < 0.0 => S::Err("#NUM!"),
                    "SQRT" => num(x.sqrt()),
                    "SIGN" => num(if x > 0.0 {
                        1.0
                    } else if x < 0.0 {
                        -1.0
                    } else {
                        0.0
                    }),
                    "EXP" => num(x.exp()),
                    "LN" | "LOG10" if x <= 0.0 => S::Err("#NUM!"),
                    "LN" => num(x.ln()),
                    _ => num(x.log10()),
                },
                Err(e) => e,
            })?
        }
        "MOD" => {
            need(2, 2)?;
            ev.map_n(v, &mut |x| match (to_num(&x[0]), to_num(&x[1])) {
                (Ok(a), Ok(b)) => {
                    if b == 0.0 {
                        S::Err("#DIV/0!")
                    } else {
                        num(a - b * (a / b).floor())
                    }
                }
                (Err(e), _) | (_, Err(e)) => e,
            })?
        }
        "POWER" => {
            need(2, 2)?;
            ev.map_n(v, &mut |x| match (to_num(&x[0]), to_num(&x[1])) {
                (Ok(a), Ok(b)) => {
                    if a == 0.0 && b <= 0.0 {
                        S::Err(if b == 0.0 { "#NUM!" } else { "#DIV/0!" })
                    } else {
                        num(a.powf(b))
                    }
                }
                (Err(e), _) | (_, Err(e)) => e,
            })?
        }
        "ROUND" | "ROUNDUP" | "ROUNDDOWN" | "TRUNC" => {
            need(if name == "TRUNC" { 1 } else { 2 }, 2)?;
            let nm = name.to_string();
            let mut args = v.to_vec();
            if args.len() == 1 {
                args.push(V::S(S::Num(0.0)));
            }
            ev.map_n(&args, &mut |x| match (to_num(&x[0]), int_of(&x[1])) {
                (Ok(a), Ok(d)) => {
                    let d = d as i32;
                    match nm.as_str() {
                        "ROUND" => num(super::text::round_half_away(a, d)),
                        _ => {
                            let f = 10f64.powi(d);
                            let m: f64 = format!("{:.14e}", a * f).parse().unwrap_or(a * f);
                            let r = if nm == "ROUNDUP" {
                                if m >= 0.0 {
                                    m.ceil()
                                } else {
                                    m.floor()
                                }
                            } else {
                                m.trunc()
                            };
                            num(r / f)
                        }
                    }
                }
                (Err(e), _) | (_, Err(e)) => e,
            })?
        }
        "SUM" | "PRODUCT" | "AVERAGE" | "MAX" | "MIN" | "COUNT" | "MEDIAN" | "MAXA" | "MINA" => {
            aggregate_plain(ev, name, v)?
        }
        "COUNTA" => {
            let mut c = 0usize;
            for (i, x) in v.iter().enumerate() {
                match x {
                    V::S(S::Empty) if missing[i] => c += 1,
                    V::S(_) => c += 1,
                    _ => {
                        let a = ev.arr(x)?;
                        for (s, k) in a.runs() {
                            if !matches!(s, S::Empty) {
                                c += k;
                            }
                        }
                    }
                }
            }
            V::num(c as f64)
        }
        "COUNTBLANK" => {
            need(1, 1)?;
            let V::R(_) = &v[0] else { return Ok(V::err("#VALUE!")) };
            let a = ev.arr(&v[0])?;
            let mut c = 0usize;
            for (s, k) in a.runs() {
                match s {
                    S::Empty => c += k,
                    S::Text(t) if t.is_empty() => c += k,
                    S::Err(e) if *e == UNKNOWN => return Ok(unknown_v()),
                    _ => {}
                }
            }
            V::num(c as f64)
        }
        "SUMPRODUCT" => sumproduct(ev, v)?,
        "SMALL" | "LARGE" => {
            need(2, 2)?;
            let a = ev.arr(&v[0])?;
            let mut xs = vec![];
            for (s, k) in a.runs() {
                match s {
                    S::Num(x) => xs.extend(std::iter::repeat_n(*x, k)),
                    S::Err(e) => return Ok(V::err(e)),
                    _ => {}
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let large = name == "LARGE";
            ev.map1(&v[1], &mut |k| kth(&xs, k, large))?
        }
        "AGGREGATE" => aggregate_fn(ev, v)?,
        // ---- Text ----
        "LEN" | "TRIM" | "UPPER" | "LOWER" | "PROPER" | "CODE" | "CHAR" | "VALUE" | "DATEVALUE" | "CLEAN" => {
            need(1, 1)?;
            let nm = name.to_string();
            ev.map1(&v[0], &mut |s| text1(&nm, s))?
        }
        "LEFT" | "RIGHT" => {
            need(1, 2)?;
            let mut args = v.to_vec();
            if args.len() == 1 {
                args.push(V::S(S::Num(1.0)));
            }
            let right = name == "RIGHT";
            ev.map_n(&args, &mut |x| match (to_text(&x[0]), int_of(&x[1])) {
                (Ok(t), Ok(k)) => {
                    if k < 0.0 {
                        return S::Err("#VALUE!");
                    }
                    let ch: Vec<char> = t.chars().collect();
                    let k = (k as usize).min(ch.len());
                    S::Text(if right { ch[ch.len() - k..].iter().collect() } else { ch[..k].iter().collect() })
                }
                (Err(e), _) | (_, Err(e)) => e,
            })?
        }
        "MID" => {
            need(3, 3)?;
            ev.map_n(v, &mut |x| match (to_text(&x[0]), int_of(&x[1]), int_of(&x[2])) {
                (Ok(t), Ok(st), Ok(k)) => {
                    if st < 1.0 || k < 0.0 {
                        return S::Err("#VALUE!");
                    }
                    S::Text(t.chars().skip(st as usize - 1).take(k as usize).collect())
                }
                (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => e,
            })?
        }
        "REPT" => {
            need(2, 2)?;
            ev.map_n(v, &mut |x| match (to_text(&x[0]), int_of(&x[1])) {
                (Ok(t), Ok(k)) if k >= 0.0 && t.len() * k as usize <= 32767 => S::Text(t.repeat(k as usize)),
                (Ok(_), Ok(_)) => S::Err("#VALUE!"),
                (Err(e), _) | (_, Err(e)) => e,
            })?
        }
        "EXACT" => {
            need(2, 2)?;
            ev.map_n(v, &mut |x| match (to_text(&x[0]), to_text(&x[1])) {
                (Ok(a), Ok(b)) => S::Bool(a == b),
                (Err(e), _) | (_, Err(e)) => e,
            })?
        }
        "FIND" | "SEARCH" => {
            need(2, 3)?;
            let mut args = v.to_vec();
            if args.len() == 2 {
                args.push(V::S(S::Num(1.0)));
            }
            let search = name == "SEARCH";
            ev.map_n(&args, &mut |x| match (to_text(&x[0]), to_text(&x[1]), int_of(&x[2])) {
                (Ok(f), Ok(w), Ok(st)) => find(&f, &w, st, search),
                (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => e,
            })?
        }
        "SUBSTITUTE" => {
            need(3, 4)?;
            ev.map_n(v, &mut |x| {
                let (t, o, nw) = match (to_text(&x[0]), to_text(&x[1]), to_text(&x[2])) {
                    (Ok(a), Ok(b), Ok(c)) => (a, b, c),
                    (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return e,
                };
                if o.is_empty() {
                    return S::Text(t);
                }
                if x.len() == 4 {
                    let k = match int_of(&x[3]) {
                        Ok(k) if k >= 1.0 => k as usize,
                        Ok(_) => return S::Err("#VALUE!"),
                        Err(e) => return e,
                    };
                    match t.match_indices(&o).nth(k - 1) {
                        Some((i, _)) => S::Text(format!("{}{}{}", &t[..i], nw, &t[i + o.len()..])),
                        None => S::Text(t),
                    }
                } else {
                    S::Text(t.replace(&o, &nw))
                }
            })?
        }
        "TEXT" => {
            need(2, 2)?;
            ev.map_n(v, &mut |x| match to_text(&x[1]) {
                Ok(f) => super::text::format(&x[0], &f).unwrap_or(S::unknown()),
                Err(e) => e,
            })?
        }
        "CONCATENATE" => ev.map_n(v, &mut |x| {
            let mut out = String::new();
            for s in x {
                match to_text(s) {
                    Ok(t) => out.push_str(&t),
                    Err(e) => return e,
                }
            }
            S::Text(out)
        })?,
        "CONCAT" | "TEXTJOIN" => {
            let (delim, ignore, items) = if name == "TEXTJOIN" {
                need(3, 255)?;
                let d = match ev.scalar(&v[0])? {
                    Some(s) => match to_text(&s) {
                        Ok(t) => t,
                        Err(e) => return Ok(V::S(e)),
                    },
                    None => return Ok(unknown_v()),
                };
                if missing[1] {
                    return Ok(unknown_v());
                }
                let ig = match ev.scalar(&v[1])? {
                    Some(s) => match to_bool(&s) {
                        Ok(b) => b,
                        Err(e) => return Ok(V::S(e)),
                    },
                    None => return Ok(unknown_v()),
                };
                (d, ig, &v[2..])
            } else {
                (String::new(), false, v)
            };
            let mut parts: Vec<String> = vec![];
            for x in items {
                let a = ev.arr(x)?;
                let a = a.dense(DENSE_LIMIT).ok_or("array too large")?;
                for s in a.iter() {
                    match to_text(s) {
                        Ok(t) => {
                            if !(ignore && t.is_empty()) {
                                parts.push(t)
                            }
                        }
                        Err(e) => return Ok(V::S(e)),
                    }
                }
            }
            let out = parts.join(&delim);
            if out.chars().count() > 32767 {
                V::err("#VALUE!")
            } else {
                V::S(S::Text(out))
            }
        }
        // ---- Dates ----
        "DATE" => {
            need(3, 3)?;
            ev.map_n(v, &mut |x| match (int_of(&x[0]), int_of(&x[1]), int_of(&x[2])) {
                (Ok(y), Ok(m), Ok(d)) => {
                    if y < 0.0 || y > 9999.0 {
                        return S::Err("#NUM!");
                    }
                    match super::serial(y as i64, m as i64, d as i64) {
                        Some(s) => S::Num(s),
                        None => S::Err("#NUM!"),
                    }
                }
                (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => e,
            })?
        }
        "YEAR" | "MONTH" | "DAY" => {
            need(1, 1)?;
            let nm = name.to_string();
            ev.map1(&v[0], &mut |s| match to_num(s) {
                Ok(x) => match super::ymd(x) {
                    Some((y, m, d)) => S::Num(match nm.as_str() {
                        "YEAR" => y as f64,
                        "MONTH" => m as f64,
                        _ => d as f64,
                    }),
                    None => S::Err("#NUM!"),
                },
                Err(e) => e,
            })?
        }
        "WEEKDAY" => {
            need(1, 2)?;
            let mut args = v.to_vec();
            if args.len() == 1 {
                args.push(V::S(S::Num(1.0)));
            }
            ev.map_n(&args, &mut |x| match (to_num(&x[0]), int_of(&x[1])) {
                (Ok(d), Ok(t)) => {
                    if d < 0.0 {
                        return S::Err("#NUM!");
                    }
                    let sun0 = (d.floor() as i64 + 6).rem_euclid(7); // 0 = Sunday
                    let start = match t as i64 {
                        1 | 17 => 0,
                        2 | 11 => 1,
                        3 => return S::Num(((sun0 + 6) % 7) as f64),
                        12..=16 => t as i64 - 10,
                        _ => return S::Err("#NUM!"),
                    };
                    S::Num(((sun0 - start).rem_euclid(7) + 1) as f64)
                }
                (Err(e), _) | (_, Err(e)) => e,
            })?
        }
        "EOMONTH" | "EDATE" => {
            need(2, 2)?;
            let eom = name == "EOMONTH";
            ev.map_n(v, &mut |x| match (to_num(&x[0]), int_of(&x[1])) {
                (Ok(d), Ok(m)) => {
                    let Some((y, mo, dd)) = super::ymd(d) else { return S::Err("#NUM!") };
                    let target = mo as i64 + m as i64;
                    let r = if eom {
                        super::serial(y as i64, target + 1, 1).map(|s| s - 1.0)
                    } else {
                        let last = super::serial(y as i64, target + 1, 1)
                            .zip(super::serial(y as i64, target, 1))
                            .map(|(a, b)| a - b);
                        last.and_then(|l| super::serial(y as i64, target, (dd as i64).min(l as i64)))
                    };
                    r.map(S::Num).unwrap_or(S::Err("#NUM!"))
                }
                (Err(e), _) | (_, Err(e)) => e,
            })?
        }
        "WORKDAY" | "NETWORKDAYS" => {
            need(2, 3)?;
            // Holidays: numbers (dates) in an array or reference; blanks are skipped.
            let mut hol: Vec<i64> = vec![];
            if n == 3 && !missing[2] {
                let a = ev.arr(&v[2])?;
                for (s, _) in a.runs() {
                    match s {
                        S::Num(x) => hol.push(x.floor() as i64),
                        S::Empty => {}
                        S::Err(e) => return Ok(V::err(e)),
                        _ => return Ok(unknown_v()),
                    }
                }
            }
            hol.sort();
            let is_work = |d: i64| {
                let w = (d + 6).rem_euclid(7); // 0 = Sunday
                w != 0 && w != 6 && hol.binary_search(&d).is_err()
            };
            let wd = name == "WORKDAY";
            ev.map_n(&v[..2], &mut |x| {
                let a = match to_num(&x[0]) {
                    Ok(a) => a,
                    Err(e) => return e,
                };
                let b = match to_num(&x[1]) {
                    Ok(b) => b,
                    Err(e) => return e,
                };
                if a < 0.0 {
                    return S::Err("#NUM!");
                }
                let start = a.floor() as i64;
                if wd {
                    let k = b.trunc() as i64;
                    if k.abs() > 1_000_000 {
                        return S::Err("#NUM!");
                    }
                    let step = if k >= 0 { 1 } else { -1 };
                    let (mut d, mut left) = (start, k.abs());
                    while left > 0 {
                        d += step;
                        if is_work(d) {
                            left -= 1;
                        }
                    }
                    if d < 0 {
                        S::Err("#NUM!")
                    } else {
                        S::Num(d as f64)
                    }
                } else {
                    if b < 0.0 {
                        return S::Err("#NUM!");
                    }
                    let end = b.floor() as i64;
                    let (lo, hi, sign) = if start <= end { (start, end, 1.0) } else { (end, start, -1.0) };
                    if hi - lo > 10_000_000 {
                        return S::unknown();
                    }
                    S::Num(sign * (lo..=hi).filter(|d| is_work(*d)).count() as f64)
                }
            })?
        }
        // ---- Lookup and reference ----
        "ROW" | "COLUMN" => {
            need(0, 1)?;
            if n == 0 || missing[0] {
                return Ok(V::num(if name == "ROW" { ev.at.0 } else { ev.at.1 } as f64));
            }
            let V::R(a) = v[0] else {
                return Ok(match &v[0] {
                    V::S(S::Err(e)) => V::err(e),
                    _ => V::err("#VALUE!"),
                });
            };
            if name == "ROW" {
                if a.r1 == a.r2 {
                    V::num(a.r1 as f64)
                } else {
                    V::A(Rc::new(Arr::new(a.rows(), 1, (a.r1..=a.r2).map(|r| S::Num(r as f64)).collect())))
                }
            } else if a.c1 == a.c2 {
                V::num(a.c1 as f64)
            } else {
                V::A(Rc::new(Arr::new(1, a.cols(), (a.c1..=a.c2).map(|c| S::Num(c as f64)).collect())))
            }
        }
        "ROWS" | "COLUMNS" => {
            need(1, 1)?;
            let (r, c) = match &v[0] {
                V::R(a) => (a.rows(), a.cols()),
                V::A(a) => (a.rows, a.cols),
                V::S(S::Err(e)) => return Ok(V::err(e)),
                V::S(_) => (1, 1),
            };
            V::num(if name == "ROWS" { r } else { c } as f64)
        }
        "INDEX" => index(ev, v, missing)?,
        "MATCH" => {
            need(2, 3)?;
            let mt = if given(2) {
                match ev.scalar(&v[2])? {
                    Some(s) => match int_of(&s) {
                        Ok(t) => {
                            if t > 0.0 {
                                1
                            } else if t < 0.0 {
                                -1
                            } else {
                                0
                            }
                        }
                        Err(e) => return Ok(V::S(e)),
                    },
                    None => return Ok(unknown_v()),
                }
            } else {
                1
            };
            let a = ev.arr(&v[1])?;
            if a.rows > 1 && a.cols > 1 {
                return Ok(V::err("#N/A"));
            }
            let vec: Vec<S> = a.dense(DENSE_LIMIT).ok_or("array too large")?.data;
            ev.map1(&v[0], &mut |x| match lookup_pos(x, &vec, mt) {
                Ok(Some(i)) => S::Num((i + 1) as f64),
                Ok(None) => S::Err("#N/A"),
                Err(e) => e,
            })?
        }
        "VLOOKUP" | "HLOOKUP" => {
            need(3, 4)?;
            let approx = if given(3) {
                match ev.scalar(&v[3])? {
                    Some(s) => match to_bool(&s) {
                        Ok(b) => b,
                        Err(e) => return Ok(V::S(e)),
                    },
                    None => return Ok(unknown_v()),
                }
            } else {
                true
            };
            let idx = match ev.scalar(&v[2])? {
                Some(s) => match int_of(&s) {
                    Ok(i) => i,
                    Err(e) => return Ok(V::S(e)),
                },
                None => return Ok(unknown_v()),
            };
            let t = ev.arr(&v[1])?;
            let t = t.dense(DENSE_LIMIT).ok_or("array too large")?;
            let vert = name == "VLOOKUP";
            let width = if vert { t.cols } else { t.rows };
            if idx < 1.0 {
                return Ok(V::err("#VALUE!"));
            }
            if idx as usize > width {
                return Ok(V::err("#REF!"));
            }
            let keys: Vec<S> = if vert { (0..t.rows).map(|r| t.get(r, 0).clone()).collect() } else { t.row(0) };
            let k = idx as usize - 1;
            ev.map1(&v[0], &mut |x| match lookup_pos(x, &keys, if approx { 1 } else { 0 }) {
                Ok(Some(i)) => {
                    let s = if vert { t.get(i, k) } else { t.get(k, i) };
                    s.clone()
                }
                Ok(None) => S::Err("#N/A"),
                Err(e) => e,
            })?
        }
        "LOOKUP" => {
            need(2, 3)?;
            let lv = ev.arr(&v[1])?;
            if lv.rows > 1 && lv.cols > 1 && n == 2 {
                return Ok(unknown_v());
            }
            let keys = lv.dense(DENSE_LIMIT).ok_or("array too large")?.data;
            let res: Vec<S> =
                if n == 3 { ev.arr(&v[2])?.dense(DENSE_LIMIT).ok_or("array too large")?.data } else { keys.clone() };
            if n == 3 {
                let r = ev.arr(&v[2])?;
                if r.rows > 1 && r.cols > 1 {
                    return Ok(unknown_v());
                }
            }
            ev.map1(&v[0], &mut |x| match lookup_pos(x, &keys, 1) {
                Ok(Some(i)) => res.get(i).cloned().unwrap_or(S::Err("#N/A")),
                Ok(None) => S::Err("#N/A"),
                Err(e) => e,
            })?
        }
        "XLOOKUP" => {
            need(3, 6)?;
            let opt = |i: usize, d: f64| -> R<Result<f64, S>> {
                if !present(i) {
                    return Ok(Ok(d));
                }
                Ok(match ev.scalar(&v[i])? {
                    Some(s) => int_of(&s),
                    None => Err(S::unknown()),
                })
            };
            let mm = match opt(4, 0.0)? {
                Ok(x) => x,
                Err(e) => return Ok(V::S(e)),
            };
            let sm = match opt(5, 1.0)? {
                Ok(x) => x,
                Err(e) => return Ok(V::S(e)),
            };
            if mm != 0.0 && mm != 2.0 || (sm != 1.0 && sm != -1.0) {
                return Ok(unknown_v());
            }
            let la = ev.arr(&v[1])?;
            let ra = ev.arr(&v[2])?;
            if la.rows > 1 && la.cols > 1 {
                return Ok(V::err("#VALUE!"));
            }
            let vert = la.cols == 1 && la.rows > 1 || (la.rows == 1 && la.cols == 1 && ra.cols != 1);
            let len = la.len();
            if (vert && ra.rows != len) || (!vert && ra.cols != len) {
                return Ok(V::err("#VALUE!"));
            }
            let keys = la.dense(DENSE_LIMIT).ok_or("array too large")?.data;
            if Ev::is_multi(&v[0]) {
                // Several lookup values: one result each, in the lookup array's shape, when each
                // result is a single cell (the return array is a vector along the lookup).
                let single = if vert { ra.cols == 1 } else { ra.rows == 1 };
                if !single || (present(3) && Ev::is_multi(&v[3])) {
                    return Ok(unknown_v());
                }
                let xs = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
                let fallback = if present(3) { ev.scalar(&v[3])? } else { Some(S::Err("#N/A")) };
                let Some(fallback) = fallback else { return Ok(unknown_v()) };
                let mut d = Vec::with_capacity(xs.len());
                for x in &xs.data {
                    if matches!(x, S::Err(e) if *e == super::value::UNKNOWN) {
                        return Ok(unknown_v());
                    }
                    let pos = if sm == 1.0 {
                        exact_pos(x, keys.iter().enumerate())
                    } else {
                        exact_pos(x, keys.iter().enumerate().rev())
                    };
                    d.push(match pos {
                        Err(e) if e == S::unknown() => return Ok(unknown_v()),
                        Err(e) => e,
                        Ok(Some(i)) => {
                            if vert {
                                ra.get(i, 0).clone()
                            } else {
                                ra.get(0, i).clone()
                            }
                        }
                        Ok(None) => fallback.clone(),
                    });
                }
                return Ok(V::A(Rc::new(Arr::new(xs.rows, xs.cols, d))));
            }
            let x = ev.scalar(&v[0])?.unwrap();
            let pos = if sm == 1.0 {
                exact_pos(&x, keys.iter().enumerate())
            } else {
                exact_pos(&x, keys.iter().enumerate().rev())
            };
            match pos {
                Err(e) => V::S(e),
                Ok(Some(i)) => {
                    if vert {
                        if ra.cols == 1 {
                            V::S(ra.get(i, 0).clone())
                        } else {
                            V::A(Rc::new(Arr::new(1, ra.cols, ra.row(i))))
                        }
                    } else if ra.rows == 1 {
                        V::S(ra.get(0, i).clone())
                    } else {
                        V::A(Rc::new(Arr::new(ra.rows, 1, (0..ra.rows).map(|r| ra.get(r, i).clone()).collect())))
                    }
                }
                Ok(None) => {
                    if present(3) {
                        v[3].clone()
                    } else {
                        V::err("#N/A")
                    }
                }
            }
        }
        "OFFSET" => {
            need(3, 5)?;
            let V::R(base) = v[0] else { return Ok(V::err("#VALUE!")) };
            let mut ints = vec![];
            for (i, d) in [(1, 0.0), (2, 0.0), (3, base.rows() as f64), (4, base.cols() as f64)] {
                // An empty height or width keeps the reference's (Excel files confirm it).
                if !given(i) || (i >= 3 && missing[i]) {
                    ints.push(d);
                    continue;
                }
                match ev.scalar(&v[i])? {
                    Some(s) => match int_of(&s) {
                        Ok(x) => ints.push(x),
                        Err(e) => return Ok(V::S(e)),
                    },
                    None => return Ok(unknown_v()),
                }
            }
            let r1 = base.r1 as f64 + ints[0];
            let c1 = base.c1 as f64 + ints[1];
            let (h, w) = (ints[2], ints[3]);
            if h < 1.0 || w < 1.0 || r1 < 1.0 || c1 < 1.0 {
                return Ok(V::err("#REF!"));
            }
            let (r2, c2) = (r1 + h - 1.0, c1 + w - 1.0);
            if r2 > super::parse::MAX_ROW as f64 || c2 > super::parse::MAX_COL as f64 {
                return Ok(V::err("#REF!"));
            }
            V::R(Area { sheet: base.sheet, r1: r1 as u32, c1: c1 as u32, r2: r2 as u32, c2: c2 as u32 })
        }
        "TRANSPOSE" => {
            need(1, 1)?;
            let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
            let mut d = Vec::with_capacity(a.len());
            for c in 0..a.cols {
                for r in 0..a.rows {
                    d.push(a.get(r, c).clone());
                }
            }
            V::A(Rc::new(Arr::new(a.cols, a.rows, d)))
        }
        "MMULT" => {
            need(2, 2)?;
            let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
            let b = ev.arr(&v[1])?.dense(DENSE_LIMIT).ok_or("array too large")?;
            if a.cols != b.rows {
                return Ok(V::err("#VALUE!"));
            }
            if a.rows * b.cols * a.cols > 50_000_000 {
                return Err("MMULT too large".into());
            }
            let mut d = Vec::with_capacity(a.rows * b.cols);
            for i in 0..a.rows {
                for j in 0..b.cols {
                    let mut s = 0.0;
                    let mut bad = None;
                    for k in 0..a.cols {
                        match (a.get(i, k), b.get(k, j)) {
                            (S::Num(x), S::Num(y)) => s += x * y,
                            (S::Err(e), _) | (_, S::Err(e)) => {
                                bad = Some(S::Err(e));
                                break;
                            }
                            _ => {
                                bad = Some(S::Err("#VALUE!"));
                                break;
                            }
                        }
                    }
                    d.push(bad.unwrap_or(num(s)));
                }
            }
            V::A(Rc::new(Arr::new(a.rows, b.cols, d)))
        }
        // ---- Conditional aggregates ----
        "COUNTIF" | "SUMIF" | "AVERAGEIF" => {
            need(2, 3)?;
            let mut ranges = vec![v[0].clone()];
            let crits = vec![v[1].clone()];
            if name != "COUNTIF" {
                let sum = if given(2) { v[2].clone() } else { v[0].clone() };
                // The sum range takes the criteria range's shape from its top-left cell.
                let sum = match (sum, &v[0]) {
                    (V::R(s), V::R(c)) => V::R(Area {
                        sheet: s.sheet,
                        r1: s.r1,
                        c1: s.c1,
                        r2: s.r1 + (c.r2 - c.r1),
                        c2: s.c1 + (c.c2 - c.c1),
                    }),
                    (x, _) => x,
                };
                ranges.push(sum);
            }
            ifs(ev, name, ranges, crits)?
        }
        "COUNTIFS" | "SUMIFS" | "AVERAGEIFS" | "MAXIFS" | "MINIFS" => {
            let (sum, rest) = if name == "COUNTIFS" { (None, v) } else { (Some(v[0].clone()), &v[1..]) };
            if rest.is_empty() || rest.len() % 2 != 0 {
                return Err(format!("{name}: wrong number of arguments"));
            }
            let mut ranges = vec![];
            let mut crits = vec![];
            for p in rest.chunks(2) {
                ranges.push(p[0].clone());
                crits.push(p[1].clone());
            }
            if let Some(s) = sum {
                ranges.push(s);
            }
            ifs(ev, name, ranges, crits)?
        }
        // ---- Dynamic arrays ----
        "SEQUENCE" => {
            need(1, 4)?;
            let mut p = [1.0, 1.0, 1.0, 1.0];
            for (i, slot) in p.iter_mut().enumerate() {
                if present(i) {
                    match ev.scalar(&v[i])? {
                        Some(s) => match to_num(&s) {
                            Ok(x) => *slot = x,
                            Err(e) => return Ok(V::S(e)),
                        },
                        None => return Ok(unknown_v()),
                    }
                }
            }
            let (r, c) = (p[0].trunc(), p[1].trunc());
            if r < 1.0 || c < 1.0 {
                return Ok(V::err("#CALC!"));
            }
            if r * c > 1_000_000.0 {
                return Ok(V::err("#NUM!"));
            }
            let (r, c) = (r as usize, c as usize);
            V::A(Rc::new(Arr::new(r, c, (0..r * c).map(|i| num(p[2] + p[3] * i as f64)).collect())))
        }
        "UNIQUE" => unique(ev, v, missing)?,
        "FILTER" => filter(ev, v)?,
        "SORT" => sort(ev, v, missing)?,
        "SORTBY" => sortby(ev, v, missing)?,
        "TAKE" | "DROP" => take_drop(ev, name, v, missing)?,
        "CHOOSECOLS" | "CHOOSEROWS" => choose_lines(ev, name, v)?,
        "VSTACK" | "HSTACK" => stack(ev, name == "VSTACK", v)?,
        "TOCOL" | "TOROW" => to_line(ev, name == "TOCOL", v, missing)?,
        "WRAPROWS" | "WRAPCOLS" => wrap(ev, name == "WRAPROWS", v, missing)?,
        "EXPAND" => expand(ev, v, missing)?,
        "TEXTSPLIT" => textsplit(ev, v, missing)?,
        _ => return Err(format!("{name} is not supported by xle's array evaluator")),
    })
}

fn kth(xs: &[f64], k: &S, large: bool) -> S {
    let k = match to_num(k) {
        Ok(k) => k,
        Err(e) => return e,
    };
    if k.fract() != 0.0 {
        let k2 = k.ceil();
        if k2 < 1.0 || k2 as usize > xs.len() {
            return S::Err("#NUM!");
        }
        return S::unknown();
    }
    if k < 1.0 || k as usize > xs.len() {
        return S::Err("#NUM!");
    }
    let i = k as usize - 1;
    S::Num(if large { xs[xs.len() - 1 - i] } else { xs[i] })
}

fn if_(ev: &Ev, args: &[Node]) -> R<V> {
    arg_count("IF", args, 1, 3)?;
    let c = ev.eval(&args[0])?;
    let branch = |i: usize| -> R<V> {
        match args.get(i) {
            None => Ok(V::S(S::Bool(false))),
            Some(Node::Missing) => Ok(V::S(S::Num(0.0))),
            Some(n) => ev.eval(n),
        }
    };
    if let Some(s) = ev.scalar(&c)? {
        return match to_bool(&s) {
            Ok(true) => branch(1),
            Ok(false) => branch(2),
            Err(e) => Ok(V::S(e)),
        };
    }
    let a = branch(1)?;
    let b = branch(2)?;
    ev.map_n(&[c, a, b], &mut |x| match to_bool(&x[0]) {
        Ok(true) => x[1].clone(),
        Ok(false) => x[2].clone(),
        Err(e) => e,
    })
}

fn iferror(ev: &Ev, name: &str, args: &[Node]) -> R<V> {
    arg_count(name, args, 2, 2)?;
    let na_only = name == "IFNA";
    let caught = |s: &S| match s {
        S::Err(e) if *e == UNKNOWN => false,
        S::Err(e) => !na_only || *e == "#N/A",
        _ => false,
    };
    let x = ev.eval(&args[0])?;
    let alt = |ev: &Ev| -> R<V> {
        match &args[1] {
            Node::Missing => Ok(V::S(S::Num(0.0))),
            n => ev.eval(n),
        }
    };
    if let Some(s) = ev.scalar(&x)? {
        return if caught(&s) { alt(ev) } else { Ok(V::S(s)) };
    }
    let a = alt(ev)?;
    ev.map_n(&[x, a], &mut |x| if caught(&x[0]) { x[1].clone() } else { x[0].clone() })
}

fn choose(ev: &Ev, args: &[Node]) -> R<V> {
    if args.len() < 2 {
        return Err("CHOOSE: wrong number of arguments".into());
    }
    let i = ev.eval(&args[0])?;
    if let Some(s) = ev.scalar(&i)? {
        return match int_of(&s) {
            Ok(k) if k >= 1.0 && (k as usize) < args.len() => ev.eval(&args[k as usize]),
            Ok(_) => Ok(V::err("#VALUE!")),
            Err(e) => Ok(V::S(e)),
        };
    }
    let mut vals = vec![i];
    for a in &args[1..] {
        vals.push(ev.eval(a)?);
    }
    ev.map_n(&vals, &mut |x| match int_of(&x[0]) {
        Ok(k) if k >= 1.0 && (k as usize) < x.len() => x[k as usize].clone(),
        Ok(_) => S::Err("#VALUE!"),
        Err(e) => e,
    })
}

/// SUM, AVERAGE, MAX… : numbers in arrays and references; direct scalar arguments are coerced.
fn aggregate_plain(ev: &Ev, name: &str, v: &[V]) -> R<V> {
    let mut xs: Vec<f64> = vec![];
    let mut count_only = 0usize;
    let a_mode = name == "MAXA" || name == "MINA";
    for x in v {
        match x {
            V::S(s) => match s {
                // COUNT skips error arguments; the others return them.
                S::Err(e) if name != "COUNT" || *e == UNKNOWN => return Ok(V::err(e)),
                S::Err(_) | S::Empty => {}
                _ if name == "COUNT" => {
                    if to_num(s).is_ok() {
                        count_only += 1
                    } else if matches!(to_num(s), Err(S::Err(e)) if e == UNKNOWN) {
                        return Ok(unknown_v());
                    }
                }
                _ => match to_num(s) {
                    Ok(n) => xs.push(n),
                    Err(e) => return Ok(V::S(e)),
                },
            },
            _ => {
                let a = ev.arr(x)?;
                for (s, k) in a.runs() {
                    match s {
                        S::Num(n) => {
                            if name == "COUNT" {
                                count_only += k
                            } else {
                                xs.extend(std::iter::repeat_n(*n, k))
                            }
                        }
                        S::Err(e) if name != "COUNT" || *e == UNKNOWN => return Ok(V::err(e)),
                        S::Bool(b) if a_mode => xs.extend(std::iter::repeat_n(if *b { 1.0 } else { 0.0 }, k)),
                        S::Text(_) if a_mode => xs.extend(std::iter::repeat_n(0.0, k)),
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(match name {
        "COUNT" => V::num(count_only as f64),
        "SUM" => V::num(xs.iter().sum()),
        "PRODUCT" => V::num(if xs.is_empty() { 0.0 } else { xs.iter().product() }),
        "AVERAGE" => {
            if xs.is_empty() {
                V::err("#DIV/0!")
            } else {
                V::num(xs.iter().sum::<f64>() / xs.len() as f64)
            }
        }
        "MAX" | "MAXA" => {
            V::num(if xs.is_empty() { 0.0 } else { xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max) })
        }
        "MIN" | "MINA" => V::num(if xs.is_empty() { 0.0 } else { xs.iter().cloned().fold(f64::INFINITY, f64::min) }),
        _ => {
            if xs.is_empty() {
                return Ok(V::err("#NUM!"));
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let m = xs.len();
            V::num(if m % 2 == 1 { xs[m / 2] } else { (xs[m / 2 - 1] + xs[m / 2]) / 2.0 })
        }
    })
}

fn sumproduct(ev: &Ev, v: &[V]) -> R<V> {
    let arrs: Vec<Rc<Arr>> = v.iter().map(|x| ev.arr(x)).collect::<R<_>>()?;
    let (rows, cols) = (arrs[0].rows, arrs[0].cols);
    if arrs.iter().any(|a| a.rows != rows || a.cols != cols) {
        return Ok(V::err("#VALUE!"));
    }
    let stored = arrs.iter().map(|a| a.stored).max().unwrap_or(rows);
    let mut total = 0.0;
    let mut row_sum = |r: usize, mult: f64| -> Result<(), S> {
        for c in 0..cols {
            let mut p = 1.0;
            for a in &arrs {
                match a.get(r, c) {
                    S::Num(x) => p *= x,
                    S::Err(e) => return Err(S::Err(e)),
                    _ => p = 0.0,
                }
            }
            total += p * mult;
        }
        Ok(())
    };
    for r in 0..stored {
        if let Err(e) = row_sum(r, 1.0) {
            return Ok(V::S(e));
        }
    }
    if stored < rows {
        if let Err(e) = row_sum(stored, (rows - stored) as f64) {
            return Ok(V::S(e));
        }
    }
    Ok(V::num(total))
}

/// AGGREGATE(function, options, ref1/array, [k | ref2…]).
fn aggregate_fn(ev: &Ev, v: &[V]) -> R<V> {
    if v.len() < 3 {
        return Err("AGGREGATE: wrong number of arguments".into());
    }
    let (Some(f), Some(o)) = (ev.scalar(&v[0])?, ev.scalar(&v[1])?) else { return Ok(unknown_v()) };
    let (f, o) = match (int_of(&f), int_of(&o)) {
        (Ok(f), Ok(o)) => (f as i64, o as i64),
        (Err(e), _) | (_, Err(e)) => return Ok(V::S(e)),
    };
    if !(1..=19).contains(&f) || !(0..=7).contains(&o) {
        return Ok(V::err("#VALUE!"));
    }
    let skip_err = matches!(o, 2 | 3 | 6 | 7);
    let skip_hidden = matches!(o, 1 | 3 | 5 | 7);
    let skip_nested = o <= 3;
    let data_args: &[V] = if f >= 14 { &v[2..3] } else { &v[2..] };
    let mut xs: Vec<f64> = vec![];
    for x in data_args {
        match x {
            V::R(a) => {
                let arr = ev.area(a)?;
                for r in 0..arr.stored.min(a.rows()) {
                    let row = a.r1 + r as u32;
                    if skip_hidden {
                        match ev.ctx.row_hidden(a.sheet, row) {
                            Some(true) => continue,
                            Some(false) => {}
                            None => return Ok(unknown_v()),
                        }
                    }
                    for c in 0..arr.cols {
                        if skip_nested && ev.ctx.is_subtotal(a.sheet, row, a.c1 + c as u32) {
                            continue;
                        }
                        match arr.get(r, c) {
                            S::Num(n) => xs.push(*n),
                            S::Err(e) if *e == UNKNOWN => return Ok(unknown_v()),
                            S::Err(e) if !skip_err => return Ok(V::err(e)),
                            _ => {}
                        }
                    }
                }
            }
            V::S(S::Err(e)) if *e == UNKNOWN || !skip_err => return Ok(V::err(e)),
            V::S(s) if f < 14 => match to_num(s) {
                Ok(n) => xs.push(n),
                Err(e) => return Ok(V::S(e)),
            },
            _ => {
                let a = ev.arr(x)?;
                for (s, k) in a.runs() {
                    match s {
                        S::Num(n) => xs.extend(std::iter::repeat_n(*n, k)),
                        S::Err(e) if *e == UNKNOWN => return Ok(unknown_v()),
                        S::Err(e) if !skip_err => return Ok(V::err(e)),
                        _ => {}
                    }
                }
            }
        }
    }
    if f >= 14 {
        let Some(k) = v.get(3) else { return Ok(V::err("#VALUE!")) };
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        return ev.map1(k, &mut |k| {
            let kn = match to_num(k) {
                Ok(x) => x,
                Err(e) => return e,
            };
            match f {
                14 => kth(&xs, k, true),
                15 => kth(&xs, k, false),
                16 | 17 => {
                    let p = if f == 17 { kn.trunc() / 4.0 } else { kn };
                    if f == 17 && !(0.0..=4.0).contains(&kn.trunc()) || !(0.0..=1.0).contains(&p) || xs.is_empty() {
                        return S::Err("#NUM!");
                    }
                    let h = (xs.len() - 1) as f64 * p;
                    let lo = h.floor() as usize;
                    let hi = (lo + 1).min(xs.len() - 1);
                    num(xs[lo] + (h - lo as f64) * (xs[hi] - xs[lo]))
                }
                _ => S::unknown(),
            }
        });
    }
    let m = xs.len() as f64;
    let mean = if m > 0.0 { xs.iter().sum::<f64>() / m } else { 0.0 };
    let ss: f64 = xs.iter().map(|x| (x - mean) * (x - mean)).sum();
    Ok(match f {
        1 if m == 0.0 => V::err("#DIV/0!"),
        1 => V::num(mean),
        2 => V::num(m),
        3 => return Ok(unknown_v()),
        4 => V::num(if xs.is_empty() { 0.0 } else { xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max) }),
        5 => V::num(if xs.is_empty() { 0.0 } else { xs.iter().cloned().fold(f64::INFINITY, f64::min) }),
        6 => V::num(if xs.is_empty() { 0.0 } else { xs.iter().product() }),
        7 | 10 if m < 2.0 => V::err("#DIV/0!"),
        8 | 11 if m < 1.0 => V::err("#DIV/0!"),
        7 => V::num((ss / (m - 1.0)).sqrt()),
        8 => V::num((ss / m).sqrt()),
        9 => V::num(xs.iter().sum()),
        10 => V::num(ss / (m - 1.0)),
        11 => V::num(ss / m),
        12 => {
            if xs.is_empty() {
                return Ok(V::err("#NUM!"));
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let n = xs.len();
            V::num(if n % 2 == 1 { xs[n / 2] } else { (xs[n / 2 - 1] + xs[n / 2]) / 2.0 })
        }
        _ => unknown_v(),
    })
}

fn text1(name: &str, s: &S) -> S {
    if let S::Err(e) = s {
        return S::Err(e);
    }
    match name {
        "VALUE" => match s {
            S::Num(n) => S::Num(*n),
            S::Empty => S::Num(0.0),
            S::Bool(_) => S::Err("#VALUE!"),
            S::Text(t) => match text_num(t) {
                Ok(n) => S::Num(n),
                Err(true) => S::unknown(),
                Err(false) => S::Err("#VALUE!"),
            },
            S::Err(e) => S::Err(e),
        },
        "DATEVALUE" => match s {
            S::Text(t) => {
                let t = t.trim();
                let p: Vec<&str> = t.split('-').collect();
                if p.len() == 3
                    && p[0].len() == 4
                    && p.iter().all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()))
                {
                    let (y, m, d): (i64, i64, i64) =
                        (p[0].parse().unwrap(), p[1].parse().unwrap(), p[2].parse().unwrap());
                    if (1..=12).contains(&m) && (1..=31).contains(&d) {
                        if let (Some(a), Some(b)) = (super::serial(y, m, d), super::serial(y, m + 1, 1)) {
                            if a < b {
                                return S::Num(a);
                            }
                        }
                    }
                    return S::Err("#VALUE!");
                }
                match text_num(t) {
                    Err(false) if !t.chars().any(|c| c.is_ascii_digit()) => S::Err("#VALUE!"),
                    _ => S::unknown(),
                }
            }
            _ => S::Err("#VALUE!"),
        },
        "CODE" => match to_text(s) {
            Ok(t) => match t.chars().next() {
                None => S::Err("#VALUE!"),
                Some(c) if c.is_ascii() => S::Num(c as u32 as f64),
                Some(_) => S::unknown(),
            },
            Err(e) => e,
        },
        "CHAR" => match to_num(s) {
            Ok(n) if (1.0..256.0).contains(&n.trunc()) => {
                let k = n.trunc() as u8;
                if k < 128 {
                    S::Text((k as char).to_string())
                } else {
                    S::unknown()
                }
            }
            Ok(_) => S::Err("#VALUE!"),
            Err(e) => e,
        },
        _ => match to_text(s) {
            Ok(t) => match name {
                "LEN" => S::Num(t.chars().count() as f64),
                "TRIM" => S::Text(t.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")),
                "UPPER" => S::Text(t.to_uppercase()),
                "LOWER" => S::Text(t.to_lowercase()),
                "CLEAN" => S::Text(t.chars().filter(|c| (*c as u32) >= 32).collect()),
                _ => {
                    // PROPER
                    if !t.is_ascii() {
                        return S::unknown();
                    }
                    let mut out = String::new();
                    let mut prev_letter = false;
                    for c in t.chars() {
                        out.push(if prev_letter { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() });
                        prev_letter = c.is_ascii_alphabetic();
                    }
                    S::Text(out)
                }
            },
            Err(e) => e,
        },
    }
}

/// Excel wildcard match of a whole string (`*`, `?`, `~` escape), case-insensitive.
pub fn wild_full(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.chars().flat_map(|c| c.to_lowercase()).collect();
    let t: Vec<char> = text.chars().flat_map(|c| c.to_lowercase()).collect();
    wild_at(&p, &t, true).is_some()
}

/// Match `p` against the start of `t`; with `full` the whole of `t`. Returns matched length.
fn wild_at(p: &[char], t: &[char], full: bool) -> Option<usize> {
    fn go(p: &[char], t: &[char], ti: usize, full: bool) -> Option<usize> {
        if p.is_empty() {
            return if !full || ti == t.len() { Some(ti) } else { None };
        }
        match p[0] {
            '*' => {
                if !full {
                    // Shortest match is enough for a position.
                    for k in ti..=t.len() {
                        if let Some(x) = go(&p[1..], t, k, full) {
                            return Some(x);
                        }
                    }
                    None
                } else {
                    for k in (ti..=t.len()).rev() {
                        if let Some(x) = go(&p[1..], t, k, full) {
                            return Some(x);
                        }
                    }
                    None
                }
            }
            '?' => {
                if ti < t.len() {
                    go(&p[1..], t, ti + 1, full)
                } else {
                    None
                }
            }
            '~' if p.len() > 1 && matches!(p[1], '*' | '?' | '~') => {
                if ti < t.len() && t[ti] == p[1] {
                    go(&p[2..], t, ti + 1, full)
                } else {
                    None
                }
            }
            c => {
                if ti < t.len() && t[ti] == c {
                    go(&p[1..], t, ti + 1, full)
                } else {
                    None
                }
            }
        }
    }
    go(p, t, 0, full)
}

fn has_wild(s: &str) -> bool {
    s.contains(['*', '?', '~'])
}

fn find(f: &str, w: &str, start: f64, search: bool) -> S {
    let wc: Vec<char> = w.chars().collect();
    if start < 1.0 || start as usize > wc.len() + 1 {
        return S::Err("#VALUE!");
    }
    let st = start as usize - 1;
    if f.is_empty() {
        return S::Num(start);
    }
    if search {
        let p: Vec<char> = f.chars().flat_map(|c| c.to_lowercase()).collect();
        let t: Vec<char> = w.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
        if w.chars().any(|c| c.to_lowercase().count() != 1) {
            return S::unknown();
        }
        for i in st..t.len() {
            if wild_at(&p, &t[i..], false).is_some() {
                return S::Num((i + 1) as f64);
            }
        }
        S::Err("#VALUE!")
    } else {
        let fc: Vec<char> = f.chars().collect();
        for i in st..wc.len() {
            if wc[i..].starts_with(&fc) {
                return S::Num((i + 1) as f64);
            }
        }
        S::Err("#VALUE!")
    }
}

/// Exact match position (MATCH 0, XLOOKUP 0): wildcards for text.
fn exact_pos<'x>(x: &S, it: impl Iterator<Item = (usize, &'x S)>) -> Result<Option<usize>, S> {
    match x {
        S::Err(e) => return Err(S::Err(e)),
        S::Empty => return Err(S::unknown()),
        _ => {}
    }
    for (i, s) in it {
        if is_unknown(s) {
            return Err(S::unknown());
        }
        let hit = match (x, s) {
            (S::Num(a), S::Num(b)) => a == b,
            (S::Bool(a), S::Bool(b)) => a == b,
            (S::Text(p), S::Text(t)) => {
                if has_wild(p) {
                    wild_full(p, t)
                } else {
                    p == t || p.to_lowercase() == t.to_lowercase()
                }
            }
            _ => false,
        };
        if hit {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

/// Position for MATCH/VLOOKUP/LOOKUP. `mt` 0 exact, 1 largest ≤, -1 smallest ≥ (sorted data only).
fn lookup_pos(x: &S, vec: &[S], mt: i32) -> Result<Option<usize>, S> {
    if mt == 0 {
        return exact_pos(x, vec.iter().enumerate());
    }
    match x {
        S::Err(e) => return Err(S::Err(e)),
        S::Empty => return Err(S::unknown()),
        _ => {}
    }
    let same = |s: &S| matches!((x, s), (S::Num(_), S::Num(_)) | (S::Text(_), S::Text(_)) | (S::Bool(_), S::Bool(_)));
    // Only data Excel's binary search handles predictably: one type, sorted, errors anywhere, blanks at the end.
    let last_non_empty = vec.iter().rposition(|s| !matches!(s, S::Empty));
    let mut prev: Option<&S> = None;
    let mut best = None;
    for (i, s) in vec.iter().enumerate() {
        match s {
            S::Err(e) if *e == UNKNOWN => return Err(S::unknown()),
            S::Err(_) => continue,
            S::Empty if last_non_empty.is_none_or(|l| i > l) => continue,
            _ if !same(s) => return Err(S::unknown()),
            _ => {}
        }
        if let Some(p) = prev {
            match compare(p, s) {
                Some(o) if (mt == 1 && o != Ordering::Greater) || (mt == -1 && o != Ordering::Less) => {}
                _ => return Err(S::unknown()),
            }
        }
        prev = Some(s);
        match compare(s, x) {
            None => return Err(S::unknown()),
            Some(o) => {
                if (mt == 1 && o != Ordering::Greater) || (mt == -1 && o != Ordering::Less) {
                    best = Some(i);
                }
            }
        }
    }
    Ok(best)
}

fn index(ev: &Ev, v: &[V], missing: &[bool]) -> R<V> {
    if v.len() < 2 || v.len() > 4 {
        return Err("INDEX: wrong number of arguments".into());
    }
    if v.len() == 4 && !missing[3] {
        return Ok(unknown_v());
    }
    let given = |i: usize| i < v.len() && !missing[i];
    let (rows, cols) = match &v[0] {
        V::R(a) => (a.rows(), a.cols()),
        V::A(a) => (a.rows, a.cols),
        V::S(S::Err(e)) => return Ok(V::err(e)),
        V::S(_) => (1, 1),
    };
    let rv = if given(1) { v[1].clone() } else { V::S(S::Num(0.0)) };
    let cv = if given(2) { v[2].clone() } else { V::S(S::Num(0.0)) };
    let one_arg = !given(2);
    // Resolve (row, col) indices to a 0-based cell, or a whole row/column (None).
    let pick = |r: f64, c: f64| -> Result<(Option<usize>, Option<usize>), S> {
        let (mut r, mut c) = (r, c);
        if one_arg && rows == 1 && cols > 1 {
            c = r;
            r = 0.0;
            if c == 0.0 {
                return Ok((Some(0), None));
            }
        }
        if r < 0.0 || c < 0.0 || r as usize > rows || c as usize > cols {
            return Err(S::Err("#REF!"));
        }
        if one_arg && cols > 1 && rows > 1 && !given(2) {
            // INDEX(2-D, r) = whole row r.
        }
        let rr = if r == 0.0 { None } else { Some(r as usize - 1) };
        let cc = if c == 0.0 {
            if cols == 1 {
                Some(0)
            } else {
                None
            }
        } else {
            Some(c as usize - 1)
        };
        let rr = if rr.is_none() && rows == 1 { Some(0) } else { rr };
        Ok((rr, cc))
    };
    let (rs, cs) = (ev.scalar(&rv)?, ev.scalar(&cv)?);
    if let (Some(r), Some(c)) = (&rs, &cs) {
        let (r, c) = match (int_of(r), int_of(c)) {
            (Ok(r), Ok(c)) => (r, c),
            (Err(e), _) | (_, Err(e)) => return Ok(V::S(e)),
        };
        let (rr, cc) = match pick(r, c) {
            Ok(x) => x,
            Err(e) => return Ok(V::S(e)),
        };
        return Ok(match &v[0] {
            V::R(a) => {
                let (r1, r2) = match rr {
                    Some(i) => (a.r1 + i as u32, a.r1 + i as u32),
                    None => (a.r1, a.r2),
                };
                let (c1, c2) = match cc {
                    Some(j) => (a.c1 + j as u32, a.c1 + j as u32),
                    None => (a.c1, a.c2),
                };
                V::R(Area { sheet: a.sheet, r1, c1, r2, c2 })
            }
            V::A(a) => match (rr, cc) {
                (Some(i), Some(j)) => V::S(a.get(i, j).clone()),
                (Some(i), None) => V::A(Rc::new(Arr::new(1, a.cols, a.row(i)))),
                (None, Some(j)) => {
                    V::A(Rc::new(Arr::new(a.rows, 1, (0..a.rows).map(|i| a.get(i, j).clone()).collect())))
                }
                (None, None) => v[0].clone(),
            },
            V::S(s) => V::S(s.clone()),
        });
    }
    // Array of indices: one value per index (Excel lifts INDEX in array formulas).
    let src = ev.arr(&v[0])?;
    ev.map_n(&[rv, cv], &mut |x| {
        let (r, c) = match (int_of(&x[0]), int_of(&x[1])) {
            (Ok(r), Ok(c)) => (r, c),
            (Err(e), _) | (_, Err(e)) => return e,
        };
        match pick(r, c) {
            Ok((Some(i), Some(j))) => src.get(i, j).clone(),
            Ok(_) => S::unknown(),
            Err(e) => e,
        }
    })
}

/// A COUNTIF-style criterion.
enum Crit {
    Num(f64, bool), // equal (true) / not equal (false)
    Bool(bool, bool),
    Err(&'static str, bool),
    Text(String, bool),     // wildcard pattern
    Cmp(Ordering, bool, S), // (ordering wanted, or-equal, operand)
    Blank,                  // "" : empty cells and empty text
    BlankOnly,              // "=" : empty cells
    NonBlank,               // "<>"
    Unknown,
}

fn crit_of(s: &S) -> Crit {
    match s {
        S::Num(n) => Crit::Num(*n, true),
        S::Bool(b) => Crit::Bool(*b, true),
        S::Err(e) if *e == UNKNOWN => Crit::Unknown,
        S::Err(e) => Crit::Err(e, true),
        // Excel: "If the criteria argument is a reference to an empty cell, the COUNTIFS function treats
        // the empty cell as a 0 value" (the same for COUNTIF, SUMIF(S), AVERAGEIF(S), MAXIFS, MINIFS).
        S::Empty => Crit::Num(0.0, true),
        S::Text(t) => {
            let (op, rest) = if let Some(r) = t.strip_prefix(">=") {
                (">=", r)
            } else if let Some(r) = t.strip_prefix("<=") {
                ("<=", r)
            } else if let Some(r) = t.strip_prefix("<>") {
                ("<>", r)
            } else if let Some(r) = t.strip_prefix('>') {
                (">", r)
            } else if let Some(r) = t.strip_prefix('<') {
                ("<", r)
            } else if let Some(r) = t.strip_prefix('=') {
                ("=", r)
            } else {
                ("", t.as_str())
            };
            let eq = op != "<>";
            if rest.is_empty() {
                return match op {
                    "" => Crit::Blank,
                    "=" => Crit::BlankOnly,
                    "<>" => Crit::NonBlank,
                    _ => Crit::Unknown,
                };
            }
            let operand = match text_num(rest) {
                Ok(n) => S::Num(n),
                Err(true) => return Crit::Unknown,
                Err(false) => {
                    if rest.eq_ignore_ascii_case("TRUE") || rest.eq_ignore_ascii_case("FALSE") {
                        S::Bool(rest.eq_ignore_ascii_case("TRUE"))
                    } else if let Some(e) = super::parse::ERRORS.iter().find(|e| e.eq_ignore_ascii_case(rest)) {
                        S::Err(e)
                    } else {
                        S::Text(rest.to_string())
                    }
                }
            };
            match op {
                "" | "=" | "<>" => match operand {
                    S::Num(n) => Crit::Num(n, eq),
                    S::Bool(b) => Crit::Bool(b, eq),
                    S::Err(e) => Crit::Err(e, eq),
                    S::Text(p) => Crit::Text(p, eq),
                    S::Empty => Crit::Unknown,
                },
                _ => {
                    if matches!(operand, S::Bool(_) | S::Err(_)) {
                        return Crit::Unknown;
                    }
                    let (o, or_eq) = match op {
                        ">" => (Ordering::Greater, false),
                        ">=" => (Ordering::Greater, true),
                        "<" => (Ordering::Less, false),
                        _ => (Ordering::Less, true),
                    };
                    Crit::Cmp(o, or_eq, operand)
                }
            }
        }
    }
}

/// Does `cell` meet `c`? `None` = unknown.
fn crit_match(c: &Crit, cell: &S) -> Option<bool> {
    if is_unknown(cell) {
        return None;
    }
    let text_is_num = |t: &str| text_num(t).is_ok();
    Some(match c {
        Crit::Unknown => return None,
        Crit::Num(n, eq) => {
            let hit = match cell {
                S::Num(x) => x == n,
                S::Text(t) if text_is_num(t) => return None,
                _ => false,
            };
            hit == *eq
        }
        Crit::Bool(b, eq) => (matches!(cell, S::Bool(x) if x == b)) == *eq,
        Crit::Err(e, eq) => (matches!(cell, S::Err(x) if x == e)) == *eq,
        Crit::Text(p, eq) => {
            let hit = match cell {
                S::Text(t) => {
                    if has_wild(p) {
                        wild_full(p, t)
                    } else {
                        t == p || t.to_lowercase() == p.to_lowercase()
                    }
                }
                _ => false,
            };
            hit == *eq
        }
        Crit::Blank => match cell {
            S::Empty => true,
            S::Text(t) => t.is_empty(),
            _ => false,
        },
        Crit::BlankOnly => matches!(cell, S::Empty),
        Crit::NonBlank => match cell {
            S::Empty => false,
            S::Text(t) if t.is_empty() => return None,
            _ => true,
        },
        Crit::Cmp(o, or_eq, operand) => {
            let comparable = matches!((cell, operand), (S::Num(_), S::Num(_)) | (S::Text(_), S::Text(_)));
            if !comparable {
                false
            } else {
                if let (S::Text(a), S::Text(b)) = (cell, operand) {
                    if !(plain_text(a) && plain_text(b)) || has_wild(b) {
                        return None;
                    }
                }
                {
                    let x = compare(cell, operand)?;
                    x == *o || (*or_eq && x == Ordering::Equal)
                }
            }
        }
    })
}

/// COUNTIF(S)/SUMIF(S)/AVERAGEIF(S)/MAXIFS/MINIFS. `ranges` are the criteria ranges, then the value
/// range (all but COUNT*). Criteria given as arrays lift the function.
fn ifs(ev: &Ev, name: &str, ranges: Vec<V>, crits: Vec<V>) -> R<V> {
    let mut areas = vec![];
    for r in &ranges {
        match r {
            V::R(a) => areas.push(ev.area(a)?),
            V::S(S::Err(e)) => return Ok(V::err(e)),
            _ => return Err(format!("{name} needs ranges, not arrays")),
        }
    }
    let (rows, cols) = (areas[0].rows, areas[0].cols);
    if areas.iter().any(|a| a.rows != rows || a.cols != cols) {
        return Ok(V::err("#VALUE!"));
    }
    let stored = areas.iter().map(|a| a.stored).max().unwrap_or(rows).min(rows);
    let nc = crits.len();
    let kind = name.to_string();
    ev.map_n(&crits, &mut |cs| {
        let cr: Vec<Crit> = cs.iter().map(crit_of).collect();
        let mut count = 0.0;
        let mut vals: Vec<(f64, f64)> = vec![]; // (value, multiplicity)
        let mut row = |r: usize, mult: usize| -> Result<(), S> {
            for c in 0..cols {
                let mut ok = true;
                for (i, k) in cr.iter().enumerate() {
                    match crit_match(k, areas[i].get(r, c)) {
                        Some(true) => {}
                        Some(false) => {
                            ok = false;
                            break;
                        }
                        None => return Err(S::unknown()),
                    }
                }
                if !ok {
                    continue;
                }
                count += mult as f64;
                if areas.len() > nc {
                    match areas[nc].get(r, c) {
                        S::Num(x) => vals.push((*x, mult as f64)),
                        S::Err(e) => return Err(S::Err(e)),
                        _ => {}
                    }
                }
            }
            Ok(())
        };
        for r in 0..stored {
            if let Err(e) = row(r, 1) {
                return e;
            }
        }
        if stored < rows {
            if let Err(e) = row(stored, rows - stored) {
                return e;
            }
        }
        match kind.as_str() {
            "COUNTIF" | "COUNTIFS" => S::Num(count),
            "SUMIF" | "SUMIFS" => num(vals.iter().map(|(x, m)| x * m).sum()),
            "AVERAGEIF" | "AVERAGEIFS" => {
                let n: f64 = vals.iter().map(|(_, m)| m).sum();
                if n == 0.0 {
                    S::Err("#DIV/0!")
                } else {
                    num(vals.iter().map(|(x, m)| x * m).sum::<f64>() / n)
                }
            }
            "MAXIFS" => {
                num(if vals.is_empty() { 0.0 } else { vals.iter().map(|x| x.0).fold(f64::NEG_INFINITY, f64::max) })
            }
            _ => num(if vals.is_empty() { 0.0 } else { vals.iter().map(|x| x.0).fold(f64::INFINITY, f64::min) }),
        }
    })
}

#[derive(Hash, PartialEq, Eq)]
enum Key {
    Num(u64),
    Text(String),
    Bool(bool),
    Err(&'static str),
    Empty,
}

fn key_of(s: &S) -> Key {
    match s {
        S::Num(n) => Key::Num(if *n == 0.0 { 0 } else { n.to_bits() }),
        S::Text(t) => Key::Text(t.to_lowercase()),
        S::Bool(b) => Key::Bool(*b),
        S::Err(e) => Key::Err(e),
        S::Empty => Key::Empty,
    }
}

fn opt_bool(ev: &Ev, v: &[V], missing: &[bool], i: usize) -> R<Result<bool, S>> {
    if i >= v.len() || missing[i] {
        return Ok(Ok(false));
    }
    Ok(match ev.scalar(&v[i])? {
        Some(s) => to_bool(&s),
        None => Err(S::unknown()),
    })
}

fn unique(ev: &Ev, v: &[V], missing: &[bool]) -> R<V> {
    if v.is_empty() || v.len() > 3 {
        return Err("UNIQUE: wrong number of arguments".into());
    }
    let by_col = match opt_bool(ev, v, missing, 1)? {
        Ok(b) => b,
        Err(e) => return Ok(V::S(e)),
    };
    let once = match opt_bool(ev, v, missing, 2)? {
        Ok(b) => b,
        Err(e) => return Ok(V::S(e)),
    };
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    let lines: Vec<Vec<S>> = if by_col {
        (0..a.cols).map(|c| (0..a.rows).map(|r| a.get(r, c).clone()).collect()).collect()
    } else {
        (0..a.rows).map(|r| a.row(r)).collect()
    };
    let mut has_empty = false;
    let mut has_zero_or_blank_text = false;
    for s in lines.iter().flatten() {
        match s {
            S::Err(e) if *e == UNKNOWN => return Ok(unknown_v()),
            S::Empty => has_empty = true,
            S::Num(x) if *x == 0.0 => has_zero_or_blank_text = true,
            S::Text(t) if t.is_empty() => has_zero_or_blank_text = true,
            _ => {}
        }
    }
    if has_empty && has_zero_or_blank_text {
        return Ok(unknown_v());
    }
    let mut seen: HashMap<Vec<Key>, (usize, usize)> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        let k: Vec<Key> = l.iter().map(key_of).collect();
        seen.entry(k).or_insert((i, 0)).1 += 1;
    }
    let mut keep: Vec<(usize, usize)> = seen.into_values().filter(|(_, n)| !once || *n == 1).collect();
    keep.sort();
    if keep.is_empty() {
        return Ok(V::err("#CALC!"));
    }
    let out: Vec<&Vec<S>> = keep.iter().map(|(i, _)| &lines[*i]).collect();
    Ok(if by_col {
        let (r, c) = (a.rows, out.len());
        let mut d = Vec::with_capacity(r * c);
        for i in 0..r {
            for l in &out {
                d.push(l[i].clone());
            }
        }
        V::A(Rc::new(Arr::new(r, c, d)))
    } else {
        let c = a.cols;
        V::A(Rc::new(Arr::new(out.len(), c, out.into_iter().flatten().cloned().collect())))
    })
}

fn filter(ev: &Ev, v: &[V]) -> R<V> {
    if v.len() < 2 || v.len() > 3 {
        return Err("FILTER: wrong number of arguments".into());
    }
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    let inc = ev.arr(&v[1])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    let by_rows = inc.cols == 1 && inc.rows == a.rows;
    let by_cols = inc.rows == 1 && inc.cols == a.cols;
    if !by_rows && !by_cols {
        return Ok(V::err("#VALUE!"));
    }
    let mut keep = vec![];
    for (i, s) in inc.iter().enumerate() {
        match to_bool(s) {
            Ok(true) => keep.push(i),
            Ok(false) => {}
            Err(e) => return Ok(V::S(e)),
        }
    }
    if keep.is_empty() {
        return Ok(if v.len() == 3 { v[2].clone() } else { V::err("#CALC!") });
    }
    Ok(if by_rows && (!by_cols || a.cols == 1) {
        V::A(Rc::new(Arr::new(keep.len(), a.cols, keep.iter().flat_map(|&r| a.row(r)).collect())))
    } else {
        let mut d = vec![];
        for r in 0..a.rows {
            for &c in &keep {
                d.push(a.get(r, c).clone());
            }
        }
        V::A(Rc::new(Arr::new(a.rows, keep.len(), d)))
    })
}

fn sort(ev: &Ev, v: &[V], missing: &[bool]) -> R<V> {
    if v.is_empty() || v.len() > 4 {
        return Err("SORT: wrong number of arguments".into());
    }
    let get = |i: usize, d: f64| -> R<Result<f64, S>> {
        if i >= v.len() || missing[i] {
            return Ok(Ok(d));
        }
        Ok(match ev.scalar(&v[i])? {
            Some(s) => int_of(&s),
            None => Err(S::unknown()),
        })
    };
    let idx = match get(1, 1.0)? {
        Ok(x) => x,
        Err(e) => return Ok(V::S(e)),
    };
    let ord = match get(2, 1.0)? {
        Ok(x) => x,
        Err(e) => return Ok(V::S(e)),
    };
    let by_col = match opt_bool(ev, v, missing, 3)? {
        Ok(b) => b,
        Err(e) => return Ok(V::S(e)),
    };
    if ord != 1.0 && ord != -1.0 {
        return Ok(V::err("#VALUE!"));
    }
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    let mut lines: Vec<Vec<S>> = if by_col {
        (0..a.cols).map(|c| (0..a.rows).map(|r| a.get(r, c).clone()).collect()).collect()
    } else {
        (0..a.rows).map(|r| a.row(r)).collect()
    };
    let width = lines.first().map(|l| l.len()).unwrap_or(0);
    if idx < 1.0 || idx as usize > width {
        return Ok(V::err("#VALUE!"));
    }
    let k = idx as usize - 1;
    if lines.iter().any(|l| matches!(l[k], S::Empty | S::Err(_))) {
        return Ok(unknown_v());
    }
    let mut unknown = false;
    lines.sort_by(|x, y| match compare(&x[k], &y[k]) {
        Some(o) => {
            if ord < 0.0 {
                o.reverse()
            } else {
                o
            }
        }
        None => {
            unknown = true;
            Ordering::Equal
        }
    });
    if unknown {
        return Ok(unknown_v());
    }
    Ok(if by_col {
        let (r, c) = (a.rows, lines.len());
        let mut d = Vec::with_capacity(r * c);
        for i in 0..r {
            for l in &lines {
                d.push(l[i].clone());
            }
        }
        V::A(Rc::new(Arr::new(r, c, d)))
    } else {
        V::A(Rc::new(Arr::new(lines.len(), a.cols, lines.into_iter().flatten().collect())))
    })
}

/// Rows (`by_col` false) or columns of a dense array, each as a vector.
fn lines_of(a: &Arr, by_col: bool) -> Vec<Vec<S>> {
    if by_col {
        (0..a.cols).map(|c| (0..a.rows).map(|r| a.get(r, c).clone()).collect()).collect()
    } else {
        (0..a.rows).map(|r| a.row(r)).collect()
    }
}

/// The array made of `lines` (rows, or columns when `by_col`), `width` cells each.
fn from_lines(lines: Vec<Vec<S>>, width: usize, by_col: bool) -> V {
    let n = lines.len();
    if by_col {
        let mut d = Vec::with_capacity(n * width);
        for i in 0..width {
            for l in &lines {
                d.push(l[i].clone());
            }
        }
        V::A(Rc::new(Arr::new(width, n, d)))
    } else {
        V::A(Rc::new(Arr::new(n, width, lines.into_iter().flatten().collect())))
    }
}

/// Any cell the evaluator could not compute: the whole result is unknown.
fn has_unknown(a: &Arr) -> bool {
    a.data.iter().chain(a.tail.iter()).any(|s| matches!(s, S::Err(e) if *e == super::value::UNKNOWN))
}

/// An optional integer argument: Ok(None) when left out.
fn opt_int(ev: &Ev, v: &[V], missing: &[bool], i: usize) -> R<Result<Option<f64>, S>> {
    if i >= v.len() || missing[i] {
        return Ok(Ok(None));
    }
    Ok(match ev.scalar(&v[i])? {
        Some(s) => int_of(&s).map(Some),
        None => Err(S::unknown()),
    })
}

/// An optional scalar argument (pad_with): Ok(None) when left out.
fn opt_scalar(ev: &Ev, v: &[V], missing: &[bool], i: usize) -> R<Result<Option<S>, S>> {
    if i >= v.len() || missing[i] {
        return Ok(Ok(None));
    }
    Ok(match ev.scalar(&v[i])? {
        Some(s) => Ok(Some(s)),
        None => Err(S::unknown()),
    })
}

macro_rules! try_s {
    ($e:expr) => {
        match $e {
            Ok(x) => x,
            Err(e) => return Ok(V::S(e)),
        }
    };
}

/// TOCOL / TOROW(array, [ignore], [scan_by_column]): one column (row) of the values, read row by
/// row (or column by column). ignore: 0 keep all, 1 skip blanks, 2 skip errors, 3 both.
fn to_line(ev: &Ev, col: bool, v: &[V], missing: &[bool]) -> R<V> {
    if v.is_empty() || v.len() > 3 {
        return Err("TOCOL/TOROW: wrong number of arguments".into());
    }
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    if has_unknown(&a) {
        return Ok(unknown_v());
    }
    let ignore = try_s!(opt_int(ev, v, missing, 1)?).unwrap_or(0.0);
    if !(0.0..=3.0).contains(&ignore) {
        return Ok(V::err("#VALUE!"));
    }
    let by_col = match opt_scalar(ev, v, missing, 2)? {
        Ok(None) => false,
        Ok(Some(S::Bool(b))) => b,
        Ok(Some(S::Num(n))) => n != 0.0,
        Ok(Some(S::Err(e))) => return Ok(V::err(e)),
        Ok(Some(_)) => return Ok(V::err("#VALUE!")),
        Err(e) => return Ok(V::S(e)),
    };
    let (skip_blank, skip_err) = (ignore == 1.0 || ignore == 3.0, ignore >= 2.0);
    let mut d = vec![];
    let mut push = |s: &S| {
        if (skip_blank && *s == S::Empty) || (skip_err && s.is_err()) {
            return;
        }
        d.push(s.clone());
    };
    if by_col {
        for c in 0..a.cols {
            for r in 0..a.rows {
                push(a.get(r, c));
            }
        }
    } else {
        for r in 0..a.rows {
            for c in 0..a.cols {
                push(a.get(r, c));
            }
        }
    }
    if d.is_empty() {
        return Ok(V::err("#CALC!"));
    }
    let n = d.len();
    Ok(V::A(Rc::new(if col { Arr::new(n, 1, d) } else { Arr::new(1, n, d) })))
}

/// WRAPROWS / WRAPCOLS(vector, wrap_count, [pad_with]): a row or column vector folded into rows
/// (columns) of `wrap_count` values; the last one padded with pad_with (default #N/A).
fn wrap(ev: &Ev, rows: bool, v: &[V], missing: &[bool]) -> R<V> {
    if v.len() < 2 || v.len() > 3 {
        return Err("WRAPROWS/WRAPCOLS: wrong number of arguments".into());
    }
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    if has_unknown(&a) {
        return Ok(unknown_v());
    }
    if a.rows > 1 && a.cols > 1 {
        return Ok(V::err("#VALUE!"));
    }
    let Some(k) = try_s!(opt_int(ev, v, missing, 1)?) else { return Ok(V::err("#VALUE!")) };
    if k < 1.0 {
        return Ok(V::err("#NUM!"));
    }
    let k = k as usize;
    let pad = try_s!(opt_scalar(ev, v, missing, 2)?).unwrap_or(S::Err("#N/A"));
    let items = a.data.clone();
    let lines_n = items.len().div_ceil(k);
    if lines_n * k > 1_000_000 {
        return Err("the result is too large".into());
    }
    let mut lines = vec![];
    for i in 0..lines_n {
        let mut l: Vec<S> = items[i * k..((i + 1) * k).min(items.len())].to_vec();
        l.resize(k, pad.clone());
        lines.push(l);
    }
    Ok(from_lines(lines, k, !rows))
}

/// EXPAND(array, rows, [columns], [pad_with]): the array grown to rows x columns, new cells
/// pad_with (default #N/A). Smaller than the array is #VALUE!.
fn expand(ev: &Ev, v: &[V], missing: &[bool]) -> R<V> {
    if v.len() < 2 || v.len() > 4 {
        return Err("EXPAND: wrong number of arguments".into());
    }
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    if has_unknown(&a) {
        return Ok(unknown_v());
    }
    let r = try_s!(opt_int(ev, v, missing, 1)?).unwrap_or(a.rows as f64);
    let c = try_s!(opt_int(ev, v, missing, 2)?).unwrap_or(a.cols as f64);
    if r < a.rows as f64 || c < a.cols as f64 {
        return Ok(V::err("#VALUE!"));
    }
    if r * c > 1_000_000.0 {
        return Ok(V::err("#NUM!"));
    }
    let (r, c) = (r as usize, c as usize);
    let pad = try_s!(opt_scalar(ev, v, missing, 3)?).unwrap_or(S::Err("#N/A"));
    let mut d = Vec::with_capacity(r * c);
    for i in 0..r {
        for j in 0..c {
            d.push(if i < a.rows && j < a.cols { a.get(i, j).clone() } else { pad.clone() });
        }
    }
    Ok(V::A(Rc::new(Arr::new(r, c, d))))
}

/// TEXTSPLIT(text, col_delimiter, [row_delimiter], [ignore_empty], [match_mode], [pad_with]).
/// Delimiters may be arrays of strings; match_mode 1 ignores case. Rows shorter than the longest
/// are padded with pad_with (default #N/A).
fn textsplit(ev: &Ev, v: &[V], missing: &[bool]) -> R<V> {
    if v.len() < 2 || v.len() > 6 {
        return Err("TEXTSPLIT: wrong number of arguments".into());
    }
    if Ev::is_multi(&v[0]) {
        return Ok(unknown_v());
    }
    let text = match ev.scalar(&v[0])? {
        Some(S::Err(e)) => return Ok(V::err(e)),
        Some(s) => try_s!(to_text(&s)),
        None => return Ok(unknown_v()),
    };
    // Delimiters: a string or an array of strings; empty strings are not allowed.
    let delims = |i: usize| -> R<Result<Vec<String>, S>> {
        if i >= v.len() || missing[i] {
            return Ok(Ok(vec![]));
        }
        let a = ev.arr(&v[i])?.dense(DENSE_LIMIT).ok_or("array too large")?;
        let mut out = vec![];
        for s in &a.data {
            match s {
                S::Err(e) => return Ok(Err(S::Err(e))),
                S::Empty => return Ok(Err(S::Err("#VALUE!"))),
                other => match to_text(other) {
                    Ok(t) if t.is_empty() => return Ok(Err(S::Err("#VALUE!"))),
                    Ok(t) => out.push(t),
                    Err(e) => return Ok(Err(e)),
                },
            }
        }
        Ok(Ok(out))
    };
    let cols_d = try_s!(delims(1)?);
    let rows_d = try_s!(delims(2)?);
    if cols_d.is_empty() && rows_d.is_empty() {
        return Ok(V::err("#VALUE!"));
    }
    let ignore_empty = match opt_scalar(ev, v, missing, 3)? {
        Ok(None) => false,
        Ok(Some(S::Bool(b))) => b,
        Ok(Some(S::Num(n))) => n != 0.0,
        Ok(Some(S::Err(e))) => return Ok(V::err(e)),
        Ok(Some(_)) => return Ok(V::err("#VALUE!")),
        Err(e) => return Ok(V::S(e)),
    };
    let ci = match try_s!(opt_int(ev, v, missing, 4)?) {
        None | Some(0.0) => false,
        Some(1.0) => true,
        Some(_) => return Ok(V::err("#VALUE!")),
    };
    let pad = try_s!(opt_scalar(ev, v, missing, 5)?).unwrap_or(S::Err("#N/A"));
    if text.is_empty() {
        // Excel's result for empty text is not modelled.
        return Ok(unknown_v());
    }
    // Split at the earliest (then longest) matching delimiter.
    let split = |s: &str, ds: &[String]| -> Vec<String> {
        if ds.is_empty() {
            return vec![s.to_string()];
        }
        let hay = if ci { s.to_lowercase() } else { s.to_string() };
        let needles: Vec<String> = ds.iter().map(|d| if ci { d.to_lowercase() } else { d.clone() }).collect();
        let mut parts = vec![];
        let mut start = 0;
        let mut i = 0;
        while i < hay.len() {
            let hit = needles.iter().filter(|n| hay[i..].starts_with(n.as_str())).map(|n| n.len()).max();
            match hit {
                Some(l) => {
                    parts.push(s[start..i].to_string());
                    i += l;
                    start = i;
                }
                None => i += hay[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1),
            }
        }
        parts.push(s[start..].to_string());
        parts
    };
    if ci && text.to_lowercase().len() != text.len() {
        // Lower-casing changed byte offsets: not modelled.
        return Ok(unknown_v());
    }
    let mut rows: Vec<Vec<String>> = split(&text, &rows_d).into_iter().map(|r| split(&r, &cols_d)).collect();
    if ignore_empty {
        for r in rows.iter_mut() {
            r.retain(|x| !x.is_empty());
        }
        rows.retain(|r| !r.is_empty());
        if rows.is_empty() {
            return Ok(V::err("#CALC!"));
        }
    }
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
    if rows.len() * width > 1_000_000 {
        return Err("the result is too large".into());
    }
    let lines: Vec<Vec<S>> = rows
        .into_iter()
        .map(|r| {
            let mut l: Vec<S> = r.into_iter().map(S::Text).collect();
            l.resize(width, pad.clone());
            l
        })
        .collect();
    Ok(from_lines(lines, width, false))
}

/// SORTBY(array, by_array1, [order1], by_array2, [order2], …): a stable sort of the rows (keys in
/// columns) or columns (keys in rows) of `array`. Keys with blanks or errors are not modelled.
fn sortby(ev: &Ev, v: &[V], missing: &[bool]) -> R<V> {
    if v.len() < 2 {
        return Err("SORTBY: wrong number of arguments".into());
    }
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    let mut keys: Vec<(Vec<S>, bool)> = vec![]; // key values, descending
    let mut by_col: Option<bool> = None;
    let mut i = 1;
    while i < v.len() {
        let k = ev.arr(&v[i])?.dense(DENSE_LIMIT).ok_or("array too large")?;
        // A one-column key sorts rows; a one-row key sorts columns (a single cell: whichever fits).
        let col_key = k.cols == 1 && k.rows == a.rows;
        let row_key = k.rows == 1 && k.cols == a.cols;
        let this_by_col = match (col_key, row_key) {
            (true, true) => by_col.unwrap_or(a.rows == 1 && a.cols > 1),
            (true, false) => false,
            (false, true) => true,
            (false, false) => return Ok(V::err("#VALUE!")),
        };
        if by_col.is_some_and(|b| b != this_by_col) {
            return Ok(V::err("#VALUE!"));
        }
        by_col = Some(this_by_col);
        let ord = if i + 1 < v.len() && !missing[i + 1] {
            match ev.scalar(&v[i + 1])? {
                Some(s) => match int_of(&s) {
                    Ok(x) => x,
                    Err(e) => return Ok(V::S(e)),
                },
                None => return Ok(unknown_v()),
            }
        } else {
            1.0
        };
        if ord != 1.0 && ord != -1.0 {
            return Ok(V::err("#VALUE!"));
        }
        if k.iter().any(|s| matches!(s, S::Empty | S::Err(_))) {
            return Ok(unknown_v());
        }
        keys.push((k.data.clone(), ord < 0.0));
        i += 2;
    }
    let by_col = by_col.unwrap_or(false);
    let lines = lines_of(&a, by_col);
    let width = if by_col { a.rows } else { a.cols };
    let mut order: Vec<usize> = (0..lines.len()).collect();
    let mut unknown = false;
    order.sort_by(|&x, &y| {
        for (k, desc) in &keys {
            match compare(&k[x], &k[y]) {
                Some(Ordering::Equal) => continue,
                Some(o) => return if *desc { o.reverse() } else { o },
                None => {
                    unknown = true;
                    return Ordering::Equal;
                }
            }
        }
        Ordering::Equal
    });
    if unknown {
        return Ok(unknown_v());
    }
    Ok(from_lines(order.into_iter().map(|i| lines[i].clone()).collect(), width, by_col))
}

/// TAKE / DROP (array, [rows], [columns]): negative counts work from the end.
fn take_drop(ev: &Ev, name: &str, v: &[V], missing: &[bool]) -> R<V> {
    if v.is_empty() || v.len() > 3 {
        return Err(format!("{name}: wrong number of arguments"));
    }
    let take = name == "TAKE";
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    let count = |i: usize| -> R<Result<Option<f64>, S>> {
        if i >= v.len() || missing[i] {
            return Ok(Ok(None));
        }
        Ok(match ev.scalar(&v[i])? {
            Some(s) => int_of(&s).map(Some),
            None => Err(S::Err("#VALUE!")),
        })
    };
    // The kept span [from, to) of `len` lines for a count.
    let span = |n: Option<f64>, len: usize| -> Option<(usize, usize)> {
        let Some(n) = n else { return Some((0, len)) };
        let k = (n.abs().min(len as f64)) as usize;
        let (from, to) = match (take, n >= 0.0) {
            (true, true) => (0, k),
            (true, false) => (len - k, len),
            (false, true) => (k, len),
            (false, false) => (0, len - k),
        };
        (to > from).then_some((from, to))
    };
    let rows = match count(1)? {
        Ok(x) => x,
        Err(e) => return Ok(V::S(e)),
    };
    let cols = match count(2)? {
        Ok(x) => x,
        Err(e) => return Ok(V::S(e)),
    };
    let (Some((r0, r1)), Some((c0, c1))) = (span(rows, a.rows), span(cols, a.cols)) else {
        return Ok(V::err("#CALC!"));
    };
    let mut d = Vec::with_capacity((r1 - r0) * (c1 - c0));
    for r in r0..r1 {
        for c in c0..c1 {
            d.push(a.get(r, c).clone());
        }
    }
    Ok(V::A(Rc::new(Arr::new(r1 - r0, c1 - c0, d))))
}

/// CHOOSECOLS / CHOOSEROWS (array, n1, [n2], …): the numbered columns/rows, negative from the end.
fn choose_lines(ev: &Ev, name: &str, v: &[V]) -> R<V> {
    if v.len() < 2 {
        return Err(format!("{name}: wrong number of arguments"));
    }
    let by_col = name == "CHOOSECOLS";
    let a = ev.arr(&v[0])?.dense(DENSE_LIMIT).ok_or("array too large")?;
    let lines = lines_of(&a, by_col);
    let width = if by_col { a.rows } else { a.cols };
    let mut out = vec![];
    for x in &v[1..] {
        let idx = ev.arr(x)?.dense(DENSE_LIMIT).ok_or("array too large")?;
        for s in idx.iter() {
            let n = match int_of(s) {
                Ok(n) => n,
                Err(e) => return Ok(V::S(e)),
            };
            let len = lines.len() as f64;
            let i = if n >= 1.0 && n <= len {
                n as usize - 1
            } else if n <= -1.0 && -n <= len {
                (len + n) as usize
            } else {
                return Ok(V::err("#VALUE!"));
            };
            out.push(lines[i].clone());
        }
    }
    Ok(from_lines(out, width, by_col))
}

/// VSTACK / HSTACK (array1, …): arrays appended; short ones are padded with #N/A.
fn stack(ev: &Ev, vertical: bool, v: &[V]) -> R<V> {
    if v.is_empty() {
        return Err("VSTACK/HSTACK: wrong number of arguments".into());
    }
    let parts: Vec<Arr> = v
        .iter()
        .map(|x| ev.arr(x)?.dense(DENSE_LIMIT).ok_or_else(|| "array too large".to_string()))
        .collect::<R<_>>()?;
    // Lines along the stacking direction: rows for VSTACK, columns for HSTACK.
    let width = parts.iter().map(|p| if vertical { p.cols } else { p.rows }).max().unwrap_or(0);
    let mut lines = vec![];
    for p in &parts {
        for mut l in lines_of(p, !vertical) {
            l.resize(width, S::Err("#N/A"));
            lines.push(l);
        }
    }
    if lines.len() * width > 1_000_000 {
        return Err("the result is too large".into());
    }
    Ok(from_lines(lines, width, !vertical))
}
