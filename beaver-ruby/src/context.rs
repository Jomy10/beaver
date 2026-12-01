use std::mem::MaybeUninit;
use std::ops::{Deref, DerefMut};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::nonpoison::{Mutex, RwLock, RwLockReadGuard};
use std::sync::{Arc, OnceLock, Weak, mpsc, oneshot};
use std::thread::{JoinHandle, ThreadId};

use beaver::{Beaver, BeaverError};
use camino::{Utf8Path, Utf8PathBuf};
use log::*;
use magnus::Module;
use magnus::value::ReprValue;

use crate::{BeaverRubyError, ruby_lib};

type Job = Box<dyn FnOnce() + Send + 'static>;
type JobSender = mpsc::Sender<Job>;
type BvrInit = Arc<Box<dyn Fn(Option<&Utf8Path>) -> Result<Arc<Beaver>, BeaverError> + Send + Sync>>;

pub struct BeaverRubyContext {
    script_file: RwLock<Option<Utf8PathBuf>>,
    base_dir: Utf8PathBuf,
    /// Build directory -> only set once. Can be passed via command line, or in script.
    /// Either way, the first value is passed to initialize beaver.
    build_dir: OnceLock<Utf8PathBuf>,
    get_or_init_bvr: BvrInit,
    ruby_thread: Option<JoinHandle<()>>,
    ruby_thread_id: ThreadId,
    work_tx: Option<JobSender>,
    args: Mutex<Vec<Option<String>>>,
}

static INITIALIZED: AtomicBool = AtomicBool::new(false);
static mut CTX: MaybeUninit<Arc<BeaverRubyContext>> = MaybeUninit::uninit();

#[allow(static_mut_refs)]
pub fn get_ctx<'a>() -> &'a BeaverRubyContext {
    unsafe { CTX.assume_init_ref().as_ref() }
}

#[allow(static_mut_refs)]
pub fn get_ctx_arc() -> Arc<BeaverRubyContext> {
    unsafe { CTX.assume_init_ref().clone() }
}

#[allow(static_mut_refs)]
pub fn get_ctx_weak() -> Weak<BeaverRubyContext> {
    unsafe { Arc::downgrade(CTX.assume_init_ref()) }
}

#[allow(static_mut_refs)]
pub fn get_ctx_maybe_closed<'a>() -> Option<&'a BeaverRubyContext> {
    if INITIALIZED.load(Ordering::Relaxed) {
        Some(get_ctx())
    } else {
        None
    }
}

impl BeaverRubyContext {
    /// initialize ruby
    pub fn new(get_or_init_bvr: BvrInit, base_dir: Utf8PathBuf, build_dir: Option<Utf8PathBuf>, args: impl Iterator<Item = String>) -> Result<Arc<BeaverRubyContext>, BeaverRubyError> {
        if INITIALIZED
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err(BeaverRubyError::AlreadyInitialized);
        }

        let (tx, rx) = mpsc::channel::<Job>();
        let (init_tx, init_rx) = oneshot::channel::<Result<(), BeaverRubyError>>();

        let worker = std::thread::Builder::new()
            .name("beaver-ruby".into())
            .spawn(move || {
                let cleanup = unsafe { magnus::embed::init() };

                let init = catch_unwind(AssertUnwindSafe(|| {
                    let ruby = magnus::Ruby::get()?;
                    ruby.script("beaver");
                    ruby_lib::register(&ruby)?;
                    Ok::<(), BeaverRubyError>(())
                })).unwrap_or_else(|err| Err(BeaverRubyError::panic(err)));
                let failed = init.is_err();
                _ = init_tx.send(init);
                if failed { return; }

                while let Ok(job) = rx.recv() {
                    match catch_unwind(AssertUnwindSafe(job)) {
                        Ok(_) =>  {},
                        Err(err) => error!("{:?}", err)
                    }
                }

                trace!("Closing ruby thread...");
                unsafe { CTX = MaybeUninit::uninit(); }
                drop(cleanup); // ruby can be closed at this point
                INITIALIZED.store(false, Ordering::Release);
            }).map_err(|err| BeaverRubyError::io(err, "while creating ruby worker thread"))?;

        init_rx.recv().expect("ruby thread died during init")?;

        let thread_id = worker.thread().id();
        let ctx = Arc::new(BeaverRubyContext {
            script_file: RwLock::new(None),
            base_dir,
            build_dir: build_dir
                .map(|v| OnceLock::new_init(v))
                .unwrap_or(OnceLock::new()),
            get_or_init_bvr,
            ruby_thread: Some(worker),
            ruby_thread_id: thread_id,
            work_tx: Some(tx),
            args: Mutex::new(args.map(Some).collect())
        });

        unsafe {
            CTX = MaybeUninit::new(ctx.clone());
        }

        return Ok(ctx);
    }

    pub fn close(&mut self) -> Result<JoinHandle<()>, BeaverRubyError> {
        let tx = self.work_tx.take().unwrap();
        let handle = self.ruby_thread.take().unwrap();
        drop(tx);
        Ok(handle)
        // handle.join().map_err(|err| BeaverRubyError::panic(err))
    }

    pub(crate) fn work_tx(&self) -> &JobSender {
        unsafe { self.work_tx.as_ref().unwrap_unchecked() }
    }

    #[allow(unused)]
    pub(crate) fn thread_id(&self) -> ThreadId {
        self.ruby_thread_id
    }

    // pub fn block_on_thread<F, R>(
    //     job_sender: &JobSender,
    //     thread_id: ThreadId,
    //     work: F
    // ) -> R
    //     where F: FnOnce() -> R + Send + 'static,
    //           R: Send + 'static
    // {
    //     if thread_id == std::thread::current().id() {
    //         work()
    //     } else {
    //         let (tx, rx) = oneshot::channel::<R>();
    //         job_sender.send(Box::new(move || _ = tx.send(work()))).unwrap();
    //         return rx.recv().unwrap();
    //     }
    // }

    /// Execute the function on the ruby thread
    pub fn block_on<F, R>(&self, work: F) -> R
        where F: FnOnce() -> R + Send, // We don't require 'static, because we block the current thread until work returns => we can borrow
              R: Send + 'static
    {
        if self.ruby_thread_id == std::thread::current().id() {
            work()
        } else {
            let (tx, rx) = oneshot::channel::<R>();
            let boxed_work: Box<dyn FnOnce() + Send + '_> = Box::new(move|| _ = tx.send(work()));
            // We promise the work can borrow for '_ (for as long as `block_on` runs),
            // beacause we wait on the result of the function. So, we transmute and
            // promise the compiler it's ok
            let static_boxed_work: Box<dyn FnOnce() + Send + 'static> = unsafe { std::mem::transmute(boxed_work) };
            self.work_tx().send(static_boxed_work).unwrap();
            return rx.recv().unwrap();
        }
    }

    /// Execute a ruby script
    pub fn execute_script(&self, file: impl AsRef<Path>) -> Result<(), BeaverRubyError> {
        let file_path = Utf8PathBuf::try_from(std::path::absolute(file)
            .map_err(|err| BeaverRubyError::io(err, "while getting absolute path to beaver script file"))?)?;

        trace!("Executing {file_path:?}");

        let ctx = get_ctx();

        ctx.block_on(|| {
            {
                let mut guard = self.script_file.write();
                *guard = Some(file_path.clone());
            }

            let ruby = magnus::Ruby::get()?;

            ruby.script(file_path.file_name().unwrap_or("beaver"));
            let _: magnus::Value = ruby.module_kernel().funcall("load", (file_path.as_str(),))?;

            {
                let mut guard = self.script_file.write();
                *guard = None;
            }

            flush(ctx)?;

            Ok::<(), BeaverRubyError>(())
        })
    }

    // pub fn chdir<R>(&self, work: impl Fn() -> R) -> Result<R, BeaverRubyError> {
    //     chdir(&self.base_dir, work).map_err(|err| BeaverRubyError::io(err, "while changing directory"))
    // }

    pub fn execute(&self, code: String) -> Result<(), BeaverRubyError> {
        get_ctx().block_on(move || {
            let ruby = magnus::Ruby::get()?;

            ruby.eval::<magnus::Value>(&code)?;

            Ok::<(), BeaverRubyError>(())
        })
    }

    pub(crate) fn set_build_dir(&self, path: Utf8PathBuf) {
        match self.build_dir.set(path) {
            Ok(_) => {},
            Err(p) => debug!("build_dir ignored {}", p),
        }
    }

    pub(crate) fn get_build_dir(&self) -> Result<Utf8PathBuf, BeaverRubyError> {
        match self.build_dir.get() {
            Some(dir) => Ok(self.base_dir.join(dir)),
            None => Ok(self.beaver()
                .map_err(BeaverRubyError::from)?
                .base_build_dir()
                .to_path_buf()),
        }
    }

    pub(crate) fn beaver(&self) -> Result<Arc<Beaver>, BeaverError> {
        (*self.get_or_init_bvr)(self.build_dir.get().as_ref().map(|p| p.as_path()))
    }

    pub(crate) fn weak_beaver(&self) -> Result<Weak<Beaver>, BeaverError> {
        self.beaver().map(|bvr| Arc::downgrade(&bvr))
    }

    pub(crate) fn args(&self) -> impl DerefMut<Target = Vec<Option<String>>> {
        self.args.lock()
    }

    pub(crate) fn script_file(&self) -> OptionRwLockDeref<'_, Utf8PathBuf> {
        OptionRwLockDeref(self.script_file.read())
    }
}

pub(crate) struct OptionRwLockDeref<'a, T>(RwLockReadGuard<'a, Option<T>>);

impl<'a, T> Deref for OptionRwLockDeref<'a, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.0.as_ref().unwrap()
    }
}

/// This is terribly unsafe. After this call, ruby may not be called again
pub unsafe fn close(rb: Arc<BeaverRubyContext>) -> Result<JoinHandle<()>, BeaverRubyError> {
    flush(&rb)?;
    let rb: *const BeaverRubyContext = &*rb.as_ref();
    unsafe { (*rb.cast_mut()).close() }
}

pub fn flush(ctx: &BeaverRubyContext) -> Result<(), BeaverRubyError> {
    ctx.block_on(Box::new(move || {
        let ruby = magnus::Ruby::get()?;
        for name in ["STDOUT", "STDERR"] {
            let io: magnus::Value = ruby.class_object().const_get(name)?;
            let _: magnus::Value = io.funcall("flush", ())?;
        }
        Ok(())
    }))
}

pub fn version() -> Result<String, BeaverRubyError> {
    let get_version = || {
        let ruby = magnus::Ruby::get()?;
        let val: magnus::RString = ruby.eval("RUBY_VERSION")?;
        Ok::<String, BeaverRubyError>(val.to_string()?)
    };

    if let Some(ctx) = get_ctx_maybe_closed() {
        ctx.block_on(Box::new(get_version))
    } else {
        let _cleanup = unsafe { magnus::embed::init() };
        get_version()
    }
}
