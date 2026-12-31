//! Clipboard history: everything copied, searchable, in its own local database. The idea comes from Ditto; the code is Kontho's.
use crate::store::{e, now, Res, Settings};
use crate::win::{self, Format};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

const SCHEMA: &str = "
PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON; PRAGMA auto_vacuum=INCREMENTAL;
CREATE TABLE IF NOT EXISTS clips(id INTEGER PRIMARY KEY, hash TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, text TEXT NOT NULL, name TEXT NOT NULL DEFAULT '', app TEXT NOT NULL DEFAULT '',
  ts INTEGER NOT NULL, uses INTEGER NOT NULL DEFAULT 0, pinned INTEGER NOT NULL DEFAULT 0, grp TEXT NOT NULL DEFAULT '', size INTEGER NOT NULL DEFAULT 0, w INTEGER, h INTEGER);
CREATE INDEX IF NOT EXISTS clips_order ON clips(pinned DESC, ts DESC);
CREATE TABLE IF NOT EXISTS data(clip INTEGER NOT NULL REFERENCES clips(id) ON DELETE CASCADE, fmt TEXT NOT NULL, bytes BLOB NOT NULL, PRIMARY KEY(clip,fmt)) WITHOUT ROWID;
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(text, name, content='clips', content_rowid='id', tokenize='trigram');
CREATE TRIGGER IF NOT EXISTS clips_in AFTER INSERT ON clips BEGIN INSERT INTO search(rowid,text,name) VALUES(new.id,new.text,new.name); END;
CREATE TRIGGER IF NOT EXISTS clips_out AFTER DELETE ON clips BEGIN INSERT INTO search(search,rowid,text,name) VALUES('delete',old.id,old.text,old.name); END;
CREATE TRIGGER IF NOT EXISTS clips_edit AFTER UPDATE OF text,name ON clips BEGIN INSERT INTO search(search,rowid,text,name) VALUES('delete',old.id,old.text,old.name); INSERT INTO search(rowid,text,name) VALUES(new.id,new.text,new.name); END;
";
const MAX_TEXT: usize = 4 << 20;
const MAX_PIXELS: usize = 50_000_000;

/// One thing that was copied, in every form worth keeping.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Copied { pub kind: &'static str, pub text: String, pub html: Option<Vec<u8>>, pub rtf: Option<Vec<u8>>, pub png: Option<Vec<u8>>, pub size: (u32, u32) }

pub struct Clips { db: Mutex<Connection> }

fn kind_of(t: &str) -> &'static str {
    let t = t.trim();
    if t.len() < 2000 && !t.contains(char::is_whitespace) && (t.starts_with("http://") || t.starts_with("https://")) { "link" }
    else if t.len() <= 9 && t.starts_with('#') && matches!(t.len(), 4 | 7 | 9) && t[1..].bytes().all(|b| b.is_ascii_hexdigit()) { "colour" }
    else { "text" }
}

impl Clips {
    pub fn open(dir: &Path) -> Res<Clips> {
        let db = Connection::open(dir.join("clipboard.db")).map_err(e)?;
        db.execute_batch(SCHEMA).map_err(e)?;
        Ok(Clips { db: Mutex::new(db) })
    }
    /// Copying the same thing again moves it to the top instead of adding it twice.
    pub fn add(&self, c: &Copied, app: &str) -> Res<Option<i64>> {
        if c.png.is_none() && c.text.trim().is_empty() || c.text.len() > MAX_TEXT { return Ok(None); }
        let mut h = Sha256::new();
        h.update(if c.png.is_some() { "image" } else if c.kind == "files" { "files" } else { "text" });
        h.update(c.png.as_deref().unwrap_or(c.text.as_bytes()));
        let hash: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let mut db = self.db.lock();
        let t = db.transaction().map_err(e)?;
        if let Some(id) = t.query_row("SELECT id FROM clips WHERE hash=?1", [&hash], |r| r.get::<_, i64>(0)).optional().map_err(e)? {
            t.execute("UPDATE clips SET ts=?2, app=?3 WHERE id=?1", params![id, now(), app]).map_err(e)?;
            t.commit().map_err(e)?;
            return Ok(Some(id));
        }
        let size = c.text.len() + [&c.html, &c.rtf, &c.png].iter().filter_map(|x| x.as_ref()).map(Vec::len).sum::<usize>();
        let kind = if c.kind.is_empty() { kind_of(&c.text) } else { c.kind };
        t.execute("INSERT INTO clips(hash,kind,text,app,ts,size,w,h) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)", params![hash, kind, c.text, app, now(), size as i64, c.size.0, c.size.1]).map_err(e)?;
        let id = t.last_insert_rowid();
        let thumb = c.png.as_deref().and_then(|p| thumbnail(p, 360, 200));
        for (f, d) in [("html", &c.html), ("rtf", &c.rtf), ("png", &c.png), ("thumb", &thumb)] { if let Some(d) = d { t.execute("INSERT INTO data VALUES(?1,?2,?3)", params![id, f, d]).map_err(e)?; } }
        t.commit().map_err(e)?;
        Ok(Some(id))
    }
    /// Newest first, pinned ones above. `grp` limits to a group, `kind` to a type; "pinned" is a type too.
    pub fn list(&self, q: &str, kind: &str, grp: &str, offset: i64, limit: i64) -> Res<Vec<Value>> {
        let (q, mut w, mut p) = (q.trim(), vec!["1=1".to_string()], Vec::<String>::new());
        let words: Vec<&str> = q.split_whitespace().collect();
        if !words.is_empty() {
            // The index finds any run of three characters or more; shorter words are compared directly.
            let long: Vec<String> = words.iter().filter(|x| x.chars().count() >= 3).map(|x| format!("\"{}\"", x.replace('"', "\"\""))).collect();
            if !long.is_empty() { p.push(long.join(" ")); w.push(format!("c.id IN (SELECT rowid FROM search WHERE search MATCH ?{})", p.len())); }
            for x in words.iter().filter(|x| x.chars().count() < 3) { p.push(format!("%{}%", x.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))); w.push(format!("(c.text LIKE ?{0} ESCAPE '\\' OR c.name LIKE ?{0} ESCAPE '\\')", p.len())); }
        }
        match kind { "" | "all" => {} "pinned" => w.push("c.pinned=1".into()), k => { p.push(k.into()); w.push(format!("c.kind=?{}", p.len())) } }
        if !grp.is_empty() { p.push(grp.into()); w.push(format!("c.grp=?{}", p.len())) }
        let db = self.db.lock();
        let mut st = db.prepare_cached(&format!("SELECT c.id,c.kind,substr(c.text,1,900),c.name,c.app,c.ts,c.uses,c.pinned,c.grp,c.size,c.w,c.h,length(c.text),EXISTS(SELECT 1 FROM data d WHERE d.clip=c.id AND d.fmt IN('html','rtf')) FROM clips c WHERE {} ORDER BY c.pinned DESC, c.ts DESC LIMIT {limit} OFFSET {offset}", w.join(" AND "))).map_err(e)?;
        let v = st.query_map(rusqlite::params_from_iter(p), |r| Ok(json!({"id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "text": r.get::<_, String>(2)?, "name": r.get::<_, String>(3)?, "app": r.get::<_, String>(4)?, "ts": r.get::<_, i64>(5)?, "uses": r.get::<_, i64>(6)?,
            "pinned": r.get::<_, bool>(7)?, "grp": r.get::<_, String>(8)?, "size": r.get::<_, i64>(9)?, "w": r.get::<_, Option<i64>>(10)?, "h": r.get::<_, Option<i64>>(11)?, "length": r.get::<_, i64>(12)?, "rich": r.get::<_, bool>(13)?}))).map_err(e)?.collect::<Result<Vec<_>, _>>().map_err(e)?;
        Ok(v)
    }
    pub fn stats(&self) -> Res<Value> {
        let db = self.db.lock();
        let (n, size): (i64, i64) = db.query_row("SELECT COUNT(*), COALESCE(SUM(size),0) FROM clips", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(e)?;
        let mut st = db.prepare("SELECT grp, COUNT(*) FROM clips WHERE grp<>'' GROUP BY grp ORDER BY grp").map_err(e)?;
        let g = st.query_map([], |r| Ok(json!({"name": r.get::<_, String>(0)?, "count": r.get::<_, i64>(1)?}))).map_err(e)?.collect::<Result<Vec<_>, _>>().map_err(e)?;
        Ok(json!({"count": n, "size": size, "groups": g}))
    }
    pub fn text(&self, id: i64) -> Res<String> { self.db.lock().query_row("SELECT text FROM clips WHERE id=?1", [id], |r| r.get(0)).map_err(|_| "That clip no longer exists.".into()) }
    pub fn data(&self, id: i64, fmt: &str) -> Option<Vec<u8>> { self.db.lock().query_row("SELECT bytes FROM data WHERE clip=?1 AND fmt=?2", params![id, fmt], |r| r.get(0)).optional().ok().flatten() }
    fn kind(&self, id: i64) -> Res<String> { self.db.lock().query_row("SELECT kind FROM clips WHERE id=?1", [id], |r| r.get(0)).map_err(|_| "That clip no longer exists.".into()) }
    fn run(&self, sql: &str, p: impl rusqlite::Params) -> Res<usize> { self.db.lock().execute(sql, p).map_err(e) }
    pub fn pin(&self, id: i64, on: bool) -> Res<()> { self.run("UPDATE clips SET pinned=?2 WHERE id=?1", params![id, on]).map(|_| ()) }
    pub fn organise(&self, id: i64, name: &str, grp: &str) -> Res<()> { self.run("UPDATE clips SET name=?2, grp=?3 WHERE id=?1", params![id, name.trim(), grp.trim()]).map(|_| ()) }
    /// Editing makes it a plain-text clip: the formatted versions no longer match.
    pub fn edit(&self, id: i64, text: &str) -> Res<()> {
        if self.kind(id)? == "image" { return Err("Pictures can’t be edited here.".into()); }
        if text.trim().is_empty() { return Err("A clip needs some text.".into()); }
        let hash: String = Sha256::new_with_prefix("text").chain_update(text).finalize().iter().map(|b| format!("{b:02x}")).collect();
        self.run("DELETE FROM clips WHERE hash=?1 AND id<>?2", params![hash, id])?;
        self.run("UPDATE clips SET text=?2, hash=?3, kind=?4, size=length(CAST(?2 AS BLOB)) WHERE id=?1", params![id, text, hash, kind_of(text)])?;
        self.run("DELETE FROM data WHERE clip=?1", [id]).map(|_| ())
    }
    pub fn used(&self, id: i64) { let _ = self.run("UPDATE clips SET uses=uses+1, ts=?2 WHERE id=?1", params![id, now()]); }
    pub fn delete(&self, id: i64) -> Res<()> { self.run("DELETE FROM clips WHERE id=?1", [id]).map(|_| ()) }
    /// Everything except what the user chose to keep by pinning it or putting it in a group.
    pub fn clear(&self, all: bool) -> Res<usize> { let n = self.run(if all { "DELETE FROM clips" } else { "DELETE FROM clips WHERE pinned=0 AND grp=''" }, [])?; self.shrink(); Ok(n) }
    fn shrink(&self) { let _ = self.db.lock().execute_batch("PRAGMA incremental_vacuum; PRAGMA wal_checkpoint(TRUNCATE);"); }
    pub fn prune(&self, s: &Settings) -> Res<usize> {
        let mut n = 0;
        if s.clip_days > 0 { n += self.run("DELETE FROM clips WHERE pinned=0 AND grp='' AND ts<?1", [now() - s.clip_days as i64 * 86_400_000])?; }
        if s.clip_limit > 0 { n += self.run("DELETE FROM clips WHERE pinned=0 AND grp='' AND id NOT IN (SELECT id FROM clips WHERE pinned=0 AND grp='' ORDER BY ts DESC LIMIT ?1)", [s.clip_limit as i64])?; }
        if n > 50 { self.shrink() }
        Ok(n)
    }

    /// The clips as clipboard formats. Several become one text, a line each. `how`: "" as copied, or a change of the text.
    pub fn formats(&self, ids: &[i64], how: &str) -> Res<Vec<(Format, Vec<u8>)>> {
        if let ([id], "") = (ids, how) {
            let (id, kind, text) = (*id, self.kind(*id)?, self.text(*id)?);
            if kind == "image" {
                let png = self.data(id, "png").ok_or("The picture is missing.")?;
                let dib = png_to_dib(&png).ok_or("The picture is damaged.")?;
                return Ok(vec![(Format::Named("PNG"), png), (Format::Id(8), dib)]);
            }
            if kind == "files" { return Ok(vec![(Format::Id(15), win::file_list(text.lines()))]); }
            let mut v = vec![(Format::Id(13), win::utf16(&text))];
            if let Some(d) = self.data(id, "html") { v.push((Format::Named("HTML Format"), d)) }
            if let Some(d) = self.data(id, "rtf") { v.push((Format::Named("Rich Text Format"), d)) }
            return Ok(v);
        }
        let mut t = vec![];
        for id in ids { let x = self.text(*id)?; if !x.is_empty() { t.push(x) } }
        if t.is_empty() { return Err("There is no text in this.".into()); }
        Ok(vec![(Format::Id(13), win::utf16(&change(&t.join("\n"), how)))])
    }
}

/// The special pastes: the same text, dressed differently.
pub fn change(t: &str, how: &str) -> String {
    match how {
        "upper" => t.to_uppercase(),
        "lower" => t.to_lowercase(),
        "title" | "sentence" => crate::text::simple_command(&format!("{how} case"), t).unwrap_or_default(),
        "trim" => t.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"),
        "oneLine" => t.split_whitespace().collect::<Vec<_>>().join(" "),
        "slug" => t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-"),
        _ => t.into(),
    }
}

// ---- pictures
pub struct Pic { pub w: usize, pub h: usize, pub rgba: Vec<u8> }
pub fn png_encode(p: &Pic) -> Option<Vec<u8>> {
    let mut o = vec![];
    let mut enc = png::Encoder::new(&mut o, p.w as u32, p.h as u32);
    let opaque = p.rgba.chunks_exact(4).all(|c| c[3] == 255);
    enc.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut w = enc.write_header().ok()?;
    if opaque { w.write_image_data(&p.rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<u8>>()).ok()? } else { w.write_image_data(&p.rgba).ok()? }
    drop(w);
    Some(o)
}
pub fn png_decode(b: &[u8]) -> Option<Pic> {
    let mut d = png::Decoder::new(std::io::Cursor::new(b));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info().ok()?;
    let (w, h) = (r.info().width as usize, r.info().height as usize);
    if w * h > MAX_PIXELS { return None; }
    let mut buf = vec![0; r.output_buffer_size()?];
    let i = r.next_frame(&mut buf).ok()?;
    let rgba = match i.color_type { png::ColorType::Rgba => buf, png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(), _ => return None };
    Some(Pic { w, h, rgba })
}
/// Average over the source pixels, so that small text stays a soft grey and not noise.
pub fn shrink(p: &Pic, mw: usize, mh: usize) -> Pic {
    let k = (mw as f64 / p.w as f64).min(mh as f64 / p.h as f64).min(1.0);
    let (w, h) = (((p.w as f64 * k) as usize).max(1), ((p.h as f64 * k) as usize).max(1));
    let mut o = Vec::with_capacity(w * h * 4);
    for y in 0..h { for x in 0..w {
        let (x0, x1, y0, y1) = (x * p.w / w, ((x + 1) * p.w / w).max(x * p.w / w + 1), y * p.h / h, ((y + 1) * p.h / h).max(y * p.h / h + 1));
        let (mut s, mut n) = ([0u64; 4], 0);
        // at most 4 x 4 samples a pixel: enough for a preview, quick for a 4K screenshot
        for sy in (y0..y1).step_by(((y1 - y0) / 4).max(1)) { for sx in (x0..x1).step_by(((x1 - x0) / 4).max(1)) { let i = (sy * p.w + sx) * 4; for c in 0..4 { s[c] += p.rgba[i + c] as u64 } n += 1; } }
        o.extend(s.map(|v| (v / n) as u8));
    } }
    Pic { w, h, rgba: o }
}
fn thumbnail(b: &[u8], w: usize, h: usize) -> Option<Vec<u8>> { png_encode(&shrink(&png_decode(b)?, w, h)) }

/// A Windows bitmap without its file header (CF_DIB): 24 or 32 bits a pixel, which is what apps really put there.
pub fn dib_to_pic(b: &[u8]) -> Option<Pic> {
    let u32at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let (head, w, h) = (u32at(0)? as usize, u32at(4)? as i32, u32at(8)? as i32);
    let (bits, comp) = (u16::from_le_bytes(b.get(14..16)?.try_into().ok()?) as usize, u32at(16)?);
    if head < 40 || w <= 0 || h == 0 || !matches!(bits, 24 | 32) || !matches!(comp, 0 | 3) { return None; }
    let (uw, uh) = (w as usize, h.unsigned_abs() as usize);
    if uw.checked_mul(uh)? > MAX_PIXELS { return None; }
    if comp == 3 && (u32at(40)?, u32at(44)?, u32at(48)?) != (0xFF0000, 0xFF00, 0xFF) { return None; } // unusual channel order
    let start = head + if comp == 3 && head == 40 { 12 } else { 0 } + u32at(32)? as usize * 4;
    let stride = (uw * bits).div_ceil(32) * 4;
    let px = b.get(start..start.checked_add(stride.checked_mul(uh)?)?)?;
    let mut rgba = Vec::with_capacity(uw * uh * 4);
    for y in 0..uh {
        let row = &px[if h > 0 { uh - 1 - y } else { y } * stride..][..stride];
        for c in row[..uw * bits / 8].chunks_exact(bits / 8) { rgba.extend([c[2], c[1], c[0], if bits == 32 { c[3] } else { 255 }]) }
    }
    if bits == 32 && rgba.chunks_exact(4).all(|c| c[3] == 0) { rgba.chunks_exact_mut(4).for_each(|c| c[3] = 255) } // most apps leave the fourth byte empty
    Some(Pic { w: uw, h: uh, rgba })
}
pub fn png_to_dib(b: &[u8]) -> Option<Vec<u8>> {
    let p = png_decode(b)?;
    let mut o = Vec::with_capacity(40 + p.rgba.len());
    for v in [40, p.w as u32, p.h as u32, 1 | 32 << 16, 0, p.rgba.len() as u32, 0, 0, 0, 0] { o.extend(v.to_le_bytes()) }
    for y in (0..p.h).rev() { for c in p.rgba[y * p.w * 4..][..p.w * 4].chunks_exact(4) { o.extend([c[2], c[1], c[0], c[3]]) } }
    Some(o)
}

/// What is on the clipboard now, unless it asks not to be kept. Password managers and private windows do ask.
pub fn read(images: bool) -> Option<Copied> {
    let f = win::read_formats(images)?;
    let get = |x: Format| f.iter().find(|(k, _)| *k == x).map(|(_, d)| d);
    let clean = |d: &Vec<u8>| { let n = d.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1); d[..n].to_vec() };
    if let Some(d) = get(Format::Id(15)) { let t = win::parse_file_list(d); if !t.is_empty() { return Some(Copied { kind: "files", text: t.join("\n"), ..Default::default() }); } }
    if let Some(d) = get(Format::Id(13)) {
        let text = win::from_utf16(d);
        // Spreadsheets add a picture of the cells; the text is what was meant.
        if !text.trim().is_empty() { return Some(Copied { text, html: get(Format::Named("HTML Format")).map(clean).filter(|d| d.len() < MAX_TEXT), rtf: get(Format::Named("Rich Text Format")).map(clean).filter(|d| d.len() < MAX_TEXT), ..Default::default() }); }
    }
    if !images { return None; }
    let (png, p) = match get(Format::Named("PNG")).and_then(|d| Some((d.clone(), png_decode(d)?))) { Some(x) => x, None => { let p = dib_to_pic(get(Format::Id(8))?)?; (png_encode(&p)?, p) } };
    Some(Copied { kind: "image", png: Some(png), size: (p.w as u32, p.h as u32), ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> (Clips, std::path::PathBuf) { let d = std::env::temp_dir().join(crate::store::new_id()); std::fs::create_dir_all(&d).unwrap(); (Clips::open(&d).unwrap(), d) }
    fn t(s: &str) -> Copied { Copied { text: s.into(), ..Default::default() } }
    fn texts(c: &Clips, q: &str, k: &str, g: &str) -> Vec<String> { c.list(q, k, g, 0, 50).unwrap().iter().map(|x| x["text"].as_str().unwrap().to_string()).collect() }
    fn pause() { std::thread::sleep(std::time::Duration::from_millis(3)) }
    pub fn picture() -> Pic { Pic { w: 5, h: 3, rgba: (0..60).map(|i| if i % 4 == 3 { 255 } else { (i * 4) as u8 }).collect() } }

    #[test] fn history_search_pins_and_limits() {
        let (c, d) = db();
        for x in ["hello world", "https://example.com/a?b=1", "#ff8800", "আমার সোনার বাংলা", "100% of_it"] { c.add(&t(x), "a.exe").unwrap(); pause(); }
        c.add(&t("hello world"), "b.exe").unwrap();
        assert_eq!(texts(&c, "", "", "")[..2], ["hello world", "100% of_it"]); // copied again: on top, once
        assert_eq!(c.stats().unwrap()["count"], 5);
        assert_eq!(texts(&c, "LO WOR", "", ""), ["hello world"]);
        assert_eq!(texts(&c, "সোনার", "", ""), ["আমার সোনার বাংলা"]);
        assert_eq!(texts(&c, "0%", "", ""), ["100% of_it"]);
        assert_eq!(texts(&c, "\" OR 1", "", ""), Vec::<String>::new()); // search words are never syntax
        assert_eq!((texts(&c, "", "link", "").len(), texts(&c, "", "colour", "").len()), (1, 1));
        assert!(c.add(&t("  \n "), "").unwrap().is_none());
        let id = c.list("সোনার", "", "", 0, 1).unwrap()[0]["id"].as_i64().unwrap();
        c.pin(id, true).unwrap(); c.organise(id, "Anthem", "Songs").unwrap();
        assert_eq!((texts(&c, "", "", "")[0].as_str(), texts(&c, "anthem", "", "Songs").len()), ("আমার সোনার বাংলা", 1));
        c.edit(id, "new words").unwrap();
        assert_eq!((texts(&c, "new words", "", "").len(), texts(&c, "সোনার", "", "").len()), (1, 0));
        c.prune(&Settings { clip_limit: 2, clip_days: 0, ..Default::default() }).unwrap();
        assert_eq!(texts(&c, "", "", ""), ["new words", "hello world", "100% of_it"]);
        assert_eq!((c.clear(false).unwrap(), c.clear(true).unwrap()), (2, 1));
        drop(c); std::fs::remove_dir_all(d).unwrap();
    }
    #[test] fn pastes_in_every_form() {
        let (c, d) = db();
        let a = c.add(&Copied { text: "One two".into(), html: Some(b"<b>One</b> two".to_vec()), ..Default::default() }, "").unwrap().unwrap();
        let b = c.add(&t("three"), "").unwrap().unwrap();
        assert_eq!(c.formats(&[a], "").unwrap().len(), 2);
        let plain = |i: &[i64], h| { let f = c.formats(i, h).unwrap(); assert_eq!(f.len(), 1); win::from_utf16(&f[0].1) };
        assert_eq!((plain(&[a], "plain").as_str(), plain(&[a, b], "upper").as_str(), plain(&[a], "slug").as_str()), ("One two", "ONE TWO\nTHREE", "one-two"));
        let png = png_encode(&picture()).unwrap();
        let i = c.add(&Copied { kind: "image", png: Some(png.clone()), size: (5, 3), ..Default::default() }, "").unwrap().unwrap();
        let f = c.formats(&[i], "").unwrap();
        assert_eq!(dib_to_pic(&f[1].1).unwrap().rgba, picture().rgba);
        assert!(c.data(i, "thumb").is_some() && c.formats(&[i], "plain").is_err());
        drop(c); std::fs::remove_dir_all(d).unwrap();
    }
    #[test] fn bitmaps() {
        // 24 bits, bottom-up, rows padded to four bytes
        let mut b = vec![]; for v in [40u32, 1, 2, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] { b.extend(v.to_le_bytes()) }
        b.extend([1, 2, 3, 0, 4, 5, 6, 0]);
        assert_eq!(dib_to_pic(&b).unwrap().rgba, [6, 5, 4, 255, 3, 2, 1, 255]);
        for n in 0..b.len() { assert!(dib_to_pic(&b[..n]).is_none()); } // cut short: refused, never a crash
        let s = shrink(&Pic { w: 400, h: 200, rgba: vec![200; 320_000] }, 100, 100);
        assert_eq!((s.w, s.h, s.rgba[0]), (100, 50, 200));
    }
    /// cargo test big_history -- --ignored --nocapture
    #[test] #[ignore] fn big_history() {
        let d = std::env::temp_dir().join(format!("kontho-big-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let c = Clips::open(&d).unwrap();
        let t = std::time::Instant::now();
        for i in 0..20_000 { c.add(&Copied { text: format!("clip {i} about topic {} and আমার নোট {}, {}", i % 97, i % 13, "lorem ipsum dolor sit amet ".repeat(i % 9)), ..Default::default() }, "x.exe").unwrap(); }
        println!("add: {:.2} ms each", t.elapsed().as_secs_f64() * 1000.0 / 20_000.0);
        for q in ["", "topic 42", "নোট", "19999", "zz", "no such thing"] { let t = std::time::Instant::now(); let n = c.list(q, "all", "", 0, 60).unwrap().len(); println!("{q:?}: {n} rows in {:.1} ms", t.elapsed().as_secs_f64() * 1000.0); assert!(t.elapsed().as_millis() < 300); }
        drop(c); let _ = std::fs::remove_dir_all(d);
    }
}
