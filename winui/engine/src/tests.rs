use super::*;
use std::{fs, sync::atomic::AtomicBool, thread, time::Duration};

struct Fixture(PathBuf);

impl Fixture {
    fn new(label: &str) -> Result<Self> {
        let root =
            std::env::current_dir()?.join(format!(".timeline-{label}-{}", std::process::id()));
        fs::create_dir(&root)?;
        Ok(Self(root))
    }

    fn profile(&self) -> PathBuf {
        self.0.join("timelines.json")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(session: &mut Session, mut request: Value) -> Result<Value> {
    request["revision"] = json!(session.revision);
    let value = session.handle(&request)?;
    if value["busy"] != true {
        return Ok(value);
    }
    let status = finish_transfer(session)?;
    Ok(status["result"].clone())
}

fn finish_transfer(session: &mut Session) -> Result<Value> {
    for _ in 0..2000 {
        let response =
            session.handle(&json!({"op":"transfer_status","revision":session.revision}))?;
        if response["busy"] == false {
            return Ok(response);
        }
        thread::sleep(Duration::from_millis(2));
    }
    bail!("File transfer did not finish")
}

#[test]
fn spans_stack_and_filter_and_undo_persists_without_stale_deletion() -> Result<()> {
    let fixture = Fixture::new("calendar")?;
    let mut session = Session::load(fixture.profile())?;
    run(&mut session, json!({"op":"new","name":"Project"}))?;
    let mut event = json!({"op":"put","title":"Pilot","start":"2024-02-28","end":"2024-03-01",
        "lane":"Alpha","notes":"Résumé"});
    let added = run(&mut session, event.clone())?;
    assert_eq!(added["events"][0]["duration"], "3 days");
    event["title"] = json!("Go");
    event["end"] = Value::Null;
    let next = run(&mut session, event.clone())?;
    assert_eq!(next["selected"], 0);
    let chart = run(&mut session, json!({"op":"chart"}))?;
    assert_eq!(chart["tracks"].as_array().unwrap().len(), 2);
    let filtered = run(
        &mut session,
        json!({"op":"chart","lane":"Alpha","kind":2,"query":"RÉSUMÉ"}),
    )?;
    assert_eq!(filtered["matches"], json!([1]));
    assert!(
        session
            .handle(&json!({"op":"delete","index":0,"revision":added["revision"],"confirmed":true}))
            .is_err()
    );
    assert!(run(&mut session, json!({"op":"delete","index":0})).is_err());
    event["end"] = json!("2023-02-29");
    assert!(run(&mut session, event).is_err());
    run(&mut session, json!({"op":"undo"}))?;
    assert_eq!(Session::load(fixture.profile())?.state(None)["count"], 1);
    run(&mut session, json!({"op":"redo"}))?;
    assert_eq!(Session::load(fixture.profile())?.state(None)["count"], 2);
    Ok(())
}

#[test]
fn review_freezes_import_and_export_never_replaces_user_files() -> Result<()> {
    let fixture = Fixture::new("review")?;
    let mut session = Session::load(fixture.profile())?;
    run(&mut session, json!({"op":"new","name":"Plan"}))?;
    let original = fs::read(fixture.profile())?;
    let source = fixture.0.join("Plan.csv");
    fs::write(
        &source,
        "title,start,lane,notes\n=Task,2025-05-01,+team, @note\nBad,2025-02-29,,",
    )?;
    let preview = json!({"op":"preview","paths":[source]});
    assert!(run(&mut session, preview.clone()).is_err());
    fs::write(
        &source,
        "title,start,lane,notes\n=Task,2025-05-01,+team, @note",
    )?;
    assert!(
        run(
            &mut session,
            json!({"op":"preview","paths":[source,source]})
        )
        .is_err()
    );
    assert!(session.review.is_none());
    let reviewed = run(&mut session, preview)?;
    assert_eq!(reviewed["review"]["timelines"][0]["name"], "Plan (2)");
    assert_eq!(original, fs::read(fixture.profile())?);
    fs::write(&source, "Changed after the review")?;
    assert!(run(&mut session, json!({"op":"accept"})).is_err());
    let state = run(&mut session, json!({"op":"accept","confirmed":true}))?;
    assert_eq!(state["events"][0]["title"], "=Task");
    let mut export = json!({"op":"export","format":"csv","path":source,"confirmed":true});
    assert!(run(&mut session, export.clone()).is_err());
    assert_eq!(fs::read_to_string(source)?, "Changed after the review");
    let csv = fixture.0.join("export.csv");
    export["path"] = json!(csv);
    run(&mut session, export)?;
    let data = fs::read_to_string(csv)?;
    assert!(data.contains("'=Task,2025-05-01,,'+team,' @note"));
    Ok(())
}

#[test]
fn anchored_pointer_zoom_and_overview_keep_offscreen_lanes_and_clamp_calendar_bounds() -> Result<()>
{
    let fixture = Fixture::new("pointer")?;
    let mut session = Session::load(fixture.profile())?;
    run(&mut session, json!({"op":"new","name":"Project"}))?;
    for (day, lane) in [("0001-01-01", "Start"), ("9999-12-31", "End")] {
        run(
            &mut session,
            json!({"op":"put","title":"Edge","start":day,"lane":lane,"notes":""}),
        )?;
    }
    let zoomed = run(
        &mut session,
        json!({"op":"chart","center":1000,"days":101,"width":1000,
        "motion":{"kind":"zoom","fraction":0.25,"factor":0.6}}),
    )?;
    assert_eq!(zoomed["days"], 61);
    assert_eq!(zoomed["first"], 960);
    assert_eq!(zoomed["visible"], 0);
    assert_eq!(zoomed["tracks"].as_array().unwrap().len(), 2);
    let overview = run(
        &mut session,
        json!({"op":"chart","center":1000,"days":7,
        "motion":{"kind":"overview","fraction":1.}}),
    )?;
    assert_eq!(overview["first"], 3_652_053);
    assert_eq!(overview["visible"], 1);
    let bins = overview["overview"]["bins"].as_array().unwrap();
    assert_eq!(bins.first().unwrap(), 1);
    assert_eq!(bins.last().unwrap(), 1);
    let start = run(
        &mut session,
        json!({"op":"chart","center":2,"days":7,
        "motion":{"kind":"pan","fraction":-1.}}),
    )?;
    assert_eq!(start["first"], 1);
    Ok(())
}

#[test]
fn stale_window_preserves_backup_and_unreadable_profiles_stay_untouched() -> Result<()> {
    let fixture = Fixture::new("autosave")?;
    let mut a = Session::load(fixture.profile())?;
    let mut b = Session::load(fixture.profile())?;
    run(&mut a, json!({"op":"new","name":"First"}))?;
    let result = run(&mut b, json!({"op":"new","name":"Second"}))?;
    assert!(result["issue"].as_str().unwrap().contains("another window"));
    assert_eq!(
        Session::load(fixture.profile())?.state(None)["timelines"][0]["name"],
        "First"
    );
    let backup = fixture.0.join("backup.json");
    run(
        &mut b,
        json!({"op":"export","format":"backup","path":backup,"confirmed":true}),
    )?;
    assert_eq!(
        files::import(&backup, &AtomicBool::default())?.timelines[0].name,
        "Second"
    );
    fs::write(fixture.profile(), b"invalid")?;
    assert!(Session::load(fixture.profile()).is_err());
    assert!(run(&mut a, json!({"op":"save"}))?["issue"].is_string());
    assert_eq!(fs::read(fixture.profile())?, b"invalid");
    Ok(())
}

#[test]
fn transfers_are_cancellable_and_cannot_replace_a_pending_review() -> Result<()> {
    let fixture = Fixture::new("cancel")?;
    let mut session = Session::load(fixture.profile())?;
    run(&mut session, json!({"op":"new","name":"Original"}))?;
    let original = fs::read(fixture.profile())?;
    let source = fixture.0.join("new.csv");
    fs::write(&source, "title,start\nNext,2026-01-02")?;
    let preview = json!({"op":"preview","paths":[source],"revision":session.revision});
    assert_eq!(session.handle(&preview)?["busy"], true);
    assert!(run(&mut session, json!({"op":"undo"})).is_err());
    assert_eq!(run(&mut session, json!({"op":"cancel_transfer"}))?, true);
    assert_eq!(finish_transfer(&mut session)?["cancelled"], true);
    assert!(session.review.is_none());
    assert_eq!(fs::read(fixture.profile())?, original);
    let dest = fixture.0.join("new.json");
    assert!(
        run(
            &mut session,
            json!({"op":"export","path":dest,"format":"backup"})
        )
        .is_err()
    );
    assert!(
        files::export(
            &dest,
            &session.history.live,
            "backup",
            &AtomicBool::new(true)
        )
        .is_err()
    );
    assert!(!dest.exists());
    let pending = run(&mut session, preview.clone())?;
    assert!(run(&mut session, preview).is_err());
    assert_eq!(session.state(None)["review"], pending["review"]);
    run(&mut session, json!({"op":"cancel"}))?;
    assert_eq!(session.state(None)["count"], 0);
    assert_eq!(fs::read(fixture.profile())?, original);
    Ok(())
}

#[test]
fn invalid_inputs_and_the_active_library_are_never_used_as_imports() -> Result<()> {
    let fixture = Fixture::new("inputs")?;
    let mut session = Session::load(fixture.profile())?;
    run(&mut session, json!({"op":"new","name":"Only"}))?;
    let saved = fs::read(fixture.profile())?;
    let large = fixture.0.join("large.json");
    fs::File::create_new(&large)?.set_len(8 * 1024 * 1024 + 1)?;
    let wrong = fixture.0.join("wrong.txt");
    fs::write(&wrong, &saved)?;
    for path in [
        large,
        wrong,
        fixture.0.clone(),
        fixture.0.join(".").join("timelines.json"),
    ] {
        assert!(run(&mut session, json!({"op":"preview","paths":[path]})).is_err());
        assert!(session.review.is_none());
    }
    assert_eq!(fs::read(fixture.profile())?, saved);
    Ok(())
}

#[test]
fn focus_keeps_matching_filters_and_uses_calendar_boundaries_on_the_ruler() -> Result<()> {
    let fixture = Fixture::new("scale")?;
    let mut session = Session::load(fixture.profile())?;
    run(&mut session, json!({"op":"new","name":"Scale"}))?;
    for (start, end, lane) in [
        ("2024-02-29", None, "A"),
        ("2024-03-01", Some("2024-07-31"), "B"),
    ] {
        run(
            &mut session,
            json!({"op":"put","title":lane,"lane":lane,"notes":"","start":start,"end":end}),
        )?;
    }
    let focused = run(
        &mut session,
        json!({"op":"chart","lane":"A","focus":0,"days":31}),
    )?;
    assert_eq!(focused["matches"], json!([0]));
    assert_eq!(focused["days"], 31);
    assert_eq!(focused["cleared"], false);
    assert_eq!(focused["overview"]["earliest"], "2024-02-29");
    let span = run(
        &mut session,
        json!({"op":"chart","lane":"A","focus":1,"days":7,"width":680.0}),
    )?;
    assert_eq!(span["matches"], json!([0, 1]));
    assert_eq!(span["cleared"], true);
    assert_eq!(span["overview"]["latest"], "2024-07-31");
    assert!(span["days"].as_u64().unwrap() >= 153);
    let ticks = span["ticks"].as_array().unwrap();
    assert!(
        ticks.len() >= 3
            && ticks
                .iter()
                .all(|tick| tick["date"].as_str().unwrap().ends_with("-01"))
    );
    let century = run(&mut session, json!({"op":"chart","focus":1,"days":36525}))?;
    assert!(
        century["ticks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["date"].as_str().unwrap().ends_with("-01-01"))
    );
    assert!(run(&mut session, json!({"op":"chart","focus":2})).is_err());
    Ok(())
}

#[test]
fn reviewed_multiline_csv_lane_merge_and_json_backup_are_lossless() -> Result<()> {
    let fixture = Fixture::new("multiline")?;
    let mut session = Session::load(fixture.profile())?;
    let csv = fixture.0.join("Milestones.csv");
    fs::write(
        &csv,
        "\u{feff}title,start,end,lane,notes\r\nLater,2024-05-10,,Travel,\r\n\"Phase, one\",2024-02-29,2024-03-01,,\"First\r\nSecond\"\r\n",
    )?;
    let review = run(&mut session, json!({"op":"preview","paths":[csv]}))?;
    let event = &review["review"]["timelines"][0]["events"][0];
    assert_eq!(event["title"], "Phase, one");
    assert_eq!(event["notes"], "First\r\nSecond");
    let accepted = run(&mut session, json!({"op":"accept","confirmed":true}))?;
    assert_eq!(accepted["lanes"], json!(["General", "Travel"]));
    let mut merge = json!({"op":"lane","from":"Travel","name":"General"});
    assert!(run(&mut session, merge.clone()).is_err());
    merge["confirmed"] = json!(true);
    assert_eq!(run(&mut session, merge)?["lanes"], json!(["General"]));
    assert_eq!(
        run(&mut session, json!({"op":"undo"}))?["lanes"],
        accepted["lanes"]
    );
    let output = fixture.0.join("copy.json");
    run(
        &mut session,
        json!({"op":"export","path":output,"format":"json","confirmed":true}),
    )?;
    assert_eq!(
        files::import(&output, &AtomicBool::default())?,
        session.history.live
    );
    Ok(())
}
