//! What every measured bot shares: where to connect, and how to tell the runner that it is done.

use std::alloc::System;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;

use cap::Cap;
use cpu_time::ProcessTime;

pub fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set, start this through the runner"))
}

/// Counts handled events and prints the processor time once all of them are handled.
pub struct Meter {
    handled: AtomicU64,
    expected: u64,
    started: OnceLock<ProcessTime>,
}

pub static METER: LazyLock<Meter> = LazyLock::new(|| Meter {
    handled: AtomicU64::new(0),
    expected: env("BENCH_EXPECTED").parse().unwrap(),
    started: OnceLock::new(),
});

impl Meter {
    /// The bot is connected. The runner starts to send events after this.
    pub fn ready(&self) {
        self.started.get_or_init(ProcessTime::now);
        println!("ready");
    }

    pub fn handled(&self) {
        if self.handled.fetch_add(1, Ordering::Relaxed) + 1 == self.expected {
            let cpu = self.started.get().expect("events come after ready").elapsed();
            println!("done {}", cpu.as_micros());
        }
    }
}

/// Prints how much memory the process uses, and starts to measure the processor time.
pub fn filled() {
    let resident = memory_stats::memory_stats().map_or(0, |stats| stats.physical_mem);
    println!("filled {resident}");
    METER.started.get_or_init(ProcessTime::now);
}

/// Prints how much memory is in use now, once at the start and once with everything cached.
pub fn report_memory(allocator: &Cap<System>, label: &str) {
    // Buffers that were only needed for the last events are freed in this time.
    std::thread::sleep(Duration::from_millis(500));
    let resident = memory_stats::memory_stats().map_or(0, |stats| stats.physical_mem);
    println!("{label} {} {resident}", allocator.allocated());
}
