use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet},
    ffi::{CStr, c_int},
    mem::MaybeUninit,
    sync::Arc,
    time::Instant,
};

use mlua::{Lua, ffi};

use super::{CATEGORY, Event, MAX_LABEL_BYTES, MAX_OPEN_SPANS, MAX_TRACE_EVENTS};

const FIRST_THREAD: u32 = 3;
const EVERY_RESOURCE: &str = "*";

unsafe extern "C" {
    fn fxserver_frame(call: *const ffi::lua_Debug) -> usize;
}

thread_local! {
    static SELECTED: Cell<bool> = const { Cell::new(false) };
    static RECORDER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
}

struct Recorder {
    start: Instant,
    resource: String,
    threads: BTreeMap<String, u32>,
    names: HashSet<Arc<str>>,
    events: Vec<Event>,
    open: usize,
    running: Vec<Option<Running>>,
}

struct Running {
    thread: u32,
    routines: Vec<Routine>,
}

struct Routine {
    state: usize,
    scopes: Vec<Scope>,
}

struct Scope {
    frame: usize,
    name: Option<Arc<str>>,
}

pub(super) fn begin(start: Instant, resource: &str) {
    RECORDER.set(Some(Recorder {
        start,
        resource: resource.to_owned(),
        threads: BTreeMap::new(),
        names: HashSet::new(),
        events: Vec::new(),
        open: 0,
        running: Vec::new(),
    }));
    SELECTED.set(true);
}

pub(super) fn finish() -> Vec<Event> {
    SELECTED.set(false);
    let Some(mut recorder) = RECORDER.take() else {
        return Vec::new();
    };
    while !recorder.running.is_empty() {
        recorder.leave();
    }
    let mut events: Vec<_> = recorder
        .threads
        .iter()
        .map(|(name, thread)| Event::metadata("thread_name", name, *thread))
        .collect();
    events.append(&mut recorder.events);
    events
}

pub(super) fn count() -> usize {
    RECORDER.with_borrow(|recorder| recorder.as_ref().map_or(0, |found| found.events.len()))
}

pub(crate) fn selected() -> bool {
    SELECTED.get()
}

pub(crate) fn enter(lua: Option<&Lua>, resource: &str) {
    let profiled = RECORDER.with_borrow_mut(|recorder| {
        let Some(recorder) = recorder else {
            return false;
        };
        let wanted = recorder.resource == EVERY_RESOURCE || recorder.resource == resource;
        let running = (wanted && lua.is_some()).then(|| {
            let next = FIRST_THREAD + recorder.threads.len() as u32;
            Running {
                thread: *recorder.threads.entry(resource.to_owned()).or_insert(next),
                routines: Vec::new(),
            }
        });
        let profiled = running.is_some();
        recorder.running.push(running);
        profiled
    });
    if let Some(lua) = lua.filter(|_| profiled) {
        let _ = unsafe { lua.exec_raw::<()>((), watch) };
    }
}

pub(crate) fn leave() {
    RECORDER.with_borrow_mut(|recorder| {
        if let Some(recorder) = recorder {
            recorder.leave();
        }
    });
}

#[unsafe(no_mangle)]
pub(crate) extern "C" fn fxserver_profile_routine(state: *mut ffi::lua_State) {
    watch(state);
}

fn watch(state: *mut ffi::lua_State) {
    if !SELECTED.get() {
        return;
    }
    let profiled = RECORDER.with_borrow(|recorder| {
        recorder
            .as_ref()
            .is_some_and(|recorder| matches!(recorder.running.last(), Some(Some(_))))
    });
    if profiled {
        unsafe {
            ffi::lua_sethook(
                state,
                Some(observe),
                ffi::LUA_MASKCALL | ffi::LUA_MASKRET,
                0,
            )
        };
    }
}

unsafe extern "C-unwind" fn observe(state: *mut ffi::lua_State, call: *mut ffi::lua_Debug) {
    let watched = RECORDER.with(|recorder| {
        let Ok(mut recorder) = recorder.try_borrow_mut() else {
            return true;
        };
        let Some(recorder) = recorder.as_mut() else {
            return false;
        };
        let Some(Some(mut running)) = recorder.running.pop() else {
            return false;
        };
        let now = recorder.start.elapsed().as_micros() as u64;
        unsafe { recorder.observe(&mut running, state, &mut *call, now) };
        recorder.running.push(Some(running));
        true
    });
    if !watched {
        unsafe { ffi::lua_sethook(state, None, 0, 0) };
    }
}

unsafe fn frame_at(state: *mut ffi::lua_State, level: c_int) -> Option<ffi::lua_Debug> {
    let mut frame = MaybeUninit::<ffi::lua_Debug>::zeroed();
    unsafe {
        (ffi::lua_getstack(state, level, frame.as_mut_ptr()) != 0).then(|| frame.assume_init())
    }
}

unsafe fn describe(state: *mut ffi::lua_State, frame: &mut ffi::lua_Debug) -> String {
    unsafe {
        ffi::lua_getinfo(state, c"nS".as_ptr(), frame);
        let text = |pointer: *const std::ffi::c_char| {
            (!pointer.is_null()).then(|| CStr::from_ptr(pointer).to_string_lossy())
        };
        let name = text(frame.name).unwrap_or("?".into());
        let source = text(frame.source).unwrap_or_default();
        let mut label = if source == "=[C]" {
            format!("{name} [C]")
        } else {
            let source = source.strip_prefix(['@', '=']).unwrap_or(&source);
            format!("{name} ({source}:{})", frame.linedefined)
        };
        label.truncate(label.floor_char_boundary(MAX_LABEL_BYTES));
        label
    }
}

impl Recorder {
    unsafe fn observe(
        &mut self,
        running: &mut Running,
        state: *mut ffi::lua_State,
        call: &mut ffi::lua_Debug,
        now: u64,
    ) {
        let thread = running.thread;
        let identity = state as usize;
        let returns = call.event == ffi::LUA_HOOKRET;
        if let Some(index) = running.routines.iter().rposition(|r| r.state == identity) {
            for routine in running.routines.drain(index + 1..).rev() {
                self.close(thread, routine, now);
            }
        } else {
            let mut routine = Routine {
                state: identity,
                scopes: Vec::new(),
            };
            self.open(thread, &mut routine, 0, "Thread", now);
            let mut frames = Vec::new();
            let mut level = c_int::from(!returns);
            while let Some(frame) = unsafe { frame_at(state, level) } {
                frames.push(frame);
                level += 1;
            }
            for mut frame in frames.into_iter().rev() {
                let name = unsafe { describe(state, &mut frame) };
                let identity = unsafe { fxserver_frame(&frame) };
                self.open(thread, &mut routine, identity, &name, now);
            }
            running.routines.push(routine);
        }
        let routine = running.routines.last_mut().expect("observed routine");
        let frame = unsafe { fxserver_frame(call) };
        if returns {
            self.unwind_to(thread, routine, frame, now);
            while routine.scopes.len() > 1
                && routine.scopes.last().is_some_and(|s| s.frame == frame)
            {
                self.close_scope(thread, routine, now);
            }
            return;
        }
        let caller = if call.event == ffi::LUA_HOOKTAILCALL {
            frame
        } else {
            unsafe { frame_at(state, 1).map_or(0, |caller| fxserver_frame(&caller)) }
        };
        self.unwind_to(thread, routine, caller, now);
        let name = unsafe { describe(state, call) };
        self.open(thread, routine, frame, &name, now);
    }

    fn open(&mut self, thread: u32, routine: &mut Routine, frame: usize, name: &str, now: u64) {
        let room = self.events.len() + self.open + 2 <= MAX_TRACE_EVENTS;
        let name = (room && self.open < MAX_OPEN_SPANS).then(|| {
            let name = self.names.get(name).cloned().unwrap_or_else(|| {
                let name: Arc<str> = name.into();
                self.names.insert(name.clone());
                name
            });
            self.events
                .push(Event::new(CATEGORY, name.clone(), "B", now, thread));
            self.open += 1;
            name
        });
        routine.scopes.push(Scope { frame, name });
    }

    fn close_scope(&mut self, thread: u32, routine: &mut Routine, now: u64) {
        if let Some(name) = routine.scopes.pop().and_then(|scope| scope.name) {
            self.open -= 1;
            self.events
                .push(Event::new(CATEGORY, name, "E", now, thread));
        }
    }

    fn unwind_to(&mut self, thread: u32, routine: &mut Routine, frame: usize, now: u64) {
        while routine.scopes.len() > 1 && routine.scopes.last().is_some_and(|s| s.frame != frame) {
            self.close_scope(thread, routine, now);
        }
    }

    fn close(&mut self, thread: u32, mut routine: Routine, now: u64) {
        while !routine.scopes.is_empty() {
            self.close_scope(thread, &mut routine, now);
        }
    }

    fn leave(&mut self) {
        let Some(Some(running)) = self.running.pop() else {
            return;
        };
        let now = self.start.elapsed().as_micros() as u64;
        for routine in running.routines.into_iter().rev() {
            self.close(running.thread, routine, now);
        }
    }
}
