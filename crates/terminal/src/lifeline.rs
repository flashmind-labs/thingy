//! Knowing when everything a command started has ended, also what it left in
//! the background: the command gets the write end of a pipe, its children
//! inherit it, and the read end sees the end of the stream once the last of
//! them is gone. A process that closes descriptors it does not know escapes.

use std::{io, os::fd::AsRawFd};
use tokio::{io::AsyncReadExt, net::unix::pipe, process::Command};

/// The descriptor the command holds the pipe on: one a shell leaves open.
const HELD_FD: libc::c_int = 9;

/// The read end of a command's pipe.
pub struct Lifeline(pipe::Receiver);

impl Lifeline {
    /// Gives `command` the pipe. Drop `command` once it is spawned: it holds
    /// the write end until then.
    pub fn attach(command: &mut Command) -> io::Result<Self> {
        let (read, write) = io::pipe()?;
        let read = pipe::Receiver::from_owned_fd(read.into())?;

        // SAFETY: Runs in the forked child before `exec` and calls only the
        // async-signal-safe `dup2` and `fcntl`. The closure owns `write`, so
        // the descriptor is open when it runs. Should `std` hold its own
        // exec-error pipe on the same descriptor, a failed exec reads as a
        // failed command instead of a failed start.
        unsafe {
            command.pre_exec(move || {
                let fd = write.as_raw_fd();
                let done = match fd == HELD_FD {
                    true => libc::fcntl(fd, libc::F_SETFD, 0),
                    false => libc::dup2(fd, HELD_FD),
                };

                match done {
                    -1 => Err(io::Error::last_os_error()),
                    _ => Ok(()),
                }
            });
        }

        Ok(Self(read))
    }

    /// Waits until no process holds the pipe any more.
    pub async fn released(&mut self) {
        let mut ignored = [0; 256];

        // What something wrote to the descriptor is of no use.
        while let Ok(1..) = self.0.read(&mut ignored).await {}
    }
}
