use std::collections::{BTreeMap, BTreeSet};

pub(super) const EVERYONE: &str = "builtin.everyone";
pub(super) const CONSOLE: &str = "system.console";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Access {
    Allow,
    Deny,
}

impl Access {
    pub(super) fn parse(text: &str) -> Option<Self> {
        match text {
            "allow" => Some(Self::Allow),
            "deny" => Some(Self::Deny),
            _ => None,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Allow => "ALLOW",
            Self::Deny => "DENY",
        }
    }
}

#[derive(Default)]
pub(super) struct Acl {
    entries: BTreeMap<String, BTreeMap<String, BTreeSet<Access>>>,
    parents: BTreeMap<String, BTreeSet<String>>,
}

impl Acl {
    pub(super) fn entry(&mut self, principal: &str, object: &str, access: Access, add: bool) {
        let principal = principal.to_ascii_lowercase();
        let object = object.to_ascii_lowercase();
        if add {
            self.entries
                .entry(principal)
                .or_default()
                .entry(object)
                .or_default()
                .insert(access);
        } else if let Some(objects) = self.entries.get_mut(&principal) {
            if let Some(grants) = objects.get_mut(&object) {
                grants.remove(&access);
                if grants.is_empty() {
                    objects.remove(&object);
                }
            }
            if objects.is_empty() {
                self.entries.remove(&principal);
            }
        }
    }

    pub(super) fn inherit(&mut self, child: &str, parent: &str, add: bool) {
        let child = child.to_ascii_lowercase();
        let parent = parent.to_ascii_lowercase();
        if add {
            self.parents.entry(child).or_default().insert(parent);
        } else if let Some(parents) = self.parents.get_mut(&child) {
            parents.remove(&parent);
            if parents.is_empty() {
                self.parents.remove(&child);
            }
        }
    }

    pub(super) fn allowed(&self, principal: &str, object: &str) -> bool {
        self.access(principal, object) == Some(Access::Allow)
    }

    pub(super) fn access(&self, principal: &str, object: &str) -> Option<Access> {
        let principal = principal.to_ascii_lowercase();
        let object = object.to_ascii_lowercase();
        let mut allowed = false;
        let mut seen = BTreeSet::new();
        let mut pending = vec![principal.as_str(), EVERYONE];
        while let Some(principal) = pending.pop() {
            if !seen.insert(principal) {
                continue;
            }
            if let Some(parents) = self.parents.get(principal) {
                pending.extend(parents.iter().map(String::as_str));
            }
            if let Some(grants) = self.entries.get(principal) {
                let mut name = object.as_str();
                loop {
                    if let Some(entries) = grants.get(name) {
                        if entries.contains(&Access::Deny) {
                            return Some(Access::Deny);
                        }
                        allowed |= entries.contains(&Access::Allow);
                    }
                    let Some((parent, _)) = name.rsplit_once('.') else {
                        break;
                    };
                    name = parent;
                }
            }
        }
        allowed.then_some(Access::Allow)
    }

    pub(super) fn list_entries(&self, write: impl Fn(&str)) {
        for (principal, objects) in &self.entries {
            for (object, entries) in objects {
                for access in entries {
                    write(&format!("{principal} -> {object} = {}\n", access.name()));
                }
            }
        }
    }

    pub(super) fn list_principals(&self, write: impl Fn(&str)) {
        for (child, parents) in &self.parents {
            for parent in parents {
                write(&format!("{child} <- {parent}\n"));
            }
        }
    }
}
