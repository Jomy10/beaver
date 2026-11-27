/// Send a value between threads which does not implement Send
pub struct UnsafeSendable<T>(pub T);

unsafe impl<T> Send for UnsafeSendable<T> {}

impl<T> UnsafeSendable<T> {
    pub fn new(t: T) -> UnsafeSendable<T> {
        UnsafeSendable(t)
    }
}

impl<T> UnsafeSendable<T> {
    pub unsafe fn get(&self) -> &T {
        &self.0
    }

    pub unsafe fn take(self) -> T {
        self.0
    }
}

impl<T> From<T> for UnsafeSendable<T> {
    fn from(value: T) -> Self {
        UnsafeSendable(value)
    }
}

// unsafe impl<T> Sync for UnsafeSendable<T> {}
