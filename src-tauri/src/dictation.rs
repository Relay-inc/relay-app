// Dictation in the composer (src/ui/features/conversations/Composer.tsx): speech to text on this computer, no audio
// leaves it. The microphone is recorded here (cpal) on a thread of its own, which also sends the input level to the
// composer's meter; a local model turns the recording into text through transcribe.cpp (the transcribe-cpp crate, ggml:
// Metal on an Apple silicon Mac, the CPU on an Intel Mac and on Windows). Settings › Voice picks the model from MODELS
// and the language; each is one GGUF file, downloaded once into the app data dir, checked against its SHA-256, and the
// one in use stays loaded after its first use.
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

const RATE: u32 = 16_000; // what every model takes

/// A model Settings › Voice offers: the GGUF `file` in the Hugging Face repo `repo` at the commit `rev`, `bytes` long.
/// `auto`: it hears the language itself; without it the language is passed. The models, files and hashes are those of
/// Handy's catalog (cjpais/Handy, `@handy-computer/models` for transcribe.cpp 0.6.0), at its default quant (Q8_0).
struct Model {
    id: &'static str,
    repo: &'static str,
    rev: &'static str,
    file: &'static str,
    sha256: &'static str,
    bytes: u64,
    langs: &'static [&'static str],
    auto: bool,
    /// it can also stream (buffered, see `Engine::live`): the composer's live text
    stream: bool,
}
const EU: &[&str] = &["bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt", "pl", "pt", "ro", "sk", "sl", "es", "sv", "ru", "uk"];
const COHERE: &[&str] = &["en", "fr", "de", "it", "es", "pt", "el", "nl", "pl", "zh", "ja", "ko", "vi", "ar"];
const QWEN: &[&str] = &["zh", "en", "yue", "ar", "de", "fr", "es", "pt", "id", "it", "ko", "ru", "th", "vi", "ja", "tr", "hi", "ms", "nl", "sv", "da", "fi", "pl", "cs", "fil", "fa", "el", "ro", "hu", "mk"];
// Whisper knows ~99; these are the ones the language picker can name
const WHISPER: &[&str] = &["bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt", "pl", "pt", "ro", "sk", "sl", "es", "sv", "ru", "uk", "zh", "ja", "ko", "vi", "ar"];
const MODELS: &[Model] = &[
    Model { id: "parakeet-v3", repo: "handy-computer/parakeet-tdt-0.6b-v3-gguf", rev: "85ac09ea12fc4b1112fa76810059364bc6adc9de", file: "parakeet-tdt-0.6b-v3-Q8_0.gguf", sha256: "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7", bytes: 739_508_576, langs: EU, auto: true, stream: false },
    // the same 25 languages as Parakeet V3 at about its accuracy, and it streams too: the model for live text
    Model { id: "nemotron-unified", repo: "handy-computer/nemotron-labs-unified-asr-0.6b-gguf", rev: "b4e9896606dea32ab54d35ad8751e54864fb1af2", file: "nemotron-labs-unified-asr-0.6b-Q8_0.gguf", sha256: "53af479a0b724cf53a4c60931bac1808f5cee6d3c0fe52bbd29a310ad8fd662c", bytes: 740_361_088, langs: EU, auto: true, stream: true },
    Model { id: "parakeet-v2", repo: "handy-computer/parakeet-tdt-0.6b-v2-gguf", rev: "07cee0616125a08ef619729bb47f40ef747e4bc4", file: "parakeet-tdt-0.6b-v2-Q8_0.gguf", sha256: "f0d0e99cebb6d3b83f1f7069b82b5d3c2e39a54545b0da039cb4bafd9c4e5caa", bytes: 729_574_912, langs: &["en"], auto: true, stream: false },
    Model { id: "canary-1b-v2", repo: "handy-computer/canary-1b-v2-gguf", rev: "58d13c2c0102229aad45f7e19a77ddc42b41dd9a", file: "canary-1b-v2-Q8_0.gguf", sha256: "224f83d1bc487b3303b495a7d6874912fdece93de19d1a04b550829c30a5d289", bytes: 1_144_290_016, langs: EU, auto: false, stream: false },
    Model { id: "cohere-2", repo: "handy-computer/cohere-transcribe-2.0-gguf", rev: "c5ee570b152bafdede71a08da15a10526d889209", file: "cohere-transcribe-2.0-Q8_0.gguf", sha256: "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca", bytes: 2_352_361_856, langs: COHERE, auto: true, stream: false },
    // the first Cohere Transcribe cannot hear the language on transcribe.cpp, it is told one
    Model { id: "cohere", repo: "handy-computer/cohere-transcribe-03-2026-gguf", rev: "dfa4adebb64f3076b7b6b90b721275cc069cb421", file: "cohere-transcribe-03-2026-Q8_0.gguf", sha256: "931916663432fd895423a4291a8400221802b288967ca2d435fc5e3141c9e71e", bytes: 2_410_655_232, langs: COHERE, auto: false, stream: false },
    Model { id: "qwen3-asr-0.6b", repo: "handy-computer/Qwen3-ASR-0.6B-gguf", rev: "e4e16599b900eb0cb36e524514756bb92eb092b7", file: "Qwen3-ASR-0.6B-Q8_0.gguf", sha256: "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8", bytes: 850_423_456, langs: QWEN, auto: true, stream: false },
    Model { id: "qwen3-asr-1.7b", repo: "handy-computer/Qwen3-ASR-1.7B-gguf", rev: "92282af1610a2db19d66f2bef1e260f5deca782d", file: "Qwen3-ASR-1.7B-Q8_0.gguf", sha256: "9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7", bytes: 2_185_030_624, langs: QWEN, auto: true, stream: false },
    Model { id: "whisper-turbo", repo: "handy-computer/whisper-large-v3-turbo-gguf", rev: "18ada752005f5fddef499256f9a458d0b37a203a", file: "whisper-large-v3-turbo-Q8_0.gguf", sha256: "257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220", bytes: 886_381_728, langs: WHISPER, auto: true, stream: false },
    Model { id: "granite-speech-5", repo: "handy-computer/granite-speech-5.0-470m-turboctc-gguf", rev: "2b0b44d0d6c8b94a2e4f04a2cf3ec6a5c054463b", file: "granite-speech-5.0-470m-turboctc-Q8_0.gguf", sha256: "0408fe0b33be19af5be423d8ba6b43768608b6f065e1ac97b78c84b55c140738", bytes: 505_606_496, langs: &["en"], auto: true, stream: false },
    Model { id: "moonshine-base", repo: "handy-computer/moonshine-base-gguf", rev: "3ef112378a8cf46ac8b278d9bfa2d15c846704b8", file: "moonshine-base-Q8_0.gguf", sha256: "7f0027dfd857d310b63a85ef57cadf183da712cc374f85a648f8bc18aaa2efc8", bytes: 77_476_480, langs: &["en"], auto: true, stream: false },
];
/// Who spoke when, not what: Nemotron 3 Diarization (up to 8 voices) splits a meeting's track into its voices
/// (meeting.rs). Not in MODELS, nobody picks it: it comes with the meeting model and is used while `voice.diarize` is on.
const DIARIZER: Model = Model { id: "nemotron-3-diar", repo: "handy-computer/Nemotron-3-Diarization-gguf", rev: "dfb4385f5adcd8a108821404b787dbf3835b4590", file: "Nemotron-3-Diarization-Q8_0.gguf", sha256: "8bb6dbb3de10c94f2b413e83e0219f6a7c4a86e3a9be3074e2b46e17b9770028", bytes: 108_664_384, langs: &[], auto: true, stream: false };
// first in MODELS: Settings › Voice falls back to the first model listed, as picked() does to this one
const DEFAULT: &str = "parakeet-v3";

fn model(id: &str) -> Result<&'static Model, String> { MODELS.iter().find(|m| m.id == id).ok_or_else(|| format!("unknown model {id}")) }

/// Where a model's file comes from, tried in order: Hugging Face at the pinned commit, then Handy's mirror of the same
/// files (`{mirror}/{repo}/{rev}/{file}`, as Handy's catalog/mod.rs builds it).
fn urls(m: &Model) -> [String; 2] {
    [
        format!("https://huggingface.co/{}/resolve/{}/{}", m.repo, m.rev, m.file),
        format!("https://blob.handy.computer/{}/{}/{}", m.repo, m.rev, m.file),
    ]
}

/// What a model heard: the text, and its segments as (start, end, text) in seconds from the start of the audio, empty
/// when the model gives no times.
pub(crate) struct Heard { pub text: String, pub segments: Vec<(f32, f32, String)> }

/// A model loaded, with a session to run it. `max`: the most samples it takes in one run, 0 for no limit.
#[cfg(feature = "speech")]
pub(crate) struct Engine { session: transcribe_cpp::Session, langs: Vec<String>, auto: bool, max: usize, stream: bool }
/// The Windows cross-check from a Mac builds without transcribe.cpp (Cargo.toml, `speech`).
#[cfg(not(feature = "speech"))]
pub(crate) struct Engine;

#[cfg(feature = "speech")]
impl Engine {
    fn load(m: &Model, dir: &Path) -> Result<Engine, String> {
        // ggml's diagnostics (a line per Metal kernel) go to the `log` crate, which has no logger here, instead of
        // stderr; a failure still comes back as the error
        static QUIET: std::sync::Once = std::sync::Once::new();
        QUIET.call_once(transcribe_cpp::init_logging);
        let e = |e: transcribe_cpp::Error| e.to_string();
        let model = transcribe_cpp::Model::load(dir.join(m.file)).map_err(e)?;
        let caps = model.capabilities().map_err(e)?;
        let max = usize::try_from(caps.max_audio_ms).unwrap_or(0) * RATE as usize / 1000;
        Ok(Engine { session: model.session().map_err(e)?, langs: caps.languages, auto: m.auto, max, stream: m.stream && caps.supports_streaming })
    }

    /// The run options for `language` ("" to let the model hear it): a language the model does not list is left out
    /// (transcribe.cpp refuses it), and a model that must be told one then gets English.
    fn options(&self, language: &str) -> transcribe_cpp::RunOptions {
        let known = |l: &str| self.langs.iter().any(|k| k == l);
        let language = Some(language).filter(|l| !l.is_empty() && known(l)).or_else(|| (!self.auto && known("en")).then_some("en"));
        transcribe_cpp::RunOptions { language: language.map(str::to_string), ..Default::default() }
    }

    /// `samples` at 16 kHz mono, `language` "" to let the model hear it. A language the model does not list is left out
    /// (transcribe.cpp refuses it), and a model that must be told one then gets English. Audio longer than the model takes
    /// in one run (Canary and the first Cohere stop at 400 s) is cut at its quietest moments and run piece by piece.
    pub(crate) fn transcribe(&mut self, samples: &[f32], language: &str) -> Result<Heard, String> {
        let options = self.options(language);
        let mut heard = Heard { text: String::new(), segments: Vec::new() };
        for piece in pieces(samples, self.max) {
            let at = piece.start as f32 / RATE as f32;
            let r = self.session.run(&samples[piece], &options).map_err(|e| e.to_string())?;
            let text = r.text.trim();
            if !text.is_empty() {
                if !heard.text.is_empty() { heard.text.push(' '); }
                heard.text.push_str(text);
            }
            if r.timestamp_kind != transcribe_cpp::TimestampKind::None {
                heard.segments.extend(r.segments.into_iter().map(|s| (at + s.t0_ms as f32 / 1000.0, at + s.t1_ms.max(s.t0_ms) as f32 / 1000.0, s.text)));
            }
        }
        Ok(heard)
    }

    /// Streams `chunks` (16 kHz) through the model while they come, sending the text so far to `text` each time it
    /// changes, until the sender is gone or `stop` is set. Buffered streaming: 5.6 s of context to the left, 560 ms
    /// chunks, 560 ms of lookahead (1.1 s behind the voice). The stream holds the model's compute lease from begin to
    /// drop, so any other run on this model gets Busy meanwhile; it is dropped before this returns, so the offline pass
    /// at the end can run on the same session.
    pub(crate) fn live(&mut self, chunks: &mpsc::Receiver<Vec<f32>>, stop: &AtomicBool, language: &str, text: &dyn Fn(String)) -> Result<(), String> {
        if !self.stream { return Ok(()); }
        let e = |e: transcribe_cpp::Error| e.to_string();
        let run = self.options(language);
        let buffered = transcribe_cpp::ParakeetBufferedStreamOptions { left_ms: Some(5600), chunk_ms: Some(560), right_ms: Some(560) };
        let options = transcribe_cpp::StreamOptions { family: Some(transcribe_cpp::StreamExtension::ParakeetBuffered(buffered)), ..Default::default() };
        let mut stream = self.session.stream(&run, &options).map_err(e)?;
        let mut shown = String::new();
        while !stop.load(Relaxed) {
            let mut pcm = match chunks.recv_timeout(Duration::from_millis(100)) {
                Ok(pcm) => pcm,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            // behind: what queued up meanwhile goes in one feed, so the text catches up instead of lagging further
            for more in chunks.try_iter() { pcm.extend(more); }
            let update = stream.feed(&pcm).map_err(e)?;
            if !(update.committed_changed || update.tentative_changed) { continue; }
            let now = stream.text().display().trim().to_string();
            if now != shown { text(now.clone()); shown = now; }
        }
        Ok(())
    }
}

#[cfg(not(feature = "speech"))]
impl Engine {
    fn load(_: &Model, _: &Path) -> Result<Engine, String> { Err("this build has no speech models".into()) }
    pub(crate) fn transcribe(&mut self, _: &[f32], _: &str) -> Result<Heard, String> { Err("this build has no speech models".into()) }
    pub(crate) fn live(&mut self, _: &mpsc::Receiver<Vec<f32>>, _: &AtomicBool, _: &str, _: &dyn Fn(String)) -> Result<(), String> { Ok(()) }
}

/// A voice's turn as the diarizer gives it: from and to in ms, and the voice (1.., in the order they first spoke).
pub(crate) type SpeakerTurn = (i64, i64, i32);

/// Who spoke when in `samples` (16 kHz mono), with the diarizer in `dir`: its offline preset (it looks 30 s ahead).
/// Loaded for the call and dropped after it: 109 MB, loaded in well under a second, used once per track at Stop.
#[cfg(feature = "speech")]
fn diarize_in(dir: &Path, samples: &[f32]) -> Result<Vec<SpeakerTurn>, String> {
    use transcribe_cpp::{DiarizeExtension, DiarizeOptions, Nemotron3DiarDiarizeOptions, Nemotron3DiarPreset};
    static QUIET: std::sync::Once = std::sync::Once::new();
    QUIET.call_once(transcribe_cpp::init_logging);
    let e = |e: transcribe_cpp::Error| e.to_string();
    let model = transcribe_cpp::Model::load(dir.join(DIARIZER.file)).map_err(e)?;
    let mut session = model.diarize_session().map_err(e)?;
    let preset = Nemotron3DiarDiarizeOptions { preset: Some(Nemotron3DiarPreset::VeryHighLatency) };
    let options = DiarizeOptions { family: Some(DiarizeExtension::Nemotron3Diar(preset)) };
    Ok(session.run(samples, &options).map_err(e)?.into_iter().map(|t| (t.t0_ms, t.t1_ms, t.speaker_id)).collect())
}
#[cfg(not(feature = "speech"))]
fn diarize_in(_: &Path, _: &[f32]) -> Result<Vec<SpeakerTurn>, String> { Err("this build has no speech models".into()) }

/// Whether a meeting's tracks are split into voices: `voice.diarize` is on (the default) and the diarizer is here.
/// Then the folder it is in.
pub(crate) fn diarizer(app: &AppHandle) -> Option<PathBuf> {
    let on = app.state::<super::App>().settings.lock().unwrap()["voice"]["diarize"] != false;
    let dir = models_dir(app).ok()?.join(DIARIZER.id);
    (on && installed(&DIARIZER, &dir)).then_some(dir)
}
/// Who spoke when in one track (meeting.rs, at Stop), with the diarizer `diarizer` found.
pub(crate) fn diarize(dir: &Path, samples: &[f32]) -> Result<Vec<SpeakerTurn>, String> { diarize_in(dir, samples) }

/// Downloads the diarizer in the background when `voice.diarize` is on and it is not here yet: with the meeting
/// model, and at the start of a recording (a Relay that had the meeting model before it). A failure is silent: a meeting
/// without it is transcribed as before, and the next recording tries again.
pub(crate) fn fetch_diarizer(app: &AppHandle) {
    let on = app.state::<super::App>().settings.lock().unwrap()["voice"]["diarize"] != false;
    let Ok(models) = models_dir(app) else { return };
    if !on || installed(&DIARIZER, &models.join(DIARIZER.id)) { return; }
    if !app.state::<Dictation>().downloading.lock().unwrap().insert(DIARIZER.id) { return; }
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = download(&DIARIZER, &models, &|_| {}) { eprintln!("diarizer: {e}"); }
        app.state::<Dictation>().downloading.lock().unwrap().remove(DIARIZER.id);
    });
}

/// The audio cut into runs of at most `max` samples (0: one run), each cut at the quietest 50 ms in the last fifth
/// before the limit, so a cut falls between words.
#[cfg_attr(not(feature = "speech"), allow(dead_code))]
fn pieces(samples: &[f32], max: usize) -> Vec<Range<usize>> {
    const FRAME: usize = RATE as usize / 20;
    if max < 5 * FRAME || samples.len() <= max { return vec![0..samples.len()]; }
    let mut out = Vec::new();
    let mut start = 0;
    while samples.len() - start > max {
        let end = start + max;
        let loudness = |at: usize| samples[at..at + FRAME].iter().map(|s| s * s).sum::<f32>();
        let quietest = (end - max / 5..end - FRAME).step_by(FRAME / 2).min_by(|a, b| loudness(*a).total_cmp(&loudness(*b))).unwrap_or(end - FRAME);
        let cut = quietest + FRAME / 2;
        out.push(start..cut);
        start = cut;
    }
    out.push(start..samples.len());
    out
}

type Loaded = Arc<Mutex<Option<(&'static str, Engine)>>>;
#[derive(Default)]
pub struct Dictation {
    // ponytail: the model in use stays loaded until quit or a switch (its weights are mapped from the file, ~750 MB
    // for Parakeet); unload after some idle minutes if that shows in Activity Monitor
    loaded: Loaded,
    rec: Mutex<Option<Recording>>,
    downloading: Mutex<HashSet<&'static str>>,
}
struct Recording { stop: mpsc::Sender<()>, done: std::thread::JoinHandle<Result<Vec<f32>, String>>, live: Option<Live> }
/// The composer's live text while it records: the worker streaming the audio through the model, and its stop.
struct Live { stop: Arc<AtomicBool>, done: std::thread::JoinHandle<()> }

fn models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join("models"))
}
/// A model counts once its file was checked and moved in place: the marker, written last, holds the file's SHA-256. A
/// folder from before transcribe.cpp (ONNX, or Whisper's ggml .bin) has the hash of what was downloaded then, so it no
/// longer counts and the GGUF is downloaded once.
fn installed(m: &Model, dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(".relay-ok")).is_ok_and(|sum| sum.trim() == m.sha256) && dir.join(m.file).is_file()
}

/// Removes the models from before transcribe.cpp, which nothing loads anymore: a folder of a model in MODELS whose
/// marker holds another hash. One being downloaded is left alone.
fn clear_old_in(models: &Path, busy: &HashSet<&'static str>) {
    for m in MODELS.iter().filter(|m| !busy.contains(m.id)) {
        let dir = models.join(m.id);
        if std::fs::read_to_string(dir.join(".relay-ok")).is_ok_and(|sum| sum.trim() != m.sha256) {
            std::fs::remove_dir_all(&dir).ok();
        }
    }
}
/// At start: the old models out, on a thread of its own (an ONNX folder is up to 1.7 GB).
pub(crate) fn clear_old(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let Ok(models) = models_dir(&app) else { return };
        let busy = app.state::<Dictation>().downloading.lock().unwrap().clone();
        clear_old_in(&models, &busy);
    });
}

fn voice(app: &AppHandle) -> Value {
    app.state::<super::App>().settings.lock().unwrap().get("voice").cloned().unwrap_or(Value::Null)
}

/// The voice settings the backend uses: the model (for a meeting its own, when one is set: the live model), and the
/// language to pass ("" to let the model hear it).
fn picked(app: &AppHandle, meeting: bool) -> Result<(&'static Model, String), String> {
    let voice = voice(app);
    let own = voice["meetingModel"].as_str().filter(|id| meeting && !id.is_empty());
    let m = model(own.or(voice["model"].as_str()).unwrap_or(DEFAULT)).or_else(|_| model(DEFAULT))?;
    Ok((m, language_for(&voice, m, meeting)))
}

/// The language to pass `m` ("" to let it hear it): the one Settings sets, else for a model that cannot hear it the
/// Mac's, else English.
fn language_for(voice: &Value, m: &Model, meeting: bool) -> String {
    match set_language(voice, meeting) {
        Some(l) => l,
        None if m.auto => String::new(),
        None => sys_locale::get_locale().and_then(|l| l.split(['-', '_']).next().map(str::to_string))
            .filter(|l| m.langs.contains(&l.as_str())).unwrap_or_else(|| "en".into()),
    }
}

/// The model a meeting's final transcript is made with after Stop (`voice.finalModel`), over the whole recording; None
/// when it is unset ("Same as live"), unknown, or the live model itself: then the live lines are the transcript.
fn final_of(voice: &Value, live: &Model) -> Option<&'static Model> {
    voice["finalModel"].as_str().filter(|id| !id.is_empty()).and_then(|id| model(id).ok()).filter(|m| m.id != live.id)
}

/// For meeting.rs at Stop: the final model when one is set apart from the live one, and whether it is on this
/// computer. None: the transcript is made as before.
pub(crate) fn final_model(app: &AppHandle) -> Option<(&'static str, bool)> {
    let live = picked(app, true).ok()?.0;
    let m = final_of(&voice(app), live)?;
    Some((m.id, models_dir(app).is_ok_and(|dir| installed(m, &dir.join(m.id)))))
}

/// Lets go of `id` when it is the model loaded: after a meeting's final pass, which dictation and the next meeting's
/// live transcript do not use (Cohere Transcribe 2 is 2.4 GB).
pub(crate) fn unload_model(app: &AppHandle, id: &str) {
    let state = app.state::<Dictation>();
    let mut held = state.loaded.lock().unwrap();
    if held.as_ref().is_some_and(|(loaded, _)| *loaded == id) { *held = None; }
}

/// The language Settings › Voice sets, None to let the model hear it ("auto" or nothing). A meeting takes
/// `voice.meetingLanguage` when it has one ("" or unset: the same as dictation's `voice.language`).
fn set_language(voice: &Value, meeting: bool) -> Option<String> {
    let own = voice["meetingLanguage"].as_str().filter(|l| meeting && !l.is_empty());
    own.or(voice["language"].as_str()).filter(|l| !l.is_empty() && *l != "auto").map(str::to_string)
}

/// The model, loaded on first use or after a switch. Whoever takes the lock first loads it, the other waits.
fn with_model<T>(loaded: &Loaded, m: &'static Model, dir: &Path, f: impl FnOnce(&mut Engine) -> Result<T, String>) -> Result<T, String> {
    let mut held = loaded.lock().unwrap();
    if held.as_ref().map(|(id, _)| *id) != Some(m.id) {
        *held = None; // the old one out before the new one comes in
        *held = Some((m.id, Engine::load(m, dir)?));
    }
    f(&mut held.as_mut().unwrap().1)
}

/// Runs `f` with the model a meeting uses, loaded, and the language to transcribe in (src/meeting.rs).
/// Err("model") when that model is not downloaded. The model is out of its slot while `f` runs, not behind the lock:
/// a call that hangs (whisper on Metal after a sleep) then leaves the slot empty for the next one to load afresh,
/// instead of holding the lock for good. Whatever dictation loaded meanwhile stays in the slot.
/// `language` (the meeting's, see meeting.rs) wins over Settings; a model that does not know it hears the language itself.
/// `final_pass`: the final model (`final_model`) instead of the live one; the one loaded before goes out of memory first.
pub(crate) fn with_meeting_model<T>(app: &AppHandle, final_pass: bool, language: Option<String>, f: impl FnOnce(&mut Engine, &str) -> Result<T, String>) -> Result<T, String> {
    let (live, set) = picked(app, true)?;
    let voice = voice(app);
    let (m, set) = match final_of(&voice, live).filter(|_| final_pass) {
        Some(m) => (m, language_for(&voice, m, true)),
        None => (live, set),
    };
    let language = language.unwrap_or(set);
    let dir = models_dir(app)?.join(m.id);
    if !installed(m, &dir) { return Err("model".into()); }
    let loaded = &app.state::<Dictation>().loaded;
    let mut taken = {
        let mut held = loaded.lock().unwrap();
        if held.as_ref().map(|(id, _)| *id) != Some(m.id) {
            *held = None;
            *held = Some((m.id, Engine::load(m, &dir)?));
        }
        held.take().unwrap()
    };
    let result = f(&mut taken.1, &language);
    loaded.lock().unwrap().get_or_insert(taken);
    result
}

/// Err("model") when the model a meeting uses is not downloaded, so no recording starts that cannot be transcribed.
pub(crate) fn meeting_model_ready(app: &AppHandle) -> Result<(), String> {
    let m = picked(app, true)?.0;
    if installed(m, &models_dir(app)?.join(m.id)) { Ok(()) } else { Err("model".into()) }
}

#[derive(Serialize)]
pub struct ModelInfo { id: &'static str, mb: u32, langs: &'static [&'static str], auto: bool, stream: bool, installed: bool, downloading: bool, progress: Option<f64> }

/// How far a download is, 0..1, by the size of its partial file; None when there is none (not downloading, or between
/// the download and the check).
fn progress_of(m: &Model, models: &Path) -> Option<f64> {
    let got = std::fs::metadata(models.join(format!("{}.part", m.file))).ok()?.len();
    Some((got as f64 / m.bytes as f64).min(0.99))
}
fn info(m: &'static Model, models: &Path, busy: &HashSet<&'static str>) -> ModelInfo {
    let downloading = busy.contains(m.id);
    ModelInfo {
        id: m.id,
        mb: (m.bytes as f64 / 1_000_000.0).round() as u32,
        langs: m.langs,
        auto: m.auto,
        stream: m.stream,
        installed: installed(m, &models.join(m.id)),
        downloading,
        progress: if downloading { progress_of(m, models) } else { None },
    }
}

/// Every model Settings › Voice offers, with whether it is on this computer.
#[tauri::command]
pub fn dictation_models(app: AppHandle, state: State<Dictation>) -> Result<Vec<ModelInfo>, String> {
    let dir = models_dir(&app)?;
    let busy = state.downloading.lock().unwrap();
    Ok(MODELS.iter().map(|m| info(m, &dir, &busy)).collect())
}

/// The speaker model (the diarizer) as Settings › Voice shows it under Meetings › Tell speakers apart: its size, whether
/// it is here, and how far its background download is (see `fetch_diarizer`).
#[tauri::command]
pub fn dictation_diarizer(app: AppHandle, state: State<Dictation>) -> Result<ModelInfo, String> {
    Ok(info(&DIARIZER, &models_dir(&app)?, &*state.downloading.lock().unwrap()))
}

/// Whether the model picked in Settings › Voice is on this computer.
#[tauri::command]
pub fn dictation_model(app: AppHandle) -> Result<bool, String> {
    let m = picked(&app, false)?.0;
    Ok(installed(m, &models_dir(&app)?.join(m.id)))
}

/// Downloads a model (`id`, or the picked one) and checks it, reporting 0..1 on `on_progress`. curl is on every Mac
/// and in Windows 10 and later.
#[tauri::command]
pub async fn dictation_download(app: AppHandle, state: State<'_, Dictation>, id: Option<String>, on_progress: Channel<f64>) -> Result<(), String> {
    let m = match id { Some(id) => model(&id)?, None => picked(&app, false)?.0 };
    if !state.downloading.lock().unwrap().insert(m.id) { return Err("busy".into()); }
    let dir = models_dir(&app)?;
    let done = tauri::async_runtime::spawn_blocking(move || download(m, &dir, &|p| { on_progress.send(p).ok(); })).await.map_err(|e| e.to_string());
    state.downloading.lock().unwrap().remove(m.id);
    done??;
    // the diarizer comes with the model meetings use
    if picked(&app, true).is_ok_and(|(meeting, _)| meeting.id == m.id) { fetch_diarizer(&app); }
    Ok(())
}

fn download(m: &Model, models: &Path, progress: &dyn Fn(f64)) -> Result<(), String> {
    std::fs::create_dir_all(models).map_err(|e| e.to_string())?;
    let part = models.join(format!("{}.part", m.file));
    let unpack = models.join(format!("{}.unpack", m.id));
    // the first address that answers wins; a failed one leaves at most a partial file, which the next overwrites
    let fetched = urls(m).iter().any(|url| {
        let Ok(mut curl) = Command::new("curl").args(["-fsSL", "-o"]).arg(&part).arg(url).spawn() else { return false };
        loop {
            match curl.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) => {}
                Err(_) => break false,
            }
            let got = std::fs::metadata(&part).map(|f| f.len()).unwrap_or(0);
            progress((got as f64 / m.bytes as f64).min(0.99));
            std::thread::sleep(Duration::from_millis(250));
        }
    });
    let result = (|| {
        if !fetched { return Err("download failed".to_string()); }
        if sha256(&part)? != m.sha256 { return Err("the download is damaged (checksum differs)".into()); }
        // the file goes into a folder aside, which then takes the model's place: a loaded model's mapped file is never
        // written over
        std::fs::remove_dir_all(&unpack).ok();
        std::fs::create_dir_all(&unpack).map_err(|e| e.to_string())?;
        std::fs::rename(&part, unpack.join(m.file)).map_err(|e| e.to_string())?;
        let dir = models.join(m.id);
        std::fs::remove_dir_all(&dir).ok();
        std::fs::rename(&unpack, &dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(".relay-ok"), m.sha256).map_err(|e| e.to_string())
    })();
    std::fs::remove_file(&part).ok();
    std::fs::remove_dir_all(&unpack).ok();
    if result.is_ok() { progress(1.0); }
    result
}

/// The file's SHA-256 as lowercase hex, read in chunks (a model is up to 2.4 GB).
fn sha256(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path).map_err(|e| e.to_string())?, &mut hasher).map_err(|e| e.to_string())?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The app quits: the loaded model goes first. ggml's Metal device is a C++ static that asserts at exit() while a
/// model still holds GPU buffers (ggml-metal-device.m `ggml_metal_rsets_free`): Relay aborted on every quit and update
/// after a dictation when whisper.cpp ran it. A model busy transcribing is left alone rather than waited for.
pub(crate) fn unload(app: &AppHandle) {
    if let Some(d) = app.try_state::<Dictation>() { if let Ok(mut held) = d.loaded.try_lock() { *held = None; } }
}

/// Removes a downloaded model, unloading it when it is the one in use.
#[tauri::command]
pub fn dictation_delete(app: AppHandle, state: State<Dictation>, id: String) -> Result<(), String> {
    let m = model(&id)?;
    let mut held = state.loaded.lock().unwrap();
    if held.as_ref().is_some_and(|(loaded, _)| *loaded == m.id) { *held = None; }
    std::fs::remove_dir_all(models_dir(&app)?.join(m.id)).map_err(|e| e.to_string())
}


/// Starts recording the default microphone; the input level (0..1) arrives on `on_level` about 15 times a second.
/// Loads the model meanwhile, so it is ready when the recording stops. Err("model") when it is not downloaded yet.
/// `live` (the composer asks, quick capture does not): the words so far arrive on `on_text` while it records, when
/// Settings › Voice has live text on and the model streams; what `dictation_stop` answers replaces them.
#[tauri::command]
pub fn dictation_start(app: AppHandle, on_level: Channel<f32>, live: Option<bool>, on_text: Channel<String>) -> Result<(), String> {
    let text = (live == Some(true)).then(|| Box::new(move |t: String| { on_text.send(t).ok(); }) as Box<dyn Fn(String) + Send>);
    start(&app, Box::new(move |level| { on_level.send(level).ok(); }), text)
}

/// Whether the composer shows the words while they are said: `voice.liveText` is on (off unless true) and the model
/// can stream.
fn live_text(app: &AppHandle, m: &Model) -> bool {
    m.stream && app.state::<super::App>().settings.lock().unwrap()["voice"]["liveText"] == true
}

/// Starts recording, the level going to `level` (the composer's channel, or the pill of anywhere.rs), the words so far
/// to `text` when it is given and live text is on (dictate-anywhere gives none: it pastes once, at the end). Nothing
/// when it already records.
pub(crate) fn start(app: &AppHandle, level: Box<dyn Fn(f32) + Send>, text: Option<Box<dyn Fn(String) + Send>>) -> Result<(), String> {
    let state = app.state::<Dictation>();
    let (m, language) = picked(app, false)?;
    let dir = models_dir(app)?.join(m.id);
    if !installed(m, &dir) { return Err("model".into()); }
    // switched off in Windows' privacy settings: say so (meeting.rs, the same answer) instead of recording silence
    if super::permissions::microphone_off() { return Err("microphone".into()); }
    let mut rec = state.rec.lock().unwrap();
    if rec.is_some() { return Ok(()); }
    let loaded = state.loaded.clone();
    let text = text.filter(|_| live_text(app, m));
    let (chunks, live) = match text {
        // the worker loads the model and streams the audio through it as it comes
        Some(text) => {
            let (into, chunks) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let halt = stop.clone();
            let done = std::thread::spawn(move || stream_live(&loaded, m, &dir, &chunks, &halt, &language, &*text));
            (Some(into), Some(Live { stop, done }))
        }
        None => {
            std::thread::spawn(move || { with_model(&loaded, m, &dir, |_| Ok(())).ok(); });
            (None, None)
        }
    };
    let (stop, stopped) = mpsc::channel();
    let (ready, started) = mpsc::channel();
    let done = std::thread::spawn(move || record(stopped, ready, level, chunks));
    // the stream opens on its own thread (it may not move between threads), its error comes back here
    if let Err(e) = started.recv().map_err(|e| e.to_string()).and_then(|r| r) {
        if let Some(live) = live { live.stop.store(true, Relaxed); }
        return Err(e);
    }
    *rec = Some(Recording { stop, done, live });
    Ok(())
}

/// The live text's worker: the model out of its slot while it streams, as `with_meeting_model` takes it, so a meeting
/// that needs this model meanwhile loads a handle of its own instead of meeting the stream's lease (Busy). Back in the
/// slot once the stream is dropped, for the offline pass at the end; a failed stream only ends the live text.
fn stream_live(loaded: &Loaded, m: &'static Model, dir: &Path, chunks: &mpsc::Receiver<Vec<f32>>, stop: &AtomicBool, language: &str, text: &dyn Fn(String)) {
    let taken = {
        let mut held = loaded.lock().unwrap();
        if held.as_ref().map(|(id, _)| *id) != Some(m.id) {
            *held = None;
            match Engine::load(m, dir) { Ok(engine) => *held = Some((m.id, engine)), Err(_) => return }
        }
        held.take()
    };
    let Some(mut taken) = taken else { return };
    if let Err(e) = taken.1.live(chunks, stop, language, text) { eprintln!("dictation: live text: {e}"); }
    loaded.lock().unwrap().get_or_insert(taken);
}

fn record(stopped: mpsc::Receiver<()>, ready: mpsc::Sender<Result<(), String>>, level: Box<dyn Fn(f32) + Send>, live: Option<mpsc::Sender<Vec<f32>>>) -> Result<Vec<f32>, String> {
    let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
    let peak = Arc::new(Mutex::new(0f32));
    let opened = (|| {
        let device = cpal::default_host().default_input_device().ok_or("no microphone")?;
        let config = device.default_input_config().map_err(|e| e.to_string())?;
        // ponytail: f32 only, which is what CoreAudio gives; convert other formats if a microphone ever asks for it
        if config.sample_format() != cpal::SampleFormat::F32 { return Err(format!("unsupported microphone format {}", config.sample_format())); }
        let (rate, channels) = (config.sample_rate(), config.channels() as usize);
        let (into, loudest) = (samples.clone(), peak.clone());
        let stream = device.build_input_stream(
            config.config(),
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                let mono = data.chunks(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32);
                let mut out = into.lock().unwrap();
                let mut top = 0f32;
                for s in mono { top = top.max(s.abs()); out.push(s); }
                let mut p = loudest.lock().unwrap();
                *p = p.max(top);
            },
            |e| eprintln!("dictation: {e}"),
            None,
        ).map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok::<_, String>((stream, rate))
    })();
    let (stream, rate) = match opened {
        Ok(v) => { ready.send(Ok(())).ok(); v }
        Err(e) => { ready.send(Err(e.clone())).ok(); return Err(e); }
    };
    // the live text gets the new audio at 16 kHz every tick; `Down` carries its position over, as a meeting's does
    let (mut down, mut sent) = (super::meeting::Down::new(rate), 0);
    while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(Duration::from_millis(66)) {
        level(std::mem::take(&mut *peak.lock().unwrap()).min(1.0));
        if let Some(live) = &live {
            let mut chunk = Vec::new();
            {
                let all = samples.lock().unwrap();
                down.push(&all[sent..], &mut chunk);
                sent = all.len();
            }
            if !chunk.is_empty() { live.send(chunk).ok(); }
        }
    }
    drop(live);
    drop(stream);
    let recorded = std::mem::take(&mut *samples.lock().unwrap());
    Ok(resample(&recorded, rate, RATE))
}

/// Linear interpolation between the microphone's rate and the models'. Fine for speech that is downsampled; a
/// windowed-sinc resampler would only matter for music.
pub(crate) fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() { return input.to_vec(); }
    let step = from as f64 / to as f64;
    let n = (input.len() as f64 / step) as usize;
    (0..n).map(|i| {
        let pos = i as f64 * step;
        let (j, frac) = (pos as usize, (pos.fract()) as f32);
        let a = input[j];
        let b = *input.get(j + 1).unwrap_or(&a);
        a + (b - a) * frac
    }).collect()
}

/// Stops the recording and returns its text, "" when nothing was said.
#[tauri::command]
pub async fn dictation_stop(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || stop(&app)).await.map_err(|e| e.to_string())?
}

/// Whether a recording runs.
pub(crate) fn recording(app: &AppHandle) -> bool { app.state::<Dictation>().rec.lock().unwrap().is_some() }

/// Stops the recording and returns its text (blocking while it transcribes), "" when nothing was said.
pub(crate) fn stop(app: &AppHandle) -> Result<String, String> {
    let state = app.state::<Dictation>();
    let Some(rec) = state.rec.lock().unwrap().take() else { return Ok(String::new()) };
    rec.stop.send(()).ok();
    // the live text stops first: its stream is dropped and the model back in its slot before the offline pass below
    // runs over the whole recording, whose text replaces what was shown
    if let Some(live) = rec.live {
        live.stop.store(true, Relaxed);
        live.done.join().ok();
    }
    let (m, language) = picked(app, false)?;
    let dir = models_dir(app)?.join(m.id);
    let loaded = state.loaded.clone();
    {
        let samples = rec.done.join().map_err(|_| "the recording thread panicked".to_string())??;
        // under a third of a second is a click on the button, not speech
        if samples.len() < RATE as usize / 3 { return Ok(String::new()); }
        // macOS hands over silence, not an error, when Relay may not use the microphone
        if samples.iter().all(|s| *s == 0.0) { return Err("silent".into()); }
        with_model(&loaded, m, &dir, |engine| engine.transcribe(&samples, &language).map(|heard| heard.text))
    }
}

/// Stops the recording and throws it away.
#[tauri::command]
pub fn dictation_cancel(state: State<Dictation>) {
    if let Some(rec) = state.rec.lock().unwrap().take() {
        rec.stop.send(()).ok();
        if let Some(live) = rec.live { live.stop.store(true, Relaxed); }
    }
}


/// For the real-model tests (here and in meeting.rs): the model `id` (or the diarizer) in `models`, downloaded and
/// checked first when it is not there yet; its folder.
#[cfg(all(test, feature = "speech"))]
pub(crate) fn ready_for_test(models: &Path, id: &str) -> PathBuf {
    let m = if id == DIARIZER.id { &DIARIZER } else { model(id).unwrap() };
    let dir = models.join(m.id);
    if !installed(m, &dir) { download(m, models, &|_| {}).unwrap(); }
    assert!(installed(m, &dir));
    dir
}
#[cfg(all(test, feature = "speech"))]
pub(crate) fn engine_for_test(models: &Path, id: &str) -> Engine { Engine::load(model(id).unwrap(), &ready_for_test(models, id)).unwrap() }

#[cfg(test)]
mod tests {
    use super::{clear_old_in, installed, model, pieces, resample, sha256, MODELS, RATE};
    use std::collections::HashSet;

    #[test]
    fn sha256_of_a_known_file() {
        let path = std::env::temp_dir().join(format!("relay-sha256-{}", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        let sum = sha256(&path);
        std::fs::remove_file(&path).ok();
        // FIPS 180-2's example for "abc"
        assert_eq!(sum.unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(sha256(std::path::Path::new("/no/such/file")).is_err());
    }
    #[test]
    fn a_meeting_takes_its_own_language_else_dictations() {
        use serde_json::json;
        let lang = |v: serde_json::Value, meeting: bool| super::set_language(&v, meeting);
        assert_eq!(lang(json!({ "language": "nl" }), true).as_deref(), Some("nl"));
        assert_eq!(lang(json!({ "language": "nl", "meetingLanguage": "" }), true).as_deref(), Some("nl"));
        assert_eq!(lang(json!({ "language": "nl", "meetingLanguage": "fr" }), true).as_deref(), Some("fr"));
        // its own "auto" lets the model hear it, whatever dictation's is; dictation never takes the meeting's
        assert_eq!(lang(json!({ "language": "nl", "meetingLanguage": "auto" }), true), None);
        assert_eq!(lang(json!({ "language": "auto", "meetingLanguage": "fr" }), false), None);
        assert_eq!(lang(json!({}), true), None);
    }

    #[test]
    fn a_final_model_is_one_apart_from_the_live_one() {
        use serde_json::json;
        let live = model("parakeet-v3").unwrap();
        let id = |v: serde_json::Value| super::final_of(&v, live).map(|m| m.id);
        assert_eq!(id(json!({ "finalModel": "cohere-2" })), Some("cohere-2"));
        // unset, "Same as live", the live model itself or one Relay does not know: the live lines are the transcript
        assert_eq!(id(json!({})), None);
        assert_eq!(id(json!({ "finalModel": "" })), None);
        assert_eq!(id(json!({ "finalModel": "parakeet-v3" })), None);
        assert_eq!(id(json!({ "finalModel": "no-such-model" })), None);
    }

    #[test]
    fn resample_keeps_duration_and_shape() {
        let second: Vec<f32> = (0..48_000).map(|i| (i as f32 / 48_000.0 * 440.0 * std::f32::consts::TAU).sin()).collect();
        let out = resample(&second, 48_000, 16_000);
        assert_eq!(out.len(), 16_000);
        assert!((out[3] - second[9]).abs() < 1e-6);
        assert_eq!(resample(&second[..10], 16_000, 16_000), second[..10].to_vec());
    }
    #[test]
    fn every_model_is_one_pinned_gguf() {
        let mut ids = HashSet::new();
        for m in MODELS {
            assert!(ids.insert(m.id), "{} twice", m.id);
            assert!(m.file.ends_with(".gguf") && m.repo.starts_with("handy-computer/") && m.rev.len() == 40, "{}", m.id);
            assert!(m.sha256.len() == 64 && m.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", m.id);
            assert!(!m.langs.is_empty() && m.bytes > 0, "{}", m.id);
        }
        // the ids of before stay, so a saved setting keeps its model
        for id in ["parakeet-v3", "parakeet-v2", "canary-1b-v2", "cohere", "whisper-turbo", "moonshine-base"] { model(id).unwrap(); }
        assert_eq!(MODELS[0].id, super::DEFAULT);
        // only the unified model streams; the diarizer is pinned as the others and nobody picks it
        assert_eq!(MODELS.iter().filter(|m| m.stream).map(|m| m.id).collect::<Vec<_>>(), ["nemotron-unified"]);
        let d = &super::DIARIZER;
        assert!(d.file.ends_with(".gguf") && d.repo.starts_with("handy-computer/") && d.rev.len() == 40 && d.sha256.len() == 64 && d.bytes > 0);
        assert!(model(d.id).is_err());
    }
    #[test]
    fn a_model_from_before_transcribe_cpp_is_not_installed_and_is_cleared() {
        let models = std::env::temp_dir().join(format!("relay-models-{}", std::process::id()));
        std::fs::remove_dir_all(&models).ok();
        let (v3, turbo, cohere) = (model("parakeet-v3").unwrap(), model("whisper-turbo").unwrap(), model("cohere").unwrap());
        // Parakeet as transcribe-rs unpacked it: ONNX files, the marker holding the archive's hash
        let old = models.join(v3.id);
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("encoder-model.int8.onnx"), b"onnx").unwrap();
        std::fs::write(old.join(".relay-ok"), "43d37191602727524a7d8c6da0eef11c4ba24320f5b4730f1a2497befc2efa77").unwrap();
        // Whisper's GGUF, current
        let new = models.join(turbo.id);
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join(turbo.file), b"gguf").unwrap();
        std::fs::write(new.join(".relay-ok"), turbo.sha256).unwrap();
        // the old Cohere, but downloading its GGUF right now
        let busy = models.join(cohere.id);
        std::fs::create_dir_all(&busy).unwrap();
        std::fs::write(busy.join(".relay-ok"), "ea2257d52434f3644574f187dcdcf666e302cd11b92866116ab8e14cd9c887f0").unwrap();
        assert!(!installed(v3, &old));
        assert!(installed(turbo, &new));
        assert!(!installed(cohere, &busy));
        clear_old_in(&models, &HashSet::from(["cohere"]));
        assert!(!old.exists(), "the ONNX folder is gone");
        assert!(installed(turbo, &new), "the current model stays");
        assert!(busy.exists(), "the model being downloaded is left alone");
        std::fs::remove_dir_all(&models).ok();
    }
    #[test]
    fn long_audio_is_cut_in_its_quietest_moments() {
        let speech = |n: usize| (0..n).map(|i| (i as f32 * 0.3).sin() * 0.5).collect::<Vec<f32>>();
        let r = RATE as usize;
        // 25 s of speech, 1 s of silence, 25 s of speech: a limit of 30 s cuts in the silence
        let mut audio = speech(25 * r);
        audio.extend(vec![0.0; r]);
        audio.extend(speech(25 * r));
        let cuts = pieces(&audio, 30 * r);
        assert_eq!(cuts.len(), 2);
        assert!((25 * r..26 * r).contains(&cuts[0].end), "cut at {}", cuts[0].end);
        assert_eq!(cuts[1], cuts[0].end..audio.len());
        // no limit, or audio within it: one run
        assert_eq!(pieces(&audio, 0), vec![0..audio.len()]);
        assert_eq!(pieces(&audio, 60 * r), vec![0..audio.len()]);
        // no silence anywhere: every piece within the limit and nothing lost
        let long = speech(100 * r);
        let cuts = pieces(&long, 30 * r);
        assert!(cuts.iter().all(|c| c.len() <= 30 * r));
        assert_eq!(cuts.iter().map(|c| c.len()).sum::<usize>(), long.len());
    }

    /// Real models on a real recording, through the code dictation and meetings use (download, check, load, transcribe):
    /// `RELAY_STT_MODELS=<folder> RELAY_STT_WAV=<16 kHz mono 16-bit wav> RELAY_STT_MODEL=parakeet-v3,granite-speech-5
    /// cargo test -p relay --lib dictation::tests::real_models -- --ignored --nocapture`, `RELAY_STT_LANG` to pass one.
    /// A model not in the folder yet is downloaded into it.
    #[cfg(feature = "speech")]
    #[test]
    #[ignore]
    fn real_models() {
        let (Ok(models), Ok(wav), Ok(ids)) = (std::env::var("RELAY_STT_MODELS"), std::env::var("RELAY_STT_WAV"), std::env::var("RELAY_STT_MODEL")) else { return };
        let models = std::path::PathBuf::from(models);
        let mut reader = hound::WavReader::open(&wav).unwrap();
        assert_eq!((reader.spec().sample_rate, reader.spec().channels), (RATE, 1));
        let samples: Vec<f32> = reader.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let lang = std::env::var("RELAY_STT_LANG").unwrap_or_default();
        for id in ids.split(',') {
            let m = model(id).unwrap();
            let dir = models.join(m.id);
            if !installed(m, &dir) { super::download(m, &models, &|_| {}).unwrap(); }
            assert!(installed(m, &dir));
            let started = std::time::Instant::now();
            let mut engine = super::Engine::load(m, &dir).unwrap();
            let loaded = started.elapsed();
            let heard = engine.transcribe(&samples, &lang).unwrap();
            println!("{id}: load {loaded:.1?}, transcribe {:.1?}, {} segments\n  {}", started.elapsed() - loaded, heard.segments.len(), heard.text);
            assert!(!heard.text.is_empty());
        }
    }

    /// Live text on a real model and recording, as the composer gets it: the audio fed in 100 ms chunks at the pace it
    /// is spoken, the text so far collected, then the offline pass over the whole clip on the same engine (the stream
    /// must have let go of the model), whose text replaces it. `RELAY_STT_MODELS=<folder> RELAY_STT_WAV=<16 kHz mono
    /// 16-bit wav> cargo test -p relay --lib dictation::tests::real_live_text -- --ignored --nocapture`.
    #[cfg(feature = "speech")]
    #[test]
    #[ignore]
    fn real_live_text() {
        use std::sync::atomic::AtomicBool;
        use std::sync::{mpsc, Mutex};
        let (Ok(models), Ok(wav)) = (std::env::var("RELAY_STT_MODELS"), std::env::var("RELAY_STT_WAV")) else { return };
        let samples: Vec<f32> = hound::WavReader::open(&wav).unwrap().samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect();
        let lang = std::env::var("RELAY_STT_LANG").unwrap_or_default();
        let mut engine = super::engine_for_test(std::path::Path::new(&models), "nemotron-unified");
        let (into, chunks) = mpsc::channel();
        let feeder = {
            let samples = samples.clone();
            std::thread::spawn(move || for chunk in samples.chunks(RATE as usize / 10) {
                into.send(chunk.to_vec()).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(100));
            })
        };
        // a meeting meanwhile, on the same model: a handle of its own, which the stream's lease does not hold up
        let meeting = {
            let (models, clip) = (models.clone(), samples[..samples.len().min(5 * RATE as usize)].to_vec());
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(2));
                super::engine_for_test(std::path::Path::new(&models), "nemotron-unified").transcribe(&clip, "").map(|h| h.text)
            })
        };
        let started = std::time::Instant::now();
        let seen = Mutex::new(Vec::<(f32, String)>::new());
        engine.live(&chunks, &AtomicBool::new(false), &lang, &|text| seen.lock().unwrap().push((started.elapsed().as_secs_f32(), text))).unwrap();
        feeder.join().unwrap();
        let meeting = meeting.join().unwrap();
        println!("a second handle while it streamed: {meeting:?}");
        assert!(meeting.is_ok_and(|t| !t.is_empty()));
        let seen = seen.into_inner().unwrap();
        println!("{} updates; the first, a middle one and the last:", seen.len());
        for (at, text) in [&seen[0], &seen[seen.len() / 2], &seen[seen.len() - 1]] { println!("live {at:>5.1} s: {text}"); }
        let final_text = engine.transcribe(&samples, &lang).unwrap().text;
        println!("offline (replaces it): {final_text}");
        assert!(seen.len() >= 2, "the text grew while it was spoken");
        assert!(seen[0].0 < samples.len() as f32 / RATE as f32 - 1.0, "the first words came before the end");
        assert!(!final_text.is_empty());
    }
}
