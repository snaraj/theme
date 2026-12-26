//! Palette work for several images at once, bounded by cores and by memory.
//! Results come back in input order, so callers print exactly what a loop
//! over the same images would have printed.

use image::ImageDecoder;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

/// Estimated memory the running decodes may hold together. Ten 3840x2160
/// images fit, so wallpapers of that size keep ten cores busy; 7680x4320
/// images run two at a time; past about 45 megapixels equals take turns.
const BUDGET: u64 = 768 << 20;

/// The most that decoding `path` should hold, from its header alone. A header
/// that cannot be read costs the whole budget: that image runs with no other.
fn cost(path: &Path) -> u64 {
    image::ImageReader::open(path)
        .and_then(image::ImageReader::with_guessed_format)
        .ok()
        .and_then(|reader| reader.into_decoder().ok())
        .map_or(BUDGET, |decoder| {
            let (width, height) = decoder.dimensions();
            // The RGB result, plus what a progressive JPEG keeps beside it: two
            // bytes of coefficients per output byte, the most of any format.
            (u64::from(width) * u64::from(height))
                .saturating_mul(3)
                .saturating_add(decoder.total_bytes().saturating_mul(2))
        })
}

/// Memory in use. An image over the budget waits until nothing else runs.
struct Budget {
    used: Mutex<u64>,
    freed: Condvar,
}

/// Releases on drop, so a panicking decode cannot leave the others waiting.
struct Share<'a>(&'a Budget, u64);

impl Budget {
    fn take(&self, cost: u64) -> Share<'_> {
        let cost = cost.clamp(1, BUDGET);
        let used = self.used.lock().unwrap();
        let mut used = self
            .freed
            .wait_while(used, |used| *used + cost > BUDGET)
            .unwrap();
        *used += cost;
        Share(self, cost)
    }
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        *self.0.used.lock().unwrap() -= self.1;
        self.0.freed.notify_all();
    }
}

/// `work` on every path, on up to one thread per core. A single path, or a
/// single core, stays on the calling thread.
pub fn map<P: AsRef<Path> + Sync, R: Send>(
    paths: &[P],
    work: impl Fn(&Path) -> R + Sync,
) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    map_on(cores, paths, cost, work)
}

fn map_on<P: AsRef<Path> + Sync, R: Send>(
    cores: usize,
    paths: &[P],
    cost: impl Fn(&Path) -> u64 + Sync,
    work: impl Fn(&Path) -> R + Sync,
) -> Vec<R> {
    let workers = cores.min(paths.len());
    if workers <= 1 {
        return paths.iter().map(|path| work(path.as_ref())).collect();
    }
    let next = AtomicUsize::new(0);
    let budget = Budget {
        used: Mutex::new(0),
        freed: Condvar::new(),
    };
    let done = Mutex::new(Vec::with_capacity(paths.len()));
    let run = || {
        while let Some((i, path)) = {
            let i = next.fetch_add(1, Ordering::Relaxed);
            paths.get(i).map(|path| (i, path.as_ref()))
        } {
            let share = budget.take(cost(path));
            let result = work(path);
            drop(share);
            done.lock().unwrap().push((i, result));
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..workers {
            // The calling thread works too, so a refused thread only costs speed.
            let _ = std::thread::Builder::new().spawn_scoped(scope, run);
        }
        run();
    });
    let mut done = done.into_inner().unwrap();
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Barrier;
    use std::time::Duration;

    fn names(n: usize) -> Vec<PathBuf> {
        (0..n).map(|i| PathBuf::from(i.to_string())).collect()
    }

    fn number(path: &Path) -> u64 {
        path.to_str().unwrap().parse().unwrap()
    }

    #[test]
    fn results_keep_input_order_while_workers_overlap() {
        // Four jobs meet at the barrier, so this only ends if four run at once;
        // the earliest of them then finishes last.
        let meet = Barrier::new(4);
        let out = map_on(
            4,
            &names(8),
            |_| 1,
            |path| {
                meet.wait();
                std::thread::sleep(Duration::from_millis(20 - 2 * number(path)));
                number(path)
            },
        );
        assert_eq!(out, (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn work_in_flight_stays_inside_the_budget_and_an_oversized_image_runs_alone() {
        let costs = [BUDGET / 3, u64::MAX, BUDGET / 2, BUDGET / 3, BUDGET + 1, 0];
        let cost = |path: &Path| costs[number(path) as usize % costs.len()];
        let live = Mutex::new((0u128, 0usize));
        map_on(8, &names(48), cost, |path| {
            let mine = u128::from(cost(path));
            {
                let mut live = live.lock().unwrap();
                live.0 += mine;
                live.1 += 1;
                assert!(live.0 <= u128::from(BUDGET) || live.1 == 1, "{live:?}");
            }
            std::thread::sleep(Duration::from_millis(1));
            let mut live = live.lock().unwrap();
            live.0 -= mine;
            live.1 -= 1;
        });
    }

    #[test]
    fn header_cost_covers_the_pixels_and_an_unreadable_header_costs_everything() {
        let root = std::env::temp_dir().join(format!("theme-pool-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // The bytes are a PNG whatever the name says, as the decoder will find.
        let (good, bad) = (root.join("good.jpg"), root.join("bad.jpg"));
        image::RgbImage::new(40, 30)
            .save_with_format(&good, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&bad, b"\xff\xd8\xff not a picture").unwrap();
        assert_eq!(cost(&good), 40 * 30 * 3 * 3);
        assert_eq!(cost(&bad), BUDGET);
        assert_eq!(cost(&root.join("gone.png")), BUDGET);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn one_image_or_one_core_stays_on_the_calling_thread() {
        let here = std::thread::current().id();
        let no_cost = |_: &Path| -> u64 { panic!("a header was read") };
        for (cores, count) in [(8, 1), (1, 5), (8, 0)] {
            let threads = map_on(cores, &names(count), no_cost, |_| {
                std::thread::current().id()
            });
            assert_eq!(threads, vec![here; count]);
        }
    }

    #[test]
    fn a_panic_reaches_the_caller_after_the_other_images_finish() {
        let (sent, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let finished = AtomicUsize::new(0);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Every image needs the whole budget, so a share the panic
                // failed to return would block all the rest.
                map_on(
                    3,
                    &names(12),
                    |_| BUDGET,
                    |path| {
                        assert_ne!(number(path), 1, "deliberate");
                        finished.fetch_add(1, Ordering::Relaxed);
                    },
                )
            }));
            sent.send((result.is_err(), finished.into_inner())).unwrap();
        });
        let seen = received.recv_timeout(Duration::from_secs(20));
        assert_eq!(seen.expect("the pool hung"), (true, 11));
    }
}
