// Which conversations have an agent being started or a message on its way, and the one way into a conversation's slot.
// A start goes over the network (a work machine) or waits for a broker: only its own conversation waits for that, never
// the table of agents (App.procs), which every other conversation and the window read.
use super::Proc;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The conversations at work, true for a message on its way, false for an agent being taken back.
/// Lock order everywhere: a conversation's start, then `vault_gate`, then `procs`: never wait here with one of those held.
#[derive(Default)]
pub(crate) struct Starts { on: Mutex<HashMap<String, bool>>, ended: Condvar }
/// A conversation taken by `Starts::begin`, until dropped.
pub(crate) struct Starting<'a> { of: &'a Starts, key: String }
impl Drop for Starting<'_> {
    fn drop(&mut self) {
        self.of.on.lock().unwrap().remove(&self.key);
        self.of.ended.notify_all();
    }
}
impl Starts {
    /// Takes `key`, after whoever has it: a second message, or a stop, waits for the start under way.
    pub fn begin(&self, key: &str) -> Starting<'_> {
        let mut on = self.ended.wait_while(self.on.lock().unwrap(), |on| on.contains_key(key)).unwrap();
        on.insert(key.into(), true);
        Starting { of: self, key: key.into() }
    }
    /// Takes `key` to take its agent back, None when something else is at work on it.
    pub fn try_begin(&self, key: &str) -> Option<Starting<'_>> {
        let mut on = self.on.lock().unwrap();
        if on.contains_key(key) { return None; }
        on.insert(key.into(), false);
        Some(Starting { of: self, key: key.into() })
    }
    /// Until nothing is at work on `key`: what `procs` says of it then is not halfway a start.
    pub fn wait(&self, key: &str) { drop(self.ended.wait_while(self.on.lock().unwrap(), |on| on.contains_key(key)).unwrap()); }
    /// Until no message is on its way in any conversation.
    pub fn wait_sent(&self) { drop(self.ended.wait_while(self.on.lock().unwrap(), |on| on.values().any(|sent| *sent)).unwrap()); }
    /// The conversations a message is on its way in.
    pub fn sending(&self) -> Vec<String> { self.on.lock().unwrap().iter().filter(|(_, sent)| **sent).map(|(k, _)| k.clone()).collect() }
}

/// The vault lock while a start holds it. A start on a work machine lets it go before it goes over the network.
pub(super) type Gate<'a> = Option<MutexGuard<'a, ()>>;
/// The locks of a start (App's).
pub(super) struct Locks<'a> { pub starts: &'a Starts, pub gate: &'a Mutex<()>, pub procs: &'a Mutex<HashMap<String, Proc>> }
/// What a conversation's slot needs: nothing (leave it), its agent as it is, or a new one instead of the one given, with `T`.
pub(super) enum Slot<T> { Leave, Keep, Start(Option<Proc>, T) }

/// The one way to reach a conversation's agent, started when `look` says so. `look` and `write` run with `procs` held,
/// `launch` without: it puts the new agent in the slot itself, and hears whether the replaced one held mail text.
/// `write` gets None when the agent ended meanwhile. None: `look` left the slot alone.
pub(super) fn in_slot<'a, T, R>(at: Locks<'a>, key: &str, look: impl FnOnce(&mut HashMap<String, Proc>) -> Result<Slot<T>, String>,
        launch: impl FnOnce(&mut Gate<'a>, bool, T) -> Result<(), String>, write: impl FnOnce(Option<&mut Proc>) -> Result<R, String>) -> Result<Option<R>, String> {
    let _start = at.starts.begin(key);
    let mut gate: Gate = Some(at.gate.lock().unwrap());
    let mut procs = at.procs.lock().unwrap();
    match look(&mut procs)? {
        Slot::Leave => return Ok(None),
        // only an agent here is fenced: a line to a work machine holds up no vault change and no start here
        Slot::Keep => if procs.get(key).is_some_and(|x| x.remote) { drop(gate.take()); },
        Slot::Start(old, with) => {
            drop(procs);
            let tainted = old.is_some_and(|mut x| { x.child.kill().ok(); x.tainted });
            launch(&mut gate, tainted, with)?;
            procs = at.procs.lock().unwrap();
        }
    }
    write(procs.get_mut(key)).map(Some)
}

/// Stops a conversation's agent, false when it has none. One being started is stopped once it is there, and the next one
/// starts after this one is gone. Stopping one on a work machine goes over the network, so nothing else waits for it.
pub(super) fn end(at: Locks, key: &str) -> bool {
    let _start = at.starts.begin(key);
    kill(at.procs, key)
}
fn kill(procs: &Mutex<HashMap<String, Proc>>, key: &str) -> bool {
    let x = procs.lock().unwrap().remove(key);
    x.map(|mut x| x.child.kill().ok()).is_some()
}
/// As `end`, with the turn that runs interrupted first: what it wrote so far is in its transcript then, where a kill alone
/// loses it. Killed after `wait` all the same. A message sent meanwhile waits, as in `end`.
pub(super) fn end_turn(at: Locks, key: &str, wait: Duration) -> bool {
    let _start = at.starts.begin(key);
    let turns = || at.procs.lock().unwrap().get(key).map_or(0, |x| x.turns.count());
    let sent = at.procs.lock().unwrap().get_mut(key).filter(|x| x.turns.busy()).and_then(|x| {
        let line = crate::agents::get(x.provider).ok()?.interrupt()?;
        writeln!(x.stdin, "{line}").and_then(|_| x.stdin.flush()).ok()?;
        Some(x.turns.count())
    });
    if let Some(before) = sent {
        let until = Instant::now() + wait;
        while turns() >= before && Instant::now() < until { std::thread::sleep(Duration::from_millis(20)); }
    }
    kill(at.procs, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker;
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{mpsc, Arc};

    const SLOW: Duration = Duration::from_millis(1500);
    /// What does not wait for the slow server, on a loaded machine too.
    const AT_ONCE: Duration = Duration::from_millis(700);

    /// A server that takes a launch and answers it only after SLOW.
    fn slow_server() -> std::net::SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        std::thread::spawn(move || for mut s in l.incoming().flatten() { std::thread::sleep(SLOW); s.write_all(b"!").ok(); });
        at
    }
    #[derive(Default)]
    struct App { starts: Starts, gate: Mutex<()>, procs: Mutex<HashMap<String, Proc>>, launched: AtomicU32, stopped: Arc<AtomicU32> }
    impl App {
        fn locks(&self) -> Locks<'_> { Locks { starts: &self.starts, gate: &self.gate, procs: &self.procs } }
        fn proc(&self, key: &str) -> Proc {
            let (pid, stopped) = (self.launched.fetch_add(1, Ordering::SeqCst) + 1, self.stopped.clone());
            let agent = broker::Agent::remote(pid, Arc::new(move |_| { stopped.fetch_add(1, Ordering::SeqCst); Ok(()) }));
            let mut x = Proc::of_meta(agent, Box::new(std::io::sink()), broker::Meta { key: key.into(), provider: "claude".into(), model: "".into(), effort: "".into(), tainted: false, pid, account: "".into(), turns: 0, hosted: false }, "claude");
            x.remote = true;
            x
        }
        /// A message as `send` gives it: started on `server` when there is no agent, `began` told once the launch is under way.
        fn message(&self, key: &str, server: Option<std::net::SocketAddr>, began: Option<mpsc::Sender<()>>) -> Result<u32, String> {
            in_slot(self.locks(), key, |procs| Ok(if procs.contains_key(key) { Slot::Keep } else { Slot::Start(None, ()) }), |gate, _, ()| {
                if let Some(at) = server {
                    drop(gate.take());
                    let mut s = TcpStream::connect(at).map_err(|e| e.to_string())?;
                    if let Some(b) = began { b.send(()).ok(); }
                    s.read_exact(&mut [0]).map_err(|e| e.to_string())?;
                }
                let x = self.proc(key);
                self.procs.lock().unwrap().insert(key.into(), x);
                Ok(())
            }, |x| Ok(x.ok_or("no agent")?.child.id())).map(Option::unwrap)
        }
    }
    /// `f` while conversation "slow" is being started on a server that takes SLOW to answer.
    fn while_starting(f: impl FnOnce(&App, std::net::SocketAddr)) {
        let (app, at, (began, under_way)) = (App::default(), slow_server(), mpsc::channel());
        std::thread::scope(|s| {
            s.spawn(|| app.message("slow", Some(at), Some(began)).unwrap());
            under_way.recv().unwrap();
            f(&app, at);
        });
    }

    // a conversation started on a slow server held `procs` until it answered: the window froze and no other conversation went on
    #[test]
    fn a_slow_server_holds_up_only_the_conversation_it_starts() {
        while_starting(|app, _| {
            let t = Instant::now();
            assert!(app.procs.lock().unwrap().is_empty(), "the table is free, and the agent is not in it yet");
            assert_eq!(app.starts.sending(), ["slow"]);
            app.message("other", None, None).unwrap();
            app.message("other", None, None).unwrap();
            assert!(end(app.locks(), "other"));
            app.starts.wait("other");
            assert!(t.elapsed() < AT_ONCE, "waited {:?} for another conversation's server", t.elapsed());
        });
    }

    #[test]
    fn a_second_message_waits_for_the_start_and_goes_to_the_same_agent() {
        while_starting(|app, at| {
            assert!(app.starts.try_begin("slow").is_none(), "not taken back while it starts");
            assert_eq!(app.message("slow", Some(at), None), Ok(1));
            assert_eq!(app.launched.load(Ordering::SeqCst), 1);
        });
    }

    #[test]
    fn a_stop_during_the_start_stops_the_agent_once_it_is_there() {
        while_starting(|app, _| {
            assert!(end(app.locks(), "slow"));
            assert_eq!(app.stopped.load(Ordering::SeqCst), 1);
            assert!(app.procs.lock().unwrap().is_empty());
        });
    }

    /// Conversation "c" with a turn running, whose agent ends it when `obeys` and hears its lines in what comes back.
    fn at_work(app: &App, obeys: bool) -> Arc<Mutex<Vec<u8>>> {
        struct Agent(Arc<Mutex<Vec<u8>>>);
        impl Write for Agent {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0.lock().unwrap().extend(b); Ok(b.len()) }
            fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
        }
        let heard = Arc::new(Mutex::new(vec![]));
        let mut x = app.proc("c");
        x.stdin = Box::new(Agent(heard.clone()));
        x.sent();
        if !obeys { x.sent(); }
        app.procs.lock().unwrap().insert("c".into(), x);
        heard
    }

    // a stop killed the agent in the middle of its answer: Claude keeps nothing of such a turn, "Send now" went to an agent that forgot it
    #[test]
    fn a_stop_interrupts_the_turn_and_kills_once_it_ended() {
        let app = App::default();
        let heard = at_work(&app, true);
        std::thread::scope(|s| {
            let stop = s.spawn(|| { let t = Instant::now(); (end_turn(app.locks(), "c", Duration::from_secs(20)), t.elapsed()) });
            while heard.lock().unwrap().is_empty() { std::thread::yield_now(); }
            assert_eq!(app.stopped.load(Ordering::SeqCst), 0, "not killed while the turn ends");
            assert!(app.starts.try_begin("c").is_none(), "a message sent now waits for the stop");
            app.procs.lock().unwrap().get_mut("c").unwrap().turn_ended();
            let (stopped, took) = stop.join().unwrap();
            assert!(stopped && took < Duration::from_secs(10), "{took:?}");
        });
        assert!(String::from_utf8_lossy(&heard.lock().unwrap()).contains("\"interrupt\""));
        assert_eq!(app.stopped.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_turn_that_does_not_end_is_killed_and_an_idle_agent_is_not_interrupted() {
        let app = App::default();
        at_work(&app, false);
        assert!(end_turn(app.locks(), "c", Duration::from_millis(100)));
        assert_eq!(app.stopped.load(Ordering::SeqCst), 1);
        let heard = at_work(&app, true);
        app.procs.lock().unwrap().get_mut("c").unwrap().turn_ended();
        assert!(end_turn(app.locks(), "c", Duration::from_secs(20)));
        assert!(heard.lock().unwrap().is_empty());
        assert!(!end_turn(app.locks(), "c", Duration::from_secs(20)), "nothing runs");
    }

    #[test]
    fn quitting_waits_for_a_message_on_its_way_not_for_an_agent_taken_back() {
        while_starting(|app, _| {
            let _back = app.starts.try_begin("elsewhere").unwrap();
            app.starts.wait_sent();
            assert!(app.procs.lock().unwrap().contains_key("slow"));
        });
    }

    #[test]
    fn a_failed_start_leaves_the_conversation_free() {
        let app = App::default();
        let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(app.message("k", Some(gone), None).is_err());
        assert!(app.starts.sending().is_empty());
        assert_eq!(app.message("k", None, None), Ok(1));
    }
}
