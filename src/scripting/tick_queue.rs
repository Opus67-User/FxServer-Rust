use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    rc::{Rc, Weak},
    time::Instant,
};

use super::{StartedResource, scheduler};

#[derive(Default)]
pub(super) struct TickQueue {
    resources: BTreeMap<u64, Weak<StartedResource>>,
    deadlines: BTreeSet<(Instant, u64)>,
    requested: BTreeSet<u64>,
    hosts: BTreeSet<u64>,
    host_deadline: Rc<HostDeadline>,
    next_id: u64,
}

#[derive(Default)]
pub(super) struct HostDeadline(Cell<Option<Option<Instant>>>);

impl HostDeadline {
    pub(super) fn get_or_compute(
        &self,
        compute: impl FnOnce() -> Option<Instant>,
    ) -> Option<Instant> {
        self.0.get().unwrap_or_else(|| {
            let deadline = compute();
            self.0.set(Some(deadline));
            deadline
        })
    }

    pub(super) fn invalidate(&self) {
        self.0.set(None);
    }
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

    pub(super) fn lua_ready(&self, now: Instant) -> bool {
        self.deadline.get().is_some_and(|deadline| deadline <= now)
    }

    pub(super) fn request(&self) {
        if let Some(queue) = self.queue.upgrade() {
            queue.borrow_mut().requested.insert(self.id);
        }
    }
}

impl TickQueue {
    pub(super) fn attach(queue: &Rc<RefCell<Self>>, resource: &Rc<StartedResource>) {
        let id = {
            let mut queue = queue.borrow_mut();
            let id = queue.next_id;
            queue.next_id += 1;
            queue.resources.insert(id, Rc::downgrade(resource));
            if let Some(host) = resource.node.borrow().as_ref() {
                host.attach(&queue.host_deadline);
                queue.hosts.insert(id);
            }
            queue.host_deadline.invalidate();
            id
        };
        let registration = Rc::new(Registration {
            queue: Rc::downgrade(queue),
            id,
            deadline: Cell::new(None),
        });
        if let Some(lua) = &resource.lua {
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
            self.host_deadline.invalidate();
            self.requested.remove(&id);
            if let Some(deadline) = registration.deadline.get() {
                self.deadlines.remove(&(deadline, id));
            }
        }
    }

    fn get(&self, id: u64) -> Option<Rc<StartedResource>> {
        self.resources.get(&id)?.upgrade()
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        let lua = self.deadlines.first().map(|&(time, _)| time);
        if self.hosts.is_empty() {
            return lua;
        }
        let host = self.host_deadline.get_or_compute(|| {
            self.hosts
                .iter()
                .filter_map(|&id| self.get(id))
                .filter_map(|resource| {
                    let node = resource.node.borrow();
                    node.as_ref().and_then(super::node::Host::deadline)
                })
                .min()
        });
        lua.into_iter().chain(host).min()
    }

    pub(super) fn has_hosts(&self) -> bool {
        !self.hosts.is_empty()
    }

    pub(super) fn awake_hosts(&self) -> Vec<Rc<StartedResource>> {
        self.hosts
            .iter()
            .filter_map(|&id| self.get(id))
            .filter(|resource| {
                resource
                    .node
                    .borrow()
                    .as_ref()
                    .is_some_and(super::node::Host::awake)
            })
            .collect()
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

    pub(super) fn next_id(&self) -> u64 {
        self.next_id
    }

    pub(super) fn ready(&self, now: Instant, newest: u64) -> Vec<Rc<StartedResource>> {
        let mut ids: Vec<_> = self
            .deadlines
            .range(..=(now, u64::MAX))
            .map(|&(_, id)| id)
            .chain(self.hosts.iter().copied())
            .filter(|&id| id < newest)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().filter_map(|id| self.get(id)).collect()
    }
}
