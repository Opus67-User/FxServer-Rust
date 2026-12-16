use std::{fs, time::Instant};

use crate::{
    config::ServerConfig, resources::ResourceCatalog, scripting::lifecycle::ScriptRuntime,
};

#[test]
fn dependency_pair_restart() -> anyhow::Result<()> {
    stop_pairs(2)
}

#[test]
#[ignore = "release resource stop benchmark"]
fn dependency_pair_scale() -> anyhow::Result<()> {
    for count in [100, 500, 1000] {
        stop_pairs(count)?;
    }
    Ok(())
}

fn stop_pairs(count: usize) -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let create = |name: &str, body: &str| {
        let path = root.join(name);
        fs::create_dir(&path)?;
        fs::write(
            path.join("fxmanifest.lua"),
            format!("fx_version 'cerulean'\ngame 'gta5'\n{body}"),
        )
    };
    create("watch", "server_script 'probe.lua'")?;
    fs::write(
        root.join("watch/probe.lua"),
        r#"
        stops = {}
        AddEventHandler('onResourceStop', function(name)
            stops[#stops + 1] = name
        end)
    "#,
    )?;
    let mut pairs = Vec::new();
    let mut expected = Vec::new();
    for index in 0..count {
        let provider = format!("provider{index}");
        let child = format!("child{index}");
        create(&provider, "")?;
        create(&child, &format!("dependency '{provider}'"))?;
        expected.extend([child.clone(), provider.clone()]);
        pairs.push((provider, child));
    }
    let runtime =
        ScriptRuntime::start(&ResourceCatalog::discover(root)?, &ServerConfig::default())?;
    let lifecycle = &runtime.lifecycle;
    assert!(lifecycle.set_running("controller", "watch", true));
    let watch = lifecycle.resources.borrow()[0].clone();
    let lua = watch.test_lua();
    for round in 0..2 {
        lua.load("stops = {}").exec()?;
        for (_, child) in &pairs {
            assert!(lifecycle.set_running("watch", child, true));
        }
        let start = Instant::now();
        for (provider, _) in &pairs {
            assert!(lifecycle.set_running("watch", provider, false));
        }
        eprintln!("pairs={count} round={round} stop={:?}", start.elapsed());
        assert_eq!(lua.globals().get::<Vec<String>>("stops")?, expected);
        assert_eq!(runtime.names().collect::<Vec<_>>(), ["watch"]);
    }
    Ok(())
}

#[test]
#[ignore = "release dependency index benchmark"]
fn dependency_pair_index_scale() {
    for count in [100, 500, 1000] {
        let pairs: Vec<_> = (0..count)
            .map(|index| (format!("provider{index}"), format!("child{index}")))
            .collect();
        let mut dependencies = super::Dependencies::default();
        let rounds = 100_000 / count;
        let mut elapsed = std::time::Duration::ZERO;
        for _ in 0..rounds {
            for (provider, child) in &pairs {
                dependencies.record(provider, child);
            }
            let start = Instant::now();
            for (provider, child) in &pairs {
                dependencies.remove_pending(provider);
                assert_eq!(
                    dependencies.take_dependants(provider).as_slice(),
                    std::slice::from_ref(child)
                );
                dependencies.remove_pending(child);
                assert!(dependencies.take_dependants(child).is_empty());
                dependencies.remove_dependant(child);
                dependencies.remove_dependant(provider);
            }
            elapsed += start.elapsed();
        }
        eprintln!("pairs={count} index_stop={:?}", elapsed / rounds);
    }
}

#[test]
fn dependency_pair_cleanup_preserves_other_edges() {
    let mut dependencies = super::Dependencies::default();
    for _ in 0..2 {
        for provider in ["one", "two"] {
            for child in ["shared", "other", "shared"] {
                dependencies.record(provider, child);
                dependencies.record_pending(provider, child);
            }
        }
        assert_eq!(dependencies.take_dependants("one"), ["other", "shared"]);
        dependencies.remove_dependant("shared");
        assert_eq!(dependencies.take_dependants("two"), ["other"]);
        dependencies.remove_pending("other");
        assert_eq!(dependencies.take_pending("two"), ["shared"]);
        dependencies.remove_pending("shared");
        for index in [&dependencies.active, &dependencies.pending] {
            assert!(index.dependants.is_empty());
            assert!(index.providers.is_empty());
        }
    }
}
