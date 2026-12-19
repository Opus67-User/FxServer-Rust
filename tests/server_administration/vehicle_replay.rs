use super::*;

#[derive(Debug)]
pub(super) struct Replay {
    id: u64,
    phase: u8,
    visible: [Option<(u64, u64)>; 2],
    second_owner: Option<u64>,
    removals: usize,
    last_remove: Option<Instant>,
}

fn vehicle(id: u64, generation: u64, sector: u64, create: bool) -> Vec<(usize, u64)> {
    let mut fields = if create {
        vec![
            (3, 1),
            (16, generation),
            (16, id),
            (32, 0),
            (4, 0),
            (12, 18),
            (16, 5),
            (5, 25),
            (16, 5),
            (5, 25),
            (1, 0),
        ]
    } else {
        vec![(3, 2), (16, generation), (16, id), (12, 13), (3, 5)]
    };
    fields.extend([
        (1, 1),
        (16, 26),
        (10, sector),
        (10, 412),
        (6, 25),
        (1, 1),
        (16, 36),
        (12, 100),
        (12, 200),
        (12, 900),
        (5, 0),
    ]);
    fields
}

impl Replay {
    pub(super) fn new(id: u64) -> Self {
        Self {
            id,
            phase: 0,
            visible: [None; 2],
            second_owner: None,
            removals: 0,
            last_remove: None,
        }
    }

    pub(super) fn advance(
        &mut self,
        owner: &mut LoadPeer,
        recipient: Option<&mut LoadPeer>,
    ) -> Result<()> {
        let id = self.id;
        let original = u64::from(owner.id);
        let target = recipient.as_ref().map(|peer| u64::from(peer.id));
        let takeover = |peer| vec![(3, 4), (16, peer), (16, id + 1)];
        let sender = if matches!(self.phase, 6 | 8) {
            recipient.context("missing transfer recipient")?
        } else {
            owner
        };
        let mut send = |frame, records: Vec<(usize, u64)>| {
            let mut fields = vec![(3, 6), (32, frame)];
            fields.extend(records);
            route(sender, Route::Create, fields)
        };
        let remove = vec![(3, 3), (16, id), (16, 14)];
        match self.phase {
            0 => send(10, vehicle(id, 14, 412, true))?,
            1 if self.visible[0] == Some((14, 412)) => {
                send(15, vec![(3, 3), (16, id + 1), (16, 13)])?;
                send(14, vehicle(id + 1, 13, 414, true))?;
                send(15, vehicle(id + 1, 13, 414, true))?;
                send(15, vehicle(id + 1, 14, 412, true))?;
                send(12, vehicle(id, 14, 413, false))?;
                send(11, vehicle(id, 14, 412, false))?;
                send(11, remove)?;
            }
            2 if self.visible == [Some((14, 413)), Some((14, 412))] => {
                send(13, remove)?;
                send(10, vehicle(id, 14, 412, true))?;
            }
            3 if self.removals >= 2
                && self.last_remove.unwrap().elapsed() >= Duration::from_secs(1) =>
            {
                send(14, vehicle(id, 15, 414, true))?;
                send(13, remove)?;
                send(10, vehicle(id, 14, 412, true))?;
            }
            4 if self.visible[0] == Some((15, 414)) => {
                send(16, vehicle(id, 15, 413, false))?;
                send(17, remove)?;
            }
            5 if self.visible[0] == Some((15, 413)) && self.second_owner == Some(original) => {
                let Some(target) = target else {
                    self.phase = 11;
                    return Ok(());
                };
                send(18, takeover(target))?;
            }
            6 if self.second_owner == target => {
                send(19, vehicle(id + 1, 14, 413, false))?;
            }
            7 if self.visible[1] == Some((14, 413)) => {
                let mut delayed = vehicle(id + 1, 14, 412, false);
                delayed.extend(vehicle(id, 15, 414, false));
                send(19, delayed)?;
            }
            8 if self.visible[0] == Some((15, 414)) => {
                ensure!(
                    self.second_owner == target && self.visible[1] == Some((14, 413)),
                    "a delayed position from the previous owner replaced the new driver's update"
                );
                send(20, takeover(original))?;
            }
            9 if self.second_owner == Some(original) => {
                send(18, takeover(target.unwrap()))?;
                let mut updates = vehicle(id + 1, 14, 414, false);
                updates.extend(vehicle(id, 15, 413, false));
                send(21, updates)?;
            }
            10 if self.second_owner == Some(original) && self.visible[1] == Some((14, 414)) => {
                send(22, vehicle(id + 1, 14, 412, false))?;
            }
            _ => return Ok(()),
        }
        send(0, Vec::new())?;
        self.phase += 1;
        Ok(())
    }

    pub(super) fn observe(
        &mut self,
        id: u64,
        owner: u64,
        generation: u64,
        create: bool,
        read: &mut impl FnMut(usize) -> u64,
    ) -> Result<bool> {
        if !(self.id..=self.id + 1).contains(&id) {
            return Ok(false);
        }
        if id == self.id + 1 {
            ensure!(generation == 14, "removed generation admitted");
            self.second_owner = Some(owner);
        }
        let slot = &mut self.visible[(id - self.id) as usize];
        if create {
            ensure!(read(5) == 25 && read(5) == 25);
            ensure!(read(3) == 7 && read(10) == 0);
            ensure!(
                self.removals == 0 || id != self.id || generation == 15,
                "old vehicle revived"
            );
        } else {
            ensure!(
                slot.is_some_and(|(g, _)| g == generation),
                "unexpected update {generation}"
            );
            ensure!(read(4) == 15 && read(4) == 0 && read(1) == 1 && read(10) == 0 && read(1) == 1);
        }
        ensure!(read(1) == 1);
        let sector = read(10);
        ensure!(read(10) == 412 && read(6) == 25 && read(1) == 1);
        ensure!(read(12) == 100 && read(12) == 200 && read(12) == 900);
        *slot = Some((generation, sector));
        Ok(true)
    }

    pub(super) fn remove(&mut self, id: u64, generation: u64, culled: bool) -> Result<bool> {
        if !(self.id..=self.id + 1).contains(&id) {
            return Ok(true);
        }
        ensure!(
            !culled && id == self.id && generation == 14 && self.phase == 3,
            "unexpected removal {self:?}"
        );
        if self.removals == 0 {
            ensure!(self.visible[0].take() == Some((14, 413)));
        }
        self.removals += 1;
        self.last_remove = Some(Instant::now());
        Ok(self.removals != 1)
    }

    pub(super) fn verify(&self, original: u16) -> Result<()> {
        println!("VEHICLES {self:?}");
        ensure!(
            self.phase == 11
                && self.second_owner == Some(u64::from(original))
                && self.removals == 2
                && self.visible == [Some((15, 413)), Some((14, 412))],
            "vehicle replay incomplete"
        );
        Ok(())
    }
}
