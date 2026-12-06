use std::{
    fs, io,
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const MAX_UNIX_SOCKET_PATH_BYTES: usize = 96;

pub enum InstanceLock {
    Primary(InstanceGuard),
    Secondary,
}

pub struct InstanceGuard {
    listener: Option<UnixListener>,
    socket_path: PathBuf,
}

impl InstanceGuard {
    pub fn spawn_wake_listener(mut self, on_wake: impl Fn() + Send + 'static) -> InstanceCleanup {
        let socket_path = self.socket_path.clone();
        if let Some(listener) = self.listener.take() {
            thread::spawn(move || {
                for incoming in listener.incoming() {
                    let Ok(mut stream) = incoming else {
                        continue;
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                    let mut buf = [0u8; 64];
                    let _ = stream.read(&mut buf);
                    on_wake();
                    let _ = stream.write_all(b"ok\n");
                    let _ = stream.flush();
                }
            });
        }
        InstanceCleanup { socket_path }
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if self.listener.is_some() {
            let _ = fs::remove_file(&self.socket_path);
        }
    }
}

pub struct InstanceCleanup {
    socket_path: PathBuf,
}

impl Drop for InstanceCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn socket_path_for(data_dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(data_dir)?;
    let canonical = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let candidate = canonical.join("instance.sock");
    if candidate.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
        return Ok(candidate);
    }
    let digest = fnv1a_64(canonical.to_string_lossy().as_bytes());
    Ok(std::env::temp_dir().join(format!("mopet-{digest:016x}.sock")))
}

fn signal_existing(socket_path: &Path) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket_path)?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    stream.write_all(b"open\n")?;
    stream.flush()?;
    let mut ack = [0u8; 16];
    let _ = stream.read(&mut ack);
    Ok(())
}

pub fn acquire_or_signal(data_dir: &Path) -> io::Result<InstanceLock> {
    let socket_path = socket_path_for(data_dir)?;
    let mut last_error = None;
    for _ in 0..4 {
        match UnixListener::bind(&socket_path) {
            Ok(listener) => {
                return Ok(InstanceLock::Primary(InstanceGuard {
                    listener: Some(listener),
                    socket_path,
                }));
            }
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
                match signal_existing(&socket_path) {
                    Ok(()) => return Ok(InstanceLock::Secondary),
                    Err(connect_error)
                        if matches!(
                            connect_error.kind(),
                            io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                        ) =>
                    {
                        let _ = fs::remove_file(&socket_path);
                        last_error = Some(connect_error);
                    }
                    Err(connect_error) => return Err(connect_error),
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::new(io::ErrorKind::AddrInUse, "实例锁获取失败")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("mopet-inst-{name}-{stamp}"))
    }

    #[test]
    fn signals_primary_and_isolates_distinct_data_dirs() {
        let dir_a = temp_dir("a");
        let dir_b = temp_dir("b");

        let primary_a = match acquire_or_signal(&dir_a).unwrap() {
            InstanceLock::Primary(guard) => guard,
            InstanceLock::Secondary => panic!("expected primary for dir_a"),
        };
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_clone = Arc::clone(&wakes);
        let _cleanup_a = primary_a.spawn_wake_listener(move || {
            wakes_clone.fetch_add(1, Ordering::SeqCst);
        });

        // Different data_dir acquires its own primary lock concurrently.
        let primary_b = match acquire_or_signal(&dir_b).unwrap() {
            InstanceLock::Primary(guard) => guard,
            InstanceLock::Secondary => panic!("expected primary for dir_b"),
        };

        // Second launch in dir_a signals primary_a and exits as Secondary.
        assert!(matches!(
            acquire_or_signal(&dir_a).unwrap(),
            InstanceLock::Secondary
        ));
        assert_eq!(wakes.load(Ordering::SeqCst), 1);

        drop(primary_b);
        drop(_cleanup_a);
        // After primary drops, socket is cleaned up and dir_a can bind again.
        assert!(matches!(
            acquire_or_signal(&dir_a).unwrap(),
            InstanceLock::Primary(_)
        ));

        let _ = fs::remove_dir_all(dir_a);
        let _ = fs::remove_dir_all(dir_b);
    }

    #[test]
    fn recovers_from_stale_socket_file() {
        let dir = temp_dir("stale");
        let sock = socket_path_for(&dir).unwrap();
        // Bind and drop raw listener directly without removing socket file to simulate SIGKILL.
        let listener = UnixListener::bind(&sock).unwrap();
        drop(listener);
        assert!(sock.exists());

        let guard = match acquire_or_signal(&dir).unwrap() {
            InstanceLock::Primary(guard) => guard,
            InstanceLock::Secondary => panic!("expected recovery to primary"),
        };
        drop(guard);
        assert!(!sock.exists());
        let _ = fs::remove_dir_all(dir);
    }
}
