//! From what was heard to what should be typed: commands, clean-up, snippets, dictionary and style. Pure functions.
use regex::{Captures, Regex};
use std::sync::LazyLock;

macro_rules! re { ($s:expr) => {{ static R: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap()); &*R }} }

#[derive(Clone)]
pub struct Rule { pub id: String, pub from: String, pub to: String }
#[derive(Default)]
pub struct Opts<'a> {
    pub lang: &'a str, pub cleanup: &'a str, pub style: &'a str, pub press_enter: bool,
    pub words: &'a [Rule], pub snippets: &'a [Rule],
    /// what was said in which language, when it was more than one
    pub parts: &'a [(String, String)],
}
#[derive(Default, Debug, PartialEq)]
pub struct Out { pub text: String, pub enter: bool, pub fixes: i64, pub used_words: Vec<String>, pub used_snippets: Vec<String> }

fn cap(s: &str) -> String { let mut c = s.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }
/// Upper-case the first letter of the text and of every sentence and line.
fn cap_sentences(s: &str) -> String {
    let (mut o, mut up) = (String::with_capacity(s.len()), true);
    let mut prev = ' ';
    for c in s.chars() {
        if up && c.is_alphanumeric() { o.extend(c.to_uppercase()); up = false; } else { o.push(c) }
        if c == '\n' || (c.is_whitespace() && matches!(prev, '.' | '!' | '?')) { up = true } else if !c.is_whitespace() && c != '"' && c != '(' && up && !c.is_alphanumeric() { up = false }
        prev = c;
    }
    o
}
fn tidy(s: &str) -> String {
    let s = re!(r"[ \t]+").replace_all(s, " ");
    let s = re!(r" +([,.;:!?])").replace_all(&s, "$1");
    let s = re!(r"([,;:])[,;:.]+").replace_all(&s, "$1");
    re!(r" *\n *").replace_all(&s, "\n").trim().to_string()
}

pub fn process(raw: &str, o: &Opts) -> Out {
    let mut out = Out::default();
    let en = o.lang == "en";
    // Every language has its own sounds of hesitation and its own spoken commands.
    let mut t = if o.parts.len() < 2 { clean(raw, o.lang, o, &mut out) } else {
        let v: Vec<String> = o.parts.iter().map(|(l, t)| { out.enter = false; clean(t, l, o, &mut out) }).filter(|t| !t.is_empty()).collect();
        v.into_iter().reduce(|a, b| if a.ends_with('\n') || b.starts_with('\n') { a + &b } else { a + " " + &b }).unwrap_or_default()
    };

    // The longest phrase goes first: "my address at work" before "my address".
    let long = |v: &[Rule]| { let mut v: Vec<Rule> = v.to_vec(); v.sort_by_key(|r| std::cmp::Reverse(r.from.chars().count())); v };
    for s in &long(o.snippets) {
        // Punctuation the recogniser put around a trigger belongs to the trigger, not to the expansion.
        let whole = Regex::new(&format!(r"(?i)^\W*{}\W*$", flexible(&s.from))).unwrap();
        if whole.is_match(&t) { t = s.to.clone(); out.used_snippets.push(s.id.clone()); return Out { text: t, ..out }; }
        let r = bounded(&s.from);
        if r.is_match(&t) { t = r.replace_all(&t, |c: &Captures| format!("{}{}{}", &c[1], s.to, &c[2])).into_owned(); out.used_snippets.push(s.id.clone()); }
    }
    for w in &long(o.words) {
        let to = if w.to.is_empty() { &w.from } else { &w.to };
        let r = bounded(&w.from);
        let mut hit = false;
        t = r.replace_all(&t, |c: &Captures| {
            let new = format!("{}{}{}", &c[1], to, &c[2]);
            hit |= new != c[0];
            new
        }).into_owned();
        if hit { out.fixes += 1; out.used_words.push(w.id.clone()); }
    }
    out.text = style(&t, o.style, en, o.words);
    out
}

fn clean(raw: &str, lang: &str, o: &Opts, out: &mut Out) -> String {
    let en = lang == "en";
    let mut t = raw.trim().to_string();

    if o.press_enter && en {
        if let Some(m) = re!(r"(?i)[\s,.]*\bpress enter[.!]?\s*$").find(&t) { t.truncate(m.start()); if !t.is_empty() && !t.ends_with(['.', '!', '?']) { t.push('.') } out.enter = true; }
    }
    if en && matches!(o.cleanup, "medium" | "high") {
        // Names and phrases the user taught Kontho are never rambling.
        const LAYOUT: [&str; 9] = ["new", "line", "newline", "paragraph", "scratch", "strike", "question", "exclamation", "mark"]; // spoken layout comes later
        let own: std::collections::HashSet<String> = o.words.iter().flat_map(|w| [&w.from, &w.to]).chain(o.snippets.iter().map(|s| &s.from)).flat_map(|x| x.split_whitespace().map(|w| w.to_lowercase())).collect();
        let r = crate::ramble::clean(&t, &|w| own.contains(w) || LAYOUT.contains(&w));
        if r != t { out.fixes += 1; t = r; }
    }
    if o.cleanup != "none" { t = if en { clean_english(&t, &mut out.fixes) } else { clean_other(&t, lang, &mut out.fixes) }; }
    t
}

fn flexible(p: &str) -> String { p.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"[\s,]+") }
/// A phrase as whole words, in any case. (`\b` is wrong for scripts whose vowel signs are marks, so test the neighbours.)
/// "Don" is not a word in "don't", but it is one in "Don's".
fn bounded(p: &str) -> Regex { Regex::new(&format!(r"(?i)(^|[^\p{{L}}\p{{M}}\p{{N}}]){}($|[^\p{{L}}\p{{M}}\p{{N}}'’]|['’](?:$|[^t]|t[\p{{L}}\p{{N}}]))", flexible(p))).unwrap() }

fn clean_english(t: &str, fixes: &mut i64) -> String {
    let mut t = t.to_string();
    let before = t.clone();
    // "... scratch that ..." takes back the sentence before it
    while let Some(m) = re!(r"(?i)[\s,.]*\b(?:scratch that|strike that|delete that last part)\b[\s,.!]*").find(&t) {
        let head = t[..m.start()].trim_end_matches([' ', ',', '.', '!', '?', '…', '-']);
        let keep = head.rfind(['.', '!', '?', '\n']).map_or(0, |i| i + 1);
        let tail = cap(&t[m.end()..]);
        t = format!("{} {}", &head[..keep], tail).trim().to_string();
    }
    t = re!(r"(?i)(^|[\s,.])(?:um+|uh+|uhm+|erm+|hmm+|mhm)\b[,.]?").replace_all(&t, "$1").into_owned();
    t = re!(r"(?i)\b(the the|a a|i i|to to|and and|of of|in in|we we|it it|my my|is is)\b").replace_all(&t, |c: &Captures| c[0].split(' ').next().unwrap().to_string()).into_owned();
    // layout and punctuation nobody would say for any other reason
    t = re!(r"(?i)[\s,]*([.!?]?)[\s,.]*\b(?:(?:start )?a new paragraph|new paragraph)\b[\s,.]*").replace_all(&t, "$1\n\n").into_owned();
    t = re!(r"(?i)[\s,]*([.!?]?)[\s,.]*\b(?:new line|newline|next line|line break|skip a line)\b[\s,.]*").replace_all(&t, "$1\n").into_owned();
    t = re!(r"(?i)[\s,.]*\bquestion mark\b[.,]?").replace_all(&t, "?").into_owned();
    t = re!(r"(?i)[\s,.]*\bexclamation (?:mark|point)\b[.,]?").replace_all(&t, "!").into_owned();
    t = marks(&t);
    t = re!(r"(?i)\bopen (?:parenthesis|bracket)\b[.,]?\s*").replace_all(&t, "(").into_owned();
    t = re!(r"(?i)[\s,.]*\bclose (?:parenthesis|bracket)\b").replace_all(&t, ")").into_owned();
    // times are heard as "3.30"
    t = re!(r"(?i)\b(1[0-2]|0?[1-9])\.([0-5]\d)( ?(?:a\.?m|p\.?m|o'clock|in the (?:morning|afternoon|evening)))").replace_all(&t, "$1:$2$3").into_owned();
    t = numbered_list(&t);
    t = cap_sentences(&tidy(&t));
    if t != before { *fixes += 1 }
    t
}

/// The same help in other languages: hesitation sounds, taking back a sentence, new lines, doubled little words.
/// Only sounds and phrases that mean nothing else in that language are listed.
struct Tongue { codes: &'static [&'static str], fillers: &'static str, undo: &'static str, line: &'static str, paragraph: &'static str, double: &'static str }
const TONGUES: &[Tongue] = &[
    Tongue { codes: &["bn"], fillers: "উম+|উম্ম+|উহ+|এহ+|আঁ+|হুম+|ইয়ে মানে|ইয়ে মানে", undo: "এটা বাদ দাও|এটা বাদ দেন|ওটা বাদ দাও|আগেরটা বাদ দাও|এটা কেটে দাও|এটা মুছে দাও", line: "নতুন লাইন|নিউ লাইন|পরের লাইন", paragraph: "নতুন প্যারাগ্রাফ|নতুন প্যারা|নিউ প্যারাগ্রাফ|নতুন অনুচ্ছেদ", double: "আমি|আমরা|তুমি|আপনি|সে|এই|ওই|আর|এবং|কিন্তু|তাহলে|যে" },
    Tongue { codes: &["hi"], fillers: "उम+|उम्म+|उह+|हम्म+|अं+", undo: "इसे हटा दो|ये हटा दो|यह हटा दो|इसे मिटा दो", line: "नई लाइन|न्यू लाइन|नयी लाइन", paragraph: "नया पैराग्राफ|न्यू पैराग्राफ|नया अनुच्छेद", double: "मैं|हम|तुम|आप|और|कि|यह|ये|लेकिन" },
    Tongue { codes: &["ur"], fillers: "ام+|اہم+|ہمم+", undo: "اسے ہٹا دو|یہ ہٹا دو", line: "نئی لائن", paragraph: "نیا پیراگراف", double: "میں|ہم|آپ|اور|کہ" },
    Tongue { codes: &["es"], fillers: "em+|ehm+|mmm+|umm+", undo: "borra eso|elimina eso|tacha eso", line: "nueva línea|línea nueva", paragraph: "nuevo párrafo|párrafo nuevo", double: "el|la|de|que|en|y|yo|un|una|los|las" },
    Tongue { codes: &["fr"], fillers: "euh+|heu+|hum+|mmm+", undo: "efface ça|effacez ça|supprime ça|annule ça", line: "nouvelle ligne|à la ligne", paragraph: "nouveau paragraphe", double: "le|la|de|que|et|je|un|une|les|des" },
    Tongue { codes: &["de"], fillers: "äh+m*|öh+m*|ähm+|hm+", undo: "streich das|streiche das|lösch das", line: "neue zeile", paragraph: "neuer absatz", double: "ich|und|ein|eine|dass|wir|es" },
    Tongue { codes: &["it"], fillers: "ehm+|mmm+|uhm+", undo: "cancella questo|cancellalo", line: "nuova riga|a capo", paragraph: "nuovo paragrafo", double: "il|la|di|che|e|io|un|una" },
    Tongue { codes: &["pt"], fillers: "hum+|ahm+|hmm+", undo: "apaga isso|apague isso|risca isso", line: "nova linha", paragraph: "novo parágrafo", double: "o|a|de|que|e|eu|um|uma|os|as" },
    Tongue { codes: &["nl"], fillers: "uhm+|euh+|ehm+|hmm+", undo: "schrap dat|verwijder dat", line: "nieuwe regel", paragraph: "nieuwe alinea", double: "de|het|een|en|ik|van" },
    Tongue { codes: &["ru"], fillers: "э+м+|эм+|хм+|э{2,}|м{2,}", undo: "зачеркни это|удали это|сотри это", line: "новая строка|с новой строки", paragraph: "новый абзац", double: "я|и|в|на|что|мы|это|не" },
    Tongue { codes: &["uk"], fillers: "е+м+|ем+|хм+|м{2,}", undo: "видали це|закресли це", line: "новий рядок|з нового рядка", paragraph: "новий абзац", double: "я|і|в|на|що|ми|це" },
    Tongue { codes: &["pl"], fillers: "e+m+|yhm+|hm+|y{2,}", undo: "skreśl to|usuń to", line: "nowa linia|nowy wiersz", paragraph: "nowy akapit", double: "ja|i|w|na|że|to|się" },
    Tongue { codes: &["tr"], fillers: "ı+h+|hım+|hmm+|ee+", undo: "bunu sil|şunu sil", line: "yeni satır", paragraph: "yeni paragraf", double: "ben|biz|ve|bir|bu" },
    Tongue { codes: &["id", "ms"], fillers: "em+|hmm+|umm+", undo: "hapus itu|padam itu", line: "baris baru", paragraph: "paragraf baru|perenggan baru", double: "saya|kami|dan|yang|itu|ini" },
    Tongue { codes: &["ar"], fillers: "ا?مم+|إ?ممم+", undo: "احذف هذا|امسح هذا", line: "سطر جديد", paragraph: "فقرة جديدة", double: "أنا|في|من|و|أن" },
];
fn clean_other(t: &str, lang: &str, fixes: &mut i64) -> String {
    let base = lang.split(['-', '_']).next().unwrap_or(lang);
    let Some(g) = TONGUES.iter().find(|g| g.codes.contains(&base)) else { return t.trim().into() };
    const END: [char; 6] = ['.', '!', '?', '।', '؟', '\n'];
    // Whole words by neighbours: `\b` does not know vowel signs.
    let find = |p: &str| Regex::new(&format!(r"(?i)(^|[^\p{{L}}\p{{M}}\p{{N}}])(?:{p})($|[^\p{{L}}\p{{M}}\p{{N}}])")).unwrap();
    let mut t = t.to_string();
    let before = t.clone();
    let undo = find(g.undo);
    while let Some(c) = undo.captures(&t) {
        let m = c.get(0).unwrap();
        let cut = |x: char| x.is_whitespace() || END.contains(&x) || matches!(x, ',' | '،' | '-');
        let head = t[..m.start()].trim_end_matches(cut);
        let keep = head.char_indices().filter(|x| END.contains(&x.1)).last().map_or(0, |(i, x)| i + x.len_utf8());
        t = format!("{} {}", &head[..keep], cap(t[m.end()..].trim_start_matches(cut))).trim().to_string();
    }
    let trim = r"[\s,،.।]*";
    let f = Regex::new(&format!(r"(?i)(^|[\s,،.।])(?:{})(?:[,،.।…]+|\s|$)", g.fillers)).unwrap();
    loop { let n = f.replace(&t, "$1 ").into_owned(); if n == t { break } t = n; }
    let d = Regex::new(&format!(r"(?i)(^|\s)({})((?:\s+\S+)?)", g.double)).unwrap();
    let mut words: Vec<&str> = t.split(' ').filter(|w| !w.is_empty()).collect();
    words.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase() && d.captures(a).is_some_and(|c| c[0].trim() == *a));
    let t = words.join(" ");
    let t = Regex::new(&format!(r"(?i){trim}(^|[\s,،.।])(?:{}){trim}($|[\s,،.।]|\b)", g.paragraph)).unwrap().replace_all(&t, "\n\n").into_owned();
    let t = Regex::new(&format!(r"(?i){trim}(^|[\s,،.।])(?:{}){trim}($|[\s,،.।]|\b)", g.line)).unwrap().replace_all(&t, "\n").into_owned();
    let t = re!(r"(^|[\s])[,،]\s*").replace_all(&t, "$1").into_owned();
    let t = cap_sentences(&re!(r" +([।؟،])").replace_all(&tidy(&t), "$1"));
    if t != before { *fixes += 1 }
    t
}

/// Fit the text to where it lands: a space where words would run together, no capital or full stop in mid-sentence.
pub fn fit(t: &str, before: &str, after: &str, en: bool) -> String {
    const SMALL: &[&str] = &["the", "a", "an", "and", "but", "or", "so", "because", "that", "this", "these", "those", "it", "it's", "its", "we", "you", "he", "she", "they", "my", "your", "our", "their", "his", "her", "to", "in", "on", "at", "for", "from", "with", "of", "by", "as",
        "is", "are", "was", "were", "be", "if", "when", "while", "then", "than", "which", "who", "what", "where", "how", "why", "not", "no", "yes", "also", "just", "maybe", "please", "let", "let's", "can", "could", "will", "would", "should", "do", "does", "did", "have", "has", "had", "after", "before", "about", "into", "until", "since", "there", "here", "some", "all", "any", "more", "very", "only", "even", "still", "now"];
    let mut t = t.to_string();
    let Some(last) = before.chars().last() else { return t };
    let end = before.trim_end().chars().last();
    if !last.is_whitespace() && !matches!(last, '(' | '[' | '{' | '"' | '“' | '‘' | '\'' | '/' | '@' | '#' | '-' | '_') && !t.starts_with([',', '.', ';', ':', '!', '?', ')', '।', '\n']) { t.insert(0, ' ') }
    let mid = last != '\n' && end.is_some_and(|c| c.is_alphanumeric() || matches!(c, ',' | ';'));
    if mid && en {
        let start = t.len() - t.trim_start().len();
        let w = t[start..].split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’').next().unwrap_or("").to_string();
        if SMALL.contains(&w.to_lowercase().replace('’', "'").as_str()) { t = format!("{}{}{}", &t[..start], w.to_lowercase(), &t[start + w.len()..]); }
    }
    // Text goes on right after the cursor on the same line: this is not the end of the sentence.
    let next = after.trim_start_matches(' ').chars().next();
    if next.is_some_and(|c| c.is_lowercase()) && t.ends_with('.') && !t.ends_with("..") { t.pop(); }
    t
}
/// What changed in a text box, reduced to the words around the change: (before, after).
pub fn difference(a: &str, b: &str) -> (String, String) {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.split_whitespace().collect(), b.split_whitespace().collect());
    let p = x.iter().zip(&y).take_while(|(a, b)| a == b).count();
    let s = x[p..].iter().rev().zip(y[p..].iter().rev()).take_while(|(a, b)| a == b).count();
    (x[p..x.len() - s].join(" "), y[p..y.len() - s].join(" "))
}

/// "Number one, milk. Number two, eggs." -> a real numbered list (only when it counts 1, 2, ...).
/// Marks said by name: "bring milk comma eggs". Talking about a mark ("remove the comma") leaves the word.
fn marks(t: &str) -> String {
    let r = re!(r"(?i)([\p{L}\p{N}'’%)]+)([\s,.;:]+)(comma|semicolon|semi-colon|colon|full stop|period|em[ -]?dash)\b([,.;:]*)(\s+[\p{L}\p{N}'’]+)?");
    const ABOUT: &[&str] = &["the", "a", "an", "this", "that", "each", "every", "no", "of", "and", "or", "add", "remove", "delete", "use", "using", "oxford", "serial", "missing", "extra", "one", "two", "with", "without", "by", "last", "first", "your", "my", "is", "called", "in", "for", "inverted", "trailing", "to", "between"];
    let mut t = t.to_string();
    let mut from = 0;
    while let Some(c) = r.captures_at(&t, from) {
        let (word, name) = (c[1].to_lowercase(), c[3].to_lowercase());
        let next = c.get(5).map_or(String::new(), |m| m.as_str().trim().to_lowercase());
        let apart = c[2].contains([',', '.', ';', ':']) || !c[4].is_empty(); // the recogniser heard a pause around it
        let sure = match name.as_str() { "colon" => apart && !["cancer", "is"].contains(&next.as_str()), "period" => c[2].contains([',', '.']), _ => true };
        let at = c.get(3).unwrap().range();
        if !sure || ABOUT.contains(&word.as_str()) || ["separated", "key", "splice", "is", "here", "there", "after", "before", "butterfly"].contains(&next.as_str()) { from = at.end; continue }
        let (mark, end) = match name.as_str() { "comma" => (",", false), "colon" => (":", false), "full stop" | "period" => (".", true), x if x.starts_with("em") => (" —", false), _ => (";", false) };
        let rest = t[c.get(4).unwrap().end()..].trim_start();
        // the recogniser may have begun a new sentence after the word: "Milk. Comma. Eggs"
        let rest = if end { cap(rest) } else if c[2].contains('.') || c[4].contains('.') { let first = rest.split(' ').next().unwrap_or(""); if first == "I" || first.starts_with("I'") || first.chars().skip(1).any(char::is_uppercase) { rest.to_string() } else { let mut x = rest.chars(); x.next().map_or(String::new(), |f| f.to_lowercase().collect::<String>() + x.as_str()) } } else { rest.to_string() };
        let head = format!("{}{mark}", &t[..c.get(1).unwrap().end()]);
        from = head.len();
        t = if rest.is_empty() { head } else { format!("{head} {rest}") };
        if from >= t.len() { break }
    }
    t
}

fn numbered_list(t: &str) -> String {
    let t = &firsts(t);
    let r = re!(r"(?i)[\s,.:;]*\bnumber (one|two|three|four|five|six|seven|eight|nine|ten|\d{1,2})\b[\s,.:;]*");
    let num = |s: &str| ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"].iter().position(|x| x.eq_ignore_ascii_case(s)).map(|i| i + 1).or(s.parse().ok()).unwrap_or(0);
    let n: Vec<usize> = r.captures_iter(t).map(|c| num(&c[1])).collect();
    if n.len() < 2 || n.iter().enumerate().any(|(i, x)| *x != i + 1) { return t.into(); }
    let mut o = String::new();
    let mut last = 0;
    for c in r.captures_iter(t) {
        let m = c.get(0).unwrap();
        let seg = &t[last..m.start()];
        if last == 0 { if !seg.trim().is_empty() { o += seg.trim(); o.push(':') } } else { o += &cap(seg.trim_end_matches('.')) }
        if !o.is_empty() { o.push('\n') }
        o += &format!("{}. ", num(&c[1]));
        last = m.end();
    }
    o + &cap(t[last..].trim_end_matches('.'))
}

/// "First, … Second, … Third, …" at the start of sentences is a list too.
fn firsts(t: &str) -> String {
    let r = re!(r"(^|[.!?:]\s+|\n)(First|Second|Third|Fourth|Fifth|Sixth|Seventh)(?:ly)?[,.:]\s+");
    let n: Vec<usize> = r.captures_iter(t).filter_map(|c| ["First", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh"].iter().position(|x| *x == &c[2])).collect();
    if n.len() < 3 || n.iter().enumerate().any(|(i, x)| i != *x) { return t.into() }
    let mut i = 0;
    r.replace_all(t, |c: &Captures| { i += 1; format!("{}number {i}: ", &c[1]) }).into_owned()
}

fn style(t: &str, style: &str, en: bool, words: &[Rule]) -> String {
    let drop_dot = |s: &str| if s.ends_with('.') && !s.ends_with("..") { s[..s.len() - 1].to_string() } else { s.strip_suffix('।').unwrap_or(s).to_string() };
    match style {
        "casual" => drop_dot(t),
        "excited" => if t.ends_with('.') && !t.ends_with("..") { drop_dot(t) + "!" } else { t.into() },
        "veryCasual" => {
            let t = drop_dot(t);
            if !en { return t; }
            re!(r"(^|[.!?]\s+|\n)(\S+)").replace_all(&t, |c: &Captures| {
                let w = &c[2];
                let bare = w.trim_matches(|c: char| !c.is_alphanumeric());
                let keep = bare == "I" || bare.starts_with("I'") || bare.chars().skip(1).any(char::is_uppercase) || words.iter().any(|r| (if r.to.is_empty() { &r.from } else { &r.to }).split(' ').any(|x| x == bare));
                format!("{}{}", &c[1], if keep { w.into() } else { w.to_lowercase() })
            }).into_owned()
        }
        _ => t.into(),
    }
}

/// Words the user corrected by hand: (heard, meant). Only names and jargon - teaching "there -> their" would do harm.
pub fn learn(old: &str, new: &str) -> Vec<(String, String)> {
    let split = |s: &str| -> Vec<String> { s.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).filter(|w| !w.is_empty()).collect() };
    let (a, b) = (split(old), split(new));
    if a.len() != b.len() { return vec![]; }
    let d: Vec<_> = a.into_iter().zip(b).filter(|(x, y)| x.to_lowercase() != y.to_lowercase()).collect();
    if d.len() > 4 { return vec![]; } // a rewrite, not a correction
    d.into_iter().filter(|(x, y)| y.chars().any(|c| c.is_uppercase() || c.is_ascii_digit()) && x.chars().count() > 2 && distance(&x.to_lowercase(), &y.to_lowercase()) * 10 <= y.chars().count().max(x.chars().count()) * 7).collect()
}
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() { let up = row[j + 1]; row[j + 1] = (diag + (x != *y) as usize).min(up + 1).min(row[j] + 1); diag = up; }
    }
    row[b.len()]
}

/// Edits by voice that need no language model. None: this one does.
pub fn simple_command(instruction: &str, t: &str) -> Option<String> {
    let i = instruction.to_lowercase();
    let has = |x: &[&str]| x.iter().any(|x| i.contains(x));
    let lines = || -> Vec<String> {
        let v: Vec<String> = t.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| re!(r"^(?:[-*•]|\d+[.)])\s+").replace(l, "").into_owned()).collect();
        if v.len() > 1 { v } else { re!(r"[^.!?]+[.!?]*").find_iter(t).map(|m| m.as_str().trim().trim_end_matches('.').to_string()).filter(|l| !l.is_empty()).collect() }
    };
    Some(if has(&["uppercase", "upper case", "all caps", "capital letters"]) { t.to_uppercase() }
    else if has(&["lowercase", "lower case"]) { t.to_lowercase() }
    else if has(&["title case"]) { t.split(' ').map(|w| cap(&w.to_lowercase())).collect::<Vec<_>>().join(" ") }
    else if has(&["sentence case"]) { cap_sentences(&t.to_lowercase()) }
    else if has(&["bullet"]) { lines().iter().map(|l| format!("- {}", cap(l))).collect::<Vec<_>>().join("\n") }
    else if has(&["numbered list", "number these", "number the"]) { lines().iter().enumerate().map(|(n, l)| format!("{}. {}", n + 1, cap(l))).collect::<Vec<_>>().join("\n") }
    else if has(&["remove line breaks", "one line", "single line", "one paragraph"]) { t.split_whitespace().collect::<Vec<_>>().join(" ") }
    else if has(&["in quotes", "quotation marks"]) { format!("“{}”", t.trim()) }
    else { return None })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(t: &str, o: Opts) -> String { process(t, &o).text }
    fn light(t: &str) -> String { run(t, Opts { lang: "en", cleanup: "light", ..Default::default() }) }
    fn rule(a: &str, b: &str) -> Rule { Rule { id: a.into(), from: a.into(), to: b.into() } }

    #[test] fn takes_back_a_sentence() {
        assert_eq!(light("Let us meet on Tuesday. Scratch that. Let us meet on Wednesday at 3.30 in the afternoon."), "Let us meet on Wednesday at 3:30 in the afternoon.");
        assert_eq!(light("Hi Sam. Meet Tuesday, scratch that, meet Friday."), "Hi Sam. Meet Friday.");
        assert_eq!(light("Scratch that."), "");
    }
    #[test] fn takes_out_rambling_when_asked() {
        let m = |t: &str| run(t, Opts { lang: "en", cleanup: "medium", ..Default::default() });
        assert_eq!(m("So I want the, uh, the, you know, the blue one, and, like, two of them."), "So I want the blue one, and two of them.");
        assert_eq!(m("I like it. New paragraph. We, we should go."), "I like it.\n\nWe should go.");
        println!("{}", m(include_str!("ramble-try.txt")));
    }
    #[test] fn drops_fillers_in_english_only() {
        assert_eq!(light("Um, so I uh think the the plan works."), "So I think the plan works.");
        assert_eq!(run("Um homem viu um cão.", Opts { lang: "pt", cleanup: "light", ..Default::default() }), "Um homem viu um cão.");
        assert_eq!(light("The umbrella is hummed about."), "The umbrella is hummed about.");
        assert_eq!(run("Um, yes.", Opts { lang: "en", cleanup: "none", ..Default::default() }), "Um, yes.");
    }
    #[test] fn every_language_is_cleaned_by_its_own_rules() {
        let parts = [("bn".to_string(), "উম তোমার কি খবর?".to_string()), ("en".into(), "Um, how is it going?".into()), ("es".into(), "Ehm, muy bien.".into())];
        let o = |press_enter, p: &[(String, String)]| process("", &Opts { lang: "bn", cleanup: "light", parts: p, press_enter, ..Default::default() });
        assert_eq!(o(false, &parts).text, "তোমার কি খবর? How is it going? Muy bien.");
        let sent = [parts[0].clone(), ("en".to_string(), "See you soon. Press enter.".to_string())];
        assert_eq!((o(true, &sent).text.as_str(), o(true, &sent).enter), ("তোমার কি খবর? See you soon.", true));
        assert!(!o(true, &[sent[1].clone(), sent[0].clone()]).enter); // only at the very end
    }
    #[test] fn bengali_and_others() {
        let l = |lang, t: &str| run(t, Opts { lang, cleanup: "light", ..Default::default() });
        assert_eq!(l("bn", "উম আমি আমি মঙ্গলবার আসব। এটা বাদ দাও। আমি বুধবার আসব।"), "আমি বুধবার আসব।");
        assert_eq!(l("bn", "প্রথম কথা। নতুন লাইন। দ্বিতীয় কথা, উহ, ঠিক আছে।"), "প্রথম কথা\nদ্বিতীয় কথা, ঠিক আছে।");
        assert_eq!(l("bn", "আমি আমরা উমর আসলাম, ধীরে ধীরে।"), "আমি আমরা উমর আসলাম, ধীরে ধীরে।"); // a name and a natural repetition stay
        assert_eq!(l("fr", "Euh, je je pense que oui, nouvelle ligne merci."), "Je pense que oui\nMerci.");
        assert_eq!(l("es", "Nos vemos el martes. Borra eso. Nos vemos el miércoles."), "Nos vemos el miércoles.");
        assert_eq!(l("de", "Ähm, wir kommen, äh, morgen."), "Wir kommen, morgen.");
        assert_eq!(l("ru", "Эм, я думаю, что да."), "Я думаю, что да.");
        for (g, t) in [("bn", "এই বইটা খুব ভালো।"), ("fr", "Il y a un problème à la maison."), ("es", "Él dijo que el emú corre."), ("sw", "Um hum, ndiyo."), ("ja", "はい、そうです。")] { assert_eq!(l(g, t), t); }
    }
    #[test] fn fits_the_surroundings() {
        assert_eq!(fit("The plan works.", "I think", "", true), " the plan works.");
        assert_eq!(fit("Sam agrees.", "I think ", "", true), "Sam agrees."); // could be a name: leave it
        assert_eq!(fit("The plan works.", "Done.", "", true), " The plan works.");
        assert_eq!(fit("Very quickly.", "He ran ", " and won", true), "very quickly");
        assert_eq!((fit("Hi.", "", "", true).as_str(), fit("Hi.", "a\n", "", true).as_str(), fit("Hi.", "(", "", true).as_str()), ("Hi.", "Hi.", "Hi."));
        assert_eq!(fit("কেমন আছো?", "তুমি", "", false), " কেমন আছো?");
    }
    #[test] fn finds_the_correction() {
        assert_eq!(difference("Hi all. I use Confo daily. Bye", "Hi all. I use Kontho daily. Bye"), ("Confo".into(), "Kontho".into()));
        assert_eq!(difference("a b", "a b c"), (String::new(), "c".into()));
        assert_eq!(difference("a a", "a"), ("a".into(), String::new()));
    }
    #[test] fn keeps_ordinary_text() {
        for s in ["Version 3.30 is out.", "He had had enough.", "The number one reason is cost.", "It's over a period of time.", "Pay $3.50 now.", "I use e.g. Rust. It works."] { assert_eq!(light(s), s); }
    }
    #[test] fn layout() {
        assert_eq!(light("Dear Sam, new line thanks for coming. New paragraph. See you soon"), "Dear Sam\nThanks for coming.\n\nSee you soon");
        assert_eq!(light("My shopping list is number 1: milk. Number 2: eggs. Number three, bread."), "My shopping list is:\n1. Milk\n2. Eggs\n3. Bread");
        assert_eq!(light("Are you coming question mark"), "Are you coming?");
        assert_eq!(light("Things to do. First, call Sam. Second, book the room. Third, send the notes."), "Things to do.:\n1. Call Sam\n2. Book the room\n3. Send the notes".replace(".:", ":"));
        assert_eq!(light("First, I called Sam. Then we ate."), "First, I called Sam. Then we ate.");
        assert_eq!(light("Hi Sam next line see you soon. Start a new paragraph. Bye"), "Hi Sam\nSee you soon.\n\nBye");
    }
    #[test] fn marks_by_name() {
        for (a, b) in [("Bring milk comma eggs comma and bread.", "Bring milk, eggs, and bread."), ("It works semicolon we ship today.", "It works; we ship today."), ("One thing, colon, be kind.", "One thing: be kind."), ("We are done full stop see you", "We are done. See you"),
            ("Milk. Comma. Eggs.", "Milk, eggs."), ("It was late em dash very late.", "It was late — very late."), ("See you at ten. Period.", "See you at ten.")] { assert_eq!(light(a), b) }
        for s in ["Remove the comma after yes.", "Use comma separated values.", "Colon cancer is treatable.", "The trial period ends today.", "It's a long period.", "Her colon was fine."] { assert_eq!(light(s), s) }
    }
    #[test] fn dictionary() {
        let w = [rule("Confo", "Kontho"), rule("GitHub", "")];
        let o = process("I push confo to github, not confounded.", &Opts { lang: "en", cleanup: "light", words: &w, ..Default::default() });
        assert_eq!((o.text.as_str(), o.used_words.len()), ("I push Kontho to GitHub, not confounded.", 2));
        let w = [rule("Don", "Dawn")];
        assert_eq!(run("Don't tell Don, or Don's friend. DON’T.", Opts { lang: "en", words: &w, ..Default::default() }), "Don't tell Dawn, or Dawn's friend. DON’T.");
        let w = [rule("কাতালান", "Catalan")];
        assert_eq!(run("এটি কাতালান, কাতালানের নয়।", Opts { lang: "bn", words: &w, ..Default::default() }), "এটি Catalan, কাতালানের নয়।");
    }
    #[test] fn snippets() {
        let s = [rule("my address", "12 Lake Road\nDhaka $1"), rule("sign off", "Best,\nT")];
        assert_eq!(run("My address.", Opts { lang: "en", cleanup: "light", snippets: &s, ..Default::default() }), "12 Lake Road\nDhaka $1");
        assert_eq!(run("Send it to my address, please.", Opts { lang: "en", cleanup: "light", snippets: &s, ..Default::default() }), "Send it to 12 Lake Road\nDhaka $1, please.");
        let s = [rule("my address", "HOME"), rule("my address at work", "OFFICE")];
        assert_eq!(run("Use my address at work, not my address.", Opts { lang: "en", snippets: &s, ..Default::default() }), "Use OFFICE, not HOME.");
    }
    #[test] fn enter() {
        let o = |t| process(t, &Opts { lang: "en", cleanup: "light", press_enter: true, ..Default::default() });
        assert_eq!((o("On my way. Press enter.").text.as_str(), o("On my way. Press enter.").enter), ("On my way.", true));
        assert!(!o("Press enter to continue the setup.").enter);
    }
    #[test] fn styles() {
        let w = [rule("Kontho", "")];
        let s = |st, t| run(t, Opts { lang: "en", cleanup: "light", style: st, words: &w, ..Default::default() });
        assert_eq!(s("casual", "See you there. Thanks."), "See you there. Thanks");
        assert_eq!(s("veryCasual", "See you there. I'm late. NASA called. Kontho works."), "see you there. I'm late. NASA called. Kontho works");
        assert_eq!(s("excited", "See you."), "See you!");
        assert_eq!(s("casual", "Well..."), "Well...");
    }
    #[test] fn learns_names_only() {
        assert_eq!(learn("I use Confo daily.", "I use Kontho daily."), vec![("Confo".to_string(), "Kontho".to_string())]);
        assert!(learn("over there now", "over their now").is_empty());
        assert!(learn("a b c", "something else entirely Different here").is_empty());
    }
    #[test] fn voice_edits() {
        assert_eq!(simple_command("Turn this into bullet points.", "milk. eggs. bread.").unwrap(), "- Milk\n- Eggs\n- Bread");
        assert_eq!(simple_command("Make it uppercase", "abc").unwrap(), "ABC");
        assert!(simple_command("Translate to French", "abc").is_none());
    }
}
