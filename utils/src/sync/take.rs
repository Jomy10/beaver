use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU32, Ordering};

const TAKEN_BIT: u32 = 1 << (u32::BITS - 1);
const COUNT_MASK: u32 = !TAKEN_BIT;

struct AccessGuard<'a>(&'a AtomicU32);

impl<'a> Drop for AccessGuard<'a> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

pub struct OnceTake<T> {
    state: AtomicU32,
    inner: MaybeUninit<T>,
}

unsafe impl<T: Send> Send for OnceTake<T> {}
unsafe impl<T: Send> Sync for OnceTake<T> {}

impl<T> OnceTake<T> {
    pub fn new(data: T) -> Self {
        Self {
            state: AtomicU32::new(0),
            inner: MaybeUninit::new(data)
        }
    }

    fn access<'a>(&'a self) -> Option<AccessGuard<'a>> {
        let mut cur = self.state.load(Ordering::Acquire);
        loop {
            if cur & TAKEN_BIT != 0 {
                return None;
            }

            let new = cur + 1;
            match self.state.compare_exchange_weak(cur, new, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(AccessGuard(&self.state)),
                Err(actual) => cur = actual
            }
        }
    }

    pub fn take(&self) -> Option<T> {
        let mut state = self.state.load(Ordering::Acquire);
        loop {
            if state & TAKEN_BIT != 0 {
                return None;
            } else if state & COUNT_MASK != 0 {
                std::hint::spin_loop();
                state = self.state.load(Ordering::Acquire);
                continue;
            }

            match self.state.compare_exchange_weak(state, TAKEN_BIT, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(unsafe { self.inner.assume_init_read() }),
                Err(actual) => state = actual
            }
        }
    }

    #[allow(unused)]
    pub unsafe fn take_unchecked(&self) -> T {
        unsafe { self.inner.assume_init_read() }
    }

    /// When `take` is called after this `borrow_mut`, the reference
    /// becomes invalid.
    pub unsafe fn borrow_mut(&mut self) -> Option<&mut T> {
        let state = self.state.load(Ordering::Relaxed);
        if state & TAKEN_BIT == 0  {
            Some(unsafe { self.inner.assume_init_mut() })
        } else {
            None
        }
    }
}

impl<T> Drop for OnceTake<T> {
    fn drop(&mut self) {
        let available = *self.state.get_mut();
        if available == 0 {
            unsafe { self.inner.assume_init_drop(); }
        }
    }
}

impl<T> Clone for OnceTake<T> where T: Clone {
    fn clone(&self) -> Self {
        let _guard = self.access().expect("OnceTake is unavailable");

        let cloned = unsafe { self.inner.assume_init_ref().clone() };
        Self::new(cloned)
    }
}

impl<T> std::fmt::Debug for OnceTake<T> where T: std::fmt::Debug {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OnceTake(")?;
        match self.access() {
            Some(_guard) => unsafe { self.inner.assume_init_ref() }.fmt(f)?,
            None => f.write_str("taken")?,
        }
        f.write_str(")")?;
        Ok(())
    }
}
