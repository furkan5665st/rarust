use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rarust_rar5::{CompressionMethod, Rar5LzEncoder};
use rayon::prelude::*;
use sysinfo::System;

#[derive(Debug, Clone)]
pub struct HardwareInfo {
    pub cpu_brand: String,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub total_memory_mb: u64,
}

pub fn get_hardware_info() -> HardwareInfo {
    let (cpu_brand, total_memory_mb) = match System::new_all() {
        Ok(mut sys) => {
            sys.refresh_all();
            let brand = sys
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_string())
                .unwrap_or_else(|| "x86_64 CPU".into());
            let mem = sys.total_memory() / (1024 * 1024);
            (brand, mem)
        }
        Err(_) => ("x86_64 CPU".into(), 0),
    };
    let logical_cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let physical_cores = System::physical_core_count().unwrap_or(logical_cores);
    HardwareInfo {
        cpu_brand,
        physical_cores,
        logical_cores,
        total_memory_mb,
    }
}

#[derive(Debug, Clone, Default)]
pub struct BenchmarkSnapshot {
    pub current_kbps: u64,
    pub resulting_kbps: u64,
    pub elapsed: Duration,
    pub processed_mb: f64,
    pub errors: u64,
    pub running: bool,
}

pub fn run_benchmark_loop<F>(
    multithreaded: bool,
    threads: usize,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    max_duration: Option<Duration>,
    mut on_update: F,
) where
    F: FnMut(&BenchmarkSnapshot),
{
    let mut sample = vec![0u8; 512 * 1024];
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
    for (i, b) in sample.iter_mut().enumerate() {
        if i % 4 < 2 {
            *b = ((i / 16) % 97) as u8;
        } else {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            *b = (rng & 0xFF) as u8;
        }
    }
    let sample_crc = crc32fast::hash(&sample);

    let worker_count = if multithreaded { threads.max(1) } else { 1 };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(worker_count)
        .build()
        .ok();

    let total_bytes = Arc::new(AtomicU64::new(0));
    let errors = Arc::new(AtomicU64::new(0));
    let start = Instant::now();

    while !cancelled.load(Ordering::Relaxed) {
        if let Some(lim) = max_duration {
            if start.elapsed() >= lim {
                break;
            }
        }
        if paused.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }

        let iter_start = Instant::now();
        let iter_bytes = Arc::new(AtomicU64::new(0));

        let work = || {
            (0..worker_count).into_par_iter().for_each(|_| {
                let mut enc = Rar5LzEncoder::new(CompressionMethod::Normal, 1024 * 1024);
                let packed = enc.compress_file(&sample);
                if packed.is_empty() || crc32fast::hash(&sample) != sample_crc {
                    errors.fetch_add(1, Ordering::Relaxed);
                }
                iter_bytes.fetch_add(sample.len() as u64, Ordering::Relaxed);
            });
        };

        if let Some(ref p) = pool {
            p.install(work);
        } else {
            work();
        }

        let ib = iter_bytes.load(Ordering::Relaxed);
        let tb = total_bytes.fetch_add(ib, Ordering::Relaxed) + ib;
        let dt_iter = iter_start.elapsed().as_secs_f64().max(0.001);
        let dt_total = start.elapsed().as_secs_f64().max(0.001);

        let snap = BenchmarkSnapshot {
            current_kbps: ((ib as f64 / 1024.0) / dt_iter) as u64,
            resulting_kbps: ((tb as f64 / 1024.0) / dt_total) as u64,
            elapsed: start.elapsed(),
            processed_mb: (tb as f64) / (1024.0 * 1024.0),
            errors: errors.load(Ordering::Relaxed),
            running: true,
        };
        on_update(&snap);
    }

    let tb = total_bytes.load(Ordering::Relaxed);
    let dt_total = start.elapsed().as_secs_f64().max(0.001);
    on_update(&BenchmarkSnapshot {
        current_kbps: 0,
        resulting_kbps: ((tb as f64 / 1024.0) / dt_total) as u64,
        elapsed: start.elapsed(),
        processed_mb: (tb as f64) / (1024.0 * 1024.0),
        errors: errors.load(Ordering::Relaxed),
        running: false,
    });
}
