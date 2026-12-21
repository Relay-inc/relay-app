//! What an account's limits say and which account a conversation moves to. Shared by the Mac (src-tauri agents.rs,
//! retry.rs) and a relay-server (switch.rs), which both move a conversation to another login when its limit is used up.

use serde_json::Value;

/// What a conversation is asked when its refused turn goes on (prompts/conversation/usage-limit-resume.md, the page has the same).
pub const RESUME: &str = crate::prompt::text(include_str!("../../../prompts/conversation/usage-limit-resume.md"));

/// The account a conversation runs on: `cur` (its own, or the active one for a new conversation), also when it left
/// the list (its transcript is still there); with `auto` and `cur` used up, the next listed account after it that is
/// not and is `ready` (signed in), round the list, else `cur`.
pub fn pick_account(list: &[String], cur: &str, auto: bool, spent: impl Fn(&str) -> bool, ready: impl Fn(&str) -> bool) -> String {
    if !auto || !spent(cur) { return cur.to_string(); }
    let start = list.iter().position(|a| a == cur).map_or(0, |i| i + 1);
    (0..list.len()).map(|n| &list[(start + n) % list.len()]).filter(|a| *a != cur)
        .find(|a| !spent(a) && ready(a)).map_or_else(|| cur.to_string(), |a| a.clone())
}


/// Limits (`Limits::json`) that leave no room for a conversation on `model`: a window at 100% that applies to it. A
/// model's own window (weekly Opus) only counts for that model, never for the CLI's default ("", which falls back).
pub fn used_up(limits: &Value, model: &str) -> bool { full(limits, model).next().is_some() }
/// The windows of `limits` at 100% that apply to `model`, as in [`used_up`].
pub fn full<'a>(limits: &'a Value, model: &str) -> impl Iterator<Item = &'a Value> {
    applies(limits, model).filter(|w| w["pct"].as_f64().is_some_and(|x| x >= 100.0))
}
/// The windows of `limits` that count for `model`: the unnamed ones, and a model's own when `model` is that model.
fn applies<'a>(limits: &'a Value, model: &str) -> impl Iterator<Item = &'a Value> {
    let model = model.to_lowercase();
    limits["windows"].as_array().into_iter().flatten()
        .filter(move |w| w["name"].as_str().is_none_or(|n| !model.is_empty() && model.contains(&n.to_lowercase())))
}
/// The least of a window that still counts as time left, as a share of its length (15 minutes of a session, 8 hours
/// of a week): closer to the reset the room does not grow further, so a sliver left just before a reset never beats
/// an account that is on pace.
const LEAST_LEFT: f64 = 0.05;
/// How much room `limits` leave for `model` at `now` (epoch ms), against the time left to use it. Per window that
/// counts: the share still unused over the share of the window still to run, and the tightest window decides. 1 is
/// on pace (half used at half time, or untouched). Above 1 more is left than there is time for: 20% unused shortly
/// before the reset scores 4, room that is lost when nobody uses it. Below 1 it runs out before its reset. A window
/// that names no reset (not started) counts its whole length. 0 with a full window, None for limits that did not read.
/// ponytail: lengths by window id, a session five hours and every other window a week; a third length gets its own arm
pub fn room(limits: &Value, model: &str, now: i64) -> Option<f64> {
    // no window that counts (a provider without one): on pace
    (limits["ok"] == true).then(|| applies(limits, model).filter_map(|w| {
        let unused = (100.0 - w["pct"].as_f64()?).max(0.0) / 100.0;
        let span = if w["id"] == "session" { 5.0 * 3_600_000.0 } else { 7.0 * 86_400_000.0 };
        let left = w["resets"].as_str().and_then(crate::usage::parse_ts).map_or(span, |d| (d - now) as f64);
        Some(unused / (left / span).clamp(LEAST_LEFT, 1.0))
    }).reduce(f64::min).unwrap_or(1.0))
}
/// Limits read without a login: the account was never signed in (an expired token the CLI refreshes itself).
pub fn no_login(limits: &Value) -> bool { limits["ok"] == false && limits["reason"] == "no-login" }


/// The latest reset of the windows that are full for `model`, epoch ms.
pub fn reset_of(limits: &Value, model: &str) -> Option<i64> {
    full(limits, model).filter_map(|w| crate::usage::parse_ts(w["resets"].as_str()?)).max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_the_windows_of_the_model_count() {
        let w = |name: Value, pct: f64| json!({"name": name, "pct": pct});
        let opus_week = json!({"ok": true, "windows": [w(Value::Null, 40.0), w(json!("Opus"), 100.0)]});
        assert!(used_up(&opus_week, "opus") && used_up(&opus_week, "claude-opus-5-5"));
        assert!(!used_up(&opus_week, "sonnet") && !used_up(&opus_week, ""));
        assert!(used_up(&json!({"windows": [w(Value::Null, 100.0)]}), "sonnet"));
        assert!(no_login(&json!({"ok": false, "reason": "no-login"})) && !no_login(&json!({"ok": false, "reason": "expired"})));
    }

    #[test]
    fn room_is_what_is_left_against_the_time_left() {
        let now = crate::usage::parse_ts("2026-11-17T12:00:00Z").unwrap();
        let at = |min: i64| json!(crate::usage::rfc3339(now + min * 60_000, false));
        let one = |id: &str, pct: f64, resets: Value| json!({"ok": true, "windows": [{"id": id, "name": null, "pct": pct, "resets": resets}]});
        let near = |x: Option<f64>, want: f64| assert!((x.unwrap() - want).abs() < 1e-9, "{x:?} is not {want}");
        // on pace: half used at half time, and untouched, with or without a reset named
        near(room(&one("session", 50.0, at(150)), "", now), 1.0);
        near(room(&one("session", 0.0, Value::Null), "", now), 1.0);
        near(room(&one("weekly", 0.0, at(7 * 24 * 60)), "", now), 1.0);
        // 20% unused ten minutes before the reset: room that is lost otherwise, above an untouched account
        near(room(&one("session", 80.0, at(10)), "", now), 4.0);
        // the same 20% with four hours to go runs out early
        near(room(&one("session", 80.0, at(240)), "", now), 0.25);
        // a sliver before the reset stays under on pace, a reset already past counts as about to
        near(room(&one("session", 97.0, at(5)), "", now), 0.6);
        near(room(&one("session", 80.0, at(-5)), "", now), 4.0);
        // a week: 40% unused with a day to go
        near(room(&one("weekly", 60.0, at(24 * 60)), "", now), 2.8);
        // the tightest window that counts for the model decides, a full one leaves none
        let w = |id: &str, name: Value, pct: f64, min: i64| json!({"id": id, "name": name, "pct": pct, "resets": at(min)});
        let limits = json!({"ok": true, "windows": [w("session", Value::Null, 50.0, 150), w("weekly", Value::Null, 10.0, 7 * 24 * 60), w("weekly:Opus", json!("Opus"), 100.0, 60)]});
        near(room(&limits, "sonnet", now), 0.9);
        near(room(&limits, "", now), 0.9);
        near(room(&limits, "claude-opus-5-5", now), 0.0);
        near(room(&json!({"ok": true, "windows": []}), "", now), 1.0);
        assert_eq!(room(&json!({"ok": false, "reason": "expired"}), "", now), None);
    }

    #[test]
    fn accounts_switch_only_when_used_up() {
        let l: Vec<String> = ["", "/a", "/b"].map(String::from).to_vec();
        let ok = |_: &str| true;
        assert_eq!(pick_account(&l, "/a", true, |_| false, ok), "/a");
        assert_eq!(pick_account(&l, "/a", false, |_| true, ok), "/a");
        assert_eq!(pick_account(&l, "/a", true, |a| a == "/a", ok), "/b");
        assert_eq!(pick_account(&l, "/b", true, |a| a != "", ok), "");
        assert_eq!(pick_account(&l, "/b", true, |_| true, ok), "/b"); // all used up: stay
        // never signed in: skipped
        assert_eq!(pick_account(&l, "/a", true, |a| a == "/a", |a| a != "/b"), "");
        // a removed account keeps its conversations, and moves on to a listed one when used up
        assert_eq!(pick_account(&l, "/gone", true, |_| false, ok), "/gone");
        assert_eq!(pick_account(&l, "/gone", true, |a| a == "/gone", ok), "");
    }
    #[test]
    fn the_reset_of_the_full_windows_for_the_model() {
        let w = |name: Value, pct: f64, resets: &str| json!({"name": name, "pct": pct, "resets": resets});
        let v = json!({"ok": true, "windows": [w(Value::Null, 100.0, "2026-10-04T13:00:00Z"), w(json!("Opus"), 100.0, "2026-10-06T09:00:00+00:00"), w(Value::Null, 40.0, "2026-10-09T00:00:00Z")]});
        assert_eq!(reset_of(&v, "sonnet"), crate::usage::parse_ts("2026-10-04T13:00:00Z"));
        assert_eq!(reset_of(&v, "claude-opus-5-5"), crate::usage::parse_ts("2026-10-06T09:00:00Z"));
        assert_eq!(reset_of(&json!({"ok": true, "windows": [{"name": null, "pct": 100.0, "resets": null}]}), ""), None);
    }
}
