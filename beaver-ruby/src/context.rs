use std::mem::MaybeUninit;
use std::ops::DerefMut;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::nonpoison::Mutex;
use std::sync::{Arc, OnceLock, Weak, mpsc, oneshot};
use std::thread::{JoinHandle, ThreadId};

use beaver::{Beaver, BeaverError};
use camino::{Utf8Path, Utf8PathBuf};
use log::{debug, error, info, trace};

use crate::{BeaverRubyError, ruby_lib};

type Job = Box<dyn FnOnce() + Send + 'static>;
type JobSender = mpsc::Sender<Job>;
type BvrInit = Arc<Box<dyn Fn(Option<&Utf8Path>) -> Result<Arc<Beaver>, BeaverError> + Send + Sync>>;

pub struct BeaverRubyContext {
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
    pub fn new(get_or_init_bvr: BvrInit, args: impl Iterator<Item = String>) -> Result<Arc<BeaverRubyContext>, BeaverRubyError> {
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
            build_dir: OnceLock::new(),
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
        let file_path = std::path::absolute(file)
            .map_err(|err| BeaverRubyError::io(err, "while getting absolute path to beaver script file"))?;

        trace!("Executing {file_path:?}");

        get_ctx().block_on(|| {
            let ruby = magnus::Ruby::get()?;

            ruby.script(file_path.file_name()
                .map_or("beaver", |str| str.to_str().unwrap_or("beaver"))
            );
            ruby.require(file_path)?;

            Ok::<(), BeaverRubyError>(())
        })
    }

    pub fn execute(&self, code: String) -> Result<(), BeaverRubyError> {
        get_ctx().block_on(move || {
            let ruby = magnus::Ruby::get()?;

            ruby.eval::<magnus::Value>(&code)?;

            Ok::<(), BeaverRubyError>(())
        })
    }

    pub(crate) fn set_build_dir(&self, path: Utf8PathBuf) {
        info!("Build directory: {}", path);
        match self.build_dir.set(path) {
            Ok(_) => {},
            Err(p) => debug!("build_dir ignored {}", p),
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
}

/// This is terribly unsafe. After this call, ruby may not be called again
pub unsafe fn close(rb: Arc<BeaverRubyContext>) -> Result<JoinHandle<()>, BeaverRubyError> {
    let rb: *const BeaverRubyContext = &*rb.as_ref();
    unsafe { (*rb.cast_mut()).close() }
}

// use std::cell::RefCell;
// use std::collections::LinkedList;
// use std::ops::Deref;
// use std::path::Path;
// use std::sync::{self, Arc, OnceLock, mpsc};
// use std::thread::ThreadId;
//
// use beaver::Beaver;
// use log::*;
// use magnus::Module;
// use magnus::value::ReprValue;
//
// use crate::{ruby_lib, BeaverRubyError};
//
// pub struct BeaverRubyContext<'a> {
//     pub context: sync::Weak<Beaver>,
//     #[allow(unused)]
//     cleanup: magnus::embed::Cleanup,
//     pub(crate) args: RefCell<LinkedList<String>>,
//     #[allow(unused)]
//     pub(crate) thread_handle: std::thread::JoinHandle<()>,
//     pub(crate) thread_id: std::thread::ThreadId,
//     pub(crate) sender: Arc<RubyThreadSender<'a>>,
// }
//
// // We make sure non-sendable variables are always accessed from the ruby thread
// unsafe impl<'a> Send for BeaverRubyContext<'a> {}
// unsafe impl<'a> Sync for BeaverRubyContext<'a> {}
//
// impl<'a> std::fmt::Debug for BeaverRubyContext<'a> {
//     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
//         f.write_str("BeaverRubyContext { ... }")
//     }
// }
//
// impl<'a> BeaverRubyContext<'a> {
//     /// Are there any arguments left?
//     pub fn has_args(&self) -> bool {
//         self.args.borrow().len() > 0
//     }
//
//     pub fn args<'b>(&'b self) -> impl Deref<Target = LinkedList<String>> + 'b {
//         self.args.borrow()
//     }
//
//     pub fn block_execute_on(&self, worker: RubyThreadWorker<'a>) -> Result<(), BeaverRubyError> {
//         if self.thread_id == std::thread::current().id() {
//             worker()
//         } else {
//             block_execute_on(&self.sender, worker)
//         }
//     }
//
//     pub fn async_execute_on(&self, worker: RubyThreadWorker<'a>) {
//         if self.thread_id == std::thread::current().id() {
//             worker().unwrap();
//         } else {
//             async_execute_on(&self.sender, worker)
//         }
//     }
//
//     pub fn context(&self) -> Arc<Beaver> {
//         self.context.upgrade().expect("Beaver dropped before ruby")
//     }
// }
//
// impl<'a> Drop for BeaverRubyContext<'a> {
//     fn drop(&mut self) {
//         // if Arc::strong_count(&self.context) != 1 {
//         //     panic!("Beaver outlives ruby context")
//         // }
//     }
// }
//
// // /// Used to access context from ruby
// // pub(crate) static mut RBCONTEXT: MaybeUninit<Arc<Beaver>> = MaybeUninit::uninit();
// /// Used in BeaverRubyError to ensure a Ruby value doesn't outlive BeaverRubyContext
// pub(crate) static CTX: OnceLock<Arc<BeaverRubyContext<'static>>> = OnceLock::new();
//
// /// This function should ONLY be called at the end of the program.
// /// This deallocates the beaver context that beaver uses. If it can't
// /// use it anymore, the program will crash
// // pub unsafe fn cleanup() {
// //     let ctx = Arc::into_raw(CTX.get().unwrap().clone());
// //     unsafe { Arc::decrement_strong_count(ctx) };
// //     let ctx = unsafe { Arc::from_raw(ctx) };
// //     drop(ctx);
// // }
//
// pub type RubyThreadWorker<'a> = Box<dyn FnOnce() -> Result<(), BeaverRubyError> + Send + 'a>;
// pub(crate) type RubyThreadSender<'a> = mpsc::Sender<(RubyThreadWorker<'a>, Option<mpsc::Sender<Result<(), BeaverRubyError>>>)>;
//
// /// Block until the work is done on the specific thread
// pub(crate) fn block_execute_on<'a>(sender: &RubyThreadSender<'a>, worker: RubyThreadWorker<'a>) -> Result<(), BeaverRubyError> {
//     let (tx, rx) = mpsc::channel::<Result<(), BeaverRubyError>>();
//
//     sender.send((worker, Some(tx))).unwrap();
//
//     return rx.recv().unwrap();
// }
//
// pub(crate) fn async_execute_on<'a>(sender: &RubyThreadSender<'a>, worker: RubyThreadWorker<'a>) {
//     sender.send((worker, None)).unwrap()
// }
//
// /// This function is not thread safe and should only be called once
// pub unsafe fn execute_script<P: AsRef<Path>>(script_file: P, args: LinkedList<String>, context: &sync::Weak<Beaver>, subcommand: &str) -> crate::Result<Arc<BeaverRubyContext<'static>>> {
//     let (tx, rx) = mpsc::channel::<(RubyThreadWorker, Option<mpsc::Sender<Result<(), BeaverRubyError>>>)>();
//
//     let (thread_tx, thread_rx) = mpsc::channel::<ThreadId>();
//     let ruby_thread = std::thread::spawn(move || {
//         thread_tx.send(std::thread::current().id()).unwrap();
//         loop {
//             match rx.recv() {
//                 Ok((task, done)) => {
//                     let res = task();
//                     if let Some(done) = done {
//                         done.send(res).unwrap();
//                     } else {
//                         if let Err(err) = res {
//                             error!("{}", err);
//                         }
//                     }
//                 },
//                 Err(_) => {
//                     break;
//                 }
//             }
//         }
//     });
//
//     let tx = Arc::new(tx);
//     let context = context.clone();
//     let ruby_thread_id = thread_rx.recv().unwrap();
//     let script_file = script_file.as_ref().to_owned();
//     let subcommand = subcommand.to_string();
//     block_execute_on(&tx.clone(), Box::new(move || {
//         let cleanup = unsafe { magnus::embed::init() };
//         let ruby = magnus::Ruby::get()?;
//
//         // By constructing this, we assure that `context` and `cleanup` live equally long. `context`
//         // uses ruby and ruby uses `context`
//         CTX.set(Arc::new(BeaverRubyContext {
//             context,
//             cleanup,
//             args: RefCell::new(args),
//             thread_handle: ruby_thread,
//             thread_id: ruby_thread_id,
//             sender: tx,
//         })).unwrap();
//
//         ruby.script(script_file.file_name().map_or("beaver", |str| str.to_str().unwrap_or("beaver")));
//
//         ruby_lib::register(&ruby)?;
//
//         ruby.define_global_const("COMMAND", subcommand)?;
//
//         ruby.require(std::path::absolute(script_file)?)?;
//
//         Ok(())
//     }))?;
//
//     return Ok(CTX.get().unwrap().clone());
// }
//
// pub fn flush(ctx: &BeaverRubyContext) -> crate::Result<()> {
//     ctx.block_execute_on(Box::new(move || {
//         let ruby = magnus::Ruby::get()?;
//         for name in ["STDOUT", "STDERR"] {
//             let io: magnus::Value = ruby.class_object().const_get(name)?;
//             let _: magnus::Value = io.funcall("flush", ())?;
//         }
//         Ok(())
//     }))
// }
