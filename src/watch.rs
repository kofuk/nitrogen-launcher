use crate::library::{Application, Library};
use anyhow::{Context, Result};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use std::{fs, mem::MaybeUninit, os::unix::ffi::OsStrExt, path::Path, thread};

pub fn start(
    library: Library,
    changed: impl Fn(Vec<Application>) + Send + 'static,
) -> Vec<Application> {
    let path = library.file;
    thread::spawn(move || {
        if let Err(e) = watch(&path, library.source, changed) {
            eprintln!("Cannot watch {}: {e:#}", path.display());
        }
    });
    library.applications
}

fn watch(path: &Path, mut previous: String, changed: impl Fn(Vec<Application>)) -> Result<()> {
    let path = std::path::absolute(path)?;
    let mut buf = [MaybeUninit::uninit(); 4096];
    loop {
        // Watch parent directories so atomic replacements and symlink targets work.
        let fd = inotify::init(CreateFlags::CLOEXEC)?;
        let mut files = Vec::new();
        for file in
            std::iter::once(path.clone()).chain(path.canonicalize().ok().filter(|p| p != &path))
        {
            let parent = file.parent().context("Missing parent directory")?;
            let wd =
                inotify::add_watch(&fd, parent, WatchFlags::CLOSE_WRITE | WatchFlags::MOVED_TO)?;
            files.push((
                wd,
                file.file_name().context("Missing file name")?.to_owned(),
            ));
        }

        // Check after subscribing to cover edits during startup or reconfiguration.
        match fs::read_to_string(&path) {
            Ok(text) if text != previous => {
                match Library::parse(&text) {
                    Ok(library) => changed(library.applications),
                    Err(e) => eprintln!("Ignoring invalid {}: {e:#}", path.display()),
                }
                previous = text;
            }
            Err(e) => eprintln!("Cannot reload {}: {e}", path.display()),
            _ => {}
        }
        let mut events = inotify::Reader::new(fd, &mut buf);
        loop {
            let event = match events.next() {
                Err(rustix::io::Errno::INTR) => continue,
                result => result?,
            };
            if event
                .events()
                .intersects(ReadFlags::QUEUE_OVERFLOW | ReadFlags::IGNORED)
                || files.iter().any(|(wd, name)| {
                    *wd == event.wd()
                        && event
                            .file_name()
                            .is_some_and(|file| file.to_bytes() == name.as_bytes())
                })
            {
                break;
            }
        }
    }
}

#[test]
fn reloads_after_edits_and_atomic_replacements() -> Result<()> {
    use std::sync::mpsc;
    use std::time::Duration;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("custom.toml");
    let source =
        |id| format!("applications = [{{ id = '{id}', name = 'Game', command = 'foot' }}]");
    fs::write(&path, source("first"))?;
    let (tx, rx) = mpsc::channel();
    let mut library = Library::parse("applications = []")?;
    library.file = path.clone();
    start(library, move |apps| {
        let _ = tx.send(apps[0].id.clone());
    });
    let received = || rx.recv_timeout(Duration::from_secs(3));
    assert_eq!(received()?, "first");
    fs::write(&path, source("edited"))?;
    assert_eq!(received()?, "edited");
    fs::write(&path, "applications = [")?;
    let tmp = dir.path().join("temporary");
    fs::write(&tmp, source("replaced"))?;
    fs::rename(&tmp, &path)?;
    assert_eq!(received()?, "replaced");
    fs::write(&path, source("again"))?;
    assert_eq!(received()?, "again");
    Ok(())
}
