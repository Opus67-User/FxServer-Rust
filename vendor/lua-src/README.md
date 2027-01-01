# Vendored Lua 5.4.9

FxServer-Rust uses the Lua 5.4.9 sources and build helper from the
`lua-src` 551.1.1 crate. The original crates.io archive has SHA-256
`fc850974ab58b3b4bb65ac2415a077861a1c16b087629ee01cd04ccb9c82be61`.
This copy includes the sources for the Lua version selected by the server.
The upstream license and source headers accompany the copy.

In `lua-5.4.9/lvm.c`, the fetch loop handles the most common count-only
hook case inline. Each fetch still decrements the counter and saves the
next instruction pointer. The full hook handler still runs when the
counter expires or the hook mask differs. The build helper marks the
source directory as an input so Cargo recompiles these files after edits.

In `lua-5.4.9/lgc.c`, `__gc` of a table runs only when script code or
`collectgarbage` triggers the collector. Rust code can hold borrows while
it allocates, so its collections put the table back for the next cycle.
Table finalizers do not run when the VM closes. The server calls them
itself when a resource stops: `lua_finalizabletables` puts every table
that has a finalizer into a list, in the order of the original.

`lua_getcaller` in `ldebug.c` moves a `lua_Debug` to the calling frame.
A walk over a deep stack stays linear, since `lua_getstack` starts at
the top each time.

`tostring` and `%p` write a hash of the address in 16 lowercase hex
digits, and a light userdata has no address, as in CfxLua.

`tostring` returns a string argument at once when the metatable of strings
has no `__tostring`.

Errors name a function with several names like CfxLua does, and not by
the random order of the table.

Whole numbers below 1e14 become text without `snprintf`, which takes a
lock and reads the locale on Windows. `string.format` handles a plain `%s`
and `%d` without copying the format first.

The string library has the `blob` functions of CfxLua. A blob is a long
string with contents that can change. It never equals a normal string.

The build helper compiles the library functions and the C interface as
one source file, so the compiler can put the small interface functions
into their callers. The machine, the tables and the collector stay files
of their own, because they got slower when they were part of it.

A vector is a second kind of full userdata (`LUA_VVECTOR`). Equal vectors
are one object, which the state finds in a table next to the one for short
strings, so a new vector needs one small allocation. Vectors that differ
only in the sign of a zero are two objects, but one table key. The virtual machine reads `v.x`, `#v`, `v == w` and does
`+ - * /` itself. Everything else calls the metamethods of the table given
to `lua_setvectormetatable`, which the caller has to keep alive.

The math library reads an already-numeric first argument from its stack
slot. All other inputs use Lua's original conversion and argument errors.

The VM can execute an integer addition and its following positive-constant
remainder together. It still charges both executed instructions and uses
ordinary dispatch when the second instruction would call a hook.
It can also evaluate one-argument numeric calls to the original
`math.floor` and `math.sqrt` functions without creating a C call frame.
Other callable values and call or return hooks use ordinary dispatch.
The numeric floor shortcut truncates a float in the integer range
and subtracts one for a negative fraction. Values outside that range
still use the math library.

Integer numeric loops can batch iterations of an accumulation with a
constant multiplier and a positive constant remainder. The interpreter
checks the loop's register dependencies and operand tags before running
the batch. Each iteration charges four executed instructions. Batches
end before the next count hook and restore the loop, accumulator and
temporary registers before normal dispatch resumes. Other hook masks and
unmatched operands and loop bodies use ordinary dispatch.
The interpreter remembers the last loop that the numeric decoder declined
in the current Lua frame. It continues normal dispatch for that loop and
resets the marker when entering or returning to a Lua function. The marker
holds only an instruction address. It retains no stack slots, table entries
or function values. Insufficient instructions before the next count hook
do not mark a loop as unsupported.
For bounded straight-line numeric loops, the VM can predecode a block
between count hooks. It resolves raw reads and original numeric math
functions for that block, since the optimized operations cannot call
user code or allocate. A guard miss resumes normal dispatch at the
unexecuted instruction. The prototype retains loop control and register
values and charges the original instruction count, including merged
table reads. When a square immediately overwrites a positive-constant
remainder in the same register, the VM can compute both in one step.
It converts the integer remainder to a Lua number before squaring it.
A separate destination keeps both results. A failed integer check
resumes at the remainder instruction.

For a nonnegative dividend and positive divisor that both fit in 32 bits,
the prototype computes the integer quotient with a reciprocal rounded
down at scale 2^32. The approximate quotient is at most one below the
exact quotient, so one conditional subtraction recovers the remainder.
Other operands use Lua's existing remainder implementation.

MSVC has no computed goto, so `LUA_USE_JUMPTABLE` is off there and each
instruction returns to one shared `switch`. In MSVC builds the 18 most
common instructions end with `vmjump`, which holds its own `switch` of
`goto` targets. All 83 instructions with a `switch` of their own took
MSVC more than a minute and a half to compile. Other compilers use the
jump table, and `vmjump` is the same as `vmbreak`.

`OP_GETUPVAL` followed by `OP_GETTABLE` on the same register, and
`OP_LOADI` followed by `OP_LT` or `OP_LE`, run as one step when no hook
is active. The table read needs an existing array element and the
comparison needs two integers. Everything else runs one by one, so
metamethods, errors and debug hooks see the same state as before.

MSVC builds place the integer loop helper, the VM loop and the functions
between them in a `.luavm` section. Their relative alignment then stays
the same when unrelated code changes. The tight integer loop ran 32%
slower when the linker placed it 48 bytes past a cache line.

On 64-bit Windows, `LUAI_TRY` in `ldo.c` clears the frame that `setjmp`
stores. `longjmp` then restores the registers directly, as it does on
Linux. With a frame, Windows walks and unwinds every C and Rust frame in
between for each yield and each error, which took most of the time of a
`Wait`. Rust destructors therefore do not run in frames that a Lua error
jumps over, so such frames must not own anything that needs one.

`lua_loadstatic` loads a chunk that `lua_dump` wrote with
`LUA_DUMPSTATIC`. Its functions run the code and read the line numbers in
place, so all resources share one copy of the built-in Lua files. The
chunk must stay in memory as long as the process. Scripts cannot reach
either function.
