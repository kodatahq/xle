//! Per-function and per-shape tests. Expected values are Excel's (documented behaviour, or the cached
//! values Excel saved for the same formulas in the benchmark workbooks).

use super::*;
use std::collections::HashMap;

struct Book {
    sheets: Vec<String>,
    cells: HashMap<(usize, u32, u32), S>,
    names: HashMap<String, String>,
    hidden: Vec<u32>,
}

impl Book {
    fn new() -> Book {
        Book {
            sheets: vec!["Sheet1".into(), "Data".into()],
            cells: HashMap::new(),
            names: HashMap::new(),
            hidden: vec![],
        }
    }
    /// Fill a column (or row-major block) starting at `a1` on sheet 0.
    fn col(mut self, a1: &str, vals: &[S]) -> Book {
        let (r, c) = cell(a1);
        for (i, v) in vals.iter().enumerate() {
            self.cells.insert((0, r + i as u32, c), v.clone());
        }
        self
    }
    fn row(mut self, a1: &str, vals: &[S]) -> Book {
        let (r, c) = cell(a1);
        for (i, v) in vals.iter().enumerate() {
            self.cells.insert((0, r, c + i as u32), v.clone());
        }
        self
    }
    fn on(mut self, sheet: usize, a1: &str, v: S) -> Book {
        let (r, c) = cell(a1);
        self.cells.insert((sheet, r, c), v);
        self
    }
    fn eval(&self, f: &str) -> Result<S, String> {
        self.eval_at(f, "Z100")
    }
    fn eval_at(&self, f: &str, at: &str) -> Result<S, String> {
        let (r, c) = cell(at);
        let g = eval_formula(f, 0, r, c, Mode::Cse { rows: 1, cols: 1 }, self)?;
        Ok(g.data[0].clone())
    }
    fn spill(&self, f: &str) -> Result<Grid, String> {
        eval_formula(f, 0, 100, 26, Mode::Dynamic, self)
    }
}

fn cell(a1: &str) -> (u32, u32) {
    let split = a1.find(|c: char| c.is_ascii_digit()).unwrap();
    let mut col = 0;
    for b in a1[..split].bytes() {
        col = col * 26 + (b - b'A' + 1) as u32;
    }
    (a1[split..].parse().unwrap(), col)
}

impl Ctx for Book {
    fn sheet_index(&self, name: &str) -> Option<usize> {
        self.sheets.iter().position(|s| s.eq_ignore_ascii_case(name))
    }
    fn value(&self, sheet: usize, row: u32, col: u32) -> S {
        self.cells.get(&(sheet, row, col)).cloned().unwrap_or(S::Empty)
    }
    fn extent(&self, sheet: usize) -> (u32, u32) {
        let mut r = 0;
        let mut c = 0;
        for (s, rr, cc) in self.cells.keys() {
            if *s == sheet {
                r = r.max(*rr);
                c = c.max(*cc);
            }
        }
        (r, c)
    }
    fn name(&self, name: &str, _sheet: usize) -> Option<String> {
        self.names.get(&name.to_lowercase()).cloned()
    }
    fn row_hidden(&self, _sheet: usize, row: u32) -> Option<bool> {
        Some(self.hidden.contains(&row))
    }
    fn is_subtotal(&self, _: usize, _: u32, _: u32) -> bool {
        false
    }
    fn date1904(&self) -> bool {
        false
    }
}

fn n(x: f64) -> S {
    S::Num(x)
}
fn t(x: &str) -> S {
    S::Text(x.into())
}

/// The data of the benchmark task 10452 (column B: labels and PK codes).
fn pk_book() -> Book {
    Book::new().col(
        "B4",
        &[
            t("FABRIC CARE"),
            t("BONUS GOLD"),
            t("PK01/P819760979"),
            t("PK01/P819761058"),
            t("PK01/P701001013"),
            t("BRITE MAXIMUM POWER"),
            t("PK01/P701001002"),
            t("PK01/P810760028"),
            t("PK01/P810760109"),
            t("PK01/P810760119"),
            t("PK01/P810760145"),
            t("PK01/P810760147"),
        ],
    )
}

#[test]
fn aggregate_small_filter_pattern() {
    let b = pk_book();
    let f = |k: u32| {
        format!(
            "IFERROR(INDEX($B$4:$B$15,_xlfn.AGGREGATE(15,6,(ROW($B$4:$B$15)-ROW($B$4)+1)/(LEFT($B$4:$B$15,2)=\"PK\"),ROWS($E$4:E{}))),\"\")",
            3 + k
        )
    };
    assert_eq!(b.eval(&f(1)).unwrap(), t("PK01/P819760979"));
    assert_eq!(b.eval(&f(6)).unwrap(), t("PK01/P810760109"));
    assert_eq!(b.eval(&f(9)).unwrap(), t("PK01/P810760147"));
    assert_eq!(b.eval(&f(10)).unwrap(), t(""));
}

#[test]
fn small_if_and_index_row() {
    let b = Book::new()
        .row("B1", &[n(0.0), n(5.0), n(0.0), n(2.0), n(0.0)])
        .row("B3", &[t("a"), t("b"), t("c"), t("d"), t("e")]);
    let f = "IFERROR(INDEX($B$3:$F$3,SMALL(IF($B$1:$F$1=0,COLUMN($B$1:$F$1)-1),ROWS($A$13:A14))),\"\")";
    assert_eq!(b.eval(f).unwrap(), t("c"));
    assert_eq!(b.eval("SMALL(IF($B$1:$F$1=0,COLUMN($B$1:$F$1)-1),4)").unwrap(), S::Err("#NUM!"));
}

#[test]
fn sumproduct_shapes() {
    let b = Book::new()
        .col("A1", &[t("x"), t("y"), t("x"), t("x")])
        .col("B1", &[n(1.0), n(2.0), n(3.0), t("n/a")])
        .col("C1", &[n(10.0), n(20.0), n(30.0), n(40.0)]);
    assert_eq!(b.eval("SUMPRODUCT((A1:A4=\"x\")*C1:C4)").unwrap(), n(80.0));
    assert_eq!(b.eval("SUMPRODUCT(--(A1:A4=\"x\"),B1:B4)").unwrap(), n(4.0));
    assert_eq!(b.eval("SUMPRODUCT(A1:A4,C1:C3)").unwrap(), S::Err("#VALUE!"));
    // Whole columns: the uniform tail is counted without materializing a million rows.
    assert_eq!(b.eval("SUMPRODUCT((A:A=\"x\")*C:C)").unwrap(), n(80.0));
    assert_eq!(b.eval("SUMPRODUCT(--(A:A=\"\"))").unwrap(), n(1_048_572.0));
    assert_eq!(b.eval("SUMPRODUCT(ISNUMBER(SEARCH(\"X\",A1:A4))*C1:C4)").unwrap(), n(80.0));
    match b.eval("SUMPRODUCT(1/COUNTIF(A1:A4,A1:A4))").unwrap() {
        S::Num(x) => assert!((x - 2.0).abs() < 1e-12),
        x => panic!("{x:?}"),
    }
}

#[test]
fn median_max_if() {
    let b = Book::new().col("B2", &[n(3.0), n(9.0), n(1.0), n(7.0)]).col("C2", &[n(1.0), n(5.0), n(5.0), n(8.0)]);
    assert_eq!(b.eval("MEDIAN(IF((C2:C5>=2)*(C2:C5<=6),B2:B5))").unwrap(), n(5.0));
    assert_eq!(b.eval("MAX((C2:C5=5)*B2:B5)").unwrap(), n(9.0));
    assert_eq!(b.eval("MAX(IF(C2:C5>100,B2:B5))").unwrap(), n(0.0));
    assert_eq!(b.eval_at("MEDIAN(IF((C$2:C$5>=1)*(ROW(C$2:C$5)>=ROW()),B$2:B$5))", "E4").unwrap(), n(4.0));
}

#[test]
fn textjoin_if_unique_text() {
    let b = Book::new()
        .col("A4", &[t("Ann"), t("Bob"), t("Cy"), t("Dee")])
        .col("B4", &[t("x"), t("y"), t("x"), t("x")])
        .col("C4", &[n(1.0), n(1.0), n(2.0), n(1.0)]);
    assert_eq!(
        b.eval("_xlfn.TEXTJOIN(\", \",TRUE,IF(($B$4:$B$7=\"x\")*($C$4:$C$7=1),$A$4:$A$7,\"\"))").unwrap(),
        t("Ann, Dee")
    );
    assert_eq!(b.eval("_xlfn.TEXTJOIN(\",\",TRUE,_xlfn.UNIQUE(B4:B7))").unwrap(), t("x,y"));
    assert_eq!(b.eval("_xlfn.TEXTJOIN(\",\",FALSE,TEXT(C4:C7,\"0.0\"))").unwrap(), t("1.0,1.0,2.0,1.0"));
    assert_eq!(b.eval("CONCATENATE(\"a\",1.5,TRUE)").unwrap(), t("a1.5TRUE"));
}

#[test]
fn match_trim_and_multi_criteria() {
    let b = Book::new()
        .col("A2", &[t(" apple "), t("pear"), t("plum  ")])
        .col("B2", &[n(1.0), n(2.0), n(3.0)])
        .col("C2", &[t("r"), t("g"), t("r")]);
    assert_eq!(b.eval("INDEX(B2:B4,MATCH(\"plum\",TRIM(A2:A4),0))").unwrap(), n(3.0));
    assert_eq!(b.eval("INDEX(B2:B4,MATCH(1,(C2:C4=\"r\")*(B2:B4>1),0))").unwrap(), n(3.0));
    assert_eq!(b.eval("INDEX(B2:B4,MATCH(1,INDEX((C2:C4=\"g\")*1,0),0))").unwrap(), n(2.0));
    assert_eq!(b.eval("MATCH(\"p*\",A2:A4,0)").unwrap(), n(2.0));
    assert_eq!(b.eval("MATCH(\"kiwi\",A2:A4,0)").unwrap(), S::Err("#N/A"));
    assert_eq!(b.eval("MATCH(TRUE,INDEX(B2:B4>1,0),0)").unwrap(), n(2.0));
}

#[test]
fn approximate_lookup_only_on_sorted_data() {
    let b = Book::new()
        .col("A1", &[n(1.0), n(5.0), n(10.0)])
        .col("B1", &[t("a"), t("b"), t("c")])
        .col("C1", &[n(5.0), n(1.0), n(10.0)]);
    assert_eq!(b.eval("MATCH(7,A1:A3,1)").unwrap(), n(2.0));
    assert_eq!(b.eval("VLOOKUP(12,A1:B3,2,TRUE)").unwrap(), t("c"));
    assert_eq!(b.eval("LOOKUP(2,1/(B1:B3<>\"\"),A1:A3)").unwrap(), n(10.0));
    assert_eq!(b.eval("LOOKUP(2,1/(B1:B3=\"b\"),A1:A3)").unwrap(), n(5.0));
    // Unsorted data: Excel's binary search result is not modelled.
    assert!(b.eval("MATCH(7,C1:C3,1)").is_err());
}

#[test]
fn countifs_lifted_over_criteria() {
    let b = Book::new()
        .col("A2", &[t("k"), t("k"), t("k"), t("j")])
        .col("B2", &[n(1.0), n(0.0), n(2.0), n(1.0)])
        .col("C2", &[n(-1.0), n(-2.0), n(0.0), n(-1.0)]);
    let f = "SUM(COUNTIFS(A$2:A$100000,\"k\",B$2:B$100000,{\">\",\">\",\"=\"}&0,C$2:C$100000,{\"<\",\"=\",\"<\"}&0))";
    assert_eq!(b.eval(f).unwrap(), n(3.0));
    assert_eq!(b.eval("SUMPRODUCT(COUNTIFS(A2:A5,{\"k\";\"j\"}))").unwrap(), n(4.0));
    assert_eq!(b.eval("SUMIF(A2:A5,\"k\",B2:B5)").unwrap(), n(3.0));
    assert_eq!(b.eval("SUMIFS(B2:B5,A2:A5,\"<>k\")").unwrap(), n(1.0));
    assert_eq!(b.eval("COUNTIF(B2:B5,\">=1\")").unwrap(), n(3.0));
    assert_eq!(b.eval("COUNTIF(A2:A5,\"?\")").unwrap(), n(4.0));
    assert_eq!(b.eval("AVERAGEIF(A2:A5,\"k\",C2:C5)").unwrap(), n(-1.0));
}

#[test]
fn empty_criteria_cell_counts_as_zero() {
    // SUMPRODUCT(SUMIFS(…, criteria list)) where part of the list is empty (SSB 48365): Excel treats a
    // criteria reference to an empty cell as 0. It matches zeros, not blank cells.
    let b = Book::new()
        .col("A2", &[t("EMEA"), t("APAC"), S::Empty, n(0.0)])
        .col("B2", &[n(92.0), n(5.0), n(7.0), n(11.0)])
        .col("D1", &[t("EMEA"), S::Empty, S::Empty]);
    assert_eq!(b.eval("SUMPRODUCT(SUMIFS(B2:B5,A2:A5,D1:D3))").unwrap(), n(92.0 + 11.0 + 11.0));
    assert_eq!(b.eval("SUMPRODUCT(COUNTIFS(A2:A5,D1:D3))").unwrap(), n(3.0));
    assert_eq!(b.eval("SUMPRODUCT(COUNTIF(A2:A5,D2:D3))").unwrap(), n(2.0));
}

#[test]
fn text_functions_lift() {
    let b = Book::new().col("A1", &[n(44197.0), n(44228.0), n(44256.0)]).col("B1", &[n(1.0), n(0.0), n(4.0)]);
    assert_eq!(b.eval("SUMPRODUCT((TEXT($A$1:$A$3,\"mmmm\")=\"February\")*1)").unwrap(), n(1.0));
    assert_eq!(b.eval("SUMPRODUCT((TEXT(A1:A3,\"mmmm\")=\"March\")*(B1:B3<>0)*B1:B3)").unwrap(), n(4.0));
    assert_eq!(b.eval("SUMPRODUCT(LEN(B1:B3&\"ab\"))").unwrap(), n(9.0));
    assert_eq!(b.eval("SUMPRODUCT(--(MOD(A1:A3,7)=0))").unwrap(), n(0.0));
    assert_eq!(b.eval("SUMPRODUCT(EXACT({\"a\",\"A\"},\"a\")*1)").unwrap(), n(1.0));
    assert_eq!(b.eval("MID(\"abcdef\",2,3)&LEFT(\"xyz\")&RIGHT(\"xyz\",2)").unwrap(), t("bcdxyz"));
    assert_eq!(b.eval("SUBSTITUTE(\"a-b-c\",\"-\",\"+\",2)").unwrap(), t("a-b+c"));
    assert_eq!(b.eval("SEARCH(\"B?\",\"aabcd\")").unwrap(), n(3.0));
    assert_eq!(b.eval("FIND(\"B\",\"aabcd\")").unwrap(), S::Err("#VALUE!"));
    assert_eq!(b.eval("VALUE(\"1,250.5\")").unwrap(), n(1250.5));
    assert!(b.eval("VALUE(\"3/4/2021\")").is_err());
    assert_eq!(b.eval("UPPER(\"abc\")&LOWER(\"DEF\")&PROPER(\"hello world\")").unwrap(), t("ABCdefHello World"));
}

#[test]
fn dates() {
    let b = Book::new();
    assert_eq!(b.eval("DATE(2021,1,1)").unwrap(), n(44197.0));
    assert_eq!(b.eval("DATE(2021,13,1)").unwrap(), n(44562.0));
    assert_eq!(b.eval("DATE(1900,1,1)").unwrap(), n(1.0));
    assert_eq!(b.eval("DATE(1900,3,1)").unwrap(), n(61.0));
    assert_eq!(b.eval("YEAR(61)*10000+MONTH(61)*100+DAY(61)").unwrap(), n(19000301.0));
    assert_eq!(b.eval("DAY(60)").unwrap(), n(29.0));
    assert_eq!(b.eval("WEEKDAY(44197)").unwrap(), n(6.0));
    assert_eq!(b.eval("WEEKDAY(44197,2)").unwrap(), n(5.0));
    assert_eq!(
        b.eval("INDEX({\"Mon\",\"Tue\",\"Wed\",\"Thu\",\"Fri\",\"Sat\",\"Sun\"},WEEKDAY(44197,2))").unwrap(),
        t("Fri")
    );
    assert_eq!(b.eval("EOMONTH(44197,1)").unwrap(), n(44255.0));
    assert_eq!(b.eval("EDATE(DATE(2021,1,31),1)").unwrap(), n(44255.0));
    assert_eq!(b.eval("DATEVALUE(\"2021-01-01\")").unwrap(), n(44197.0));
}

#[test]
fn errors_and_unknowns() {
    let b = Book::new().col("A1", &[t("1/2/2021"), n(3.0)]);
    assert_eq!(b.eval("IFERROR(1/0,\"z\")").unwrap(), t("z"));
    assert_eq!(b.eval("IFNA(1/0,\"z\")").unwrap(), S::Err("#DIV/0!"));
    assert_eq!(b.eval("IFERROR(NA(),5)").unwrap(), n(5.0));
    // A date typed as text in arithmetic: Excel's reading depends on the locale.
    assert!(b.eval("SUM(A1:A2*1)").is_err());
    // …but an IF branch not taken does not matter.
    assert_eq!(b.eval("IF(ISNUMBER(A2),A2,A1*1)").unwrap(), n(3.0));
    // IFERROR does not hide an unknown.
    assert!(b.eval("IFERROR(A1*1,0)").is_err());
    // Unsupported functions and syntax are refused, not guessed.
    assert!(b.eval("INDIRECT(\"A1\")").is_err());
    assert!(b.eval("Table1[Col]").is_err());
    assert_eq!(b.eval("\"a\"<\"b\"").unwrap(), S::Bool(true));
    assert!(b.eval("\"a-b\"<\"ab\"").is_err());
}

#[test]
fn mmult_transpose_and_running_window() {
    let b = Book::new().row("B2", &[n(5.0), S::Empty, n(3.0), n(4.0), n(2.0), n(6.0)]);
    let f = "SUMPRODUCT((B2:G2<>\"\")*B2:G2*(MMULT((B2:G2<>\"\")*1,(COLUMN(B2:G2)>=TRANSPOSE(COLUMN(B2:G2)))*1)<=4))/4";
    assert_eq!(b.eval(f).unwrap(), n(3.5));
    assert_eq!(b.eval("SUM(TRANSPOSE(B2:G2))").unwrap(), n(20.0));
}

#[test]
fn defined_names_and_other_sheets() {
    let mut b = Book::new().on(1, "A1", t("x_1_y")).on(1, "A2", t("x_2_y")).on(1, "B1", t("Jan")).on(1, "B2", t("Feb"));
    b.names.insert("codes".into(), "Data!$A$1:$A$2".into());
    b.names.insert("month".into(), "Data!$B$1:$B$2".into());
    b = b.col("A3", &[t("item _x_2_y_ here")]);
    let f = "INDEX(month,SUMPRODUCT(MAX(ISNUMBER(SEARCH(\"_\"&codes&\"_\",A3))*ROW(codes)))-MIN(ROW(codes))+1)";
    assert_eq!(b.eval(f).unwrap(), t("Feb"));
    // Booleans in arrays are ignored by SUM, as in Excel.
    assert_eq!(b.eval("SUM(Data!A1:B2=\"Jan\")").unwrap(), n(0.0));
    assert_eq!(b.eval("SUM((Data!A1:B2=\"Jan\")*1)").unwrap(), n(1.0));
}

#[test]
fn aggregate_options() {
    let mut b = Book::new().col("C2", &[n(1.0), S::Err("#N/A"), n(5.0), n(2.0)]);
    assert_eq!(b.eval("AGGREGATE(9,6,C2:C5)").unwrap(), n(8.0));
    assert_eq!(b.eval("AGGREGATE(9,4,C2:C5)").unwrap(), S::Err("#N/A"));
    assert_eq!(b.eval("AGGREGATE(14,6,C2:C5,1)").unwrap(), n(5.0));
    b.hidden = vec![4];
    assert_eq!(b.eval("AGGREGATE(9,7,C2:C5)").unwrap(), n(3.0));
    assert_eq!(b.eval("AGGREGATE(4,6,C2:C5)").unwrap(), n(5.0));
}

#[test]
fn spills() {
    let b = Book::new().col("A1", &[t("b"), t("a"), t("b"), t("c")]).col("B1", &[n(3.0), n(1.0), n(4.0), n(2.0)]);
    let g = b.spill("_xlfn.UNIQUE(A1:A4)").unwrap();
    assert_eq!((g.rows, g.cols), (3, 1));
    assert_eq!(g.data, vec![t("b"), t("a"), t("c")]);
    let g = b.spill("_xlfn._xlws.SORT(A1:B4,2,-1)").unwrap();
    assert_eq!(g.data, vec![t("b"), n(4.0), t("b"), n(3.0), t("c"), n(2.0), t("a"), n(1.0)]);
    let g = b.spill("_xlfn._xlws.FILTER(A1:A4,B1:B4>2)").unwrap();
    assert_eq!(g.data, vec![t("b"), t("b")]);
    assert_eq!(b.spill("_xlfn._xlws.FILTER(A1:A4,B1:B4>9)").unwrap().data, vec![S::Err("#CALC!")]);
    let g = b.spill("_xlfn.SEQUENCE(2,3,10,5)").unwrap();
    assert_eq!((g.rows, g.cols), (2, 3));
    assert_eq!(g.data[5], n(35.0));
    let g = b.spill("B1:B4*2").unwrap();
    assert_eq!(g.data, vec![n(6.0), n(2.0), n(8.0), n(4.0)]);
    // Blank cells in a result read as 0.
    assert_eq!(b.spill("C1:C2").unwrap().data, vec![n(0.0), n(0.0)]);
}

#[test]
fn cse_range_fill() {
    let b = Book::new().col("A1", &[n(1.0), n(2.0), n(3.0)]);
    let g = eval_formula("A1:A3*10", 0, 1, 2, Mode::Cse { rows: 4, cols: 2 }, &b).unwrap();
    assert_eq!(g.data, vec![n(10.0), n(10.0), n(20.0), n(20.0), n(30.0), n(30.0), S::Err("#N/A"), S::Err("#N/A")]);
}

#[test]
fn operators() {
    let b = Book::new().col("A1", &[n(2.0), t("3"), S::Bool(true)]);
    assert_eq!(b.eval("-2^2").unwrap(), n(4.0));
    assert_eq!(b.eval("2^3^2").unwrap(), n(64.0));
    assert_eq!(b.eval("1+2*3-4/2").unwrap(), n(5.0));
    assert_eq!(b.eval("A1+A2+A3").unwrap(), n(6.0));
    assert_eq!(b.eval("SUM(A1:A3)").unwrap(), n(2.0));
    assert_eq!(b.eval("SUM(A1,\"3\",TRUE)").unwrap(), n(6.0));
    assert_eq!(b.eval("50%*4").unwrap(), n(2.0));
    assert_eq!(b.eval("\"x\"&1/4").unwrap(), t("x0.25"));
    assert_eq!(b.eval("1=TRUE").unwrap(), S::Bool(false));
    assert_eq!(b.eval("\"A\"=\"a\"").unwrap(), S::Bool(true));
    assert_eq!(b.eval("TRUE>1").unwrap(), S::Bool(true));
    assert_eq!(b.eval("\"a\">5").unwrap(), S::Bool(true));
    assert_eq!(b.eval("SUM(A1:INDEX(A1:A3,2))").unwrap(), n(2.0));
    assert_eq!(b.eval("ROWS(A1:INDEX(A:A,10))").unwrap(), n(10.0));
}

#[test]
fn workdays() {
    // 2021-09-01 is a Wednesday; holidays 2021-09-13, 2021-09-14 and a blank.
    let b = Book::new().col("J5", &[n(44452.0), n(44453.0), S::Empty]);
    assert_eq!(b.eval("WORKDAY(44440,1,J5:J7)").unwrap(), n(44441.0));
    assert_eq!(b.eval("WORKDAY(44440,3,J5:J7)").unwrap(), n(44445.0));
    assert_eq!(b.eval("WORKDAY(44440,8,J5:J7)").unwrap(), n(44454.0));
    assert_eq!(b.eval("WORKDAY(44445,-1)").unwrap(), n(44442.0));
    assert_eq!(b.eval("NETWORKDAYS(44440,44454,J5:J7)").unwrap(), n(9.0));
    assert_eq!(b.eval("NETWORKDAYS(44454,44440)").unwrap(), n(-11.0));
}

#[test]
fn codes_with_dashes_are_text() {
    let b = Book::new().col("E2", &[t("212-125-OR1"), t("TIE-V1625B"), t("212-125-OR1")]);
    match b.eval("SUMPRODUCT(1/COUNTIF(E2:E4,E2:E4))").unwrap() {
        S::Num(x) => assert!((x - 2.0).abs() < 1e-12),
        x => panic!("{x:?}"),
    }
}

#[test]
fn count_skips_errors() {
    let b = Book::new().col("A1", &[n(1.0), S::Err("#N/A"), t("x")]);
    assert_eq!(b.eval("COUNT(A1:A3)").unwrap(), n(1.0));
    assert_eq!(b.eval("COUNT(1/0,2)").unwrap(), n(1.0));
    assert_eq!(b.eval("COUNT(UNIQUE(A1:A3,\"x\"))").unwrap(), n(0.0));
    assert_eq!(b.eval("SUM(1/0,2)").unwrap(), S::Err("#DIV/0!"));
}

#[test]
fn sortby_take_drop_choose_stack() {
    let b = Book::new()
        .col("A1", &[t("North"), t("South"), t("East"), t("West")])
        .col("B1", &[n(1140.0), n(880.0), n(1312.5), n(720.0)])
        .col("C1", &[n(1.0), n(2.0), n(1.0), n(2.0)]);
    let g = b.spill("_xlfn.SORTBY(A1:A4,B1:B4,-1)").unwrap();
    assert_eq!(g.data, vec![t("East"), t("North"), t("South"), t("West")]);
    // Several keys; ties keep their order.
    let g = b.spill("_xlfn.SORTBY(A1:B4,C1:C4,1,B1:B4,1)").unwrap();
    assert_eq!((g.rows, g.cols), (4, 2));
    assert_eq!(g.data[0], t("North"));
    assert_eq!(g.data[2], t("East"));
    assert_eq!(g.data[4], t("West"));
    assert_eq!(g.data[6], t("South"));
    // A key of the wrong length, an order other than 1/-1.
    assert_eq!(b.spill("_xlfn.SORTBY(A1:A4,B1:B3)").unwrap().data, vec![S::Err("#VALUE!")]);
    assert_eq!(b.spill("_xlfn.SORTBY(A1:A4,B1:B4,2)").unwrap().data, vec![S::Err("#VALUE!")]);
    // Blank keys: not modelled.
    assert!(b.spill("_xlfn.SORTBY(A1:A5,B1:B5)").is_err());

    let g = b.spill("_xlfn.TAKE(A1:C4,2)").unwrap();
    assert_eq!((g.rows, g.cols), (2, 3));
    let g = b.spill("_xlfn.TAKE(A1:C4,-1,-2)").unwrap();
    assert_eq!(g.data, vec![n(720.0), n(2.0)]);
    let g = b.spill("_xlfn.TAKE(A1:C4,,1)").unwrap();
    assert_eq!((g.rows, g.cols), (4, 1));
    assert_eq!(b.spill("_xlfn.TAKE(A1:C4,9)").unwrap().rows, 4);
    assert_eq!(b.spill("_xlfn.TAKE(A1:C4,0)").unwrap().data, vec![S::Err("#CALC!")]);
    let g = b.spill("_xlfn.DROP(A1:C4,3,1)").unwrap();
    assert_eq!(g.data, vec![n(720.0), n(2.0)]);
    let g = b.spill("_xlfn.DROP(A1:C4,-3)").unwrap();
    assert_eq!(g.data, vec![t("North"), n(1140.0), n(1.0)]);
    assert_eq!(b.spill("_xlfn.DROP(A1:C4,4)").unwrap().data, vec![S::Err("#CALC!")]);

    let g = b.spill("_xlfn.CHOOSECOLS(A1:C4,3,-3)").unwrap();
    assert_eq!((g.rows, g.cols), (4, 2));
    assert_eq!(&g.data[..2], &[n(1.0), t("North")]);
    let g = b.spill("_xlfn.CHOOSEROWS(A1:C4,{4,1})").unwrap();
    assert_eq!(g.data, vec![t("West"), n(720.0), n(2.0), t("North"), n(1140.0), n(1.0)]);
    assert_eq!(b.spill("_xlfn.CHOOSECOLS(A1:C4,4)").unwrap().data, vec![S::Err("#VALUE!")]);

    let g = b.spill("_xlfn.VSTACK(A1:B1,C1)").unwrap();
    assert_eq!(g.data, vec![t("North"), n(1140.0), n(1.0), S::Err("#N/A")]);
    let g = b.spill("_xlfn.HSTACK(A1:A2,B1)").unwrap();
    assert_eq!(g.data, vec![t("North"), n(1140.0), t("South"), S::Err("#N/A")]);
    // Composed: the top two regions by revenue.
    let g = b.spill("_xlfn.TAKE(_xlfn.SORTBY(A1:A4,B1:B4,-1),2)").unwrap();
    assert_eq!(g.data, vec![t("East"), t("North")]);
}
