//! File writes that never leave a half-written file: atomic replace, PNG saving, copying.
use std::path::{Path, PathBuf};

/// path, or, if it is taken, path with a -2, -3, … suffix before the extension.
pub fn free_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|n| match n {
            1 => path.to_path_buf(),
            n => path.with_file_name(format!("{stem}-{n}.{ext}")),
        })
        .find(|p| !p.exists())
        .expect("endless name search")
}

/// Atomic write: into a temporary file next to path, then rename over it.
/// On any error the previous file stays untouched.
pub fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    // Write to the symlink target: rename would replace the link itself
    let path = match std::fs::canonicalize(path) {
        Ok(target) => target,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e),
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // Free name: never touch a temporary file left by a crashed process
    let tmp = free_path(&path.with_file_name(format!(".{name}.tmp")));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = (|| {
        // Replacing must not change the permissions of an existing file
        if let Ok(meta) = std::fs::metadata(&path) {
            file.set_permissions(meta.permissions())?;
        }
        write(&mut file)?;
        file.sync_all()?;
        std::fs::rename(&tmp, &path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub fn save_png(surface: &cairo::ImageSurface, path: &Path) -> std::io::Result<()> {
    write_atomic(path, |file| {
        surface.write_to_png(file).map_err(|e| match e {
            cairo::IoError::Io(e) => e,
            cairo::IoError::Cairo(e) => std::io::Error::other(e),
        })
    })
}

/// Copies a file atomically: an interrupted copy leaves no half-written file.
pub fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    write_atomic(to, |file| std::io::copy(&mut source, file).map(drop))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_free_path_adds_suffix_when_taken() {
        let dir = std::env::temp_dir().join(format!("ss-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        assert_eq!(free_path(&path), path);
        std::fs::write(&path, b"x").unwrap();
        assert_eq!(free_path(&path), dir.join("a-2.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_copy_file_keeps_the_source() {
        let dir = std::env::temp_dir().join(format!("ss-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("portal.png"), dir.join("ours.png"));
        std::fs::write(&from, b"shot").unwrap();
        copy_file(&from, &to).unwrap();
        assert_eq!(std::fs::read(&from).unwrap(), b"shot");
        assert_eq!(std::fs::read(&to).unwrap(), b"shot");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_write_atomic_keeps_original_on_error() {
        let dir = std::env::temp_dir().join(format!("ss-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        std::fs::write(&path, b"old").unwrap();
        let err = write_atomic(&path, |f| {
            f.write_all(b"partial")?;
            Err(std::io::Error::other("boom"))
        });
        assert!(err.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        // Temporary file is removed
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        write_atomic(&path, |f| f.write_all(b"new")).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        // Through a symlink the target changes, the link stays a link
        let link = dir.join("link.png");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        write_atomic(&link, |f| f.write_all(b"via link")).unwrap();
        assert!(link.is_symlink());
        assert_eq!(std::fs::read(&path).unwrap(), b"via link");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_save_png_works_on_another_thread() {
        let dir = std::env::temp_dir().join(format!("ss-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 3, 2).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        cr.set_source_rgb(0.0, 1.0, 0.0);
        cr.paint().unwrap();
        drop(cr);
        // The pixels alone can cross threads, the way the editor saves
        let pixels = surface.take_data().unwrap();
        let to = path.clone();
        std::thread::spawn(move || save_png(&pixels.into_inner(), &to))
            .join()
            .unwrap()
            .unwrap();
        let mut back =
            cairo::ImageSurface::create_from_png(&mut std::fs::File::open(&path).unwrap()).unwrap();
        assert_eq!((back.width(), back.height()), (3, 2));
        // Little-endian pixel: [B, G, R, _]
        assert_eq!(back.data().unwrap()[..3], [0, 255, 0]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
