//! Downloads: checked against a known SHA-256 before use, and resumed if they were interrupted.
use crate::store::{e, Res};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

pub fn agent() -> ureq::Agent { ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(30)).build() }
fn hex(h: Sha256) -> String { h.finalize().iter().map(|b| format!("{b:02x}")).collect() }

/// Large files go straight to disk; `<name>.part` survives a lost connection or a restart.
pub fn to_file(url: &str, to: &Path, size: u64, sha256: &str, stop: &AtomicBool, mut progress: impl FnMut(u64)) -> Res<()> {
    let part = to.with_extension("part");
    let mut f = std::fs::OpenOptions::new().create(true).read(true).append(true).open(&part).map_err(e)?;
    if f.metadata().map_err(e)?.len() > size { f.set_len(0).map_err(e)?; }
    let (mut hash, mut have, mut buf) = (Sha256::new(), 0u64, vec![0u8; 1 << 18]);
    f.seek(SeekFrom::Start(0)).map_err(e)?;
    loop { let n = f.read(&mut buf).map_err(e)?; if n == 0 { break } hash.update(&buf[..n]); have += n as u64; }
    if have < size {
        let mut r = agent().get(url);
        if have > 0 { r = r.set("Range", &format!("bytes={have}-")); }
        let r = r.call().map_err(|x| format!("Could not start the download: {x}"))?;
        if have > 0 && r.status() != 206 { f.set_len(0).map_err(e)?; have = 0; hash = Sha256::new(); } // the server starts over, so do we
        let mut src = r.into_reader().take(size - have + 1);
        let mut told = have;
        loop {
            if stop.load(Relaxed) { return Err("Download paused. It will continue where it stopped.".into()); }
            let n = src.read(&mut buf).map_err(|x| format!("The download stopped: {x}. Try again to continue where it left off."))?;
            if n == 0 { break }
            f.write_all(&buf[..n]).map_err(|x| format!("Could not save the download: {x}"))?;
            hash.update(&buf[..n]);
            have += n as u64;
            if have - told > 1_000_000 { told = have; progress(have); }
        }
    }
    drop(f);
    if have < size { return Err("The connection was lost. Try again to continue where it left off.".into()); }
    if hex(hash) != sha256 { let _ = std::fs::remove_file(&part); return Err("The download arrived damaged (checksum mismatch). Please try again.".into()); }
    progress(have);
    std::fs::rename(&part, to).map_err(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    /// A tiny server that honours Range, to prove that a half-finished file is completed and not restarted.
    #[test] fn resumes_and_checks() {
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let sum = hex(Sha256::new_with_prefix(&data));
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/x", l.local_addr().unwrap());
        let d = data.clone();
        std::thread::spawn(move || for s in l.incoming() {
            let mut s = s.unwrap();
            let mut from = 0;
            for line in BufReader::new(s.try_clone().unwrap()).lines().map_while(Result::ok) { if line.is_empty() { break } if let Some(r) = line.to_lowercase().strip_prefix("range: bytes=") { from = r.trim_end_matches('-').parse().unwrap(); } }
            let _ = write!(s, "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", if from > 0 { "206 Partial" } else { "200 OK" }, d.len() - from);
            let _ = s.write_all(&d[from..]);
        });
        let dir = std::env::temp_dir().join(crate::store::new_id());
        std::fs::create_dir_all(&dir).unwrap();
        let (to, go) = (dir.join("m.bin"), AtomicBool::new(false));
        std::fs::write(dir.join("m.part"), &data[..100_000]).unwrap();
        to_file(&url, &to, data.len() as u64, &sum, &go, |_| {}).unwrap();
        assert!(std::fs::read(&to).unwrap() == data);
        assert!(to_file(&url, &dir.join("n.bin"), data.len() as u64, "00", &go, |_| {}).unwrap_err().contains("checksum"));
        assert!(!dir.join("n.part").exists() && !dir.join("n.bin").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
