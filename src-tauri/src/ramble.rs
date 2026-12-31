//! Takes the rambling out of spoken English: "like, um, I want, I want the, you know, the blue one" -> "I want the blue one".
//! A small logistic-regression model (32 KB, trained by `train/ramble.py`) proposes which words an editor would leave out;
//! plain rules about the language can veto. Takes well under a millisecond.
use std::sync::LazyLock;

const BITS: u32 = 15;
const NONE: &str = "_";
static MODEL: LazyLock<(f32, Vec<i8>)> = LazyLock::new(|| {
    let b: &[u8] = include_bytes!("ramble.bin");
    (f32::from_le_bytes([b[0], b[1], b[2], b[3]]), b[4..].iter().map(|x| *x as i8).collect())
});
struct Sum(f32);
impl Sum {
    fn add(&mut self, parts: &[&str]) {
        let mut x = 0xcbf29ce484222325u64;
        for b in parts.iter().flat_map(|p| p.bytes()) { x = (x ^ b as u64).wrapping_mul(0x100000001b3); }
        self.0 += MODEL.1[((x ^ (x >> 32)) & ((1 << BITS) - 1)) as usize] as f32 * MODEL.0;
    }
}

/// How sure the model is that word `i` is throwaway. The features must match train/ramble.py exactly.
fn score(w: &[String], p: &[&str], i: usize) -> f32 {
    let n = w.len() as isize;
    let g = |d: isize| { let j = i as isize + d; if j >= 0 && j < n { w[j as usize].as_str() } else { NONE } };
    let q = |d: isize| { let j = i as isize + d; if j >= 0 && j < n { p[j as usize] } else { "." } };
    let mut s = Sum(0.0);
    s.add(&["b"]);
    for (k, d) in [("w=", 0), ("w-1=", -1), ("w+1=", 1), ("w-2=", -2), ("w+2=", 2)] { s.add(&[k, g(d)]) }
    s.add(&["a=", g(-1), " ", g(0)]); s.add(&["c=", g(0), " ", g(1)]);
    s.add(&["d=", g(-1), " ", g(0), " ", g(1)]); s.add(&["e=", g(0), " ", g(1), " ", g(2)]);
    s.add(&["p=", q(-1), q(0)]); s.add(&["pw=", q(-1), g(0), q(0)]);
    s.add(&["pc=", q(-1), g(0), " ", g(1), q(1)]); s.add(&["pa=", q(-2), g(-1), " ", g(0), q(0)]);
    if g(0).ends_with('-') { s.add(&["cut"]) }
    match (1..7isize).find(|k| g(0) == g(*k)) {
        Some(k) => {
            let d = k.to_string();
            s.add(&["rep", &d]); s.add(&["rep", &d, if g(1) == g(k + 1) { "x" } else { "o" }]);
            if k <= 2 { s.add(&["rw", &d, "=", g(0)]) }
        }
        None => s.add(&["norep"]),
    }
    if let Some(k) = (1..7isize).find(|k| g(0) == g(-k)) { s.add(&["was", &k.to_string()]) }
    for back in 1..4isize {
        if i as isize - back < 0 { continue }
        if let Some(k) = (back + 1..back + 5).find(|k| g(-back) == g(-back + k)) { s.add(&["in", &back.to_string(), "_", &(k - back).to_string()]) }
    }
    s.0
}

const SOUNDS: &[&str] = &["uh", "um", "uhm", "er", "erm", "ah", "eh", "hmm", "mm", "huh", "oh"];
const PHRASES: &[&[&str]] = &[&["you", "know"], &["i", "mean"], &["kind", "of"], &["sort", "of"], &["i", "don't", "know"], &["so", "yeah"], &["okay", "so"]];
const SOLO: &[&str] = &["like", "well", "so", "now", "actually", "basically", "literally", "anyway", "see", "yeah", "okay", "just"];
/// After these, "like" usually means something.
const REAL_LIKE: &[&str] = &["i", "you", "we", "they", "he", "she", "it", "who", "that", "people", "would", "i'd", "you'd", "we'd", "they'd", "he'd", "she'd", "really", "also", "might", "didn't", "don't", "doesn't", "do", "does", "did",
    "look", "looks", "looked", "looking", "sound", "sounds", "sounded", "feel", "feels", "felt", "feeling", "seem", "seems", "seemed", "something", "anything", "nothing", "everything", "stuff", "things", "thing", "someone", "somebody",
    "just", "more", "much", "exactly", "act", "acts", "smell", "smells", "taste", "tastes", "not", "kinda", "quite", "is", "was", "are", "were", "be", "been", "it's", "that's", "what's"];
/// ... except these, where it only does if a thing to like or resemble follows.
const UNSURE: &[&str] = &["doesn't", "didn't", "don't", "just", "is", "was", "are", "were", "be", "it's", "that's", "really", "do", "that", "it"];
const THINGS: &[&str] = &["it", "this", "that", "to", "them", "him", "her", "the", "a", "my", "your", "me"];

const JOIN: &[&str] = &["and", "but", "or", "so", "because", "that", "the", "a", "an", "to", "of", "is", "was", "are", "would", "will", "can", "with", "for", "in", "on", "if", "then", "my", "your"];

/// A comma before these may well be a real one: "yesterday, um, I went".
const CLAUSE: &[&str] = &["i", "i'm", "i'll", "you", "we", "he", "she", "they", "it", "it's", "there", "and", "but", "or", "so", "because", "then", "that", "which", "who", "when", "where", "while", "if", "please", "not", "let's"];

/// Which of these words to leave out.
fn pick(w: &[String], p: &[&str], limit: f32) -> Vec<bool> {
    let n = w.len();
    let g = |i: isize| if i >= 0 && (i as usize) < n { w[i as usize].as_str() } else { "" };
    let mut out = vec![false; n];
    for i in 0..n {
        let s = score(w, p, i);
        if s <= limit { continue }
        let (x, j) = (w[i].as_str(), i as isize);
        out[i] = if SOUNDS.contains(&x) { true }
        else if x == "like" {
            let real = REAL_LIKE.contains(&g(j - 1)) && !(UNSURE.contains(&g(j - 1)) && !THINGS.contains(&g(j + 1)));
            let ends = ["this", "that", "it", "them"].contains(&g(j + 1)) && !p[i + 1].is_empty();
            !real && !ends
        } else if SOLO.contains(&x) {
            let doing_well = x == "well" && (["done", "as", "known"].contains(&g(j + 1)) || ["as", "very", "pretty", "works", "work", "did", "do", "really"].contains(&g(j - 1)));
            !doing_well && s > limit + 0.5
        } else {
            PHRASES.iter().any(|ph| (0..ph.len()).any(|k| i >= k && ph.iter().enumerate().all(|(m, y)| g(j - k as isize + m as isize) == *y)))
                || x.ends_with('-')
                // a restart: this word, or the one that begins its stretch, comes again shortly after in the same sentence
                || (0..4usize).any(|k| i >= k && (i + 1..n.min(i + 6)).any(|m| m + k - i <= 6 && w[m] == w[i - k] && !w[m].is_empty() && !p[i - k..m].iter().any(|c| matches!(*c, "." | "?" | "!"))))
        };
    }
    // Phrases go whole or not at all.
    for i in 0..n {
        for ph in PHRASES {
            if i + ph.len() > n || !ph.iter().enumerate().all(|(m, y)| w[i + m] == *y) { continue }
            let d = &out[i..i + ph.len()];
            if d.contains(&true) && d.contains(&false) && !w[i + 1..n.min(i + 4)].contains(&w[i]) { out[i..i + ph.len()].fill(false) }
        }
    }
    out
}
/// Said twice in a row ("I think, I think we should"): once is enough, unless it is for emphasis ("very very", "again and again").
fn again(w: &[String], p: &[&str], cut: &mut [bool]) {
    const KEEP: &[&str] = &["that", "had", "very", "really", "so", "no", "yes", "bye", "ha", "many", "much", "far", "well", "and", "or", "by", "on", "too", "now", "never", "please", "go", "come", "hello", "knock", "day", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "zero"];
    let left: Vec<usize> = (0..w.len()).filter(|i| !cut[*i]).collect();
    let mut i = 0;
    while i < left.len() {
        let k = (1..=4).rev().find(|k| i + 2 * k <= left.len() && (0..*k).all(|m| w[left[i + m]] == w[left[i + k + m]] && !matches!(p[left[i + m]], "." | "?" | "!") && !w[left[i + m]].is_empty() && !w[left[i + m]].bytes().any(|b| b.is_ascii_digit()) && !KEEP.contains(&w[left[i + m]].as_str())));
        if let Some(k) = k { for m in 0..k { cut[left[i + m]] = true } i += k } else { i += 1 }
    }
}
fn split(t: &str) -> (Vec<&str>, Vec<String>, Vec<&'static str>) {
    let raw: Vec<&str> = t.split_whitespace().collect();
    let words = raw.iter().map(|x| x.to_lowercase().replace('’', "'").chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '\'' | '-')).collect()).collect();
    let ends = raw.iter().map(|x| match x.chars().last() { Some(',') => ",", Some('.') => ".", Some('?') => "?", Some('!') => "!", _ => "" }).collect();
    (raw, words, ends)
}

/// `keep`: words that must stay, such as names from the user's dictionary (lower case).
pub fn clean(t: &str, keep: &dyn Fn(&str) -> bool) -> String { t.split('\n').map(|l| line(l, keep)).collect::<Vec<_>>().join("\n") }
fn line(t: &str, keep: &dyn Fn(&str) -> bool) -> String {
    let (raw, words, ends) = split(t);
    if raw.len() < 2 { return t.to_string(); }
    let mut cut = pick(&words, &ends, 1.0);
    again(&words, &ends, &mut cut);
    for (i, w) in words.iter().enumerate() {
        let number = |j: usize| words.get(j).is_some_and(|w| w.bytes().any(|b| b.is_ascii_digit()));
        if w.is_empty() || keep(w) || (number(i) && (number(i + 1) || i > 0 && number(i - 1))) { cut[i] = false } // "5 5 5 1 2" is a phone number
    }
    if cut.iter().all(|c| *c) || !cut.contains(&true) { return hedges(&pauses(t)); }
    let mut o: Vec<String> = vec![];
    let (mut fresh, mut raise) = (true, false); // at the start of a sentence; its capital letter went with a word that was cut
    for i in 0..raw.len() {
        let stop = matches!(ends[i], "." | "?" | "!");
        if cut[i] {
            // The sentence still ends where it ended.
            if stop && !fresh { if let Some(l) = o.last_mut() { let k = l.trim_end_matches([',', '.', '?', '!']).len(); l.truncate(k); l.push_str(ends[i]); } fresh = true; raise = false; }
            else if fresh && raw[i].chars().next().is_some_and(char::is_uppercase) { raise = true }
            // The commas that set a filler apart go with it: "and, like, two" -> "and two".
            else if ends[i] == "," && !(i + 1 < raw.len() && cut[i + 1]) { if let Some(l) = o.last_mut() { if l.strip_suffix(',').is_some_and(|l| JOIN.contains(&l.to_lowercase().as_str()) || words.get(i + 1).is_some_and(|n| !CLAUSE.contains(&n.as_str()))) { l.pop(); } } }
            continue;
        }
        let mut x = raw[i].to_string();
        if raise { let mut c = x.chars(); x = c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()); raise = false; }
        o.push(x);
        fresh = stop;
    }
    hedges(&pauses(&o.join(" ")))
}
/// The recogniser leaves out most "um"s by itself, but not the pause after them: "and, I bought" -> "and I bought".
fn pauses(t: &str) -> String {
    static P: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)\b(and|but|or|because|so|that|the|to|of|with|for|if),\s+(i|i'm|we|you|he|she|they|it|the|a|an|this|then|my|your|our|\d+)\b").unwrap());
    P.replace_all(t, "$1 $2").into_owned()
}
/// Trailing "... or something like that", "... and that kind of thing": nothing is lost without them.
fn hedges(t: &str) -> String {
    static R: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i),?\s+(?:or something like that|and something like that|and stuff like that|or something along those lines|and (?:that|this) kind of thing|and all that kind of stuff|and whatnot|or whatever)([.?!]|$)").unwrap());
    static S: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"(?i)([.?!])\s+(?:that kind of thing|something like that|and stuff like that|and so yeah|so yeah)[.]").unwrap());
    S.replace_all(&R.replace_all(t, "$1"), "$1").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(t: &str) -> String { clean(t, &|_| false) }
    /// Every decision the Python trainer makes on the test sentences, this code makes too.
    #[test] fn same_as_the_trainer() {
        let v: Vec<(String, Vec<usize>)> = serde_json::from_str(include_str!("ramble-test.json")).unwrap();
        for (t, want) in v {
            let (_, w, p) = split(&t);
            let got: Vec<usize> = pick(&w, &p, 1.0).iter().enumerate().filter(|x| *x.1).map(|x| x.0).collect();
            assert_eq!(got, want, "{t}");
        }
    }
    #[test] fn takes_out_rambling() {
        assert_eq!(c("Like uh, uh, a cleaner like window."), "A cleaner window.");
        assert_eq!(c("It should be able to like do that. I think, I think we should go."), "It should be able to do that. I think we should go.");
        assert_eq!(c("Clean it up with rules and something like that."), "Clean it up with rules.");
        assert_eq!(c("I want the, you know, the blue one."), "I want the blue one.");
        assert_eq!(c("I went to the shop yesterday, and, I bought, like, three apples, you know."), "I went to the shop yesterday, and I bought three apples.");
    }
    #[test] fn leaves_meaning_alone() {
        for t in ["I like this song.", "Do you like it?", "It looks like rain.", "You know the answer.", "Well done.", "He said that that was fine.", "I would like to come.", "Let me know what you think.", "What kind of music do you like?", "I don't know the answer.", "Send the report to Maria by Friday, please.", "No.", "It happened again and again.", "It is very very good.", "Call 5 5 5 1 2.", "They like to say that what you like is what you like."] { assert_eq!(c(t), t); }
    }
    #[test] fn keeps_the_users_words() { assert!(clean("I met Um yesterday.", &|w| w == "um").contains("Um")); }
}
