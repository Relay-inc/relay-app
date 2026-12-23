// Automations: a vault project runs a prompt on its own, on a schedule. Each one is in the app settings under
// `automations` (project -> list, like `pipelines`), edited in the Automations view:
//
//   {id, name, on, prompt, trigger: {kind: hourly|daily|weekdays|weekly|cron, time: "HH:MM", day: 0-6, cron},
//    precheck, agent (empty: Claude Code), model, permissions: ask|edits|full, grace (minutes), repo}
//
// A run is an orchestrator worker with origin `schedule` (ref: the automation's id) and destination `waiting`: its end
// is kept on the worker and shows in Waiting for you unless it reports `nothing` (orch.rs). Before it starts, the
// precheck (a shell command in the repo, else the vault) must exit 0 within 60 s, or the run is skipped without a turn.
// `@last` in the prompt and the precheck is the start of the previous run.
//
// Automations is beta, behind a switch in Settings › Labs: off, the scheduler fires nothing and Run now is refused.
// The scheduler ticks every 30 s while the app runs. A fire time missed while the Mac slept or the app was closed runs
// once at the next tick if it is at most `grace` minutes old, else it is recorded as missed. The pure part (cron,
// next fire, the missed-run decision, @last) knows nothing of Tauri, so relay-server can run it too (#715).
//
// Per automation in automations.json (app data): the fire time handled last and the run history, newest last.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDateTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use tauri::{AppHandle, Emitter, Manager};

use super::{data_dir, need_vault, orch, App};

/// The precheck's limit.
const PRECHECK_S: u64 = 60;
/// Missed-run grace when the automation sets none.
const GRACE_MIN: i64 = 60;
/// Runs kept per automation.
const RUNS_KEPT: usize = 50;

// ---------- the pure part

/// A five-field cron line (minute hour day-of-month month day-of-week, Sunday 0 or 7), as bit sets.
#[derive(Clone, Debug, PartialEq)]
pub struct Cron { min: u64, hour: u32, dom: u32, mon: u16, dow: u8, dom_any: bool, dow_any: bool }

fn field(s: &str, lo: u32, hi: u32) -> Result<(u64, bool), String> {
    let mut bits = 0u64;
    for part in s.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, st)) => (r, st.parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(|| format!("bad step in {s}"))?),
            None => (part, 1),
        };
        let (a, b) = if range == "*" { (lo, hi) } else {
            let num = |x: &str| x.parse::<u32>().ok().filter(|n| (lo..=hi).contains(n)).ok_or_else(|| format!("{x} is out of {lo}-{hi}"));
            match range.split_once('-') {
                Some((a, b)) => (num(a)?, num(b)?),
                None => { let a = num(range)?; (a, if part.contains('/') { hi } else { a }) }
            }
        };
        if a > b { return Err(format!("{range} runs backwards")); }
        for n in (a..=b).step_by(step as usize) { bits |= 1 << n; }
    }
    Ok((bits, s == "*"))
}

pub fn parse_cron(line: &str) -> Result<Cron, String> {
    let f: Vec<&str> = line.split_whitespace().collect();
    let [mi, h, dom, mon, dow] = f[..] else { return Err("a cron line has five fields: minute hour day month weekday".into()) };
    let (dow_bits, dow_any) = field(dow, 0, 7)?;
    let (dom_bits, dom_any) = field(dom, 1, 31)?;
    Ok(Cron { min: field(mi, 0, 59)?.0, hour: field(h, 0, 23)?.0 as u32, dom: dom_bits as u32, mon: field(mon, 1, 12)?.0 as u16,
        // 7 is Sunday too
        dow: ((dow_bits | (dow_bits >> 7)) & 0x7f) as u8, dom_any, dow_any })
}

/// A trigger as a cron line: a preset at its time (hourly at its minute, weekly on its day), or its own cron.
pub fn cron_of(trigger: &Value) -> Result<Cron, String> {
    let kind = trigger["kind"].as_str().unwrap_or("daily");
    if kind == "cron" { return parse_cron(trigger["cron"].as_str().unwrap_or("")); }
    let time = trigger["time"].as_str().unwrap_or("09:00");
    let (h, m) = time.split_once(':').and_then(|(h, m)| Some((h.parse::<u32>().ok()?, m.parse::<u32>().ok()?)))
        .filter(|(h, m)| *h < 24 && *m < 60).ok_or_else(|| format!("{time} is no time"))?;
    let day = trigger["day"].as_u64().unwrap_or(1).min(6);
    parse_cron(&match kind {
        "hourly" => format!("{m} * * * *"),
        "daily" => format!("{m} {h} * * *"),
        "weekdays" => format!("{m} {h} * * 1-5"),
        "weekly" => format!("{m} {h} * * {day}"),
        k => return Err(format!("no trigger {k}")),
    })
}

fn day_ok(c: &Cron, t: NaiveDateTime) -> bool {
    let dom = c.dom & (1 << t.day()) != 0;
    let dow = c.dow & (1 << t.weekday().num_days_from_sunday()) != 0;
    c.mon & (1 << t.month()) != 0 && match (c.dom_any, c.dow_any) {
        (true, true) => true,
        (true, false) => dow,
        (false, true) => dom,
        (false, false) => dom || dow, // cron's rule: both set means either
    }
}

/// The first fire time strictly after `t` (local wall time, to the minute), within a year and a day.
pub fn next_after(c: &Cron, t: NaiveDateTime) -> Option<NaiveDateTime> {
    let mut x = t.with_second(0)?.with_nanosecond(0)? + Duration::minutes(1);
    let end = t + Duration::days(367);
    while x <= end {
        if !day_ok(c, x) { x = (x.date() + Duration::days(1)).and_hms_opt(0, 0, 0)?; continue; }
        if c.hour & (1 << x.hour()) == 0 { x = x.with_minute(0)? + Duration::hours(1); continue; }
        if c.min & (1 << x.minute()) == 0 { x += Duration::minutes(1); continue; }
        return Some(x);
    }
    None
}

/// What a tick does with an automation: nothing due, run for this fire time, or record it as missed.
#[derive(Debug, PartialEq)]
pub enum Due { Nothing, Run(NaiveDateTime), Missed(NaiveDateTime) }

/// The fire times after `handled` up to `now`: the latest of them runs if it is at most `grace` minutes old, else it
/// is missed; earlier ones in the same gap are passed over (one run at wake, not one per missed time). Also returns
/// what is handled after this tick.
pub fn due(c: &Cron, handled: NaiveDateTime, now: NaiveDateTime, grace: i64) -> (Due, NaiveDateTime) {
    let mut latest = None;
    let mut t = handled;
    // shortcut: at most 10 000 fire times walked (a week of minute-by-minute crons); a longer gap counts as missed
    for _ in 0..10_000 {
        match next_after(c, t) { Some(n) if n <= now => { latest = Some(n); t = n; } _ => break }
    }
    match latest {
        None => (Due::Nothing, handled),
        Some(at) if now - at <= Duration::minutes(grace) => (Due::Run(at), now),
        Some(at) => (Due::Missed(at), now),
    }
}

/// `@last` in a prompt or precheck: the previous run's start.
pub fn fill_last(text: &str, last: &str) -> String { text.replace("@last", last) }

/// A trigger in words, in English (the run's header line; the view says it in the user's language).
pub fn words(trigger: &Value) -> String {
    const DAYS: [&str; 7] = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"];
    let time = trigger["time"].as_str().unwrap_or("09:00");
    match trigger["kind"].as_str().unwrap_or("daily") {
        "hourly" => format!("hourly at :{}", time.split_once(':').map_or("00", |x| x.1)),
        "weekdays" => format!("weekdays {time}"),
        "weekly" => format!("{} {time}", DAYS[trigger["day"].as_u64().unwrap_or(1).min(6) as usize]),
        "cron" => format!("cron {}", trigger["cron"].as_str().unwrap_or("")),
        _ => format!("daily {time}"),
    }
}

/// A run's result from its worker: running, found (a report to read), nothing, needs-you (blocked), failed.
pub fn result_of(state: &str, status: Option<&str>) -> &'static str {
    match (state, status) {
        ("running", _) => "running",
        ("done", Some("nothing")) => "nothing",
        ("done", _) => "found",
        ("blocked", _) => "needs-you",
        _ => "failed",
    }
}

/// The Claude Code permission mode for an automation's Permissions.
pub fn mode_for(permissions: &str) -> &'static str {
    match permissions { "edits" => "acceptEdits", "full" => "bypassPermissions", _ => "default" }
}

// ---------- the app: settings, state, the tick and a run

/// One run in the history: a skipped or missed one carries its own result, a worker's comes from the worker.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Run {
    pub at: i64,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub worker: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
struct Kept {
    /// the last fire time handled (ms); a new or changed trigger starts from now
    handled: i64,
    /// the trigger `handled` was for, to tell an edit
    #[serde(default)]
    trigger: Value,
    #[serde(default)]
    runs: Vec<Run>,
}
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn file(app: &AppHandle) -> std::path::PathBuf { data_dir(app).join("automations.json") }
fn load(app: &AppHandle) -> HashMap<String, Kept> { crate::util::read_json(file(app)) }
fn save(app: &AppHandle, k: &HashMap<String, Kept>) { std::fs::write(file(app), serde_json::to_string(k).unwrap_or_default()).ok(); }
fn change(app: &AppHandle, id: &str, f: impl FnOnce(&mut Kept)) {
    let _g = LOCK.lock().unwrap();
    let mut all = load(app);
    f(all.entry(id.to_string()).or_default());
    save(app, &all);
}

/// Every automation in the settings, with its project.
fn all(app: &AppHandle) -> Vec<(String, Value)> {
    let s = app.state::<App>().settings.lock().unwrap()["automations"].clone();
    s.as_object().into_iter().flatten()
        .flat_map(|(p, list)| list.as_array().into_iter().flatten().map(move |a| (p.clone(), a.clone())))
        .filter(|(_, a)| a["id"].as_str().is_some_and(|i| !i.is_empty())).collect()
}
fn find(app: &AppHandle, id: &str) -> Option<(String, Value)> { all(app).into_iter().find(|(_, a)| a["id"] == id) }

fn local(ms: i64) -> NaiveDateTime { DateTime::from_timestamp_millis(ms).unwrap_or_default().with_timezone(&Local).naive_local() }
fn epoch(t: NaiveDateTime) -> i64 {
    // shortcut: a wall time in a DST gap is taken an hour later; good enough for a schedule
    Local.from_local_datetime(&t).earliest().or_else(|| Local.from_local_datetime(&(t + Duration::hours(1))).earliest())
        .map_or(0, |d| d.timestamp_millis())
}
fn now() -> i64 { chrono::Utc::now().timestamp_millis() }

/// The permission mode of an automation's run (session spawn), None for any other conversation.
pub fn mode_of(app: &AppHandle, key: &str) -> Option<String> {
    if !orch::is_worker(key) { return None; }
    let w = orch::load(app).into_iter().find(|w| w.key == key)?;
    let o = w.origin();
    if o.kind != orch::OriginKind::Schedule { return None; }
    let (_, a) = find(app, o.reference.as_str()?)?;
    Some(mode_for(a["permissions"].as_str().unwrap_or("ask")).to_string())
}

/// Every 30 s: fire what is due, record what was missed.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        tick(&app);
        std::thread::sleep(std::time::Duration::from_secs(30));
    });
}

fn tick(app: &AppHandle) {
    let t = now();
    // Automations (beta) off in Labs counts as every automation off: nothing fires, and switching it on again starts
    // from then instead of catching up on what was due meanwhile
    let beta = crate::automations_on(&app.state::<App>().settings.lock().unwrap());
    for (project, a) in all(app) {
        let id = a["id"].as_str().unwrap_or_default().to_string();
        let Ok(cron) = cron_of(&a["trigger"]) else { continue };
        let mut fire = None;
        change(app, &id, |k| {
            // off, new or with another trigger: nothing from before counts
            if !beta || a["on"] != true || k.handled == 0 || k.trigger != a["trigger"] { k.handled = t; k.trigger = a["trigger"].clone(); return; }
            let grace = a["grace"].as_i64().unwrap_or(GRACE_MIN);
            let (d, handled) = due(&cron, local(k.handled), local(t), grace);
            k.handled = epoch(handled).max(k.handled);
            match d {
                Due::Run(at) => fire = Some(epoch(at)),
                Due::Missed(at) => k.runs.push(Run { at: epoch(at), result: Some("missed".into()), summary: format!("past the {grace} min grace"), worker: None }),
                Due::Nothing => {}
            }
        });
        if let Some(at) = fire {
            let app = app.clone();
            std::thread::spawn(move || run(&app, &project, &a, true, at));
        }
    }
    trim_and_tell(app);
}

fn trim_and_tell(app: &AppHandle) {
    let _g = LOCK.lock().unwrap();
    let mut all = load(app);
    let mut changed = false;
    for k in all.values_mut() { if k.runs.len() > RUNS_KEPT { k.runs.drain(..k.runs.len() - RUNS_KEPT); changed = true; } }
    if changed { save(app, &all); }
}

/// The previous run's start as `@last` reads it (RFC 3339, local offset); a first run looks back a day.
fn last_of(runs: &[Run], now: i64) -> String {
    let at = runs.iter().rev().find(|r| r.result.as_deref() != Some("missed")).map_or(now - 86_400_000, |r| r.at);
    DateTime::from_timestamp_millis(at).unwrap_or_default().with_timezone(&Local).to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// One run: the precheck (unless run by hand), then a worker. `at`: the fire time, or now for Run now.
fn run(app: &AppHandle, project: &str, a: &Value, precheck: bool, at: i64) {
    let id = a["id"].as_str().unwrap_or_default();
    let kept = load(app).remove(id).unwrap_or_default();
    let last = last_of(&kept.runs, at);
    let record = |r: Run| { change(app, id, |k| k.runs.push(r)); app.emit("automations", json!({"id": id})).ok(); };
    let skip = |summary: String| record(Run { at, result: Some("skipped".into()), summary, worker: None });
    let workers = orch::load(app);
    if kept.runs.iter().rev().find_map(|r| r.worker.as_ref()).is_some_and(|k| workers.iter().any(|w| &w.key == k && w.state == "running")) {
        return skip("The previous run still runs.".into());
    }
    let st = app.state::<App>();
    let repo = a["repo"].as_str().filter(|r| !r.is_empty()).map(String::from);
    let check = a["precheck"].as_str().unwrap_or("").trim();
    if precheck && !check.is_empty() {
        let dir = match repo.clone().map(Ok).unwrap_or_else(|| need_vault(&st)) { Ok(d) => d, Err(e) => return skip(e) };
        if let Err(out) = orch::checks(&st.path, &dir, &fill_last(check, &last), std::time::Duration::from_secs(PRECHECK_S)) {
            let line = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
            return skip(if line.is_empty() { "Precheck: no.".into() } else { format!("Precheck: {line}") });
        }
    }
    let name = a["name"].as_str().unwrap_or("Automation");
    let title = format!("{name} · {}", local(at).format("%H:%M"));
    let task = format!("Run by {name} · {}\n\n{}", words(&a["trigger"]), fill_last(a["prompt"].as_str().unwrap_or(""), &last));
    let model = a["model"].as_str().filter(|m| !m.is_empty()).map(String::from);
    // an agent switched off since: a failed run says so, it never quietly runs on another with other permissions
    let agent = a["agent"].as_str().unwrap_or("").to_string();
    if !agent.is_empty() && !crate::agents::enabled(&st.settings.lock().unwrap()).iter().any(|p| p.id() == agent && p.caps().orch) {
        return record(Run { at, result: Some("failed".into()), summary: format!("{agent} is switched off in Settings › Agents"), worker: None });
    }
    let origin = orch::Origin { kind: orch::OriginKind::Schedule, reference: json!(id) };
    match orch::start_routed(app, title, task, project.to_string(), repo, agent, model, origin, orch::Destination::Waiting) {
        Ok(w) => record(Run { at, worker: Some(w.key), ..Default::default() }),
        Err(e) => record(Run { at, result: Some("failed".into()), summary: e, worker: None }),
    }
}

/// The view's list: each automation as configured, with its project, its next fire time (ms, null when off) and its
/// runs newest first, a worker's run resolved to its result, summary and duration.
#[tauri::command]
pub fn automations(app: AppHandle) -> Vec<Value> {
    let kept = load(&app);
    let workers = orch::load(&app);
    let t = now();
    all(&app).into_iter().map(|(project, a)| {
        let id = a["id"].as_str().unwrap_or_default();
        let next = (a["on"] == true).then(|| cron_of(&a["trigger"]).ok().and_then(|c| next_after(&c, local(t)))).flatten().map(epoch);
        let runs: Vec<Value> = kept.get(id).map(|k| k.runs.iter().rev().map(|r| {
            let w = r.worker.as_ref().and_then(|k| workers.iter().find(|w| &w.key == k));
            let result = r.result.clone().unwrap_or_else(|| w.map_or("failed", |w| result_of(&w.state, w.report.as_ref().map(|x| x.status.as_str()))).to_string());
            let summary = w.and_then(|w| w.report.as_ref()).map(|x| x.summary.lines().next().unwrap_or("").chars().take(200).collect()).unwrap_or_else(|| r.summary.clone());
            json!({"at": r.at, "result": result, "summary": summary, "worker": r.worker, "ended": w.and_then(|w| w.ended)})
        }).collect()).unwrap_or_default();
        let mut out = a.clone();
        out["project"] = json!(project);
        out["next"] = json!(next);
        out["runs"] = json!(runs);
        out
    }).collect()
}

/// Run now: at once, without the precheck.
#[tauri::command]
pub async fn automation_run(app: AppHandle, id: String) -> Result<(), String> {
    if !crate::automations_on(&app.state::<App>().settings.lock().unwrap()) { return Err("Automations is off: switch it on in Settings › Labs".into()); }
    let (project, a) = find(&app, &id).ok_or("no such automation")?;
    tauri::async_runtime::spawn_blocking(move || run(&app, &project, &a, false, now())).await.map_err(|e| e.to_string())
}

/// The next three fire times of a trigger (ms), for the sheet; Err: why the trigger is not one.
#[tauri::command]
pub fn automation_next(trigger: Value) -> Result<Vec<i64>, String> {
    let c = cron_of(&trigger)?;
    let mut t = local(now());
    let mut out = vec![];
    while out.len() < 3 { let Some(n) = next_after(&c, t) else { break }; out.push(epoch(n)); t = n; }
    if out.is_empty() { return Err("never fires".into()); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    // 2026-12-11 is a Friday
    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime { NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, m, 0).unwrap() }
    fn next(trigger: Value, t: NaiveDateTime) -> NaiveDateTime { next_after(&cron_of(&trigger).unwrap(), t).unwrap() }

    #[test]
    fn next_fire_per_preset() {
        let now = at(11, 10, 30);
        assert_eq!(next(json!({"kind": "hourly", "time": "00:15"}), now), at(11, 11, 15));
        assert_eq!(next(json!({"kind": "daily", "time": "09:00"}), now), at(12, 9, 0));
        assert_eq!(next(json!({"kind": "daily", "time": "11:00"}), now), at(11, 11, 0));
        assert_eq!(next(json!({"kind": "weekdays", "time": "09:00"}), now), at(14, 9, 0), "Friday after 9: Monday");
        assert_eq!(next(json!({"kind": "weekdays", "time": "09:00"}), at(10, 9, 0)), at(11, 9, 0), "strictly after");
        assert_eq!(next(json!({"kind": "weekly", "time": "07:00", "day": 1}), now), at(14, 7, 0));
        assert_eq!(next(json!({"kind": "weekly", "time": "07:00", "day": 0}), now), at(13, 7, 0));
        assert!(cron_of(&json!({"kind": "daily", "time": "25:00"})).is_err());
    }

    #[test]
    fn next_fire_by_cron() {
        let now = at(11, 10, 30);
        let cron = |c: &str| next(json!({"kind": "cron", "cron": c}), now);
        assert_eq!(cron("*/20 * * * *"), at(11, 10, 40));
        assert_eq!(cron("0 8-20/4 * * 1-5"), at(11, 12, 0));
        assert_eq!(cron("0 3 * * *"), at(12, 3, 0));
        assert_eq!(cron("0 9 1 * *"), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap().and_hms_opt(9, 0, 0).unwrap());
        assert_eq!(cron("0 9 * * 7"), at(13, 9, 0), "7 is Sunday");
        assert_eq!(cron("0 9 15 * 1"), at(14, 9, 0), "day and weekday both set: either");
        for bad in ["", "* * * *", "60 * * * *", "* * * * mon", "5-1 * * * *"] { assert!(parse_cron(bad).is_err(), "{bad}"); }
        assert!(next_after(&parse_cron("0 0 31 2 *").unwrap(), now).is_none(), "never");
    }

    #[test]
    fn on_time_missed_within_grace_and_past_it() {
        let c = cron_of(&json!({"kind": "weekdays", "time": "09:00"})).unwrap();
        assert_eq!(due(&c, at(11, 8, 0), at(11, 8, 59), 60), (Due::Nothing, at(11, 8, 0)), "not yet");
        assert_eq!(due(&c, at(11, 8, 0), at(11, 9, 0), 60), (Due::Run(at(11, 9, 0)), at(11, 9, 0)), "on time");
        assert_eq!(due(&c, at(11, 9, 0), at(11, 9, 30), 60).0, Due::Nothing, "once");
        assert_eq!(due(&c, at(10, 18, 0), at(11, 9, 45), 60), (Due::Run(at(11, 9, 0)), at(11, 9, 45)), "asleep, woke within grace");
        assert_eq!(due(&c, at(10, 18, 0), at(11, 11, 20), 60), (Due::Missed(at(11, 9, 0)), at(11, 11, 20)), "past the grace");
        // closed the whole week: one run for the latest time, not one per day
        assert_eq!(due(&c, at(4, 18, 0), at(11, 9, 10), 60).0, Due::Run(at(11, 9, 0)));
    }

    #[test]
    fn last_is_filled_in_and_results_named() {
        assert_eq!(fill_last("gh issue list --search 'created:>@last'", "2026-12-10T09:00:00+01:00"), "gh issue list --search 'created:>2026-12-10T09:00:00+01:00'");
        let runs = [Run { at: 1_000, ..Default::default() }, Run { at: 2_000, result: Some("missed".into()), ..Default::default() }];
        let last = last_of(&runs, 5_000);
        assert_eq!(DateTime::parse_from_rfc3339(&last).unwrap().timestamp_millis(), 1_000, "the missed one did not run");
        assert_eq!(DateTime::parse_from_rfc3339(&last_of(&[], 86_400_000)).unwrap().timestamp_millis(), 0, "a first run looks back a day");
        assert_eq!([result_of("done", Some("nothing")), result_of("done", Some("done")), result_of("blocked", Some("blocked")), result_of("silent", None), result_of("running", None)],
            ["nothing", "found", "needs-you", "failed", "running"]);
        assert_eq!([mode_for("ask"), mode_for("edits"), mode_for("full"), mode_for("")], ["default", "acceptEdits", "bypassPermissions", "default"]);
        assert_eq!(words(&json!({"kind": "weekly", "time": "07:00", "day": 1})), "Mondays 07:00");
    }

    #[test]
    fn a_failing_precheck_skips_without_a_turn() {
        // the precheck is orch::checks with the 60 s limit: exit 0 runs, anything else is the skip's last line
        let d = std::env::temp_dir();
        let path = std::env::var("PATH").unwrap_or_default();
        let s = std::time::Duration::from_secs(PRECHECK_S);
        assert!(orch::checks(&path, d.to_str().unwrap(), &fill_last("test -n '@last'", "x"), s).is_ok());
        let out = orch::checks(&path, d.to_str().unwrap(), "echo no new issues; exit 1", s).unwrap_err();
        assert_eq!(out.lines().rev().find(|l| !l.trim().is_empty()), Some("no new issues"));
    }
}
