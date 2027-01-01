use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use anyhow::Result;

use super::{Face, Ray, locked, mesh::Mesh, tree::LANES};

pub(super) struct Pages<S> {
    pub(super) slots: Vec<OnceLock<Box<Page>>>,
    pub(super) loader: Mutex<Loader<S>>,
    pub(super) capacity: usize,
    pub(super) limit: usize,
}

pub(super) struct Loader<S> {
    pub(super) source: S,
    pub(super) loaded: Vec<usize>,
    pub(super) packs: usize,
    hand: usize,
}

pub(super) struct Page {
    used: AtomicBool,
    mesh: Mesh,
}

impl<S> Pages<S> {
    pub(super) fn new(source: S, count: usize, capacity: usize, limit: usize) -> Self {
        Self {
            slots: (0..count).map(|_| OnceLock::new()).collect(),
            loader: Mutex::new(Loader {
                source,
                loaded: Vec::new(),
                packs: 0,
                hand: 0,
            }),
            capacity: capacity / LANES,
            limit: limit / LANES,
        }
    }

    pub(super) fn blocker(
        &self,
        key: usize,
        ray: Ray,
        read: impl FnOnce(&mut S) -> Result<Mesh>,
    ) -> Result<Option<Face>> {
        if let Some(page) = self.slots[key].get() {
            return Ok(page.blocker(ray));
        }
        self.load(key, ray, read)
    }

    #[cold]
    #[inline(never)]
    fn load(
        &self,
        key: usize,
        ray: Ray,
        read: impl FnOnce(&mut S) -> Result<Mesh>,
    ) -> Result<Option<Face>> {
        let mut loader = locked(&self.loader);
        if let Some(page) = self.slots[key].get() {
            return Ok(page.blocker(ray));
        }
        let page = Page {
            used: AtomicBool::new(true),
            mesh: read(&mut loader.source)?,
        };
        let (found, packs) = (page.blocker(ray), page.mesh.packs());
        if loader.packs < self.limit && self.slots[key].set(Box::new(page)).is_ok() {
            loader.loaded.push(key);
            loader.packs += packs;
        }
        Ok(found)
    }

    pub(super) fn trim(&mut self) {
        while self.trim_one() {}
    }

    pub(super) fn trim_one(&mut self) -> bool {
        let loader = self
            .loader
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        if loader.packs <= self.capacity {
            return false;
        }
        loader.hand %= loader.loaded.len();
        let slot = &mut self.slots[loader.loaded[loader.hand]];
        if slot
            .get_mut()
            .is_some_and(|page| std::mem::take(page.used.get_mut()))
        {
            loader.hand += 1;
        } else {
            loader.packs -= slot.take().map_or(0, |page| page.mesh.packs());
            loader.loaded.swap_remove(loader.hand);
        }
        true
    }

    pub(super) fn clear(&mut self) {
        let loader = self
            .loader
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        for key in std::mem::take(&mut loader.loaded) {
            self.slots[key].take();
        }
        loader.packs = 0;
    }
}

impl Page {
    fn blocker(&self, ray: Ray) -> Option<Face> {
        if !self.used.load(Ordering::Relaxed) {
            self.used.store(true, Ordering::Relaxed);
        }
        self.mesh.blocker(ray)
    }
}
