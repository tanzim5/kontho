//! Calendars, read-only: an .ics file or the private "iCal address" Google, Outlook and others give out. No account, no sign-in.
//! Handles the recurrence rules real calendars use, and time zones by the definitions inside the file itself.
use crate::store::{e, Res};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Event { pub id: String, pub title: String, pub start: i64, pub end: i64, pub place: String, pub link: String }

type Line = (String, HashMap<String, String>, String);
fn lines(t: &str) -> Vec<Line> {
    let t = t.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", ""); // long lines are folded
    t.lines().filter_map(|l| {
        let mut quoted = false;
        let i = l.char_indices().find(|(_, c)| { if *c == '"' { quoted = !quoted } *c == ':' && !quoted })?.0;
        let mut p = l[..i].split(';');
        let name = p.next()?.to_uppercase();
        Some((name, p.filter_map(|x| x.split_once('=')).map(|(a, b)| (a.to_uppercase(), b.trim_matches('"').to_string())).collect(), l[i + 1..].to_string()))
    }).collect()
}
fn unescape(s: &str) -> String { s.replace("\\n", "\n").replace("\\N", "\n").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\") }
fn stamp(v: &str) -> Option<(NaiveDateTime, bool, bool)> { // time, UTC?, whole day?
    if v.len() == 8 { return Some((NaiveDate::parse_from_str(v, "%Y%m%d").ok()?.and_time(NaiveTime::MIN), false, true)); }
    Some((NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?, v.ends_with('Z'), false))
}
fn offset(v: &str) -> Option<i64> { let (s, d) = v.split_at_checked(1)?; let h: i64 = d.get(..2)?.parse().ok()?; let m: i64 = d.get(2..4)?.parse().ok()?; Some((h * 60 + m) * if s == "-" { -60 } else { 60 }) }
fn span(v: &str) -> Duration { // PT1H30M, P1D
    let (mut n, mut s) = (0i64, 0i64);
    for c in v.chars() { match c { '0'..='9' => n = n * 10 + c as i64 - 48, 'W' => { s += n * 604_800; n = 0 } 'D' => { s += n * 86_400; n = 0 } 'H' => { s += n * 3600; n = 0 } 'M' => { s += n * 60; n = 0 } 'S' => { s += n; n = 0 } _ => {} } }
    Duration::seconds(s)
}

#[derive(Default, Clone, Debug)]
struct Rule { freq: String, interval: i64, count: Option<usize>, until: Option<NaiveDateTime>, days: Vec<(i32, Weekday)>, month_days: Vec<i32>, months: Vec<u32>, pos: Vec<i32> }
impl Rule {
    fn parse(v: &str) -> Rule {
        let mut r = Rule { interval: 1, ..Default::default() };
        for (k, v) in v.split(';').filter_map(|x| x.split_once('=')) {
            let nums = || v.split(',').filter_map(|x| x.parse::<i32>().ok()).collect::<Vec<_>>();
            match k.to_uppercase().as_str() {
                "FREQ" => r.freq = v.to_uppercase(),
                "INTERVAL" => r.interval = v.parse().unwrap_or(1).max(1),
                "COUNT" => r.count = v.parse().ok(),
                "UNTIL" => r.until = stamp(v).map(|(t, _, day)| if day { t + Duration::days(1) - Duration::seconds(1) } else { t }),
                "BYDAY" => r.days = v.split(',').filter_map(|x| { let (n, d) = x.split_at_checked(x.len().checked_sub(2)?)?; Some((n.parse().unwrap_or(0), match d { "MO" => Weekday::Mon, "TU" => Weekday::Tue, "WE" => Weekday::Wed, "TH" => Weekday::Thu, "FR" => Weekday::Fri, "SA" => Weekday::Sat, "SU" => Weekday::Sun, _ => return None })) }).collect(),
                "BYMONTHDAY" => r.month_days = nums(),
                "BYMONTH" => r.months = nums().iter().map(|x| *x as u32).collect(),
                "BYSETPOS" => r.pos = nums(),
                _ => {}
            }
        }
        r
    }
    fn month(&self, y: i32, m: u32, start: NaiveDate) -> Vec<NaiveDate> {
        let Some(first) = NaiveDate::from_ymd_opt(y, m, 1) else { return vec![] };
        let all: Vec<NaiveDate> = first.iter_days().take_while(|d| d.month() == m).collect();
        let n = all.len() as i32;
        let mut v: Vec<NaiveDate> = if !self.days.is_empty() {
            all.iter().copied().filter(|d| self.days.iter().any(|(k, w)| d.weekday() == *w && match *k { 0 => true, k if k > 0 => (d.day0() / 7 + 1) as i32 == k, k => (n - d.day() as i32) / 7 + 1 == -k })).collect()
        } else if !self.month_days.is_empty() { all.iter().copied().filter(|d| self.month_days.iter().any(|x| d.day() as i32 == if *x < 0 { n + 1 + x } else { *x })).collect() }
        else { all.iter().copied().filter(|d| d.day() == start.day()).collect() };
        if !self.pos.is_empty() { let l = v.len() as i32; v = self.pos.iter().filter_map(|p| v.get(if *p > 0 { p - 1 } else { l + p } as usize).copied()).collect(); v.sort(); }
        v
    }
    /// Starts from `start` on, up to `to`. Bounded, so that no rule can run forever.
    fn expand(&self, start: NaiveDateTime, to: NaiveDateTime) -> Vec<NaiveDateTime> {
        let (mut out, d0, mut n) = (vec![], start.date(), 0usize);
        for i in 0..20_000i64 {
            let k = i * self.interval;
            let (first, days): (NaiveDate, Vec<NaiveDate>) = match self.freq.as_str() {
                "DAILY" => { let d = d0 + Duration::days(k); (d, if self.days.is_empty() || self.days.iter().any(|x| x.1 == d.weekday()) { vec![d] } else { vec![] }) }
                "WEEKLY" => { let w = d0 - Duration::days(d0.weekday().num_days_from_monday() as i64) + Duration::days(7 * k); (w, if self.days.is_empty() { vec![d0 + Duration::days(7 * k)] } else { w.iter_days().take(7).filter(|d| self.days.iter().any(|x| x.1 == d.weekday())).collect() }) }
                "MONTHLY" => { let m = d0.year() as i64 * 12 + d0.month0() as i64 + k; let (y, m) = ((m / 12) as i32, (m % 12) as u32 + 1); let Some(f) = NaiveDate::from_ymd_opt(y, m, 1) else { break }; (f, self.month(y, m, d0)) }
                "YEARLY" => { let y = d0.year() + k as i32; let Some(f) = NaiveDate::from_ymd_opt(y, 1, 1) else { break }; let ms = if self.months.is_empty() { vec![d0.month()] } else { self.months.clone() }; (f, ms.iter().flat_map(|m| self.month(y, *m, d0)).collect()) }
                _ => return vec![start],
            };
            if first.and_time(NaiveTime::MIN) > to { break }
            for d in days {
                if !self.months.is_empty() && !self.months.contains(&d.month()) { continue }
                let t = d.and_time(start.time());
                if t < start { continue }
                if self.until.is_some_and(|u| t > u) || self.count.is_some_and(|c| n >= c) || t > to { return out; }
                n += 1;
                out.push(t);
            }
        }
        out
    }
}

struct Zone(Vec<(NaiveDateTime, Option<Rule>, i64)>);
impl Zone {
    /// Seconds east of UTC at this local time: the latest change of clocks before it counts.
    fn at(&self, t: NaiveDateTime) -> i64 {
        self.0.iter().filter_map(|(s, r, o)| match r { None => (*s <= t).then_some((*s, *o)), Some(r) => { // only the last two years matter
            let near = NaiveDate::from_ymd_opt((t.year() - 1).max(s.year()), s.month(), 1)?.and_time(s.time());
            let from = if r.freq == "YEARLY" && near > *s && r.count.is_none() { near } else { *s };
            r.expand(from, t).last().map(|x| (*x, *o)) } }).max_by_key(|x| x.0).or_else(|| self.0.iter().map(|x| (x.0, x.2)).min_by_key(|x| x.0)).map_or(0, |x| x.1)
    }
}
#[derive(Default)]
struct Raw { p: Vec<Line> }
impl Raw {
    fn get(&self, k: &str) -> Option<&Line> { self.p.iter().find(|l| l.0 == k) }
    fn val(&self, k: &str) -> String { self.get(k).map(|l| unescape(&l.2)).unwrap_or_default() }
}

/// Everything that takes place between the two moments, soonest first.
pub fn events(ics: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Event> {
    let (mut zones, mut raws, mut stack) = (HashMap::<String, Zone>::new(), vec![], Vec::<(String, Raw)>::new());
    let mut zone: Option<(String, Zone)> = None;
    for l in lines(ics) {
        match l.0.as_str() {
            "BEGIN" => { if l.2 == "VTIMEZONE" { zone = Some((String::new(), Zone(vec![]))) } stack.push((l.2.clone(), Raw::default())) }
            "END" => if let Some((n, r)) = stack.pop() {
                match n.as_str() {
                    "VEVENT" => raws.push(r),
                    "VTIMEZONE" => if let Some((_, z)) = zone.take() { zones.insert(r.val("TZID"), z); },
                    "STANDARD" | "DAYLIGHT" => if let (Some(z), Some(s), Some(o)) = (&mut zone, r.get("DTSTART").and_then(|l| stamp(&l.2)), r.get("TZOFFSETTO").and_then(|l| offset(&l.2))) { z.1.0.push((s.0, r.get("RRULE").map(|l| Rule::parse(&l.2)), o)) },
                    _ => {}
                }
            },
            _ => if let Some(s) = stack.last_mut() { s.1.p.push(l) },
        }
    }
    let utc = |t: NaiveDateTime, is_utc: bool, tz: Option<&String>| -> DateTime<Utc> {
        if is_utc { return t.and_utc(); }
        if let Some(z) = tz.and_then(|n| zones.get(n)).filter(|z| !z.0.is_empty()) { return (t - Duration::seconds(z.at(t))).and_utc(); }
        Local.from_local_datetime(&t).earliest().map_or(t.and_utc(), |x| x.to_utc())
    };
    let time = |l: &Line| stamp(&l.2).map(|(t, z, day)| (t, z, l.1.get("TZID").cloned(), day));
    // Moved or cancelled single dates of a series replace the original date.
    let moved: Vec<(String, DateTime<Utc>)> = raws.iter().filter_map(|r| { let (t, z, tz, _) = time(r.get("RECURRENCE-ID")?)?; Some((r.val("UID"), utc(t, z, tz.as_ref()))) }).collect();
    let mut out = vec![];
    for r in &raws {
        let Some((s, z, tz, day)) = r.get("DTSTART").and_then(time) else { continue };
        if day || r.val("STATUS") == "CANCELLED" { continue } // whole-day entries are not meetings
        let begin = utc(s, z, tz.as_ref());
        let long = r.get("DTEND").and_then(time).map(|(t, z, tz, _)| utc(t, z, tz.as_ref()) - begin).or_else(|| Some(span(&r.get("DURATION")?.2))).filter(|d| *d > Duration::zero()).unwrap_or(Duration::hours(1));
        let single = r.get("RECURRENCE-ID").is_some();
        let starts: Vec<DateTime<Utc>> = match r.get("RRULE") {
            Some(l) if !single => {
                let mut rule = Rule::parse(&l.2);
                // UNTIL is in UTC while the series runs on local time: compare after converting.
                let until = rule.until.take().filter(|_| l.2.contains("UNTIL="));
                rule.expand(s, (to + Duration::days(1)).naive_utc()).into_iter().map(|t| utc(t, z, tz.as_ref())).filter(|t| until.is_none_or(|u| t.naive_utc() <= u)).collect()
            }
            _ => vec![begin],
        };
        let skip: Vec<DateTime<Utc>> = r.p.iter().filter(|l| l.0 == "EXDATE").flat_map(|l| l.2.split(',').filter_map(|v| stamp(v).map(|(t, z, _)| utc(t, z, l.1.get("TZID")))).collect::<Vec<_>>()).collect();
        let uid = r.val("UID");
        let all = format!("{} {} {}", r.val("LOCATION"), r.val("DESCRIPTION"), r.p.iter().filter(|l| l.0.contains("CONFERENCE") || l.0 == "URL" || l.0.contains("SKYPETEAMS")).map(|l| l.2.as_str()).collect::<Vec<_>>().join(" "));
        for t in starts {
            if t + long <= from || t >= to || skip.contains(&t) || (!single && moved.iter().any(|m| m.0 == uid && m.1 == t)) { continue }
            let title = r.val("SUMMARY");
            out.push(Event { id: format!("{uid}@{}", t.timestamp()), title: if title.is_empty() { "Meeting".into() } else { title }, start: t.timestamp_millis(), end: (t + long).timestamp_millis(), place: r.val("LOCATION"), link: call_link(&all) });
        }
    }
    out.sort_by_key(|x| x.start);
    out.dedup_by(|a, b| a.id == b.id);
    out
}
fn call_link(t: &str) -> String {
    t.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"')).find(|w| w.starts_with("https://") && ["zoom.us/", "meet.google.com/", "teams.microsoft.com/", "teams.live.com/", "webex.com/", "whereby.com/", "meet.jit.si/"].iter().any(|h| w.contains(h))).unwrap_or("").into()
}

/// Reads one calendar. Addresses must be https; everything else is taken as a file.
pub fn fetch(src: &str) -> Res<String> {
    let src = src.trim();
    let url = src.strip_prefix("webcal://").map(|r| format!("https://{r}")).unwrap_or(src.into());
    let t = if url.starts_with("https://") {
        use std::io::Read;
        let r = crate::fetch::agent().get(&url).call().map_err(|x| match x { ureq::Error::Status(c, _) => format!("The calendar address answered with error {c}."), _ => "The calendar could not be reached.".to_string() })?;
        let mut s = String::new();
        r.into_reader().take(30 << 20).read_to_string(&mut s).map_err(e)?;
        s
    } else if url.starts_with("http://") { return Err("Use the calendar’s https address.".into()) }
    else { std::fs::read_to_string(src).map_err(|_| "That calendar file could not be opened.".to_string())? };
    if t.contains("BEGIN:VCALENDAR") { Ok(t) } else { Err("That isn’t a calendar (.ics) address or file.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NY: &str = "BEGIN:VTIMEZONE\r\nTZID:Eastern Standard Time\r\nBEGIN:STANDARD\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:-0400\r\nTZOFFSETTO:-0500\r\nRRULE:FREQ=YEARLY;BYDAY=1SU;BYMONTH=11\r\nEND:STANDARD\r\nBEGIN:DAYLIGHT\r\nDTSTART:16010101T020000\r\nTZOFFSETFROM:-0500\r\nTZOFFSETTO:-0400\r\nRRULE:FREQ=YEARLY;BYDAY=2SU;BYMONTH=3\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n";
    fn run(ev: &str, a: &str, b: &str) -> Vec<(String, String)> {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap().and_time(NaiveTime::MIN).and_utc();
        events(&format!("BEGIN:VCALENDAR\r\n{NY}{ev}END:VCALENDAR\r\n"), d(a), d(b)).into_iter().map(|x| (x.title, Utc.timestamp_millis_opt(x.start).unwrap().format("%m-%d %H:%M").to_string())).collect()
    }
    fn at(v: &[(String, String)]) -> Vec<&str> { v.iter().map(|x| x.1.as_str()).collect() }
    #[test] fn weekly_across_the_clock_change_with_exceptions() {
        // 9:00 in New York is 14:00 UTC in winter and 13:00 in summer; clocks changed on 8 March 2026
        let e = "BEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Team\\, weekly\r\nDTSTART;TZID=Eastern Standard Time:20260105T090000\r\nDTEND;TZID=Eastern Standard Time:20260105T093000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TH;UNTIL=20260320T000000Z\r\nEXDATE;TZID=Eastern Standard Time:20260305T090000\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Team moved\r\nRECURRENCE-ID;TZID=Eastern Standard Time:20260309T090000\r\nDTSTART;TZID=Eastern Standard Time:20260310T110000\r\nDURATION:PT45M\r\nEND:VEVENT\r\n";
        let v = run(e, "2026-03-01", "2026-04-01");
        assert_eq!(at(&v), ["03-02 14:00", "03-10 15:00", "03-12 13:00", "03-16 13:00", "03-19 13:00"]);
        assert_eq!((v[0].0.as_str(), v[1].0.as_str()), ("Team, weekly", "Team moved"));
    }
    #[test] fn other_rules() {
        let e = |r: &str| format!("BEGIN:VEVENT\r\nUID:b\r\nSUMMARY:x\r\nDTSTART:20260131T100000Z\r\nRRULE:{r}\r\nEND:VEVENT\r\n");
        assert_eq!(at(&run(&e("FREQ=MONTHLY;BYDAY=-1FR"), "2026-02-01", "2026-05-01")), ["02-27 10:00", "03-27 10:00", "04-24 10:00"]);
        assert_eq!(at(&run(&e("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=1"), "2026-02-01", "2026-04-02")), ["02-02 10:00", "03-02 10:00", "04-01 10:00"]);
        assert_eq!(at(&run(&e("FREQ=DAILY;INTERVAL=3;COUNT=3"), "2026-01-01", "2027-01-01")), ["01-31 10:00", "02-03 10:00", "02-06 10:00"]);
        assert_eq!(at(&run(&e("FREQ=WEEKLY;INTERVAL=2"), "2026-02-10", "2026-03-01")), ["02-14 10:00", "02-28 10:00"]);
        assert_eq!(at(&run(&e("FREQ=MONTHLY"), "2026-02-01", "2026-06-01")), ["03-31 10:00", "05-31 10:00"]); // months without a 31st are skipped
    }
    #[test] fn whole_days_cancelled_and_links() {
        let v = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:1\nDTSTART;VALUE=DATE:20260110\nSUMMARY:Holiday\nEND:VEVENT\nBEGIN:VEVENT\nUID:2\nSTATUS:CANCELLED\nDTSTART:20260110T100000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:3\nDTSTART:20260110T110000Z\nDESCRIPTION:Join: https://meet.google.com/abc-\n defg-hij\\nBye\nEND:VEVENT\nEND:VCALENDAR";
        let d = |x| Utc.with_ymd_and_hms(2026, 1, x, 0, 0, 0).unwrap();
        let r = events(v, d(10), d(11));
        assert_eq!((r.len(), r[0].link.as_str(), r[0].title.as_str()), (1, "https://meet.google.com/abc-defg-hij", "Meeting"));
        assert!(events("BEGIN:VEVENT\nDTSTART:x\nRRULE:FREQ=\nEND:VEVENT\nEND:X", d(1), d(2)).is_empty());
    }
}
