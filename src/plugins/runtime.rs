//! The sandboxed Lua 5.4 VM: a stripped standard library, per-plugin isolated `_ENV`,
//! a `require` confined to the plugin's own directory, and an instruction-count watchdog
//! that aborts runaway plugin code before it can stall the UI.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use mlua::{Function, Lua, LuaOptions, MultiValue, StdLib, Table, Value};

/// The Lua-registry table every plugin callback lives in, keyed by a `u64` id. Rust only
/// ever holds the ids, which are `Copy` and immune to `RegistryKey` ownership issues.
pub const CALLBACK_TABLE: &str = "kern_plugin_callbacks";

/// The budget for interactive callbacks and event handlers.
pub const INTERACTIVE_BUDGET_MS: u64 = 50;
/// The budget for loading and `setup()`, which may legitimately do more work.
pub const SETUP_BUDGET_MS: u64 = 500;
/// Cap on a plugin's Lua heap so a single native allocation (`string.rep`, `table.concat`)
/// cannot exhaust process memory before the instruction watchdog can run.
pub const MAX_PLUGIN_MEMORY_BYTES: usize = 64 * 1024 * 1024;

pub struct Sandbox {
    pub lua: Lua,
    deadline: Rc<Cell<Option<Instant>>>,
}

impl Sandbox {
    pub fn new() -> mlua::Result<Sandbox> {
        let lua = Lua::new_with(
            StdLib::TABLE
                | StdLib::STRING
                | StdLib::MATH
                | StdLib::UTF8
                | StdLib::COROUTINE
                | StdLib::PACKAGE,
            LuaOptions::default(),
        )?;
        lua.set_memory_limit(MAX_PLUGIN_MEMORY_BYTES)?;
        // Defense in depth: none of these libraries are loaded, but nil them explicitly so
        // a future stdlib change can never silently re-expose them.
        let globals = lua.globals();
        for name in ["os", "io", "debug", "dofile", "loadfile"] {
            globals.set(name, Value::Nil)?;
        }
        if let Ok(package) = globals.get::<Table>("package") {
            package.set("loadlib", Value::Nil)?;
            package.set("cpath", "")?;
            package.set("path", "")?;
        }

        let deadline: Rc<Cell<Option<Instant>>> = Rc::new(Cell::new(None));
        let hook_deadline = deadline.clone();
        lua.set_hook(
            mlua::HookTriggers::new().every_nth_instruction(10_000),
            move |_lua, _debug| {
                if let Some(deadline) = hook_deadline.get()
                    && Instant::now() >= deadline
                {
                    return Err(mlua::Error::external(
                        "plugin timeout: execution budget exceeded",
                    ));
                }
                Ok(mlua::VmState::Continue)
            },
        );
        let callbacks = lua.create_table()?;
        lua.set_named_registry_value(CALLBACK_TABLE, callbacks)?;
        Ok(Sandbox { lua, deadline })
    }

    /// Resolves a callback id back to its function, if it is still registered.
    pub fn function_for(&self, id: u64) -> Option<Function> {
        let table: Table = self.lua.named_registry_value(CALLBACK_TABLE).ok()?;
        table.get::<Option<Function>>(id).ok().flatten()
    }

    /// Drops a callback so the Lua side can collect it.
    pub fn clear_function(&self, id: u64) {
        if let Ok(table) = self.lua.named_registry_value::<Table>(CALLBACK_TABLE) {
            let _ = table.set(id, Value::Nil);
        }
    }

    /// Calls a Lua function under a millisecond watchdog budget.
    pub fn call(
        &self,
        function: &Function,
        args: impl mlua::IntoLuaMulti,
        budget_ms: u64,
    ) -> mlua::Result<MultiValue> {
        self.set_budget(budget_ms);
        let result = function.call(args);
        self.clear_budget();
        result
    }

    fn set_budget(&self, ms: u64) {
        self.deadline
            .set(Some(Instant::now() + Duration::from_millis(ms)));
    }

    fn clear_budget(&self) {
        self.deadline.set(None);
    }

    /// An isolated global environment for one plugin: writes stay inside the table, reads
    /// fall through to the shared safe globals, and `require` is confined to `dir`.
    pub fn prepare_env(
        &self,
        ctx: &crate::plugins::api::ApiContext,
        dir: &Path,
    ) -> mlua::Result<Table> {
        let env = self.lua.create_table()?;
        let meta = self.lua.create_table()?;
        meta.set("__index", self.lua.globals())?;
        env.set_metatable(Some(meta));

        // Sandboxed `require`: names are dot-separated identifiers, resolved inside the
        // canonical plugin directory. Anything else (path separators, `..`, absolutes) is
        // rejected before touching the filesystem.
        let canonical = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let loaded = self.lua.create_table()?;
        let env_for_require = env.clone();
        let require =
            self.lua
                .create_function(move |lua, name: String| -> mlua::Result<Value> {
                    let valid = !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
                        && name.split('.').all(|part| !part.is_empty() && part != "-");
                    if !valid {
                        return Err(mlua::Error::external(format!(
                            "require: invalid module name {name:?}"
                        )));
                    }
                    if let Some(hit) = loaded.get::<Option<Value>>(name.clone())? {
                        return Ok(hit);
                    }
                    let rel = name.replace('.', "/");
                    let candidate: PathBuf = canonical.join(format!("{rel}.lua"));
                    let resolved = match candidate.canonicalize() {
                        Ok(path) => path,
                        Err(_) => {
                            return Err(mlua::Error::external(format!(
                                "require: module {name:?} not found"
                            )));
                        }
                    };
                    if !resolved.starts_with(&canonical) {
                        return Err(mlua::Error::external(format!(
                            "require: module {name:?} escapes the plugin directory"
                        )));
                    }
                    let source = std::fs::read_to_string(&resolved).map_err(|err| {
                        mlua::Error::external(format!("require: cannot read {name:?}: {err}"))
                    })?;
                    let chunk = lua
                        .load(&source)
                        .set_name(format!("@{rel}"))
                        .set_environment(env_for_require.clone());
                    let value: Value = chunk.call(Value::Nil)?;
                    loaded.set(name, value.clone())?;
                    Ok(value)
                })?;
        env.set("require", require)?;

        env.set(
            "kern",
            crate::plugins::api::build_kern_table(&self.lua, ctx)?,
        )?;
        Ok(env)
    }

    /// Runs a plugin's entry chunk in its environment under the setup budget. If the chunk
    /// returns a table with `setup`, that is called with the plugin context table.
    pub fn run_source_in_env(
        &self,
        source: &str,
        path: &Path,
        env: Table,
        budget_ms: u64,
    ) -> mlua::Result<()> {
        let name = format!("@{}", path.display());
        let chunk = self.lua.load(source).set_name(&name).set_environment(env);
        self.set_budget(budget_ms);
        let result: mlua::Result<Value> = chunk.eval();
        self.clear_budget();
        let value = result?;
        if let Value::Table(module) = value
            && let Ok(setup) = module.get::<mlua::Function>("setup")
        {
            self.set_budget(budget_ms);
            let call = setup.call::<()>(Value::Nil);
            self.clear_budget();
            call?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox() -> Sandbox {
        Sandbox::new().unwrap()
    }

    fn bare_env(sandbox: &Sandbox) -> Table {
        // A minimal environment like a plugin's, without the kern table.
        let env = sandbox.lua.create_table().unwrap();
        let meta = sandbox.lua.create_table().unwrap();
        meta.set("__index", sandbox.lua.globals()).unwrap();
        env.set_metatable(Some(meta));
        env
    }

    #[test]
    fn dangerous_stdlib_is_absent() {
        let sandbox = sandbox();
        for expr in ["os", "io", "debug", "dofile", "loadfile"] {
            let value: Value = sandbox
                .lua
                .load(format!("return {expr}").as_str())
                .eval()
                .unwrap();
            assert!(matches!(value, Value::Nil), "{expr} must be nil");
        }
        let value: Value = sandbox.lua.load("return package.loadlib").eval().unwrap();
        assert!(matches!(value, Value::Nil), "package.loadlib must be nil");
    }

    #[test]
    fn os_execute_cannot_run() {
        let sandbox = sandbox();
        let result: mlua::Result<Value> = sandbox.lua.load("return os.execute('echo hi')").eval();
        assert!(result.is_err(), "os.execute must fail");
    }

    #[test]
    fn io_open_cannot_run() {
        let sandbox = sandbox();
        let result: mlua::Result<Value> = sandbox.lua.load("return io.open('/etc/passwd')").eval();
        assert!(result.is_err(), "io.open must fail");
    }

    #[test]
    fn string_math_table_are_available() {
        let sandbox = sandbox();
        let value: String = sandbox
            .lua
            .load("return string.format('%d-%s', math.floor(3.7), ('abc'):upper())")
            .eval()
            .unwrap();
        assert_eq!(value, "3-ABC");
    }

    #[test]
    fn watchdog_aborts_infinite_loops() {
        let sandbox = sandbox();
        sandbox.set_budget(INTERACTIVE_BUDGET_MS);
        let start = Instant::now();
        let result: mlua::Result<()> = sandbox.lua.load("while true do end").exec();
        sandbox.clear_budget();
        let elapsed = start.elapsed();
        assert!(result.is_err(), "the infinite loop must be aborted");
        assert!(
            elapsed < Duration::from_millis(150),
            "the watchdog took too long: {elapsed:?}"
        );
        let message = result.err().map(|err| err.to_string()).unwrap_or_default();
        assert!(message.contains("timeout"), "unexpected error: {message}");
    }

    #[test]
    fn finite_loops_complete() {
        let sandbox = sandbox();
        sandbox.set_budget(INTERACTIVE_BUDGET_MS);
        let value: i64 = sandbox
            .lua
            .load("local n = 0 for i = 1, 1000 do n = n + i end return n")
            .eval()
            .unwrap();
        sandbox.clear_budget();
        assert_eq!(value, 500500);
    }

    #[test]
    fn isolated_envs_do_not_clobber_each_other() {
        let sandbox = sandbox();
        let env_a = bare_env(&sandbox);
        let env_b = bare_env(&sandbox);
        sandbox
            .lua
            .load("x = 'a'")
            .set_environment(env_a.clone())
            .exec()
            .unwrap();
        sandbox
            .lua
            .load("x = 'b'")
            .set_environment(env_b.clone())
            .exec()
            .unwrap();
        let a: String = sandbox
            .lua
            .load("return x")
            .set_environment(env_a)
            .eval()
            .unwrap();
        let b: String = sandbox
            .lua
            .load("return x")
            .set_environment(env_b)
            .eval()
            .unwrap();
        assert_eq!(a, "a");
        assert_eq!(b, "b");
        let global: Value = sandbox.lua.load("return x").eval().unwrap();
        assert!(matches!(global, Value::Nil), "globals must stay clean");
    }
}
