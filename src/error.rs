//! The application's error: a library failure or a reason of our own, with what was
//! being done where that helps. It ends up in a toast or on stderr.
use std::fmt;

use gtk4::glib;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Cairo(cairo::Error),
    /// The pixels of a surface are in use elsewhere.
    Surface(cairo::BorrowError),
    Glib(glib::Error),
    Portal(ashpd::Error),
    /// A reason of ours, such as an empty clipboard.
    Message(&'static str),
    /// Another error and what was being done: "Couldn't open a.png: No such file".
    Context(String, Box<Error>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Io(e) => e.fmt(f),
            Error::Cairo(e) => e.fmt(f),
            Error::Surface(e) => e.fmt(f),
            Error::Glib(e) => e.fmt(f),
            Error::Portal(e) => e.fmt(f),
            Error::Message(reason) => f.write_str(reason),
            Error::Context(what, cause) => write!(f, "{what}: {cause}"),
        }
    }
}

impl std::error::Error for Error {}

// `?` turns a library error into ours
macro_rules! wrap {
    ($($variant:ident($source:ty)),* $(,)?) => {
        $(impl From<$source> for Error {
            fn from(e: $source) -> Self {
                Error::$variant(e)
            }
        })*
    };
}

wrap! {
    Io(std::io::Error),
    Cairo(cairo::Error),
    Surface(cairo::BorrowError),
    Glib(glib::Error),
    Portal(ashpd::Error),
}

impl From<cairo::IoError> for Error {
    fn from(e: cairo::IoError) -> Self {
        match e {
            cairo::IoError::Cairo(e) => Error::Cairo(e),
            cairo::IoError::Io(e) => Error::Io(e),
        }
    }
}

/// Says what was being done when an error happened.
pub trait Context<T> {
    fn context(self, what: impl fmt::Display) -> Result<T>;
}

impl<T, E: Into<Error>> Context<T> for std::result::Result<T, E> {
    fn context(self, what: impl fmt::Display) -> Result<T> {
        self.map_err(|e| Error::Context(what.to_string(), Box::new(e.into())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing_file() -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no such file",
        ))
    }

    #[test]
    fn test_question_mark_wraps_a_library_error() {
        fn open() -> Result<()> {
            missing_file()?;
            Ok(())
        }
        let e = open().unwrap_err();
        assert!(matches!(e, Error::Io(_)));
        assert_eq!(e.to_string(), "no such file");
    }

    #[test]
    fn test_context_goes_before_the_cause() {
        let e = missing_file()
            .context(format_args!("Couldn't open {}", "a.png"))
            .unwrap_err();
        assert_eq!(e.to_string(), "Couldn't open a.png: no such file");
    }

    #[test]
    fn test_message_is_shown_as_is() {
        let e = Error::Message("no image in the clipboard");
        assert_eq!(e.to_string(), "no image in the clipboard");
    }
}
