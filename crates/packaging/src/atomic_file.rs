use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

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

    pub(crate) fn publish(mut self) -> io::Result<()> {
        self.file.sync_all()?;
        fs::hard_link(&self.temporary_path, &self.output_path)?;
        if let Some(parent) = self
            .output_path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            if let Err(error) = File::open(parent).and_then(|directory| directory.sync_all()) {
                let _ = fs::remove_file(&self.output_path);
                let _ = File::open(parent).and_then(|directory| directory.sync_all());
                return Err(error);
            }
        }
        self.published = true;
        let _ = fs::remove_file(&self.temporary_path);
        Ok(())
    }
}

impl Drop for AtomicNewFile {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.temporary_path);
        }
    }
}
