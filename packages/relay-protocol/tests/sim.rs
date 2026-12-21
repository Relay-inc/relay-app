// One host, three subscribers and a fake link per subscriber, driven by a seed. The link drops (losing frames in
// flight both ways), delays and reconnects; afterwards it is healthy and everything must have converged.
use relay_protocol::*;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};

const SEEDS: u64 = 400;
const STEPS: usize = 300;

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pct(&mut self, p: u64) -> bool {
        self.next() % 100 < p
    }
}

// the stand-in for the reducer: order-sensitive, so a reordered or repeated event changes the result
fn fold(state: &Value, payload: &Value) -> Value {
    let (n, h, k) = (state["n"].as_u64().unwrap(), state["h"].as_u64().unwrap(), payload["k"].as_u64().unwrap());
    json!({ "n": n + 1, "h": h.wrapping_mul(31).wrapping_add(k) })
}

struct Dev {
    name: String,
    sub: Subscriber,
    state: Value,
    seen: u64,
    up: bool,
    to_host: VecDeque<String>,
    to_sub: VecDeque<String>,
    issued: Vec<(String, u64)>,
    outcomes: HashMap<String, Vec<Outcome>>,
}

struct Sim {
    seed: u64,
    rng: Rng,
    host: Host,
    devs: Vec<Dev>,
    applied: HashMap<u64, usize>,
    now: u64,
    counter: u64,
}

impl Sim {
    fn new(seed: u64) -> Sim {
        let mut rng = Rng::new(seed);
        let cap = 4 + rng.below(24);
        let devs = (0..3)
            .map(|i| Dev {
                name: format!("d{i}"),
                sub: Subscriber::new(format!("d{i}"), i == 2, seed),
                state: Value::Null,
                seen: 0,
                up: false,
                to_host: VecDeque::new(),
                to_sub: VecDeque::new(),
                issued: vec![],
                outcomes: HashMap::new(),
            })
            .collect();
        let mut sim = Sim { seed, rng, host: Host::new(1, json!({ "n": 0, "h": 0 }), cap), devs, applied: HashMap::new(), now: 0, counter: 0 };
        for i in 0..3 {
            sim.connect(i);
        }
        sim
    }

    fn connect(&mut self, i: usize) {
        let d = &mut self.devs[i];
        d.up = true;
        d.to_host = d.sub.connect().iter().map(Frame::encode).collect();
        d.to_sub.clear();
    }

    fn disconnect(&mut self, i: usize) {
        let d = &mut self.devs[i];
        d.up = false;
        d.to_host.clear();
        d.to_sub.clear();
        // half the time the host does not notice and keeps sending into the void
        if self.rng.pct(50) {
            self.host.drop_subscriber(&self.devs[i].name);
        }
    }

    fn route(&mut self, frames: Vec<(String, Frame)>) {
        for (name, f) in frames {
            let d = self.devs.iter_mut().find(|d| d.name == name).unwrap();
            if d.up {
                d.to_sub.push_back(f.encode());
            }
        }
    }

    fn append(&mut self, k: u64) {
        let state = fold(self.host.state(), &json!({ "k": k }));
        let out = self.host.append(json!({ "k": k }), state);
        self.route(out);
    }

    fn to_host(&mut self, i: usize) {
        let Some(line) = self.devs[i].to_host.pop_front() else { return };
        let (host, applied) = (&mut self.host, &mut self.applied);
        let mut effects = vec![];
        let replies = host.receive(&self.devs[i].name, Frame::decode(&line).unwrap(), self.now, |_, body| {
            let n = body["n"].as_u64().unwrap();
            *applied.entry(n).or_default() += 1;
            effects.push(n);
            Outcome::Applied
        });
        self.devs[i].to_sub.extend(replies.iter().map(Frame::encode));
        for n in effects {
            self.append(1000 + n);
        }
    }

    fn to_sub(&mut self, i: usize) {
        let seed = self.seed;
        let d = &mut self.devs[i];
        let Some(line) = d.to_sub.pop_front() else { return };
        let step = d.sub.receive(Frame::decode(&line).unwrap());
        match step.update {
            Some(Update::State(s)) => {
                d.state = s;
                d.seen = d.sub.cursor();
            }
            Some(Update::Event(seq, p)) => {
                assert_eq!(seq, d.seen + 1, "seed {seed}: {} saw event {seq} after {}", d.name, d.seen);
                d.seen = seq;
                d.state = fold(&d.state, &p);
            }
            None => {}
        }
        for (id, o) in step.done {
            d.outcomes.entry(id).or_default().push(o);
        }
        d.to_host.extend(step.reply.iter().map(Frame::encode));
        if step.reconnect {
            self.connect(i);
        }
    }

    fn command(&mut self, i: usize) {
        self.counter += 1;
        let n = self.counter;
        let d = &mut self.devs[i];
        let (id, frame) = d.sub.command("add", json!({ "n": n }));
        d.issued.push((id, n));
        if d.up {
            d.to_host.push_back(frame.encode());
        }
    }

    fn pump(&mut self, chaos: bool) {
        for i in 0..self.devs.len() {
            if !self.devs[i].up {
                continue;
            }
            if chaos && self.rng.pct(3) {
                self.disconnect(i);
                continue;
            }
            if !chaos || self.rng.pct(60) {
                self.to_host(i);
            }
            if !chaos || self.rng.pct(60) {
                self.to_sub(i);
            }
        }
    }

    fn step(&mut self) {
        self.now += 1000;
        let i = self.rng.below(3);
        match self.rng.below(10) {
            0..=2 => {
                self.counter += 1;
                self.append(self.counter);
            }
            3 | 4 if self.devs[i].sub.epoch().is_some() => self.command(i),
            5 => self.disconnect(i),
            6 if !self.devs[i].up => self.connect(i),
            7 => {
                if let Some(m) = self.host.min_acked() {
                    self.host.trim(m);
                }
            }
            8 => {
                let pings = self.host.pings(self.now);
                self.route(pings);
            }
            _ => {}
        }
        self.pump(true);
    }

    fn quiet(&self) -> bool {
        self.devs.iter().all(|d| d.up && d.to_host.is_empty() && d.to_sub.is_empty() && d.sub.pending() == 0)
    }

    fn settle(&mut self) {
        for i in 0..self.devs.len() {
            if !self.devs[i].up {
                self.connect(i);
            }
        }
        for _ in 0..10_000 {
            if self.quiet() {
                return;
            }
            self.pump(false);
        }
        panic!("seed {}: did not settle", self.seed);
    }

    fn check(&self) {
        let seed = self.seed;
        for d in &self.devs {
            assert_eq!(d.state, *self.host.state(), "seed {seed}: {} state differs", d.name);
            assert_eq!(d.sub.cursor(), self.host.seq(), "seed {seed}: {} cursor differs", d.name);
            for (id, n) in &d.issued {
                assert_eq!(d.outcomes.get(id).map(Vec::as_slice), Some(&[Outcome::Applied][..]), "seed {seed}: {id} outcome");
                assert_eq!(self.applied.get(n), Some(&1), "seed {seed}: command {n} applied wrong number of times");
            }
        }
        let issued: usize = self.devs.iter().map(|d| d.issued.len()).sum();
        assert_eq!(self.applied.len(), issued, "seed {seed}: applied something nobody issued");
    }
}

#[test]
fn many_seeds_converge() {
    for seed in 1..=SEEDS {
        let mut sim = Sim::new(seed);
        for _ in 0..STEPS {
            sim.step();
        }
        sim.settle();
        sim.check();
    }
}
