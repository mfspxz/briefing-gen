//! briefing — on-demand Lucidota daily briefing podcast generator.
//!
//! Reads ~/ledger/ledger-*.jsonl, extracts the day's highlights (ledger
//! entries + dogfood track scoreboard verdicts), builds a spoken-form
//! two-host dialogue script, synthesizes it via `podcast-helper`, and copies
//! the MP3 to ~/workspace/briefings/<date>.mp3.
//!
//! On-demand only: this binary is run by hand (or by an agent on Zack's
//! explicit order). It never schedules itself. See README.md.

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use chrono_tz::Tz;
use serde_json::Value;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const VANCOUVER: Tz = chrono_tz::America::Vancouver;
const HOST_A: &str = "Alex";
const HOST_B: &str = "Jordan";
const VOICE_A: &str = "avocado_v2:MAI_03"; // Smooth
const VOICE_B: &str = "avocado_v2:MAI_01"; // Warm
const SERIES_ID: &str = "lucidota-briefing";
const WORDS_PER_MIN: f64 = 130.0;
const TOP_DEFAULT: usize = 18;

// ---------------------------------------------------------------------------
// config
// ---------------------------------------------------------------------------

struct Config {
    date: NaiveDate,
    out: PathBuf,
    top: usize,
    dry_run: bool,
    script_out: Option<PathBuf>,
}

fn usage() -> ! {
    eprintln!("usage: briefing [--date YYYY-MM-DD] [--out PATH] [--top N] [--dry-run] [--script-out PATH]");
    eprintln!("  --date       briefing date (default: today, America/Vancouver)");
    eprintln!("  --out        MP3 destination (default: ~/workspace/briefings/<date>.mp3)");
    eprintln!("  --top        max ledger highlights (default: 12)");
    eprintln!("  --dry-run    print script to stdout, skip synthesis");
    eprintln!("  --script-out write script file, skip synthesis");
    std::process::exit(2);
}

fn parse_args() -> Config {
    let home = PathBuf::from(env::var("HOME").unwrap_or_else(|_| "/home/hatch".into()));
    let args: Vec<String> = env::args().skip(1).collect();
    let mut date: Option<NaiveDate> = None;
    let mut out: Option<PathBuf> = None;
    let mut top = TOP_DEFAULT;
    let mut dry_run = false;
    let mut script_out: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--date" => {
                i += 1;
                date = Some(
                    NaiveDate::parse_from_str(args.get(i).unwrap_or_else(|| usage()), "%Y-%m-%d")
                        .unwrap_or_else(|_| usage()),
                );
            }
            "--out" => {
                i += 1;
                out = Some(PathBuf::from(args.get(i).unwrap_or_else(|| usage())));
            }
            "--top" => {
                i += 1;
                top = args
                    .get(i)
                    .unwrap_or_else(|| usage())
                    .parse()
                    .unwrap_or_else(|_| usage());
            }
            "--dry-run" => dry_run = true,
            "--script-out" => {
                i += 1;
                script_out = Some(PathBuf::from(args.get(i).unwrap_or_else(|| usage())));
            }
            _ => usage(),
        }
        i += 1;
    }
    let date = date.unwrap_or_else(|| Utc::now().with_timezone(&VANCOUVER).date_naive());
    let ds = date.format("%Y-%m-%d").to_string();
    let out = out.unwrap_or_else(|| home.join("workspace/briefings").join(format!("{}.mp3", ds)));
    Config { date, out, top, dry_run, script_out }
}

// ---------------------------------------------------------------------------
// spoken-form helpers
// ---------------------------------------------------------------------------

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

fn under_1000(n: u64) -> String {
    let mut parts: Vec<String> = vec![];
    let h = n / 100;
    let r = n % 100;
    if h > 0 {
        parts.push(format!("{} hundred", ONES[h as usize]));
    }
    if r > 0 {
        if r < 20 {
            parts.push(ONES[r as usize].into());
        } else {
            let t = TENS[(r / 10) as usize];
            let o = r % 10;
            if o == 0 {
                parts.push(t.into());
            } else {
                parts.push(format!("{}-{}", t, ONES[o as usize]));
            }
        }
    }
    if parts.is_empty() {
        return "zero".into();
    }
    parts.join(" ")
}

fn num_words(n: u64) -> String {
    if n < 1000 {
        return under_1000(n);
    }
    let scales = [(1_000_000_000u64, "billion"), (1_000_000, "million"), (1_000, "thousand")];
    for (div, name) in scales {
        if n >= div {
            let lead = num_words(n / div);
            let rest = n % div;
            if rest == 0 {
                return format!("{} {}", lead, name);
            }
            return format!("{} {} {}", lead, name, num_words(rest));
        }
    }
    under_1000(n)
}

fn ordinal(n: u32) -> String {
    match n {
        1 => "twenty first",
        2 => "twenty second",
        3 => "twenty third",
        4 => "fourth",
        5 => "fifth",
        6 => "sixth",
        7 => "seventh",
        8 => "eighth",
        9 => "ninth",
        10 => "tenth",
        11 => "eleventh",
        12 => "twelfth",
        13 => "thirteenth",
        14 => "fourteenth",
        15 => "fifteenth",
        16 => "sixteenth",
        17 => "seventeenth",
        18 => "eighteenth",
        19 => "nineteenth",
        20 => "twentieth",
        21 => "twenty first",
        22 => "twenty second",
        23 => "twenty third",
        24 => "twenty fourth",
        25 => "twenty fifth",
        26 => "twenty sixth",
        27 => "twenty seventh",
        28 => "twenty eighth",
        29 => "twenty ninth",
        30 => "thirtieth",
        31 => "thirty first",
        _ => "unknown",
    }
    .to_string()
}

fn month_name(m: u32) -> &'static str {
    match m {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "Unknown",
    }
}

/// "2026-10-10" -> "October tenth, twenty twenty-six"
fn iso_date_words(tok: &str) -> Option<String> {
    let parts: Vec<&str> = tok.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 {
        return None;
    }
    let y: u32 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let d: u32 = parts[2].parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let yw = if (2000..2100).contains(&y) {
        format!("twenty {}", under_1000((y - 2000) as u64))
            .replace("twenty zero", "twenty")
            .trim()
            .to_string()
    } else {
        num_words(y as u64)
    };
    Some(format!("{} {}, {}", month_name(m), ordinal(d), yw))
}

fn letter_name(c: char) -> &'static str {
    match c.to_ascii_lowercase() {
        'a' => "ay",
        'b' => "bee",
        'c' => "cee",
        'd' => "dee",
        'e' => "ee",
        'f' => "eff",
        'g' => "jee",
        'h' => "aych",
        'i' => "eye",
        'j' => "jay",
        'k' => "kay",
        'l' => "ell",
        'm' => "em",
        'n' => "en",
        'o' => "oh",
        'p' => "pee",
        'q' => "cue",
        'r' => "ar",
        's' => "ess",
        't' => "tee",
        'u' => "you",
        'v' => "vee",
        'w' => "double-you",
        'x' => "ex",
        'y' => "why",
        'z' => "zed",
        _ => "?",
    }
}

/// "S22" -> "ess twenty-two"; "STEP1" -> "step one"
fn mixed_words(core: &str) -> String {
    let mut out: Vec<String> = vec![];
    let mut alpha = String::new();
    let mut digits = String::new();
    let flush_alpha = |alpha: &mut String, out: &mut Vec<String>| {
        if alpha.is_empty() {
            return;
        }
        if alpha.len() == 1 {
            out.push(letter_name(alpha.chars().next().unwrap()).into());
        } else if alpha.chars().all(|c| c.is_ascii_uppercase()) && alpha.len() <= 3 {
            out.push(
                alpha
                    .chars()
                    .map(|c| letter_name(c).to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        } else {
            out.push(alpha.to_lowercase());
        }
        alpha.clear();
    };
    let flush_digits = |digits: &mut String, out: &mut Vec<String>| {
        if !digits.is_empty() {
            if let Ok(n) = digits.parse::<u64>() {
                out.push(num_words(n));
            }
            digits.clear();
        }
    };
    for c in core.chars() {
        if c.is_ascii_digit() {
            flush_alpha(&mut alpha, &mut out);
            digits.push(c);
        } else if c.is_ascii_alphabetic() {
            flush_digits(&mut digits, &mut out);
            alpha.push(c);
        }
        // other chars (dots inside versions are pre-handled) are dropped
    }
    flush_alpha(&mut alpha, &mut out);
    flush_digits(&mut digits, &mut out);
    out.join(" ")
}

fn is_decimal(tok: &str) -> bool {
    let parts: Vec<&str> = tok.split('.').collect();
    parts.len() == 2
        && !parts[0].is_empty()
        && !parts[1].is_empty()
        && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
}

const ACRONYM_MAP: [(&str, &str); 9] = [
    ("PCT", "percent"),
    ("MSG", "message"),
    ("MSGS", "messages"),
    ("SEC", "seconds"),
    ("SECS", "seconds"),
    ("MIN", "minutes"),
    ("MINS", "minutes"),
    ("HR", "hours"),
    ("HRS", "hours"),
];

/// Common English words that appear in ALL-CAPS in ledger text — speak as
/// words, not spelled letters.
const CAPS_WORDS: [&str; 28] = [
    "THE", "AND", "ALL", "FOR", "NOT", "BUT", "YOU", "YOUR", "ARE", "WAS", "HAS", "HAD", "CAN",
    "NEW", "OLD", "ONE", "TWO", "OUT", "OVER", "INTO", "FROM", "WITH", "THIS", "THAT", "THEN",
    "THAN", "WHEN", "WHAT",
];

const FILE_EXTS: [&str; 11] = [
    "jsonl", "json", "md", "rs", "py", "sh", "txt", "toml", "yaml", "yml", "lock",
];

fn strip_file_ext(tok: &str) -> &str {
    for ext in FILE_EXTS {
        let suff = format!(".{}", ext);
        if let Some(stripped) = tok.strip_suffix(&suff) {
            if stripped.len() >= 2 && !stripped.ends_with('.') {
                return stripped;
            }
        }
    }
    tok
}

fn is_hex_hash(tok: &str) -> bool {
    let t = tok.strip_prefix("0x").unwrap_or(tok);
    t.len() >= 7 && t.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_uuid(tok: &str) -> bool {
    tok.len() >= 20
        && tok.contains('-')
        && tok.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn is_timestamp(tok: &str) -> bool {
    let t = tok.strip_suffix('Z').unwrap_or(tok);
    match t.split_once('T') {
        Some((d, tm)) => {
            d.len() >= 6
                && d.chars().all(|c| c.is_ascii_digit())
                && !tm.is_empty()
                && tm.chars().all(|c| c.is_ascii_digit())
        }
        None => false,
    }
}

fn version_words(tok: &str) -> Option<String> {
    let has_v = tok.starts_with('v') || tok.starts_with('V');
    let t = tok.strip_prefix('v').or_else(|| tok.strip_prefix('V')).unwrap_or(tok);
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == '.') || !t.contains('.') {
        return None;
    }
    let parts: Vec<&str> = t.split('.').collect();
    // bare "3.5" is a decimal; versions need a v-prefix or 3+ components
    if !has_v && parts.len() < 3 {
        return None;
    }
    let mut words: Vec<String> = vec![];
    if has_v {
        words.push("vee".into());
    }
    for p in parts {
        if p.is_empty() {
            return None;
        }
        words.push(p.parse::<u64>().map(num_words).unwrap_or_else(|_| p.into()));
    }
    Some(words.join(" "))
}

fn decimal_or_int(tok: &str) -> String {
    if is_decimal(tok) {
        let parts: Vec<&str> = tok.split('.').collect();
        let whole: u64 = parts[0].parse().unwrap_or(0);
        let frac_words: Vec<String> = parts[1]
            .chars()
            .map(|c| ONES[c.to_digit(10).unwrap() as usize].to_string())
            .collect();
        format!("{} point {}", num_words(whole), frac_words.join(" "))
    } else {
        tok.parse::<u64>().map(num_words).unwrap_or_else(|_| tok.to_string())
    }
}

fn range_words(tok: &str) -> Option<String> {
    let (a, b) = tok.split_once('-')?;
    if a.is_empty() || b.is_empty() {
        return None;
    }
    // both sides numeric (int or decimal)
    let an: f64 = a.parse().ok()?;
    let bn: f64 = b.parse().ok()?;
    if an.is_nan() || bn.is_nan() {
        return None;
    }
    Some(format!("{} to {}", decimal_or_int(a), decimal_or_int(b)))
}

fn fraction_words(tok: &str) -> Option<String> {
    let (a, b) = tok.split_once('/')?;
    if !a.is_empty() && !b.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()) {
        Some(format!(
            "{} of {}",
            a.parse::<u64>().map(num_words).unwrap_or_default(),
            b.parse::<u64>().map(num_words).unwrap_or_default()
        ))
    } else {
        None
    }
}

fn time_unit_words(tok: &str) -> Option<String> {
    let lower = tok.to_lowercase();
    // longest suffixes first so "ms" wins over "s"
    let suffixes = [
        ("milliseconds", "milliseconds"),
        ("millisecond", "milliseconds"),
        ("ms", "milliseconds"),
        ("seconds", "seconds"),
        ("secs", "seconds"),
        ("sec", "seconds"),
        ("minutes", "minutes"),
        ("mins", "minutes"),
        ("min", "minutes"),
        ("hours", "hours"),
        ("hrs", "hours"),
        ("hr", "hours"),
        ("days", "days"),
        ("day", "days"),
        ("s", "seconds"),
        ("m", "minutes"),
        ("h", "hours"),
        ("d", "days"),
    ];
    for (suf, word) in suffixes {
        if let Some(num) = lower.strip_suffix(suf) {
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                let n: u64 = num.parse().ok()?;
                return Some(format!("{} {}", num_words(n), word));
            }
        }
    }
    None
}

fn spoken_token(raw: &str) -> String {
    // split leading $ and trailing %/punct
    let mut core = raw;
    let mut dollars = false;
    while let Some(c) = core.chars().next() {
        if c == '$' {
            dollars = true;
            core = &core[1..];
        } else {
            break;
        }
    }
    let mut pct = false;
    let mut trail = String::new();
    while let Some(c) = core.chars().last() {
        if c == '%' {
            pct = true;
            core = &core[..core.len() - 1];
        } else if ".,;:!?)]}\"'".contains(c) {
            trail.insert(0, c);
            core = &core[..core.len() - c.len_utf8()];
        } else {
            break;
        }
    }
    if core.is_empty() {
        return trail; // standalone punctuation survives as a pause marker
    }
    if core == "=" {
        return "equals".to_string();
    }
    if core == "+" {
        return "plus".to_string();
    }
    if core.chars().all(|c| "-–—".contains(c)) {
        return String::new(); // drop stray dashes
    }
    // URLs and emails
    if core.contains("://") || core.starts_with("www.") {
        return "a link".to_string();
    }
    if core.contains('@') && core.contains('.') {
        return core.replace('@', " at ").replace('.', " dot ");
    }
    core = strip_file_ext(core);

    let body: String;
    if let Some(d) = iso_date_words(core) {
        body = d;
    } else if let Some(v) = version_words(core) {
        body = v;
    } else if core.chars().all(|c| c.is_ascii_digit()) {
        body = core.parse::<u64>().map(num_words).unwrap_or_else(|_| core.to_string());
    } else if is_thousands(core) {
        body = core
            .replace(',', "")
            .parse::<u64>()
            .map(num_words)
            .unwrap_or_else(|_| core.to_string());
    } else if let Some(ms) = magnitude_suffix(core) {
        body = ms;
    } else if let Some(t) = time_unit_words(core) {
        body = t;
    } else if is_decimal(core) {
        body = decimal_or_int(core);
    } else if let Some(r) = range_words(core) {
        body = r;
    } else if let Some(f) = fraction_words(core) {
        body = f;
    } else if let Some(dp) = digit_prefix_unit(core) {
        body = dp;
    } else if core.contains('/') {
        // non-numeric slash: "and/or" -> "and or" (case-normalized if shouty)
        let r = core.replace('/', " ");
        body = if r.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_uppercase()) {
            r.to_lowercase()
        } else {
            r
        };
    } else if is_timestamp(core) {
        body = "a timestamp".to_string();
    } else if is_hex_hash(core) || is_uuid(core) {
        body = "a hash".to_string();
    } else if let Some((_, word)) = ACRONYM_MAP.iter().find(|(k, _)| *k == core) {
        body = word.to_string();
    } else if CAPS_WORDS.contains(&core) {
        body = core.to_lowercase();
    } else if core.chars().any(|c| c.is_ascii_digit()) && core.chars().any(|c| c.is_ascii_alphabetic())
    {
        body = mixed_words(core);
    } else if core.len() >= 2 && core.chars().all(|c| c.is_ascii_uppercase()) && core.len() <= 3 {
        body = core.chars().map(|c| letter_name(c).to_string()).collect::<Vec<_>>().join(" ");
    } else if core.len() > 3 && core.chars().all(|c| c.is_ascii_uppercase()) {
        body = core.to_lowercase();
    } else {
        body = core.to_string();
    }
    let mut body = body;
    if dollars {
        body = format!("{} dollars", body);
    }
    if pct {
        body = format!("{} percent", body);
    }
    format!("{}{}", body, trail)
}

fn is_file_ext_at(chars: &[char], i: usize) -> bool {
    // chars[i] == '.' — true if a known file extension starts here
    for ext in FILE_EXTS {
        let ext_lc = ext.to_lowercase();
        let ext_chars: Vec<char> = ext_lc.chars().collect();
        if chars.len() >= i + 1 + ext_chars.len() {
            let slice: String = chars[i + 1..i + 1 + ext_chars.len()].iter().collect();
            if slice.to_lowercase() == ext_lc {
                let after = i + 1 + ext_chars.len();
                if after >= chars.len() || !chars[after].is_ascii_alphanumeric() {
                    return true;
                }
            }
        }
    }
    false
}

/// '.' between letters becomes a space ("watch.error" -> "watch error");
/// digit-adjacent dots (decimals, versions) and file extensions are kept.
fn soften_dots(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == '.' {
            if is_file_ext_at(&chars, i) {
                out.push(c);
                continue;
            }
            let prev_alpha = i > 0 && chars[i - 1].is_ascii_alphabetic();
            let next_alpha = i + 1 < chars.len() && chars[i + 1].is_ascii_alphabetic();
            if prev_alpha && next_alpha {
                out.push(' ');
            } else {
                out.push(c);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// "3,948,248" -> true
fn is_thousands(tok: &str) -> bool {
    let parts: Vec<&str> = tok.split(',').collect();
    parts.len() > 1
        && parts[0].len() <= 3
        && parts[0].chars().all(|c| c.is_ascii_digit())
        && parts[1..].iter().all(|p| p.len() == 3 && p.chars().all(|c| c.is_ascii_digit()))
}

/// "408K" -> "four hundred eight thousand"; "2M" -> "two million"
fn magnitude_suffix(core: &str) -> Option<String> {
    if core.len() < 2 {
        return None;
    }
    let (num, last) = core.split_at(core.len() - 1);
    let word = match last {
        "K" => "thousand",
        "M" => "million",
        "B" => "billion",
        _ => return None,
    };
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(format!("{} {}", num.parse::<u64>().map(num_words).unwrap_or_default(), word))
}
/// "55pct" -> "fifty-five percent"
fn digit_prefix_unit(core: &str) -> Option<String> {
    let idx = core.find(|c: char| !c.is_ascii_digit())?;
    if idx == 0 {
        return None;
    }
    let (num, rest) = core.split_at(idx);
    let rest_up = rest.to_uppercase();
    let (_, word) = ACRONYM_MAP.iter().find(|(k, _)| *k == rest_up)?;
    let n: u64 = num.parse().ok()?;
    Some(format!("{} {}", num_words(n), word))
}

/// Status verbs are stripped from dedupe keys so "wave 47 start" and
/// "wave 47 done" collapse to one highlight.
const STATUS_VERBS: [&str; 9] = [
    "start", "started", "begin", "begun", "done", "complete", "completed", "finish", "finished",
];

fn dedupe_key(headline: &str) -> String {
    headline
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .filter(|w| !STATUS_VERBS.contains(w))
        .take(5)
        .collect::<Vec<_>>()
        .join(" ")
}
fn soften_hyphens(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if c == '-' {
            let prev_digit = i > 0 && chars[i - 1].is_ascii_digit();
            let next_digit = i + 1 < chars.len() && chars[i + 1].is_ascii_digit();
            if prev_digit && next_digit {
                out.push(c);
            } else {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Convert raw text to spoken form for the TTS model.
fn spoken(s: &str) -> String {
    let mut t = s.replace("**", "").replace("__", "").replace('`', "");
    t = t.replace('#', "");
    t = t.replace("->", " to ").replace("=>", " to ");
    t = t.replace('=', " equals ").replace('*', " star ");
    t = t.replace('(', ", ").replace(')', ", ");
    t = soften_hyphens(&t);
    t = soften_dots(&t);
    // NOTE: '/' is not replaced here — spoken_token handles digit fractions
    // ("10/20" -> "ten of twenty") and turns other slashes into spaces.
    t = t.replace('_', " ").replace('|', ", ");
    t = t.replace('~', " home ").replace('&', " and ");
    let tokens: Vec<String> = t
        .split_whitespace()
        .map(spoken_token)
        .filter(|tok| !tok.is_empty())
        .collect();
    let mut out = tokens.join(" ");
    loop {
        let next = out
            .replace("  ", " ")
            .replace(" ,", ",")
            .replace(", ,", ",")
            .replace(", .", ".")
            .replace(" .", ".")
            .replace(" :", ":")
            .replace(",:", ":")
            .replace(", :", ":")
            .replace(",,", ",")
            .replace(";,", ";");
        if next == out {
            break;
        }
        out = next;
    }
    let out = out.trim().trim_start_matches(|c| c == ',' || c == ';').trim();
    out.to_string()
}

// ---------------------------------------------------------------------------
// ledger ingest
// ---------------------------------------------------------------------------

struct Highlight {
    ts: DateTime<Utc>,
    headline: String,
    detail: String,
    score: i32,
    machine: bool,
}

fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Utc))
}

fn str_field(e: &Value, key: &str) -> String {
    e.get(key).and_then(|v| v.as_str()).unwrap_or("").trim().to_string()
}

/// Flatten a detail value to text. Objects are mostly machine-shaped; only
/// scalar-friendly shapes produce text.
fn detail_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(m)) => {
            for k in ["note", "notable", "result", "summary", "message"] {
                if let Some(Value::String(s)) = m.get(k) {
                    if !s.trim().is_empty() {
                        return s.clone();
                    }
                }
            }
            String::new()
        }
        _ => String::new(),
    }
}

fn actor_base(actor: &str) -> String {
    // strip suffixes like -coordinator, -worker, -hook and cycle ids like -c342
    let mut a = actor.to_string();
    for pat in ["-coordinator", "-worker", "-hook"] {
        if let Some(stripped) = a.strip_suffix(pat) {
            a = stripped.to_string();
        }
    }
    if let Some(idx) = a.rfind("-c") {
        if !a[idx + 2..].is_empty() && a[idx + 2..].chars().all(|c| c.is_ascii_digit()) {
            a = a[..idx].to_string();
        }
    }
    a
}

fn event_pretty(ev: &str) -> String {
    ev.replace('_', " ").replace('-', " ")
}

fn score_entry(e: &Value, headline: &str, machine: bool) -> i32 {
    let mut s = 0;
    match str_field(e, "verdict").to_lowercase().as_str() {
        "proven" | "fixed" => s += 4,
        "disproven" => s += 3,
        _ => {}
    }
    match str_field(e, "type").as_str() {
        "decision" | "incident" | "audit" => s += 3,
        "action" | "result" => s += 2,
        "check" => s += 1,
        _ => {}
    }
    let hl = headline.to_lowercase();
    for kw in ["complete", "verdict", "decision", "pivot", "ship", "fix", "launched"] {
        if hl.contains(kw) {
            s += 1;
            break;
        }
    }
    if str_field(e, "event") == "directive" {
        s += 4; // Zack's own directives always lead
    }
    if !str_field(e, "summary").is_empty() {
        s += 1;
    }
    if machine {
        s -= 2;
    }
    s
}

fn load_highlights(date: NaiveDate) -> Result<(Vec<Highlight>, usize), String> {
    let home = env::var("HOME").unwrap_or_else(|_| "/home/hatch".into());
    let ledger_dir = PathBuf::from(&home).join("ledger");
    let mut files: Vec<PathBuf> = vec![];
    let rd = fs::read_dir(&ledger_dir).map_err(|e| format!("read ledger dir: {}", e))?;
    for ent in rd.flatten() {
        let p = ent.path();
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("ledger-") && name.ends_with(".jsonl") {
                files.push(p);
            }
        }
    }
    files.sort();
    if files.is_empty() {
        return Err("no ledger-*.jsonl files found".into());
    }
    let day_start = date.and_hms_opt(0, 0, 0).unwrap().and_local_timezone(VANCOUVER).unwrap();
    let day_end = day_start + chrono::Duration::days(1);
    let start_utc = day_start.with_timezone(&Utc);
    let end_utc = day_end.with_timezone(&Utc);

    let mut total = 0usize;
    let mut raw: Vec<(Value, DateTime<Utc>)> = vec![];
    for f in &files {
        let text = fs::read_to_string(f).map_err(|e| format!("read {}: {}", f.display(), e))?;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let ts = match v.get("ts").and_then(|t| t.as_str()).and_then(parse_ts) {
                Some(t) => t,
                None => continue,
            };
            if ts >= start_utc && ts < end_utc {
                total += 1;
                raw.push((v, ts));
            }
        }
    }

    // Split into prose highlights and machine-aggregate groups.
    let mut highlights: Vec<Highlight> = vec![];
    let mut machine_groups: HashMap<String, Vec<(Value, DateTime<Utc>)>> = HashMap::new();
    for (v, ts) in raw {
        let summary = str_field(&v, "summary");
        let event = str_field(&v, "event");
        let actor = str_field(&v, "actor");
        if !summary.is_empty() {
            let detail = detail_text(v.get("detail"));
            let sc = score_entry(&v, &summary, false);
            highlights.push(Highlight { ts, headline: summary, detail, score: sc, machine: false });
        } else if !event.is_empty() {
            let dt = detail_text(v.get("detail"));
            let note = str_field(&v, "note");
            let notable = str_field(&v, "notable");
            let text = if !note.is_empty() {
                note
            } else if !notable.is_empty() {
                notable
            } else {
                dt.clone()
            };
            if text.is_empty() {
                // pure machine event: aggregate later
                let key = format!("{}|{}", actor_base(&actor), event);
                machine_groups.entry(key).or_default().push((v, ts));
            } else {
                let headline = format!("{}: {}", event_pretty(&event), text);
                let sc = score_entry(&v, &headline, true);
                highlights.push(Highlight {
                    ts,
                    headline,
                    detail: String::new(),
                    score: sc,
                    machine: true,
                });
            }
        }
        // entries with neither summary nor event: not headline material
    }

    // Aggregate machine groups with >= 4 members into one highlight.
    for (key, members) in machine_groups {
        if members.len() < 4 {
            continue;
        }
        let mut parts = key.splitn(2, '|');
        let actor_b = parts.next().unwrap_or("?");
        let event = parts.next().unwrap_or("?");
        let ts = members.iter().map(|(_, t)| *t).max().unwrap_or(start_utc);
        let headline = format!(
            "{} {} events fired today",
            num_words(members.len() as u64),
            event_pretty(event)
        );
        let detail = format!("from {}", actor_b.replace('/', " ").replace('-', " "));
        highlights.push(Highlight { ts, headline, detail, score: 1, machine: true });
    }

    // Dedupe by normalized 5-word prefix (status verbs stripped), keep best score.
    let mut best: HashMap<String, Highlight> = HashMap::new();
    for h in highlights {
        let key = dedupe_key(&h.headline);
        match best.get(&key) {
            Some(existing) if existing.score >= h.score => {}
            _ => {
                best.insert(key, h);
            }
        }
    }
    let mut highlights: Vec<Highlight> = best.into_values().collect();
    // score desc, then chronological
    highlights.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.ts.cmp(&b.ts)));
    Ok((highlights, total))
}

// ---------------------------------------------------------------------------
// dogfood track scoreboards
// ---------------------------------------------------------------------------

fn scoreboard_verdicts() -> Vec<String> {
    let home = env::var("HOME").unwrap_or_else(|_| "/home/hatch".into());
    let mut out: Vec<String> = vec![];
    for t in [
        "track-a", "track-b", "track-c", "track-d", "track-e", "track-f", "track-g", "track-h",
        "track-i", "track-j", "track-k",
    ] {
        let p = PathBuf::from(&home).join("workspace/dogfood").join(t).join("SCOREBOARD.md");
        let text = match fs::read_to_string(&p) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let mut idx_cycle: Option<usize> = None;
        let mut idx_app: Option<usize> = None;
        let mut idx_verdict: Option<usize> = None;
        let mut idx_bottle: Option<usize> = None;
        let mut last_row: Option<Vec<String>> = None;
        for line in text.lines() {
            let line = line.trim();
            if !line.starts_with('|') {
                continue;
            }
            let cells: Vec<String> = line
                .split('|')
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect();
            if cells.is_empty() {
                continue;
            }
            let lower: Vec<String> = cells.iter().map(|c| c.to_lowercase()).collect();
            if lower.iter().any(|c| c == "cycle") && idx_cycle.is_none() {
                for (i, c) in lower.iter().enumerate() {
                    if c == "cycle" {
                        idx_cycle = Some(i);
                    }
                    if c == "app" {
                        idx_app = Some(i);
                    }
                    if c == "verdict" {
                        idx_verdict = Some(i);
                    }
                    if c.contains("bottleneck") {
                        idx_bottle = Some(i);
                    }
                }
                continue;
            }
            if cells.iter().all(|c| c.chars().all(|ch| ch == '-' || ch == ':' || ch == '*')) {
                continue; // separator row
            }
            if let (Some(ic), Some(_iv)) = (idx_cycle, idx_verdict) {
                if cells.get(ic).map(|c| c.parse::<u32>().is_ok()).unwrap_or(false) {
                    last_row = Some(cells);
                }
            }
        }
        if let (Some(row), Some(ic), Some(_iv)) = (last_row, idx_cycle, idx_verdict) {
            let get = |i: Option<usize>| i.and_then(|x| row.get(x)).cloned().unwrap_or_default();
            let cycle = get(Some(ic));
            let app = get(idx_app);
            let verdict_raw = get(idx_verdict).replace("**", "").replace("__", "");
            let mut bottleneck = get(idx_bottle).replace("**", "").replace("__", "");
            // verdict cell often "DISPROVEN (reason...)" — take the head word
            let vword = verdict_raw
                .split(|c| c == '(' || c == ',')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if vword.is_empty() {
                continue;
            }
            if bottleneck.len() > 160 {
                bottleneck.truncate(160);
            }
            let mut line = format!(
                "Track {} {}: cycle {} on {} came back {}.",
                t.replace("track-", "").to_uppercase(),
                track_name(t),
                cycle,
                if app.is_empty() { "an app" } else { &app },
                vword.to_lowercase()
            );
            if !bottleneck.is_empty() && bottleneck != "—" && bottleneck != "-" {
                line.push_str(&format!(" Bottleneck: {}.", bottleneck));
            }
            out.push(line);
        }
    }
    out
}

fn track_name(t: &str) -> &'static str {
    match t {
        "track-a" => "connect-google",
        "track-b" => "connect-providers",
        "track-c" => "connect-notion-web",
        "track-d" => "connect-factory",
        "track-e" => "product-hardening",
        _ => "dogfood",
    }
}

// ---------------------------------------------------------------------------
// script builder
// ---------------------------------------------------------------------------

const OPENERS: [&str; 10] = [
    "First up,",
    "Next,",
    "Moving on,",
    "Also today,",
    "Here's a good one,",
    "And then,",
    "One more,",
    "Sticking with the theme,",
    "Overnight,",
    "Finally,",
];
const OPENERS2: [&str; 8] = [
    "And also,",
    "Plus,",
    "Wrapping the ledger,",
    "Last one,",
    "And finally,",
    "One last thing,",
    "Before we go,",
    "Also worth noting,",
];
const FRAMES: [&str; 6] = [
    "Here's the story.",
    "The short version:",
    "What happened was this.",
    "Breaking it down:",
    "So here's the deal.",
    "In plain terms:",
];
const REACTIONS: [&str; 8] = [
    "Solid.",
    "Noted.",
    "That's real progress.",
    "Good to hear.",
    "We'll take it.",
    "Receipts kept, as always.",
    "The ledger remembers.",
    "Onward.",
];

fn first_sentence(s: &str, max_words: usize) -> String {
    let mut words: Vec<&str> = vec![];
    for tok in s.split_whitespace() {
        words.push(tok);
        if (tok.ends_with('.') || tok.ends_with('!') || tok.ends_with('?')) && words.len() > 6 {
            break;
        }
        if words.len() >= max_words {
            break;
        }
    }
    words.join(" ")
}

fn tee_up(headline: &str) -> String {
    // first clause, capped at 12 words
    let mut words: Vec<&str> = vec![];
    for tok in headline.split_whitespace() {
        words.push(tok);
        if (tok.ends_with(',') || tok.ends_with(':') || tok.ends_with('.')) && words.len() >= 5 {
            break;
        }
        if words.len() >= 12 {
            break;
        }
    }
    let s = words.join(" ");
    s.trim_end_matches(|c| c == ',' || c == ':' || c == '.').to_string()
}

fn build_script(
    date: NaiveDate,
    highlights: &[Highlight],
    scoreboards: &[String],
    total_entries: usize,
) -> (String, String) {
    let weekday = date.format("%A").to_string();
    let date_spoken = format!("{}, {} {}", weekday, month_name(date.month()), ordinal(date.day()));
    let y = date.year();
    let year_words = if (2000..2100).contains(&y) {
        format!("twenty {}", under_1000((y - 2000) as u64))
            .replace("twenty zero", "twenty")
            .trim()
            .to_string()
    } else {
        num_words(y as u64)
    };
    let n = highlights.len();

    let mut lines: Vec<String> = vec![];
    let mut topics: Vec<String> = vec![];
    topics.push(format!(
        "Lucidota daily briefing for {} ({} ledger entries scanned)",
        date.format("%Y-%m-%d"),
        total_entries
    ));

    // intro
    lines.push(format!(
        "{}: Hey, welcome to the Lucidota Briefing for {}, {}. I'm {}, he's {}, and this is everything Zack's exocortex got up to in the last twenty four hours.",
        HOST_A, date_spoken, year_words, HOST_A, HOST_B
    ));
    lines.push(format!(
        "{}: We've pulled {} highlights off the ledger today{}. Let's roll.",
        HOST_B,
        num_words(n as u64),
        if scoreboards.is_empty() { "" } else { ", plus the latest dogfood scoreboard" }
    ));

    // highlights
    for (i, h) in highlights.iter().enumerate() {
        let opener = if i < OPENERS.len() {
            OPENERS[i]
        } else {
            OPENERS2[(i - OPENERS.len()) % OPENERS2.len()]
        };
        let frame = FRAMES[i % FRAMES.len()];
        let reaction = REACTIONS[i % REACTIONS.len()];
        let tee = tee_up(&h.headline);
        let headline = spoken(&h.headline);
        // detail: first sentence-ish, cut off at any embedded JSON blob
        let mut detail_raw = first_sentence(&h.detail, 60);
        if let Some(idx) = detail_raw.find("{\"") {
            detail_raw.truncate(idx);
        }
        if let Some(idx) = detail_raw.find("[{") {
            detail_raw.truncate(idx);
        }
        let mut detail_spoken = spoken(detail_raw.trim());
        if !detail_spoken.trim().is_empty() && !detail_spoken.ends_with(|c| ".!?".contains(c)) {
            detail_spoken.push('.');
        }
        let detail = if detail_spoken.trim().is_empty() {
            String::new()
        } else {
            format!(" {}", detail_spoken)
        };
        topics.push(format!("- {}", h.headline));
        if i % 2 == 0 {
            lines.push(format!("{}: {} {}", HOST_A, opener, spoken(&tee)));
            lines.push(format!("{}: {} {}{} {}", HOST_B, frame, headline, detail, reaction));
        } else {
            lines.push(format!("{}: {} {}", HOST_B, opener, spoken(&tee)));
            lines.push(format!("{}: {} {}{} {}", HOST_A, frame, headline, detail, reaction));
        }
    }

    // dogfood scoreboard segment
    if !scoreboards.is_empty() {
        let cap = scoreboards.len().min(6);
        lines.push(format!(
            "{}: Quick tour of the dogfood scoreboard — the latest recorded cycle verdicts across the tracks.",
            HOST_A
        ));
        for (i, sb) in scoreboards.iter().take(cap).enumerate() {
            let host = if i % 2 == 0 { HOST_B } else { HOST_A };
            lines.push(format!("{}: {}", host, spoken(sb)));
            topics.push(format!("- dogfood: {}", sb));
        }
        if scoreboards.len() > cap {
            lines.push(format!(
                "{}: And {} more tracks holding steady — full table's in the workspace.",
                HOST_A,
                num_words((scoreboards.len() - cap) as u64)
            ));
        }
    }

    // outro
    lines.push(format!(
        "{}: That's the briefing — {} highlights from {} ledger entries, and the receipts are all in the ledger where they belong.",
        HOST_B,
        num_words(n as u64),
        num_words(total_entries as u64)
    ));
    lines.push(format!("{}: Talk to you tomorrow, Zack. Go get 'em.", HOST_A));

    let script = lines.join("\n");
    let topics_md = topics.join("\n");
    (script, topics_md)
}

fn word_count(s: &str) -> usize {
    s.split_whitespace()
        .filter(|t| !t.ends_with(':') || t.len() > 12) // skip "Alex:"-style labels roughly
        .count()
}

// ---------------------------------------------------------------------------
// synthesis
// ---------------------------------------------------------------------------

fn run_helper(
    workdir: &PathBuf,
    script: &str,
    topics_md: &str,
    date: NaiveDate,
) -> Result<PathBuf, String> {
    let script_path = workdir.join("script.txt");
    let topics_path = workdir.join("topics.md");
    fs::write(&script_path, script).map_err(|e| format!("write script: {}", e))?;
    fs::write(&topics_path, topics_md).map_err(|e| format!("write topics: {}", e))?;

    let weekday = date.format("%A").to_string();
    let title = format!(
        "Lucidota Briefing — {}, {} {}",
        weekday,
        month_name(date.month()),
        ordinal(date.day())
    );
    let description = format!(
        "Daily exocortex briefing for {}: ledger highlights and dogfood track verdicts, hosted by {} and {}.",
        date.format("%Y-%m-%d"),
        HOST_A,
        HOST_B
    );

    let output = Command::new("podcast-helper")
        .arg("generate")
        .arg("--script")
        .arg(&script_path)
        .arg("--title")
        .arg(&title)
        .arg("--description")
        .arg(&description)
        .arg("--speaker")
        .arg(format!("{}={}", HOST_A, VOICE_A))
        .arg("--speaker")
        .arg(format!("{}={}", HOST_B, VOICE_B))
        .arg("--series-id")
        .arg(SERIES_ID)
        .arg("--cover-prompt")
        .arg("daily exocortex briefing, neon Vancouver skyline at dawn, minimalist podcast cover art")
        .arg("--topics-file")
        .arg(&topics_path)
        .output()
        .map_err(|e| format!("run podcast-helper: {}", e))?;

    if !output.status.success() {
        return Err(format!(
            "podcast-helper failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let v: Value =
        serde_json::from_str(&stdout).map_err(|e| format!("parse helper JSON: {}\n{}", e, stdout))?;
    if v.get("blocked").and_then(|b| b.as_bool()).unwrap_or(false) {
        return Err(format!(
            "generation blocked: {}",
            v.get("error").and_then(|e| e.as_str()).unwrap_or("unknown")
        ));
    }
    let path = v
        .get("path")
        .and_then(|p| p.as_str())
        .ok_or_else(|| format!("no path in helper output: {}", stdout))?;
    Ok(PathBuf::from(path))
}

fn verify_mp3(p: &PathBuf) -> Result<u64, String> {
    let meta = fs::metadata(p).map_err(|e| format!("stat {}: {}", p.display(), e))?;
    let len = meta.len();
    if len < 50_000 {
        return Err(format!("MP3 suspiciously small: {} bytes", len));
    }
    let head = fs::read(p).map_err(|e| format!("read {}: {}", p.display(), e))?;
    let ok = head.len() >= 3
        && (head[0..3] == [0x49, 0x44, 0x33] /* ID3 */ || (head[0] == 0xFF && (head[1] & 0xE0) == 0xE0));
    if !ok {
        return Err("MP3 header check failed (not ID3 / not frame sync)".into());
    }
    Ok(len)
}

// ---------------------------------------------------------------------------
// main
// ---------------------------------------------------------------------------

fn main() {
    if let Err(e) = real_main() {
        eprintln!("briefing: error: {}", e);
        std::process::exit(1);
    }
}

fn real_main() -> Result<(), String> {
    let cfg = parse_args();

    let (mut highlights, total) = load_highlights(cfg.date)?;
    if highlights.is_empty() {
        return Err(format!(
            "no headline material found in ledger for {}",
            cfg.date.format("%Y-%m-%d")
        ));
    }
    highlights.truncate(cfg.top.max(4));
    // chronological for the script
    highlights.sort_by(|a, b| a.ts.cmp(&b.ts));

    let scoreboards = scoreboard_verdicts();
    let (script, topics_md) = build_script(cfg.date, &highlights, &scoreboards, total);
    let words = word_count(&script);
    let minutes = words as f64 / WORDS_PER_MIN;

    if let Some(p) = &cfg.script_out {
        fs::write(p, &script).map_err(|e| format!("write script-out: {}", e))?;
        println!("script written to {} ({} words)", p.display(), words);
        return Ok(());
    }
    if cfg.dry_run {
        println!("{}", script);
        eprintln!(
            "--- dry run: {} words ≈ {:.1} min, {} highlights, {} ledger entries ---",
            words,
            minutes,
            highlights.len(),
            total
        );
        return Ok(());
    }

    if !(900..=2600).contains(&words) {
        eprintln!(
            "warning: script is {} words (≈{:.1} min); target 10–15 min (~1300–1950 words)",
            words, minutes
        );
    }

    let ds = cfg.date.format("%Y-%m-%d").to_string();
    let workdir = env::temp_dir().join(format!("briefing-{}", ds));
    fs::create_dir_all(&workdir).map_err(|e| format!("workdir: {}", e))?;

    let src = run_helper(&workdir, &script, &topics_md, cfg.date)?;
    let bytes = verify_mp3(&src)?;

    if let Some(parent) = cfg.out.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {}", parent.display(), e))?;
    }
    fs::copy(&src, &cfg.out).map_err(|e| format!("copy to {}: {}", cfg.out.display(), e))?;
    verify_mp3(&cfg.out)?;

    println!(
        "{{\"mp3\": \"{}\", \"src\": \"{}\", \"bytes\": {}, \"words\": {}, \"minutes\": {:.1}, \"highlights\": {}, \"ledger_entries\": {}, \"scoreboard_tracks\": {}}}",
        cfg.out.display(),
        src.display(),
        bytes,
        words,
        minutes,
        highlights.len(),
        total,
        scoreboards.len()
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn num_words_basic() {
        assert_eq!(num_words(0), "zero");
        assert_eq!(num_words(7), "seven");
        assert_eq!(num_words(42), "forty-two");
        assert_eq!(num_words(100), "one hundred");
        assert_eq!(num_words(1300), "one thousand three hundred");
        assert_eq!(num_words(2026), "two thousand twenty-six");
        assert_eq!(num_words(1_500_000), "one million five hundred thousand");
    }

    #[test]
    fn ordinals() {
        assert_eq!(ordinal(1), "twenty first");
        assert_eq!(ordinal(10), "tenth");
        assert_eq!(ordinal(23), "twenty third");
        assert_eq!(ordinal(30), "thirtieth");
    }

    #[test]
    fn iso_dates() {
        assert_eq!(
            iso_date_words("2026-10-10").unwrap(),
            "October tenth, twenty twenty-six"
        );
        assert!(iso_date_words("not-a-date").is_none());
        assert!(iso_date_words("2026-13-40").is_none());
    }

    #[test]
    fn spoken_numbers() {
        assert_eq!(spoken_token("42"), "forty-two");
        assert_eq!(spoken_token("$5"), "five dollars");
        assert_eq!(spoken_token("10%"), "ten percent");
        assert_eq!(spoken_token("3.5"), "three point five");
        assert_eq!(spoken_token("API"), "ay pee eye");
        assert_eq!(spoken("ATTACK_PASS"), "attack pass");
        assert_eq!(spoken_token("S22"), "ess twenty-two");
        assert_eq!(spoken_token("https://example.com/x"), "a link");
    }

    #[test]
    fn spoken_sanitizes() {
        let s = spoken("**Cycle** 342 COMPLETE: 10/10 ATTACK_PASS (0 kills)");
        assert!(!s.contains("**"));
        assert!(!s.contains('('));
        assert!(s.contains("ten of ten"));
        assert!(s.contains("attack pass"));
    }

    #[test]
    fn spoken_hashes_versions_units() {
        assert_eq!(spoken("sha ea63d4ae232808cd7"), "sha a hash");
        assert_eq!(spoken_token("64b31c1"), "a hash");
        assert_eq!(spoken_token("0xdeadbeef01"), "a hash");
        assert_eq!(spoken_token("v3.11.1"), "vee three eleven one");
        assert_eq!(spoken_token("v3.11"), "vee three eleven");
        assert_eq!(spoken_token("3.11"), "three point one one");
        assert_eq!(spoken_token("50s"), "fifty seconds");
        assert_eq!(spoken_token("5m"), "five minutes");
        assert_eq!(spoken_token("300ms"), "three hundred milliseconds");
        assert_eq!(spoken_token("10/20"), "ten of twenty");
        assert_eq!(spoken_token("0.2-0.4"), "zero point two to zero point four");
        assert_eq!(spoken_token("20261011T2407807Z"), "a timestamp");
        assert_eq!(spoken_token("55"), "fifty-five");
        assert_eq!(spoken_token("PCT"), "percent");
        assert_eq!(spoken_token("THE"), "the");
        assert_eq!(spoken_token("ALL"), "all");
        assert_eq!(spoken_token("STEP1"), "step one");
        assert_eq!(spoken_token("S22"), "ess twenty-two");
        assert_eq!(spoken_token("EVIDENCE.md"), "evidence");
    }

    #[test]
    fn spoken_misc_tokens() {
        assert_eq!(spoken_token("55pct"), "fifty-five percent");
        assert_eq!(spoken_token("3,948,248"), "three million nine hundred forty-eight thousand two hundred forty-eight");
        assert_eq!(spoken_token("408K"), "four hundred eight thousand");
        assert_eq!(spoken_token("2M"), "two million");
        assert_eq!(spoken("a (b) c"), "a, b, c");
        assert_eq!(spoken("x , y"), "x, y");
        assert_eq!(spoken_token("="), "equals");
        assert_eq!(spoken("watch.error log"), "watch error log");
        assert_eq!(spoken_token("PROVEN/DISPROVEN"), "proven disproven");
    }

    #[test]
    fn dedupe_strips_status_verbs() {
        assert_eq!(
            dedupe_key("geppetto wave 47 start: wreck audit task rotation"),
            dedupe_key("geppetto wave 47 done: wreck audit call failed")
        );
    }

    #[test]
    fn actor_base_strips_cycles() {
        assert_eq!(actor_base("geppetto-research-c367-coordinator"), "geppetto-research");
        assert_eq!(actor_base("lucidota"), "lucidota");
        assert_eq!(actor_base("lane:organeyes-b-04"), "lane:organeyes-b-04");
    }

    #[test]
    fn tee_up_caps_length() {
        let t = tee_up("GEPPETTO cycle 372 closed on disk, cycle 373 re-armed with extra words here");
        assert!(t.split_whitespace().count() <= 12);
    }

    #[test]
    fn script_has_two_hosts_and_structure() {
        let date = NaiveDate::from_ymd_opt(2026, 10, 10).unwrap();
        let h = Highlight {
            ts: Utc::now(),
            headline: "Test highlight one happened".into(),
            detail: "Some detail here for the test.".into(),
            score: 5,
            machine: false,
        };
        let (script, topics) = build_script(date, &[h], &[], 100);
        assert!(script.contains("Alex:"));
        assert!(script.contains("Jordan:"));
        assert!(script.contains("October tenth"));
        assert!(topics.contains("Test highlight one"));
        assert!(word_count(&script) > 50);
    }

    #[test]
    fn scoreboard_parse_handles_missing() {
        // must not panic when scoreboards are absent; may be empty on other machines
        let _ = scoreboard_verdicts();
    }
}
