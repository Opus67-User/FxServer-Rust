use super::*;

#[test]
fn event_names_are_limited_in_number_and_length() {
    start();
    for number in 0..MAX_EVENTS + 50 {
        sent(format!("event {number}").as_bytes(), 1, false);
    }
    sent(&[b'x'; 1024], 1, false);
    let rows = event_rows(1.0);
    assert_eq!(rows.len(), MAX_EVENTS + 1);
    let other: Vec<_> = rows.iter().filter(|row| row.name.is_none()).collect();
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].sent, 51);

    start();
    sent(&[b'x'; 1024], 1, false);
    sent(b"\xff\"</script>", 1, false);
    let names: Vec<_> = event_rows(1.0).into_iter().map(|row| row.name).collect();
    assert_eq!(names[0].as_ref().unwrap().chars().count(), MAX_NAME + 1);
    assert_eq!(names[1].as_deref(), Some("\u{fffd}\"</script>"));
    stop();
    assert!(event_rows(1.0).is_empty());
}

#[test]
fn stopped_resources_are_forgotten() {
    start();
    let names = ["kept", "stopped"].map(Rc::<str>::from);
    received(b"event", 10, names.iter());
    forget_stopped(&HashSet::from(["kept"]));
    assert_eq!(resource_row("kept", 1.0).bytes_in, 15.0);
    assert_eq!(resource_row("stopped", 1.0).bytes_in, 0.0);
    stop();
}

#[test]
fn the_processor_clock_runs_like_real_time() {
    let started = Instant::now();
    let mut best = 0.0_f64;
    while best < 0.9 && started.elapsed().as_secs() < 10 {
        let (real, processor) = (Instant::now(), cpu_ns());
        while real.elapsed().as_millis() < 5 {}
        let used = cpu_ns() - processor;
        let share = used as f64 / real.elapsed().as_nanos() as f64;
        assert!(share < 1.05, "{share}");
        best = best.max(share);
    }
    assert!(best >= 0.9, "{best}");
}
