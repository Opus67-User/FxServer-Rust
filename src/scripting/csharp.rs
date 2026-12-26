use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Stdio},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use mlua::{Error, Function, IntoLuaMulti, Lua, LuaString, MultiValue, Table, Value, WeakLua};

use super::{
    builtin,
    manifest::Manifest,
    messagepack,
    natives::{
        events::Events,
        native_signatures,
        references::{ForeignReference, References},
        vectors::Vector,
    },
};
use crate::escrow::{isolated, read_packet};

const TICK: Duration = Duration::from_millis(15);
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const MISSING: u32 = u32::MAX;
const REGISTER_EVENT: u64 = 0xd233_a168;
const TRIGGER_EVENT: u64 = 0x9131_0870;
const EXPORT_EVENT: &[u8] = b"__cfx_export_";
const HOST_NATIVES: &[&str] = &[
    "DeleteFunctionReference",
    "DuplicateFunctionReference",
    "FormatStackTrace",
];
const PAYLOADS: &[(&str, usize)] = &[
    ("CreateColshapePolygon", 2),
    ("GetEntitiesInRadius", 6),
    ("PerformHttpRequestInternal", 0),
    ("PerformHttpRequestInternalEx", 0),
    ("SaveResourceFile", 2),
    ("SetStateBagValue", 2),
    ("TriggerClientEventInternal", 2),
    ("TriggerEventInternal", 1),
    ("TriggerLatentClientEventInternal", 2),
];
const FLOATS: &[(&str, u32)] = &[
    ("AddBlipForArea", 0x1f),
    ("AddBlipForCoord", 0x7),
    ("AddBlipForRadius", 0xf),
    ("ApplyForceToEntity", 0xfc),
    ("CreateColshapeCircle", 0x7),
    ("CreateColshapeCuboid", 0x3f),
    ("CreateColshapeCylinder", 0x1f),
    ("CreateColshapePolygon", 0x3),
    ("CreateColshapeRectangle", 0x3f),
    ("CreateColshapeSphere", 0xf),
    ("CreateObject", 0xe),
    ("CreateObjectNoOffset", 0xe),
    ("CreatePed", 0x3c),
    ("CreateVehicle", 0x1e),
    ("CreateVehicleServerSetter", 0x3c),
    ("GetColshapeCircleData", 0xe),
    ("GetColshapeCuboidData", 0x7e),
    ("GetColshapeCylinderData", 0x3e),
    ("GetColshapePolygonData", 0x6),
    ("GetColshapeRectangleData", 0x7e),
    ("GetColshapeSphereData", 0x1e),
    ("GetConvarFloat", 0x2),
    ("GetEntitiesInRadius", 0xf),
    ("IsPointInsideColshape", 0xe),
    ("SetEntityCoords", 0xe),
    ("SetEntityDistanceCullingRadius", 0x2),
    ("SetEntityHeading", 0x2),
    ("SetEntityRotation", 0xe),
    ("SetEntityVelocity", 0xe),
    ("SetPedFaceFeature", 0x4),
    ("SetPedHeadBlendData", 0x380),
    ("SetPedHeadOverlay", 0x8),
    ("SetPedToRagdollWithFall", 0x3ff0),
    ("SetPlayerCullingRadius", 0x2),
    ("SetResourceKvpFloat", 0x2),
    ("SetResourceKvpFloatNoSync", 0x2),
    ("SetVehicleBodyHealth", 0x2),
    ("SetVehicleDirtLevel", 0x2),
    ("TaskDriveBy", 0x78),
    ("TaskEnterVehicle", 0x10),
    ("TaskGoStraightToCoord", 0xde),
    ("TaskGoToCoordAnyMeans", 0x11e),
    ("TaskGoToEntity", 0x38),
    ("TaskPlayAnim", 0x98),
    ("TaskPlayAnimAdvanced", 0x27f8),
    ("TaskShootAtCoord", 0xe),
];

pub(super) fn assembly(path: &str) -> bool {
    path.ends_with(".net.dll")
}

pub(super) fn metadata(manifest: &Manifest, assemblies: Vec<String>) -> Vec<(String, String)> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let entries = manifest.all_entries().filter(|(key, _)| {
        !matches!(
            *key,
            b"server_script" | b"shared_script" | b"client_script" | b"file"
        )
    });
    entries
        .flat_map(|(key, values)| values.iter().map(move |value| (text(key), text(value))))
        .chain(
            assemblies
                .into_iter()
                .map(|path| ("server_script".to_owned(), path)),
        )
        .collect()
}

fn host_executable() -> Result<PathBuf> {
    let executable = std::env::current_exe()?;
    let directory = executable.parent().context("missing server directory")?;
    let beside = cfg!(cfx_escrow_bridge).then(|| executable.clone());
    beside
        .into_iter()
        .chain([
            directory.join("txRuntime/FXServer.exe"),
            directory.join("escrowRuntime/fxserver-rust.exe"),
            directory.with_file_name("txRuntime").join("FXServer.exe"),
        ])
        .find(|path| path.is_file() && path.with_file_name("components.json").is_file())
        .context("C# needs the original Cfx runtime. Start FXServer.exe once without arguments, it downloads the runtime")
}

struct Signature {
    name: &'static str,
    arguments: String,
    floats: u32,
    result: u8,
}

fn signatures() -> HashMap<u64, Signature> {
    native_signatures()
        .filter(|(_, name, ..)| !HOST_NATIVES.contains(name))
        .map(|(hash, name, arguments, result)| {
            let payload = PAYLOADS
                .iter()
                .find_map(|&(entry, index)| (entry == name).then_some(index));
            let arguments = arguments
                .chars()
                .enumerate()
                .map(|(index, kind)| match kind {
                    's' if payload == Some(index) => 'b',
                    's' => 's',
                    'p' | 'P' => 'p',
                    _ => 'n',
                })
                .collect();
            let floats = FLOATS
                .iter()
                .find_map(|&(entry, mask)| (entry == name).then_some(mask))
                .unwrap_or_default();
            let result = match result {
                "void" => b'v',
                "string" => b's',
                "object" => b'o',
                "vector" => b'3',
                "float" | "float_bits" => b'f',
                "int64" => b'l',
                _ => b'i',
            };
            let signature = Signature {
                name,
                arguments,
                floats,
                result,
            };
            (hash as u64, signature)
        })
        .collect()
}

struct Message(Vec<u8>);

impl Message {
    fn new(kind: u8) -> Self {
        Self(vec![0, 0, 0, 0, kind])
    }

    fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend_from_slice(bytes);
        self
    }

    fn number(self, value: u32) -> Self {
        self.raw(&value.to_le_bytes())
    }

    fn bytes(self, value: &[u8]) -> Self {
        self.number(value.len() as u32).raw(value)
    }

    fn optional(self, value: Option<&[u8]>) -> Self {
        match value {
            Some(value) => self.bytes(value),
            None => self.number(MISSING),
        }
    }

    fn reference(self, reference: &ForeignReference) -> Self {
        self.bytes(reference.resource.as_bytes())
            .raw(&reference.instance.to_le_bytes())
            .raw(&reference.id.to_le_bytes())
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn raw(&mut self, size: usize) -> Result<&'a [u8]> {
        let (value, rest) = self
            .0
            .split_at_checked(size)
            .context("truncated C# host message")?;
        self.0 = rest;
        Ok(value)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.raw(1)?[0])
    }

    fn number(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.raw(4)?.try_into()?))
    }

    fn word(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.raw(8)?.try_into()?))
    }

    fn optional(&mut self) -> Result<Option<&'a [u8]>> {
        match self.number()? {
            MISSING => Ok(None),
            size => self.raw(size as usize).map(Some),
        }
    }

    fn bytes(&mut self) -> Result<&'a [u8]> {
        self.optional()?.context("missing C# host value")
    }

    fn name(&mut self) -> Result<Rc<str>> {
        Ok(Rc::from(String::from_utf8_lossy(self.bytes()?).as_ref()))
    }
}

struct Process {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    _scratch: tempfile::TempDir,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone)]
struct Vm {
    lua: WeakLua,
    invoke: Function,
    results: HashMap<u8, Value>,
    int_pointer: Function,
    float_pointer: Function,
}

pub(super) struct Host {
    root: PathBuf,
    events: Rc<Events>,
    references: Rc<References>,
    signatures: HashMap<u64, Signature>,
    process: RefCell<Option<Process>>,
    vms: RefCell<HashMap<Rc<str>, Vm>>,
    released: RefCell<Vec<ForeignReference>>,
    generation: Cell<u64>,
    next_tick: Cell<Instant>,
}

impl Host {
    pub(super) fn new(root: &Path, events: Rc<Events>, references: Rc<References>) -> Rc<Self> {
        Rc::new(Self {
            root: root.to_owned(),
            events,
            references,
            signatures: signatures(),
            process: RefCell::default(),
            vms: RefCell::default(),
            released: RefCell::default(),
            generation: Cell::default(),
            next_tick: Cell::new(Instant::now()),
        })
    }

    fn launch(&self) -> Result<Process> {
        let scratch = tempfile::Builder::new().prefix("fx-csharp-").tempdir()?;
        let mut child = isolated(&host_executable()?)
            .arg("--cfx-csharp-worker")
            .arg(scratch.path())
            .current_dir(&self.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("starting the C# host")?;
        let input = child.stdin.take().context("missing C# input")?;
        let output = child.stdout.take().context("missing C# output")?;
        let mut process = Process {
            child,
            input,
            output: BufReader::new(output),
            _scratch: scratch,
        };
        let failure =
            read_packet(&mut process.output, 8192).context("the C# host did not start")?;
        ensure!(
            failure.is_empty(),
            "the C# host did not start: {}",
            String::from_utf8_lossy(&failure)
        );
        Ok(process)
    }

    fn write(&self, mut message: Message) -> Result<()> {
        let size = (message.0.len() - 4) as u32;
        message.0[..4].copy_from_slice(&size.to_le_bytes());
        let mut process = self.process.borrow_mut();
        let process = process.as_mut().context("the C# host is not running")?;
        process.input.write_all(&message.0)?;
        Ok(())
    }

    fn send(&self, message: Message) -> Result<()> {
        let released = std::mem::take(&mut *self.released.borrow_mut());
        for reference in released {
            self.write(Message::new(b'R').reference(&reference))?;
        }
        let generation = self.references.generation();
        let known = self.generation.replace(generation);
        if known != generation {
            for (name, instance) in self.references.runtimes_since(known) {
                let runtime = Message::new(b'P').bytes(name.as_bytes());
                self.write(runtime.raw(&instance.to_le_bytes()))?;
            }
        }
        self.write(message)
    }

    fn request(&self, message: Message) -> Result<Vec<u8>> {
        let result = self.send(message).and_then(|()| self.wait());
        if result.is_err()
            && let Some(mut process) = self.process.borrow_mut().take()
        {
            std::thread::sleep(Duration::from_millis(100));
            if let Ok(Some(status)) = process.child.try_wait() {
                return result.with_context(|| format!("C# host {status}"));
            }
        }
        result
    }

    fn wait(&self) -> Result<Vec<u8>> {
        loop {
            let mut message = {
                let mut process = self.process.borrow_mut();
                let process = process.as_mut().context("the C# host is not running")?;
                read_packet(&mut process.output, MAX_MESSAGE).context("the C# host stopped")?
            };
            let mut reader = Reader(&message);
            match reader.byte()? {
                b'r' => {
                    message.remove(0);
                    return Ok(message);
                }
                b'L' => log(reader.name()?, reader.bytes()?),
                b'N' => {
                    let reply = self.native(&mut reader)?;
                    self.send(reply)?;
                }
                b'c' => {
                    let caller = reader.name()?;
                    let result =
                        self.references
                            .invoke_raw(&caller, reader.bytes()?, reader.bytes()?);
                    let result = result.unwrap_or_else(|error| {
                        crate::console::error!("C# function reference failed: {error:#}");
                        None
                    });
                    self.send(Message::new(b'r').optional(result.as_deref()))?;
                }
                b'd' => self.references.retain_raw(reader.bytes()?)?,
                b'x' => self.references.release_raw(reader.bytes()?)?,
                _ => bail!("invalid C# host message"),
            }
        }
    }

    fn native(&self, reader: &mut Reader<'_>) -> Result<Message> {
        let resource = reader.name()?;
        let hash = reader.word()?;
        let signature = self
            .signatures
            .get(&hash)
            .context("unknown C# native call")?;
        let vm = {
            let vms = self.vms.borrow();
            vms.get(&resource).or_else(|| vms.values().next()).cloned()
        };
        let Some((vm, lua)) = vm.and_then(|vm| vm.lua.try_upgrade().map(|lua| (vm, lua))) else {
            return Ok(failure("The C# resource is not running"));
        };
        Ok(self
            .invoke(&vm, &lua, &resource, hash, signature, reader)
            .unwrap_or_else(|error| failure(&native_error(&error))))
    }

    fn invoke(
        &self,
        vm: &Vm,
        lua: &Lua,
        resource: &Rc<str>,
        hash: u64,
        signature: &Signature,
        reader: &mut Reader<'_>,
    ) -> mlua::Result<Message> {
        let mut arguments = vec![Value::Integer(hash as i64)];
        let mut first = [None, None];
        let mut pointers = Vec::new();
        let read = |error: anyhow::Error| Error::external(error);
        for (index, kind) in signature.arguments.bytes().enumerate() {
            let float = signature.floats & (1 << index) != 0;
            arguments.push(match kind {
                b's' | b'b' => {
                    let value = reader.optional().map_err(read)?;
                    if let Some(slot) = first.get_mut(index) {
                        *slot = value;
                    }
                    value
                        .map(|value| lua.create_string(value).map(Value::String))
                        .transpose()?
                        .unwrap_or(Value::Nil)
                }
                b'p' => {
                    let present = reader.byte().map_err(read)? != 0;
                    let value = reader.number().map_err(read)?;
                    if !present {
                        Value::Nil
                    } else if float {
                        pointers.push(true);
                        vm.float_pointer.call(f32::from_bits(value))?
                    } else {
                        pointers.push(false);
                        vm.int_pointer.call(value as i32)?
                    }
                }
                _ => {
                    let word = reader.word().map_err(read)?;
                    if float {
                        Value::Number(f32::from_bits(word as u32).into())
                    } else if word >> 32 == 0 {
                        Value::Integer((word as i32).into())
                    } else {
                        Value::Integer(word as i64)
                    }
                }
            });
        }
        if hash == REGISTER_EVENT {
            if let Some(event) = first[0] {
                self.events.register_host(resource, event);
            }
            return Ok(Message::new(b'r').raw(&[1]));
        }
        if signature.name == "SaveResourceFile"
            && let (Some(Value::Integer(length)), Some(Value::String(data))) =
                (arguments.get(4), arguments.get(3))
            && *length < 0
        {
            arguments[4] = Value::Integer(data.as_bytes().len() as i64);
        }
        if signature.result != b'v' {
            arguments.push(vm.results[&signature.result].clone());
        } else if !pointers.is_empty() {
            arguments.push(vm.results[&b'v'].clone());
        }
        let mut values = vm
            .invoke
            .call::<MultiValue>(MultiValue::from_vec(arguments))?;
        if hash == TRIGGER_EVENT
            && let [Some(event), Some(payload)] = first
            && let Some(export) = event.strip_prefix(EXPORT_EVENT)
        {
            self.references.answer_export(export, payload)?;
        }
        let result = values.pop_front().unwrap_or(Value::Nil);
        let mut reply = Message::new(b'r').raw(&[1]);
        reply = match signature.result {
            b'v' => reply,
            b's' => match result {
                Value::String(text) => reply.bytes(&text.as_bytes()),
                _ => reply.number(MISSING),
            },
            b'o' => {
                let packed = messagepack::pack_for(lua, MultiValue::from_vec(vec![result]))?;
                reply.bytes(packed.get(1..).unwrap_or_default())
            }
            b'3' => {
                let vector = result
                    .as_userdata()
                    .ok_or_else(|| Error::runtime("expected a vector result"))?
                    .borrow::<Vector>()?;
                vector
                    .components()
                    .take(3)
                    .fold(reply, |reply, axis| reply.number(axis.to_bits()))
            }
            b'f' => reply.raw(&u64::from(number(&result).to_bits()).to_le_bytes()),
            b'l' => reply.raw(&result.as_integer().unwrap_or_default().to_le_bytes()),
            _ => {
                let word = result.as_integer().unwrap_or_default() as u32;
                reply.raw(&u64::from(word).to_le_bytes())
            }
        };
        for float in pointers {
            let value = values.pop_front().unwrap_or(Value::Nil);
            reply = reply.number(if float {
                number(&value).to_bits()
            } else {
                value.as_integer().unwrap_or_default() as u32
            });
        }
        Ok(reply)
    }

    pub(super) fn start(
        self: &Rc<Self>,
        name: &str,
        root: &Path,
        metadata: &[(String, String)],
        lua: &Lua,
    ) -> Result<()> {
        let citizen: Table = lua.globals().raw_get("Citizen")?;
        let marker = |name: &str| citizen.raw_get::<Function>(name)?.call::<Value>(());
        let vm = Vm {
            lua: lua.weak(),
            invoke: citizen.raw_get("InvokeNative")?,
            results: HashMap::from([
                (b'v', marker("ReturnResultAnyway")?),
                (b'i', marker("ResultAsInteger")?),
                (b'l', marker("ResultAsLong")?),
                (b'f', marker("ResultAsFloat")?),
                (b's', marker("ResultAsString")?),
                (b'3', marker("ResultAsVector")?),
                (b'o', marker("ResultAsObject2")?),
            ]),
            int_pointer: citizen.raw_get("PointerValueIntInitialized")?,
            float_pointer: citizen.raw_get("PointerValueFloatInitialized")?,
        };
        let host = Rc::downgrade(self);
        let resource: Rc<str> = Rc::from(name);
        let deliver =
            lua.create_function(move |lua, (event, callback): (LuaString, Function)| {
                let payload = messagepack::pack_for(lua, callback.into_lua_multi(lua)?)?;
                if let Some(host) = host.upgrade() {
                    host.event(&resource, &event.as_bytes(), &payload, "")
                        .map_err(Error::external)?;
                }
                Ok(())
            })?;
        let previous: Function = lua.named_registry_value("resolve_event_export")?;
        let resolver: Function =
            builtin::load!(lua, "C# exports", include_str!("csharp/exports.lua"))?
                .call((previous, deliver))?;
        lua.set_named_registry_value("resolve_event_export", resolver)?;
        let _watch = crate::watchdog::resource(name, || "C# start".into());
        if self.process.borrow().is_none() {
            let process = self.launch()?;
            self.process.replace(Some(process));
            self.generation.set(0);
            let mut natives = Message::new(b'H').number(self.signatures.len() as u32);
            for (hash, signature) in &self.signatures {
                natives = natives
                    .raw(&hash.to_le_bytes())
                    .bytes(signature.arguments.as_bytes())
                    .raw(&[signature.result]);
            }
            natives.0.remove(4);
            self.write(natives)?;
            self.wait()?;
        }
        self.vms.borrow_mut().insert(Rc::from(name), vm);
        let root = root.to_str().context("invalid resource path")?;
        let root = root
            .strip_prefix(r"\\?\")
            .unwrap_or(root)
            .replace('\\', "/");
        let mut message = Message::new(b'S')
            .bytes(name.as_bytes())
            .bytes(root.as_bytes())
            .number(metadata.len() as u32);
        for (key, value) in metadata {
            message = message.bytes(key.as_bytes()).bytes(value.as_bytes());
        }
        let reply = self.request(message)?;
        let mut reader = Reader(&reply);
        if reader.byte()? == 0 {
            self.vms.borrow_mut().remove(name);
            bail!(
                "the C# host could not start the resource. {}",
                String::from_utf8_lossy(reader.bytes()?)
            );
        }
        Ok(())
    }

    pub(super) fn stop(&self, name: &str) {
        let running = self.vms.borrow().contains_key(name) && self.process.borrow().is_some();
        if running && let Err(error) = self.request(Message::new(b'X').bytes(name.as_bytes())) {
            crate::console::error!("Could not stop C# resource {name}: {error:#}");
        }
        self.vms.borrow_mut().remove(name);
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        (!self.vms.borrow().is_empty()).then(|| self.next_tick.get())
    }

    pub(super) fn tick(&self, now: Instant) -> Vec<Rc<str>> {
        if self.deadline().is_none_or(|deadline| deadline > now) {
            return Vec::new();
        }
        self.next_tick.set(now + TICK);
        let _watch = crate::watchdog::resource("C# resources", || "tick".into());
        let Err(error) = self.request(Message::new(b'T')) else {
            return Vec::new();
        };
        crate::console::error!("C# resources stopped: {error:#}");
        self.vms.borrow().keys().cloned().collect()
    }

    pub(super) fn event(
        &self,
        resource: &str,
        event: &[u8],
        payload: &[u8],
        source: &str,
    ) -> Result<()> {
        if self.process.borrow().is_none() {
            return Ok(());
        }
        let _watch = crate::watchdog::resource(resource, || {
            format!("event:{}", String::from_utf8_lossy(event))
        });
        self.request(
            Message::new(b'E')
                .bytes(resource.as_bytes())
                .bytes(event)
                .bytes(payload)
                .bytes(source.as_bytes()),
        )
        .map(drop)
    }

    pub(super) fn lua(&self, resource: &str) -> Option<Lua> {
        self.vms.borrow().get(resource)?.lua.try_upgrade()
    }

    pub(super) fn call(
        &self,
        reference: &ForeignReference,
        payload: &[u8],
    ) -> mlua::Result<Option<Vec<u8>>> {
        let reply = self
            .request(Message::new(b'C').reference(reference).bytes(payload))
            .map_err(Error::external)?;
        let value = Reader(&reply).optional().map_err(Error::external)?;
        Ok(value.map(<[u8]>::to_vec))
    }

    pub(super) fn release(&self, reference: ForeignReference) {
        self.released.borrow_mut().push(reference);
    }

    pub(super) fn callback(
        self: &Rc<Self>,
        lua: &Lua,
        reference: ForeignReference,
    ) -> mlua::Result<Function> {
        if self.process.borrow().is_some() {
            self.write(Message::new(b'D').reference(&reference))
                .map_err(Error::external)?;
        }
        let lease = Lease {
            host: Rc::downgrade(self),
            reference: Some(reference),
        };
        let call = lua.create_function(move |lua, arguments: MultiValue| {
            let host = lease.host.upgrade();
            let (Some(host), Some(reference)) = (host, &lease.reference) else {
                return Err(super::natives::references::unknown_reference());
            };
            let payload = messagepack::pack_for(lua, arguments)?;
            match host.call(reference, &payload)?.as_deref() {
                None | Some([0xc0]) => Err(super::natives::references::unknown_reference()),
                Some([]) => Ok(MultiValue::new()),
                Some(result) => messagepack::unpack_values(lua, result),
            }
        })?;
        builtin::load!(lua, "C# callback", include_str!("csharp/callback.lua"))?.call(call)
    }
}

struct Lease {
    host: Weak<Host>,
    reference: Option<ForeignReference>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(host) = self.host.upgrade()
            && let Some(reference) = self.reference.take()
        {
            host.release(reference);
        }
    }
}

fn number(value: &Value) -> f32 {
    match value {
        Value::Number(value) => *value as f32,
        Value::Integer(value) => *value as f32,
        _ => 0.0,
    }
}

fn failure(message: &str) -> Message {
    Message::new(b'r').raw(&[0]).bytes(message.as_bytes())
}

fn native_error(error: &Error) -> String {
    let mut error = error;
    while let Error::CallbackError { cause, .. } = error {
        error = cause;
    }
    let text = match error {
        Error::RuntimeError(text) => text.clone(),
        error => error.to_string(),
    };
    let text = text.lines().next().unwrap_or_default();
    match text
        .strip_prefix("native ")
        .and_then(|text| text.split_once(": "))
    {
        Some((_, reason)) => reason.to_owned(),
        None => text.to_owned(),
    }
}

fn log(channel: Rc<str>, text: &[u8]) {
    let text = String::from_utf8_lossy(text);
    if text.starts_with("Creating script environments for ") {
        return;
    }
    for line in text.lines() {
        match channel.strip_prefix("script:") {
            Some(name) => crate::console::script(name, line),
            None => crate::console::line(&channel, format_args!("{line}"), false),
        }
    }
}
