//! Palette work for several images at once, bounded by cores and by memory.
//! Results come back in input order, so callers print exactly what a loop
//! over the same images would have printed.

use image::ImageDecoder;
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

/// Estimated memory for concurrent image decoding. Four ordinary 4K
/// images can share the budget. A single large or unrecognized image runs alone.
const BUDGET: u64 = 512 << 20;
const HEADER: u64 = 64 << 10;

fn cost(path: &Path) -> u64 {
    std::fs::File::open(path)
        .ok()
        .and_then(|file| {
            let bytes = file.metadata().ok()?.len();
            estimate(file, bytes)
        })
        .unwrap_or(BUDGET)
}

fn estimate(file: impl Read, bytes: u64) -> Option<u64> {
    // Some decoders buffer their complete input even to report dimensions.
    // Give them a bounded prefix and leave actual decoding to pigment.
    let mut prefix = Vec::new();
    file.take(HEADER).read_to_end(&mut prefix).ok()?;
    let decoder = image::ImageReader::new(Cursor::new(prefix))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (w, h) = decoder.dimensions();
    // Compressed input, RGB output and room for decoder intermediates.
    let rgb = (u64::from(w) * u64::from(h)).saturating_mul(3);
    Some(
        bytes
            .saturating_add(rgb)
            .saturating_add(decoder.total_bytes().saturating_mul(2)),
    )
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

/// Up to four workers, including the caller.
pub fn map<P: AsRef<Path> + Sync, R: Send>(
    paths: &[P],
    work: impl Fn(&Path) -> R + Sync,
) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    map_on(cores.min(4), paths, cost, work)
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
    collect(paths, cost, work, |run| {
        std::thread::scope(|scope| {
            for _ in 1..workers {
                // The caller drains any remaining jobs if a helper cannot start.
                let _ = std::thread::Builder::new().spawn_scoped(scope, run);
            }
            run();
        });
    })
}

fn collect<P: AsRef<Path> + Sync, R: Send>(
    paths: &[P],
    cost: impl Fn(&Path) -> u64 + Sync,
    work: impl Fn(&Path) -> R + Sync,
    dispatch: impl FnOnce(&(dyn Fn() + Sync)),
) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let budget = Budget {
        used: Mutex::new(0),
        freed: Condvar::new(),
    };
    let done = Mutex::new(Vec::with_capacity(paths.len()));
    dispatch(&|| {
        while let Some((i, path)) = {
            let i = next.fetch_add(1, Ordering::Relaxed);
            paths.get(i).map(|path| (i, path.as_ref()))
        } {
            let share = budget.take(cost(path));
            let result = work(path);
            drop(share);
            done.lock().unwrap().push((i, result));
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    fn names(n: usize) -> Vec<PathBuf> {
        (0..n).map(|i| PathBuf::from(i.to_string())).collect()
    }

    fn number(path: &Path) -> u64 {
        path.to_str().unwrap().parse().unwrap()
    }

    #[test]
    fn results_keep_input_order_while_workers_overlap() {
        // Job zero cannot return until a second worker has stored job one.
        let (send, recv) = mpsc::channel();
        let recv = Mutex::new(recv);
        let out = collect(
            &names(3),
            |_| 1,
            |path| {
                match number(path) {
                    0 => recv
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap(),
                    2 => send.send(()).unwrap(),
                    _ => (),
                }
                number(path)
            },
            |run| {
                std::thread::scope(|s| {
                    s.spawn(run);
                    run();
                })
            },
        );
        assert_eq!(out, [0, 1, 2]);
        // If every helper is refused, the caller alone must finish all jobs.
        assert_eq!(collect(&names(3), |_| 1, number, |run| run()), out);
    }

    #[test]
    fn work_in_flight_stays_inside_the_budget_and_an_oversized_image_runs_alone() {
        let costs = [BUDGET / 3, u64::MAX, BUDGET / 2, BUDGET / 3, BUDGET + 1, 0];
        let cost = |path: &Path| costs[number(path) as usize % costs.len()];
        let live = Mutex::new((0u128, 0usize));
        let jobs = map_on(8, &names(48), cost, |path| {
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
        assert_eq!(jobs.len(), 48);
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
        assert_eq!(
            cost(&good),
            40 * 30 * 3 * 3 + good.metadata().unwrap().len()
        );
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
    fn jpeg_probe_stops_at_the_prefix() {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&image::RgbImage::new(40, 30))
            .unwrap();
        jpeg.resize(2 * HEADER as usize, 0);
        let mut input = Cursor::new(jpeg);
        assert_eq!(
            estimate(&mut input, 2 * HEADER),
            Some(2 * HEADER + 40 * 30 * 9)
        );
        assert_eq!(input.position(), HEADER);
    }

    #[test]
    fn unwind_returns_the_share() {
        let budget = Budget {
            used: Mutex::new(0),
            freed: Condvar::new(),
        };
        let result = std::panic::catch_unwind(|| {
            let _share = budget.take(BUDGET);
            panic!("deliberate");
        });
        assert!(result.is_err());
        assert_eq!(*budget.used.lock().unwrap(), 0);
    }
}
