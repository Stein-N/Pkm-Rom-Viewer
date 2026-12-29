//! Reads something large once, however many threads ask for it.

use std::sync::OnceLock;

/// The value of `cell`, which `make` finds the first time. `make` may use many
/// threads itself: it gets some of its own. With shared ones, a thread that waits
/// for a part of `make` could take up other work that asks for the same value, and
/// would wait for itself forever.
pub fn once<T: Send + Sync>(cell: &OnceLock<T>, make: impl FnOnce() -> T + Send) -> &T {
    if let Some(v) = cell.get() {
        return v;
    }
    cell.get_or_init(|| {
        let alone = || match rayon::ThreadPoolBuilder::new().build() {
            Ok(pool) => pool.install(make),
            Err(_) => make(),
        };
        // An ordinary thread takes up nothing else while it waits.
        let result = std::thread::scope(|s| s.spawn(alone).join());
        result.unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::thread::sleep;
    use std::time::Duration;

    #[test]
    fn work_that_asks_for_the_same_value_does_not_wait_for_itself() {
        let (tx, rx) = channel();
        // Fails instead of waiting forever.
        std::thread::spawn(move || {
            let cell = OnceLock::new();
            let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
            pool.scope(|s| {
                let ask = |_: &rayon::Scope| _ = once(&cell, || 0);
                // While the second half still runs elsewhere, whoever is done with the first
                // one looks for other work and finds a question for the same value.
                let halves = || rayon::join(|| sleep(Duration::from_millis(50)), || {
                    s.spawn(ask);
                    sleep(Duration::from_millis(300));
                });
                once(&cell, || {
                    halves();
                    7
                });
            });
            let _ = tx.send(cell.into_inner());
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(Some(7)));
    }

    #[test]
    fn failures_reach_the_caller() {
        let cell: OnceLock<u8> = OnceLock::new();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| *once(&cell, || panic!("kaputt")))).is_err());
        assert_eq!(*once(&cell, || 3), 3);
    }
}
