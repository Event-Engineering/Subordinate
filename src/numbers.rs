//! Spoken numbers as figures, in broadcast caption style: "twenty thousand" → 20,000,
//! "twenty twenty six" → 2026, "fifteen percent" → 15%, "twenty pounds" → £20,
//! "three point five" → 3.5. One to nine stay as words ("every one of you"), unless they carry
//! a unit or a decimal point.

/// Consecutive words that read as one thing: a run of number words, or a single other word.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// Word range in the input.
    pub start: usize,
    pub end: usize,
    /// What to show: the figure, or the original words.
    pub text: String,
    /// Made of number words, so it may still grow while speech continues.
    pub number: bool,
}

/// Words that join two parts of a number ("two thousand and five", "three point two",
/// "per cent", "nineteen oh five"): a number followed by one isn't finished yet.
pub fn is_joiner(w: &str) -> bool {
    matches!(norm(w).0.as_str(), "and" | "point" | "per" | "oh")
}

/// Split words into groups, turning spoken numbers into figures.
pub fn group(words: &[String]) -> Vec<Group> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if let Some((end, text)) = parse(words, i) {
            out.push(Group { start: i, end, text, number: true });
            i = end;
        } else {
            out.push(Group { start: i, end: i + 1, text: words[i].clone(), number: false });
            i += 1;
        }
    }
    out
}

/// Text with spoken numbers turned into figures.
pub fn format_text(text: &str) -> String {
    let words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    group(&words).into_iter().map(|g| g.text).collect::<Vec<_>>().join(" ")
}

/// Lower-case word without trailing punctuation, and that punctuation.
fn norm(w: &str) -> (String, &str) {
    let core = w.trim_end_matches(['.', ',', '?', '!', ';', ':']);
    (core.to_lowercase(), &w[core.len()..])
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Unit,     // 0-9
    Teen,     // 10-19
    Tens,     // 20, 30 … 90
    TensUnit, // 21-99 written as one word ("twenty-five")
    Digits,   // already figures
}

fn small(w: &str) -> Option<(u64, Kind)> {
    const UNITS: [&str; 10] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    const TEENS: [&str; 10] = ["ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    if let Some(v) = UNITS.iter().position(|u| *u == w) {
        return Some((v as u64, Kind::Unit));
    }
    if let Some(v) = TEENS.iter().position(|u| *u == w) {
        return Some((10 + v as u64, Kind::Teen));
    }
    if let Some(v) = TENS.iter().position(|u| *u == w) {
        return Some((20 + 10 * v as u64, Kind::Tens));
    }
    if let Some((a, b)) = w.split_once('-') {
        if let (Some((t, Kind::Tens)), Some((u, Kind::Unit))) = (small(a), small(b)) {
            if u > 0 {
                return Some((t + u, Kind::TensUnit));
            }
        }
    }
    let digits = w.replace(',', "");
    if !digits.is_empty() && digits.len() <= 12 && digits.chars().all(|c| c.is_ascii_digit()) {
        return digits.parse().ok().map(|v| (v, Kind::Digits));
    }
    None
}

/// Ordinal words: value, and whether it is a unit ("first") or a teen/tens ("twelfth", "twentieth").
fn ordinal(w: &str) -> Option<(u64, Kind)> {
    const UNITS: [&str; 9] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth"];
    const TEENS: [&str; 10] = ["tenth", "eleventh", "twelfth", "thirteenth", "fourteenth", "fifteenth", "sixteenth", "seventeenth", "eighteenth", "nineteenth"];
    const TENS: [&str; 8] = ["twentieth", "thirtieth", "fortieth", "fiftieth", "sixtieth", "seventieth", "eightieth", "ninetieth"];
    if let Some(v) = UNITS.iter().position(|u| *u == w) {
        return Some((1 + v as u64, Kind::Unit));
    }
    if let Some(v) = TEENS.iter().position(|u| *u == w) {
        return Some((10 + v as u64, Kind::Teen));
    }
    if let Some(v) = TENS.iter().position(|u| *u == w) {
        return Some((20 + 10 * v as u64, Kind::Tens));
    }
    if let Some((a, b)) = w.split_once('-') {
        if let (Some((t, Kind::Tens)), Some((u, Kind::Unit))) = (small(a), ordinal(b)) {
            return Some((t + u, Kind::TensUnit));
        }
    }
    None
}

fn scale(w: &str) -> Option<u64> {
    match w {
        "thousand" => Some(1_000),
        "million" => Some(1_000_000),
        "billion" => Some(1_000_000_000),
        _ => None,
    }
}

fn commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn suffix(n: u64) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    }
}

/// Parse a spoken number starting at word `i`: (end, text), or None if word `i` doesn't start one.
fn parse(words: &[String], i: usize) -> Option<(usize, String)> {
    let w = |k: usize| words.get(k).map(|s| norm(s));
    let (first, _) = w(i)?;
    // "a hundred", "a thousand"
    let starts_with_a = first == "a" && w(i + 1).is_some_and(|(n, p)| p.is_empty() && (n == "hundred" || scale(&n).is_some()));
    if !starts_with_a && small(&first).is_none() && ordinal(&first).is_none() {
        return None;
    }

    let mut j = i;
    let mut punct = String::new();
    let mut total: u64 = 0;
    let mut cur: u64 = 0;
    let mut last: Option<Kind> = None; // the last small number added, None after a scale word
    let mut after_hundred = false;
    let mut max_scale = u64::MAX;
    let mut ord = false;
    let mut year = false;
    let mut words_used = 0;

    // years said in pairs: "twenty twenty six", "nineteen ninety", "nineteen oh five"
    if let (Some((v1, k1)), Some((n2, _))) = (small(&first), w(i + 1)) {
        let p1_empty = w(i).is_some_and(|(_, p)| p.is_empty());
        if p1_empty && matches!(k1, Kind::Teen | Kind::Tens) && (17..=20).contains(&v1) {
            let second = match small(&n2) {
                Some((v, Kind::Teen | Kind::TensUnit)) => Some((v, 2)),
                Some((v, Kind::Tens)) => match w(i + 2).and_then(|(n, _)| small(&n)) {
                    Some((u, Kind::Unit)) if u > 0 && w(i + 1).is_some_and(|(_, p)| p.is_empty()) => Some((v + u, 3)),
                    _ => Some((v, 2)),
                },
                _ if n2 == "oh" => match w(i + 2).and_then(|(n, _)| small(&n)) {
                    Some((u, Kind::Unit)) if u > 0 => Some((u, 3)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((v2, n)) = second {
                let next_is_scale = w(i + n).is_some_and(|(x, _)| x == "hundred" || scale(&x).is_some());
                if !next_is_scale {
                    let end = i + n;
                    let p = w(end - 1).map(|(_, p)| p.to_string()).unwrap_or_default();
                    return Some((end, format!("{}{}", v1 * 100 + v2, p)));
                }
            }
        }
    }

    while let Some((n, p)) = w(j) {
        let mut took = true;
        if j == i && starts_with_a {
            cur = 1;
            last = Some(Kind::Unit);
        } else if let Some((v, k)) = small(&n) {
            let fits = match (last, k) {
                (_, Kind::Digits) => words_used == 0,
                (None, _) => cur % 100 == 0 && (after_hundred || cur == 0),
                (Some(Kind::Tens), Kind::Unit) => v > 0,
                _ => false,
            };
            if !fits {
                break;
            }
            cur += v;
            last = Some(k);
        } else if let Some((v, k)) = ordinal(&n) {
            let fits = match (last, k) {
                (None, _) => cur % 100 == 0,
                (Some(Kind::Tens), Kind::Unit) => true,
                _ => false,
            };
            if !fits {
                break;
            }
            cur += v;
            ord = true;
            words_used += 1;
            j += 1;
            punct = p.to_string();
            break;
        } else if n == "hundred" {
            if !(1..=99).contains(&cur) || last.is_none() || after_hundred {
                break;
            }
            cur *= 100;
            after_hundred = true;
            last = None;
        } else if let Some(s) = scale(&n) {
            if cur == 0 || s >= max_scale {
                break;
            }
            if s == 1_000 && total == 0 && cur == 2 {
                year = true; // "two thousand and twenty six"
            }
            total += cur * s;
            cur = 0;
            max_scale = s;
            last = None;
            after_hundred = false;
        } else if n == "and" && (after_hundred || max_scale != u64::MAX) && last.is_none() {
            // only inside a number: "two hundred and five", "two thousand and six"
            let next_small = w(j + 1).and_then(|(x, _)| small(&x).or(ordinal(&x))).is_some_and(|(_, k)| k != Kind::Digits);
            if !next_small || !p.is_empty() {
                break;
            }
        } else {
            took = false;
        }
        if !took {
            break;
        }
        words_used += 1;
        j += 1;
        if !p.is_empty() {
            punct = p.to_string();
            break;
        }
    }
    if words_used == 0 {
        return None;
    }
    let value = total + cur;
    let only_small = value < 10 && max_scale == u64::MAX && !after_hundred;

    if ord {
        let text = if value >= 10 { format!("{}{}{}", commas(value), suffix(value), punct) } else { words[i..j].join(" ") };
        return Some((j, text));
    }

    // decimals: "three point five", "nought point two"
    let mut frac = String::new();
    if punct.is_empty() && w(j).is_some_and(|(n, p)| n == "point" && p.is_empty()) {
        let mut k = j + 1;
        let mut p_end = String::new();
        while let Some((n, p)) = w(k) {
            match small(&n) {
                Some((v, Kind::Unit)) => frac.push(char::from(b'0' + v as u8)),
                _ if n == "oh" || n == "nought" => frac.push('0'),
                _ => break,
            }
            k += 1;
            if !p.is_empty() {
                p_end = p.to_string();
                break;
            }
        }
        if !frac.is_empty() {
            j = k;
            punct = p_end;
        }
    }

    let mut text = if !frac.is_empty() {
        format!("{value}.{frac}")
    } else if year && (2001..=2099).contains(&value) {
        value.to_string()
    } else if value >= 1_000_000_000 && value % 100_000_000 == 0 {
        trim_float(value as f64 / 1e9) + " billion"
    } else if value >= 1_000_000 && value % 100_000 == 0 {
        trim_float(value as f64 / 1e6) + " million"
    } else {
        commas(value)
    };
    // "two point five million"
    if !frac.is_empty() && punct.is_empty() {
        if let Some((n, p)) = w(j).filter(|(n, _)| n == "million" || n == "billion") {
            text = format!("{text} {n}");
            j += 1;
            punct = p.to_string();
        }
    }

    // units
    let mut unit = None;
    if punct.is_empty() {
        if let Some((n, p)) = w(j) {
            match n.as_str() {
                "percent" | "%" => unit = Some(("", "%", 1, p.to_string())),
                "per" if w(j + 1).is_some_and(|(c, _)| c == "cent") => unit = Some(("", "%", 2, w(j + 1).unwrap().1.to_string())),
                "pounds" | "pound" | "quid" => unit = Some(("£", "", 1, p.to_string())),
                "dollars" | "dollar" | "bucks" => unit = Some(("$", "", 1, p.to_string())),
                "euros" | "euro" => unit = Some(("€", "", 1, p.to_string())),
                _ => {}
            }
        }
    }
    if let Some((pre, post, n, p)) = unit {
        return Some((j + n, format!("{pre}{text}{post}{p}")));
    }
    // figures already written as figures stay as they are ("2026", "1,500")
    let already_figures = words_used == 1 && small(&first).is_some_and(|(_, k)| k == Kind::Digits) && frac.is_empty();
    if already_figures {
        return Some((j, words[i..j].join(" ")));
    }
    if only_small && frac.is_empty() {
        // one to nine read better as words
        return Some((j, words[i..j].join(" ")));
    }
    Some((j, format!("{text}{punct}")))
}

fn trim_float(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(s: &str) -> String {
        format_text(s)
    }

    #[test]
    fn whole_numbers() {
        assert_eq!(f("twenty thousand people"), "20,000 people");
        assert_eq!(f("about two hundred and fifty guests"), "about 250 guests");
        assert_eq!(f("one hundred and one"), "101");
        assert_eq!(f("a thousand times"), "1,000 times");
        assert_eq!(f("a hundred years"), "100 years");
        assert_eq!(f("forty-two"), "42");
        assert_eq!(f("twelve"), "12");
        assert_eq!(f("ten people"), "10 people");
        assert_eq!(f("three hundred thousand"), "300,000");
        assert_eq!(f("one thousand five hundred"), "1,500");
        assert_eq!(f("twenty five thousand three hundred and twelve"), "25,312");
        assert_eq!(f("twenty million"), "20 million");
        assert_eq!(f("two point five million pounds"), "£2.5 million");
        assert_eq!(f("three billion"), "3 billion");
        assert_eq!(f("20 thousand"), "20,000");
        assert_eq!(f("the class of 2026."), "the class of 2026.");
        assert_eq!(f("2026 people"), "2026 people");
        assert_eq!(f("15 percent"), "15%");
        assert_eq!(f("two thousand"), "2,000");
    }

    #[test]
    fn small_numbers_stay_words() {
        assert_eq!(f("every one of you should be proud"), "every one of you should be proud");
        assert_eq!(f("no one knows"), "no one knows");
        assert_eq!(f("two people"), "two people");
        assert_eq!(f("one two three"), "one two three");
        assert_eq!(f("first of all"), "first of all");
        assert_eq!(f("a cat"), "a cat");
    }

    #[test]
    fn years() {
        assert_eq!(f("the class of two thousand and twenty six."), "the class of 2026.");
        assert_eq!(f("in twenty twenty six"), "in 2026");
        assert_eq!(f("in nineteen ninety nine,"), "in 1999,");
        assert_eq!(f("nineteen oh five"), "1905");
        assert_eq!(f("twenty ten"), "2010");
        assert_eq!(f("nineteen hundred"), "1,900");
        assert_eq!(f("at twelve fifteen"), "at 12 15");
    }

    #[test]
    fn decimals_units_ordinals() {
        assert_eq!(f("three point five"), "3.5");
        assert_eq!(f("nought point two"), "nought point two");
        assert_eq!(f("zero point two"), "0.2");
        assert_eq!(f("fifteen percent"), "15%");
        assert_eq!(f("five per cent."), "5%.");
        assert_eq!(f("twenty pounds"), "£20");
        assert_eq!(f("five dollars"), "$5");
        assert_eq!(f("the twenty-first century"), "the 21st century");
        assert_eq!(f("the twenty first century"), "the 21st century");
        assert_eq!(f("the twelfth night"), "the 12th night");
        assert_eq!(f("the second time"), "the second time");
        assert_eq!(f("one hundredth"), "one hundredth");
    }

    #[test]
    fn punctuation_ends_a_number() {
        assert_eq!(f("twenty, thirty and forty"), "20, 30 and 40");
        assert_eq!(f("Twenty thousand."), "20,000.");
        assert_eq!(f("two thousand and"), "2,000 and");
    }

    #[test]
    fn groups_mark_number_runs() {
        let w: Vec<String> = "of two thousand and twenty six people".split(' ').map(String::from).collect();
        let g = group(&w);
        assert_eq!(g[1], Group { start: 1, end: 6, text: "2026".into(), number: true });
        assert!(!g[2].number && g[2].text == "people");
    }
}
