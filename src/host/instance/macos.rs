//! FSEvents can omit consecutive activation renames, especially in temporary
//! profiles. Subscribe to the directory vnode itself without polling. Closing
//! the peer of the socket pair wakes and releases the worker on shutdown.
use std::{
    fs::File,
    io,
    os::unix::{
        io::{AsRawFd, FromRawFd, OwnedFd},
        net::UnixStream,
    },
    path::Path,
    ptr,
};

pub(super) struct Receiver {
    queue: OwnedFd,
    _directory: File,
    _shutdown: UnixStream,
}

impl Receiver {
    pub(super) fn subscribe(root: &Path) -> io::Result<(UnixStream, Self)> {
        let directory = File::open(root)?;
        let (guard, shutdown) = UnixStream::pair()?;
        // SAFETY: kqueue takes no arguments and transfers a new descriptor
        // on success, owned by the returned receiver until the worker exits.
        let fd = unsafe { libc::kqueue() };
        if fd == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd was just created and has no other owner.
        let queue = unsafe { OwnedFd::from_raw_fd(fd) };
        let event = |ident: i32, filter, fflags| libc::kevent {
            ident: ident as usize,
            filter,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags,
            data: 0,
            udata: ptr::null_mut(),
        };
        let changes = [
            event(directory.as_raw_fd(), libc::EVFILT_VNODE, libc::NOTE_WRITE),
            event(shutdown.as_raw_fd(), libc::EVFILT_READ, 0),
        ];
        // SAFETY: both descriptors live with the queue, the change list
        // has the specified length, and no output buffer is requested.
        let result = unsafe {
            libc::kevent(
                queue.as_raw_fd(),
                changes.as_ptr(),
                changes.len() as i32,
                ptr::null_mut(),
                0,
                ptr::null(),
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            guard,
            Self {
                queue,
                _directory: directory,
                _shutdown: shutdown,
            },
        ))
    }

    pub(super) fn recv(&self) -> io::Result<()> {
        loop {
            let mut event = std::mem::MaybeUninit::<libc::kevent>::uninit();
            // SAFETY: the single output slot is initialized on a return of 1.
            let count = unsafe {
                libc::kevent(
                    self.queue.as_raw_fd(),
                    ptr::null(),
                    0,
                    event.as_mut_ptr(),
                    1,
                    ptr::null(),
                )
            };
            if count < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            // SAFETY: a count of one means the kernel populated the slot.
            if count == 1 && unsafe { event.assume_init() }.filter == libc::EVFILT_VNODE {
                return Ok(());
            }
            return Err(io::ErrorKind::BrokenPipe.into());
        }
    }
}
