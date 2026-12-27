// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the kernel says of a thread or a process: every read of its files in `/proc`, and the one
//! judgement of a read that shows nothing.
//!
//! A task may end, or take another program, between any two reads of it, and what its files then
//! answer differs by the file:
//!
//! | file                | lives | hides itself | ended, or gave its memory up | let go of by its parent |
//! |---------------------|-------|--------------|------------------------------|-------------------------|
//! | `stat`, `schedstat` | text  | text         | text                         | `ENOENT`, `ESRCH`       |
//! | `children`          | text  | text         | nothing                      | `ENOENT`, `ESRCH`       |
//! | `task`              | names | names        | names                        | `ENOENT`, `ESRCH`       |
//! | `syscall`, `fd`     | text  | `EACCES`     | `EACCES`                     | `ENOENT`, `ESRCH`       |
//! | `maps`              | text  | `EACCES`     | nothing                      | `ENOENT`, `ESRCH`       |
//! | `exe`               | a path | `EACCES`    | `ENOENT`, `EACCES`           | `ENOENT`, `ESRCH`       |
//!
//! One let go of between a file's opening and its reading may show nothing too. A process whose first
//! thread has ended while others live is itself in the third column, and each of the others in the
//! first, so what the threads have in common is asked of one that lives.
//!
//! So neither an error nor a file says which it is: `EACCES` is a task that hides itself for good, or
//! one that ends. `stat` does, as it is shown to anyone for as long as the task is there. A read that
//! shows nothing is one of a task that is ending where `stat` says so ([`Stat::is_ending`]), and is
//! an error of its own where the task lives and did not run meanwhile ([`Task::read`]).
//!
//! A task is named by its number, which the kernel gives to another once its parent let go of it. For
//! that the parent runs, so whoever reads all tasks twice, and finds the same ones given the processor
//! as often as before, read none for another (`Watch::still` of `src/stillness.rs`). What is kept for
//! longer is kept by the number and by when the task began ([`Stat::began`]).

use std::fs;
use std::io;
use std::path::PathBuf;

/// Where a process's program and its environment lie, which a process that takes another program
/// has anew.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Image([u64; 3]);

/// What `stat` says of a task.
#[derive(Debug, PartialEq, Eq)]
pub struct Stat {
    pub name: String,
    pub state: char,
    /// How many threads its process has, those that ended and are not let go of among them.
    pub threads: usize,
    /// When it began, in ticks since the host did.
    pub began: u64,
    pub image: Image,
}

impl Stat {
    /// Whether it is over, and only its parent's look at how it ended is left of it.
    pub fn has_ended(&self) -> bool {
        matches!(self.state, 'Z' | 'X')
    }

    /// Whether it has ended, or has no program: it gave its memory up, to end or to take another.
    pub fn is_ending(&self) -> bool {
        self.has_ended() || self.image.0[0] == 0
    }

    fn of(text: &str) -> Option<Stat> {
        // The name may hold any character, a bracket too.
        let (name, fields) = text.rsplit_once(") ")?;
        let (_, name) = name.split_once(" (")?;
        // The first of them is the third of the file's.
        let fields: Vec<&str> = fields.split_whitespace().collect();
        let number = |field: usize| fields.get(field - 3)?.parse::<u64>().ok();
        Some(Stat {
            name: name.to_owned(),
            state: fields.first()?.chars().next()?,
            threads: number(20)? as usize,
            began: number(22)?,
            image: Image([number(26)?, number(50)?, number(51)?]),
        })
    }
}

/// Whether `error` says that the parent of the task asked for has let go of it.
pub fn is_let_go_of(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ESRCH))
}

/// How often a thread was given the processor, of its `schedstat`.
fn runs_of(text: &str) -> Option<u64> {
    text.split_whitespace().nth(2)?.parse().ok()
}

/// Whether the text of a thread's `syscall` is of one that waits in a system call.
fn waits_in_a_call(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_digit())
}

/// The names in `directory` that are numbers.
fn numbers_in(directory: &str) -> io::Result<Vec<i32>> {
    let mut numbers = Vec::new();
    for entry in fs::read_dir(directory)? {
        let name = entry?.file_name();
        numbers.extend(name.to_str().and_then(|name| name.parse::<i32>().ok()));
    }
    numbers.sort_unstable();
    Ok(numbers)
}

/// A thread, or a process, which is what its first thread is and what all of them have in common.
/// What is read of it is none where it is ending.
pub struct Task(String);

impl Task {
    pub fn process(process: i32) -> Task {
        Task::at(format!("/proc/{process}"))
    }

    pub fn thread(process: i32, tid: i32) -> Task {
        Task::at(format!("/proc/{process}/task/{tid}"))
    }

    /// The one whose files are in `directory`.
    pub fn at(directory: String) -> Task {
        Task(directory)
    }

    /// What `shown` finds in `file`, where it finds something. Where it does not, whatever the error,
    /// the task is ending, or it lives and keeps the file from this process, which is an error. One
    /// that ran meanwhile may have been either then and be neither now, so it is asked again.
    pub fn read<T>(
        &self,
        file: &str,
        mut shown: impl FnMut(&str) -> io::Result<Option<T>>,
    ) -> io::Result<Option<T>> {
        let path = format!("{}/{file}", self.0);
        if let Ok(Some(found)) = shown(&path) {
            return Ok(Some(found));
        }
        loop {
            let runs = self.runs()?;
            let why = match shown(&path) {
                Ok(Some(found)) => return Ok(Some(found)),
                Ok(None) => "it holds nothing".to_owned(),
                Err(error) => error.to_string(),
            };
            if self.stat()?.is_none_or(|stat| stat.is_ending()) {
                return Ok(None);
            }
            if self.runs()? == runs {
                let why = format!("{path}, of a process that lives: {why}");
                return Err(io::Error::other(why));
            }
        }
    }

    /// The text of `file`, one that is shown for as long as the task is there.
    fn text(&self, file: &str) -> io::Result<Option<String>> {
        let path = format!("{}/{file}", self.0);
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if is_let_go_of(&error) => Ok(None),
            Err(error) => Err(io::Error::new(error.kind(), format!("{path}: {error}"))),
        }
    }

    /// What `of` makes of the text of `file`, as [`Self::text`].
    fn told<T>(&self, file: &str, of: impl Fn(&str) -> Option<T>) -> io::Result<Option<T>> {
        let Some(text) = self.text(file)? else {
            return Ok(None);
        };
        let unread = || io::Error::other(format!("{}/{file} is not understood: {text}", self.0));
        of(&text).ok_or_else(unread).map(Some)
    }

    pub fn stat(&self) -> io::Result<Option<Stat>> {
        self.told("stat", Stat::of)
    }

    /// How often the thread was given the processor.
    pub fn runs(&self) -> io::Result<Option<u64>> {
        self.told("schedstat", runs_of)
    }

    /// The processes the thread started. One that ended has none: they are another's by then.
    pub fn children(&self) -> io::Result<Option<Vec<i32>>> {
        self.told("children", |text| {
            let numbers = text.split_whitespace().map(|number| number.parse().ok());
            numbers.collect()
        })
    }

    /// The threads of the process.
    pub fn threads(&self) -> io::Result<Option<Vec<i32>>> {
        self.read("task", |path| {
            Ok(Some(numbers_in(path)?).filter(|threads| !threads.is_empty()))
        })
    }

    /// Whether the thread waits in a system call.
    pub fn waits(&self) -> io::Result<Option<bool>> {
        self.read("syscall", |path| {
            let text = fs::read_to_string(path)?;
            Ok((!text.is_empty()).then(|| waits_in_a_call(&text)))
        })
    }

    /// The inodes of the sockets it holds, which the threads of a process hold in common.
    pub fn sockets(&self) -> io::Result<Option<Vec<u64>>> {
        self.read("fd", |path| {
            let mut sockets = Vec::new();
            for fd in numbers_in(path)? {
                let of = match fs::read_link(format!("{path}/{fd}")) {
                    Ok(of) => of,
                    // Another thread closed it meanwhile.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                let inode = of.to_str().and_then(|of| of.strip_prefix("socket:["));
                let inode = inode.and_then(|inode| inode.strip_suffix(']'));
                sockets.extend(inode.and_then(|inode| inode.parse::<u64>().ok()));
            }
            Ok(Some(sockets))
        })
    }

    /// The file its program is of.
    pub fn program(&self) -> io::Result<Option<PathBuf>> {
        self.read("exe", |path| fs::read_link(path).map(Some))
    }

    /// Whether its program has a file of that name in its memory.
    pub fn loads(&self, name: &str) -> io::Result<Option<bool>> {
        self.read("maps", |path| {
            let map = fs::read_to_string(path)?;
            Ok((!map.is_empty()).then(|| map.contains(name)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text of a thread's `stat` in `state`, whose every field from the fourth on is `number`.
    fn stat(state: char, number: impl Fn(u64) -> u64) -> Stat {
        let fields: String = (4..=52)
            .map(|field| format!(" {}", number(field)))
            .collect();
        Stat::of(&format!("77 (a) S (b) {state}{fields}\n")).expect("a whole text")
    }

    #[test]
    fn a_tasks_state_is_read_past_a_name_with_brackets() {
        let told = Stat {
            name: "a) S (b".to_owned(),
            state: 'R',
            threads: 20,
            began: 22,
            image: Image([26, 50, 51]),
        };
        assert_eq!(stat('R', |field| field), told);
        assert_eq!(Stat::of("77 (a) S 1 2\n"), None);
    }

    /// Turned red by a task on its way to its end, or half way to another program, taken for one that
    /// hides itself.
    #[test]
    fn a_task_without_a_program_is_ending() {
        let is_ending = |state, number| stat(state, |_| number).is_ending();
        assert!(!is_ending('S', 4096));
        // What the kernel says of the memory of one that hides itself.
        assert!(!is_ending('S', 1));
        assert!(is_ending('S', 0));
        assert!(is_ending('D', 0));
        assert!(is_ending('Z', 0));
        assert!(is_ending('X', 0));
    }

    /// Turned red by a number the kernel gave back, or a file of a task that is gone, taken for a
    /// refusal, or the other way round.
    #[test]
    fn a_task_that_is_not_there_is_let_go_of() {
        let is_let_go_of = |error| is_let_go_of(&io::Error::from_raw_os_error(error));
        assert!(is_let_go_of(libc::ENOENT));
        assert!(is_let_go_of(libc::ESRCH));
        assert!(!is_let_go_of(libc::EACCES));
        assert!(!is_let_go_of(libc::EPERM));
        assert!(!is_let_go_of(libc::EMFILE));
    }

    #[test]
    fn a_threads_runs_are_the_last_of_the_three() {
        assert_eq!(runs_of("81204 9 12\n"), Some(12));
        assert_eq!(runs_of("81204 9\n"), None);
    }

    /// Turned red by a thread on its way to sleep, or one stopped at a page, read as one that waits.
    #[test]
    fn a_thread_waits_where_the_kernel_names_its_call() {
        assert!(waits_in_a_call("202 0x1 0x80 0x0 0x0 0x0 0x0 0x7f 0x7f\n"));
        assert!(!waits_in_a_call("running\n"));
        assert!(!waits_in_a_call("-1 0x7ffd 0x7f12\n"));
    }
}
