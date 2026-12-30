//! What the server's memory does and what it works on: `<data>/diagnostics.log`, kept in the data folder because /tmp is
//! emptied at a restart of the machine, and one that ran out of memory restarts. A line a minute, one at once when the
//! memory jumps, and one for every request that took a lot of it or long. `relay-server diagnostics` sums it up.

use relay_remote::broker;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use std::{fs, thread};

const FILE: &str = "diagnostics.log";
/// The log moves to `diagnostics.log.1` at this size: with a line a minute that is over a week.
const MAX: u64 = 4 << 20;
const EVERY: Duration = Duration::from_secs(60);
/// The memory is looked at this often, so a spike of seconds is seen.
const LOOK: Duration = Duration::from_secs(1);
/// A change this big since the last line is a line at once.
const JUMP: u64 = 256 << 20;
/// A request is logged when the memory grew this much while it ran, or when it took this long.
const GREW: u64 = 100 << 20;
const SLOW: Duration = Duration::from_secs(10);

struct Op { name: String, of: String, at: Instant, from: u64, peak: u64 }
static OPS: Mutex<BTreeMap<u64, Op>> = Mutex::new(BTreeMap::new());
static LOG: OnceLock<PathBuf> = OnceLock::new();
static WRITE: Mutex<()> = Mutex::new(());

fn mb(b: u64) -> u64 { b >> 20 }
fn own() -> u64 { memory(std::process::id()) }

/// One piece of work, until it is dropped. `of`: the conversation or device it is for, never a file's name.
pub struct Working(u64);
pub fn begin(name: &str, of: &str) -> Working {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now = own();
    OPS.lock().unwrap_or_else(|e| e.into_inner()).insert(id, Op { name: name.into(), of: of.into(), at: Instant::now(), from: now, peak: now });
    Working(id)
}
impl Drop for Working {
    fn drop(&mut self) {
        let Some(op) = OPS.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0) else { return };
        if let Some(l) = op.told(own()) { note(&l); }
    }
}
impl Op {
    /// The line for work that ends with the memory at `now`; None for the ordinary. Work at the same time shares the growth.
    fn told(&self, now: u64) -> Option<String> {
        let (peak, took) = (self.peak.max(now), self.at.elapsed());
        (peak.saturating_sub(self.from) >= GREW || took >= SLOW)
            .then(|| format!("work {} {} took {:.1}s, memory {} to {} MB", self.name, self.of, took.as_secs_f32(), mb(self.from), mb(peak)))
    }
}

/// Start the log in `data`; `state` is asked for the rest of a minute's line (what the server holds).
pub fn start(data: &Path, state: impl Fn() -> String + Send + 'static) {
    let path = data.join(FILE);
    let clean = fs::read_to_string(&path).ok().is_none_or(|s| s.lines().last().is_none_or(|l| l.ends_with(" stop")));
    LOG.set(path).ok();
    note(&format!("start {} pid {}{}", crate::upgrade::VERSION, std::process::id(), if clean { "" } else { ", the run before it logged no stop (killed, crashed or a power cut)" }));
    thread::spawn(move || {
        let (mut said, mut at) = (0, None::<Instant>);
        loop {
            let now = own();
            let work: Vec<String> = {
                let mut ops = OPS.lock().unwrap_or_else(|e| e.into_inner());
                ops.values_mut().map(|o| { o.peak = o.peak.max(now); format!("{} {} {}s", o.name, o.of, o.at.elapsed().as_secs()) }).collect()
            };
            if at.is_none_or(|t| t.elapsed() >= EVERY) || now.abs_diff(said) >= JUMP {
                let work = if work.is_empty() { "nothing".into() } else { work.join(", ") };
                note(&format!("memory {} MB; {}; {}; working on {work}", mb(now), agents(), state()));
                (said, at) = (now, Some(Instant::now()));
            }
            thread::sleep(LOOK);
        }
    });
}

/// One line in the log; nothing before `start`.
pub fn note(line: &str) {
    let Some(path) = LOG.get() else { return };
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX) { fs::rename(path, path.with_extension("log.1")).ok(); }
    let mut o = fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    if let Ok(mut f) = o.open(path) { writeln!(f, "{} {line}", crate::stamp()).ok(); }
}

/// The agents that run here, with everything they started (their MCP servers), and the brokers that hold them.
fn agents() -> String {
    let pids: Vec<u32> = fs::read_dir(broker::dir()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| broker::load_meta(&p)).map(|m| m.pid).filter(|p| *p != 0 && memory(*p) > 0).collect();
    let held: u64 = pids.iter().filter_map(|p| parent(*p)).filter(|p| *p > 1).map(memory).sum();
    format!("{} agents {} MB, their brokers {} MB", pids.len(), mb(pids.iter().map(|p| tree(*p, 0)).sum()), mb(held))
}
fn tree(pid: u32, depth: u32) -> u64 { memory(pid) + if depth < 8 { children(pid).into_iter().map(|c| tree(c, depth + 1)).sum() } else { 0 } }

/// What a process holds: the footprint macOS judges it by (compressed and swapped memory included), on Linux its
/// resident and swapped memory. 0 where unknown.
#[cfg(target_os = "macos")]
fn memory(pid: u32) -> u64 {
    // SAFETY: the kernel fills the struct of the flavor asked for, which lives on this stack
    unsafe {
        let mut u: libc::rusage_info_v4 = std::mem::zeroed();
        if libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V4, (&mut u as *mut libc::rusage_info_v4).cast()) == 0 { u.ri_phys_footprint } else { 0 }
    }
}
#[cfg(target_os = "macos")]
fn children(pid: u32) -> Vec<u32> {
    let mut v = [0i32; 256];
    // SAFETY: the size given is the array's own; the answer is how many pids were written
    let n = unsafe { libc::proc_listchildpids(pid as i32, v.as_mut_ptr().cast(), std::mem::size_of_val(&v) as i32) };
    v.iter().take(n.max(0) as usize).filter(|p| **p > 0).map(|p| *p as u32).collect()
}
#[cfg(target_os = "macos")]
fn parent(pid: u32) -> Option<u32> {
    // SAFETY: as `memory`; the answer is the number of bytes written
    unsafe {
        let mut i: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        (libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, (&mut i as *mut libc::proc_bsdinfo).cast(), size) == size).then_some(i.pbi_ppid)
    }
}
#[cfg(target_os = "linux")]
fn status(pid: u32, key: &str) -> Option<u64> { fs::read_to_string(format!("/proc/{pid}/status")).ok()?.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok()) }
#[cfg(target_os = "linux")]
fn memory(pid: u32) -> u64 { (status(pid, "VmRSS:").unwrap_or(0) + status(pid, "VmSwap:").unwrap_or(0)) << 10 }
#[cfg(target_os = "linux")]
fn children(pid: u32) -> Vec<u32> { fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default().split_whitespace().filter_map(|p| p.parse().ok()).collect() }
#[cfg(target_os = "linux")]
fn parent(pid: u32) -> Option<u32> { status(pid, "PPid:").map(|p| p as u32) }
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn memory(_: u32) -> u64 { 0 }
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn children(_: u32) -> Vec<u32> { vec![] }
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn parent(_: u32) -> Option<u32> { None }

/// `relay-server diagnostics`: the starts, the moments with the most memory, the work it grew most for, and the last lines.
pub fn report(data: &Path) -> String {
    let path = data.join(FILE);
    let text = [path.with_extension("log.1"), path].iter().filter_map(|p| fs::read_to_string(p).ok()).collect::<String>();
    if text.is_empty() { return format!("No diagnostics yet in {}: `serve` writes them.\n", data.display()); }
    summary(&text)
}
fn summary(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let kind = |k: &str| lines.iter().filter(|l| l.split(' ').nth(1) == Some(k)).copied().collect::<Vec<_>>();
    let top = |mut v: Vec<&str>, by: fn(&str) -> u64| { v.sort_by_key(|l| std::cmp::Reverse(by(l))); v.truncate(10); v.join("\n") };
    let starts = kind("start");
    let held = |l: &str| l.split(' ').nth(2).and_then(|n| n.parse().ok()).unwrap_or(0);
    let grew = |l: &str| { let n: Vec<u64> = l.rsplit_once(", memory ").map(|x| x.1.split(' ').filter_map(|w| w.parse().ok()).collect()).unwrap_or_default(); if let [a, b] = n[..] { b.saturating_sub(a) } else { 0 } };
    format!("Starts (the last 10)\n{}\n\nMost memory\n{}\n\nWork the memory grew most for\n{}\n\nLast lines\n{}\n",
        starts[starts.len().saturating_sub(10)..].join("\n"), top(kind("memory"), held), top(kind("work"), grew), lines[lines.len().saturating_sub(15)..].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_work_that_grew_the_memory_or_took_long_is_told() {
        let op = |from: u64, peak: u64, ago: u64| Op { name: "history".into(), of: "ns:c".into(), at: Instant::now() - Duration::from_secs(ago), from: from << 20, peak: peak << 20 };
        assert_eq!(op(500, 520, 1).told(510 << 20), None);
        assert_eq!(op(500, 2900, 3).told(600 << 20).as_deref(), Some("work history ns:c took 3.0s, memory 500 to 2900 MB"));
        assert!(op(500, 500, 11).told(500 << 20).is_some());
    }

    #[test]
    fn the_summary_puts_the_biggest_first() {
        let s = summary("T1 start 1.0 pid 1\nT2 memory 700 MB; x\nT3 memory 2500 MB; x\nT4 work history a took 1.0s, memory 700 to 900 MB\nT5 work unlock b took 9.0s, memory 100 to 2500 MB\n");
        assert!(s.find("T3").unwrap() < s.find("T2").unwrap(), "{s}");
        assert!(s.find("T5").unwrap() < s.find("T4").unwrap(), "{s}");
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_process_and_what_it_started_are_measured() {
        let mut c = std::process::Command::new("sleep").arg("20").spawn().unwrap();
        let (me, child) = (std::process::id(), c.id());
        thread::sleep(Duration::from_millis(200));
        let (seen, of, held) = (children(me).contains(&child) || cfg!(target_os = "linux"), parent(child), memory(child));
        c.kill().ok(); c.wait().ok();
        assert!(seen, "listed as a child");
        assert_eq!(of, Some(me));
        assert!(held > 0 && memory(me) > 1 << 20);
    }
}
