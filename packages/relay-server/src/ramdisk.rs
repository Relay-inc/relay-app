//! A RAM disk for the mirror's working copy on a Mac (`serve --ram-disk`), what a tmpfs is on Linux: macOS has none,
//! so the plaintext would land on the SSD and in Time Machine. hdiutil makes a disk out of memory, newfs_apfs formats
//! it (never HFS+: that hands a name back in another spelling than it was given, `é` as `e` and an accent) and diskutil mounts it `nobrowse` on the working copy's folder, so Finder and the desktop never show it. No root
//! needed. A stop (SIGTERM from launchctl, Ctrl-C) ejects it, and the plaintext with it.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

/// The RAM disk's size when `--ram-disk-size` is not given, in GiB. It is a cap, RAM is only used as files fill it: the
/// working copy is the vault plus every conversation transcript (a real one reached 1.3 GB, a 1 GiB disk filled up).
pub const DEFAULT_GIB: u64 = 4;
/// The range `--ram-disk-size` accepts, in GiB.
pub const GIB_RANGE: std::ops::RangeInclusive<u64> = 1..=64;

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The device of the RAM disk mounted on `dir`, if one is: `mount` names the device on that folder, `hdiutil info`
/// says whether that device is a `ram://` image.
pub fn device_at(dir: &Path) -> Option<String> {
    let dir = dir.canonicalize().ok()?;
    let mounts = run("mount", &[])?;
    let dev = mounts.lines().find_map(|l| {
        let (dev, rest) = l.split_once(" on ")?;
        let (path, _) = rest.rsplit_once(" (")?;
        (Path::new(path) == dir).then(|| dev.to_string())
    })?;
    images().iter().flatten().any(|d| *d == dev).then_some(dev)
}
/// The devices of every RAM disk, the disk itself first. `hdiutil info`: per image an `image-path : …` line, then its
/// devices, one per line.
fn images() -> Vec<Vec<String>> {
    let (mut ram, mut out) = (false, Vec::<Vec<String>>::new());
    for l in run("hdiutil", &["info"]).unwrap_or_default().lines() {
        if l.starts_with("image-path") { ram = l.contains("ram://"); if ram { out.push(vec![]); } }
        if let (true, Some(d)) = (ram, l.split_whitespace().next().filter(|d| d.starts_with("/dev/"))) { out.last_mut().unwrap().push(d.into()); }
    }
    out
}

/// A RAM disk on `dir`: the one a previous run left there (it crashed, its agents may still work in it), else a new
/// one. A plain folder there is a working copy from a run without a RAM disk: deleted first, its files are sealed in
/// the store. `gib` is the size of a new disk (one left by a previous run keeps its own). Returns the device.
pub fn mount(dir: &Path, gib: u64) -> Result<String, String> { mount_sectors(dir, gib * 2 * 1024 * 1024) }
fn mount_sectors(dir: &Path, sectors: u64) -> Result<String, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if let Some(dev) = device_at(dir) { return Ok(dev); }
    fs::remove_dir_all(dir).and_then(|_| fs::create_dir_all(dir)).map_err(|e| e.to_string())?;
    let dev = run("hdiutil", &["attach", "-nomount", &format!("ram://{sectors}")]).map(|s| s.trim().to_string())
        .filter(|d| d.starts_with("/dev/")).ok_or("hdiutil could not make a RAM disk")?;
    let path = dir.to_string_lossy();
    run("newfs_apfs", &["-v", "Relay work", &dev]);
    // the volume has a device of its own, the last of this image's; detaching that one takes the whole disk
    let vol = images().into_iter().find(|i| i.first() == Some(&dev)).and_then(|i| i.last().cloned());
    let vol = vol.filter(|v| *v != dev && run("diskutil", &["mount", "-mountOptions", "nobrowse", "-mountPoint", &path, v]).is_some());
    vol.ok_or_else(|| { eject(&dev); format!("could not mount a RAM disk on {path}") })
}

static BEFORE_EJECT: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();
/// What a stop does before it ejects: the mirrors sealed and locked, or their next round would unpack the plaintext
/// into the plain folder the disk leaves behind.
pub fn before_eject(f: impl Fn() + Send + Sync + 'static) { BEFORE_EJECT.set(Box::new(f)).ok(); }

pub fn eject(dev: &str) { run("hdiutil", &["detach", "-force", dev]); }

/// Eject `dev` when the process is told to stop (SIGTERM, SIGINT, SIGHUP), then exit. Call before any thread starts:
/// the signals are blocked here and every thread inherits that, so only the waiting thread takes them. Children get
/// a clean mask from std's spawn.
pub fn eject_on_stop(dev: String) {
    // SAFETY: plain libc calls on a sigset_t that lives on this stack and is copied into the thread
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for s in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] { libc::sigaddset(&mut set, s); }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        std::thread::spawn(move || {
            let mut sig = 0;
            libc::sigwait(&set, &mut sig);
            eprintln!("relay-server: stopping, ejecting the RAM disk");
            // bounded: launchd kills a server that takes 20 s to stop, with the disk still mounted
            let (done, wait) = std::sync::mpsc::channel();
            std::thread::spawn(move || { if let Some(f) = BEFORE_EJECT.get() { f(); } done.send(()).ok(); });
            wait.recv_timeout(std::time::Duration::from_secs(8)).ok();
            eject(&dev);
            std::process::exit(0);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "attaches a 16 MB RAM disk of its own: cargo test -p relay-server ramdisk -- --ignored"]
    fn a_ram_disk_gives_names_back_as_they_were_written() {
        let dir = std::env::temp_dir().join(format!("relay-ramdisk-test-{}", std::process::id()));
        let dev = mount_sectors(&dir, 32768).unwrap();
        let again = mount_sectors(&dir, 32768);
        fs::write(dir.join("caf\u{E9}.md"), "x").unwrap();
        let names: Vec<String> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).filter(|n: &String| !n.starts_with('.')).collect();
        eject(&dev);
        let gone = device_at(&dir).is_none();
        // a disk an earlier version left there is HFS+, its device the disk itself: still the one that is used
        let old = run("hdiutil", &["attach", "-nomount", "ram://32768"]).unwrap().trim().to_string();
        run("newfs_hfs", &["-v", "Relay work", &old]).unwrap();
        run("diskutil", &["mount", "-mountOptions", "nobrowse", "-mountPoint", &dir.to_string_lossy(), &old]).unwrap();
        let kept = mount_sectors(&dir, 32768);
        eject(&old);
        fs::remove_dir_all(&dir).ok();
        assert_eq!((again, names, gone, kept), (Ok(dev), vec!["caf\u{E9}.md".to_string()], true, Ok(old)));
    }
}
