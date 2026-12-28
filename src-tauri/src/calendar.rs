// Google Calendar, read-only, through each calendar's secret iCal address: no OAuth. The address is the secret
// (whoever has it reads the calendar), so it lives in the keychain (secrets.rs, service relay-calendar, account the
// calendar's email), goes to curl over stdin and never reaches the webview. settings.json only keeps
// `calendar.feeds[].email`. The webview asks for the meetings of the day and shows them under Today, the ones about to
// start on top, with a banner 5 minutes before (src/domain/calendar/rules.ts).
// A meeting here: a timed event with at least one other person invited, not declined, not cancelled, not "free".

use crate::windows_zones::WINDOWS_ZONES;
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::process::Stdio;

const SERVICE: &str = "relay-calendar";
/// ponytail: Google only, as asked. Another provider's feed is one more prefix here.
const PREFIX: &str = "https://calendar.google.com/calendar/ical/";

/// settings.json `calendar`: { on, feeds: [{ email }] }, a feed without a valid email dropped.
pub fn norm(v: &mut Value) {
    if !v["calendar"].is_object() { v["calendar"] = json!({}); }
    let c = &mut v["calendar"];
    if !c["on"].is_boolean() { c["on"] = json!(false); }
    if !c["feeds"].is_array() { c["feeds"] = json!([]); }
    c["feeds"].as_array_mut().unwrap().retain(|f| f["email"].as_str().is_some_and(email_ok));
}
pub fn feeds(s: &Value) -> Vec<String> {
    if s["calendar"]["on"] != true { return vec![]; }
    s["calendar"]["feeds"].as_array().into_iter().flatten().filter_map(|f| f["email"].as_str()).map(String::from).collect()
}

fn email_ok(e: &str) -> bool {
    e.len() < 100 && e.contains('@') && e.chars().all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
}
/// A Google secret iCal address: under PREFIX, ends in .ics, nothing curl reads as syntax.
fn url_ok(u: &str) -> bool {
    u.starts_with(PREFIX) && u.ends_with(".ics") && u.len() < 400 && u.chars().all(|c| c.is_ascii_alphanumeric() || "%@._/:-".contains(c))
}

// ---------- keychain

fn secret(email: &str) -> Option<String> { crate::secrets::get(SERVICE, email) }
fn forget(email: &str) { crate::secrets::delete(SERVICE, email).ok(); }

/// Settings › Calendar: save a calendar's secret address and try it, the number of meetings in the next 7 days back.
/// An address that does not load is not saved. An empty address removes the calendar's entry.
pub fn connect(email: &str, url: &str) -> Result<usize, String> {
    // one keychain entry per calendar whatever the capitals: the account is the email in lower case
    let (email, url) = (&email.trim().to_ascii_lowercase(), url.trim());
    if !email_ok(email) { return Err(super::trc("err.cal_email")); }
    if url.is_empty() { forget(email); return Ok(0); }
    if !url_ok(url) { return Err(super::trc("err.cal_url")); }
    // tried before it is saved: a mistyped address for a calendar already set up leaves the working one in place
    let now = Utc::now();
    let count = meetings(&fetch(url)?, email, now, now + Duration::days(7)).len();
    crate::secrets::set(SERVICE, email, url).map_err(|_| super::trc("err.cal_keychain"))?;
    Ok(count)
}

fn fetch(url: &str) -> Result<String, String> {
    let mut ch = crate::platform::curl().args(["-sS", "--fail", "--proto", "=https", "--max-time", "20", "--max-filesize", "50000000", "-K", "-"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    ch.stdin.take().unwrap().write_all(format!("url = {}\n", super::providers::curl_quote(url)).as_bytes()).map_err(|e| e.to_string())?;
    let o = ch.wait_with_output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(super::trc_v("err.cal_down", String::from_utf8_lossy(&o.stderr).trim())); }
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    if !t.trim_start().starts_with("BEGIN:VCALENDAR") { return Err(super::trc_v("err.cal_down", "no iCal")); }
    Ok(t)
}

/// The meetings of every switched-on calendar from local midnight to the end of the day (at least 12 hours ahead, so a
/// late evening still sees tomorrow morning's banner), sorted, one copy of a meeting that is on two calendars. A
/// calendar that fails is in `errors`, the others still come.
pub fn upcoming(s: &Value) -> Value {
    let now = Utc::now();
    let midnight = Local::now().date_naive().and_hms_opt(0, 0, 0).and_then(|d| d.and_local_timezone(Local).earliest())
        .map(|d| d.with_timezone(&Utc)).unwrap_or(now - Duration::hours(1));
    let until = (midnight + Duration::days(1)).max(now + Duration::hours(12));
    between(s, midnight, until)
}

/// The meetings of one local day, midnight to midnight (23 or 25 hours on a DST day): what "Time from sessions" books.
pub fn on(s: &Value, day: NaiveDate) -> Result<Value, String> {
    let midnight = |d: NaiveDate| d.and_hms_opt(0, 0, 0).and_then(|t| t.and_local_timezone(Local).earliest()).map(|t| t.with_timezone(&Utc));
    let (from, to) = midnight(day).zip(day.succ_opt().and_then(midnight)).ok_or("bad date")?;
    Ok(between(s, from, to))
}

/// The meetings of `days` local days from `first`, midnight to midnight: Today's days for the phone. One fetch of each
/// calendar for all of them.
pub fn range(s: &Value, first: NaiveDate, days: u32) -> Result<Value, String> {
    let midnight = |d: NaiveDate| d.and_hms_opt(0, 0, 0).and_then(|t| t.and_local_timezone(Local).earliest()).map(|t| t.with_timezone(&Utc));
    let last = first.checked_add_days(chrono::Days::new(days as u64)).ok_or("bad date")?;
    let (from, to) = midnight(first).zip(midnight(last)).ok_or("bad date")?;
    Ok(between(s, from, to))
}

fn between(s: &Value, from: DateTime<Utc>, until: DateTime<Utc>) -> Value {
    let (mut all, mut errors) = (vec![], vec![]);
    for email in feeds(s) {
        let got = secret(&email).ok_or_else(|| super::trc_v("err.cal_no_url", &email)).and_then(|u| fetch(&u));
        match got {
            Ok(ics) => all.extend(meetings(&ics, &email, from, until)),
            Err(e) => errors.push(format!("{email}: {e}")),
        }
    }
    let mut all = once(all);
    all.sort_by(|a, b| a["start"].as_str().cmp(&b["start"].as_str()));
    json!({ "meetings": all, "errors": errors })
}

/// One copy of a meeting that is on more than one calendar (shared, or an invite to two of your addresses): the same
/// event (UID and start, the meeting's id), or the same start with the same title give or take case and spaces (a
/// copy another calendar made under its own UID). The first calendar's copy stays.
fn once(list: Vec<Value>) -> Vec<Value> {
    let (mut ids, mut titled) = (HashSet::new(), HashSet::new());
    list.into_iter().filter(|m| {
        let title = m["title"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let (id, at) = (m["id"].to_string(), (title, m["start"].to_string()));
        let fresh = !ids.contains(&id) && !titled.contains(&at);
        ids.insert(id);
        titled.insert(at);
        fresh
    }).collect()
}

// ---------- iCal

/// A property line: name, its parameters (upper-cased names), the value.
struct Prop { name: String, params: Vec<(String, String)>, value: String, raw: String }
impl Prop {
    fn param(&self, k: &str) -> Option<&str> { self.params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()) }
}
fn parse_line(raw: &str) -> Option<Prop> {
    // the first ':' outside quotes ends the name and parameters (CN="Doe, John: PM" has one inside)
    let (mut q, mut at) = (false, None);
    for (i, c) in raw.char_indices() { match c { '"' => q = !q, ':' if !q => { at = Some(i); break; } _ => {} } }
    let (head, value) = raw.split_at(at?);
    let mut parts = vec![];
    let (mut cur, mut q) = (String::new(), false);
    for c in head.chars() { match c { '"' => q = !q, ';' if !q => parts.push(std::mem::take(&mut cur)), _ => cur.push(c) } }
    parts.push(cur);
    let name = parts.remove(0).to_ascii_uppercase();
    let params = parts.into_iter().filter_map(|p| p.split_once('=').map(|(k, v)| (k.to_ascii_uppercase(), v.to_string()))).collect();
    Some(Prop { name, params, value: value[1..].to_string(), raw: raw.to_string() })
}
/// TEXT escapes in one pass, so an escaped backslash before an n stays a backslash and an n.
fn unescape(s: &str) -> String {
    let (mut out, mut chars) = (String::with_capacity(s.len()), s.chars());
    while let Some(c) = chars.next() {
        if c != '\\' { out.push(c); continue; }
        match chars.next() { Some('n' | 'N') => out.push('\n'), Some(x) => out.push(x), None => out.push('\\') }
    }
    out
}

/// One STANDARD or DAYLIGHT block of the feed's VTIMEZONE: from `start` (wall clock), again by `rule`, the clock is
/// `offset` seconds east of UTC.
struct Observance { start: NaiveDateTime, rule: Option<String>, offset: i64, standard: bool }
type Zones = HashMap<String, Vec<Observance>>;

fn zones(ics: &str) -> Zones {
    let (mut out, mut tzid, mut cur) = (Zones::new(), String::new(), None::<(bool, Vec<Prop>)>);
    for l in unfold(ics) {
        match l.as_str() {
            "BEGIN:VTIMEZONE" => tzid.clear(),
            "BEGIN:STANDARD" => cur = Some((true, vec![])),
            "BEGIN:DAYLIGHT" => cur = Some((false, vec![])),
            "END:STANDARD" | "END:DAYLIGHT" => {
                let Some((standard, props)) = cur.take() else { continue };
                let get = |k: &str| props.iter().find(|p| p.name == k).map(|p| p.value.as_str());
                let start = get("DTSTART").and_then(|v| NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok());
                let offset = get("TZOFFSETTO").and_then(utc_offset);
                if let (Some(start), Some(offset)) = (start, offset) {
                    out.entry(tzid.clone()).or_default().push(Observance { start, rule: get("RRULE").map(String::from), offset, standard });
                }
            }
            _ => match (cur.as_mut(), parse_line(&l)) {
                (Some((_, props)), Some(p)) => props.push(p),
                (None, Some(p)) if p.name == "TZID" => tzid = p.value,
                _ => {}
            },
        }
    }
    out
}
/// `+0130` or `-050000` in seconds.
fn utc_offset(v: &str) -> Option<i64> {
    let n: i64 = v.get(1..5)?.parse().ok()?;
    let secs = (n / 100) * 3600 + (n % 100) * 60;
    match v.get(..1)? { "+" => Some(secs), "-" => Some(-secs), _ => None }
}
/// The offset the VTIMEZONE gives for a wall clock time: that of the block that began last before it.
fn offset_at(zone: &[Observance], n: NaiveDateTime) -> i64 {
    let began = |o: &Observance| {
        let again = o.rule.as_ref().and_then(|r| {
            let set = format!("DTSTART:{}Z\nRRULE:{r}", o.start.format("%Y%m%dT%H%M%S")).parse::<rrule::RRuleSet>().ok()?;
            set.before(Utc.from_utc_datetime(&n).with_timezone(&rrule::Tz::UTC)).all(u16::MAX).dates.last().map(|d| d.naive_utc())
        });
        again.or(Some(o.start)).filter(|s| *s <= n)
    };
    zone.iter().filter_map(|o| Some((began(o)?, o.offset))).max_by_key(|x| x.0).map(|x| x.1)
        .or_else(|| zone.iter().find(|o| o.standard).or(zone.first()).map(|o| o.offset)).unwrap_or(0)
}
/// A TZID as an IANA zone: the name itself, or the one CLDR gives for a Windows name (Outlook's feeds).
fn iana(tzid: &str) -> Option<chrono_tz::Tz> {
    tzid.parse().ok().or_else(|| WINDOWS_ZONES.iter().find(|(w, _)| *w == tzid)?.1.parse().ok())
}

/// A DTSTART/DTEND/RECURRENCE-ID as a moment: UTC (…Z), in its TZID, or floating (local). None for a date (all day).
/// A TZID that is no known zone goes by the feed's VTIMEZONE, and without one is read as local: a meeting at a time
/// that may be off beats one that is not there.
fn when(p: &Prop, zones: &Zones) -> Option<DateTime<Utc>> {
    if p.param("VALUE") == Some("DATE") || p.value.len() == 8 { return None; }
    let v = p.value.trim_end_matches('Z');
    let n = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    if p.value.ends_with('Z') { return Some(Utc.from_utc_datetime(&n)); }
    // a time in the spring-forward gap does not exist: it is read an hour later, as calendar apps show it
    let tzid = p.param("TZID");
    let at = |n: NaiveDateTime| match (tzid.and_then(iana), tzid.and_then(|z| zones.get(z))) {
        (Some(tz), _) => tz.from_local_datetime(&n).earliest().map(|d| d.with_timezone(&Utc)),
        (None, Some(own)) => Some(Utc.from_utc_datetime(&(n - Duration::seconds(offset_at(own, n))))),
        (None, None) => Local.from_local_datetime(&n).earliest().map(|d| d.with_timezone(&Utc)),
    };
    at(n).or_else(|| at(n + Duration::hours(1)))
}

struct Ev { props: Vec<Prop> }
impl Ev {
    fn get(&self, k: &str) -> Option<&Prop> { self.props.iter().find(|p| p.name == k) }
    fn all<'a>(&'a self, k: &'a str) -> impl Iterator<Item = &'a Prop> + 'a { self.props.iter().filter(move |p| p.name == k) }
    fn text(&self, k: &str) -> String { self.get(k).map(|p| unescape(&p.value)).unwrap_or_default() }
}
/// A line starting with a space or tab continues the one before.
fn unfold(ics: &str) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for l in ics.split('\n').map(|l| l.trim_end_matches('\r')) {
        match (l.strip_prefix(' ').or_else(|| l.strip_prefix('\t')), lines.last_mut()) { (Some(rest), Some(last)) => last.push_str(rest), _ => lines.push(l.to_string()) }
    }
    lines
}
fn events(ics: &str) -> Vec<Ev> {
    let (mut out, mut cur, mut depth) = (vec![], None::<Vec<Prop>>, 0);
    for l in &unfold(ics) {
        match l.as_str() {
            // the depth starts over per event, so an unbalanced block in one does not hide the next one's properties
            "BEGIN:VEVENT" => { cur = Some(vec![]); depth = 0; }
            "END:VEVENT" => { if let Some(p) = cur.take() { out.push(Ev { props: p }); } depth = 0; }
            // a VALARM inside the event has its own properties (DESCRIPTION, TRIGGER), not the event's
            x if x.starts_with("BEGIN:") && cur.is_some() => depth += 1,
            x if x.starts_with("END:") && cur.is_some() => depth = (depth - 1).max(0),
            _ => if let (Some(c), 0) = (cur.as_mut(), depth) { if let Some(p) = parse_line(l) { c.push(p); } },
        }
    }
    out
}

/// An https link whose host is a meeting service: the host itself, compared exactly (no other site with one of these
/// names in its path, query or user part), and no user or password in it. Same rule as src/domain/calendar/rules.ts.
fn meeting_link(w: &str) -> bool {
    let Ok(u) = tauri::Url::parse(w) else { return false };
    let host = u.host_str().unwrap_or("");
    u.scheme() == "https" && u.username().is_empty() && u.password().is_none() && u.port().is_none()
        && (["meet.google.com", "zoom.us", "teams.microsoft.com", "teams.live.com"].contains(&host) || host.ends_with(".zoom.us"))
}
/// Where to join: the first Meet/Zoom/Teams link in Google's conference field, the location or the description.
fn join(e: &Ev) -> String {
    // the invite's author fills these in, Google's field too: only a link to a known meeting host goes behind Join
    let text = format!("{} {} {}", e.get("X-GOOGLE-CONFERENCE").map_or("", |p| p.value.as_str()), e.text("LOCATION"), e.text("DESCRIPTION"));
    text.split(|c: char| c.is_whitespace() || "<>\"()".contains(c)).find(|w| meeting_link(w)).unwrap_or("").to_string()
}

/// An iCal DURATION (`PT30M`, `P1DT2H`, `P1W`), for an event without DTEND. None when it does not read as one.
fn duration(v: &str) -> Option<Duration> {
    let (neg, v) = v.strip_prefix('-').map_or((false, v.trim_start_matches('+')), |r| (true, r));
    let v = v.strip_prefix('P')?;
    let (mut total, mut n, mut time) = (Duration::zero(), String::new(), false);
    for c in v.chars() {
        let unit = match c {
            '0'..='9' => { n.push(c); continue; }
            'T' if n.is_empty() => { time = true; continue; }
            'W' if !time => Duration::weeks(1),
            'D' if !time => Duration::days(1),
            'H' if time => Duration::hours(1),
            'M' if time => Duration::minutes(1),
            'S' if time => Duration::seconds(1),
            _ => return None,
        };
        total += unit * std::mem::take(&mut n).parse::<i32>().ok()?;
    }
    (n.is_empty() && total > Duration::zero()).then_some(if neg { -total } else { total })
}
fn mailto(p: &Prop) -> String { p.value.trim_start_matches("mailto:").trim_start_matches("MAILTO:").to_ascii_lowercase() }

/// One meeting as the webview gets it, or None when it is no meeting for `me`.
fn meeting(e: &Ev, me: &str, start: DateTime<Utc>, len: Duration) -> Option<Value> {
    if e.get("STATUS").is_some_and(|s| s.value == "CANCELLED") || e.get("TRANSP").is_some_and(|t| t.value == "TRANSPARENT") { return None; }
    let me = me.to_ascii_lowercase();
    let mut people = vec![];
    for a in e.all("ATTENDEE") {
        let email = mailto(a);
        if email == me { if a.param("PARTSTAT") == Some("DECLINED") { return None; } continue; }
        if matches!(a.param("CUTYPE"), Some("RESOURCE" | "ROOM")) { continue; }
        people.push(json!({ "name": a.param("CN").filter(|n| *n != email).unwrap_or(""), "email": email }));
    }
    if people.is_empty() { return None; } // a block in your own calendar, nobody else in it
    let uid = e.text("UID");
    let organizer = e.get("ORGANIZER").map(|o| o.param("CN").map(String::from).unwrap_or_else(|| mailto(o))).unwrap_or_default();
    Some(json!({
        "id": format!("{uid}@{}", start.timestamp()), "feed": me,
        // the invite's text, from whoever sent it: the agenda Today shows (untrusted, capped)
        "description": e.text("DESCRIPTION").chars().take(2000).collect::<String>(),
        "title": e.text("SUMMARY"), "start": start.to_rfc3339(), "end": (start + len).to_rfc3339(),
        "location": e.text("LOCATION"), "join": join(e), "organizer": organizer, "people": people,
    }))
}

/// An RRULE whose UNTIL is a bare date, which rrule refuses next to a DTSTART with a time: the end of that day in
/// DTSTART's time zone, as UTC.
fn until_utc(line: &str, dtstart: &Prop, zones: &Zones) -> String {
    let Some(i) = line.find("UNTIL=") else { return line.to_string() };
    let v: String = line[i + 6..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    let Ok(d) = NaiveDate::parse_from_str(&v, "%Y%m%d") else { return line.to_string() };
    if v.len() != 8 { return line.to_string(); }
    let end = Prop { name: String::new(), params: dtstart.params.clone(), value: format!("{}T235959", d.format("%Y%m%d")), raw: String::new() };
    let Some(utc) = when(&end, zones) else { return line.to_string() };
    line.replacen(&format!("UNTIL={v}"), &format!("UNTIL={}", utc.format("%Y%m%dT%H%M%SZ")), 1)
}

/// A recurrence line on the wall clock, written as if it were UTC, for a TZID rrule does not know (a Windows name, a
/// VTIMEZONE of the feed's own): rrule expands it so, and each occurrence is read in that zone afterwards.
fn wall_line(p: &Prop, dtstart: &Prop, zones: &Zones) -> String {
    let z = |v: &str| v.split(',').map(|v| format!("{}Z", v.trim_end_matches('Z'))).collect::<Vec<_>>().join(",");
    if p.name != "RRULE" { return format!("{}:{}", p.name, z(&p.value)); }
    let parts = p.value.split(';').map(|part| {
        let Some(v) = part.strip_prefix("UNTIL=") else { return part.to_string() };
        if v.len() == 8 { return format!("UNTIL={v}T235959Z"); }
        let Ok(utc) = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%SZ") else { return part.to_string() };
        // UNTIL is in UTC: the same moment on that zone's clock
        let there = Prop { name: String::new(), params: dtstart.params.clone(), value: utc.format("%Y%m%dT%H%M%S").to_string(), raw: String::new() };
        let wall = when(&there, zones).map_or(utc, |t| utc + (utc - t.naive_utc()));
        format!("UNTIL={}", wall.format("%Y%m%dT%H%M%SZ"))
    }).collect::<Vec<_>>();
    format!("RRULE:{}", parts.join(";"))
}

/// The meetings in `me`'s feed that start between `from` and `to`, sorted, recurring ones expanded, moved or cancelled
/// occurrences (an event with RECURRENCE-ID) in place of the rule's.
pub fn meetings(ics: &str, me: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Value> {
    let (evs, zones) = (events(ics), zones(ics));
    let moved: HashSet<(String, i64)> = evs.iter()
        .filter_map(|e| Some((e.text("UID"), when(e.get("RECURRENCE-ID")?, &zones)?.timestamp()))).collect();
    let mut out = vec![];
    for e in &evs {
        let Some(start) = e.get("DTSTART").and_then(|p| when(p, &zones)) else { continue }; // all day, or unreadable
        let end = e.get("DTEND").and_then(|p| when(p, &zones));
        let len = end.map(|x| x - start).or_else(|| e.get("DURATION").and_then(|d| duration(&d.value))).unwrap_or(Duration::hours(1));
        let rule: Vec<&Prop> = e.props.iter().filter(|p| ["RRULE", "EXDATE", "RDATE"].contains(&p.name.as_str())).collect();
        if rule.is_empty() || e.get("RECURRENCE-ID").is_some() {
            if start >= from && start < to { out.extend(meeting(e, me, start, len)); }
            continue;
        }
        let dtstart = e.get("DTSTART").unwrap();
        // rrule computes every occurrence from DTSTART on: one every second since 2015 takes minutes. No meeting
        // repeats more often than daily, so those rules are left out
        if e.all("RRULE").any(|r| ["SECONDLY", "MINUTELY", "HOURLY"].iter().any(|f| r.value.contains(&format!("FREQ={f}")))) { continue; }
        // an EXDATE that is only a date takes out that day's occurrence; rrule only knows them with a time
        let days: HashSet<NaiveDate> = e.all("EXDATE").filter(|x| x.param("VALUE") == Some("DATE"))
            .flat_map(|x| x.value.split(',').filter_map(|d| NaiveDate::parse_from_str(d, "%Y%m%d").ok()).collect::<Vec<_>>()).collect();
        // the date-only ones (VALUE=DATE exactly, not DATE-TIME) are the days above; rrule takes the rest as written
        let wall = dtstart.param("TZID").filter(|z| z.parse::<chrono_tz::Tz>().is_err());
        let rule: Vec<String> = rule.iter().filter(|r| r.param("VALUE") != Some("DATE"))
            .map(|r| if wall.is_some() { wall_line(r, dtstart, &zones) } else { until_utc(&r.raw, dtstart, &zones) }).collect();
        let first = if wall.is_some() { format!("DTSTART:{}Z", dtstart.value.trim_end_matches('Z')) } else { dtstart.raw.clone() };
        let set = format!("{first}\n{}", rule.join("\n"));
        let Ok(set) = set.parse::<rrule::RRuleSet>() else { continue }; // ponytail: a rule rrule refuses is skipped
        let tz = |d: DateTime<Utc>| d.with_timezone(&rrule::Tz::UTC);
        let uid = e.text("UID");
        // on the wall clock an occurrence can be up to a day away from its moment; the filter below is exact
        let slack = if wall.is_some() { Duration::days(1) } else { Duration::zero() };
        for s in set.after(tz(from - slack - Duration::seconds(1))).before(tz(to + slack)).all(100).dates {
            if days.contains(&s.date_naive()) { continue; } // in DTSTART's own time zone, like the rule
            let s = match wall {
                Some(_) => {
                    let there = Prop { name: String::new(), params: dtstart.params.clone(), value: s.format("%Y%m%dT%H%M%S").to_string(), raw: String::new() };
                    let Some(t) = when(&there, &zones) else { continue };
                    t
                }
                None => s.with_timezone(&Utc),
            };
            if s < from || s >= to || moved.contains(&(uid.clone(), s.timestamp())) { continue; }
            out.extend(meeting(e, me, s, len));
        }
    }
    out.sort_by(|a, b| a["start"].as_str().cmp(&b["start"].as_str())); // UTC RFC 3339: text order is time order
    out
}

/// For a test: a moment from a local Brussels date and time.
#[cfg(test)]
fn bxl(d: &str, t: &str) -> DateTime<Utc> {
    let n = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap().and_time(chrono::NaiveTime::parse_from_str(t, "%H:%M").unwrap());
    chrono_tz::Europe::Brussels.from_local_datetime(&n).unwrap().with_timezone(&Utc)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ME: &str = "alex@example.com";
    const ICS: &str = include_str!("../tests/calendar.ics");

    fn titles(from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<(String, String)> {
        meetings(ICS, ME, from, to).iter().map(|m| (m["title"].as_str().unwrap().to_string(), DateTime::parse_from_rfc3339(m["start"].as_str().unwrap()).unwrap().with_timezone(&chrono_tz::Europe::Brussels).format("%m-%d %H:%M").to_string())).collect()
    }

    #[test]
    fn a_meeting_on_two_calendars_shows_once() {
        let m = |id: &str, title: &str, start: &str| json!({"id": id, "title": title, "start": start});
        let got = once(vec![
            m("a@1", "Weekly", "2026-10-05T08:00:00+00:00"),
            m("a@1", "Weekly (a2a)", "2026-10-05T08:00:00+00:00"), // the same event, another calendar's title
            m("b@1", "  weekly ", "2026-10-05T08:00:00+00:00"),     // a copy under its own UID
            m("a@2", "Weekly", "2026-10-12T08:00:00+00:00"),        // next week's is another meeting
        ]);
        assert_eq!(got.iter().map(|m| m["id"].as_str().unwrap()).collect::<Vec<_>>(), ["a@1", "a@2"]);
    }

    #[test]
    fn a_day_shows_its_meetings_only() {
        let got = titles(bxl("2026-10-01", "00:00"), bxl("2026-10-02", "00:00"));
        // the weekly at 10:00 (summer time), the one-off with a folded, escaped title; not the all-day, the solo
        // block, the declined one, the cancelled one or the one marked free
        assert_eq!(got, vec![("Team software, weekly".into(), "10-01 10:00".into()), ("Atlas x Bluebird: Statusoverleg".into(), "10-01 13:00".into())]);
    }
    #[test]
    fn recurring_meetings_follow_their_exceptions() {
        // 8/10 is excluded, 15/10 moved to 14:00, 22/10 cancelled, 29/10 after the clocks change still at 10:00
        let got = titles(bxl("2026-10-02", "00:00"), bxl("2026-11-01", "00:00"));
        assert_eq!(got, vec![("Team software, moved".into(), "10-15 14:00".into()), ("Team software, weekly".into(), "10-29 10:00".into())]);
    }
    #[test]
    fn a_meeting_carries_what_the_card_shows() {
        let m = &meetings(ICS, ME, bxl("2026-10-01", "12:00"), bxl("2026-10-01", "14:00"))[0];
        assert_eq!(m["join"], "https://meet.google.com/vwm-jxnw-cju");
        assert_eq!(m["end"], bxl("2026-10-01", "14:00").to_rfc3339());
        assert_eq!(m["people"], json!([{ "name": "Doe, John", "email": "john@atlas.example" }]), "self and the room are left out");
        assert_eq!(m["organizer"], "Lena");
    }
    #[test]
    fn date_only_exceptions_ends_and_too_frequent_rules() {
        let ics = |rule: &str| format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART;TZID=Europe/Brussels:20261001T100000\nDTEND;TZID=Europe/Brussels:20261001T110000\n{rule}\nUID:r\nSUMMARY:R\nATTENDEE:mailto:x@example.com\nEND:VEVENT\nEND:VCALENDAR\n");
        let days = |rule: &str| meetings(&ics(rule), ME, bxl("2026-10-01", "00:00"), bxl("2026-10-30", "00:00")).iter()
            .map(|m| m["start"].as_str().unwrap()[5..10].to_string()).collect::<Vec<_>>();
        assert_eq!(days("RRULE:FREQ=WEEKLY\nEXDATE;VALUE=DATE:20261008"), ["10-01", "10-15", "10-22", "10-29"]);
        assert_eq!(days("RRULE:FREQ=WEEKLY;UNTIL=20261015"), ["10-01", "10-08", "10-15"]);
        let t = std::time::Instant::now();
        assert!(days("RRULE:FREQ=SECONDLY").is_empty() && t.elapsed().as_secs() < 1);
    }
    #[test]
    fn join_only_goes_to_a_meeting_host() {
        let ics = |conf: &str| format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20261001T100000Z\nUID:j\nATTENDEE:mailto:x@example.com\nX-GOOGLE-CONFERENCE:{conf}\nEND:VEVENT\nEND:VCALENDAR\n");
        let join = |conf: &str| meetings(&ics(conf), ME, bxl("2026-10-01", "00:00"), bxl("2026-10-02", "00:00"))[0]["join"].clone();
        assert_eq!(join("https://meet.google.com/abc-defg-hij"), "https://meet.google.com/abc-defg-hij");
        assert_eq!(join("https://evil.example/login"), "");
        assert_eq!(join("https://us02web.zoom.us/j/123"), "https://us02web.zoom.us/j/123");
        assert_eq!(join("https://teams.live.com/meet/9"), "https://teams.live.com/meet/9");
        // a meeting host's name anywhere but in the host is not one
        for bad in ["https://evil.example/meet.google.com/x", "https://evil.example/?u=zoom.us/", "https://meet.google.com.evil.example/x",
            "https://meet.google.com@evil.example/x", "https://evilzoom.us/j/1", "http://meet.google.com/x", "https://user@meet.google.com/x",
            "https://meet.google.com:8443/x", "https://teams.microsoft.com.evil.example/l"] {
            assert_eq!(join(bad), "", "{bad}");
        }
    }
    #[test]
    fn a_time_in_the_spring_forward_gap_is_read_an_hour_later() {
        let p = parse_line("DTSTART;TZID=Europe/Brussels:20270328T023000").unwrap(); // 02:30 does not exist that night
        assert_eq!(when(&p, &Zones::new()), Some(bxl("2027-03-28", "03:30")));
    }
    #[test]
    fn windows_zone_names_read_as_iana_zones() {
        for (w, i) in WINDOWS_ZONES { assert!(i.parse::<chrono_tz::Tz>().is_ok(), "{w}: {i}"); }
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART;TZID=\"Romance Standard Time\":20261001T100000\nRRULE:FREQ=WEEKLY;UNTIL=20261029T090000Z\nEXDATE;TZID=Romance Standard Time:20261008T100000\nUID:w\nATTENDEE:mailto:x@example.com\nEND:VEVENT\nEND:VCALENDAR\n";
        assert_eq!(starts(ics), [("10-01", "10:00"), ("10-15", "10:00"), ("10-22", "10:00"), ("10-29", "10:00")].map(|(d, t)| bxl(&format!("2026-{d}"), t).to_rfc3339()));
    }
    /// A feed's own zone name: Brussels' rules under a name no list has.
    #[test]
    fn an_unknown_zone_goes_by_the_feed_vtimezone_else_local() {
        let ics = |zone: &str| format!("BEGIN:VCALENDAR\n{zone}BEGIN:VEVENT\nDTSTART;TZID=Northwind Time:20261022T100000\nRRULE:FREQ=WEEKLY;COUNT=2\nUID:u\nATTENDEE:mailto:x@example.com\nEND:VEVENT\nEND:VCALENDAR\n");
        let zone = "BEGIN:VTIMEZONE\nTZID:Northwind Time\nBEGIN:STANDARD\nDTSTART:16010101T030000\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\n";
        assert_eq!(starts(&ics(zone)), [bxl("2026-10-22", "10:00").to_rfc3339(), bxl("2026-10-29", "10:00").to_rfc3339()]);
        let local = |d| Local.from_local_datetime(&NaiveDate::from_ymd_opt(2026, 10, d).unwrap().and_hms_opt(10, 0, 0).unwrap()).unwrap().with_timezone(&Utc).to_rfc3339();
        assert_eq!(starts(&ics("")), [local(22), local(29)]);
    }
    fn starts(ics: &str) -> Vec<String> {
        meetings(ics, ME, bxl("2026-10-01", "00:00"), bxl("2026-11-01", "00:00")).iter().map(|m| m["start"].as_str().unwrap().to_string()).collect()
    }
    #[test]
    fn text_unescapes_in_one_pass() {
        assert_eq!(unescape("a\\,b\\;c\\nd"), "a,b;c\nd");
        assert_eq!(unescape("C:\\\\new"), "C:\\new", "an escaped backslash before n is no newline");
        assert_eq!(unescape("end\\"), "end\\");
    }
    #[test]
    fn durations_read_as_iso_8601() {
        assert_eq!(duration("PT30M"), Some(Duration::minutes(30)));
        assert_eq!(duration("P1DT2H"), Some(Duration::hours(26)));
        assert_eq!(duration("P1W"), Some(Duration::weeks(1)));
        assert_eq!(duration("PT"), None);
        assert_eq!(duration("P1H"), None, "hours need the T");
        assert_eq!(duration("30M"), None);
    }
    #[test]
    fn duration_alarms_and_date_time_exdates() {
        let one = |body: &str| format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART;TZID=Europe/Brussels:20261001T100000\n{body}\nUID:d\nSUMMARY:D\nATTENDEE:mailto:x@example.com\nEND:VEVENT\nEND:VCALENDAR\n");
        let get = |ics: &str| meetings(ics, ME, bxl("2026-10-01", "00:00"), bxl("2026-10-30", "00:00"));
        // no DTEND: the DURATION gives the end
        assert_eq!(get(&one("DURATION:PT30M"))[0]["end"], bxl("2026-10-01", "10:30").to_rfc3339());
        // an EXDATE with VALUE=DATE-TIME is an exception like any other, not a date-only one to drop
        let days: Vec<String> = get(&one("RRULE:FREQ=WEEKLY\nEXDATE;VALUE=DATE-TIME;TZID=Europe/Brussels:20261008T100000")).iter()
            .map(|m| m["start"].as_str().unwrap()[5..10].to_string()).collect();
        assert_eq!(days, ["10-01", "10-15", "10-22", "10-29"]);
        // an unbalanced block in one event does not hide the next event's properties
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nBEGIN:VALARM\nTRIGGER:-PT5M\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART:20261001T120000Z\nUID:n\nSUMMARY:Next\nATTENDEE:mailto:x@example.com\nEND:VEVENT\nEND:VCALENDAR\n";
        assert_eq!(get(ics).iter().map(|m| m["title"].as_str().unwrap()).collect::<Vec<_>>(), ["Next"]);
    }
    #[test]
    fn only_a_google_address_is_kept() {
        assert!(url_ok("https://calendar.google.com/calendar/ical/alex%40example.com/private-0123abcd/basic.ics"));
        assert!(!url_ok("https://evil.example/calendar/ical/x/basic.ics") && !url_ok("https://calendar.google.com/calendar/ical/x y/basic.ics"));
        assert!(!url_ok("https://calendar.google.com/calendar/ical/x/basic.ics\nurl = file:///etc/passwd"));
        let mut s = json!({ "calendar": { "feeds": [{ "email": "a@example.com" }, { "email": "no email" }, 3] } });
        norm(&mut s);
        assert_eq!(s["calendar"], json!({ "on": false, "feeds": [{ "email": "a@example.com" }] }));
        assert!(feeds(&s).is_empty(), "off: no feeds");
    }
}
