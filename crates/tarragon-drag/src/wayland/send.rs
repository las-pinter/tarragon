//! Writes the file list into the pipe of the receiver.

use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::thread;

use rustix::fs::{OFlags, fcntl_setfl};

/// Writes `list` on a thread of its own, so that a slow reader does not hold
/// up the guest thread.
pub(super) fn send(pipe: OwnedFd, list: Arc<str>) {
    let started = thread::Builder::new()
        .name("drag-send".into())
        .spawn(move || {
            if let Err(error) = write(pipe, list.as_bytes()) {
                tracing::warn!("cannot send the dragged files: {error}");
            }
        });
    if let Err(error) = started {
        tracing::warn!("cannot start to send the dragged files: {error}");
    }
}

/// The receiver may hand over a non-blocking pipe. A write to it stops when
/// the pipe is full, which would cut a long list, so the pipe blocks first.
fn write(pipe: OwnedFd, bytes: &[u8]) -> io::Result<()> {
    fcntl_setfl(&pipe, OFlags::empty())?;
    File::from(pipe).write_all(bytes)
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    #[test]
    fn a_long_list_passes_through_a_non_blocking_pipe() {
        // More than any default pipe buffer holds.
        let bytes: Vec<u8> = (0..=250).cycle().take(1 << 20).collect();
        let (mut reader, writer) = io::pipe().unwrap();
        fcntl_setfl(&writer, OFlags::NONBLOCK).unwrap();

        let received = thread::spawn(move || {
            let mut received = Vec::new();
            reader.read_to_end(&mut received).unwrap();
            received
        });
        write(writer.into(), &bytes).unwrap();

        let received = received.join().unwrap();
        let same = received == bytes;
        assert!(same, "{} of {} bytes arrived", received.len(), bytes.len());
    }
}
