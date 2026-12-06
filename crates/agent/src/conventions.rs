//! What a model's labels and notes say about how it is built: which rows are
//! deductions, whether the sheet asks for deductions as negative numbers, which
//! labels spell out a subtraction ("NOPAT (EBIT - Tax)"), and whether an input or
//! output is a cost or a profit. Used by the sign rules in `audit` and by
//! `model` / `check`.

/// Lowercased, single-spaced.
fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn has_word(l: &str, w: &str) -> bool {
    l.split(|c: char| !c.is_alphanumeric()).any(|x| x == w)
}

/// Words that make a row a rate, a count or a balance rather than an amount.
const NOT_AMOUNT: &[&str] = &[
    "%",
    " rate",
    "ratio",
    "margin",
    "life",
    "years",
    "months",
    "days",
    "multiple",
    "yield",
    "as a ",
    "per ",
    "shield",
    "benefit",
    "saving",
    "basis",
    "balance",
    "beginning",
    "ending",
    "accumulated",
    "assumption",
    "schedule",
    "before",
    "pre-tax",
    "pretax",
    "ebit",
    "nopat",
    "income statement",
    "add back",
    "add:",
    "plus",
    "reversal",
    "net income",
    "profit",
    "cash flow",
    "proceeds",
    "value",
    "count",
    "number of",
    "units",
    "#",
];

/// Phrases that make a row a deduction (an amount taken away from a total).
const DEDUCTION: &[&str] = &[
    "(-)",
    "depreciation",
    "amortization",
    "amortisation",
    "deferred tax liab",
    "repayment",
    "capex",
    "capital expenditure",
    "write-off",
    "write off",
    "writedown",
    "write-down",
    "vacancy",
    "loss-to-lease",
    "loss to lease",
    "credit loss",
    "bad debt",
    "sales expense",
    "selling expense",
    "transaction cost",
    "closing cost",
    "interest expense",
    "tax expense",
    "income tax",
    "taxes",
    "dividends paid",
    "distributions",
    "concession",
];

/// Is this row label a deduction amount (not a rate, balance or subtotal)?
pub fn is_deduction(label: &str) -> bool {
    let l = norm(label);
    // "Vacancy Loss (4.5%)": a parenthesised number quotes the rate behind an amount
    let mut bare = String::new();
    let mut rest = l.as_str();
    while let Some(o) = rest.find('(') {
        let Some(c) = rest[o..].find(')') else { break };
        let inner = &rest[o + 1..o + c];
        bare.push_str(&rest[..o]);
        if !inner.chars().any(|ch| ch.is_ascii_digit()) {
            bare.push_str(&rest[o..=o + c]);
        }
        rest = &rest[o + c + 1..];
    }
    bare.push_str(rest);
    if NOT_AMOUNT.iter().any(|w| bare.contains(w)) {
        return false;
    }
    l.starts_with("less") && (l.len() == 4 || !l.as_bytes()[4].is_ascii_alphabetic())
        || l.starts_with("minus ")
        || has_word(&l, "dtl")
        || DEDUCTION.iter().any(|w| l.contains(w))
}

/// A note on the sheet that asks for deductions (repayments, losses, …) as
/// negative numbers, e.g. "FN: Express deductions as negative numbers".
pub fn negative_note(text: &str) -> bool {
    let l = norm(text);
    if !l.contains("negative") || l.contains("not negative") || l.contains("never negative") {
        return false;
    }
    ["deduction", "repayment", "expense", "cost", "outflow", "loss", "vacancy", "reduction", "payment", "decrease"]
        .iter()
        .any(|w| l.contains(w))
}

/// Does a negative-number note apply to this deduction row? A note about deductions in
/// general covers every deduction; a note about one kind ("repayment amounts", "vacancy
/// loss") covers only rows that name it.
pub fn note_covers(note: &str, label: &str) -> bool {
    let n = norm(note);
    if n.contains("deduction") || n.contains("outflow") {
        return true;
    }
    let l = norm(label);
    ["repayment", "expense", "cost", "loss", "vacancy", "reduction", "payment", "decrease", "lease"]
        .iter()
        .any(|w| n.contains(w) && l.contains(w))
}

/// Notes worth reading before building a model: conventions for signs, units
/// and periods, footnotes, instructions.
pub fn is_note(text: &str) -> bool {
    let l = norm(text);
    if l.len() < 12 {
        return false;
    }
    if l.starts_with("fn") || l.starts_with("note") || negative_note(text) {
        return true;
    }
    // units are short ("Amounts in $millions")
    if UNIT_WORDS.iter().any(|w| l.contains(w)) {
        return true;
    }
    // other keywords only on sentence-length text, not row labels like "Quarterly Depreciation"
    l.len() >= 25
        && l.split(' ').count() >= 4
        && (l.starts_with("* ") || l.starts_with("1.") || NOTE_WORDS.iter().any(|w| l.contains(w)))
}

const UNIT_WORDS: &[&str] = &[
    "in millions",
    "in $millions",
    "in thousands",
    "in billions",
    "$ in",
    "($000",
    "(000",
    "000s",
    "all figures",
    "amounts in",
];
const NOTE_WORDS: &[&str] = &[
    "negative",
    "positive",
    "express ",
    "assume",
    "sign convention",
    "per annum",
    "annualized",
    "annualised",
    "quarterly",
    "monthly",
    "fiscal year",
];

/// Words that a label subtracts: "NOPAT (EBIT - Tax)" → ["tax"]; "Revenue less
/// discounts" → ["discount"]. Lowercased, plural `s` trimmed.
pub fn subtracted_terms(label: &str) -> Vec<String> {
    let l = norm(label);
    let mut out = vec![];
    let mut take = |rhs: &str| {
        // the first word after the minus names the term
        if let Some(w) = rhs.split(|c: char| !c.is_alphanumeric()).find(|w| w.len() >= 3) {
            let w = w.trim_end_matches('s').to_string();
            if !["and", "the", "from", "net", "total", "plu"].contains(&w.as_str()) {
                out.push(w);
            }
        }
    };
    // "A - B" inside parentheses, or after a colon/equals ("FCF = NOPAT - Capex")
    for (i, _) in l.match_indices(" - ") {
        let before = &l[..i];
        let inside = before.rfind('(').is_some_and(|o| !before[o..].contains(')'));
        if inside || before.contains('=') || before.contains(':') {
            take(&l[i + 3..]);
        }
    }
    for kw in [" less ", " minus ", " net of "] {
        if let Some(i) = l.find(kw) {
            if i > 0 {
                take(&l[i + kw.len()..]);
            }
        }
    }
    out
}

/// Does `label` name the term (a word of `term` stem appears in it)?
pub fn names_term(label: &str, term: &str) -> bool {
    norm(label).split(|c: char| !c.is_alphanumeric()).any(|w| w.trim_end_matches('s') == term)
}

/// Rough meaning of an amount's label, for checking the direction a result
/// moves when an input moves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// costs, expenses, taxes, rates that are charged (higher = less profit)
    Cost,
    /// revenue, prices, volumes, growth (higher = more profit)
    Revenue,
    /// a profit or value line (income, NOI, EBITDA, FCF, NPV, equity value)
    Profit,
    Other,
}

pub fn kind(label: &str) -> Kind {
    let l = norm(label);
    let any = |ws: &[&str]| ws.iter().any(|w| l.contains(w));
    if any(&[
        "margin",
        "growth",
        "price",
        "revenue",
        "sales",
        "volume",
        "units sold",
        "occupancy",
        "rental income",
        "market rent",
        "gross rent",
        "fee income",
    ]) && !any(&["cost", "expense", "discount", "vacancy", "loss"])
    {
        return Kind::Revenue;
    }
    if any(&[
        "cost",
        "expense",
        "tax rate",
        "opex",
        "capex",
        "capital expenditure",
        "interest rate",
        "vacancy",
        "bad debt",
        "wage",
        "salary",
        "cogs",
    ]) && !any(&["income", "profit", "saving"])
    {
        return Kind::Cost;
    }
    if any(&[
        "net income",
        "profit",
        "ebitda",
        "ebit",
        "nopat",
        "noi",
        "net operating income",
        "free cash flow",
        "fcf",
        "npv",
        "net present value",
        "equity value",
        "enterprise value",
        "earnings",
        "eps",
    ]) && !any(&["margin", "%", "ratio", "multiple", "growth"])
    {
        return Kind::Profit;
    }
    Kind::Other
}

/// Period kind of a column header text: "Q1 2025" → quarter, "Jan-24" → month,
/// "FY2024"/"2024E"/"Year 3" → year.
pub fn period_kind(header: &str) -> Option<&'static str> {
    let l = norm(header);
    let b = l.as_bytes();
    if b.len() >= 2 && b[0] == b'q' && b[1].is_ascii_digit() || l.contains("quarter") || has_word(&l, "qtr") {
        return Some("quarterly");
    }
    if ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec", "month"]
        .iter()
        .any(|m| l.starts_with(m))
    {
        return Some("monthly");
    }
    if l.starts_with("fy") || l.starts_with("year") || has_word(&l, "yr") {
        return Some("annual");
    }
    let digits: String = l.chars().filter(char::is_ascii_digit).collect();
    if digits.len() == 4 && l.len() <= 8 {
        if let Ok(y) = digits.parse::<u32>() {
            if (1990..=2100).contains(&y) {
                return Some("annual");
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deductions() {
        for l in [
            "Deferred Tax Liability on FV Adjustments",
            "Quarterly Depreciation",
            "Less: Capital Expenditure",
            "Sales Expenses",
            "Tax Expense",
            "  Vacancy Loss (4.5%)",
            "Repayment",
            "(-) Capex",
        ] {
            assert!(is_deduction(l), "{l}");
        }
        for l in [
            "Tax Rate (%)",
            "Useful Life (quarters)",
            "Deferred Tax Liability Balance",
            "NOPAT (EBIT - Tax)",
            "Revenue",
            "Depreciation % of Beginning PP&E",
            "Add: Depreciation",
            "Lessons",
            "Net Sale Proceeds",
        ] {
            assert!(!is_deduction(l), "{l}");
        }
    }
    #[test]
    fn notes_and_terms() {
        assert!(negative_note("FN: Express deductions as negative numbers"));
        assert!(negative_note("Change in Net Working Capital (decrease is negative)"));
        assert!(!negative_note("Revenue growth is positive"));
        assert_eq!(subtracted_terms("NOPAT (EBIT - Tax)"), vec!["tax"]);
        assert_eq!(subtracted_terms("FCF = NOPAT - Capex"), vec!["capex"]);
        assert_eq!(subtracted_terms("Revenue less discounts"), vec!["discount"]);
        assert!(subtracted_terms("Q1 - Q4 2025").is_empty());
        assert!(names_term("Tax Expense", "tax"));
        assert!(is_note("Amounts in $millions"));
        assert!(is_note("FN: Express deductions as negative numbers"));
        assert!(!is_note("Quarterly Depreciation"));
        assert!(is_note("Rates are quarterly unless stated otherwise"));
        assert!(note_covers("FN: Express deductions as negative numbers", "Tax Expense"));
        assert!(!note_covers("FN: Express repayment amounts as negative values.", "Interest expense"));
        assert!(note_covers("FN: Express repayment amounts as negative values.", "Accelerated repayment"));
    }
    #[test]
    fn kinds_and_periods() {
        assert_eq!(kind("Tax Rate"), Kind::Cost);
        assert_eq!(kind("Revenue"), Kind::Revenue);
        assert_eq!(kind("Free Cash Flow"), Kind::Profit);
        assert_eq!(kind("EBIT Margin"), Kind::Revenue);
        assert_eq!(kind("Rent & Utilities"), Kind::Other);
        assert_eq!(kind("Market Rent"), Kind::Revenue);
        assert_eq!(period_kind("Q1 2025"), Some("quarterly"));
        assert_eq!(period_kind("FY2024"), Some("annual"));
        assert_eq!(period_kind("2024E"), Some("annual"));
        assert_eq!(period_kind("Jan-24"), Some("monthly"));
        assert_eq!(period_kind("Revenue"), None);
    }
}
