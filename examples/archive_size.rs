//! Offline SQLite growth estimate using only the bundled public captured events.
use gh_ticker::{
    event_archive::EventArchive,
    sources::github::{EventOrigin, MockDataset},
};
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct TemporaryDirectory(PathBuf);
impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let captured: Vec<_> = MockDataset::load()?
        .events
        .into_iter()
        .filter(|entry| entry.origin == EventOrigin::Captured)
        .map(|entry| entry.event.raw().clone())
        .collect();
    let events: Vec<_> = captured.iter().cycle().take(10_000).cloned().collect();
    let directory = TemporaryDirectory(std::env::temp_dir().join(format!(
        "gh-ticker-size-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    )));
    let path = directory.0.join("events.sqlite3");
    let mut archive = EventArchive::open(&path)?;
    archive.append("github", "live", &events)?;
    drop(archive); // Checkpoint/close WAL so the estimate includes the complete database.
    let bytes = fs::metadata(path)?.len();
    let per_receipt = bytes as f64 / events.len() as f64;
    let mean_json = captured
        .iter()
        .map(|event| serde_json::to_vec(event).map(|bytes| bytes.len()))
        .collect::<Result<Vec<_>, _>>()?
        .iter()
        .sum::<usize>() as f64
        / captured.len() as f64;
    println!(
        "{} public captured payloads repeated into {} SQLite receipts",
        captured.len(),
        events.len()
    );
    println!(
        "Mean raw JSON: {mean_json:.0} bytes; database: {bytes} bytes; {per_receipt:.0} bytes/receipt including schema/index/page overhead"
    );
    for per_day in [1_000, 10_000, 100_000] {
        println!(
            "{per_day:>7} received payloads/day: {:.1} MiB/day, {:.2} GiB/30 days",
            per_receipt * per_day as f64 / 1_048_576.0,
            per_receipt * per_day as f64 * 30.0 / 1_073_741_824.0
        );
    }
    println!(
        "Illustrative payload mix only. Repeated deliveries count; 304 responses do not. Active WAL/SHM add disk usage. No live requests or application-data writes."
    );
    Ok(())
}
