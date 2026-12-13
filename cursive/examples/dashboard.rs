use cursive::traits::*;
use cursive::utils::shared::Shared;
use cursive::views::{Dialog, LinearLayout, ProgressBar, TextView};
use std::thread;
use std::time::Duration;

// This example shows a dashboard following a worker thread.
//
// The worker updates a `Shared` value, and the views read it when the screen refreshes. Changing
// it refreshes the screen: there is no need to find views by name, to send callbacks through
// `cb_sink`, or to refresh periodically with `set_fps`.

// Number of files the worker copies.
const FILES: usize = 200;

const BYTES_PER_MB: u64 = 1_000_000;

// How long copying a file takes.
const COPY_DELAY: Duration = Duration::from_millis(30);

// How often a paused worker checks whether to resume.
const PAUSE_CHECK_DELAY: Duration = Duration::from_millis(50);

// Fake file sizes go up by this step, modulo the maximum size.
const SIZE_STEP_BYTES: u64 = 7_919_191;
const MAX_FILE_BYTES: u64 = 20 * BYTES_PER_MB;

// What the worker reports.
#[derive(Clone, Default)]
struct Stats {
    copied: usize,
    bytes: u64,
    current: String,
}

fn main() {
    let mut siv = cursive::default();

    let stats = Shared::new(Stats::default());
    // Changed by the "Pause" button, read by the worker.
    let paused = Shared::new(false);

    thread::spawn({
        let stats = stats.clone();
        let paused = paused.clone();
        move || copy_files(&stats, &paused)
    });

    // Values computed from `stats` and `paused`, when they change.
    let status = stats.map2(&paused, |stats, paused| {
        if stats.copied == FILES {
            String::from("Done")
        } else if *paused {
            String::from("Paused")
        } else {
            format!("Copying {}", stats.current)
        }
    });
    let copied = stats.map(|stats| stats.copied);

    siv.add_layer(
        Dialog::around(
            LinearLayout::vertical()
                .child(TextView::live(status))
                .child(ProgressBar::new().max(FILES).source(copied))
                // A live view runs its closure at each refresh: reading a `Shared` value there is
                // enough to follow it.
                .child(TextView::live({
                    let stats = stats.clone();
                    move || format!("{} MB copied", stats.get().bytes / BYTES_PER_MB)
                }))
                .fixed_width(40),
        )
        .title("Dashboard")
        .button("Pause", move |_| paused.update(|paused| *paused = !*paused))
        .button("Quit", |s| s.quit()),
    );

    siv.run();
}

// Pretends to copy files, slowly.
fn copy_files(stats: &Shared<Stats>, paused: &Shared<bool>) {
    for i in 0..FILES {
        while *paused.get() {
            thread::sleep(PAUSE_CHECK_DELAY);
        }

        stats.update(|stats| stats.current = format!("file_{i:03}.dat"));
        thread::sleep(COPY_DELAY);

        // Anything that looks like file sizes.
        let size = (i as u64 * SIZE_STEP_BYTES) % MAX_FILE_BYTES;
        stats.update(|stats| {
            stats.copied += 1;
            stats.bytes += size;
        });
    }
}
