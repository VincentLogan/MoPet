use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    io,
    os::windows::io::{AsRawHandle, OwnedHandle},
    path::Path,
    ptr::null,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
};

use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE},
};

use super::windows::{owned_handle, wide};

pub enum InstanceLock {
    Primary(InstanceGuard),
    Secondary,
}

pub struct InstanceGuard {
    _mutex: OwnedHandle,
    wake: Arc<OwnedHandle>,
}

pub struct InstanceCleanup {
    instance: InstanceGuard,
    stopping: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

pub fn acquire_or_signal(data_dir: &Path) -> io::Result<InstanceLock> {
    fs::create_dir_all(data_dir)?;
    let profile = fs::canonicalize(data_dir)?;
    let mut hash = DefaultHasher::new();
    profile.to_string_lossy().to_lowercase().hash(&mut hash);
    let name = format!(r"Local\MoPet-{:016x}", hash.finish());
    let event_name = wide(format!("{name}-wake"));
    let mutex_name = wide(name);
    let wake = owned_handle(unsafe { CreateEventW(null(), 0, 0, event_name.as_ptr()) })
        .ok_or_else(io::Error::last_os_error)?;
    // Holding a handle keeps the uniquely named mutex alive until the primary instance exits.
    let (mutex, status) = unsafe {
        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        (mutex, GetLastError())
    };
    let mutex = owned_handle(mutex).ok_or_else(|| io::Error::from_raw_os_error(status as i32))?;
    if status == ERROR_ALREADY_EXISTS {
        if unsafe { SetEvent(wake.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        return Ok(InstanceLock::Secondary);
    }
    Ok(InstanceLock::Primary(InstanceGuard {
        _mutex: mutex,
        wake: Arc::new(wake),
    }))
}

impl InstanceGuard {
    pub fn spawn_wake_listener(self, on_wake: impl Fn() + Send + 'static) -> InstanceCleanup {
        let wake = Arc::clone(&self.wake);
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopping);
        let listener = thread::spawn(move || {
            while unsafe { WaitForSingleObject(wake.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0 {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                on_wake();
            }
        });
        InstanceCleanup {
            instance: self,
            stopping,
            listener: Some(listener),
        }
    }
}

impl Drop for InstanceCleanup {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        unsafe {
            SetEvent(self.instance.wake.as_raw_handle());
        }
        if let Some(listener) = self.listener.take() {
            let _ = listener.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn signals_primary_and_isolates_profiles() {
        let root = std::env::temp_dir().join(format!("mopet-instance-win-{}", std::process::id()));
        let first = root.join("first");
        let second = root.join("second");
        let InstanceLock::Primary(primary) = acquire_or_signal(&first).unwrap() else {
            panic!()
        };
        let (send, receive) = mpsc::channel();
        let listener = primary.spawn_wake_listener(move || {
            let _ = send.send(());
        });
        assert!(matches!(
            acquire_or_signal(&first).unwrap(),
            InstanceLock::Secondary
        ));
        assert!(matches!(
            acquire_or_signal(&second).unwrap(),
            InstanceLock::Primary(_)
        ));
        receive.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(listener);
        assert!(matches!(
            acquire_or_signal(&first).unwrap(),
            InstanceLock::Primary(_)
        ));
        fs::remove_dir_all(root).unwrap();
    }
}
