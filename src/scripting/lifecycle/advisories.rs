mod list;
mod range;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::json;

use super::{ResourceLifecycle, ResourceState};
use crate::scripting::ScriptResource;
use list::{Advisories, Advisory, Block, Found, Reason, Resource};

const URL: &str = "https://gss.cfx-services.net/v1/public/advisories";
const CHANNEL: &str = "resources:advisories";
const RULE: &str = "^1-- [resource advisory] -------------------------------------------^7\n";
const MAX_RESPONSE: usize = 1024 * 1024;
const REFRESH: Duration = Duration::from_secs(60 * 60);
const REFRESH_JITTER: u64 = 10 * 60;
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LAST_RETRY: Duration = Duration::from_secs(30 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const PENDING_REMINDER: Duration = Duration::from_secs(6 * 60 * 60);
const ENFORCE: Duration = Duration::from_secs(30 * 60);

type Response = Result<String, String>;

pub(super) struct Checker {
    cache: PathBuf,
    advisories: RefCell<Option<Rc<Advisories>>>,
    request: RefCell<Option<(mpsc::Receiver<Response>, bool)>>,
    reported: RefCell<HashMap<String, Instant>>,
    next_fetch: Cell<Option<Instant>>,
    next_enforce: Cell<Option<Instant>>,
    last_success: Cell<Option<Instant>>,
    last_error: RefCell<String>,
    failures: Cell<u32>,
}

impl Checker {
    pub(super) fn new(server_root: &Path) -> Self {
        let cache = server_root.join("cache/resource_advisories.json");
        let cached = std::fs::metadata(&cache)
            .is_ok_and(|file| file.is_file() && file.len() <= MAX_RESPONSE as u64)
            .then(|| std::fs::read_to_string(&cache).ok())
            .flatten()
            .and_then(|text| Advisories::parse(&text).ok());
        Self {
            cache,
            advisories: RefCell::new(cached.map(Rc::new)),
            request: RefCell::default(),
            reported: RefCell::default(),
            next_fetch: Cell::default(),
            next_enforce: Cell::default(),
            last_success: Cell::default(),
            last_error: RefCell::default(),
            failures: Cell::default(),
        }
    }

    pub(super) fn start(&self, online: bool) {
        let now = Instant::now();
        self.next_enforce.set(Some(now));
        self.next_fetch.set(online.then_some(now));
    }

    fn list(&self) -> Option<Rc<Advisories>> {
        self.advisories.borrow().clone()
    }

    fn fetch(&self, manual: bool) -> bool {
        let mut request = self.request.borrow_mut();
        if request.is_some() {
            return false;
        }
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(download().map_err(|error| error.to_string()));
        });
        *request = Some((receiver, manual));
        true
    }

    fn response(&self) -> Option<(Response, bool)> {
        let mut request = self.request.borrow_mut();
        let (receiver, manual) = request.as_ref()?;
        let response = match receiver.try_recv() {
            Ok(response) => response,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("the request did not complete".into()),
        };
        let manual = *manual;
        *request = None;
        Some((response, manual))
    }

    fn accept(&self, body: &str, now: Instant) -> Result<(), String> {
        let advisories = Advisories::parse(body)?;
        self.last_error.borrow_mut().clear();
        self.failures.set(0);
        self.last_success.set(Some(now));
        if self.next_fetch.get().is_some() {
            let jitter = getrandom::u64().unwrap_or_default() % REFRESH_JITTER;
            self.next_fetch
                .set(Some(now + REFRESH + Duration::from_secs(jitter)));
        }
        self.advisories.replace(Some(Rc::new(advisories)));
        Ok(())
    }

    fn save(&self, body: &str) -> std::io::Result<()> {
        if let Some(folder) = self.cache.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&self.cache, body)
    }

    fn fail(&self, error: &str, now: Instant) {
        self.last_error.replace(list::sanitize(error, 512));
        let delay = (FIRST_RETRY * (1 << self.failures.get().min(10))).min(LAST_RETRY);
        self.failures.set(self.failures.get() + 1);
        if self.next_fetch.get().is_some() {
            self.next_fetch.set(Some(now + delay));
        }
    }

    fn reported_recently(&self, resource: &Resource, found: &Found<'_>, now: Instant) -> bool {
        self.reported
            .borrow()
            .get(&report_key(resource, found))
            .is_some_and(|&reported| {
                let pending = list::block(&[*found], unix_now()).is_some_and(|block| !block.active);
                !pending || now.duration_since(reported) < PENDING_REMINDER
            })
    }

    fn mark_reported(&self, resource: &Resource, found: &[Found<'_>], now: Instant) {
        self.reported
            .borrow_mut()
            .extend(found.iter().map(|found| (report_key(resource, found), now)));
    }
}

impl ResourceLifecycle {
    pub(super) fn tick_advisories(&self, now: Instant) {
        let checker = &self.advisories;
        if checker.next_enforce.get().is_some_and(|due| now >= due) {
            checker.next_enforce.set(Some(now + ENFORCE));
            self.stop_blocked_resources();
        }
        if checker.request.borrow().is_none()
            && checker.next_fetch.get().is_some_and(|due| now >= due)
        {
            checker.fetch(false);
        }
        let Some((response, manual)) = checker.response() else {
            return;
        };
        let body = response.and_then(|body| checker.accept(&body, now).map(|()| body));
        match body {
            Ok(body) => {
                if let Err(error) = checker.save(&body) {
                    crate::console::error!(
                        "Could not write {}: {error}. Check that the server may write to this folder.",
                        checker.cache.display()
                    );
                }
                self.stop_blocked_resources();
                let reported = self.check_running_resources(!manual);
                if manual {
                    let count = checker.list().map_or(0, |advisories| advisories.list.len());
                    self.say(&format!("Fetched {count} resource advisories.\n"));
                    if reported == 0 {
                        self.say(UNAFFECTED);
                    }
                }
            }
            Err(error) => {
                checker.fail(&error, now);
                if manual {
                    self.say(&format!(
                        "^3Warning: Failed to fetch resource advisories: {}^7\n",
                        checker.last_error.borrow()
                    ));
                }
            }
        }
    }

    pub(super) fn blocked_by_advisory(&self, name: &str, resource: &ScriptResource) -> bool {
        let Some(advisories) = self.advisories.list() else {
            return false;
        };
        let resource = describe(name, resource);
        let found = advisories.matches(&resource);
        let Some(block) = list::block(&found, unix_now()).filter(|block| block.active) else {
            return false;
        };
        self.print_blocked(&resource, &found, &block, "was blocked from starting");
        crate::structured_trace::record(json!({
            "type": "resource_advisory_blocked",
            "resource": resource.name,
            "version": resource.version.as_deref().unwrap_or_default(),
            "advisoryResource": block.advisory.resource,
            "affectedVersions": block.advisory.affected_versions,
            "severity": block.advisory.severity.name(),
        }));
        true
    }

    pub(super) fn report_started(&self, name: &str, resource: &ScriptResource) {
        let Some(advisories) = self.advisories.list() else {
            return;
        };
        let resource = describe(name, resource);
        let found = advisories.matches(&resource);
        if found.is_empty() {
            return;
        }
        self.print_found(&resource, &found);
        self.advisories
            .mark_reported(&resource, &found, Instant::now());
        self.say(
            "^3Use `resource_advisories` to list all running resources with known vulnerabilities.^7\n",
        );
    }

    pub(in crate::scripting) fn advisory_command(&self, action: Option<&str>) {
        let checker = &self.advisories;
        let advisories = checker.list();
        match action.unwrap_or_default().to_ascii_lowercase().as_str() {
            "refresh" | "update" => {
                self.say("Fetching resource advisories...\n");
                if !checker.fetch(true) {
                    self.say("An advisory request is already in progress.\n");
                }
            }
            "list" => match advisories {
                Some(advisories) => self.print_list(&advisories),
                None => self.say("No advisories have been loaded yet.\n"),
            },
            "" | "status" => self.print_status(advisories.as_deref()),
            _ => self.say("Usage: resource_advisories [status|list|refresh]\n"),
        }
    }

    fn say(&self, text: &str) {
        let admin = &self.registry.admin;
        if !admin.capture_print(CHANNEL, text) {
            let _ = crate::console::write(CHANNEL, text.as_bytes(), false);
        }
        admin.console.record(CHANNEL, text.as_bytes());
    }

    fn running_resources(&self) -> Vec<Resource> {
        let names: Vec<_> = self
            .resources
            .borrow()
            .iter()
            .map(|resource| resource.name.clone())
            .collect();
        names
            .iter()
            .filter_map(|name| Some(describe(name, &*self.registry.exact(name)?)))
            .collect()
    }

    fn stop_blocked_resources(&self) {
        let Some(advisories) = self.advisories.list() else {
            return;
        };
        for resource in self.running_resources() {
            let found = advisories.matches(&resource);
            let Some(block) = list::block(&found, unix_now()).filter(|block| block.active) else {
                continue;
            };
            self.print_blocked(&resource, &found, &block, "is being stopped");
            if let Err(error) = self.stop_one(&resource.name) {
                crate::console::error!("Couldn't stop resource {}: {error:#}", resource.name);
                continue;
            }
            crate::structured_trace::record(json!({
                "type": "resource_advisory_stopped",
                "resource": resource.name,
            }));
        }
    }

    fn check_running_resources(&self, only_new: bool) -> usize {
        let Some(advisories) = self.advisories.list() else {
            return 0;
        };
        let now = Instant::now();
        let (mut total, mut affected) = (0, 0);
        for resource in self.running_resources() {
            let mut found = advisories.matches(&resource);
            if only_new {
                found.retain(|found| !self.advisories.reported_recently(&resource, found, now));
            }
            let Some(first) = found.first() else {
                continue;
            };
            total += 1;
            affected += usize::from(first.affected);
            self.print_found(&resource, &found);
            self.advisories.mark_reported(&resource, &found, now);
        }
        if affected > 0 {
            let (verb, object) = if affected == 1 {
                (" has", "it")
            } else {
                ("s have", "them")
            };
            self.say(&format!("^1{affected} running resource{verb} known security vulnerabilities. Update {object} as soon as possible.^7\n"));
        }
        if total > affected {
            let unchecked = total - affected;
            let plural = if unchecked == 1 { "" } else { "s" };
            self.say(&format!("^3{unchecked} running resource{plural} could not be checked against known vulnerabilities, and should be verified manually.^7\n"));
        }
        if total > 0 {
            self.say("^3Use `resource_advisories` to list these again.^7\n");
        }
        total
    }

    fn print_list(&self, advisories: &Advisories) {
        self.say(&format!(
            "{} known resource advisories:\n",
            advisories.list.len()
        ));
        for advisory in &advisories.list {
            let versions = match &advisory.range {
                Some(range) if range.matches_all() => "all versions",
                _ => &advisory.affected_versions,
            };
            let now = unix_now();
            let policy = match advisory.block_time() {
                Some(time) if now >= time => {
                    format!(" [blocking since {}]", list::format_timestamp(time))
                }
                Some(time) => format!(" [blocks in {}]", days(time, now)),
                None => String::new(),
            };
            let summary = if advisory.summary.is_empty() {
                String::new()
            } else {
                format!(": {}", advisory.summary)
            };
            self.say(&format!(
                "  {} {} ({versions}){policy}{summary}\n",
                tag(advisory),
                advisory.resource
            ));
        }
    }

    fn print_status(&self, advisories: Option<&Advisories>) {
        let checker = &self.advisories;
        let error = checker.last_error.borrow().clone();
        let Some(advisories) = advisories else {
            if error.is_empty() {
                self.say("Resource advisories have not been fetched yet.\n");
            } else {
                self.say(&format!(
                    "Resource advisories could not be fetched: {error}\n"
                ));
            }
            return;
        };
        let count = advisories.list.len();
        let origin = checker.last_success.get().map_or_else(
            || "from cache".to_owned(),
            |time| format!("fetched {}", age(time.elapsed())),
        );
        self.say(&format!("{count} resource advisories loaded ({origin}).\n"));
        if !error.is_empty() {
            self.say(&format!("The last update attempt failed: {error}\n"));
        }
        if self.check_running_resources(false) + self.print_blocked_resources(advisories) == 0 {
            self.say(UNAFFECTED);
        }
    }

    fn print_blocked_resources(&self, advisories: &Advisories) -> usize {
        let mut stopped: Vec<_> = self
            .registry
            .registry
            .borrow()
            .entries
            .iter()
            .filter(|(_, resource)| resource.status.state.get() != ResourceState::Started)
            .map(|(name, resource)| describe(name, resource))
            .collect();
        stopped.sort_by(|a, b| a.name.cmp(&b.name));
        let mut count = 0;
        for resource in stopped {
            let found = advisories.matches(&resource);
            let Some(block) = list::block(&found, unix_now()).filter(|block| block.active) else {
                continue;
            };
            if count == 0 {
                self.say("^1Resources that are blocked from starting:^7\n");
            }
            count += 1;
            let advisory = block.advisory;
            let summary = if advisory.summary.is_empty() {
                "security vulnerability"
            } else {
                &advisory.summary
            };
            self.say(&format!(
                "  ^3{}^7 ({}): {} {summary} (affected versions: {})\n",
                display_name(&resource),
                resource.version.as_deref().unwrap_or("no version"),
                tag(advisory),
                advisory.affected_versions
            ));
        }
        count
    }

    fn print_blocked(
        &self,
        resource: &Resource,
        found: &[Found<'_>],
        block: &Block<'_>,
        action: &str,
    ) {
        let name = display_name(resource);
        let advisory = block.advisory;
        self.say(RULE);
        self.say(&format!(
            "^1Error: Resource {name} ({}) {action}, as it is affected by a {} security vulnerability:^7\n",
            version_text(resource),
            advisory.severity.name()
        ));
        for found in found {
            if std::ptr::eq(found.advisory, advisory) {
                self.print_advisory(resource, found);
            }
        }
        self.say(&format!(
            "  This advisory was published on {}, and blocks affected versions since {}.\n",
            advisory
                .created
                .map_or_else(|| "(unknown)".to_owned(), list::format_timestamp),
            list::format_timestamp(block.time)
        ));
        self.say(&format!(
            "  Update ^3{name}^7 to a version that is not affected to start it again.\n"
        ));
    }

    fn print_found(&self, resource: &Resource, all: &[Found<'_>]) {
        let name = display_name(resource);
        let version = version_text(resource);
        let (affected, unknown): (Vec<_>, Vec<_>) = all.iter().partition(|found| found.affected);
        self.say(RULE);
        if !affected.is_empty() {
            let problems = if affected.len() == 1 {
                "a known security vulnerability".to_owned()
            } else {
                format!("{} known security vulnerabilities", affected.len())
            };
            self.say(&format!(
                "^1Resource ^3{name}^1 ({version}) is affected by {problems}:^7\n"
            ));
            for found in &affected {
                self.print_advisory(resource, found);
            }
            self.say(&format!("  Update ^3{name}^7 to a version that is not affected as soon as possible, or stop using it.\n"));
            let now = unix_now();
            match list::block(all, now) {
                Some(Block {
                    time, active: true, ..
                }) => self.say(&format!(
                    "  ^1{name} is blocked since {}, and will be stopped.^7\n",
                    list::format_timestamp(time)
                )),
                Some(Block { time, .. }) => self.say(&format!(
                    "  ^1{name} will be blocked in {} (on {}): it will be stopped and won't start anymore, unless it is updated.^7\n",
                    days(time, now),
                    list::format_timestamp(time)
                )),
                None => {}
            }
        }
        if !unknown.is_empty() {
            let problems = if unknown.len() == 1 {
                "a known security vulnerability"
            } else {
                "known security vulnerabilities"
            };
            self.say(&if !affected.is_empty() {
                format!("Resource ^3{name}^7 may additionally be affected by:\n")
            } else if unknown.iter().all(|found| found.reason == Reason::VersionMissing) {
                format!("^3Resource ^7{name}^3 does not specify a `version` in its fxmanifest.lua, so it could not be determined whether it is affected by {problems}:^7\n")
            } else {
                format!("^3Resource ^7{name}^3 ({version}) could not be checked automatically against {problems}:^7\n")
            });
            for found in &unknown {
                self.print_advisory(resource, found);
            }
            let hint = if resource.version.is_some() {
                ""
            } else {
                ", and make sure its fxmanifest.lua specifies a `version`"
            };
            self.say(&format!(
                "  Verify that you are using a version of ^3{name}^7 that is not affected{hint}.\n"
            ));
        }
        for found in all {
            crate::structured_trace::record(json!({
                "type": "resource_advisory",
                "resource": resource.name,
                "version": resource.version.as_deref().unwrap_or_default(),
                "advisoryResource": found.advisory.resource,
                "affectedVersions": found.advisory.affected_versions,
                "severity": found.advisory.severity.name(),
                "summary": found.advisory.summary,
                "link": found.advisory.link,
                "result": if found.affected { "affected" } else { "unknown" },
            }));
        }
    }

    fn print_advisory(&self, resource: &Resource, found: &Found<'_>) {
        let advisory = found.advisory;
        let summary = if advisory.summary.is_empty() {
            format!(
                "A security vulnerability was reported in {}.",
                advisory.resource
            )
        } else {
            advisory.summary.clone()
        };
        self.say(&format!("  {} {summary}\n", tag(advisory)));
        let affected = &advisory.affected_versions;
        let versions = match found.reason {
            Reason::AllVersions => "all versions".to_owned(),
            Reason::InvalidRange if affected.is_empty() => {
                "(not specified in the advisory)".to_owned()
            }
            Reason::InvalidRange => format!("{affected} (could not be interpreted)"),
            Reason::VersionIncomparable => format!(
                "{affected} (the installed version '{}' could not be compared)",
                resource.version.as_deref().unwrap_or_default()
            ),
            Reason::VersionAffected | Reason::VersionMissing => affected.clone(),
        };
        self.say(&format!("      Affected versions: {versions}\n"));
        if !advisory.link.is_empty() {
            self.say(&format!("      More information: {}\n", advisory.link));
        }
    }
}

const UNAFFECTED: &str = "^2No running resources are affected by known advisories.^7\n";

fn download() -> Result<String, curl::Error> {
    let mut request = curl::easy::Easy::new();
    request.url(URL)?;
    request.useragent("FxServer-Rust (ResourceAdvisories)")?;
    request.timeout(REQUEST_TIMEOUT)?;
    request.fail_on_error(true)?;
    let mut headers = curl::easy::List::new();
    headers.append("Accept: application/json")?;
    request.http_headers(headers)?;
    let mut body = Vec::new();
    {
        let mut transfer = request.transfer();
        transfer.write_function(|data| {
            if body.len() + data.len() > MAX_RESPONSE {
                return Ok(0);
            }
            body.extend_from_slice(data);
            Ok(data.len())
        })?;
        transfer.perform()?;
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

fn describe(name: &str, resource: &ScriptResource) -> Resource {
    let texts = |key: &[u8]| {
        resource
            .definition
            .metadata
            .entries(key)
            .iter()
            .map(|value| String::from_utf8_lossy(value).into_owned())
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
    };
    Resource {
        name: name.to_owned(),
        aliases: texts(b"name"),
        version: texts(b"version")
            .iter()
            .map(|version| range::trim(version))
            .find(|version| !version.is_empty())
            .map(|version| list::sanitize(version, 128)),
    }
}

fn report_key(resource: &Resource, found: &Found<'_>) -> String {
    format!(
        "{}|{}|{}",
        resource.name,
        resource.version.as_deref().unwrap_or_default(),
        found.advisory.key()
    )
}

fn display_name(resource: &Resource) -> String {
    list::sanitize(&resource.name, 256)
}

fn version_text(resource: &Resource) -> String {
    resource.version.as_ref().map_or_else(
        || "no version specified".to_owned(),
        |version| format!("version {version}"),
    )
}

fn tag(advisory: &Advisory) -> String {
    let severity = advisory.severity;
    format!("{}[{}]^7", severity.color(), severity.label())
}

fn days(time: i64, now: i64) -> String {
    match list::days_until(time, now) {
        1 => "1 day".to_owned(),
        days => format!("{days} days"),
    }
}

fn age(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        seconds @ 0..120 => format!("{seconds} seconds ago"),
        seconds @ 120..7200 => format!("{} minutes ago", seconds / 60),
        seconds => format!("{} hours ago", seconds / 3600),
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

#[cfg(test)]
mod tests;
