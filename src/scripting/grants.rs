use std::collections::BTreeMap;

use super::{CHILD_PROCESS_PERMISSION, CSHARP_PERMISSION, WORKER_PERMISSION, node};

#[derive(Default)]
pub(super) struct Grants {
    write: BTreeMap<String, Vec<String>>,
    node: BTreeMap<String, node::Permissions>,
}

impl Grants {
    pub(super) fn new(write: BTreeMap<String, Vec<String>>) -> Self {
        Self {
            write,
            node: BTreeMap::new(),
        }
    }

    pub(super) fn add(&mut self, command: &str, arguments: &[&str]) {
        match (command, arguments) {
            ("add_filesystem_permission", [caller, "write", target]) => {
                let targets = self.write.entry((*caller).into()).or_default();
                if !targets.iter().any(|name| name == target) {
                    targets.push((*target).into());
                }
            }
            ("add_filesystem_permission", [caller, "read", target]) => {
                if let Some(targets) = self.write.get_mut(*caller) {
                    targets.retain(|name| name != target);
                }
            }
            (CSHARP_PERMISSION, [resource]) => self.node_mut(resource).csharp = true,
            (WORKER_PERMISSION, [resource]) => self.node_mut(resource).worker = true,
            (CHILD_PROCESS_PERMISSION, [resource]) => self.node_mut(resource).child_process = true,
            _ => {}
        }
    }

    fn node_mut(&mut self, resource: &str) -> &mut node::Permissions {
        self.node.entry(resource.into()).or_default()
    }

    pub(super) fn node(&self, resource: &str) -> node::Permissions {
        self.node.get(resource).copied().unwrap_or_default()
    }

    pub(super) fn can_write(&self, caller: &str, target: &str) -> bool {
        target == caller
            || self
                .write
                .get(caller)
                .is_some_and(|targets| targets.iter().any(|name| name == target))
    }
}
