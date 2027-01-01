use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

use super::{
    Bytes, CATEGORY, Event, MAX_LABEL_BYTES, MAX_OPEN_SPANS, MAX_TRACE_EVENTS, Profiler, TIMELINE,
};
use serde::{Deserialize, Serialize};

const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;

type StoredEvent = (u32, i32, u64, String, String, i64);

#[derive(Serialize, Deserialize)]
struct Profile {
    #[serde(deserialize_with = "bounded_list")]
    ticks: Vec<u64>,
    #[serde(deserialize_with = "bounded_list")]
    events: Vec<StoredEvent>,
    #[serde(deserialize_with = "bounded_list")]
    threads: Vec<Thread>,
}

#[derive(Serialize, Deserialize)]
struct Thread {
    thread_id: u32,
    name: String,
}

fn bounded_list<'de, D, T>(decoder: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct List<T>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for List<T> {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a bounded profiler array")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            if seq.size_hint().unwrap_or_default() > MAX_TRACE_EVENTS {
                return Err(serde::de::Error::custom("Profiler array too large"));
            }
            let mut values = Vec::new();
            while let Some(value) = seq.next_element()? {
                if values.len() == MAX_TRACE_EVENTS {
                    return Err(serde::de::Error::custom("Profiler array too large"));
                }
                values.push(value);
            }
            Ok(values)
        }
    }

    decoder.deserialize_seq(List(std::marker::PhantomData))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn destination(root: &Path, file: &str) -> io::Result<PathBuf> {
    let path = Path::new(file);
    if file.contains(':')
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return Err(invalid("Invalid profiler path"));
    }
    let name = path
        .file_name()
        .ok_or_else(|| invalid("Missing profiler filename"))?;
    let root = root.canonicalize()?;
    let parent = root
        .join(path.parent().unwrap_or(Path::new("")))
        .canonicalize()?;
    if !parent.starts_with(&root) {
        return Err(invalid("Profiler path escapes server root"));
    }
    let target = parent.join(name);
    match target.symlink_metadata() {
        Ok(meta) if !meta.is_file() || !target.canonicalize()?.starts_with(root) => {
            return Err(invalid("Invalid profiler file"));
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    Ok(target)
}

fn encode(events: &[Event]) -> io::Result<Vec<u8>> {
    let mut profile = Profile {
        ticks: vec![],
        events: vec![],
        threads: vec![],
    };
    let mut start = true;
    for event in events {
        if event.ph == "M"
            && event.tid > 2
            && let Some(name) = event.args.as_ref().and_then(|args| args["name"].as_str())
        {
            profile.threads.push(Thread {
                thread_id: event.tid,
                name: name.to_owned(),
            });
            continue;
        }
        let kind = match (event.ph, &*event.name) {
            ("I", "BeginFrame") => 0,
            ("I", "DrawFrame") => 5,
            ("B", _) => 3,
            ("E", _) => 4,
            _ => continue,
        };
        if start {
            profile.ticks.push(profile.events.len() as u64);
        }
        start = kind == 0;
        let label = if kind == 3 {
            event.name.to_string()
        } else {
            String::new()
        };
        profile
            .events
            .push((event.tid, kind, event.ts, label, String::new(), 0));
    }
    rmp_serde::to_vec_named(&profile).map_err(io::Error::other)
}

pub(super) fn save(root: &Path, file: &str, profiler: &Profiler, json: bool) -> io::Result<()> {
    let path = destination(root, file)?;
    let data = if json {
        profiler.trace().map_err(io::Error::other)?
    } else {
        Bytes::from(encode(&profiler.retained)?)
    };
    if data.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid("Profiler file too large"));
    }
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(&data)?;
    tmp.flush()?;
    tmp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub(super) fn load(root: &Path, file: &str) -> io::Result<Bytes> {
    let path = destination(root, file)?;
    let mut data = Vec::new();
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err(invalid("Profiler file too large"));
    }
    if !metadata.is_file() {
        return Err(invalid("Invalid profiler file"));
    }
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid("Profiler file too large"));
    }
    let mut decoder = rmp_serde::Deserializer::new(io::Cursor::new(&data));
    let profile = Profile::deserialize(&mut decoder).map_err(io::Error::other)?;
    if decoder.position() != data.len() as u64
        || profile.ticks.len() > profile.events.len()
        || profile
            .ticks
            .iter()
            .any(|&tick| tick >= profile.events.len() as u64)
    {
        return Err(invalid("Invalid profiler recording"));
    }
    let mut events = vec![
        Event::metadata("process_name", "Browser", 1),
        Event::metadata("thread_name", "CrBrowserMain", 1),
        Event::metadata("thread_name", "CrRendererMain", 2),
    ];
    for thread in profile.threads {
        if thread.name.len() > MAX_LABEL_BYTES || events.len() >= MAX_TRACE_EVENTS {
            return Err(invalid("Invalid profiler thread"));
        }
        events.push(Event::metadata(
            "thread_name",
            &thread.name,
            thread.thread_id,
        ));
    }
    let mut stacks = HashMap::<u32, Vec<usize>>::new();
    for (tid, kind, ts, label, cause, _) in profile.events {
        if events.len() >= MAX_TRACE_EVENTS {
            return Err(invalid("Too many profiler events"));
        }
        let event = match kind {
            0 | 5 => Event::new(
                TIMELINE,
                if kind == 0 { "BeginFrame" } else { "DrawFrame" }.to_owned(),
                "I",
                ts,
                tid,
            ),
            1 | 3 => {
                let stack = stacks.entry(tid).or_default();
                let name = if kind == 1 {
                    format!("{cause} ({label})")
                } else {
                    label
                };
                if stack.len() >= MAX_OPEN_SPANS || name.len() > MAX_LABEL_BYTES {
                    return Err(invalid("Invalid profiler scope"));
                }
                stack.push(events.len());
                Event::new(CATEGORY, name, "B", ts, tid)
            }
            2 | 4 => {
                let Some(index) = stacks.get_mut(&tid).and_then(Vec::pop) else {
                    continue;
                };
                Event::new(CATEGORY, events[index].name.clone(), "E", ts, tid)
            }
            _ => return Err(invalid("Unknown profiler event")),
        };
        events.push(event);
    }
    Profiler::serialize_trace(&events).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn profiler_file_exchange_preserves_live_trace() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let mut profiler = Profiler::default();
        profiler.command(&["record", "start"], root);
        profiler.begin_frame();
        profiler.enter("fixture", "work");
        profiler.exit("fixture");
        profiler.end_frame();
        profiler.command(&["record", "stop"], root);
        profiler.command(&["view"], root);
        let original = profiler.published().unwrap();
        fs::write(root.join("capture.mp"), [0; 4096])?;
        assert_eq!(
            profiler.command(&["save", "capture.mp"], root),
            "Save complete\n"
        );
        let binary = fs::read(root.join("capture.mp"))?;
        let wire: serde_json::Value = rmp_serde::from_slice(&binary).unwrap();
        assert_eq!(wire["ticks"], serde_json::json!([0, 1]));
        assert_eq!(wire["events"][1][1], 3);
        assert_eq!(wire["events"][1][3], "work");
        assert_eq!(wire["threads"], serde_json::json!([]));
        fs::write(
            root.join("empty.mp"),
            b"\x83\xa5ticks\x90\xa6events\x90\xa7threads\x90",
        )?;
        assert_eq!(
            profiler.command(&["view", "empty.mp"], root),
            "Building profile results\n"
        );
        let empty = profiler.published().unwrap();
        assert_ne!(empty, original);
        fs::write(root.join("bad.mp"), &binary[..binary.len() - 1])?;
        assert!(
            profiler
                .command(&["view", "bad.mp"], root)
                .starts_with("profiler view failed:")
        );
        assert_eq!(profiler.published().unwrap(), empty);
        assert_eq!(
            profiler.command(&["saveJSON", "trace.json"], root),
            "Save complete\n"
        );
        assert_eq!(fs::read(root.join("trace.json"))?, original);
        assert_eq!(
            profiler.command(&["view", "capture.mp"], root),
            "Building profile results\n"
        );
        assert_eq!(profiler.published().unwrap(), original);
        Ok(())
    }

    #[test]
    fn profiler_rejects_external_and_oversized_files() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("server");
        fs::create_dir(&root)?;
        let outside = directory.path().join("outside");
        fs::write(&outside, b"keep")?;
        let mut profiler = Profiler::default();
        for path in ["../outside", outside.to_str().unwrap(), "trace:stream"] {
            for command in ["save", "saveJSON"] {
                assert!(
                    profiler
                        .command(&[command, path], &root)
                        .starts_with("Could not save")
                );
            }
            assert!(destination(&root, path).is_err());
        }
        assert_eq!(fs::read(outside)?, b"keep");
        File::create(root.join("large"))?.set_len(MAX_FILE_BYTES + 1)?;
        assert!(
            profiler
                .command(&["view", "large"], &root)
                .starts_with("profiler view failed:")
        );
        assert!(profiler.published().is_none());
        Ok(())
    }
}
