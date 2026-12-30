//! Exercise file-backed packs even when the engine itself cannot use std.

use quake_rs::pak::Pak;
use std::path::Path;

#[cfg(feature = "std")]
pub fn open_pak(path: impl AsRef<Path>) -> Pak {
    Pak::open(path).expect("open test pack")
}

#[cfg(not(feature = "std"))]
pub fn open_pak(path: impl AsRef<Path>) -> Pak {
    use quake_rs::pak::{ReadAt, ReadError};
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};
    use std::sync::Arc;

    #[derive(Debug)]
    struct Disk {
        path: std::path::PathBuf,
        len: u64,
    }

    impl ReadAt for Disk {
        fn byte_len(&self) -> u64 {
            self.len
        }

        fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<(), ReadError> {
            self.check_range(offset, out.len())?;
            let mut file = File::open(&self.path).map_err(|_| ReadError::Device)?;
            file.seek(SeekFrom::Start(offset)).map_err(|_| ReadError::Device)?;
            file.read_exact(out).map_err(|_| ReadError::Device)
        }
    }

    let path = path.as_ref();
    let len = path.metadata().expect("stat test pack").len();
    let disk = Disk { path: path.to_owned(), len };
    Pak::from_reader(path.display().to_string(), Arc::new(disk)).expect("open test pack")
}
