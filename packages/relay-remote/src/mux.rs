//! Several line-oriented streams over one connection: a device's session with a server. Every frame is one line,
//! `<kind> <stream> <payload>`, the payload raw bytes (a stream's own line never has a newline in it):
//!   `o <id> <json>`  the client opens stream `id` with a request (`attach`, `launch`, `start`); the server's answer is
//!                    the stream's first line, exactly what a connection of its own would have said first
//!   `d <id> <line>`  a line of the stream, or the last chunk of one
//!   `m <id> <part>`  a chunk of a line that goes on in the next frame of this stream
//!   `x <id>`         the stream is closed; either side may say it, lines already sent before it still count
//!   `h`              the session's heartbeat, sent when nothing else was for a while
//! A kind nobody here knows is skipped, so a newer peer may add some. A line goes out in chunks of at most CHUNK bytes, one
//! chunk per stream in turn, so a picture on one stream delays the heartbeat and the other streams by one chunk, not by the
//! picture. Each direction of each stream has a queue bounded in bytes; a stream whose queue is full is closed (`x`) and
//! the others go on: its owner follows it again from its own cursor. The first part here has no I/O (`Frame`, `Outbox`).

use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The most payload bytes in one frame.
pub const CHUNK: usize = 16 << 10;
/// A frame's line at most (payload, kind and id): a longer one ends the session.
const FRAME_MAX: usize = CHUNK + 32;
/// A line that arrives in chunks at most this long (the biggest a conversation carries is a transcript line with a picture,
/// a few MB); past that its stream is closed.
pub const LINE_MAX: usize = 64 << 20;
/// Bytes waiting in one direction of one stream; past that the stream is closed. A line bigger than this is let through
/// when nothing else waits.
pub const QUEUE: usize = 4 << 20;
/// Streams open on one session at once.
pub const STREAMS: usize = 64;

#[derive(Debug, PartialEq)]
pub enum Frame<'a> { Open(u32, &'a [u8]), Data(u32, &'a [u8]), More(u32, &'a [u8]), Close(u32), Beat, Unknown }

impl<'a> Frame<'a> {
    /// A frame's line without its newline.
    pub fn parse(line: &'a [u8]) -> Frame<'a> {
        let Some((&k, rest)) = line.split_first() else { return Frame::Unknown };
        if k == b'h' { return Frame::Beat; }
        let rest = match rest.split_first() { Some((b' ', r)) => r, _ => return Frame::Unknown };
        let (id, payload) = match rest.iter().position(|&c| c == b' ') { Some(i) => (&rest[..i], &rest[i + 1..]), None => (rest, &rest[rest.len()..]) };
        let Some(id) = std::str::from_utf8(id).ok().and_then(|s| s.parse().ok()) else { return Frame::Unknown };
        match k { b'o' => Frame::Open(id, payload), b'd' => Frame::Data(id, payload), b'm' => Frame::More(id, payload), b'x' => Frame::Close(id), _ => Frame::Unknown }
    }
}
fn frame(kind: u8, id: u32, payload: &[u8]) -> Vec<u8> {
    let mut f = format!("{} {id} ", kind as char).into_bytes();
    f.extend_from_slice(payload);
    f.push(b'\n');
    f
}
/// The open frame for `request` on stream `id`.
pub fn open_frame(id: u32, request: &str) -> Vec<u8> { frame(b'o', id, request.as_bytes()) }

enum Item { Line(Vec<u8>, usize), Frame(Vec<u8>) }
#[derive(Default)]
struct Queue { items: VecDeque<Item>, bytes: usize }
/// What waits to go out, per stream, and the order it goes in.
#[derive(Default)]
pub struct Outbox { streams: HashMap<u32, Queue>, turn: VecDeque<u32>, ctl: VecDeque<Vec<u8>> }
/// A stream's queue has no room.
#[derive(Debug, PartialEq)]
pub struct Full;
impl Outbox {
    fn queue(&mut self, id: u32) -> &mut Queue {
        if !self.streams.contains_key(&id) { self.turn.push_back(id); }
        self.streams.entry(id).or_default()
    }
    /// A line for stream `id`; Full when its queue already holds QUEUE bytes (or this makes it more, unless it is alone).
    pub fn line(&mut self, id: u32, line: Vec<u8>) -> Result<(), Full> {
        let q = self.queue(id);
        if q.bytes > 0 && q.bytes + line.len() > QUEUE { return Err(Full); }
        q.bytes += line.len();
        q.items.push_back(Item::Line(line, 0));
        Ok(())
    }
    /// The open frame, in order with the stream's lines.
    pub fn open(&mut self, id: u32, request: &str) { self.queue(id).items.push_back(Item::Frame(open_frame(id, request))); }
    /// Stream `id` ends: after what it still has to send, or at once (`purge`, for a full queue).
    pub fn close(&mut self, id: u32, purge: bool) {
        let f = frame(b'x', id, b"");
        if purge { self.streams.remove(&id); self.ctl.push_back(f); } else { self.queue(id).items.push_back(Item::Frame(f)); }
    }
    /// Forget what stream `id` has queued, saying nothing (its peer closed it).
    pub fn forget(&mut self, id: u32) { self.streams.remove(&id); }
    pub fn beat(&mut self) { self.ctl.push_back(b"h\n".to_vec()); }
    /// The next frame: a control frame, else one chunk of the next stream in turn.
    pub fn next(&mut self) -> Option<Vec<u8>> {
        if let Some(f) = self.ctl.pop_front() { return Some(f); }
        while let Some(id) = self.turn.pop_front() {
            let Some(q) = self.streams.get_mut(&id) else { continue };
            let out = match q.items.front_mut() {
                None => { self.streams.remove(&id); continue }
                Some(Item::Frame(_)) => match q.items.pop_front() { Some(Item::Frame(f)) => f, _ => unreachable!() },
                Some(Item::Line(l, off)) => {
                    let end = (*off + CHUNK).min(l.len());
                    let f = frame(if end == l.len() { b'd' } else { b'm' }, id, &l[*off..end]);
                    q.bytes -= end - *off;
                    *off = end;
                    if end == l.len() { q.items.pop_front(); }
                    f
                }
            };
            if q.items.is_empty() { self.streams.remove(&id); } else { self.turn.push_back(id); }
            return Some(out);
        }
        None
    }
}

/// A frame's line from `r`, without its newline: None at the end of the stream, an error for one longer than FRAME_MAX.
pub fn read_frame(r: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut b = Vec::new();
    let n = r.by_ref().take(FRAME_MAX as u64 + 1).read_until(b'\n', &mut b)?;
    if n == 0 { return Ok(None); }
    if b.pop() != Some(b'\n') { return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too long")); }
    Ok(Some(b))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// What a server does with a stream the client opened: its request, and the two ends of the stream.
pub type OnOpen = Box<dyn Fn(Vec<u8>, StreamReader, StreamWriter) + Send + Sync>;

struct Slot { tx: mpsc::Sender<Vec<u8>>, queued: Arc<AtomicUsize>, closed: Arc<AtomicBool> }
struct Inner {
    out: Mutex<Outbox>, wake: Condvar, streams: Mutex<HashMap<u32, Slot>>, dead: AtomicBool, next: AtomicU32,
    kill: Box<dyn Fn() + Send + Sync>, on_open: Option<OnOpen>,
}
/// One end of a session: the streams on it, and the threads that read and write its connection.
#[derive(Clone)]
pub struct Mux(Arc<Inner>);

impl Mux {
    /// Run a session over `r` and `w`, which must read within the heartbeat limit the caller wants (a read timeout: silence
    /// for that long ends the session). `beat`: a heartbeat when nothing else went out for that long. `kill` shuts the
    /// connection, for a session that ends from here. A server passes `on_open`; a client does not accept streams.
    pub fn start(r: impl BufRead + Send + 'static, w: impl Write + Send + 'static, beat: Duration, kill: impl Fn() + Send + Sync + 'static, on_open: Option<OnOpen>) -> Mux {
        let m = Mux(Arc::new(Inner { out: Mutex::default(), wake: Condvar::new(), streams: Mutex::default(), dead: AtomicBool::new(false), next: AtomicU32::new(1), kill: Box::new(kill), on_open }));
        let (a, b) = (m.clone(), m.clone());
        std::thread::spawn(move || a.read(r));
        std::thread::spawn(move || b.write(w, beat));
        m
    }
    pub fn alive(&self) -> bool { !self.0.dead.load(Ordering::SeqCst) }
    /// Streams open now.
    pub fn streams(&self) -> usize { lock(&self.0.streams).len() }
    /// End the session: every stream ends with it.
    pub fn close(&self) {
        if self.0.dead.swap(true, Ordering::SeqCst) { return; }
        (self.0.kill)();
        let all: Vec<Slot> = lock(&self.0.streams).drain().map(|(_, s)| s).collect();
        for s in all { s.closed.store(true, Ordering::SeqCst); }
        drop(lock(&self.0.out));
        self.0.wake.notify_all();
    }
    /// A new stream with `request`: what it says comes to the reader, what is written to the writer goes out, line by line.
    pub fn open(&self, request: &str) -> io::Result<(StreamReader, StreamWriter)> {
        if !self.alive() { return Err(io::Error::new(io::ErrorKind::NotConnected, "the session ended")); }
        let id = self.0.next.fetch_add(1, Ordering::SeqCst);
        let ends = self.register(id)?;
        lock(&self.0.out).open(id, request);
        self.0.wake.notify_all();
        Ok(ends)
    }
    fn register(&self, id: u32) -> io::Result<(StreamReader, StreamWriter)> {
        let (tx, rx) = mpsc::channel();
        let (queued, closed) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        {
            let mut s = lock(&self.0.streams);
            if s.len() >= STREAMS { return Err(io::Error::other("too many streams")); }
            s.insert(id, Slot { tx, queued: queued.clone(), closed: closed.clone() });
        }
        // closed between the check above and the insert: the session's end took no stream of ours
        if !self.alive() { lock(&self.0.streams).remove(&id); return Err(io::Error::new(io::ErrorKind::NotConnected, "the session ended")); }
        let timeout = Arc::new(AtomicU64::new(0));
        Ok((StreamReader { rx, queued, cur: Vec::new(), pos: 0, timeout, closed: closed.clone() }, StreamWriter { mux: self.clone(), id, buf: Default::default(), closed }))
    }
    /// Stream `id` ends here: its local reader sees the end, and its peer is told unless it said so itself.
    fn end(&self, id: u32, purge: bool, tell: bool) {
        let slot = lock(&self.0.streams).remove(&id);
        if let Some(s) = &slot { s.closed.store(true, Ordering::SeqCst); }
        let mut o = lock(&self.0.out);
        if tell && slot.is_some() { o.close(id, purge); } else { o.forget(id); }
        drop(o);
        self.0.wake.notify_all();
    }
    fn send(&self, id: u32, line: Vec<u8>) -> io::Result<()> {
        let full = lock(&self.0.out).line(id, line).is_err();
        if full { self.end(id, true, true); return Err(io::Error::other("the stream's queue is full")); }
        self.0.wake.notify_all();
        Ok(())
    }
    fn write(&self, mut w: impl Write, beat: Duration) {
        let mut last = Instant::now();
        loop {
            let f = {
                let mut o = lock(&self.0.out);
                loop {
                    if !self.alive() { return; }
                    if let Some(f) = o.next() { break f; }
                    let left = beat.saturating_sub(last.elapsed());
                    if left.is_zero() { o.beat(); continue; }
                    o = self.0.wake.wait_timeout(o, left).unwrap_or_else(|e| e.into_inner()).0;
                }
            };
            if w.write_all(&f).and_then(|_| w.flush()).is_err() { return self.close(); }
            last = Instant::now();
        }
    }
    fn read(&self, mut r: impl BufRead) {
        let mut parts: HashMap<u32, Vec<u8>> = HashMap::new();
        while let Ok(Some(line)) = read_frame(&mut r) {
            match Frame::parse(&line) {
                Frame::Open(id, req) => match &self.0.on_open {
                    Some(on) if self.alive() => match self.register(id) {
                        Ok((sr, sw)) => on(req.to_vec(), sr, sw),
                        Err(_) => { let mut o = lock(&self.0.out); o.line(id, b"! too many streams".to_vec()).ok(); o.close(id, false); drop(o); self.0.wake.notify_all(); }
                    },
                    _ => { lock(&self.0.out).close(id, true); self.0.wake.notify_all(); }
                },
                f @ (Frame::Data(..) | Frame::More(..)) => {
                    let (id, p, more) = match f { Frame::Data(i, p) => (i, p, false), Frame::More(i, p) => (i, p, true), _ => unreachable!() };
                    let buf = parts.entry(id).or_default();
                    buf.extend_from_slice(p);
                    if buf.len() > LINE_MAX { parts.remove(&id); self.end(id, true, true); continue; }
                    if !more { let l = parts.remove(&id).unwrap_or_default(); self.deliver(id, l); }
                }
                Frame::Close(id) => { parts.remove(&id); self.end(id, false, false); }
                Frame::Beat | Frame::Unknown => {}
            }
        }
        self.close();
    }
    /// A line for the local reader of stream `id` (one the session does not know, closed meanwhile, is dropped).
    fn deliver(&self, id: u32, line: Vec<u8>) {
        let Some((tx, queued)) = lock(&self.0.streams).get(&id).map(|s| (s.tx.clone(), s.queued.clone())) else { return };
        let now = queued.load(Ordering::SeqCst);
        if now > 0 && now + line.len() > QUEUE { return self.end(id, true, true); }
        queued.fetch_add(line.len(), Ordering::SeqCst);
        tx.send(line).ok();
    }
}

/// The lines the peer sends on a stream, as a byte stream with each line's newline put back, like a connection's reader.
pub struct StreamReader { rx: mpsc::Receiver<Vec<u8>>, queued: Arc<AtomicUsize>, cur: Vec<u8>, pos: usize, timeout: Arc<AtomicU64>, closed: Arc<AtomicBool> }
impl StreamReader {
    /// A read that waits longer than `d` fails (the peer pings every heartbeat on a stream that is alive).
    pub fn set_read_timeout(&self, d: Duration) -> io::Result<()> { self.timeout.store(d.as_millis().max(1) as u64, Ordering::SeqCst); Ok(()) }
}
impl Read for StreamReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() { return Ok(0); }
        if self.pos >= self.cur.len() {
            let wait = self.timeout.load(Ordering::SeqCst);
            let got = if wait == 0 { self.rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected) } else { self.rx.recv_timeout(Duration::from_millis(wait)) };
            match got {
                Ok(mut l) => { self.queued.fetch_sub(l.len(), Ordering::SeqCst); l.push(b'\n'); (self.cur, self.pos) = (l, 0); }
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(io::Error::new(io::ErrorKind::TimedOut, "stream timed out")),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let n = buf.len().min(self.cur.len() - self.pos);
        buf[..n].copy_from_slice(&self.cur[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}
impl StreamReader { pub fn is_closed(&self) -> bool { self.closed.load(Ordering::SeqCst) } }

/// What is written to a stream: each whole line goes into the stream's queue at once, a partial one waits for its newline.
/// Clones share the stream. A write never blocks; one that finds the queue full closes the stream and fails.
#[derive(Clone)]
pub struct StreamWriter { mux: Mux, id: u32, buf: Arc<Mutex<Vec<u8>>>, closed: Arc<AtomicBool> }
impl Write for StreamWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.is_closed() { return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the stream is closed")); }
        let mut buf = lock(&self.buf);
        buf.extend_from_slice(b);
        while let Some(i) = buf.iter().position(|&c| c == b'\n') {
            let line: Vec<u8> = buf.drain(..=i).take(i).collect();
            if self.is_closed() { return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the stream is closed")); }
            self.mux.send(self.id, line)?;
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}
impl StreamWriter {
    /// Close the stream after what is queued; its own reader sees the end now.
    pub fn shutdown(&self) { self.mux.end(self.id, false, true); }
    pub fn is_closed(&self) -> bool { self.closed.load(Ordering::SeqCst) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    fn drain(o: &mut Outbox) -> Vec<Vec<u8>> { std::iter::from_fn(|| o.next()).collect() }

    #[test]
    fn frames_parse_and_an_unknown_kind_is_skipped() {
        assert_eq!(Frame::parse(b"o 3 {\"op\":\"attach\"}"), Frame::Open(3, b"{\"op\":\"attach\"}"));
        assert_eq!(Frame::parse(b"d 7 a b  c"), Frame::Data(7, b"a b  c"));
        assert_eq!(Frame::parse(b"d 7 "), Frame::Data(7, b""));
        assert_eq!(Frame::parse(b"m 7 part"), Frame::More(7, b"part"));
        assert_eq!(Frame::parse(b"x 9"), Frame::Close(9));
        assert_eq!(Frame::parse(b"h"), Frame::Beat);
        for odd in [&b"q 1 whatever"[..], b"d x y", b"", b"dd 1 y", b"d"] { assert_eq!(Frame::parse(odd), Frame::Unknown, "{odd:?}"); }
    }

    #[test]
    fn streams_take_turns_and_a_big_line_goes_in_chunks() {
        let mut o = Outbox::default();
        let big = vec![b'a'; CHUNK * 2 + 5];
        o.open(1, "{}");
        o.line(1, big.clone()).unwrap();
        o.open(2, "{}");
        o.line(2, b"small".to_vec()).unwrap();
        let kinds: Vec<(u8, Vec<u8>)> = drain(&mut o).into_iter().map(|f| (f[0], f[2..4].to_vec())).collect();
        // each stream's open, then the two streams alternate: the small line is not behind the big one
        assert_eq!(kinds.iter().map(|k| (k.0, k.1[0])).collect::<Vec<_>>(), [(b'o', b'1'), (b'o', b'2'), (b'm', b'1'), (b'd', b'2'), (b'm', b'1'), (b'd', b'1')]);
        // and the chunks give the line back whole, however it is cut
        let mut o = Outbox::default();
        o.line(1, big.clone()).unwrap();
        let got: Vec<u8> = drain(&mut o).iter().flat_map(|f| match Frame::parse(&f[..f.len() - 1]) { Frame::Data(_, p) | Frame::More(_, p) => p.to_vec(), _ => vec![] }).collect();
        assert_eq!(got, big);
    }

    #[test]
    fn a_full_queue_refuses_a_line_but_a_lone_big_one_passes() {
        let mut o = Outbox::default();
        o.line(1, vec![0; QUEUE + 1]).unwrap();
        assert_eq!(o.line(1, vec![0; 1]), Err(Full));
        // another stream has its own queue
        o.line(2, vec![0; 10]).unwrap();
        // a purge drops what waited and says so at once; the chunks already taken are not undone
        o.close(1, true);
        assert_eq!(o.next().unwrap(), b"x 1 \n");
    }

    #[test]
    fn a_close_comes_after_the_lines_before_it() {
        let mut o = Outbox::default();
        o.line(4, b"last".to_vec()).unwrap();
        o.close(4, false);
        assert_eq!(drain(&mut o), [b"d 4 last\n".to_vec(), b"x 4 \n".to_vec()]);
    }

    /// Two ends joined by in-memory pipes.
    fn pipe() -> (impl BufRead + Send, impl Write + Send, Arc<AtomicBool>) {
        struct R(mpsc::Receiver<Vec<u8>>, Vec<u8>, Arc<AtomicBool>);
        impl Read for R {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                if self.1.is_empty() {
                    match self.0.recv_timeout(Duration::from_secs(2)) {
                        Ok(v) => self.1 = v,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
                        Err(_) => { if self.2.load(Ordering::SeqCst) { return Ok(0) } return Err(io::ErrorKind::TimedOut.into()) }
                    }
                }
                let n = b.len().min(self.1.len());
                b[..n].copy_from_slice(&self.1[..n]);
                self.1.drain(..n);
                Ok(n)
            }
        }
        struct W(mpsc::Sender<Vec<u8>>);
        impl Write for W { fn write(&mut self, b: &[u8]) -> io::Result<usize> { self.0.send(b.to_vec()).map_err(|_| io::ErrorKind::BrokenPipe)?; Ok(b.len()) } fn flush(&mut self) -> io::Result<()> { Ok(()) } }
        let (tx, rx) = mpsc::channel();
        let end = Arc::new(AtomicBool::new(false));
        (BufReader::new(R(rx, vec![], end.clone())), W(tx), end)
    }

    fn linked(on_open: OnOpen) -> (Mux, Mux) {
        let ((sr, cw, ce), (cr, sw, se)) = (pipe(), pipe());
        let client = Mux::start(cr, cw, Duration::from_millis(100), move || { ce.store(true, Ordering::SeqCst); }, None);
        let server = Mux::start(sr, sw, Duration::from_millis(100), move || { se.store(true, Ordering::SeqCst); }, Some(on_open));
        (client, server)
    }
    fn line(r: &mut impl BufRead) -> String { let mut s = String::new(); r.read_line(&mut s).unwrap(); s.trim_end().into() }

    #[test]
    fn interleaved_streams_a_big_line_and_a_close_from_either_side() {
        // the server echoes each line with its stream's request in front
        let echo: OnOpen = Box::new(|req, r, mut w| { std::thread::spawn(move || {
            let tag = String::from_utf8(req).unwrap();
            for l in BufReader::new(r).lines().map_while(Result::ok) { if l == "bye" { w.shutdown(); return; } writeln!(w, "{tag}:{l}").unwrap(); }
        }); });
        let (c, s) = linked(echo);
        let ((mut r1, mut w1), (r2, mut w2)) = (c.open("one").unwrap(), c.open("two").unwrap());
        let (mut r1, mut r2) = (BufReader::new(&mut r1), BufReader::new(r2));
        let big = "x".repeat(3 * CHUNK + 7);
        writeln!(w1, "{big}").unwrap();
        writeln!(w2, "hi").unwrap();
        writeln!(w1, "after").unwrap();
        assert_eq!(line(&mut r2), "two:hi");
        assert_eq!(line(&mut r1), format!("one:{big}"));
        assert_eq!(line(&mut r1), "one:after");
        // the server closes stream 1: its reader sees the end, stream 2 goes on
        writeln!(w1, "bye").unwrap();
        assert_eq!(line(&mut r1), "");
        let t = Instant::now();
        while w1.write_all(b"more\n").is_ok() { assert!(t.elapsed() < Duration::from_secs(3)); std::thread::sleep(Duration::from_millis(10)); }
        writeln!(w2, "still").unwrap();
        assert_eq!(line(&mut r2), "two:still");
        // the client closes stream 2: the server's reader ends
        w2.shutdown();
        assert_eq!(line(&mut r2), "");
        let t = Instant::now();
        while s.streams() > 0 { assert!(t.elapsed() < Duration::from_secs(3)); std::thread::sleep(Duration::from_millis(10)); }
        // the session's end ends every stream
        let (mut r3, _w3) = c.open("three").unwrap();
        s.close();
        let mut b = [0u8; 1];
        assert_eq!(r3.read(&mut b).unwrap(), 0);
        let t = Instant::now();
        while c.alive() { assert!(t.elapsed() < Duration::from_secs(8)); std::thread::sleep(Duration::from_millis(50)); }
        assert!(c.open("late").is_err());
    }

    #[test]
    fn a_stream_nobody_reads_is_closed_and_the_other_goes_on() {
        let flood: OnOpen = Box::new(|req, r, mut w| { std::thread::spawn(move || {
            if req == b"flood" { let l = "y".repeat(100_000); for _ in 0..80 { if writeln!(w, "{l}").is_err() { return; } } }
            else { writeln!(w, "ready").unwrap(); }
            std::io::copy(&mut BufReader::new(r), &mut io::sink()).ok();
        }); });
        let (c, _s) = linked(flood);
        let (mut slow, _sw) = c.open("flood").unwrap();
        let (r2, _w2) = c.open("calm").unwrap();
        assert_eq!(line(&mut BufReader::new(r2)), "ready");
        // 8 MB came for a reader that never read: the stream was closed with less than all of it queued
        let t = Instant::now();
        while !slow.is_closed() { assert!(t.elapsed() < Duration::from_secs(5)); std::thread::sleep(Duration::from_millis(10)); }
        let mut n = 0;
        let mut buf = vec![0; 1 << 16];
        while let Ok(k) = slow.read(&mut buf) { if k == 0 { break; } n += k; }
        assert!(n < 80 * 100_001, "{n}");
        assert!(c.alive());
    }

    #[test]
    fn a_silent_session_is_kept_alive_by_its_beat() {
        let (c, s) = linked(Box::new(|_, _, _| {}));
        std::thread::sleep(Duration::from_millis(600));
        assert!(c.alive() && s.alive());
    }
}
