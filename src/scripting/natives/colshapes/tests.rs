use super::*;

#[test]
fn partially_sampled_shape_resumes_after_later_shapes() {
    let mut shapes = Shapes::default();
    let owner = Rc::from("test");
    let first = shapes.add(Rc::clone(&owner), Kind::Circle, [0.0; 6], vec![]);
    let last = shapes.add(owner, Kind::Circle, [10.0, 0.0, 1.0, 0.0, 0.0, 0.0], vec![]);
    let overflow = MAX_EVENTS_PER_SAMPLE as i32 + 1;
    let mut samples: Vec<_> = (1..=overflow).map(|id| (id, 0, [0.0; 3])).collect();
    samples.push((overflow + 1, 0, [10.0, 0.0, 0.0]));
    let events = shapes.sample(samples.clone());
    assert_eq!(events.len(), MAX_EVENTS_PER_SAMPLE);
    assert_eq!(
        shapes.sample(samples.clone()),
        [
            (overflow, first, shapes.get(first).unwrap().generation, true),
            (
                overflow + 1,
                last,
                shapes.get(last).unwrap().generation,
                true
            )
        ]
    );
    assert!(shapes.sample(samples).is_empty());
}

#[test]
fn saturated_samples_reach_later_shapes_and_preserve_event_order() {
    let mut shapes = Shapes::default();
    let owner = Rc::from("test");
    for _ in 0..=MAX_EVENTS_PER_SAMPLE {
        shapes.add(Rc::clone(&owner), Kind::Circle, [0.0; 6], vec![]);
    }
    let last = shapes.add(owner, Kind::Circle, [10.0, 0.0, 1.0, 0.0, 0.0, 0.0], vec![]);
    let generation = shapes.get(last).unwrap().generation;
    let mut later_events = Vec::new();
    for tick in 0..8 {
        let mut samples = Vec::new();
        if tick % 2 == 0 {
            samples.push((1, 0, [0.0; 3]));
        }
        if tick < 4 {
            samples.push((2, 0, [10.0, 0.0, 0.0]));
        }
        let events = shapes.sample(samples);
        assert_eq!(events.len(), MAX_EVENTS_PER_SAMPLE);
        assert!(
            events
                .iter()
                .map(|&(entity, id, _, _)| (entity, id))
                .is_sorted_by(|a, b| a < b)
        );
        for (index, &(entity, id, actual_generation, entered)) in events.iter().enumerate() {
            if id == last {
                assert_eq!((entity, actual_generation), (2, generation));
                assert_eq!(index, MAX_EVENTS_PER_SAMPLE - 1);
                later_events.push((tick, entered));
            } else {
                assert_eq!((entity, entered), (1, tick % 2 == 0));
            }
        }
    }
    assert_eq!(later_events, [(1, true), (4, false)]);
    assert!(shapes.sample(vec![]).is_empty());
}
