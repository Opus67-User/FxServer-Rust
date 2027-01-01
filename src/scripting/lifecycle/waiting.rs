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
    scripting::{
        ResourceState, ScriptResource, StartupScripts,
        node::{self, Boot},
        shared_scripts,
    },
    server::{ChangedStreams, CustomResources, Prepared},
};

type Changed = Vec<(String, Option<ChangedStreams>)>;

#[derive(Default)]
pub(super) struct Commands {
    queue: VecDeque<(ResourceCommand, Vec<String>)>,
    preparing: bool,
    packaging: Option<JoinHandle<BTreeMap<String, Prepared>>>,
    changed: Option<JoinHandle<Changed>>,
}

impl Commands {
    pub(super) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub(super) fn holds_console(&self) -> bool {
        !self.is_empty() && self.packaging.is_none()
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
        let starting = || self.lifecycle.starting(&command);
        if self.waiting.is_empty()
            && !starting().iter().any(|(_, resource)| {
                self.lifecycle.streams(resource) || self.lifecycle.runs_node(resource)
            })
        {
            self.run_resource_command(&command, principals);
        } else {
            self.waiting.queue.push_back((command, principals));
        }
    }

    pub(super) fn run_waiting_resource_command(&mut self) {
        if !self.waiting.preparing {
            self.split_waiting_category();
            let Some((command, _)) = self.waiting.queue.front() else {
                return;
            };
            let starting = self.lifecycle.starting(command);
            self.lifecycle.boot_nodes(&starting, true);
            let resources: Vec<_> = starting
                .into_iter()
                .filter(|(_, resource)| self.lifecycle.streams(resource))
                .map(|(name, resource)| (name.to_string(), resource.definition.as_ref().clone()))
                .collect();
            if !resources.is_empty() {
                let packages = self.client_packages();
                self.waiting.packaging = thread::Builder::new()
                    .name("resource-packages".into())
                    .spawn(move || package(&packages, resources))
                    .ok();
            }
            self.waiting.preparing = true;
        }
        let packaging = self.waiting.packaging.as_ref();
        if packaging.is_some_and(|worker| !worker.is_finished()) || !self.lifecycle.nodes_booted() {
            return;
        }
        if let Some(worker) = self.waiting.packaging.take() {
            let ready = worker.join().unwrap_or_default();
            self.lifecycle.prepared.replace(Packages::new(ready));
        }
        self.waiting.preparing = false;
        if let Some((command, principals)) = self.waiting.queue.pop_front() {
            self.run_resource_command(&command, principals);
        }
        self.lifecycle.prepared.take();
        self.lifecycle.booted_nodes.take();
    }

    pub(super) fn read_changed_streams(&mut self) {
        if let Some(worker) = self.waiting.changed.take_if(|w| w.is_finished()) {
            let mut packages = self.registry.client_packages.borrow_mut();
            for (name, streams) in worker.join().unwrap_or_default() {
                if streams.is_some_and(|streams| packages.replace_streams(&name, streams)) {
                    crate::console::info!(
                        "Players who join from now on get the changed stream files of {name}."
                    );
                } else {
                    crate::console::error!(
                        "The changed stream files of {name} need a restart of the resource: restart {name}"
                    );
                }
            }
        }
        if self.waiting.changed.is_some() {
            return;
        }
        let resources: Vec<_> = self
            .registry
            .client_packages
            .borrow()
            .take_changed()
            .into_iter()
            .filter_map(|name| {
                let resource = self.registry.exact(&name)?;
                Some((name, resource.definition.as_ref().clone()))
            })
            .collect();
        if !resources.is_empty() {
            let packages = self.client_packages();
            let read = move |(name, definition): (String, ResourceDefinition)| {
                let streams = packages.read_changed(&name, &definition).ok();
                (name, streams)
            };
            self.waiting.changed = thread::Builder::new()
                .name("changed-streams".into())
                .spawn(move || resources.into_iter().map(read).collect())
                .ok();
        }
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

    fn streams(&self, resource: &ScriptResource) -> bool {
        let definition = &resource.definition;
        self.local_game
            && definition.metadata.entries(b"server_only").is_empty()
            && definition.root.join("stream").is_dir()
            && !definition.root.join(".fxap").exists()
    }

    pub(super) fn read_stopped_streams(&self) {
        let resources: Vec<_> = self
            .registry
            .registry
            .borrow()
            .entries
            .iter()
            .filter(|(_, resource)| {
                resource.status.state.get() == ResourceState::Stopped && self.streams(resource)
            })
            .map(|(name, resource)| (name.to_string(), resource.definition.as_ref().clone()))
            .collect();
        if !resources.is_empty() {
            let packages = self.registry.client_packages.borrow();
            packages.read_ahead(resources);
        }
    }

    fn runs_node(&self, resource: &ScriptResource) -> bool {
        let definition = &resource.definition;
        self.node_executable.is_some()
            && definition
                .metadata
                .scripts()
                .any(|script| script.ends_with(b".js"))
            && !definition.root.join(".fxap").exists()
    }

    fn boot_nodes(&self, starting: &[(Rc<str>, Rc<ScriptResource>)], ahead: bool) {
        let mut booted = self.booted_nodes.borrow_mut();
        for (name, resource) in starting {
            let mut scripts = StartupScripts::new(&resource.definition);
            if self.runs_node(resource)
                && let Ok(Some(boot)) = self.boot_node(name, &mut scripts, None, ahead)
            {
                booted.insert(name.to_string(), boot);
            }
        }
    }

    fn nodes_booted(&self) -> bool {
        self.booted_nodes
            .borrow_mut()
            .values_mut()
            .all(Boot::finished)
    }

    pub(super) fn prepare_startup<'a>(&self, names: impl IntoIterator<Item = &'a String>) {
        let mut seen = BTreeSet::new();
        let mut resources = Vec::new();
        for name in names {
            let mut starting = self.with_dependencies(&ResourceCommand::Start(name.clone()));
            starting.retain(|(name, _)| seen.insert(Rc::clone(name)));
            resources.append(&mut starting);
        }
        let streams = resources
            .iter()
            .filter(|(_, resource)| self.streams(resource))
            .map(|(_, resource)| resource.definition.root.clone())
            .collect();
        self.registry
            .client_packages
            .borrow_mut()
            .begin_startup(streams);
        let scripts = resources
            .iter()
            .filter(|(_, resource)| !resource.definition.root.join(".fxap").exists())
            .map(|(name, resource)| shared_scripts::Upcoming {
                name: name.to_string(),
                root: resource.definition.root.clone(),
                scripts: resource
                    .definition
                    .metadata
                    .scripts()
                    .filter_map(|script| std::str::from_utf8(script).ok())
                    .filter(|script| !script.starts_with('@') && !node::javascript(script))
                    .map(str::to_owned)
                    .collect(),
            })
            .filter(|resource| !resource.scripts.is_empty())
            .collect();
        shared_scripts::compile_ahead(scripts);
        let nodes = resources.iter().filter(|(name, resource)| {
            let permissions = self.registry.node_permissions(name);
            self.runs_node(resource) && !permissions.worker && !permissions.child_process
        });
        let several = self.several_nodes.get() || nodes.count() > 1;
        self.several_nodes.set(several);
        self.boot_nodes(&resources, false);
    }

    fn starting(&self, command: &ResourceCommand) -> Vec<(Rc<str>, Rc<ScriptResource>)> {
        if !self.configured.get() || matches!(command, ResourceCommand::Stop(_)) {
            return Vec::new();
        }
        self.with_dependencies(command)
    }

    fn with_dependencies(&self, command: &ResourceCommand) -> Vec<(Rc<str>, Rc<ScriptResource>)> {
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
            found.push((name, resource));
        }
        found
    }
}
