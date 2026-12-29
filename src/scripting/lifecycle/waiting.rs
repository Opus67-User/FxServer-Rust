use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
    thread::{self, JoinHandle},
};

use super::{ResourceLifecycle, ScriptRuntime};
use crate::{
    config::ResourceCommand,
    contained_file,
    resources::ResourceDefinition,
    scripting::ResourceState,
    server::{CustomResources, Prepared},
};

#[derive(Default)]
pub(super) struct Commands {
    queue: VecDeque<(ResourceCommand, Vec<String>)>,
    packaging: Option<JoinHandle<BTreeMap<String, Prepared>>>,
}

impl Commands {
    pub(super) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Packages {
    ready: BTreeMap<String, Prepared>,
    changes: u64,
}

impl Packages {
    fn new(ready: BTreeMap<String, Prepared>) -> Self {
        Self {
            ready,
            changes: contained_file::changes(),
        }
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.changes == contained_file::changes() && self.ready.contains_key(name)
    }

    pub(super) fn take(&mut self, name: &str) -> Option<Prepared> {
        let prepared = self.ready.remove(name)?;
        (self.changes == contained_file::changes()).then_some(prepared)
    }
}

fn package(
    packages: &CustomResources,
    resources: Vec<(String, ResourceDefinition)>,
) -> BTreeMap<String, Prepared> {
    resources
        .into_iter()
        .filter_map(|(name, definition)| {
            let prepared = packages.prepare_stopped(&name, &definition)?.build().ok()?;
            Some((name, prepared))
        })
        .collect()
}

impl ScriptRuntime {
    pub(super) fn resource_command(&mut self, command: ResourceCommand, principals: Vec<String>) {
        if self.waiting.is_empty() && self.lifecycle.streaming(&command).is_empty() {
            self.run_resource_command(&command, principals);
        } else {
            self.waiting.queue.push_back((command, principals));
        }
    }

    pub(super) fn run_waiting_resource_command(&mut self) {
        if let Some(worker) = self.waiting.packaging.take_if(|w| w.is_finished()) {
            let ready = worker.join().unwrap_or_default();
            self.lifecycle.prepared.replace(Packages::new(ready));
        } else if self.waiting.packaging.is_some() {
            return;
        } else {
            self.split_waiting_category();
            let Some((command, _)) = self.waiting.queue.front() else {
                return;
            };
            let resources = self.lifecycle.streaming(command);
            if !resources.is_empty() {
                let packages = self.client_packages();
                let worker = thread::Builder::new()
                    .name("resource-packages".into())
                    .spawn(move || package(&packages, resources));
                if let Ok(worker) = worker {
                    self.waiting.packaging = Some(worker);
                    return;
                }
            }
        }
        if let Some((command, principals)) = self.waiting.queue.pop_front() {
            self.run_resource_command(&command, principals);
        }
        self.lifecycle.prepared.take();
    }

    fn split_waiting_category(&mut self) {
        let Some((command, _)) = self.waiting.queue.front() else {
            return;
        };
        let single = match command {
            ResourceCommand::Start(_) => ResourceCommand::Start,
            ResourceCommand::Ensure(_) => ResourceCommand::Ensure,
            ResourceCommand::Stop(_) => ResourceCommand::Stop,
            ResourceCommand::Restart(_) | ResourceCommand::Refresh => return,
        };
        let names = self.lifecycle.targets(command);
        if names.is_empty() {
            return;
        }
        if let Some((_, principals)) = self.waiting.queue.pop_front() {
            for name in names.into_iter().rev() {
                self.waiting
                    .queue
                    .push_front((single(name), principals.clone()));
            }
        }
    }

    fn run_resource_command(&self, command: &ResourceCommand, principals: Vec<String>) {
        let result = self
            .registry
            .admin
            .run_as(principals, || self.lifecycle.command(command));
        if let Err(error) = result {
            crate::console::error!("{error:#}");
        }
    }
}

impl ResourceLifecycle {
    fn targets(&self, command: &ResourceCommand) -> Vec<String> {
        match command {
            ResourceCommand::Refresh => Vec::new(),
            ResourceCommand::Start(name)
            | ResourceCommand::Ensure(name)
            | ResourceCommand::Stop(name)
                if name.starts_with('[') && name.ends_with(']') =>
            {
                self.category(name)
                    .iter()
                    .map(|name| name.to_string())
                    .collect()
            }
            ResourceCommand::Start(name)
            | ResourceCommand::Ensure(name)
            | ResourceCommand::Stop(name)
            | ResourceCommand::Restart(name) => vec![name.clone()],
        }
    }

    fn streaming(&self, command: &ResourceCommand) -> Vec<(String, ResourceDefinition)> {
        if !self.local_game || !self.configured.get() || matches!(command, ResourceCommand::Stop(_))
        {
            return Vec::new();
        }
        let restarts = !matches!(command, ResourceCommand::Start(_));
        let mut found = Vec::new();
        let mut seen = BTreeSet::new();
        let mut names: Vec<_> = self
            .targets(command)
            .into_iter()
            .map(|name| (name, restarts))
            .collect();
        while let Some((requested, restarts)) = names.pop() {
            let Some((name, resource)) = self.registry.find(&requested) else {
                continue;
            };
            if !seen.insert(Rc::clone(&name))
                || (!restarts && resource.status.state.get() != ResourceState::Stopped)
            {
                continue;
            }
            let definition = &resource.definition;
            names.extend(
                definition
                    .metadata
                    .dependencies()
                    .filter(|entry| !entry.starts_with(b"/"))
                    .filter_map(|entry| Some((std::str::from_utf8(entry).ok()?.to_owned(), false))),
            );
            if definition.metadata.entries(b"server_only").is_empty()
                && definition.root.join("stream").is_dir()
                && !definition.root.join(".fxap").exists()
            {
                found.push((name.to_string(), definition.as_ref().clone()));
            }
        }
        found
    }
}
