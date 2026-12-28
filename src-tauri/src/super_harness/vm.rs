//! A fresh WebAssembly instance per question. Only validated module code is
//! shared. No WASI implementation is linked. A single permit bounds the
//! aggregate memory of concurrent calls without queuing model requests.
use std::sync::{LazyLock, Mutex};
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

static MODULE: LazyLock<Option<Module>> = LazyLock::new(|| {
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    Module::new(&engine, include_bytes!("python.wasm").as_slice()).ok()
});
static ACTIVE: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy)]
pub(super) enum Output {
    Printed,
    Value,
    Literal,
}

pub(super) fn evaluate(code: &str, mode: Output) -> Option<String> {
    if code.len() > 4352 || code.is_empty() || code.contains('\0') {
        return None;
    }
    if code
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| {
            matches!(
                word,
                "random"
                    | "uuid"
                    | "time"
                    | "datetime"
                    | "secrets"
                    | "os"
                    | "sys"
                    | "hash"
                    | "id"
                    | "open"
                    | "input"
                    | "exec"
                    | "eval"
                    | "__import__"
            )
        })
    {
        return None;
    }
    // Rust tests exercise several routes concurrently. Serialize those
    // calls for deterministic assertions. Live requests never queue here.
    #[cfg(test)]
    let _permit = ACTIVE.lock().ok()?;
    #[cfg(not(test))]
    let _permit = ACTIVE.try_lock().ok()?;
    let module = MODULE.as_ref()?;
    let engine = module.engine();
    let limits = StoreLimitsBuilder::new()
        .memory_size(24 * 1024 * 1024)
        .instances(1)
        .memories(1)
        .tables(1)
        .build();
    let mut store = Store::new(engine, limits);
    store.limiter(|limits| limits);
    store.set_fuel(25_000_000).ok()?;
    let mut linker = Linker::<StoreLimits>::new(engine);
    for import in module.imports() {
        if import.module() != "wasi_snapshot_preview1" {
            return None;
        }
        let ty = import.ty().func()?.clone();
        // Fixed guest clock and deterministic seed bytes. Rust's WASI startup
        // needs these, but neither can observe anything on the host.
        match import.name() {
            "random_get" => {
                linker
                    .func_wrap(
                        import.module(),
                        import.name(),
                        |mut caller: wasmi::Caller<'_, StoreLimits>, start: i32, n: i32| -> i32 {
                            let Some(mem) =
                                caller.get_export("memory").and_then(|e| e.into_memory())
                            else {
                                return 1;
                            };
                            if !(0..=256).contains(&n) {
                                return 1;
                            }
                            if mem
                                .write(&mut caller, start as usize, &[42u8; 256][..n as usize])
                                .is_err()
                            {
                                return 1;
                            }
                            0
                        },
                    )
                    .ok()?;
            }
            "clock_time_get" => {
                linker
                    .func_wrap(
                        import.module(),
                        import.name(),
                        |mut caller: wasmi::Caller<'_, StoreLimits>,
                         _: i32,
                         _: i64,
                         dst: i32|
                         -> i32 {
                            let Some(mem) =
                                caller.get_export("memory").and_then(|e| e.into_memory())
                            else {
                                return 1;
                            };
                            i32::from(mem.write(&mut caller, dst as usize, &[0; 8]).is_err())
                        },
                    )
                    .ok()?;
            }
            _ => {
                linker
                    .func_new(import.module(), import.name(), ty, |_, _, _| {
                        Err(wasmi::Error::new("guest I/O denied"))
                    })
                    .ok()?;
            }
        }
    }
    let guest = linker.instantiate_and_start(&mut store, module).ok()?;
    let memory = guest.get_memory(&store, "memory")?;
    let ptr = guest
        .get_typed_func::<(), i32>(&store, "buffer")
        .ok()?
        .call(&mut store, ())
        .ok()? as usize;
    memory.write(&mut store, ptr, code.as_bytes()).ok()?;
    let n = guest
        .get_typed_func::<(i32, i32), i32>(&store, "solve")
        .ok()?
        .call(&mut store, (code.len() as i32, mode as i32))
        .ok()? as usize;
    if !(1..=1024).contains(&n) {
        return None;
    }
    let mut raw = vec![0; n];
    memory.read(&store, ptr, &mut raw).ok()?;
    let answer = String::from_utf8(raw).ok()?;
    (!answer
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t'))
    .then_some(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated() {
        let run = |code, mode| evaluate(code, mode);
        assert!(MODULE.is_some());
        assert_eq!(
            run("print(sum(i*i for i in range(8)))", Output::Printed).as_deref(),
            Some("140")
        );
        assert_eq!(
            run("x = 'ok'\nx.upper()", Output::Literal).as_deref(),
            Some("'OK'")
        );
        assert_eq!(run("x", Output::Value), None);
        assert_eq!(run("1/0", Output::Value), None);
        assert_eq!(run("open('Cargo.toml').read()", Output::Value), None);
        assert_eq!(run("while True: pass", Output::Printed), None);
        assert_eq!(run("print('X'*4096)", Output::Printed), None);
        assert_eq!(run("6*7", Output::Value).as_deref(), Some("42"));
    }
}
