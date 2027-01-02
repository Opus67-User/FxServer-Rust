use super::{
    looks::{append, finish},
    *,
};
use crate::server::onesync::world::{DecoyAnim, DecoyPose};

const ANIMATION: usize = 134;
const SCENARIO: usize = 118;
const HANDS_UP: usize = 0;
const COWER: usize = 126;
const COWERING: usize = 106;
const JUMP: usize = 422;
const GUN: usize = 290;
const AIM: usize = 4;
const RELOAD: usize = 298;
const NORMAL: usize = 3;
const CONTROLLED: usize = 4;
const SHOT_STEPS: u64 = 2;
const AIM_LENGTH: f32 = 203.0;
const CLIP: u64 = 12;
const LONGEST_BLEND: f32 = 16.0;
const KINEMATIC: u32 = 1 << 10;
const KINEMATIC_EXTRAS: u32 = 1 << 12 | 1 << 19;

const HANDS_UP_DATA: &str = "00000000101110101100000000000000000000000000000000001";
const COWER_DATA: [&str; 2] = [
    "001000010111010010000000000000000000000000011100111",
    "001011100111111111111111111111111111111111111",
];
const JUMP_DATA: &str = "00100000000000000000000000000000001000000000000000000000000000000000000000011000101000110011100000000000000000000000000000000000001111100000000000000000000000000000000000000000000000000000000000000000000000000";
const GUN_DATA: &str = "01101000000000000000";
const AIM_DATA: &str = "0001111111110000000000000000";
const RELOAD_DATA: &str = "00000000000000000000000000000000000000000000000000000000000000000000001";
const SCENARIO_DATA: &str =
    "11111111111111111111111111111111100000000000000000000101010000000000000000101000000000000001";

pub(super) struct Posture {
    pub(super) tasks: NodeData,
    pub(super) data: Vec<NodeData>,
    pub(super) strafing: bool,
}

fn write_text(output: &mut BitOutput, text: &str) {
    for bit in text.bytes() {
        output.write(1, usize::from(bit == b'1'));
    }
}

fn data(write: impl FnOnce(&mut BitOutput)) -> NodeData {
    let mut body = BitOutput::default();
    write(&mut body);
    let mut output = BitOutput::default();
    output.write(10, body.offset);
    append(&mut output, &finish(body));
    finish(output)
}

fn text(text: &str) -> NodeData {
    data(|output| write_text(output, text))
}

fn tasks(script: Option<u32>, kinds: &[usize], priority: usize, sequence: usize) -> NodeData {
    let mut output = BitOutput::default();
    output.write(1, usize::from(script.is_some()));
    if let Some(script) = script {
        output.write(32, script as usize);
        output.write(3, 1);
    }
    output.write(8, (1 << kinds.len()) - 1);
    for (depth, kind) in kinds.iter().enumerate() {
        for (width, value) in [
            (10, *kind),
            (1, 1),
            (3, priority),
            (3, depth),
            (5, sequence % 32),
        ] {
            output.write(width, value);
        }
    }
    finish(output)
}

fn write_blend(output: &mut BitOutput, delta: f32) {
    let delta = delta.abs();
    if delta == 8.0 || delta == 0.0 {
        output.write(1, 1);
    } else {
        output.write(1, 0);
        let part = (1.0 / delta).min(LONGEST_BLEND) / LONGEST_BLEND;
        output.write(11, (part * 2047.0) as usize);
    }
}

fn animation(anim: &DecoyAnim) -> NodeData {
    data(|output| {
        output.write(4, 0b0101);
        output.write(32, anim.dictionary as usize);
        output.write(32, anim.clip as usize);
        write_blend(output, anim.blend_in);
        write_blend(output, anim.blend_out);
        let extras = if anim.flags & KINEMATIC != 0 {
            KINEMATIC_EXTRAS
        } else {
            0
        };
        output.write(31, (anim.flags | extras) as usize);
        output.write(1, 0);
        output.write(32, anim.bones() as usize);
        output.write(14, 0);
        output.write(1, usize::from(anim.start > 0.0));
        output.write(5, 0);
        if anim.start > 0.0 {
            output.write(8, (anim.start.min(1.0) * 255.0) as usize);
        }
    })
}

fn gun(shot: Option<(u64, bool)>) -> Vec<NodeData> {
    let aim = match shot {
        None => text(AIM_DATA),
        Some((shot, pulled)) => data(|output| {
            output.write(3, 1);
            output.write(9, (CLIP - 1 - shot % CLIP) as usize);
            output.write(12, (shot % 256) as usize);
            output.write(4, 8 * usize::from(pulled));
        }),
    };
    vec![text(GUN_DATA), aim]
}

impl Posture {
    pub(super) fn jump(sequence: usize) -> Self {
        Self {
            tasks: tasks(Some(0x2441_5046), &[JUMP], NORMAL, sequence),
            data: vec![text(JUMP_DATA)],
            strafing: false,
        }
    }

    pub(super) fn at(pose: &DecoyPose, step: u64, sequence: usize) -> Self {
        let posture = |script, kinds: &[usize], data| Self {
            tasks: tasks(Some(script), kinds, NORMAL, sequence),
            data,
            strafing: false,
        };
        let armed = |shot| Self {
            tasks: tasks(None, &[GUN, AIM], CONTROLLED, sequence),
            data: gun(shot),
            strafing: true,
        };
        match pose {
            DecoyPose::HandsUp => posture(0xda8c_4984, &[HANDS_UP], vec![text(HANDS_UP_DATA)]),
            DecoyPose::Cower => posture(
                0x1c43_f4cf,
                &[COWER, COWERING],
                COWER_DATA.map(text).to_vec(),
            ),
            DecoyPose::Reload => posture(0xbcdd_1291, &[RELOAD], vec![text(RELOAD_DATA)]),
            DecoyPose::Scenario(index) => posture(
                0x3b3a_458f,
                &[SCENARIO],
                vec![data(|output| {
                    output.write(4, 0b0011);
                    output.write(8, usize::from(*index));
                    write_text(output, SCENARIO_DATA);
                })],
            ),
            DecoyPose::Anim(anim) => posture(0xf846_5c7e, &[ANIMATION], vec![animation(anim)]),
            DecoyPose::Aim(_) => armed(None),
            DecoyPose::Shoot(_) => {
                armed(Some((step / SHOT_STEPS, step.is_multiple_of(SHOT_STEPS))))
            }
        }
    }
}

pub(super) fn aiming_view(pitch: f32, yaw: f32) -> NodeData {
    let mut output = BitOutput::default();
    output.write(3, 0);
    for angle in [pitch + FRAC_PI_2, yaw] {
        let value = (angle / TAU * 511.0).round() as i32;
        output.write(1, usize::from(value < 0));
        output.write(9, value.unsigned_abs().min(511) as usize);
    }
    output.write(4, 0b1100);
    let (rise, flat) = pitch.sin_cos();
    let (sin, cos) = yaw.sin_cos();
    for part in [-sin * flat, cos * flat, rise] {
        output.write(1, usize::from(part > 0.0));
        output.write(8, (part.abs() * AIM_LENGTH) as usize);
    }
    output.write(4, 1);
    finish(output)
}

pub(super) fn strafing_motion() -> NodeData {
    let mut output = BitOutput::default();
    for (width, value) in [(32, 0), (1, 0), (3, 0), (5, 13), (32, 0), (3, 1), (8, 0)] {
        output.write(width, value);
    }
    finish(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aiming_matches_what_the_game_sends() {
        let parts = |bits: &str| {
            [4, 13, 22].map(|start| {
                let size = i32::from_str_radix(&bits[start + 1..start + 9], 2).unwrap();
                if &bits[start..=start] == "1" {
                    size
                } else {
                    -size
                }
            })
        };
        for (pitch, yaw, recorded) in [
            (0.0, 90.0, "11000110010110000000000000000000001"),
            (0.0, -180.0, "11000000000000110010110000000000001"),
            (0.0, -30.0, "11001011001101101100000000000000001"),
            (10.0, 0.0, "11000000000001110010001001000110001"),
            (-20.0, 90.0, "11000101111110000000000010001010001"),
        ] {
            let view = aiming_view(f32::to_radians(pitch), f32::to_radians(yaw));
            let mut bits = view.reader();
            bits.skip(23).unwrap();
            let written: String = (23..view.len)
                .map(|_| bits.read(1).unwrap().to_string())
                .collect();
            assert_eq!(written.len(), recorded.len());
            assert_eq!(written[..4], recorded[..4]);
            assert_eq!(written[31..], recorded[31..]);
            for (a, b) in parts(&written).into_iter().zip(parts(recorded)) {
                assert!((a - b).abs() <= 2, "{written} {recorded}");
            }
        }
    }
}
