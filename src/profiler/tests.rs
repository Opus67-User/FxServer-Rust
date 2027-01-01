use super::*;

#[test]
fn rejected_depth_is_counted_separately_for_each_owner() {
    let mut profiler = Profiler::default();
    profiler.start(None, None);
    for _ in 1..MAX_OPEN_SPANS {
        profiler.enter("outer", "work");
    }
    profiler.enter("inner", "callback");
    profiler.enter("outer", "first");
    profiler.enter("outer", "second");
    profiler.exit("inner");
    profiler.exit("outer");
    profiler.exit("outer");
    assert_eq!(
        profiler.recording.as_ref().unwrap().spans.len(),
        MAX_OPEN_SPANS - 1
    );
    profiler.exit("outer");
    assert_eq!(
        profiler.recording.as_ref().unwrap().spans.len(),
        MAX_OPEN_SPANS - 2
    );
}

#[test]
fn rejected_scope_exit_preserves_the_deepest_recorded_scope() {
    let mut profiler = Profiler::default();
    profiler.start(None, None);
    for depth in 1..=MAX_OPEN_SPANS {
        profiler.enter("fixture", &depth.to_string());
    }
    profiler.enter("fixture", "overflow");
    profiler.exit("fixture");
    profiler.begin_frame();
    profiler.exit("fixture");
    profiler.enter("fixture", "sibling");
    profiler.exit("fixture");
    profiler.stop();

    let trace: Value = serde_json::from_slice(&profiler.trace().unwrap()).unwrap();
    let events = trace["traceEvents"].as_array().unwrap();
    let mut stack = Vec::new();
    let mut frame_depth = None;
    let mut sibling_depth = None;
    for event in events {
        let name = event["name"].as_str().unwrap();
        assert_ne!(name, "overflow");
        match event["ph"].as_str().unwrap() {
            "B" => {
                stack.push(name);
                if name == "sibling" {
                    sibling_depth = Some(stack.len());
                }
            }
            "E" => assert_eq!(stack.pop(), Some(name)),
            "I" => frame_depth = Some(stack.len()),
            "M" => {}
            phase => panic!("unexpected phase {phase}"),
        }
    }
    assert_eq!(frame_depth, Some(MAX_OPEN_SPANS));
    assert_eq!(sibling_depth, Some(MAX_OPEN_SPANS));
    assert!(stack.is_empty());
}
