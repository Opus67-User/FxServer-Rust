use std::cell::Cell;

use mlua::{Error, Lua, Result, Table, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::scripting) enum Strings {
    Compat,
    Binary,
    Standard,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::scripting) enum Numbers {
    Integer,
    Float,
    Double,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::scripting) enum Arrays {
    Dense,
    Sparse,
    Map,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::scripting) struct Options {
    pub unsigned: bool,
    pub strings: Strings,
    pub numbers: Numbers,
    pub arrays: Arrays,
    pub empty_array: bool,
    pub sentinel: bool,
    pub ignore_invalid: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            unsigned: true,
            strings: Strings::Compat,
            numbers: Numbers::Double,
            arrays: Arrays::Dense,
            empty_array: true,
            sentinel: false,
            ignore_invalid: false,
        }
    }
}

impl Options {
    pub fn current(lua: &Lua) -> Self {
        lua.app_data_ref::<Cell<Self>>()
            .map(|options| options.get())
            .unwrap_or_default()
    }

    fn store(self, lua: &Lua) {
        lua.app_data_ref::<Cell<Self>>()
            .expect("MessagePack options registered")
            .set(self);
        super::fast::update(lua);
    }

    fn get(self, name: &str) -> Result<bool> {
        Ok(match name {
            "unsigned" => self.unsigned,
            "integer" => self.numbers == Numbers::Integer,
            "float" => self.numbers == Numbers::Float,
            "double" => self.numbers == Numbers::Double,
            "string_compat" => self.strings == Strings::Compat,
            "string_binary" => self.strings == Strings::Binary,
            "empty_table_as_array" => self.empty_array,
            "without_hole" => self.arrays == Arrays::Dense,
            "with_hole" => self.arrays == Arrays::Sparse,
            "always_as_map" => self.arrays == Arrays::Map,
            "small_lua" | "long_double" => false,
            "full64bits" => true,
            "sentinel" => self.sentinel,
            "ignore_invalid" => self.ignore_invalid,
            _ => return Err(invalid_option(name)),
        })
    }

    fn set(&mut self, name: &str, value: Value) -> Result<()> {
        let active = self.get(name)?;
        if matches!(name, "small_lua" | "long_double" | "full64bits") {
            return Ok(());
        }
        let Value::Boolean(enable) = value else {
            return Err(Error::runtime(
                "bad argument #2 to 'msgpack.setoption' (boolean expected)",
            ));
        };
        if !active && !enable {
            return Ok(());
        }
        match name {
            "unsigned" => self.unsigned = enable,
            "integer" if enable => self.numbers = Numbers::Integer,
            "float" if enable => self.numbers = Numbers::Float,
            "integer" | "float" | "double" => self.numbers = Numbers::Double,
            "string_compat" if enable => self.strings = Strings::Compat,
            "string_binary" if enable => self.strings = Strings::Binary,
            "string_compat" | "string_binary" => self.strings = Strings::Standard,
            "empty_table_as_array" => self.empty_array = enable,
            "with_hole" if enable => self.arrays = Arrays::Sparse,
            "always_as_map" if enable => self.arrays = Arrays::Map,
            "without_hole" | "with_hole" | "always_as_map" => self.arrays = Arrays::Dense,
            "sentinel" => self.sentinel = enable,
            "ignore_invalid" => self.ignore_invalid = enable,
            _ => return Err(invalid_option(name)),
        }
        Ok(())
    }
}

fn invalid_option(name: &str) -> Error {
    Error::runtime(format!("invalid option '{name}'"))
}

pub(super) fn register(lua: &Lua, module: &Table) -> Result<()> {
    lua.set_app_data(Cell::new(Options::default()));
    module.raw_set(
        "getoption",
        lua.create_function(|lua, name: String| Options::current(lua).get(&name))?,
    )?;
    module.raw_set(
        "setoption",
        lua.create_function(|lua, (name, value): (String, Value)| {
            let mut options = Options::current(lua);
            options.set(&name, value)?;
            options.store(lua);
            Ok(())
        })?,
    )?;
    for setter in ["set_string", "set_number", "set_integer", "set_array"] {
        module.raw_set(
            setter,
            lua.create_function(move |lua, name: String| {
                let mut options = Options::current(lua);
                match (setter, name.as_str()) {
                    ("set_string", "string") => options.strings = Strings::Standard,
                    ("set_integer", "signed") => options.unsigned = false,
                    ("set_array", "always_as_map") => {
                        options.arrays = Arrays::Map;
                        options.empty_array = false;
                    }
                    ("set_string", "string_binary" | "string_compat")
                    | ("set_integer", "unsigned")
                    | ("set_number", "float" | "double")
                    | ("set_array", "without_hole" | "with_hole") => {
                        options.set(&name, Value::Boolean(true))?
                    }
                    _ => return Err(invalid_option(&name)),
                }
                options.store(lua);
                Ok(())
            })?,
        )?;
    }
    Ok(())
}
