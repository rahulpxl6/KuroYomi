//! MyAnimeList API v2 client ID, GET wrapper, entry/push helpers, and status mapping.

use super::*;

pub(super) const MAL_CLIENT: &str = "ec51dd01e909b73bd7873a2e62e742b4";

pub(super) fn mal_get(login: &Login, url: &str, query: &[(&str, &str)]) -> Result<Value, TrackErr> {
    let ag = http::agent();
    let auth = format!("Bearer {}", login.access);
    http::read_response(crate::net::execute_with_retry(2, true, false, || {
        ag.get(url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Authorization", &auth)
            .query_pairs(query.iter().copied())
            .call()
    }))
}


pub(super) fn mal_apply_entry(v: &Value, t: &mut Track) -> Option<TrackExtra> {
    if let Some(ch) = v["num_chapters"].as_i64().filter(|&n| n > 0) {
        t.total = ch;
    }
    let s = &v["my_list_status"];
    s.is_object().then(|| {
        t.status = if s["is_rereading"].as_bool() == Some(true) { 7 } else { mal_status_from(s["status"].as_str().unwrap_or("")) };
        t.last_read = s["num_chapters_read"].as_f64().unwrap_or(0.) as f32;
        t.score = s["score"].as_f64().unwrap_or(0.) as f32;
        t.started = s["start_date"].as_str().map_or(0, ms_of);
        t.finished = s["finish_date"].as_str().map_or(0, ms_of);
        TrackExtra {
            rereads: s["num_times_reread"].as_i64(),
            notes: s["comments"].as_str().map(str::to_string),
        }
    })
}

pub(super) fn mal_build_push_fields(t: &Track, opts: PushOpts, extra: Option<&TrackExtraPatch>) -> Vec<(&'static str, String)> {
    let date = |ms: i64| if ms == 0 { String::new() } else { crate::time::ymd_utc(ms) };
    let (started, finished) = (date(t.started), date(t.finished));
    let mut fields = vec![
        ("status", mal_status_to(t.status).to_string()),
        ("is_rereading", (t.status == 7).to_string()),
        ("num_chapters_read", (t.last_read as i64).to_string()),
    ];
    if t.score > 0. || opts.score_dirty {
        fields.push(("score", (t.score.round() as i64).clamp(0, 10).to_string()));
    }
    if !started.is_empty() || opts.started_dirty {
        fields.push(("start_date", started));
    }
    if !finished.is_empty() || opts.finished_dirty {
        fields.push(("finish_date", finished));
    }
    if let Some(ex) = extra {
        if let Some(rr) = ex.rereads {
            fields.push(("num_times_reread", rr.max(0).to_string()));
        }
        if let Some(note) = &ex.notes {
            fields.push(("comments", note.clone()));
        }
    }
    fields
}


fn mal_status_from(s: &str) -> i64 {
    match s {
        "reading" => READING,
        "completed" => COMPLETED,
        "on_hold" => ON_HOLD,
        "dropped" => DROPPED,
        _ => plan(MAL),
    }
}

fn mal_status_to(s: i64) -> &'static str {
    match s {
        COMPLETED => "completed",
        ON_HOLD => "on_hold",
        DROPPED => "dropped",
        6 => "plan_to_read",
        _ => "reading",
    }
}

