use mlua::debug::DebugEvent;

use super::*;

#[test]
fn math_library_accepts_numbers_and_preserves_argument_conversion() -> Result<()> {
    let lua = new_vm()?;
    lua.load(
        r#"
            assert(math.sqrt(9, false) == 3.0 and math.type(math.sqrt(9)) == "float")
            assert(math.sqrt("0x10") == 4.0)
            assert(math.floor("-1.25") == -2 and math.ceil(-1.25) == -1)
            assert(math.floor(math.maxinteger) == math.maxinteger)
            assert(math.floor(math.huge) == math.huge)
            assert(1 / math.sqrt(-0.0) == -math.huge)
            local nan = math.sqrt(-1)
            assert(nan ~= nan)
            local sqrt, floor = math.sqrt, math.floor
            for _, value in ipairs({0.0, -0.0, -1.25, 1.25, -2.0, -1e-300, -0x1p63,
                                    -0x1.0000000000001p63, 0x1.fffffffffffffp62, 0x1p63,
                                    math.huge, -math.huge, nan}) do
                local fast = floor(value)
                local regular = floor(value, false)
                assert(math.type(fast) == math.type(regular))
                assert(fast == regular or (fast ~= fast and regular ~= regular))
            end
            local function evaluate(value)
                return math.floor(math.sqrt(value)) + 1
            end
            assert(evaluate(16) == 5)
            math.sqrt = function(value) return value + 1.5 end
            assert(evaluate(16) == 18)
            math.floor = function(value) return value * 2 end
            assert(evaluate(16) == 36)
            math.sqrt, math.floor = sqrt, floor
        "#,
    )
    .exec()?;
    for call in ["math.sqrt()", "math.sqrt({})", "math.floor(false)"] {
        let error = lua.load(call).exec().expect_err("invalid math argument");
        assert!(error.to_string().contains("number expected"));
    }
    Ok(())
}

#[test]
fn consecutive_arithmetic_preserves_count_hook_positions() -> Result<()> {
    fn run(interval: u32, trace_lines: bool) -> Result<Vec<(Option<usize>, i64)>> {
        let lua = Lua::new();
        lua.globals().set("observed", 0)?;
        let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = observations.clone();
        let mut triggers = HookTriggers::new().every_nth_instruction(interval);
        if trace_lines {
            triggers = triggers.every_line();
        }
        lua.set_hook(triggers, move |lua, debug| {
            if debug.event() == DebugEvent::Count {
                observed
                    .borrow_mut()
                    .push((debug.current_line(), lua.globals().get("observed")?));
            }
            Ok(VmState::Continue)
        })?;
        let result = lua
            .load(
                r#"
                    local sum = -7500000000
                    for i = 1, 41 do
                        sum = (sum + i * 31) % 5000000003
                        observed = sum
                    end
                    return sum
                    "#,
            )
            .eval::<i64>()?;
        assert_eq!(result, 2_500_026_697);
        let observations = observations.borrow().clone();
        assert!(!observations.is_empty());
        Ok(observations)
    }

    for interval in 1..=16 {
        assert_eq!(
            run(interval, false)?,
            run(interval, true)?,
            "interval {interval}"
        );
    }
    Ok(())
}

#[test]
fn numeric_loop_batches_preserve_count_hook_locals() -> Result<()> {
    type Frame = (Option<usize>, [Option<(bool, u64)>; 10]);

    fn run(
        source: &str,
        interval: u32,
        trace_calls: bool,
        replace_math: bool,
    ) -> Result<(i64, Vec<Frame>)> {
        let lua = Lua::new();
        let reserve_callback_error = lua.create_function(|_, ()| Ok(()))?;
        reserve_callback_error.call::<()>(())?;
        if replace_math {
            lua.load("original_sqrt = math.sqrt; replacement_sqrt = function(n) return n + 4 end")
                .exec()?;
        }
        let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = observations.clone();
        let mut triggers = HookTriggers::new().every_nth_instruction(interval);
        if trace_calls {
            triggers = triggers.on_calls();
        }
        lua.set_hook(triggers, move |lua, debug| {
            if debug.event() == DebugEvent::Count {
                let values = lua.exec_raw_lua(|raw| unsafe {
                    use mlua::ffi;

                    let state = raw.state();
                    let mut frame = std::mem::MaybeUninit::uninit();
                    if ffi::lua_getstack(state, 0, frame.as_mut_ptr()) == 0 {
                        return [None; 10];
                    }
                    std::array::from_fn(|index| {
                        let name = ffi::lua_getlocal(state, frame.as_ptr(), index as i32 + 1);
                        if name.is_null() {
                            return None;
                        }
                        let name = std::ffi::CStr::from_ptr(name).to_bytes();
                        let value = if name == b"(temporary)" {
                            None
                        } else if ffi::lua_isinteger(state, -1) != 0 {
                            Some((true, ffi::lua_tointeger(state, -1) as u64))
                        } else if ffi::lua_type(state, -1) == ffi::LUA_TNUMBER {
                            Some((false, ffi::lua_tonumber(state, -1).to_bits()))
                        } else {
                            None
                        };
                        ffi::lua_pop(state, 1);
                        value
                    })
                });
                observed.borrow_mut().push((debug.current_line(), values));
                if replace_math {
                    let name = match observed.borrow().len() {
                        3 => Some("replacement_sqrt"),
                        6 => Some("original_sqrt"),
                        _ => None,
                    };
                    if let Some(name) = name {
                        let math: mlua::Table = lua.globals().get("math")?;
                        math.raw_set("sqrt", lua.globals().get::<Function>(name)?)?;
                    }
                }
            }
            Ok(VmState::Continue)
        })?;
        let result = lua.load(source).eval::<i64>()?;
        let observations = observations.borrow().clone();
        Ok((result, observations))
    }

    for source in [
        "local sum = 3\nfor i = 1, 2000 do\n sum = (sum + i * 31) % 739\nend\nreturn sum",
        "local values = {11, 23}\nlocal sum = 0\nfor i = 1, 400 do\n sum = (sum + values[i % 2 + 1]) % 997\nend\nfor i = 1, 500 do\n sum = (sum + math.floor(math.sqrt(i % 39))) % 997\nend\nreturn sum",
        "local sum = 0\nfor i = 1, 200 do\n for j = 1, 5 do\n sum = (sum + math.abs(i - j)) % 997\n end\nend\nreturn sum",
        "local sum = -7\nfor i = 2000, -2000, -7 do\n sum = (i * -19 + sum) % 97\nend\nreturn sum",
        "local sum = math.maxinteger\nfor i = 1, 500, 3 do\n sum = (sum + i * 7456758678679864752) % 5000000003\nend\nreturn sum",
        "local sum = 2.5\nfor i = 1, 200 do\n sum = (sum + i * 4) % 997\nend\nreturn math.floor(sum)",
        "local sum = 0\nfor i = 1.5, 200 do\n sum = (sum + i * 4) % 997\nend\nreturn math.floor(sum)",
        "local sum = 0\nfor i = -600, 600, 3 do\n sum = (sum + math.floor(math.sqrt((i % 31)^2 + (i % 59)^2) * 4) + ((i * 81) ~ (i >> 2))) % 1699\nend\nreturn sum",
        "local sum = 0\nfor i = 1, 600 do\n sum = (sum + math.floor(math.sqrt((i % 17)^2) * 1.5) + (i ~ (i >> 2))) % 4399\nend\nreturn sum",
        "math.sqrt = function(n) return n + 4 end\nlocal sum = 0\nfor i = 1, 600 do\n sum = (sum + math.floor(math.sqrt((i % 17)^2) * 1.5) + (i ~ (i >> 2))) % 4399\nend\nreturn sum",
        "local original = math\nmath = setmetatable({}, {__index = original})\nlocal sum = 0\nfor i = 1, 600 do\n sum = (sum + math.floor(math.sqrt((i % 17)^2) * 1.5) + (i ~ (i >> 2))) % 4399\nend\nreturn sum",
        "local sum = 0\nfor i = 1, 600 do\n sum = (sum + math.floor(math.sqrt(i) * 1e40)) % 997\nend\nreturn math.type(sum) == 'float' and 1 or 0",
        "local sum = 2147483645\nfor i = 4294967095, 4294967495, 1 do\n sum = (sum + math.floor(math.sqrt((i % 31)^2 + (i % 65537)^2))) % 2147483647\nend\nreturn sum",
        "local sum = 0\nfor i = -600, -1 do\n sum = (sum + math.floor(math.sqrt((i % 9007199254740997)^2))) % 1699\nend\nreturn sum",
        "local sum = 0\nfor i = 1, 600 do\n local remainder = i % 31\n sum = (sum + math.floor(math.sqrt(remainder^2)) + remainder) % 1699\nend\nreturn sum",
        "local sum = 0.25\nfor i = 1, 600 do\n sum = (math.sqrt((sum % 37)^2) + i) % 1699\nend\nreturn math.floor(sum)",
    ] {
        for interval in [1, 4, 5, 7, 8, 9, 15, 16, 17, 19, 20, 23, 61, 1000, 2047] {
            let (batched, batched_frames) = run(source, interval, false, false)?;
            let (scalar, scalar_frames) = run(source, interval, true, false)?;
            assert_eq!(batched, scalar, "interval {interval}, source {source}");
            assert_eq!(batched_frames.len(), scalar_frames.len());
            for (index, (batched, scalar)) in
                batched_frames.iter().zip(scalar_frames.iter()).enumerate()
            {
                assert_eq!(
                    batched, scalar,
                    "interval {interval}, frame {index}, source {source}"
                );
            }
        }
    }
    let mutable_math = "local sum = 0\nfor i = 1, 1500 do\n sum = (sum + math.floor(math.sqrt(i % 39) * 2.5)) % 997\nend\nreturn sum";
    assert_eq!(
        run(mutable_math, 97, false, true)?,
        run(mutable_math, 97, true, true)?
    );
    Ok(())
}

#[test]
fn numeric_math_calls_expose_call_and_return_hooks() -> Result<()> {
    let lua = Lua::new();
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let observed = events.clone();
    lua.set_hook(HookTriggers::ON_CALLS.on_returns(), move |_, debug| {
        if let Some(name) = debug.names().name
            && matches!(name.as_ref(), "sqrt" | "floor")
        {
            observed
                .borrow_mut()
                .push((name.into_owned(), debug.event()));
        }
        Ok(VmState::Continue)
    })?;
    let result = lua
        .load(
            r#"
                local sum = 0
                for i = 1, 4 do
                    sum = sum + math.floor(math.sqrt(i))
                end
                return sum
                "#,
        )
        .eval::<i64>()?;
    assert_eq!(result, 5);
    let expected = ["sqrt", "floor"]
        .repeat(4)
        .into_iter()
        .flat_map(|name| [DebugEvent::Call, DebugEvent::Ret].map(|event| (name.to_owned(), event)))
        .collect::<Vec<_>>();
    assert_eq!(*events.borrow(), expected);
    Ok(())
}

#[test]
fn counts_instructions_across_chunks_and_metamethod_calls() -> Result<()> {
    let lua = new_limited_vm()?;
    lua.set_app_data(InstructionBudget(Cell::new(HOOK_INTERVAL)));
    lua.load("local total = 0; for _ = 1, 100 do total = total + 1 end; first = total")
        .exec()?;
    let error = lua
        .load(
            r#"
                    local arg = setmetatable({}, { __add = function(_, value)
                        executed = value
                        return 0
                    end })
                    for i = 1, 1000 do
                        local result = arg + i
                    end
                "#,
        )
        .exec()
        .expect_err("instruction budget must carry across Lua chunks");
    assert!(
        format!("{error:#}").contains("Lua instruction budget exceeded"),
        "{error:#}"
    );
    assert_eq!(lua.globals().get::<i64>("first")?, 100);
    assert_eq!(lua.globals().get::<i64>("executed")?, 130);
    Ok(())
}

#[test]
fn merged_instructions_give_the_same_results_as_single_steps() -> Result<()> {
    let script = r#"
local T = setmetatable({10, 20, nil, 40}, {__index = function(_, k) return 'mt' .. tostring(k) end})
local U, holes, text, nothing = {1, 2, 3}, {1, nil, 3}, 'text', nil
local out = {}
local function add(...) out[#out + 1] = table.concat({...}, ',') end
local function read(key) local value = T[key] return tostring(value) end
for _, key in ipairs({1, 2, 3, 4, 5, 0, -1, math.maxinteger, math.mininteger, 1.0, 2.5, 'x'}) do add(read(key)) end
local function own() local a = U[U[1]] local b = U[2] return a, b, U[#U] end
add(own())
local function hole(key) local value = holes[key] return tostring(value) end
add(hole(1), hole(2), hole(9))
local function letter(key) local value = text[key] return tostring(value) end
add(letter(1))
local function missing(key) local value = nothing[key] return value end
add(tostring(select(2, pcall(missing, 1))))
local function compare(x)
    return x < 200, x <= 200, x > 200, x >= 200, 200 < x, 200 <= x, x < -200, x <= -200, x < 5, x >= 5, x == 5
end
for _, x in ipairs({199, 200, 201, -200, -201, 5, 4, 200.0, 199.5, 5.0, math.huge, -math.huge, 0 / 0}) do
    local bits = {compare(x)}
    for i = 1, #bits do bits[i] = bits[i] and '1' or '0' end
    add(table.concat(bits))
end
local object = setmetatable({}, {__lt = function(a) return a == 300 end, __le = function() return true end})
add(tostring(300 < object), tostring(object < 300), tostring(object <= 300))
add(tostring(select(2, pcall(function() return 300 < text end))))
local walk = coroutine.wrap(function() for i = 1, 3 do coroutine.yield(U[i]) end end)
add(walk(), walk(), walk())
local code, left, right = {}, {}, {}
for i = 1, 64 do code[i], left[i], right[i] = i * 7 % 250, i % 9 + 1, i * 3 % 200 end
local function interpret(steps)
    local s, pc, hash = {1, 2, 3, 4, 5, 6, 7, 8, 9}, 1, 0
    for step = 1, steps do
        local o = code[pc]
        local a = left[pc]
        local b = right[pc]
        if o < 120 then
            if o < 60 then s[a] = s[a] + b elseif o <= 90 then s[a] = s[a] ~ b else s[a] = b end
        elseif o >= 180 then
            if o == 200 then hash = hash + 1 elseif o > 230 then s[a] = s[a] % 1009 else s[a] = s[a] - b end
        elseif o <= 150 then s[a] = s[a] * 3 & 0xffff
        else hash = (hash * 31 + s[a]) & 0xffffffff end
        pc = (pc + step) % 64 + 1
    end
    return hash
end
add(interpret(20000))
return table.concat(out, '\n')
"#;
    let run = |single_steps: bool| -> Result<String> {
        let lua = Lua::new();
        if single_steps {
            let triggers = HookTriggers::new().every_nth_instruction(1000);
            lua.set_hook(triggers, |_, _| Ok(VmState::Continue))?;
        }
        Ok(lua.load(script).set_name("=merged").eval()?)
    };
    let merged = run(false)?;
    assert_eq!(merged, run(true)?);
    let lines: Vec<_> = merged.lines().collect();
    assert_eq!(lines[..6], ["10", "20", "mt3", "40", "mt5", "mt0"]);
    assert_eq!(lines[12..15], ["1,2,3", "1,nil,nil", "nil"]);
    assert_eq!(lines[16..19], ["11000000010", "01010100010", "00111100010"]);
    Ok(())
}
