const IMPACT_EVENT: &[u8] = b"rustPistol:impact\0";
pub(in crate::server) const RENDER_EVENT: &[u8] = b"rustPistol:render\0";
pub(in crate::server) const SERVER_EVENT: &str = "msgServerEvent";

pub(super) fn impact(body: &[u8], [ped_x, ped_y]: [f32; 2]) -> Option<[f32; 3]> {
    let (length, rest) = body.split_first_chunk::<2>()?;
    let (name, args) = rest.split_at_checked(u16::from_le_bytes(*length).into())?;
    if name != IMPACT_EVENT || args.len() > 32 {
        return None;
    }
    let [x, y, z]: [f32; 3] = rmp_serde::from_slice(args).ok()?;
    let dx = x - ped_x;
    let dy = y - ped_y;
    (z.abs() <= 8192.0 && dx * dx + dy * dy <= 150.0 * 150.0).then_some([x, y, z])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(coords: [f64; 3]) -> Vec<u8> {
        let mut bytes = (IMPACT_EVENT.len() as u16).to_le_bytes().to_vec();
        bytes.extend_from_slice(IMPACT_EVENT);
        bytes.extend(rmp_serde::to_vec(&coords).unwrap());
        bytes
    }

    #[test]
    fn relays_a_finite_impact_near_the_authenticated_player() {
        let position = [-1337.0, -3044.0];
        let bytes = event([-1337.125, -3039.25, 13.875]);
        assert_eq!(
            impact(&bytes, position),
            Some([-1337.125, -3039.25, 13.875])
        );
        assert!(impact(&event([0.0, 0.0, 0.0]), position).is_none());
        assert!(impact(&event([-1337.0, -3044.0, f64::NAN]), position).is_none());
        assert!(impact(&bytes[..1], position).is_none());
    }
}
