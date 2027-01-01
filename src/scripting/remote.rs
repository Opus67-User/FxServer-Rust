pub(super) mod channel;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    io::{self, BufReader, Read, Write},
    path::Path,
    process::Child,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use mlua::{Error, Function, Lua, MultiValue, Table, Value, WeakLua};

use self::channel::Channel;
use super::{
    messagepack,
    natives::{
        events::Events,
        native_signatures,
        references::{ForeignReference, References},
        vectors::Vector,
    },
    script_host,
};
use crate::escrow::{read_packet, remove_folder};

const TICK: Duration = Duration::from_millis(15);
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const MAX_UNFINISHED_LINE: usize = 64 * 1024;
const MISSING: u32 = u32::MAX;
const TICK_MESSAGE: u8 = b'T';
const REGISTER_EVENT: u64 = 0xd233_a168;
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
    ("TriggerClientEventInRadiusInternal", 5),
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
    ("GetGroundZ", 0x7),
    ("GetPlayersInRadius", 0xf),
    ("HasLineOfSight", 0x3f),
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
    ("SetPlayerDecoy", 0x1c),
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
    ("TriggerClientEventInRadiusInternal", 0x1e),
];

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
            .context("truncated script host message")?;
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
        self.optional()?.context("missing script host value")
    }

    fn name(&mut self) -> Result<Rc<str>> {
        Ok(Rc::from(String::from_utf8_lossy(self.bytes()?).as_ref()))
    }
}

pub(super) struct Process {
    pub(super) child: Option<Child>,
    pub(super) input: Box<dyn Write>,
    pub(super) output: BufReader<Box<dyn Read>>,
    pub(super) scratch: Option<tempfile::TempDir>,
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(scratch) = &self.scratch {
            let _ = remove_folder(scratch.path());
        }
    }
}

struct Connection {
    channel: Option<Channel>,
    process: Process,
}

impl Connection {
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        match &mut self.channel {
            Some(channel) => channel.write_all(message),
            None => self.process.input.write_all(message),
        }
    }

    fn read(&mut self, busy: bool) -> io::Result<Vec<u8>> {
        match &mut self.channel {
            Some(channel) => {
                channel.spin(busy);
                read_packet(channel, MAX_MESSAGE)
            }
            None => read_packet(&mut self.process.output, MAX_MESSAGE),
        }
    }
}

#[derive(Default)]
pub(super) struct Hosts(RefCell<Vec<Weak<Host>>>);

impl Hosts {
    pub(super) fn add(&self, host: &Rc<Host>) {
        self.0.borrow_mut().push(Rc::downgrade(host));
    }

    pub(super) fn find(&self, resource: &str) -> Option<Rc<Host>> {
        let hosts = self.0.borrow();
        let mut running = hosts.iter().filter_map(Weak::upgrade);
        running.find(|host| host.lua(resource).is_some())
    }
}

pub(super) struct Script<'a> {
    pub(super) name: &'a str,
    pub(super) root: &'a Path,
    pub(super) metadata: &'a [(String, String)],
    pub(super) runs: bool,
}

struct Vm {
    lua: WeakLua,
    invoke: Function,
    results: HashMap<u8, Value>,
    int_pointer: Function,
    float_pointer: Function,
}

type Launch = Box<dyn Fn() -> Result<Process>>;
pub(super) type Print = Rc<dyn Fn(&str, &str)>;

pub(super) struct Host {
    own: Weak<Self>,
    label: &'static str,
    launch: Launch,
    print: Print,
    unfinished: RefCell<HashMap<Rc<str>, String>>,
    printed: RefCell<Vec<(Rc<str>, String)>>,
    events: Rc<Events>,
    references: Rc<References>,
    signatures: HashMap<u64, Signature>,
    process: RefCell<Option<Connection>>,
    vms: RefCell<HashMap<Rc<str>, Rc<Vm>>>,
    started: RefCell<HashSet<Rc<str>>>,
    released: RefCell<Vec<ForeignReference>>,
    generation: Cell<u64>,
    next_tick: Cell<Instant>,
    worker: Cell<u32>,
}

impl Host {
    pub(super) fn new(
        label: &'static str,
        launch: Launch,
        print: Print,
        events: Rc<Events>,
        references: Rc<References>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|own| Self {
            own: own.clone(),
            label,
            launch,
            print,
            unfinished: RefCell::default(),
            printed: RefCell::default(),
            events,
            references,
            signatures: signatures(),
            process: RefCell::default(),
            vms: RefCell::default(),
            started: RefCell::default(),
            released: RefCell::default(),
            generation: Cell::default(),
            next_tick: Cell::new(Instant::now()),
            worker: Cell::default(),
        })
    }

    fn stopped(&self) -> String {
        format!("the {} host is not running", self.label)
    }

    fn write(&self, mut message: Message) -> Result<()> {
        crate::contained_file::changed();
        let size = (message.0.len() - 4) as u32;
        message.0[..4].copy_from_slice(&size.to_le_bytes());
        let mut process = self.process.borrow_mut();
        let process = process.as_mut().with_context(|| self.stopped())?;
        Ok(process.write(&message.0)?)
    }

    fn send(&self, message: Message) -> Result<()> {
        let released = std::mem::take(&mut *self.released.borrow_mut());
        for reference in released {
            self.write(Message::new(b'R').reference(&reference))?;
        }
        let generation = self.references.generation();
        let known = self.generation.replace(generation);
        if known != generation {
            for (name, instance) in self.references.runtimes_since(known, self.label) {
                let runtime = Message::new(b'P').bytes(name.as_bytes());
                self.write(runtime.raw(&instance.to_le_bytes()))?;
            }
        }
        self.write(message)
    }

    fn request(&self, message: Message) -> Result<Vec<u8>> {
        let busy = message.0[4] != TICK_MESSAGE;
        let result = self.send(message).and_then(|()| self.wait(busy));
        if result.is_err()
            && let Some(mut connection) = self.process.borrow_mut().take()
        {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(child) = &mut connection.process.child
                && let Ok(Some(status)) = child.try_wait()
            {
                return result.with_context(|| format!("{} host {status}", self.label));
            }
        }
        result
    }

    fn wait(&self, mut busy: bool) -> Result<Vec<u8>> {
        loop {
            let mut message = {
                let mut process = self.process.borrow_mut();
                let process = process.as_mut().with_context(|| self.stopped())?;
                process
                    .read(busy)
                    .with_context(|| format!("the {} host stopped", self.label))?
            };
            busy = true;
            let mut reader = Reader(&message);
            let kind = reader.byte()?;
            let host_waits = !matches!(kind, b'L' | b'd' | b'x' | b'i');
            if host_waits {
                self.deliver_output();
            }
            match kind {
                b'r' => {
                    message.remove(0);
                    return Ok(message);
                }
                b'L' => self.log(reader.name()?, reader.bytes()?),
                b'N' => {
                    let reply = self.native(&mut reader)?;
                    self.send(reply)?;
                }
                b'c' => {
                    let caller = reader.name()?;
                    let _caller = (!script_host::is_active(&caller))
                        .then(|| script_host::enter_name(&caller));
                    let result = self.references.invoke_raw(reader.bytes()?, reader.bytes()?);
                    let result = result.unwrap_or_else(|error| {
                        crate::console::error!(
                            "{} function reference failed: {error:#}",
                            self.label
                        );
                        None
                    });
                    self.send(Message::new(b'r').optional(result.as_deref()))?;
                }
                b'i' => {
                    let (name, instance) = (reader.name()?, reader.number()? as i32);
                    self.references.add_foreign(self.label, name, instance);
                }
                b'd' => self.references.retain_raw(reader.bytes()?)?,
                b'x' => self.references.release_raw(reader.bytes()?)?,
                _ => bail!("invalid {} host message", self.label),
            }
        }
    }

    fn log(&self, channel: Rc<str>, text: &[u8]) {
        let text = String::from_utf8_lossy(text);
        let reported_by_the_server = [
            "Creating script environments for ",
            "Started resource ",
            "Stopping resource ",
        ];
        if reported_by_the_server
            .iter()
            .any(|line| text.starts_with(line))
        {
            return;
        }
        let mut unfinished = self.unfinished.borrow_mut();
        let line = unfinished.entry(Rc::clone(&channel)).or_default();
        line.push_str(&text);
        if line.len() < MAX_UNFINISHED_LINE && !line.ends_with('\n') {
            return;
        }
        let mut line = std::mem::take(line);
        drop(unfinished);
        if !line.ends_with('\n') {
            line.push('\n');
        }
        self.printed.borrow_mut().push((channel, line));
    }

    fn deliver_output(&self) {
        for (channel, line) in self.printed.take() {
            (self.print)(&channel, &line);
        }
    }

    fn native(&self, reader: &mut Reader<'_>) -> Result<Message> {
        let resource = reader.name()?;
        let hash = reader.word()?;
        let signature = self
            .signatures
            .get(&hash)
            .context("unknown native call from a script host")?;
        let vm = {
            let vms = self.vms.borrow();
            vms.get(&resource).or_else(|| vms.values().next()).cloned()
        };
        let running = vm.and_then(|vm| {
            let lua = vm.lua.try_upgrade()?;
            Some((vm, lua))
        });
        let Some((vm, lua)) = running else {
            return Ok(failure("The resource is not running"));
        };
        let _caller =
            (!script_host::is_active(&resource)).then(|| script_host::enter_name(&resource));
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
                self.events.register_host(resource, event, self.own.clone());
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
                    .and_then(Vector::read)
                    .ok_or_else(|| Error::runtime("expected a vector result"))?;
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

    fn connect(&self) -> Result<()> {
        if self.process.borrow().is_some() {
            return Ok(());
        }
        let process = (self.launch)()?;
        self.process.replace(Some(Connection {
            channel: None,
            process,
        }));
        self.generation.set(0);
        let shared = self.share();
        if shared.is_err() {
            self.process.take();
        }
        shared.with_context(|| format!("connecting to the {} host", self.label))
    }

    fn share(&self) -> Result<()> {
        let mut natives = Message::new(b'H').number(self.signatures.len() as u32);
        for (hash, signature) in &self.signatures {
            natives = natives
                .raw(&hash.to_le_bytes())
                .bytes(signature.arguments.as_bytes())
                .raw(&[signature.result]);
        }
        natives.0.remove(4);
        self.write(natives)?;
        let worker = Reader(&self.wait(false)?).number()?;
        self.worker.set(worker);
        if !cfg!(windows) {
            return Ok(());
        }
        let (channel, handles) = Channel::open(worker).context("sharing memory")?;
        let message = handles.iter().fold(Message::new(b'M'), |message, handle| {
            message.raw(&handle.to_le_bytes())
        });
        self.write(message)?;
        self.wait(false)?;
        if let Some(connection) = &mut *self.process.borrow_mut() {
            connection.channel = Some(channel);
        }
        Ok(())
    }

    pub(super) fn library(&self, name: &str, root: &Path) -> Result<()> {
        self.connect()?;
        let root = portable(root)?;
        let library = Message::new(b'F')
            .bytes(name.as_bytes())
            .bytes(root.as_bytes());
        self.write(library)
    }

    pub(super) fn start(&self, script: &Script<'_>, lua: Option<&Lua>) -> Result<()> {
        let name = script.name;
        let _watch = crate::watchdog::resource(name, || format!("{} start", self.label));
        self.connect()?;
        if let Some(lua) = lua {
            self.vms
                .borrow_mut()
                .insert(Rc::from(name), Rc::new(Vm::new(lua)?));
        }
        let mut message = Message::new(b'S')
            .bytes(name.as_bytes())
            .raw(&[u8::from(script.runs)])
            .bytes(portable(script.root)?.as_bytes())
            .number(script.metadata.len() as u32);
        for (key, value) in script.metadata {
            message = message.bytes(key.as_bytes()).bytes(value.as_bytes());
        }
        let reply = self.request(message)?;
        let mut reader = Reader(&reply);
        if reader.byte()? == 0 {
            self.vms.borrow_mut().remove(name);
            bail!(
                "the {} host could not start the resource. {}",
                self.label,
                String::from_utf8_lossy(reader.bytes()?)
            );
        }
        self.started.borrow_mut().insert(Rc::from(name));
        Ok(())
    }

    pub(super) fn stop(&self, name: &str) {
        let started = self.started.borrow_mut().remove(name);
        if started
            && self.process.borrow().is_some()
            && let Err(error) = self.request(Message::new(b'X').bytes(name.as_bytes()))
        {
            crate::console::error!("Could not stop {} resource {name}: {error:#}", self.label);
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
        let _watch = crate::watchdog::resource("script host", || format!("{} tick", self.label));
        let Err(error) = self.request(Message::new(TICK_MESSAGE)) else {
            return Vec::new();
        };
        crate::console::error!("{} resources stopped: {error:#}", self.label);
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
        let _entered = script_host::enter_name(&Rc::from(resource));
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

    pub(super) fn process(&self) -> Option<u32> {
        self.process.borrow().as_ref().map(|_| self.worker.get())
    }

    pub(super) fn lua(&self, resource: &str) -> Option<Lua> {
        self.vms.borrow().get(resource)?.lua.try_upgrade()
    }

    pub(super) fn call(
        &self,
        reference: &ForeignReference,
        payload: &[u8],
    ) -> mlua::Result<Option<Vec<u8>>> {
        let _entered = script_host::enter_name(&reference.resource);
        let reply = self
            .request(Message::new(b'C').reference(reference).bytes(payload))
            .map_err(Error::external)?;
        let value = Reader(&reply).optional().map_err(Error::external)?;
        Ok(value.map(<[u8]>::to_vec))
    }

    pub(super) fn release(&self, reference: ForeignReference) {
        self.released.borrow_mut().push(reference);
    }

    pub(super) fn retain(&self, reference: &ForeignReference) -> mlua::Result<()> {
        if self.process.borrow().is_some() {
            self.write(Message::new(b'D').reference(reference))
                .map_err(Error::external)?;
        }
        Ok(())
    }
}

impl Vm {
    fn new(lua: &Lua) -> Result<Self> {
        let citizen: Table = lua.globals().raw_get("Citizen")?;
        let marker = |name: &str| citizen.raw_get::<Function>(name)?.call::<Value>(());
        Ok(Self {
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
        })
    }
}

fn portable(root: &Path) -> Result<String> {
    let root = root.to_str().context("invalid resource path")?;
    Ok(root
        .strip_prefix(r"\\?\")
        .unwrap_or(root)
        .replace('\\', "/"))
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
