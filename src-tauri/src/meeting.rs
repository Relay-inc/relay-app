// Recording a meeting (Waiting for you › Record, src/ui/features/conversations/WaitingView.tsx): two tracks streamed to
// disk, the microphone ("me") and what the Mac plays ("others", through a Core Audio process tap, macOS 14.2+, which
// asks for the System Audio Recording permission once). On Windows "others" is WASAPI loopback on the default output
// device, which asks for nothing. Two tracks name the speakers without a diarization model: you, and the call.
// Stopping converts them (afconvert on the Mac, in-process on Windows), transcribes each on its silences with the meeting
// model (dictation.rs), and writes the mixed audio (.m4a, .wav on Windows) and the transcript (.md) into Obsidian's
// attachment folder. An agent then makes the meeting note around them (src/application/calendar/recording.ts). Until
// that worked the recording stays in the app data dir, so a failure loses nothing.
// Behind one track there can be several voices: the call's people, or everyone in the room on the microphone. At Stop a
// diarizer (dictation.rs, `voice.diarize`) tells them apart per track; a track with two or more is transcribed again on
// its speakers' turns, each line under `Speaker n` (see `split_voices`). Without the diarizer it goes as before.
// A final model (`voice.finalModel`, dictation.rs `final_model`) set apart from the live one makes the transcript again
// after Stop: every track over its whole length, on the voices' turns or its silences, and the live lines are not used.
// When it is not downloaded, fails or stalls, the live lines are the transcript, as without one.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde_json::{json, Value};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

const RATE: usize = 16_000;

/// The meeting's transcription language, locked once known: given at start (the note's, or Settings'), else guessed
/// from the words of the first windows that say enough, until then the model hears it itself (auto). From then on every
/// window and the pass at Stop get it. Whisper honours it; Parakeet ignores it.
#[derive(Default)]
struct Language(Option<String>);
impl Language {
    fn see(&mut self, text: &str) {
        if self.0.is_none() { self.0 = guess_language(text).map(str::to_string); }
    }
}
/// The language `text` is in, by the stopwords of the vault's languages (related.rs): at least 12 words, 3 stopwords and
/// twice the runner-up's; None when it is not clear.
fn guess_language(text: &str) -> Option<&'static str> {
    let words: Vec<String> = text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    if words.len() < 12 { return None; }
    let n = |list: &[&str]| words.iter().filter(|w| list.contains(&w.as_str())).count();
    let (en, nl) = (n(super::related::STOP_EN), n(super::related::STOP_NL));
    let (best, top, other) = if en >= nl { ("en", en, nl) } else { ("nl", nl, en) };
    (top >= 3 && top >= 2 * other).then_some(best)
}

/// A track's audio at 16 kHz that live transcription has not taken yet: (index of its first sample, the samples).
type Heard = Arc<Mutex<(usize, Vec<f32>)>>;
struct Track { stop: Arc<AtomicBool>, level: Arc<AtomicU32>, lost: Arc<AtomicBool>, heard: Heard, done: JoinHandle<Result<(), String>> }
/// What live transcription made of the recording so far. `closed` once Stop took it: a call that returns later is
/// thrown away, the final pass already covers that audio.
#[derive(Default)]
struct Live {
    lines: Vec<(usize, f32, f32, String)>, // track, start and end in seconds, text
    upto: Vec<usize>,                     // per track: the samples before this index are transcribed
    fresh: Vec<Value>,                    // lines the bar has not been sent yet
    gave_up: bool,                        // the model stalled: the rest waits for Stop
    language: Language,
    closed: bool,
}
struct Session {
    dir: PathBuf,
    tracks: Vec<(&'static str, Track)>,
    ticking: Arc<AtomicBool>,
    live: Arc<Mutex<Live>>,
    listened: mpsc::Receiver<()>, // closes when the live worker ended
    _tap: Option<tap::Tap>,
}

impl Session {
    fn halt(&self) {
        self.ticking.store(false, Relaxed);
        for (_, t) in &self.tracks { t.stop.store(true, Relaxed); }
    }
}

#[derive(Default)]
pub struct MeetingRec { session: Mutex<Option<Session>> }
/// Whether a meeting is being recorded now.
pub fn recording(app: &AppHandle) -> bool { app.state::<MeetingRec>().session.lock().unwrap().is_some() }

/// Relay quits while a meeting is recorded: the files are ended, and the next start offers the recording as a kept one.
pub fn quit(app: &AppHandle) {
    let Some(session) = app.state::<MeetingRec>().session.lock().unwrap().take() else { return };
    session.halt();
    for (_, t) in session.tracks { t.done.join().ok(); }
}

/// What a stream hands its track: some sound, or None when cpal stopped it (the device went or changed its rate).
type Sound = Option<Vec<f32>>;
/// Opens `device` for recording: the stream, what comes out of it and at which rate. The callback only hands the
/// samples over. An output device records what it plays: cpal opens WASAPI loopback for it on Windows.
fn open(device: &cpal::Device) -> Result<(cpal::Stream, mpsc::Receiver<Sound>, u32), String> {
    let config = device.default_input_config().or_else(|e| device.default_output_config().map_err(|_| e)).map_err(|e| denied(e.to_string()))?;
    if config.sample_format() != cpal::SampleFormat::F32 { return Err(format!("unsupported audio format {}", config.sample_format())); }
    let channels = config.channels() as usize;
    let (tx, rx) = mpsc::channel::<Sound>();
    let gone = tx.clone();
    let stream = device.build_input_stream(
        config.config(),
        move |data: &[f32], _: &cpal::InputCallbackInfo| {
            tx.send(Some(mono(data, channels))).ok();
        },
        move |e| {
            eprintln!("meeting: {e}");
            if matches!(e.kind(), cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated) { gone.send(None).ok(); }
        },
        None,
    ).map_err(|e| denied(e.to_string()))?;
    stream.play().map_err(|e| denied(e.to_string()))?;
    Ok((stream, rx, config.sample_rate()))
}

/// A track's file, a mono float WAV at the rate its first stream had, and what goes along with each sample written: the
/// loudest one for the meter and the live transcription's copy. The header is written every second, so the file opens
/// after a crash.
struct Sink { writer: hound::WavWriter<std::io::BufWriter<std::fs::File>>, rate: u32, fit: Option<Down>, down: Down, level: Arc<AtomicU32>, heard: Heard, flushed: Instant }
impl Sink {
    fn new(path: &Path, rate: u32, level: Arc<AtomicU32>, heard: Heard) -> Result<Self, String> {
        let spec = hound::WavSpec { channels: 1, sample_rate: rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let writer = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
        Ok(Sink { writer, rate, fit: None, down: Down::new(rate), level, heard, flushed: Instant::now() })
    }
    /// The stream after this comes in at `rate`: resampled to the file's when that is another.
    fn comes_at(&mut self, rate: u32) { self.fit = (rate != self.rate).then(|| Down::between(rate, self.rate)); }
    fn push(&mut self, chunk: &[f32]) -> Result<(), String> {
        let Some(fit) = &mut self.fit else { return self.write(chunk) };
        let mut fitted = vec![];
        fit.push(chunk, &mut fitted);
        self.write(&fitted)
    }
    fn write(&mut self, chunk: &[f32]) -> Result<(), String> {
        // a positive float orders like its bits
        self.level.fetch_max(chunk.iter().fold(0f32, |a, x| a.max(x.abs())).to_bits(), Relaxed);
        self.down.push(chunk, &mut self.heard.lock().unwrap().1);
        chunk.iter().try_for_each(|s| self.writer.write_sample(*s)).map_err(|e| e.to_string())?;
        if self.flushed.elapsed() >= Duration::from_secs(1) {
            self.writer.flush().map_err(|e| e.to_string())?;
            self.flushed = Instant::now();
        }
        Ok(())
    }
}

/// Records the device `find` gives into `path`, on a thread that owns the stream (it may not move threads). When the
/// device goes or changes its rate (a headset taken off), the thread asks `find` again until one opens and goes on in
/// the same file, with silence for the time between: what comes after keeps its time. `lost` is on until then.
fn track(find: impl Fn() -> Option<cpal::Device> + Send + 'static, path: PathBuf) -> Result<Track, String> {
    let (stop, level, heard, lost) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)), Heard::default(), Arc::new(AtomicBool::new(false)));
    let (stopped, loudest, hearing, gone) = (stop.clone(), level.clone(), heard.clone(), lost.clone());
    let (ready, started) = mpsc::channel();
    let done = std::thread::spawn(move || {
        let get = || find().ok_or_else(|| "no microphone".to_string()).and_then(|d| open(&d));
        let opened = get().and_then(|(stream, rx, rate)| Ok(((stream, rx), Sink::new(&path, rate, loudest, hearing)?)));
        let (input, mut sink) = match opened {
            Ok(v) => { ready.send(Ok(())).ok(); v }
            Err(e) => { ready.send(Err(e.clone())).ok(); return Err(e); }
        };
        let mut run = || -> Result<(), String> {
            let mut input = Some(input);
            let (mut since, mut filled) = (Instant::now(), 0); // when the device went, and the silence written for it
            while !stopped.load(Relaxed) {
                if let Some((_, rx)) = &input {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(Some(chunk)) => sink.push(&chunk)?,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => { input = None; gone.store(true, Relaxed); (since, filled) = (Instant::now(), 0); }
                    }
                    continue;
                }
                let again = get();
                let due = (since.elapsed().as_secs_f64() * sink.rate as f64) as usize;
                sink.write(&vec![0.0; due - filled])?;
                filled = due;
                match again {
                    Ok((stream, rx, rate)) => { sink.comes_at(rate); input = Some((stream, rx)); gone.store(false, Relaxed); }
                    Err(_) => std::thread::sleep(Duration::from_millis(500)),
                }
            }
            if let Some((stream, rx)) = input {
                drop(stream);
                for chunk in rx.try_iter().flatten() { sink.push(&chunk)?; }
            }
            Ok(())
        };
        let ran = run();
        if ran.is_err() { gone.store(true, Relaxed); } // a full disk: this side is not recorded either
        ran?;
        sink.writer.finalize().map_err(|e| e.to_string())
    });
    started.recv().map_err(|e| e.to_string())??;
    Ok(Track { stop, level, lost, heard, done })
}

/// The sizes in the header of a WAV whose writing never ended (a crash, before the header was written along) filled in:
/// zero while the samples are there, and nothing opens such a file. Any other file stays as it is.
fn repair(path: &Path) -> std::io::Result<()> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    let len = f.metadata()?.len();
    let mut riff = [0; 12];
    if len < 12 { return Ok(()); }
    f.read_exact(&mut riff)?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" { return Ok(()); }
    let mut at = 12;
    while at + 8 <= len {
        let mut head = [0; 8];
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(&mut head)?;
        let size = u32::from_le_bytes(head[4..].try_into().unwrap()) as u64;
        if &head[..4] == b"data" {
            let there = (len - at - 8) & !3; // whole samples: a track's are 4 bytes
            if size == 0 && there > 0 {
                f.seek(SeekFrom::Start(at + 4))?;
                f.write_all(&(there as u32).to_le_bytes())?;
                f.seek(SeekFrom::Start(4))?;
                f.write_all(&((at + there) as u32).to_le_bytes())?;
            }
            return Ok(());
        }
        at += 8 + size + size % 2;
    }
    Ok(())
}

/// Interleaved frames as one channel, their average.
fn mono(data: &[f32], channels: usize) -> Vec<f32> {
    data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect()
}

/// What the webview shows as the microphone being switched off for Relay (recording.ts): Windows answers an audio
/// client it refuses with E_ACCESSDENIED, which cpal passes on as "Access is denied. (os error 5)".
const MIC_OFF: &str = "microphone";
fn denied(e: String) -> String {
    if cfg!(windows) && e.contains("(os error 5)") { MIC_OFF.into() } else { e }
}

/// Linear interpolation down to 16 kHz as the samples arrive; the position carries over between chunks, so an hour
/// does not drift against the file afconvert makes at Stop. The composer's live text (dictation.rs) uses it too.
pub(crate) struct Down { step: f64, pos: f64, carry: Vec<f32> }
impl Down {
    pub(crate) fn new(rate: u32) -> Self { Self::between(rate, RATE as u32) }
    fn between(from: u32, to: u32) -> Self { Down { step: from as f64 / to as f64, pos: 0.0, carry: vec![] } }
    pub(crate) fn push(&mut self, chunk: &[f32], out: &mut Vec<f32>) {
        self.carry.extend_from_slice(chunk);
        while self.pos + 1.0 < self.carry.len() as f64 {
            let (j, f) = (self.pos as usize, self.pos.fract() as f32);
            out.push(self.carry[j] + (self.carry[j + 1] - self.carry[j]) * f);
            self.pos += self.step;
        }
        let used = (self.pos as usize).min(self.carry.len());
        self.carry.drain(..used);
        self.pos -= used as f64;
    }
}

/// What live transcription does next with a track's untranscribed tail.
#[derive(Debug, PartialEq)]
enum Next { Speech(usize, usize), Skip(usize), Wait }
/// The first window of `heard` that can no longer grow: one with a later window after it, or with more silence behind
/// it than a window bridges. A long silence is skipped, keeping its last seconds for speech that starts in them.
fn next(heard: &[f32]) -> Next {
    let wins = windows(speech_regions(heard));
    match wins.first() {
        Some(&(a, b)) if wins.len() > 1 || heard.len() - b.min(heard.len()) > WINDOW_PAUSE + RATE => Next::Speech(a, b.min(heard.len())),
        None if heard.len() > 30 * RATE => Next::Skip(heard.len() - 5 * RATE),
        _ => Next::Wait,
    }
}

/// Transcribes the tracks while they record, window by window, until `on` goes off or the model stalls. Lines go into
/// `live` (and its `fresh`, for the bar); the audio they cover leaves `heard`.
fn listen(app: AppHandle, heard: Vec<Heard>, live: Arc<Mutex<Live>>, on: Arc<AtomicBool>) {
    while on.load(Relaxed) {
        let mut took = false;
        for (t, track) in heard.iter().enumerate() {
            if !on.load(Relaxed) { return; }
            let (from, tail) = { let h = track.lock().unwrap(); (h.0, h.1.clone()) };
            let (text, used) = match next(&tail) {
                Next::Wait => continue,
                Next::Skip(n) => (None, n),
                Next::Speech(a, b) => match region_text(&app, false, &tail[a..b], live.lock().unwrap().language.0.clone()) {
                    Ok(Some(segments)) => (Some((from + a, segments)), b),
                    _ => { live.lock().unwrap().gave_up = true; return; }
                },
            };
            let mut l = live.lock().unwrap();
            if l.closed { return; }
            if let Some((at, segments)) = text {
                l.language.see(&segments.iter().map(|g| g.2.as_str()).collect::<Vec<_>>().join(" "));
                let at = at as f32 / RATE as f32;
                for (s, e, text) in segments {
                    let text = text.trim().to_string();
                    if text.is_empty() { continue; }
                    l.fresh.push(json!({ "at": at + s, "track": t, "text": text }));
                    l.lines.push((t, at + s, at + e, text));
                }
            }
            l.upto[t] = from + used;
            drop(l);
            let mut h = track.lock().unwrap();
            h.1.drain(..used);
            h.0 += used;
            took = true;
        }
        if !took { std::thread::sleep(Duration::from_secs(1)); }
    }
}

/// Starts recording: the microphone always, what the Mac plays when the tap works. `on_tick` gets the seconds and the
/// two levels (0..1) four times a second. `language` is the meeting's (see `Language`); `meeting` is kept in the folder
/// (`meeting.json`), so a retry after a failure still knows which meeting it is. Answers whether the Mac's audio is in it, and why not.
#[tauri::command]
pub fn meeting_record_start(app: AppHandle, state: State<MeetingRec>, language: Option<String>, meeting: Option<Value>, on_tick: Channel<Value>) -> Result<Value, String> {
    let mut session = state.session.lock().unwrap();
    if session.is_some() { return Err("already recording".into()); }
    super::dictation::meeting_model_ready(&app)?;
    super::dictation::fetch_diarizer(&app);
    let dir = recordings(&app)?.join(chrono::Local::now().format("%Y%m%d-%H%M%S").to_string());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if let Some(m) = &meeting { write_meta(&dir, m, language.as_deref())?; }
    if super::permissions::microphone_off() { return Err(MIC_OFF.into()); }
    let mut tracks = vec![("me", track(|| cpal::default_host().default_input_device(), dir.join("me.wav"))?)];
    let (system, why) = match tap::Tap::create() {
        Ok((tap, device)) => match track(move || Some(device.clone()), dir.join("others.wav")) {
            Ok(t) => { tracks.push(("others", t)); (Some(tap), None) }
            Err(e) => (None, Some(e)),
        },
        Err(e) => (None, Some(e)),
    };
    let ticking = Arc::new(AtomicBool::new(true));
    let levels: Vec<_> = tracks.iter().map(|(name, t)| (*name, t.level.clone(), t.lost.clone())).collect();
    let live = Arc::new(Mutex::new(Live { upto: vec![0; tracks.len()], language: Language(language), ..Default::default() }));
    let heard: Vec<Heard> = tracks.iter().map(|(_, t)| t.heard.clone()).collect();
    let (on, listening) = (ticking.clone(), live.clone());
    let (listener, listened) = mpsc::channel::<()>();
    std::thread::spawn(move || { listen(app, heard, listening, on); drop(listener); });
    let on = ticking.clone();
    let shown = live.clone();
    let started = Instant::now();
    std::thread::spawn(move || while on.load(Relaxed) {
        let mut tick = json!({ "secs": started.elapsed().as_secs() });
        for (name, level, _) in &levels { tick[*name] = json!(f32::from_bits(level.swap(0, Relaxed)).min(1.0)); }
        // the tracks that get nothing now: their device is gone and no other one opened yet
        tick["lost"] = levels.iter().filter(|(_, _, lost)| lost.load(Relaxed)).map(|(name, ..)| *name).collect();
        {
            let mut l = shown.lock().unwrap();
            if !l.fresh.is_empty() { tick["lines"] = Value::Array(std::mem::take(&mut l.fresh)); }
            tick["upto"] = json!(l.upto.iter().min().copied().unwrap_or(0) / RATE);
            if l.gave_up { tick["live"] = json!(false); }
        }
        if on_tick.send(tick).is_err() { break; }
        std::thread::sleep(Duration::from_millis(250));
    });
    let answer = json!({ "system": system.is_some(), "why": why });
    *session = Some(Session { dir, tracks, ticking, live, listened, _tap: system });
    Ok(answer)
}

/// What live transcription had when the recording stopped: its lines, per track how far they reach, and the language.
type Done = (Vec<(usize, f32, f32, String)>, Vec<usize>, Language);
fn end(state: &MeetingRec) -> Result<(PathBuf, Done), String> {
    let session = state.session.lock().unwrap().take().ok_or("not recording")?;
    session.halt();
    for (_, t) in session.tracks { t.done.join().map_err(|_| "a recording thread panicked".to_string())??; }
    // the window it is on is worth a few seconds' wait; a stalled call is not, the final pass redoes that audio
    session.listened.recv_timeout(Duration::from_secs(15)).ok();
    let mut l = session.live.lock().unwrap();
    l.closed = true;
    let heard = (std::mem::take(&mut l.lines), std::mem::take(&mut l.upto), std::mem::take(&mut l.language));
    Ok((session.dir, heard)) // the tap goes with the session
}

/// Stops and throws the recording away.
#[tauri::command]
pub fn meeting_record_cancel(state: State<MeetingRec>) -> Result<(), String> {
    let (dir, _) = end(&state)?;
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
}

/// Stops recording, then writes the audio and the transcript into the vault: `title` names the files, `me` and `others`
/// the two tracks' speakers in the transcript (`others` the attendee's name in a 1:1), `speaker` the word for a voice
/// the diarizer told apart ("Speaker" 1, 2…), `on_progress` how far the transcript is (see `write_out`). Answers the files' vault paths.
#[tauri::command]
pub async fn meeting_record_stop(app: AppHandle, state: State<'_, MeetingRec>, title: String, note: Option<String>, me: String, others: String, speaker: String, on_progress: Channel<Value>) -> Result<Value, String> {
    let (dir, heard) = end(&state)?;
    save(app, dir, title, note, [me, others, speaker], heard, on_progress).await
}

/// The recordings a failure kept (one that worked or was cancelled is gone), newest first: what a restart finds
/// again, as {folder, meeting} (the meeting from `meeting.json`, null for an older recording). Not the one being recorded.
#[tauri::command]
pub fn meeting_kept(app: AppHandle, state: State<MeetingRec>) -> Result<Vec<Value>, String> {
    let busy = state.session.lock().unwrap().as_ref().map(|s| s.dir.clone());
    let root = recordings(&app)?;
    Ok(kept(&root, busy.as_deref()).into_iter().map(|f| json!({ "meeting": read_meta(&root.join(&f)), "folder": f })).collect())
}

/// Throws away a recording a failure kept, `folder` one of `meeting_kept`'s: the bar's Discard.
#[tauri::command]
pub fn meeting_kept_discard(app: AppHandle, state: State<MeetingRec>, folder: String) -> Result<(), String> {
    let dir = recordings(&app)?.join(&folder);
    // only a folder this app made (its name is a start time, no path), and not the one being recorded
    if started(&dir).is_none() || !dir.join("me.wav").is_file() { return Err("no kept recording".into()); }
    if state.session.lock().unwrap().as_ref().is_some_and(|s| s.dir == dir) { return Err("still recording".into()); }
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
}

const META: &str = "meeting.json";
/// The meeting a recording is of, with its language, next to the audio.
fn write_meta(dir: &Path, meeting: &Value, language: Option<&str>) -> Result<(), String> {
    let mut m = meeting.clone();
    m["language"] = json!(language);
    std::fs::write(dir.join(META), m.to_string()).map_err(|e| e.to_string())
}
fn read_meta(dir: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join(META)).ok()?).ok()
}

fn recordings(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("recordings"))
}

fn kept(root: &Path, busy: Option<&Path>) -> Vec<String> {
    // the folders are named by their start time, so by name is by age
    let mut all: Vec<String> = std::fs::read_dir(root).into_iter().flatten().flatten()
        .filter(|e| e.path().join("me.wav").is_file() && Some(e.path().as_path()) != busy)
        .filter_map(|e| e.file_name().into_string().ok()).collect();
    all.sort_by(|a, b| b.cmp(a));
    all
}

/// Writes out the recording a failure kept, `folder` one of `meeting_kept`'s, as `meeting_record_stop`.
#[tauri::command]
pub async fn meeting_record_retry(app: AppHandle, state: State<'_, MeetingRec>, folder: String, title: String, note: Option<String>, me: String, others: String, speaker: String, on_progress: Channel<Value>) -> Result<Value, String> {
    if state.session.lock().unwrap().is_some() { return Err("already recording".into()); }
    let dir = recordings(&app)?.join(&folder);
    // only a folder this app made: its name is a start time, no path
    if started(&dir).is_none() || !dir.join("me.wav").is_file() { return Err("no kept recording".into()); }
    let meta = read_meta(&dir);
    let language = Language(meta.as_ref().and_then(|m| m["language"].as_str().map(str::to_string)));
    // an imported recording keeps the label it was given, not the microphone's
    let me = meta.as_ref().and_then(|m| m["speaker"].as_str().map(str::to_string)).unwrap_or(me);
    save(app, dir, title, note, [me, others, speaker], (vec![], vec![], language), on_progress).await
}

/// Attaches an audio file recorded elsewhere to `meeting`: a recordings folder named by the meeting's start, the file as
/// its one track (`me.wav`, so a failure is a kept recording like any other), then written out as `meeting_record_stop`.
/// The track is a stranger's voices, not the microphone: `speaker` names every line (numbered when the diarizer hears
/// several), and with no second track the echo check has nothing to drop. `speaker` goes into `meeting.json`, so a retry
/// keeps it.
#[tauri::command]
pub async fn meeting_import(app: AppHandle, state: State<'_, MeetingRec>, path: String, language: Option<String>, mut meeting: Value, title: String, note: Option<String>, speaker: String, on_progress: Channel<Value>) -> Result<Value, String> {
    if state.session.lock().unwrap().is_some() { return Err("already recording".into()); }
    let dir = import_dir(&recordings(&app)?, meeting["start"].as_str())?;
    meeting["speaker"] = json!(speaker);
    let (from, d, l) = (PathBuf::from(path), dir.clone(), language.clone());
    let made = tauri::async_runtime::spawn_blocking(move || {
        write_meta(&d, &meeting, l.as_deref())?;
        import_wav(&from, &d.join("me.wav"))
    }).await.map_err(|e| e.to_string())?;
    // nothing to keep when the file could not be read
    if let Err(e) = made { std::fs::remove_dir_all(&dir).ok(); return Err(e); }
    save(app, dir, title, note, [speaker.clone(), String::new(), speaker], (vec![], vec![], Language(language)), on_progress).await
}

/// A new recordings folder named by `start` (an ISO time, now when it is not one), a second on when that is taken.
fn import_dir(root: &Path, start: Option<&str>) -> Result<PathBuf, String> {
    let mut at = start.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map_or_else(|| chrono::Local::now().naive_local(), |t| t.with_timezone(&chrono::Local).naive_local());
    loop {
        let dir = root.join(at.format("%Y%m%d-%H%M%S").to_string());
        if !dir.exists() {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            return Ok(dir);
        }
        at += chrono::Duration::seconds(1);
    }
}

/// The picked file as the 16 kHz mono WAV the pipeline reads: afconvert takes whatever Core Audio plays (m4a, mp3, wav,
/// aac, caf, aiff, and the audio of mp4 and mov).
#[cfg(target_os = "macos")]
fn import_wav(from: &Path, to: &Path) -> Result<(), String> {
    afconvert(&["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"], from, to)
}
/// Windows has no converter: a WAV, which `read_16k` takes at any rate.
#[cfg(not(target_os = "macos"))]
fn import_wav(from: &Path, to: &Path) -> Result<(), String> {
    hound::WavReader::open(from).map_err(|e| e.to_string())?;
    std::fs::copy(from, to).map(drop).map_err(|e| e.to_string())
}

/// When a recording started: its folder's name.
fn started(dir: &Path) -> Option<chrono::NaiveDateTime> {
    chrono::NaiveDateTime::parse_from_str(&dir.file_name()?.to_string_lossy(), "%Y%m%d-%H%M%S").ok()
}

async fn save(app: AppHandle, dir: PathBuf, title: String, note: Option<String>, names: [String; 3], heard: Done, on_progress: Channel<Value>) -> Result<Value, String> {
    let vault = super::need_vault(&app.state::<super::App>())?;
    let keep_audio = app.state::<super::App>().settings.lock().unwrap()["voice"]["keepAudio"] != false;
    let work = dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let [me, others, speaker] = &names;
        let done = write_out(&app, &work, Path::new(&vault), &title, note.as_deref(), [me, others], speaker, keep_audio, heard, &on_progress);
        // kept when it failed, so nothing is lost: the error says where it is
        match done {
            Ok(v) => { std::fs::remove_dir_all(&work).ok(); Ok(v) }
            Err(e) => {
                // renamed while it recorded: a retry after a restart reads the title from meeting.json
                if let Some(mut m) = read_meta(&work) { m["title"] = json!(title); std::fs::write(work.join(META), m.to_string()).ok(); }
                Err(format!("{e} (the recording is kept in {})", work.display()))
            }
        }
    }).await.map_err(|e| e.to_string())?
}

#[cfg(target_os = "macos")]
fn afconvert(args: &[&str], from: &Path, to: &Path) -> Result<(), String> {
    let ok = std::process::Command::new("afconvert").args(args).arg(from).arg(to).status().map_err(|e| e.to_string())?.success();
    if ok { Ok(()) } else { Err(format!("afconvert could not convert {}", from.display())) }
}

/// What the transcript says where a stretch could not be transcribed.
const SKIPPED: &str = "[this stretch could not be transcribed]";
/// A stretch is at most 25 s of audio: a few seconds on Metal, so this is a call that will not return.
const STALL: Duration = Duration::from_secs(120);

/// `f` on a thread of its own; None when it did not answer within `limit`. The thread is left behind: whisper.cpp
/// waited on a Metal command buffer that never completed after a sleep, and nothing aborted that; ggml under
/// transcribe.cpp has the same Metal backend, so the guard stays. It keeps the model it holds, a few hundred MB, until
/// Relay quits; a wake does not free it.
fn within<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || { tx.send(f()).ok(); });
    rx.recv_timeout(limit).ok()
}

/// What a window says, as (start, end, text) in seconds from the window's start: the model's segments, or the whole
/// window as one when it gives none. When the call stalls the model is dropped from its slot (see
/// `with_meeting_model`), so the second try loads a fresh one; None when that stalls too. `final_pass`: with the final
/// model.
fn region_text(app: &AppHandle, final_pass: bool, samples: &[f32], language: Option<String>) -> Result<Option<Vec<(f32, f32, String)>>, String> {
    let len = samples.len() as f32 / RATE as f32;
    for _ in 0..2 {
        let (app, samples, language) = (app.clone(), samples.to_vec(), language.clone());
        let done = within(STALL, move || super::dictation::with_meeting_model(&app, final_pass, language, |model, language|
            model.transcribe(&samples, language).map(|heard| match heard.segments {
                segs if !segs.is_empty() => segs,
                _ => vec![(0.0, len, heard.text)],
            })));
        if let Some(done) = done { return done.map(Some); }
        eprintln!("meeting: a stretch did not transcribe within {STALL:?}");
    }
    Ok(None)
}

/// `heard`: what live transcription already did (lines, and per track where they end); only the rest is transcribed,
/// but for a track the diarizer splits into voices, which is transcribed again on their turns (`speaker` and a number).
/// With a final model all of it is transcribed again with that (see the top), the live lines only when that fails.
/// `progress` gets {share 0..1, done and total windows, model: the final one or null}.
/// The transcript goes next to the meeting notes (a note of its own, `note` the meeting note's name it belongs to), the
/// audio into the attachments, both in the folders `homes` gives for the recording's year.
#[allow(clippy::too_many_arguments)]
fn write_out(app: &AppHandle, dir: &Path, vault: &Path, title: &str, note: Option<&str>, speakers: [&str; 2], speaker: &str, keep_audio: bool, heard: Done, progress: &Channel<Value>) -> Result<Value, String> {
    // each track as Parakeet takes it: 16 kHz mono 16-bit (shared, the diarizer reads it on a thread of its own)
    let mut tracks = vec![];
    for (i, name) in ["me", "others"].iter().enumerate() {
        let raw = dir.join(format!("{name}.wav"));
        if !raw.is_file() { continue; }
        repair(&raw).map_err(|e| e.to_string())?;
        tracks.push((speakers[i], Arc::new(at_16k(dir, name, &raw)?)));
    }
    // named by when the recording started (its folder's name), so a retry later in the day keeps the meeting's time
    let started = started(dir).unwrap_or_else(|| chrono::Local::now().naive_local());
    let year = started.format("%Y").to_string();
    let (notes, files) = (crate::homes::home(vault, "meeting", &year), crate::homes::home(vault, "attachments", &year));
    for f in [&notes, &files] { std::fs::create_dir_all(f).map_err(|e| e.to_string())?; }
    let stem = free_stem(&notes, &files, &format!("{} {}", started.format("%Y-%m-%d %H%M"), safe_name(title)));
    // the speech of both tracks in windows of up to 25 s, transcribed in turn: one model call per window, not per
    // stretch (whisper pays for a full 30 s window on every call, and most stretches are a second or two)
    let (done, upto, mut language) = heard;
    // a track that hardly said anything is left out of the transcript and the audio: the Mac's in a meeting in the
    // room (a notification or two), the microphone's when you only listened
    let used: Vec<bool> = tracks.iter().map(|(_, s)| said_something(s)).collect();
    // who spoke when: per track its voices' turns, none for a track of one voice
    let parted = split_voices(&tracks, &used, |samples, limit| {
        let dir = super::dictation::diarizer(app)?;
        match within(limit, move || super::dictation::diarize(&dir, &samples)) {
            Some(Ok(turns)) => Some(turns),
            Some(Err(e)) => { eprintln!("meeting: diarization failed: {e}"); None }
            None => { eprintln!("meeting: diarization did not finish within {limit:?}"); None }
        }
    });
    let names = voice_names(&parted, speaker);
    let tell = |done: usize, total: usize, model: Option<&str>| {
        let share = if total == 0 { 1.0 } else { done as f64 / total as f64 };
        progress.send(json!({ "share": share, "done": done, "total": total, "model": model })).ok();
    };
    let final_pass = match super::dictation::final_model(app) {
        Some((id, true)) => Some(id),
        Some((id, false)) => { eprintln!("meeting: the final model {id} is not downloaded, the live transcript is kept"); None }
        None => None,
    };
    let lines = final_or_live(&tracks, &used, &parted, &names, (done, upto), &mut language, final_pass,
        &mut |samples, language| region_text(app, true, samples, language),
        &mut |samples, language| region_text(app, false, samples, language), &tell)?;
    if let Some(id) = final_pass { super::dictation::unload_model(app, id); }
    // the audio only once the transcript worked, so a failure leaves nothing in the vault and a retry no second copy
    let audio = if keep_audio {
        let mixed = dir.join("mixed.wav");
        // all of them when none said anything, so the audio is still there to listen to
        let heard: Vec<&[f32]> = tracks.iter().zip(&used).filter(|(_, u)| **u || !used.contains(&true)).map(|((_, s), _)| s.as_slice()).collect();
        write_mix(&mixed, &heard)?;
        let kept = files.join(format!("{stem}.{AUDIO}"));
        #[cfg(target_os = "macos")]
        afconvert(&["-f", "m4af", "-d", "aac", "-b", "48000"], &mixed, &kept)?;
        // ponytail: no AAC encoder without Media Foundation's COM sink writer, so the 16 kHz mix as it is, ~115 MB an hour
        #[cfg(not(target_os = "macos"))]
        std::fs::copy(&mixed, &kept).map_err(|e| e.to_string())?;
        Some(kept)
    } else { None };
    let md = notes.join(format!("{stem}.transcript.md"));
    let lines = drop_echo(lines);
    let voices = lines.iter().map(|l| l.who).collect::<std::collections::HashSet<_>>().len();
    std::fs::write(&md, format!("{}# {title}\n\n{}", transcript_front(note, voices), transcript(lines))).map_err(|e| e.to_string())?;
    let rel = |p: &Path| p.strip_prefix(vault).unwrap_or(p).to_string_lossy().to_string();
    let seconds = tracks.iter().map(|(_, s)| s.len()).max().unwrap_or(0) / RATE;
    Ok(json!({ "audio": audio.as_deref().map(rel), "transcript": rel(&md), "seconds": seconds, "language": language.0 }))
}

/// A transcript note's frontmatter: its type, the meeting note it belongs to when there is one, and how many speakers
/// its lines name (the meeting note's agent maps `Speaker n` to the attendees from it).
fn transcript_front(note: Option<&str>, speakers: usize) -> String {
    let meeting = note.filter(|n| !n.trim().is_empty()).map(|n| format!("meeting: {}\n", serde_json::to_string(&format!("[[{}]]", n.trim())).unwrap()));
    format!("---\ntype: Transcript\n{}speakers: {speakers}\n---\n", meeting.unwrap_or_default())
}
/// A title as a file name: no characters Obsidian or the Mac refuse in one.
fn safe_name(title: &str) -> String {
    let name: String = title.chars().map(|c| if "/\\:*?\"<>|#^[]".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { "Meeting".into() } else { name.chars().take(80).collect() }
}
fn free_stem(notes: &Path, files: &Path, stem: &str) -> String {
    let taken = |s: &str| notes.join(format!("{s}.transcript.md")).exists() || files.join(format!("{s}.{AUDIO}")).exists();
    (1..).map(|n| if n == 1 { stem.to_string() } else { format!("{stem} ({n})") }).find(|s| !taken(s)).unwrap()
}

/// The kept audio's extension: AAC on the Mac (afconvert), the WAV itself elsewhere.
const AUDIO: &str = if cfg!(target_os = "macos") { "m4a" } else { "wav" };

/// A track as the models take it, 16 kHz mono: afconvert on the Mac, which every Mac has.
#[cfg(target_os = "macos")]
fn at_16k(dir: &Path, name: &str, raw: &Path) -> Result<Vec<f32>, String> {
    let wav = dir.join(format!("{name}-16k.wav"));
    afconvert(&["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"], raw, &wav)?;
    read_16k(&wav)
}
/// A track as the models take it, 16 kHz mono: read and resampled here, Windows has no afconvert.
#[cfg(not(target_os = "macos"))]
fn at_16k(_: &Path, _: &str, raw: &Path) -> Result<Vec<f32>, String> { read_16k(raw) }

/// A WAV that `track` wrote (mono float at the device's rate, any channels taken as their average) or afconvert made
/// (16-bit), at 16 kHz.
fn read_16k(path: &Path) -> Result<Vec<f32>, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>(),
        hound::SampleFormat::Int => {
            let full = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|s| s as f32 / full)).collect::<Result<_, _>>()
        }
    }.map_err(|e| e.to_string())?;
    Ok(super::dictation::resample(&mono(&samples, spec.channels.max(1) as usize), spec.sample_rate, RATE as u32))
}

fn write_mix(path: &Path, tracks: &[&[f32]]) -> Result<(), String> {
    let spec = hound::WavSpec { channels: 1, sample_rate: RATE as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    let len = tracks.iter().map(|t| t.len()).max().unwrap_or(0);
    for i in 0..len {
        let s: f32 = tracks.iter().filter_map(|t| t.get(i)).sum();
        w.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

/// The stretches of speech in 16 kHz audio, as sample ranges: 30 ms frames above the track's own noise floor, gaps under 0.8 s bridged, at most 25 s each (what the models take in one go), 150 ms of margin.
/// ponytail: cut at the frame count, not at the quietest moment; Silero VAD if words get split mid-way.
pub(crate) fn speech_regions(s: &[f32]) -> Vec<(usize, usize)> {
    const FRAME: usize = 480;
    const GAP: usize = 26; // 0.8 s
    const MAX: usize = 833; // 25 s
    let rms: Vec<f32> = s.chunks(FRAME).map(|f| (f.iter().map(|x| x * x).sum::<f32>() / f.len() as f32).sqrt()).collect();
    if rms.is_empty() { return vec![]; }
    let mut sorted = rms.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    // three times the noise floor, but never above half the loud parts: a track that is speech throughout has no floor
    let (floor, loud) = (sorted[sorted.len() / 10], sorted[sorted.len() * 9 / 10]);
    let threshold = (floor * 3.0).min(loud * 0.5).max(0.005);
    let mut out = vec![];
    let (mut start, mut last) = (None::<usize>, 0);
    for (i, &r) in rms.iter().enumerate() {
        if r < threshold { continue; }
        match start {
            Some(st) if i - last > GAP || i - st >= MAX => { out.push((st, last + 1)); start = Some(i); }
            None => start = Some(i),
            _ => {}
        }
        last = i;
    }
    if let Some(st) = start { out.push((st, last + 1)); }
    out.into_iter()
        .filter(|(a, b)| b - a >= 10) // under 300 ms is a click, not a word
        .map(|(a, b)| (a.saturating_sub(5) * FRAME, ((b + 5) * FRAME).min(s.len())))
        .collect()
}

/// Whether a track holds at least 5 s of speech in all: less is a few sounds, not someone talking.
fn said_something(s: &[f32]) -> bool {
    speech_regions(s).iter().map(|(a, b)| b - a).sum::<usize>() >= 5 * RATE
}

/// The stretches of one track joined into windows for the model: the next one joins while the pause before it is at
/// most 5 s and the window stays within 25 s (what whisper takes in one go, its window is 30 s).
const WINDOW_PAUSE: usize = 5 * RATE;
const WINDOW_MAX: usize = 25 * RATE;
fn windows(regions: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = vec![];
    for (a, b) in regions {
        match out.last_mut() {
            Some(w) if a <= w.1 + WINDOW_PAUSE && b - w.0 <= WINDOW_MAX => w.1 = b,
            _ => out.push((a, b)),
        }
    }
    out
}

/// The transcript's lines from the tracks: the live lines of a track of one voice, and the rest of it cut on its
/// silences; a track split into voices (`parted`, named by `names`) all again, cut on their turns, each window one voice.
/// `hear` is what a window says (`region_text`: None when it stalled), `progress` the windows done and their number,
/// before the first and after each.
#[allow(clippy::too_many_arguments)]
fn lines_of<'a>(
    tracks: &'a [(&'a str, Arc<Vec<f32>>)], used: &[bool], parted: &[Vec<Turn>], names: &'a [Vec<String>], done: Vec<(usize, f32, f32, String)>,
    upto: &[usize], language: &mut Language, hear: &mut Hear,
    progress: &dyn Fn(usize, usize),
) -> Result<Vec<Line<'a>>, String> {
    let regions: Vec<(usize, (usize, usize), &str)> = tracks.iter().enumerate().filter(|(t, _)| used[*t]).flat_map(|(t, (who, s))| {
        if !parted[t].is_empty() {
            return turn_windows(s, &parted[t]).into_iter().map(|(a, b, v)| (t, (a, b), names[t][v].as_str())).collect::<Vec<_>>();
        }
        let from = upto.get(t).copied().unwrap_or(0).min(s.len());
        windows(speech_regions(&s[from..])).into_iter().map(|(a, b)| (t, (from + a, from + b), *who)).collect()
    }).collect();
    let mut lines: Vec<Line> = done.into_iter().filter(|(t, ..)| *t < tracks.len() && used[*t] && parted[*t].is_empty())
        .map(|(t, at, end, text)| Line { at, end, mic: t == 0, who: tracks[t].0, text }).collect();
    let mut stalled = 0;
    progress(0, regions.len());
    for (n, (t, (a, b), who)) in regions.iter().enumerate() {
        let secs = |i: usize| i as f32 / RATE as f32;
        let segments = match hear(&tracks[*t].1[*a..*b], language.0.clone())? {
            Some(segments) => { stalled = 0; segments }
            // two windows in a row means the model is gone, not one unlucky call: keep the recording, try later
            None if stalled >= 1 => return Err("the speech model stopped answering, try again later".into()),
            None => { stalled += 1; vec![(0.0, secs(b - a), SKIPPED.into())] }
        };
        language.see(&segments.iter().map(|g| g.2.as_str()).collect::<Vec<_>>().join(" "));
        // a line per segment at its own time, so turns between the tracks and the echo check stay as fine as before
        for (from, to, text) in segments {
            let text = text.trim();
            if !text.is_empty() { lines.push(Line { at: secs(*a) + from, end: secs(*a) + to, mic: *t == 0, who, text: text.to_string() }); }
        }
        progress(n + 1, regions.len());
    }
    Ok(lines)
}

/// What a window says, as `region_text` answers.
type Hear<'h> = dyn FnMut(&[f32], Option<String>) -> Result<Option<Vec<(f32, f32, String)>>, String> + 'h;

/// The transcript's lines: with the final model `final_pass` (`final_hear`), every track again over its whole length and
/// the live lines (`live`: lines, per track where they end) left out; without one, or when that fails or a window of it
/// stalls, as before (`lines_of` on the live lines, `live_hear`). `tell` gets the windows done, their number, and the
/// final model while it runs. Each pass's time goes to the log.
#[allow(clippy::too_many_arguments)]
fn final_or_live<'a>(
    tracks: &'a [(&'a str, Arc<Vec<f32>>)], used: &[bool], parted: &[Vec<Turn>], names: &'a [Vec<String>],
    live: (Vec<(usize, f32, f32, String)>, Vec<usize>), language: &mut Language, final_pass: Option<&str>,
    final_hear: &mut Hear, live_hear: &mut Hear, tell: &dyn Fn(usize, usize, Option<&str>),
) -> Result<Vec<Line<'a>>, String> {
    let secs = tracks.iter().map(|(_, s)| s.len()).max().unwrap_or(0) as f32 / RATE as f32;
    let timed = |what: &str, started: Instant| {
        let took = started.elapsed().as_secs_f32();
        eprintln!("meeting: {what}: {secs:.0} s of audio in {took:.1} s (RTF {:.3})", took / secs.max(1.0));
    };
    if let Some(id) = final_pass {
        let started = Instant::now();
        let mut heard_in = Language(language.0.clone());
        // a window that stalls ends the final pass: the live lines are better than a gap
        let mut hear = |samples: &[f32], language: Option<String>| match final_hear(samples, language)? {
            Some(segments) => Ok(Some(segments)),
            None => Err("it stopped answering".to_string()),
        };
        match lines_of(tracks, used, parted, names, vec![], &[], &mut heard_in, &mut hear, &|d, n| tell(d, n, Some(id))) {
            Ok(lines) => {
                timed(&format!("final transcript with {id}"), started);
                *language = heard_in;
                return Ok(lines);
            }
            Err(e) => eprintln!("meeting: the final transcript with {id} failed ({e}), the live transcript is kept"),
        }
    }
    let started = Instant::now();
    let lines = lines_of(tracks, used, parted, names, live.0, &live.1, language, live_hear, &|d, n| tell(d, n, None))?;
    timed("the rest after the live transcript", started);
    Ok(lines)
}

/// A voice's turn in a track, in samples: from, to, and the voice (0.., in the order the voices first spoke).
type Turn = (usize, usize, usize);
/// A voice the diarizer found with less speech than this in all is not someone: a cough, a door, a bit split off
/// someone else's voice.
const MIN_VOICE: usize = 3 * RATE;
/// A voice on the microphone with at least this share of its turns under the Mac's speech is the speakers heard back
/// (no headphones), not someone in the room.
const ECHO: f32 = 0.7;

/// The diarizer's turns (`(from ms, to ms, speaker)`) as the voices that count: MIN_VOICE of speech, and on the
/// microphone not an echo of `heard` (the Mac's speech, empty for any other track). Numbered from 0 in the order they
/// first spoke. A turn of a voice that does not count goes to the counted voice whose turn is nearest in time, so its
/// words are still transcribed (an echo's are then dropped by `drop_echo`, as before). Sorted by start.
fn voices(turns: &[super::dictation::SpeakerTurn], heard: &[(usize, usize)]) -> Vec<Turn> {
    let at = |ms: i64| usize::try_from(ms).unwrap_or(0) * (RATE / 1000);
    let turns: Vec<(usize, usize, i32)> = turns.iter().map(|&(a, b, v)| (at(a), at(b), v)).filter(|(a, b, _)| b > a).collect();
    let mut ids: Vec<i32> = turns.iter().map(|t| t.2).collect();
    ids.sort_unstable();
    ids.dedup();
    let overlap = |a: usize, b: usize| heard.iter().map(|&(x, y)| b.min(y).saturating_sub(a.max(x))).sum::<usize>();
    let mut counted: Vec<(usize, i32)> = ids.into_iter().filter_map(|id| {
        let mine = turns.iter().filter(|t| t.2 == id);
        let total: usize = mine.clone().map(|t| t.1 - t.0).sum();
        let echoed: usize = mine.clone().map(|t| overlap(t.0, t.1)).sum();
        let first = mine.map(|t| t.0).min()?;
        (total >= MIN_VOICE && (echoed as f32) < ECHO * total as f32).then_some((first, id))
    }).collect();
    counted.sort_unstable();
    let index = |id: i32| counted.iter().position(|c| c.1 == id);
    let kept: Vec<Turn> = turns.iter().filter_map(|&(a, b, v)| index(v).map(|i| (a, b, i))).collect();
    let mut out: Vec<Turn> = turns.iter().filter_map(|&(a, b, v)| match index(v) {
        Some(i) => Some((a, b, i)),
        None => kept.iter().min_by_key(|k| if k.1 < a { a - k.1 } else { k.0.saturating_sub(b) }).map(|k| (a, b, k.2)),
    }).collect();
    out.sort_unstable();
    out
}

/// How many voices `turns` has.
fn voice_count(turns: &[Turn]) -> usize { turns.iter().map(|t| t.2 + 1).max().unwrap_or(0) }

/// The windows for the model on a track's turns, each one voice: a turn joins the same voice's turn before it when
/// nobody else spoke between them, the pause is at most WINDOW_PAUSE and the window stays within WINDOW_MAX. A turn that
/// starts before the one before it ended starts at its end (talking over each other is transcribed once, under whoever
/// started), and what is left of it under 0.3 s is dropped. A turn longer than a window is cut on its silences.
fn turn_windows(s: &[f32], turns: &[Turn]) -> Vec<(usize, usize, usize)> {
    let mut merged: Vec<Turn> = vec![];
    let mut end = 0;
    for &(a, b, v) in turns {
        let (a, b) = (a.max(end).min(s.len()), b.min(s.len()));
        if b < a + RATE * 3 / 10 { continue; }
        end = end.max(b);
        match merged.last_mut() {
            Some(w) if w.2 == v && a <= w.1 + WINDOW_PAUSE && b - w.0 <= WINDOW_MAX => w.1 = b,
            _ => merged.push((a, b, v)),
        }
    }
    merged.into_iter().flat_map(|(a, b, v)| {
        if b - a <= WINDOW_MAX { return vec![(a, b, v)]; }
        windows(speech_regions(&s[a..b])).into_iter().map(|(x, y)| (a + x, a + y, v)).collect()
    }).collect()
}

/// Who spoke when, per track in use: its voices' turns when the diarizer hears two or more, else none (one voice, the
/// track's own name). `diarize` runs the diarizer on a track within a time limit, None without one (`voice.diarize` off,
/// not downloaded) or when it fails or stalls: a save never fails on it, the transcript is then as before.
fn split_voices(tracks: &[(&str, Arc<Vec<f32>>)], used: &[bool], diarize: impl Fn(Arc<Vec<f32>>, Duration) -> Option<Vec<super::dictation::SpeakerTurn>>) -> Vec<Vec<Turn>> {
    // the Mac's speech, for the echo check on the microphone
    let heard = if used.get(1) == Some(&true) { speech_regions(&tracks[1].1) } else { vec![] };
    tracks.iter().enumerate().map(|(t, (_, s))| {
        if !used[t] { return vec![]; }
        // seconds on Metal for an hour; a CPU is slower, so the limit grows with the audio
        let limit = STALL + Duration::from_secs((s.len() / RATE / 4) as u64);
        let Some(turns) = diarize(s.clone(), limit) else { return vec![] };
        let found = voices(&turns, if t == 0 { &heard } else { &[] });
        if voice_count(&found) >= 2 { found } else { vec![] }
    }).collect()
}

/// The names of each track's voices: `speaker` and a number, counted on across the tracks (the microphone's first),
/// so two tracks never share one. A track of one voice has none, its lines keep the track's name.
fn voice_names(parted: &[Vec<Turn>], speaker: &str) -> Vec<Vec<String>> {
    let mut next = 0;
    parted.iter().map(|turns| (0..voice_count(turns)).map(|_| { next += 1; format!("{speaker} {next}") }).collect()).collect()
}

/// A transcribed stretch: when (seconds), from which track, and what was said.
struct Line<'a> { at: f32, end: f32, mic: bool, who: &'a str, text: String }

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 1).map(str::to_lowercase).collect()
}
/// Drops what the microphone heard from the speakers: a microphone stretch whose words are mostly in what the others
/// said at the same time (1.5 s either side, for the room's delay). With headphones nothing matches; your own words
/// said over someone else's differ from theirs, so they stay. Works for any speaker, no output device detection.
fn drop_echo(lines: Vec<Line>) -> Vec<Line> {
    let others: Vec<(f32, f32, Vec<String>)> = lines.iter().filter(|l| !l.mic).map(|l| (l.at, l.end, words(&l.text))).collect();
    lines.into_iter().filter(|line| {
        if !line.mic { return true; }
        let mine = words(&line.text);
        let heard: std::collections::HashSet<&String> = others.iter()
            .filter(|(at, end, _)| *at <= line.end + 1.5 && *end >= line.at - 1.5)
            .flat_map(|(_, _, w)| w).collect();
        let echoed = mine.iter().filter(|w| heard.contains(w)).count();
        mine.is_empty() || (echoed as f32) < 0.6 * mine.len() as f32
    }).collect()
}

/// The transcript in time order, one paragraph per turn: a speaker's stretches that follow each other are joined.
fn transcript(mut lines: Vec<Line>) -> String {
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut turns: Vec<(f32, &str, String)> = vec![];
    for Line { at, who, text, .. } in lines {
        match turns.last_mut() {
            Some(turn) if turn.1 == who => { turn.2.push(' '); turn.2.push_str(&text); }
            _ => turns.push((at, who, text)),
        }
    }
    turns.iter().map(|(at, who, text)| {
        let s = *at as u32;
        format!("**[{:02}:{:02}] {who}:** {text}\n\n", s / 60, s % 60)
    }).collect()
}

#[cfg(target_os = "macos")]
mod tap {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::AllocAnyThread;
    use objc2_core_audio::*;
    use objc2_core_foundation::{CFDictionary, CFString};
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};
    use cpal::traits::{DeviceTrait, HostTrait};
    use std::ffi::{c_void, CStr};
    use std::ptr::NonNull;

    /// A process tap on everything the Mac plays, inside a private aggregate device that cpal records like a
    /// microphone. Both go when it drops.
    pub struct Tap { tap: AudioObjectID, device: AudioObjectID }
    impl Drop for Tap {
        fn drop(&mut self) {
            unsafe {
                AudioHardwareDestroyAggregateDevice(self.device);
                AudioHardwareDestroyProcessTap(self.tap);
            }
        }
    }

    fn key(c: &CStr) -> Retained<NSString> { NSString::from_str(c.to_str().unwrap()) }
    fn dict(pairs: &[(&CStr, &AnyObject)]) -> Retained<NSDictionary<NSString, AnyObject>> {
        let keys: Vec<_> = pairs.iter().map(|(k, _)| key(k)).collect();
        NSDictionary::from_slices(&keys.iter().map(|k| &**k).collect::<Vec<_>>(), &pairs.iter().map(|(_, v)| *v).collect::<Vec<_>>())
    }

    /// The default output device's UID: the aggregate's clock.
    unsafe fn output_uid() -> Result<Retained<NSString>, String> {
        let mut addr = AudioObjectPropertyAddress { mSelector: kAudioHardwarePropertyDefaultSystemOutputDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain };
        let mut device: AudioObjectID = 0;
        let mut size = size_of::<AudioObjectID>() as u32;
        let st = AudioObjectGetPropertyData(kAudioObjectSystemObject as u32, NonNull::from(&addr), 0, std::ptr::null(), NonNull::from(&mut size), NonNull::from(&mut device).cast::<c_void>());
        if st != 0 { return Err(format!("no output device ({st})")); }
        addr.mSelector = kAudioDevicePropertyDeviceUID;
        let mut uid: *const CFString = std::ptr::null();
        let mut size = size_of::<*const CFString>() as u32;
        let st = AudioObjectGetPropertyData(device, NonNull::from(&addr), 0, std::ptr::null(), NonNull::from(&mut size), NonNull::from(&mut uid).cast::<c_void>());
        if st != 0 || uid.is_null() { return Err(format!("no output device UID ({st})")); }
        // the property hands over a +1 CFString, toll-free an NSString
        Retained::from_raw(uid as *mut NSString).ok_or_else(|| "no output device UID".into())
    }

    impl Tap {
        pub fn create() -> Result<(Tap, cpal::Device), String> {
            unsafe {
                let desc = CATapDescription::initMonoGlobalTapButExcludeProcesses(CATapDescription::alloc(), &NSArray::new());
                desc.setPrivate(true);
                desc.setMuteBehavior(CATapMuteBehavior::Unmuted);
                let mut tap = 0;
                let st = AudioHardwareCreateProcessTap(Some(&desc), &mut tap);
                if st != 0 { return Err(format!("the Mac's audio cannot be tapped ({st}); it needs macOS 14.2")); }
                let output = output_uid().inspect_err(|_| { AudioHardwareDestroyProcessTap(tap); })?;
                let name = NSString::from_str(&format!("Relay meeting {}", std::process::id()));
                let (yes, no) = (NSNumber::new_bool(true), NSNumber::new_bool(false));
                let sub = dict(&[(kAudioSubDeviceUIDKey, &output)]);
                let tapped = dict(&[(kAudioSubTapUIDKey, &desc.UUID().UUIDString()), (kAudioSubTapDriftCompensationKey, &yes)]);
                let subs = NSArray::from_retained_slice(&[sub]);
                let taps = NSArray::from_retained_slice(&[tapped]);
                let aggregate = dict(&[
                    (kAudioAggregateDeviceNameKey, &name),
                    (kAudioAggregateDeviceUIDKey, &NSUUID::new().UUIDString()),
                    (kAudioAggregateDeviceMainSubDeviceKey, &output),
                    (kAudioAggregateDeviceIsPrivateKey, &yes),
                    (kAudioAggregateDeviceIsStackedKey, &no),
                    (kAudioAggregateDeviceTapAutoStartKey, &yes),
                    (kAudioAggregateDeviceSubDeviceListKey, &subs),
                    (kAudioAggregateDeviceTapListKey, &taps),
                ]);
                let mut device = 0;
                let st = AudioHardwareCreateAggregateDevice(&*(Retained::as_ptr(&aggregate) as *const CFDictionary), NonNull::from(&mut device));
                if st != 0 {
                    AudioHardwareDestroyProcessTap(tap);
                    return Err(format!("no device for the Mac's audio ({st})"));
                }
                let made = Tap { tap, device };
                // the new device shows in the list a moment later
                let want = name.to_string();
                for _ in 0..40 {
                    let found = cpal::default_host().input_devices().ok()
                        .and_then(|mut all| all.find(|d| d.description().is_ok_and(|x| x.name() == want)));
                    if let Some(d) = found { return Ok((made, d)); }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err("the device for the Mac's audio did not show up".into())
            }
        }
    }
}

/// What Windows plays: its default output device, which cpal records through WASAPI loopback. A device opened as the
/// default follows Windows to another output during the recording. Nothing to undo, and no permission to ask.
#[cfg(windows)]
mod tap {
    use cpal::traits::HostTrait;
    pub struct Tap;
    impl Tap {
        pub fn create() -> Result<(Tap, cpal::Device), String> {
            cpal::default_host().default_output_device().map(|d| (Tap, d)).ok_or_else(|| "no output device".into())
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod tap {
    pub struct Tap;
    impl Tap {
        pub fn create() -> Result<(Tap, cpal::Device), String> { Err("only on macOS and Windows".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV as a crash left it before the header was written along: the samples behind sizes of 0.
    #[test]
    fn a_wav_that_was_never_finished_opens_again() {
        let path = std::env::temp_dir().join(format!("relay-repair-{}.wav", std::process::id()));
        let samples: Vec<f32> = (0..4800).map(|i| (i as f32 / 20.0).sin() * 0.5).collect();
        let mut sink = Sink::new(&path, 48_000, Default::default(), Default::default()).unwrap();
        sink.write(&samples).unwrap();
        sink.writer.finalize().unwrap();
        let whole = std::fs::read(&path).unwrap();
        repair(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), whole, "a finished one is left alone");
        let data = whole.windows(4).position(|w| w == b"data").unwrap();
        let mut cut = whole.clone();
        cut[4..8].fill(0);
        cut[data + 4..data + 8].fill(0);
        cut.push(7); // half a sample
        std::fs::write(&path, &cut).unwrap();
        repair(&path).unwrap();
        let read: Vec<f32> = hound::WavReader::open(&path).unwrap().samples::<f32>().map(Result::unwrap).collect();
        assert_eq!(read, samples);
        // and by the converter the Mac uses
        #[cfg(target_os = "macos")]
        assert!(!at_16k(&std::env::temp_dir(), &format!("relay-repair-{}", std::process::id()), &path).unwrap().is_empty());
        std::fs::remove_file(std::env::temp_dir().join(format!("relay-repair-{}-16k.wav", std::process::id()))).ok();
        std::fs::remove_file(&path).ok();
    }

    /// The header is there while it records, and a stream that opens again at another rate goes on at the file's.
    #[test]
    fn a_track_can_be_read_while_it_records_and_keeps_its_rate() {
        let path = std::env::temp_dir().join(format!("relay-sink-{}.wav", std::process::id()));
        let heard = Heard::default();
        let mut sink = Sink::new(&path, 48_000, Default::default(), heard.clone()).unwrap();
        sink.flushed -= Duration::from_secs(2);
        sink.push(&vec![0.5; 48_000]).unwrap();
        assert_eq!(hound::WavReader::open(&path).unwrap().len(), 48_000, "without finalize");
        sink.comes_at(16_000);
        for _ in 0..10 { sink.push(&vec![0.25; 1_600]).unwrap(); }
        sink.comes_at(48_000);
        sink.push(&vec![0.5; 4_800]).unwrap();
        sink.writer.finalize().unwrap();
        let mut wav = hound::WavReader::open(&path).unwrap();
        assert_eq!(wav.spec().sample_rate, 48_000);
        let samples: Vec<f32> = wav.samples().map(Result::unwrap).collect();
        assert!((100_797..=100_800).contains(&samples.len()), "{}", samples.len());
        assert!(samples[48_000..95_990].iter().all(|s| *s == 0.25));
        assert!((heard.lock().unwrap().1.len() as i64 - 33_600).abs() < 4, "the live copy follows");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn import_folder_is_named_by_the_meeting_start_and_never_reuses_one() {
        let root = std::env::temp_dir().join(format!("relay-import-{}", std::process::id()));
        let start = chrono::DateTime::parse_from_rfc3339("2026-10-29T15:26:00+00:00").unwrap();
        let local = start.with_timezone(&chrono::Local).naive_local();
        let first = import_dir(&root, Some("2026-10-29T15:26:00+00:00")).unwrap();
        assert_eq!(started(&first), Some(local));
        let second = import_dir(&root, Some("2026-10-29T15:26:00+00:00")).unwrap();
        assert_eq!(started(&second), Some(local + chrono::Duration::seconds(1)));
        // no start, or a garbled one: now
        assert!(started(&import_dir(&root, Some("soon")).unwrap()).is_some());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn regions_follow_speech_and_bridge_short_gaps() {
        let tone = |secs: f32| (0..(secs * 16_000.0) as usize).map(|i| (i as f32 * 0.05).sin() * 0.3).collect::<Vec<f32>>();
        let quiet = |secs: f32| vec![0.0005f32; (secs * 16_000.0) as usize];
        // speech 1 s, a 0.5 s pause (bridged), speech 1 s, 3 s silence, speech 2 s
        let audio = [tone(1.0), quiet(0.5), tone(1.0), quiet(3.0), tone(2.0)].concat();
        let regions = speech_regions(&audio);
        assert_eq!(regions.len(), 2, "{regions:?}");
        assert!(regions[0].0 == 0 && (regions[0].1 as f32 / 16_000.0 - 2.65).abs() < 0.1, "{regions:?}");
        assert!(((regions[1].0 as f32 / 16_000.0) - 5.35).abs() < 0.1, "{regions:?}");
        // one long stretch is cut at 25 s
        assert_eq!(speech_regions(&tone(60.0)).len(), 3);
        assert!(speech_regions(&quiet(5.0)).is_empty());
    }

    #[test]
    fn windows_join_stretches_up_to_25_s_and_keep_long_pauses_apart() {
        let s = |secs: f32| (secs * RATE as f32) as usize;
        // 2 s, 3 s pause, 2 s: one window; then a 10 s pause: a new one
        assert_eq!(windows(vec![(0, s(2.0)), (s(5.0), s(7.0)), (s(17.0), s(18.0))]), vec![(0, s(7.0)), (s(17.0), s(18.0))]);
        // ten stretches of 4 s with 1 s pauses: 25 s holds five
        let many: Vec<_> = (0..10).map(|i| (s(i as f32 * 5.0), s(i as f32 * 5.0 + 4.0))).collect();
        let w = windows(many);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w.iter().all(|(a, b)| b - a <= 25 * RATE));
        assert!(windows(vec![]).is_empty());
    }

    #[test]
    fn down_to_16k_in_chunks_keeps_length_and_matches_one_go() {
        let second: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin()).collect();
        let (mut down, mut out) = (Down::new(48_000), vec![]);
        for chunk in second.chunks(512) { down.push(chunk, &mut out); }
        assert!((out.len() as i64 - 16_000).abs() <= 1, "{}", out.len());
        // ten minutes at 44.1 kHz in 512-sample chunks do not drift: the count follows the rate
        let (mut down, mut buf, mut total) = (Down::new(44_100), vec![], 0usize);
        for _ in 0..(600 * 44_100 / 512) { down.push(&[0.0; 512], &mut buf); total += buf.len(); buf.clear(); }
        assert!((total as i64 - (600 * 44_100 / 512 * 512) as i64 * 16_000 / 44_100).abs() <= 1, "{total}");
        let whole = super::super::dictation::resample(&second, 48_000, 16_000);
        assert!(out.iter().zip(&whole).all(|(a, b)| (a - b).abs() < 1e-4));
    }

    #[test]
    fn interleaved_frames_average_to_one_channel() {
        let got = mono(&[0.2, 0.4, -1.0, 1.0, 0.5, 0.25], 2);
        assert!(got.iter().zip([0.3, 0.0, 0.375]).all(|(a, b)| (a - b).abs() < 1e-6), "{got:?}");
        assert_eq!(mono(&[0.1, -0.2], 1), vec![0.1, -0.2]);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("relay-audio-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn sine(rate: u32, secs: f32, at: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize).map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / rate as f32).sin() * at).collect()
    }
    fn wav(path: &Path, rate: u32, channels: u16, float: bool, frames: &[f32]) {
        let spec = if float { hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 32, sample_format: hound::SampleFormat::Float } }
            else { hound::WavSpec { channels, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int } };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for s in frames {
            for _ in 0..channels { if float { w.write_sample(*s).unwrap() } else { w.write_sample((s * i16::MAX as f32) as i16).unwrap() } }
        }
        w.finalize().unwrap();
    }
    /// Within `tol` of a 440 Hz sine of amplitude `at` at 16 kHz, but for the last samples, which have no next one to
    /// interpolate towards.
    fn is_sine(got: &[f32], at: f32, tol: f32) -> bool {
        got.iter().enumerate().take(got.len().saturating_sub(16))
            .all(|(i, s)| (s - (std::f32::consts::TAU * 440.0 * i as f32 / 16_000.0).sin() * at).abs() < tol)
    }

    #[test]
    fn a_track_at_any_rate_reads_back_at_16k_with_its_pitch() {
        let dir = scratch("rates");
        // what track() writes: mono float, at rates that do not divide 16 kHz, at 48 kHz, and below 16 kHz
        for rate in [44_100, 22_050, 11_025, 48_000, 8_000] {
            let path = dir.join(format!("{rate}.wav"));
            wav(&path, rate, 1, true, &sine(rate, 1.0, 0.5));
            let got = read_16k(&path).unwrap();
            assert!((got.len() as i64 - 16_000).abs() <= 1, "{rate}: {}", got.len());
            assert!(is_sine(&got, 0.5, 0.02), "{rate}");
        }
        // a stereo 16-bit file averages its channels
        let path = dir.join("stereo.wav");
        wav(&path, 44_100, 2, false, &sine(44_100, 0.5, 0.5));
        let got = read_16k(&path).unwrap();
        assert!((got.len() as i64 - 8_000).abs() <= 1, "{}", got.len());
        assert!(is_sine(&got, 0.5, 0.02));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn two_tracks_at_their_own_rates_mix_into_one_16k_wav() {
        let dir = scratch("mix");
        // the microphone at 44.1 kHz for a second, the loopback at 48 kHz for half of one
        let (mic, out) = (dir.join("me.wav"), dir.join("others.wav"));
        wav(&mic, 44_100, 1, true, &sine(44_100, 1.0, 0.25));
        wav(&out, 48_000, 2, true, &sine(48_000, 0.5, 0.25));
        let (me, others) = (read_16k(&mic).unwrap(), read_16k(&out).unwrap());
        let mixed = dir.join("mixed.wav");
        write_mix(&mixed, &[&me, &others]).unwrap();
        let mut r = hound::WavReader::open(&mixed).unwrap();
        assert_eq!(r.spec(), hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int });
        let got: Vec<f32> = r.samples::<i16>().map(|s| s.unwrap() as f32 / i16::MAX as f32).collect();
        assert_eq!(got.len(), me.len().max(others.len()));
        // the sum while both play, the microphone alone after: in tune, so twice as loud
        let want = |i: usize| me[i] + others.get(i).copied().unwrap_or(0.0);
        assert!(got.iter().enumerate().all(|(i, s)| (s - want(i)).abs() < 1e-3));
        assert!(is_sine(&got[..7_900], 0.5, 0.02));
        // louder than full scale is clipped, not wrapped
        write_mix(&mixed, &[&[0.8, -0.8], &[0.8, -0.8]]).unwrap();
        let loud: Vec<i16> = hound::WavReader::open(&mixed).unwrap().samples::<i16>().map(|s| s.unwrap()).collect();
        assert_eq!(loud, vec![i16::MAX, -i16::MAX]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn live_takes_a_window_once_nothing_can_join_it() {
        let tone = |secs: f32| (0..(secs * 16_000.0) as usize).map(|i| (i as f32 * 0.05).sin() * 0.3).collect::<Vec<f32>>();
        let quiet = |secs: f32| vec![0.0005f32; (secs * 16_000.0) as usize];
        // speech, then 3 s: the next words could still join it
        assert_eq!(next(&[tone(2.0), quiet(3.0)].concat()), Next::Wait);
        // 7 s of quiet after it: done
        assert!(matches!(next(&[tone(2.0), quiet(7.0)].concat()), Next::Speech(0, b) if b > 2 * RATE && b < 3 * RATE));
        // a full window and the talk goes on: the first is done
        assert!(matches!(next(&tone(40.0)), Next::Speech(0, b) if b <= WINDOW_MAX + RATE));
        // a long silence is skipped but for its last 5 s
        assert_eq!(next(&quiet(40.0)), Next::Skip(35 * RATE));
        assert_eq!(next(&quiet(10.0)), Next::Wait);
    }

    #[test]
    fn a_track_with_a_few_sounds_said_nothing() {
        let tone = |secs: f32| (0..(secs * 16_000.0) as usize).map(|i| (i as f32 * 0.05).sin() * 0.3).collect::<Vec<f32>>();
        let quiet = |secs: f32| vec![0.0005f32; (secs * 16_000.0) as usize];
        // two notification dings in ten minutes
        assert!(!said_something(&[quiet(300.0), tone(0.5), quiet(300.0), tone(0.5)].concat()));
        assert!(!said_something(&vec![0.0; 16_000 * 60]));
        assert!(said_something(&[quiet(60.0), tone(4.0), quiet(2.0), tone(3.0), quiet(60.0)].concat()));
    }

    #[test]
    fn language_is_guessed_from_stopwords_or_not_at_all() {
        let nl = "ik denk dat we het niet met een nieuwe planning kunnen doen omdat het veel te laat is voor de klant";
        let en = "I think that we should have this done before they want more from the team and that will be very good";
        assert_eq!(guess_language(nl), Some("nl"));
        assert_eq!(guess_language(en), Some("en"));
        // too few words, no stopwords, French and German (no list) and a tie say nothing
        assert_eq!(guess_language("dat het niet met een"), None);
        assert_eq!(guess_language("alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu"), None);
        assert_eq!(guess_language("nous avons dit que les clients veulent une autre version pour la semaine prochaine dans le projet"), None);
        assert_eq!(guess_language("wir haben gesagt dass die Kunden eine andere Version für die nächste Woche im Projekt wollen"), None);
        assert_eq!(guess_language("dat het niet that with this alpha beta gamma delta epsilon zeta eta"), None);
    }

    #[test]
    fn language_locks_on_the_first_clear_window_and_stays() {
        let mut l = Language::default();
        l.see("dat het niet");
        assert_eq!(l.0, None);
        l.see("ik denk dat we het niet met een nieuwe planning kunnen doen omdat het veel te laat is voor de klant");
        assert_eq!(l.0.as_deref(), Some("nl"));
        l.see("I think that we should have this done before they want more from the team and that will be very good");
        assert_eq!(l.0.as_deref(), Some("nl"));
        // one given at the start is never replaced
        let mut given = Language(Some("fr".into()));
        given.see("ik denk dat we het niet met een nieuwe planning kunnen doen omdat het veel te laat is voor de klant");
        assert_eq!(given.0.as_deref(), Some("fr"));
    }

    #[test]
    fn the_meeting_of_a_recording_is_kept_beside_it() {
        let dir = std::env::temp_dir().join(format!("relay-meta-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(read_meta(&dir).is_none());
        write_meta(&dir, &json!({ "id": "u@1", "title": "Sync", "people": [] }), Some("nl")).unwrap();
        let m = read_meta(&dir).unwrap();
        assert_eq!((m["id"].as_str(), m["title"].as_str(), m["language"].as_str()), (Some("u@1"), Some("Sync"), Some("nl")));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_stalled_call_gives_up_and_a_quick_one_answers() {
        assert_eq!(within(Duration::from_secs(5), || 7), Some(7));
        assert_eq!(within(Duration::from_millis(50), || std::thread::sleep(Duration::from_secs(2))), None);
    }

    #[test]
    fn kept_recordings_come_newest_first_without_the_one_in_progress() {
        let root = std::env::temp_dir().join(format!("relay-kept-{}", std::process::id()));
        for d in ["20261005-101200", "20261029-152600", "20261030-090000", "empty"] { std::fs::create_dir_all(root.join(d)).unwrap(); }
        for d in ["20261005-101200", "20261029-152600", "20261030-090000"] { std::fs::write(root.join(d).join("me.wav"), "").unwrap(); }
        assert_eq!(kept(&root, Some(&root.join("20261030-090000"))), ["20261029-152600", "20261005-101200"]);
        assert!(started(&root.join("..")).is_none());
        assert!(started(&root.join("20261029-152600")).is_some());
        std::fs::remove_dir_all(&root).ok();
    }

    fn line(at: f32, mic: bool, text: &str) -> Line<'static> {
        Line { at, end: at + 3.0, mic, who: if mic { "Me" } else { "Others" }, text: text.into() }
    }

    #[test]
    fn transcript_joins_turns_in_time_order() {
        let text = transcript(vec![line(61.0, false, "Hoi."), line(2.0, true, "Goedemorgen."), line(5.0, true, "Alles goed?")]);
        assert_eq!(text, "**[00:02] Me:** Goedemorgen. Alles goed?\n\n**[01:01] Others:** Hoi.\n\n");
    }

    #[test]
    fn the_microphone_hearing_the_speakers_is_dropped() {
        let kept = |lines: Vec<Line<'static>>| drop_echo(lines).into_iter().map(|l| (l.who, l.text)).collect::<Vec<_>>();
        // on speakers: the mic hears the others' sentence a moment later, slightly misheard
        let echo = kept(vec![line(10.0, false, "De release staat op donderdag gepland."), line(10.4, true, "release staat op donderdag gepland")]);
        assert_eq!(echo, vec![("Others", "De release staat op donderdag gepland.".to_string())]);
        // talking over someone: other words, so both stay
        assert_eq!(kept(vec![line(10.0, false, "De release staat op donderdag."), line(11.0, true, "Wacht, welke week bedoel je?")]).len(), 2);
        // the same words long after are not an echo
        assert_eq!(kept(vec![line(10.0, false, "Donderdag gepland."), line(60.0, true, "Donderdag gepland.")]).len(), 2);
    }

    const S: usize = RATE; // a second in samples
    fn tone(secs: f32) -> Vec<f32> { (0..(secs * 16_000.0) as usize).map(|i| (i as f32 * 0.05).sin() * 0.3).collect() }

    #[test]
    fn voices_count_from_three_seconds_and_are_numbered_by_who_spoke_first() {
        // the diarizer's 2 speaks first, 1 later, 3 only coughs (1 s) between two turns of 1
        let turns = [(0, 4000, 2), (5000, 9000, 1), (9500, 10_500, 3), (11_000, 15_000, 1)];
        let v = voices(&turns, &[]);
        assert_eq!(voice_count(&v), 2);
        assert_eq!(v[0], (0, 4 * S, 0), "the first to speak is voice 0");
        assert_eq!(v[1], (5 * S, 9 * S, 1));
        // the cough goes to the nearest voice that counts, so its words would still be transcribed
        assert_eq!(v[2], (9 * S + S / 2, 10 * S + S / 2, 1));
        assert_eq!(v.len(), 4);
        // nobody with three seconds: no voices
        assert!(voices(&[(0, 1000, 1), (2000, 3000, 2)], &[]).is_empty());
    }

    #[test]
    fn a_voice_on_the_microphone_under_the_macs_speech_is_its_echo() {
        // me at 0-10 s and 30-40 s; the speakers heard back at 12-20 s, exactly when the Mac's track speaks
        let turns = [(0, 10_000, 1), (12_000, 20_000, 2), (30_000, 40_000, 1)];
        let heard = [(12 * S, 20 * S)];
        let v = voices(&turns, &heard);
        assert_eq!(voice_count(&v), 1, "{v:?}");
        // in a room nothing plays on the Mac: two people
        assert_eq!(voice_count(&voices(&turns, &[])), 2);
    }

    #[test]
    fn turn_windows_join_a_voice_and_cut_where_another_speaks() {
        let s = tone(80.0);
        // A 0-4 s, A 5-8 s (joins), B 8.5-12 s, A 11-16 s (starts inside B: from 12 s), B 15.9-16.1 s (all inside: gone)
        let turns = [(0, 4 * S, 0), (5 * S, 8 * S, 0), (8 * S + S / 2, 12 * S, 1), (11 * S, 16 * S, 0), (15 * S + 9 * S / 10, 16 * S + S / 10, 1)];
        assert_eq!(turn_windows(&s, &turns), vec![(0, 8 * S, 0), (8 * S + S / 2, 12 * S, 1), (12 * S, 16 * S, 0)]);
        // the same voice after a long pause: a window of its own
        assert_eq!(turn_windows(&s, &[(0, 2 * S, 0), (20 * S, 22 * S, 0)]).len(), 2);
        // one voice for 60 s: cut as speech_regions cuts (25 s and its 150 ms margins), all of it that voice's
        let long = turn_windows(&s, &[(0, 60 * S, 1)]);
        assert!(long.len() == 3 && long.iter().all(|w| w.1 - w.0 <= WINDOW_MAX + S / 2 && w.2 == 1), "{long:?}");
        assert_eq!((long[0].0, long[2].1), (0, 60 * S));
    }

    #[test]
    fn speakers_are_numbered_across_the_tracks_and_a_lone_voice_keeps_the_tracks_name() {
        let two = vec![(0, S, 0), (S, 2 * S, 1)];
        let three = vec![(0, S, 0), (S, 2 * S, 1), (2 * S, 3 * S, 2)];
        // hybrid: two in the room, three on the call
        assert_eq!(voice_names(&[two.clone(), three], "Speaker"), vec![vec!["Speaker 1", "Speaker 2"], vec!["Speaker 3", "Speaker 4", "Speaker 5"]]);
        // a call: me alone, two on the call
        assert_eq!(voice_names(&[vec![], two], "Spreker"), vec![vec![] as Vec<String>, vec!["Spreker 1".to_string(), "Spreker 2".to_string()]]);
    }

    /// What the transcript says for `tracks` when the diarizer answers `diarizer` per track (None: none, or it failed)
    /// and every window is heard as its track and start second.
    fn written(tracks: Vec<(&'static str, Vec<f32>)>, diarizer: Vec<Option<Vec<super::super::dictation::SpeakerTurn>>>, done: Vec<(usize, f32, f32, String)>, upto: Vec<usize>) -> String {
        let tracks: Vec<(&str, Arc<Vec<f32>>)> = tracks.into_iter().map(|(w, s)| (w, Arc::new(s))).collect();
        let used: Vec<bool> = tracks.iter().map(|(_, s)| said_something(s)).collect();
        let lens: Vec<usize> = tracks.iter().map(|(_, s)| s.len()).collect();
        let parted = split_voices(&tracks, &used, |s, _| diarizer[lens.iter().position(|l| *l == s.len()).unwrap()].clone());
        let names = voice_names(&parted, "Speaker");
        let mut hear = |w: &[f32], _: Option<String>| Ok(Some(vec![(0.0, w.len() as f32 / RATE as f32, format!("w{}", w.len() / RATE))]));
        let lines = lines_of(&tracks, &used, &parted, &names, done, &upto, &mut Language::default(), &mut hear, &|_, _| {}).unwrap();
        let lines = drop_echo(lines);
        let n = lines.iter().map(|l| l.who).collect::<std::collections::HashSet<_>>().len();
        format!("{n}|{}", transcript(lines))
    }

    #[test]
    fn a_room_meeting_splits_the_microphone_into_speakers() {
        // the Mac said nothing; three people on the microphone, 10 s each
        let room = [tone(10.0), vec![0.0; S], tone(10.0), vec![0.0; S], tone(10.0)].concat();
        let turns = vec![(0, 10_000, 1), (11_000, 21_000, 2), (22_000, 32_000, 3)];
        let got = written(vec![("Me", room), ("Others", vec![0.0; 33 * S])], vec![Some(turns), None], vec![], vec![]);
        assert!(got.starts_with("3|**[00:00] Speaker 1:**"), "{got}");
        assert!(got.contains("**[00:11] Speaker 2:**") && got.contains("**[00:22] Speaker 3:**"), "{got}");
        assert!(!got.contains("Me:"), "{got}");
    }

    #[test]
    fn a_call_keeps_me_and_splits_the_others_and_drops_their_live_lines() {
        let me = [tone(6.0), vec![0.0; 34 * S]].concat();
        let others = [vec![0.0; 8 * S], tone(10.0), vec![0.0; S], tone(10.0), vec![0.0; 12 * S]].concat();
        // live had a line from each track; mine stays, the call's is transcribed again under its voices
        let done = vec![(0, 0.5, 5.5, "live me".to_string()), (1, 8.0, 18.0, "live others".to_string())];
        let upto = vec![me.len(), others.len()];
        let turns = vec![(8000, 18_000, 1), (19_000, 29_000, 2)];
        let got = written(vec![("Me", me), ("Sofie Claes", others)], vec![Some(vec![(500, 5500, 1)]), Some(turns)], done, upto);
        assert_eq!(got, "3|**[00:00] Me:** live me\n\n**[00:08] Speaker 1:** w10\n\n**[00:19] Speaker 2:** w10\n\n");
    }

    #[test]
    fn without_the_diarizer_or_with_one_voice_the_transcript_is_as_before() {
        let me = [tone(6.0), vec![0.0; 4 * S]].concat();
        let others = [vec![0.0; 2 * S], tone(7.0), vec![0.0; S]].concat();
        let done = vec![(1, 2.0, 9.0, "live others".to_string())];
        let upto = vec![0, others.len()];
        let before = written(vec![("Me", me.clone()), ("Tom Willems", others.clone())], vec![None, None], done.clone(), upto.clone());
        assert!(before.starts_with("2|**[00:00] Me:**") && before.contains("Tom Willems:** live others"), "{before}");
        // the diarizer hears one voice per track: the same transcript
        let one = written(vec![("Me", me), ("Tom Willems", others)], vec![Some(vec![(0, 6000, 1)]), Some(vec![(2000, 9000, 1)])], done, upto);
        assert_eq!(one, before);
    }

    /// What the transcript says with a final model `id` whose windows `final_hear` hears, after live transcription made
    /// `done` up to `upto`; the live pass hears a window as "w" and its start second. Also what the progress said:
    /// (done, total, model) each time.
    fn finally(tracks: Vec<(&'static str, Vec<f32>)>, done: Vec<(usize, f32, f32, String)>, upto: Vec<usize>, id: Option<&str>, final_hear: &mut Hear) -> (String, Vec<(usize, usize, Option<String>)>) {
        let tracks: Vec<(&str, Arc<Vec<f32>>)> = tracks.into_iter().map(|(w, s)| (w, Arc::new(s))).collect();
        let used: Vec<bool> = tracks.iter().map(|(_, s)| said_something(s)).collect();
        let parted = vec![vec![]; tracks.len()];
        let names = voice_names(&parted, "Speaker");
        let told = std::sync::Mutex::new(vec![]);
        let mut live = |w: &[f32], _: Option<String>| Ok(Some(vec![(0.0, w.len() as f32 / RATE as f32, format!("w{}", w.len() / RATE))]));
        let lines = final_or_live(&tracks, &used, &parted, &names, (done, upto), &mut Language::default(), id, final_hear, &mut live,
            &|d, n, m| told.lock().unwrap().push((d, n, m.map(str::to_string)))).unwrap();
        (transcript(drop_echo(lines)), told.into_inner().unwrap())
    }

    #[test]
    fn a_final_model_transcribes_every_track_again_without_the_live_lines() {
        // the words differ per window (its length), so the echo check keeps them all
        let me = [tone(5.0), vec![0.0; 9 * S], tone(9.0)].concat();
        let others = [vec![0.0; 7 * S], tone(6.0), vec![0.0; 10 * S]].concat();
        // live heard all of both tracks
        let done = vec![(0, 0.0, 5.0, "live me".to_string()), (1, 7.0, 13.0, "live others".to_string()), (0, 14.0, 23.0, "live me again".to_string())];
        let upto = vec![me.len(), others.len()];
        let mut fine = |w: &[f32], _: Option<String>| Ok(Some(vec![(0.0, w.len() as f32 / RATE as f32, format!("final{}", w.len() / RATE))]));
        let (got, told) = finally(vec![("Me", me), ("Others", others)], done, upto, Some("cohere-2"), &mut fine);
        assert!(!got.contains("live"), "{got}");
        assert_eq!(got.matches("final").count(), 3, "{got}");
        assert!(got.starts_with("**[00:00] Me:** final") && got.contains("**[00:06] Others:** final6") && got.contains("**[00:13] Me:** final9"), "{got}");
        // windows counted for the bar, under the final model's name
        assert_eq!(told.first(), Some(&(0, 3, Some("cohere-2".to_string()))));
        assert_eq!(told.last(), Some(&(3, 3, Some("cohere-2".to_string()))));
    }

    #[test]
    fn a_final_model_that_fails_or_stalls_keeps_the_live_lines() {
        let me = [tone(6.0), vec![0.0; 4 * S]].concat();
        let done = vec![(0, 0.2, 5.8, "live me".to_string())];
        let upto = vec![me.len()];
        let live_only = "**[00:00] Me:** live me\n\n";
        // not loadable (a damaged file, out of memory): an error from the first window
        let mut broken = |_: &[f32], _: Option<String>| Err("could not load".to_string());
        let (got, told) = finally(vec![("Me", me.clone())], done.clone(), upto.clone(), Some("cohere-2"), &mut broken);
        assert_eq!(got, live_only);
        assert_eq!(told.last().map(|t| t.2.clone()), Some(None), "the bar no longer names the final model");
        // a window that does not come back
        let mut stalled = |_: &[f32], _: Option<String>| Ok(None);
        assert_eq!(finally(vec![("Me", me.clone())], done.clone(), upto.clone(), Some("cohere-2"), &mut stalled).0, live_only);
        // no final model: the live lines, the final model never asked
        let mut never = |_: &[f32], _: Option<String>| -> Result<Option<Vec<(f32, f32, String)>>, String> { panic!("asked") };
        assert_eq!(finally(vec![("Me", me)], done, upto, None, &mut never).0, live_only);
    }

    /// Diarization and the transcription on the speakers' turns with real models, through what Stop runs
    /// (`split_voices`, `voice_names`, `lines_of`, `drop_echo`, `transcript`): `RELAY_STT_MODELS=<folder>
    /// RELAY_DIAR_ME=<wav> [RELAY_DIAR_OTHERS=<wav>] [RELAY_STT_MODEL=parakeet-v3] cargo test -p relay --lib
    /// meeting::tests::real_diarization -- --ignored --nocapture`. Each wav 16 kHz mono 16-bit; ME alone is a meeting in
    /// the room, with OTHERS a call. Models not in the folder yet are downloaded into it.
    #[cfg(feature = "speech")]
    #[test]
    #[ignore]
    fn real_diarization() {
        let (Ok(models), Ok(me)) = (std::env::var("RELAY_STT_MODELS"), std::env::var("RELAY_DIAR_ME")) else { return };
        let models = PathBuf::from(models);
        let read = |p: &str| hound::WavReader::open(p).unwrap().samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect::<Vec<f32>>();
        let mut tracks = vec![("Me", Arc::new(read(&me)))];
        if let Ok(others) = std::env::var("RELAY_DIAR_OTHERS") { tracks.push(("Others", Arc::new(read(&others)))); }
        let used: Vec<bool> = tracks.iter().map(|(_, s)| said_something(s)).collect();
        let diarizer = super::super::dictation::ready_for_test(&models, "nemotron-3-diar");
        let id = std::env::var("RELAY_STT_MODEL").unwrap_or_else(|_| "parakeet-v3".into());
        let mut engine = super::super::dictation::engine_for_test(&models, &id);
        let started = Instant::now();
        let parted = split_voices(&tracks, &used, |s, _| {
            let turns = super::super::dictation::diarize(&diarizer, &s).unwrap();
            println!("diarizer turns (ms, speaker): {turns:?}");
            Some(turns)
        });
        let diarized = started.elapsed();
        let names = voice_names(&parted, "Speaker");
        let mut hear = |w: &[f32], l: Option<String>| engine.transcribe(w, l.as_deref().unwrap_or("")).map(|h| Some(match h.segments {
            segs if !segs.is_empty() => segs,
            _ => vec![(0.0, w.len() as f32 / RATE as f32, h.text)],
        }));
        let lines = lines_of(&tracks, &used, &parted, &names, vec![], &[], &mut Language::default(), &mut hear, &|_, _| {}).unwrap();
        let lines = drop_echo(lines);
        let n = lines.iter().map(|l| l.who).collect::<std::collections::HashSet<_>>().len();
        println!("diarized in {diarized:.1?}, all in {:.1?}\n{}{}", started.elapsed(), transcript_front(None, n), transcript(lines));
        assert!(n >= 2);
    }

    /// The final pass with real models and how long it takes, through what Stop runs with a final model set
    /// (`split_voices`, then `final_or_live` with no live lines): `RELAY_STT_MODELS=<folder> RELAY_FINAL_WAV=<wav>
    /// [RELAY_FINAL_MODELS=parakeet-v3,cohere-2] cargo test --release -p relay --lib meeting::tests::real_final_pass --
    /// --ignored --nocapture`. The wav (16 kHz mono 16-bit) is a meeting in the room, the microphone's track; the
    /// diarizer runs once, then each model loads and makes the transcript. Prints the wall time, the real-time factor and
    /// what that comes to for an hour of audio. Models not in the folder yet are downloaded into it.
    #[cfg(feature = "speech")]
    #[test]
    #[ignore]
    fn real_final_pass() {
        let (Ok(models), Ok(wav)) = (std::env::var("RELAY_STT_MODELS"), std::env::var("RELAY_FINAL_WAV")) else { return };
        let models = PathBuf::from(models);
        let samples: Vec<f32> = hound::WavReader::open(&wav).unwrap().samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let secs = samples.len() as f32 / RATE as f32;
        let tracks = vec![("Me", Arc::new(samples))];
        let used = vec![said_something(&tracks[0].1)];
        let diarizer = super::super::dictation::ready_for_test(&models, "nemotron-3-diar");
        let started = Instant::now();
        let parted = split_voices(&tracks, &used, |s, _| Some(super::super::dictation::diarize(&diarizer, &s).unwrap()));
        let diarized = started.elapsed().as_secs_f32();
        let names = voice_names(&parted, "Speaker");
        println!("{secs:.0} s of audio, {} voices; diarized in {diarized:.2} s (RTF {:.4})", voice_count(&parted[0]).max(1), diarized / secs);
        let ids = std::env::var("RELAY_FINAL_MODELS").unwrap_or_else(|_| "parakeet-v3,cohere-2".into());
        for id in ids.split(',') {
            let started = Instant::now();
            let mut engine = super::super::dictation::engine_for_test(&models, id);
            let loaded = started.elapsed().as_secs_f32();
            let mut hear = |w: &[f32], l: Option<String>| engine.transcribe(w, l.as_deref().unwrap_or("")).map(|h| Some(match h.segments {
                segs if !segs.is_empty() => segs,
                _ => vec![(0.0, w.len() as f32 / RATE as f32, h.text)],
            }));
            let windows = std::sync::atomic::AtomicUsize::new(0);
            let started = Instant::now();
            let lines = final_or_live(&tracks, &used, &parted, &names, (vec![], vec![]), &mut Language::default(), Some(id), &mut hear,
                &mut |_, _| unreachable!(), &|_, n, _| windows.store(n, Relaxed)).unwrap();
            let took = started.elapsed().as_secs_f32();
            let rtf = took / secs;
            println!("{id}: load {loaded:.1} s, {} windows in {took:.1} s, RTF {rtf:.4} ({:.0}x realtime), an hour of audio ~{:.0} s",
                windows.load(Relaxed), 1.0 / rtf, rtf * 3600.0);
            let text = transcript(drop_echo(lines));
            println!("{text}");
            assert!(!text.is_empty());
        }
    }

    #[test]
    fn names_and_folders_stay_inside_the_vault() {
        assert_eq!(safe_name("Northwind / status: Q4?"), "Northwind status Q4");
        assert_eq!(safe_name("  "), "Meeting");
    }

    #[test]
    fn a_transcript_names_its_meeting_note() {
        assert_eq!(transcript_front(Some("2026-11-04 Beacon \"sync\""), 2), "---\ntype: Transcript\nmeeting: \"[[2026-11-04 Beacon \\\"sync\\\"]]\"\nspeakers: 2\n---\n");
        assert_eq!(transcript_front(None, 0), "---\ntype: Transcript\nspeakers: 0\n---\n");
    }
}
