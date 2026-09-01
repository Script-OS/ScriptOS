use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(crate) enum AtomicPublishError {
    Io(io::Error),
    OutputAlreadyExists,
    PublishIndeterminate {
        publish_error: io::Error,
        rollback_error: io::Error,
    },
}

pub(crate) struct AtomicNewFile {
    file: File,
    temporary_path: PathBuf,
    output_path: PathBuf,
    published: bool,
}

impl AtomicNewFile {
    pub(crate) fn create(output_path: &Path, bytes: u64) -> io::Result<Self> {
        if output_path.exists() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        let mut temporary = output_path.as_os_str().to_os_string();
        temporary.push(format!(".{}.tmp", std::process::id()));
        let temporary_path = PathBuf::from(temporary);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&temporary_path)?;
        let output = Self {
            file,
            temporary_path,
            output_path: output_path.to_path_buf(),
            published: false,
        };
        output.file.set_len(bytes)?;
        Ok(output)
    }

    pub(crate) fn file_mut(&mut self) -> &mut File {
        &mut self.file
    }

    pub(crate) fn publish(mut self) -> Result<(), AtomicPublishError> {
        self.file.sync_all().map_err(AtomicPublishError::Io)?;
        match fs::hard_link(&self.temporary_path, &self.output_path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(AtomicPublishError::OutputAlreadyExists)
            }
            Err(error) => return Err(AtomicPublishError::Io(error)),
        }

        let parent = parent_directory(&self.output_path);
        if let Err(publish_error) = sync_directory(parent) {
            let rollback_error = match fs::remove_file(&self.output_path) {
                Ok(()) => sync_directory(parent).err(),
                Err(unlink_error) => {
                    // A failed unlink leaves publication uncertain even if the compensating
                    // directory sync happens to succeed. Still attempt that sync so a successful
                    // unlink cannot remain unflushed merely because the first operation failed.
                    let _ = sync_directory(parent);
                    Some(unlink_error)
                }
            };
            return match rollback_error {
                None => Err(AtomicPublishError::Io(publish_error)),
                Some(rollback_error) => Err(AtomicPublishError::PublishIndeterminate {
                    publish_error,
                    rollback_error,
                }),
            };
        }

        self.published = true;
        let _ = fs::remove_file(&self.temporary_path);
        Ok(())
    }
}

fn parent_directory(output_path: &Path) -> &Path {
    output_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path).and_then(|directory| directory.sync_all())
}

impl Drop for AtomicNewFile {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.temporary_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_output_uses_current_directory_for_directory_sync() {
        assert_eq!(parent_directory(Path::new("scriptos.raw")), Path::new("."));
        assert_eq!(
            parent_directory(Path::new("out/scriptos.raw")),
            Path::new("out")
        );
    }
}
