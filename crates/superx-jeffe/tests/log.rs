//! Prove 16: the log. In a process of its own, since a process has one log.

use std::num::NonZeroUsize;
use std::path::Path;

use superx_jeffe::log::{start, LogError};
use superx_jeffe::KernelError;

const LINES: usize = 200_000;

#[cfg(test)]
fn lines(folder: &Path) -> usize {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|file| {
            std::fs::read_to_string(file.unwrap().path())
                .unwrap()
                .matches("a line of the test")
                .count()
        })
        .sum()
}

#[cfg(test)]
fn write_below_the_filter() {
    tracing::debug!("a line of the test below the filter");
}

#[cfg(test)]
fn write_lines() {
    for number in 0..LINES {
        tracing::info!(number, "a line of the test");
    }
}

#[test]
fn a_log_is_made_written_and_counts_what_it_drops() {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path().join("made").join("when missing");
    let error = start(&folder, "x.log", "a=b=c", None).unwrap_err();
    assert!(
        matches!(error, KernelError::Log(LogError::Filter(_))),
        "{error}"
    );

    let log = start(&folder, "x.log", "info", NonZeroUsize::new(3)).unwrap();
    write_below_the_filter();
    write_lines();
    let again = start(&folder, "y.log", "info", None).unwrap_err();
    assert!(
        matches!(again, KernelError::Log(LogError::Started(_))),
        "{again}"
    );
    let dropped = log.dropped_lines();
    drop(log);
    assert_eq!(
        lines(&folder) + dropped,
        LINES,
        "each is written or counted"
    );

    let name = std::fs::read_dir(&folder)
        .unwrap()
        .filter_map(|file| file.unwrap().file_name().into_string().ok());
    assert!(
        name.into_iter().any(|name| name.starts_with("x.log.20")),
        "a file for each day"
    );
}
