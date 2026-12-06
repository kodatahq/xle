//! Formula parser for the array evaluator: file-form formula text (no leading `=`, `_xlfn.` prefixes
//! allowed) to an expression tree. Anything outside the supported grammar (structured references,
//! intersections, unions, spill references, R1C1, external books) is a parse error, which makes the
//! formula unsupported rather than wrongly evaluated.

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Num(f64),
    Text(String),
    Bool(bool),
    Err(&'static str),
    /// A cell or area reference. Rows/cols are 1-based; whole columns/rows use the sheet limits.
    Ref {
        sheet: Option<String>,
        r1: u32,
        c1: u32,
        r2: u32,
        c2: u32,
    },
    Name(String),
    Func(String, Vec<Node>),
    Neg(Box<Node>),
    Pct(Box<Node>),
    Bin(Op, Box<Node>, Box<Node>),
    /// `a:b` between two reference-valued expressions (`A1:INDEX(...)`).
    Range(Box<Node>, Box<Node>),
    /// Array constant `{1,2;3,4}`, rows of literals.
    Array(Vec<Vec<Node>>),
    /// An omitted argument (`IF(A1,,2)`).
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Cat,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

pub const MAX_ROW: u32 = 1_048_576;
pub const MAX_COL: u32 = 16_384;

pub const ERRORS: &[&str] =
    &["#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A", "#GETTING_DATA", "#SPILL!", "#CALC!"];

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Text(String),
    Err(&'static str),
    Ref { sheet: Option<String>, r1: u32, c1: u32, r2: u32, c2: u32 },
    Ident(String),
    Func(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
    Semi,
    LBrace,
    RBrace,
    Colon,
}

fn col_of(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let mut c = 0u32;
    for b in s.bytes() {
        c = c * 26 + (b.to_ascii_uppercase() - b'A' + 1) as u32;
    }
    (c <= MAX_COL).then_some(c)
}

/// `$A$1` / `A1` → (row, col).
fn cell_of(s: &str) -> Option<(u32, u32)> {
    let s = s.strip_prefix('$').unwrap_or(s);
    let split = s.find(|c: char| c == '$' || c.is_ascii_digit())?;
    let (letters, rest) = s.split_at(split);
    let rest = rest.strip_prefix('$').unwrap_or(rest);
    let col = col_of(letters)?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) || rest.len() > 7 {
        return None;
    }
    let row: u32 = rest.parse().ok()?;
    (1..=MAX_ROW).contains(&row).then_some((row, col))
}

fn colonly_of(s: &str) -> Option<u32> {
    col_of(s.strip_prefix('$').unwrap_or(s))
}

fn rowonly_of(s: &str) -> Option<u32> {
    let s = s.strip_prefix('$').unwrap_or(s);
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || s.len() > 7 {
        return None;
    }
    let r: u32 = s.parse().ok()?;
    (1..=MAX_ROW).contains(&r).then_some(r)
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\' | '?')
}

struct Lexer<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }
    fn word(&mut self) -> String {
        let st = self.i;
        while let Some(c) = self.peek() {
            if is_ident_char(c) {
                self.i += c.len_utf8();
            } else {
                break;
            }
        }
        self.s[st..self.i].to_string()
    }
    /// After a sheet prefix or at a word: read a reference (cell, cell:cell, col:col, row:row).
    fn reference(&mut self, sheet: Option<String>, first: String) -> Result<Tok, String> {
        let save = self.i;
        if self.peek() == Some(':') {
            self.i += 1;
            let second = self.word();
            if let (Some((r1, c1)), Some((r2, c2))) = (cell_of(&first), cell_of(&second)) {
                return Ok(Tok::Ref { sheet, r1: r1.min(r2), c1: c1.min(c2), r2: r1.max(r2), c2: c1.max(c2) });
            }
            if let (Some(c1), Some(c2)) = (colonly_of(&first), colonly_of(&second)) {
                return Ok(Tok::Ref { sheet, r1: 1, c1: c1.min(c2), r2: MAX_ROW, c2: c1.max(c2) });
            }
            if let (Some(r1), Some(r2)) = (rowonly_of(&first), rowonly_of(&second)) {
                return Ok(Tok::Ref { sheet, r1: r1.min(r2), c1: 1, r2: r1.max(r2), c2: MAX_COL });
            }
            self.i = save;
        }
        if let Some((r, c)) = cell_of(&first) {
            return Ok(Tok::Ref { sheet, r1: r, c1: c, r2: r, c2: c });
        }
        Err(format!("unsupported reference {first}"))
    }

    fn next(&mut self) -> Result<Option<Tok>, String> {
        while self.peek().is_some_and(|c| c == ' ' || c == '\n' || c == '\r' || c == '\t') {
            self.i += 1;
        }
        let Some(c) = self.peek() else { return Ok(None) };
        let rest = &self.s[self.i..];
        let t = match c {
            '"' => {
                let mut out = String::new();
                let mut j = self.i + 1;
                let b = self.s.as_bytes();
                loop {
                    if j >= b.len() {
                        return Err("unterminated string".into());
                    }
                    if b[j] == b'"' {
                        if b.get(j + 1) == Some(&b'"') {
                            out.push('"');
                            j += 2;
                            continue;
                        }
                        break;
                    }
                    let ch = self.s[j..].chars().next().unwrap();
                    out.push(ch);
                    j += ch.len_utf8();
                }
                self.i = j + 1;
                Tok::Text(out)
            }
            '#' => {
                let up = rest.to_ascii_uppercase();
                let e = ERRORS.iter().find(|e| up.starts_with(*e)).ok_or("unsupported # token")?;
                self.i += e.len();
                Tok::Err(e)
            }
            '\'' => {
                let mut name = String::new();
                let mut j = self.i + 1;
                let b = self.s.as_bytes();
                loop {
                    if j >= b.len() {
                        return Err("unterminated sheet name".into());
                    }
                    if b[j] == b'\'' {
                        if b.get(j + 1) == Some(&b'\'') {
                            name.push('\'');
                            j += 2;
                            continue;
                        }
                        break;
                    }
                    let ch = self.s[j..].chars().next().unwrap();
                    name.push(ch);
                    j += ch.len_utf8();
                }
                self.i = j + 1;
                if self.peek() != Some('!') {
                    return Err("quoted name without '!'".into());
                }
                self.i += 1;
                let w = self.word();
                self.reference(Some(name), w)?
            }
            '0'..='9' | '.' => {
                // A row range (1:3) or a number.
                let st = self.i;
                let mut j = self.i;
                let b = self.s.as_bytes();
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                if j < b.len() && b[j] == b':' && j > st {
                    let w1 = self.s[st..j].to_string();
                    self.i = j;
                    return self.reference(None, w1).map(Some);
                }
                if j < b.len() && b[j] == b'.' {
                    j += 1;
                    while j < b.len() && b[j].is_ascii_digit() {
                        j += 1;
                    }
                }
                if j < b.len() && (b[j] == b'e' || b[j] == b'E') {
                    let mut k = j + 1;
                    if k < b.len() && (b[k] == b'+' || b[k] == b'-') {
                        k += 1;
                    }
                    if k < b.len() && b[k].is_ascii_digit() {
                        while k < b.len() && b[k].is_ascii_digit() {
                            k += 1;
                        }
                        j = k;
                    }
                }
                let n: f64 = self.s[st..j].parse().map_err(|_| "bad number")?;
                self.i = j;
                Tok::Num(n)
            }
            '(' => {
                self.i += 1;
                Tok::LParen
            }
            ')' => {
                self.i += 1;
                Tok::RParen
            }
            ',' => {
                self.i += 1;
                Tok::Comma
            }
            ';' => {
                self.i += 1;
                Tok::Semi
            }
            '{' => {
                self.i += 1;
                Tok::LBrace
            }
            '}' => {
                self.i += 1;
                Tok::RBrace
            }
            ':' => {
                self.i += 1;
                Tok::Colon
            }
            '<' if rest.starts_with("<>") => {
                self.i += 2;
                Tok::Op("<>")
            }
            '<' if rest.starts_with("<=") => {
                self.i += 2;
                Tok::Op("<=")
            }
            '>' if rest.starts_with(">=") => {
                self.i += 2;
                Tok::Op(">=")
            }
            '+' | '-' | '*' | '/' | '^' | '&' | '=' | '<' | '>' | '%' => {
                self.i += 1;
                Tok::Op(match c {
                    '+' => "+",
                    '-' => "-",
                    '*' => "*",
                    '/' => "/",
                    '^' => "^",
                    '&' => "&",
                    '=' => "=",
                    '<' => "<",
                    '>' => ">",
                    _ => "%",
                })
            }
            c if is_ident_char(c) => {
                let w = self.word();
                match self.peek() {
                    Some('!') => {
                        self.i += 1;
                        let w2 = self.word();
                        self.reference(Some(w), w2)?
                    }
                    Some('(') => {
                        self.i += 1;
                        let mut n = w.to_ascii_uppercase();
                        for p in ["_XLFN.", "_XLWS."] {
                            if let Some(x) = n.strip_prefix(p) {
                                n = x.to_string();
                            }
                        }
                        if let Some(x) = n.strip_prefix("_XLWS.") {
                            n = x.to_string();
                        }
                        Tok::Func(n)
                    }
                    Some('[') => return Err("structured references are not supported".into()),
                    Some('#') => return Err("spill references are not supported".into()),
                    _ => {
                        if cell_of(&w).is_some()
                            || (self.peek() == Some(':') && (colonly_of(&w).is_some() || rowonly_of(&w).is_some()))
                        {
                            self.reference(None, w)?
                        } else {
                            Tok::Ident(w)
                        }
                    }
                }
            }
            _ => return Err(format!("unexpected character {c}")),
        };
        Ok(Some(t))
    }
}

pub fn parse(f: &str) -> Result<Node, String> {
    let f = f.trim();
    let f = f.strip_prefix('=').unwrap_or(f);
    let mut lx = Lexer { s: f, i: 0 };
    let mut toks = vec![];
    while let Some(t) = lx.next()? {
        toks.push(t);
    }
    let mut p = Parser { t: toks, i: 0 };
    let n = p.expr(0)?;
    if p.i != p.t.len() {
        return Err("unexpected token after the formula".into());
    }
    Ok(n)
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
}

fn binop(s: &str) -> Option<(Op, u8)> {
    Some(match s {
        "=" => (Op::Eq, 1),
        "<>" => (Op::Ne, 1),
        "<" => (Op::Lt, 1),
        "<=" => (Op::Le, 1),
        ">" => (Op::Gt, 1),
        ">=" => (Op::Ge, 1),
        "&" => (Op::Cat, 2),
        "+" => (Op::Add, 3),
        "-" => (Op::Sub, 3),
        "*" => (Op::Mul, 4),
        "/" => (Op::Div, 4),
        "^" => (Op::Pow, 5),
        _ => return None,
    })
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn bump(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).cloned();
        self.i += 1;
        t
    }
    fn expr(&mut self, min: u8) -> Result<Node, String> {
        let mut lhs = self.prefix()?;
        loop {
            match self.peek() {
                Some(Tok::Op("%")) => {
                    self.i += 1;
                    lhs = Node::Pct(Box::new(lhs));
                }
                Some(Tok::Colon) => {
                    self.i += 1;
                    let rhs = self.primary()?;
                    lhs = Node::Range(Box::new(lhs), Box::new(rhs));
                }
                Some(Tok::Op(o)) => {
                    let Some((op, p)) = binop(o) else { break };
                    if p < min {
                        break;
                    }
                    self.i += 1;
                    let rhs = self.expr(p + 1)?;
                    lhs = Node::Bin(op, Box::new(lhs), Box::new(rhs));
                }
                _ => break,
            }
        }
        Ok(lhs)
    }
    fn prefix(&mut self) -> Result<Node, String> {
        match self.peek() {
            Some(Tok::Op("-")) => {
                self.i += 1;
                let e = self.expr(6)?;
                Ok(Node::Neg(Box::new(e)))
            }
            Some(Tok::Op("+")) => {
                self.i += 1;
                self.expr(6)
            }
            _ => self.primary(),
        }
    }
    fn primary(&mut self) -> Result<Node, String> {
        let t = self.bump().ok_or("unexpected end of formula")?;
        Ok(match t {
            Tok::Num(n) => Node::Num(n),
            Tok::Text(s) => Node::Text(s),
            Tok::Err(e) => Node::Err(e),
            Tok::Ref { sheet, r1, c1, r2, c2 } => Node::Ref { sheet, r1, c1, r2, c2 },
            Tok::Ident(w) => match w.to_ascii_uppercase().as_str() {
                "TRUE" => Node::Bool(true),
                "FALSE" => Node::Bool(false),
                _ => Node::Name(w),
            },
            Tok::Func(name) => {
                let mut args = vec![];
                if self.peek() == Some(&Tok::RParen) {
                    self.i += 1;
                    return Ok(Node::Func(name, args));
                }
                loop {
                    if matches!(self.peek(), Some(Tok::Comma) | Some(Tok::RParen)) {
                        args.push(Node::Missing);
                    } else {
                        args.push(self.expr(0)?);
                    }
                    match self.bump() {
                        Some(Tok::Comma) => continue,
                        Some(Tok::RParen) => break,
                        _ => return Err(format!("bad argument list for {name}")),
                    }
                }
                Node::Func(name, args)
            }
            Tok::LParen => {
                let e = self.expr(0)?;
                if self.bump() != Some(Tok::RParen) {
                    return Err("unions and unbalanced parentheses are not supported".into());
                }
                e
            }
            Tok::LBrace => {
                let mut rows = vec![vec![]];
                loop {
                    let neg = if self.peek() == Some(&Tok::Op("-")) {
                        self.i += 1;
                        true
                    } else {
                        false
                    };
                    let v = match self.bump() {
                        Some(Tok::Num(n)) => Node::Num(if neg { -n } else { n }),
                        Some(Tok::Text(s)) if !neg => Node::Text(s),
                        Some(Tok::Err(e)) if !neg => Node::Err(e),
                        Some(Tok::Ident(w)) if !neg && w.eq_ignore_ascii_case("TRUE") => Node::Bool(true),
                        Some(Tok::Ident(w)) if !neg && w.eq_ignore_ascii_case("FALSE") => Node::Bool(false),
                        _ => return Err("bad array constant".into()),
                    };
                    rows.last_mut().unwrap().push(v);
                    match self.bump() {
                        Some(Tok::Comma) => {}
                        Some(Tok::Semi) => rows.push(vec![]),
                        Some(Tok::RBrace) => break,
                        _ => return Err("bad array constant".into()),
                    }
                }
                let w = rows[0].len();
                if rows.iter().any(|r| r.len() != w) {
                    return Err("ragged array constant".into());
                }
                Node::Array(rows)
            }
            _ => return Err("unexpected token".into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses() {
        for f in [
            "IFERROR(INDEX($B$4:$B$15,_xlfn.AGGREGATE(15,6,(ROW($B$4:$B$15)-ROW($B$4)+1)/(LEFT($B$4:$B$15,2)=\"PK\"),ROWS($E$4:E4))),\"\")",
            "SUM(COUNTIFS('raw 1'!A$2:A$100000,F4,'raw 1'!B$2:B$100000,{\">\",\">\",\"=\"}&0))",
            "INDEX({\"Mon\",\"Tue\";\"Wed\",\"Thu\"},2,1)",
            "-2^2",
            "A:A",
            "Sheet1!1:3",
            "SUM(A1:INDEX(B:B,3))",
            "IF(A1,,2)",
            "5%*2",
            "INDEX($3:$3,2)",
        ] {
            parse(f).unwrap_or_else(|e| panic!("{f}: {e}"));
        }
        assert_eq!(
            parse("-2^2").unwrap(),
            Node::Bin(Op::Pow, Box::new(Node::Neg(Box::new(Node::Num(2.0)))), Box::new(Node::Num(2.0)))
        );
        assert!(parse("Table1[Col]").is_err());
        assert!(parse("A1:A5 B2:B9").is_err());
        assert!(parse("SUM((A1,B1))").is_err());
        assert!(parse("A1#").is_err());
    }
}
