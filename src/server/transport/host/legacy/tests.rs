use super::super::RouteStats;

#[test]
fn route_statistics_distinguish_rejected_and_forwarded_packets() {
    let mut routes = RouteStats::default();
    assert_eq!(routes.record(None), None);
    assert_eq!(routes.record(Some((2, 15))), Some(2));
    assert_eq!(routes.record(Some((2, 3))), None);
    assert_eq!(routes.received, 3);
    assert_eq!(routes.forwarded, 2);
    assert_eq!(routes.forwarded_bytes, 18);
}
