//! The native test host's test-process side (criterion 1b): it writes the Onuri library, the
//! host executable and the stub libraries ([`hostgen`]) to a directory, starts the host through
//! the system's dynamic loader (natively, or under `qemu-aarch64`), and implements the
//! platform model's [`Platform`] over the protocol: every stub call is answered by the same
//! [`World`] that the interpreter and a64-sim run, so the three traces are comparable event
//! by event.
//!
//! Checks the host process adds to the model's:
//! - every stub call reports a 16-byte aligned SP and X18 unchanged;
//! - every call into the library keeps X18, X19–X28, D8–D15 and SP;
//! - each stub call comes from the right thread: the UI thread's id (the one `_start` ran
//!   on) for UI work, and a different thread for a background thread's work;
//! - the process exits with status 0 after the script, and a fault kills it (an access to C
//!   memory the model freed is a real `SIGSEGV`).

#![allow(dead_code)]

pub mod hostgen;

use std::cell::RefCell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use cg_a64::lower::SoImage;
use onuri_interp::ir::Module;
use onuri_interp::native_activity::{
    Args, C, Ev, Foreign, Platform, Reply, SIGNATURES, Script, World, check_callee, check_externs,
    check_start, drive,
};

use crate::android_common::CodeMap;
use crate::so_check::parse;
use hostgen::proto::*;

/// How the host process runs.
#[derive(Clone, Debug)]
pub enum Runner {
    /// The system's dynamic loader on an arm64 Linux machine.
    Native,
    /// `qemu-aarch64` from `PATH` runs the loader (`ONURI_A64_LOADER`, default
    /// `/lib/ld-linux-aarch64.so.1`), with `-L` from `ONURI_QEMU_LD_PREFIX` if set.
    Qemu,
}

impl Runner {
    pub fn name(&self) -> &'static str {
        match self {
            Runner::Native => "native arm64",
            Runner::Qemu => "qemu-aarch64",
        }
    }
}

fn loader() -> String {
    std::env::var("ONURI_A64_LOADER").unwrap_or_else(|_| "/lib/ld-linux-aarch64.so.1".into())
}

/// The files of one run: the library under test, the host and the three stubs.
pub struct Files {
    pub dir: PathBuf,
    pub host: PathBuf,
}

static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn write_files(so: &SoImage, soname: &str) -> Files {
    let k = RUN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("cg-a64-android-native-{}-{k}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(soname), &so.file).unwrap();
    for lib in ["libandroid.so", "liblog.so", "libc.so"] {
        std::fs::write(dir.join(lib), hostgen::stub_lib(lib)).unwrap();
    }
    let host = dir.join("host");
    std::fs::write(&host, hostgen::host_exe(soname)).unwrap();
    Files { dir, host }
}

fn spawn(runner: &Runner, f: &Files) -> Child {
    let mut cmd = match runner {
        Runner::Native => Command::new(loader()),
        Runner::Qemu => {
            let mut c = Command::new("qemu-aarch64");
            if let Ok(p) = std::env::var("ONURI_QEMU_LD_PREFIX") {
                c.arg("-L").arg(p);
            }
            c.arg(loader());
            c
        }
    };
    cmd.arg("--library-path")
        .arg(&f.dir)
        .arg(&f.host)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot start the host through {runner:?}: {e}"))
}

/// The pipe to the host process.
struct Io {
    tx: ChildStdin,
    rx: ChildStdout,
}

impl Io {
    fn send(&mut self, w: &[u64]) -> Result<(), String> {
        let mut b = [0u8; MSG];
        for (k, v) in w.iter().enumerate() {
            b[8 * k..8 * k + 8].copy_from_slice(&v.to_le_bytes());
        }
        self.tx.write_all(&b).map_err(|e| format!("host gone: {e}"))
    }
    fn recv(&mut self) -> Result<[u64; WORDS], String> {
        let mut b = [0u8; MSG];
        self.rx
            .read_exact(&mut b)
            .map_err(|e| format!("host gone: {e}"))?;
        Ok(std::array::from_fn(|k| {
            u64::from_le_bytes(b[8 * k..8 * k + 8].try_into().unwrap())
        }))
    }
    fn read_mem(&mut self, addr: u64, buf: &mut [u8]) -> Result<(), String> {
        for (k, chunk) in buf.chunks_mut(DATA_MAX as usize).enumerate() {
            let at = addr + (k as u64) * DATA_MAX;
            self.send(&[READ, at, chunk.len() as u64])?;
            self.rx
                .read_exact(chunk)
                .map_err(|e| format!("host gone reading {at:#x}: {e}"))?;
        }
        Ok(())
    }
    fn write_mem(&mut self, addr: u64, bytes: &[u8]) -> Result<(), String> {
        for (k, chunk) in bytes.chunks(DATA_MAX as usize).enumerate() {
            let at = addr + (k as u64) * DATA_MAX;
            self.send(&[WRITE, at, chunk.len() as u64])?;
            self.tx
                .write_all(chunk)
                .map_err(|e| format!("host gone writing {at:#x}: {e}"))?;
        }
        Ok(())
    }
    fn ack(&mut self) -> Result<u64, String> {
        let m = self.recv()?;
        if m[0] != ACK {
            return Err(format!("expected ACK, got {m:?}"));
        }
        Ok(m[1])
    }
}

/// A stub call's arguments as the library passed them, and the memory behind them.
struct NativeArgs<'a> {
    io: &'a RefCell<Io>,
    regs: [u64; 8],
    params: &'a [C],
}

impl Foreign for NativeArgs<'_> {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Result<(), String> {
        self.io.borrow_mut().read_mem(addr, buf)
    }
    fn write(&mut self, addr: u64, bytes: &[u8]) -> Result<(), String> {
        self.io.borrow_mut().write_mem(addr, bytes)
    }
}

impl Args for NativeArgs<'_> {
    fn int(&self, i: usize) -> Result<u64, String> {
        Ok(match self.params.get(i) {
            Some(C::I32) => self.regs[i] as u32 as i32 as i64 as u64,
            _ => self.regs[i],
        })
    }
    fn cstr(&self, i: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut at = self.regs[i];
        loop {
            let mut c = [0u8];
            self.read(at, &mut c)?;
            if c[0] == 0 {
                return Ok(out);
            }
            out.push(c[0]);
            at += 1;
            if out.len() > 4096 {
                return Err(format!("argument {i} is not a NUL-terminated string"));
            }
        }
    }
    fn write_out(&mut self, i: usize, bytes: &[u8]) -> Result<(), String> {
        let at = self.regs[i];
        self.write(at, bytes)
    }
    fn read_in(&self, i: usize, n: usize) -> Result<Vec<u8>, String> {
        let mut b = vec![0u8; n];
        self.read(self.regs[i], &mut b)?;
        Ok(b)
    }
}

/// One host process running one library.
pub struct Native {
    child: Child,
    io: RefCell<Io>,
    world: World,
    module: Module,
    code: CodeMap,
    /// Exported symbols at their run-time addresses.
    exports: Vec<(String, u64)>,
    on_create: u64,
    ui_tid: u64,
    /// The thread ids background threads ran on.
    pub bg_tids: Vec<u64>,
    files: Files,
    pub runner: Runner,
}

/// `DONE` of a call or a thread.
struct Done {
    x0: u64,
    flags: u64,
    tid: u64,
}

impl Native {
    pub fn start(
        runner: Runner,
        so: &SoImage,
        soname: &str,
        module: Module,
    ) -> Result<Native, String> {
        let files = write_files(so, soname);
        let mut child = spawn(&runner, &files);
        let io = RefCell::new(Io {
            tx: child.stdin.take().unwrap(),
            rx: child.stdout.take().unwrap(),
        });
        let p = parse(&so.file);
        let sym = |n: &str| p.syms.iter().find(|s| s.name == n).map(|s| s.value);
        let mut n = Native {
            child,
            io,
            world: World::new(),
            module,
            code: CodeMap::new(so, 0),
            exports: Vec::new(),
            on_create: 0,
            ui_tid: 0,
            bg_tids: Vec::new(),
            files,
            runner,
        };
        let hello = match n.io.get_mut().recv() {
            Ok(h) => h,
            Err(e) => return Err(n.died(&e)),
        };
        if hello[0] != HELLO {
            return Err(format!("expected HELLO, got {hello:?}"));
        }
        n.on_create = hello[1];
        n.ui_tid = hello[2];
        // Where the loader put the library: the bound address of `ANativeActivity_onCreate`
        // minus its symbol value.
        let base = hello[1]
            .checked_sub(sym("ANativeActivity_onCreate").ok_or("no ANativeActivity_onCreate")?)
            .ok_or("ANativeActivity_onCreate bound below the library")?;
        n.code = CodeMap::new(so, base);
        n.exports = p
            .syms
            .iter()
            .filter(|s| s.shndx != 0 && !s.name.is_empty())
            .map(|s| (s.name.clone(), base + s.value))
            .collect();
        // The host's C memory, page by page at the model's addresses.
        for (a, len) in World::regions() {
            let start = a & !0xfff;
            let end = (a + len).div_ceil(0x1000) * 0x1000;
            n.io.get_mut().send(&[MAP, start, end - start, MAP_FLAGS])?;
            let r = n.io.get_mut().ack()?;
            if r != start {
                return Err(format!(
                    "mmap of {start:#x} gave {r:#x} (the address is taken, or MAP_FIXED_NOREPLACE is not supported)"
                ));
            }
        }
        World::init_memory(&mut NativeArgs {
            io: &n.io,
            regs: [0; 8],
            params: &[],
        })?;
        Ok(n)
    }

    /// Why the host process stopped answering: its exit status (a signal by name) and what
    /// it wrote to stderr (the loader's errors).
    fn died(&mut self, e: &str) -> String {
        let _ = self.child.kill();
        let status = self.child.wait().ok();
        let mut err = String::new();
        if let Some(mut s) = self.child.stderr.take() {
            let _ = s.read_to_string(&mut err);
        }
        let how = match status {
            Some(st) => {
                use std::os::unix::process::ExitStatusExt;
                match st.signal() {
                    Some(11) => "signal 11 (SIGSEGV)".to_string(),
                    Some(7) => "signal 7 (SIGBUS)".to_string(),
                    Some(s) => format!("signal {s}"),
                    None => format!("exit status {:?}", st.code()),
                }
            }
            None => "unknown status".into(),
        };
        format!(
            "the host process stopped ({e}): {how}; stderr: {}",
            err.trim()
        )
    }

    /// Answers the host process until the call or thread it runs is done.
    fn serve(&mut self) -> Result<Done, String> {
        loop {
            let m = match self.io.get_mut().recv() {
                Ok(m) => m,
                Err(e) => return Err(self.died(&e)),
            };
            match m[0] {
                IMPORT => self.import(&m)?,
                DONE => {
                    return Ok(Done {
                        x0: m[1],
                        flags: m[2],
                        tid: m[3],
                    });
                }
                _ => return Err(format!("unexpected message {m:?}")),
            }
        }
    }

    fn import(&mut self, m: &[u64; WORDS]) -> Result<(), String> {
        let i = m[1] as usize;
        let (name, params, ret) = *SIGNATURES
            .get(i)
            .ok_or_else(|| format!("stub {i} does not exist"))?;
        let (sp, tid, x18) = (m[10], m[11], m[12]);
        if !sp.is_multiple_of(16) {
            return Err(format!("{name} called with SP {sp:#x} not 16-byte aligned"));
        }
        if x18 != X18 {
            return Err(format!(
                "x18 (platform register) changed: {X18:#x} -> {x18:#x} at the call of {name}"
            ));
        }
        // The thread a stub is called on is the one the model expects.
        if self.world.on_background() {
            if tid == self.ui_tid {
                return Err(format!(
                    "{name}: the background thread's call came on the UI thread ({tid})"
                ));
            }
        } else if tid != self.ui_tid {
            return Err(format!(
                "{name}: a UI-thread call came on thread {tid}, not the UI thread ({})",
                self.ui_tid
            ));
        }
        let regs: [u64; 8] = m[2..10].try_into().unwrap();
        let reply = self
            .world
            .call(
                name,
                &mut NativeArgs {
                    io: &self.io,
                    regs,
                    params,
                },
            )
            .expect("a model function")?;
        let r = match reply {
            Reply::Ret(r) => r,
            Reply::Run { start, arg, then } => {
                let v = self.thread(start, arg)?;
                self.world.thread_returned(v)?;
                then
            }
        };
        // Junk above an `int` result, and for `void`.
        let v = match ret {
            C::I32 => JUNK | (r & 0xffff_ffff),
            C::Void => JUNK | 0xdead,
            C::Ptr | C::I64 => r,
        };
        self.io.get_mut().send(&[RET, v])
    }

    fn thread(&mut self, start: u64, arg: u64) -> Result<u64, String> {
        let name = self
            .code
            .fn_at(start)
            .ok_or_else(|| format!("{start:#x} is not a function of the library"))?
            .to_string();
        check_start(&self.module, &name)?;
        self.io.get_mut().send(&[THREAD, start, arg])?;
        let d = self.serve()?;
        if d.flags != 0 {
            return Err(format!(
                "AAPCS64 violation: {} changed across the thread start `{name}`",
                hostgen::proto::flag_names(d.flags).join(", ")
            ));
        }
        if d.tid == self.ui_tid || d.tid == 0 {
            return Err(format!("the background thread ran on thread {}", d.tid));
        }
        self.bg_tids.push(d.tid);
        Ok(d.x0)
    }

    /// Ends the host process: EXIT, then status 0.
    pub fn finish(mut self) -> Result<World, String> {
        self.io.get_mut().send(&[EXIT])?;
        let st = self.child.wait().map_err(|e| e.to_string())?;
        if !st.success() {
            return Err(self.died("after EXIT"));
        }
        Ok(std::mem::take(&mut self.world))
    }

    pub fn dir(&self) -> &Path {
        &self.files.dir
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.files.dir);
    }
}

impl Platform for Native {
    fn world(&mut self) -> &mut World {
        &mut self.world
    }
    fn check_imports(&mut self) -> Result<(), String> {
        check_externs(&self.module)
    }
    fn read_u64(&mut self, addr: u64) -> Result<u64, String> {
        let mut b = [0u8; 8];
        self.io.get_mut().read_mem(addr, &mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn write_u64(&mut self, addr: u64, v: u64) -> Result<(), String> {
        self.io.get_mut().write_mem(addr, &v.to_le_bytes())
    }
    fn dlsym(&mut self, sym: &str) -> Result<u64, String> {
        // The loader bound this one for the host (`R_AARCH64_GLOB_DAT`).
        if sym == "ANativeActivity_onCreate" {
            return Ok(self.on_create);
        }
        Err(format!(
            "the host imports only ANativeActivity_onCreate, not {sym}"
        ))
    }
    fn free(&mut self, addr: u64, len: u64) {
        let start = addr & !0xfff;
        let end = (addr + len).div_ceil(0x1000) * 0x1000;
        // A failure shows at the next exchange.
        let io = self.io.get_mut();
        if io.send(&[UNMAP, start, end - start]).is_ok() {
            let _ = io.ack();
        }
    }
    fn call(&mut self, addr: u64, args: &[u64], sig: (&[C], C)) -> Result<u64, String> {
        let sym = self
            .exports
            .iter()
            .find(|e| e.1 == addr)
            .map(|e| e.0.clone())
            .ok_or_else(|| format!("{addr:#x} is not the address of an export"))?;
        check_callee(&self.module, &sym, sig)?;
        let mut w = vec![CALL, addr];
        for k in 0..8 {
            w.push(args.get(k).copied().unwrap_or(JUNK | 0xa0 | k as u64));
        }
        self.io.get_mut().send(&w)?;
        let d = self.serve()?;
        if d.flags != 0 {
            return Err(format!(
                "AAPCS64 violation: {} changed across the call of {sym}",
                hostgen::proto::flag_names(d.flags).join(", ")
            ));
        }
        if d.tid != self.ui_tid {
            return Err(format!("{sym} returned on thread {}", d.tid));
        }
        Ok(match sig.1 {
            C::I32 => d.x0 as u32 as i32 as i64 as u64,
            C::Ptr | C::I64 => d.x0,
            C::Void => 0,
        })
    }
    fn run_thread(&mut self, start: u64, arg: u64) -> Result<u64, String> {
        self.thread(start, arg)
    }
}

/// Runs `script` on the library `so` in a new host process; gives the trace.
pub fn native_trace(
    runner: &Runner,
    so: &SoImage,
    soname: &str,
    module: Module,
    script: &Script,
) -> Result<Vec<Ev>, String> {
    let mut n = Native::start(runner.clone(), so, soname, module)?;
    drive(&mut n, script)?;
    let w = n.finish()?;
    Ok(w.trace)
}
