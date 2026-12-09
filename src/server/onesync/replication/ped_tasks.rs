use super::{super::world::PedScriptTask, Bits};

pub(super) fn read(mut bits: Bits<'_>) -> Option<PedScriptTask> {
    let mut task = PedScriptTask::no_task();
    if bits.read(1)? != 0 {
        task.command = bits.read(32)? as i32;
        task.stage = bits.read(3)? as u8;
    }
    let specifics = bits.read(8)?;
    for (index, kind) in task.specific.iter_mut().enumerate() {
        if specifics & (1 << index) != 0 {
            *kind = bits.read(10)? as u16;
            bits.skip(12)?;
        }
    }
    Some(task)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_cleared_task_tree_from_truncation() {
        let task = read(Bits::new(&[0, 0])).unwrap();
        assert_eq!(task.command, 0x811e_343c_u32 as i32);
        assert_eq!(task.stage, 3);
        assert_eq!(task.specific, [531; 8]);
        assert!(read(Bits::new(&[0x80])).is_none());
        assert!(read(Bits::new(&[0x00, 0x80])).is_none());
    }
}
