use std::{
    cell::RefCell,
    cmp::Reverse,
    collections::BTreeMap,
    fmt,
    time::{Duration, Instant},
};

thread_local! {
    static ACTIVE: RefCell<Option<Profile>> = const { RefCell::new(None) };
}

pub(crate) fn enabled() -> bool {
    std::env::var("FXSERVER_STARTUP_PROFILE").as_deref() == Ok("1")
}

pub(crate) fn init() {
    if enabled() {
        ACTIVE.set(Some(Profile::default()));
    }
}

pub(crate) fn finish() {
    if let Some(profile) = ACTIVE.take() {
        crate::console::info!("{profile}");
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Stage {
    Discovery,
    Streams,
    Assets,
    Manifest,
    Vm,
    Natives,
    Scripts,
}

impl Stage {
    pub(crate) fn start(self, name: &str) -> Option<Timer<'_>> {
        ACTIVE.with_borrow(|active| {
            let profile = active.as_ref()?;
            Some(Timer {
                name: Some(name),
                stage: self,
                previous: profile.totals.total(),
                started: Instant::now(),
            })
        })
    }
}

pub(crate) struct Timer<'a> {
    name: Option<&'a str>,
    stage: Stage,
    previous: Duration,
    started: Instant,
}

impl Timer<'_> {
    pub(crate) fn cancel(mut self) {
        self.name = None;
    }
}

impl Drop for Timer<'_> {
    fn drop(&mut self) {
        let Some(name) = self.name else { return };
        let elapsed = self.started.elapsed();
        ACTIVE.with_borrow_mut(|active| {
            if let Some(profile) = active {
                profile.record(name, self.stage, self.previous, elapsed);
            }
        });
    }
}

#[derive(Default)]
struct Profile {
    totals: Timings,
    resources: BTreeMap<String, Timings>,
}

impl Profile {
    fn record(&mut self, name: &str, stage: Stage, previous: Duration, elapsed: Duration) {
        let nested = self.totals.total() - previous;
        let exclusive = elapsed.saturating_sub(nested);
        self.totals.add(stage, exclusive);
        self.resources
            .entry(name.to_owned())
            .or_default()
            .add(stage, exclusive);
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "Startup profile resources={} {}",
            self.resources.len(),
            self.totals
        )?;
        let mut resources: Vec<_> = self.resources.iter().collect();
        resources.sort_by_key(|(_, times)| Reverse(times.total()));
        for (name, times) in resources.into_iter().take(10) {
            write!(out, "\nStartup profile resource={name:?} {times}")?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Timings {
    discovery: Duration,
    streams: Duration,
    assets: Duration,
    manifest: Duration,
    vm: Duration,
    natives: Duration,
    scripts: Duration,
}

impl Timings {
    fn add(&mut self, stage: Stage, elapsed: Duration) {
        match stage {
            Stage::Discovery => self.discovery += elapsed,
            Stage::Streams => self.streams += elapsed,
            Stage::Assets => self.assets += elapsed,
            Stage::Manifest => self.manifest += elapsed,
            Stage::Vm => self.vm += elapsed,
            Stage::Natives => self.natives += elapsed,
            Stage::Scripts => self.scripts += elapsed,
        }
    }

    fn total(&self) -> Duration {
        self.discovery
            + self.streams
            + self.assets
            + self.manifest
            + self.vm
            + self.natives
            + self.scripts
    }
}

impl fmt::Display for Timings {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "total_ms={:.3} discovery_ms={:.3} manifest_ms={:.3} vm_ms={:.3} natives_ms={:.3} scripts_ms={:.3} streams_ms={:.3} assets_ms={:.3}",
            self.total().as_secs_f64() * 1000.0,
            self.discovery.as_secs_f64() * 1000.0,
            self.manifest.as_secs_f64() * 1000.0,
            self.vm.as_secs_f64() * 1000.0,
            self.natives.as_secs_f64() * 1000.0,
            self.scripts.as_secs_f64() * 1000.0,
            self.streams.as_secs_f64() * 1000.0,
            self.assets.as_secs_f64() * 1000.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{config::ServerConfig, resources::ResourceCatalog, scripting::ScriptRuntime};

    #[test]
    fn profiles_initial_discovery_and_nested_startup_only_when_enabled() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        for (name, script) in [
            ("parent", "assert(StartResource('child'))"),
            ("child", "assert(GetCurrentResourceName() == 'child')"),
            ("idle", ""),
        ] {
            let path = root.path().join(name);
            fs::create_dir(&path)?;
            fs::write(
                path.join("fxmanifest.lua"),
                "fx_version 'cerulean'\ngame 'gta5'\nserver_script 'test.lua'",
            )?;
            fs::write(path.join("test.lua"), script)?;
        }
        fs::create_dir(root.path().join("no_manifest"))?;
        let mut config = ServerConfig::default();
        config.start_resources.push("parent".into());
        assert!(Stage::Manifest.start("idle").is_none());
        ACTIVE.set(Some(Profile::default()));
        let catalog = ResourceCatalog::discover(root.path())?;
        let runtime = ScriptRuntime::start(&catalog, &config)?;
        let profile = ACTIVE.take().unwrap();
        assert_eq!(runtime.names().count(), 2);
        assert_eq!(profile.resources.len(), 3);
        for (name, times) in &profile.resources {
            assert!(!times.discovery.is_zero());
            assert!(!times.manifest.is_zero());
            assert_eq!(times.vm.is_zero(), name == "idle");
            assert_eq!(times.natives.is_zero(), name == "idle");
            assert_eq!(times.scripts.is_zero(), name == "idle");
        }
        assert_eq!(
            profile.totals.total(),
            profile
                .resources
                .values()
                .map(Timings::total)
                .sum::<Duration>()
        );
        assert!(!profile.to_string().contains("test.lua"));
        assert!(Stage::Scripts.start("parent").is_none());
        Ok(())
    }

    #[test]
    fn excludes_nested_work_and_accumulates_repeated_stages() {
        let mut profile = Profile::default();
        let ms = Duration::from_millis;
        profile.record("parent", Stage::Manifest, ms(0), ms(3));
        profile.record("child", Stage::Vm, ms(3), ms(5));
        profile.record("child", Stage::Natives, ms(8), ms(7));
        profile.record("parent", Stage::Scripts, ms(3), ms(20));
        profile.record("parent", Stage::Scripts, ms(23), ms(2));
        assert_eq!(profile.resources["parent"].scripts, ms(10));
        profile.record("parent", Stage::Streams, ms(25), ms(4));
        profile.record("parent", Stage::Assets, ms(25), ms(6));
        assert_eq!(profile.totals.total(), ms(31));
        assert_eq!(
            profile.totals.to_string(),
            "total_ms=31.000 discovery_ms=0.000 manifest_ms=3.000 vm_ms=5.000 natives_ms=7.000 scripts_ms=10.000 streams_ms=4.000 assets_ms=2.000"
        );
    }

    #[test]
    fn reports_ten_slowest_resources_with_stable_ties_and_escaped_names() {
        let mut profile = Profile::default();
        for name in ["z\nslow", "b", "a", "c", "d", "e", "f", "g", "h", "i", "j"] {
            let ms = if name.starts_with('z') { 2 } else { 1 };
            profile.record(
                name,
                Stage::Vm,
                profile.totals.total(),
                Duration::from_millis(ms),
            );
        }
        let report = profile.to_string();
        let rows: Vec<_> = report.lines().collect();
        assert_eq!(rows.len(), 11);
        assert!(rows[0].starts_with("Startup profile resources=11 total_ms=12.000 "));
        assert!(rows[1].starts_with(r#"Startup profile resource="z\nslow" "#));
        assert!(rows[2].starts_with(r#"Startup profile resource="a" "#));
        assert!(rows[10].starts_with(r#"Startup profile resource="i" "#));
    }
}
