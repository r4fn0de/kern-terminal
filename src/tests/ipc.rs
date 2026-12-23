use super::*;

#[test]
fn ipc_lists_command_blocks() {
    fn answer(state: &mut State, line: &str) -> serde_json::Value {
        serde_json::from_str(&state.answer_ipc(line)).unwrap()
    }

    let mut state = State::new();
    state.panes[0]
        .session
        .feed(b"\x1b]133;A\x1b\\$ true\r\n\x1b]133;C\x1b\\");
    state.panes[0]
        .session
        .backdate_command_start_for_scene(std::time::Duration::from_millis(2_500));
    state.panes[0].session.feed(b"\x1b]133;D;0\x1b\\");
    let response = answer(&mut state, r#"{"cmd":"blocks","args":{}}"#);
    assert_eq!(response["ok"], true);
    assert_eq!(response["data"]["blocks"][0]["exit"], 0);
    assert!(
        response["data"]["blocks"][0]["elapsed_ms"]
            .as_u64()
            .unwrap()
            >= 2_500
    );
    let id = response["data"]["blocks"][0]["id"].as_u64().unwrap();
    let response = answer(
        &mut state,
        &format!(r#"{{"cmd":"block","args":{{"id":{id}}}}}"#),
    );
    assert_eq!(response["ok"], true);
    assert!(response["data"]["text"].is_string());
}

#[test]
fn ipc_block_output_errors_after_the_block_expires() {
    fn answer(state: &mut State, line: &str) -> serde_json::Value {
        serde_json::from_str(&state.answer_ipc(line)).unwrap()
    }

    let mut state = State::new();
    state.panes[0]
        .session
        .feed(b"\x1b]133;A\x1b\\$ echo hi\r\n\x1b]133;C\x1b\\hi\r\n\x1b]133;D;0\x1b\\");
    let response = answer(&mut state, r#"{"cmd":"blocks","args":{}}"#);
    assert_eq!(response["ok"], true);
    let id = response["data"]["blocks"][0]["id"].as_u64().unwrap();
    let response = answer(
        &mut state,
        &format!(r#"{{"cmd":"block","args":{{"id":{id}}}}}"#),
    );
    assert_eq!(response["ok"], true);
    assert_eq!(response["data"]["text"].as_str().unwrap(), "hi\n");

    state.panes[0].session.apply_scrollback(None, Some(20));
    for round in 0..200 {
        let mut bytes = Vec::new();
        for n in 0..50 {
            bytes.extend_from_slice(format!("expiry filler {round}-{n}\r\n").as_bytes());
        }
        state.panes[0].session.feed(&bytes);
        if state.panes[0].session.block(id as usize).is_none() {
            break;
        }
    }

    let response = answer(&mut state, r#"{"cmd":"blocks","args":{}}"#);
    assert_eq!(response["ok"], true);
    assert!(
        !response["data"]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|block| block["id"].as_u64() == Some(id)),
        "the expired block is gone from blocks"
    );
    let response = answer(
        &mut state,
        &format!(r#"{{"cmd":"block","args":{{"id":{id}}}}}"#),
    );
    assert_eq!(response["ok"], false, "reading an expired id errors");
}

#[test]
fn resume_runs_only_a_trusted_program() {
    use crate::terminal::resume::ResumeRecord;

    let mut state = State::new();
    state.panes[0].session.set_resume(Some(ResumeRecord {
        argv: vec![String::from("nvim")],
        cwd: Some(String::from("/definitely/not/here")),
        pid: 7,
        time: 1000,
    }));
    assert!(state.resume_pane(0).is_err(), "untrusted");
    state.config.resume_trust.push(String::from("nvim"));
    assert!(state.resume_pane(0).is_err(), "missing working directory");
    state.panes[0].session.set_resume(Some(ResumeRecord {
        argv: vec![String::from("nvim")],
        cwd: None,
        pid: 7,
        time: 1000,
    }));
    let resumed = state.resume_pane(0).unwrap();
    assert_eq!(resumed, 1);
    assert_eq!(state.panes.len(), 2);
    assert_ne!(state.panes[1].group, state.panes[0].group);
}

#[test]
fn ipc_commands_drive_panes() {
    fn answer(state: &mut State, line: &str) -> serde_json::Value {
        serde_json::from_str(&state.answer_ipc(line)).unwrap()
    }

    let mut state = State::new();
    let response = answer(&mut state, r#"{"cmd":"split","args":{}}"#);
    assert_eq!(response["ok"], true);
    assert_eq!(state.panes.len(), 2);
    assert_eq!(state.active, 1);

    answer(
        &mut state,
        r#"{"cmd":"resize","args":{"pane":1,"delta":0.5}}"#,
    );
    assert_eq!(state.panes[1].weight, 1.5);

    let response = answer(&mut state, r#"{"cmd":"zoom","args":{"pane":1}}"#);
    assert_eq!(response["data"]["zoomed"], true);
    assert_eq!(state.zoomed, Some(1));

    let response = answer(&mut state, r#"{"cmd":"capture","args":{"pane":0}}"#);
    assert_eq!(response["ok"], true);
    assert!(response["data"]["text"].is_string());

    let response = answer(&mut state, r#"{"cmd":"focus","args":{"pane":0}}"#);
    assert_eq!(response["ok"], true);
    assert_eq!(state.active, 0);
    assert_eq!(state.zoomed, None);

    let response = answer(
        &mut state,
        r#"{"cmd":"close","args":{"pane":1,"force":true}}"#,
    );
    assert_eq!(response["ok"], true);
    assert_eq!(state.panes.len(), 1);

    let response = answer(&mut state, r#"{"cmd":"nope","args":{}}"#);
    assert_eq!(response["ok"], false);
}

#[test]
fn search_scans_whole_scrollback_in_bounded_steps() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        bytes.extend_from_slice("CAFÉ Naïve NEEDLE\r\n".as_bytes());
        for n in 0..12_000 {
            bytes.extend_from_slice(format!("filler row {n}\r\n").as_bytes());
        }
        s.pane_mut().session.feed(&bytes);
        s.refresh();
    });
    rt.frame(0.0);
    assert!(rt.state.pane().session.history_rows() > 11_000);

    rt.update(|s, _| {
        s.search = Some(crate::app::state::Search {
            query: String::from("café naïve"),
            ..crate::app::state::Search::default()
        });
        s.find_matches();
    });
    rt.frame(0.1);

    let viewport_before = rt.state.pane().viewport_top_cache;
    rt.key(enter_key(false));
    rt.frame(0.2);

    let search = rt.state.search.as_ref().expect("search open");
    assert!(search.remaining > 0, "first step leaves the scan pending");
    assert!(search.hits.is_empty(), "the only match is in the first row");
    assert_eq!(
        rt.state.pane().viewport_top_cache,
        viewport_before,
        "scanning itself never moves the viewport"
    );

    let mut frames = 0;
    while rt
        .state
        .search
        .as_ref()
        .is_some_and(|search| search.remaining > 0)
    {
        rt.frame(0.2 + frames as f64 * 0.02);
        frames += 1;
        assert!(frames < 400, "the bounded scan finishes");
    }
    let search = rt.state.search.as_ref().expect("search open");
    assert_eq!(search.hits.len(), 1, "exactly one accented match");
    assert_eq!(search.hits[0], 0, "the match is the first row");
    let top = rt.state.pane().viewport_top_cache;
    assert_eq!(
        top, 0,
        "the viewport parks on the hit once scanning completes"
    );
    assert!(
        rt.state.pane().screen.lines[0]
            .text
            .contains("CAFÉ Naïve NEEDLE"),
        "parked row visible: {:?}",
        rt.state.pane().screen.lines[0].text
    );
}

#[test]
fn search_navigates_hits_across_chunks_in_both_directions() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        for n in 0..2_000 {
            if n == 100 || n == 900 || n == 1_500 {
                bytes.extend_from_slice(format!("target hit row {n}\r\n").as_bytes());
            } else {
                bytes.extend_from_slice(format!("plain row {n}\r\n").as_bytes());
            }
        }
        s.pane_mut().session.feed(&bytes);
        s.refresh();
        s.search = Some(crate::app::state::Search {
            query: String::from("target hit"),
            ..crate::app::state::Search::default()
        });
        s.find_matches();
    });
    rt.frame(0.0);

    rt.key(enter_key(false));
    rt.frame(0.1);
    let mut frames = 0;
    while rt
        .state
        .search
        .as_ref()
        .is_some_and(|search| search.remaining > 0)
    {
        rt.frame(0.1 + frames as f64 * 0.02);
        frames += 1;
        assert!(frames < 400, "scan finishes");
    }
    {
        let search = rt.state.search.as_ref().expect("search open");
        assert_eq!(search.hits.len(), 3, "hits in several scan chunks");
        assert!(
            search.hits[0] > search.hits[1] && search.hits[1] > search.hits[2],
            "hits stored newest first: {:?}",
            search.hits
        );
        assert_eq!(search.hit, 0, "scan parks on the newest hit");
    }
    let newest = rt.state.pane().viewport_top_cache;

    // Shift+Enter walks toward older hits.
    rt.key(enter_key(true));
    rt.frame(1.0);
    {
        let search = rt.state.search.as_ref().expect("search open");
        assert_eq!(search.hit, 1);
    }
    assert_ne!(
        rt.state.pane().viewport_top_cache,
        newest,
        "viewport follows the older hit"
    );

    rt.key(enter_key(true));
    rt.frame(2.0);
    assert_eq!(rt.state.search.as_ref().unwrap().hit, 2);

    // One more backward step wraps to the newest hit.
    rt.key(enter_key(true));
    rt.frame(3.0);
    assert_eq!(rt.state.search.as_ref().unwrap().hit, 0);

    // Enter walks forward again: from the newest it wraps to the oldest.
    rt.key(enter_key(false));
    rt.frame(4.0);
    assert_eq!(rt.state.search.as_ref().unwrap().hit, 2);
    rt.key(enter_key(false));
    rt.frame(5.0);
    assert_eq!(rt.state.search.as_ref().unwrap().hit, 1);

    let (index, count) = rt.state.search_position();
    assert_eq!(count, 3);
    assert_eq!(index, 1, "display positions count from the oldest hit");
}

#[test]
fn search_scan_cancels_on_query_edit_output_resize_and_pane_switch() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        bytes.extend_from_slice("needle at top\r\n".as_bytes());
        for n in 0..4_000 {
            bytes.extend_from_slice(format!("filler {n}\r\n").as_bytes());
        }
        s.pane_mut().session.feed(&bytes);
        s.refresh();
        s.search = Some(crate::app::state::Search {
            query: String::from("needle"),
            ..crate::app::state::Search::default()
        });
        s.next_match(true);
        assert!(
            s.search.as_ref().unwrap().remaining > 0,
            "a single scan step leaves most rows unscanned"
        );
    });

    // Editing the query cancels the scan.
    rt.update(|s, _| {
        if let Some(search) = &mut s.search {
            search.query.push('x');
        }
        s.find_matches();
    });
    rt.frame(0.1);
    {
        let search = rt.state.search.as_ref().unwrap();
        assert_eq!(search.remaining, 0, "edited query invalidates the scan");
        assert!(search.source.is_none());
        assert!(search.hits.is_empty());
    }

    // Output arriving mid-scan cancels through the revision: the scan never finishes with
    // its source intact.
    rt.update(|s, _| {
        if let Some(search) = &mut s.search {
            search.query = String::from("needle");
        }
        s.next_match(true);
    });
    rt.update(|s, _| {
        s.pane_mut().session.feed(b"new output mid-scan\r\n");
    });
    rt.frame(0.3);
    {
        let search = rt.state.search.as_ref().unwrap();
        assert!(search.source.is_none(), "output invalidates the scan");
        assert_eq!(search.remaining, 0);
        assert!(search.hits.is_empty());
    }

    // Resize invalidates too.
    rt.update(|s, _| {
        s.next_match(true);
    });
    rt.update(|s, _| {
        let rows = s.pane().session.rows;
        let cols = s.pane().session.cols;
        s.pane_mut()
            .session
            .resize(cols.saturating_sub(10), rows, 8, 17);
    });
    rt.frame(0.5);
    assert!(
        rt.state.search.as_ref().unwrap().source.is_none(),
        "resize invalidates the scan"
    );

    // Switching panes invalidates.
    rt.update(|s, _| {
        s.next_match(true);
    });
    rt.update(|s, _| {
        s.split();
    });
    rt.frame(0.7);
    assert!(
        rt.state.search.as_ref().unwrap().source.is_none(),
        "pane switch invalidates the scan"
    );
}

#[test]
fn search_in_alternate_screen_only_sees_alternate_text() {
    let mut rt = configured_runtime();
    rt.update(|s, _| {
        let mut bytes = Vec::new();
        bytes.extend_from_slice("primary-only-needle\r\n".as_bytes());
        for n in 0..200 {
            bytes.extend_from_slice(format!("filler {n}\r\n").as_bytes());
        }
        bytes.extend_from_slice(b"\x1b[?1049h");
        bytes.extend_from_slice(b"alt screen contents\r\n");
        s.pane_mut().session.feed(&bytes);
        s.refresh();
    });
    // Let layout settle so no resize revision invalidates the scan mid-test.
    for frame in 0..5 {
        rt.frame(frame as f64 * 0.02);
    }
    rt.update(|s, _| {
        s.search = Some(crate::app::state::Search {
            query: String::from("needle"),
            ..crate::app::state::Search::default()
        });
        s.next_match(true);
        while s.advance_search() {}
    });
    assert!(
        rt.state.search.as_ref().unwrap().hits.is_empty(),
        "primary scrollback is invisible while the alternate screen is live"
    );
    assert_eq!(rt.state.search.as_ref().unwrap().remaining, 0);

    rt.update(|s, _| {
        s.pane_mut().session.feed(b"alt needle row\r\n");
        s.next_match(true);
        while s.advance_search() {}
    });
    assert_eq!(
        rt.state.search.as_ref().unwrap().hits.len(),
        1,
        "the alternate screen's own rows are searched: {:?}",
        rt.state
            .search
            .as_ref()
            .map(|search| (search.hits.clone(), search.source))
    );
}
