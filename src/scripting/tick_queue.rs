use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
    time::Instant,
};

use super::{InstructionBudget, StartedResource, scheduler};

#[derive(Default)]
pub(super) struct TickQueue {
    resources: BTreeMap<u64, Weak<StartedResource>>,
    deadlines: BTreeSet<(Instant, u64)>,
    requested: BTreeSet<u64>,
    hosts: BTreeSet<u64>,
    managed: BTreeSet<u64>,
    next_id: u64,
}

pub(super) struct Registration {
    queue: Weak<RefCell<TickQueue>>,
    id: u64,
    deadline: Cell<Option<Instant>>,
}

impl Registration {
    pub(super) fn schedule(&self, deadline: Option<Instant>) {
        let previous = self.deadline.replace(deadline);
        if previous == deadline {
            return;
        }
        if let Some(queue) = self.queue.upgrade() {
            let mut queue = queue.borrow_mut();
            if let Some(old) = previous {
                queue.deadlines.remove(&(old, self.id));
            }
            if let Some(new) = deadline {
                queue.deadlines.insert((new, self.id));
            }
        }
    }

    pub(super) fn request(&self) {
        if let Some(queue) = self.queue.upgrade() {
            queue.borrow_mut().requested.insert(self.id);
        }
    }
}

impl TickQueue {
    pub(super) fn attach(
        queue: &Rc<RefCell<Self>>,
        resource: &Rc<StartedResource>,
        epoch: &Rc<Cell<u64>>,
    ) {
        let id = {
            let mut queue = queue.borrow_mut();
            let id = queue.next_id;
            queue.next_id += 1;
            queue.resources.insert(id, Rc::downgrade(resource));
            let managed = resource.managed.borrow().is_some();
            if managed {
                queue.managed.insert(id);
            }
            if managed || resource.node.borrow().is_some() {
                queue.hosts.insert(id);
            }
            id
        };
        let registration = Rc::new(Registration {
            queue: Rc::downgrade(queue),
            id,
            deadline: Cell::new(None),
        });
        if let Some(lua) = &resource.lua {
            if let Some(budget) = lua.app_data_ref::<InstructionBudget>() {
                budget.attach(epoch);
            }
            scheduler::attach(lua, Rc::clone(&registration));
        }
        if resource.status.tick_requested.get() {
            registration.request();
        }
        resource.status.registration.replace(Some(registration));
    }

    pub(super) fn detach(&mut self, resource: &StartedResource) {
        if let Some(registration) = resource.status.registration.take() {
            let id = registration.id;
            self.resources.remove(&id);
            self.hosts.remove(&id);
            self.managed.remove(&id);
            self.requested.remove(&id);
            if let Some(deadline) = registration.deadline.get() {
                self.deadlines.remove(&(deadline, id));
            }
        }
    }

    fn get(&self, id: u64) -> Option<Rc<StartedResource>> {
        self.resources.get(&id)?.upgrade()
    }

    pub(super) fn managed(&self) -> impl Iterator<Item = Rc<StartedResource>> {
        self.managed.iter().filter_map(|&id| self.get(id))
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.deadlines
            .first()
            .map(|&(time, _)| time)
            .into_iter()
            .chain(
                self.managed()
                    .filter_map(|resource| resource.managed.borrow().as_ref()?.deadline()),
            )
            .chain(
                self.hosts
                    .iter()
                    .filter_map(|&id| self.get(id)?.node.borrow().as_ref()?.deadline()),
            )
            .min()
    }

    pub(super) fn has_requests(&self) -> bool {
        !self.requested.is_empty()
    }

    pub(super) fn take_requests(&mut self) -> Vec<Rc<StartedResource>> {
        std::mem::take(&mut self.requested)
            .into_iter()
            .filter_map(|id| self.get(id))
            .filter(|resource| resource.status.tick_requested.replace(false))
            .collect()
    }

    pub(super) fn ready(&self, now: Instant) -> Vec<Rc<StartedResource>> {
        let mut ids: Vec<_> = self
            .deadlines
            .range(..=(now, u64::MAX))
            .map(|&(_, id)| id)
            .chain(self.hosts.iter().copied())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().filter_map(|id| self.get(id)).collect()
    }
}
